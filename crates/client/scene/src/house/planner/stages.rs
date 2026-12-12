//! The stages of `HousePlanner::build`: edges and looks, the room scan, walls, floors, railings, roofs, the shadow
//! ceiling, the garden and the meshes.

use std::collections::HashSet;

use super::*;

/// What the room scan of a storey finds.
pub(super) struct Rooms {
    pub(super) occupied: HashSet<i64>,
    pub(super) kinds: HashMap<i64, RoomKind>,
    pub(super) room_tiles: Ordered<i64, RoomTile>,
    /// `[min_x, min_z, max_x, max_z]` of the indoor tiles in view (infinite when none).
    pub(super) extent: [f64; 4],
    pub(super) layout: StoreyLayout,
    pub(super) scheme: Scheme,
}

/// The meshes built outside `Build`'s own buckets, in the order they become parts.
pub(super) struct LooseParts {
    pub(super) finish: Ordered<String, Geo>,
    pub(super) railings: Geo,
    pub(super) roof: Geo,
    pub(super) roof_trim: Geo,
    pub(super) gables: Geo,
    pub(super) lid: Geo,
}

/// Each edge's look, by `key3`.
type EdgeLooks = HashMap<(u8, i64, i64), Look>;

/// The edges in view (standing ones included), the storey's own edges for a preview, and the edges' looks.
pub(super) fn gather_edges(
    world: &WorldStructure,
    view: Option<&ViewRect>,
    storey: &StoreyBuild,
    w: f64,
) -> (Edges, Option<Edges>, EdgeLooks) {
    let edge_in_view = |axis: Axis, x: f64, z: f64| {
        view.is_none_or(|v| {
            if axis == Axis::H {
                x >= v.x && x < v.x + v.w && z >= v.z && z <= v.z + v.d
            } else {
                x >= v.x && x <= v.x + v.w && z >= v.z && z < v.z + v.d
            }
        })
    };
    let mut edges = Edges::new(w + 8.0);
    for e in &world.walls {
        if edge_in_view(e.axis, e.x, e.z) {
            edges.set(e.axis, e.x, e.z, EdgeKind::Wall);
        }
    }
    for o in &world.openings {
        if edge_in_view(o.edge.axis, o.edge.x, o.edge.z) {
            edges.set(o.edge.axis, o.edge.x, o.edge.z, kind_of(o.kind));
        }
    }
    let own = storey.standing.map(|_| {
        let mut own = Edges::new(w + 8.0);
        for e in world
            .walls
            .iter()
            .chain(world.openings.iter().map(|o| &o.edge))
        {
            own.set(e.axis, e.x, e.z, EdgeKind::Wall);
        }
        own
    });
    let standing_walls: Vec<&WallEdge> = match (&own, storey.standing) {
        (Some(own), Some(s)) => s
            .walls
            .iter()
            .filter(|e| edge_in_view(e.axis, e.x, e.z) && own.get(e.axis, e.x, e.z).is_none())
            .collect(),
        _ => Vec::new(),
    };
    let standing_openings: Vec<&client_base::protocol_build::Opening> =
        match (&own, storey.standing) {
            (Some(own), Some(s)) => s
                .openings
                .iter()
                .filter(|o| {
                    edge_in_view(o.edge.axis, o.edge.x, o.edge.z)
                        && own.get(o.edge.axis, o.edge.x, o.edge.z).is_none()
                })
                .collect(),
            _ => Vec::new(),
        };
    for e in &standing_walls {
        edges.set(e.axis, e.x, e.z, EdgeKind::Wall);
    }
    for o in &standing_openings {
        edges.set(o.edge.axis, o.edge.x, o.edge.z, kind_of(o.kind));
    }
    let near_view = |x: f64, z: f64| {
        view.is_none_or(|v| {
            x >= v.x - 2.0 && z >= v.z - 2.0 && x <= v.x + v.w + 2.0 && z <= v.z + v.d + 2.0
        })
    };
    let mut looks: HashMap<(u8, i64, i64), Look> = HashMap::new();
    for e in standing_walls.iter().copied().chain(world.walls.iter()) {
        if (e.faces.is_some() || e.form.is_some_and(|f| f != 0.0)) && near_view(e.x, e.z) {
            looks.insert(
                key3(e.axis, e.x, e.z),
                Look {
                    faces: e.faces,
                    form: e.form,
                    ..Look::default()
                },
            );
        }
    }
    for o in standing_openings
        .iter()
        .copied()
        .chain(world.openings.iter())
    {
        if (o.style.is_some_and(|s| s != 0.0) || o.sill.is_some() || o.head.is_some())
            && near_view(o.edge.x, o.edge.z)
        {
            let k = key3(o.edge.axis, o.edge.x, o.edge.z);
            let was = looks.get(&k).copied().unwrap_or_default();
            looks.insert(
                k,
                Look {
                    style: o.style,
                    sill: o.sill,
                    head: o.head,
                    ..was
                },
            );
        }
    }
    (edges, own, looks)
}

