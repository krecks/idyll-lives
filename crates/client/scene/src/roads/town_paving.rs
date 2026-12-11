//! The town's paved ground, one source for near and far.
//!
//! The centre's outlines and squares, the courts and yards the town lays (`WorldMeta.paving`), the car parks' aprons and
//! their bays' lines (`WorldStructure.carParks`, `parking`), and the P signs. The rule: a centre's outline is paved, but
//! for its lots, its greens and its water; a place's or a flats building's lot in it is paved through its `court` pieces.
//! Paving is laid by tiles, a tile whole where it is wholly in a piece (less its holes and cuts) and in part along a
//! piece's edge, cut straight along it (`parts`), so a slanted outline is not stepped.
//!
//! The caller keeps the `TownPaving` it made, and the answers are memoised in it.

use client_base::pmath;
use client_base::protocol_town::{
    CarPark, ParkingBay, PavedKind, PlotInfo, RoadPlan, WorldMeta, ZoneKind,
};
use client_base::protocol_world::WorldStructure;
use client_worldgen::footprints::{ccw, signed_area2, to_outline};
use client_worldgen::junctions::carriageway;
use client_worldgen::land::LAND_CELL;
use client_worldgen::roads_basics::centroid;
use client_worldgen::roads_shapes::raster_roads;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

/// An outline on the ground (town metres, x and z).
pub type Poly = Vec<[f64; 2]>;

/// A rectangle on the ground (town metres, x and z its corner).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub z: f64,
    pub w: f64,
    pub d: f64,
}

/// What `town_paving` reads: the lots (to leave homes out), the meta's centres and paving, the bays and car parks.
#[derive(Clone, Copy)]
pub struct PavingWorld<'a> {
    pub plots: &'a [PlotInfo],
    pub meta: Option<&'a WorldMeta>,
    pub parking: Option<&'a [ParkingBay]>,
    pub car_parks: Option<&'a [CarPark]>,
}

impl<'a> From<&'a WorldStructure> for PavingWorld<'a> {
    fn from(w: &'a WorldStructure) -> Self {
        PavingWorld {
            plots: &w.plots,
            meta: w.meta.as_ref(),
            parking: w.parking.as_deref(),
            car_parks: w.car_parks.as_deref(),
        }
    }
}

/// What a piece is paved with: the centre's stone in courses, a workshop's yard, a car park's asphalt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PavingSurface {
    Stone,
    Yard,
    Asphalt,
}

/// What a piece is (a car park's apron is `CarPark`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PieceKind {
    Centre,
    Square,
    Court,
    Yard,
    CarPark,
}

/// How a piece is laid: by the tiles whose middles it covers, or by its own outline (a convex outline turned to its road).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    Tiles,
    Exact,
}

/// A piece to pave: what it is, its outline (counter-clockwise seen from above), the lots cut out of it (`holes`) and the
/// greens and water (`cuts`, outlines), how far apart its courses' joints are (m, 0: none), what it is paved with, and how
/// it is laid. `plot`: the lot it is the court or yard of (that lot draws it while it is in view).
#[derive(Clone, Debug, PartialEq)]
pub struct PavingDraw {
    pub kind: PieceKind,
    pub poly: Poly,
    pub holes: Vec<Rect>,
    pub course: f64,
    pub surface: PavingSurface,
    pub edge: Edge,
    pub cuts: Option<Vec<Poly>>,
    pub plot: Option<f64>,
}

/// A parking bay as drawn: its corners (the bay's own rectangle) and its painted lines (each a segment).
#[derive(Clone, Debug, PartialEq)]
pub struct BayDraw {
    pub corners: Poly,
    pub lines: Vec<[[f64; 2]; 2]>,
}

/// What each tile laid by tiles is paved with (`TownPaving::tiles`).
pub struct Tile;
impl Tile {
    pub const NONE: u8 = 0;
    pub const STONE: u8 = 1;
    pub const YARD: u8 = 2;
}

/// The paving's colours as they show (sRGB, the texture's mean through its material and tone).
pub struct PavingLook {
    pub stone: &'static str,
    pub joint: &'static str,
    pub yard: &'static str,
    pub asphalt: &'static str,
    pub line: &'static str,
}
pub const PAVING_LOOK: PavingLook = PavingLook {
    stone: "#B3A58E",
    joint: "#A4967F",
    yard: "#9A8C74",
    asphalt: "#55544F",
    line: "#D6D6D0",
};

