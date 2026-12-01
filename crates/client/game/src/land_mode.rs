//! Build mode's Land tab (`game/landMode.ts`, with the brush in hand of `ui/land/landStroke.ts`): the world's land
//! shaped in play. A `LandEditor` over the land in view (surveyed the first time the tab is used, with the
//! simulation's water mask), the pointer turned into strokes, and each stroke, undo and redo sent to the simulation
//! as a `shapeLand` command: the tiles it touched (the whole land the first time, with its header, in a world that
//! had none), the cover and zones and the water mask when they changed, and its price. Living charges it (a stroke
//! stops short where the funds give out; undo refunds it), Creative is free. A command the simulation refuses is
//! taken back as if it had never been, and its reason told. Commands go one at a time: what comes while one is on
//! its way (an undo, a redo, a reset) waits for its answer.
//!
//! The TS awaits the renderer and the bridge; here they are asked through `LandHost` and answer by a call:
//! `surveyed` (the land and the water mask in), `answered` (the simulation took the command or refused it). The
//! stroke's frames (the TS's `requestAnimationFrame`) are `frame`.

use crate::land_bridges::{BridgeChange, bridges_meta, bridges_or_why, with_bridges};
use client_base::js;
use client_base::protocol_command::ShapeLandRoad;
use client_base::protocol_command::{ShapeLandCommand, ShapeLandLand, ShapeLandMeta};
use client_base::protocol_town::{Rle, WorldZone};
use client_base::render_types::{LandCursor, LandCursorTone};
use client_logic::land_tools::{LandState, NO_LAND, cost_label, cursor_of, stops_at_funds};
use client_worldgen::land::{
    LAND_CELL, Land, LandPatch, LandRect, NONE, encode_land, encode_tiles, height_at, tiles_of,
};
use client_worldgen::land_brush::{Brush, LandTool, MountainGhost, aim_of};
use client_worldgen::land_edit::{BuiltLand, Generated, LandEditor, LandPrices, SettleFn};
use client_worldgen::land_masks::{rle, unrle};
use std::collections::{BTreeMap, HashMap};

/// What the Land tab needs of the game, the renderer and the simulation (`LandModeHost`, `LandSurface`).
pub trait LandHost {
    /// The land in view and the simulation's water mask asked for: answered with `LandMode::surveyed`.
    fn survey(&mut self);
    /// The command sent: answered with `LandMode::answered`.
    fn shape_land(&mut self, command: ShapeLandCommand);
    fn household(&self) -> f64;
    fn prices(&self) -> Option<LandPrices>;
    fn creative(&self) -> bool;
    fn funds(&self) -> f64;
    /// The brush in hand.
    fn brush(&self) -> Brush;
    /// How the land's shaping stands changed (the palette's buttons, the cursor tag).
    fn changed(&mut self, state: &LandState);
    /// The simulation refused something: why, in its words (shown to the player).
    fn refused(&mut self, why: &str);
    /// A mountain's ghost (SVG path, screen pixels; '' none).
    fn ghost(&mut self, _path: &str) {}
    /// The land under canvas CSS pixel (`x`, `y`): a town point.
    fn pick(&self, x: f64, y: f64) -> Option<[f64; 2]>;
    /// The land in `rect` changed: drawn again (`done`: the stroke's whole change).
    fn land_changed(&mut self, rect: &LandRect, done: bool);
    fn cursor(&mut self, cursor: Option<LandCursor>);
    fn project(&self, x: f64, y: f64, z: f64) -> Option<[f64; 2]>;
    /// The renderer draws from the land the editor shapes (`setLand`).
    fn set_land(&mut self, _land: &Land) {}
    /// The left drag turns the camera (off while a stroke is held).
    fn left_drag_camera(&mut self, _on: bool) {}
}

/// Whether the patch's rectangle is wet anywhere it wasn't, or dry where it was (its old values against the land now).
pub fn wet_changed(land: &Land, patch: &LandPatch) -> bool {
    let (Some(h), Some(wl)) = (&patch.h, &patch.wl) else {
        return false;
    };
    let r = &patch.rect;
    let (cols, w) = (land.cols as usize, (r.i1 - r.i0) as usize);
    for j in r.j0 as usize..r.j1 as usize {
        for i in r.i0 as usize..r.i1 as usize {
            let (k, p) = (j * cols + i, (j - r.j0 as usize) * w + (i - r.i0 as usize));
            let now = land.wl[k] != NONE && land.wl[k] > land.h[k];
            let then = wl[p] != NONE && wl[p] > h[p];
            if now != then {
                return true;
            }
        }
    }
    false
}

/// Whether a river's way (`Land.flow`) is laid anywhere in the patch's rectangle, before it or now.
pub fn flow_touched(land: &Land, patch: &LandPatch) -> bool {
    let (Some(was), Some(flow)) = (&patch.flow, &land.flow) else {
        return false;
    };
    if was.iter().any(|v| *v != 0) {
        return true;
    }
    let (r, cols) = (&patch.rect, land.cols as usize);
    (r.j0 as usize..r.j1 as usize).any(|j| {
        flow[j * cols + r.i0 as usize..j * cols + r.i1 as usize]
            .iter()
            .any(|v| *v != 0)
    })
}

fn by_tile<'a>(codes: impl IntoIterator<Item = (usize, &'a String)>) -> BTreeMap<u32, String> {
    codes
        .into_iter()
        .map(|(t, c)| (t as u32, c.clone()))
        .collect()
}

/// What a change is made into a command of: the land (holding the new values) and the patch (the old), whether the
/// world has no land yet (`whole`), and the rest of the command.
pub struct Change<'a> {
    pub land: &'a Land,
    pub patch: &'a LandPatch,
    pub whole: bool,
    pub household: f64,
    pub cost: f64,
    pub zones: Option<Vec<WorldZone>>,
    pub water: Option<Rle>,
}

