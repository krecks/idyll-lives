//! New game's town stage (U-07B; today's `TownStage.svelte` over `menuScene.ts`): the step's town drawn in 3D behind
//! the steps, framed into the view beside the side panel, the player's camera on it, lots picked by the pointer.
//!
//! The town on screen is the menus' town of a game of it (`LotView` with `stage` set): its town file assembled in the
//! town worker as Move in assembles one (`host::new_lot`, the first household offered, no homes filled), its simulation
//! started and kept paused, every lot dressed (`overview.ts`), no one about. It is made once a town is built (step 3)
//! and kept through steps 4 and 5 (the same houses: only who lives in them differs).
//!
//! The camera (`TownStage.svelte`): the left button turns and tilts (a click picks a lot), the middle turns and tilts,
//! the right (or the left with Ctrl) pans with the land under the pointer; the wheel zooms towards the pointer; held
//! W A S D or the arrows pan, Q and E turn, R and F tilt; Home frames the shot again.

use super::super::lot_view::LotView;
use client_base::render_types::ShotFrame;
use client_game::menu::{MenuScene, Shot, TownLook, plot_at};
use client_web::events::{ALT, CTRL, Input, META, PointerKind, SHIFT};

/// How far (radians) a CSS px of a drag turns the camera across, and tilts it up and down.
const TURN_PX: f64 = 0.006;
const TILT_PX: f64 = 0.005;
/// Held keys: the pan (a share of the camera's distance a second), the turn and the tilt (radians a second).
const PAN_RATE: f64 = 0.9;
const TURN_RATE: f64 = 1.4;
const TILT_RATE: f64 = 0.9;
/// The wheel's zoom: `exp(-deltaY · ZOOM_PX)`.
const ZOOM_PX: f64 = 0.0015;
/// A press that moves further than this (CSS px, across plus down) is a drag, not a click.
const CLICK_PX: f64 = 5.0;
/// How long the town's hover outlives the pointer leaving the canvas, for a tag to say it took the pointer (its mirror
/// element lies on the canvas: the TS's `relatedTarget` in the tags), ms.
const LEAVE_MS: f64 = 150.0;
/// How long (ms) a lot stays hovered after the pointer leaves it for empty ground (`ChooseHome`'s `setHover`: crossing
/// a little ground on the way to a tag should not drop it at once). Another lot hovered changes at once.
const HOVER_OFF_MS: f64 = 160.0;
/// The town is shown once its game has drawn it whole (every lot dressed, the woods baked), or this long (ms) after its
/// first picture, whichever comes first.
const SETTLE_MAX_MS: f64 = 20_000.0;

/// The camera's keys (by `KeyboardEvent.code`): pan right and forward, turn, tilt.
fn key_move(code: &str) -> Option<[f64; 4]> {
    Some(match code {
        "KeyW" | "ArrowUp" => [0.0, 1.0, 0.0, 0.0],
        "KeyS" | "ArrowDown" => [0.0, -1.0, 0.0, 0.0],
        "KeyA" | "ArrowLeft" => [-1.0, 0.0, 0.0, 0.0],
        "KeyD" | "ArrowRight" => [1.0, 0.0, 0.0, 0.0],
        "KeyQ" => [0.0, 0.0, 1.0, 0.0],
        "KeyE" => [0.0, 0.0, -1.0, 0.0],
        "KeyR" => [0.0, 0.0, 0.0, -1.0],
        "KeyF" => [0.0, 0.0, 0.0, 1.0],
        _ => return None,
    })
}

#[derive(Clone, Copy, PartialEq)]
enum Drag {
    Orbit,
    Pan,
}

