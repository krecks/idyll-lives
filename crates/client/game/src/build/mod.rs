//! Buy and Build mode's input (`game/buildmode.ts`, G-11): placing and moving things on the home lot (Buy), and
//! drawing walls and rooms and putting doors and windows into them (Build). The simulation is the authority (it
//! re-checks every edit and reports problems as errors); this module only works out previews and sends commands.
//!
//! Walls, Room, Fence and Remove work by press on a corner → drag → release (with a live preview and its cost); a
//! press and release without moving sets the start corner instead and the next click finishes (click-then-click).
//! Dragging at about 45° draws a diagonal run; the Room tool draws the four walls of the rectangle. The Paint tool
//! covers the wall face on the pointer's side (Shift: the room's), the Floor tool the tile under it (a drag: the
//! rectangle; Shift: the room). Doors and windows are picked and resized by their arrows; Move carries a room.
//!
//! What the TS wrote into the renderer (`setEdgePreview`, `setPlacementGhost`...) is `BuildPreview`, a value the
//! lot view reads when its `rev` moves; what it wrote into the `game` store is written into `Game::build`.

mod buy;
mod feedback;
mod openings;
mod site;
#[cfg(test)]
mod tests;
mod walls;

pub use feedback::{added_objects, edit_feedback, live_added, place_effect};

use crate::bridge::World;
use crate::session::parts::{BuildMode, Edited, Picked};
use crate::session::{Effect, Seen};
use crate::state::{BuildTab, BuildTool, Game, GameMode};
use client_base::content_index::Content;
use client_base::protocol_build::{
    Axis, DiagonalAxis, DoorOrWindow, EdgeAxis, EdgeEdit, EdgeKind, FenceKind, ObjectPlacement,
    OpeningKind,
};
use client_base::protocol_command::Command;
use client_base::protocol_town::{LotsAndFlats, PlotInfo, flat_of};
use client_base::render_types::{
    BuildEffect, EdgeAxis as PreviewAxis, EdgePreview, EdgePreviewKind, GaragePreview,
    PaintPreviewFace, PlacementGhost, PorchPreview, ResizeHandle, ViewRect,
};
use client_base::storeys::{StoreyLayout, ground_depth, storey_row};
use client_worldgen::surfaces as surf;
use std::collections::HashMap;
use std::rc::Rc;

/// A ground point (x, z in lot tiles).
pub type Point = [f64; 2];

/// An edge's key (`h:x:z` / `v:x:z` / `dp:x:z` / `dn:x:z` in the TS).
type Key = (u8, i32, i32);

fn key(axis: EdgeAxis, x: f64, z: f64) -> Key {
    let a = match axis {
        EdgeAxis::H => 0,
        EdgeAxis::V => 1,
        EdgeAxis::Dp => 2,
        EdgeAxis::Dn => 3,
    };
    (a, x as i32, z as i32)
}

fn axis_of(k: u8) -> EdgeAxis {
    [EdgeAxis::H, EdgeAxis::V, EdgeAxis::Dp, EdgeAxis::Dn][k as usize]
}

fn is_diagonal(axis: EdgeAxis) -> bool {
    matches!(axis, EdgeAxis::Dp | EdgeAxis::Dn)
}

/// An edge without what goes on it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Edge {
    pub axis: EdgeAxis,
    pub x: f64,
    pub z: f64,
}

impl Edge {
    fn edit(self, kind: EdgeKind) -> EdgeEdit {
        EdgeEdit {
            axis: self.axis,
            x: self.x,
            z: self.z,
            kind,
            cover: None,
            form: None,
            style: None,
            sill: None,
            head: None,
        }
    }
}

fn edge_of(e: &EdgeEdit) -> Edge {
    Edge {
        axis: e.axis,
        x: e.x,
        z: e.z,
    }
}

/// A wall's look as the structure sends it (doors and windows resized: sill and top, centimetres).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Look {
    faces: Option<[f64; 2]>,
    form: Option<f64>,
    style: Option<f64>,
    sill: Option<f64>,
    head: Option<f64>,
}

/// What stands on each edge, in the order the TS `Map` had them (walls, openings, fences, diagonals).
#[derive(Default)]
struct Edges {
    at: HashMap<Key, usize>,
    list: Vec<(Key, EdgeKind)>,
}

impl Edges {
    fn set(&mut self, k: Key, v: EdgeKind) {
        match self.at.get(&k) {
            Some(&i) => self.list[i].1 = v,
            None => {
                self.at.insert(k, self.list.len());
                self.list.push((k, v));
            }
        }
    }
    fn get(&self, k: &Key) -> Option<EdgeKind> {
        self.at.get(k).map(|&i| self.list[i].1)
    }
}

/// The home lot's rectangle on the storey in view (`home()`), and its lot's entry.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Home {
    pub x: f64,
    pub z: f64,
    pub w: f64,
    pub d: f64,
    pub entry: Option<[f64; 2]>,
}

impl Home {
    fn on(&self, x: f64, z: f64) -> bool {
        x >= self.x && z >= self.z && x < self.x + self.w && z < self.z + self.d
    }
}

