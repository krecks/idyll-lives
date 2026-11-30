//! Step 2's village edits: a port of web/src/game/edit/villages.ts. A village placed by hand (a hamlet of the place's
//! own kind, laid as the generator lays one), moved, or removed with everything in it. See the TS's note.

use std::collections::{BTreeMap, BTreeSet};
use std::f64::consts::PI;

use client_base::content_index::Content;
use client_base::js;
use client_base::pmath;
use client_base::protocol_town::{RoadEnd, RoadKind, RoadPlan, TownArea, TownAreaKind, ZoneKind};

use super::ground::{entries_of, open_without_bays, town_ground, whole_parks, without_bays};
use super::lots::{removal_refused, remove_lots, renumber, with_lot_place};
use super::{Edited, Made, Names, names_in, off_rect, r2, rect, spec_for, stream};
use crate::bridges::{
    BRIDGE_IN, DECK_PAST, DRAWN_SPAN, WaterWay, cross_water, wet_spans, without_deck,
};
use crate::country_router::{
    CountryRouter, Made as RouteMade, Onward, Port, ROAD_WIDTH, RouterSpec, TRIES, Way, along,
    clear_of_boxes, way_in,
};
use crate::land::height_at;
use crate::land_edit::{deck_tiles, wet_tiles};
use crate::land_masks::{rle, unrle};
use crate::land_pieces::{bridge_sites, dry_pieces};
use crate::macro_::{
    AREA_APART, AreaPlan, HamletSite, Laying, cells8, hamlet_fits, hamlet_lots, hamlet_of,
    meets_of, parking_for, put_hamlet,
};
use crate::open_draft::{GentlePlane, OpenWorldDraft};
use crate::parking::{Drives, PARK_BEND, bay_rect, car_park_rect, drive_lines, verge_parking};
use crate::roads::{
    COURT, Pt, RoadIndex, dist, end_dir, evenly, left_of, lengths, nearest, point_at, tangent,
};
use crate::town::{LotPlacer, frontage_of};
use crate::town_types::{
    NeighbourhoodDraft, PlotSlot, Rect, SlotKind, Templates, bounds_of, plot_rect,
};
use crate::world::street_names;

/// Where a village is placed (its box's middle, m), whether its shape is turned across, and the seed it is drawn from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VillageAt {
    pub x: f64,
    pub z: f64,
    pub swap: bool,
    pub seed: f64,
}

/// What removing a village takes: how many of its own roads and of the country roads that led to it, the lots (indices
/// in the draft it is asked of), how many parking bays.
#[derive(Clone, Debug, PartialEq)]
pub struct VillageGoes {
    pub roads: usize,
    pub others: usize,
    pub lots: Vec<usize>,
    pub parking: usize,
}

// ---- the generator's measures ------------------------------------------------------------------

const EDGE: f64 = 50.0;
const BOX_GAP: f64 = 24.0;
/// Nothing already standing within this of a village's box (m).
const WAY: f64 = 8.0;
const AHEAD: f64 = PI / 3.0;
const ASIDE: f64 = 30.0;
const STEEP_FAULT: f64 = 1000.0;
/// A dead end left of an old country road reaches this far past its last lot (m).
const STUB_PAST: f64 = 10.0;
/// The fewest lots a hamlet has.
const FEWEST_LOTS: usize = 4;
const BRIDGE_TRIES: usize = 12;
const BRIDGE_REACH: f64 = 12.0;

fn middle_of(r: &Rect) -> Pt {
    [r.x + r.w / 2.0, r.z + r.d / 2.0]
}
fn rect_of(a: &TownArea) -> Rect {
    rect(a.x, a.z, a.w, a.d)
}
fn meets(a: &Rect, b: &Rect) -> bool {
    a.x < b.x + b.w && b.x < a.x + a.w && a.z < b.z + b.d && b.z < a.z + a.d
}
fn grow(r: &Rect, by: f64) -> Rect {
    rect(r.x - by, r.z - by, r.w + 2.0 * by, r.d + 2.0 * by)
}
fn inside_rect(r: &Rect, [x, z]: Pt) -> bool {
    x >= r.x && x <= r.x + r.w && z >= r.z && z <= r.z + r.d
}
fn first(r: &RoadPlan) -> Pt {
    r.points[0]
}
fn last(r: &RoadPlan) -> Pt {
    r.points[r.points.len() - 1]
}
fn end_of(r: &RoadPlan, e: usize) -> Pt {
    if e == 1 { last(r) } else { first(r) }
}

/// A name for a country road to `place` nobody in town has, taken.
fn road_name(place: &str, taken: &mut Names) -> String {
    let mut name = [format!("{place} Road"), format!("{place} Lane")]
        .into_iter()
        .find(|n| !taken.has(n));
    let mut k = 2;
    while name.is_none() {
        let n = format!("{place} Road {k}");
        if !taken.has(&n) {
            name = Some(n);
        }
        k += 1;
    }
    let name = name.unwrap();
    taken.add(&name);
    name
}

// ---- roads joined as the sim joins them ------------------------------------------------------------

/// A land's 8 m cells (`cells8`), as the generator and its router read it.
/// shortcut: the last land's kept per thread, compared by value; G-09 keys it by the land's generation.
fn cells_for(land: &crate::land::Land) -> crate::country_cells::Cells {
    thread_local! {
        static KEPT: std::cell::RefCell<Option<(crate::land::Land, crate::country_cells::Cells)>> = const { std::cell::RefCell::new(None) };
    }
    if let Some(c) = KEPT.with(|k| {
        k.borrow()
            .as_ref()
            .filter(|(l, _)| l == land)
            .map(|(_, c)| c.clone())
    }) {
        return c;
    }
    let c = cells8(land);
    KEPT.with(|k| *k.borrow_mut() = Some((land.clone(), c.clone())));
    c
}

/// Whether an end at `p` of road `me` (width `w`) touches another road.
fn touches(roads: &[RoadPlan], index: &RoadIndex, p: Pt, me: usize, w: f64) -> bool {
    index
        .around(p[0], p[1], 12.0)
        .iter()
        .any(|(j, m)| *j != me && m.dist <= roads[*j].width.max(w) / 2.0 + 1.0)
}

/// Each road's network (a road's index stands for it), but those `without` (None).
fn networks(roads: &[RoadPlan], without: &BTreeSet<usize>) -> Vec<Option<usize>> {
    let mut parent: Vec<usize> = (0..roads.len()).collect();
    fn find(p: &mut Vec<usize>, i: usize) -> usize {
        if p[i] == i {
            return i;
        }
        let r = find(p, p[i]);
        p[i] = r;
        r
    }
    let index = RoadIndex::new(roads);
    for (i, r) in roads.iter().enumerate() {
        if without.contains(&i) {
            continue;
        }
        for end in [first(r), last(r)] {
            for (j, m) in index.around(end[0], end[1], 12.0) {
                if j != i
                    && !without.contains(&j)
                    && m.dist <= roads[j].width.max(r.width) / 2.0 + 1.0
                {
                    let (a, b) = (find(&mut parent, i), find(&mut parent, j));
                    parent[a] = b;
                }
            }
        }
    }
    (0..roads.len())
        .map(|i| (!without.contains(&i)).then(|| find(&mut parent, i)))
        .collect()
}

/// Whether roads `a` and `b` meet: an end of one touches the other.
fn joined(roads: &[RoadPlan], a: usize, b: usize) -> bool {
    let (ra, rb) = (&roads[a], &roads[b]);
    let reach = ra.width.max(rb.width) / 2.0 + 1.0;
    [first(ra), last(ra)]
        .iter()
        .any(|&[x, z]| nearest(&rb.points, x, z, None).dist <= reach)
        || [first(rb), last(rb)]
            .iter()
            .any(|&[x, z]| nearest(&ra.points, x, z, None).dist <= reach)
}

/// `roads` with every joined end that joins nothing any more a dead end (but those of roads `keep`).
fn dead_ends(roads: &[RoadPlan], keep: &BTreeSet<usize>) -> Vec<RoadPlan> {
    let index = RoadIndex::new(roads);
    roads
        .iter()
        .enumerate()
        .map(|(i, r)| {
            if keep.contains(&i) {
                return r.clone();
            }
            let mut ends = r.ends;
            for (k, e) in ends.iter_mut().enumerate() {
                if *e == RoadEnd::Join && !touches(roads, &index, end_of(r, k), i, r.width) {
                    *e = RoadEnd::Dead;
                }
            }
            RoadPlan { ends, ..r.clone() }
        })
        .collect()
}

/// Whether village roads `own` are on a network with a road out of the world on it.
fn reaches(roads: &[RoadPlan], own: &[usize]) -> bool {
    let nets = networks(roads, &BTreeSet::new());
    let out: BTreeSet<usize> = roads
        .iter()
        .enumerate()
        .filter(|(_, r)| r.ends.contains(&RoadEnd::Out))
        .filter_map(|(i, _)| nets[i])
        .collect();
    own.iter().any(|&i| {
        nets.get(i)
            .copied()
            .flatten()
            .is_some_and(|n| out.contains(&n))
    })
}

// ---- a village's things ---------------------------------------------------------------------------

/// What belongs to a village (area `area`), by index in the draft (see the TS's `Parts`).
#[derive(Clone, Debug)]
struct Parts {
    area: usize,
    roads: BTreeSet<usize>,
    lots: BTreeSet<usize>,
    parking: BTreeSet<usize>,
    greens: BTreeSet<usize>,
    orchards: BTreeSet<usize>,
    links: BTreeSet<usize>,
}

