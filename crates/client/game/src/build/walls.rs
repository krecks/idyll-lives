//! Build: walls, rooms, fences, doors, windows and gates by drag or click-then-click; Remove; Paint; Floor; Move room.

use super::{BuildBuy, Edge, Point, axis_of, edge_of, is_diagonal, send, tile_of};
use crate::session::Effect;
use crate::state::{BuildTool, Game};
use client_base::js;
use client_base::protocol_build::{Axis, EdgeAxis, EdgeEdit, EdgeKind, FacePaint, FloorPaint};
use client_base::protocol_command::Command;
use client_base::render_types::PaintPreviewFace;
use client_worldgen::porch as porch_rules;
use client_worldgen::surfaces as surf;

/// A drag counts as diagonal within this angle of 45° (tan 22.5°: halfway to straight).
const DIAGONAL_SLOPE: f64 = std::f64::consts::SQRT_2 - 1.0;

/// A wall face to paint; `half` for a half wall (the preview's height).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PaintFace {
    pub axis: EdgeAxis,
    pub x: f64,
    pub z: f64,
    pub side: u8,
    pub covering: f64,
    pub half: bool,
}

impl PaintFace {
    fn edge(&self) -> Edge {
        Edge {
            axis: self.axis,
            x: self.x,
            z: self.z,
        }
    }
}

fn corner(g: Point) -> Point {
    [js::round(g[0]), js::round(g[1])]
}

fn sign(v: f64) -> f64 {
    if v > 0.0 {
        1.0
    } else if v < 0.0 {
        -1.0
    } else {
        0.0
    }
}

impl BuildBuy {
    /// The wall edge nearest a ground point: a grid edge, or the diagonal across its tile.
    pub(super) fn nearest_edge(&self, g: Point) -> Edge {
        let (tx, tz) = (g[0].floor(), g[1].floor());
        let (fx, fz) = (g[0] - tx, g[1] - tz);
        let to_grid = fz.min(1.0 - fz).min(fx).min(1.0 - fx);
        if let Some(d) = self.diagonal_at(tx, tz) {
            let to_diagonal = if d == EdgeAxis::Dp {
                (fx - fz).abs()
            } else {
                (fx + fz - 1.0).abs()
            } / std::f64::consts::SQRT_2;
            if to_diagonal < to_grid {
                return Edge {
                    axis: d,
                    x: tx,
                    z: tz,
                };
            }
        }
        if fz.min(1.0 - fz) <= fx.min(1.0 - fx) {
            Edge {
                axis: EdgeAxis::H,
                x: tx,
                z: js::round(g[1]),
            }
        } else {
            Edge {
                axis: EdgeAxis::V,
                x: js::round(g[0]),
                z: tz,
            }
        }
    }

    /// The nearest full-height wall (with or without an opening) round the pointer's tile, if any.
    pub(super) fn nearest_wall(&self, g: Point) -> Option<Edge> {
        let (tx, tz) = (g[0].floor(), g[1].floor());
        let (fx, fz) = (g[0] - tx, g[1] - tz);
        let mut around = vec![
            (
                fz,
                Edge {
                    axis: EdgeAxis::H,
                    x: tx,
                    z: tz,
                },
            ),
            (
                1.0 - fz,
                Edge {
                    axis: EdgeAxis::H,
                    x: tx,
                    z: tz + 1.0,
                },
            ),
            (
                fx,
                Edge {
                    axis: EdgeAxis::V,
                    x: tx,
                    z: tz,
                },
            ),
            (
                1.0 - fx,
                Edge {
                    axis: EdgeAxis::V,
                    x: tx + 1.0,
                    z: tz,
                },
            ),
        ];
        if let Some(d) = self.diagonal_at(tx, tz) {
            let away = if d == EdgeAxis::Dp {
                (fx - fz).abs()
            } else {
                (fx + fz - 1.0).abs()
            } / std::f64::consts::SQRT_2;
            around.push((
                away,
                Edge {
                    axis: d,
                    x: tx,
                    z: tz,
                },
            ));
        }
        around
            .into_iter()
            .filter(|(_, e)| {
                let s = self.edge_state(*e);
                matches!(s, EdgeKind::Wall | EdgeKind::Door | EdgeKind::Window)
                    && !(s == EdgeKind::Wall && self.half(*e))
            })
            .reduce(|a, b| if b.0 < a.0 { b } else { a })
            .map(|(_, e)| e)
    }

    /// The run of edges drawn from corner `a` towards the pointer: straight along the longer direction, or
    /// diagonal (one tile per step, corner to corner) when the drag is near 45°.
    fn run(&self, a: Point, g: Point, kind: EdgeKind) -> Vec<EdgeEdit> {
        let (vx, vz) = (g[0] - a[0], g[1] - a[1]);
        let (ax, az) = (vx.abs(), vz.abs());
        let mut edges = Vec::new();
        // Fences run along the grid only.
        if kind != EdgeKind::Fence && ax.min(az) > ax.max(az) * DIAGONAL_SLOPE {
            let n = js::round((ax + az) / 2.0);
            let (sx, sz) = (sign(vx), sign(vz));
            let axis = if sx == sz { EdgeAxis::Dp } else { EdgeAxis::Dn };
            for k in 0..n.max(0.0) as i64 {
                let k = k as f64;
                let x = if sx > 0.0 { a[0] + k } else { a[0] - k - 1.0 };
                let z = if sz > 0.0 { a[1] + k } else { a[1] - k - 1.0 };
                edges.push(Edge { axis, x, z }.edit(kind));
            }
            return edges;
        }
        let b = corner(g);
        if ax >= az {
            let mut x = a[0].min(b[0]);
            while x < a[0].max(b[0]) {
                edges.push(
                    Edge {
                        axis: EdgeAxis::H,
                        x,
                        z: a[1],
                    }
                    .edit(kind),
                );
                x += 1.0;
            }
        } else {
            let mut z = a[1].min(b[1]);
            while z < a[1].max(b[1]) {
                edges.push(
                    Edge {
                        axis: EdgeAxis::V,
                        x: a[0],
                        z,
                    }
                    .edit(kind),
                );
                z += 1.0;
            }
        }
        edges
    }

