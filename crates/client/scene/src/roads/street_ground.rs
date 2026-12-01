//! The town's paved ground near, as the street's chunks draw it: a port of web/src/render/shared/streetGround.ts (S-05).
//!
//! For each stream chunk, the tiles `town_paving` paves, in cells of 2 m or less draped over the ground (a tile along a
//! piece's edge only as far as the edge, `TownPaving::parts`), the stone's courses as joints between them; the car parks'
//! aprons, their bays' lines just over the asphalt, and a P sign by each car park. `StreetGround::key` says what a chunk's
//! share is drawn from, so a chunk whose share is the same is not planned again.
//!
//! Each surface is the street's own (the pavement's slabs, the garden paths' paving, the road's asphalt), toned by vertex so
//! that it shows the colour the far map paints it (`PAVING_LOOK`).
//!
//! Differences from the TS: the caches (`WeakMap`s by paving and by surface) live in `StreetGround` and `Terrain`, which
//! the caller keeps; `streetGround`, which wrote into the street's `ChunkPlan` (S-06's), returns what it adds
//! (`PlanAdds`); `GroundLayer` (street.ts) is defined here for S-06 to use; `lots_filled` (nature.ts) is here for S-07.

use super::paving::PathGround;
use super::town_paving::{
    BayDraw, COURSE, Edge, LINE, PAVING_LOOK, PavingDraw, PavingWorld, Poly, Rect, Tile,
    TownPaving, clip_rect, course_cells, terrain_pieces, town_paving,
};
use crate::geometry::{Geo, V3};
use crate::math::linear_hex;
use client_base::chunks::{CHUNK, FNV_OFFSET, chunk_at, chunk_rect, hash_numbers, hash_string};
use client_base::noise::value_noise;
use client_base::pmath;
use client_base::protocol_world::WorldStructure;
use client_worldgen::built_surface::{BuiltSurface, SKIRT_MOST};
use client_worldgen::land::LAND_CELL;
use client_worldgen::roads_basics::centroid;
use std::cell::RefCell;
use std::collections::HashMap;

/// A layer of the ground a street chunk draws (`street.ts` `GroundLayer`).
pub struct GroundLayer {
    pub name: String,
    pub material: String,
    pub geo: Geo,
    /// Road paint (the markings): vertex-coloured in the plain finish, drawn over the road (`material` unused).
    pub paint: bool,
    /// Toned by vertex (`paving.rs`: worn asphalt, paving darker at its sides): drawn with its vertex colours.
    pub toned: bool,
}

/// The P sign's model, one by each car park (`CarPark.sign`).
pub const PARKING_SIGN: &str = "model.street.parkingSign";

/// How high the paving lies over the ground as the ground tiles draw it (m): under the road (`ROAD_Y`); a car park's apron
/// a touch over the paving, and its bays' lines over the apron.
pub const PAVING_Y: f64 = 0.006;
const APRON_Y: f64 = 0.008;
const LINE_Y: f64 = 0.016;
/// The largest cell the paving is cut into (m), on a flat town.
const CELL: i64 = 2;
/// How much lighter and darker the stone is in patches a few metres across (a share of its light).
const VARY: f64 = 0.05;
/// The lines' paint: the plain finish's roughness in its alpha, as the road's markings.
const PAINT_FINISH: f64 = 0.35;
const UP: V3 = [0.0, 1.0, 0.0];

/// What each surface the paving is drawn with makes of a vertex colour (linear light, a channel each): its texture's mean
/// times its material's colour (the base manifest's `material.sidewalk`, `material.path`, `material.road`).
fn surface_tone(which: u8) -> V3 {
    match which {
        0 => {
            let l = linear("#E4E0D8");
            [l[0] * 0.7362, l[1] * 0.7362, l[2] * 0.7362]
        }
        1 => [0.4222, 0.3531, 0.2546],
        _ => [0.1154, 0.1129, 0.103],
    }
}

/// An sRGB colour's channels in linear light (as the far map's shader reads them).
fn linear(hex: &str) -> V3 {
    let c = linear_hex(hex);
    [c.r, c.g, c.b]
}

/// A colour (sRGB hex) as the vertex colour that shows it on a surface (no brighter than white), for `k` times its light.
#[derive(Clone, Copy)]
struct Toner([f64; 3]);

