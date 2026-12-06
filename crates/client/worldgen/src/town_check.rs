//! What is wrong with a town, read from (the part the checks read of) its town file: a port of
//! web/src/game/townCheck.ts. `town_problems` lists them: `hard` (a town the sim may not run well, or at all), `soft`
//! (worth knowing: a career with nowhere to work in the main town). See the TS's note for every check.
// (`!(a <= b)` as the TS writes it: true where `a` is NaN.)
#![allow(clippy::neg_cmp_op_on_partial_ord)]

use std::collections::{BTreeSet, HashMap};
use std::f64::consts::PI;

use client_base::js;
use client_base::pmath;
use client_base::protocol_town::{
    CarPark, ParkingBay, RoadEnd, RoadKind, RoadPlan, TownPlace, ZoneKind,
};
use client_base::road_kinds::{kind_info, oneway_of};

use crate::centre::centre_density;
use crate::country_router::COUNTRY_TURN;
use crate::footprints::{fill_poly, overlaps};
use crate::land_masks::unrle;
use crate::macro_::AREA_APART;
use crate::motorway::BEND_RADIUS;
use crate::oneway::{CutOffAsk, one_way_cut};
use crate::open_draft::CentreOutline;
use crate::people::NEIGHBOUR_CAP;
use crate::roads::{
    COURT, Pt, RoadIndex, inside, lengths, nearest, point_at, road_ends, road_mask, sharpest_turn,
    side_by_side,
};
use crate::town::{BIG_COURTS, COURTS, turner};
use crate::world::Expected;

/// A rectangle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Box4 {
    pub x: f64,
    pub z: f64,
    pub w: f64,
    pub d: f64,
}

/// A lot as the checks read it: its rectangle, whether it is public, its area and its kind (`PlotKind`'s word, or
/// `flat`).
#[derive(Clone, Debug, PartialEq)]
pub struct CheckedPlot {
    pub x: f64,
    pub z: f64,
    pub w: f64,
    pub d: f64,
    pub public: bool,
    pub area: Option<f64>,
    pub kind: Option<String>,
}

impl CheckedPlot {
    fn rect(&self) -> Box4 {
        Box4 {
            x: self.x,
            z: self.z,
            w: self.w,
            d: self.d,
        }
    }
}

/// An area as the checks read it.
#[derive(Clone, Debug, PartialEq)]
pub struct CheckedArea {
    pub name: String,
    pub x: f64,
    pub z: f64,
    pub w: f64,
    pub d: f64,
}

/// A town file's `meta` as the checks read it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CheckedMeta {
    pub roads: Option<Vec<RoadPlan>>,
    pub paths: Option<Vec<Box4>>,
    pub facing: Option<Vec<f64>>,
    pub zones: Option<Vec<(ZoneKind, Vec<Pt>)>>,
    pub greens: Option<Vec<Vec<Pt>>>,
    pub places: Option<Vec<TownPlace>>,
    pub centre: Option<Vec<CentreOutline>>,
    /// The named places' lots' looks, by plot: which plots are a named place's (their keys).
    pub lot_looks: Option<Vec<usize>>,
}

/// A town file as the checks read it (`assembleTown`'s JSON; only what they look at). `land_wet`: whether the land
/// itself is under water at (x, z) (a step 2 draft's).
pub struct CheckedTown<'a> {
    pub width: f64,
    pub depth: f64,
    pub plots: Vec<CheckedPlot>,
    /// Every wall, every storey's.
    pub walls: Vec<[f64; 4]>,
    pub exits: Vec<Pt>,
    /// Each resident's household.
    pub sims: Vec<f64>,
    /// Each household: whether it is the player's.
    pub households: Vec<bool>,
    pub roads: Option<Vec<RoadPlan>>,
    pub areas: Option<Vec<CheckedArea>>,
    pub water: Option<Vec<f64>>,
    pub land_wet: Option<Box<dyn Fn(f64, f64) -> bool + 'a>>,
    pub meta: CheckedMeta,
    pub parking: Option<Vec<ParkingBay>>,
    pub car_parks: Option<Vec<CarPark>>,
}

/// What `town_problems` found.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Problems {
    pub hard: Vec<String>,
    pub soft: Vec<String>,
}

/// How far a point is from a rectangle (0 inside it).
fn off_rect(r: &Box4, x: f64, z: f64) -> f64 {
    pmath::hypot(
        (r.x - x).max(0.0).max(x - r.x - r.w),
        (r.z - z).max(0.0).max(z - r.z - r.d),
    )
}

fn area_box(a: &CheckedArea) -> Box4 {
    Box4 {
        x: a.x,
        z: a.z,
        w: a.w,
        d: a.d,
    }
}

/// A square holds something if this much of it does (m²).
const HOLDS: f64 = 200.0;
/// The longest deck a bridge has over the water, a causeway (a road out of the world) (m).
const SPAN: f64 = 45.0;
/// A deck the player drew may be this long (m: `bridges.ts` `DRAWN_SPAN`).
const DRAWN_SPAN: f64 = 70.0;
const CAUSEWAY: f64 = 140.0;
/// A bridge's deck turns no further than this (radians) end to end; a motorway's bends with it.
const DECK_TURN: f64 = 0.05;

fn n(v: f64) -> String {
    js::number_to_string(v)
}

/// A road's kind as the TS writes it (`street` by default).
pub(crate) fn road_kind_name(k: RoadKind) -> &'static str {
    match k {
        RoadKind::Street => "street",
        RoadKind::Lane => "lane",
        RoadKind::Country => "country",
        RoadKind::Trail => "trail",
        RoadKind::Avenue => "avenue",
        RoadKind::Motorway => "motorway",
        RoadKind::Ramp => "ramp",
    }
}

fn kind_word(r: &RoadPlan) -> &'static str {
    road_kind_name(r.kind.unwrap_or(RoadKind::Street))
}