    /// Doors and windows go into an existing wall with a single click; gates onto any edge without a wall.
    fn opening(game: &Game) -> Option<EdgeKind> {
        match game.build.build_tool {
            BuildTool::Door => Some(EdgeKind::Door),
            BuildTool::Window => Some(EdgeKind::Window),
            BuildTool::Gate => Some(EdgeKind::Gate),
            _ => None,
        }
    }

    /// Whether a wall, a fence, a door or a window on an edge would go through a porch or a porch piece.
    fn edge_in_porch(&self, axis: EdgeAxis, x: f64, z: f64) -> bool {
        let Some(world) = &self.world else {
            return false;
        };
        let porches = world.porches.as_deref().map_or(&[][..], |p| &p[..]);
        let pieces = world.porch_pieces.as_deref().map_or(&[][..], |p| &p[..]);
        if is_diagonal(axis) {
            let on = |tiles: Vec<[f64; 2]>| tiles.iter().any(|t| t[0] == x && t[1] == z);
            return porches
                .iter()
                .any(|p| on(porch_rules::porch_tiles(&super::site::porch_of(p))))
                || pieces
                    .iter()
                    .any(|p| porch_rules::covers([p.x, p.z, p.w, p.d], x, z));
        }
        let wall = if axis == EdgeAxis::H {
            Axis::H
        } else {
            Axis::V
        };
        let inner = |tiles: Vec<[f64; 2]>| {
            porch_rules::inner_edges(&tiles)
                .iter()
                .any(|&(a, ex, ez)| a == wall && ex == x && ez == z)
        };
        porches
            .iter()
            .any(|p| inner(porch_rules::porch_tiles(&super::site::porch_of(p))))
            || pieces.iter().any(|p| {
                p.kind != client_base::protocol_world::PorchPieceKind::Post
                    && inner(porch_rules::piece_tiles(&super::site::piece_of(p)))
            })
    }

    /// Walls, Room, Fence and Remove: drawn by dragging (or click-then-click).
    fn drawing(game: &Game) -> bool {
        Self::building(game)
            && matches!(
                game.build.build_tool,
                BuildTool::Wall | BuildTool::Room | BuildTool::Fence | BuildTool::Remove
            )
    }

    /// The walls around the rectangle between corner `a` and the pointer (a line while it's flat).
    fn room(&self, a: Point, g: Point) -> Vec<EdgeEdit> {
        let b = corner(g);
        if a[0] == b[0] || a[1] == b[1] {
            return self.run(a, g, EdgeKind::Wall);
        }
        let (x0, x1) = (a[0].min(b[0]), a[0].max(b[0]));
        let (z0, z1) = (a[1].min(b[1]), a[1].max(b[1]));
        let mut edges = Vec::new();
        let mut x = x0;
        while x < x1 {
            edges.push(
                Edge {
                    axis: EdgeAxis::H,
                    x,
                    z: z0,
                }
                .edit(EdgeKind::Wall),
            );
            edges.push(
                Edge {
                    axis: EdgeAxis::H,
                    x,
                    z: z1,
                }
                .edit(EdgeKind::Wall),
            );
            x += 1.0;
        }
        let mut z = z0;
        while z < z1 {
            edges.push(
                Edge {
                    axis: EdgeAxis::V,
                    x: x0,
                    z,
                }
                .edit(EdgeKind::Wall),
            );
            edges.push(
                Edge {
                    axis: EdgeAxis::V,
                    x: x1,
                    z,
                }
                .edit(EdgeKind::Wall),
            );
            z += 1.0;
        }
        edges
    }