impl Toner {
    fn new(hex: &str, surface: V3) -> Toner {
        let l = linear(hex);
        Toner([0, 1, 2].map(|i| pmath::pow(l[i] / surface[i], 1.0 / 2.2)))
    }
    fn at(&self, k: f64) -> V3 {
        let f = pmath::pow(k, 1.0 / 2.2);
        [
            f64::min(1.0, self.0[0] * f),
            f64::min(1.0, self.0[1] * f),
            f64::min(1.0, self.0[2] * f),
        ]
    }
}

/// A layer's name, material and what its tiles and the joints between their courses are toned to.
struct LayerLook {
    name: &'static str,
    material: &'static str,
    tone: Toner,
    joint: Toner,
}

fn layer_look(code: u8) -> LayerLook {
    if code == Tile::STONE {
        LayerLook {
            name: "townPaving",
            material: "material.sidewalk",
            tone: Toner::new(PAVING_LOOK.stone, surface_tone(0)),
            joint: Toner::new(PAVING_LOOK.joint, surface_tone(0)),
        }
    } else {
        LayerLook {
            name: "townYards",
            material: "material.path",
            tone: Toner::new(PAVING_LOOK.yard, surface_tone(1)),
            joint: Toner::new(PAVING_LOOK.joint, surface_tone(1)),
        }
    }
}

/// A chunk's share of what is drawn by its own outline: the car parks' aprons, the bays and the P signs whose middles are in it.
#[derive(Clone, Default)]
pub struct Share {
    pub aprons: Vec<PavingDraw>,
    pub bays: Vec<BayDraw>,
    pub signs: Vec<[f64; 3]>,
}

fn shares(paving: &TownPaving) -> HashMap<i64, Share> {
    let mut by: HashMap<i64, Share> = HashMap::new();
    let key = |x: f64, z: f64| chunk_at(x, z) as i64;
    for p in &paving.pieces {
        if p.edge == Edge::Exact {
            let [cx, cz] = centroid(&p.poly);
            by.entry(key(cx, cz)).or_default().aprons.push(p.clone());
        }
    }
    for b in &paving.bays {
        let [cx, cz] = centroid(&b.corners);
        by.entry(key(cx, cz)).or_default().bays.push(b.clone());
    }
    for s in &paving.signs {
        by.entry(key(s[0], s[1])).or_default().signs.push(*s);
    }
    by
}

/// The ground's tiles across and down (the ground storey's rows).
fn ground_of(world: &WorldStructure) -> (usize, usize) {
    (
        world.width as usize,
        world.storey_depth.unwrap_or(world.depth) as usize,
    )
}

/// The ground as the ground tiles draw it on a land the town follows: the graded land with the lots filled under their
/// pads (`lots_filled`), a sample every `LAND_CELL` m, each square of four drawn as two triangles split from its corner at
/// (x + cell, z) to (x, z + cell). The paving lies on it piece by piece, each piece within one of those triangles, so it
/// is as flat as the ground under it. Made once for a surface (at its `moves`) and its lots.
pub struct Terrain {
    field: Vec<f32>,
    cols: usize,
    rows: usize,
}

impl Terrain {
    pub fn of(surface: &BuiltSurface, plots: usize) -> Terrain {
        Terrain {
            field: lots_filled(surface, plots),
            cols: surface.cols,
            rows: surface.rows,
        }
    }

    fn h(&self, i: f64, j: f64) -> f64 {
        let (c, r) = (self.cols as f64, self.rows as f64);
        f64::from(
            self.field[(f64::min(r - 1.0, f64::max(0.0, j)) * c
                + f64::min(c - 1.0, f64::max(0.0, i))) as usize],
        )
    }

    pub fn at(&self, x: f64, z: f64) -> f64 {
        let (fx, fz) = (x / LAND_CELL, z / LAND_CELL);
        let (i, j) = (fx.floor(), fz.floor());
        let (u, v) = (fx - i, fz - j);
        if u + v <= 1.0 {
            return self.h(i, j)
                + (self.h(i + 1.0, j) - self.h(i, j)) * u
                + (self.h(i, j + 1.0) - self.h(i, j)) * v;
        }
        self.h(i + 1.0, j + 1.0)
            + (self.h(i, j + 1.0) - self.h(i + 1.0, j + 1.0)) * (1.0 - u)
            + (self.h(i + 1.0, j) - self.h(i + 1.0, j + 1.0)) * (1.0 - v)
    }
}