/// What the TS gave the renderer, as a value the lot view reads (`rev` goes up with every change).
#[derive(Debug, Default, Clone, PartialEq)]
pub struct BuildPreview {
    pub ghost: Option<PlacementGhost>,
    pub edges: Vec<EdgePreview>,
    pub edges_valid: bool,
    /// The faces to paint and the covering (0: the automatic look).
    pub paint: Option<(Vec<PaintPreviewFace>, f64)>,
    /// The tiles to cover and the covering (0: the automatic look, or a room carried).
    pub floor: Option<(Vec<[f64; 2]>, f64)>,
    pub garage: Option<GaragePreview>,
    pub porch: Option<PorchPreview>,
    /// The arrows shown, and the hot one.
    pub handles: Option<(Vec<ResizeHandle>, Option<String>)>,
    pub grid: Option<ViewRect>,
    /// A thing put down elsewhere stays hidden where it stood until the world that moves it (`setHeldObject(null,
    /// true)`): its id.
    pub keep_hidden: Option<f64>,
    /// A left drag turns the camera (off while drawing).
    pub left_drag: bool,
    /// Effects to play, taken by the lot view.
    pub effects: Vec<BuildEffect>,
    pub rev: u64,
}

fn put<T: PartialEq>(rev: &mut u64, slot: &mut T, value: T) {
    if *slot != value {
        *slot = value;
        *rev += 1;
    }
}

/// A Content seen as `surfaces.ts` sees it.
struct Shapes<'a>(&'a Content);

impl surf::Shapes for Shapes<'_> {
    fn object(&self, id: &str) -> Option<std::borrow::Cow<'_, surf::Shape>> {
        self.0
            .object(id)
            .map(|o| std::borrow::Cow::Owned(surf::Shape::from(o)))
    }
    fn radius(&self, def: Option<&surf::Shape>) -> f64 {
        0.02f64.max(0.45f64.min(def.and_then(|d| d.radius).unwrap_or(0.12)))
    }
}

fn placed(o: &ObjectPlacement) -> surf::Placed {
    surf::Placed {
        id: Some(o.id),
        def: o.def.clone(),
        x: o.x,
        z: o.z,
        rot: o.rot,
        turn: o.turn,
        offset: o.offset,
        w: Some(o.w),
        d: Some(o.d),
        size: o.size,
        tall: o.tall,
    }
}

/// Build and Buy (`BuildBuyInput`).
pub struct BuildBuy {
    content: Rc<Content>,
    edges: Edges,
    /// Direction of the diagonal across each tile.
    diagonals: HashMap<(i32, i32), EdgeAxis>,
    looks: HashMap<Key, Look>,
    /// Room of each tile, and of each half of a split tile.
    rooms: Rc<Vec<u16>>,
    halves: HashMap<(i32, i32), [f64; 2]>,
    width: f64,
    /// Paint tool: faces collected by the drag in progress.
    painting: Option<Vec<walls::PaintFace>>,
    /// Floor coverings laid, and the Floor tool's drag start tile.
    floors: HashMap<(i32, i32), f64>,
    floor_start: Option<Point>,
    shift: bool,
    /// Alt (Option) held: a click picks up a look (the eyedropper).
    alt: bool,
    last_hover: Option<Point>,
    /// A wall/remove press is held, it started a new run, Esc or a right-click dropped it.
    pressed: bool,
    fresh: bool,
    dropped: bool,
    last_ground: Option<Point>,
    /// Move room: the room carried (its tiles), and the tile it was picked up by.
    carrying: Option<(Vec<Point>, Point)>,
    /// Buy: an owned thing picked up is carried by the point it was clicked at (id, dx, dz from its middle).
    grab: Option<(f64, f64, f64)>,
    /// What the shown arrows were made from: `Some("")` none, None redraw next time.
    handles_key: Option<String>,
    hot_handle: Option<String>,
    /// The arrow under the pointer as last seen (`handleAt`), and the pointer's last ray (`pickPlane`, `pickOnWall`).
    handle_under: Option<String>,
    ray: Option<([f64; 3], [f64; 3])>,
    opening_sel: Option<openings::OpeningRun>,
    opening_drag: Option<openings::OpeningDrag>,
    storey_depth: f64,
    layout: StoreyLayout,
    world: Option<World>,
    /// The world's lists the maps were made from.
    lot_refs: Option<[usize; 6]>,
    /// The home's driveway and the garage at its end, as last worked out, and from what.
    drive: Option<(DriveKey, Option<site::Drive>)>,
    /// Stairs picked on another storey take the view there (`showStorey`): asked of the session.
    storey_ask: Option<f64>,
    pub preview: BuildPreview,
}

type DriveKey = (usize, usize, usize, usize, f64);

fn rc_id<T>(rc: &Rc<T>) -> usize {
    Rc::as_ptr(rc) as *const u8 as usize
}

fn opt_id<T>(rc: &Option<Rc<T>>) -> usize {
    rc.as_ref().map_or(0, rc_id)
}