/// The stage: the town's game on screen (and the key of the town it shows), the shots, the pointer and the keys.
#[derive(Default)]
pub struct Stage {
    /// (Boxed: a `LotView` is ~120 kB, and a `NewGame` holding it inline brought the client thread's 1 MB stack close
    /// to its end in `ShellUi::frame`, D-02C.)
    view: Option<Box<LotView>>,
    /// The town of `key` is an edit of the one on screen, made in its game's place (`remaking`, U-07H): the town file
    /// to start it with once the view can take it, and how many towns the view had put on screen when it did (it is up
    /// once one more is: `LotView::remade`).
    in_place: bool,
    pending: Option<(web_sys::MessagePort, String, f64)>,
    restarted: Option<u32>,
    /// The edited town shown from the editor's settled draft while its game starts behind it (`draft`): how many towns
    /// the view had put on screen then; and, once it is up, its game still to start (`restart` takes its town file).
    drafted: Option<u32>,
    behind: bool,
    /// The tags to take the remade town's lots, without the shot it frames again (the camera stays put).
    retake: bool,
    key: Option<String>,
    /// The town is drawn whole (or has had `SETTLE_MAX_MS` to be), and when its first picture was.
    pub shown: bool,
    first: Option<f64>,
    scene: MenuScene,
    /// The rig the shots were given to (a new town's rig takes them again).
    framed: bool,
    /// The shot last asked of the scene.
    shot: Option<Shot>,
    /// The canvas (CSS px) and the box the shots frame the town into.
    size: (f64, f64),
    frame: Option<ShotFrame>,
    held: Option<(Drag, f64, f64)>,
    down: Option<(f64, f64, bool)>,
    keys: Vec<String>,
    home: bool,
    last: f64,
    /// The lot under the pointer (a list's row looked at, too), and a lot clicked since last asked (None inside: empty
    /// ground).
    pub hover: Option<usize>,
    pub clicked: Option<Option<usize>>,
    /// The pointer's moves over the town so far, and how many there had been when it came onto a tag (`tag_hover`).
    moves: u64,
    on_tag: Option<u64>,
    /// When the pointer left the canvas (the hover goes `LEAVE_MS` later unless a tag or the town took it again).
    left: Option<f64>,
    /// The lots tagged, by plot, and the words each tag was measured for.
    pinned: std::collections::BTreeMap<usize, u64>,
    /// The town's lots the tags were pinned on (a lot laid again moves its tag: U-07R).
    pinned_for: usize,
    /// Behind Creation: the closer, slower shot (U-07F).
    pub create: bool,
    /// When the pointer left the hovered lot for empty ground (`HOVER_OFF_MS`).
    hover_off: Option<f64>,
    /// The lots lit (`menuScene.highlight`): marked (homes for sale, households offered), those of them too dear, every
    /// lot's outline; and what was lit last (the hover, the one chosen, what is marked, the wash's reach).
    pub marked: Vec<usize>,
    pub dear: Vec<usize>,
    pub outlines: bool,
    lit: Option<LitKey>,
    /// Each lot's states as lit now and as wanted (`overview.ts`'s `level` and `target`), eased in `FADE` s; when they
    /// were last eased (ms); whether some still move; what the lots lit steadily were drawn for (the lit key and the
    /// lots moving).
    levels: Vec<[f64; 5]>,
    targets: Vec<[f64; 5]>,
    lit_at: f64,
    fading: bool,
    steady: Option<(LitKey, Vec<usize>)>,
}

/// What the lots lit are drawn for: the hover, the one chosen, what is marked, the wash's reach, the town's lots.
type LitKey = (Option<usize>, Option<usize>, u64, f64, usize);

/// A lot lit eases to its states with this time constant (s; `overview.ts`'s `FADE`).
const FADE: f64 = 0.12;

/// `levels` a step `k` of the way to `targets` (`overview.ts`'s `frame`; within 0.002: there); the lots still moving
/// and their levels, in order.
fn ease(levels: &mut [[f64; 5]], targets: &[[f64; 5]], k: f64) -> Vec<(usize, [f64; 5])> {
    let mut moving = Vec::new();
    for (i, (l, t)) in levels.iter_mut().zip(targets).enumerate() {
        let mut on = false;
        for (l, t) in l.iter_mut().zip(t) {
            if (t - *l).abs() < 0.002 {
                *l = *t;
            } else {
                *l += (t - *l) * k;
                on = true;
            }
        }
        if on {
            moving.push((i, *l));
        }
    }
    moving
}

