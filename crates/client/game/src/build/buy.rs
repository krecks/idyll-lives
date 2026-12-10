//! Buy: placing and moving things (`placement`, `fits`, `clickBuy`), and the Stairs tool.

use super::{BuildBuy, Edge, Home, Point, Shapes, placed, send};
use crate::session::Effect;
use crate::state::{Game, Placing};
use client_base::content_types_a::{Approach, Layer, ObjectDef};
use client_base::js;
use client_base::protocol_build::{EdgeAxis, EdgeKind, ObjectPlacement};
use client_base::protocol_command::Command;
use client_base::render_types::{GhostFront, ObjectResize, PlacementGhost};
use client_base::storeys::{MAX_OFFSET, object_centre, storey_of_row, storey_row};
use client_render::interact::pick::{Picker, Storeys};
use client_worldgen::surfaces as surf;
use std::rc::Rc;

/// Things stand anywhere on their tiles (all but stairs): their middle snaps to quarter tiles, or with Shift held to
/// the centimetre; things on a top snap finer (tops are small).
const OFFSET_STEP: f64 = 0.25;
const FREE_STEP: f64 = 0.01;
const TOP_STEP: f64 = 0.05;

/// Where the thing in hand would go.
pub(super) struct Placement<'c> {
    def: &'c ObjectDef,
    rot: f64,
    turn: f64,
    offset: Option<[f64; 2]>,
    x: f64,
    z: f64,
    w: f64,
    d: f64,
    valid: bool,
    reason: Option<String>,
    lift: f64,
    size: [f64; 2],
    tall: f64,
}

/// An object's offset as a key (`offsetKey`): the same when both are centred or both are the same.
fn same_offset(a: Option<[f64; 2]>, b: Option<[f64; 2]>) -> bool {
    a.unwrap_or([0.0, 0.0]) == b.unwrap_or([0.0, 0.0])
}

fn range(from: f64, to: f64) -> impl Iterator<Item = f64> {
    (0..(to - from).max(0.0) as i64).map(move |i| from + i as f64)
}

/// The tiles a body's sides `lo`..`hi` (half centimetres) overlap along one axis.
fn box_tiles(lo: f64, hi: f64) -> impl Iterator<Item = f64> {
    range((lo / 200.0).floor(), ((hi + 199.0) / 200.0).floor())
}

/// A body's sides `[x0, x1, z0, z1]` in half centimetres (tile lines every 200), as sim-core `body_box`.
pub fn body_box(
    x: f64,
    z: f64,
    w: f64,
    d: f64,
    rot: f64,
    offset: [f64; 2],
    extent: [f64; 2],
) -> [f64; 4] {
    let [ex, ez] = if rot % 2.0 == 0.0 {
        extent
    } else {
        [extent[1], extent[0]]
    };
    let span = |at: f64, tiles: f64, off: f64, size: f64| {
        let mid = 2.0 * (at * 100.0 + off) + tiles * 100.0;
        [mid - size, mid + size]
    };
    let [a, b] = span(x, w, offset[0], ex);
    let [c, e] = span(z, d, offset[1], ez);
    [a, b, c, e]
}

/// Pairs of neighbouring tiles the body of a thing on tiles `x, z, w, d` (turned) stands across, as sim-core
/// `body_edges`.
pub fn body_edges(
    x: f64,
    z: f64,
    w: f64,
    d: f64,
    rot: f64,
    offset: [f64; 2],
    extent: [f64; 2],
) -> Vec<[[f64; 2]; 2]> {
    let [x0, x1, z0, z1] = body_box(x, z, w, d, rot, offset, extent);
    let lines = |lo: f64, hi: f64| {
        range(
            (lo / 200.0).floor() + 1.0,
            ((hi - 1.0) / 200.0).floor() + 1.0,
        )
    };
    let mut edges = Vec::new();
    for lx in lines(x0, x1) {
        for tz in box_tiles(z0, z1) {
            edges.push([[lx - 1.0, tz], [lx, tz]]);
        }
    }
    for lz in lines(z0, z1) {
        for tx in box_tiles(x0, x1) {
            edges.push([[tx, lz - 1.0], [tx, lz]]);
        }
    }
    edges
}

/// Whether a diagonal wall `axis` across tile `tx, tz` runs through a body (`body_box`), as sim-core `body_crosses`.
pub fn body_crosses([x0, x1, z0, z1]: [f64; 4], tx: f64, tz: f64, axis: EdgeAxis) -> bool {
    let (a0, a1) = (x0.max(tx * 200.0), x1.min(tx * 200.0 + 200.0));
    let (b0, b1) = (z0.max(tz * 200.0), z1.min(tz * 200.0 + 200.0));
    if a0 >= a1 || b0 >= b1 {
        return false;
    }
    let dp = axis == EdgeAxis::Dp;
    let on = if dp {
        200.0 * (tx - tz)
    } else {
        200.0 * (tx + tz + 1.0)
    };
    let (lo, hi) = if dp {
        (a0 - b1, a1 - b0)
    } else {
        (a0 + b0, a1 + b1)
    };
    lo < on && on < hi
}