impl BuildBuy {
    pub fn new(content: Rc<Content>) -> BuildBuy {
        BuildBuy {
            content,
            edges: Edges::default(),
            diagonals: HashMap::new(),
            looks: HashMap::new(),
            rooms: Rc::default(),
            halves: HashMap::new(),
            width: 0.0,
            painting: None,
            floors: HashMap::new(),
            floor_start: None,
            shift: false,
            alt: false,
            last_hover: None,
            pressed: false,
            fresh: false,
            dropped: false,
            last_ground: None,
            carrying: None,
            grab: None,
            handles_key: Some(String::new()),
            hot_handle: None,
            handle_under: None,
            ray: None,
            opening_sel: None,
            opening_drag: None,
            storey_depth: 0.0,
            layout: StoreyLayout::default(),
            world: None,
            lot_refs: None,
            drive: None,
            storey_ask: None,
            preview: BuildPreview {
                left_drag: true,
                edges_valid: true,
                ..Default::default()
            },
        }
    }

    // ---- What the renderer is told -----------------------------------------------------

    fn set_ghost(&mut self, g: Option<PlacementGhost>) {
        put(&mut self.preview.rev, &mut self.preview.ghost, g);
    }

    fn set_edges(&mut self, edges: &[EdgeEdit], valid: bool) {
        let list: Vec<EdgePreview> = edges.iter().map(preview_edge).collect();
        let p = &mut self.preview;
        put(&mut p.rev, &mut p.edges, list);
        put(&mut p.rev, &mut p.edges_valid, valid);
    }

    fn set_paint(&mut self, v: Option<(Vec<PaintPreviewFace>, f64)>) {
        put(&mut self.preview.rev, &mut self.preview.paint, v);
    }

    fn set_floor(&mut self, v: Option<(Vec<[f64; 2]>, f64)>) {
        put(&mut self.preview.rev, &mut self.preview.floor, v);
    }

    fn set_garage(&mut self, v: Option<GaragePreview>) {
        put(&mut self.preview.rev, &mut self.preview.garage, v);
    }

    fn set_porch(&mut self, v: Option<PorchPreview>) {
        put(&mut self.preview.rev, &mut self.preview.porch, v);
    }

    fn set_handles(&mut self, v: Option<(Vec<ResizeHandle>, Option<String>)>) {
        put(&mut self.preview.rev, &mut self.preview.handles, v);
    }

    fn set_left_drag(&mut self, on: bool) {
        put(&mut self.preview.rev, &mut self.preview.left_drag, on);
    }

    fn keep_hidden(&mut self, id: Option<f64>) {
        put(&mut self.preview.rev, &mut self.preview.keep_hidden, id);
    }

    // ---- The lot -----------------------------------------------------------------------

    fn look_of(&self, e: Edge) -> Look {
        self.looks
            .get(&key(e.axis, e.x, e.z))
            .copied()
            .unwrap_or_default()
    }

    fn edge_state(&self, e: Edge) -> EdgeKind {
        self.edges
            .get(&key(e.axis, e.x, e.z))
            .unwrap_or(EdgeKind::Open)
    }

    fn diagonal_at(&self, x: f64, z: f64) -> Option<EdgeAxis> {
        self.diagonals.get(&(x as i32, z as i32)).copied()
    }

    /// The player's home plot, where everything in Build mode happens: on the storey in view, in its rows of the
    /// lot. A flat is its rectangle on its own storey, and nothing on another.
    pub fn home(&self, game: &Game) -> Option<Home> {
        let plot = game.people.home_plot()?;
        let place = &game.place;
        let lots = LotsAndFlats {
            plots: &place.plots,
            flats: Some(&place.flats),
        };
        if let Some(flat) = flat_of(&lots, plot) {
            if place.storey != flat.storey {
                return None;
            }
            let lot = place.plots.get(flat.of as usize);
            return Some(Home {
                x: flat.x,
                z: flat.z + storey_row(&self.layout, flat.storey),
                w: flat.w,
                d: flat.d,
                entry: lot.and_then(|l| l.entry),
            });
        }
        let p: &PlotInfo = place.plots.get(plot as usize)?;
        let shift = if place.storey != 0.0 {
            storey_row(&self.layout, place.storey)
        } else {
            0.0
        };
        Some(Home {
            x: p.x,
            z: p.z + shift,
            w: p.w,
            d: p.d,
            entry: p.entry,
        })
    }

    fn home_flat(&self, game: &Game) -> bool {
        let Some(plot) = game.people.home_plot() else {
            return false;
        };
        let lots = LotsAndFlats {
            plots: &game.place.plots,
            flats: Some(&game.place.flats),
        };
        flat_of(&lots, plot).is_some()
    }

    fn indoors(&self, tx: f64, tz: f64) -> bool {
        self.room_index(tx, tz).is_some_and(|r| r != 0)
    }

    /// The room of tile (x, z) as the TS's `rooms[z * width + x]` reads it (None: past the list).
    fn room_index(&self, tx: f64, tz: f64) -> Option<u16> {
        let i = tz * self.width + tx;
        (i >= 0.0 && i.fract() == 0.0)
            .then(|| self.rooms.get(i as usize).copied())
            .flatten()
    }

