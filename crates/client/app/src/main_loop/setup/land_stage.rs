//! New game's stage in steps 1 and 2 (U-07E; today's `TownStage.svelte` over a land with no town built, and step
//! 1's Shape panel: `CreateLand.svelte`, `landStroke.ts`, `landHook.ts`): the land (`LandView`) framed whole into the
//! view beside the side panel, the player's camera on it, and with "Shape the land" the brush in hand.
//!
//! The camera as `TownStage`'s: with no tool, the left button and the middle turn and tilt, the right (or the left
//! with Ctrl) pans with the land under the pointer; the wheel zooms towards the pointer; held W A S D or the arrows
//! pan, Q and E turn, R and F tilt; Home frames the shot again. With the brush in hand the left button paints (Space
//! held: it pans), the right pans, the middle turns; a right press or Escape mid-stroke drops the stroke.
//!
//! The brush (`LandStroke`): a stroke begins where the press is on the land, stamps once a frame up to where the
//! pointer is (a brush held still keeps working), and ends on the release; each stamp's land is drawn again at once,
//! the whole stroke's once it ends. Its editor (`LandEditor`) is made the first time Shape is chosen for a land, on
//! the land as drawn (`LandView::survey`), and the land is drawn from the editor's field from then on.

use super::land_view::LandView;
use client_base::render_types::ShotFrame;
use client_game::menu::{MenuScene, Shot, TownLook};
use client_logic::land_tools::{BrushState, brush_of, cursor_of, start_brush};
use client_render::frame::{Frame, Renderer};
use client_render::pipelines::{Layouts, Set};
use client_scene::overview_camera::OVERVIEW_CLOSE;
use client_web::events::{ALT, CTRL, Input, META, PointerKind, SHIFT};
use client_worldgen::land::{LAND_CELL, LandRect};
use client_worldgen::land_brush::{LandTool, aim_of};
use client_worldgen::land_edit::{Generated, LandEditor, built_of};
use client_worldgen::town_types::NeighbourhoodDraft;

/// How far (radians) a CSS px of a drag turns the camera across, and tilts it.
const TURN_PX: f64 = 0.006;
const TILT_PX: f64 = 0.005;
/// Held keys: the pan (a share of the camera's distance a second), the turn and the tilt (radians a second).
const PAN_RATE: f64 = 0.9;
const TURN_RATE: f64 = 1.4;
const TILT_RATE: f64 = 0.9;
/// The wheel's zoom: `exp(-deltaY · ZOOM_PX)`.
const ZOOM_PX: f64 = 0.0015;
/// A press that moves further than this (CSS px, across plus down) is a drag.
const CLICK_PX: f64 = 5.0;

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

/// A tool by the name the TS spells it with.
#[cfg(feature = "bench")]
pub fn tool_named(name: &str) -> Option<LandTool> {
    client_logic::land_tools::LAND_GROUPS
        .iter()
        .flat_map(|g| g.tools)
        .map(|t| t.id)
        .find(|t| t.name() == name)
}

#[derive(Clone, Copy, PartialEq)]
enum Drag {
    Orbit,
    Pan,
    /// The brush's stroke: the pointer's last place (CSS px).
    Stroke,
}

/// A change of the land to draw: its samples, and whether it is a stroke's whole change.
type Change = (LandRect, bool);

/// A stroke scripted by `__land.stroke` (bench builds): its hook call, points, the frames' times, the stamps' times.
#[cfg(feature = "bench")]
struct Script {
    id: u32,
    brush: client_worldgen::land_brush::Brush,
    points: Vec<[f64; 2]>,
    next: usize,
    frames: Vec<f64>,
    stamps: Vec<f64>,
    last: f64,
}

/// The stage of steps 1 and 2 (see the file's comment).
pub struct LandStage {
    pub view: Box<LandView>,
    scene: MenuScene,
    framed: bool,
    shot: Option<Shot>,
    frame: Option<ShotFrame>,
    size: (f64, f64),
    held: Option<(Drag, f64, f64)>,
    down: Option<(f64, f64, bool)>,
    keys: Vec<String>,
    home: bool,
    space: bool,
    last: f64,
    /// "Shape the land" is up (the brush in hand once the editor is made).
    pub shaping: bool,
    /// The brushes' editor and the key of the land it shapes.
    pub editor: Option<LandEditor>,
    pub editor_of: Option<String>,
    pub brush: BrushState,
    /// The land's changes to draw in the frame, and whether the land is to be taken whole (surveyed, reset).
    changes: Vec<Change>,
    whole: bool,
    /// The stroke's pointer (CSS px) while held, and when it last stamped.
    stroke_at: Option<(f64, f64)>,
    stroke_last: f64,
    /// A mountain's ghost while it is dragged out (SVG path data, CSS px; '' none).
    pub ghost: String,
    /// Counts the land's changes (the screens fill again).
    pub tick: u64,
    /// The land's key on screen when last looked at.
    shown_was: Option<String>,
    #[cfg(feature = "bench")]
    script: Option<Script>,
    /// `__landDebug.settled()` calls waiting for the land to be drawn whole.
    #[cfg(feature = "bench")]
    settling: Vec<u32>,
    /// A scripted stroke's answer, to go.
    #[cfg(feature = "bench")]
    pending_answer: Option<(u32, serde_json::Value)>,
}