/// The centre's courses (m apart), and how wide a joint between two is (m).
pub const COURSE: f64 = 5.0;
pub const JOINT: f64 = 0.5;
/// A bay as the simulation parks in it: 3 m along its road by 6 deep, its lines (`LINE` m wide) 2.8 m apart along its
/// sides and 5.6 m long, and one across its far end.
pub struct Bay {
    pub w: f64,
    pub d: f64,
    pub lines: [f64; 2],
}
pub const BAY: Bay = Bay {
    w: 3.0,
    d: 6.0,
    lines: [2.8, 5.6],
};
pub const LINE: f64 = 0.1;
const SIDE: f64 = BAY.lines[0] / 2.0;
const HALF: f64 = BAY.lines[1] / 2.0;
const END: f64 = HALF - LINE / 2.0;
/// A lone bay's apron is a little bigger than the bay, so its lines lie on asphalt.
const LONE_W: f64 = 3.4;
const LONE_D: f64 = 6.2;
/// A tile wholly under a road's carriageway is the road's, not paved: its middle this far inside the kerb.
const UNDER_ROAD: f64 = std::f64::consts::FRAC_1_SQRT_2;
/// A tile's part along an edge smaller than this (m²) is not paved; a corner this near an outline (m) is on it.
const SLIVER: f64 = 1e-3;
const ON_EDGE: f64 = 1e-6;

/// The tiles the pieces laid by tiles pave over a `w` x `d` ground, and the part of each paved in part.
pub struct Laid {
    pub codes: Vec<u8>,
    pub parts: HashMap<usize, Vec<Poly>>,
}

/// The town's paving as drawn (`town_paving`): the pieces, the bays' lines, the P signs (x, z, yaw).
pub struct TownPaving {
    pub pieces: Vec<PavingDraw>,
    pub bays: Vec<BayDraw>,
    pub signs: Vec<[f64; 3]>,
    roads: Vec<RoadPlan>,
    laid: RefCell<HashMap<(usize, usize), Rc<Laid>>>,
    masks: RefCell<HashMap<(usize, usize, bool), Rc<Vec<u8>>>>,
}

impl TownPaving {
    fn none() -> TownPaving {
        TownPaving {
            pieces: Vec::new(),
            bays: Vec::new(),
            signs: Vec::new(),
            roads: Vec::new(),
            laid: RefCell::default(),
            masks: RefCell::default(),
        }
    }

    /// The tiles laid and the parts laid in part, over `w` x `d`.
    pub fn laid(&self, w: usize, d: usize) -> Rc<Laid> {
        self.laid
            .borrow_mut()
            .entry((w, d))
            .or_insert_with(|| Rc::new(lay_tiles(&self.pieces, &self.roads, w, d)))
            .clone()
    }

    /// What each tile laid by tiles is paved with, over `w` x `d`, whole or in part: `Tile::STONE`, `Tile::YARD`, else 0.
    pub fn tiles(&self, w: usize, d: usize) -> Vec<u8> {
        self.laid(w, d).codes.clone()
    }

    /// One per tile over `w` x `d` (row-major from the world's corner): 1 where the ground is paved (`any`: where any of a
    /// piece reaches into the tile; else where it covers the tile's middle).
    pub fn mask(&self, w: usize, d: usize, any: bool) -> Rc<Vec<u8>> {
        if let Some(m) = self.masks.borrow().get(&(w, d, any)) {
            return m.clone();
        }
        let mut out = vec![0u8; w * d];
        let laid = self.laid(w, d);
        // (A tile laid in part: paved at all with `any`, else where its middle is.)
        for (i, o) in out.iter_mut().enumerate() {
            if laid.codes[i] == 0 {
                continue;
            }
            let polys = laid.parts.get(&i);
            if polys.is_none()
                || any
                || polys.is_some_and(|ps| {
                    ps.iter()
                        .any(|q| in_convex(q, (i % w) as f64 + 0.5, (i / w) as f64 + 0.5))
                })
            {
                *o = 1;
            }
        }
        for p in &self.pieces {
            if p.edge == Edge::Exact {
                fill_convex(&mut out, w, d, &p.poly, &p.holes, any);
            }
        }
        let rc = Rc::new(out);
        self.masks.borrow_mut().insert((w, d, any), rc.clone());
        rc
    }
}

/// The town's paved ground (see the top of this file).
pub fn town_paving(world: &PavingWorld) -> TownPaving {
    let Some(meta) = world.meta else {
        return TownPaving::none();
    };
    draw_paving(world, meta)
}