    // ---- The tools ---------------------------------------------------------------------

    fn building(game: &Game) -> bool {
        game.live.mode == GameMode::Build && game.build.build_tab == BuildTab::Build
    }

    fn tool(game: &Game, tool: BuildTool) -> bool {
        Self::building(game) && game.build.build_tool == tool
    }

    /// The next click picks up a look (E, or Alt held) instead of building or placing.
    fn picking_now(&self, game: &Game) -> bool {
        game.live.mode == GameMode::Build && (game.build.eyedropper || self.alt)
    }

    fn clear(&mut self, game: &mut Game) {
        self.set_ghost(None);
        self.set_edges(&[], true);
        self.set_paint(None);
        self.set_floor(None);
        self.set_garage(None);
        self.set_porch(None);
        let b = &game.build;
        if b.build_cost == 0.0
            && b.paint_faces == 0.0
            && b.floor_tiles == 0.0
            && !b.build_wall_up
            && b.build_edges == 0.0
            && b.build_valid
            && b.build_why.is_none()
            && b.build_room.is_none()
            && b.place_valid
            && b.place_hint.is_none()
            && b.garage_hover.is_none()
            && b.porch_hover.is_none()
        {
            return;
        }
        let b = &mut *game.build;
        b.build_cost = 0.0;
        b.paint_faces = 0.0;
        b.floor_tiles = 0.0;
        b.build_wall_up = false;
        b.build_edges = 0.0;
        b.build_valid = true;
        b.build_why = None;
        b.build_room = None;
        b.place_valid = true;
        b.place_hint = None;
        b.garage_hover = None;
        b.porch_hover = None;
    }

    fn sync(&mut self, game: &Game) {
        if Self::opening_tool(game) || self.opening_drag.is_some() {
            return self.sync_opening_handles();
        }
        if self.handles_key.as_deref() == Some("") {
            return;
        }
        self.handles_key = Some(String::new());
        self.set_handles(None);
    }

    fn hover_at(&mut self, ground: Option<Point>, object: Option<f64>, game: &mut Game) {
        if self.opening_drag.is_some() {
            if ground.is_some() {
                self.last_hover = ground;
            }
            return self.hover_opening(game);
        }
        // The arrow under the pointer lights up.
        let picked = Self::opening_tool(game) && self.opening_sel.is_some();
        let hot = if picked {
            self.handle_under.clone()
        } else {
            None
        };
        if hot != self.hot_handle {
            self.hot_handle = hot;
            self.handles_key = None;
            self.sync(game);
        }
        if self.picking_now(game) {
            self.clear(game);
            let hint = self.pick_label(ground, object, game);
            if game.build.pick_hint.as_deref() != Some(hint.as_str()) {
                game.build.pick_hint = Some(hint);
            }
            return;
        }
        if game.build.pick_hint.is_some() {
            game.build.pick_hint = None;
        }
        // While drawing, keep the last preview when the pointer strays off the lot.
        if ground.is_none() && self.pressed {
            return;
        }
        self.last_hover = ground;
        let Some(ground) = ground else {
            return self.clear(game);
        };
        if self.pressed {
            self.last_ground = Some(ground);
        }
        if Self::tool(game, BuildTool::Garage) {
            self.hover_garage(ground, game);
        } else if Self::tool(game, BuildTool::Porch) {
            self.hover_porch(ground, game);
        } else if Self::tool(game, BuildTool::Stairs) || game.furnishing() {
            self.hover_buy(ground, game);
        } else if Self::building(game) {
            self.hover_build(ground, game);
        }
    }