/// A place's kind as the TS writes it.
fn place_kind_name(k: client_base::protocol_town::PlaceKind) -> String {
    serde_json::to_value(k)
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_default()
}

fn name_or(r: &RoadPlan, i: usize) -> String {
    r.name.clone().unwrap_or_else(|| n(i as f64))
}

/// How filled a big world is: the share of its land (less the water) built and farmed, the share of its 100 m squares
/// with nothing in them (with `meadow`, a heath's meadows count).
pub fn fill_of(town: &CheckedTown, meadow: bool) -> (f64, f64) {
    let (w, d) = (town.width, town.depth);
    let c = 2.0;
    let (gw, gd) = ((w / c).ceil() as usize, (d / c).ceil() as usize);
    let mut built = vec![0u8; gw * gd];
    let mut some = vec![0u8; gw * gd];
    let mut wet = vec![0u8; gw * gd];
    let boxed = |mask: &mut Vec<u8>, r: &Box4| {
        let mut z = (r.z / c).floor().max(0.0);
        while z < (gd as f64).min(((r.z + r.d) / c).ceil()) {
            let mut x = (r.x / c).floor().max(0.0);
            while x < (gw as f64).min(((r.x + r.w) / c).ceil()) {
                mask[z as usize * gw + x as usize] = 1;
                x += 1.0;
            }
            z += 1.0;
        }
    };
    let poly = |mask: &mut Vec<u8>, ring: &[Pt]| {
        for z in 0..gd {
            let zc = (z as f64 + 0.5) * c;
            let mut xs: Vec<f64> = Vec::new();
            let mut j = ring.len().wrapping_sub(1);
            for i in 0..ring.len() {
                let ([xi, zi], [xj, zj]) = (ring[i], ring[j]);
                if (zi > zc) != (zj > zc) {
                    xs.push(((xj - xi) * (zc - zi)) / (zj - zi) + xi);
                }
                j = i;
            }
            xs.sort_by(|a, b| a.partial_cmp(b).unwrap());
            let mut k = 0;
            while k + 1 < xs.len() {
                let mut x = (xs[k] / c - 0.5).ceil().max(0.0);
                while x < (gw as f64).min((xs[k + 1] / c - 0.5).ceil()) {
                    mask[z * gw + x as usize] = 1;
                    x += 1.0;
                }
                k += 2;
            }
        }
    };
    for a in town.areas.iter().flatten() {
        boxed(&mut built, &area_box(a));
    }
    for p in &town.plots {
        boxed(&mut built, &p.rect());
        boxed(&mut some, &p.rect());
    }
    for (kind, ring) in town.meta.zones.iter().flatten() {
        if matches!(kind, ZoneKind::Fields | ZoneKind::Orchard) {
            poly(&mut built, ring);
            poly(&mut some, ring);
        } else if matches!(kind, ZoneKind::Woods | ZoneKind::Water)
            || (meadow && *kind == ZoneKind::Meadow)
        {
            poly(&mut some, ring);
        }
        if *kind == ZoneKind::Water {
            poly(&mut wet, ring);
        }
    }
    let roads = town
        .roads
        .as_ref()
        .or(town.meta.roads.as_ref())
        .map(|v| v.as_slice())
        .unwrap_or(&[]);
    let (wu, du) = (w as usize, d as usize);
    let mask = road_mask(roads, wu, du, 0.0);
    let mut z = 0;
    while z < du {
        let mut x = 0;
        while x < wu {
            if mask[z * wu + x] != 0 {
                some[(z / 2) * gw + x / 2] = 1;
            }
            x += 2;
        }
        z += 2;
    }
    let (mut filled, mut land) = (0.0f64, 0.0f64);
    for i in 0..built.len() {
        if wet[i] != 0 {
            continue;
        }
        filled += built[i] as f64;
        land += 1.0;
    }
    let (mut squares, mut empty) = (0.0, 0.0);
    let mut sz = 0.0;
    while sz < d {
        let mut sx = 0.0;
        while sx < w {
            let mut cnt = 0.0;
            let zt = (gd as f64).min((sz + 100.0) / c);
            let xt = (gw as f64).min((sx + 100.0) / c);
            let mut zz = sz / c;
            while zz < zt {
                let mut xx = sx / c;
                while xx < xt {
                    cnt += some[zz as usize * gw + xx as usize] as f64;
                    xx += 1.0;
                }
                zz += 1.0;
            }
            let cells = (zt - sz / c) * (xt - sx / c);
            squares += (cells * c * c) / 1e4;
            if cnt * c * c < HOLDS.min((cells * c * c) / 50.0) {
                empty += (cells * c * c) / 1e4;
            }
            sx += 100.0;
        }
        sz += 100.0;
    }
    (filled / land.max(1.0), empty / squares)
}

/// What one-way roads cut off: each road a car can't drive to from the way out of town and back out again, and each
/// lot along one. None without a one-way road.
fn one_way_problems(town: &CheckedTown, roads: &[RoadPlan]) -> Vec<String> {
    if !roads.iter().any(|r| oneway_of(r.kind, r.oneway) != 0) {
        return Vec::new();
    }
    let cut: BTreeSet<usize> = one_way_cut(
        roads,
        CutOffAsk {
            within: true,
            index: None,
        },
    )
    .into_iter()
    .collect();
    if cut.is_empty() {
        return Vec::new();
    }
    // (In the TS's Set order: as found.)
    let order = one_way_cut(
        roads,
        CutOffAsk {
            within: true,
            index: None,
        },
    );
    let mut seen = BTreeSet::new();
    let mut out: Vec<String> = order
        .iter()
        .filter(|r| seen.insert(**r))
        .map(|&r| {
            format!(
                "{} {} can't be driven to and back out of town (its one-way roads)",
                kind_word(&roads[r]),
                name_or(&roads[r], r)
            )
        })
        .collect();
    let cars: Vec<usize> = (0..roads.len())
        .filter(|&i| kind_info(roads[i].kind).lanes_each_way > 0.0)
        .collect();
    for (i, p) in town.plots.iter().enumerate() {
        if p.kind.as_deref() == Some("flat") {
            continue;
        }
        let f = town
            .meta
            .facing
            .as_ref()
            .and_then(|v| v.get(i))
            .copied()
            .unwrap_or(0.0) as u8;
        let (lw, ld) = if f % 2 == 1 { (p.d, p.w) } else { (p.w, p.d) };
        let [fx, fz] = turner(p.x, p.z, lw, ld, f).point([lw / 2.0, 0.0]);
        let gap = |r: usize| nearest(&roads[r].points, fx, fz, None).dist - roads[r].width / 2.0;
        let Some(&first) = cars.first() else { continue };
        let road = cars
            .iter()
            .fold(first, |best, &r| if gap(r) < gap(best) { r } else { best });
        if cut.contains(&road) {
            out.push(format!(
                "plot {i} ({}) can't be driven to and back out of town",
                p.kind.as_deref().unwrap_or("undefined")
            ));
        }
    }
    out
}

