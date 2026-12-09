//! The places a new game can be set in and what the generator reads of them: a port of web/src/game/world.ts (G-02).
//!
//! A place and its options make one `WorldSpec` (`spec_of`); the classic worlds (`classic`) are the pinned tests'.
//! The TS's `landscape` closure is `WorldSpec::landscape` on a `Look`, its `Shape` functions the `Shape` enum.

use client_base::content_index::Content;
use client_base::content_types_b::WorldNames;
use client_base::js::{self, Record};
use client_base::pmath;
use client_base::protocol_town::{
    FieldGrid, Hills, LandSize, LandscapeParams, LandscapeWater, RoadEnd, RoadKind, RoadPlan,
    TownSize, Villages, WaterSide, Woods, WorldOptions, default_landscape,
};
use client_base::road_kinds::road_kind;
use serde::Serialize;

use crate::roads::{
    APART, Along, Box, BranchOpts, Fit, LANE_WIDTH, PointAt, Pt, RoadIndex, ThroughOpts, branch,
    centroid, clear_of, cross_street, crossing, cut_around, inside, lane, left_of, lengths, loop_,
    nearest, point_at, range, ring, road_distance, room_at, roundabout, through,
};
pub use crate::world_code::{WORLD_KINDS, WorldKind};
use crate::world_options::PartialWorldOptions;

type Rand<'a> = &'a mut dyn FnMut() -> f64;

/// A part of making a world done, in order (step 1's progress).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WorldStep {
    Land,
    Roads,
    Homes,
    Houses,
    Grade,
}

/// A town's roads as its shape lays them out (`box`'s coordinates).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct RoadLayout {
    pub roads: Vec<RoadPlan>,
    /// Greens the roads go round: no lots there, the park on one if it fits.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub greens: Option<Vec<Vec<Pt>>>,
    /// Where the town's middle is; default: the middle of the first road.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub centre: Option<Pt>,
    /// The side of the town the water is on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub water: Option<WaterSide>,
}

/// The world's main town: the area its roads are laid out in, how many lots, and how far its lanes reach.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SizeSpec {
    #[serde(rename = "box")]
    pub box_: Box,
    pub lots: f64,
    pub scale: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub extend: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fill: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub places: Option<[f64; 2]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub farms: Option<[f64; 2]>,
    /// Its main through road an avenue (a city's); always `true` when present.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub avenue: Option<bool>,
    /// Pairs of streets in its dense middle made one-way at most (a town's and a city's).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub oneway: Option<f64>,
}

/// A town's roads laid out in a box (the TS's `Shape` functions, by name).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Shape {
    HighStreet,
    CrescentTown,
    Crossroads,
    CountryLane,
    ShoreRoad,
    Switchback,
    LakeRoad,
    Clearing,
}

impl Shape {
    /// The roads in `box_` (`scale`: as `SizeSpec.scale`, TS default 1; `avenue`: the main through road an avenue).
    pub fn lay(self, rand: Rand, box_: Box, scale: f64, avenue: bool) -> RoadLayout {
        match self {
            Shape::HighStreet => high_street(rand, box_, scale, avenue),
            Shape::CrescentTown => crescent_town(rand, box_, scale, avenue),
            Shape::Crossroads => crossroads(rand, box_, scale, avenue),
            Shape::CountryLane => country_lane(rand, box_, scale),
            Shape::ShoreRoad => shore_road(rand, box_, scale, avenue),
            Shape::Switchback => switchback(rand, box_, scale, avenue),
            Shape::LakeRoad => lake_road(rand, box_, scale, avenue),
            Shape::Clearing => clearing(rand, box_, scale),
        }
    }
}

/// Road `r` an avenue if `avenue` (as wide as one), else as it is.
fn avenue_if(r: RoadPlan, avenue: bool) -> RoadPlan {
    if avenue {
        RoadPlan {
            kind: Some(RoadKind::Avenue),
            width: road_kind(RoadKind::Avenue).width,
            ..r
        }
    } else {
        r
    }
}

/// A hamlet round the main town.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct HamletSpec {
    pub shapes: Vec<Shape>,
    #[serde(rename = "box")]
    pub box_: Box,
    pub lots: [f64; 2],
    #[serde(skip_serializing_if = "Option::is_none")]
    pub farms: Option<[f64; 2]>,
    pub places: [f64; 2],
    pub scale: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fill: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub extend: Option<f64>,
}

/// Where a world's water is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum WaterKind {
    Ponds,
    Sea,
    Lake,
    River,
    Island,
}

/// `WorldSpec.wildBoxes`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum WildBoxes {
    Hamlets,
    All,
}

/// How a world's land looks (the TS's `landscape` function): a classic world's, or a place's with its options.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Look {
    Classic(ClassicKind),
    Place {
        kind: WorldKind,
        hills: Hills,
        woods: Woods,
    },
}

/// A world as the generator lays it out (`macro.ts` `generateFromSpec`). Ranges are rolled from the world's seed.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorldSpec {
    // (`LotMix`.)
    pub gaps: [f64; 2],
    pub small: f64,
    pub large: f64,
    /// By `GardenSize` name, in the TS's key order (`housegen_types::weighted` draws over it).
    pub gardens: Record<f64>,
    pub places: [f64; 2],
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prefer: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub farms: Option<[f64; 2]>,

    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub options: Option<WorldOptions>,
    pub names: String,
    pub blurb: String,
    pub town: SizeSpec,
    pub shape: Shape,
    #[serde(skip)]
    pub look: Look,
    pub world: [f64; 2],
    pub hamlets: [f64; 2],
    pub hamlet: HamletSpec,
    pub terraces: [f64; 2],
    pub rows: [f64; 2],
    pub density: f64,
    pub civic: TownSize,
    pub exits: [f64; 2],
    pub water: WaterKind,
    pub ponds: [f64; 2],
    pub woods: f64,
    pub hills: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub massif: Option<[f64; 2]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fields: Option<f64>,
    pub fields_cut: f64,
    pub farm_every: [f64; 2],
    pub spots: Vec<String>,
    pub spots_per_area: [f64; 2],
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub classic: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meadow_cut: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub climb: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wild_boxes: Option<WildBoxes>,
}

impl WorldSpec {
    /// How its land looks, drawn from `rand` (`water`: the side the roads left for it).
    pub fn landscape(
        &self,
        rand: Rand,
        width: f64,
        depth: f64,
        water: Option<WaterSide>,
    ) -> LandscapeParams {
        match self.look {
            Look::Classic(k) => classic_look(k, rand, width, depth, water),
            Look::Place { kind, hills, woods } => {
                let p = place_table(kind);
                let (h, w) = (hills_of(hills), woods_of(woods));
                let mut look = place_look(kind, rand, width, depth, water);
                // (The massif's height is the generator's: `macro.ts` sets `mountains` from it.)
                look.mountains = None;
                look.hills *= h.swell;
                look.slope = Some(h.slope);
                look.scatter = Some(w.scatter * p.scatter.unwrap_or(1.0));
                if let Some(b) = p.beach {
                    look.beach = Some(b);
                }
                if let Some(s) = p.scrub {
                    look.scrub = Some(s);
                }
                look
            }
        }
    }
}

/// A place as step 1 lists it, and the options it starts with.
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub label: &'static str,
    pub blurb: &'static str,
    pub defaults: WorldOptions,
}

/// A green moved a little in hue and brightness.
fn tint(hex: &str, rand: Rand, warm: f64, light: f64) -> String {
    let n = i64::from_str_radix(&hex[1..], 16).unwrap_or(0);
    let c = [
        ((n >> 16) & 255) as f64,
        ((n >> 8) & 255) as f64,
        (n & 255) as f64,
    ];
    let v = [
        c[0] * (1.0 + warm) * light,
        c[1] * light,
        c[2] * (1.0 - warm) * light,
    ];
    let mut out = String::from("#");
    for v in v {
        let k = js::round(v * (0.97 + rand() * 0.06)).clamp(0.0, 255.0);
        out.push_str(&format!("{:02x}", k as i64));
    }
    out
}

/// Grass for a world: a base palette, warmer or cooler, lighter or darker.
pub fn grass(rand: Rand, base: &[&str; 4], warm: [f64; 2], light: [f64; 2]) -> [String; 4] {
    let w = range(&mut *rand, warm[0], warm[1]);
    let l = range(&mut *rand, light[0], light[1]);
    base.map(|g| tint(g, &mut *rand, w, l))
}

/// Grass palettes: the classic valley's, the mountains', the coast's, the heath's.
pub const GREEN: [&str; 4] = ["#6F9A3E", "#86A84A", "#A2AE5A", "#638A3E"];
pub const ALPINE: [&str; 4] = ["#557F3A", "#6E9142", "#8C9A55", "#4F7238"];
pub const COAST: [&str; 4] = ["#7AA046", "#93AD55", "#B2B46A", "#6C9142"];
pub const HEATH: [&str; 4] = ["#76783F", "#7F9146", "#86687F", "#937046"];

/// The classic valley, rolled a little differently for each world.
pub fn valley(rand: Rand) -> LandscapeParams {
    let mut l = default_landscape();
    l.hills = range(&mut *rand, 9.0, 18.0);
    l.rise = range(&mut *rand, 38.0, 52.0);
    l.rim = range(&mut *rand, 22.0, 36.0);
    l.forest = range(&mut *rand, -0.08, 0.08);
    l.conifers = range(&mut *rand, 0.35, 0.6);
    l.birches = range(&mut *rand, 0.35, 0.65);
    l.grass = grass(rand, &GREEN, [-0.04, 0.05], [0.95, 1.05]);
    l
}

fn side(rand: Rand) -> f64 {
    if rand() < 0.5 { 1.0 } else { -1.0 }
}
fn length_of(r: &RoadPlan) -> f64 {
    *lengths(&r.points).last().unwrap()
}
fn at(r: &RoadPlan, s: f64) -> PointAt {
    point_at(&r.points, s, &lengths(&r.points))
}

/// A lane off `parent` at arc length `s` on its `side`, curling whichever way brings its end nearer `target`.
fn toward(parent: &RoadPlan, s: f64, side: f64, length: f64, curl: f64, target: Pt) -> RoadPlan {
    let a = branch(parent, s, side, length, curl, BranchOpts::default());
    let b = branch(parent, s, side, length, -curl, BranchOpts::default());
    let gap = |r: &RoadPlan| {
        let e = r.points[r.points.len() - 1];
        pmath::hypot(e[0] - target[0], e[1] - target[1])
    };
    if gap(&a) <= gap(&b) { a } else { b }
}

/// `through` with its `amp` drawn first (the TS draws it in the options' literal).
fn through_amp(rand: Rand, box_: Box, opts: ThroughOpts, amp: [f64; 2]) -> RoadPlan {
    let amp = range(&mut *rand, amp[0], amp[1]);
    through(rand, box_, ThroughOpts { amp, ..opts })
}

fn bends(n: f64) -> ThroughOpts {
    ThroughOpts {
        bends: n,
        ..Default::default()
    }
}