impl LandStage {
    pub fn new(url: &str, wake: std::rc::Rc<dyn Fn()>) -> LandStage {
        LandStage {
            view: Box::new(LandView::new(url, wake)),
            scene: MenuScene::default(),
            framed: false,
            shot: None,
            frame: None,
            size: (0.0, 0.0),
            held: None,
            down: None,
            keys: Vec::new(),
            home: false,
            space: false,
            last: 0.0,
            shaping: false,
            editor: None,
            editor_of: None,
            brush: start_brush(LandTool::Raise),
            changes: Vec::new(),
            whole: false,
            stroke_at: None,
            stroke_last: 0.0,
            ghost: String::new(),
            tick: 0,
            shown_was: None,
            #[cfg(feature = "bench")]
            script: None,
            #[cfg(feature = "bench")]
            settling: Vec::new(),
            #[cfg(feature = "bench")]
            pending_answer: None,
        }
    }

    /// The land on screen is drawn and settled.
    pub fn up(&self) -> bool {
        self.view.world().is_some()
    }

    /// Whether the brush is in hand: Shape up, its editor made for the land on screen.
    fn tool(&self) -> bool {
        self.shaping && self.editor.is_some() && self.editor_of.as_deref() == self.view.shown()
    }

    /// The editor for the land of `key` (`draft`, shown): surveyed from the land as drawn the first time Shape is
    /// chosen for it, and drawn from from then on. Whether one is there.
    pub fn survey(&mut self, key: &str, draft: &NeighbourhoodDraft) -> bool {
        if self.editor_of.as_deref() == Some(key) && self.editor.is_some() {
            return true;
        }
        if self.view.shown() != Some(key) || self.view.busy() {
            return false;
        }
        let (Some(mut field), Some(world)) = (self.view.survey(), self.view.world()) else {
            return false;
        };
        // (A land shaped before step 2 is shaped already: what makes it again still asks.)
        field.edited |= draft
            .open
            .as_ref()
            .and_then(|o| o.land.as_ref())
            .is_some_and(|l| l.edited);
        let open = draft.open.as_ref();
        let generated = Generated {
            water: open.map(|o| o.water.clone()),
            zones: open.map(|o| o.zones.clone()),
        };
        self.editor = Some(LandEditor::for_world(
            field,
            built_of(world),
            generated,
            false,
            None,
            false,
        ));
        self.editor_of = Some(key.to_string());
        self.whole = true;
        self.tick += 1;
        true
    }

    /// The editor let go (another land: surveyed again when Shape is chosen for it).
    pub fn drop_editor(&mut self) {
        self.cancel();
        (self.editor, self.editor_of) = (None, None);
        self.ghost.clear();
        self.view.cursor(None);
        self.tick += 1;
    }

    /// The last stroke taken back, put back, or every one undone (the land as surveyed).
    pub fn undo(&mut self) {
        let Some(e) = &mut self.editor else { return };
        if let Some(rect) = e.undo().and_then(|id| e.patch(id)).map(|p| p.rect) {
            self.changes.push((rect, true));
        }
        self.tick += 1;
    }

    pub fn redo(&mut self) {
        let Some(e) = &mut self.editor else { return };
        if let Some(rect) = e.redo().and_then(|id| e.patch(id)).map(|p| p.rect) {
            self.changes.push((rect, true));
        }
        self.tick += 1;
    }

    pub fn reset(&mut self) {
        let Some(e) = &mut self.editor else { return };
        if let Some(rect) = e.reset() {
            self.changes.push((rect, true));
        }
        self.tick += 1;
    }