    pub(super) fn edits(&self, g: Point, game: &Game) -> Vec<EdgeEdit> {
        let look = game.build.build_look;
        if let Some(opening) = Self::opening(game) {
            // Doors and windows keep to walls, so passing from one wall tile to the next stays on the wall.
            let edge = (opening != EdgeKind::Gate)
                .then(|| self.nearest_wall(g))
                .flatten()
                .unwrap_or_else(|| self.nearest_edge(g));
            // Gates stand on grid edges (a diagonal under the pointer gives way to the nearest one).
            let e = if opening == EdgeKind::Gate && is_diagonal(edge.axis) {
                grid_edge(g)
            } else {
                edge
            };
            let mut edit = e.edit(opening);
            edit.style = Some(match opening {
                EdgeKind::Door => look.door,
                EdgeKind::Window => look.window,
                _ => look.fence,
            });
            return vec![edit];
        }
        let kind = match game.build.build_tool {
            BuildTool::Remove => EdgeKind::Open,
            BuildTool::Fence => EdgeKind::Fence,
            _ => EdgeKind::Wall,
        };
        let edges = match game.build.build_start {
            // Before the first click: the edge under the cursor.
            None => vec![
                if kind == EdgeKind::Fence {
                    grid_edge(g)
                } else {
                    self.nearest_edge(g)
                }
                .edit(kind),
            ],
            Some(start) if game.build.build_tool == BuildTool::Room => self.room(start, g),
            Some(start) => self.run(start, g, kind),
        };
        // Removing only doors, windows and gates closes them up again (a wall, or the fence with the gate's
        // style); a run with walls or fences in it tears it all down.
        let opened = |e: &EdgeEdit| {
            matches!(
                self.edge_state(edge_of(e)),
                EdgeKind::Door | EdgeKind::Window | EdgeKind::Gate
            )
        };
        if kind == EdgeKind::Open && !edges.is_empty() && edges.iter().all(opened) {
            return edges
                .into_iter()
                .map(|mut e| {
                    e.kind = if self.edge_state(edge_of(&e)) == EdgeKind::Gate {
                        EdgeKind::Fence
                    } else {
                        EdgeKind::Wall
                    };
                    e
                })
                .collect();
        }
        match kind {
            EdgeKind::Fence => edges
                .into_iter()
                .map(|mut e| {
                    e.style = Some(look.fence);
                    e
                })
                .collect(),
            EdgeKind::Wall => edges
                .into_iter()
                .map(|mut e| {
                    (e.cover, e.form) = (Some(look.cover), Some(look.form));
                    e
                })
                .collect(),
            _ => edges,
        }
    }

    pub(super) fn edges_on_home(&self, edges: &[EdgeEdit], game: &Game) -> bool {
        let Some(h) = self.home(game) else {
            return false;
        };
        edges.iter().all(|e| match e.axis {
            EdgeAxis::H => e.x >= h.x && e.x < h.x + h.w && e.z >= h.z && e.z <= h.z + h.d,
            EdgeAxis::V => e.x >= h.x && e.x <= h.x + h.w && e.z >= h.z && e.z < h.z + h.d,
            _ => e.x >= h.x && e.x < h.x + h.w && e.z >= h.z && e.z < h.z + h.d,
        })
    }

    /// Whether walls, doors and windows may go on `edges` at home: on its lot, and in a flat between two of its own
    /// tiles (its outer walls are the building's). Says why not in a flat (`build_why`).
    pub(super) fn edges_buildable(&self, edges: &[EdgeEdit], game: &mut Game) -> bool {
        if !self.edges_on_home(edges, game) {
            return false;
        }
        let Some(h) = self.home(game) else {
            return true;
        };
        if !self.home_flat(game) {
            return true;
        }
        let inside = edges.iter().all(|e| match e.axis {
            EdgeAxis::H => e.z > h.z && e.z < h.z + h.d,
            EdgeAxis::V => e.x > h.x && e.x < h.x + h.w,
            _ => true,
        });
        if !inside {
            game.build.build_why = Some(client_logic::flat_build::FLAT_WALLS.into());
        }
        inside
    }

    /// Diagonal walls can't cross furniture, nor a tile that has a diagonal the other way.
    fn diagonals_fit(&self, edges: &[EdgeEdit], game: &Game) -> bool {
        let shapes = super::Shapes(&self.content);
        edges.iter().all(|e| {
            if !is_diagonal(e.axis) || e.kind == EdgeKind::Open {
                return true;
            }
            if self.diagonal_at(e.x, e.z).is_some_and(|o| o != e.axis) {
                return false;
            }
            // Nor through the body of something standing off its tiles.
            !game.place.objects.iter().any(|o| {
                let inside = e.x >= o.x && e.z >= o.z && e.x < o.x + o.w && e.z < o.z + o.d;
                inside || {
                    let size = surf::own_size(&shapes, &super::placed(o));
                    let b = super::buy::body_box(
                        o.x,
                        o.z,
                        o.w,
                        o.d,
                        o.rot,
                        o.offset.unwrap_or([0.0, 0.0]),
                        size,
                    );
                    super::buy::body_crosses(b, e.x, e.z, e.axis)
                }
            })
        })
    }

    /// Price of a door or window style (the plain price without styles in content).
    fn style_price(&self, door: bool, style: Option<f64>, game: &Game) -> f64 {
        let prices = game.place.catalog.as_ref().map(|c| &c.build);
        let s = style.unwrap_or(0.0) as usize;
        let own = if door {
            self.content.door_styles.get(s).and_then(|d| d.price)
        } else {
            self.content.window_styles.get(s).and_then(|w| w.price)
        };
        own.unwrap_or_else(|| {
            if door {
                prices.map_or(0.0, |p| p.door)
            } else {
                prices.map_or(0.0, |p| p.window)
            }
        })
    }

    /// A metre of fence in a style; a gate adds the gate price.
    fn fence_price(&self, style: Option<f64>, gate: bool, game: &Game) -> f64 {
        let prices = game.place.catalog.as_ref().map(|c| &c.build);
        let metre = self
            .content
            .fence_styles
            .get(style.unwrap_or(0.0) as usize)
            .and_then(|f| f.price)
            .or_else(|| prices.and_then(|p| p.fence))
            .unwrap_or(0.0);
        metre
            + if gate {
                prices.and_then(|p| p.gate).unwrap_or(0.0)
            } else {
                0.0
            }
    }

    pub(super) fn cover_price(&self, cover: Option<f64>) -> f64 {
        match cover {
            Some(c) if c != 0.0 => self
                .content
                .wall_coverings
                .get(c as usize - 1)
                .and_then(|w| w.price)
                .unwrap_or(0.0),
            _ => 0.0,
        }
    }