/// The `shapeLand` command for the change `patch` made to `land`: the tiles its rectangle reaches (their rivers'
/// ways too where a way was laid or taken away there, `flow_touched`), or with `whole` (a world without
/// `meta.land` yet) the whole land with its header, since a tile not sent reads as flat and dry; the cover when it
/// changed (or with the header); `zones` and `water` as given.
pub fn land_command(o: Change) -> ShapeLandCommand {
    let (land, patch) = (o.land, o.patch);
    let meta = if o.whole {
        let file = encode_land(land, None);
        ShapeLandLand {
            v: Some(file.v),
            cell: Some(file.cell),
            cols: Some(file.cols),
            rows: Some(file.rows),
            tile: Some(file.tile),
            cover: Some(file.cover),
            seeded: Some(file.seeded),
            h: Some(by_tile(file.h.iter().enumerate())),
            wl: Some(by_tile(file.wl.iter().enumerate())),
            flow: file.flow.as_ref().map(|f| by_tile(f.iter().enumerate())),
        }
    } else {
        let tiles = encode_tiles(land, tiles_of(&patch.rect, land.cols));
        let flow = tiles.flow.filter(|_| flow_touched(land, patch));
        ShapeLandLand {
            h: Some(by_tile(tiles.h.iter().map(|(t, c)| (*t, c)))),
            wl: Some(by_tile(tiles.wl.iter().map(|(t, c)| (*t, c)))),
            flow: flow.map(|f| by_tile(f.iter().map(|(t, c)| (*t, c)))),
            cover: patch.cover.as_ref().map(|_| rle(&land.cover)),
            ..ShapeLandLand::default()
        }
    };
    ShapeLandCommand {
        household: o.household,
        cost: o.cost,
        meta: ShapeLandMeta {
            land: Some(meta),
            zones: o.zones,
            roads: None,
        },
        water: o.water,
    }
}

/// What the simulation's refusal says, as the player is told it.
pub fn refusal(message: &str) -> String {
    const MONEY: &str = "not enough money: shaping the land costs $";
    if let Some(rest) = message.strip_prefix(MONEY) {
        let neg = rest.starts_with('-');
        let digits: String = rest[usize::from(neg)..]
            .chars()
            .take_while(char::is_ascii_digit)
            .collect();
        if !digits.is_empty() {
            let n: f64 = digits.parse().unwrap_or(0.0);
            let n = if neg { -n } else { n };
            return format!("Not enough money: that would cost ${}.", js::group_en_us(n));
        }
    }
    let text = message
        .strip_prefix("Error:")
        .map_or(message, str::trim_start);
    let mut chars = text.chars();
    let first: String = chars
        .next()
        .map(|c| c.to_uppercase().collect())
        .unwrap_or_default();
    let ends = text.ends_with(['.', '!', '?']);
    format!("{first}{}{}", chars.as_str(), if ends { "" } else { "." })
}

/// A stroke in Living stops this many stamps (at its going rate) short of the funds: a frame may stamp a few times.
const STAMPS_AHEAD: f64 = 4.0;
/// Lift (m) under which the ghost's lines don't go: its foot.
const GHOST_FOOT: f64 = 0.4;

/// A mountain's ghost as lines over the land (m): its surface as it would rise, along its rows and columns over the
/// land (`ground`), each from where it lifts off to where it comes down again, about 28 of each across it.
/// `free(x, z)`: how far the land there may rise (0 on built land: the ghost lies flat there).
pub fn ghost_lines(
    ghost: &MountainGhost,
    ground: &dyn Fn(f64, f64) -> f64,
    free: &dyn Fn(f64, f64) -> f64,
) -> Vec<Vec<[f64; 3]>> {
    let MountainGhost {
        x0,
        z0,
        step,
        cols,
        rows,
        ..
    } = *ghost;
    let (cols, rows) = (cols as usize, rows as usize);
    let every = (js::round(cols.max(rows) as f64 / 28.0) as usize).max(1);
    let mut lines = Vec::new();
    let mut line = |n: usize, at: &dyn Fn(usize) -> (f64, f64, f64)| {
        let mut open: Vec<[f64; 3]> = Vec::new();
        for k in 0..n {
            let (x, z, lift) = at(k);
            let up = lift * free(x, z);
            if up >= GHOST_FOOT {
                open.push([x, ground(x, z) + up, z]);
            } else if !open.is_empty() {
                lines.push(std::mem::take(&mut open));
            }
        }
        if !open.is_empty() {
            lines.push(open);
        }
    };
    let lift = |r: usize, c: usize| f64::from(ghost.lift[r * cols + c]);
    for r in (0..rows).step_by(every) {
        line(cols, &|c| {
            (x0 + c as f64 * step, z0 + r as f64 * step, lift(r, c))
        });
    }
    for c in (0..cols).step_by(every) {
        line(rows, &|r| {
            (x0 + c as f64 * step, z0 + r as f64 * step, lift(r, c))
        });
    }
    lines
}

/// `ghost_lines` as SVG path data in screen pixels (`project`; a point off the screen breaks its line).
pub fn ghost_path(
    lines: &[Vec<[f64; 3]>],
    project: &dyn Fn(f64, f64, f64) -> Option<[f64; 2]>,
) -> String {
    let mut parts = String::new();
    for line in lines {
        let mut open = false;
        for &[x, y, z] in line {
            match project(x, y, z) {
                Some([px, py]) => {
                    parts.push_str(&format!(
                        "{}{} {}",
                        if open { 'L' } else { 'M' },
                        js::to_fixed(px, 1),
                        js::to_fixed(py, 1)
                    ));
                    open = true;
                }
                None => open = false,
            }
        }
    }
    parts
}

/// What a refused command puts back: an undo redone, a redo undone, a stroke (or a reset) undone and dropped.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Back {
    Redo,
    Undo,
    Drop,
}

