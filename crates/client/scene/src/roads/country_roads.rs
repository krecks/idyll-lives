//! The roads that connect a town with the world outside, as laid out (engine-neutral): a port of
//! web/src/render/shared/countryRoads.ts (S-05).
//!
//! From wherever a town's road leads out of it (`town_exits`; an older town: both ends of its street, the middle one of
//! several) a country road winds on across the land to the horizon, levelled into the hills and kept off the water. A
//! motorway's carriageways go on straight past the edge side by side, as wide as in the town, a barrier between them
//! (`barriers`), to the end of the land; over water they go on on a low deck (`decks`).

use super::motorway::MOTORWAY;
use super::road_meshes::town_exits;
use client_base::js;
use client_base::noise::mulberry32;
use client_base::pmath;
use client_base::protocol_town::RoadKind;
use client_base::protocol_world::WorldStructure;
use client_base::road_kinds::road_kind;
use std::cell::OnceCell;
use std::collections::{BTreeSet, HashMap};

/// Road widths (m): as wide as the town's streets where they leave it, narrower out in the country.
pub const TOWN_WIDTH: f64 = 6.0;
pub const COUNTRY_WIDTH: f64 = 5.0;
/// Metres between the points of a road.
pub const STEP: f64 = 4.0;
/// Straight out of town for this many points before it starts to wind.
pub const STRAIGHT: usize = 5;
/// A motorway's carriageway past the edge (m: as in the town), how near its pair's end is at the edge, and its barrier's foot.
pub fn motorway_width() -> f64 {
    road_kind(RoadKind::Motorway).width
}
const MOTORWAY_PAIR: f64 = 30.0;
const BARRIER_FOOT: f64 = MOTORWAY.base;
/// A motorway's deck over the water past the edge: its road this far over the water's top (m), and from where it is it
/// comes down to that over this far (m).
pub const DECK_OVER: f64 = 1.6;
const DECK_EASE: f64 = 60.0;
/// A motorway past the edge is on a deck where the water is nearer than this (m).
const DECK_SHORE: f64 = 4.0;
/// Road surface above the levelled ground (m).
pub const LIFT: f64 = 0.06;
/// How far the ground is graded to the road on either side, past its edge (m).
pub const ROAD_VERGE: f64 = 7.0;

/// A rectangle on the ground.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub z: f64,
    pub w: f64,
    pub d: f64,
}

/// What the roads need to know about the land.
pub struct RoadLand<'a> {
    pub seed: f64,
    /// Town size (m).
    pub w: f64,
    pub d: f64,
    /// How far the land reaches past the town.
    pub ring: f64,
    /// Ground height before the roads are cut in.
    pub ground: &'a dyn Fn(f64, f64) -> f64,
    /// Metres past the shoreline (above 0 in the water).
    pub water_edge: &'a dyn Fn(f64, f64) -> f64,
    pub distance_to_town: &'a dyn Fn(f64, f64) -> f64,
    /// The town's built land follows the land's slopes: a road leaves town at the land's height there, not at 0.
    pub follows: bool,
    /// The water's top (m; none: -0.35).
    pub water: Option<f64>,
    /// On a land the town follows, what stands in it at a point: where a motorway leaving town on its bridge is.
    pub surface: Option<&'a dyn Fn(f64, f64) -> f64>,
}

/// A point on a road: where it is, the road's surface height there and its width.
pub type Point = [f64; 4];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NearRoad {
    /// Distance from the road's middle (m).
    pub dist: f64,
    /// Surface height of the road there.
    pub h: f64,
    pub width: f64,
}

/// A motorway carriageway's deck over the water: at each of its points whether it is on it, and the ground there (the bed
/// its piers stand on).
#[derive(Clone, Debug)]
pub struct Deck {
    pub on: Vec<bool>,
    pub bed: Vec<f64>,
}

struct Straight {
    road: Vec<Point>,
    on: Vec<bool>,
    bed: Vec<f64>,
}