fn parts_of(draft: &NeighbourhoodDraft, t: &Templates, area: usize) -> Parts {
    let open = draft.open.as_ref();
    let bx = open
        .and_then(|o| o.areas.get(area))
        .map_or(rect(0.0, 0.0, 0.0, 0.0), rect_of);
    let roads: BTreeSet<usize> = (0..draft.roads.len())
        .filter(|&i| draft.roads[i].area == Some(area as f64))
        .collect();
    let spots = entries_of(draft, t);
    let lots: BTreeSet<usize> = draft
        .slots
        .iter()
        .enumerate()
        .filter(|(i, _)| {
            spots
                .get(*i)
                .is_some_and(|e| e.road >= 0 && roads.contains(&(e.road as usize)))
        })
        .map(|(_, s)| s.index as usize)
        .collect();
    let farms: Vec<Rect> = draft
        .slots
        .iter()
        .filter(|s| {
            lots.contains(&(s.index as usize)) && s.lot == Some(crate::town_types::LotSize::Farm)
        })
        .map(|s| grow(&plot_rect(t, s), 4.0))
        .collect();
    let mut links = BTreeSet::new();
    for (i, r) in draft.roads.iter().enumerate() {
        if roads.contains(&i) || r.kind != Some(RoadKind::Country) || r.area.is_some() {
            continue;
        }
        for &v in &roads {
            if draft.roads[v].kind != Some(RoadKind::Trail) && joined(&draft.roads, i, v) {
                links.insert(i);
            }
        }
    }
    let parking = open.map_or(BTreeSet::new(), |o| {
        let own: Vec<usize> = (0..o.parking.len())
            .filter(|&i| o.parking[i].area == area as f64)
            .collect();
        whole_parks(&o.parking, own).into_iter().collect()
    });
    let greens = (0..draft.greens.len())
        .filter(|&i| {
            !draft.greens[i].is_empty() && inside_rect(&bx, middle_of(&bounds_of(&draft.greens[i])))
        })
        .collect();
    let orchards = open.map_or(BTreeSet::new(), |o| {
        (0..o.zones.len())
            .filter(|&i| {
                let z = &o.zones[i];
                z.kind == ZoneKind::Orchard
                    && !z.poly.is_empty()
                    && farms.iter().any(|f| meets(f, &bounds_of(&z.poly)))
            })
            .collect()
    });
    Parts {
        area,
        roads,
        lots,
        parking,
        greens,
        orchards,
        links,
    }
}

// ---- the site --------------------------------------------------------------------------------------

/// What a site test leaves aside: a village's own things (one being moved).
struct Aside<'a> {
    area: usize,
    roads: BTreeSet<usize>,
    lots: &'a BTreeSet<usize>,
    parking: &'a BTreeSet<usize>,
}

fn aside_of(parts: &Parts) -> Aside<'_> {
    Aside {
        area: parts.area,
        roads: parts.roads.union(&parts.links).copied().collect(),
        lots: &parts.lots,
        parking: &parts.parking,
    }
}

/// The car parks (indices) the bays `bays` are in.
fn parks_of(open: Option<&OpenWorldDraft>, bays: &BTreeSet<usize>) -> BTreeSet<usize> {
    bays.iter()
        .filter_map(|&i| open.and_then(|o| o.parking.get(i)).and_then(|b| b.park))
        .map(|p| p as usize)
        .collect()
}

/// What stands on `r` (and `WAY` m round it) but what is `aside`, in words; None: nothing.
fn standing(
    draft: &NeighbourhoodDraft,
    t: &Templates,
    rc: &Rect,
    aside: Option<&Aside>,
) -> Option<String> {
    let r = grow(rc, WAY);
    for (i, road) in draft.roads.iter().enumerate() {
        let b = if road.points.is_empty() {
            rect(0.0, 0.0, 0.0, 0.0)
        } else {
            bounds_of(&road.points)
        };
        if aside.is_some_and(|a| a.roads.contains(&i)) || !meets(&grow(&b, road.width / 2.0), &r) {
            continue;
        }
        let half = road.width / 2.0;
        let pts = &road.points;
        for k in 0..pts.len() {
            let (a, b) = (pts[k], pts[(k + 1).min(pts.len() - 1)]);
            let n = (dist(a, b) / 2.0).ceil().max(1.0);
            let mut j = 0.0;
            while j <= n {
                if off_rect(
                    &r,
                    [
                        a[0] + ((b[0] - a[0]) * j) / n,
                        a[1] + ((b[1] - a[1]) * j) / n,
                    ],
                ) <= half
                {
                    return Some(format!(
                        "{} runs through there",
                        road.name.as_deref().unwrap_or("a road")
                    ));
                }
                j += 1.0;
            }
        }
    }
    let lots = draft
        .slots
        .iter()
        .filter(|s| {
            !aside.is_some_and(|a| a.lots.contains(&(s.index as usize)))
                && meets(&plot_rect(t, s), &r)
        })
        .count();
    if lots > 0 {
        return Some(if lots == 1 {
            "a lot stands there".into()
        } else {
            format!("{lots} lots stand there")
        });
    }
    let open = draft.open.as_ref();
    let aside_parks = aside.map_or(BTreeSet::new(), |a| parks_of(open, a.parking));
    let parks = open.and_then(|o| o.car_parks.as_ref()).map_or(0, |c| {
        c.iter()
            .enumerate()
            .filter(|(k, p)| !aside_parks.contains(k) && meets(&car_park_rect(p), &r))
            .count()
    });
    if parks > 0 {
        return Some(if parks == 1 {
            "a car park is there".into()
        } else {
            format!("{parks} car parks are there")
        });
    }
    None
}

/// The rectangles of what stands on `draft` (its lots, car parks and parking bays) but a village's own (`parts`).
fn things_of(draft: &NeighbourhoodDraft, t: &Templates, parts: Option<&Parts>) -> Vec<Rect> {
    let open = draft.open.as_ref();
    let own = parts.map_or(BTreeSet::new(), |p| parks_of(open, &p.parking));
    let mut out: Vec<Rect> = draft
        .slots
        .iter()
        .filter(|s| !parts.is_some_and(|p| p.lots.contains(&(s.index as usize))))
        .map(|s| plot_rect(t, s))
        .collect();
    if let Some(o) = open {
        out.extend(
            o.car_parks
                .iter()
                .flatten()
                .enumerate()
                .filter(|(k, _)| !own.contains(k))
                .map(|(_, p)| car_park_rect(p)),
        );
        out.extend(
            o.parking
                .iter()
                .enumerate()
                .filter(|(i, _)| !parts.is_some_and(|p| p.parking.contains(i)))
                .map(|(_, p)| bay_rect(p.x, p.z, p.yaw)),
        );
    }
    out
}

/// Whether a village's box `bw` × `bd` may go round `middle` on `draft` (its own things `aside`): its box, or why not.
fn site_of(
    draft: &NeighbourhoodDraft,
    t: &Templates,
    middle: Pt,
    [bw, bd]: [f64; 2],
    aside: Option<&Aside>,
) -> Result<Rect, String> {
    let open = draft.open.as_ref();
    let Some(land) = open.and_then(|o| o.land.as_ref()) else {
        return Err("this town has no land a village can go on".into());
    };
    let open = open.unwrap();
    let (w, d) = (draft.width, draft.depth);
    let r = rect(
        js::round(middle[0] - bw / 2.0),
        js::round(middle[1] - bd / 2.0),
        bw,
        bd,
    );
    if r.x < EDGE || r.z < EDGE || r.x + bw > w - EDGE || r.z + bd > d - EDGE {
        return Err(format!(
            "it would reach within {} m of the edge of the world",
            js::number_to_string(EDGE)
        ));
    }
    let others: Vec<&TownArea> = open
        .areas
        .iter()
        .enumerate()
        .filter(|(k, _)| aside.is_none_or(|a| a.area != *k))
        .map(|(_, a)| a)
        .collect();
    for a in &others {
        if meets(&grow(&rect_of(a), BOX_GAP), &r) {
            return Err(format!(
                "it would come within {} m of {}",
                js::number_to_string(BOX_GAP),
                a.name
            ));
        }
    }
    let mid = middle_of(&r);
    for a in &others {
        let dd = dist(middle_of(&rect_of(a)), mid);
        if dd < AREA_APART {
            return Err(format!(
                "its middle would be {} m from {}'s ({} m at least)",
                js::number_to_string(js::round(dd)),
                a.name,
                js::number_to_string(AREA_APART)
            ));
        }
    }
    let crossings: Vec<[Pt; 2]> = draft
        .roads
        .iter()
        .filter(|r| r.bridge.is_some())
        .map(|r| [first(r), last(r)])
        .collect();
    let cells = cells_for(land);
    let boxes: Vec<Rect> = others.iter().map(|a| rect_of(a)).collect();
    let water = spec_for(draft).water;
    let site = |relax: f64| HamletSite {
        water,
        boxes: &boxes,
        region: None,
        crossings: &crossings,
        relax,
        clear: None,
    };
    if hamlet_fits(&cells, mid, [bw, bd], &site(0.0)).is_none() {
        if crossings
            .iter()
            .any(|ends| ends.iter().any(|&q| off_rect(&r, q) < 50.0))
        {
            return Err("it would be too near a bridge".into());
        }
        return Err(
            if hamlet_fits(&cells, mid, [bw, bd], &site(1.0)).is_some() {
                "the land there is too steep for a village".into()
            } else {
                "it would stand in the water or too near it".into()
            },
        );
    }
    match standing(draft, t, &r, aside) {
        Some(why) => Err(why),
        None => Ok(r),
    }
}

/// The box (`w` × `d`) of a hamlet of `draft`'s place, turned across if `swap`.
pub fn village_size(draft: &NeighbourhoodDraft, swap: bool) -> [f64; 2] {
    let hb = spec_for(draft).hamlet.box_;
    if swap { [hb.d, hb.w] } else { [hb.w, hb.d] }
}

/// Where a village placed at (`x`, `z`), turned across if `swap`, would go on `draft`: its box, or why not.
pub fn can_place_village(
    draft: &NeighbourhoodDraft,
    t: &Templates,
    x: f64,
    z: f64,
    swap: bool,
) -> Result<Rect, String> {
    site_of(draft, t, [x, z], village_size(draft, swap), None)
}