/// The surface's graded land (`BuiltSurface.conformed`) with the samples inside the first `count` of its plots (the world's
/// lots) carried in from the land round them: ring by ring from their edges, each the mean of its neighbours reached
/// already. A sample of a lot beside another lot (a step or less apart) keeps its pad, so does one beside land within
/// `SKIRT_MOST` of its pad (nature.ts `lotsFilled`).
pub fn lots_filled(surface: &BuiltSurface, count: usize) -> Vec<f32> {
    let (cols, rows) = (surface.cols, surface.rows);
    let conformed = &surface.conformed;
    let mut out = conformed.clone();
    // Each sample's lot (-1: none; on a shared edge, the last).
    let mut owner = vec![-1i32; cols * rows];
    for n in 0..count.min(surface.plots.len()) {
        let p = &surface.plots[n];
        let j0 = f64::max(0.0, (p.z / LAND_CELL).ceil()) as usize;
        let j1 = f64::min(rows as f64 - 1.0, ((p.z + p.d) / LAND_CELL).floor());
        let i0 = f64::max(0.0, (p.x / LAND_CELL).ceil()) as usize;
        let i1 = f64::min(cols as f64 - 1.0, ((p.x + p.w) / LAND_CELL).floor());
        let mut j = j0;
        while (j as f64) <= j1 {
            let mut i = i0;
            while (i as f64) <= i1 {
                owner[j * cols + i] = n as i32;
                i += 1;
            }
            j += 1;
        }
    }
    let around = |k: usize, visit: &mut dyn FnMut(usize)| {
        let (i, j) = (k % cols, k / cols);
        if i > 0 {
            visit(k - 1);
        }
        if i + 1 < cols {
            visit(k + 1);
        }
        if j > 0 {
            visit(k - cols);
        }
        if j + 1 < rows {
            visit(k + cols);
        }
    };
    // (1: still to fill. A lot's sample beside another lot's keeps its pad: none to fill.)
    let mut todo = vec![0u8; cols * rows];
    let mut ring: Vec<usize> = Vec::new();
    for k in 0..owner.len() {
        if owner[k] < 0 {
            continue;
        }
        let pad = surface.pad_y(owner[k] as usize);
        let mut beside = false;
        around(k, &mut |q| {
            beside = beside
                || (owner[q] >= 0 && owner[q] != owner[k])
                || (owner[q] < 0 && (f64::from(conformed[q]) - pad).abs() <= SKIRT_MOST)
        });
        if beside {
            continue;
        }
        todo[k] = 1;
        ring.push(k);
    }
    while !ring.is_empty() {
        let (mut reached, mut values, mut later): (Vec<usize>, Vec<f64>, Vec<usize>) =
            (Vec::new(), Vec::new(), Vec::new());
        for &k in &ring {
            let (mut sum, mut n) = (0.0, 0.0);
            around(k, &mut |q| {
                if todo[q] != 0 {
                    return;
                }
                sum += f64::from(out[q]);
                n += 1.0;
            });
            if n != 0.0 {
                reached.push(k);
                values.push(sum / n);
            } else {
                later.push(k);
            }
        }
        // (A lot no land reaches, all of the world: its pad stays.)
        if reached.is_empty() {
            break;
        }
        for (m, &k) in reached.iter().enumerate() {
            out[k] = values[m] as f32;
            todo[k] = 0;
        }
        ring = later;
    }
    out
}

/// The ground the garden paths are laid on (`paving::paved_rects`): a lot's pad on a lot, else the terrain as drawn.
pub struct PathGroundOf<'a> {
    pub surface: &'a BuiltSurface<'a>,
    pub terrain: &'a Terrain,
}

impl PathGround for PathGroundOf<'_> {
    fn pad(&self, x: f64, z: f64) -> Option<f64> {
        self.surface.pad_at(x, z)
    }
    fn terrain(&self, x: f64, z: f64) -> f64 {
        self.terrain.at(x, z)
    }
}