impl HousePlanner {
    /// Scans the rooms in view: furnished tiles, each room's kind and area, the indoor extent and the house's scheme.
    pub(super) fn rooms(
        &self,
        world: &WorldStructure,
        view: Option<&ViewRect>,
        diag_at: &HashMap<i64, &DiagonalWall>,
        standing_at: &Option<HashMap<i64, &DiagonalWall>>,
    ) -> Rooms {
        let (w, d) = (world.width, world.depth);
        let room = |x: f64, z: f64| -> f64 {
            if x >= 0.0 && z >= 0.0 && x < w && z < d {
                world.rooms.get((z * w + x) as usize).copied().unwrap_or(0) as f64
            } else {
                0.0
            }
        };
        let in_view = |x: f64, z: f64| {
            view.is_none_or(|v| x >= v.x && z >= v.z && x < v.x + v.w && z < v.z + v.d)
        };
        let mut occupied = std::collections::HashSet::new();
        let mut room_defs: HashMap<i64, Vec<&str>> = HashMap::new();
        for o in world.objects.iter().filter(|o| in_view(o.x, o.z)) {
            let mut z = o.z;
            while z < o.z + o.d {
                let mut x = o.x;
                while x < o.x + o.w {
                    occupied.insert((z * w + x) as i64);
                    let r = room(x, z);
                    if r != 0.0 {
                        room_defs.entry(r as i64).or_default().push(&o.def);
                    }
                    x += 1.0;
                }
                z += 1.0;
            }
        }
        let layout = layout_of(world);
        let lot = view.map(|v| lot_origin(&layout, v));
        let viewed = lot.and_then(|l| world.plots.iter().find(|p| p.x == l[0] && p.z == l[1]));
        let [lx, lz] = lot.unwrap_or([0.0, 0.0]);
        let scheme = self.scheme_with(house_scheme(lx, lz), viewed.and_then(|p| p.roof));
        let kind_of_room = |r: f64| -> RoomKind {
            let Some(defs) = room_defs.get(&(r as i64)) else {
                return RoomKind::Living;
            };
            let has = |ids: &[&str]| ids.iter().any(|id| defs.contains(id));
            if has(&BATH) {
                RoomKind::Bath
            } else if has(&LIVING) {
                RoomKind::Living
            } else if has(&BEDROOM) && !has(&KITCHEN) {
                RoomKind::Bedroom
            } else if has(&KITCHEN) && !has(&BEDROOM) {
                RoomKind::Kitchen
            } else {
                RoomKind::Living
            }
        };
        let mut kinds: HashMap<i64, RoomKind> = HashMap::new();
        let mut room_tiles: Ordered<i64, RoomTile> = Ordered::default();
        let (mut min_x, mut min_z, mut max_x, mut max_z) = (
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        );
        let mut add_area = |r: f64, n: f64, cx: f64, cz: f64| {
            kinds.entry(r as i64).or_insert_with(|| kind_of_room(r));
            let t = room_tiles.entry(r as i64, RoomTile::default);
            t.n += n;
            t.sx += cx * n;
            t.sz += cz * n;
        };
        let diagonal0 = |x: f64, z: f64| -> Option<&DiagonalWall> {
            if !(x >= 0.0 && z >= 0.0 && x < w && z < d) {
                return None;
            }
            let k = (z * w + x) as i64;
            diag_at
                .get(&k)
                .copied()
                .or_else(|| standing_at.as_ref().and_then(|m| m.get(&k).copied()))
        };
        let (z0, z1, x0, x1) = match view {
            Some(v) => (
                0f64.max(v.z),
                d.min(v.z + v.d),
                0f64.max(v.x),
                w.min(v.x + v.w),
            ),
            None => (0.0, d, 0.0, w),
        };
        let mut z = z0;
        while z < z1 {
            let mut x = x0;
            while x < x1 {
                let r = room(x, z);
                if r == 0.0 || !in_view(x, z) {
                    x += 1.0;
                    continue;
                }
                match diagonal0(x, z) {
                    Some(dg) => {
                        for h in 0..2 {
                            if dg.rooms[h] == 0.0 {
                                continue;
                            }
                            let [cx, cz] = half_centroid(dg.axis, h);
                            add_area(dg.rooms[h], 0.5, x + cx, z + cz);
                        }
                    }
                    None => add_area(r, 1.0, x + 0.5, z + 0.5),
                }
                min_x = min_x.min(x);
                min_z = min_z.min(z);
                max_x = max_x.max(x + 1.0);
                max_z = max_z.max(z + 1.0);
                x += 1.0;
            }
            z += 1.0;
        }
        Rooms {
            occupied,
            kinds,
            room_tiles,
            extent: [min_x, min_z, max_x, max_z],
            layout,
            scheme,
        }
    }
}