fn fixed(v: f64, d: u32) -> String {
    js::to_fixed(v, d)
}

/// What's wrong with how a town's roads join up, its areas, water, bridges, trails and names, and how filled it is
/// (`expect`). Not `generated`: a street's or a lane's dead end may reach past a court, and a deck may be `DRAWN_SPAN`.
fn open_problems(
    town: &CheckedTown,
    expect: Option<&Expected>,
    river: bool,
    index: &RoadIndex,
    roads: &[RoadPlan],
    generated: bool,
) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    // Joined as the sim joins them: an end within half the wider road's width and a metre of the other's middle.
    let mut parent: Vec<usize> = (0..roads.len()).collect();
    fn find(parent: &mut Vec<usize>, i: usize) -> usize {
        if parent[i] == i {
            return i;
        }
        let r = find(parent, parent[i]);
        parent[i] = r;
        r
    }
    let mut joins: Vec<Vec<f64>> = vec![Vec::new(); roads.len()];
    let widest = roads.iter().fold(0.0f64, |a, r| a.max(r.width));
    for (i, r) in roads.iter().enumerate() {
        for end in [r.points[0], r.points[r.points.len() - 1]] {
            for j in index.roads_near(end[0], end[1], widest.max(r.width) / 2.0 + 1.01) {
                if j == i {
                    continue;
                }
                let o = &roads[j];
                let near = nearest(&o.points, end[0], end[1], None);
                if near.dist > o.width.max(r.width) / 2.0 + 1.0 {
                    continue;
                }
                let (a, b) = (find(&mut parent, i), find(&mut parent, j));
                parent[a] = b;
                joins[j].push(near.s);
            }
        }
    }
    let mut leaves: BTreeSet<usize> = BTreeSet::new();
    for (i, r) in roads.iter().enumerate() {
        if r.ends.contains(&RoadEnd::Out) {
            let f = find(&mut parent, i);
            leaves.insert(f);
        }
    }
    for (i, r) in roads.iter().enumerate() {
        if !leaves.contains(&find(&mut parent, i)) {
            out.push(format!(
                "{} {} doesn't join a road out of town",
                kind_word(r),
                name_or(r, i)
            ));
        }
    }
    let networks: BTreeSet<usize> = (0..roads.len()).map(|i| find(&mut parent, i)).collect();
    if networks.len() > 1 {
        out.push(format!(
            "the roads are {} networks, not one",
            networks.len()
        ));
    }
    if generated {
        out.extend(one_way_problems(town, roads));
    }
    for &[x, z] in &town.exits {
        if !roads.is_empty()
            && !roads
                .iter()
                .any(|r| nearest(&r.points, x, z, None).dist <= r.width / 2.0 + 1.5)
        {
            out.push(format!(
                "the way out at {}, {} is off the roads",
                n(x),
                n(z)
            ));
        }
    }
    let areas: Vec<CheckedArea> = town.areas.clone().unwrap_or_else(|| {
        vec![CheckedArea {
            name: "the town".into(),
            x: 0.0,
            z: 0.0,
            w: town.width,
            d: town.depth,
        }]
    });
    // Courts: a few per area, none reaching more than `COURT` m past the last road it meets.
    let mut courts = vec![0usize; areas.len()];
    for (i, r) in roads.iter().enumerate() {
        if r.kind == Some(RoadKind::Trail) || (!generated && r.kind != Some(RoadKind::Country)) {
            continue;
        }
        let ls = lengths(&r.points);
        let l = ls[ls.len() - 1];
        for e in 0..2 {
            if r.ends[e] != RoadEnd::Dead {
                continue;
            }
            let a = r.area.unwrap_or(0.0) as usize;
            if a < courts.len() {
                courts[a] += 1;
            }
            let met = joins[i]
                .iter()
                .map(|&s| if e == 1 { s } else { l - s })
                .fold(0.0f64, f64::max);
            let stub = l - met;
            if stub > COURT + 0.5 {
                let name = r.name.clone().unwrap_or_else(|| format!("road {i}"));
                out.push(format!(
                    "{name} ends {} m past the last road it meets (a court reaches {} m)",
                    fixed(stub, 0),
                    n(COURT)
                ));
            }
        }
    }
    for (k, &c) in courts.iter().enumerate() {
        let most = if k == 0 { BIG_COURTS } else { COURTS };
        if c > most {
            out.push(format!("{} has {c} courts (at most {most})", areas[k].name));
        }
    }
    for (k, a) in areas.iter().enumerate() {
        let any = (0..roads.len()).any(|i| {
            roads[i].area.unwrap_or(0.0) == k as f64 && leaves.contains(&find(&mut parent, i))
        });
        if !any {
            out.push(format!("{} has no way out", a.name));
        }
    }
    // Names: every road one, none alike.
    let names: Vec<&str> = roads
        .iter()
        .map(|r| r.name.as_deref().unwrap_or(""))
        .collect();
    for (i, r) in roads.iter().enumerate() {
        match r.name.as_deref() {
            None | Some("") => out.push(format!("road {i} ({}) has no name", kind_word(r))),
            Some(name) => {
                if names.iter().position(|x| *x == name) != Some(i) {
                    out.push(format!("two roads called {name}"));
                }
            }
        }
    }
    // Nothing on the water.
    let (tw, td) = (town.width, town.depth);
    let water = town.water.as_ref().map(|w| unrle(w, (tw * td) as usize));
    let wet = |x: f64, z: f64| {
        water.as_ref().is_some_and(|m| {
            x >= 0.0
                && z >= 0.0
                && x < tw
                && z < td
                && m[(z.floor() * tw + x.floor()) as usize] == 1
        })
    };
    if water.is_some() {
        for (i, p) in town.plots.iter().enumerate() {
            let mut cnt = 0;
            let mut z = p.z;
            while z < p.z + p.d {
                let mut x = p.x;
                while x < p.x + p.w {
                    if wet(x + 0.5, z + 0.5) {
                        cnt += 1;
                    }
                    x += 1.0;
                }
                z += 1.0;
            }
            if cnt > 0 {
                out.push(format!("plot {i} has {cnt} tiles of water"));
            }
        }
        for (i, r) in roads.iter().enumerate() {
            if r.points.iter().any(|&[x, z]| wet(x, z)) {
                out.push(format!("road {} runs over water", name_or(r, i)));
            }
        }
    }
    out.extend(bridge_problems(
        town,
        roads,
        river,
        if generated { SPAN } else { DRAWN_SPAN },
    ));
    // Trails: each outdoor place at the end of one, near its area; no trail through a lot.
    let ends: Vec<Pt> = roads
        .iter()
        .flat_map(|r| [r.points[0], r.points[r.points.len() - 1]])
        .collect();
    for (i, p) in town.plots.iter().enumerate() {
        if p.kind.as_deref() != Some("countryside") {
            continue;
        }
        let gap = ends
            .iter()
            .fold(f64::INFINITY, |a, &[x, z]| a.min(off_rect(&p.rect(), x, z)));
        if gap > 6.0 {
            out.push(format!(
                "outdoor place {i} is {} m from a trail's end",
                fixed(gap, 1)
            ));
        }
        let a = &areas[p.area.unwrap_or(0.0) as usize];
        let far = off_rect(&area_box(a), p.x + p.w / 2.0, p.z + p.d / 2.0);
        if far > 150.0 {
            out.push(format!(
                "outdoor place {i} is {} m from its area",
                fixed(far, 0)
            ));
        }
    }
    for trail in roads.iter().filter(|r| r.kind == Some(RoadKind::Trail)) {
        let [ex, ez] = trail.points[trail.points.len() - 1];
        for (i, p) in town.plots.iter().enumerate() {
            if off_rect(&p.rect(), ex, ez) < 1.0 {
                continue;
            }
            if trail.points.iter().any(|&[x, z]| {
                x > p.x + 0.05 && x < p.x + p.w - 0.05 && z > p.z + 0.05 && z < p.z + p.d - 0.05
            }) {
                out.push(format!(
                    "trail {} runs through plot {i}",
                    trail.name.as_deref().unwrap_or("undefined")
                ));
            }
        }
    }
    let centres: Vec<Pt> = areas
        .iter()
        .map(|a| [a.x + a.w / 2.0, a.z + a.d / 2.0])
        .collect();
    for (i, c) in centres.iter().enumerate() {
        for (j, o) in centres.iter().enumerate() {
            let dd = pmath::hypot(c[0] - o[0], c[1] - o[1]);
            if j > i && dd < AREA_APART {
                out.push(format!(
                    "{} and {} {} m apart",
                    areas[i].name,
                    areas[j].name,
                    fixed(dd, 0)
                ));
            }
        }
    }
    // Country roads without hairpins.
    for r in roads {
        if r.kind != Some(RoadKind::Country) {
            continue;
        }
        let turn = sharpest_turn(&r.points, 20.0);
        let [x, z] = point_at(&r.points, turn.s, &lengths(&r.points)).p;
        let deg = |a: f64| fixed((a * 180.0) / PI, 0);
        if turn.angle > COUNTRY_TURN + 1e-3 {
            out.push(format!(
                "country road {} turns {}° over 40 m at {}, {} ({}° at most)",
                r.name.as_deref().unwrap_or("undefined"),
                deg(turn.angle),
                fixed(x, 0),
                fixed(z, 0),
                deg(COUNTRY_TURN)
            ));
        }
    }
    let pc = |v: f64| format!("{}%", fixed(v * 100.0, 0));
    if let Some(e) = expect {
        if e.built > 0.0 || e.empty.is_some() {
            let (built, empty) = fill_of(town, e.meadow);
            if built < e.built {
                out.push(format!(
                    "{} of the land built and farmed ({} or more wanted)",
                    pc(built),
                    pc(e.built)
                ));
            }
            if let Some(most) = e.empty
                && empty > most
            {
                out.push(format!(
                    "{} of its 100 m squares hold nothing ({} at most)",
                    pc(empty),
                    pc(most)
                ));
            }
        }
        // Spread over the whole world: each quarter of it an area's middle, or a farmstead or cottage out in the country.
        let in_area = |p: &CheckedPlot| {
            areas
                .iter()
                .any(|a| off_rect(&area_box(a), p.x + p.w / 2.0, p.z + p.d / 2.0) == 0.0)
        };
        let country: Vec<Pt> = town
            .plots
            .iter()
            .filter(|p| matches!(p.kind.as_deref(), Some("home") | Some("farm")) && !in_area(p))
            .map(|p| [p.x + p.w / 2.0, p.z + p.d / 2.0])
            .collect();
        let quarter = |[x, z]: Pt| {
            (if x < town.width / 2.0 { 0 } else { 1 }) + (if z < town.depth / 2.0 { 0 } else { 2 })
        };
        let mut held: Vec<usize> = Vec::new();
        for p in centres.iter().chain(&country) {
            let q = quarter(*p);
            if !held.contains(&q) {
                held.push(q);
            }
        }
        if (held.len() as f64) < e.quarters {
            let words = ["north-west", "north-east", "south-west", "south-east"];
            let list: Vec<&str> = held.iter().map(|&q| words[q]).collect();
            out.push(format!(
                "only the {} quarters have an area, farmstead or cottage ({} wanted)",
                list.join(", "),
                n(e.quarters)
            ));
        }
    }
    for (k, a) in areas.iter().enumerate() {
        let lots = town
            .plots
            .iter()
            .filter(|p| {
                p.area.unwrap_or(0.0) == k as f64 && p.kind.as_deref() != Some("countryside")
            })
            .count();
        if k > 0 && lots < 4 {
            out.push(format!("hamlet {} has {lots} lots", a.name));
        }
    }
    let homes = town
        .plots
        .iter()
        .filter(|p| matches!(p.kind.as_deref(), Some("home") | Some("farm")))
        .count();
    if let Some(e) = expect
        && (homes as f64) < e.homes
    {
        out.push(format!("{homes} homes ({} or more wanted)", n(e.homes)));
    }
    // Neighbours within the cap (the player's household aside).
    let player = town
        .households
        .iter()
        .position(|&p| p)
        .map_or(-1.0, |i| i as f64);
    let neighbours = town.sims.iter().filter(|&&h| h != player).count();
    if neighbours as f64 > NEIGHBOUR_CAP {
        out.push(format!(
            "{neighbours} neighbours (the cap is {})",
            n(NEIGHBOUR_CAP)
        ));
    }
    out
}