fn draw_paving(world: &PavingWorld, meta: &WorldMeta) -> TownPaving {
    let lots: Vec<Rect> = world
        .plots
        .iter()
        .map(|p| Rect {
            x: p.x,
            z: p.z,
            w: p.w,
            d: p.d,
        })
        .collect();
    let holes_in = |poly: &[[f64; 2]]| -> Vec<Rect> {
        let [x0, z0, x1, z1] = box_of(poly);
        lots.iter()
            .filter(|r| r.x < x1 && r.x + r.w > x0 && r.z < z1 && r.z + r.d > z0)
            .copied()
            .collect()
    };
    let mut unpaved: Vec<Poly> = meta.greens.clone().unwrap_or_default();
    unpaved.extend(
        meta.zones
            .iter()
            .flatten()
            .filter(|z| z.kind == ZoneKind::Water)
            .map(|z| z.poly.clone()),
    );
    let cuts_in = |poly: &[[f64; 2]]| -> Vec<Poly> {
        let [x0, z0, x1, z1] = box_of(poly);
        unpaved
            .iter()
            .filter(|c| {
                let [a, b, e, f] = box_of(c);
                a < x1 && e > x0 && b < z1 && f > z0
            })
            .cloned()
            .collect()
    };
    let mut pieces: Vec<PavingDraw> = Vec::new();
    let written = meta.paving.as_deref().unwrap_or(&[]);
    let has = |k: PavedKind| written.iter().any(|p| p.kind == k);
    // The centres and their squares as the town file has them, where its paving does not say them itself.
    for c in meta.centre.iter().flatten() {
        if !has(PavedKind::Centre) && c.poly.len() >= 3 {
            pieces.push(PavingDraw {
                kind: PieceKind::Centre,
                poly: c.poly.clone(),
                holes: holes_in(&c.poly),
                cuts: Some(cuts_in(&c.poly)),
                course: COURSE,
                surface: PavingSurface::Stone,
                edge: Edge::Tiles,
                plot: None,
            });
        }
        if let Some(sq) = &c.square {
            if !has(PavedKind::Square) && sq.len() >= 3 {
                pieces.push(PavingDraw {
                    kind: PieceKind::Square,
                    poly: sq.clone(),
                    holes: holes_in(sq),
                    cuts: Some(cuts_in(sq)),
                    course: COURSE,
                    surface: PavingSurface::Stone,
                    edge: Edge::Tiles,
                    plot: None,
                });
            }
        }
    }
    // What the town lays: a centre or square less its lots, greens and water; a court or yard as it is (on its lot).
    for p in written {
        if p.poly.len() < 3 {
            continue;
        }
        let open = matches!(p.kind, PavedKind::Centre | PavedKind::Square);
        let (kind, course) = match p.kind {
            PavedKind::Centre => (PieceKind::Centre, COURSE),
            PavedKind::Square => (PieceKind::Square, COURSE),
            PavedKind::Court => (PieceKind::Court, COURSE),
            PavedKind::Yard => (PieceKind::Yard, 0.0),
        };
        pieces.push(PavingDraw {
            kind,
            poly: p.poly.clone(),
            holes: if open { holes_in(&p.poly) } else { Vec::new() },
            cuts: open.then(|| cuts_in(&p.poly)),
            course,
            surface: if p.kind == PavedKind::Yard {
                PavingSurface::Yard
            } else {
                PavingSurface::Stone
            },
            edge: Edge::Tiles,
            plot: p.plot,
        });
    }
    // The car parks' aprons, and a lone bay's own (a bay of no car park the town file has).
    let parks = world.car_parks.unwrap_or(&[]);
    for c in parks {
        if c.poly.len() >= 3 {
            pieces.push(PavingDraw {
                kind: PieceKind::CarPark,
                poly: c.poly.clone(),
                holes: Vec::new(),
                course: 0.0,
                surface: PavingSurface::Asphalt,
                edge: Edge::Exact,
                cuts: None,
                plot: None,
            });
        }
    }
    let mut bays: Vec<BayDraw> = Vec::new();
    struct Side {
        park: i64,
        a: [f64; 2],
        b: [f64; 2],
    }
    let mut sides: Vec<Side> = Vec::new();
    for (i, bay) in world.parking.unwrap_or(&[]).iter().enumerate() {
        let lone = match bay.park {
            None => true,
            Some(p) => parks.get(p as usize).is_none() || p < 0.0 || p.fract() != 0.0,
        };
        let park = if lone {
            -1 - i as i64
        } else {
            bay.park.unwrap_or(0.0) as i64
        };
        let at = BayFrame::new(bay.x, bay.z, bay.yaw);
        if lone {
            pieces.push(PavingDraw {
                kind: PieceKind::CarPark,
                poly: at.rect(LONE_W, LONE_D),
                holes: Vec::new(),
                course: 0.0,
                surface: PavingSurface::Asphalt,
                edge: Edge::Exact,
                cuts: None,
                plot: None,
            });
        }
        let lines = vec![
            at.seg(-SIDE, -HALF, -SIDE, HALF),
            at.seg(SIDE, -HALF, SIDE, HALF),
            at.seg(-BAY.w / 2.0, END, BAY.w / 2.0, END),
        ];
        bays.push(BayDraw {
            corners: at.rect(BAY.w, BAY.d),
            lines: lines.clone(),
        });
        sides.push(Side {
            park,
            a: lines[0][0],
            b: lines[0][1],
        });
        sides.push(Side {
            park,
            a: lines[1][0],
            b: lines[1][1],
        });
    }
    // Two bays side by side share the line between them: the two sides' lines as one, between where they were.
    // (Only a car park's own: a lone bay is a park of its own.)
    let mid = |p: [f64; 2], q: [f64; 2]| [(p[0] + q[0]) / 2.0, (p[1] + q[1]) / 2.0];
    let mut order: Vec<i64> = Vec::new();
    for s in &sides {
        if !order.contains(&s.park) {
            order.push(s.park);
        }
    }
    for park in order {
        let row: Vec<usize> = (0..sides.len())
            .filter(|&k| sides[k].park == park)
            .collect();
        for i in 0..row.len() {
            for j in i + 1..row.len() {
                let (s, t) = (row[i], row[j]);
                let far =
                    pmath::hypot(sides[s].a[0] - sides[t].a[0], sides[s].a[1] - sides[t].a[1])
                        > 0.3
                        || pmath::hypot(
                            sides[s].b[0] - sides[t].b[0],
                            sides[s].b[1] - sides[t].b[1],
                        ) > 0.3;
                if far {
                    continue;
                }
                let (a, b) = (mid(sides[s].a, sides[t].a), mid(sides[s].b, sides[t].b));
                sides[s].a = a;
                sides[s].b = b;
                sides[t].a = a;
                sides[t].b = b;
            }
        }
    }
    for (i, b) in bays.iter_mut().enumerate() {
        let (l, r) = (&sides[i * 2], &sides[i * 2 + 1]);
        b.lines[0] = [l.a, l.b];
        b.lines[1] = [r.a, r.b];
    }
    // (A shared line once: the second bay's copy of it goes.)
    let mut seen: std::collections::HashSet<[i64; 4]> = std::collections::HashSet::new();
    let key = |a: [f64; 2], c: [f64; 2]| {
        [a[0], a[1], c[0], c[1]].map(|v| client_base::js::round(v * 100.0) as i64)
    };
    for b in bays.iter_mut() {
        b.lines.retain(|[a, c]| {
            let (k, back) = (key(*a, *c), key(*c, *a));
            if seen.contains(&k) || seen.contains(&back) {
                return false;
            }
            seen.insert(k);
            true
        });
    }
    let signs = parks
        .iter()
        .map(|c| [c.sign[0], c.sign[1], c.sign[2]])
        .collect();
    TownPaving {
        pieces,
        bays,
        signs,
        roads: meta.roads.clone().unwrap_or_default(),
        laid: RefCell::default(),
        masks: RefCell::default(),
    }
}