/// One winding high street, a back lane looping off it and back, a short lane off the other side.
pub fn high_street(rand: Rand, box_: Box, scale: f64, avenue: bool) -> RoadLayout {
    let main = avenue_if(through_amp(rand, box_, bends(2.0), [6.0, 11.0]), avenue);
    let l = length_of(&main);
    let s = side(rand);
    let s0 = l * range(&mut *rand, 0.28, 0.4);
    let s1 = f64::min(l - 30.0, s0 + range(&mut *rand, 70.0, 90.0) * scale);
    let depth = range(&mut *rand, 30.0, 38.0) * scale;
    let back = loop_(&main, s0, s1, s, depth, LANE_WIDTH);
    let ls = l * range(&mut *rand, 0.45, 0.65);
    let len = range(&mut *rand, 28.0, 40.0) * scale;
    let curl = range(&mut *rand, -0.7, 0.7);
    let lane_ = branch(&main, ls, -s, len, curl, BranchOpts::default());
    RoadLayout {
        roads: vec![main, back.road, lane_],
        greens: None,
        centre: None,
        water: None,
    }
}

/// A through road with a crescent round a green; lanes off it joined up into a back street and to the crescent.
pub fn crescent_town(rand: Rand, box_: Box, scale: f64, avenue: bool) -> RoadLayout {
    let main = avenue_if(
        through_amp(
            rand,
            box_,
            ThroughOpts {
                at: 0.55,
                ..bends(2.0)
            },
            [6.0, 10.0],
        ),
        avenue,
    );
    let l = length_of(&main);
    let mid = l * range(&mut *rand, 0.42, 0.55);
    let s = side(rand);
    let half = range(&mut *rand, 24.0, 30.0) * scale;
    let depth = range(&mut *rand, 34.0, 42.0) * scale;
    let crescent = loop_(&main, mid - half, mid + half, s, depth, LANE_WIDTH);
    let top = at(&crescent.road, length_of(&crescent.road) / 2.0).p;
    // Across the road from the crescent, two lanes curling towards each other (a back street, once joined).
    let apart = range(&mut *rand, 30.0, 40.0) * scale;
    let behind: Pt = {
        let q = at(&main, mid);
        let n = left_of(q.t);
        [
            q.p[0] - n[0] * s * 60.0 * scale,
            q.p[1] - n[1] * s * 60.0 * scale,
        ]
    };
    let mut lanes = Vec::new();
    for k in [-1.0, 1.0] {
        let len = range(&mut *rand, 50.0, 62.0) * scale;
        let curl = range(&mut *rand, 0.6, 0.9);
        lanes.push(toward(&main, mid + k * apart, -s, len, curl, behind));
    }
    // Further out on the crescent's side, lanes curling in towards it.
    for (lo, hi) in [(0.17, 0.24), (0.76, 0.83)] {
        let from = l * range(&mut *rand, lo, hi);
        let len = range(&mut *rand, 40.0, 55.0) * scale;
        let curl = range(&mut *rand, 0.4, 0.8);
        lanes.push(toward(&main, from, s, len, curl, top));
    }
    let centre = centroid(&crescent.green);
    let mut roads = vec![main, crescent.road];
    roads.extend(lanes);
    RoadLayout {
        roads,
        greens: Some(vec![crescent.green]),
        centre: Some(centre),
        water: None,
    }
}

/// Where a road meets a city's avenue across it, it is cut this near (m) the avenue's middle.
const AVENUE_CUT: f64 = 2.0;

/// A crossroads with a roundabout and a loose grid of blocks round it; a city's (`avenue`): an avenue straight through, lights, no roundabout.
pub fn crossroads(rand: Rand, box_: Box, scale: f64, avenue: bool) -> RoadLayout {
    let main = avenue_if(through_amp(rand, box_, bends(2.0), [4.0, 8.0]), avenue);
    let cross = through_amp(
        rand,
        box_,
        ThroughOpts {
            along: Along::Z,
            ..bends(2.0)
        },
        [4.0, 8.0],
    );
    let c = crossing(&main, &cross, 2.0).unwrap_or([box_.w / 2.0, box_.d / 2.0]);
    let r = 6.5;
    // (The cross road cut right by the avenue's middle: `settleRoads` takes it back to its kerb.)
    let mut roads: Vec<RoadPlan> = if avenue {
        let mut v = vec![main.clone()];
        v.extend(cut_around(&cross, c, AVENUE_CUT));
        v
    } else {
        let mut v = cut_around(&main, c, r);
        v.extend(cut_around(&cross, c, r));
        v.push(roundabout(c[0], c[1], r, LANE_WIDTH));
        v
    };
    let sm = nearest(&main.points, c[0], c[1], None).s;
    let sc = nearest(&cross.points, c[0], c[1], None).s;
    let mut quarters: [[f64; 2]; 4] = [[1.0, 1.0], [1.0, -1.0], [-1.0, 1.0], [-1.0, -1.0]];
    for i in (1..quarters.len()).rev() {
        let j = (rand() * (i as f64 + 1.0)).floor() as usize;
        quarters.swap(i, j);
    }
    let blocks = if rand() < 0.5 { 3 } else { 4 };
    for [qx, qz] in &quarters[..blocks] {
        // From the main road `ra` m out from the middle, round the corner, to the cross road `rb` m out.
        let ra = range(&mut *rand, 44.0, 60.0) * scale;
        let rb = range(&mut *rand, 44.0, 60.0) * scale;
        let a = at(&main, sm + qx * ra).p;
        let b = at(&cross, sc + qz * rb).p;
        let corner: Pt = [a[0] + (c[0] - a[0]) * 0.1, b[1] + (c[1] - b[1]) * 0.1];
        let mid = |p: Pt, k: f64| -> Pt {
            [p[0] + (corner[0] - p[0]) * k, p[1] + (corner[1] - p[1]) * k]
        };
        roads.push(lane(
            &[a, mid(a, 0.5), corner, mid(b, 0.5), b],
            [RoadEnd::Join, RoadEnd::Join],
            LANE_WIDTH,
        ));
    }
    // Further out: a lane off each arm, for `connect` to take round to the next.
    for (rd, s0) in [(&main, sm), (&cross, sc)] {
        let len = length_of(rd);
        for k in [1.0, -1.0] {
            let s = s0 + k * range(&mut *rand, 0.6, 0.75) * (if k > 0.0 { len - s0 } else { s0 });
            if !(20.0..=len - 20.0).contains(&s) {
                continue;
            }
            let sd = side(rand);
            let l = range(&mut *rand, 45.0, 60.0) * scale;
            let curl = range(&mut *rand, 0.5, 1.0);
            roads.push(toward(rd, s, sd, l, curl, c));
        }
    }
    RoadLayout {
        roads,
        greens: None,
        centre: Some(c),
        water: None,
    }
}

/// A long country lane winding through the fields, a fork off it leading out of town.
pub fn country_lane(rand: Rand, box_: Box, _scale: f64) -> RoadLayout {
    let main = through_amp(
        rand,
        box_,
        ThroughOpts {
            width: 6.0,
            ..bends(3.0)
        },
        [14.0, 22.0],
    );
    let l = length_of(&main);
    let s = l * range(&mut *rand, 0.4, 0.6);
    let sd = side(rand);
    let curl = range(&mut *rand, -0.5, 0.5);
    let fork = branch(
        &main,
        s,
        sd,
        box_.d,
        curl,
        BranchOpts {
            end: RoadEnd::Out,
            ..Default::default()
        },
    );
    RoadLayout {
        roads: vec![main, fork],
        greens: None,
        centre: Some([box_.w / 2.0, box_.d / 2.0]),
        water: None,
    }
}

struct Waterfront {
    main: RoadPlan,
    water: WaterSide,
    land: f64,
    centre: Pt,
    l: f64,
}

/// A road along the water's side of town, its lots on its landward side only; the town's middle a little inland.
fn waterfront(rand: Rand, box_: Box, at: f64, amp: [f64; 2], avenue: bool) -> Waterfront {
    let water = if rand() < 0.5 {
        WaterSide::Zmin
    } else {
        WaterSide::Zmax
    };
    let zmin = water == WaterSide::Zmin;
    let opts = ThroughOpts {
        at: if zmin { at } else { 1.0 - at },
        ..bends(2.0)
    };
    let mut main = avenue_if(through_amp(rand, box_, opts, amp), avenue);
    // Inland: the left of a road along +x is towards smaller z.
    let land = if zmin { -1.0 } else { 1.0 };
    main.lots = Some(land as i8);
    let centre = [box_.w / 2.0, if zmin { box_.d * 0.3 } else { box_.d * 0.7 }];
    let l = length_of(&main);
    Waterfront {
        main,
        water,
        land,
        centre,
        l,
    }
}

/// The point `depth` m inland of road `r` at arc length `s`.
fn inland(r: &RoadPlan, s: f64, land: f64, depth: f64) -> Pt {
    let q = at(r, s);
    let n = left_of(q.t);
    [q.p[0] + n[0] * land * depth, q.p[1] + n[1] * land * depth]
}

/// A road along the shore, a crescent up the hill at one end, two lanes climbing inland.
pub fn shore_road(rand: Rand, box_: Box, scale: f64, avenue: bool) -> RoadLayout {
    let Waterfront {
        main,
        water,
        land,
        centre,
        l,
    } = waterfront(rand, box_, 0.12, [3.0, 6.0], avenue);
    let end = if rand() < 0.5 { 0.22 } else { 0.78 };
    let depth = range(&mut *rand, 30.0, 38.0) * scale;
    let crescent = loop_(
        &main,
        l * end - 22.0 * scale,
        l * end + 22.0 * scale,
        land,
        depth,
        LANE_WIDTH,
    );
    let climbs: Vec<f64> = [0.5, 1.0 - end]
        .iter()
        .map(|a| l * (a + range(&mut *rand, -0.04, 0.04)))
        .collect();
    let up = inland(&main, (climbs[0] + climbs[1]) / 2.0, land, 75.0 * scale);
    let mut roads = Vec::new();
    for s in climbs {
        let len = range(&mut *rand, 55.0, 66.0) * scale;
        let curl = range(&mut *rand, 0.2, 0.45);
        roads.push(toward(&main, s, land, len, curl, up));
    }
    roads.splice(0..0, [main, crescent.road]);
    RoadLayout {
        roads,
        greens: None,
        centre: Some(centre),
        water: Some(water),
    }
}

/// A lane winding up the valley in tight bends, tracks off it.
pub fn switchback(rand: Rand, box_: Box, scale: f64, avenue: bool) -> RoadLayout {
    let main = avenue_if(
        through_amp(
            rand,
            box_,
            ThroughOpts {
                width: 6.0,
                ..bends(3.0)
            },
            [16.0, 24.0],
        ),
        avenue,
    );
    let l = length_of(&main);
    let mut roads = Vec::new();
    for a in [0.3, 0.6] {
        let s = l * (a + range(&mut *rand, 0.0, 0.12));
        let ahead = at(&main, f64::min(l, s + 70.0 * scale)).p;
        let sd = side(rand);
        let len = range(&mut *rand, 26.0, 36.0) * scale;
        let curl = range(&mut *rand, 0.5, 0.9);
        roads.push(toward(&main, s, sd, len, curl, ahead));
    }
    roads.insert(0, main);
    RoadLayout {
        roads,
        greens: None,
        centre: Some([box_.w / 2.0, box_.d / 2.0]),
        water: None,
    }
}