    /// The stroke under way dropped, taken back as if it had not been (right-click, Escape, the pointer lost).
    pub fn cancel(&mut self) {
        self.ghost.clear();
        if self.stroke_at.take().is_none() {
            return;
        }
        self.held = None;
        let Some(e) = &mut self.editor else { return };
        if e.end().is_none() {
            return;
        }
        let back = e.undo().and_then(|id| e.patch(id)).map(|p| p.rect);
        e.drop_redo();
        if let Some(rect) = back {
            self.changes.push((rect, true));
        }
        self.tick += 1;
    }

    /// The land under canvas point (`x`, `y`) (CSS px).
    pub fn pick(&self, x: f64, y: f64) -> Option<[f64; 3]> {
        let (w, h) = self.size;
        self.view.pick(x, y, w, h)
    }

    /// The cursor for the brush with the pointer at canvas point (`x`, `y`) (none off the land).
    fn hover(&mut self, x: f64, y: f64) {
        let cursor = match (self.pick(x, y), &self.editor) {
            (Some([gx, _, gz]), Some(e)) => {
                let brush = e
                    .current()
                    .map_or_else(|| brush_of(&self.brush), |s| s.brush);
                let [ax, az] = aim_of(&brush, gx, gz);
                Some(cursor_of(&brush, gx, gz, e.refuses(brush.tool, ax, az)))
            }
            _ => None,
        };
        self.view.cursor(cursor);
    }

    /// Input the screens did not take: the camera's and the brush's. Whether the stage took it.
    pub fn event(&mut self, event: &Input) -> bool {
        if !self.up() {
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
                if let Some(rig) = &mut self.view.rig {
                    match at {
                        Some([gx, _, gz]) => rig.zoom_at(gx, gz, zoom),
                        None => {
                            rig.nudge(0.0, zoom, 0.0);
                        }
                    }
                }
                true
            }
            Input::Key {
                down,
                ref key,
                ref code,
                mods,
                editable,
                ..
            } => {
                if editable {
                    return false;
                }
                // Undo and redo while shaping (Ctrl+Z, Ctrl+Shift+Z, Ctrl+Y; ⌘ too).
                if down && self.tool() && mods & (CTRL | META) != 0 && mods & ALT == 0 {
                    match key.to_lowercase().as_str() {
                        "z" if mods & SHIFT != 0 => self.redo(),
                        "z" => self.undo(),
                        "y" if mods & CTRL != 0 => self.redo(),
                        _ => return false,
                    }
                    return true;
                }
                if self.tool() && code == "Escape" && down && self.stroke_at.is_some() {
                    self.cancel();
                    return true;
                }
                if self.tool() && code == "Space" {
                    self.space = down;
                    return true;
                }
                if mods & (CTRL | META | ALT | SHIFT) != 0 {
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
                self.cancel();
                (self.keys, self.held, self.down, self.space) = (Vec::new(), None, None, false);
                false
            }
            _ => false,
        }
    }