/// What waits for the command on its way.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Then {
    Undo,
    Redo,
    Reset,
}

pub struct LandMode {
    editor: Option<LandEditor>,
    /// The land and the water mask were asked for.
    seeding: bool,
    /// A stroke held: the pointer's last canvas position, and the last frame's time.
    at: Option<[f64; 2]>,
    last: f64,
    /// The world's `meta.land` holds the whole land (sent once, with the first stroke, in a world that had none).
    whole: bool,
    /// The command on its way: what puts it back if refused, whether it carries the whole land, and its patch.
    sending: Option<(Back, bool, u64)>,
    /// On a land the town follows: its lots (what a bridge may not stand on) and the water mask's size.
    bridging: Option<(Vec<[f64; 4]>, f64, f64)>,
    /// Each stroke's bridges (`land_bridges`), by its patch, for undo and redo.
    bridged: HashMap<u64, Vec<BridgeChange>>,
    waiting: Vec<Then>,
    state: LandState,
    /// Why a stroke stopped short here (the funds), until the next one.
    note: Option<String>,
    /// Why the last command sent was refused (None: it wasn't), for `window.__land`.
    pub last_refusal: Option<String>,
    /// Commands sent (the cost rule's count: one a stroke, an undo, a redo).
    pub sent: u32,
}

impl Default for LandMode {
    fn default() -> Self {
        LandMode {
            editor: None,
            seeding: false,
            at: None,
            last: 0.0,
            whole: false,
            sending: None,
            bridging: None,
            bridged: HashMap::new(),
            waiting: Vec::new(),
            state: NO_LAND,
            note: None,
            last_refusal: None,
            sent: 0,
        }
    }
}

impl LandMode {
    /// The editor, surveyed the first time it is asked for (None until the land is in).
    pub fn ready(&mut self, host: &mut dyn LandHost) -> Option<&mut LandEditor> {
        if self.editor.is_none() && !self.seeding {
            self.seeding = true;
            self.set(host, |s| s.surveying = true);
            host.survey();
        }
        self.editor.as_mut()
    }

    pub fn current(&mut self) -> Option<&mut LandEditor> {
        self.editor.as_mut()
    }

    pub fn state(&self) -> &LandState {
        &self.state
    }

    /// The land in view (`landOf`) and the simulation's water mask came: the editor over them. `built`: the world's
    /// ground storey's built land (`built_of`), `zones` its meta's, `has_land`: its meta holds the land already.
    /// `settle`: the renderer's `settleLand` (the land settled under what is built at an earth stroke's end).
    #[allow(clippy::too_many_arguments)]
    pub fn surveyed(
        &mut self,
        land: Land,
        water: (Rle, f64, f64),
        built: BuiltLand,
        zones: Vec<WorldZone>,
        has_land: bool,
        settle: Option<SettleFn>,
        host: &mut dyn LandHost,
    ) {
        let (mask, width, depth) = water;
        #[cfg(target_arch = "wasm32")]
        if built.width != width || built.depth != depth {
            web_sys::console::warn_1(
                &format!(
                    "[land] the water mask is {width} × {depth}, the world {} × {}",
                    built.width, built.depth
                )
                .into(),
            );
        }
        // (On a land the town follows, the earth tools shape built land too: the roads and lots move with it, the land
        // settled under them at the stroke's end; water across a road bridges it.)
        let follow = land.seeded == "follow";
        self.bridging = follow.then(|| (built.plots.clone(), width, depth));
        let editor = LandEditor::for_world(
            land,
            BuiltLand {
                width,
                depth,
                ..built
            },
            Generated {
                water: Some(mask),
                zones: Some(zones),
            },
            follow,
            settle.filter(|_| follow),
            follow,
        );
        self.whole = has_land;
        host.set_land(&editor.land);
        self.editor = Some(editor);
        self.seeding = false;
        self.set(host, |s| {
            s.surveying = false;
            s.ready = true;
        });
    }

    /// The land couldn't be surveyed (no world in view, the request failed).
    pub fn survey_failed(&mut self, host: &mut dyn LandHost) {
        self.seeding = false;
        self.set(host, |s| s.surveying = false);
        host.refused("The land couldn't be surveyed. Try again in a moment.");
    }

    // ---- The pointer ------------------------------------------------------------------------------

    /// Left button pressed at canvas CSS pixel (`x`, `y`): a stroke begins (true: the gesture is the brush's).
    pub fn press(&mut self, x: f64, y: f64, now: f64, host: &mut dyn LandHost) -> bool {
        if self.editor.is_none() {
            self.ready(host);
            return true;
        }
        // (One command at a time: a stroke waits for the last to be answered.)
        if self.sending.is_some() {
            return true;
        }
        self.note = None;
        if !self.down(x, y, now, host) {
            return false;
        }
        host.left_drag_camera(false);
        self.set(host, |s| {
            s.stroking = true;
            s.cost = 0.0;
        });
        true
    }

    /// The pointer moved: the cursor follows it, a stroke under way is dragged on (its stamps come each frame).
    pub fn hover(&mut self, x: f64, y: f64, host: &mut dyn LandHost) {
        if self.at.is_some() {
            self.at = Some([x, y]);
            return;
        }
        let Some(e) = &self.editor else { return };
        let brush = host.brush();
        let cursor = host
            .pick(x, y)
            .map(|[px, pz]| cursor_of(&brush, px, pz, refuses(e, &brush, px, pz)));
        self.cursor(cursor, host);
    }

    pub fn release(&mut self, now: f64, host: &mut dyn LandHost) {
        host.left_drag_camera(true);
        self.up(now, host);
        self.set(host, |s| s.stroking = false);
    }