/// A flat convex piece (`poly`) of the paving into `g`, `y` over the ground, its vertices coloured by `tint`: on the
/// ground as drawn (`terrain`), cut into the parts in each of its triangles; on a flat town, as it is.
fn lay(
    g: &mut Geo,
    poly: &[[f64; 2]],
    y: f64,
    tint: &dyn Fn(f64, f64) -> V3,
    terrain: Option<&Terrain>,
) {
    if poly.len() < 3 {
        return;
    }
    let Some(terrain) = terrain else {
        let pts: Vec<V3> = poly.iter().map(|[x, z]| [*x, y, *z]).collect();
        let tints: Vec<V3> = poly.iter().map(|[x, z]| tint(*x, *z)).collect();
        g.poly(&pts, UP, None, None, Some(&tints));
        return;
    };
    for part in terrain_pieces(poly) {
        let pts: Vec<V3> = part
            .iter()
            .map(|[x, z]| [*x, terrain.at(*x, *z) + y, *z])
            .collect();
        let tints: Vec<V3> = part.iter().map(|[x, z]| tint(*x, *z)).collect();
        g.poly(&pts, UP, None, None, Some(&tints));
    }
}

/// What `paving_layers` is asked besides the area.
#[derive(Default)]
pub struct LayerOptions<'a> {
    /// The ground as the ground tiles draw it where the town follows its land (none: at 0).
    pub terrain: Option<&'a Terrain>,
    /// A rectangle left to the viewed lot.
    pub skip: Option<Rect>,
    pub tiles_only: bool,
    /// A chunk's share of the aprons and bays, if it has one.
    pub share: Option<&'a Share>,
}