/// Which way a polyline heads at arc length `s` (radians).
fn heading_at(pts: &[Pt], s: f64, ls: &[f64]) -> f64 {
    let t = point_at(pts, s, ls).t;
    pmath::atan2(t[1], t[0])
}

/// What's wrong with a world's bridges and causeways (see the TS's `bridgeProblems`).
fn bridge_problems(town: &CheckedTown, roads: &[RoadPlan], river: bool, span: f64) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let water: Vec<&Vec<Pt>> = town
        .meta
        .zones
        .iter()
        .flatten()
        .filter(|(k, _)| *k == ZoneKind::Water)
        .map(|(_, p)| p)
        .collect();
    let wet = |x: f64, z: f64| {
        water
            .iter()
            .any(|poly| inside(poly, x.floor() + 0.5, z.floor() + 0.5))
    };
    for (i, r) in roads.iter().enumerate() {
        let name = r.name.clone().unwrap_or_else(|| format!("road {i}"));
        let ls = lengths(&r.points);
        let total = ls[ls.len() - 1];
        let Some(bridge) = r.bridge else {
            if let Some(at) = r.points.iter().find(|&&[x, z]| wet(x, z)) {
                out.push(format!(
                    "{name} runs over the water at {}, {} with no bridge",
                    fixed(at[0], 0),
                    fixed(at[1], 0)
                ));
            }
            continue;
        };
        let mut decks = vec![bridge];
        if r.kind == Some(RoadKind::Motorway) {
            decks.extend(r.bridges.iter().flatten().copied());
        }
        if let Some(bad) = decks
            .iter()
            .find(|&&[s0, s1]| !(s0 >= 0.0 && s1 > s0 && s1 <= total + 0.01))
        {
            out.push(format!(
                "{name}'s deck runs {} to {} m along it ({} m long)",
                n(bad[0]),
                n(bad[1]),
                fixed(total, 0)
            ));
            continue;
        }
        let off = r.points.iter().enumerate().position(|(k, &[x, z])| {
            wet(x, z) && decks.iter().all(|&[s0, s1]| ls[k] < s0 || ls[k] > s1)
        });
        if let Some(off) = off {
            out.push(format!(
                "{name} runs over the water off its deck at {}, {}",
                fixed(r.points[off][0], 0),
                fixed(r.points[off][1], 0)
            ));
        }
        for &[s0, s1] in &decks {
            let over = r.points.iter().enumerate().any(|(k, &[x, z])| {
                ls[k] >= s0
                    && ls[k] <= s1
                    && (wet(x, z) || town.land_wet.as_ref().is_some_and(|f| f(x, z)))
            });
            if !over {
                out.push(format!("{name}'s deck is over no water"));
            }
            let most = if r.ends.contains(&RoadEnd::Out) {
                CAUSEWAY
            } else {
                span
            };
            if s1 - s0 > most {
                out.push(format!(
                    "{name}'s deck is {} m long ({} m at most)",
                    fixed(s1 - s0, 0),
                    n(most)
                ));
            }
            let turn = (heading_at(&r.points, s1, &ls) - heading_at(&r.points, s0, &ls)).abs();
            let bends = DECK_TURN
                + if r.kind == Some(RoadKind::Motorway) {
                    (s1 - s0) / BEND_RADIUS
                } else {
                    0.0
                };
            if turn.min(2.0 * PI - turn) > bends {
                out.push(format!(
                    "{name}'s deck turns {}°",
                    fixed((turn * 180.0) / PI, 0)
                ));
            }
        }
    }
    if river
        && !roads
            .iter()
            .any(|r| r.bridge.is_some() && !r.ends.contains(&RoadEnd::Out))
    {
        out.push("a river with no bridge over it".into());
    }
    out
}