    /// The stroke under way dropped (right-click, Escape); true if there was one.
    pub fn cancel(&mut self, host: &mut dyn LandHost) -> bool {
        let was = self.at.is_some();
        if was {
            self.at = None;
            host.ghost("");
            if let Some(e) = self.editor.as_mut()
                && e.end().is_some()
            {
                let back = e.undo();
                e.drop_redo();
                if let Some(rect) = back.and_then(|b| e.patch(b)).map(|p| p.rect) {
                    host.land_changed(&rect, true);
                }
            }
        }
        host.left_drag_camera(true);
        host.ghost("");
        self.set(host, |s| {
            s.stroking = false;
            s.cost = 0.0;
        });
        self.refresh(host);
        was
    }

    pub fn leave(&mut self, host: &mut dyn LandHost) {
        if self.editor.is_some() && self.at.is_none() {
            self.cursor(None, host);
        }
    }

    /// The tab put away: the brush's cursor and ghost gone, a stroke under way dropped.
    pub fn put_away(&mut self, host: &mut dyn LandHost) {
        self.cancel(host);
        host.cursor(None);
    }

    /// A frame while a stroke is held: it stops where the funds give out, else stamps up to the pointer. Whether a
    /// stroke is held (the frames must go on).
    pub fn frame(&mut self, now: f64, host: &mut dyn LandHost) -> bool {
        if self.at.is_none() {
            return false;
        }
        // (Stopped short, as if let go: the funds won't reach further.)
        if !self.go_on(host) {
            self.up(now, host);
            return false;
        }
        self.step(now, true, host);
        self.at.is_some()
    }

    // ---- The stroke (`LandStroke`) --------------------------------------------------------------

    fn cursor(&mut self, c: Option<LandCursor>, host: &mut dyn LandHost) {
        let refused = c.as_ref().is_some_and(|c| c.tone == LandCursorTone::Bad);
        host.cursor(c);
        if refused != self.state.refused {
            self.set(host, |s| s.refused = refused);
        }
    }

    fn down(&mut self, x: f64, y: f64, now: f64, host: &mut dyn LandHost) -> bool {
        if self.at.is_some() {
            self.up(now, host);
        }
        let Some([px, pz]) = host.pick(x, y) else {
            return false;
        };
        let brush = host.brush();
        let e = self.editor.as_mut().expect("surveyed");
        if let Some(rect) = e.begin(brush, px, pz) {
            host.land_changed(&rect, false);
        }
        let c = cursor_of(&brush, px, pz, refuses(e, &brush, px, pz));
        self.cursor(Some(c), host);
        self.at = Some([x, y]);
        self.last = now;
        self.show_ghost(host);
        true
    }

    fn up(&mut self, now: f64, host: &mut dyn LandHost) {
        if self.at.is_none() {
            return;
        }
        // (What the pointer did since the last frame, first.)
        self.step(now, false, host);
        self.at = None;
        let e = self.editor.as_mut().expect("surveyed");
        let patch = e.end();
        host.ghost("");
        if let Some(id) = patch {
            if let Some(rect) = e.patch(id).map(|p| p.rect) {
                host.land_changed(&rect, true);
            }
            self.ended(id, host);
        }
    }

    /// One frame of the stroke: stamps up to where the pointer is now (or again where it rests).
    fn step(&mut self, now: f64, ghost: bool, host: &mut dyn LandHost) {
        let Some([x, y]) = self.at else { return };
        let dt = ((now - self.last) / 1000.0).clamp(0.0, 0.1);
        self.last = now;
        let Some([px, pz]) = host.pick(x, y) else {
            return;
        };
        let e = self.editor.as_mut().expect("surveyed");
        let brush = e.current().map_or_else(|| host.brush(), |s| s.brush);
        if let Some(rect) = e.move_to(px, pz, dt) {
            host.land_changed(&rect, false);
        }
        let c = cursor_of(&brush, px, pz, refuses(e, &brush, px, pz));
        self.cursor(Some(c), host);
        if ghost {
            self.show_ghost(host);
        }
    }

    fn show_ghost(&self, host: &mut dyn LandHost) {
        let Some(e) = &self.editor else { return };
        let Some(brush) = e.current().map(|s| s.brush) else {
            return;
        };
        if !matches!(brush.tool, LandTool::Peak | LandTool::Range) {
            return;
        }
        let path = match e.ghost((LAND_CELL * 2.0).max(js::round(brush.radius / 10.0))) {
            Some(g) => {
                let (cols, rows) = (e.land.cols, e.land.rows);
                // (Held off the built land as the mountain will be.)
                let free = |x: f64, z: f64| {
                    let i = js::round(x / LAND_CELL).clamp(0.0, cols - 1.0);
                    let j = js::round(z / LAND_CELL).clamp(0.0, rows - 1.0);
                    e.free_for(brush.tool, i, j)
                };
                let ground = |x: f64, z: f64| height_at(&e.land, x, z);
                let project = |x: f64, y: f64, z: f64| host.project(x, y, z);
                ghost_path(&ghost_lines(&g, &ground, &free), &project)
            }
            None => String::new(),
        };
        host.ghost(&path);
    }

    // ---- Undo, redo, reset ------------------------------------------------------------------------

    pub fn undo(&mut self, host: &mut dyn LandHost) {
        if self.sending.is_some() {
            return self.waiting.push(Then::Undo);
        }
        let Some(e) = self.editor.as_mut() else {
            return;
        };
        let Some(id) = e.undo() else { return };
        if let Some(rect) = e.patch(id).map(|p| p.rect) {
            host.land_changed(&rect, true);
        }
        let roads = self.bridges_to(id, false);
        self.send(id, Back::Redo, roads, host);
    }

    pub fn redo(&mut self, host: &mut dyn LandHost) {
        if self.sending.is_some() {
            return self.waiting.push(Then::Redo);
        }
        let Some(e) = self.editor.as_mut() else {
            return;
        };
        let Some(id) = e.redo() else { return };
        if let Some(rect) = e.patch(id).map(|p| p.rect) {
            host.land_changed(&rect, true);
        }
        let roads = self.bridges_to(id, true);
        self.send(id, Back::Undo, roads, host);
    }