/// The layers of the paved ground in `area` (none: the whole town): its tiles (those in `skip`, the viewed lot's, left to
/// it), and unless `tiles_only` the car parks' aprons and the bays' lines whose middles are in it (`share`: those, as a
/// chunk's share), on the ground as the ground tiles draw it where the town follows its land.
pub fn paving_layers(
    world: &WorldStructure,
    paving: &TownPaving,
    area: Option<Rect>,
    options: &LayerOptions,
) -> Vec<GroundLayer> {
    let (w, d) = ground_of(world);
    let laid = paving.laid(w, d);
    let (tiles, parts) = (&laid.codes, &laid.parts);
    let terrain = options.terrain;
    let a = area.unwrap_or(Rect {
        x: 0.0,
        z: 0.0,
        w: w as f64,
        d: d as f64,
    });
    let (x0, z0) = (
        f64::max(0.0, a.x.floor()) as i64,
        f64::max(0.0, a.z.floor()) as i64,
    );
    let (x1, z1) = (
        f64::min(w as f64, (a.x + a.w).ceil()) as i64,
        f64::min(d as f64, (a.z + a.d).ceil()) as i64,
    );
    let skip = options.skip;
    let code = |x: i64, z: i64| -> u8 {
        let out = x < x0 || z < z0 || x >= x1 || z >= z1;
        let skipped = skip.is_some_and(|s| {
            x as f64 >= s.x && (x as f64) < s.x + s.w && z as f64 >= s.z && (z as f64) < s.z + s.d
        });
        if out || skipped {
            0
        } else {
            tiles[z as usize * w + x as usize]
        }
    };
    let mut geos: Vec<(u8, Geo)> = Vec::new();
    let mut cell = |x: i64, z: i64, s: i64, t: i64, c: u8| {
        let at = match geos.iter().position(|(k, _)| *k == c) {
            Some(i) => i,
            None => {
                geos.push((c, Geo::new()));
                geos.len() - 1
            }
        };
        // (A tile laid in part: the part of it paved, `TownPaving::parts`.)
        let part = if s == 1 {
            parts.get(&(z as usize * w + x as usize))
        } else {
            None
        };
        lay_cell(
            &mut geos[at].1,
            x as f64,
            z as f64,
            s as f64,
            t as f64,
            c,
            terrain,
            part.map(|p| &p[..]),
        );
    };
    // In 2 m cells where all four of its tiles are paved alike and whole, else a tile at a time.
    let whole = |x: i64, z: i64| !parts.contains_key(&(z as usize * w + x as usize));
    let mut z = z0 - (z0 & 1);
    while z < z1 {
        let mut x = x0 - (x0 & 1);
        while x < x1 {
            let cs = [
                code(x, z),
                code(x + 1, z),
                code(x, z + 1),
                code(x + 1, z + 1),
            ];
            let inside = x + 1 < w as i64 && z + 1 < d as i64 && x >= 0 && z >= 0;
            if cs[0] != 0
                && cs.iter().all(|c| *c == cs[0])
                && inside
                && whole(x, z)
                && whole(x + 1, z)
                && whole(x, z + 1)
                && whole(x + 1, z + 1)
            {
                cell(x, z, 2, 2, cs[0]);
            } else {
                for (k, c) in cs.iter().enumerate() {
                    if *c != 0 {
                        cell(x + (k as i64 & 1), z + (k as i64 >> 1), 1, 1, *c);
                    }
                }
            }
            x += CELL;
        }
        z += CELL;
    }
    let mut out: Vec<GroundLayer> = Vec::new();
    for (c, g) in geos {
        let l = layer_look(c);
        out.push(GroundLayer {
            name: l.name.to_string(),
            material: l.material.to_string(),
            geo: g,
            paint: false,
            toned: true,
        });
    }
    if options.tiles_only {
        return out;
    }
    let within = |x: f64, z: f64| x >= a.x && z >= a.z && x < a.x + a.w && z < a.z + a.d;
    let own;
    let share = match options.share {
        Some(s) => s,
        None => {
            own = Share {
                aprons: paving
                    .pieces
                    .iter()
                    .filter(|p| {
                        p.edge == Edge::Exact && within(centroid(&p.poly)[0], centroid(&p.poly)[1])
                    })
                    .cloned()
                    .collect(),
                bays: paving
                    .bays
                    .iter()
                    .filter(|b| within(centroid(&b.corners)[0], centroid(&b.corners)[1]))
                    .cloned()
                    .collect(),
                signs: Vec::new(),
            };
            &own
        }
    };
    let asphalt = Toner::new(PAVING_LOOK.asphalt, surface_tone(2)).at(1.0);
    let mut aprons = Geo::new();
    for p in &share.aprons {
        if p.surface == super::town_paving::PavingSurface::Asphalt {
            lay(&mut aprons, &p.poly, APRON_Y, &|_, _| asphalt, terrain);
        }
    }
    if !aprons.empty() {
        out.push(GroundLayer {
            name: "carParks".to_string(),
            material: "material.road".to_string(),
            geo: aprons,
            paint: false,
            toned: true,
        });
    }
    let mut lines = Geo::new();
    lines.color(PAVING_LOOK.line, PAINT_FINISH);
    let paint: V3 = [lines.r, lines.g, lines.b];
    for b in &share.bays {
        for [p, q] in &b.lines {
            let l = pmath::hypot(q[0] - p[0], q[1] - p[1]);
            if l < 1e-6 {
                continue;
            }
            let (nx, nz) = (
                (-(q[1] - p[1]) / l) * (LINE / 2.0),
                ((q[0] - p[0]) / l) * (LINE / 2.0),
            );
            lay(
                &mut lines,
                &[
                    [p[0] + nx, p[1] + nz],
                    [q[0] + nx, q[1] + nz],
                    [q[0] - nx, q[1] - nz],
                    [p[0] - nx, p[1] - nz],
                ],
                LINE_Y,
                &|_, _| paint,
                terrain,
            );
        }
    }
    if !lines.empty() {
        out.push(GroundLayer {
            name: "bayLines".to_string(),
            material: "paint".to_string(),
            geo: lines,
            paint: true,
            toned: false,
        });
    }
    out
}

/// A paved cell (`s` x `t` m from (`x`, `z`)) of tiles paved with `c` into `g`: the stone cut at its joints, each part
/// toned; a tile laid in part (`part`), only that part of it.
fn lay_cell(
    g: &mut Geo,
    x: f64,
    z: f64,
    s: f64,
    t: f64,
    c: u8,
    terrain: Option<&Terrain>,
    part: Option<&[Poly]>,
) {
    let l = layer_look(c);
    for cc in course_cells(
        x,
        z,
        x + s,
        z + t,
        if c == Tile::STONE { COURSE } else { 0.0 },
    ) {
        let [a0, b0, a1, b1] = cc.cell;
        let tone = if cc.joint { l.joint } else { l.tone };
        let tint = move |u: f64, v: f64| {
            tone.at(1.0 + (value_noise(u / 2.3, v / 2.3, 977.0, 0.0) - 0.5) * 2.0 * VARY)
        };
        match part {
            None => lay(
                g,
                &[[a0, b0], [a1, b0], [a1, b1], [a0, b1]],
                PAVING_Y,
                &tint,
                terrain,
            ),
            Some(parts) => {
                for q in parts {
                    lay(g, &clip_rect(q, a0, b0, a1, b1), PAVING_Y, &tint, terrain);
                }
            }
        }
    }
}