/// The storeys as picking reads them (`PickView`): the storey in view, the lot's rows.
struct View<'a>(f64, &'a client_base::storeys::StoreyLayout);

impl Storeys for View<'_> {
    fn storey(&self) -> f64 {
        self.0
    }
    fn storey_of(&self, z: f64) -> f64 {
        storey_of_row(self.1, z)
    }
    fn row_of(&self, k: f64) -> f64 {
        storey_row(self.1, k)
    }
}

impl BuildBuy {
    fn picker(&self) -> Option<Picker> {
        self.ray.map(|(origin, dir)| Picker { origin, dir })
    }

    /// Where the last ray meets the level `h` m over the floor in view (`pickPlane`).
    pub(super) fn pick_plane(&self, h: f64, game: &Game) -> Option<Point> {
        self.picker()?
            .pick_plane(h, &View(game.place.storey, &self.layout))
    }

    /// Where the last ray meets wall line `line` (`pickOnWall`): along it, and the height.
    pub(super) fn pick_on_wall(
        &self,
        h: bool,
        line: f64,
        row: f64,
        game: &Game,
    ) -> Option<[f64; 2]> {
        self.picker()?
            .pick_on_wall(h, line, row, &View(game.place.storey, &self.layout))
    }

    pub(super) fn placement<'c>(
        &self,
        ground: Point,
        content: &'c client_base::content_index::Content,
        game: &Game,
    ) -> Option<Placement<'c>> {
        let placing = game.build.placing.as_ref()?;
        let def = content.object(&placing.def)?;
        // Its own size (cm) and the tiles it takes (rounded up).
        let kind = def.footprint.unwrap_or((1.0, 1.0));
        let size = placing.size.unwrap_or([kind.0 * 100.0, kind.1 * 100.0]);
        let tall = placing.tall.unwrap_or(0.0);
        if def.layer == Some(Layer::Surface) {
            return Some(Placement {
                size,
                tall,
                ..self.placement_on_top(ground, def, placing, content, game)
            });
        }
        let [fw, fd] = size.map(|v| 1f64.max((v / 100.0 - 1e-6).ceil()));
        // The middle goes under the pointer (or where it was grabbed), off the tile grid in quarter tiles (Shift:
        // centimetres); stairs stay square on it.
        let step = if def.stairs.unwrap_or(false) {
            0.0
        } else if self.shift {
            FREE_STEP
        } else {
            OFFSET_STEP
        };
        let grab = self
            .grab
            .filter(|g| Some(g.0) == placing.object_id)
            .map_or((0.0, 0.0), |g| (g.1, g.2));
        let (gx, gz) = (ground[0] + grab.0, ground[1] + grab.1);
        let snap = |v: f64| {
            if step != 0.0 {
                js::round(v / step) * step
            } else {
                v
            }
        };
        let (cx, cz) = (snap(gx), snap(gz));
        let at = |rot: f64| {
            let (w, d) = if rot % 2.0 == 0.0 { (fw, fd) } else { (fd, fw) };
            let x = (cx - w / 2.0 + 0.5).floor();
            let z = (cz - d / 2.0 + 0.5).floor();
            let cm = |c: f64| (-MAX_OFFSET).max(MAX_OFFSET.min(js::round(c * 100.0)));
            let mut offset = (step != 0.0).then(|| [cm(cx - x - w / 2.0), cm(cz - z - d / 2.0)]);
            // Things on a wall slide along it, never off it.
            if let Some(o) = offset
                && def.layer == Some(Layer::Wall)
            {
                offset = Some(if rot % 2.0 == 0.0 {
                    [o[0], 0.0]
                } else {
                    [0.0, o[1]]
                });
            }
            let fit = self.fits(
                x,
                z,
                w,
                d,
                rot,
                placing.object_id,
                def,
                Some([fw, fd]),
                offset,
                Some(size),
                content,
                game,
            );
            Placement {
                def,
                rot,
                turn: placing.turn,
                offset,
                x,
                z,
                w,
                d,
                valid: fit.is_ok(),
                reason: fit.err().flatten(),
                lift: 0.0,
                size,
                tall,
            }
        };
        let p = at(placing.rot);
        // Things on a wall turn to face away from the wall they're pointed at.
        if !p.valid && def.layer == Some(Layer::Wall) {
            for k in 1..4 {
                let q = at((placing.rot + k as f64) % 4.0);
                if q.valid {
                    return Some(q);
                }
            }
        }
        // Chairs turn to face a table they're put beside.
        if def.seat_at.as_ref().is_some_and(|s| !s.is_empty())
            && !self.faces_table(&p, content, game)
        {
            for k in 1..4 {
                let q = at((placing.rot + k as f64) % 4.0);
                if q.valid && self.faces_table(&q, content, game) {
                    return Some(q);
                }
            }
        }
        Some(p)
    }

    /// Whether seat `object` stands pulled up to a table (its `needsTable` interactions are offered).
    pub(super) fn at_table_now(&self, object: f64) -> bool {
        let Some(world) = &self.world else {
            return false;
        };
        let all: Vec<surf::Placed> = world.objects.iter().map(|o| placed(o)).collect();
        let Some(seat) = all.iter().find(|o| o.id == Some(object)) else {
            return false;
        };
        let wall = |ax: f64, az: f64, bx: f64, bz: f64| self.wall_between(ax, az, bx, bz);
        surf::faced_table(&Shapes(&self.content), &all, seat, &wall, self.storey_depth).is_some()
    }

    fn faces_table(
        &self,
        p: &Placement,
        content: &client_base::content_index::Content,
        game: &Game,
    ) -> bool {
        let moving = game.build.placing.as_ref().and_then(|p| p.object_id);
        let others: Vec<surf::Placed> = game
            .place
            .objects
            .iter()
            .filter(|o| Some(o.id) != moving)
            .map(|o| placed(o))
            .collect();
        let seat = surf::Placed {
            def: p.def.id.clone(),
            x: p.x,
            z: p.z,
            rot: p.rot,
            ..Default::default()
        };
        let wall = |ax: f64, az: f64, bx: f64, bz: f64| self.wall_between(ax, az, bx, bz);
        surf::faced_table(&Shapes(content), &others, &seat, &wall, self.storey_depth).is_some()
    }

    /// Something small going on a top: the highest top on the home plot under the pointer takes it, its middle
    /// snapped to 5 cm (Shift: the centimetre). Elsewhere it's shown on the floor, refused.
    fn placement_on_top<'c>(
        &self,
        ground: Point,
        def: &'c ObjectDef,
        placing: &Placing,
        content: &client_base::content_index::Content,
        game: &Game,
    ) -> Placement<'c> {
        let home = self.home(game);
        let moving = placing.object_id;
        let others: Vec<surf::Placed> = game
            .place
            .objects
            .iter()
            .filter(|o| Some(o.id) != moving)
            .map(|o| placed(o))
            .collect();
        let on_plot = |x: f64, z: f64| home.is_some_and(|h| h.on(x, z));
        let shapes = Shapes(content);
        let mut tops: Vec<surf::Top> = others
            .iter()
            .filter(|o| on_plot(o.x, o.z))
            .filter_map(|o| surf::top_of(&shapes, o))
            .collect();
        // (Stable, highest first.)
        tops.sort_by(|a, b| {
            b.height
                .partial_cmp(&a.height)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        let mut under: Option<(f64, Point)> = None;
        for top in &tops {
            if let Some(at) = self.pick_plane(top.height, game)
                && surf::covers(top, at[0], at[1])
            {
                under = Some((top.height, at));
                break;
            }
        }
        let at = under.map_or(ground, |u| u.1);
        let step = if self.shift { FREE_STEP } else { TOP_STEP };
        let spot = surf::spot_at(
            js::round(at[0] / step) * step,
            js::round(at[1] / step) * step,
        );
        let (cx, cz) = (
            spot.x + 0.5 + spot.offset[0] / 100.0,
            spot.z + 0.5 + spot.offset[1] / 100.0,
        );
        let fit = surf::fit_on_top(&shapes, &others, cx, cz, content.radius(Some(def)), None);
        let affordable = moving.is_some() || def.price.is_some_and(|p| game.affords(p));
        let valid = fit.as_ref().is_ok_and(|t| on_plot(t.host.x, t.host.z))
            && on_plot(spot.x, spot.z)
            && affordable;
        let reason = match (&fit, valid) {
            (_, true) => None,
            (Err(surf::Misfit::NoTop), _) => Some("Goes on a table, counter, desk or shelf".into()),
            (Err(surf::Misfit::OverEdge), _) => Some("Too near the edge".into()),
            _ => None,
        };
        let lift = match &fit {
            Ok(t) => t.height,
            Err(_) => under.map_or(0.0, |u| u.0),
        };
        Placement {
            def,
            rot: placing.rot,
            turn: placing.turn,
            offset: Some(spot.offset),
            x: spot.x,
            z: spot.z,
            w: 1.0,
            d: 1.0,
            valid,
            reason,
            lift,
            size: [0.0, 0.0],
            tall: 0.0,
        }
    }

    /// The same checks as the simulation, minus reachability: Ok, or why not (None: the usual "doesn't fit").
    #[allow(clippy::too_many_arguments)]
    fn fits(
        &self,
        x: f64,
        z: f64,
        w: f64,
        d: f64,
        rot: f64,
        moving: Option<f64>,
        def: &ObjectDef,
        size: Option<[f64; 2]>,
        offset: Option<[f64; 2]>,
        extent: Option<[f64; 2]>,
        content: &client_base::content_index::Content,
        game: &Game,
    ) -> Result<(), Option<String>> {
        let no = |s: &str| Err(Some(s.to_string()));
        let Some(home) = self.home(game) else {
            return Err(None);
        };
        let tiles = || range(z, z + d).flat_map(move |tz| range(x, x + w).map(move |tx| (tx, tz)));
        // Only things on the same layer take each other's place (a picture over a sofa, a rug under it).
        let layer = content.layer(Some(def));
        if layer == Layer::Floor && self.has_post(game, x, z, w, d) {
            return no("A porch post is in the way");
        }
        let near = FitNearby::new(self.objects(game), moving, content, x, z, w, d);
        for (tx, tz) in tiles() {
            if !home.on(tx, tz) {
                return Err(None);
            }
            if near.taken(layer, tx, tz) {
                return if layer == Layer::Wall {
                    let what = near.thing_at(tx, tz, |_, l| l == Layer::Wall);
                    Err(Some(format!(
                        "The {} hangs there",
                        what.as_deref().unwrap_or("thing")
                    )))
                } else {
                    Err(None)
                };
            }
        }
        if def.outdoors.unwrap_or(false) && tiles().any(|(tx, tz)| self.indoors(tx, tz)) {
            return no("Goes outdoors");
        }
        if layer == Layer::Ceiling && tiles().any(|(tx, tz)| !self.indoors(tx, tz)) {
            return no("Hangs from a ceiling");
        }
        // As the simulation (`check_fit`): furniture as tall as the wall leaves no room on the wall or the ceiling
        // over it, and a thing hanging low from the ceiling none under it.
        let over = |test: &dyn Fn(&ObjectDef, Layer) -> bool| {
            tiles().any(|(tx, tz)| near.taken_by(tx, tz, test))
        };
        let on = |l: Layer, layers: &[Layer]| layers.contains(&l);
        let fills = |o: &ObjectDef| o.fills_wall.unwrap_or(false);
        let low = |o: &ObjectDef| o.hangs_low.unwrap_or(false);
        let head = |o: &ObjectDef| o.head_height.unwrap_or(false);
        if (layer == Layer::Wall || layer == Layer::Ceiling)
            && over(&|o, l| l == Layer::Floor && fills(o))
        {
            return no("The furniture there is as tall as the wall");
        }
        if layer == Layer::Ceiling && low(def) && over(&|_, l| l == Layer::Floor) {
            return no("Hangs too low over the furniture there");
        }
        if layer == Layer::Floor
            && fills(def)
            && over(&|_, l| on(l, &[Layer::Wall, Layer::Ceiling]))
        {
            return no("Too tall for what hangs there");
        }
        if layer == Layer::Floor && over(&|o, _| low(o)) {
            return no("Something hangs too low there");
        }
        // Nor under (or into) a shade reaching over from beside (content `overhang`: an arc lamp's).
        if fills(def) || low(def) || head(def) {
            for (tx, tz) in tiles() {
                if let Some(shade) = near.shade_over(tx, tz) {
                    return Err(Some(if layer == Layer::Floor {
                        format!("Too tall for the {shade} hanging there")
                    } else {
                        format!("Would hang into the {shade}")
                    }));
                }
            }
        }
        // Where it reaches over itself (an arc lamp's shade): on the plot, off the stairs, nothing tall or hanging
        // there to run into, no wall in the way from its own tile.
        let reach = surf::overhang_tiles(def.overhang.as_deref(), x, z, rot);
        for &[tx, tz] in &reach {
            if !home.on(tx, tz)
                || self.diagonal_at(tx, tz).is_some()
                || near.taken_by(tx, tz, &|o, _| o.stairs.unwrap_or(false))
            {
                return no("Would hang over the edge");
            }
            let into = near
                .thing_at(tx, tz, |o, _| fills(o) || low(o) || head(o))
                .or_else(|| near.shade_over(tx, tz));
            if let Some(into) = into {
                return Err(Some(format!("Would hang into the {into}")));
            }
        }
        if surf::overhang_edges(&reach, x, z)
            .iter()
            .any(|[[ax, az], [bx, bz]]| self.wall_between(*ax, *az, *bx, *bz))
        {
            return no("Blocked by a wall");
        }
        // On a wall, or built to stand against one (`againstWall`): its back all along a wall.
        if layer == Layer::Wall || (layer == Layer::Floor && def.against_wall.unwrap_or(false)) {
            let r = rot % 4.0;
            let hangs = layer == Layer::Wall;
            let back_edge_h = |tx: f64| Edge {
                axis: EdgeAxis::H,
                x: tx,
                z: if r == 0.0 { z } else { z + d },
            };
            let back_edge_v = |tz: f64| Edge {
                axis: EdgeAxis::V,
                x: if r == 1.0 { x } else { x + w },
                z: tz,
            };
            let mut has_window = false;
            let mut all_walls = true;
            if r == 0.0 || r == 2.0 {
                for tx in range(x, x + w) {
                    match self.edge_state(back_edge_h(tx)) {
                        EdgeKind::Wall => {}
                        EdgeKind::Window => has_window = true,
                        _ => {
                            all_walls = false;
                            break;
                        }
                    }
                }
            } else {
                for tz in range(z, z + d) {
                    match self.edge_state(back_edge_v(tz)) {
                        EdgeKind::Wall => {}
                        EdgeKind::Window => has_window = true,
                        _ => {
                            all_walls = false;
                            break;
                        }
                    }
                }
            }
            if !all_walls {
                return no(if hangs {
                    "Hangs on a wall"
                } else {
                    "Stands against a wall"
                });
            }
            if !def.over_window.unwrap_or(false) && has_window {
                return no(if hangs {
                    "Not over a window"
                } else {
                    "Not against a window"
                });
            }
        }
        // Something nobody uses needn't be reached; a chair pulled up to a table is used from any free side.
        let unused = def.interactions.is_empty();
        let front = surf::front_tile(x, z, w, d, rot);
        if !unused && !home.on(front[0], front[1]) {
            return Err(None);
        }
        let shape = surf::Shape::from(def);
        if !unused
            && surf::approach_tile(Some(&shape), x, z, rot, size, &|c| {
                self.standable_with(&near, &home, c)
            })
            .is_none()
        {
            return no(if def.approach == Some(Approach::Around) {
                "No free side to sit down from"
            } else {
                "Nowhere free to use it from"
            });
        }
        // As the simulation: no wall through the footprint, or between it and where it's used from.
        for (tx, tz) in tiles() {
            if self.diagonal_at(tx, tz).is_some() {
                return Err(None);
            }
            if (tx + 1.0 < x + w && self.wall_between(tx, tz, tx + 1.0, tz))
                || (tz + 1.0 < z + d && self.wall_between(tx, tz, tx, tz + 1.0))
            {
                return no("Blocked by a wall");
            }
        }
        // Nor through its body where it stands off its tiles (sim-core `body_edges`).
        if let (Some(offset), Some(extent)) = (offset, extent) {
            if body_edges(x, z, w, d, rot, offset, extent)
                .iter()
                .any(|[[ax, az], [bx, bz]]| self.wall_between(*ax, *az, *bx, *bz))
            {
                return no("Blocked by a wall");
            }
            let b = body_box(x, z, w, d, rot, offset, extent);
            for tz in box_tiles(b[2], b[3]) {
                for tx in box_tiles(b[0], b[1]) {
                    if let Some(axis) = self.diagonal_at(tx, tz)
                        && body_crosses(b, tx, tz, axis)
                    {
                        return no("Blocked by a wall");
                    }
                }
            }
        }
        let [fx, fz] = front;
        let back = [
            [fx, fz - 1.0],
            [fx - 1.0, fz],
            [fx, fz + 1.0],
            [fx + 1.0, fz],
        ][(rot % 4.0) as usize];
        // (A desk, sat at from behind, may have its screen to a wall: sim-core `wall_edges`.)
        if def.approach != Some(Approach::Behind) && self.wall_between(back[0], back[1], fx, fz) {
            return no("Faces a wall");
        }
        if moving.is_some() || def.price.is_some_and(|p| game.affords(p)) {
            Ok(())
        } else {
            Err(None)
        }
    }

    /// Whether any porch post in `game` stands in tile rectangle `[x, x + w) × [z, z + d)`.
    fn has_post(&self, game: &Game, x: f64, z: f64, w: f64, d: f64) -> bool {
        let inside = |px: f64, pz: f64| px >= x && px < x + w && pz >= z && pz < z + d;
        for p in self.home_porches(game) {
            if client_worldgen::porch::porch_post_tiles(&super::site::porch_of(&p))
                .into_iter()
                .any(|[px, pz]| inside(px, pz))
            {
                return true;
            }
        }
        self.home_pieces(game).iter().any(|p| {
            p.kind == client_base::protocol_world::PorchPieceKind::Post && inside(p.x, p.z)
        })
    }

    fn objects<'g>(&self, game: &'g Game) -> &'g [Rc<ObjectPlacement>] {
        &game.place.objects
    }

    /// Whether a resident can stand on a tile beside a thing to use it, as the simulation has it (`approach_tiles`).
    fn standable_with(&self, near: &FitNearby<'_>, home: &Home, c: &surf::Approach) -> bool {
        let [tx, tz] = c.tile;
        let [ix, iz] = c.inner;
        home.on(tx, tz)
            && !near.taken(Layer::Floor, tx, tz)
            && !near.taken_by(tx, tz, &|o, _| {
                o.hangs_low.unwrap_or(false) || o.head_height.unwrap_or(false)
            })
            && near.shade_over(tx, tz).is_none()
            && self.diagonal_at(tx, tz).is_none()
            && !self.wall_between(ix, iz, tx, tz)
    }

    /// Whether a wall (with or without a door or window) stands between two neighbouring tiles.
    pub(super) fn wall_between(&self, ax: f64, az: f64, bx: f64, bz: f64) -> bool {
        self.edge_between(ax, az, bx, bz) != EdgeKind::Open
    }

    /// The edge between two neighbouring tiles, and what stands on it.
    pub(super) fn edge_between(&self, ax: f64, az: f64, bx: f64, bz: f64) -> EdgeKind {
        let edge = if bx != ax {
            Edge {
                axis: EdgeAxis::V,
                x: ax.max(bx),
                z: az,
            }
        } else {
            Edge {
                axis: EdgeAxis::H,
                x: ax,
                z: az.max(bz),
            }
        };
        self.edge_state(edge)
    }

    pub(super) fn hover_buy(&mut self, ground: Point, game: &mut Game) {
        let content = self.content.clone();
        let Some(p) = self.placement(ground, &content, game) else {
            return self.set_ghost(None);
        };
        let placing = game.build.placing.as_ref();
        let moving = placing.and_then(|p| p.object_id);
        let colors = match moving {
            Some(id) => game
                .place
                .objects
                .iter()
                .find(|o| o.id == id)
                .and_then(|o| o.colors.clone()),
            None => placing.and_then(|p| p.colors.clone()),
        };
        // The arrow marks where it'll be used from: nothing for things nobody uses (or on a top).
        let used = !p.def.interactions.is_empty() && p.def.layer != Some(Layer::Surface);
        let at = if used {
            let home = self.home(game);
            let shape = surf::Shape::from(p.def);
            let size = if p.rot % 2.0 == 0.0 {
                [p.w, p.d]
            } else {
                [p.d, p.w]
            };
            home.and_then(|home| {
                let near = FitNearby::new(self.objects(game), moving, &content, p.x, p.z, p.w, p.d);
                surf::approach_tile(Some(&shape), p.x, p.z, p.rot, Some(size), &|c| {
                    self.standable_with(&near, &home, c)
                })
            })
        } else {
            None
        };
        let [fx, fz] = at.map_or_else(|| surf::front_tile(p.x, p.z, p.w, p.d, p.rot), |a| a.0);
        let resize = resize_of(p.def, Some(p.size), Some(p.tall));
        let ghost = PlacementGhost {
            model: p.def.model.clone(),
            def: Some(p.def.id.clone()),
            colors,
            x: p.x,
            z: p.z,
            rot: p.rot,
            turn: Some(p.turn),
            offset: p.offset,
            lift: Some(p.lift),
            w: p.w,
            d: p.d,
            resize,
            front: used.then(|| GhostFront {
                x: fx,
                z: fz,
                out: at.map_or(p.rot % 4.0, |a| f64::from(a.1)),
            }),
            valid: p.valid,
            wall: Some(p.def.layer == Some(Layer::Wall)),
        };
        self.set_ghost(Some(ghost));
        if game.build.place_valid != p.valid {
            game.build.place_valid = p.valid;
        }
        if game.build.place_hint != p.reason {
            game.build.place_hint = p.reason;
        }
    }

    pub(super) fn click_buy(
        &mut self,
        ground: Option<Point>,
        object: Option<f64>,
        game: &mut Game,
        out: &mut Vec<Effect>,
    ) {
        let content = self.content.clone();
        if let Some(placing) = game.build.placing.clone() {
            let Some(p) = ground.and_then(|g| self.placement(g, &content, game)) else {
                return;
            };
            // Doesn't fit: keep it in hand rather than ask the simulation to refuse it.
            if !p.valid {
                game.build.place_refused += 1.0;
                return;
            }
            let household = game.people.home;
            if let Some(id) = placing.object_id {
                // Put down where it was: nothing to send (a move is an undo step).
                let was = game.place.objects.iter().find(|o| o.id == id).cloned();
                let same = was.is_some_and(|w| {
                    w.x == p.x
                        && w.z == p.z
                        && w.rot == p.rot
                        && w.turn.unwrap_or(0.0) == p.turn
                        && same_offset(w.offset, p.offset)
                });
                if !same {
                    send(
                        out,
                        Command::MoveObject {
                            household,
                            object: id,
                            x: p.x,
                            z: p.z,
                            rot: p.rot,
                            turn: Some(p.turn),
                            offset: p.offset,
                            size: None,
                            tall: None,
                        },
                    );
                }
                // Moved: the original stays hidden until it shows up in its new place.
                self.keep_hidden((!same).then_some(id));
                game.build.placing = None;
                self.grab = None;
                self.set_ghost(None);
                // Picked either way (it keeps its id wherever it goes), as it was before it was moved.
                if game.furnishing() {
                    game.build.buy_selection = Some(id);
                    self.sync(game);
                }
            } else {
                // New purchases stay on the cursor so several can be placed in a row.
                let resized = resize_of(p.def, Some(p.size), Some(p.tall));
                send(
                    out,
                    Command::Buy {
                        household,
                        object: p.def.id.clone(),
                        at: Some([p.x, p.z, p.rot]),
                        colors: placing
                            .colors
                            .as_ref()
                            .map(|c| client_logic::buy_catalog::color_values(Some(c))),
                        turn: (p.turn != 0.0).then_some(p.turn),
                        offset: p.offset.filter(|o| !same_offset(Some(*o), None)),
                        size: resized.as_ref().map(|r| r.size),
                        tall: resized.as_ref().map(|r| r.tall),
                    },
                );
            }
            return;
        }
        let obj = self.owned_at(object, game);
        game.build.buy_selection = None;
        let Some(obj) = obj else { return };
        // Clicking something at home picks it up: it follows the pointer, by the point it was clicked at, until a
        // click puts it down (Esc: back where it was).
        let (cx, cz) = object_centre(obj.x, obj.z, obj.w, obj.d, obj.offset);
        self.grab = ground.map(|g| (obj.id, cx - g[0], cz - g[1]));
        let shapes = Shapes(&content);
        game.build.placing = Some(Placing {
            def: obj.def.clone(),
            rot: obj.rot,
            turn: obj.turn.unwrap_or(0.0),
            colors: None,
            object_id: Some(obj.id),
            size: Some(surf::own_size(&shapes, &placed(&obj))),
            tall: Some(obj.tall.unwrap_or(0.0)),
        });
        self.handles_key = None;
        self.sync(game);
        if let Some(g) = ground {
            self.hover_buy(g, game);
        }
    }

    /// The owned thing at home a press can pick up (not stairs: they move in Build mode).
    fn owned_at(&self, object: Option<f64>, game: &Game) -> Option<Rc<ObjectPlacement>> {
        let home = self.home(game)?;
        let obj = game.place.objects.iter().find(|o| Some(o.id) == object)?;
        if self
            .content
            .object(&obj.def)
            .is_some_and(|d| d.stairs.unwrap_or(false))
        {
            return None;
        }
        home.on(obj.x, obj.z).then(|| obj.clone())
    }

    /// Stairs tool: places the staircase in hand (it stays there for another). A click on stairs at home picks them
    /// up to move them; anywhere else, takes a new one.
    pub(super) fn click_stairs(
        &mut self,
        mut ground: Option<Point>,
        object: Option<f64>,
        game: &mut Game,
        out: &mut Vec<Effect>,
    ) {
        let home = game
            .people
            .home_plot()
            .and_then(|p| game.place.plots.get(p as usize).cloned());
        let obj = object.and_then(|id| game.place.objects.iter().find(|o| o.id == id).cloned());
        // Stairs at home on any storey (stairs down show in their stairwell from the ground), in the plot's rows.
        let k = obj
            .as_ref()
            .map_or(0.0, |o| storey_of_row(&self.layout, o.z));
        let z = obj
            .as_ref()
            .map_or(0.0, |o| o.z - storey_row(&self.layout, k));
        let ours = match (&obj, &home) {
            (Some(o), Some(h)) => {
                self.content
                    .object(&o.def)
                    .is_some_and(|d| d.stairs.unwrap_or(false))
                    && o.x >= h.x
                    && z >= h.z
                    && o.x < h.x + h.w
                    && z < h.z + h.d
            }
            _ => false,
        };
        let held = game.build.placing.as_ref().map(|p| p.object_id);
        if let Some(held) = held
            && !(ours && held.is_none())
        {
            return self.click_buy(ground, object, game, out);
        }
        match obj {
            Some(o) if ours => {
                // Moved on their own storey: stairs down picked from the ground take the view down to them.
                if k != game.place.storey {
                    self.storey_ask = Some(k);
                    ground = None;
                }
                game.build.placing = Some(Placing {
                    def: o.def.clone(),
                    rot: o.rot,
                    turn: o.turn.unwrap_or(0.0),
                    colors: None,
                    object_id: Some(o.id),
                    size: None,
                    tall: None,
                });
            }
            _ => {
                let all = self.content.staircases();
                if let Some(def) = all
                    .get(game.build.build_look.stair as usize)
                    .or(all.first())
                {
                    game.build.placing = Some(Placing {
                        def: def.id.clone(),
                        rot: 0.0,
                        turn: 0.0,
                        colors: None,
                        object_id: None,
                        size: None,
                        tall: None,
                    });
                }
            }
        }
        if let Some(g) = ground {
            self.hover_buy(g, game);
        }
    }
}