impl Build<'_> {
    /// Wall segments, lintels, door casings, windows, posts, diagonal walls and their mitred posts.
    pub(super) fn walls(&mut self, bounds: &ViewRect, preview: bool) {
        let world = self.world;
        let h = WALL_HEIGHT;
        for axis in [Axis::H, Axis::V] {
            for (x, z, kind) in self.edges.all(axis) {
                if !self.drawn(axis, x, z) {
                    continue;
                }
                match kind {
                    EdgeKind::Wall => {
                        let top = self.height_of(axis, x, z);
                        self.segment(axis, x, z, 0.0, top, Cut::Clamp, None, None, true);
                    }
                    EdgeKind::Window => {
                        let win = self.window_of(axis, x, z);
                        let run = self.run_of(axis, x, z);
                        self.window_wall(axis, x, z, &win, run);
                        if run.index == 0.0 {
                            let (ex, ez) = if axis == Axis::H {
                                (run.start + run.len - 1.0, z)
                            } else {
                                (x, run.start + run.len - 1.0)
                            };
                            let mask = self.edge_mask(axis, x, z);
                            let ends = [
                                self.plain_end(axis, x, z, 0.0),
                                self.plain_end(axis, ex, ez, 1.0),
                            ];
                            self.window(axis, x, z, mask, ends, &win, run.len);
                        }
                    }
                    EdgeKind::Door => {
                        let run = self.run_of(axis, x, z);
                        let base = if axis == Axis::H { x } else { z };
                        let head = self.door_head(axis, x, z);
                        self.segment(
                            axis,
                            x,
                            z,
                            head,
                            h,
                            Cut::Hide,
                            (run.index > 0.0).then_some(base),
                            (run.index < run.len - 1.0).then_some(base + 1.0),
                            true,
                        );
                        let flip = self.flipped(axis, x, z, run);
                        let mask = self.edge_mask(axis, x, z);
                        let style = self.look_of(axis, x, z).style;
                        self.doorway(axis, x, z, mask, flip, style, head, run, !preview);
                    }
                }
            }
        }

        // Posts at grid nodes where walls meet or end.
        let mut z = bounds.z;
        while z <= bounds.z + bounds.d {
            let mut x = bounds.x;
            while x <= bounds.x + bounds.w {
                self.post(x, z);
                x += 1.0;
            }
            z += 1.0;
        }

        // ---- diagonal walls ----
        for dg in world.diagonals.as_deref().unwrap_or(&[]) {
            if !self.in_view(dg.x, dg.z) {
                continue;
            }
            self.diagonal_wall(dg, !preview);
        }
        let mut z = bounds.z;
        while z <= bounds.z + bounds.d {
            let mut x = bounds.x;
            while x <= bounds.x + bounds.w {
                self.mitred_post(x, z);
                x += 1.0;
            }
            z += 1.0;
        }
    }

    /// Floors: the covering laid in Build mode, else by room kind; returns the floor meshes by finish.
    pub(super) fn lay_floors(
        &mut self,
        bounds: &ViewRect,
        storey: &StoreyBuild,
        preview: bool,
    ) -> Ordered<String, Geo> {
        let (world, w) = (self.world, self.w);
        let mut finish: Ordered<String, Geo> = Ordered::default();
        for f in ["wood", "tile", "carpet"] {
            finish.entry(f.to_string(), Geo::new);
        }
        let carpet_tint = pick(&CARPET, self.scheme.seed_x, self.scheme.seed_z, 21.0);
        let laid_at: HashMap<i64, f64> = world
            .floors
            .as_deref()
            .unwrap_or(&[])
            .iter()
            .map(|[x, z, c]| ((z * w + x) as i64, *c))
            .collect();
        let mut floor_tones: HashMap<i64, V3> = HashMap::new();
        let (fk, fa, fb) = (self.ext.kind, self.ext.mask_a, self.ext.mask_b);
        let mut floor_surf = std::mem::take(&mut self.floors);
        let mut z = bounds.z;
        while z < bounds.z + bounds.d {
            let mut x = bounds.x;
            while x < bounds.x + bounds.w {
                let r = self.room(x, z);
                let key = (z * w + x) as i64;
                let def = laid_at
                    .get(&key)
                    .filter(|c| **c != 0.0)
                    .and_then(|c| self.planner.looks.floors.get((c - 1.0) as usize));
                // The garden's paving, on the ground storey: lying on the lot's level ground, over its paths.
                if let Some(def) = def.filter(|_| r == 0.0 && !preview && !storey.upper)
                    && self.diagonal(x, z).is_none()
                {
                    let quad = |y: f64| {
                        [
                            [x, y, z],
                            [x + 1.0, y, z],
                            [x + 1.0, y, z + 1.0],
                            [x, y, z + 1.0],
                        ]
                    };
                    let geo = finish.entry(def.finish.clone(), Geo::new);
                    geo.color(&def.color, 1.0);
                    geo.poly(&quad(PAVING_Y), [0.0, 1.0, 0.0], None, None, None);
                    recorded(
                        &mut floor_surf,
                        format!("{}:{}", n2s(x), n2s(z)),
                        (fk, fa, fb),
                    )
                    .poly(
                        &quad(PAVING_Y + PROUD),
                        [0.0, 1.0, 0.0],
                        None,
                        None,
                        None,
                    );
                }
                if r == 0.0 || preview || storey.holes.is_some_and(|hs| hs.contains(&key)) {
                    x += 1.0;
                    continue;
                }
                let floor_of = |finish: &mut Ordered<String, Geo>, r: f64| -> String {
                    if let Some(def) = def {
                        finish
                            .entry(def.finish.clone(), Geo::new)
                            .color(&def.color, 1.0);
                        return def.finish.clone();
                    }
                    let kind = self
                        .kinds
                        .get(&(r as i64))
                        .copied()
                        .unwrap_or(RoomKind::Living);
                    let (f, c) = match kind {
                        RoomKind::Bath => ("tile", "#F4F4F2"),
                        RoomKind::Kitchen => ("tile", "#E6DCCB"),
                        RoomKind::Bedroom => ("carpet", carpet_tint),
                        RoomKind::Living => ("wood", FLOOR_BOARDS.as_str()),
                    };
                    finish.entry(f.to_string(), Geo::new).color(c, 1.0);
                    f.to_string()
                };
                let mut tone = |px: f64, pz: f64| self.floor_tone(&mut floor_tones, px, pz);
                if let Some(dg) = self.diagonal(x, z) {
                    for hh in 0..2 {
                        if dg.rooms[hh] == 0.0 {
                            continue;
                        }
                        let tri: Vec<V3> = half_triangle(dg.axis, hh)
                            .iter()
                            .map(|[fx, fz]| [x + fx, 0.01, z + fz])
                            .collect();
                        let tints: Vec<V3> = tri.iter().map(|p| tone(p[0], p[2])).collect();
                        let f = floor_of(&mut finish, dg.rooms[hh]);
                        finish.entry(f, Geo::new).poly(
                            &tri,
                            [0.0, 1.0, 0.0],
                            None,
                            None,
                            Some(&tints),
                        );
                        let up: Vec<V3> = half_triangle(dg.axis, hh)
                            .iter()
                            .map(|[fx, fz]| [x + fx, 0.01 + PROUD, z + fz])
                            .collect();
                        recorded(
                            &mut floor_surf,
                            format!("{}:{}", n2s(x), n2s(z)),
                            (fk, fa, fb),
                        )
                        .poly(&up, [0.0, 1.0, 0.0], None, None, None);
                    }
                    x += 1.0;
                    continue;
                }
                let f = floor_of(&mut finish, r);
                for [hx, hz] in [[0.0, 0.0], [0.5, 0.0], [0.0, 0.5], [0.5, 0.5]] {
                    let q = [
                        [x + hx, 0.01, z + hz],
                        [x + hx + 0.5, 0.01, z + hz],
                        [x + hx + 0.5, 0.01, z + hz + 0.5],
                        [x + hx, 0.01, z + hz + 0.5],
                    ];
                    let tints: Vec<V3> = q.iter().map(|p| tone(p[0], p[2])).collect();
                    finish.entry(f.clone(), Geo::new).poly(
                        &q,
                        [0.0, 1.0, 0.0],
                        None,
                        None,
                        Some(&tints),
                    );
                }
                let y = 0.01 + PROUD;
                recorded(
                    &mut floor_surf,
                    format!("{}:{}", n2s(x), n2s(z)),
                    (fk, fa, fb),
                )
                .poly(
                    &[
                        [x, y, z],
                        [x + 1.0, y, z],
                        [x + 1.0, y, z + 1.0],
                        [x, y, z + 1.0],
                    ],
                    [0.0, 1.0, 0.0],
                    None,
                    None,
                    None,
                );
                x += 1.0;
            }
            z += 1.0;
        }
        self.floors = floor_surf;
        finish
    }

    /// A railing round each stairwell (open towards the landing, none along walls).
    pub(super) fn railings(&self, storey: &StoreyBuild) -> Geo {
        let w = self.w;
        let mut railings = Geo::new();
        railings.color("#3C3A38", 1.0);
        if let Some(holes) = storey.holes.filter(|h| !h.is_empty()) {
            const RAIL: f64 = 0.95;
            let wi = w as i64;
            let hole = |x: i64, z: i64| holes.contains(&(z * wi + x));
            let mut rail = |x0: f64, z0: f64, x1: f64, z1: f64| {
                let along_x = x0 != x1;
                let (a0, a1) = if along_x { (x0, x1) } else { (z0, z1) };
                let c = if along_x { z0 } else { x0 };
                let mut bar = |u0: f64, u1: f64, y0: f64, y1: f64, half: f64| {
                    if along_x {
                        railings.r#box(u0, y0, c - half, u1, y1, c + half, "", false);
                    } else {
                        railings.r#box(c - half, y0, u0, c + half, y1, u1, "", false);
                    }
                };
                bar(a0, a1, RAIL - 0.05, RAIL, 0.03);
                bar(a0, a1, 0.06, 0.1, 0.02);
                let span = a1 - a0 - 0.07;
                let count = ((span - 0.1) / 0.12).ceil();
                let mut k = 1.0;
                while k <= count {
                    let u = a0 + 0.035 + (k * span) / (count + 1.0);
                    bar(u - 0.012, u + 0.012, 0.1, RAIL - 0.05, 0.012);
                    k += 1.0;
                }
                bar(a0 - 0.035, a0 + 0.035, 0.0, RAIL + 0.04, 0.035);
                bar(a1 - 0.035, a1 + 0.035, 0.0, RAIL + 0.04, 0.035);
            };
            for &i in holes {
                let (x, z) = (i.rem_euclid(wi), i.div_euclid(wi));
                let (xf, zf) = (x as f64, z as f64);
                if !self.in_view(xf, zf) {
                    continue;
                }
                let sides: [(i64, i64, Axis, f64, f64, [f64; 4]); 4] = [
                    (x, z - 1, Axis::H, xf, zf, [xf, zf, xf + 1.0, zf]),
                    (
                        x,
                        z + 1,
                        Axis::H,
                        xf,
                        zf + 1.0,
                        [xf, zf + 1.0, xf + 1.0, zf + 1.0],
                    ),
                    (x - 1, z, Axis::V, xf, zf, [xf, zf, xf, zf + 1.0]),
                    (
                        x + 1,
                        z,
                        Axis::V,
                        xf + 1.0,
                        zf,
                        [xf + 1.0, zf, xf + 1.0, zf + 1.0],
                    ),
                ];
                for (nx, nz, axis, ex, ez, [rx0, rz0, rx1, rz1]) in sides {
                    if hole(nx, nz)
                        || storey.landings.is_some_and(|l| l.contains(&(nz * wi + nx)))
                        || self.edges.get(axis, ex, ez).is_some()
                    {
                        continue;
                    }
                    rail(rx0, rz0, rx1, rz1);
                }
            }
        }
        railings
    }

    /// Roofs over the indoor area: roof, roof trim and gables.
    pub(super) fn roofs(
        &self,
        storey: &StoreyBuild,
        layout: &StoreyLayout,
        extent: [f64; 4],
        preview: bool,
    ) -> (Geo, Geo, Geo) {
        let (world, view, w, scheme) = (self.world, self.view, self.w, &self.scheme);
        let [min_x, min_z, max_x, max_z] = extent;
        let h = WALL_HEIGHT;
        let mut roof = Geo::new();
        roof.color(&scheme.roof, 1.0);
        let mut roof_trim = Geo::new();
        roof_trim.color(TRIM, 1.0);
        let mut gables = Geo::new();
        gables.color(&scheme.wall, 1.0);
        let view_diagonals = world
            .diagonals
            .as_deref()
            .unwrap_or(&[])
            .iter()
            .any(|g| self.in_view(g.x, g.z) && (g.rooms[0] != 0.0 || g.rooms[1] != 0.0));
        let roofing = !preview && min_x.is_finite();
        let below = view.map_or(0.0, |v| 0f64.max(storey_of_row(layout, v.z)));
        let opening_at: std::collections::HashSet<(u8, i64, i64)> = if below > 0.0 {
            world
                .openings
                .iter()
                .map(|o| key3(o.edge.axis, o.edge.x, o.edge.z))
                .collect()
        } else {
            Default::default()
        };
        let covered = |x: f64, z: f64| storey.covered.is_some_and(|c| c(x, z));
        let open = |x: f64, z: f64| self.room(x, z) == 0.0 && !covered(x, z);
        let foot = |axis: Axis, x: f64, z: f64, out: f64| -> Option<f64> {
            if self.edges.get(axis, x, z) != Some(EdgeKind::Wall) || self.height_of(axis, x, z) < h
            {
                return None;
            }
            if below == 0.0 {
                return Some(0.1);
            }
            let (tx, tz) = if axis == Axis::H {
                (x, if out < 0.0 { z - 1.0 } else { z })
            } else {
                (if out < 0.0 { x - 1.0 } else { x }, z)
            };
            let down = |j: f64| storey_row(layout, below) - storey_row(layout, below - j);
            if self.room(tx, tz - down(1.0)) != 0.0 {
                return Some(0.2);
            }
            let mut j = 1.0;
            while j <= below {
                if opening_at.contains(&key3(axis, x, z - down(j))) {
                    return None;
                }
                j += 1.0;
            }
            Some(0.1 - below * h)
        };
        let gutters = Gutters {
            open: Some(&open),
            foot: &foot,
        };
        if roofing && !view_diagonals {
            let roofed = |x: f64, z: f64| !covered(x, z) && self.room(x, z) != 0.0;
            for tiles in indoor_areas(&roofed, w, min_x, min_z, max_x, max_z) {
                if tiles.len() < 4 {
                    continue;
                }
                let wi = w as i64;
                let in_area: std::collections::HashSet<i64> = tiles.iter().copied().collect();
                let (mut bx0, mut bx1, mut bz0, mut bz1) = (max_x, min_x, max_z, min_z);
                for &i in &tiles {
                    let x = i.rem_euclid(wi) as f64;
                    let z = i.div_euclid(wi) as f64;
                    bx0 = bx0.min(x);
                    bx1 = bx1.max(x + 1.0);
                    bz0 = bz0.min(z);
                    bz1 = bz1.max(z + 1.0);
                }
                if (bx1 - bx0) * (bz1 - bz0) == tiles.len() as f64 {
                    add_roof_shaped(
                        [bx0, bz0, bx1, bz1],
                        scheme.shape,
                        scheme.pitch,
                        &mut roof,
                        &mut roof_trim,
                        &mut gables,
                        WALL_HEIGHT,
                        OVERHANG,
                        Some(&gutters),
                    );
                    continue;
                }
                let inside = |x: f64, z: f64| in_area.contains(&((z * w + x) as i64));
                let overhang = if scheme.shape == RoofShape::Flat {
                    0.12
                } else {
                    OVERHANG
                };
                add_roof_area(
                    &inside,
                    bx0,
                    bz0,
                    bx1,
                    bz1,
                    scheme.shape,
                    scheme.pitch,
                    &mut roof,
                    &mut roof_trim,
                    WALL_HEIGHT,
                    overhang,
                    Some(&gutters),
                );
            }
        } else if roofing {
            self.diagonal_roofs(extent, &mut roof, &mut roof_trim, &mut gables);
        }
        (roof, roof_trim, gables)
    }

    /// Roofs over indoor areas cut by diagonal walls: a hip over a convex area, else rectangles.
    fn diagonal_roofs(
        &self,
        extent: [f64; 4],
        roof: &mut Geo,
        roof_trim: &mut Geo,
        gables: &mut Geo,
    ) {
        let (w, scheme) = (self.w, &self.scheme);
        let [min_x, min_z, max_x, max_z] = extent;
        let h = WALL_HEIGHT;
        for tiles in indoor_areas(
            &|x, z| self.room(x, z) != 0.0 && self.in_view(x, z),
            w,
            min_x,
            min_z,
            max_x,
            max_z,
        ) {
            let wi = w as i64;
            let mut corners: Vec<P2> = Vec::new();
            let mut indoor_area = 0.0;
            let mut split = false;
            for &i in &tiles {
                let (tx, tz) = (i.rem_euclid(wi) as f64, i.div_euclid(wi) as f64);
                match self.diagonal(tx, tz) {
                    None => {
                        indoor_area += 1.0;
                        corners.extend([
                            [tx, tz],
                            [tx + 1.0, tz],
                            [tx + 1.0, tz + 1.0],
                            [tx, tz + 1.0],
                        ]);
                    }
                    Some(dg) => {
                        split = true;
                        for hh in 0..2 {
                            if dg.rooms[hh] == 0.0 {
                                continue;
                            }
                            indoor_area += 0.5;
                            for [fx, fz] in half_triangle(dg.axis, hh) {
                                corners.push([tx + fx, tz + fz]);
                            }
                        }
                    }
                }
            }
            let hull = convex_hull(&corners);
            if split && indoor_area >= 2.0 && (area(&hull) - indoor_area).abs() < 1e-3 {
                let overhang = if scheme.shape == RoofShape::Flat {
                    0.12
                } else {
                    OVERHANG
                };
                add_hip_polygon(
                    &hull,
                    roof,
                    roof_trim,
                    h,
                    T,
                    overhang,
                    scheme.pitch,
                    ROOF_THICKNESS,
                );
                continue;
            }
            let in_area: std::collections::HashSet<i64> = tiles.iter().copied().collect();
            let indoor = |tx: f64, tz: f64| {
                if in_area.contains(&((tz * w + tx) as i64)) {
                    1.0
                } else {
                    0.0
                }
            };
            for rect in indoor_rects(&indoor, min_x, min_z, max_x, max_z, 1.0) {
                add_roof_shaped(
                    rect,
                    scheme.shape,
                    scheme.pitch,
                    roof,
                    roof_trim,
                    gables,
                    WALL_HEIGHT,
                    OVERHANG,
                    None,
                );
            }
        }
    }

    /// A ceiling only the sun's shadow map sees.
    pub(super) fn ceiling_shadow(&self, extent: [f64; 4], preview: bool) -> Geo {
        let world = self.world;
        let [min_x, min_z, max_x, max_z] = extent;
        let h = WALL_HEIGHT;
        let mut lid = Geo::new();
        if !preview && min_x.is_finite() {
            let whole = |x: f64, z: f64| {
                let on = match self.diagonal(x, z) {
                    Some(dg) => dg.rooms[0] != 0.0 && dg.rooms[1] != 0.0,
                    None => self.room(x, z) != 0.0,
                };
                if self.in_view(x, z) && on { 1.0 } else { 0.0 }
            };
            for r in indoor_rects(&whole, min_x, min_z, max_x, max_z, 1.0) {
                lid.r#box(
                    r[0] - T,
                    h - 0.12,
                    r[1] - T,
                    r[2] + T,
                    h - 0.04,
                    r[3] + T,
                    "",
                    false,
                );
            }
            for dg in world.diagonals.as_deref().unwrap_or(&[]) {
                if !self.in_view(dg.x, dg.z) || (dg.rooms[0] != 0.0) == (dg.rooms[1] != 0.0) {
                    continue;
                }
                let corners = half_triangle(dg.axis, if dg.rooms[0] != 0.0 { 0 } else { 1 });
                let at = |y: f64| -> Vec<V3> {
                    corners
                        .iter()
                        .map(|[fx, fz]| [dg.x + fx, y, dg.z + fz])
                        .collect()
                };
                lid.poly(&at(h - 0.04), [0.0, 1.0, 0.0], None, None, None);
                let mut low = at(h - 0.12);
                low.reverse();
                lid.poly(&low, [0.0, -1.0, 0.0], None, None, None);
            }
        }
        lid
    }

    /// The garden: foundation shrubs and a few lot trees.
    pub(super) fn garden(
        &self,
        occupied: &HashSet<i64>,
        storey: &StoreyBuild,
        extent: [f64; 4],
        preview: bool,
    ) -> (Vec<[f64; 4]>, Vec<[f64; 4]>) {
        let (world, view, w) = (self.world, self.view, self.w);
        let [min_x, min_z, max_x, max_z] = extent;
        let home_id = world
            .households
            .iter()
            .find(|hh| hh.player)
            .and_then(|hh| hh.plot);
        let home = home_id.and_then(|i| world.plots.get(i as usize));
        let on_home = |x: f64, z: f64| {
            home.is_some_and(|p| x >= p.x && z >= p.z && x < p.x + p.w && z < p.z + p.d)
        };
        let paths = world
            .meta
            .as_ref()
            .and_then(|m| m.paths.as_deref())
            .unwrap_or(&[]);
        let plans = town_roads(world);
        let roads = road_index(&plans);
        let paved = |x: f64, z: f64| {
            roads.on_road(x, z, 0.6, None)
                || paths.iter().any(|r| {
                    x >= r.x - 0.6 && x < r.x + r.w + 0.6 && z >= r.z - 0.6 && z < r.z + r.d + 0.6
                })
        };
        // (No shrub on the garden's paving either.)
        let floored: HashSet<i64> = (world.floors.as_deref().unwrap_or(&[]).iter())
            .map(|[x, z, _]| (z * w + x) as i64)
            .collect();
        let free = |x: f64, z: f64| {
            let (fx, fz) = (x.floor(), z.floor());
            let key = (fz * w + fx) as i64;
            self.in_view(fx, fz)
                && self.room_p(x, z) == 0.0
                && self.diagonal(fx, fz).is_none()
                && !occupied.contains(&key)
                && !floored.contains(&key)
                && !paved(x, z)
        };
        let mut shrubs: Vec<[f64; 4]> = Vec::new();
        let garden = !storey.upper && !preview;
        if garden {
            for axis in [Axis::H, Axis::V] {
                for (x, z, kind) in self.edges.all(axis) {
                    if kind == EdgeKind::Door {
                        continue;
                    }
                    let near = |dx: f64, dz: f64| {
                        self.edges.get(axis, x + dx, z + dz) == Some(EdgeKind::Door)
                    };
                    if if axis == Axis::H {
                        near(-1.0, 0.0) || near(1.0, 0.0)
                    } else {
                        near(0.0, -1.0) || near(0.0, 1.0)
                    } {
                        continue;
                    }
                    for side in [-1.0, 1.0] {
                        let px = if axis == Axis::H {
                            x + 0.5
                        } else {
                            x + side * 0.55
                        };
                        let pz = if axis == Axis::H {
                            z + side * 0.55
                        } else {
                            z + 0.5
                        };
                        let indoor = if axis == Axis::H {
                            self.room_p(x + 0.5, z - side * 0.25)
                        } else {
                            self.room_p(x - side * 0.25, z + 0.5)
                        };
                        if indoor == 0.0 {
                            continue;
                        }
                        if !free(px, pz) || on_home(px, pz) || hash(x * 3.0 + side, z, 31.0) < 0.3 {
                            continue;
                        }
                        shrubs.push([
                            px,
                            pz,
                            0.55 + hash(x, z, 32.0 + side) * 0.3,
                            hash(x, z, 33.0) * TURN,
                        ]);
                    }
                }
            }
            for dg in world.diagonals.as_deref().unwrap_or(&[]) {
                if dg.kind == OpeningKind::Door
                    || !self.in_view(dg.x, dg.z)
                    || (dg.rooms[0] == 0.0) == (dg.rooms[1] == 0.0)
                {
                    continue;
                }
                let step = if dg.axis == DiagDir::Dp { 1.0 } else { -1.0 };
                let door =
                    |g: Option<&DiagonalWall>| g.is_some_and(|g| g.kind == OpeningKind::Door);
                if door(self.diagonal(dg.x - 1.0, dg.z - step))
                    || door(self.diagonal(dg.x + 1.0, dg.z + step))
                {
                    continue;
                }
                let [a, bb] = diagonal_ends(dg.axis, dg.x, dg.z);
                let f = WallFrame::new(a[0], a[1], bb[0], bb[1]);
                let sign = if dg.rooms[1] == 0.0 { 1.0 } else { -1.0 };
                let px = dg.x + 0.5 + f.nx * sign * 0.62;
                let pz = dg.z + 0.5 + f.nz * sign * 0.62;
                if paved(px, pz) || on_home(px, pz) || hash(dg.x * 3.0 + 7.0, dg.z, 31.0) < 0.3 {
                    continue;
                }
                shrubs.push([
                    px,
                    pz,
                    0.5 + hash(dg.x, dg.z, 34.0) * 0.2,
                    hash(dg.x, dg.z, 33.0) * TURN,
                ]);
            }
        }
        let mut trees: Vec<[f64; 4]> = Vec::new();
        if let Some(v) = view
            && min_x.is_finite()
            && garden
        {
            let spots = [
                [v.x + 1.6, v.z + 1.6],
                [v.x + v.w - 1.6, v.z + 1.6],
                [v.x + 1.6, v.z + v.d - 1.6],
                [v.x + v.w - 1.6, v.z + v.d - 1.6],
            ];
            for [tx, tz] in spots {
                let clear =
                    tx < min_x - 2.5 || tx > max_x + 2.5 || tz < min_z - 2.5 || tz > max_z + 2.5;
                if clear && free(tx, tz) && hash(tx.floor(), tz.floor(), 41.0) < 0.65 {
                    trees.push([
                        tx,
                        tz,
                        0.65 + hash(tx.floor(), 3.0, 42.0) * 0.25,
                        hash(tz.floor(), 5.0, 43.0) * TURN,
                    ]);
                }
            }
        }
        (shrubs, trees)
    }
}