/// Side of `near`'s grid cells (m).
const GRID: f64 = 8.0;
/// Segment ids: road index x this + segment index (a road has fewer points).
const SEGMENTS: usize = 1 << 16;
fn cell_key(cx: i64, cz: i64) -> i64 {
    (cx + 32768) * 65536 + (cz + 32768)
}

#[derive(Clone, Default)]
pub struct CountryRoads {
    /// Country roads, each from the town's edge outwards.
    pub roads: Vec<Vec<Point>>,
    /// Side roads joining the ends of a town's streets (flat, on the apron round the town).
    pub links: Vec<Rect>,
    /// Which of `roads` are a motorway's carriageways going on past the edge.
    pub motorways: BTreeSet<usize>,
    /// The barrier between each two carriageways going on side by side: its line (its width the barrier's foot).
    pub barriers: Vec<Vec<Point>>,
    /// Each motorway carriageway's other (`roads` indices, both ways).
    pub pairs: HashMap<usize, usize>,
    pub decks: HashMap<usize, Deck>,
    /// The town's name (its welcome signs).
    pub name: String,
    grid: OnceCell<HashMap<i64, Vec<usize>>>,
}

impl CountryRoads {
    /// The roads of `world` laid on `land` (read only while they are laid).
    pub fn new(land: &RoadLand, world: &WorldStructure, name: &str) -> Self {
        let mut me = CountryRoads {
            roads: Vec::new(),
            links: Vec::new(),
            motorways: BTreeSet::new(),
            barriers: Vec::new(),
            pairs: HashMap::new(),
            decks: HashMap::new(),
            name: name.to_string(),
            grid: OnceCell::new(),
        };
        let exits = town_exits(world);
        // An older town of several streets: side roads joining their ends, the country roads beyond them.
        let mut streets: Vec<_> = match world.meta.as_ref() {
            Some(m) if m.roads.is_none() => {
                m.streets.iter().flatten().filter(|s| s.w >= s.d).collect()
            }
            _ => Vec::new(),
        };
        streets.sort_by(|a, b| a.z.partial_cmp(&b.z).unwrap_or(std::cmp::Ordering::Equal));
        let several = streets.len() > 1;
        if several {
            let (first, last) = (streets[0], streets[streets.len() - 1]);
            me.links.push(Rect {
                x: -TOWN_WIDTH,
                z: first.z,
                w: TOWN_WIDTH,
                d: last.z + last.d - first.z,
            });
            me.links.push(Rect {
                x: land.w,
                z: first.z,
                w: TOWN_WIDTH,
                d: last.z + last.d - first.z,
            });
        }
        // (A motorway's ends: its carriageways' 'out' ends, within a carriageway's reach of each other at each edge.)
        let motor_ends: Vec<[f64; 2]> = world
            .meta
            .as_ref()
            .and_then(|m| m.roads.as_ref())
            .into_iter()
            .flatten()
            .filter(|r| r.kind == Some(RoadKind::Motorway) && r.points.len() >= 2)
            .flat_map(|r| [r.points[0], r.points[r.points.len() - 1]])
            .collect();
        let is_motor = |x: f64, z: f64| {
            motor_ends
                .iter()
                .any(|[mx, mz]| (mx - x).abs() < 0.01 && (mz - z).abs() < 0.01)
        };
        for (k, e) in exits.iter().enumerate() {
            if is_motor(e.x, e.z) {
                continue;
            }
            let road = Self::lay(
                land,
                e.x + if several { e.dx * TOWN_WIDTH } else { 0.0 },
                e.z,
                e.dx,
                e.dz,
                k,
            );
            me.roads.push(road);
        }
        let ends: Vec<_> = exits.iter().filter(|e| is_motor(e.x, e.z)).collect();
        for (k, e) in ends.iter().enumerate() {
            let Some(pair) = ends
                .iter()
                .enumerate()
                .position(|(j, o)| j > k && pmath::hypot(o.x - e.x, o.z - e.z) < MOTORWAY_PAIR)
            else {
                continue;
            };
            let (a, b) = (
                Self::straight(land, e.x, e.z, e.dx, e.dz),
                Self::straight(
                    land,
                    ends[pair].x,
                    ends[pair].z,
                    ends[pair].dx,
                    ends[pair].dz,
                ),
            );
            let n = a.road.len().min(b.road.len());
            if n < 2 {
                continue;
            }
            // (Both on a deck where either is: side by side, at one height there.)
            let on: Vec<bool> = (0..n).map(|i| a.on[i] || b.on[i]).collect();
            me.roads.push(a.road[..n].to_vec());
            let ia = me.roads.len() - 1;
            me.roads.push(b.road[..n].to_vec());
            let ib = me.roads.len() - 1;
            for (r, other, c) in [(ia, ib, &a), (ib, ia, &b)] {
                me.motorways.insert(r);
                me.pairs.insert(r, other);
                if on.iter().any(|w| *w) {
                    me.decks.insert(
                        r,
                        Deck {
                            on: on.clone(),
                            bed: c.bed[..n].to_vec(),
                        },
                    );
                }
            }
            for (i, w) in on.iter().enumerate() {
                if !w {
                    continue;
                }
                let h = f64::max(me.roads[ia][i][2], me.roads[ib][i][2]);
                me.roads[ia][i][2] = h;
                me.roads[ib][i][2] = h;
            }
            let (ra, rb) = (&me.roads[ia], &me.roads[ib]);
            let line: Vec<Point> = ra
                .iter()
                .enumerate()
                .map(|(i, p)| {
                    [
                        (p[0] + rb[i][0]) / 2.0,
                        (p[1] + rb[i][1]) / 2.0,
                        (p[2] + rb[i][2]) / 2.0,
                        BARRIER_FOOT,
                    ]
                })
                .collect();
            me.barriers.push(line);
        }
        me
    }