/// A bay's frame: a point `u` across it and `v` along the way its car faces (from its middle), as segments and rectangles.
struct BayFrame {
    x: f64,
    z: f64,
    fx: f64,
    fz: f64,
}

impl BayFrame {
    fn new(x: f64, z: f64, yaw: f64) -> Self {
        BayFrame {
            x,
            z,
            fx: pmath::sin(yaw),
            fz: pmath::cos(yaw),
        }
    }
    fn p(&self, u: f64, v: f64) -> [f64; 2] {
        [
            self.x + self.fz * u + self.fx * v,
            self.z - self.fx * u + self.fz * v,
        ]
    }
    fn seg(&self, u0: f64, v0: f64, u1: f64, v1: f64) -> [[f64; 2]; 2] {
        [self.p(u0, v0), self.p(u1, v1)]
    }
    /// Its rectangle `w` across by `d` along, counter-clockwise seen from above.
    fn rect(&self, w: f64, d: f64) -> Poly {
        let mut v = vec![
            self.p(-w / 2.0, -d / 2.0),
            self.p(w / 2.0, -d / 2.0),
            self.p(w / 2.0, d / 2.0),
            self.p(-w / 2.0, d / 2.0),
        ];
        ccw(&mut v);
        v
    }
}

/// A polygon's box: x0, z0, x1, z1.
pub fn box_of(poly: &[[f64; 2]]) -> [f64; 4] {
    let (mut x0, mut z0, mut x1, mut z1) = (
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    );
    for &[x, z] in poly {
        (x0, z0, x1, z1) = (x0.min(x), z0.min(z), x1.max(x), z1.max(z));
    }
    [x0, z0, x1, z1]
}