/// Why area `area` is no village that may be moved or removed, or None.
fn not_village(draft: &NeighbourhoodDraft, area: i64) -> Option<&'static str> {
    let n = draft.open.as_ref().map_or(0, |o| o.areas.len()) as i64;
    if area < 0 || area >= n {
        return Some("there is no such village");
    }
    if area == 0 {
        return Some("the main town is moved by Move the town");
    }
    None
}

/// Where village `area` moved by (`dx`, `dz`) (whole metres) would go on `draft`: its box there, or why not.
pub fn can_move_village(
    draft: &NeighbourhoodDraft,
    t: &Templates,
    area: i64,
    dx: f64,
    dz: f64,
) -> Result<Rect, String> {
    if let Some(no) = not_village(draft, area) {
        return Err(no.into());
    }
    let a = &draft.open.as_ref().unwrap().areas[area as usize];
    let parts = parts_of(draft, t, area as usize);
    site_of(
        draft,
        t,
        [
            a.x + a.w / 2.0 + js::round(dx),
            a.z + a.d / 2.0 + js::round(dz),
        ],
        [a.w, a.d],
        Some(&aside_of(&parts)),
    )
}

// ---- the road to it ----------------------------------------------------------------------------------

/// The country road on from port `q` to the network (see the TS's `toNetwork`); None if there is none.
fn to_network(
    router: &CountryRouter,
    roads: &[RoadPlan],
    q: &Port,
    blocked: &[u8],
    others: &[Port],
) -> Option<Onward> {
    let land = router.cells;
    let (gw, gd) = (land.gw, land.gd);
    let plain = |p: Pt| clear_of_boxes(&router.areas, p, 30.0);
    let mut country: BTreeMap<usize, (usize, Pt)> = BTreeMap::new();
    for (i, r) in roads.iter().enumerate() {
        if r.kind == Some(RoadKind::Country) && r.bridge.is_none() && i != q.road {
            for (j, &p) in r.points.iter().enumerate() {
                if plain(p) {
                    country.insert(land.cell(p[0], p[1]), (i, tangent(&r.points, j, 1)));
                }
            }
        }
    }
    let port_at: BTreeMap<usize, &Port> = others
        .iter()
        .map(|x| {
            (
                land.cell(x.p[0] + x.dir[0] * 8.0, x.p[1] + x.dir[1] * 8.0),
                x,
            )
        })
        .collect();
    if country.is_empty() && port_at.is_empty() {
        return None;
    }
    let from = Way {
        p: q.p,
        dir: q.dir,
        reach: None,
        port: Some(q.clone()),
    };
    let in_front = |p: Pt| {
        q.dir[0] * (p[0] - q.p[0]) + q.dir[1] * (p[1] - q.p[1]) >= dist(p, q.p) * pmath::cos(AHEAD)
    };
    let mut banned: BTreeSet<usize> = BTreeSet::new();
    let free = |cost: &dyn Fn(usize) -> f64, i: usize| {
        if blocked[i] != 0 && dist(land.centre(i), q.p) > 12.0 {
            f64::INFINITY
        } else if router.area_block[i] != 0
            && others.iter().any(|x| dist(land.centre(i), x.p) < 26.0)
        {
            1.0
        } else {
            cost(i)
        }
    };
    let strict = router.cost(&[q.p]);
    let relaxed = router.relaxed(&[q.p]);
    let mut made: Option<RouteMade> = None;
    let mut tries = 0;
    while tries < TRIES && made.as_ref().is_none_or(|m| m.bad > 0.0) {
        let goal = |i: usize, h: Option<usize>, _loose: bool| -> f64 {
            if banned.contains(&i) {
                return -1.0;
            }
            if let Some(port) = port_at.get(&i) {
                return if way_in(&port.way())(h, false) {
                    if in_front(land.centre(i)) { 0.0 } else { ASIDE }
                } else {
                    -1.0
                };
            }
            let Some(on) = country.get(&i) else {
                return -1.0;
            };
            if h.is_some_and(|h| along(h, on.1).abs() >= 0.75) {
                return -1.0;
            }
            if in_front(land.centre(i)) { 0.0 } else { ASIDE }
        };
        let costs: crate::country_router::Costs = [
            Box::new(|i| free(&strict, i)),
            Box::new(|i| free(&relaxed, i)),
        ];
        let route = router.route(std::slice::from_ref(&from), &goal, &|_| 0.0, None, &costs);
        let Some(cells) = route.map(|r| r.cells) else {
            break;
        };
        let Some(&end) = cells.last() else { break };
        let to = port_at.get(&end).map(|p| (*p).clone());
        let (course, b, road) = match &to {
            Some(to) => {
                let b = Way {
                    p: to.p,
                    dir: to.dir,
                    reach: None,
                    port: Some(to.clone()),
                };
                let road = router.road(&from, &cells, Some(&b), [RoadEnd::Join, RoadEnd::Join], "");
                (cells.clone(), b, road)
            }
            None => {
                // Into the other road square to it, ending on its middle (met from the side the way comes from).
                let other = country[&end].0;
                let c = if cells.len() >= 3 {
                    land.centre(cells[cells.len() - 3])
                } else {
                    q.p
                };
                let pts = &roads[other].points;
                let ls = lengths(pts);
                let at = nearest(pts, c[0], c[1], Some(&ls));
                let pa = point_at(pts, at.s, &ls);
                let n = left_of(pa.t);
                let side = at.side as f64;
                let b = Way {
                    p: pa.p,
                    dir: [n[0] * side, n[1] * side],
                    reach: None,
                    port: None,
                };
                let course = cells[..cells.len() - 1].to_vec();
                let road =
                    router.road(&from, &course, Some(&b), [RoadEnd::Join, RoadEnd::Join], "");
                (course, b, road)
            }
        };
        let bad = router.fault(&road) as f64
            + if router.too_steep(&road.points) {
                STEEP_FAULT
            } else {
                0.0
            };
        if made.as_ref().is_none_or(|m| bad < m.bad) {
            made = Some(RouteMade {
                road,
                to,
                bad,
                cells: course,
                b: Some(b),
                side: -1,
            });
        }
        // (Not there again.)
        let (ex, ez) = ((end % gw) as i64, (end / gw) as i64);
        for dz in -3..=3i64 {
            for dx in -3..=3i64 {
                if ex + dx >= 0 && ez + dz >= 0 && ex + dx < gw as i64 && ez + dz < gd as i64 {
                    banned.insert(((ez + dz) * gw as i64 + ex + dx) as usize);
                }
            }
        }
        tries += 1;
    }
    made.filter(|m| m.bad < STEEP_FAULT)
        .map(|made| Onward { made, from })
}

/// Port `q` of a village (box `r`) settled: a joined end where a road meets it, else a dead end cut back inside its box.
fn settle_port(roads: &mut [RoadPlan], q: &Port, r: &Rect) {
    let road = roads[q.road].clone();
    let e = q.end as usize;
    let p = end_of(&road, e);
    let used = touches(roads, &RoadIndex::new(roads), p, q.road, road.width);
    let mut ends = road.ends;
    ends[e] = if used { RoadEnd::Join } else { RoadEnd::Dead };
    if used {
        roads[q.road] = RoadPlan { ends, ..road };
        return;
    }
    let within = |[x, z]: Pt| {
        x > r.x + 10.0 && z > r.z + 10.0 && x < r.x + r.w - 10.0 && z < r.z + r.d - 10.0
    };
    let mut pts = road.points.clone();
    if e == 0 {
        pts.reverse();
    }
    let mut keep = pts.len();
    while keep > 2 && !within(pts[keep - 1]) {
        keep -= 1;
    }
    // (Not back past where another road joins it.)
    for (i, o) in roads.iter().enumerate() {
        if i == q.road {
            continue;
        }
        for oe in [first(o), last(o)] {
            let mut k = pts.len() as i64 - 1;
            while k >= keep as i64 {
                if dist(pts[k as usize], oe) <= o.width.max(road.width) / 2.0 + 1.0 {
                    keep = k as usize + 1;
                    break;
                }
                k -= 1;
            }
        }
    }
    let mut cut = pts[..keep].to_vec();
    if e == 0 {
        cut.reverse();
    }
    roads[q.road] = RoadPlan {
        ends,
        points: cut,
        ..road
    };
    // (A court no longer than the generator's.)
    let met = meetings(roads, q.road, e)
        .into_iter()
        .fold(0.0f64, f64::max);
    roads[q.road] = cut_to(&roads[q.road], e, met + COURT - 1.0);
}

/// Where the other roads' ends meet road `i` (and its own joined far end), as arc lengths from its end other than `end`.
fn meetings(roads: &[RoadPlan], i: usize, end: usize) -> Vec<f64> {
    let r = &roads[i];
    let ls = lengths(&r.points);
    let l = ls[ls.len() - 1];
    let mut out = if r.ends[1 - end] == RoadEnd::Join {
        vec![0.0]
    } else {
        Vec::new()
    };
    for (j, o) in roads.iter().enumerate() {
        if j == i {
            continue;
        }
        for e in [first(o), last(o)] {
            let at = nearest(&r.points, e[0], e[1], Some(&ls));
            if at.dist <= o.width.max(r.width) / 2.0 + 1.0 {
                out.push(if end == 1 { at.s } else { l - at.s });
            }
        }
    }
    out
}

/// Road `r` with its end `end` cut back so it is `keep` m long from its other end.
fn cut_to(r: &RoadPlan, end: usize, keep: f64) -> RoadPlan {
    let ls = lengths(&r.points);
    let l = ls[ls.len() - 1];
    if keep >= l - 1.0 || keep < 8.0 {
        return r.clone();
    }
    let (a, b) = if end == 1 { (0.0, keep) } else { (l - keep, l) };
    let mut pts: Vec<Pt> = vec![point_at(&r.points, a, &ls).p];
    for k in 0..r.points.len() {
        if ls[k] > a + 0.01 && ls[k] < b - 0.01 {
            pts.push(r.points[k]);
        }
    }
    pts.push(point_at(&r.points, b, &ls).p);
    RoadPlan {
        points: pts.into_iter().map(|[x, z]| [r2(x), r2(z)]).collect(),
        ..r.clone()
    }
}