/// The places' kinds.
const PLACE_KINDS: [&str; 10] = [
    "shop",
    "cafe",
    "restaurant",
    "office",
    "school",
    "church",
    "park",
    "outdoor",
    "workshop",
    "farm",
];
/// The lots that have a door to the street.
const DOORED: [&str; 4] = ["home", "farm", "shop", "flats"];

/// A rectangle's corners.
fn corners(r: &CheckedPlot) -> Vec<Pt> {
    vec![
        [r.x, r.z],
        [r.x + r.w, r.z],
        [r.x + r.w, r.z + r.d],
        [r.x, r.z + r.d],
    ]
}

/// The ground storey's walls' box inside each of `plots` (sim-core `house_bounds`): None for none.
fn built_on(walls: &[[f64; 4]], plots: &[CheckedPlot], depth: f64) -> Vec<Option<Box4>> {
    let mut cells: HashMap<i64, Vec<[f64; 4]>> = HashMap::new();
    for w in walls {
        if w[1].max(w[3]) > depth {
            continue;
        }
        let k =
            (w[0].min(w[2]) / 16.0).floor() as i64 * 65536 + (w[1].min(w[3]) / 16.0).floor() as i64;
        cells.entry(k).or_default().push(*w);
    }
    plots
        .iter()
        .map(|r| {
            let mut b: Option<[f64; 4]> = None;
            let mut cx = (r.x / 16.0).floor() as i64;
            while cx <= ((r.x + r.w) / 16.0).floor() as i64 {
                let mut cz = (r.z / 16.0).floor() as i64;
                while cz <= ((r.z + r.d) / 16.0).floor() as i64 {
                    for &[x0, z0, x1, z1] in cells
                        .get(&(cx * 65536 + cz))
                        .map_or(&[][..], |v| v.as_slice())
                    {
                        if x0.min(x1) < r.x
                            || x0.max(x1) > r.x + r.w
                            || z0.min(z1) < r.z
                            || z0.max(z1) > r.z + r.d
                        {
                            continue;
                        }
                        let w = [x0.min(x1), z0.min(z1), x0.max(x1), z0.max(z1)];
                        b = Some(match b {
                            Some(o) => [
                                o[0].min(w[0]),
                                o[1].min(w[1]),
                                o[2].max(w[2]),
                                o[3].max(w[3]),
                            ],
                            None => w,
                        });
                    }
                    cz += 1;
                }
                cx += 1;
            }
            b.map(|b| Box4 {
                x: b[0],
                z: b[1],
                w: b[2] - b[0],
                d: b[3] - b[1],
            })
        })
        .collect()
}