impl Stage {
    /// The town of the key on screen, and whether it is up (the one before is drawn till then).
    pub fn showing(&self) -> (Option<&str>, bool) {
        (self.key.as_deref(), self.shown)
    }

    /// The town shown, or being made, is the one of `key`.
    pub fn is(&self, key: &str) -> bool {
        self.key.as_deref() == Some(key)
    }

    /// The town of `key` is being made: what is on screen goes.
    pub fn making(&mut self, key: &str) {
        self.view = None;
        (self.in_place, self.pending, self.restarted, self.retake) = (false, None, None, false);
        (self.drafted, self.behind) = (None, false);
        self.key = Some(key.to_string());
        self.shown = false;
        self.first = None;
        self.pinned.clear();
        self.framed = false;
        self.shot = None;
    }

    /// The town of `key`, edited from the one on screen, is being made in its game's place (`restart`): the one on
    /// screen stays drawn, its camera as it is, till the edited one is up (U-07D, U-07H). With none on screen, a new
    /// game of it (`making`).
    pub fn remaking(&mut self, key: &str) {
        if self.view.is_none() || !(self.shown || self.in_place) {
            self.making(key);
            return;
        }
        self.key = Some(key.to_string());
        (self.shown, self.first) = (false, None);
        (self.in_place, self.pending, self.restarted) = (true, None, None);
        (self.drafted, self.behind) = (None, false);
    }

    /// The town of `key` remade in place (`remaking`) shown from the editor's settled draft (`preview`: the settle's
    /// `preview_world`) while its game starts behind it, as the TS's stage shows the settle's preview: up once the view
    /// has taken it on in place. Nothing where the view cannot (then it is up with its game's town, as before).
    pub fn draft(&mut self, key: &str, preview: client_base::protocol_world::WorldStructure) {
        if self.in_place(key)
            && self.restarted.is_none()
            && let Some(view) = &mut self.view
            && view.stage_draft(preview)
        {
            self.drafted = Some(view.remade());
        }
    }

    /// Whether the town of `key` is made in the place of the one on screen (`remaking`; else a new game of it is made,
    /// `start`).
    pub fn in_place(&self, key: &str) -> bool {
        self.is(key) && (self.in_place || self.behind)
    }

    /// The town file of the town remade in place (`in_place`): its game started in the view's place as soon as the
    /// view can take it (it is not building a lot).
    pub fn restart(&mut self, key: &str, port: &web_sys::MessagePort, lot: String, seed: f64) {
        if self.in_place(key) {
            self.pending = Some((port.clone(), lot, seed));
            self.restart_due();
        }
    }

    fn restart_due(&mut self) {
        // (A draft taken on is shown first: its game's town, coming meanwhile, would be laid while the draft's chunks
        // still stream, and the town shown only once both are.)
        if self.drafted.is_some() && self.view.as_ref().is_some_and(|v| v.stage_drafting()) {
            return;
        }
        if let (Some((port, lot, seed)), Some(view)) = (&self.pending, &mut self.view)
            && view.stage_restart(port, lot, *seed)
        {
            self.restarted = Some(view.remade());
            (self.pending, self.behind) = (None, false);
        }
    }

    /// The town on screen is a draft's, or its game's town is still being taken on (bench builds: shots wait for it).
    #[cfg(feature = "bench")]
    pub fn behind(&self) -> bool {
        self.behind || self.view.as_ref().is_some_and(|v| v.stage_behind())
    }

    /// The game drawing the town on screen: the one shown, or the one an edited town is made in the place of.
    pub fn drawn(&self) -> Option<&LotView> {
        self.view.as_deref().filter(|_| self.shown || self.in_place)
    }

    /// The game of the town being made (`key`), started: shown from its first picture. (An older town's is dropped.)
    pub fn start(&mut self, key: &str, mut view: Box<LotView>, now: f64) -> bool {
        if !self.is(key) {
            return false;
        }
        view.stage = Some(client_game::menu::OVERVIEW_MINUTE);
        view.event(&self.resize());
        self.view = Some(view);
        self.last = now;
        true
    }