    /// The eyedropper: what's under the pointer, as something to build or buy again (`apply`: the look is taken).
    fn pick_at(
        &mut self,
        ground: Option<Point>,
        object: Option<f64>,
        game: &mut Game,
        apply: bool,
    ) -> Option<Picked> {
        let content = self.content.clone();
        let obj = object.and_then(|id| game.place.objects.iter().find(|o| o.id == id).cloned());
        let def = obj.as_ref().and_then(|o| content.object(&o.def));
        if obj.is_some() && def.is_some_and(|d| d.stairs.unwrap_or(false)) {
            return Some(Picked::Tool(BuildTool::Stairs));
        }
        if let (Some(obj), Some(def)) = (&obj, def)
            && def.price.is_some()
        {
            let shapes = Shapes(&content);
            return Some(Picked::Thing(crate::state::Placing {
                def: obj.def.clone(),
                colors: obj.colors.clone(),
                rot: obj.rot,
                turn: obj.turn.unwrap_or(0.0),
                object_id: None,
                size: Some(surf::own_size(&shapes, &placed(obj))),
                tall: Some(obj.tall.unwrap_or(0.0)),
            }));
        }
        let ground = ground?;
        let e = self.nearest_edge(ground);
        let state = self.edge_state(e);
        let away = match e.axis {
            EdgeAxis::H => (ground[1] - e.z).abs(),
            EdgeAxis::V => (ground[0] - e.x).abs(),
            _ => 0.0,
        };
        if state != EdgeKind::Open && away < PICK_WALL {
            let l = self.look_of(e);
            match state {
                EdgeKind::Door | EdgeKind::Window => {
                    let door = state == EdgeKind::Door;
                    if apply {
                        let b = &mut game.build.build_look;
                        if door {
                            b.door = l.style.unwrap_or(0.0);
                        } else {
                            b.window = l.style.unwrap_or(0.0);
                        }
                    }
                    return Some(Picked::Tool(if door {
                        BuildTool::Door
                    } else {
                        BuildTool::Window
                    }));
                }
                EdgeKind::Fence | EdgeKind::Gate => {
                    if apply {
                        game.build.build_look.fence = l.style.unwrap_or(0.0);
                    }
                    return Some(Picked::Tool(if state == EdgeKind::Fence {
                        BuildTool::Fence
                    } else {
                        BuildTool::Gate
                    }));
                }
                _ => {}
            }
            let side = self.face_side(ground).unwrap_or(0) as usize;
            if apply {
                let b = &mut game.build.build_look;
                b.cover = l.faces.map_or(0.0, |f| f[side]);
                b.form = l.form.unwrap_or(0.0);
            }
            let tool = game.build.build_tool;
            return Some(Picked::Tool(
                if tool == BuildTool::Wall || tool == BuildTool::Room {
                    tool
                } else {
                    BuildTool::Paint
                },
            ));
        }
        let t = tile_of(ground);
        if self.indoors(t[0], t[1]) {
            if apply {
                game.build.build_look.floor = self.floor_at(t);
            }
            return Some(Picked::Tool(BuildTool::Floor));
        }
        None
    }

    fn floor_at(&self, t: Point) -> f64 {
        self.floors
            .get(&(t[0] as i32, t[1] as i32))
            .copied()
            .unwrap_or(0.0)
    }

    /// What the eyedropper would pick up here, for the cursor tag.
    fn pick_label(
        &mut self,
        ground: Option<Point>,
        object: Option<f64>,
        game: &mut Game,
    ) -> String {
        let content = self.content.clone();
        let Some(p) = self.pick_at(ground, object, game, false) else {
            return "Nothing to pick up here".into();
        };
        let tool = match p {
            Picked::Thing(t) => {
                let name = content
                    .object(&t.def)
                    .map_or(t.def.as_str(), |d| d.name.as_str());
                return format!("Another {name}");
            }
            Picked::Tool(tool) => tool,
        };
        if tool == BuildTool::Stairs {
            return "Another staircase".into();
        }
        let ground = ground.expect("a look is picked off the ground");
        if tool == BuildTool::Floor {
            let c = self.floor_at(tile_of(ground));
            return if c != 0.0 {
                content
                    .floor_coverings
                    .get(c as usize - 1)
                    .map_or("This floor".into(), |f| f.label.clone())
            } else {
                "Room default floor".into()
            };
        }
        let l = self.look_of(self.nearest_edge(ground));
        let style = l.style.unwrap_or(0.0) as usize;
        match tool {
            BuildTool::Door => {
                return content
                    .door_styles
                    .get(style)
                    .map_or("This door".into(), |s| s.label.clone());
            }
            BuildTool::Window => {
                return content
                    .window_styles
                    .get(style)
                    .map_or("This window".into(), |s| s.label.clone());
            }
            BuildTool::Fence | BuildTool::Gate => {
                let label = content
                    .fence_styles
                    .get(style)
                    .map_or("This", |s| s.label.as_str());
                let what = if tool == BuildTool::Fence {
                    "fence"
                } else {
                    "gate"
                };
                return format!("{label} {what}");
            }
            _ => {}
        }
        let side = self.face_side(ground).unwrap_or(0) as usize;
        let c = l.faces.map_or(0.0, |f| f[side]);
        let label = if c != 0.0 {
            content
                .wall_coverings
                .get(c as usize - 1)
                .map_or("This wall".into(), |w| w.label.clone())
        } else {
            "House default wall".to_string()
        };
        if l.form.is_some_and(|f| f != 0.0) {
            format!("{label} · half wall")
        } else {
            label
        }
    }

    fn click_at(
        &mut self,
        ground: Option<Point>,
        object: Option<f64>,
        game: &mut Game,
        out: &mut Vec<Effect>,
    ) {
        if Self::tool(game, BuildTool::Paint) || Self::tool(game, BuildTool::Floor) {
            return;
        }
        if Self::tool(game, BuildTool::Stairs) {
            return self.click_stairs(ground, object, game, out);
        }
        if Self::tool(game, BuildTool::Garage) {
            return self.click_garage(ground, game, out);
        }
        if Self::tool(game, BuildTool::Porch) {
            return self.click_porch(ground, game, out);
        }
        if Self::building(game) {
            if let Some(g) = ground {
                self.click_build(g, game, out);
            }
            return;
        }
        if game.furnishing() {
            self.click_buy(ground, object, game, out);
        }
    }