/// A road round the lake's end of town, a crescent off it, lanes either side climbing inland.
pub fn lake_road(rand: Rand, box_: Box, scale: f64, avenue: bool) -> RoadLayout {
    let Waterfront {
        main,
        water,
        land,
        centre,
        l,
    } = waterfront(rand, box_, 0.14, [5.0, 9.0], avenue);
    let depth = range(&mut *rand, 34.0, 42.0) * scale;
    let crescent = loop_(
        &main,
        l * 0.5 - 24.0 * scale,
        l * 0.5 + 24.0 * scale,
        land,
        depth,
        LANE_WIDTH,
    );
    let up = inland(&main, l * 0.5, land, 95.0 * scale);
    let mut roads = Vec::new();
    for a in [0.3, 0.7] {
        let s = l * (a + range(&mut *rand, -0.03, 0.03));
        let len = range(&mut *rand, 68.0, 80.0) * scale;
        let curl = range(&mut *rand, 0.25, 0.5);
        roads.push(toward(&main, s, land, len, curl, up));
    }
    roads.splice(0..0, [main, crescent.road]);
    RoadLayout {
        roads,
        greens: None,
        centre: Some(centre),
        water: Some(water),
    }
}

/// A lane round a clearing in the woods, a way out of it and a track into the trees.
pub fn clearing(rand: Rand, box_: Box, scale: f64) -> RoadLayout {
    let (cx, cz) = (box_.w / 2.0, box_.d / 2.0);
    let rx = range(&mut *rand, 30.0, 36.0) * scale;
    let rz = range(&mut *rand, 22.0, 28.0) * scale;
    let round = ring(rand, cx, cz, rx, rz, LANE_WIDTH);
    // Out of the clearing from its southern edge, and a track into the trees.
    let bottom = round
        .points
        .iter()
        .fold(round.points[0], |a, &b| if b[1] > a[1] { b } else { a });
    let wander = range(&mut *rand, -10.0, 10.0);
    let out = lane(
        &[
            bottom,
            [bottom[0] + wander * 0.4, bottom[1] + 22.0],
            [bottom[0] + wander, box_.d + 24.0],
        ],
        [RoadEnd::Join, RoadEnd::Out],
        6.0,
    );
    let top = round
        .points
        .iter()
        .fold(round.points[0], |a, &b| if b[1] < a[1] { b } else { a });
    let t1 = range(&mut *rand, -14.0, 14.0) * scale;
    let t2 = range(&mut *rand, -24.0, 24.0) * scale;
    let track = lane(
        &[
            top,
            [top[0] + t1, top[1] - 20.0 * scale],
            [top[0] + t2, top[1] - 34.0 * scale],
        ],
        [RoadEnd::Join, RoadEnd::Dead],
        LANE_WIDTH,
    );
    // A bigger clearing: a lane off its side too, curling round.
    let mut lanes = Vec::new();
    if scale > 1.0 {
        let ls = lengths(&round.points);
        let east = rand() < 0.5;
        let pts = &round.points;
        let mut k = 0;
        for (i, q) in pts.iter().enumerate() {
            if if east {
                q[0] > pts[k][0]
            } else {
                q[0] < pts[k][0]
            } {
                k = i;
            }
        }
        let q = point_at(pts, ls[k], &ls);
        let n = left_of(q.t);
        let away = if n[0] * (q.p[0] - cx) + n[1] * (q.p[1] - cz) > 0.0 {
            1.0
        } else {
            -1.0
        };
        let last = ls[ls.len() - 1];
        let ahead = point_at(pts, (ls[k] + last * 0.22) % last, &ls).p;
        let len = range(&mut *rand, 40.0, 50.0) * scale;
        let curl = range(&mut *rand, 1.2, 1.6);
        lanes.push(toward(&round, ls[k], away, len, curl, ahead));
    }
    let green = round.points.clone();
    let mut roads = vec![round, out, track];
    roads.extend(lanes);
    RoadLayout {
        roads,
        greens: Some(vec![green]),
        centre: Some([cx, cz]),
        water: None,
    }
}

/// `count` cross streets, each from a road across to the next one along, 30 to 110 m (times `scale`) away.
pub fn extend(
    rand: Rand,
    roads: &[RoadPlan],
    box_: Box,
    count: f64,
    scale: f64,
    greens: &[Vec<Pt>],
) -> Vec<RoadPlan> {
    let mut out = roads.to_vec();
    let fit = Fit {
        box_,
        margin: None,
        greens: Some(greens.to_vec()),
    };
    let mut length: Vec<f64> = out.iter().map(length_of).collect();
    let (mut n, mut tries) = (0.0, 0.0);
    while n < count && tries < count * 40.0 {
        // (The index made again only when a street is added.)
        let street = {
            let index = RoadIndex::new(&out);
            let mut found = None;
            while n < count && tries < count * 40.0 {
                tries += 1.0;
                let parents: Vec<usize> = (0..out.len())
                    .filter(|&i| {
                        out[i].island.is_none()
                            && out[i].kind != Some(RoadKind::Trail)
                            && length[i] > 40.0
                    })
                    .collect();
                if parents.is_empty() {
                    break;
                }
                let from = parents[(rand() * parents.len() as f64).floor() as usize];
                let parent = &out[from];
                let q = at(parent, length[from] * range(&mut *rand, 0.1, 0.9));
                let sd = match parent.lots {
                    Some(l) => l as f64,
                    None => side(rand),
                };
                let n0 = left_of(q.t);
                let a = range(&mut *rand, -0.3, 0.3);
                let dir: Pt = [
                    (n0[0] * pmath::cos(a) - n0[1] * pmath::sin(a)) * sd,
                    (n0[0] * pmath::sin(a) + n0[1] * pmath::cos(a)) * sd,
                ];
                if let Some(s) = cross_street(
                    &out,
                    &index,
                    from,
                    q.p,
                    dir,
                    &fit,
                    110.0 * scale,
                    LANE_WIDTH,
                ) {
                    found = Some(s);
                    break;
                }
            }
            found
        };
        let Some(street) = street else { break };
        length.push(length_of(&street));
        out.push(street);
        n += 1.0;
    }
    out
}

/// A part of a town's box this far (m) from every road is empty.
const EMPTY: f64 = 58.0;

/// Up to `count` streets out into the parts of `box_` the roads leave empty, the emptiest first.
pub fn fill(
    rand: Rand,
    roads: &[RoadPlan],
    box_: Box,
    count: f64,
    scale: f64,
    greens: &[Vec<Pt>],
) -> Vec<RoadPlan> {
    struct P {
        x: f64,
        z: f64,
        d: f64,
    }
    let mut out = roads.to_vec();
    let fit = Fit {
        box_,
        margin: None,
        greens: Some(greens.to_vec()),
    };
    let mut tried: Vec<Pt> = Vec::new();
    // Points 10 m apart over the box, each as far from the nearest road's middle as it is (200 m at most; 0 within `EMPTY`).
    let mut points: Vec<P> = Vec::new();
    let mut z = 34.0;
    while z <= box_.d - 34.0 {
        let mut x = 34.0;
        while x <= box_.w - 34.0 {
            points.push(P { x, z, d: 0.0 });
            x += 10.0;
        }
        z += 10.0;
    }
    let mut measured = 0;
    let (mut n, mut tries) = (0.0, 0.0);
    while n < count && tries < count * 4.0 {
        tries += 1.0;
        let made = {
            let index = RoadIndex::new(&out);
            for q in points.iter_mut() {
                if measured == 0 {
                    q.d = if index.nearest(q.x, q.z, Some(EMPTY)).is_some() {
                        0.0
                    } else {
                        index
                            .nearest(q.x, q.z, Some(200.0))
                            .map_or(200.0, |r| r.dist)
                    };
                    continue;
                }
                let mut r = measured;
                while r < out.len() && q.d > EMPTY {
                    q.d = f64::min(q.d, road_distance(&out[r], q.x, q.z));
                    r += 1;
                }
            }
            measured = out.len();
            let mut best: Option<(Pt, f64)> = None;
            for &P { x, z, d } in &points {
                if tried
                    .iter()
                    .any(|t| pmath::hypot(t[0] - x, t[1] - z) < 40.0)
                    || greens.iter().any(|g| inside(g, x, z))
                    || d <= EMPTY
                {
                    continue;
                }
                if best.is_none_or(|(_, bd)| d > bd) {
                    best = Some(([x, z], d));
                }
            }
            let Some((p, bd)) = best else { break };
            tried.push(p);
            // The nearest road it can come off (not a roundabout, nor a short one).
            let mut near: Vec<_> = index
                .around(p[0], p[1], bd + 40.0)
                .into_iter()
                .filter(|(r, _)| {
                    out[*r].island.is_none()
                        && out[*r].kind != Some(RoadKind::Trail)
                        && length_of(&out[*r]) > 70.0
                })
                .collect();
            near.sort_by(|a, b| {
                a.1.dist
                    .partial_cmp(&b.1.dist)
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            let Some(&(r, around)) = near.first() else {
                continue;
            };
            let parent = &out[r];
            let l = length_of(parent);
            let side_of = {
                let q = at(parent, around.s).p;
                let nn = left_of(around.t);
                if (p[0] - q[0]) * nn[0] + (p[1] - q[1]) * nn[1] >= 0.0 {
                    1.0
                } else {
                    -1.0
                }
            };
            let depth = f64::min(around.dist * range(&mut *rand, 0.8, 0.95), 85.0 * scale);
            let mut made: Option<RoadPlan> = None;
            let spans = [
                range(&mut *rand, 70.0, 95.0) * scale,
                range(&mut *rand, 50.0, 65.0) * scale,
            ];
            for span in spans {
                let (s0, s1) = (around.s - span / 2.0, around.s + span / 2.0);
                if s0 < 12.0 || s1 > l - 12.0 {
                    continue;
                }
                let road = loop_(parent, s0, s1, side_of, depth, LANE_WIDTH).road;
                let (a, b) = (road.points[0], road.points[road.points.len() - 1]);
                if !room_at(&index, a, &[r], None) || !room_at(&index, b, &[r], None) {
                    continue;
                }
                if !clear_of(
                    &road.points,
                    road.width,
                    &out,
                    &index,
                    &fit,
                    r as i64,
                    r as i64,
                    26.0,
                    None,
                ) {
                    continue;
                }
                made = Some(road);
                break;
            }
            // Else a lane towards it (`connect` takes it on, or cuts it back).
            if made.is_none() {
                let s = f64::min(l - 15.0, f64::max(15.0, around.s));
                let len = f64::min(around.dist + 20.0, 110.0 * scale);
                let curl = range(&mut *rand, -0.5, 0.5);
                let lane_ = branch(parent, s, side_of, len, curl, BranchOpts::default());
                if room_at(&index, lane_.points[0], &[r], None)
                    && clear_of(
                        &lane_.points,
                        lane_.width,
                        &out,
                        &index,
                        &fit,
                        r as i64,
                        -1,
                        APART,
                        None,
                    )
                {
                    made = Some(lane_);
                }
            }
            made
        };
        let Some(made) = made else { continue };
        out.push(made);
        n += 1.0;
    }
    out
}

/// The places, as step 1 lists them, and the options each starts with (`WORLDS`).
pub fn place(kind: WorldKind) -> Place {
    use Hills as H;
    use TownSize as T;
    use Villages as V;
    use Woods as W;
    let o = |town, villages, hills, woods, size| WorldOptions {
        town,
        villages,
        hills,
        woods,
        size: Some(size),
    };
    let (label, blurb, defaults) = match kind {
        WorldKind::Country => (
            "Countryside",
            "Rolling country, hedged lanes and ponds, villages strung along the roads.",
            o(T::Town, V::Many, H::Rolling, W::Some, LandSize::Large),
        ),
        WorldKind::Farm => (
            "Farmland",
            "Flat open fields, farmsteads with barns and orchards along every road.",
            o(T::Village, V::Few, H::Flat, W::Open, LandSize::Medium),
        ),
        WorldKind::Seaside => (
            "Seaside",
            "Homes along a sandy shore, the sea down one side of the world.",
            o(T::Village, V::Few, H::Rolling, W::Some, LandSize::Medium),
        ),
        WorldKind::Lakeside => (
            "Lakeside",
            "A broad lake in the middle of the land, homes along its shore.",
            o(T::Town, V::Few, H::Rolling, W::Some, LandSize::Medium),
        ),
        WorldKind::River => (
            "River valley",
            "A winding river across the land, homes on its banks, bridges over it.",
            o(T::Town, V::Few, H::Rolling, W::Some, LandSize::Medium),
        ),
        WorldKind::Mountain => (
            "Mountains",
            "A hamlet in a high valley, pines on steep slopes and peaks all round.",
            o(T::Hamlet, V::Few, H::Mountains, W::Wooded, LandSize::Medium),
        ),
        WorldKind::Forest => (
            "Forest",
            "A clearing in deep woods, big gardens and birdsong.",
            o(T::Hamlet, V::Few, H::Rolling, W::Wooded, LandSize::Medium),
        ),
        WorldKind::Heath => (
            "Heath",
            "Open moorland, heather and bracken on high bare hills, few trees.",
            o(T::Hamlet, V::Few, H::Hilly, W::Open, LandSize::Medium),
        ),
        WorldKind::Island => (
            "Island",
            "An island with the sea all round, a causeway to the mainland.",
            o(T::Village, V::Few, H::Rolling, W::Some, LandSize::Medium),
        ),
    };
    Place {
        label,
        blurb,
        defaults,
    }
}

/// World kinds from before places and options, and the place and town size each is now (`LEGACY_KINDS`).
pub fn legacy_kind(kind: &str) -> Option<(WorldKind, Option<TownSize>)> {
    match kind {
        "small" => Some((WorldKind::Country, Some(TownSize::Village))),
        "medium" => Some((WorldKind::Country, Some(TownSize::Town))),
        "dense" => Some((WorldKind::Country, Some(TownSize::City))),
        _ => None,
    }
}

/// The place a kind names: a place as it is, a legacy kind's place, else the countryside.
pub fn place_of(kind: &str) -> WorldKind {
    if let Some(k) = WORLD_KINDS.iter().find(|k| k.as_str() == kind) {
        return *k;
    }
    legacy_kind(kind).map_or(WorldKind::Country, |(k, _)| k)
}

/// The options a place starts with.
pub fn defaults_of(kind: WorldKind) -> WorldOptions {
    place(kind).defaults
}

/// The worlds from before places and options.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ClassicKind {
    Small,
    Medium,
    Dense,
    Farm,
    Seaside,
    Mountain,
    Lakeside,
    Forest,
}

impl ClassicKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ClassicKind::Small => "small",
            ClassicKind::Medium => "medium",
            ClassicKind::Dense => "dense",
            ClassicKind::Farm => "farm",
            ClassicKind::Seaside => "seaside",
            ClassicKind::Mountain => "mountain",
            ClassicKind::Lakeside => "lakeside",
            ClassicKind::Forest => "forest",
        }
    }
}