/// Single-pass spatial subset of placed objects around `(x, z, w, d)` used by `Buy::fits` and `hover_buy`.
struct FitNearby<'a> {
    items: Vec<(&'a ObjectPlacement, &'a ObjectDef, Layer)>,
    overhangs: Vec<(Vec<[f64; 2]>, &'a ObjectDef)>,
    /// Things whose kind the content lacks: on the floor (`Content::layer`'s default), as the simulation has them.
    unknown: Vec<&'a ObjectPlacement>,
}

impl<'a> FitNearby<'a> {
    fn new(
        objects: &'a [Rc<ObjectPlacement>],
        moving: Option<f64>,
        content: &'a client_base::content_index::Content,
        x: f64,
        z: f64,
        w: f64,
        d: f64,
    ) -> Self {
        let (x0, x1) = (x - 8.0, x + w + 8.0);
        let (z0, z1) = (z - 8.0, z + d + 8.0);
        let mut items = Vec::new();
        let mut overhangs = Vec::new();
        let mut unknown = Vec::new();
        for o in objects {
            if Some(o.id) == moving || o.x + o.w <= x0 || o.x >= x1 || o.z + o.d <= z0 || o.z >= z1
            {
                continue;
            }
            let Some(def) = content.object(&o.def) else {
                unknown.push(o.as_ref());
                continue;
            };
            let layer = content.layer(Some(def));
            if def.overhang.is_some() {
                let tiles = surf::overhang_tiles(def.overhang.as_deref(), o.x, o.z, o.rot);
                if !tiles.is_empty() {
                    overhangs.push((tiles, def));
                }
            }
            items.push((o.as_ref(), def, layer));
        }
        FitNearby {
            items,
            overhangs,
            unknown,
        }
    }