/// `capCourts` (see the TS): the other areas' streets and lanes left ending in a dead end where a road that went met
/// them held to `COURT` m past the last road they meet.
type Capped = (Vec<RoadPlan>, BTreeMap<usize, [f64; 2]>, Vec<String>);

#[allow(clippy::too_many_arguments)]
fn cap_courts(
    draft: &NeighbourhoodDraft,
    roads: &[RoadPlan],
    from: &[i64],
    lots_on: &dyn Fn(usize) -> Vec<Rect>,
    place: &str,
    area: usize,
    why: &str,
) -> Result<Capped, String> {
    let mut out = roads.to_vec();
    let mut kept: BTreeMap<usize, [f64; 2]> = BTreeMap::new();
    let mut notes = Vec::new();
    for (i, r) in roads.iter().enumerate() {
        let old = from.get(i).copied().unwrap_or(-1);
        if old < 0
            || matches!(r.kind, Some(RoadKind::Country) | Some(RoadKind::Trail))
            || r.area == Some(area as f64)
        {
            continue;
        }
        let old = old as usize;
        for end in 0..2 {
            if draft.roads[old].ends[end] != RoadEnd::Join || out[i].ends[end] != RoadEnd::Dead {
                continue;
            }
            let ls = lengths(&out[i].points);
            let l = ls[ls.len() - 1];
            let lastm = meetings(&out, i, end).into_iter().fold(0.0f64, f64::max);
            if l - lastm <= COURT + 0.5 {
                continue;
            }
            let keep = lastm + COURT - 1.0;
            let was = lengths(&draft.roads[old].points);
            let lot = lots_on(old).into_iter().find(|q| {
                let at = nearest(
                    &draft.roads[old].points,
                    q.x + q.w / 2.0,
                    q.z + q.d / 2.0,
                    Some(&was),
                );
                (if end == 1 {
                    at.s
                } else {
                    was[was.len() - 1] - at.s
                }) > keep
            });
            let what = r.name.clone().unwrap_or_else(|| "a street".into());
            if lot.is_some() {
                return Err(format!(
                    "{why}, {what} would end {} m past the last road it meets, with homes on it past a dead end's {} m",
                    js::number_to_string(js::round(l - lastm)),
                    js::number_to_string(COURT)
                ));
            }
            out[i] = cut_to(&out[i], end, keep);
            let lw = was[was.len() - 1];
            let [a, b] = kept.get(&old).copied().unwrap_or([0.0, lw]);
            kept.insert(
                old,
                if end == 1 {
                    [a, b.min(a + keep)]
                } else {
                    [a.max(b - keep), b]
                },
            );
            notes.push(format!(
                "{what} is cut back to a dead end where {place} was"
            ));
        }
    }
    Ok((out, kept, notes))
}