/// The classic worlds, in the TS's key order.
pub const CLASSIC_KINDS: [ClassicKind; 8] = [
    ClassicKind::Small,
    ClassicKind::Medium,
    ClassicKind::Dense,
    ClassicKind::Farm,
    ClassicKind::Seaside,
    ClassicKind::Mountain,
    ClassicKind::Lakeside,
    ClassicKind::Forest,
];

fn bx(w: f64, d: f64) -> Box {
    Box { w, d }
}

/// A classic world's hamlet (`HAMLET`).
fn hamlet() -> HamletSpec {
    HamletSpec {
        shapes: vec![Shape::HighStreet, Shape::CrescentTown],
        box_: bx(220.0, 160.0),
        lots: [16.0, 24.0],
        farms: None,
        places: [1.0, 1.0],
        scale: 1.1,
        fill: Some(2.0),
        extend: Some(1.0),
    }
}
fn farm_hamlet() -> HamletSpec {
    HamletSpec {
        shapes: vec![Shape::CountryLane],
        box_: bx(250.0, 180.0),
        lots: [16.0, 20.0],
        farms: Some([2.0, 3.0]),
        places: [0.0, 0.0],
        scale: 1.0,
        fill: Some(2.0),
        extend: None,
    }
}
fn forest_hamlet() -> HamletSpec {
    HamletSpec {
        shapes: vec![Shape::Clearing],
        box_: bx(220.0, 190.0),
        lots: [16.0, 20.0],
        farms: None,
        places: [1.0, 1.0],
        scale: 1.2,
        fill: Some(2.0),
        extend: None,
    }
}
/// A heath's hamlets: a high street with a back lane, now and then a crescent round a green.
fn heath_hamlet() -> HamletSpec {
    HamletSpec {
        shapes: vec![Shape::HighStreet, Shape::HighStreet, Shape::CrescentTown],
        box_: bx(220.0, 160.0),
        lots: [14.0, 20.0],
        farms: None,
        places: [1.0, 1.0],
        scale: 1.1,
        fill: Some(2.0),
        extend: Some(1.0),
    }
}

fn record(pairs: &[(&str, f64)]) -> Record<f64> {
    pairs.iter().map(|(k, v)| (k.to_string(), *v)).collect()
}
fn strings(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}
fn town(
    w: f64,
    d: f64,
    lots: f64,
    scale: f64,
    extend: f64,
    fill: f64,
    places: [f64; 2],
) -> SizeSpec {
    SizeSpec {
        box_: bx(w, d),
        lots,
        scale,
        extend: Some(extend),
        fill: Some(fill),
        places: Some(places),
        farms: None,
        avenue: None,
        oneway: None,
    }
}

/// The classic worlds, as they were laid out before places and options (`CLASSIC`).
pub fn classic(kind: ClassicKind) -> WorldSpec {
    use ClassicKind as C;
    // (What every classic world has alike, `CLASSIC_BUILT`; the rest as most have it, set below where not.)
    let mut s = WorldSpec {
        gaps: [0.0, 0.0],
        small: 0.0,
        large: 0.0,
        gardens: Record::new(),
        places: [0.0, 0.0],
        prefer: None,
        farms: None,
        kind: kind.as_str().into(),
        options: None,
        names: kind.as_str().into(),
        blurb: String::new(),
        town: town(0.0, 0.0, 0.0, 0.0, 0.0, 0.0, [0.0, 0.0]),
        shape: Shape::HighStreet,
        look: Look::Classic(kind),
        world: [960.0, 1024.0],
        hamlets: [5.0, 6.0],
        hamlet: hamlet(),
        terraces: [0.0, 0.0],
        rows: [2.0, 5.0],
        density: 0.0,
        civic: TownSize::Town,
        exits: [2.0, 3.0],
        water: WaterKind::Ponds,
        ponds: [1.0, 2.0],
        woods: 0.0,
        hills: 0.0,
        massif: None,
        fields: None,
        fields_cut: 0.4,
        farm_every: [150.0, 200.0],
        spots: vec![],
        spots_per_area: [1.0, 1.0],
        classic: true,
        meadow_cut: None,
        climb: None,
        wild_boxes: None,
    };
    match kind {
        C::Small => {
            s.blurb = "Homes along one winding street, a park and a shop or two.".into();
            s.town = town(330.0, 256.0, 70.0, 1.5, 5.0, 4.0, [2.0, 3.0]);
            s.shape = Shape::HighStreet;
            s.gaps = [0.4, 0.1];
            (s.small, s.large) = (0.25, 0.2);
            s.gardens = record(&[("snug", 1.0), ("roomy", 3.0), ("big", 1.0)]);
            s.places = [1.0, 2.0];
            s.world = [896.0, 960.0];
            s.terraces = [95.0, 110.0];
            s.density = 0.6;
            (s.woods, s.hills, s.fields) = (0.42, 14.0, Some(100.0));
            s.spots = strings(&[
                "picnicMeadow",
                "lookout",
                "orchard",
                "hammockGrove",
                "fishingJetty",
            ]);
        }
        C::Medium => {
            s.blurb =
                "A crescent of homes round the village green, lanes off the main road.".into();
            s.town = town(366.0, 340.0, 82.0, 1.45, 6.0, 5.0, [4.0, 4.0]);
            s.shape = Shape::CrescentTown;
            s.gaps = [0.35, 0.08];
            (s.small, s.large) = (0.25, 0.2);
            s.gardens = record(&[("snug", 1.0), ("roomy", 3.0), ("big", 1.0)]);
            s.places = [3.0, 3.0];
            s.world = [896.0, 960.0];
            s.terraces = [105.0, 120.0];
            s.density = 0.65;
            (s.woods, s.hills, s.fields) = (0.42, 14.0, Some(100.0));
            s.spots = strings(&[
                "picnicMeadow",
                "fishingJetty",
                "lookout",
                "orchard",
                "hammockGrove",
            ]);
        }
        C::Dense => {
            s.blurb = "A crossroads and crooked lanes of small lots, shops on every corner.".into();
            s.town = town(390.0, 390.0, 110.0, 1.3, 7.0, 6.0, [6.0, 6.0]);
            s.shape = Shape::Crossroads;
            s.gaps = [0.12, 0.02];
            (s.small, s.large) = (0.6, 0.05);
            s.gardens = record(&[("snug", 4.0), ("roomy", 1.0)]);
            s.places = [5.0, 5.0];
            s.prefer = Some(strings(&["cafe", "grocer", "bakery", "market"]));
            s.hamlets = [5.0, 7.0];
            s.terraces = [125.0, 140.0];
            s.rows = [3.0, 6.0];
            s.density = 0.85;
            (s.woods, s.hills, s.fields) = (0.34, 10.0, Some(100.0));
            s.spots = strings(&["picnicMeadow", "orchard", "lookout", "fishingJetty"]);
        }
        C::Farm => {
            s.blurb =
                "A country road, farmsteads with fields and barns, open land all round.".into();
            // (Its main town is a crossroads; its hamlets are the country lanes.)
            s.town = SizeSpec {
                farms: Some([0.0, 0.0]),
                ..town(330.0, 330.0, 60.0, 1.15, 5.0, 4.0, [2.0, 3.0])
            };
            s.shape = Shape::Crossroads;
            s.gaps = [0.5, 0.3];
            (s.small, s.large) = (0.1, 0.35);
            s.gardens = record(&[("roomy", 1.0), ("big", 3.0)]);
            s.places = [1.0, 2.0];
            s.prefer = Some(strings(&["market", "grocer"]));
            s.farms = Some([3.0, 4.0]);
            s.hamlets = [5.0, 7.0];
            s.hamlet = farm_hamlet();
            s.terraces = [95.0, 110.0];
            s.rows = [2.0, 3.0];
            s.density = 0.45;
            s.ponds = [3.0, 3.0];
            (s.woods, s.hills, s.fields) = (0.26, 7.0, Some(150.0));
            s.fields_cut = 0.32;
            s.spots = strings(&["orchard", "picnicMeadow", "fishingJetty", "lookout"]);
        }
        C::Seaside => {
            s.blurb = "Homes above a sandy shore, a café and the smell of the sea.".into();
            s.town = town(410.0, 280.0, 82.0, 1.45, 8.0, 4.0, [4.0, 4.0]);
            s.shape = Shape::ShoreRoad;
            s.gaps = [0.3, 0.08];
            (s.small, s.large) = (0.4, 0.1);
            s.gardens = record(&[("snug", 2.0), ("roomy", 2.0)]);
            s.places = [3.0, 3.0];
            s.prefer = Some(strings(&["cafe", "market", "bakery"]));
            s.terraces = [110.0, 125.0];
            s.density = 0.65;
            s.water = WaterKind::Sea;
            (s.woods, s.hills, s.fields) = (0.32, 14.0, Some(90.0));
            s.spots = strings(&["fishingJetty", "lookout", "picnicMeadow", "hammockGrove"]);
        }
        C::Mountain => {
            s.blurb = "A few big gardens in a high valley, pines on steep slopes all round.".into();
            s.town = town(354.0, 305.0, 72.0, 1.45, 8.0, 4.0, [2.0, 3.0]);
            s.shape = Shape::Switchback;
            s.gaps = [0.45, 0.25];
            (s.small, s.large) = (0.05, 0.55);
            s.gardens = record(&[("roomy", 1.0), ("big", 3.0)]);
            s.places = [1.0, 2.0];
            s.prefer = Some(strings(&["cafe", "bakery"]));
            s.terraces = [85.0, 95.0];
            s.rows = [2.0, 3.0];
            s.density = 0.45;
            (s.woods, s.hills) = (0.54, 10.0);
            s.massif = Some([120.0, 120.0]);
            s.spots = strings(&["lookout", "campfire", "hammockGrove", "fishingJetty"]);
        }
        C::Lakeside => {
            s.blurb = "A town by still water, reeds and a sandy bank, gentle hills.".into();
            s.town = town(390.0, 316.0, 84.0, 1.4, 8.0, 5.0, [3.0, 4.0]);
            s.shape = Shape::LakeRoad;
            s.gaps = [0.35, 0.1];
            (s.small, s.large) = (0.2, 0.25);
            s.gardens = record(&[("roomy", 3.0), ("big", 1.0)]);
            s.places = [2.0, 3.0];
            s.prefer = Some(strings(&["cafe", "market"]));
            s.terraces = [105.0, 120.0];
            s.density = 0.6;
            s.water = WaterKind::Lake;
            (s.woods, s.hills, s.fields) = (0.4, 10.0, Some(90.0));
            s.spots = strings(&["fishingJetty", "picnicMeadow", "hammockGrove", "lookout"]);
        }
        C::Forest => {
            s.blurb = "A clearing in deep woods: big gardens, few neighbours, birdsong.".into();
            s.town = town(340.0, 305.0, 66.0, 1.4, 8.0, 4.0, [2.0, 2.0]);
            s.shape = Shape::Clearing;
            s.gaps = [0.45, 0.2];
            (s.small, s.large) = (0.0, 0.6);
            s.gardens = record(&[("roomy", 1.0), ("big", 4.0)]);
            s.places = [1.0, 1.0];
            s.prefer = Some(strings(&["bakery", "cafe"]));
            s.hamlet = forest_hamlet();
            s.terraces = [85.0, 100.0];
            s.rows = [2.0, 3.0];
            s.density = 0.45;
            s.ponds = [2.0, 2.0];
            (s.woods, s.hills) = (0.78, 12.0);
            s.spots = strings(&[
                "campfire",
                "hammockGrove",
                "lookout",
                "fishingJetty",
                "picnicMeadow",
            ]);
            s.spots_per_area = [1.0, 2.0];
        }
    }
    s
}