    fn taken(&self, on: Layer, tx: f64, tz: f64) -> bool {
        self.items
            .iter()
            .any(|(o, _, l)| *l == on && covers(o, tx, tz))
            || (on == Layer::Floor && self.unknown.iter().any(|o| covers(o, tx, tz)))
    }

    fn taken_by(&self, tx: f64, tz: f64, test: &dyn Fn(&ObjectDef, Layer) -> bool) -> bool {
        self.items
            .iter()
            .any(|(o, def, l)| covers(o, tx, tz) && test(def, *l))
    }

    fn thing_at(
        &self,
        tx: f64,
        tz: f64,
        test: impl Fn(&ObjectDef, Layer) -> bool,
    ) -> Option<String> {
        self.items.iter().find_map(|(o, def, l)| {
            (covers(o, tx, tz) && test(def, *l)).then(|| def.name.to_lowercase())
        })
    }

    fn shade_over(&self, tx: f64, tz: f64) -> Option<String> {
        self.overhangs.iter().find_map(|(tiles, def)| {
            tiles
                .iter()
                .any(|t| t[0] == tx && t[1] == tz)
                .then(|| def.name.to_lowercase())
        })
    }
}

fn covers(o: &ObjectPlacement, tx: f64, tz: f64) -> bool {
    tx >= o.x && tz >= o.z && tx < o.x + o.w && tz < o.z + o.d
}

/// How a thing of kind `def` is resized (None: as its kind comes).
fn resize_of(def: &ObjectDef, size: Option<[f64; 2]>, tall: Option<f64>) -> Option<ObjectResize> {
    let from = def.footprint.unwrap_or((1.0, 1.0));
    let own = size.map_or([from.0, from.1], |s| [s[0] / 100.0, s[1] / 100.0]);
    let tall = tall.unwrap_or(0.0);
    if own[0] == from.0 && own[1] == from.1 && tall == 0.0 {
        return None;
    }
    Some(ObjectResize {
        from: [from.0, from.1],
        size: own,
        tall,
        ceiling: Some(def.layer == Some(Layer::Ceiling)),
    })
}