/// The tiles the pieces laid by tiles pave, and the part of each tile they pave in part: each piece's ground less its
/// holes and cuts, stone over yard where two meet, and none on a tile wholly under a carriageway (the road is drawn there).
fn lay_tiles(pieces: &[PavingDraw], roads: &[RoadPlan], w: usize, d: usize) -> Laid {
    let mut codes = vec![0u8; w * d];
    let mut whole = vec![0u8; w * d];
    let mut parts: HashMap<usize, Vec<Poly>> = HashMap::new();
    let (wf, df) = (w as f64, d as f64);
    for p in pieces {
        if p.edge != Edge::Tiles {
            continue;
        }
        let code = if p.surface == PavingSurface::Yard {
            Tile::YARD
        } else {
            Tile::STONE
        };
        let [bx0, bz0, bx1, bz1] = box_of(&p.poly);
        let (x0, z0) = (f64::max(0.0, bx0.floor()), f64::max(0.0, bz0.floor()));
        let (x1, z1) = (f64::min(wf, bx1.ceil()), f64::min(df, bz1.ceil()));
        if x1 <= x0 || z1 <= z0 {
            continue;
        }
        let (x0, z0, x1, z1) = (x0 as i64, z0 as i64, x1 as i64, z1 as i64);
        let cuts: &[Poly] = p.cuts.as_deref().unwrap_or(&[]);
        // Which of the tiles' corners are in the piece (and in none of its cuts), row by row.
        let cw = (x1 - x0 + 1) as usize;
        let mut corner = vec![0u8; cw * (z1 - z0 + 1) as usize];
        for z in z0..=z1 {
            let row = (z - z0) as usize * cw;
            spans(&p.poly, z as f64, x0, x1, &mut |x| {
                corner[row + (x - x0) as usize] = 1
            });
            for c in cuts {
                spans(c, z as f64, x0, x1, &mut |x| {
                    corner[row + (x - x0) as usize] = 0
                });
            }
        }
        // (The signed distance at a corner, worked out only where a tile's corners differ: in the piece, positive.)
        let mut signed: HashMap<usize, f64> = HashMap::new();
        let mut at = |x: i64, z: i64| -> f64 {
            let k = (z - z0) as usize * cw + (x - x0) as usize;
            if let Some(v) = signed.get(&k) {
                return *v;
            }
            let (xf, zf) = (x as f64, z as f64);
            let mut v = to_outline(&p.poly, xf, zf);
            for c in cuts {
                v = v.min(to_outline(c, xf, zf));
            }
            // (A corner on the outline takes the side its tile's corners were counted on, a hair from it.)
            v = v.max(ON_EDGE);
            let v = if corner[k] != 0 { v } else { -v };
            signed.insert(k, v);
            v
        };
        // (The tiles the outline runs through, sampled 5 cm apart: only these can be partly in it with no corner
        // inside; a stretch shorter than that grazing a tile's corner cuts off less than a sliver.)
        let bw = (x1 - x0) as usize;
        let mut crossed = vec![0u8; bw * (z1 - z0) as usize];
        for (k, &a) in p.poly.iter().enumerate() {
            let b = p.poly[(k + 1) % p.poly.len()];
            let steps = (pmath::hypot(b[0] - a[0], b[1] - a[1]) / 0.05)
                .ceil()
                .max(1.0) as usize;
            for s in 0..=steps {
                let t = s as f64 / steps as f64;
                let (x, z) = (
                    (a[0] + (b[0] - a[0]) * t).floor() as i64,
                    (a[1] + (b[1] - a[1]) * t).floor() as i64,
                );
                if (x0..x1).contains(&x) && (z0..z1).contains(&z) {
                    crossed[(z - z0) as usize * bw + (x - x0) as usize] = 1;
                }
            }
        }
        // (The tiles whose middles are in a hole, marked once for the piece.)
        let mut holes = vec![0u8; bw * (z1 - z0) as usize];
        for r in &p.holes {
            let (zs, ze) = (
                z0.max(pmath_ceil(r.z - 0.5)),
                z1.min(pmath_ceil(r.z + r.d - 0.5)),
            );
            let (xs, xe) = (
                x0.max(pmath_ceil(r.x - 0.5)),
                x1.min(pmath_ceil(r.x + r.w - 0.5)),
            );
            for z in zs..ze {
                for x in xs..xe {
                    holes[(z - z0) as usize * bw + (x - x0) as usize] = 1;
                }
            }
        }
        for z in z0..z1 {
            for x in x0..x1 {
                let k = (z - z0) as usize * cw + (x - x0) as usize;
                let n = corner[k] + corner[k + 1] + corner[k + cw] + corner[k + cw + 1];
                let i = z as usize * w + x as usize;
                let holed = holes[(z - z0) as usize * bw + (x - x0) as usize] == 1;
                if whole[i] == Tile::STONE || (whole[i] != 0 && code == Tile::YARD) || holed {
                    continue;
                }
                if n == 4 {
                    whole[i] = code;
                    codes[i] = code;
                    parts.remove(&i);
                    continue;
                }
                if whole[i] != 0 {
                    continue;
                }
                let cell_parts = if n == 0 {
                    if crossed[(z - z0) as usize * bw + (x - x0) as usize] == 0 {
                        continue;
                    }
                    spike_parts(&p.poly, cuts, x, z)
                } else {
                    cross_tile(
                        x as f64,
                        z as f64,
                        [at(x, z), at(x + 1, z), at(x + 1, z + 1), at(x, z + 1)],
                    )
                    .into_iter()
                    .collect()
                };
                for poly in cell_parts {
                    // (Cut along a tile's own sides, it is whole after all.)
                    if area(&poly) > 1.0 - SLIVER {
                        whole[i] = code;
                        codes[i] = code;
                        parts.remove(&i);
                        break;
                    }
                    let list = parts.entry(i).or_default();
                    if !list.iter().any(|q| {
                        q.len() == poly.len()
                            && q.iter()
                                .zip(&poly)
                                .all(|(c, o)| c[0] == o[0] && c[1] == o[1])
                    }) {
                        list.push(poly);
                    }
                    if codes[i] != Tile::STONE {
                        codes[i] = code;
                    }
                }
            }
        }
    }
    if !roads.is_empty() {
        let under = raster_roads(
            roads.iter(),
            w,
            d,
            &|r| carriageway(r) / 2.0 - UNDER_ROAD,
            0.0,
            None,
            None,
        );
        for i in 0..codes.len() {
            if under[i] == 0 {
                continue;
            }
            codes[i] = 0;
            parts.remove(&i);
        }
    }
    Laid { codes, parts }
}