/// A classic world's look (`CLASSIC[kind].landscape`).
fn classic_look(
    kind: ClassicKind,
    rand: Rand,
    width: f64,
    depth: f64,
    water: Option<WaterSide>,
) -> LandscapeParams {
    use ClassicKind as C;
    match kind {
        C::Small | C::Medium => valley(rand),
        C::Dense => {
            let mut l = valley(rand);
            l.hills = range(&mut *rand, 6.0, 11.0);
            l.forest = range(&mut *rand, -0.18, -0.06);
            l.treeline = range(&mut *rand, 6.0, 12.0);
            l
        }
        C::Farm => {
            let mut l = valley(rand);
            l.hills = range(&mut *rand, 4.0, 8.0);
            l.rise = range(&mut *rand, 55.0, 75.0);
            l.rim = range(&mut *rand, 14.0, 24.0);
            l.rim_from = range(&mut *rand, 80.0, 100.0);
            l.forest = range(&mut *rand, -0.2, -0.1);
            l.grass = grass(rand, &GREEN, [0.02, 0.09], [1.0, 1.08]);
            let size = range(&mut *rand, 18.0, 30.0);
            let angle = range(&mut *rand, -0.5, 0.5);
            l.fields = Some(FieldGrid { size, angle });
            l
        }
        C::Seaside => {
            let mut l = valley(rand);
            l.hills = range(&mut *rand, 8.0, 14.0);
            l.forest = range(&mut *rand, -0.15, -0.02);
            l.conifers = range(&mut *rand, 0.4, 0.7);
            l.birches = range(&mut *rand, 0.1, 0.3);
            l.grass = grass(rand, &COAST, [0.0, 0.06], [1.0, 1.06]);
            let side = water.unwrap_or_else(|| {
                if rand() < 0.5 {
                    WaterSide::Zmin
                } else {
                    WaterSide::Zmax
                }
            });
            let shore = range(&mut *rand, 4.0, 7.0);
            l.water = Some(LandscapeWater::Sea { side, shore });
            l
        }
        C::Mountain => {
            let mut l = default_landscape();
            l.hills = range(&mut *rand, 10.0, 16.0);
            l.rise = range(&mut *rand, 18.0, 28.0);
            l.rim = range(&mut *rand, 30.0, 50.0);
            l.rim_from = range(&mut *rand, 40.0, 60.0);
            l.forest = range(&mut *rand, 0.05, 0.15);
            l.treeline = range(&mut *rand, 1.0, 3.0);
            l.conifers = range(&mut *rand, 0.85, 1.0);
            l.birches = range(&mut *rand, 0.2, 0.45);
            l.grass = grass(rand, &ALPINE, [-0.06, 0.0], [0.92, 1.02]);
            l.mountains = Some(range(&mut *rand, 120.0, 160.0));
            l
        }
        C::Lakeside => {
            let mut l = valley(rand);
            let rx = range(&mut *rand, 24.0, 38.0);
            let rz = range(&mut *rand, 16.0, 26.0);
            // Behind the town or in front of it, past its flat apron.
            let behind = match water {
                Some(s) => s == WaterSide::Zmin,
                None => rand() < 0.5,
            };
            let x = width * range(&mut *rand, 0.3, 0.7);
            let z = if behind {
                -(10.0 + rz)
            } else {
                depth + 10.0 + rz
            };
            l.hills = range(&mut *rand, 7.0, 12.0);
            l.birches = range(&mut *rand, 0.55, 0.8);
            l.water = Some(LandscapeWater::Lake { x, z, rx, rz });
            l
        }
        C::Forest => {
            let mut l = valley(rand);
            l.hills = range(&mut *rand, 8.0, 14.0);
            l.forest = range(&mut *rand, 0.28, 0.4);
            l.treeline = range(&mut *rand, 0.0, 1.0);
            l.conifers = range(&mut *rand, 0.45, 0.75);
            l.birches = range(&mut *rand, 0.5, 0.8);
            l.grass = grass(rand, &GREEN, [-0.05, 0.02], [0.9, 0.98]);
            l
        }
    }
}

/// A main town of each size: its box's area, lots, lanes, streets, places; its terraces and how built up it is (`SIZES`).
struct SizeTable {
    area: Option<f64>,
    lots: Option<[f64; 2]>,
    scale: Option<f64>,
    extend: Option<f64>,
    fill: Option<f64>,
    places: Option<[f64; 2]>,
    terraces: [f64; 2],
    rows: [f64; 2],
    density: f64,
}
fn size_table(size: TownSize) -> SizeTable {
    let sized = |area, lots, scale, extend, fill, places, terraces, rows, density| SizeTable {
        area: Some(area),
        lots: Some(lots),
        scale: Some(scale),
        extend: Some(extend),
        fill: Some(fill),
        places: Some(places),
        terraces,
        rows,
        density,
    };
    match size {
        TownSize::Hamlet => sized(
            42_000.0,
            [20.0, 24.0],
            1.1,
            1.0,
            2.0,
            [1.0, 1.0],
            [0.0, 0.0],
            [2.0, 2.0],
            0.25,
        ),
        TownSize::Village => sized(
            70_000.0,
            [46.0, 54.0],
            1.25,
            3.0,
            3.0,
            [2.0, 2.0],
            [18.0, 30.0],
            [2.0, 3.0],
            0.4,
        ),
        TownSize::Town => SizeTable {
            area: None,
            lots: None,
            scale: None,
            extend: None,
            fill: None,
            places: None,
            terraces: [90.0, 120.0],
            rows: [2.0, 5.0],
            density: 0.6,
        },
        TownSize::City => sized(
            152_000.0,
            [104.0, 110.0],
            1.3,
            8.0,
            6.0,
            [6.0, 6.0],
            [125.0, 140.0],
            [3.0, 6.0],
            0.85,
        ),
    }
}

/// The town sizes, smallest first.
pub const TOWN_SIZES: [TownSize; 4] = [
    TownSize::Hamlet,
    TownSize::Village,
    TownSize::Town,
    TownSize::City,
];
/// A main town at town size has its place's lots, between these (`main_town`).
const TOWN_LOTS: [f64; 2] = [66.0, 84.0];

/// The fewest homes a main town of each size has by its homes (`GROWN_FROM`).
fn grown_from(size: TownSize) -> f64 {
    match size {
        TownSize::Hamlet => 0.0,
        TownSize::Village => 80.0,
        TownSize::Town => 120.0,
        TownSize::City => 200.0,
    }
}

/// How big a main town of `homes` homes is: the biggest size whose fewest homes it has.
pub fn size_by_homes(homes: f64) -> TownSize {
    TOWN_SIZES.iter().fold(TownSize::Hamlet, |out, &size| {
        if homes >= grown_from(size) { size } else { out }
    })
}

/// The land a new world has (m, both ways) by its size (`LAND_SIZE`).
pub fn land_size(size: LandSize) -> f64 {
    match size {
        LandSize::Small => 640.0,
        LandSize::Medium => 832.0,
        LandSize::Large => 960.0,
    }
}
/// The land sizes, smallest first.
const LAND_SIZES: [LandSize; 3] = [LandSize::Small, LandSize::Medium, LandSize::Large];

/// The smallest land a main town and the villages round it fit on (`LEAST_LAND`).
fn least_land(villages: Villages, town: TownSize) -> LandSize {
    match (villages, town) {
        (Villages::None, TownSize::Hamlet | TownSize::Village) => LandSize::Small,
        (Villages::None | Villages::Few, _) => LandSize::Medium,
        (Villages::Many, _) => LandSize::Large,
    }
}

/// Whether a main town of `town` and `villages` round it fit on land of `size`.
pub fn town_fits(size: LandSize, town: TownSize, villages: Villages) -> bool {
    size as usize >= least_land(villages, town) as usize
}

/// The smallest land a main town of `town` and `villages` round it fit on; the largest if none does.
pub fn size_for(town: TownSize, villages: Villages) -> LandSize {
    LAND_SIZES
        .into_iter()
        .find(|&s| town_fits(s, town, villages))
        .unwrap_or(LandSize::Large)
}