    /// What the simulation will charge (see `World::build`): only edges that change cost anything.
    pub(super) fn cost(&self, edges: &[EdgeEdit], game: &Game) -> f64 {
        let Some(prices) = game.place.catalog.as_ref().map(|c| &c.build) else {
            return 0.0;
        };
        let diagonal_wall = prices
            .diagonal_wall
            .unwrap_or_else(|| js::round(prices.wall * 1.414));
        edges.iter().fold(0.0, |sum, e| {
            let state = self.edge_state(edge_of(e));
            let wall = if is_diagonal(e.axis) {
                diagonal_wall
            } else {
                prices.wall
            };
            // Removing a diagonal that runs the other way (or isn't there) changes nothing.
            if e.kind == EdgeKind::Open {
                return sum
                    + if state == EdgeKind::Open {
                        0.0
                    } else {
                        prices.remove
                    };
            }
            let old = self.look_of(edge_of(e));
            let gate = e.kind == EdgeKind::Gate;
            if state == e.kind {
                // Rebuilt in another form, or replaced by another style.
                return sum
                    + match e.kind {
                        EdgeKind::Wall => {
                            if e.form.is_some() && e.form.unwrap_or(0.0) != old.form.unwrap_or(0.0)
                            {
                                wall
                            } else {
                                0.0
                            }
                        }
                        EdgeKind::Fence | EdgeKind::Gate => {
                            if e.style.unwrap_or(0.0) != old.style.unwrap_or(0.0) {
                                self.fence_price(e.style, gate, game)
                            } else {
                                0.0
                            }
                        }
                        _ => {
                            if e.style.or(old.style).unwrap_or(0.0) != old.style.unwrap_or(0.0) {
                                self.style_price(e.kind == EdgeKind::Door, e.style, game)
                            } else {
                                0.0
                            }
                        }
                    };
            }
            sum + match e.kind {
                EdgeKind::Wall => {
                    wall + if state == EdgeKind::Open {
                        2.0 * self.cover_price(e.cover)
                    } else {
                        0.0
                    }
                }
                EdgeKind::Fence | EdgeKind::Gate => self.fence_price(e.style, gate, game),
                _ => self.style_price(e.kind == EdgeKind::Door, e.style, game),
            }
        })
    }

    // ---- Paint -----------------------------------------------------------------------

    /// Room on side `side` (0: -z / -x / half 0) of a wall (outdoors: 0).
    fn room_beside(&self, e: Edge, side: u8) -> f64 {
        if is_diagonal(e.axis) {
            return self
                .halves
                .get(&(e.x as i32, e.z as i32))
                .map_or(0.0, |h| h[side as usize]);
        }
        let s = side != 0;
        let (tx, tz) = if e.axis == EdgeAxis::H {
            (e.x, if s { e.z } else { e.z - 1.0 })
        } else {
            (if s { e.x } else { e.x - 1.0 }, e.z)
        };
        if let Some(h) = self.halves.get(&(tx as i32, tz as i32)) {
            // The half of a split tile that touches this edge.
            let dp = self.diagonal_at(tx, tz) == Some(EdgeAxis::Dp);
            let half = if e.axis == EdgeAxis::H {
                if s { 0 } else { 1 }
            } else if s {
                if dp { 1 } else { 0 }
            } else if dp {
                0
            } else {
                1
            };
            return h[half];
        }
        if tx < 0.0 || tz < 0.0 || tx >= self.width {
            return 0.0;
        }
        self.room_index(tx, tz).map_or(0.0, f64::from)
    }

    /// Which side of the wall nearest the pointer the pointer is on (None: no wall there).
    pub(super) fn face_side(&self, g: Point) -> Option<u8> {
        let e = self.nearest_edge(g);
        if self.edge_state(e) == EdgeKind::Open {
            return None;
        }
        let (fx, fz) = (g[0] - e.x, g[1] - e.z);
        // Face 0 looks towards -z (h), -x (v), or the tile's half 0 (the -z side of a diagonal).
        let side = match e.axis {
            EdgeAxis::H => g[1] >= e.z,
            EdgeAxis::V => g[0] >= e.x,
            EdgeAxis::Dp => fz >= fx,
            EdgeAxis::Dn => fz >= 1.0 - fx,
        };
        Some(u8::from(side))
    }

    /// The wall face nearest the pointer, on the pointer's side of the wall.
    fn face_at(&self, g: Point, game: &Game) -> Option<PaintFace> {
        let side = self.face_side(g)?;
        let e = self.nearest_edge(g);
        Some(PaintFace {
            axis: e.axis,
            x: e.x,
            z: e.z,
            side,
            covering: game.build.build_look.cover,
            half: self.half(e),
        })
    }

    pub(super) fn half(&self, e: Edge) -> bool {
        self.edge_state(e) == EdgeKind::Wall && self.look_of(e).form.is_some_and(|f| f != 0.0)
    }

    /// Every face on the home lot that looks into the same room as `face` (outdoors: the house's outside).
    fn room_faces(&self, face: &PaintFace, game: &Game) -> Vec<PaintFace> {
        let room = self.room_beside(face.edge(), face.side);
        let mut out = Vec::new();
        if self.home(game).is_none() {
            return out;
        }
        for &((a, x, z), state) in &self.edges.list {
            if state == EdgeKind::Open {
                continue;
            }
            let e = Edge {
                axis: axis_of(a),
                x: f64::from(x),
                z: f64::from(z),
            };
            if !self.edges_on_home(&[e.edit(EdgeKind::Wall)], game) {
                continue;
            }
            for side in [0, 1] {
                if self.room_beside(e, side) == room {
                    out.push(PaintFace {
                        axis: e.axis,
                        x: e.x,
                        z: e.z,
                        side,
                        covering: face.covering,
                        half: self.half(e),
                    });
                }
            }
        }
        out
    }