    /// The editor's roads with patch `id`'s bridges as it made them (`after`) or as they were; the command's
    /// `meta.roads` for it (None if it made none).
    fn bridges_to(&mut self, id: u64, after: bool) -> Option<BTreeMap<u32, ShapeLandRoad>> {
        let changes = self.bridged.get(&id)?;
        let e = self.editor.as_mut()?;
        e.set_roads(with_bridges(e.roads(), changes, after));
        Some(bridges_meta(changes, after))
    }

    /// The land put back as it was surveyed (one more stroke: undone as one).
    pub fn reset(&mut self, host: &mut dyn LandHost) {
        if self.sending.is_some() {
            return self.waiting.push(Then::Reset);
        }
        let Some(e) = self.editor.as_mut() else {
            return;
        };
        if e.reset().is_none() {
            return;
        }
        // (The reset's patch is the last on the undo stack: undone, it hands back the patch that redoes it.)
        let Some(id) = e.undo().and_then(|_| e.redo()) else {
            return;
        };
        if let Some(rect) = e.patch(id).map(|p| p.rect) {
            host.land_changed(&rect, true);
        }
        self.send(id, Back::Drop, None, host);
    }

    // ---- Strokes ----------------------------------------------------------------------------------

    /// Before each frame of a stroke: in Living, it stops where one more frame would pass the funds.
    fn go_on(&mut self, host: &mut dyn LandHost) -> bool {
        if host.creative() {
            return true;
        }
        let e = self.editor.as_ref().expect("surveyed");
        let cost = host.prices().map_or(0.0, |p| e.running(&p));
        let stamps = e.current().map_or(0.0, |s| f64::from(s.stamps));
        self.set(host, |s| s.cost = cost);
        if !stops_at_funds(cost, stamps, host.funds(), false, STAMPS_AHEAD) {
            return true;
        }
        let (label, _) = cost_label(cost, false, f64::INFINITY, None);
        self.note = Some(format!("Out of money: the stroke stopped at {label}."));
        false
    }

    /// A stroke ended (it changed something): sent; refused, taken back.
    fn ended(&mut self, id: u64, host: &mut dyn LandHost) {
        host.left_drag_camera(true);
        self.set(host, |s| {
            s.stroking = false;
            s.cost = 0.0;
        });
        self.commit(id, host);
    }

    /// Sends a stroke the editor has ended (`id`: what `end` gave); refused, it is taken back once answered.
    pub fn commit(&mut self, id: u64, host: &mut dyn LandHost) {
        self.last_refusal = None;
        // Water across a road: the road bridged there, or the stroke refused (`land_bridges`).
        let e = self.editor.as_mut().expect("surveyed");
        let made = match &self.bridging {
            Some((plots, w, d)) if e.patch(id).is_some_and(|p| wet_changed(&e.land, p)) => {
                let wet = unrle(&e.water(None), (w * d) as usize);
                Some(bridges_or_why(e.roads(), plots, &wet, *w, *d))
            }
            _ => None,
        };
        if let Some(made) = made {
            match made {
                Err(why) => {
                    if let Some(rect) = e.undo().and_then(|b| e.patch(b)).map(|p| p.rect) {
                        host.land_changed(&rect, true);
                    }
                    e.drop_redo();
                    self.last_refusal = Some(why.clone());
                    host.refused(&why);
                    self.refresh(host);
                    return;
                }
                Ok((roads, changes)) if !changes.is_empty() => {
                    let meta = bridges_meta(&changes, true);
                    self.bridged.insert(id, changes);
                    e.set_roads(roads);
                    return self.send(id, Back::Drop, Some(meta), host);
                }
                Ok(_) => {}
            }
        }
        self.send(id, Back::Drop, None, host);
    }

    /// Sends the change patch `id` holds the old values of (a stroke, an undo, a redo) at its price; `answered`
    /// takes the simulation's answer.
    fn send(
        &mut self,
        id: u64,
        back: Back,
        roads: Option<BTreeMap<u32, ShapeLandRoad>>,
        host: &mut dyn LandHost,
    ) {
        let e = self.editor.as_ref().expect("surveyed");
        let Some(patch) = e.patch(id) else { return };
        let cost = match host.prices() {
            Some(p) if !host.creative() => e.cost(id, &p),
            _ => 0.0,
        };
        // (A stroke that bridged a road sends the water with its decks dry, whether or not the rest changed.)
        let water = wet_changed(&e.land, patch) || roads.is_some();
        let whole = !self.whole;
        let mut command = land_command(Change {
            land: &e.land,
            patch,
            whole,
            household: host.household(),
            cost,
            zones: (patch.cover.is_some() || water).then(|| e.zones_of(None)),
            water: water.then(|| e.water(None)),
        });
        command.meta.roads = roads;
        self.sending = Some((back, whole, id));
        self.sent += 1;
        self.set(host, |s| s.busy = true);
        self.refresh(host);
        host.shape_land(command);
    }

    /// The simulation's answer to the command on its way: taken (`Ok`), or refused with why (taken back here).
    pub fn answered(&mut self, answer: Result<(), String>, host: &mut dyn LandHost) {
        let Some((back, whole, id)) = self.sending.take() else {
            return;
        };
        match answer {
            Ok(()) => self.whole |= whole,
            Err(why) => {
                // (The roads' bridges put back with the land: as they were before a stroke or a redo, after an undo.)
                self.bridges_to(id, back == Back::Redo);
                let e = self.editor.as_mut().expect("surveyed");
                let put = match back {
                    Back::Redo => e.redo(),
                    Back::Undo | Back::Drop => e.undo(),
                };
                if back == Back::Drop {
                    e.drop_redo();
                }
                if let Some(rect) = put.and_then(|b| e.patch(b)).map(|p| p.rect) {
                    host.land_changed(&rect, true);
                }
                let why = refusal(&why);
                self.last_refusal = Some(why.clone());
                host.refused(&why);
            }
        }
        self.set(host, |s| s.busy = false);
        self.refresh(host);
        if !self.waiting.is_empty() {
            match self.waiting.remove(0) {
                Then::Undo => self.undo(host),
                Then::Redo => self.redo(host),
                Then::Reset => self.reset(host),
            }
        }
    }