    /// A motorway's carriageway from (`x`, `z`) on out of town straight ahead (`ux`, `uz`), to the end of the land: its
    /// surface the ground along it, smoothed (a little higher than a country road's, over the hills); over the water (and
    /// `DECK_SHORE` m up its banks) on a deck (`on`) `DECK_OVER` m over it, coming down to that from the town's bridge where
    /// it leaves town on one. `bed`: the ground at each point.
    fn straight(land: &RoadLand, x: f64, z: f64, ux: f64, uz: f64) -> Straight {
        let mut flat: Vec<[f64; 2]> = Vec::new();
        let mut i = 0;
        while i < 400
            && (land.distance_to_town)(x + ux * STEP * i as f64, z + uz * STEP * i as f64)
                < land.ring + 25.0
        {
            flat.push([x + ux * STEP * i as f64, z + uz * STEP * i as f64]);
            i += 1;
        }
        let bed: Vec<f64> = flat.iter().map(|p| (land.ground)(p[0], p[1])).collect();
        let on: Vec<bool> = flat
            .iter()
            .map(|p| (land.water_edge)(p[0], p[1]) > -DECK_SHORE)
            .collect();
        let deck = land.water.unwrap_or(-0.35) + DECK_OVER;
        let raw: Vec<f64> = bed
            .iter()
            .enumerate()
            .map(|(i, g)| if on[i] { deck } else { *g })
            .collect();
        // (Leaving town on its bridge: from the bridge's height there.)
        let from = if on.first().copied().unwrap_or(false) {
            land.surface.map(|f| f(x, z))
        } else {
            None
        };
        let road = flat
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let (mut sum, mut n) = (0.0, 0.0);
                for k in i.saturating_sub(6)..=(raw.len() - 1).min(i + 6) {
                    sum += raw[k];
                    n += 1.0;
                }
                let mut h = if i < 2 {
                    if land.follows { raw[i] } else { 0.0 }
                } else {
                    f64::max(if land.follows { -0.05 } else { 0.1 }, sum / n)
                };
                if let Some(from) = from {
                    let t = f64::min(1.0, (i as f64 * STEP) / DECK_EASE);
                    h = from + (f64::max(h, deck) - from) * t * t * (3.0 - 2.0 * t);
                } else if on[i] {
                    h = f64::max(h, deck);
                }
                [p[0], p[1], h, motorway_width()]
            })
            .collect();
        Straight { road, on, bed }
    }

    /// A road from (`x`, `z`) out of town, heading (`ux`, `uz`) (the `k`th way out): straight for a little, then wandering
    /// gently, never turning back towards town and steering away from the water, out to the end of the land. Its surface
    /// follows the ground, smoothed so it rises and falls gently.
    fn lay(land: &RoadLand, x0: f64, z0: f64, ux: f64, uz: f64, k: usize) -> Vec<Point> {
        let (mut x, mut z) = (x0, z0);
        // An older town's two roads, west and east, wander as they always have.
        let tag: f64 = if ux == -1.0 && k == 0 {
            f64::from(0x7a0d1)
        } else if ux == 1.0 && k == 1 {
            f64::from(0x7a0d2)
        } else {
            f64::from(0x7a0d3) + k as f64 * 977.0
        };
        let mut rng = mulberry32(f64::from(js::to_int32(land.seed) ^ js::to_int32(tag)));
        let mut rand = || rng.next();
        // Wandering to the side of the way out: `a` turns towards `v`.
        let (vx, vz) = if ux > 0.0 || (ux == 0.0 && uz < 0.0) {
            (-uz, ux)
        } else {
            (uz, -ux)
        };
        let step = |h: f64, len: f64, x: f64, z: f64| -> (f64, f64) {
            (
                x + (ux * pmath::cos(h) + vx * pmath::sin(h)) * len,
                z + (uz * pmath::cos(h) + vz * pmath::sin(h)) * len,
            )
        };
        let mut flat: Vec<[f64; 2]> = Vec::new();
        let mut a = 0.0_f64;
        let mut bend = (rand() - 0.5) * 0.04;
        // (Out over the water from its start: a causeway's way on, until it reaches land.)
        let mut causeway = (land.water_edge)(x, z) > 0.0;
        let mut i = 0;
        while i < 220 && (land.distance_to_town)(x, z) < land.ring + 25.0 {
            flat.push([x, z]);
            if i >= STRAIGHT {
                // A slowly changing bend; it straightens out again towards the way out of town.
                if rand() < 0.12 {
                    bend = (rand() - 0.5) * 0.1;
                }
                a = f64::max(
                    -0.6,
                    f64::min(0.6, (a + bend + (rand() - 0.5) * 0.04) * 0.985),
                );
                // Where the land climbs, the road keeps to the lower ground (valleys, passes).
                let ahead = |h: f64| {
                    let (sx, sz) = step(h, 16.0, x, z);
                    (land.ground)(sx, sz)
                };
                let mut lower = a;
                for h in [a - 0.2, a + 0.2] {
                    if h.abs() <= 0.75 && ahead(h) < ahead(lower) - 0.8 {
                        lower = h;
                    }
                }
                a += (lower - a) * 0.6;
                // Water ahead: turn away from it, to the side drier ahead. A causeway's way on goes straight on while it is.
                let wet = |h: f64| {
                    let (sx, sz) = step(h, 14.0, x, z);
                    (land.water_edge)(sx, sz)
                };
                causeway = causeway && (land.water_edge)(x, z) > 0.0;
                if causeway {
                    a = 0.0;
                } else if wet(a) > -10.0 {
                    a += (if wet(a + 0.4) < wet(a - 0.4) {
                        1.0
                    } else {
                        -1.0
                    }) * 0.22;
                }
            }
            (x, z) = step(a, STEP, x, z);
            i += 1;
        }
        // Heights: the ground along the way, smoothed, kept above the water.
        let raw: Vec<f64> = flat.iter().map(|p| (land.ground)(p[0], p[1])).collect();
        flat.iter()
            .enumerate()
            .map(|(i, p)| {
                let (mut sum, mut n) = (0.0, 0.0);
                for k in i.saturating_sub(3)..=(raw.len() - 1).min(i + 3) {
                    sum += raw[k];
                    n += 1.0;
                }
                let h = if i < 2 {
                    if land.follows { raw[i] } else { 0.0 }
                } else {
                    f64::max(if land.follows { -0.05 } else { 0.1 }, sum / n)
                };
                let width =
                    TOWN_WIDTH + (COUNTRY_WIDTH - TOWN_WIDTH) * f64::min(1.0, i as f64 / 6.0);
                [p[0], p[1], h, width]
            })
            .collect()
    }

    /// Whether (x, z) is on a side road (`links`), or within `margin` m of one.
    pub fn on_link(&self, x: f64, z: f64, margin: f64) -> bool {
        self.links.iter().any(|r| {
            x > r.x - margin && x < r.x + r.w + margin && z > r.z - margin && z < r.z + r.d + margin
        })
    }

    /// The road nearest a point within its width and verge (None: none that close; a motorway's deck over the water: not one).
    pub fn near(&self, x: f64, z: f64) -> Option<NearRoad> {
        let list = self.cells().get(&cell_key(
            (x / GRID).floor() as i64,
            (z / GRID).floor() as i64,
        ))?;
        let mut best: Option<NearRoad> = None;
        for &s in list {
            let road = &self.roads[s / SEGMENTS];
            let i = s % SEGMENTS;
            let [ax, az, ah, aw] = road[i];
            let [bx, bz, bh, bw] = road[i + 1];
            let (dx, dz) = (bx - ax, bz - az);
            let t = f64::max(
                0.0,
                f64::min(1.0, ((x - ax) * dx + (z - az) * dz) / (dx * dx + dz * dz)),
            );
            let dist = pmath::hypot(x - (ax + dx * t), z - (az + dz * t));
            if dist < best.map_or(aw / 2.0 + ROAD_VERGE, |b| b.dist) {
                best = Some(NearRoad {
                    dist,
                    h: ah + (bh - ah) * t,
                    width: aw + (bw - aw) * t,
                });
            }
        }
        best
    }

    /// The road segments by 8 m cell (`GRID`): each in every cell its box, grown by its width and verge, touches, in the
    /// roads' order, so the nearest is found as the full scan would find it (ties too).
    fn cells(&self) -> &HashMap<i64, Vec<usize>> {
        self.grid.get_or_init(|| {
            let mut grid: HashMap<i64, Vec<usize>> = HashMap::new();
            for (r, road) in self.roads.iter().enumerate() {
                let deck = self.decks.get(&r).map(|d| &d.on);
                for i in 0..road.len().saturating_sub(1) {
                    // (Not under a deck over the water: the land there isn't levelled up to it.)
                    if deck.is_some_and(|d| d[i] && d[i + 1]) {
                        continue;
                    }
                    let [ax, az, _, aw] = road[i];
                    let [bx, bz, _, bw] = road[i + 1];
                    let m = f64::max(aw, bw) / 2.0 + ROAD_VERGE;
                    let (c0, c1) = (
                        ((ax.min(bx) - m) / GRID).floor() as i64,
                        ((ax.max(bx) + m) / GRID).floor() as i64,
                    );
                    let (z0, z1) = (
                        ((az.min(bz) - m) / GRID).floor() as i64,
                        ((az.max(bz) + m) / GRID).floor() as i64,
                    );
                    for cx in c0..=c1 {
                        for cz in z0..=z1 {
                            grid.entry(cell_key(cx, cz))
                                .or_default()
                                .push(r * SEGMENTS + i);
                        }
                    }
                }
            }
            grid
        })
    }
}