/// What a chunk's share of the paved ground adds to its plan (`streetGround`): the P signs' instances (x, z, 1, 1, yaw
/// and a height if there is one) and the ground layers.
#[derive(Default)]
pub struct PlanAdds {
    pub signs: Vec<Vec<f64>>,
    pub ground: Vec<GroundLayer>,
}

/// A paving's chunks, shares and keys, worked out once for it (the TS keeps them in `WeakMap`s by paving).
pub struct StreetGround<'a> {
    pub paving: &'a TownPaving,
    shares: HashMap<i64, Share>,
    keys: RefCell<HashMap<i64, String>>,
    chunks: RefCell<Option<((usize, usize), Vec<f64>)>>,
}

impl<'a> StreetGround<'a> {
    /// `world`'s paving (`town_paving(&world.into())`, kept by the caller).
    pub fn new(paving: &'a TownPaving) -> Self {
        StreetGround {
            paving,
            shares: shares(paving),
            keys: RefCell::default(),
            chunks: RefCell::default(),
        }
    }

    /// The chunks the paved ground has a share in (the street plans them at every build).
    pub fn chunks(&self, world: &WorldStructure) -> Vec<f64> {
        let (w, d) = ground_of(world);
        if let Some((size, ids)) = &*self.chunks.borrow() {
            if *size == (w, d) {
                return ids.clone();
            }
        }
        let tiles = self.paving.tiles(w, d);
        let mut ids: Vec<f64> = Vec::new();
        let mut seen = std::collections::HashSet::new();
        let mut add = |id: f64, ids: &mut Vec<f64>| {
            if seen.insert(id as i64) {
                ids.push(id);
            }
        };
        // (A chunk with a paved tile: its rows looked along a tile at a time.)
        for z in 0..d {
            let row = z * w;
            let mut x = 0;
            while x < w {
                if tiles[row + x] != 0 {
                    add(chunk_at(x as f64, z as f64), &mut ids);
                    x = (((x as f64 / CHUNK).floor() + 1.0) * CHUNK - 1.0) as usize;
                }
                x += 1;
            }
        }
        let mut shared: Vec<i64> = self.shares.keys().copied().collect();
        shared.sort_unstable();
        for id in shared {
            add(id as f64, &mut ids);
        }
        *self.chunks.borrow_mut() = Some(((w, d), ids.clone()));
        ids
    }