fn pmath_ceil(x: f64) -> i64 {
    x.ceil() as i64
}

/// Calls `each` with every whole `x` from `x0` to `x1` (both in) at which point (`x`, `z`) is inside `poly` (even-odd)
/// or on its outline.
fn spans(poly: &[[f64; 2]], z: f64, x0: i64, x1: i64, each: &mut dyn FnMut(i64)) {
    let mut xs: Vec<f64> = Vec::new();
    let n = poly.len();
    let mut j = n - 1;
    for i in 0..n {
        let ([xi, zi], [xj, zj]) = (poly[i], poly[j]);
        if (zi > z) != (zj > z) {
            xs.push(xi + ((z - zi) * (xj - xi)) / (zj - zi));
        }
        // (On a side along the row, or at a corner on it: on the outline.)
        if zi == z && zj == z {
            let mut x = x0.max(xi.min(xj).ceil() as i64);
            while (x as f64) <= (x1 as f64).min(xi.max(xj)) {
                each(x);
                x += 1;
            }
        } else if zi == z && xi.fract() == 0.0 && xi >= x0 as f64 && xi <= x1 as f64 {
            each(xi as i64);
        }
        j = i;
    }
    xs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let mut k = 0;
    while k + 1 < xs.len() {
        let mut x = x0.max(xs[k].ceil() as i64);
        while (x as f64) <= (x1 as f64).min(xs[k + 1]) {
            each(x);
            x += 1;
        }
        k += 2;
    }
}

/// The part of tile (`x`, `z`) on the paved side of an edge (its corners' signed distances `v`, round from (`x`, `z`) along
/// x first, paved where over 0: a corner on the edge is not): its paved corners and where its sides cross the edge, convex;
/// None if it is a sliver.
fn cross_tile(x: f64, z: f64, v: [f64; 4]) -> Option<Poly> {
    let c = [[x, z], [x + 1.0, z], [x + 1.0, z + 1.0], [x, z + 1.0]];
    let mut out: Poly = Vec::new();
    for k in 0..4 {
        let (a, b) = (v[k], v[(k + 1) % 4]);
        if a > 0.0 {
            out.push(c[k]);
        }
        if (a > 0.0) != (b > 0.0) {
            let t = a / (a - b);
            let (p, q) = (c[k], c[(k + 1) % 4]);
            let e = [p[0] + (q[0] - p[0]) * t, p[1] + (q[1] - p[1]) * t];
            if out.last().is_none_or(|l| l[0] != e[0] || l[1] != e[1]) {
                out.push(e);
            }
        }
    }
    (out.len() >= 3 && area(&out) > SLIVER).then_some(out)
}

/// The convex parts of a tile (`x`, `z`) covered by `poly` (less `cuts`) when none of the tile's corners are inside.
fn spike_parts(poly: &[[f64; 2]], cuts: &[Poly], x: i64, z: i64) -> Vec<Poly> {
    let clipped = dedup_poly(&clip_rect(
        poly,
        x as f64,
        z as f64,
        x as f64 + 1.0,
        z as f64 + 1.0,
    ));
    if clipped.len() < 3 || area(&clipped) <= SLIVER {
        return Vec::new();
    }
    let parts = if is_convex(&clipped) {
        vec![clipped]
    } else {
        earcut(&clipped)
    };
    parts
        .into_iter()
        .filter(|q| {
            let [cx, cz] = centroid(q);
            !cuts.iter().any(|c| pmath::inside(c, cx, cz))
        })
        .collect()
}