    fn paint_cost(&self, faces: &[PaintFace]) -> f64 {
        faces.iter().fold(0.0, |sum, f| {
            let had = self
                .look_of(f.edge())
                .faces
                .map_or(0.0, |x| x[f.side as usize]);
            sum + if had != f.covering {
                self.cover_price(Some(f.covering))
            } else {
                0.0
            }
        })
    }

    fn on_home_face(&self, f: &PaintFace, game: &Game) -> bool {
        self.edges_on_home(&[f.edge().edit(EdgeKind::Wall)], game)
    }

    fn hover_paint(&mut self, g: Point, game: &mut Game) {
        let face = self.face_at(g, game);
        let mut faces = match (&mut self.painting, face) {
            (Some(painting), face) => {
                if let Some(f) = face
                    && !painting
                        .iter()
                        .any(|p| p.axis == f.axis && p.x == f.x && p.z == f.z && p.side == f.side)
                {
                    painting.push(f);
                }
                painting.clone()
            }
            (None, Some(f)) if self.shift => self.room_faces(&f, game),
            (None, Some(f)) => vec![f],
            (None, None) => Vec::new(),
        };
        faces.retain(|f| self.on_home_face(f, game));
        let cover = game.build.build_look.cover;
        let shown: Vec<PaintPreviewFace> = faces
            .iter()
            .map(|f| PaintPreviewFace {
                axis: f.axis,
                x: f.x,
                z: f.z,
                side: f.side,
                half: f.half,
            })
            .collect();
        self.set_paint((!shown.is_empty()).then_some((shown, cover)));
        let cost = if game.place.creative {
            0.0
        } else {
            self.paint_cost(&faces)
        };
        let n = faces.len() as f64;
        let valid = n > 0.0 && game.affords(cost);
        let b = &game.build;
        if b.build_cost != cost
            || b.paint_faces != n
            || b.build_edges != n
            || b.build_valid != valid
        {
            let b = &mut *game.build;
            (b.build_cost, b.paint_faces, b.build_edges, b.build_valid) = (cost, n, n, valid);
        }
    }

    fn commit_paint(&mut self, ground: Option<Point>, game: &Game, out: &mut Vec<Effect>) {
        let mut faces = self.painting.take().unwrap_or_default();
        if faces.is_empty()
            && let Some(g) = ground
            && let Some(face) = self.face_at(g, game)
        {
            if self.shift {
                faces.extend(self.room_faces(&face, game));
            } else {
                faces.push(face);
            }
        }
        let on_home: Vec<FacePaint> = faces
            .iter()
            .filter(|f| self.on_home_face(f, game))
            .map(|f| FacePaint {
                axis: f.axis,
                x: f.x,
                z: f.z,
                side: f.side,
                covering: f.covering,
            })
            .collect();
        if !on_home.is_empty() {
            send(
                out,
                Command::Paint {
                    household: game.people.home,
                    faces: on_home,
                },
            );
        }
    }

    // ---- Floor -----------------------------------------------------------------------

    fn on_home_tile(&self, t: Point, game: &Game) -> bool {
        self.home(game).is_some_and(|h| h.on(t[0], t[1]))
    }

    /// Whether the Floor tool lays `covering` on tile (x, z), as the simulation's `paint_floor` takes it: on the
    /// home lot, indoors a floor, outdoors on a house's ground storey (not a flat's) paving (an `outdoor` covering);
    /// 0, the room's own floor or the lawn, either (outdoors only where something is laid, to take it up).
    fn floorable(&self, x: f64, z: f64, covering: f64, game: &Game) -> bool {
        if !self.on_home_tile([x, z], game) {
            return false;
        }
        let indoors = self.indoors(x, z);
        if !indoors && (game.place.storey != 0.0 || self.home_flat(game)) {
            return false;
        }
        if covering == 0.0 {
            return indoors || self.floor_at([x, z]) != 0.0;
        }
        let paving = (self.content.floor_coverings)
            .get(covering as usize - 1)
            .is_some_and(|f| f.outdoor);
        paving != indoors
    }

    /// Tiles the Floor tool covers: the rectangle from the drag's start tile to the pointer's, or the tile under
    /// the pointer (Shift: every tile of its room; outdoors, where there is no room, just that tile). Only the tiles
    /// the covering may go on (`floorable`): a drag over a room and its garden lays a floor in the room or paving in
    /// the garden, by which the covering is.
    fn floor_tiles(&self, g: Point, game: &Game) -> Vec<FloorPaint> {
        let covering = game.build.build_look.floor;
        let at = tile_of(g);
        let mut out = Vec::new();
        let mut add = |x: f64, z: f64| {
            if self.floorable(x, z, covering, game) {
                out.push(FloorPaint { x, z, covering });
            }
        };
        if let Some(s) = self.floor_start {
            let mut z = s[1].min(at[1]);
            while z <= s[1].max(at[1]) {
                let mut x = s[0].min(at[0]);
                while x <= s[0].max(at[0]) {
                    add(x, z);
                    x += 1.0;
                }
                z += 1.0;
            }
        } else if self.shift && self.indoors(at[0], at[1]) {
            let room = self.room_index(at[0], at[1]);
            if let Some(h) = self.home(game) {
                let mut z = h.z;
                while z < h.z + h.d {
                    let mut x = h.x;
                    while x < h.x + h.w {
                        if self.room_index(x, z) == room {
                            add(x, z);
                        }
                        x += 1.0;
                    }
                    z += 1.0;
                }
            }
        } else {
            add(at[0], at[1]);
        }
        out
    }