/// Makes a mesh part (uncut in Build mode's preview).
fn part_maker(
    preview: bool,
) -> impl Fn(Geo, &str, HouseSurface, bool, bool, bool, bool) -> HousePart {
    move |geo: Geo,
          name: &str,
          surface: HouseSurface,
          cut: bool,
          cast: bool,
          roof: bool,
          shadow_only: bool|
          -> HousePart {
        let glass = matches!(surface, HouseSurface::Glass { .. });
        HousePart {
            geo,
            name: name.into(),
            surface,
            cut: !preview && cut,
            cast,
            roof,
            shadow_only,
            glass,
        }
    }
}

/// The house plan from the built meshes: its parts, door leaves, rooms, garden and surfaces.
pub(super) fn plan(
    b: Build,
    loose: LooseParts,
    room_tiles: Ordered<i64, RoomTile>,
    shrubs: Vec<[f64; 4]>,
    trees: Vec<[f64; 4]>,
    preview: bool,
) -> HousePlan {
    let part = part_maker(preview);
    let wall_key = if b.scheme.brick { m::BRICK } else { m::SIDING };
    let LooseParts {
        finish,
        railings,
        roof,
        roof_trim,
        gables,
        lid,
    } = loose;
    let mut parts: Vec<HousePart> = Vec::new();
    let Build {
        ext,
        int,
        wainscot,
        stone,
        trim,
        ao,
        covered: covered_geos,
        glass_by_room,
        swinging,
        faces,
        floors,
        ..
    } = b;
    parts.push(part(
        ext,
        "wallsExterior",
        HouseSurface::of(wall_key, None),
        true,
        true,
        false,
        false,
    ));
    parts.push(part(
        int,
        "wallsInterior",
        HouseSurface::of(m::INTERIOR, None),
        true,
        true,
        false,
        false,
    ));
    parts.push(part(
        wainscot,
        "wallsTiled",
        HouseSurface::of(m::FLOOR_TILE, None),
        true,
        false,
        false,
        false,
    ));
    parts.push(part(
        stone,
        "plinth",
        HouseSurface::of(m::STONE, None),
        true,
        false,
        false,
        false,
    ));
    parts.push(part(
        trim,
        "trim",
        HouseSurface::of(m::TRIM, None),
        true,
        true,
        false,
        false,
    ));
    for (i, geo) in covered_geos.into_iter().enumerate() {
        let f = FINISHES[i];
        parts.push(part(
            geo,
            &format!("walls-{}", finish_name(f)),
            HouseSurface::of(finish_material(f), finish_pattern(finish_name(f))),
            true,
            true,
            false,
            false,
        ));
    }
    for (r, geo) in glass_by_room.items {
        parts.push(part(
            geo,
            "windows",
            HouseSurface::Glass { room: r as f64 },
            true,
            false,
            false,
            false,
        ));
    }
    if !preview {
        parts.push(part(
            ao,
            "contactShadows",
            HouseSurface::ContactShadow,
            true,
            false,
            false,
            false,
        ));
    }
    for (f, geo) in finish.items {
        let key = floor_material(&f).unwrap_or_default();
        parts.push(part(
            geo,
            &floor_part(&f),
            HouseSurface::of(&key, finish_pattern(&f)),
            false,
            false,
            false,
            false,
        ));
    }
    parts.push(part(
        railings,
        "railings",
        HouseSurface::of(m::TRIM, None),
        false,
        true,
        false,
        false,
    ));
    parts.push(part(
        roof,
        "roof",
        HouseSurface::of(m::ROOF, None),
        false,
        true,
        true,
        false,
    ));
    parts.push(part(
        roof_trim,
        "roofTrim",
        HouseSurface::of(m::TRIM, None),
        false,
        true,
        true,
        false,
    ));
    parts.push(part(
        gables,
        "gables",
        HouseSurface::of(wall_key, None),
        false,
        true,
        true,
        false,
    ));
    parts.push(part(
        lid,
        "ceilingShadow",
        HouseSurface::of(m::TRIM, None),
        false,
        true,
        false,
        true,
    ));
    // (A door leaf's parts are only in its `DoorPlan`, not in `parts`.)
    let doors = door_plans(&part, swinging);
    let rooms: RoomTiles = room_tiles
        .items
        .into_iter()
        .map(|(k, t)| (k as f64, t))
        .collect();
    HousePlan {
        parts,
        rooms,
        shrubs,
        trees,
        surfaces: HouseSurfaces {
            faces: faces.items,
            floors: floors.items,
        },
        doors,
    }
}

/// Each swinging door leaf's plan with its own parts.
fn door_plans(
    part: &impl Fn(Geo, &str, HouseSurface, bool, bool, bool, bool) -> HousePart,
    swinging: Vec<Swinging>,
) -> Vec<DoorPlan> {
    swinging
        .into_iter()
        .map(|s| {
            let own = vec![
                part(
                    s.trim,
                    "doorLeaf",
                    HouseSurface::of(m::TRIM, None),
                    true,
                    true,
                    false,
                    false,
                ),
                part(
                    s.wood,
                    "doorLeaf",
                    HouseSurface::of(m::PANELLING, None),
                    true,
                    true,
                    false,
                    false,
                ),
                part(
                    s.glass,
                    "doorLeafGlass",
                    HouseSurface::Glass { room: s.spec.room },
                    true,
                    false,
                    false,
                    false,
                ),
            ];
            DoorPlan {
                parts: own,
                pivot: s.spec.hinge,
                centre: s.spec.centre,
                axis: s.spec.axis,
                close: s.spec.close,
                opens: s.spec.opens,
                front: s.spec.front,
                slide: s.spec.slide,
            }
        })
        .collect()
}