fn dedup_poly(poly: &[[f64; 2]]) -> Poly {
    let mut out: Poly = Vec::with_capacity(poly.len());
    for &p in poly {
        if out
            .last()
            .is_none_or(|q| (p[0] - q[0]).abs() > 1e-12 || (p[1] - q[1]).abs() > 1e-12)
        {
            out.push(p);
        }
    }
    if out.len() > 1
        && (out[0][0] - out[out.len() - 1][0]).abs() <= 1e-12
        && (out[0][1] - out[out.len() - 1][1]).abs() <= 1e-12
    {
        out.pop();
    }
    out
}

fn cross2(a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> f64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

fn is_convex(poly: &[[f64; 2]]) -> bool {
    let n = poly.len();
    if n < 3 {
        return false;
    }
    let (mut pos, mut neg) = (false, false);
    for i in 0..n {
        let c = cross2(poly[i], poly[(i + 1) % n], poly[(i + 2) % n]);
        if c > 1e-12 {
            pos = true;
        } else if c < -1e-12 {
            neg = true;
        }
        if pos && neg {
            return false;
        }
    }
    true
}

fn earcut(poly: &[[f64; 2]]) -> Vec<Poly> {
    let mut pts = poly.to_vec();
    ccw(&mut pts);
    let mut out = Vec::new();
    while pts.len() > 3 {
        let n = pts.len();
        let mut clipped = false;
        for i in 0..n {
            let (prev, curr, next) = (pts[(i + n - 1) % n], pts[i], pts[(i + 1) % n]);
            if cross2(prev, curr, next) >= -1e-12 {
                continue;
            }
            let blocked = pts.iter().enumerate().any(|(k, &p)| {
                if k == (i + n - 1) % n || k == i || k == (i + 1) % n {
                    return false;
                }
                cross2(prev, curr, p) <= 0.0
                    && cross2(curr, next, p) <= 0.0
                    && cross2(next, prev, p) <= 0.0
            });
            if !blocked {
                let tri = vec![prev, curr, next];
                if area(&tri) > SLIVER {
                    out.push(tri);
                }
                pts.remove(i);
                clipped = true;
                break;
            }
        }
        if !clipped {
            break;
        }
    }
    if pts.len() == 3 && area(&pts) > SLIVER {
        out.push(pts);
    }
    out
}

/// The area of outline `poly` (m²).
fn area(poly: &[[f64; 2]]) -> f64 {
    signed_area2(poly).abs() / 2.0
}

/// `poly` (convex) less what lies on the right of the line from `a` to `b` (seen from above, x right and z down).
pub fn clip_by(poly: &[[f64; 2]], a: [f64; 2], b: [f64; 2]) -> Poly {
    let side = |p: [f64; 2]| (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]);
    let mut out: Poly = Vec::new();
    for k in 0..poly.len() {
        let (p, q) = (poly[k], poly[(k + 1) % poly.len()]);
        let (sp, sq) = (side(p), side(q));
        if sp >= 0.0 {
            out.push([p[0], p[1]]);
        }
        if (sp >= 0.0) != (sq >= 0.0) {
            let t = sp / (sp - sq);
            out.push([p[0] + (q[0] - p[0]) * t, p[1] + (q[1] - p[1]) * t]);
        }
    }
    out
}

/// `poly` (convex) cut into its parts in each of the triangles the ground tiles draw the land as (each `LAND_CELL` square
/// split from its corner at (x + cell, z) to (x, z + cell)), so each part lies flat on the ground under it.
pub fn terrain_pieces(poly: &[[f64; 2]]) -> Vec<Poly> {
    if poly.len() < 3 {
        return Vec::new();
    }
    let [x0, z0, x1, z1] = box_of(poly);
    let c = LAND_CELL;
    let mut out = Vec::new();
    let mut j = (z0 / c).floor();
    while j * c < z1 {
        let mut i = (x0 / c).floor();
        while i * c < x1 {
            let (a, b, d, e) = (
                [i * c, j * c],
                [(i + 1.0) * c, j * c],
                [(i + 1.0) * c, (j + 1.0) * c],
                [i * c, (j + 1.0) * c],
            );
            // (The square's two triangles, each wound the same way: what is left of each of its sides is in it.)
            for tri in [[a, b, e], [b, d, e]] {
                let mut part = clip_by(poly, tri[0], tri[1]);
                let mut k = 1;
                while k < 3 && part.len() >= 3 {
                    part = clip_by(&part, tri[k], tri[(k + 1) % 3]);
                    k += 1;
                }
                if part.len() >= 3 {
                    out.push(part);
                }
            }
            i += 1.0;
        }
        j += 1.0;
    }
    out
}