/// A road laid from one of a village's ports to the network, else a bridge to it; every port then settled. Whether a
/// road was laid, and with a bridge, the walkers' water with its deck dry.
#[allow(clippy::too_many_arguments)]
fn link_up(
    draft: &NeighbourhoodDraft,
    roads: &mut Vec<RoadPlan>,
    areas: &[Rect],
    ports: &[Port],
    r: &Rect,
    place: &str,
    taken: &mut Names,
    things: &[Rect],
    walk: &dyn Fn() -> Vec<u8>,
) -> (bool, Option<Vec<u8>>) {
    let cells = cells_for(draft.open.as_ref().unwrap().land.as_ref().unwrap());
    let spec = spec_for(draft);
    let router = CountryRouter::new(
        &cells,
        areas,
        roads,
        RouterSpec {
            classic: spec.classic,
            climb: spec.climb,
        },
        None,
    );
    // The 8 m cells the lots and the car parks stand on, which a road keeps off.
    let mut blocked = vec![0u8; cells.gw * cells.gd];
    for q in things {
        let mut cz = ((q.z - 2.0) / 8.0).floor().max(0.0);
        while cz <= (cells.gd as f64 - 1.0).min(((q.z + q.d + 2.0) / 8.0).floor()) {
            let mut cx = ((q.x - 2.0) / 8.0).floor().max(0.0);
            while cx <= (cells.gw as f64 - 1.0).min(((q.x + q.w + 2.0) / 8.0).floor()) {
                blocked[cz as usize * cells.gw + cx as usize] = 1;
                cx += 1.0;
            }
            cz += 1.0;
        }
    }
    let clashes = |rd: &RoadPlan| {
        evenly(&rd.points, 1.0)
            .iter()
            .any(|&p| things.iter().any(|q| off_rect(q, p) < rd.width / 2.0 + 1.5))
    };
    let near = {
        let country: Vec<RoadPlan> = roads
            .iter()
            .filter(|x| x.kind == Some(RoadKind::Country) && x.bridge.is_none())
            .cloned()
            .collect();
        let index = RoadIndex::new(&country);
        let near: Vec<f64> = ports
            .iter()
            .map(|q| {
                index
                    .nearest(q.p[0], q.p[1], Some(4000.0))
                    .map_or(f64::INFINITY, |n| n.dist)
            })
            .collect();
        near
    };
    let mut order: Vec<usize> = (0..ports.len()).collect();
    order.sort_by(|&a, &b| {
        near[a]
            .partial_cmp(&near[b])
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let mut laid = false;
    for k in order {
        let q = &ports[k];
        let Some(on) = to_network(&router, roads, q, &blocked, &[]) else {
            continue;
        };
        let pieces = router.lay_onward(roads, &on).laid;
        if pieces.iter().any(clashes) {
            continue;
        }
        for p in pieces {
            let name = road_name(place, taken);
            roads.push(RoadPlan {
                name: Some(name),
                ..p
            });
        }
        laid = true;
        break;
    }
    let bridged = if laid {
        None
    } else {
        bridge_over(
            draft, roads, &router, &blocked, &clashes, ports, r, place, taken, things, walk,
        )
    };
    for q in ports {
        settle_port(roads, q, r);
    }
    (laid || bridged.is_some(), bridged)
}

/// Where no road can be routed from a village to the network: a bridge over the water to a piece a country road is on
/// (see the TS's `bridgeOver`). The walkers' water with its deck dry, or None if no bridge was laid.
#[allow(clippy::too_many_arguments)]
fn bridge_over(
    draft: &NeighbourhoodDraft,
    roads: &mut Vec<RoadPlan>,
    router: &CountryRouter,
    blocked: &[u8],
    clashes: &dyn Fn(&RoadPlan) -> bool,
    ports: &[Port],
    r: &Rect,
    place: &str,
    taken: &mut Names,
    things: &[Rect],
    walk: &dyn Fn() -> Vec<u8>,
) -> Option<Vec<u8>> {
    let land = draft.open.as_ref()?.land.as_ref()?;
    if ports.is_empty() {
        return None;
    }
    let (w, d) = (draft.width, draft.depth);
    let pieces = dry_pieces(router.cells.gw, router.cells.gd, &router.cells.water);
    let own = pieces.of(middle_of(r));
    let country: Vec<RoadPlan> = roads
        .iter()
        .filter(|x| x.kind == Some(RoadKind::Country) && x.bridge.is_none())
        .cloned()
        .collect();
    let reached: BTreeSet<i32> = country
        .iter()
        .flat_map(|x| x.points.iter().map(|&p| pieces.of(p)))
        .collect();
    if own < 0 || reached.is_empty() {
        return None;
    }
    let water = wet_tiles(land, w as usize, d as usize);
    let index = RoadIndex::new(&country);
    let to_road = |p: Pt| {
        index
            .nearest(p[0], p[1], Some(4000.0))
            .map_or(4000.0, |n| n.dist)
    };
    let mut sites: Vec<(Pt, Pt, f64)> = bridge_sites(
        &water,
        w as usize,
        d as usize,
        DRAWN_SPAN - 2.0 * DECK_PAST - 1.0,
        24.0,
    )
    .into_iter()
    .filter_map(|s| {
        let a: Pt = [
            r2(s.a[0] - s.u[0] * BRIDGE_IN),
            r2(s.a[1] - s.u[1] * BRIDGE_IN),
        ];
        let b: Pt = [
            r2(s.b[0] + s.u[0] * BRIDGE_IN),
            r2(s.b[1] + s.u[1] * BRIDGE_IN),
        ];
        let (pa, pb) = (pieces.of(a), pieces.of(b));
        if pa == own && pb != own && reached.contains(&pb) {
            Some((a, b))
        } else if pb == own && pa != own && reached.contains(&pa) {
            Some((b, a))
        } else {
            None
        }
    })
    .map(|(near, far)| (near, far, off_rect(r, near) + to_road(far)))
    .collect();
    sites.sort_by(|x, y| x.2.partial_cmp(&y.2).unwrap_or(std::cmp::Ordering::Equal));
    for &(near, far, _) in sites.iter().take(BRIDGE_TRIES) {
        let l = dist(near, far);
        let al: Pt = [(far[0] - near[0]) / l, (far[1] - near[1]) / l];
        let ends = [
            [
                near[0] - al[0] * BRIDGE_REACH,
                near[1] - al[1] * BRIDGE_REACH,
            ],
            [far[0] + al[0] * BRIDGE_REACH, far[1] + al[1] * BRIDGE_REACH],
        ];
        let line: Vec<Pt> = evenly(&ends, 1.0)
            .into_iter()
            .map(|[x, z]| [r2(x), r2(z)])
            .collect();
        let spans = wet_spans(&line, &water, w, d);
        if spans.len() != 1 {
            continue;
        }
        let way = WaterWay {
            wet: &water,
            w,
            d,
            roads,
            plots: things,
            land: Some(land),
            most: DRAWN_SPAN,
        };
        let Ok(crossed) = cross_water(&line, [RoadEnd::Join, RoadEnd::Join], spans[0], &way) else {
            continue;
        };
        let points = crossed.bridge.clone();
        let (pn, pf) = (points[0], points[points.len() - 1]);
        let at = roads.len();
        let ld = dist(pn, pf);
        let u: Pt = [(pf[0] - pn[0]) / ld, (pf[1] - pn[1]) / ld];
        let port = |end: u8, p: Pt, dir: Pt| Port {
            road: at,
            end,
            area: -1,
            p,
            dir,
            used: false,
        };
        let Some(town) = to_network(router, roads, &port(1, pf, u), blocked, &[]) else {
            continue;
        };
        let Some(home) = to_network(router, roads, &port(0, pn, [-u[0], -u[1]]), blocked, ports)
        else {
            continue;
        };
        let ways = [
            router.lay_onward(roads, &home).laid,
            router.lay_onward(roads, &town).laid,
        ];
        if ways.iter().any(|laid| laid.iter().any(clashes)) {
            continue;
        }
        let deck = crossed.fit.deck.expect("a crossing has a deck");
        let bridge = RoadPlan {
            points,
            width: ROAD_WIDTH,
            ends: [RoadEnd::Join, RoadEnd::Join],
            kind: Some(RoadKind::Country),
            name: Some(bridge_name(place, taken)),
            bridge: Some(deck),
            lots: None,
            island: None,
            area: None,
            bridges: None,
            oneway: None,
            raised: None,
            crosses: None,
        };
        let mut out = walk();
        deck_tiles(&bridge, deck, w, d, |tile| out[tile] = 0);
        roads.push(bridge);
        for laid in ways {
            for p in laid {
                let name = road_name(place, taken);
                roads.push(RoadPlan {
                    name: Some(name),
                    ..p
                });
            }
        }
        return Some(out);
    }
    None
}

/// A name for a bridge to `place` nobody in town has, taken.
fn bridge_name(place: &str, taken: &mut Names) -> String {
    let mut name = [format!("{place} Bridge"), format!("{place} Old Bridge")]
        .into_iter()
        .find(|n| !taken.has(n));
    let mut k = 2;
    while name.is_none() {
        let n = format!("{place} Bridge {k}");
        if !taken.has(&n) {
            name = Some(n);
        }
        k += 1;
    }
    let name = name.unwrap();
    taken.add(&name);
    name
}

// ---- placing ------------------------------------------------------------------------------------------

/// `draft` with a village placed `at` (see the TS's `placeVillage`). The new area is the last of `open.areas`.
pub fn place_village(
    draft: &NeighbourhoodDraft,
    t: &Templates,
    content: &Content,
    at: VillageAt,
) -> Edited {
    let swap = at.swap;
    let site = site_of(draft, t, [at.x, at.z], village_size(draft, swap), None)?;
    let open = draft.open.as_ref().unwrap();
    let spec = spec_for(draft);
    let (w, d) = (draft.width, draft.depth);
    let mut rand = stream(js::to_uint32(at.seed) as f64);
    let mut taken = names_in(draft);
    let a = open.areas.len();
    // Its streets, as the generator lays a hamlet out and puts it on the world.
    let hamlet = hamlet_of(content, &spec, &mut rand, a - 1, &taken.0);
    taken.add(&hamlet.name);
    let plans: Vec<AreaPlan> = open
        .areas
        .iter()
        .map(|o| AreaPlan {
            name: o.name.clone(),
            rect: rect_of(o),
            centre: middle_of(&rect_of(o)),
            roads: Vec::new(),
            greens: Vec::new(),
            spec: hamlet.size.clone(),
            ports: Vec::new(),
        })
        .collect();
    let mut laying = Laying {
        w,
        d,
        roads: draft.roads.clone(),
        plans,
    };
    let k = put_hamlet(&mut laying, &hamlet, site.x, site.z, swap);
    let plan = laying.plans[k].clone();
    let mut roads = laying.roads;
    let streets = street_names(
        content,
        &spec.names,
        &mut rand,
        plan.roads.len(),
        &taken.0,
        Some(&plan.name),
    );
    for (k, &r) in plan.roads.iter().enumerate() {
        roads[r].name = Some(streets[k].clone());
        taken.add(&streets[k]);
    }
    // Its road to the network, and its ways out nobody took ended inside its box.
    let mut areas: Vec<Rect> = open.areas.iter().map(rect_of).collect();
    areas.push(plan.rect.clone());
    let things = things_of(draft, t, None);
    let water = || unrle(&open.water, (w * d) as usize);
    let (linked, walk) = link_up(
        draft,
        &mut roads,
        &areas,
        &plan.ports,
        &plan.rect,
        &plan.name,
        &mut taken,
        &things,
        &water,
    );
    // Its lots, as the generator puts a hamlet's.
    let mut greens = draft.greens.clone();
    greens.extend(
        plan.greens
            .iter()
            .map(|g| g.iter().map(|&[x, z]| [r2(x), r2(z)]).collect()),
    );
    let laid = NeighbourhoodDraft {
        roads: roads.clone(),
        greens,
        ..draft.clone()
    };
    let mut ground = town_ground(&laid, t, None);
    let slots: Vec<PlotSlot>;
    {
        let mut placer = LotPlacer::new(content, t, ground, &roads, spec.gaps, true);
        let meets = meets_of(&roads, plan.roads.iter().copied());
        let off = crate::macro_::corners_of(&roads, &plan.roads, crate::macro_::CORNER, &meets);
        hamlet_lots(
            content,
            t,
            &spec,
            &plan,
            a,
            &mut placer,
            &roads,
            &off,
            &mut rand,
        );
        if placer.slots.len() < FEWEST_LOTS {
            return Err("there is no room for a village’s homes along its streets there".into());
        }
        let n = draft.slots.len();
        slots = placer
            .slots
            .iter()
            .enumerate()
            .map(|(k, s)| PlotSlot {
                index: (n + k) as f64,
                area: Some(a as f64),
                ..s.clone()
            })
            .collect();
        ground = placer.ground;
    }
    // Its parking: pairs of bays by the verge nearest its middle, clear of every driveway.
    let homes = slots.iter().filter(|s| s.kind == SlotKind::House).count() as f64;
    let spaces = parking_for(homes, false) as usize;
    let all: Vec<PlotSlot> = draft.slots.iter().chain(&slots).cloned().collect();
    let foot = |def: &str| {
        content
            .object(def)
            .and_then(|o| o.footprint)
            .map_or([1.0, 1.0], |(x, z)| [x, z])
    };
    let drives = Drives::new(drive_lines(t, &all, &roads, &foot));
    let front = frontage_of(&roads, Some(&plan.roads), plan.centre, &mut rand);
    let laid_parks = verge_parking(
        &roads,
        &mut ground,
        &front,
        spaces,
        a as f64,
        &|_| true,
        Some(&drives),
        PARK_BEND,
        None,
    );
    let parks0 = open.car_parks.as_ref().map_or(0, |c| c.len());
    let mut next_open = open.clone();
    next_open.areas.push(TownArea {
        name: plan.name.clone(),
        kind: TownAreaKind::Hamlet,
        x: plan.rect.x,
        z: plan.rect.z,
        w: plan.rect.w,
        d: plan.rect.d,
    });
    for (k, p) in laid_parks.iter().enumerate() {
        next_open.parking.extend(
            p.bays
                .iter()
                .map(|b| client_base::protocol_town::ParkingBay {
                    park: Some((parks0 + k) as f64),
                    ..b.clone()
                }),
        );
    }
    let mut parks = open.car_parks.clone().unwrap_or_default();
    parks.extend(laid_parks.iter().map(|p| p.park.clone()));
    next_open.car_parks = Some(parks);
    if let Some(walk) = walk {
        next_open.water = rle(&walk);
    }
    let mut next = NeighbourhoodDraft {
        slots: all,
        open: Some(next_open),
        ..laid
    };
    for s in &slots {
        if s.kind != SlotKind::House {
            next = with_lot_place(&next, t, content, s.index as usize);
        }
    }
    let plan_roads: Vec<i64> = plan.roads.iter().map(|&r| r as i64).collect();
    next = renumber(&next, t, &plan_roads);
    let mut out = Made::of(next, Vec::new());
    if !(linked && reaches(&out.draft.roads, &plan.roads)) {
        out.notes = Some(vec![format!(
            "no road could be found to {}: draw one to it",
            plan.name
        )]);
    }
    Ok(out)
}

// ---- the roads that led to a village ---------------------------------------------------------------

/// What goes with village `parts` besides its own roads (see the TS's `detach`).
struct Detached {
    remove: BTreeSet<usize>,
    lots: BTreeSet<usize>,
    carries: BTreeSet<usize>,
}

fn detach(
    draft: &NeighbourhoodDraft,
    t: &Templates,
    parts: &Parts,
    removing: bool,
) -> Result<Detached, String> {
    let roads = &draft.roads;
    let areas = draft
        .open
        .as_ref()
        .map(|o| o.areas.as_slice())
        .unwrap_or(&[]);
    let spots = entries_of(draft, t);
    let mut carries = BTreeSet::new();
    for (i, s) in draft.slots.iter().enumerate() {
        if !parts.lots.contains(&(s.index as usize)) && spots[i].road >= 0 {
            carries.insert(spots[i].road as usize);
        }
    }
    // The main town's network (its first road's), without what is `gone`.
    let main_of = |gone: &BTreeSet<usize>| {
        let nets = networks(roads, gone);
        let first = (0..roads.len()).find(|&i| {
            !gone.contains(&i)
                && roads[i].area == Some(0.0)
                && roads[i].kind != Some(RoadKind::Trail)
        });
        let root_road = first.or_else(|| {
            (0..roads.len()).find(|&i| !gone.contains(&i) && roads[i].ends.contains(&RoadEnd::Out))
        });
        let root = root_road.and_then(|i| nets[i]);
        (nets, root)
    };
    let mut remove = BTreeSet::new();
    let (start, start_root) = main_of(&parts.roads);
    let mut hanging: Vec<(usize, Vec<usize>)> = Vec::new();
    for (i, n) in start.iter().enumerate() {
        let Some(n) = *n else { continue };
        if Some(n) == start_root {
            continue;
        }
        match hanging.iter_mut().find(|h| h.0 == n) {
            Some(h) => h.1.push(i),
            None => hanging.push((n, vec![i])),
        }
    }
    let lots_out = BTreeSet::new();
    for (_, list) in &hanging {
        if let Some(&other) = list
            .iter()
            .find(|&&i| roads[i].area.is_some_and(|a| a != parts.area as f64))
        {
            let name = areas
                .get(roads[other].area.unwrap() as usize)
                .map_or("another village".to_string(), |a| a.name.clone());
            return Err(format!("{name} reaches the roads only through it"));
        }
        let held: Vec<usize> = list
            .iter()
            .copied()
            .filter(|i| carries.contains(i))
            .collect();
        if !held.is_empty() && !removing {
            let names: Vec<String> = held
                .iter()
                .map(|&i| {
                    roads[i]
                        .name
                        .clone()
                        .unwrap_or_else(|| "a country road".into())
                })
                .collect();
            return Err(format!(
                "{} and the homes on {} reach the town only through it",
                listed(&names),
                if held.len() > 1 { "them" } else { "it" }
            ));
        }
        remove.extend(list.iter().copied());
    }
    // The roads into it from the main network: taken up where they carry nothing and the rest holds together.
    let in_main: Vec<usize> = parts
        .links
        .iter()
        .copied()
        .filter(|&i| start[i] == start_root && start_root.is_some())
        .collect();
    let mut tried: Vec<usize> = in_main
        .into_iter()
        .filter(|i| removing || !carries.contains(i))
        .collect();
    let mut round = 0;
    while round < 16 && !tried.is_empty() {
        let gone: BTreeSet<usize> = parts
            .roads
            .iter()
            .chain(&remove)
            .chain(&tried)
            .copied()
            .collect();
        let (now, now_root) = main_of(&gone);
        let cut: Vec<usize> = (0..roads.len())
            .filter(|&i| {
                start[i].is_some()
                    && start[i] == start_root
                    && !gone.contains(&i)
                    && now[i] != now_root
            })
            .collect();
        if cut.is_empty() {
            break;
        }
        let needed: Vec<usize> = cut
            .iter()
            .copied()
            .filter(|i| carries.contains(i) || roads[*i].area.is_some())
            .collect();
        if needed.is_empty() {
            remove.extend(cut);
            round += 1;
            continue;
        }
        let back: Vec<usize> = tried
            .iter()
            .copied()
            .filter(|&c| needed.iter().any(|&i| joined(roads, c, i)))
            .collect();
        if back.is_empty() {
            tried.clear();
            break;
        }
        tried.retain(|c| !back.contains(c));
        round += 1;
    }
    remove.extend(tried);
    let mut lots = lots_out;
    for (k, s) in draft.slots.iter().enumerate() {
        if spots[k].road >= 0
            && remove.contains(&(spots[k].road as usize))
            && !parts.lots.contains(&(s.index as usize))
        {
            lots.insert(s.index as usize);
        }
    }
    Ok(Detached {
        remove,
        lots,
        carries,
    })
}

/// A list in words: "a", "a and b", "a, b and c".
fn listed(items: &[String]) -> String {
    if items.len() < 2 {
        return items.first().cloned().unwrap_or_default();
    }
    format!(
        "{} and {}",
        items[..items.len() - 1].join(", "),
        items[items.len() - 1]
    )
}

/// `roads[i]`, a road left with a dead end where it met a village, cut back to `STUB_PAST` m past the last of `lots` on
/// it, or past the last road meeting it, whichever is further on.
fn cut_stub(roads: &[RoadPlan], i: usize, end: usize, lots: &[Rect]) -> RoadPlan {
    let r = &roads[i];
    let ls = lengths(&r.points);
    let l = ls[ls.len() - 1];
    let mut lastm = meetings(roads, i, end).into_iter().fold(0.0f64, f64::max);
    for q in lots {
        let at = nearest(&r.points, q.x + q.w / 2.0, q.z + q.d / 2.0, Some(&ls));
        lastm = lastm.max((if end == 1 { at.s } else { l - at.s }) + q.w.max(q.d) / 2.0);
    }
    cut_to(r, end, lastm + STUB_PAST)
}

/// The lots on each road of `draft` but those `gone`, as rectangles.
fn lots_on_of<'a>(
    draft: &'a NeighbourhoodDraft,
    t: &'a Templates,
    gone: &'a BTreeSet<usize>,
) -> impl Fn(usize) -> Vec<Rect> + 'a {
    let spots = entries_of(draft, t);
    move |road| {
        draft
            .slots
            .iter()
            .enumerate()
            .filter(|(i, s)| !gone.contains(&(s.index as usize)) && spots[*i].road == road as i64)
            .map(|(_, s)| plot_rect(t, s))
            .collect()
    }
}