    /// No town on the stage (a town that could not be made, or steps with none).
    pub fn clear(&mut self) {
        *self = Stage {
            size: self.size,
            frame: self.frame.clone(),
            ..Stage::default()
        };
    }

    /// The game drawing the town, while it is on screen (`drawn`).
    pub fn view(&mut self) -> Option<&mut LotView> {
        let on = self.shown || self.in_place;
        self.view.as_deref_mut().filter(|_| on)
    }

    fn resize(&self) -> Input {
        Input::Resize {
            width: self.size.0,
            height: self.size.1,
            device_width: 0,
            device_height: 0,
            pixel_ratio: 0.0,
        }
    }

    /// Whether a town is on the stage or being made for it.
    pub fn making_any(&self) -> bool {
        self.key.is_some()
    }

    /// The town's game could not start.
    pub fn failed(&self) -> bool {
        use client_game::bridge::Status;
        self.view
            .as_ref()
            .is_some_and(|v| matches!(v.status(), Some(Status::Refused { .. } | Status::Gone(_))))
    }

    /// The game drawing the town, shown or not yet (its frames make it).
    pub fn game(&mut self) -> Option<&mut LotView> {
        self.view.as_deref_mut()
    }

    /// Input the screens did not take: the camera's, and lots picked. Whether the stage took it.
    pub fn event(&mut self, event: &Input) -> bool {
        if !self.shown {
            return false;
        }
        match *event {
            Input::Pointer {
                kind,
                x,
                y,
                button,
                mods,
                ..
            } => self.pointer(kind, x, y, button, mods),
            Input::Wheel {
                x,
                y,
                dy,
                delta_mode,
                ..
            } => {
                let dy = if delta_mode == 1 { dy * 16.0 } else { dy };
                let zoom = (-dy * ZOOM_PX).exp();
                let at = self.pick(x, y);
                if let Some(rig) = self.rig() {
                    match at {
                        Some([gx, _, gz]) => rig.zoom_at(gx, gz, zoom),
                        // (Over the sky: towards the camera's target.)
                        None => {
                            rig.nudge(0.0, zoom, 0.0);
                        }
                    }
                }
                true
            }
            Input::Key {
                down,
                ref code,
                mods,
                editable,
                ..
            } => {
                // (Not while typing, nor with a modifier held.)
                if editable || mods & (CTRL | META | ALT | SHIFT) != 0 {
                    return false;
                }
                if code == "Home" {
                    self.home |= down;
                    return true;
                }
                if key_move(code).is_none() {
                    return false;
                }
                self.keys.retain(|k| k != code);
                if down {
                    self.keys.push(code.clone());
                }
                true
            }
            Input::Focus(false) => {
                (self.keys, self.held, self.down) = (Vec::new(), None, None);
                false
            }
            _ => false,
        }
    }

    fn pointer(&mut self, kind: PointerKind, x: f64, y: f64, button: i8, mods: u8) -> bool {
        match kind {
            PointerKind::Down => {
                if self.held.is_some() || self.down.is_some() {
                    return true;
                }
                if button == 1 || button == 2 || (button == 0 && mods & CTRL != 0) {
                    let drag = if button == 1 { Drag::Orbit } else { Drag::Pan };
                    self.held = Some((drag, x, y));
                } else if button == 0 {
                    self.down = Some((x, y, false));
                }
                true
            }
            PointerKind::Move => {
                if let Some((drag, x0, y0)) = self.held {
                    match drag {
                        Drag::Orbit => self.turn(x - x0, y - y0),
                        Drag::Pan => self.drag(x0, y0, x, y),
                    }
                    self.held = Some((drag, x, y));
                    return true;
                }
                if let Some((x0, y0, moved)) = self.down
                    && (moved || (x - x0).abs() + (y - y0).abs() > CLICK_PX)
                {
                    self.turn(x - x0, y - y0);
                    self.down = Some((x, y, true));
                    return true;
                }
                match self.plot(x, y) {
                    None if self.hover.is_some() => {
                        self.hover_off.get_or_insert(self.last);
                    }
                    p => (self.hover, self.hover_off) = (p, None),
                }
                self.moves += 1;
                self.left = None;
                false
            }
            PointerKind::Up | PointerKind::Cancel => {
                if self.held.take().is_some() {
                    return true;
                }
                let click = self.down.take().is_some_and(|(_, _, moved)| !moved);
                if click && kind == PointerKind::Up {
                    self.clicked = Some(self.plot(x, y));
                }
                click
            }
            PointerKind::Leave => {
                self.left = Some(self.last);
                false
            }
            PointerKind::Click => false,
        }
    }