/// How hilly (`HILLS`): the generator's hills, the massif, the steepest the land rises, the swell, a road's climb.
struct HillsRow {
    hills: f64,
    massif: Option<[f64; 2]>,
    slope: f64,
    swell: f64,
    climb: Option<f64>,
}
fn hills_of(h: Hills) -> HillsRow {
    match h {
        Hills::Flat => HillsRow {
            hills: 3.0,
            massif: None,
            slope: 0.15,
            swell: 0.4,
            climb: None,
        },
        Hills::Rolling => HillsRow {
            hills: 9.0,
            massif: None,
            slope: 0.25,
            swell: 1.0,
            climb: None,
        },
        Hills::Hilly => HillsRow {
            hills: 20.0,
            massif: None,
            slope: 0.4,
            swell: 1.2,
            climb: Some(0.05),
        },
        Hills::Mountains => HillsRow {
            hills: 12.0,
            massif: Some([120.0, 160.0]),
            slope: 0.75,
            swell: 1.0,
            climb: Some(0.04),
        },
    }
}

/// How wooded (`WOODS`): the share of the land in woods, and trees out on open land.
struct WoodsRow {
    share: f64,
    scatter: f64,
}
fn woods_of(w: Woods) -> WoodsRow {
    match w {
        Woods::Open => WoodsRow {
            share: 0.1,
            scatter: 0.5,
        },
        Woods::Some => WoodsRow {
            share: 0.4,
            scatter: 1.0,
        },
        Woods::Wooded => WoodsRow {
            share: 0.72,
            scatter: 1.2,
        },
    }
}

/// A place's table (`PLACES`): by town size (`[hamlet, village, town, city]`) where it differs.
struct PlaceTable {
    from: [ClassicKind; 4],
    shape: [Shape; 4],
    names: [&'static str; 4],
    farms: Option<[[f64; 2]; 4]>,
    /// The heath's lot mix (`mix`): gaps, small, large, gardens, places, prefer.
    heath_mix: bool,
    water: WaterKind,
    ponds: [f64; 2],
    fields: Option<f64>,
    fields_cut: Option<f64>,
    farm_every: Option<[f64; 2]>,
    meadow_cut: Option<f64>,
    spots: &'static [&'static str],
    spots_per_area: [f64; 2],
    hamlet: fn() -> HamletSpec,
    scatter: Option<f64>,
    /// `more`: the river's sand, the heath's bushes.
    beach: Option<f64>,
    scrub: Option<f64>,
}

fn place_table(kind: WorldKind) -> PlaceTable {
    use ClassicKind as C;
    use Shape as S;
    let base = PlaceTable {
        from: [C::Small; 4],
        shape: [S::HighStreet; 4],
        names: [""; 4],
        farms: None,
        heath_mix: false,
        water: WaterKind::Ponds,
        ponds: [0.0, 0.0],
        fields: Some(90.0),
        fields_cut: None,
        farm_every: None,
        meadow_cut: None,
        spots: &["fishingJetty", "lookout", "picnicMeadow", "hammockGrove"],
        spots_per_area: [1.0, 1.0],
        hamlet,
        scatter: None,
        beach: None,
        scrub: None,
    };
    match kind {
        WorldKind::Country => PlaceTable {
            from: [C::Small, C::Small, C::Medium, C::Dense],
            shape: [S::HighStreet, S::HighStreet, S::CrescentTown, S::Crossroads],
            names: ["small", "small", "medium", "dense"],
            ponds: [1.0, 2.0],
            fields: Some(100.0),
            spots: &[
                "picnicMeadow",
                "fishingJetty",
                "lookout",
                "orchard",
                "hammockGrove",
            ],
            ..base
        },
        WorldKind::Farm => PlaceTable {
            from: [C::Farm; 4],
            shape: [S::CountryLane, S::CountryLane, S::Crossroads, S::Crossroads],
            names: ["farm"; 4],
            farms: Some([[2.0, 3.0], [3.0, 4.0], [1.0, 2.0], [0.0, 1.0]]),
            ponds: [3.0, 3.0],
            fields: Some(220.0),
            fields_cut: Some(0.32),
            farm_every: Some([110.0, 150.0]),
            spots: &["orchard", "picnicMeadow", "fishingJetty", "lookout"],
            hamlet: farm_hamlet,
            ..base
        },
        WorldKind::Seaside => PlaceTable {
            from: [C::Seaside; 4],
            shape: [S::ShoreRoad; 4],
            names: ["seaside"; 4],
            water: WaterKind::Sea,
            ..base
        },
        WorldKind::Lakeside => PlaceTable {
            from: [C::Lakeside; 4],
            shape: [S::LakeRoad; 4],
            names: ["lakeside"; 4],
            water: WaterKind::Lake,
            spots: &["fishingJetty", "picnicMeadow", "hammockGrove", "lookout"],
            ..base
        },
        WorldKind::River => PlaceTable {
            from: [C::Lakeside; 4],
            shape: [S::LakeRoad; 4],
            names: ["river"; 4],
            water: WaterKind::River,
            spots: &["fishingJetty", "picnicMeadow", "lookout", "hammockGrove"],
            beach: Some(3.0),
            ..base
        },
        WorldKind::Mountain => PlaceTable {
            from: [C::Mountain; 4],
            shape: [S::Switchback; 4],
            names: ["mountain"; 4],
            ponds: [1.0, 2.0],
            fields: None,
            spots: &["lookout", "campfire", "hammockGrove", "fishingJetty"],
            ..base
        },
        WorldKind::Forest => PlaceTable {
            from: [C::Forest; 4],
            shape: [S::Clearing; 4],
            names: ["forest"; 4],
            ponds: [2.0, 2.0],
            fields: None,
            spots: &[
                "campfire",
                "hammockGrove",
                "lookout",
                "fishingJetty",
                "picnicMeadow",
            ],
            spots_per_area: [1.0, 2.0],
            hamlet: forest_hamlet,
            ..base
        },
        WorldKind::Heath => PlaceTable {
            from: [C::Small; 4],
            shape: [S::HighStreet; 4],
            names: ["heath"; 4],
            heath_mix: true,
            ponds: [2.0, 3.0],
            fields: Some(60.0),
            meadow_cut: Some(0.45),
            spots: &["lookout", "picnicMeadow", "campfire"],
            hamlet: heath_hamlet,
            scatter: Some(0.4),
            scrub: Some(0.6),
            ..base
        },
        WorldKind::Island => PlaceTable {
            from: [C::Seaside; 4],
            shape: [S::ShoreRoad; 4],
            names: ["island"; 4],
            water: WaterKind::Island,
            ..base
        },
    }
}

/// A place's own look (`PLACES[kind].look`).
fn place_look(
    kind: WorldKind,
    rand: Rand,
    width: f64,
    depth: f64,
    water: Option<WaterSide>,
) -> LandscapeParams {
    match kind {
        WorldKind::Country => valley(rand),
        WorldKind::Farm => classic_look(ClassicKind::Farm, rand, width, depth, water),
        WorldKind::Seaside | WorldKind::Island => {
            classic_look(ClassicKind::Seaside, rand, width, depth, water)
        }
        WorldKind::Lakeside => classic_look(ClassicKind::Lakeside, rand, width, depth, water),
        WorldKind::Mountain => classic_look(ClassicKind::Mountain, rand, width, depth, water),
        WorldKind::Forest => classic_look(ClassicKind::Forest, rand, width, depth, water),
        // A river valley's land: the classic valley, lusher and with more birches by the water.
        WorldKind::River => {
            let mut l = valley(rand);
            l.hills = range(&mut *rand, 8.0, 13.0);
            l.forest = range(&mut *rand, -0.06, 0.06);
            l.birches = range(&mut *rand, 0.6, 0.85);
            l.grass = grass(rand, &GREEN, [-0.05, 0.02], [0.98, 1.06]);
            l
        }
        // A heath's land: heather and bracken, few trees and those mostly birches and pines.
        WorldKind::Heath => {
            let mut l = valley(rand);
            l.hills = range(&mut *rand, 10.0, 16.0);
            l.forest = range(&mut *rand, -0.25, -0.12);
            l.treeline = range(&mut *rand, 4.0, 8.0);
            l.conifers = range(&mut *rand, 0.55, 0.8);
            l.birches = range(&mut *rand, 0.55, 0.8);
            l.grass = grass(rand, &HEATH, [-0.02, 0.05], [0.95, 1.04]);
            l
        }
    }
}

/// Pairs of streets made one-way in a main town's dense middle, at most, by its size (`ONE_WAY_PAIRS`).
fn one_way_pairs(size: TownSize) -> f64 {
    match size {
        TownSize::Town => 2.0,
        TownSize::City => 3.0,
        _ => 0.0,
    }
}

/// The main town of a place at town size `size`, from the classic world's at town size (`base`).
fn main_town(base: &SizeSpec, size: TownSize, farms: Option<[f64; 2]>) -> SizeSpec {
    let s = size_table(size);
    let avenue = (size == TownSize::City).then_some(true);
    let oneway = Some(one_way_pairs(size)).filter(|&n| n != 0.0);
    let (Some(area), Some(lots)) = (s.area, s.lots) else {
        return SizeSpec {
            avenue,
            oneway,
            farms: farms.or(base.farms),
            ..base.clone()
        };
    };
    let w = js::round((area * base.box_.w / base.box_.d).sqrt());
    let k = ((base.lots - TOWN_LOTS[0]) / (TOWN_LOTS[1] - TOWN_LOTS[0])).clamp(0.0, 1.0);
    SizeSpec {
        box_: Box {
            w,
            d: js::round(area / w),
        },
        lots: js::round(lots[0] + (lots[1] - lots[0]) * k),
        scale: s.scale.unwrap_or(base.scale),
        extend: s.extend,
        fill: s.fill,
        places: s.places,
        farms: farms.or(base.farms),
        avenue,
        oneway,
    }
}

/// A place's options in full: `options` over the place's own, and its land's size as chosen, else as `size_for` says.
pub fn options_for(kind: WorldKind, options: &PartialWorldOptions) -> WorldOptions {
    let own = defaults_of(kind);
    let o = WorldOptions {
        town: options.town.unwrap_or(own.town),
        villages: options.villages.unwrap_or(own.villages),
        hills: options.hills.unwrap_or(own.hills),
        woods: options.woods.unwrap_or(own.woods),
        size: None,
    };
    let size = options.size.unwrap_or_else(|| match own.size {
        Some(s) if o.town == own.town && o.villages == own.villages => s,
        _ => size_for(o.town, o.villages),
    });
    WorldOptions {
        size: Some(size),
        ..o
    }
}