    fn floor_cost(&self, tiles: &[FloorPaint]) -> f64 {
        tiles.iter().fold(0.0, |sum, t| {
            let changes = self.floor_at([t.x, t.z]) != t.covering && t.covering != 0.0;
            sum + if changes {
                self.content
                    .floor_coverings
                    .get(t.covering as usize - 1)
                    .and_then(|f| f.price)
                    .unwrap_or(0.0)
            } else {
                0.0
            }
        })
    }

    fn hover_floor(&mut self, g: Point, game: &mut Game) {
        let tiles = self.floor_tiles(g, game);
        let floor = game.build.build_look.floor;
        let shown: Vec<[f64; 2]> = tiles.iter().map(|t| [t.x, t.z]).collect();
        self.set_floor((!shown.is_empty()).then_some((shown, floor)));
        let cost = if game.place.creative {
            0.0
        } else {
            self.floor_cost(&tiles)
        };
        let n = tiles.len() as f64;
        let valid = n > 0.0 && game.affords(cost);
        let b = &game.build;
        if b.build_cost != cost
            || b.floor_tiles != n
            || b.build_edges != n
            || b.build_valid != valid
        {
            let b = &mut *game.build;
            (b.build_cost, b.floor_tiles, b.build_edges, b.build_valid) = (cost, n, n, valid);
        }
    }

    fn commit_floor(&mut self, ground: Option<Point>, game: &Game, out: &mut Vec<Effect>) {
        let tiles = ground
            .map(|g| self.floor_tiles(g, game))
            .unwrap_or_default();
        self.floor_start = None;
        if !tiles.is_empty() {
            send(
                out,
                Command::PaintFloor {
                    household: game.people.home,
                    tiles,
                },
            );
        }
    }

    // ---- Move room -------------------------------------------------------------------

    /// The room on a tile of the home lot (0: outdoors, or not on the lot).
    fn room_at(&self, t: Point, game: &Game) -> f64 {
        if !self.on_home_tile(t, game) {
            return 0.0;
        }
        match self.halves.get(&(t[0] as i32, t[1] as i32)) {
            Some(h) => {
                if h[0] != 0.0 {
                    h[0]
                } else {
                    h[1]
                }
            }
            None => self.room_index(t[0], t[1]).map_or(0.0, f64::from),
        }
    }

    /// Every tile of a room on the home lot (a split tile counts if either half is the room).
    fn room_tiles(&self, room: f64, game: &Game) -> Vec<Point> {
        let mut tiles = Vec::new();
        let Some(h) = self.home(game).filter(|_| room != 0.0) else {
            return tiles;
        };
        let mut z = h.z;
        while z < h.z + h.d {
            let mut x = h.x;
            while x < h.x + h.w {
                let ours = match self.halves.get(&(x as i32, z as i32)) {
                    Some(hv) => hv.contains(&room),
                    None => self.room_index(x, z).map(f64::from) == Some(room),
                };
                if ours {
                    tiles.push([x, z]);
                }
                x += 1.0;
            }
            z += 1.0;
        }
        tiles
    }

    /// The walls, doors and windows of a room (edges touching its tiles), moved by `(dx, dz)`.
    fn room_edges(&self, tiles: &[Point], dx: f64, dz: f64) -> Vec<EdgeEdit> {
        let in_room: std::collections::HashSet<(i32, i32)> =
            tiles.iter().map(|t| (t[0] as i32, t[1] as i32)).collect();
        let mut edges = Vec::new();
        for &((a, x, z), kind) in &self.edges.list {
            if !matches!(kind, EdgeKind::Wall | EdgeKind::Door | EdgeKind::Window) {
                continue;
            }
            let axis = axis_of(a);
            let sides: Vec<(i32, i32)> = match axis {
                EdgeAxis::H => vec![(x, z - 1), (x, z)],
                EdgeAxis::V => vec![(x - 1, z), (x, z)],
                _ => vec![(x, z)],
            };
            if sides.iter().any(|s| in_room.contains(s)) {
                let e = Edge {
                    axis,
                    x: f64::from(x),
                    z: f64::from(z),
                };
                let mut edit = Edge {
                    axis,
                    x: e.x + dx,
                    z: e.z + dz,
                }
                .edit(kind);
                edit.form = self.look_of(e).form;
                edges.push(edit);
            }
        }
        edges
    }

    /// Move room: the room under the pointer, or the one in hand where it would land.
    fn hover_move(&mut self, g: Point, game: &mut Game) {
        let t = tile_of(g);
        if game.build.build_cost != 0.0 {
            game.build.build_cost = 0.0;
        }
        let Some((tiles, at)) = self.carrying.clone() else {
            let tiles = self.room_tiles(self.room_at(t, game), game);
            let valid = !tiles.is_empty();
            self.set_floor((!tiles.is_empty()).then_some((tiles, 0.0)));
            self.set_edges(&[], true);
            if game.build.build_valid != valid {
                game.build.build_valid = valid;
            }
            return;
        };
        let (dx, dz) = (t[0] - at[0], t[1] - at[1]);
        let own: std::collections::HashSet<(i32, i32)> =
            tiles.iter().map(|p| (p[0] as i32, p[1] as i32)).collect();
        let moved: Vec<Point> = tiles.iter().map(|p| [p[0] + dx, p[1] + dz]).collect();
        // The simulation re-checks everything (furniture in the way, nobody shut in).
        let valid = moved.iter().all(|p| {
            self.on_home_tile(*p, game)
                && (own.contains(&(p[0] as i32, p[1] as i32))
                    || (self.room_at(*p, game) == 0.0 && self.diagonal_at(p[0], p[1]).is_none()))
        });
        self.set_floor((!moved.is_empty()).then_some((moved, 0.0)));
        let edges = self.room_edges(&tiles, dx, dz);
        self.set_edges(&edges, valid);
        if game.build.build_valid != valid {
            game.build.build_valid = valid;
        }
    }