    /// The shot framed again, the player's turns, zoom and pan let go (`menuScene.reframe`: a chip pressed).
    pub fn reframe(&mut self) {
        self.home = true;
    }

    /// The pointer came onto a lot's tag (its plot: that lot hovered, as the tag's `mouseenter`) or went off it (None).
    /// Moving from the town onto a tag is not leaving the lot (the canvas left for the tag's mirror element: the
    /// interface takes that); off a tag the hover goes (`mouseleave`) unless the pointer is back over the town, which
    /// has hovered what is under it since (told a frame after that move).
    pub fn tag_hover(&mut self, plot: Option<usize>) {
        match plot {
            Some(_) => {
                self.hover = plot;
                self.on_tag = Some(self.moves);
                (self.left, self.hover_off) = (None, None);
            }
            None => {
                if self.on_tag.take() == Some(self.moves) {
                    self.hover = None;
                }
            }
        }
    }

    /// The town's camera, shown or not.
    pub(super) fn rig(&mut self) -> Option<&mut client_scene::overview_camera::OverviewCamera> {
        self.view.as_mut()?.stage_rig()
    }

    /// Turned across by `dx` and tilted by `dy` CSS px of a drag.
    fn turn(&mut self, dx: f64, dy: f64) {
        if let Some(rig) = self.rig() {
            rig.nudge(-dx * TURN_PX, 1.0, -dy * TILT_PX);
        }
    }

    /// The land under (`x0`, `y0`) brought under (`x1`, `y1`) (`dragTown`); where either is over the sky, the level of
    /// the land under the camera's target follows instead.
    pub fn drag(&mut self, x0: f64, y0: f64, x1: f64, y1: f64) {
        let (Some(a), Some(b)) = (self.pick(x0, y0), self.pick(x1, y1)) else {
            let (w, h) = self.size;
            let Some(view) = self.view.as_mut() else {
                return;
            };
            let Some(rig) = view.stage_rig() else { return };
            let pose = rig.pose();
            let level = view.land_height(pose.tx, pose.tz);
            let (p, q) = (
                view.stage_level(x0, y0, w, h, level, pose.radius * 4.0),
                view.stage_level(x1, y1, w, h, level, pose.radius * 4.0),
            );
            if let (Some(p), Some(q), Some(rig)) = (p, q, view.stage_rig()) {
                rig.pan(p[0] - q[0], p[1] - q[1]);
            }
            return;
        };
        if let Some(rig) = self.rig() {
            rig.pan(a[0] - b[0], a[2] - b[2]);
        }
    }

    /// The land under canvas point (`x`, `y`) (CSS px).
    pub fn pick(&self, x: f64, y: f64) -> Option<[f64; 3]> {
        let (w, h) = self.size;
        self.drawn()?.stage_pick(x, y, w, h)
    }