    /// The palette's buttons and hint from the editor.
    fn refresh(&mut self, host: &mut dyn LandHost) {
        let Some(e) = &self.editor else { return };
        let c = e.changed();
        let (can_undo, can_redo) = (e.can_undo(), e.can_redo());
        let hint = self.note.clone().or_else(|| e.hint.clone());
        self.set(host, |s| {
            (s.can_undo, s.can_redo) = (can_undo, can_redo);
            s.changed = c.heights || c.water || c.cover;
            s.hint = hint;
        });
    }

    fn set(&mut self, host: &mut dyn LandHost, change: impl FnOnce(&mut LandState)) {
        let mut next = self.state.clone();
        change(&mut next);
        if next != self.state {
            self.state = next;
            host.changed(&self.state);
        }
    }
}

/// Whether `brush` would do nothing with the pointer at (`x`, `z`): built land, or water where water may not go,
/// where it works (a point brush's grid point).
fn refuses(e: &LandEditor, brush: &Brush, x: f64, z: f64) -> bool {
    let [ax, az] = aim_of(brush, x, z);
    e.refuses(brush.tool, ax, az)
}

#[cfg(test)]
mod tests {
    use super::*;
    use client_base::protocol_command::merge_shape_land;
    use client_base::protocol_town::{WorldMeta, ZoneKind};
    use client_worldgen::land::{blank_land, decode_land};
    use client_worldgen::land_masks::unrle;

    const PRICES: LandPrices = LandPrices {
        earth: 3.0,
        mountain: 0.02,
        water: 2.0,
        woods: 6.0,
        meadow: 1.0,
        fields: 2.0,
        clear: 1.5,
    };
    /// A 256 m world: 128 × 128 samples, 2 × 2 tiles; a lot in its corner.
    const W: f64 = 256.0;
    const DT: f64 = 1.0 / 60.0;

    type Refuse = Box<dyn Fn(&ShapeLandCommand) -> Option<String>>;

    /// The stand-in renderer and simulation (`landMode.test.ts` `setup`).
    #[derive(Default)]
    struct Host {
        creative: bool,
        refuse: Option<Refuse>,
        sent: Vec<ShapeLandCommand>,
        told: Vec<String>,
        state: Option<LandState>,
        surveys: u32,
        set_land: u32,
        funds: f64,
        answer: Option<Result<(), String>>,
    }

    impl LandHost for Host {
        fn survey(&mut self) {
            self.surveys += 1;
        }
        fn shape_land(&mut self, c: ShapeLandCommand) {
            if let Some(why) = self.refuse.as_ref().and_then(|r| r(&c)) {
                self.answer = Some(Err(why));
                return;
            }
            self.funds -= c.cost;
            self.sent.push(c);
            self.answer = Some(Ok(()));
        }
        fn household(&self) -> f64 {
            0.0
        }
        fn prices(&self) -> Option<LandPrices> {
            Some(PRICES)
        }
        fn creative(&self) -> bool {
            self.creative
        }
        fn funds(&self) -> f64 {
            self.funds
        }
        fn brush(&self) -> Brush {
            brush(LandTool::Raise, 10.0, 0.5)
        }
        fn changed(&mut self, s: &LandState) {
            self.state = Some(s.clone());
        }
        fn refused(&mut self, why: &str) {
            self.told.push(why.into());
        }
        fn pick(&self, _: f64, _: f64) -> Option<[f64; 2]> {
            None
        }
        fn land_changed(&mut self, _: &LandRect, _: bool) {}
        fn cursor(&mut self, _: Option<LandCursor>) {}
        fn project(&self, _: f64, _: f64, _: f64) -> Option<[f64; 2]> {
            None
        }
        fn set_land(&mut self, _: &Land) {
            self.set_land += 1;
        }
    }

    fn brush(tool: LandTool, radius: f64, strength: f64) -> Brush {
        Brush {
            tool,
            radius,
            strength,
            height: None,
        }
    }

    fn land() -> Land {
        let mut land = blank_land(W, W, "drawn");
        let cols = land.cols as usize;
        for (k, h) in land.h.iter_mut().enumerate() {
            *h = 100 + (k % cols) as i16;
        }
        land
    }

    /// The tab made ready over the land, its world's meta holding the land already or not.
    fn setup(host: Host, has_land: bool) -> (LandMode, Host) {
        let (mut mode, mut host) = (
            LandMode::default(),
            Host {
                funds: 100_000.0,
                ..host
            },
        );
        assert!(mode.ready(&mut host).is_none());
        let built = BuiltLand {
            width: W,
            depth: W,
            plots: vec![[0.0, 0.0, 30.0, 30.0]],
            roads: Vec::new(),
        };
        mode.surveyed(
            land(),
            (vec![W * W, 0.0], W, W),
            built,
            Vec::new(),
            has_land,
            None,
            &mut host,
        );
        (mode, host)
    }

    /// The simulation's answer delivered (the TS's `await`).
    fn settle(mode: &mut LandMode, host: &mut Host) {
        while let Some(a) = host.answer.take() {
            mode.answered(a, host);
        }
    }

    fn hold(x: f64, z: f64, n: usize) -> Vec<[f64; 2]> {
        vec![[x, z]; n]
    }