    pub(super) fn hover_build(&mut self, g: Point, game: &mut Game) {
        let tool = game.build.build_tool;
        // The Roof tool is used from its panel, and so are blueprints.
        if tool == BuildTool::Roof || tool == BuildTool::Blueprint {
            return self.clear(game);
        }
        match tool {
            BuildTool::Move => return self.hover_move(g, game),
            BuildTool::Paint => return self.hover_paint(g, game),
            BuildTool::Floor => return self.hover_floor(g, game),
            _ => {}
        }
        let edges = self.edits(g, game);
        let cost = if game.place.creative {
            0.0
        } else {
            self.cost(&edges, game)
        };
        // Doors and windows need a full-height wall to go into; fences and gates never go into walls.
        let walled = |e: &EdgeEdit| {
            matches!(
                self.edge_state(edge_of(e)),
                EdgeKind::Wall | EdgeKind::Door | EdgeKind::Window
            )
        };
        let fenced = tool == BuildTool::Fence || tool == BuildTool::Gate;
        let in_wall = if fenced {
            edges.iter().all(|e| !walled(e))
        } else {
            Self::opening(game).is_none()
                || edges.iter().all(|e| {
                    let s = self.edge_state(edge_of(e));
                    s != EdgeKind::Open && !(s == EdgeKind::Wall && self.half(edge_of(e)))
                })
        };
        // (Nor through a garage or a porch: the simulation keeps walls and fences out of them.)
        let garages = self.world.as_ref().and_then(|w| w.garages.clone());
        let garaged = edges.iter().any(|e| {
            e.kind != EdgeKind::Open
                && garages.iter().flat_map(|g| g.iter()).any(|g| {
                    client_worldgen::garage::edge_in_garage(
                        &super::site::plan_of(g),
                        e.axis,
                        e.x,
                        e.z,
                    )
                })
        });
        let porched = edges
            .iter()
            .any(|e| e.kind != EdgeKind::Open && self.edge_in_porch(e.axis, e.x, e.z));
        if game.build.build_why.is_some() {
            game.build.build_why = None;
        }
        let valid = in_wall
            && !garaged
            && !porched
            && self.edges_buildable(&edges, game)
            && self.diagonals_fit(&edges, game)
            && game.affords(cost);
        self.set_edges(&edges, valid);
        let n = edges.len() as f64;
        let wall_up = tool == BuildTool::Remove
            && !edges.is_empty()
            && edges
                .iter()
                .all(|e| matches!(e.kind, EdgeKind::Wall | EdgeKind::Fence));
        let end = corner(g);
        let room = match game.build.build_start {
            Some(s) if tool == BuildTool::Room && s[0] != end[0] && s[1] != end[1] => {
                Some([(end[0] - s[0]).abs(), (end[1] - s[1]).abs()])
            }
            _ => None,
        };
        let b = &game.build;
        if b.build_cost != cost
            || b.build_edges != n
            || b.build_valid != valid
            || b.build_wall_up != wall_up
            || b.build_room != room
        {
            let b = &mut *game.build;
            (
                b.build_cost,
                b.build_edges,
                b.build_valid,
                b.build_wall_up,
                b.build_room,
            ) = (cost, n, valid, wall_up, room);
        }
    }

    fn commit(&mut self, g: Point, game: &mut Game, out: &mut Vec<Effect>) {
        let edits = self.edits(g, game);
        game.build.build_start = None;
        if !edits.is_empty() {
            send(
                out,
                Command::Build {
                    household: game.people.home,
                    edits,
                },
            );
        }
        self.clear(game);
    }

    pub(super) fn click_build(&mut self, g: Point, game: &mut Game, out: &mut Vec<Effect>) {
        let tool = game.build.build_tool;
        if matches!(
            tool,
            BuildTool::Roof | BuildTool::Blueprint | BuildTool::Move
        ) {
            return;
        }
        if Self::opening(game).is_some() {
            self.opening_sel = None;
            let edits = self.edits(g, game);
            send(
                out,
                Command::Build {
                    household: game.people.home,
                    edits,
                },
            );
            return;
        }
        if game.build.build_start.is_none() {
            game.build.build_start = Some(corner(g));
            return self.hover_build(g, game);
        }
        self.commit(g, game, out);
    }