    /// The tags of `labels` (plot, rank: its kind's place when tags compete, capped: a household's, its title and line)
    /// laid out over the town as last framed (`menuScene.positionLabels`): clear of `blocks` (CSS px: left, top, right,
    /// bottom), the `selected` lot's and the hovered one's first, each at its size (`measure`: CSS px, measured again
    /// when its words change). Each shown tag's plot, where its stem stands (CSS px) and whether it was moved off its
    /// lot (`.edge`). `k`: the picture's pixels a CSS px (the scene lays out in the rig's: the picture's).
    pub fn tags(
        &mut self,
        labels: &[(usize, f64, bool, &str, &str)],
        selected: Option<usize>,
        blocks: &[[f64; 4]],
        k: f64,
        measure: &mut dyn FnMut(&str, &str) -> [f64; 2],
    ) -> Vec<(usize, [f64; 2], bool)> {
        use client_logic::tag_layout::Box;
        let on = self.shown || self.in_place;
        let Some(view) = self.view.as_deref().filter(|_| on) else {
            return Vec::new();
        };
        let Some(world) = view.stage_world().cloned() else {
            return Vec::new();
        };
        let look = TownLook::of_world(&world);
        // (Another town's lots, a lot laid again among them: every tag pinned again on its lot, as `show` anchors them.)
        let lots = std::rc::Rc::as_ptr(&world.plots) as usize;
        if self.pinned_for != lots {
            self.pinned_for = lots;
            for plot in std::mem::take(&mut self.pinned).into_keys() {
                self.scene.unpin(plot);
            }
        }
        let mut pinned = std::collections::BTreeMap::new();
        for &(plot, rank, capped, title, sub) in labels {
            let words = client_ui::kit::key((title, sub));
            match self.pinned.remove(&plot) {
                Some(was) if was == words => {}
                was => {
                    if was.is_none() {
                        self.scene.pin(&look, plot, rank, capped);
                    }
                    let [w, h] = measure(title, sub);
                    self.scene.sized(plot, w * k, h * k);
                }
            }
            pinned.insert(plot, words);
        }
        for plot in std::mem::replace(&mut self.pinned, pinned).into_keys() {
            self.scene.unpin(plot);
        }
        let as_f = |p: Option<usize>| p.map(|p| p as f64);
        self.scene
            .highlight(client_base::render_types::LotHighlight {
                hover: as_f(self.hover),
                selected: as_f(selected),
                ..client_game::menu::no_highlight()
            });
        // The lots lit, drawn again when what is lit, the wash's reach or the town (a lot laid again: U-07R) changed.
        let far = view
            .stage_radius()
            .map_or(0.0, client_render::interact::lot_lit::reach);
        let key = (
            self.hover,
            selected,
            client_ui::kit::key((&self.marked, &self.dear, self.outlines)),
            far,
            std::rc::Rc::as_ptr(&world.plots) as usize,
        );
        if self.lit != Some(key) {
            let (marked, dear): (
                std::collections::HashSet<usize>,
                std::collections::HashSet<usize>,
            ) = (
                self.marked.iter().copied().collect(),
                self.dear.iter().copied().collect(),
            );
            self.targets = (0..world.plots.len())
                .map(|i| {
                    client_render::interact::lot_lit::states(
                        i,
                        (self.hover, selected),
                        marked.contains(&i),
                        dear.contains(&i),
                        self.outlines,
                    )
                })
                .collect();
            if self.levels.len() != self.targets.len() {
                self.levels = vec![[0.0; 5]; self.targets.len()];
            }
            self.fading = true;
        }
        self.lit = Some(key);
        // Eased towards them (`overview.ts`'s `frame`): the lots still moving drawn again each frame, the others only
        // when which lots move (or what is lit) changed.
        let now = client_web::worker::now();
        let step = 1.0 - (-((now - self.lit_at) / 1000.0).clamp(0.0, 0.25) / FADE).exp();
        self.lit_at = now;
        let lit = self.fading.then(|| {
            let moving = ease(&mut self.levels, &self.targets, step);
            self.fading = !moving.is_empty();
            let ids: Vec<usize> = moving.iter().map(|m| m.0).collect();
            let steady = (self.steady.as_ref() != Some(&(key, ids.clone()))).then(|| {
                self.levels
                    .iter()
                    .enumerate()
                    .filter(|(i, l)| l.iter().any(|v| *v > 0.0) && ids.binary_search(i).is_err())
                    .map(|(i, l)| (i, *l))
                    .collect::<Vec<_>>()
            });
            self.steady = Some((key, ids));
            (steady, moving)
        });
        let blocks: Vec<Box> = blocks
            .iter()
            .map(|b| Box {
                l: b[0] * k,
                t: b[1] * k,
                r: b[2] * k,
                b: b[3] * k,
            })
            .collect();
        let (w, h) = self.size;
        let placed = self
            .scene
            .place_tags(&look, (w * k, h * k), &blocks, &mut |p| {
                view.stage_project(p, w, h).map(|q| (q[0] * k, q[1] * k))
            });
        let placed = placed
            .into_iter()
            .filter(|p| p.shown)
            .map(|p| (p.plot, [p.x / k, p.y / k], p.edge))
            .collect();
        if let (Some((steady, moving)), Some(view)) = (lit, self.view.as_deref_mut()) {
            view.set_stage_lit(steady.as_deref(), &moving, far);
        }
        placed
    }