/// How built over a main town's centre is against the rest of its box (`centre.ts` `centreDensity`); None: no centre.
pub fn centre_built(town: &CheckedTown) -> Option<(f64, f64)> {
    let centre = town.meta.centre.as_ref()?.iter().find(|c| c.area == 0.0)?;
    let b = town.areas.as_ref()?.first()?;
    if centre.poly.len() < 3 {
        return None;
    }
    let (w, d) = (town.width as usize, town.depth as usize);
    let roads: Vec<RoadPlan> = town
        .meta
        .roads
        .iter()
        .flatten()
        .filter(|r| r.kind != Some(RoadKind::Trail))
        .cloned()
        .collect();
    let mut taken = road_mask(&roads, w, d, 0.0);
    if let Some(water) = town.water.as_ref().map(|wt| unrle(wt, w * d)) {
        for i in 0..taken.len() {
            if water[i] != 0 {
                taken[i] = 1;
            }
        }
    }
    for g in town.meta.greens.iter().flatten() {
        fill_poly(g, w, d, &mut |i| taken[i] = 1);
    }
    // (Its square kept open, as a green is: never built on.)
    if let Some(square) = &centre.square {
        fill_poly(square, w, d, &mut |i| taken[i] = 1);
    }
    let placed: Vec<usize> = town
        .meta
        .lot_looks
        .iter()
        .flatten()
        .copied()
        .filter(|&i| {
            matches!(
                town.plots.get(i).and_then(|p| p.kind.as_deref()),
                Some("shop") | Some("flats")
            )
        })
        .collect();
    for (i, p) in town.plots.iter().enumerate() {
        if p.kind.as_deref() == Some("flat") || placed.contains(&i) {
            continue;
        }
        fill_poly(&corners(p), w, d, &mut |k| taken[k] = 1);
    }
    let polys: Vec<Vec<Pt>> = placed.iter().map(|&i| corners(&town.plots[i])).collect();
    let bx = crate::town_types::Rect {
        x: b.x,
        z: b.z,
        w: b.w,
        d: b.d,
        look: None,
    };
    let dd = centre_density(w, d, &taken, &bx, &centre.poly, &polys);
    Some((dd.centre, dd.rest))
}