/// What `tidy` gives: the roads, where each came from, the notes, the roads taken up with their homes.
struct Tidied {
    roads: Vec<RoadPlan>,
    from: Vec<i64>,
    notes: Vec<String>,
    took: Vec<usize>,
}

/// `tidy` (see the TS): the country roads left with a dead end where they met what went, taken up or cut back.
#[allow(clippy::too_many_arguments)]
fn tidy(
    draft: &NeighbourhoodDraft,
    mut roads: Vec<RoadPlan>,
    mut from: Vec<i64>,
    keep: &BTreeSet<usize>,
    carries: &BTreeSet<usize>,
    lots_on: &dyn Fn(usize) -> Vec<Rect>,
    place: &str,
    removing: bool,
) -> Tidied {
    let mut notes = Vec::new();
    let mut took = Vec::new();
    let mut done: BTreeSet<usize> = BTreeSet::new();
    for _ in 0..64 {
        let kept: BTreeSet<usize> = (0..from.len())
            .filter(|&i| from[i] >= 0 && keep.contains(&(from[i] as usize)))
            .collect();
        roads = dead_ends(&roads, &kept);
        let mut taken: Option<usize> = None;
        for i in 0..roads.len() {
            let r = roads[i].clone();
            let old = from[i];
            if old < 0 {
                continue;
            }
            let old = old as usize;
            if keep.contains(&old)
                || done.contains(&old)
                || r.kind != Some(RoadKind::Country)
                || r.area.is_some()
            {
                continue;
            }
            let was = &draft.roads[old];
            let Some(end) =
                (0..2).find(|&e| was.ends[e] == RoadEnd::Join && r.ends[e] == RoadEnd::Dead)
            else {
                continue;
            };
            // (A road leads off it where another's end meets it past its own joined end.)
            let held = meetings(&roads, i, end).iter().any(|&s| s > r.width + 1.0);
            if !carries.contains(&old) && !held {
                taken = Some(i);
                break;
            }
            done.insert(old);
            let cut = cut_stub(&roads, i, end, &lots_on(old));
            if removing && !held {
                let mut with = roads.clone();
                with[i] = cut.clone();
                if court_past(&with, i, end) > COURT + 0.5 {
                    took.push(old);
                    taken = Some(i);
                    break;
                }
            }
            roads[i] = cut;
            notes.push(format!(
                "{} is left ending where {place} was{}",
                r.name.as_deref().unwrap_or("a country road"),
                if carries.contains(&old) {
                    ": homes stand on it"
                } else {
                    ""
                }
            ));
        }
        let Some(gone) = taken else { break };
        roads.remove(gone);
        from.remove(gone);
    }
    Tidied {
        roads,
        from,
        notes,
        took,
    }
}

/// How far road `roads[i]`'s dead end `end` reaches past the last road meeting it (m).
fn court_past(roads: &[RoadPlan], i: usize, end: usize) -> f64 {
    let ls = lengths(&roads[i].points);
    ls[ls.len() - 1] - meetings(roads, i, end).into_iter().fold(0.0f64, f64::max)
}

/// The walkers' water with the tiles under the decks of `draft`'s roads `gone` (those that are bridges) wet again where
/// the land's water is; None if none of them is a bridge.
fn without_decks(draft: &NeighbourhoodDraft, gone: &[usize]) -> Option<Vec<u8>> {
    let open = draft.open.as_ref()?;
    let land = open.land.as_ref()?;
    let bridges: Vec<usize> = gone
        .iter()
        .copied()
        .filter(|&i| draft.roads[i].bridge.is_some())
        .collect();
    if bridges.is_empty() {
        return None;
    }
    let (w, d) = (draft.width, draft.depth);
    let water = wet_tiles(land, w as usize, d as usize);
    let wet_at = |x: f64, z: f64| water[(z.floor() * w + x.floor()) as usize] == 1;
    let mut walk = unrle(&open.water, (w * d) as usize);
    for i in bridges {
        walk = without_deck(&draft.roads[i], &walk, &wet_at, w, d);
    }
    Some(walk)
}

// ---- moving -------------------------------------------------------------------------------------------