/// A place with its options as the generator lays it out (`specOf`).
pub fn spec_of(kind: WorldKind, options: &PartialWorldOptions) -> WorldSpec {
    let o = options_for(kind, options);
    let p = place_table(kind);
    let size = o.town;
    let i = size as usize;
    let from = classic(p.from[i]);
    let s = size_table(size);
    let hills = hills_of(o.hills);
    let woods = woods_of(o.woods);
    let island = p.water == WaterKind::Island;
    let small = matches!(size, TownSize::Hamlet | TownSize::Village);
    let land = land_size(o.size.unwrap_or(LandSize::Large));
    let mut spec = WorldSpec {
        gaps: from.gaps,
        small: from.small,
        large: from.large,
        gardens: from.gardens.clone(),
        places: from.places,
        prefer: from.prefer.clone(),
        farms: from.farms,
        kind: kind.as_str().into(),
        options: Some(o.clone()),
        names: p.names[i].into(),
        blurb: place(kind).blurb.into(),
        town: main_town(&from.town, size, p.farms.map(|f| f[i])),
        shape: p.shape[i],
        look: Look::Place {
            kind,
            hills: o.hills,
            woods: o.woods,
        },
        world: [land, land],
        hamlets: match o.villages {
            Villages::None => [0.0, 0.0],
            Villages::Few => [2.0, 3.0],
            Villages::Many if island => [3.0, 4.0],
            Villages::Many => [5.0, 7.0],
        },
        hamlet: (p.hamlet)(),
        terraces: s.terraces,
        rows: s.rows,
        density: s.density,
        civic: size,
        exits: match (island, small) {
            (false, _) => [2.0, 3.0],
            (true, true) => [1.0, 1.0],
            (true, false) => [2.0, 2.0],
        },
        water: p.water,
        ponds: p.ponds,
        woods: woods.share,
        hills: hills.hills,
        massif: hills.massif,
        fields: p.fields,
        fields_cut: p.fields_cut.unwrap_or(0.4),
        farm_every: p.farm_every.unwrap_or([150.0, 200.0]),
        spots: strings(p.spots),
        spots_per_area: p.spots_per_area,
        classic: false,
        meadow_cut: p.meadow_cut,
        climb: hills.climb,
        wild_boxes: (o.woods == Woods::Wooded).then_some(if size == TownSize::Hamlet {
            WildBoxes::All
        } else {
            WildBoxes::Hamlets
        }),
    };
    if p.heath_mix {
        spec.gaps = [0.45, 0.2];
        (spec.small, spec.large) = (0.2, 0.3);
        spec.gardens = record(&[("roomy", 2.0), ("big", 2.0)]);
        spec.places = [1.0, 2.0];
        spec.prefer = Some(strings(&["cafe", "bakery"]));
    }
    spec
}

/// What a world of a place with its options has at least (`tools/worlds/sample.ts` checks it).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Expected {
    pub built: f64,
    pub empty: Option<f64>,
    pub meadow: bool,
    pub quarters: f64,
    pub homes: f64,
    pub careers: bool,
    pub exits: Option<[f64; 2]>,
}

pub fn expectations(kind: WorldKind, options: &PartialWorldOptions) -> Expected {
    let o = options_for(kind, options);
    let v = o.villages;
    let by = |none: f64, few: f64, many: f64| match v {
        Villages::None => none,
        Villages::Few => few,
        Villages::Many => many,
    };
    Expected {
        // (Wooded: the woods come up to the hamlets; among mountains, the towns keep to the valleys.)
        built: by(0.08, 0.15, 0.25)
            * (if o.woods == Woods::Wooded { 0.6 } else { 1.0 })
            * (if o.hills == Hills::Mountains {
                0.8
            } else {
                1.0
            }),
        empty: match v {
            Villages::None => None,
            Villages::Few => Some(0.2),
            Villages::Many => Some(0.1),
        },
        meadow: kind == WorldKind::Heath,
        quarters: f64::min(
            by(0.0, 3.0, 4.0),
            if o.hills == Hills::Mountains {
                2.0
            } else {
                4.0
            },
        ),
        homes: [14.0, 40.0, 110.0, 150.0][o.town as usize] + by(0.0, 25.0, 70.0),
        careers: matches!(o.town, TownSize::Town | TownSize::City),
        exits: (kind == WorldKind::Island)
            .then(|| spec_of(kind, &PartialWorldOptions::from(&o)).exits),
    }
}

fn pick_of<'a, T>(list: &'a [T], rand: Rand) -> &'a T {
    &list[(rand() * list.len() as f64).floor() as usize]
}

/// A world's names from the content's list `names` (none: the town and street lists).
fn names_of<'a>(content: &'a Content, names: &str) -> Option<&'a WorldNames> {
    let list = content.names.worlds.as_ref()?.get(names)?;
    (!list.start.is_empty()
        && !list.end.is_empty()
        && !list.streets.is_empty()
        && !list.ways.is_empty())
    .then_some(list)
}

/// `/(.)\1\1/` → `$1$1`: the first run of three of a letter made two.
fn no_triples(s: &str) -> String {
    let c: Vec<char> = s.chars().collect();
    match (0..c.len().saturating_sub(2))
        .find(|&i| c[i] == c[i + 1] && c[i] == c[i + 2] && c[i] != '\n')
    {
        Some(i) => c[..i + 2].iter().chain(&c[i + 3..]).collect(),
        None => s.into(),
    }
}

/// A name for a town from the content's list `names`: a start and an end ("Gull" + "cove").
pub fn world_name(content: &Content, names: &str, rand: Rand) -> String {
    let Some(list) = names_of(content, names) else {
        return match &content.names.towns {
            Some(t) => pick_of(t, rand).clone(),
            None => pick_of(&["Willowbrook".to_string()], rand).clone(),
        };
    };
    let start = pick_of(&list.start, &mut *rand).clone();
    let end = pick_of(&list.end, rand);
    no_triples(&format!("{start}{end}"))
}

fn first_word(name: &str) -> &str {
    name.split(' ').next().unwrap_or("")
}

/// `count` different street names for a town from the content's list `names`, none of `taken`.
pub fn street_names(
    content: &Content,
    names: &str,
    rand: Rand,
    count: usize,
    taken: &[String],
    area: Option<&str>,
) -> Vec<String> {
    let list = names_of(content, names);
    let fallback = vec!["Main Street".to_string()];
    let streets = content.names.streets.as_ref().unwrap_or(&fallback);
    let mut out: Vec<String> = Vec::new();
    let first_used = |out: &[String], name: &str| {
        taken
            .iter()
            .chain(out)
            .any(|n| first_word(n) == first_word(name))
    };
    let used = |out: &[String], name: &str| taken.iter().chain(out).any(|n| n == name);
    let mut tries = 0;
    while out.len() < count && tries < 40 {
        let name = match list {
            Some(l) => {
                let a = pick_of(&l.streets, &mut *rand).clone();
                format!("{a} {}", pick_of(&l.ways, &mut *rand))
            }
            None => pick_of(streets, &mut *rand).clone(),
        };
        if !first_used(&out, &name) {
            out.push(name);
        }
        tries += 1;
    }
    if out.len() < count {
        // Every pair of words, in an order of this town's own.
        let starts: Vec<String> = match list {
            Some(l) => l.streets.clone(),
            None => streets.iter().map(|s| first_word(s).to_string()).collect(),
        };
        let ways: Vec<String> = match list {
            Some(l) => l.ways.clone(),
            None => strings(&["Street", "Lane", "Road", "Way", "Close", "Row"]),
        };
        let turn = taken.len() * 7 + count;
        let mut pairs = Vec::new();
        for i in 0..starts.len() {
            for j in 0..ways.len() {
                pairs.push(format!(
                    "{} {}",
                    starts[(i + turn) % starts.len()],
                    ways[(i + j) % ways.len()]
                ));
            }
        }
        for name in &pairs {
            if out.len() < count && !first_used(&out, name) {
                out.push(name.clone());
            }
        }
        for name in &pairs {
            if out.len() < count && !used(&out, name) {
                out.push(name.clone());
            }
        }
        if let Some(area) = area {
            for name in &pairs {
                let named = format!("{name}, {area}");
                if out.len() < count && !used(&out, &named) {
                    out.push(named);
                }
            }
        }
    }
    while out.len() < count {
        let first = out.first().cloned().unwrap_or_else(|| "Main Street".into());
        out.push(format!("{first} {}", out.len() + 1));
    }
    out
}

/// The words an avenue's name ends in.
pub const AVENUE_WAYS: [&str; 3] = ["Avenue", "Boulevard", "Way"];

/// Street name `name` made an avenue's: its last word one of `AVENUE_WAYS`, by the name's own letters; the next if taken.
pub fn avenue_name(name: &str, taken: &dyn Fn(&str) -> bool) -> String {
    let mut parts = name.split(", ");
    let street = parts.next().unwrap_or("");
    let place: Vec<&str> = parts.collect();
    let words: Vec<&str> = street.split(' ').collect();
    let last = words[words.len() - 1];
    let word = {
        let b = last.as_bytes();
        b.len() >= 2 && b[0].is_ascii_uppercase() && b[1..].iter().all(|c| c.is_ascii_lowercase())
    };
    if words.len() < 2 || AVENUE_WAYS.contains(&last) || !word {
        return name.into();
    }
    // (`[...street]` walks code points; `charCodeAt(0)` is each one's first UTF-16 unit.)
    let start = street.chars().fold(7u32, |n, c| {
        let mut u = [0u16; 2];
        (n * 31 + c.encode_utf16(&mut u)[0] as u32) % 9973
    }) as usize
        % AVENUE_WAYS.len();
    for k in 0..AVENUE_WAYS.len() {
        let mut w = words[..words.len() - 1].to_vec();
        w.push(AVENUE_WAYS[(start + k) % AVENUE_WAYS.len()]);
        let mut all = vec![w.join(" ")];
        all.extend(place.iter().map(|s| s.to_string()));
        let made = all.join(", ");
        if !taken(&made) {
            return made;
        }
    }
    name.into()
}

/// Whether `line` has `word` as a whole word, any case (`/\bword\b/i`).
fn has_word(line: &str, word: &str) -> bool {
    let l = line.to_ascii_lowercase();
    let b = l.as_bytes();
    let is_w = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    l.match_indices(word).any(|(i, _)| {
        (i == 0 || !is_w(b[i - 1])) && (i + word.len() >= b.len() || !is_w(b[i + word.len()]))
    })
}

/// Words in a tagline that say how big a place is, and the town sizes each fits (`SIZE_WORDS`).
const SIZE_WORDS: [(&[&str], &[TownSize]); 4] = [
    (&["hamlet", "handful"], &[TownSize::Hamlet]),
    (&["village"], &[TownSize::Hamlet, TownSize::Village]),
    (&["town"], &[TownSize::Town, TownSize::City]),
    (&["city"], &[TownSize::City]),
];