    fn stroke(mode: &mut LandMode, host: &mut Host, b: Brush, points: &[[f64; 2]]) -> u64 {
        let id = mode.current().unwrap().stroke(b, points, DT).unwrap();
        mode.commit(id, host);
        settle(mode, host);
        id
    }

    #[test]
    fn surveyed_once_the_renderer_draws_from_the_land_the_editor_shapes() {
        let (mut mode, mut host) = setup(Host::default(), false);
        assert!(mode.ready(&mut host).is_some());
        assert!(mode.ready(&mut host).is_some());
        assert_eq!(host.surveys, 1);
        assert_eq!(host.set_land, 1);
        assert!(host.state.as_ref().unwrap().ready);
    }

    #[test]
    fn the_first_stroke_sends_the_whole_land_and_its_header_the_next_only_its_tiles_merged_they_are_the_land()
     {
        let (mut mode, mut host) = setup(Host::default(), false);
        stroke(
            &mut mode,
            &mut host,
            brush(LandTool::Raise, 10.0, 0.5),
            &hold(200.0, 200.0, 30),
        );
        let a = &host.sent[0];
        let l = a.meta.land.as_ref().unwrap();
        assert_eq!(l.cols, Some(128.0));
        assert_eq!(l.h.as_ref().unwrap().len(), 4);
        assert!(a.cost > 0.0);
        assert!(a.water.is_none());
        assert!(a.meta.zones.is_none());
        let id = stroke(
            &mut mode,
            &mut host,
            brush(LandTool::Lower, 6.0, 0.5),
            &hold(120.0, 20.0, 10),
        );
        let b = &host.sent[1];
        let l = b.meta.land.as_ref().unwrap();
        assert_eq!(l.cols, None);
        let rect = mode.current().unwrap().patch(id).unwrap().rect;
        let keys: Vec<usize> = l.h.as_ref().unwrap().keys().map(|k| *k as usize).collect();
        assert_eq!(keys, tiles_of(&rect, 128.0));
        let mut meta: Option<WorldMeta> = Some(serde_json::from_str(r#"{"zones":[]}"#).unwrap());
        for c in &host.sent {
            meta = merge_shape_land(meta.as_ref(), &c.meta);
        }
        let back = decode_land(meta.unwrap().land.as_ref().unwrap());
        assert_eq!(back.h, mode.current().unwrap().land.h);
        assert!(host.state.as_ref().unwrap().can_undo);
    }

    #[test]
    fn a_world_that_has_its_land_already_gets_only_the_tiles_from_the_first_stroke_on() {
        let (mut mode, mut host) = setup(Host::default(), true);
        stroke(
            &mut mode,
            &mut host,
            brush(LandTool::Raise, 10.0, 0.5),
            &hold(100.0, 40.0, 10),
        );
        let l = host.sent[0].meta.land.as_ref().unwrap();
        assert_eq!(l.cols, None);
        assert_eq!(l.h.as_ref().unwrap().keys().collect::<Vec<_>>(), [&0]);
    }

    #[test]
    fn a_pond_sends_the_water_mask_and_the_zones_undo_refunds_what_it_cost() {
        let (mut mode, mut host) = setup(Host::default(), false);
        let e = mode.current().unwrap();
        let id = e
            .stroke(brush(LandTool::Lake, 12.0, 0.5), &hold(180.0, 180.0, 4), DT)
            .unwrap();
        assert!(wet_changed(&e.land, e.patch(id).unwrap()));
        mode.commit(id, &mut host);
        settle(&mut mode, &mut host);
        let c = host.sent[0].clone();
        let w = W as usize;
        let mask = unrle(c.water.as_ref().unwrap(), w * w);
        assert_eq!(mask.len(), w * w);
        assert_eq!(mask[180 * w + 180], 1);
        assert_eq!(mask[10 * w + 10], 0);
        assert!(
            c.meta
                .zones
                .as_ref()
                .unwrap()
                .iter()
                .any(|z| z.kind == ZoneKind::Water)
        );
        assert!(c.cost > 0.0);
        let paid = host.funds;
        mode.undo(&mut host);
        settle(&mut mode, &mut host);
        let u = &host.sent[1];
        assert_eq!(u.cost, -c.cost);
        assert_eq!(unrle(u.water.as_ref().unwrap(), w * w)[180 * w + 180], 0);
        assert_eq!(host.funds, paid + c.cost);
        mode.redo(&mut host);
        settle(&mut mode, &mut host);
        assert_eq!(host.sent[2].cost, c.cost);
    }

    #[test]
    fn painted_woods_send_the_cover_and_the_zones_not_the_water() {
        let (mut mode, mut host) = setup(Host::default(), false);
        let e = mode.current().unwrap();
        let id = e
            .stroke(
                brush(LandTool::Woods, 16.0, 1.0),
                &[[150.0, 150.0], [170.0, 150.0]],
                DT,
            )
            .unwrap();
        assert!(!wet_changed(&e.land, e.patch(id).unwrap()));
        mode.commit(id, &mut host);
        settle(&mut mode, &mut host);
        let c = &host.sent[0];
        let cover = rle(&mode.current().unwrap().land.cover);
        assert_eq!(c.meta.land.as_ref().unwrap().cover.as_ref(), Some(&cover));
        assert!(
            c.meta
                .zones
                .as_ref()
                .unwrap()
                .iter()
                .any(|z| z.kind == ZoneKind::Woods)
        );
        assert!(c.water.is_none());
    }

    #[test]
    fn free_in_creative() {
        let creative = Host {
            creative: true,
            ..Host::default()
        };
        let (mut mode, mut host) = setup(creative, false);
        stroke(
            &mut mode,
            &mut host,
            brush(LandTool::Raise, 10.0, 0.5),
            &hold(200.0, 200.0, 30),
        );
        assert_eq!(host.sent[0].cost, 0.0);
    }

    #[test]
    fn refused_the_stroke_taken_back_byte_for_byte_nothing_to_redo_the_reason_told() {
        let poor = Host {
            refuse: Some(Box::new(|c: &ShapeLandCommand| {
                (c.cost > 0.0).then(|| {
                    format!(
                        "not enough money: shaping the land costs ${}",
                        js::number_to_string(c.cost)
                    )
                })
            })),
            ..Host::default()
        };
        let (mut mode, mut host) = setup(poor, false);
        let before = mode.current().unwrap().land.h.clone();
        stroke(
            &mut mode,
            &mut host,
            brush(LandTool::Raise, 10.0, 0.5),
            &hold(200.0, 200.0, 30),
        );
        assert!(host.sent.is_empty());
        let e = mode.current().unwrap();
        assert_eq!(e.land.h, before);
        assert!(!(e.can_undo() || e.can_redo()));
        let told = &host.told[0];
        let amount = told
            .strip_prefix("Not enough money: that would cost $")
            .and_then(|t| t.strip_suffix('.'))
            .unwrap();
        assert!(
            !amount.is_empty() && amount.chars().all(|c| c.is_ascii_digit() || c == ','),
            "{told}"
        );
    }

    #[test]
    fn a_refused_undo_puts_the_stroke_back() {
        let refuse_undo = std::rc::Rc::new(std::cell::Cell::new(false));
        let r = refuse_undo.clone();
        let host = Host {
            refuse: Some(Box::new(move |c: &ShapeLandCommand| {
                (r.get() && c.cost < 0.0)
                    .then(|| "water can't go where Ada is standing".to_string())
            })),
            ..Host::default()
        };
        let (mut mode, mut host) = setup(host, false);
        stroke(
            &mut mode,
            &mut host,
            brush(LandTool::Raise, 10.0, 0.5),
            &hold(200.0, 200.0, 30),
        );
        let after = mode.current().unwrap().land.h.clone();
        refuse_undo.set(true);
        mode.undo(&mut host);
        settle(&mut mode, &mut host);
        let e = mode.current().unwrap();
        assert_eq!(e.land.h, after);
        assert!(e.can_undo());
        assert!(!e.can_redo());
        assert_eq!(host.told[0], "Water can't go where Ada is standing.");
    }

    #[test]
    fn the_command_has_only_the_tiles_the_change_reaches_the_cover_when_it_changed() {
        let land = blank_land(W, W, "drawn");
        let rect = LandRect {
            i0: 70.0,
            j0: 10.0,
            i1: 80.0,
            j1: 20.0,
        };
        let patch = LandPatch {
            rect,
            h: Some(vec![0; 100]),
            wl: Some(vec![0; 100]),
            flow: None,
            cover: None,
        };
        let change = |patch: &LandPatch, household: f64, cost: f64| {
            land_command(Change {
                land: &land,
                patch,
                whole: false,
                household,
                cost,
                zones: None,
                water: None,
            })
        };
        let c = change(&patch, 3.0, 12.0);
        assert_eq!((c.household, c.cost), (3.0, 12.0));
        let l = c.meta.land.unwrap();
        assert_eq!(l.h.unwrap().keys().collect::<Vec<_>>(), [&1]);
        assert!(l.cover.is_none());
        let painted = LandPatch {
            rect,
            h: None,
            wl: None,
            flow: None,
            cover: Some(client_worldgen::land::CoverPatch {
                rect: LandRect {
                    i0: 35.0,
                    j0: 5.0,
                    i1: 40.0,
                    j1: 10.0,
                },
                data: vec![0; 25],
            }),
        };
        let c = change(&painted, 0.0, 0.0);
        assert_eq!(
            c.meta.land.unwrap().cover,
            Some(vec![land.cover.len() as f64, 0.0])
        );
    }

    #[test]
    fn a_rivers_way_goes_with_its_tiles_where_it_was_laid_or_taken_away_and_not_otherwise() {
        let mut land = blank_land(W, W, "drawn");
        land.flow = Some(vec![0; (land.cols * land.rows) as usize]);
        let rect = LandRect {
            i0: 70.0,
            j0: 10.0,
            i1: 80.0,
            j1: 20.0,
        };
        let patch = || LandPatch {
            rect,
            h: Some(vec![0; 100]),
            wl: Some(vec![0; 100]),
            flow: Some(vec![0; 100]),
            cover: None,
        };
        let flow_of = |land: &Land, patch: &LandPatch| {
            land_command(Change {
                land,
                patch,
                whole: false,
                household: 0.0,
                cost: 0.0,
                zones: None,
                water: None,
            })
            .meta
            .land
            .unwrap()
            .flow
        };
        // Still before and after: no flow sent (a world's meta gains none for an earth stroke).
        assert_eq!(flow_of(&land, &patch()), None);
        // Laid now: the tile's way.
        let cols = land.cols as usize;
        land.flow.as_mut().unwrap()[15 * cols + 75] = 9;
        let laid = flow_of(&land, &patch()).unwrap();
        assert_eq!(laid.keys().collect::<Vec<_>>(), [&1]);
        assert_ne!(laid[&1], "");
        // Taken away (it was there before the change): the tile sent still.
        land.flow.as_mut().unwrap()[15 * cols + 75] = 0;
        let mut before = patch();
        before.flow.as_mut().unwrap()[55] = 9;
        assert_eq!(
            flow_of(&land, &before),
            Some(BTreeMap::from([(1, String::new())]))
        );
    }

    #[test]
    fn the_simulations_reasons_as_the_player_reads_them() {
        assert_eq!(
            refusal("not enough money: shaping the land costs $12345"),
            "Not enough money: that would cost $12,345."
        );
        assert_eq!(
            refusal("water can't go on a lot (Home)"),
            "Water can't go on a lot (Home)."
        );
        assert_eq!(
            refusal("Error: water can't go across a road"),
            "Water can't go across a road."
        );
    }
}