    fn cancel_now(&mut self, game: &mut Game) -> bool {
        self.carrying = None;
        // Something owned in hand goes back where it was, still picked.
        let held = game
            .furnishing()
            .then(|| game.build.placing.as_ref().and_then(|p| p.object_id))
            .flatten();
        if let Some(held) = held {
            self.grab = None;
            game.build.placing = None;
            self.keep_hidden(None);
            self.set_left_drag(true);
            self.clear(game);
            game.build.buy_selection = Some(held);
            self.handles_key = None;
            self.sync(game);
            return true;
        }
        if self.pressed {
            self.dropped = true;
            self.set_left_drag(true);
        }
        let b = &game.build;
        if b.placing.is_some() || b.build_start.is_some() || b.buy_selection.is_some() {
            let b = &mut *game.build;
            b.placing = None;
            b.build_start = None;
            b.buy_selection = None;
            self.clear(game);
            return true;
        }
        false
    }

    fn cancel_drawing_now(&mut self, game: &mut Game) -> bool {
        self.painting = None;
        self.floor_start = None;
        self.carrying = None;
        if !self.pressed && game.build.build_start.is_none() {
            return false;
        }
        if self.pressed {
            self.dropped = true;
            self.set_left_drag(true);
        }
        game.build.build_start = None;
        self.clear(game);
        true
    }

    /// Takes in a new world structure (`setStructure`).
    fn take_structure(&mut self, world: &World) {
        self.layout = StoreyLayout {
            depth: world.depth,
            storey_depth: world.storey_depth,
            storeys: world.storeys,
            basement: world.basement,
        };
        self.world = Some(world.clone());
        let refs = [
            rc_id(&world.walls),
            rc_id(&world.openings),
            opt_id(&world.diagonals),
            opt_id(&world.fences),
            opt_id(&world.floors),
            rc_id(&world.rooms),
        ];
        if self.lot_refs == Some(refs) {
            return;
        }
        self.lot_refs = Some(refs);
        self.edges = Edges::default();
        self.diagonals.clear();
        self.looks.clear();
        self.halves.clear();
        self.floors = world
            .floors
            .iter()
            .flat_map(|f| f.iter())
            .map(|[x, z, c]| ((*x as i32, *z as i32), *c))
            .collect();
        self.rooms = world.rooms.clone();
        self.width = world.width;
        self.storey_depth = ground_depth(&self.layout);
        for e in world.walls.iter() {
            let k = key(wall_axis(e.axis), e.x, e.z);
            self.edges.set(k, EdgeKind::Wall);
            if e.faces.is_some() || e.form.is_some_and(|f| f != 0.0) {
                let l = self.looks.entry(k).or_default();
                (l.faces, l.form) = (e.faces, e.form);
            }
        }
        for o in world.openings.iter() {
            let k = key(wall_axis(o.edge.axis), o.edge.x, o.edge.z);
            let kind = match o.kind {
                DoorOrWindow::Door => EdgeKind::Door,
                DoorOrWindow::Window => EdgeKind::Window,
            };
            self.edges.set(k, kind);
            if o.style.is_some_and(|s| s != 0.0) || o.sill.is_some() || o.head.is_some() {
                let l = self.looks.entry(k).or_default();
                (l.style, l.sill, l.head) = (o.style, o.sill, o.head);
            }
        }
        // A picked door or window that changed (or went) is found again from where it starts.
        if let Some(sel) = self.opening_sel {
            let (x, z) = if sel.axis == EdgeAxis::H {
                (sel.start, sel.line)
            } else {
                (sel.line, sel.start)
            };
            self.opening_sel = self.opening_run(sel.axis, x, z);
            self.handles_key = None;
        }
        for f in world.fences.iter().flat_map(|f| f.iter()) {
            let k = key(wall_axis(f.axis), f.x, f.z);
            let kind = match f.kind {
                FenceKind::Fence => EdgeKind::Fence,
                FenceKind::Gate => EdgeKind::Gate,
            };
            self.edges.set(k, kind);
            if f.style.is_some_and(|s| s != 0.0) {
                self.looks.entry(k).or_default().style = f.style;
            }
        }
        for d in world.diagonals.iter().flat_map(|d| d.iter()) {
            let axis = match d.axis {
                DiagonalAxis::Dp => EdgeAxis::Dp,
                DiagonalAxis::Dn => EdgeAxis::Dn,
            };
            let k = key(axis, d.x, d.z);
            let kind = match d.kind {
                OpeningKind::Wall => EdgeKind::Wall,
                OpeningKind::Door => EdgeKind::Door,
                OpeningKind::Window => EdgeKind::Window,
            };
            self.edges.set(k, kind);
            self.diagonals.insert((d.x as i32, d.z as i32), axis);
            self.halves.insert((d.x as i32, d.z as i32), d.rooms);
            if d.faces.is_some()
                || d.form.is_some_and(|f| f != 0.0)
                || d.style.is_some_and(|s| s != 0.0)
            {
                let l = self.looks.entry(k).or_default();
                (l.faces, l.form, l.style) = (d.faces, d.form, d.style);
            }
        }
    }
}

