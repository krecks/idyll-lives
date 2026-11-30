//! What step 2's tools point at, found on the town's plan draft (`ui/townedit/pick.ts`): a lot, a road, a village or
//! the main town, from a point on the ground; and what is picked kept across edits, by what it is.

use client_base::js;
use client_base::protocol_town::RoadPlan;
use client_worldgen::edit::ground::RoadSpot;
use client_worldgen::edit::lots::{lot_key, slot_of};
use client_worldgen::roads::{Pt, RoadIndex, nearest, point_at};
use client_worldgen::town_types::{NeighbourhoodDraft, Templates, plot_rect};

/// What a tool may point at: a lot (its slot), a road, a village (an area past the main town), the main town.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Picked {
    Lot(usize),
    Road(usize),
    Village(usize),
    Town,
}

/// A narrow road (a footpath) is pointed at this near its middle (m), as `menuScene.roadAt` has it.
const ROAD_PICK: f64 = 1.5;
/// A lot is placed along the nearest road this near (m).
const SPOT_REACH: f64 = 40.0;

/// What `pick` may find.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct PickWhat {
    pub lots: bool,
    pub roads: bool,
    pub areas: bool,
}

impl PickWhat {
    /// A lot, a road, a village or the main town (the default).
    pub const ALL: PickWhat = PickWhat {
        lots: true,
        roads: true,
        areas: true,
    };
}

/// The road at (`x`, `z`), if the point is on one (out to its edges; a footpath within `ROAD_PICK` m), the one whose
/// middle is nearest.
pub fn road_at_point(roads: &[RoadPlan], x: f64, z: f64) -> Option<usize> {
    if roads.is_empty() {
        return None;
    }
    let reach = roads.iter().fold(ROAD_PICK, |a, r| a.max(r.width / 2.0));
    let mut best: Option<(usize, f64)> = None;
    for (road, m) in RoadIndex::new(roads).around(x, z, reach) {
        if m.dist > (roads[road].width / 2.0).max(ROAD_PICK) || best.is_some_and(|b| b.1 <= m.dist)
        {
            continue;
        }
        best = Some((road, m.dist));
    }
    best.map(|b| b.0)
}

/// The lot at (`x`, `z`) on `draft`, if any.
pub fn lot_at_point(draft: &NeighbourhoodDraft, t: &Templates, x: f64, z: f64) -> Option<usize> {
    draft.slots.iter().position(|s| {
        let r = plot_rect(t, s);
        x >= r.x && x < r.x + r.w && z >= r.z && z < r.z + r.d
    })
}

/// What is at ground point (`x`, `z`) on `draft`, of what `what` allows: a lot before a road (a lot's edge may touch a
/// road's; the lot is what was meant), then the village or the main town whose box holds the point.
pub fn pick(
    draft: &NeighbourhoodDraft,
    t: &Templates,
    x: f64,
    z: f64,
    what: PickWhat,
) -> Option<Picked> {
    if what.lots
        && let Some(slot) = lot_at_point(draft, t, x, z)
    {
        return Some(Picked::Lot(slot));
    }
    if what.roads
        && let Some(road) = road_at_point(&draft.roads, x, z)
    {
        return Some(Picked::Road(road));
    }
    if what.areas {
        let areas = draft.open.as_ref().map_or(&[][..], |o| &o.areas[..]);
        // (A village before the main town: their boxes are apart, but the main town's is the larger.)
        for a in (0..areas.len()).rev() {
            let b = &areas[a];
            if x >= b.x && x <= b.x + b.w && z >= b.z && z <= b.z + b.d {
                return Some(if a == 0 {
                    Picked::Town
                } else {
                    Picked::Village(a)
                });
            }
        }
    }
    None
}

/// The place along a road a lot at (`x`, `z`) would front: the nearest road a car drives (not a footpath) within
/// `SPOT_REACH` m, how far along it, and on which side the point is. None: none near.
pub fn spot_near(draft: &NeighbourhoodDraft, x: f64, z: f64) -> Option<RoadSpot> {
    let roads = &draft.roads;
    let mut best: Option<(usize, f64)> = None;
    for (road, m) in RoadIndex::new(roads).around(x, z, SPOT_REACH) {
        if roads[road].kind == Some(client_base::protocol_town::RoadKind::Trail)
            || best.is_some_and(|b| b.1 <= m.dist)
        {
            continue;
        }
        best = Some((road, m.dist));
    }
    let (road, _) = best?;
    let n = nearest(&roads[road].points, x, z, None);
    Some(RoadSpot {
        road: road as i64,
        s: n.s,
        side: n.side,
    })
}

fn road_start(r: &RoadPlan) -> String {
    let [x, z] = r.points[0];
    format!(
        "{},{}",
        js::number_to_string(js::round(x * 2.0) / 2.0),
        js::number_to_string(js::round(z * 2.0) / 2.0)
    )
}

/// What a picked thing is, kept across edits: a lot by where it stands, a road by where it starts, a village by its
/// area.
pub fn key_of(draft: &NeighbourhoodDraft, p: Picked) -> Option<String> {
    match p {
        Picked::Lot(slot) => draft
            .slots
            .get(slot)
            .map(|s| format!("lot:{}", lot_key(s.x, s.z))),
        Picked::Road(road) => draft
            .roads
            .get(road)
            .map(|r| format!("road:{}|{}", road_start(r), r.name.as_deref().unwrap_or(""))),
        Picked::Village(area) => draft
            .open
            .as_ref()
            .and_then(|o| o.areas.get(area))
            .map(|_| format!("village:{area}")),
        Picked::Town => Some("town".into()),
    }
}

/// The thing `key` (`key_of`) names on `draft`, if it is still there. A road is found by where it starts, else by its
/// name (one renamed keeps its start; one carried on keeps its name).
pub fn find(draft: &NeighbourhoodDraft, key: &str) -> Option<Picked> {
    let colon = key.find(':');
    let kind = &key[..colon.unwrap_or(key.len())];
    // (`key.slice(key.indexOf(':') + 1)`: with no colon, the whole key.)
    let rest = match colon {
        Some(c) => &key[c + 1..],
        None => key,
    };
    match kind {
        "lot" => slot_of(draft, rest).map(Picked::Lot),
        "road" => {
            let bar = rest.find('|');
            let start = &rest[..bar.unwrap_or(rest.len())];
            let name = match bar {
                Some(b) => &rest[b + 1..],
                None => rest,
            };
            let mut road = draft.roads.iter().position(|r| road_start(r) == start);
            if road.is_none() && !name.is_empty() {
                road = draft
                    .roads
                    .iter()
                    .position(|r| r.name.as_deref() == Some(name));
            }
            road.map(Picked::Road)
        }
        "village" => {
            let area = rest.parse::<usize>().ok()?;
            draft
                .open
                .as_ref()
                .and_then(|o| o.areas.get(area))
                .map(|_| Picked::Village(area))
        }
        "town" => Some(Picked::Town),
        _ => None,
    }
}

/// The middle of a road's line (m): used by the Problems list.
pub fn road_point(r: &RoadPlan, s: f64) -> Pt {
    point_at(&r.points, s, &client_worldgen::roads::lengths(&r.points)).p
}