/// Where a road may meet a village's streets (roads `own`, as they were: `was`; box `r`).
fn ports_of(roads: &[RoadPlan], own: &[i64], was: &[RoadPlan], r: &Rect, area: usize) -> Vec<Port> {
    let index = RoadIndex::new(roads);
    let port_at = |i: usize, e: u8| {
        let mut pts = roads[i].points.clone();
        if e == 0 {
            pts.reverse();
        }
        Port {
            road: i,
            end: e,
            area: area as i64,
            p: pts[pts.len() - 1],
            dir: end_dir(&pts),
            used: false,
        }
    };
    let mut ports = Vec::new();
    for (k, &i) in own.iter().enumerate() {
        if i < 0 {
            continue;
        }
        let i = i as usize;
        let rd = &roads[i];
        if rd.kind == Some(RoadKind::Trail) {
            continue;
        }
        for e in 0..2u8 {
            if was[k].ends[e as usize] == RoadEnd::Join
                && !touches(roads, &index, end_of(rd, e as usize), i, rd.width)
            {
                ports.push(port_at(i, e));
            }
        }
    }
    if !ports.is_empty() {
        return ports;
    }
    for &i in own {
        if i < 0 {
            continue;
        }
        let i = i as usize;
        if roads[i].kind == Some(RoadKind::Trail) {
            continue;
        }
        for e in 0..2u8 {
            if roads[i].ends[e as usize] != RoadEnd::Dead {
                continue;
            }
            let q = port_at(i, e);
            let edge = (q.p[0] - r.x)
                .min(q.p[1] - r.z)
                .min(r.x + r.w - q.p[0])
                .min(r.z + r.d - q.p[1]);
            if edge < 30.0 && !inside_rect(r, [q.p[0] + q.dir[0] * 30.0, q.p[1] + q.dir[1] * 30.0])
            {
                ports.push(q);
            }
        }
    }
    ports
}

/// The town's gentle ground without area `a`'s plane.
fn gentle_without(gentle: &Option<Vec<GentlePlane>>, a: &TownArea) -> Option<Vec<GentlePlane>> {
    gentle.as_ref().map(|g| {
        g.iter()
            .filter(|g| g.area.x != a.x || g.area.z != a.z || g.area.w != a.w || g.area.d != a.d)
            .cloned()
            .collect()
    })
}

/// `draft` with village `area` moved by (`dx`, `dz`), rounded to whole metres (see the TS's `moveVillage`).
pub fn move_village(
    draft: &NeighbourhoodDraft,
    t: &Templates,
    area: i64,
    dx: f64,
    dz: f64,
) -> Edited {
    if let Some(no) = not_village(draft, area) {
        return Err(no.into());
    }
    let (dx, dz) = (js::round(dx), js::round(dz));
    if dx == 0.0 && dz == 0.0 {
        return Err("it is there already".into());
    }
    let area = area as usize;
    let open = draft.open.as_ref().unwrap();
    let bx = rect_of(&open.areas[area]);
    let parts = parts_of(draft, t, area);
    let r = site_of(
        draft,
        t,
        [bx.x + bx.w / 2.0 + dx, bx.z + bx.d / 2.0 + dz],
        [bx.w, bx.d],
        Some(&aside_of(&parts)),
    )?;
    let goes = detach(draft, t, &parts, false)?;
    let name = open.areas[area].name.clone();
    let moved = |[x, z]: Pt| -> Pt { [r2(x + dx), r2(z + dz)] };
    let land = open.land.as_ref().unwrap();

    // Its lots, places, car parks, greens and orchards with it; a car park by a road taken up goes.
    let slots: Vec<PlotSlot> = draft
        .slots
        .iter()
        .map(|s| {
            if !parts.lots.contains(&(s.index as usize)) {
                return s.clone();
            }
            let odd = (s.facing as u8) % 2 == 1;
            PlotSlot {
                x: s.x + dx,
                z: s.z + dz,
                anchor: s.anchor.map(|a| a + if odd { dz } else { dx }),
                ..s.clone()
            }
        })
        .collect();
    let places = open.places.as_ref().map(|ps| {
        ps.iter()
            .map(|p| {
                if parts.lots.contains(&(p.plot as usize)) {
                    client_base::protocol_town::TownPlace {
                        x: r2(p.x + dx),
                        z: r2(p.z + dz),
                        ..p.clone()
                    }
                } else {
                    p.clone()
                }
            })
            .collect::<Vec<_>>()
    });
    let index = RoadIndex::new(&draft.roads);
    let own_parks = parks_of(Some(open), &parts.parking);
    let car_parks = open.car_parks.as_ref().map(|cs| {
        cs.iter()
            .enumerate()
            .map(|(k, p)| {
                if own_parks.contains(&k) {
                    client_base::protocol_town::CarPark {
                        poly: p.poly.iter().map(|&q| moved(q)).collect(),
                        sign: [r2(p.sign[0] + dx), r2(p.sign[1] + dz), p.sign[2]],
                        ..p.clone()
                    }
                } else {
                    p.clone()
                }
            })
            .collect::<Vec<_>>()
    });
    let shifted_parking: Vec<client_base::protocol_town::ParkingBay> = open
        .parking
        .iter()
        .enumerate()
        .map(|(i, p)| {
            if parts.parking.contains(&i) {
                client_base::protocol_town::ParkingBay {
                    x: r2(p.x + dx),
                    z: r2(p.z + dz),
                    ..p.clone()
                }
            } else {
                p.clone()
            }
        })
        .collect();
    let by_removed = |p: &client_base::protocol_town::ParkingBay, i: usize| {
        if parts.parking.contains(&i) {
            return false;
        }
        index
            .nearest(p.x, p.z, Some(10.0))
            .is_some_and(|n| goes.remove.contains(&n.road))
    };
    let greens: Vec<Vec<Pt>> = draft
        .greens
        .iter()
        .enumerate()
        .map(|(i, g)| {
            if parts.greens.contains(&i) {
                g.iter().map(|&q| moved(q)).collect()
            } else {
                g.clone()
            }
        })
        .collect();
    let zones: Vec<client_base::protocol_town::WorldZone> = open
        .zones
        .iter()
        .enumerate()
        .map(|(i, z)| {
            if parts.orchards.contains(&i) {
                client_base::protocol_town::WorldZone {
                    kind: z.kind,
                    poly: z.poly.iter().map(|&q| moved(q)).collect(),
                }
            } else {
                z.clone()
            }
        })
        .collect();
    let mut pads = open.pads.clone();
    for s in &slots {
        if !parts.lots.contains(&(s.index as usize)) || !pads.contains_key(&(s.index as u32)) {
            continue;
        }
        let rr = plot_rect(t, s);
        pads.insert(
            s.index as u32,
            js::round(height_at(land, rr.x + rr.w / 2.0, rr.z + rr.d / 2.0) * 10.0) / 10.0,
        );
    }

    // The roads: the village's moved, those that led only to it taken up, the others' joins that meet nothing dead ends.
    let own: Vec<usize> = parts.roads.iter().copied().collect();
    let shifted: Vec<RoadPlan> = draft
        .roads
        .iter()
        .enumerate()
        .map(|(i, r)| {
            if parts.roads.contains(&i) {
                RoadPlan {
                    points: r.points.iter().map(|&q| moved(q)).collect(),
                    ..r.clone()
                }
            } else {
                r.clone()
            }
        })
        .collect();
    let lots_on = lots_on_of(draft, t, &parts.lots);
    let left = tidy(
        draft,
        shifted
            .iter()
            .enumerate()
            .filter(|(i, _)| !goes.remove.contains(i))
            .map(|(_, r)| r.clone())
            .collect(),
        (0..shifted.len())
            .filter(|i| !goes.remove.contains(i))
            .map(|i| i as i64)
            .collect(),
        &parts.roads,
        &goes.carries,
        &lots_on,
        &name,
        false,
    );
    let mut roads = left.roads;
    let mut notes = left.notes;
    let own_at: Vec<i64> = own
        .iter()
        .map(|&i| {
            left.from
                .iter()
                .position(|&f| f == i as i64)
                .map_or(-1, |p| p as i64)
        })
        .collect();
    // (The water under a bridge taken up is water again.)
    let gone_roads: Vec<usize> = (0..draft.roads.len())
        .filter(|&i| !left.from.contains(&(i as i64)))
        .collect();
    let mut walk = without_decks(draft, &gone_roads);
    // Its road to the network, from where its streets were met.
    let was: Vec<RoadPlan> = own.iter().map(|&i| draft.roads[i].clone()).collect();
    let ports = ports_of(&roads, &own_at, &was, &r, area);
    let areas: Vec<Rect> = open
        .areas
        .iter()
        .enumerate()
        .map(|(k, a)| if k == area { r.clone() } else { rect_of(a) })
        .collect();
    let linked = if !ports.is_empty() {
        let mut taken = names_in(&NeighbourhoodDraft {
            roads: roads.clone(),
            ..draft.clone()
        });
        let things = things_of(draft, t, Some(&parts));
        let base = walk.clone();
        let water = move || {
            base.clone()
                .unwrap_or_else(|| unrle(&open.water, (draft.width * draft.depth) as usize))
        };
        let (laid, bridged) = link_up(
            draft, &mut roads, &areas, &ports, &r, &name, &mut taken, &things, &water,
        );
        if bridged.is_some() {
            walk = bridged;
        }
        laid
    } else {
        false
    };
    // The other areas' streets and lanes it leaves ending where it was, held to a court's length.
    let (capped, kept, cap_notes) = cap_courts(
        draft,
        &roads,
        &left.from,
        &lots_on,
        &name,
        area,
        &format!("with {name} moved"),
    )?;
    notes.extend(cap_notes);
    let by_cut = |x: f64, z: f64, within: f64| {
        index.nearest(x, z, Some(within)).is_some_and(|n| {
            kept.get(&n.road)
                .is_some_and(|k| n.s < k[0] - 0.5 || n.s > k[1] + 0.5)
        })
    };
    let parking_gone: Vec<usize> = open
        .parking
        .iter()
        .enumerate()
        .filter(|(i, p)| {
            by_removed(p, *i) || (!parts.parking.contains(i) && by_cut(p.x, p.z, 10.0))
        })
        .map(|(i, _)| i)
        .collect();
    let (parking, car_parks) = without_bays(&shifted_parking, car_parks.as_deref(), parking_gone);
    let mut next_open = OpenWorldDraft {
        zones,
        pads,
        parking,
        car_parks,
        ..open.clone()
    };
    next_open.areas[area].x = r.x;
    next_open.areas[area].z = r.z;
    if places.is_some() {
        next_open.places = places;
    }
    next_open.gentle = gentle_without(&open.gentle, &open.areas[area]);
    if let Some(walk) = walk {
        next_open.water = rle(&walk);
    }
    let next = NeighbourhoodDraft {
        roads: dead_ends(&capped, &BTreeSet::new()),
        slots,
        greens,
        open: Some(next_open),
        ..draft.clone()
    };
    let own_live: Vec<usize> = own_at
        .iter()
        .filter(|&&i| i >= 0)
        .map(|&i| i as usize)
        .collect();
    if !linked || !reaches(&next.roads, &own_live) {
        notes.push(format!("no road could be found to {name}: draw one to it"));
    }
    let mut out = Made::of(next, Vec::new());
    if !notes.is_empty() {
        out.notes = Some(notes);
    }
    Ok(out)
}