/// The living town's world data (see the TS's `livingProblems`).
fn living_problems(
    town: &CheckedTown,
    careers: &[String],
    expect: Option<&Expected>,
    soft: &mut Vec<String>,
    index: &RoadIndex,
    generated: bool,
) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let Some(places) = town.meta.places.as_ref() else {
        return vec!["no places".into()];
    };
    let areas = town.areas.as_deref().unwrap_or(&[]);
    // Every lot with a door reached from a road: a path out of its front onto one.
    let paths = town.meta.paths.as_deref().unwrap_or(&[]);
    let mut path_cells: HashMap<i64, Vec<usize>> = HashMap::new();
    for (k, r) in paths.iter().enumerate() {
        let mut cx = (r.x / 16.0).floor() as i64;
        while cx <= ((r.x + r.w) / 16.0).floor() as i64 {
            let mut cz = (r.z / 16.0).floor() as i64;
            while cz <= ((r.z + r.d) / 16.0).floor() as i64 {
                path_cells.entry(cx * 65536 + cz).or_default().push(k);
                cz += 1;
            }
            cx += 1;
        }
    }
    let built = built_on(&town.walls, &town.plots, town.depth);
    for (i, p) in town.plots.iter().enumerate() {
        if !DOORED.contains(&p.kind.as_deref().unwrap_or("")) || built[i].is_none() {
            continue;
        }
        let mut near: BTreeSet<usize> = BTreeSet::new();
        let mut cx = ((p.x - 2.0) / 16.0).floor() as i64;
        while cx <= ((p.x + p.w + 2.0) / 16.0).floor() as i64 {
            let mut cz = ((p.z - 2.0) / 16.0).floor() as i64;
            while cz <= ((p.z + p.d + 2.0) / 16.0).floor() as i64 {
                for &k in path_cells
                    .get(&(cx * 65536 + cz))
                    .map_or(&[][..], |v| v.as_slice())
                {
                    near.insert(k);
                }
                cz += 1;
            }
            cx += 1;
        }
        let reaches = near.iter().map(|&k| &paths[k]).any(|r| {
            if !(off_rect(&p.rect(), r.x + r.w / 2.0, r.z + r.d / 2.0) > 0.0
                && r.x <= p.x + p.w
                && r.x + r.w >= p.x
                && r.z <= p.z + p.d
                && r.z + r.d >= p.z)
            {
                return false;
            }
            let mut z = r.z.floor();
            while z < (r.z + r.d).ceil() {
                let mut x = r.x.floor();
                while x < (r.x + r.w).ceil() {
                    if index.on_road(x + 0.5, z + 0.5, 0.0, None) {
                        return true;
                    }
                    x += 1.0;
                }
                z += 1.0;
            }
            false
        });
        if !reaches {
            out.push(format!(
                "plot {i} ({}) has no way to a road",
                p.kind.as_deref().unwrap_or("undefined")
            ));
        }
    }
    // Parking: each bay inside its car park, each car park on no lot, no road and no water.
    let (w, d) = (town.width, town.depth);
    let water = town.water.as_ref().map(|wt| unrle(wt, (w * d) as usize));
    let parks = town.car_parks.as_deref().unwrap_or(&[]);
    for (k, b) in town.parking.iter().flatten().enumerate() {
        if b.park.is_none() && !generated {
            continue;
        }
        match b.park.and_then(|p| parks.get(p as usize)) {
            None => out.push(format!("parking bay {k} is in no car park")),
            Some(park) => {
                if !inside(&park.poly, b.x, b.z) {
                    out.push(format!("parking bay {k} is outside its car park"));
                }
            }
        }
    }
    if generated && let Some(parking) = town.parking.as_ref() {
        for (k, a) in areas.iter().enumerate() {
            if !parking.iter().any(|b| b.area == k as f64) {
                out.push(format!("{} has no parking bay", a.name));
            }
        }
    }
    for (k, c) in parks.iter().enumerate() {
        for (j, p) in town.plots.iter().enumerate() {
            if p.kind.as_deref() != Some("flat") && overlaps(&c.poly, &corners(p), 0.0) {
                out.push(format!("car park {k} is on plot {j}"));
            }
        }
        let len = c.poly.len() as f64;
        let mid = c
            .poly
            .iter()
            .fold([0.0, 0.0], |m, q| [m[0] + q[0] / len, m[1] + q[1] / len]);
        if index.on_road(mid[0], mid[1], 0.0, None) {
            out.push(format!("car park {k} is on a road"));
        }
        if water.as_ref().is_some_and(|m| {
            m.get((mid[1].floor() * w + mid[0].floor()) as usize)
                .is_some_and(|&v| v != 0)
        }) {
            out.push(format!("car park {k} is on the water"));
        }
    }
    // The centre: the main town's, its open land built over more densely than the rest of its box's.
    let centre = town
        .meta
        .centre
        .as_ref()
        .and_then(|cs| cs.iter().find(|c| c.area == 0.0));
    if generated {
        match centre {
            Some(c) if c.poly.len() >= 3 => {
                if let Some((c, rest)) = centre_built(town)
                    && c <= rest
                {
                    out.push(format!(
                        "the centre's open land is {}% built over, the rest of the main town's {}% (the centre the densest)",
                        fixed(c * 100.0, 0),
                        fixed(rest * 100.0, 0)
                    ));
                }
            }
            _ => out.push("the main town has no centre".into()),
        }
    }
    // Places: every public lot one, named once, open within the day, careers that are.
    for (i, p) in town.plots.iter().enumerate() {
        if !p.public {
            continue;
        }
        let cnt = places.iter().filter(|q| q.plot == i as f64).count();
        if cnt != 1 {
            out.push(format!(
                "plot {i} ({}) has {cnt} places",
                p.kind.as_deref().unwrap_or("undefined")
            ));
        }
    }
    let mut names: Vec<&str> = Vec::new();
    for (i, p) in places.iter().enumerate() {
        let kind_s = place_kind_name(p.kind);
        let kind = kind_s.as_str();
        if p.name.is_empty() {
            out.push(format!("place {i} has no name"));
        } else if names.contains(&p.name.as_str()) {
            out.push(format!("two places called {}", p.name));
        }
        names.push(&p.name);
        if !PLACE_KINDS.contains(&kind) {
            out.push(format!("place {} is a {kind}", p.name));
        }
        if let Some(h) = &p.hours
            && !(h.open >= 0.0
                && h.open < h.close
                && h.close <= 1440.0
                && h.days > 0.0
                && h.days < 128.0)
        {
            out.push(format!("place {} is open {}", p.name, js::stringify(h)));
        }
        if p.hours.is_none() && kind != "park" && kind != "outdoor" {
            out.push(format!("place {} ({kind}) has no hours", p.name));
        }
        for wk in p.work.iter().flatten() {
            if !careers.contains(wk) {
                out.push(format!("place {}'s workers are {wk}, no career", p.name));
            }
        }
        if p.area.fract() != 0.0 || p.area < 0.0 || p.area >= (areas.len().max(1)) as f64 {
            out.push(format!("place {} is in area {}", p.name, n(p.area)));
        }
    }
    if expect.is_some_and(|e| e.careers) {
        for c in careers {
            if !places
                .iter()
                .any(|p| p.area == 0.0 && p.work.as_ref().is_some_and(|w| w.contains(c)))
            {
                soft.push(format!("no place in the main town where {c} workers work"));
            }
        }
    }
    out
}