/// The eyedropper takes a wall (rather than the floor) within this distance of it (tiles).
const PICK_WALL: f64 = 0.4;

fn wall_axis(a: Axis) -> EdgeAxis {
    match a {
        Axis::H => EdgeAxis::H,
        Axis::V => EdgeAxis::V,
    }
}

fn preview_axis(a: EdgeAxis) -> PreviewAxis {
    match a {
        EdgeAxis::H => PreviewAxis::H,
        EdgeAxis::V => PreviewAxis::V,
        EdgeAxis::Dp => PreviewAxis::Dp,
        EdgeAxis::Dn => PreviewAxis::Dn,
    }
}

fn preview_edge(e: &EdgeEdit) -> EdgePreview {
    EdgePreview {
        axis: preview_axis(e.axis),
        x: e.x,
        z: e.z,
        kind: match e.kind {
            EdgeKind::Wall => EdgePreviewKind::Wall,
            EdgeKind::Door => EdgePreviewKind::Door,
            EdgeKind::Window => EdgePreviewKind::Window,
            EdgeKind::Open => EdgePreviewKind::Open,
            EdgeKind::Fence => EdgePreviewKind::Fence,
            EdgeKind::Gate => EdgePreviewKind::Gate,
        },
        form: e.form,
        style: e.style,
        cover: e.cover,
        sill: e.sill,
        head: e.head,
    }
}

fn tile_of(g: Point) -> Point {
    [g[0].floor(), g[1].floor()]
}

fn send(out: &mut Vec<Effect>, c: Command) {
    out.push(Effect::Send(c));
}

impl BuildMode for BuildBuy {
    fn wall_across(&self, ax: f64, az: f64, bx: f64, bz: f64) -> bool {
        matches!(
            self.edge_between(ax, az, bx, bz),
            EdgeKind::Wall | EdgeKind::Window
        )
    }

    fn cancel(&mut self, game: &mut Game, _out: &mut Vec<Effect>) -> bool {
        self.cancel_now(game)
    }

    fn mode_changed(&mut self, game: &mut Game, _out: &mut Vec<Effect>) {
        self.opening_sel = None;
        self.opening_drag = None;
        // Never leave the camera's left-drag switched off once drawing can't continue.
        if !self.pressed {
            self.set_left_drag(true);
        }
        let grid = (game.live.mode == GameMode::Build)
            .then(|| self.home(game))
            .flatten()
            .map(|h| ViewRect {
                x: h.x,
                z: h.z,
                w: h.w,
                d: h.d,
            });
        put(&mut self.preview.rev, &mut self.preview.grid, grid);
        self.clear(game);
    }

    fn clear_previews(&mut self, game: &mut Game, _out: &mut Vec<Effect>) {
        self.clear(game);
    }

    fn drop_owned(&mut self, game: &mut Game, _out: &mut Vec<Effect>) {
        if game
            .build
            .placing
            .as_ref()
            .is_some_and(|p| p.object_id.is_some())
        {
            self.cancel_now(game);
        }
    }

    fn rehover(&mut self, game: &mut Game, _out: &mut Vec<Effect>) {
        if let Some(g) = self.last_hover
            && (game.furnishing() || Self::tool(game, BuildTool::Stairs))
            && !self.picking_now(game)
        {
            self.hover_buy(g, game);
        }
    }

    fn set_structure(&mut self, world: &World) {
        self.take_structure(world);
    }

    fn objects_changed(&mut self, game: &mut Game) {
        self.handles_key = None;
        self.sync(game);
        self.garage_state(game);
        if Self::tool(game, BuildTool::Porch)
            && let Some(g) = self.last_hover
        {
            self.hover_porch(g, game);
        }
    }

    fn edited(&mut self, was: &World, now: &World, game: &Game, same_view: bool) -> Edited {
        let mut edited = Edited::default();
        match game.live.mode {
            GameMode::Build => {
                if same_view {
                    let (effects, sound) = edit_feedback(was, now);
                    edited.sound = sound;
                    if !effects.is_empty() {
                        self.preview.effects.extend(effects);
                        self.preview.rev += 1;
                    }
                }
                edited.built = added_objects(was, now).iter().map(|o| o.id).collect();
            }
            GameMode::Live if same_view => {
                let appeared = live_added(was, now);
                if !appeared.is_empty() {
                    edited.appeared = true;
                    edited.built = appeared.iter().map(|o| o.id).collect();
                    self.preview
                        .effects
                        .extend(appeared.iter().map(|o| place_effect(o)));
                    self.preview.rev += 1;
                }
            }
            _ => {}
        }
        edited
    }

    fn rotate_garage(&mut self, game: &mut Game, _out: &mut Vec<Effect>) {
        game.build.garage_rot = (game.build.garage_rot + 1.0) % 4.0;
        if let Some(g) = self.last_hover {
            self.hover_garage(g, game);
        }
    }

    fn rotate_porch(&mut self, game: &mut Game, _out: &mut Vec<Effect>) {
        game.build.porch_rot = (game.build.porch_rot + 1.0) % 4.0;
        if let Some(g) = self.last_hover {
            self.hover_porch(g, game);
        }
    }