// ---- removing -----------------------------------------------------------------------------------------

/// `draft` without village `area` (see the TS's `removeVillage`).
pub fn remove_village(draft: &NeighbourhoodDraft, t: &Templates, area: i64) -> Edited {
    if area == 0 {
        return Err("the main town stays: move it with Move the town".into());
    }
    if let Some(no) = not_village(draft, area) {
        return Err(no.into());
    }
    let area = area as usize;
    let open = draft.open.as_ref().unwrap();
    let name = open.areas[area].name.clone();
    let parts = parts_of(draft, t, area);
    let goes = detach(draft, t, &parts, true)?;
    let mut lots: BTreeSet<usize> = parts.lots.union(&goes.lots).copied().collect();
    // Its roads and those that led only to it, and the roads left ending where it was taken up or cut back.
    let mut gone: BTreeSet<usize> = parts.roads.union(&goes.remove).copied().collect();
    let lots_on_now = lots.clone();
    let lots_on = lots_on_of(draft, t, &lots_on_now);
    let left = tidy(
        draft,
        draft
            .roads
            .iter()
            .enumerate()
            .filter(|(i, _)| !gone.contains(i))
            .map(|(_, r)| r.clone())
            .collect(),
        (0..draft.roads.len())
            .filter(|i| !gone.contains(i))
            .map(|i| i as i64)
            .collect(),
        &BTreeSet::new(),
        &goes.carries,
        &lots_on,
        &name,
        true,
    );
    // (The lots on a country road taken up with its homes go with it.)
    let spots = entries_of(draft, t);
    for (k, s) in draft.slots.iter().enumerate() {
        if spots[k].road >= 0 && left.took.contains(&(spots[k].road as usize)) {
            lots.insert(s.index as usize);
        }
    }
    if let Some(kept) = removal_refused(draft, &lots) {
        return Err(format!(
            "{}: without {name} it would go",
            kept.trim_end_matches('.')
        ));
    }
    let homes = draft
        .slots
        .iter()
        .filter(|s| s.kind == SlotKind::House && !lots.contains(&(s.index as usize)))
        .count();
    if homes < 2 {
        return Err(format!(
            "without {name} the town would have fewer than two homes"
        ));
    }
    for i in 0..draft.roads.len() {
        if !left.from.contains(&(i as i64)) {
            gone.insert(i);
        }
    }
    let main: Vec<usize> = (0..left.roads.len())
        .filter(|&i| left.roads[i].area == Some(0.0))
        .collect();
    if !left.roads.iter().any(|r| r.ends.contains(&RoadEnd::Out)) || !reaches(&left.roads, &main) {
        return Err(format!(
            "without {name} no road would lead out of the world"
        ));
    }
    let lots_on_cap = lots_on_of(draft, t, &lots);
    let (capped, kept, cap_notes) = cap_courts(
        draft,
        &left.roads,
        &left.from,
        &lots_on_cap,
        &name,
        area,
        &format!("without {name}"),
    )?;
    let mut notes = left.notes;
    notes.extend(cap_notes);
    // Its car parks, and those by a road that goes, or by the stretch of a street cut back.
    let index = RoadIndex::new(&draft.roads);
    let by_gone = |x: f64, z: f64, within: f64| {
        index
            .nearest(x, z, Some(within))
            .is_some_and(|n| gone.contains(&n.road))
    };
    let by_cut = |x: f64, z: f64, within: f64| {
        index.nearest(x, z, Some(within)).is_some_and(|n| {
            kept.get(&n.road)
                .is_some_and(|k| n.s < k[0] - 0.5 || n.s > k[1] + 0.5)
        })
    };
    let parking: Vec<usize> = open
        .parking
        .iter()
        .enumerate()
        .filter(|(i, p)| {
            parts.parking.contains(i) || by_gone(p.x, p.z, 10.0) || by_cut(p.x, p.z, 10.0)
        })
        .map(|(i, _)| i)
        .collect();
    // (The water under a bridge that goes is water again.)
    let gone_list: Vec<usize> = gone.iter().copied().collect();
    let walk = without_decks(draft, &gone_list);
    let mut next_open = open_without_bays(open, parking);
    next_open.zones = open
        .zones
        .iter()
        .enumerate()
        .filter(|(i, _)| !parts.orchards.contains(i))
        .map(|(_, z)| z.clone())
        .collect();
    if let Some(walk) = walk {
        next_open.water = rle(&walk);
    }
    let next = NeighbourhoodDraft {
        roads: capped,
        greens: draft
            .greens
            .iter()
            .enumerate()
            .filter(|(i, _)| !parts.greens.contains(i))
            .map(|(_, g)| g.clone())
            .collect(),
        open: Some(next_open),
        ..draft.clone()
    };
    let next = remove_area(&remove_lots(&next, &lots), area);
    let mut out = Made::of(next, lots.iter().copied().collect());
    if !notes.is_empty() {
        out.notes = Some(notes);
    }
    Ok(out)
}

/// What removing village `area` from `draft` takes: how many roads (its own and the country roads that led only to
/// it), the lots, how many parking bays; or why it may not go.
pub fn village_goes(
    draft: &NeighbourhoodDraft,
    t: &Templates,
    area: i64,
) -> Result<VillageGoes, String> {
    let made = remove_village(draft, t, area)?;
    let open = draft.open.as_ref().unwrap();
    let roads = draft.roads.len() - made.draft.roads.len();
    let own = draft
        .roads
        .iter()
        .filter(|r| r.area == Some(area as f64))
        .count();
    Ok(VillageGoes {
        roads: own,
        others: roads - own,
        lots: made.cleared,
        parking: open.parking.len() - made.draft.open.as_ref().map_or(0, |o| o.parking.len()),
    })
}

/// `draft` without area `area` (not the main town), the area indexes on everything else numbered again. Anything still
/// in the area goes to the nearest area left.
pub fn remove_area(draft: &NeighbourhoodDraft, area: usize) -> NeighbourhoodDraft {
    let Some(open) = draft.open.as_ref() else {
        return draft.clone();
    };
    if area == 0 || area >= open.areas.len() {
        return draft.clone();
    }
    let areas: Vec<TownArea> = open
        .areas
        .iter()
        .enumerate()
        .filter(|(k, _)| *k != area)
        .map(|(_, a)| a.clone())
        .collect();
    let nearest_to = |p: Pt| {
        let mut best = 0;
        let mut far = f64::INFINITY;
        for (k, a) in areas.iter().enumerate() {
            let d = off_rect(&rect_of(a), p);
            if d < far {
                best = k;
                far = d;
            }
        }
        best as f64
    };
    let a = area as f64;
    let to = |k: f64, at: &dyn Fn() -> Pt| {
        if k < a {
            k
        } else if k > a {
            k - 1.0
        } else {
            nearest_to(at())
        }
    };
    let slots = draft
        .slots
        .iter()
        .map(|s| match s.area {
            Some(k) if k >= a => PlotSlot {
                area: Some(to(k, &|| [s.x, s.z])),
                ..s.clone()
            },
            _ => s.clone(),
        })
        .collect();
    let roads = draft
        .roads
        .iter()
        .map(|r| match r.area {
            Some(k) if k >= a => RoadPlan {
                area: Some(to(k, &|| r.points[r.points.len() / 2])),
                ..r.clone()
            },
            _ => r.clone(),
        })
        .collect();
    let mut next = open.clone();
    next.areas = areas.clone();
    if let Some(places) = next.places.as_mut() {
        for p in places.iter_mut().filter(|p| p.area >= a) {
            p.area = to(p.area, &|| [p.x, p.z]);
        }
    }
    for p in next.parking.iter_mut().filter(|p| p.area >= a) {
        p.area = to(p.area, &|| [p.x, p.z]);
    }
    if let Some(parks) = next.car_parks.as_mut() {
        for p in parks.iter_mut().filter(|p| p.area >= a) {
            p.area = to(p.area, &|| p.poly[0]);
        }
    }
    if let Some(centre) = next.centre.as_mut() {
        for c in centre.iter_mut().filter(|c| c.area >= a) {
            c.area = to(c.area, &|| c.poly[0]);
        }
    }
    next.gentle = gentle_without(&open.gentle, &open.areas[area]);
    NeighbourhoodDraft {
        slots,
        roads,
        open: Some(next),
        ..draft.clone()
    }
}

/// `draft` without the villages left with no road and no lot of their own, the last first.
pub fn without_empty_areas(draft: &NeighbourhoodDraft) -> NeighbourhoodDraft {
    let n = draft.open.as_ref().map_or(0, |o| o.areas.len());
    let empty: Vec<usize> = (1..n)
        .filter(|&k| {
            !draft.roads.iter().any(|r| r.area == Some(k as f64))
                && !draft.slots.iter().any(|s| s.area == Some(k as f64))
        })
        .collect();
    let mut next = draft.clone();
    for &k in empty.iter().rev() {
        next = remove_area(&next, k);
    }
    next
}