/// How long a country road may run alongside another road a few metres off (m).
const SIDE_BY_SIDE: f64 = 60.0;

fn layout_problems(
    town: &CheckedTown,
    expect: Option<&Expected>,
    river: bool,
    index: &RoadIndex,
    all_roads: &[RoadPlan],
    generated: bool,
) -> Vec<String> {
    let mut out = open_problems(town, expect, river, index, all_roads, generated);
    let meta_roads = town.meta.roads.as_deref().unwrap_or(&[]);
    // (Trails are on foot, between the lots.)
    let ways: Vec<usize> = (0..meta_roads.len())
        .filter(|&i| meta_roads[i].kind != Some(RoadKind::Trail))
        .collect();
    let roads: Vec<RoadPlan> = ways.iter().map(|&i| meta_roads[i].clone()).collect();
    let (w, d) = (town.width as usize, town.depth as usize);
    let mask = road_mask(&roads, w, d, 0.0);
    // (The roads near a lot's front, found through the index when it is of the same roads.)
    let same = all_roads == meta_roads;
    let widest = roads.iter().fold(0.0f64, |a, r| a.max(r.width));
    for (i, p) in town.plots.iter().enumerate() {
        if p.kind.as_deref() == Some("flat") {
            continue;
        }
        if p.x < 0.0 || p.z < 0.0 || p.x + p.w > town.width || p.z + p.d > town.depth {
            out.push(format!("plot {i} off the town"));
        }
        for (j, q) in town.plots.iter().enumerate() {
            if j > i
                && q.kind.as_deref() != Some("flat")
                && p.x < q.x + q.w
                && q.x < p.x + p.w
                && p.z < q.z + q.d
                && q.z < p.z + p.d
            {
                out.push(format!("plots {i} and {j} overlap"));
            }
        }
        let mut on_road = false;
        let mut z = p.z;
        while z < p.z + p.d && !on_road {
            let mut x = p.x;
            while x < p.x + p.w && !on_road {
                let k = z * town.width + x;
                on_road = k >= 0.0
                    && mask.get(k as usize) == Some(&1)
                    && roads
                        .iter()
                        .any(|r| nearest(&r.points, x + 0.5, z + 0.5, None).dist < r.width / 2.0);
                x += 1.0;
            }
            z += 1.0;
        }
        if on_road {
            out.push(format!("plot {i} on a road"));
        }
        // The middle of its front, by a road.
        let f = town
            .meta
            .facing
            .as_ref()
            .and_then(|v| v.get(i))
            .copied()
            .unwrap_or(0.0) as u8;
        let (lw, ld) = if f % 2 == 1 { (p.d, p.w) } else { (p.w, p.d) };
        let [fx, fz] = turner(p.x, p.z, lw, ld, f).point([lw / 2.0, 0.0]);
        let gap_of = |list: &mut dyn Iterator<Item = &RoadPlan>| {
            list.fold(f64::INFINITY, |a, r| {
                a.min(nearest(&r.points, fx, fz, None).dist - r.width / 2.0)
            })
        };
        let mut gap = if same {
            let near = index.roads_near(fx, fz, 13.0 + widest / 2.0 + 0.01);
            gap_of(
                &mut near
                    .into_iter()
                    .filter_map(|i| ways.iter().position(|&q| q == i).map(|k| &roads[k])),
            )
        } else {
            f64::INFINITY
        };
        if !(gap <= 13.0) {
            gap = gap_of(&mut roads.iter());
        }
        // (A park may stand in the middle of a green.)
        if !roads.is_empty() && gap > 13.0 && !p.public {
            out.push(format!("plot {i} {} m from its road", fixed(gap, 1)));
        }
    }
    for s in side_by_side(meta_roads, SIDE_BY_SIDE, Some(RoadKind::Country), 0.1) {
        out.push(format!(
            "{} runs alongside {} a few metres off for {} m by {}, {}",
            meta_roads[s.a].name.as_deref().unwrap_or("undefined"),
            meta_roads[s.b].name.as_deref().unwrap_or("undefined"),
            n(s.length),
            n(js::round(s.at[0])),
            n(js::round(s.at[1]))
        ));
    }
    for &[x, z] in &town.exits {
        if x.min(z).min(town.width - x).min(town.depth - z) > 1.0 {
            out.push(format!(
                "a way out of town at {}, {}, not on its edge",
                n(x),
                n(z)
            ));
        }
    }
    if town.exits.is_empty() {
        out.push("no way out of town".into());
    }
    // (The motorway's ends aside.)
    let motorways: Vec<RoadPlan> = meta_roads
        .iter()
        .filter(|r| r.kind == Some(RoadKind::Motorway))
        .cloned()
        .collect();
    let exits = town.exits.len() as f64 - road_ends(&motorways).len() as f64;
    if let Some([lo, hi]) = expect.and_then(|e| e.exits)
        && (exits < lo || exits > hi)
    {
        out.push(format!(
            "{} ways out of the world ({} to {} wanted)",
            n(exits),
            n(lo),
            n(hi)
        ));
    }
    out
}

/// What is wrong with `town` (see the module's note): `river`, a river world's (it wants a bridge); `careers`, the
/// careers a resident may hold; `generated` false: not the checks of how the generator fills a town.
pub fn town_problems(
    town: &CheckedTown,
    expect: Option<&Expected>,
    river: bool,
    careers: &[String],
    generated: bool,
) -> Problems {
    let mut soft = Vec::new();
    let roads: &[RoadPlan] = town
        .roads
        .as_deref()
        .or(town.meta.roads.as_deref())
        .unwrap_or(&[]);
    let index = RoadIndex::new(roads);
    let mut hard = layout_problems(town, expect, river, &index, roads, generated);
    hard.extend(living_problems(
        town, careers, expect, &mut soft, &index, generated,
    ));
    Problems { hard, soft }
}