    /// Left press with a wall or remove tool on the lot: starts a run at the nearest corner (or, with a start
    /// already set by a click, finishes it on release). True when the gesture belongs to drawing.
    pub(super) fn press_at(&mut self, ground: Option<Point>, game: &mut Game) -> bool {
        // (Buy mode: things are moved with clicks, not dragged.)
        if game.furnishing() {
            return false;
        }
        if Self::opening_tool(game) && self.press_opening(ground, game) {
            return true;
        }
        let Some(g) = ground else { return false };
        let tool = game.build.build_tool;
        let building = Self::building(game);
        if building && tool == BuildTool::Floor {
            // Floor: a drag covers the rectangle of tiles it spans; a click, one tile (Shift: the room).
            (self.pressed, self.dropped) = (true, false);
            self.floor_start = (!self.shift).then(|| tile_of(g));
            self.set_left_drag(false);
            self.hover_floor(g, game);
            return true;
        }
        if building && tool == BuildTool::Paint {
            // Paint: a drag covers every face it passes; a click, one (Shift: a room).
            (self.pressed, self.dropped) = (true, false);
            self.painting = (!self.shift).then(Vec::new);
            self.set_left_drag(false);
            self.hover_paint(g, game);
            return true;
        }
        if building && tool == BuildTool::Move {
            // Move room: pick the room up; it lands where the pointer is let go.
            let at = tile_of(g);
            let room = self.room_at(at, game);
            if room == 0.0 {
                return false;
            }
            self.carrying = Some((self.room_tiles(room, game), at));
            (self.pressed, self.dropped) = (true, false);
            self.set_left_drag(false);
            self.hover_move(g, game);
            return true;
        }
        if building && tool == BuildTool::Gate {
            // A gate goes onto the edge under the pointer, by a click or by a drag: the press is taken (a drag
            // that previews a gate never pans the camera) and `release_at` puts it down.
            (self.pressed, self.dropped) = (true, false);
            self.fresh = true;
            self.last_ground = Some(g);
            self.set_left_drag(false);
            self.hover_build(g, game);
            return true;
        }
        if !Self::drawing(game) {
            return false;
        }
        (self.pressed, self.dropped) = (true, false);
        self.fresh = game.build.build_start.is_none();
        if self.fresh {
            game.build.build_start = Some(corner(g));
        }
        self.last_ground = Some(g);
        self.set_left_drag(false);
        self.hover_build(g, game);
        true
    }

    /// End of a drawing press: a drag builds the run; a click without moving only sets the start.
    pub(super) fn release_at(
        &mut self,
        ground: Option<Point>,
        moved: bool,
        game: &mut Game,
        out: &mut Vec<Effect>,
    ) {
        if self.release_opening(game, out) {
            return;
        }
        if !self.pressed {
            return;
        }
        self.pressed = false;
        self.set_left_drag(true);
        if self.dropped {
            self.dropped = false;
            self.painting = None;
            self.floor_start = None;
            self.carrying = None;
            return;
        }
        // A gate goes onto the edge under the pointer on release (the press took the gesture, so a click's own
        // click never comes: a click and a drag both build here).
        if game.build.build_tool == BuildTool::Gate {
            if let Some(g) = ground.or(self.last_ground) {
                self.opening_sel = None;
                let edits = self.edits(g, game);
                send(
                    out,
                    Command::Build {
                        household: game.people.home,
                        edits,
                    },
                );
                self.clear(game);
                self.hover_build(g, game);
            }
            return;
        }
        if let Some((tiles, at)) = self.carrying.take() {
            let _ = tiles;
            if let Some(g) = ground.or(self.last_hover) {
                let t = tile_of(g);
                let (dx, dz) = (t[0] - at[0], t[1] - at[1]);
                if dx != 0.0 || dz != 0.0 {
                    send(
                        out,
                        Command::MoveRoom {
                            household: game.people.home,
                            x: at[0],
                            z: at[1],
                            dx,
                            dz,
                        },
                    );
                }
            }
            self.clear(game);
            if let Some(g) = ground {
                self.hover_move(g, game);
            }
            return;
        }
        let tool = game.build.build_tool;
        if Self::building(game) && tool == BuildTool::Floor {
            self.commit_floor(ground.or(self.last_hover), game, out);
            if let Some(g) = ground {
                self.hover_floor(g, game);
            }
            return;
        }
        if Self::building(game) && tool == BuildTool::Paint {
            self.commit_paint(ground, game, out);
            if let Some(g) = ground {
                self.hover_paint(g, game);
            }
            return;
        }
        let (Some(g), Some(start)) = (ground.or(self.last_ground), game.build.build_start) else {
            return;
        };
        if !Self::drawing(game) {
            return;
        }
        let end = corner(g);
        if self.fresh && !moved && tool == BuildTool::Remove {
            // Remove: a click on a door or window walls it up at once.
            let e = self.nearest_edge(g);
            if matches!(self.edge_state(e), EdgeKind::Door | EdgeKind::Window) {
                game.build.build_start = None;
                send(
                    out,
                    Command::Build {
                        household: game.people.home,
                        edits: vec![e.edit(EdgeKind::Wall)],
                    },
                );
                self.clear(game);
                return self.hover_build(g, game);
            }
        }
        // A press without a drag (or back onto the start corner) keeps the start for click-then-click.
        if self.fresh && (!moved || (end[0] == start[0] && end[1] == start[1])) {
            return self.hover_build(g, game);
        }
        self.commit(g, game, out);
        self.hover_build(g, game);
    }
}

/// The straight grid edge nearest a ground point (fences and gates ignore diagonals).
fn grid_edge(g: Point) -> Edge {
    let fx = g[0] - g[0].floor();
    let fz = g[1] - g[1].floor();
    if fz.min(1.0 - fz) <= fx.min(1.0 - fx) {
        Edge {
            axis: EdgeAxis::H,
            x: g[0].floor(),
            z: js::round(g[1]),
        }
    } else {
        Edge {
            axis: EdgeAxis::V,
            x: js::round(g[0]),
            z: g[1].floor(),
        }
    }
}