    fn build_driveway_garage(&mut self, game: &mut Game, out: &mut Vec<Effect>) {
        if self.home_garage(game).is_none()
            && let Some(g) = self.home_drive(game).and_then(|d| d.garage)
        {
            self.send_garage(g, game, out);
        }
    }

    fn sell_garage(&mut self, game: &mut Game, out: &mut Vec<Effect>) {
        self.sell_garage_now(game, out);
    }

    fn remove_porch_here(&mut self, game: &mut Game, out: &mut Vec<Effect>) {
        let a = self.last_hover.and_then(|g| self.porch_action(g, game));
        if let Some(a) = a
            && !a.build
            && let Some(c) = a.command
        {
            send(out, c);
            self.set_porch(None);
            game.build.porch_hover = None;
        }
    }

    fn porch_changed(&mut self, game: &mut Game, _out: &mut Vec<Effect>) {
        if Self::tool(game, BuildTool::Porch)
            && let Some(g) = self.last_hover
        {
            self.hover_porch(g, game);
        }
    }

    fn picking(&self, game: &Game) -> bool {
        self.picking_now(game)
    }

    fn pick(
        &mut self,
        ground: Option<[f64; 2]>,
        object: Option<f64>,
        game: &mut Game,
    ) -> Option<Picked> {
        self.pick_at(ground, object, game, true)
    }

    fn click(
        &mut self,
        ground: Option<[f64; 2]>,
        object: Option<f64>,
        game: &mut Game,
        out: &mut Vec<Effect>,
    ) {
        self.click_at(ground, object, game, out);
    }

    fn hover(
        &mut self,
        ground: Option<[f64; 2]>,
        object: Option<f64>,
        _at: [f64; 2],
        game: &mut Game,
        _out: &mut Vec<Effect>,
    ) {
        self.hover_at(ground, object, game);
    }

    fn press(
        &mut self,
        ground: Option<[f64; 2]>,
        _at: [f64; 2],
        game: &mut Game,
        _out: &mut Vec<Effect>,
    ) -> bool {
        self.press_at(ground, game)
    }

    fn release(
        &mut self,
        ground: Option<[f64; 2]>,
        moved: bool,
        game: &mut Game,
        out: &mut Vec<Effect>,
    ) {
        self.release_at(ground, moved, game, out);
    }

    fn cancel_drawing(&mut self, game: &mut Game, _out: &mut Vec<Effect>) -> bool {
        self.cancel_drawing_now(game)
    }

    fn abort_press(&mut self, game: &mut Game, _out: &mut Vec<Effect>) {
        if self.opening_drag.take().is_some() {
            self.set_left_drag(true);
            self.clear(game);
            self.handles_key = None;
            self.sync(game);
        }
        self.cancel_drawing_now(game);
        self.pressed = false;
        self.dropped = false;
    }

    fn at_table(&self, object: f64) -> bool {
        self.at_table_now(object)
    }

    fn sync_handles(&mut self, game: &mut Game, _out: &mut Vec<Effect>) {
        self.sync(game);
    }

    fn pointer(&mut self, seen: &dyn Seen, at: [f64; 2]) {
        self.ray = seen.ray(at[0], at[1]);
        self.handle_under = self.preview.handles.as_ref().and_then(|(hs, _)| {
            let points: Vec<[f64; 3]> = hs.iter().map(|h| [h.x, h.y, h.z]).collect();
            client_render::interact::handles::handle_at(at[0], at[1], hs, &points, |p| {
                seen.project(p[0], p[1], p[2])
            })
            .map(String::from)
        });
    }

    fn modifiers(&mut self, alt: bool, shift: bool, game: &mut Game, _out: &mut Vec<Effect>) {
        if self.alt != alt {
            self.alt = alt;
            if !alt && !game.build.eyedropper && game.build.pick_hint.is_some() {
                game.build.pick_hint = None;
            }
        }
        if self.shift == shift {
            return;
        }
        self.shift = shift;
        let tool = game.build.build_tool;
        if let Some(g) = self.last_hover
            && Self::building(game)
            && (tool == BuildTool::Paint || tool == BuildTool::Floor)
        {
            self.hover_build(g, game);
        }
        // Shift lets go of the quarter-tile snap, and of a door's or window's steps while resizing it.
        let content = self.content.clone();
        let held = game
            .build
            .placing
            .as_ref()
            .and_then(|p| content.object(&p.def));
        if held.is_some_and(|d| !d.stairs.unwrap_or(false))
            && let Some(g) = self.last_hover
            && (game.furnishing() || Self::tool(game, BuildTool::Stairs))
            && !self.picking_now(game)
        {
            self.hover_buy(g, game);
        }
        if self.opening_drag.is_some() {
            self.hover_opening(game);
        }
    }

    fn take_storey(&mut self) -> Option<f64> {
        self.storey_ask.take()
    }

    fn preview(&mut self) -> Option<&mut BuildPreview> {
        Some(&mut self.preview)
    }
}