/// `poly` (convex) inside the rectangle `x0`..`x1` by `z0`..`z1` (fewer than three corners: none of it is).
pub fn clip_rect(poly: &[[f64; 2]], x0: f64, z0: f64, x1: f64, z1: f64) -> Poly {
    let c = [[x0, z0], [x1, z0], [x1, z1], [x0, z1]];
    let mut out: Poly = poly.iter().map(|&[x, z]| [x, z]).collect();
    let mut k = 0;
    while k < 4 && out.len() >= 3 {
        out = clip_by(&out, c[k], c[(k + 1) % 4]);
        k += 1;
    }
    out
}

/// Where a side from `a` to `b` is cut: its ends, and each joint's two edges between them (`course` m apart; 0: none).
fn stops(a: f64, b: f64, course: f64) -> Vec<f64> {
    let mut out = vec![a];
    if course != 0.0 {
        let mut k = ((a - JOINT / 2.0) / course).ceil();
        while k * course - JOINT / 2.0 < b {
            for e in [k * course - JOINT / 2.0, k * course + JOINT / 2.0] {
                if e > a + 1e-6 && e < b - 1e-6 {
                    out.push(e);
                }
            }
            k += 1.0;
        }
    }
    out.push(b);
    out
}

/// Whether `v` is in a joint between two courses `course` m apart.
fn in_joint(v: f64, course: f64) -> bool {
    course > 0.0 && (v - client_base::js::round(v / course) * course).abs() < JOINT / 2.0
}

/// One cell of a stretch of paving, and whether it is in a joint.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CourseCell {
    pub cell: [f64; 4],
    pub joint: bool,
}

/// A stretch of paving (`x0`..`x1` by `z0`..`z1`) cut at its joints (`course` m apart; 0: none): each cell (x0, z0, x1, z1)
/// and whether it is in a joint. The near ground lays these and the far map paints them.
pub fn course_cells(x0: f64, z0: f64, x1: f64, z1: f64, course: f64) -> Vec<CourseCell> {
    let (xs, zs) = (stops(x0, x1, course), stops(z0, z1, course));
    let mut out = Vec::new();
    for j in 0..zs.len() - 1 {
        for i in 0..xs.len() - 1 {
            out.push(CourseCell {
                cell: [xs[i], zs[j], xs[i + 1], zs[j + 1]],
                joint: in_joint((xs[i] + xs[i + 1]) / 2.0, course)
                    || in_joint((zs[j] + zs[j + 1]) / 2.0, course),
            });
        }
    }
    out
}

/// Marks (1) the tiles of a `w` x `d` grid a convex outline `q` covers the middle of, less `holes` (`any`: those it reaches
/// into at all, near enough: a tile's middle within half its diagonal of it).
pub fn fill_convex(out: &mut [u8], w: usize, d: usize, q: &[[f64; 2]], holes: &[Rect], any: bool) {
    let grow = if any {
        std::f64::consts::FRAC_1_SQRT_2
    } else {
        0.0
    };
    let [bx0, bz0, bx1, bz1] = box_of(q);
    let (x0, x1) = (
        f64::max(0.0, (bx0 - grow).floor()) as usize,
        f64::min(w as f64 - 1.0, (bx1 + grow).ceil()),
    );
    let (z0, z1) = (
        f64::max(0.0, (bz0 - grow).floor()) as usize,
        f64::min(d as f64 - 1.0, (bz1 + grow).ceil()),
    );
    let [cx, cz] = centroid(q);
    let holed = |x: f64, z: f64| {
        holes
            .iter()
            .any(|r| x >= r.x && x < r.x + r.w && z >= r.z && z < r.z + r.d)
    };
    let mut z = z0;
    while (z as f64) <= z1 {
        let mut x = x0;
        while (x as f64) <= x1 {
            let (mut px, mut pz) = (x as f64 + 0.5, z as f64 + 0.5);
            if !holed(px, pz) {
                // (Grown: the tile's middle pulled towards the outline's by up to `grow`.)
                if grow != 0.0 {
                    let l = pmath::hypot(cx - px, cz - pz);
                    if l > 0.0 {
                        (px, pz) = (
                            px + ((cx - px) / l) * grow.min(l),
                            pz + ((cz - pz) / l) * grow.min(l),
                        );
                    }
                }
                if in_convex(q, px, pz) {
                    out[z * w + x] = 1;
                }
            }
            x += 1;
        }
        z += 1;
    }
}

/// Whether (`x`, `z`) is inside convex outline `q`: on the same side of every edge, whichever way round it is wound.
pub fn in_convex(q: &[[f64; 2]], x: f64, z: f64) -> bool {
    let (mut pos, mut neg) = (false, false);
    for k in 0..q.len() {
        let (a, b) = (q[k], q[(k + 1) % q.len()]);
        let v = (b[0] - a[0]) * (z - a[1]) - (b[1] - a[1]) * (x - a[0]);
        if v > 0.0 {
            pos = true;
        } else if v < 0.0 {
            neg = true;
        }
    }
    !(pos && neg)
}