/// One line about a world (`spec`'s `names`, `blurb`, `options`): from the content's taglines, else its blurb; a place's leaves out lines naming another size.
pub fn world_tagline(content: &Content, spec: &WorldSpec, rand: Rand) -> String {
    let lines: &[String] = content
        .names
        .worlds
        .as_ref()
        .and_then(|w| w.get(&spec.names))
        .map_or(&[], |w| &w.taglines);
    if lines.is_empty() {
        return spec.blurb.clone();
    }
    let at = (rand() * lines.len() as f64).floor() as usize;
    let Some(size) = spec.options.as_ref().map(|o| o.town) else {
        return lines[at].clone();
    };
    // (The one drawn if it fits, else the next that does.)
    let fits = |line: &str| {
        SIZE_WORDS
            .iter()
            .all(|(words, sizes)| !words.iter().any(|w| has_word(line, w)) || sizes.contains(&size))
    };
    for k in 0..lines.len() {
        let line = &lines[(at + k) % lines.len()];
        if fits(line) {
            return line.clone();
        }
    }
    spec.blurb.clone()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use client_base::noise::mulberry32;
    use serde_json::Value;

    /// A `mulberry32` stream as a `() => number`.
    pub(crate) fn rng(seed: f64) -> impl FnMut() -> f64 {
        let mut m = mulberry32(seed);
        move || m.next()
    }

    /// `got` (serialised) against the TS's `want`: the same keys and values, numbers within 1e-9 (relative); panics at the first difference, naming its path.
    pub(crate) fn same<T: Serialize>(path: &str, got: &T, want: &Value) {
        let got = serde_json::to_value(got).unwrap();
        diff(path, &got, want);
    }
    fn diff(path: &str, got: &Value, want: &Value) {
        match (got, want) {
            (Value::Number(a), Value::Number(b)) => {
                let (a, b) = (a.as_f64().unwrap(), b.as_f64().unwrap());
                let tol = if std::env::var_os("GOLDEN_EXACT").is_some() {
                    0.0
                } else {
                    1e-9
                };
                assert!(
                    a == b || (a - b).abs() <= tol * f64::max(1.0, b.abs()),
                    "{path}: {a} != {b}"
                );
            }
            (Value::Array(a), Value::Array(b)) => {
                assert_eq!(a.len(), b.len(), "{path}: length");
                for (i, (x, y)) in a.iter().zip(b).enumerate() {
                    diff(&format!("{path}[{i}]"), x, y);
                }
            }
            (Value::Object(a), Value::Object(b)) => {
                let mut ka: Vec<&String> = a.keys().collect();
                let mut kb: Vec<&String> = b.keys().collect();
                ka.sort();
                kb.sort();
                assert_eq!(ka, kb, "{path}: keys");
                for (k, v) in a {
                    diff(&format!("{path}.{k}"), v, &b[k]);
                }
            }
            _ => assert_eq!(got, want, "{path}"),
        }
    }

    // worldOptions.slow.test.ts "the kinds from before places are the countryside at their town sizes" (its world
    // generated twice needs `generateWorld`, G-07).
    #[test]
    fn the_kinds_from_before_places_are_the_countryside_at_their_town_sizes() {
        for (kind, town) in [
            ("small", TownSize::Village),
            ("medium", TownSize::Town),
            ("dense", TownSize::City),
        ] {
            assert_eq!(place_of(kind), WorldKind::Country);
            let spec = spec_of(
                WorldKind::Country,
                &PartialWorldOptions {
                    town: Some(town),
                    ..Default::default()
                },
            );
            assert_eq!(spec.names, kind);
            assert_eq!(spec.options.unwrap().town, town);
            assert_eq!(legacy_kind(kind), Some((WorldKind::Country, Some(town))));
        }
        assert_eq!(place_of("nowhere"), WorldKind::Country);
    }

    // worldOptions.slow.test.ts "what a world is expected to have follows its options".
    #[test]
    fn what_a_world_is_expected_to_have_follows_its_options() {
        let o = |town, villages, woods| PartialWorldOptions {
            town: Some(town),
            villages: Some(villages),
            woods,
            ..Default::default()
        };
        let small = expectations(
            WorldKind::Country,
            &o(TownSize::Hamlet, Villages::None, Some(Woods::Wooded)),
        );
        assert_eq!(small.homes, 14.0);
        assert_eq!(small.empty, None);
        assert!((small.built - 0.08 * 0.6).abs() < 0.005);
        assert!(!small.careers);
        let big = expectations(WorldKind::Country, &o(TownSize::City, Villages::Many, None));
        assert_eq!(big.homes, 150.0 + 70.0);
        assert!(big.careers);
        assert!(expectations(WorldKind::Heath, &PartialWorldOptions::default()).meadow);
    }

    // not ported (need `generateWorld`/`populate`/`assembleTown`, G-06/G-07): worldOptions.slow.test.ts "the same place,
    // seed and options make the same world", "each option changes the world, which keeps its name and its look", "the
    // options are kept with the world, and the relief with its land", "a river's bridge spans it ..."; oneway.slow.test.ts
    // (both cases); landPlan.test.ts (`macro.ts` `planLand`, `landDraft`; tests.md gives it to G-13).

    #[test]
    #[should_panic(expected = "x.a[1]: 2.5 != 2.6")]
    fn same_tells_a_difference() {
        same(
            "x",
            &serde_json::json!({"a": [1, 2.5]}),
            &serde_json::json!({"a": [1, 2.6]}),
        );
    }

    pub(crate) fn content() -> Content {
        Content::new(client_base::testing::merged_content()).unwrap()
    }

    fn goldens() -> Value {
        serde_json::from_str(include_str!("../goldens/world.json")).unwrap()
    }

    fn from<T: serde::de::DeserializeOwned>(v: &Value) -> T {
        serde_json::from_value(v.clone()).unwrap()
    }

    pub(crate) fn partial(v: &Value) -> PartialWorldOptions {
        let f = |k: &str| v.get(k).cloned();
        PartialWorldOptions {
            town: f("town").map(|v| from(&v)),
            villages: f("villages").map(|v| from(&v)),
            hills: f("hills").map(|v| from(&v)),
            woods: f("woods").map(|v| from(&v)),
            size: f("size").map(|v| from(&v)),
        }
    }

    fn shape_named(name: &str) -> Shape {
        from(&Value::String(name.into()))
    }

    /// The shapes, `extend` and `fill` on two seeds each, against `goldens/world.json` (`goldens/g02.ts`).
    #[test]
    fn shapes_match_the_goldens() {
        let g = goldens();
        for s in g["shapes"].as_array().unwrap() {
            let name = s["name"].as_str().unwrap();
            let box_ = Box {
                w: s["box"]["w"].as_f64().unwrap(),
                d: s["box"]["d"].as_f64().unwrap(),
            };
            let mut rand = rng(s["seed"].as_f64().unwrap());
            let laid = shape_named(name).lay(
                &mut rand,
                box_,
                s["scale"].as_f64().unwrap(),
                s["avenue"].as_bool().unwrap(),
            );
            same(&format!("{name} {}", s["seed"]), &laid, &s["layout"]);
        }
        for s in g["grown"].as_array().unwrap() {
            let seed = s["seed"].as_f64().unwrap();
            let box_ = Box { w: 366.0, d: 340.0 };
            let base = crescent_town(&mut rng(seed), box_, 1.45, false);
            same("base", &base, &s["base"]);
            let greens = base.greens.clone().unwrap_or_default();
            let mut rand = rng(seed + 1.0);
            let extended = extend(&mut rand, &base.roads, box_, 6.0, 1.45, &greens);
            same(&format!("extended {seed}"), &extended, &s["extended"]);
            let filled = fill(&mut rand, &extended, box_, 5.0, 1.45, &greens);
            same(&format!("filled {seed}"), &filled, &s["filled"]);
        }
    }

    /// Every place with five sets of options (`spec_of`, its looks, `expectations`, `options_for`) and the classic worlds.
    #[test]
    fn specs_match_the_goldens() {
        let g = goldens();
        let looks = |spec: &WorldSpec, want: &Value, seed: f64| {
            for (i, w) in want.as_array().unwrap().iter().enumerate() {
                let side = [None, Some(WaterSide::Zmin), Some(WaterSide::Zmax)][i];
                same(
                    &format!("{} look {i}", spec.kind),
                    &spec.landscape(&mut rng(seed + i as f64), 900.0, 800.0, side),
                    w,
                );
            }
        };
        for s in g["specs"].as_array().unwrap() {
            let kind = place_of(s["kind"].as_str().unwrap());
            let o = partial(&s["options"]);
            let spec = spec_of(kind, &o);
            let mut want = s["spec"].clone();
            want.as_object_mut().unwrap().remove("landscape");
            same(&format!("{kind:?} {}", s["options"]), &spec, &want);
            looks(&spec, &s["looks"], 100.0);
            same("expected", &expectations(kind, &o), &s["expected"]);
            same("optionsFor", &options_for(kind, &o), &s["optionsFor"]);
        }
        for s in g["classic"].as_array().unwrap() {
            let kind = CLASSIC_KINDS
                .into_iter()
                .find(|k| k.as_str() == s["kind"].as_str().unwrap())
                .unwrap();
            let spec = classic(kind);
            let mut want = s["spec"].clone();
            want.as_object_mut().unwrap().remove("landscape");
            same(kind.as_str(), &spec, &want);
            for (i, w) in s["looks"].as_array().unwrap().iter().enumerate() {
                let side = [None, Some(WaterSide::Zmin)][i];
                same(
                    "classic look",
                    &spec.landscape(&mut rng(7.0 + i as f64), 900.0, 800.0, side),
                    w,
                );
            }
        }
    }

    /// Names, street names, avenues' names and taglines from the shipped content.
    #[test]
    fn names_match_the_goldens() {
        let g = goldens();
        let c = content();
        for (i, n) in g["named"].as_array().unwrap().iter().enumerate() {
            let names = n["names"].as_str().unwrap();
            assert_eq!(
                world_name(&c, names, &mut rng(i as f64 + 1.0)),
                n["world"],
                "{names}"
            );
            same(
                names,
                &street_names(
                    &c,
                    names,
                    &mut rng(i as f64 + 50.0),
                    12,
                    &["Mill Lane".into()],
                    Some("Ashby"),
                ),
                &n["streets"],
            );
            same(
                names,
                &street_names(&c, names, &mut rng(i as f64 + 90.0), 70, &[], Some("Ashby")),
                &n["many"],
            );
        }
        for a in g["avenues"].as_array().unwrap() {
            let name = a["name"].as_str().unwrap();
            assert_eq!(avenue_name(name, &|_| false), a["free"], "{name}");
            assert_eq!(
                avenue_name(name, &|m| m.ends_with("Avenue") || m.contains("Boulevard")),
                a["taken"],
                "{name}"
            );
        }
        for (i, t) in g["taglines"].as_array().unwrap().iter().enumerate() {
            let spec = spec_of(
                place_of(t["kind"].as_str().unwrap()),
                &partial(&t["options"]),
            );
            assert_eq!(
                world_tagline(&c, &spec, &mut rng(i as f64 + 3.0)),
                t["line"],
                "{i}"
            );
        }
        for h in g["homes"].as_array().unwrap() {
            same("homes", &size_by_homes(h[0].as_f64().unwrap()), &h[1]);
        }
        for p in g["placeOf"].as_array().unwrap() {
            same("placeOf", &place_of(p[0].as_str().unwrap()), &p[1]);
        }
    }

    // worldCode.test.ts "land sizes".
    #[test]
    fn a_town_and_its_villages_get_the_smallest_land_they_fit_on() {
        use LandSize::*;
        use TownSize::*;
        assert_eq!(size_for(Hamlet, Villages::None), Small);
        assert_eq!(size_for(Village, Villages::None), Small);
        assert_eq!(size_for(City, Villages::None), Medium);
        assert_eq!(size_for(Town, Villages::Few), Medium);
        assert_eq!(size_for(City, Villages::Few), Medium);
        assert_eq!(size_for(Hamlet, Villages::Few), Medium);
        assert_eq!(size_for(Hamlet, Villages::Many), Large);
        assert_eq!(size_for(City, Villages::Many), Large);
    }

    #[test]
    fn a_land_too_small_for_the_town_and_villages_chosen() {
        use LandSize::*;
        use TownSize::*;
        assert!(!town_fits(Small, Town, Villages::None));
        assert!(!town_fits(Medium, Hamlet, Villages::Many));
        assert!(!town_fits(Small, Hamlet, Villages::Few));
        assert!(town_fits(Medium, City, Villages::Few));
        assert!(town_fits(Large, City, Villages::Many));
        assert!(town_fits(Large, Hamlet, Villages::None));
    }

    #[test]
    fn words_and_kinds() {
        assert_eq!(no_triples("Gullllcove"), "Gulllcove");
        assert_eq!(no_triples("Gulllcove"), "Gullcove");
        assert!(has_word("A hamlet that hears", "hamlet"));
        assert!(!has_word("Townsend", "town"));
        assert_eq!(size_by_homes(79.0), TownSize::Hamlet);
        assert_eq!(size_by_homes(200.0), TownSize::City);
        assert_eq!(place_of("dense"), WorldKind::Country);
        assert_eq!(place_of("heath"), WorldKind::Heath);
        assert_eq!(place_of("moon"), WorldKind::Country);
    }
}