    /// Where the town point `p` shows on the canvas (CSS px).
    #[cfg(feature = "bench")]
    pub fn project(&self, p: [f64; 3]) -> Option<[f64; 2]> {
        let (w, h) = self.size;
        self.drawn()?.stage_project(p, w, h)
    }

    /// The lot under canvas point (`x`, `y`).
    fn plot(&self, x: f64, y: f64) -> Option<usize> {
        let [gx, _, gz] = self.pick(x, y)?;
        let world = self.drawn()?.stage_world()?;
        plot_at(&TownLook::of_world(world), gx, gz)
    }

    /// How far the camera is from what it looks at (m).
    #[cfg(feature = "bench")]
    pub fn distance(&mut self) -> Option<f64> {
        Some(self.rig()?.pose().radius)
    }

    /// The camera as the rig wrote it last: alpha, beta, radius, its target and the view offset (U-07S's probe).
    #[cfg(feature = "bench")]
    pub fn camera(&mut self) -> Option<[f64; 8]> {
        let c = &self.rig()?.camera;
        Some([
            c.alpha,
            c.beta,
            c.radius,
            c.target.x,
            c.target.y,
            c.target.z,
            c.target_screen_offset.x,
            c.target_screen_offset.y,
        ])
    }

    /// The frame's share, before the game's: the town's first picture noticed, the held keys' moves, the shot (the
    /// lot in `focus`, else the whole land) framed into `frame` (CSS px), or the land stage's camera `carry` taken on.
    /// Whether another frame is wanted.
    pub fn frame(
        &mut self,
        now: f64,
        canvas: (f64, f64),
        frame: ShotFrame,
        (focus, area): (Option<usize>, Option<usize>),
        reduced: bool,
        carry: Option<&client_scene::overview_camera::OverviewCamera>,
    ) -> bool {
        let dt = ((now - self.last) / 1000.0).clamp(0.0, 0.1);
        self.last = now;
        if self.left.is_some_and(|at| now - at >= LEAVE_MS)
            || self.hover_off.is_some_and(|at| now - at >= HOVER_OFF_MS)
        {
            (self.hover, self.left, self.hover_off) = (None, None, None);
        }
        let resize = (canvas != self.size).then(|| {
            self.size = canvas;
            self.resize()
        });
        self.restart_due();
        let Some(view) = self.view.as_mut() else {
            return false;
        };
        if let Some(e) = &resize {
            view.event(e);
        }
        // (Behind Creation the light of its own hour, as the menus' `create` shot has it.)
        view.stage = Some(if self.create {
            client_game::menu::CREATE_MINUTE
        } else {
            client_game::menu::OVERVIEW_MINUTE
        });
        // (Made behind the making panel till shown, its frames' slices the covered ones; a town taken on in place too,
        // though drawn meanwhile: its relay's frames are longer anyway, and its street's chunks come up in a frame or
        // two rather than ten, U-08B.)
        view.settling = !self.shown;
        // (A town remade in place is up once the view has made the new world's lot, U-07H.)
        // (Or its draft, its game still starting behind it.)
        let up = match (self.in_place, self.drafted.or(self.restarted)) {
            (false, _) => view.shown(),
            (true, Some(n)) => view.remade() > n,
            (true, None) => false,
        };
        if !self.shown && up {
            let first = *self.first.get_or_insert(now);
            self.shown = !view.busy() || now - first >= SETTLE_MAX_MS;
            if self.shown && self.in_place {
                self.behind = self.restarted.is_none();
                (self.in_place, self.restarted, self.drafted, self.retake) =
                    (false, None, None, true);
            }
        }
        let shot = match focus {
            _ if self.create => Shot::Create,
            Some(plot) => Shot::Lot {
                plot,
                frame: frame.clone(),
            },
            None => match area {
                Some(area) => Shot::Area {
                    area,
                    frame: frame.clone(),
                },
                None => Shot::World(frame.clone()),
            },
        };
        // (The same shot asked again is ignored by the scene; a glide of 1.6 s, as `menuScene.shoot`'s.)
        if self.frame.as_ref() != Some(&frame) || !self.framed || self.shot.as_ref() != Some(&shot)
        {
            self.scene.shoot(shot.clone(), 1.6, !self.framed);
            self.shot = Some(shot);
        }
        self.frame = Some(frame);
        let (size, home) = (self.size, std::mem::take(&mut self.home));
        let (mut right, mut forward, mut turn, mut tilt) = (0.0, 0.0, 0.0, 0.0);
        for k in &self.keys {
            if let Some([r, f, t, l]) = key_move(k) {
                (right, forward, turn, tilt) = (right + r, forward + f, turn + t, tilt + l);
            }
        }
        let Some(world) = view.stage_world().cloned() else {
            return true;
        };
        let Some(rig) = view.stage_rig() else {
            return true;
        };
        if !self.framed {
            self.framed = true;
            self.scene.attach(&TownLook::of_world(&world));
        }
        // (A town edited: the tags take its lots; the same shot is not framed again, the camera stays put; a shot asked
        // meanwhile, a resize's, is still taken.)
        if std::mem::take(&mut self.retake) {
            self.scene.relabel(&TownLook::of_world(&world));
        }
        if let Some((shot, cut)) = self
            .scene
            .apply(&TownLook::of_world(&world), size, now, reduced)
        {
            rig.set_shot(shot, cut);
        }
        if let Some(land) = carry {
            rig.take_player(land);
        }
        if home {
            rig.reframe(1.2);
        }
        let pan = PAN_RATE * rig.pose().radius * dt;
        if right != 0.0 || forward != 0.0 {
            rig.pan_view(
                f64::signum(right) * pan * f64::from(right != 0.0),
                f64::signum(forward) * pan * f64::from(forward != 0.0),
            );
        }
        if turn != 0.0 || tilt != 0.0 {
            rig.nudge(
                f64::signum(turn) * f64::from(turn != 0.0) * TURN_RATE * dt,
                1.0,
                f64::signum(tilt) * f64::from(tilt != 0.0) * TILT_RATE * dt,
            );
        }
        // (A canvas left waits a frame or two for its hover to go.)
        !self.keys.is_empty()
            || self.left.is_some()
            || self.hover_off.is_some()
            || !self.scene.settled(now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lot_lit_fades_in_about_its_time_constant_and_then_stays() {
        // A lot hovered: in 0.12 s about 63 % of the way, moving till within 0.002, then steady.
        let (mut levels, targets) = (vec![[0.0; 5]; 2], vec![[0.0, 1.0, 0.0, 0.0, 0.0], [0.0; 5]]);
        let k = 1.0 - (-1.0f64 / 60.0 / FADE).exp();
        for _ in 0..7 {
            assert_eq!(ease(&mut levels, &targets, k).len(), 1);
        }
        assert!((levels[0][1] - (1.0 - (-7.0f64 / 60.0 / FADE).exp())).abs() < 1e-9);
        let mut frames = 7;
        while !ease(&mut levels, &targets, k).is_empty() {
            frames += 1;
        }
        assert!((40..60).contains(&frames), "{frames}");
        assert_eq!(levels, targets);
    }
}