    /// What chunk `id`'s share of the paved ground is drawn from, as a key ('': none): its tiles, aprons, bays and signs;
    /// with the viewed lot `focus` (whose own paving it draws) where that lot is in it. `layers`: the ground's layers as
    /// well as the signs (the game's street; the menus' town draws its ground whole).
    pub fn key(
        &self,
        world: &WorldStructure,
        id: f64,
        focus: Option<usize>,
        layers: bool,
    ) -> String {
        let cached = self.keys.borrow().get(&(id as i64)).cloned();
        let key = match cached {
            Some(k) => k,
            None => {
                let (w, d) = ground_of(world);
                let laid = self.paving.laid(w, d);
                let r = chunk_rect(id);
                let mut codes: Vec<f64> = Vec::new();
                let mut any = false;
                let (zs, ze) = (
                    f64::max(0.0, r.z) as usize,
                    f64::min(d as f64, r.z + r.d) as usize,
                );
                let (xs, xe) = (
                    f64::max(0.0, r.x) as usize,
                    f64::min(w as f64, r.x + r.w) as usize,
                );
                for z in zs..ze {
                    for x in xs..xe {
                        let c = laid.codes[z * w + x];
                        codes.push(f64::from(c));
                        any = any || c > 0;
                        // (A tile laid in part: where its edge runs.)
                        for q in laid.parts.get(&(z * w + x)).map(|p| &p[..]).unwrap_or(&[]) {
                            codes.push(-1.0);
                            codes.extend(q.iter().flat_map(|p| [p[0], p[1]]));
                        }
                    }
                }
                let share = self.shares.get(&(id as i64));
                let aprons: Vec<f64> = share
                    .map(|s| {
                        s.aprons
                            .iter()
                            .flat_map(|p| p.poly.iter().flat_map(|q| [q[0], q[1]]))
                            .collect()
                    })
                    .unwrap_or_default();
                let bays: Vec<f64> = share
                    .map(|s| {
                        s.bays
                            .iter()
                            .flat_map(|b| {
                                b.lines
                                    .iter()
                                    .flat_map(|l| [l[0][0], l[0][1], l[1][0], l[1][1]])
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                let signs: Vec<f64> = share
                    .map(|s| s.signs.iter().flatten().copied().collect())
                    .unwrap_or_default();
                let tiles_key = if any {
                    format!("t{}", hash_numbers(&codes, FNV_OFFSET))
                } else {
                    String::new()
                };
                let rest = if !aprons.is_empty() || !bays.is_empty() {
                    let mut all = aprons;
                    all.push(-1.0);
                    all.extend(bays);
                    format!("a{}", hash_numbers(&all, FNV_OFFSET))
                } else {
                    String::new()
                };
                let key = if !tiles_key.is_empty() || !rest.is_empty() || !signs.is_empty() {
                    format!(
                        "{tiles_key}|{rest}|{}",
                        if signs.is_empty() {
                            String::new()
                        } else {
                            hash_numbers(&signs, FNV_OFFSET).to_string()
                        }
                    )
                } else {
                    String::new()
                };
                self.keys.borrow_mut().insert(id as i64, key.clone());
                key
            }
        };
        if key.is_empty() {
            return String::new();
        }
        if !layers {
            let signs = key.split('|').nth(2).unwrap_or("");
            return if signs.is_empty() {
                String::new()
            } else {
                format!("s{signs}")
            };
        }
        let lot = focus.and_then(|f| world.plots.get(f));
        let Some(lot) = lot.filter(|_| key.starts_with('t')) else {
            return key;
        };
        let r = chunk_rect(id);
        let meets =
            lot.x < r.x + r.w && lot.x + lot.w > r.x && lot.z < r.z + r.d && lot.z + lot.d > r.z;
        if meets {
            use client_base::js::number_to_string as num;
            format!(
                "{key}|f{}",
                hash_string(
                    &format!(
                        "{},{},{},{}",
                        num(lot.x),
                        num(lot.z),
                        num(lot.w),
                        num(lot.d)
                    ),
                    FNV_OFFSET
                )
            )
        } else {
            key
        }
    }

    /// Chunk `id`'s share of the paved ground: its P signs and, with `layers`, its layers (the viewed lot `focus`'s own
    /// paving left to it), on the ground as the ground tiles draw it where the town follows its land (`terrain`; none: at 0).
    /// Add them to the chunk's plan (`ChunkPlan.batches[PARKING_SIGN]`, `ChunkPlan.ground`).
    pub fn plan(
        &self,
        world: &WorldStructure,
        id: f64,
        terrain: Option<&Terrain>,
        focus: Option<usize>,
        layers: bool,
    ) -> PlanAdds {
        let mut adds = PlanAdds::default();
        if self.key(world, id, focus, layers).is_empty() {
            return adds;
        }
        let share = self.shares.get(&(id as i64));
        for s in share.map(|s| &s.signs[..]).unwrap_or(&[]) {
            let y = terrain.map_or(0.0, |t| t.at(s[0], s[1]));
            adds.signs.push(if y != 0.0 {
                vec![s[0], s[1], 1.0, 1.0, s[2], y]
            } else {
                vec![s[0], s[1], 1.0, 1.0, s[2]]
            });
        }
        if !layers {
            return adds;
        }
        let lot = focus.and_then(|f| world.plots.get(f));
        let skip = lot.map(|l| Rect {
            x: l.x,
            z: l.z,
            w: l.w,
            d: l.d,
        });
        let empty = Share::default();
        let r = chunk_rect(id);
        adds.ground = paving_layers(
            world,
            self.paving,
            Some(Rect {
                x: r.x,
                z: r.z,
                w: r.w,
                d: r.d,
            }),
            &LayerOptions {
                terrain,
                skip,
                tiles_only: false,
                share: Some(share.unwrap_or(&empty)),
            },
        );
        adds
    }
}

/// `town_paving` of a world: a convenience for callers that keep the paving.
pub fn paving_of(world: &WorldStructure) -> TownPaving {
    town_paving(&PavingWorld::from(world))
}