    fn pointer(&mut self, kind: PointerKind, x: f64, y: f64, button: i8, mods: u8) -> bool {
        let tool = self.tool();
        match kind {
            PointerKind::Down => {
                if tool && button == 2 && self.stroke_at.is_some() {
                    self.cancel();
                    return true;
                }
                if self.held.is_some() || self.down.is_some() {
                    return true;
                }
                if tool {
                    let drag = match button {
                        0 if !self.space => Drag::Stroke,
                        0 | 2 => Drag::Pan,
                        1 => Drag::Orbit,
                        _ => return false,
                    };
                    if drag == Drag::Stroke && !self.begin(x, y) {
                        return true;
                    }
                    if drag != Drag::Stroke {
                        self.view.cursor(None);
                    }
                    self.held = Some((drag, x, y));
                } else if button == 1 || button == 2 || (button == 0 && mods & CTRL != 0) {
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
                        Drag::Stroke => self.stroke_at = Some((x, y)),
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
                if tool {
                    self.hover(x, y);
                }
                false
            }
            PointerKind::Up | PointerKind::Cancel => {
                if let Some((drag, ..)) = self.held.take() {
                    if drag == Drag::Stroke {
                        if kind == PointerKind::Cancel {
                            self.stroke_at = Some((x, y));
                            self.cancel();
                        } else {
                            self.release(x, y);
                        }
                    }
                    return true;
                }
                self.down.take().is_some()
            }
            PointerKind::Leave => {
                if self.stroke_at.is_none() {
                    self.view.cursor(None);
                }
                false
            }
            PointerKind::Click => false,
        }
    }

    /// The press: a stroke begins where the pointer is on the land (false: it is not on the land).
    fn begin(&mut self, x: f64, y: f64) -> bool {
        let Some([gx, _, gz]) = self.pick(x, y) else {
            return false;
        };
        let Some(e) = &mut self.editor else {
            return false;
        };
        let brush = brush_of(&self.brush);
        if let Some(rect) = e.begin(brush, gx, gz) {
            self.changes.push((rect, false));
        }
        self.stroke_at = Some((x, y));
        self.stroke_last = client_web::worker::now();
        self.hover(x, y);
        true
    }

    /// The release: the stroke stamps up to where the pointer is and ends (its whole change drawn).
    fn release(&mut self, x: f64, y: f64) {
        self.stroke_at = Some((x, y));
        self.step(client_web::worker::now());
        self.stroke_at = None;
        self.ghost.clear();
        let Some(e) = &mut self.editor else { return };
        if let Some(rect) = e.end().and_then(|id| e.patch(id)).map(|p| p.rect) {
            self.changes.push((rect, true));
        }
        self.tick += 1;
    }

    /// A frame of the stroke held: stamps up to where the pointer is now (or again where it rests).
    fn step(&mut self, now: f64) {
        let Some((x, y)) = self.stroke_at else { return };
        let dt = ((now - self.stroke_last) / 1000.0).clamp(0.0, 0.1);
        self.stroke_last = now;
        let Some([gx, _, gz]) = self.pick(x, y) else {
            return;
        };
        let Some(e) = &mut self.editor else { return };
        if let Some(rect) = e.move_to(gx, gz, dt) {
            self.changes.push((rect, false));
        }
        self.hover(x, y);
    }

    /// The mountain's ghost while a peak or a range is dragged out (`showGhost`).
    fn show_ghost(&mut self) {
        let (Some(e), (w, h)) = (&self.editor, self.size) else {
            return;
        };
        let Some(ghost) =
            e.ghost((LAND_CELL * 2.0).max((brush_of(&self.brush).radius / 10.0).round()))
        else {
            self.ghost.clear();
            return;
        };
        let (cols, rows) = (e.land.cols, e.land.rows);
        let free = |x: f64, z: f64| {
            e.free_for(
                LandTool::Peak,
                (x / LAND_CELL).round().clamp(0.0, cols - 1.0),
                (z / LAND_CELL).round().clamp(0.0, rows - 1.0),
            )
        };
        let view = &self.view;
        self.ghost = client_game::land_mode::ghost_path(
            &ghost,
            &|x, z| client_worldgen::land::height_at(&e.land, x, z),
            &|x, y, z| view.project([x, y, z], w, h),
            &free,
        );
    }

    /// Turned across by `dx` and tilted by `dy` CSS px of a drag.
    fn turn(&mut self, dx: f64, dy: f64) {
        if let Some(rig) = &mut self.view.rig {
            rig.nudge(-dx * TURN_PX, 1.0, -dy * TILT_PX);
        }
    }

    /// The land under (`x0`, `y0`) brought under (`x1`, `y1`) (`dragTown`); where either is over the sky, the level of
    /// the land under the camera's target follows instead.
    fn drag(&mut self, x0: f64, y0: f64, x1: f64, y1: f64) {
        let (a, b) = (self.pick(x0, y0), self.pick(x1, y1));
        let size = self.size;
        let view = &mut self.view;
        let Some(pose) = view.rig.as_ref().map(|r| r.pose()) else {
            return;
        };
        let moved = match (a, b) {
            (Some(a), Some(b)) => Some([a[0] - b[0], a[2] - b[2]]),
            _ => {
                let level = view.height_at(pose.tx, pose.tz);
                let reach = pose.radius * 4.0;
                match (
                    view.level(x0, y0, size, level, reach),
                    view.level(x1, y1, size, level, reach),
                ) {
                    (Some(p), Some(q)) => Some([p[0] - q[0], p[1] - q[1]]),
                    _ => None,
                }
            }
        };
        if let (Some([dx, dz]), Some(rig)) = (moved, &mut view.rig) {
            rig.pan(dx, dz);
        }
    }

    /// The camera panned by (`dx`, `dz`) m and zoomed by `factor` (`__land.pan`, `__land.zoom`).
    #[cfg(feature = "bench")]
    pub fn pan_zoom(&mut self, dx: f64, dz: f64, factor: f64) {
        if let Some(rig) = &mut self.view.rig {
            if dx != 0.0 || dz != 0.0 {
                rig.pan(dx, dz);
            }
            if factor != 1.0 {
                rig.nudge(0.0, factor, 0.0);
            }
        }
    }

    /// How far the camera is from what it looks at (m).
    #[cfg(feature = "bench")]
    pub fn distance(&self) -> Option<f64> {
        Some(self.view.rig.as_ref()?.pose().radius)
    }

    /// The frame's share: the land asked for laid out and drawn, the shot (the whole land framed into `frame`, the
    /// picture's pixels; the canvas `canvas` CSS px), the held keys' moves, the stroke's stamps and the land's
    /// changes drawn. Whether another frame is wanted.
    #[allow(clippy::too_many_arguments)]
    pub fn frame(
        &mut self,
        now: f64,
        renderer: &mut Renderer,
        pipelines: Option<&(Layouts, Set)>,
        canvas: (f64, f64),
        frame: ShotFrame,
        reduced: bool,
        shading: client_base::render_types::Shading,
    ) -> bool {
        let dt = ((now - self.last) / 1000.0).clamp(0.0, 0.1);
        self.last = now;
        self.size = canvas;
        // The stroke held: its stamps this frame.
        if self.stroke_at.is_some() {
            self.step(client_web::worker::now());
            self.show_ghost();
        }
        #[cfg(feature = "bench")]
        let scripted =
            self.script_frame(now) || !self.settling.is_empty() || self.pending_answer.is_some();
        #[cfg(not(feature = "bench"))]
        let scripted = false;
        // The land's changes drawn: taken whole (surveyed; the editor's land on screen again, back from step 2), else
        // each stamp's and stroke's. (Only on the editor's land: another one shown has its own.)
        let shown = self.view.shown().map(String::from);
        if shown != self.shown_was {
            self.whole |= shown.is_some() && shown == self.editor_of;
            self.shown_was = shown.clone();
        }
        let drawing = client_web::worker::now();
        if let Some(e) = self
            .editor
            .as_ref()
            .filter(|_| shown.is_some() && shown == self.editor_of)
        {
            if std::mem::take(&mut self.whole) {
                self.view.set_land(renderer, &e.land);
                self.changes.clear();
            }
            for (rect, done) in self.changes.drain(..) {
                if done {
                    self.view.stroke_done(renderer, &e.land, rect);
                } else {
                    self.view.stamped(renderer, &e.land, rect);
                }
            }
        }
        // (A scripted stroke's stamp is timed with its land drawn again, as `landHook.ts` times it.)
        #[cfg(feature = "bench")]
        if let Some(last) = self.script.as_mut().and_then(|s| s.stamps.last_mut()) {
            *last += client_web::worker::now() - drawing;
        }
        #[cfg(not(feature = "bench"))]
        let _ = drawing;
        let mut more = self.view.frame(now, renderer, pipelines, shading);
        let Some(world) = self.view.world() else {
            return more;
        };
        let look = TownLook::of(world);
        let shot = Shot::World(frame.clone());
        if self.frame.as_ref() != Some(&frame) || !self.framed || self.shot.as_ref() != Some(&shot)
        {
            self.scene.shoot(shot.clone(), 1.6, !self.framed);
            self.shot = Some(shot);
        }
        self.frame = Some(frame);
        let fresh = !self.framed;
        if fresh {
            self.framed = true;
            self.scene.attach(&look);
        }
        let shot = self.scene.apply(&look, canvas, now, reduced);
        let Some(rig) = &mut self.view.rig else {
            return true;
        };
        if fresh {
            rig.set_nearest(OVERVIEW_CLOSE);
        }
        if let Some((shot, cut)) = shot {
            rig.set_shot(shot, cut);
        }
        if std::mem::take(&mut self.home) {
            rig.reframe(1.2);
        }
        let (mut right, mut forward, mut turn, mut tilt) = (0.0, 0.0, 0.0, 0.0);
        for k in &self.keys {
            if let Some([r, f, t, l]) = key_move(k) {
                (right, forward, turn, tilt) = (right + r, forward + f, turn + t, tilt + l);
            }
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
        more |= !self.keys.is_empty()
            || !self.scene.settled(now)
            || self.stroke_at.is_some()
            || scripted;
        more
    }

    /// Draws the land under the interface (`top`); false when there is none yet.
    pub fn draw_top(
        &mut self,
        frame: &mut Frame,
        top: Option<&mut dyn client_render::post::Top>,
    ) -> bool {
        self.view.draw_top(frame, top)
    }
}

/// `__land` and `__landDebug` (bench builds; `landHook.ts`): scripted strokes through the same editor and drawing as
/// the player's, and the land read at a point.
#[cfg(feature = "bench")]
mod hooks {
    use super::{LandStage, Script, tool_named};
    use client_web::worker::{Link, ToShell};
    use client_worldgen::land::{LAND_CELL, height_at, wet_at};
    use client_worldgen::land_brush::Brush;
    use serde_json::{Value, json};

    /// The hooks' names, put up with the stage.
    pub const NAMES: [&str; 17] = [
        "__land.stroke",
        "__land.undo",
        "__land.redo",
        "__land.stats",
        "__land.pick",
        "__land.free",
        "__land.heightAt",
        "__land.refusal",
        "__land.nearestRoad",
        "__land.wet",
        "__land.findFree",
        "__land.findWater",
        "__land.pan",
        "__land.zoom",
        "__land.simWet",
        "__land.sample",
        "__landDebug.settled",
    ];

    fn answer(link: &Link, id: u32, r: Result<Value, String>) {
        let (ok, json) = match r {
            Ok(v) => (true, v.to_string()),
            Err(why) => (false, why),
        };
        link.to_shell(&ToShell::Answer { id, ok, json });
    }

    impl LandStage {
        /// A `__land` call: answered now, or (a stroke, `settled`) once done. False: not one of them.
        pub fn hook(&mut self, id: u32, name: &str, args: &str, link: &Link) -> bool {
            if !NAMES.contains(&name) {
                return false;
            }
            let args: Vec<Value> = serde_json::from_str(args).unwrap_or_default();
            let num = |i: usize| args.get(i).and_then(Value::as_f64);
            let xz = |i: usize| -> Option<[f64; 2]> {
                let a = args.get(i)?.as_array()?;
                Some([a.first()?.as_f64()?, a.get(1)?.as_f64()?])
            };
            let r = match name {
                "__land.pick" => Ok(json!(
                    self.pick(num(0).unwrap_or(0.0), num(1).unwrap_or(0.0))
                        .map(|p| json!({ "x": p[0], "z": p[2] }))
                )),
                "__land.pan" => {
                    self.pan_zoom(num(0).unwrap_or(0.0), num(1).unwrap_or(0.0), 1.0);
                    Ok(Value::Null)
                }
                "__land.zoom" => {
                    self.pan_zoom(0.0, 0.0, num(0).unwrap_or(1.0));
                    Ok(Value::Null)
                }
                "__land.refusal" | "__land.simWet" => Ok(Value::Null),
                "__landDebug.settled" => {
                    self.settling.push(id);
                    return true;
                }
                _ if self.editor.is_none() => Err("no land to shape yet".into()),
                "__land.undo" => {
                    self.undo();
                    Ok(self.stats())
                }
                "__land.redo" => {
                    self.redo();
                    Ok(self.stats())
                }
                "__land.stats" => Ok(self.stats()),
                "__land.stroke" => {
                    let Some(tool) = args.first().and_then(Value::as_str).and_then(tool_named)
                    else {
                        answer(link, id, Err("no such tool".into()));
                        return true;
                    };
                    let points: Vec<[f64; 2]> = args
                        .get(1)
                        .and_then(Value::as_array)
                        .map(|a| {
                            a.iter()
                                .filter_map(|p| Some([p.get(0)?.as_f64()?, p.get(1)?.as_f64()?]))
                                .collect()
                        })
                        .unwrap_or_default();
                    if points.is_empty() {
                        answer(link, id, Err("no points".into()));
                        return true;
                    }
                    let (strength, height) = (num(3).unwrap_or(0.5), num(4));
                    self.script = Some(Script {
                        id,
                        brush: Brush {
                            tool,
                            radius: num(2).unwrap_or(10.0),
                            strength,
                            height,
                        },
                        points,
                        next: 0,
                        frames: Vec::new(),
                        stamps: Vec::new(),
                        last: f64::NAN,
                    });
                    return true;
                }
                _ => {
                    let e = self.editor.as_ref().expect("there");
                    let (cols, rows) = (e.land.cols, e.land.rows);
                    let sample = |x: f64, z: f64| {
                        (
                            (x / LAND_CELL).round().clamp(0.0, cols - 1.0),
                            (z / LAND_CELL).round().clamp(0.0, rows - 1.0),
                        )
                    };
                    let at = (num(0).unwrap_or(0.0), num(1).unwrap_or(0.0));
                    match name {
                        "__land.free" => {
                            let (i, j) = sample(at.0, at.1);
                            Ok(json!(e.free_for(
                                client_worldgen::land_brush::LandTool::Raise,
                                i,
                                j
                            )))
                        }
                        "__land.heightAt" => Ok(json!(height_at(&e.land, at.0, at.1))),
                        "__land.wet" => {
                            let (i, j) = sample(at.0, at.1);
                            Ok(json!(wet_at(&e.land, i, j)))
                        }
                        // (Many points at once, `[x, z][]`: their heights, water and freedom, as `heightAt`, `wet`,
                        // `free` say them one by one; for the tools' searches over the land.)
                        "__land.sample" => {
                            let points = args
                                .first()
                                .and_then(Value::as_array)
                                .cloned()
                                .unwrap_or_default();
                            Ok(Value::Array(
                                points
                                    .iter()
                                    .map(|p| {
                                        let (x, z) = (
                                            p[0].as_f64().unwrap_or(0.0),
                                            p[1].as_f64().unwrap_or(0.0),
                                        );
                                        let (i, j) = sample(x, z);
                                        json!([
                                            height_at(&e.land, x, z),
                                            wet_at(&e.land, i, j),
                                            e.free_for(
                                                client_worldgen::land_brush::LandTool::Raise,
                                                i,
                                                j
                                            )
                                        ])
                                    })
                                    .collect(),
                            ))
                        }
                        "__land.nearestRoad" => Ok(nearest_road(
                            e.roads(),
                            at.0,
                            at.1,
                            args.get(2).and_then(Value::as_str),
                        )),
                        "__land.findFree" => Ok(json!(find_free(e, num(0).unwrap_or(10.0), xz(1)))),
                        "__land.findWater" => Ok(json!(find_water(e, xz(0)))),
                        _ => Err(format!("{name}: not here")),
                    }
                }
            };
            answer(link, id, r);
            true
        }

        /// The editor's stacks, the world's size, what has changed (`stats`).
        fn stats(&self) -> Value {
            let Some(e) = &self.editor else {
                return Value::Null;
            };
            let s = e.stats();
            let c = e.changed();
            json!({ "undo": s.undo, "redo": s.redo, "bytes": s.bytes, "edited": s.edited, "cols": e.land.cols,
                "rows": e.land.rows, "changed": { "heights": c.heights, "water": c.water, "cover": c.cover } })
        }

        /// The scripted stroke's frame: its next point stamped (the first begins it), its frame's and stamps' times;
        /// answered once the last is in and the stroke ended. Whether one is under way.
        pub(super) fn script_frame(&mut self, now: f64) -> bool {
            let Some(s) = &mut self.script else {
                return false;
            };
            let Some(e) = &mut self.editor else {
                return false;
            };
            let t = client_web::worker::now();
            if s.next == 0 {
                if let Some(rect) = e.begin(s.brush, s.points[0][0], s.points[0][1]) {
                    self.changes.push((rect, false));
                }
            } else if s.next < s.points.len() {
                s.frames.push(now - s.last);
                let dt = ((now - s.last) / 1000.0).min(0.1);
                let [x, z] = s.points[s.next];
                if let Some(rect) = e.move_to(x, z, dt) {
                    self.changes.push((rect, false));
                }
            } else {
                // (The frame after the last point: the stroke ended.)
                s.frames.push(now - s.last);
                let patch = e.end().and_then(|id| e.patch(id)).map(|p| p.rect);
                if let Some(rect) = patch {
                    self.changes.push((rect, true));
                }
                self.tick += 1;
                let s = self.script.take().expect("there");
                self.pending_answer = Some((
                    s.id,
                    json!({ "changed": patch.is_some(),
                    "rect": patch.map(|r| json!({ "i0": r.i0, "j0": r.j0, "i1": r.i1, "j1": r.j1 })),
                    "hint": e.hint, "refused": null, "frames": s.frames, "stamps": s.stamps }),
                ));
                return true;
            }
            s.next += 1;
            s.last = now;
            // (The stamp's own time, its drawing counted where it is drawn: `frame`'s `stamped`.)
            s.stamps.push(client_web::worker::now() - t);
            true
        }
    }

    /// The nearest point on a road (not a trail; of `kind` if given) to (`x`, `z`): where, its direction, the road,
    /// how far along it and its width, its bridges (`nearestRoad`).
    fn nearest_road(
        roads: &[client_base::protocol_town::RoadPlan],
        x: f64,
        z: f64,
        kind: Option<&str>,
    ) -> Value {
        let mut best: Option<(f64, Value)> = None;
        for (road, r) in roads.iter().enumerate() {
            let k = r.kind.map_or("street".to_string(), |k| {
                serde_json::to_value(k)
                    .ok()
                    .and_then(|v| v.as_str().map(String::from))
                    .unwrap_or_default()
            });
            if k == "trail" || kind.is_some_and(|want| want != k) || r.bridge.is_some() {
                continue;
            }
            let mut s0 = 0.0;
            for p in r.points.windows(2) {
                let ([ax, az], [bx, bz]) = (p[0], p[1]);
                let (dx, dz) = (bx - ax, bz - az);
                let l2 = if dx * dx + dz * dz == 0.0 {
                    1.0
                } else {
                    dx * dx + dz * dz
                };
                let t = (((x - ax) * dx + (z - az) * dz) / l2).clamp(0.0, 1.0);
                let (px, pz) = (ax + dx * t, az + dz * t);
                let dist = (x - px).hypot(z - pz);
                if best.as_ref().is_none_or(|(d, _)| dist < *d) {
                    let l = l2.sqrt();
                    best = Some((
                        dist,
                        json!({ "at": [px, pz], "along": [dx / l, dz / l], "road": road, "dist": dist,
                        "s": s0 + t * l, "width": r.width, "bridges": r.bridges.clone().unwrap_or_default() }),
                    ));
                }
                s0 += dx.hypot(dz);
            }
        }
        best.map_or(Value::Null, |(_, v)| v)
    }

    /// The nearest point to `near` (else the world's middle) where a brush of `radius` lies wholly on free, dry land.
    fn find_free(
        e: &client_worldgen::land_edit::LandEditor,
        radius: f64,
        near: Option<[f64; 2]>,
    ) -> Option<[f64; 2]> {
        let (cols, rows) = (e.land.cols as i64, e.land.rows as i64);
        let [cx, cz] =
            near.unwrap_or([cols as f64 * LAND_CELL / 2.0, rows as f64 * LAND_CELL / 2.0]);
        let r = (radius / LAND_CELL).ceil() as i64;
        let stride = (r as f64 / 2.0).round().max(2.0) as usize;
        let mut best = None;
        let mut best_d = f64::INFINITY;
        for j in (r..rows - r).step_by(stride) {
            for i in (r..cols - r).step_by(stride) {
                let d = (i as f64 * LAND_CELL - cx).hypot(j as f64 * LAND_CELL - cz);
                if d >= best_d {
                    continue;
                }
                let mut ok = true;
                'out: for b in (-r..=r).step_by(2) {
                    for a in (-r..=r).step_by(2) {
                        let (ii, jj) = ((i + a) as f64, (j + b) as f64);
                        if a * a + b * b <= r * r
                            && (e.free_for(client_worldgen::land_brush::LandTool::Raise, ii, jj)
                                < 1.0
                                || wet_at(&e.land, ii, jj))
                        {
                            ok = false;
                            break 'out;
                        }
                    }
                }
                if ok {
                    best = Some([i as f64 * LAND_CELL, j as f64 * LAND_CELL]);
                    best_d = d;
                }
            }
        }
        best
    }

    /// The nearest water to `near` (else the world's middle).
    fn find_water(
        e: &client_worldgen::land_edit::LandEditor,
        near: Option<[f64; 2]>,
    ) -> Option<[f64; 2]> {
        let (cols, rows) = (e.land.cols as usize, e.land.rows as usize);
        let [cx, cz] =
            near.unwrap_or([cols as f64 * LAND_CELL / 2.0, rows as f64 * LAND_CELL / 2.0]);
        let mut best = None;
        let mut best_d = f64::INFINITY;
        for j in (0..rows).step_by(2) {
            for i in (0..cols).step_by(2) {
                if !wet_at(&e.land, i as f64, j as f64) {
                    continue;
                }
                let d = (i as f64 * LAND_CELL - cx).hypot(j as f64 * LAND_CELL - cz);
                if d < best_d {
                    (best, best_d) = (Some([i as f64 * LAND_CELL, j as f64 * LAND_CELL]), d);
                }
            }
        }
        best
    }

    impl LandStage {
        /// Answers what waits: a scripted stroke done, `settled` once the land is drawn whole.
        pub fn answer_waiting(&mut self, link: &Link) {
            if let Some((id, v)) = self.pending_answer.take() {
                answer(link, id, Ok(v));
            }
            if !self.settling.is_empty() && !self.view.busy() && self.changes.is_empty() {
                for id in std::mem::take(&mut self.settling) {
                    answer(link, id, Ok(Value::Null));
                }
            }
        }
    }
}
#[cfg(feature = "bench")]
pub use hooks::NAMES as HOOKS;
