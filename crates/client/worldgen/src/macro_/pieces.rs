//! The generator's pieces a village placed by hand reuses (`put_area` to `trail_to`, `join_up`, `settle_roads`).

use std::collections::{HashMap, HashSet};

use client_base::content_index::Content;
use client_base::noise::between;
use client_base::pmath;
use client_base::protocol_town::{RoadEnd, RoadKind, RoadPlan, TownArea, TownSize};
use client_base::road_kinds::road_kind;

use crate::centre::Ground;
use crate::country_cells::{CELL, Cells};
use crate::country_router::{Port, astar, clear_of_boxes};
use crate::housegen_types::GardenSize;
use crate::land_masks::simplify;
use crate::place_lots::{PlaceWhat, lot_name, place_of_template, place_unit};
use crate::places::{CIVIC, ZoneKind, area_size, civic_too_big, namer_for, zone};
use crate::roads::{
    Box, Fit, Pt, centroid, connect, curve, dist, evenly, lengths, nearest, point_at, round2,
    straight_around, trim_joins,
};
use crate::town::{
    COURTS, LotPlacer, Rand, frontage_of, house_for, house_unit, lot_at, shuffled, turner,
    wanted_lots,
};
use crate::town_types::{
    Dims, Facing, Frontage, LotSize, PlotSlot, PublicSite, PublicTemplate, Rect, SlotKind,
    Templates, Unplaced, plot_rect, slot_dims,
};
use crate::world::{RoadLayout, SizeSpec, WaterKind, WorldSpec, extend, fill, world_name};

use super::{BEND, BEND_MOST, BOX_GAP, EDGE, TIGHT_BEND, TRAIL_WIDTH, off_rect, range};

/// `{ x, z, w, d }`.
pub fn rect(x: f64, z: f64, w: f64, d: f64) -> Rect {
    Rect {
        x,
        z,
        w,
        d,
        look: None,
    }
}

/// A named place's lot stands with the middle of its front no further than this from its road's edge (m).
const PLACE_REACH: f64 = 12.0;
/// A farm shop goes along its farmstead's road within about this of the farm's middle (m).
pub const FARM_SHOP_REACH: f64 = 90.0;
/// Houses with no room in any area go along a country road, as far as this from their own area's box (m).
const FARM_OFF: f64 = 25.0;
/// Cottages by the country roads: so many where each leaves an area or meets another, within this of the spot (m).
const COTTAGES: [f64; 2] = [2.0, 4.0];
const COTTAGE_REACH: f64 = 70.0;
/// Trails' grid (m).
const TRAIL_CELL: f64 = 2.0;

/// An area as it is laid out: its box on the world, its roads (indices into the world's), its middle.
#[derive(Clone, Debug, PartialEq)]
pub struct AreaPlan {
    pub name: String,
    pub rect: Rect,
    pub centre: Pt,
    pub roads: Vec<usize>,
    pub greens: Vec<Vec<Pt>>,
    pub spec: SizeSpec,
    /// Its ways on: road ends that led out of its box.
    pub ports: Vec<Port>,
}

/// A world being laid out: its size, its roads and its areas so far (`put_area` adds to both).
#[derive(Clone, Debug, Default)]
pub struct Laying {
    pub w: f64,
    pub d: f64,
    pub roads: Vec<RoadPlan>,
    pub plans: Vec<AreaPlan>,
}

/// A town's roads as its shape laid them out, joined up (`roads_shapes::connect`), streets out into what of its box
/// they leave empty (`spec.fill`), and `spec.extend` cross streets between them.
pub fn join_up(
    rand: &mut Rand,
    layout: &RoadLayout,
    spec: &SizeSpec,
    courts: usize,
) -> Vec<RoadPlan> {
    let greens = layout.greens.clone().unwrap_or_default();
    let fit = Fit {
        box_: spec.box_,
        margin: None,
        greens: layout.greens.clone(),
    };
    let mut joined = connect(&layout.roads, &fit, courts);
    if let Some(n) = spec.fill.filter(|&n| n != 0.0) {
        joined = connect(
            &fill(&mut *rand, &joined, spec.box_, n, spec.scale, &greens),
            &fit,
            courts,
        );
    }
    match spec.extend.filter(|&n| n != 0.0) {
        Some(n) => connect(
            &extend(&mut *rand, &joined, spec.box_, n, spec.scale, &greens),
            &fit,
            courts,
        ),
        None => joined,
    }
}

/// A town's roads as its shape laid them out in `box_`, settled: dead ends stop short of the edge of the land, and
/// lanes begin at the kerb of the road they join.
pub fn settle_roads(laid: &[RoadPlan], box_: Box) -> Vec<RoadPlan> {
    let within = |[x, z]: Pt| x > 14.0 && z > 14.0 && x < box_.w - 14.0 && z < box_.d - 14.0;
    let cut: Vec<RoadPlan> = laid
        .iter()
        .map(|r| {
            let out = if r.ends[1] == RoadEnd::Dead {
                r.points
                    .iter()
                    .enumerate()
                    .position(|(i, &p)| i >= 2 && !within(p))
            } else {
                None
            };
            match out {
                Some(o) => RoadPlan {
                    points: r.points[..o].to_vec(),
                    ..r.clone()
                },
                None => r.clone(),
            }
        })
        .collect();
    trim_joins(&cut)
}

/// An area put on the world being laid (`laying`): its roads (`laid`, laid out in its own box `local`) moved to
/// (`x`, `z`) and turned across if `swap`, its first a street and the rest lanes, all the area's; a road that led
/// out of its box cut back to `PORT_IN` m inside the world's edge and kept as one of its ways on. Its index.
#[allow(clippy::too_many_arguments)]
pub fn put_area(
    laying: &mut Laying,
    area_name: &str,
    laid: &[RoadPlan],
    local: Box,
    x: f64,
    z: f64,
    swap: bool,
    size: SizeSpec,
    greens: &[Vec<Pt>],
    centre: Pt,
) -> usize {
    let (w, d) = (laying.w, laying.d);
    let onto = |[px, pz]: Pt| -> Pt {
        if swap {
            [x + pz, z + px]
        } else {
            [x + px, z + pz]
        }
    };
    let index = laying.plans.len();
    let mut plan = AreaPlan {
        name: area_name.to_string(),
        rect: if swap {
            rect(x, z, local.d, local.w)
        } else {
            rect(x, z, local.w, local.d)
        },
        centre: onto(centre),
        roads: Vec::new(),
        greens: greens
            .iter()
            .map(|g| g.iter().map(|&p| onto(p)).collect())
            .collect(),
        spec: size,
        ports: Vec::new(),
    };
    let in_world = |[px, pz]: Pt| px.min(pz).min(w - px).min(d - pz) >= super::PORT_IN;
    for (k, r) in laid.iter().enumerate() {
        let all: Vec<Pt> = r.points.iter().map(|&p| onto(p)).collect();
        let (mut from, mut to) = (0, all.len());
        if r.ends[1] == RoadEnd::Out {
            while to - from > 2 && !in_world(all[to - 1]) {
                to -= 1;
            }
        }
        if r.ends[0] == RoadEnd::Out {
            while to - from > 2 && !in_world(all[from]) {
                from += 1;
            }
        }
        let points = all[from..to].to_vec();
        let width = if k == 0 {
            r.width.max(road_kind(RoadKind::Street).width)
        } else {
            road_kind(RoadKind::Lane).width
        };
        let kind = if r.kind == Some(RoadKind::Avenue) {
            RoadKind::Avenue
        } else if k == 0 {
            RoadKind::Street
        } else {
            RoadKind::Lane
        };
        let lots = match r.lots {
            Some(l) if l != 0 && swap => Some(-l),
            other => other,
        };
        let road = RoadPlan {
            points: points.clone(),
            width,
            kind: Some(kind),
            area: Some(index as f64),
            lots,
            ..r.clone()
        };
        laying.roads.push(road);
        let at = laying.roads.len() - 1;
        plan.roads.push(at);
        for e in [0u8, 1] {
            if r.ends[e as usize] != RoadEnd::Out {
                continue;
            }
            let n = points.len();
            let (p, q) = if e == 0 {
                (points[0], points[1])
            } else {
                (points[n - 1], points[n - 2])
            };
            let l = or_one(dist(p, q));
            plan.ports.push(Port {
                road: at,
                end: e,
                area: index as i64,
                p,
                dir: [(p[0] - q[0]) / l, (p[1] - q[1]) / l],
                used: false,
            });
        }
    }
    laying.plans.push(plan);
    index
}

/// `v || 1`.
pub(super) fn or_one(v: f64) -> f64 {
    if v == 0.0 || v.is_nan() { 1.0 } else { v }
}

/// A hamlet laid out in its own box (`hamlet_of`): its name, its roads, its layout, its size.
#[derive(Clone, Debug, PartialEq)]
pub struct Hamlet {
    pub name: String,
    pub laid: Vec<RoadPlan>,
    pub layout: RoadLayout,
    pub size: SizeSpec,
}

/// A hamlet of `spec`'s place, from `rand` in the generator's order. Not yet on the world.
pub fn hamlet_of(
    content: &Content,
    spec: &WorldSpec,
    rand: &mut Rand,
    n: usize,
    taken: &[String],
) -> Hamlet {
    let h = &spec.hamlet;
    let layout = h.shapes[n % h.shapes.len()].lay(rand, h.box_, h.scale, false);
    let joined_spec = SizeSpec {
        box_: h.box_,
        lots: 0.0,
        scale: h.scale,
        extend: h.extend,
        fill: h.fill,
        places: None,
        farms: None,
        avenue: None,
        oneway: None,
    };
    let laid = settle_roads(&join_up(rand, &layout, &joined_spec, COURTS), h.box_);
    let mut name = world_name(content, &spec.names, rand);
    let mut k = 0;
    while k < 12 && taken.contains(&name) {
        name = world_name(content, &spec.names, rand);
        k += 1;
    }
    if taken.contains(&name) {
        name = format!("{name} End");
    }
    let size = SizeSpec {
        box_: h.box_,
        lots: between(&mut || rand(), h.lots),
        scale: h.scale,
        extend: None,
        fill: None,
        places: Some(h.places),
        farms: Some(h.farms.unwrap_or([0.0, 0.0])),
        avenue: None,
        oneway: None,
    };
    Hamlet {
        name,
        laid,
        layout,
        size,
    }
}

/// Hamlet `h` put on the world being laid (`put_area`), its box's corner at (`x`, `z`), turned across if `swap`.
pub fn put_hamlet(laying: &mut Laying, h: &Hamlet, x: f64, z: f64, swap: bool) -> usize {
    let hb = h.size.box_;
    put_area(
        laying,
        &h.name,
        &h.laid,
        hb,
        x,
        z,
        swap,
        h.size.clone(),
        h.layout.greens.as_deref().unwrap_or(&[]),
        h.layout.centre.unwrap_or([hb.w / 2.0, hb.d / 2.0]),
    )
}

/// The land a box may go on (`HamletSite.region`): whether box `r` and `by` m round it stand on it.
pub type Region<'a> = &'a dyn Fn(&Rect, f64) -> bool;

/// What a hamlet's site is tested against (`hamlet_fits`).
pub struct HamletSite<'a> {
    pub water: WaterKind,
    pub boxes: &'a [Rect],
    pub region: Option<Region<'a>>,
    pub crossings: &'a [[Pt; 2]],
    pub relax: f64,
    pub clear: Option<&'a dyn Fn(&Rect) -> bool>,
}

/// Whether a hamlet's box `bw` × `bd` round `p` may go there, as the generator tests a site: its box (whole metres)
/// and its steepest slope; None if it may not.
pub fn hamlet_fits(
    land: &Cells,
    p: Pt,
    [bw, bd]: [f64; 2],
    site: &HamletSite,
) -> Option<(Rect, f64)> {
    let (w, d) = (land.w, land.d);
    let relax = site.relax;
    let r = rect(js_round(p[0] - bw / 2.0), js_round(p[1] - bd / 2.0), bw, bd);
    if r.x < EDGE || r.z < EDGE || r.x + bw > w - EDGE || r.z + bd > d - EDGE {
        return None;
    }
    if site.boxes.iter().any(|a| boxes_near(&r, a)) {
        return None;
    }
    let wet = match site.region {
        Some(region) => land.wet_near(&r, 24.0) || !region(&r, 24.0),
        None => match site.water {
            WaterKind::River | WaterKind::Island | WaterKind::Lake => land.wet_near(&r, 24.0),
            _ => land.wet(p[0], p[1], bw.max(bd) / 2.0 + 30.0),
        },
    };
    if wet {
        return None;
    }
    if site
        .crossings
        .iter()
        .any(|&[a, b]| evenly(&[a, b], 4.0).iter().any(|&q| off_rect(&r, q) < 50.0))
    {
        return None;
    }
    if site.clear.is_some_and(|c| !c(&r)) {
        return None;
    }
    let mut steep: f64 = 0.0;
    let mut z = r.z;
    while z < r.z + bd {
        let mut x = r.x;
        while x < r.x + bw {
            steep = steep.max(land.slope(land.cell(x, z)));
            x += CELL * 2.0;
        }
        z += CELL * 2.0;
    }
    if steep > 0.35 - relax * 0.1 && relax == 0.0 {
        return None;
    }
    Some((r, steep))
}

/// Whether box `r` comes within `BOX_GAP` of box `a`.
pub(super) fn boxes_near(r: &Rect, a: &Rect) -> bool {
    r.x < a.x + a.w + BOX_GAP
        && a.x < r.x + r.w + BOX_GAP
        && r.z < a.z + a.d + BOX_GAP
        && a.z < r.z + r.d + BOX_GAP
}

pub(super) fn js_round(v: f64) -> f64 {
    client_base::js::round(v)
}

/// Where along each road another meets it (`road_meets`), as a map.
pub fn meets_of(
    roads: &[RoadPlan],
    own: impl IntoIterator<Item = usize>,
) -> HashMap<usize, Vec<f64>> {
    crate::roads::road_meets(roads, own, 2.0, None)
        .into_iter()
        .collect()
}

/// Whether a lot's middle may be at frontage `f` on `roads`, as an area's lots keep: `corner` m along its road from
/// where it meets another, and off a tight bend (`TIGHT_BEND`). Worked out for the areas' roads `area_roads`.
pub fn corners_of<'a>(
    roads: &'a [RoadPlan],
    area_roads: &[usize],
    corner: f64,
    meets: &'a HashMap<usize, Vec<f64>>,
) -> impl Fn(&Frontage) -> bool + 'a {
    let lens: Vec<Vec<f64>> = roads.iter().map(|r| lengths(&r.points)).collect();
    corners_with(roads, lens, area_roads, corner, meets)
}

/// `corners_of` with the roads' lengths `lens` already in hand.
pub fn corners_with<'a>(
    roads: &'a [RoadPlan],
    lens: impl AsRef<[Vec<f64>]> + 'a,
    area_roads: &[usize],
    corner: f64,
    meets: &'a HashMap<usize, Vec<f64>>,
) -> impl Fn(&Frontage) -> bool + 'a {
    let own: HashSet<usize> = area_roads.iter().copied().collect();
    move |f: &Frontage| {
        let r = f.road as usize;
        let at: &[f64] = if own.contains(&r) {
            meets.get(&r).map_or(&[], |v| v.as_slice())
        } else {
            &[]
        };
        if !at.iter().all(|s| (f.s - s).abs() >= corner) {
            return false;
        }
        straight_around(
            &roads[r].points,
            f.s,
            corner / 2.0,
            TIGHT_BEND,
            &lens.as_ref()[r],
        )
    }
}

/// Hamlet `plan`'s lots (area `a`), from `rand` in the generator's order: the lots it wants of the place's mix (no
/// market), put along its own roads' frontage off the corners, nearest its middle first. Its frontage, and the lots
/// with no room there.
#[allow(clippy::too_many_arguments)]
pub fn hamlet_lots(
    content: &Content,
    t: &Templates,
    spec: &WorldSpec,
    plan: &AreaPlan,
    a: usize,
    lots: &mut LotPlacer,
    roads: &[RoadPlan],
    off_corners: &dyn Fn(&Frontage) -> bool,
    rand: &mut Rand,
) -> (Vec<Frontage>, Vec<Unplaced>) {
    let wanted = wanted_lots(
        content,
        t,
        spec,
        &plan.spec,
        rand,
        false,
        &["market".to_string()],
    );
    let fronts: Vec<Frontage> = frontage_of(roads, Some(&plan.roads), plan.centre, rand)
        .into_iter()
        .filter(|f| off_corners(f))
        .collect();
    let left = lots.place(
        &wanted,
        &fronts,
        &plan.greens,
        plan.centre,
        Some(a as f64),
        true,
        rand,
    );
    (fronts, left)
}

/// A slot of unplaced lot `u` at `at`.
fn slot_at(u: &Unplaced, index: usize, x: f64, z: f64, facing: Facing) -> PlotSlot {
    PlotSlot {
        index: index as f64,
        kind: u.kind,
        area: u.area,
        template: u.template.clone(),
        name: u.name.clone(),
        x,
        z,
        facing,
        lot: u.lot,
        w: u.w,
        d: u.d,
        garden: u.garden,
        anchor: u.anchor,
        farm: u.farm.clone(),
        dress: u.dress.clone(),
        upper: u.upper.clone(),
    }
}

/// Whether named place lot `u` at (`x`, `z`, `facing`), facing `road`, has the middle of its front within
/// `PLACE_REACH` m of the road's edge (it has no driveway: its path crosses the verge).
pub fn place_reaches(
    t: &Templates,
    road: &RoadPlan,
    u: &Unplaced,
    x: f64,
    z: f64,
    facing: Facing,
) -> bool {
    let r = plot_rect(t, &slot_at(u, 0, x, z, facing));
    let [mx, mz] = match facing as u8 {
        0 => [r.x + r.w / 2.0, r.z],
        1 => [r.x, r.z + r.d / 2.0],
        2 => [r.x + r.w / 2.0, r.z + r.d],
        _ => [r.x + r.w, r.z + r.d / 2.0],
    };
    nearest(&road.points, mx, mz, None).dist - road.width / 2.0 <= PLACE_REACH
}

/// Named place lot `u` put down along the first of `frontage` it fits, as `lot_at` lays a lot but not snug: the
/// middle of its front within `PLACE_REACH` m of its road's edge, the land a metre round it taken. Its slot's index.
pub fn put_place(
    lots: &mut LotPlacer,
    t: &Templates,
    roads: &[RoadPlan],
    u: &Unplaced,
    frontage: &[Frontage],
) -> Option<usize> {
    let Dims { width, depth } = slot_dims(t, u);
    for f in frontage {
        let road = &roads[f.road as usize];
        let Some(at) = lot_at(&lots.ground, road, f, width, depth, false) else {
            continue;
        };
        if !place_reaches(t, road, u, at.x, at.z, at.facing) {
            continue;
        }
        let index = lots.slots.len();
        let mut slot = slot_at(u, index, at.x, at.z, at.facing);
        slot.anchor = at.anchor.or(slot.anchor);
        let r = plot_rect(t, &slot);
        lots.slots.push(slot);
        lots.placed.push((index, f.clone()));
        lots.ground.take(&r, 1.0);
        return Some(index);
    }
    None
}

/// Area `a`'s named places as lots, each a place of `size`'s, drawn from `rand`: its civic places
/// put down along `near`, its other places, its shops and cafés in parades along `street` where they fit. Those not
/// put down yet.
#[allow(clippy::too_many_arguments)]
pub fn named_lots(
    t: &Templates,
    lots: &mut LotPlacer,
    roads: &[RoadPlan],
    a: usize,
    size: TownSize,
    main: bool,
    near: &[Frontage],
    street: &[Frontage],
    rand: &mut Rand,
) -> Vec<Unplaced> {
    let unit = |what: PlaceWhat, rand: &mut Rand, compact: bool| -> Unplaced {
        let mut u = place_unit(t, what, size, &mut || rand(), compact)
            .expect("the place layouts are in the content");
        u.area = Some(a as f64);
        u
    };
    let mut civic: Vec<Unplaced> = Vec::new();
    for (c, def) in CIVIC.iter().enumerate() {
        if civic_too_big(def, if main { size } else { TownSize::Hamlet }) {
            continue;
        }
        civic.push(unit(PlaceWhat::Civic(c), rand, false));
    }
    let civic: Vec<Unplaced> = civic
        .into_iter()
        .filter(|u| put_place(lots, t, roads, u, near).is_none())
        .collect();
    let of = |k: ZoneKind, rand: &mut Rand| -> Vec<Unplaced> {
        let z = zone(k);
        let n = between(
            &mut || rand(),
            if main {
                z.lots[size as usize]
            } else {
                z.around
            },
        );
        (0..n as usize)
            .map(|_| unit(PlaceWhat::Zone(k), rand, main))
            .collect()
    };
    let shops = of(ZoneKind::Shop, rand);
    let cafes = of(ZoneKind::Cafe, rand);
    let restaurants = of(ZoneKind::Restaurant, rand);
    let offices = of(ZoneKind::Office, rand);
    let workshops = of(ZoneKind::Workshop, rand);
    let mixed: Vec<Unplaced> = shops.into_iter().chain(cafes).collect();
    let shuffled_units = shuffled(&mixed, rand);
    let paraded_left = paraded(lots, &shuffled_units, street, a, rand);
    civic
        .into_iter()
        .chain(restaurants)
        .chain(paraded_left)
        .chain(offices)
        .chain(workshops)
        .collect()
}

/// Of `units` (shops and cafés of area `a`), as many as fit put down in parades of two to four along `street`
/// (`LotPlacer::place_row`), each as long as `rand` draws else shorter, down to a pair. Those left.
pub fn paraded(
    lots: &mut LotPlacer,
    units: &[Unplaced],
    street: &[Frontage],
    a: usize,
    rand: &mut Rand,
) -> Vec<Unplaced> {
    let mut left = units.to_vec();
    while left.len() >= 2 && !street.is_empty() {
        let mut row: Vec<usize> = Vec::new();
        let mut n = (left.len() as f64).min(between(&mut || rand(), [2.0, 4.0])) as usize;
        while n >= 2 && row.is_empty() {
            row = lots.place_row(&left[..n], street, Some(a as f64));
            n -= 1;
        }
        if row.is_empty() {
            break;
        }
        left.drain(..row.len());
    }
    left
}

/// A farm shop by every farm lot, along its road within about `FARM_SHOP_REACH` m of its middle, called after the
/// farm, drawn from `rand`. One with no room by its farm is listed in `lots.dropped`.
pub fn farm_shops(
    t: &Templates,
    lots: &mut LotPlacer,
    roads: &[RoadPlan],
    size_of: &dyn Fn(usize) -> TownSize,
    rand: &mut Rand,
) {
    let farms: Vec<usize> = (0..lots.slots.len())
        .filter(|&i| lots.slots[i].lot == Some(LotSize::Farm))
        .collect();
    for i in farms {
        let Some(f) = lots
            .placed
            .iter()
            .find(|(k, _)| *k == i)
            .map(|(_, f)| f.clone())
        else {
            continue;
        };
        let s = lots.slots[i].clone();
        let r = plot_rect(t, &s);
        let near: Vec<Frontage> = frontage_of(
            roads,
            Some(&[f.road as usize]),
            [r.x + r.w / 2.0, r.z + r.d / 2.0],
            rand,
        )
        .into_iter()
        .filter(|g| g.far < FARM_SHOP_REACH)
        .collect();
        let a = s.area.unwrap_or(0.0);
        let mut u = place_unit(
            t,
            PlaceWhat::Zone(ZoneKind::Farm),
            size_of(a as usize),
            &mut || rand(),
            false,
        )
        .expect("the farm shop's layouts are in the content");
        u.area = Some(a);
        u.name = format!("{} Shop", s.name);
        if put_place(lots, t, roads, &u, &near).is_none() {
            lots.dropped.push(crate::town_types::Dropped {
                name: u.name,
                kind: u.kind,
                lot: u.lot,
                place: Some(true),
            });
        }
    }
}

/// Every named place's lot of `slots` called as its place is (`lot_name`; a farm shop after its farm),
/// none as another lot is nor twice, drawn from `rand`.
pub fn name_lots(
    content: &Content,
    slots: &mut [PlotSlot],
    plans: &[AreaPlan],
    roads: &[RoadPlan],
    main: TownSize,
    rand: &mut Rand,
) {
    let mut taken: HashSet<String> = slots
        .iter()
        .filter(|s| s.dress.is_none())
        .map(|s| s.name.clone())
        .collect();
    let smith = vec!["Smith".to_string()];
    let last_names: &[String] = if content.names.last.is_empty() {
        &smith
    } else {
        &content.names.last
    };
    for s in slots.iter_mut() {
        if s.dress.is_none() || s.kind != SlotKind::Shop {
            continue;
        }
        let a = s.area.unwrap_or(0.0) as usize;
        let streets: Vec<String> = plans[a]
            .roads
            .iter()
            .filter_map(|&r| roads[r].name.clone())
            .filter(|n| !n.is_empty() && !n.contains("Trail") && !n.contains("Path"))
            .collect();
        let size = if a == 0 {
            main
        } else {
            area_size(main, a as f64)
        };
        let mut draw = || rand();
        let mut namer = namer_for(
            &mut draw,
            &plans[a].name,
            size,
            last_names,
            &streets,
            &mut taken,
        );
        let what = place_of_template(&s.template);
        s.name = if what == Some(PlaceWhat::Zone(ZoneKind::Farm)) {
            let own = s.name.clone();
            namer.unique(&mut |_| own.clone())
        } else {
            lot_name(&s.template, &mut namer).unwrap_or_else(|| s.name.clone())
        };
    }
}

/// The main town's terraces (`WorldSpec.terraces` lots, in rows of `WorldSpec.rows`), each row along the first
/// stretch of `frontages` it fits on; a row that fits nowhere is tried shorter, down to a pair. The rows placed.
pub fn terrace_rows(
    t: &Templates,
    lots: &mut LotPlacer,
    frontages: &[&[Frontage]],
    terraces: [f64; 2],
    rows: [f64; 2],
    rand: &mut Rand,
) -> Vec<Vec<usize>> {
    use crate::dense::{designs, pooled, terrace_units};
    let mut out = Vec::new();
    let mut left = between(&mut || rand(), terraces);
    let pool = designs(rand);
    let mut longest = rows[1];
    let mut tries = 0;
    while left >= 2.0 && tries < 400 {
        let mut n = left.min(longest).min(between(&mut || rand(), rows));
        if left - n == 1.0 {
            n = if left == 3.0 && rows[1] >= 3.0 {
                3.0
            } else {
                n - 1.0
            };
        }
        let units = {
            let mut design = pooled(&pool, rand);
            terrace_units(t, n.max(2.0) as usize, 0, &mut design)
        };
        if units.len() < 2 {
            break;
        }
        let mut placed: Vec<usize> = Vec::new();
        let mut k = units.len();
        while k >= 2 && placed.is_empty() {
            for frontage in frontages {
                if placed.is_empty() {
                    placed = lots.place_row(&units[..k], frontage, Some(0.0));
                }
            }
            k -= 1;
        }
        if placed.is_empty() {
            break;
        }
        if placed.len() < units.len() {
            longest = placed.len() as f64;
        }
        left -= placed.len() as f64;
        out.push(placed);
        tries += 1;
    }
    out
}

/// A country road runs nearly straight round arc length `s` (within `BEND` m either way).
pub(super) fn straight(pts: &[Pt], s: f64, ls: &[f64]) -> bool {
    straight_around(pts, s, BEND, BEND_MOST, ls)
}

/// Homes along the country roads, on purpose: 2 to 4 cottages where each road leaves an area and where it meets
/// another out in the country, then a farmstead every `every` m of road, each clear of the areas, the water and
/// steep land. The farmsteads placed.
#[allow(clippy::too_many_arguments)]
pub fn along_country_roads(
    t: &Templates,
    lots: &mut LotPlacer,
    plans: &[AreaPlan],
    roads: &[RoadPlan],
    land: &Cells,
    every: [f64; 2],
    rand: &mut Rand,
    steepest: f64,
    words: &[String],
) -> Vec<usize> {
    let country: Vec<usize> = (0..roads.len())
        .filter(|&i| roads[i].kind == Some(RoadKind::Country) && roads[i].bridge.is_none())
        .collect();
    let lens: HashMap<usize, Vec<f64>> = country
        .iter()
        .map(|&r| (r, lengths(&roads[r].points)))
        .collect();
    let mut by_road: Vec<(usize, Vec<Frontage>)> = Vec::new();
    for f in frontage_of(roads, Some(&country), plans[0].centre, rand) {
        let r = f.road as usize;
        if !straight(&roads[r].points, f.s, &lens[&r]) {
            continue;
        }
        match by_road.iter_mut().find(|(k, _)| *k == r) {
            Some((_, list)) => list.push(f),
            None => by_road.push((r, vec![f])),
        }
    }
    let fronts_of = |r: usize| {
        by_road
            .iter()
            .find(|(k, _)| *k == r)
            .map_or(&[][..], |(_, l)| l.as_slice())
    };
    let rects: Vec<Rect> = plans.iter().map(|p| p.rect.clone()).collect();
    let outside = |p: Pt, by: f64| clear_of_boxes(&rects, p, by);
    let within = |p: Pt| p[0].min(p[1]).min(land.w - p[0]).min(land.d - p[1]) > 30.0;
    let home_area = |p: Pt| {
        (0..plans.len()).fold(0, |k, i| {
            if dist(plans[i].centre, p) < dist(plans[k].centre, p) {
                i
            } else {
                k
            }
        })
    };
    let buildable = |p: Pt, r: f64| {
        if land.wet(p[0], p[1], r) {
            return false;
        }
        let mut dz = -r;
        while dz <= r {
            let mut dx = -r;
            while dx <= r {
                if land.slope(land.cell(p[0] + dx, p[1] + dz)) > steepest {
                    return false;
                }
                dx += CELL * 2.0;
            }
            dz += CELL * 2.0;
        }
        true
    };
    let house = |lot: LotSize, name: &str, area: usize, rand: &mut Rand| -> Unplaced {
        let garden = if lot == LotSize::Farm {
            GardenSize::Roomy
        } else if rand() < 0.5 {
            GardenSize::Snug
        } else {
            GardenSize::Roomy
        };
        let mut u = house_unit(name, lot, house_for(t, lot, garden, rand));
        u.area = Some(area as f64);
        u
    };

    // Cottages: where each country road leaves an area (a little way out along it), and where one meets another.
    let mut spots: Vec<(Pt, Vec<usize>)> = Vec::new();
    for &r in &country {
        let pts = &roads[r].points;
        let ll = *lens[&r].last().unwrap();
        for e in 0..2 {
            if roads[r].ends[e] == RoadEnd::Out {
                continue;
            }
            let end = if e == 0 { pts[0] } else { pts[pts.len() - 1] };
            if !outside(end, 20.0) {
                let s = range(rand, 45.0, 80.0);
                if ll > s + 30.0 {
                    spots.push((
                        point_at(pts, if e == 0 { s } else { ll - s }, &lens[&r]).p,
                        vec![r],
                    ));
                }
            } else {
                let other = country.iter().copied().find(|&o| {
                    o != r
                        && nearest(&roads[o].points, end[0], end[1], None).dist
                            < roads[o].width / 2.0 + 2.0
                });
                spots.push((end, other.map_or(vec![r], |o| vec![r, o])));
            }
        }
    }
    for (p, rs) in &spots {
        if !buildable(*p, 24.0) {
            continue;
        }
        let mut fronts: Vec<Frontage> = rs
            .iter()
            .flat_map(|&r| fronts_of(r).iter().cloned())
            .filter(|f| {
                dist(f.p, *p) > 10.0
                    && dist(f.p, *p) < COTTAGE_REACH
                    && outside(f.p, 14.0)
                    && within(f.p)
            })
            .collect();
        fronts.sort_by(|a, b| dist(a.p, *p).total_cmp(&dist(b.p, *p)));
        if fronts.is_empty() {
            continue;
        }
        let area = home_area(*p);
        let mut k = between(&mut || rand(), COTTAGES);
        while k > 0.0 {
            let u = house(LotSize::Small, "", area, rand);
            if !lots
                .place(&[u], &fronts, &[], *p, Some(area as f64), true, rand)
                .is_empty()
            {
                break;
            }
            k -= 1.0;
        }
    }

    // Farmsteads along the way, each named for a word of the farmland's (none twice).
    let mut named: Vec<String> = Vec::new();
    for s in &lots.slots {
        if s.lot == Some(LotSize::Farm) && !named.contains(&s.name) {
            named.push(s.name.clone());
        }
    }
    let farm_name = |named: &[String], rand: &mut Rand| -> String {
        for _ in 0..24 {
            let n = format!(
                "{} Farm",
                words[(rand() * words.len() as f64).floor() as usize]
            );
            if !named.contains(&n) {
                return n;
            }
        }
        format!(
            "{} Farm {}",
            words[named.len() % words.len()],
            named.len() + 1
        )
    };
    let mut farms: Vec<usize> = Vec::new();
    for &r in &country {
        let pts = &roads[r].points;
        let ll = *lens[&r].last().unwrap();
        let fronts = fronts_of(r);
        let mut s = range(rand, 50.0, 110.0);
        while s < ll - 30.0 {
            let p = point_at(pts, s, &lens[&r]).p;
            if !outside(p, FARM_OFF)
                || !within(p)
                || !buildable(p, 36.0)
                || farms
                    .iter()
                    .any(|&f| dist([lots.slots[f].x, lots.slots[f].z], p) < 110.0)
            {
                s += 16.0;
                continue;
            }
            // (Farms go on the frontage furthest down the list first: the nearest last here.)
            let mut near: Vec<Frontage> = fronts
                .iter()
                .filter(|f| (f.s - s).abs() < 24.0)
                .cloned()
                .collect();
            near.sort_by(|a, b| (b.s - s).abs().total_cmp(&(a.s - s).abs()));
            let area = home_area(p);
            let name = farm_name(&named, rand);
            let u = house(LotSize::Farm, &name, area, rand);
            if !lots
                .place(&[u], &near, &[], p, Some(area as f64), true, rand)
                .is_empty()
            {
                s += 16.0;
                continue;
            }
            if !named.contains(&name) {
                named.push(name);
            }
            farms.push(lots.slots.len() - 1);
            s += range(rand, every[0], every[1]);
        }
    }
    farms
}

/// Where an outdoor place goes: its corner, which way it faces, its lot's width and depth.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    pub x: f64,
    pub z: f64,
    pub facing: Facing,
    pub w: f64,
    pub d: f64,
}

/// Where an outdoor place of area `plan` goes.
#[allow(clippy::too_many_arguments)]
pub fn site_for(
    place: &PublicTemplate,
    plan: &AreaPlan,
    land: &Cells,
    ground: &Ground,
    water: &[u8],
    t: &Templates,
    rand: &mut Rand,
    w: f64,
    d: f64,
    reach: f64,
) -> Option<Spot> {
    use std::f64::consts::PI;
    let frame = place.lot.unwrap_or(t.plot);
    let mut best: Option<(Spot, f64)> = None;
    let wet_at = |x: f64, z: f64| {
        x >= 0.0 && z >= 0.0 && x < w && z < d && water[(z.floor() * w + x.floor()) as usize] == 1
    };
    for _ in 0..260 {
        let angle = rand() * PI * 2.0;
        let r = range(rand, 50.0, 140.0) + plan.rect.w.max(plan.rect.d) * 0.3;
        let c: Pt = [
            plan.centre[0] + pmath::cos(angle) * r,
            plan.centre[1] + pmath::sin(angle) * r,
        ];
        if off_rect(&plan.rect, c) > reach {
            continue;
        }
        let mut n: Pt = [(c[0] - plan.centre[0]) / r, (c[1] - plan.centre[1]) / r];
        let score;
        let here = land.cell(c[0], c[1]);
        match place.site {
            Some(PublicSite::Water) => {
                let (mut sx, mut sz, mut hits) = (0.0, 0.0, 0);
                for a in 0..16 {
                    let (dx, dz) = (
                        pmath::cos((a as f64 / 16.0) * PI * 2.0),
                        pmath::sin((a as f64 / 16.0) * PI * 2.0),
                    );
                    if wet_at(c[0] + dx * 16.0, c[1] + dz * 16.0) {
                        sx += dx;
                        sz += dz;
                        hits += 1;
                    }
                }
                if hits == 0 || hits > 9 {
                    continue;
                }
                let l = or_one(pmath::hypot(sx, sz));
                n = [sx / l, sz / l];
                score = -(hits as f64);
            }
            Some(PublicSite::Hill) => score = -land.at(c[0], c[1]) + land.slope(here) * 60.0,
            Some(PublicSite::Woods) => {
                let mut trees = 0.0;
                for dz in -1..=1 {
                    for dx in -1..=1 {
                        trees += f64::from(
                            land.woods[land.cell(c[0] + dx as f64 * 16.0, c[1] + dz as f64 * 16.0)],
                        );
                    }
                }
                if trees < 5.0 {
                    continue;
                }
                score = -trees + land.slope(here) * 60.0;
            }
            _ => score = f64::from(land.woods[here]) * 4.0 + land.slope(here) * 60.0,
        }
        let facing = if n[1].abs() >= n[0].abs() {
            if n[1] > 0.0 {
                Facing::North
            } else {
                Facing::South
            }
        } else if n[0] > 0.0 {
            Facing::West
        } else {
            Facing::East
        };
        let (ww, dd) = if (facing as u8) % 2 == 1 {
            (frame.depth, frame.width)
        } else {
            (frame.width, frame.depth)
        };
        let r = rect(js_round(c[0] - ww / 2.0), js_round(c[1] - dd / 2.0), ww, dd);
        if !ground.free(
            &rect(r.x - 3.0, r.z - 3.0, r.w + 6.0, r.d + 6.0),
            8.0,
            false,
        ) {
            continue;
        }
        let third = [0.0, 0.5, 1.0];
        if land.wet(c[0], c[1], 0.0)
            || third.iter().any(|&u| {
                third
                    .iter()
                    .any(|&v| wet_at(r.x - 2.0 + (r.w + 4.0) * u, r.z - 2.0 + (r.d + 4.0) * v))
            })
        {
            continue;
        }
        if best.as_ref().is_none_or(|b| score < b.1) {
            best = Some((
                Spot {
                    x: r.x,
                    z: r.z,
                    facing,
                    w: frame.width,
                    d: frame.depth,
                },
                score,
            ));
        }
    }
    best.map(|b| b.0)
}

/// A trail to outdoor place `slot` from the nearest of its area's roads, round the lots and the water. None if
/// there's no way.
#[allow(clippy::too_many_arguments)]
pub fn trail_to(
    slot: &PlotSlot,
    plan: &AreaPlan,
    roads: &[RoadPlan],
    slots: &[PlotSlot],
    water: &[u8],
    land: &Cells,
    t: &Templates,
    w: f64,
    d: f64,
) -> Option<RoadPlan> {
    let r0 = plot_rect(t, slot);
    let Dims { width, depth } = slot_dims(t, slot);
    let turn = turner(slot.x, slot.z, width, depth, slot.facing as u8);
    let front = turn.point([width / 2.0, 0.0]);
    let before = turn.point([width / 2.0, -3.0]);
    let x0 = (plan.rect.x.min(r0.x) - 40.0).floor().max(0.0);
    let z0 = (plan.rect.z.min(r0.z) - 40.0).floor().max(0.0);
    let x1 = w.min(((plan.rect.x + plan.rect.w).max(r0.x + r0.w) + 40.0).ceil());
    let z1 = d.min(((plan.rect.z + plan.rect.d).max(r0.z + r0.d) + 40.0).ceil());
    let gw = ((x1 - x0) / TRAIL_CELL).ceil() as usize;
    let gd = ((z1 - z0) / TRAIL_CELL).ceil() as usize;
    let mut blocked = vec![0u8; gw * gd];
    let rects: Vec<Rect> = slots.iter().map(|s| plot_rect(t, s)).collect();
    for r in &rects {
        let grow = 0.4;
        let za = ((r.z - grow - z0) / TRAIL_CELL).floor().max(0.0);
        let zb = (gd as f64 - 1.0).min(((r.z + r.d + grow - z0) / TRAIL_CELL).floor());
        let xa = ((r.x - grow - x0) / TRAIL_CELL).floor().max(0.0);
        let xb = (gw as f64 - 1.0).min(((r.x + r.w + grow - x0) / TRAIL_CELL).floor());
        let mut z = za;
        while z <= zb {
            let mut x = xa;
            while x <= xb {
                blocked[z as usize * gw + x as usize] = 1;
                x += 1.0;
            }
            z += 1.0;
        }
    }
    let (wi, xi0, xi1, zi0, zi1) = (
        w as usize,
        x0 as usize,
        x1 as usize,
        z0 as usize,
        z1 as usize,
    );
    for z in zi0..zi1 {
        for x in xi0..xi1 {
            if water[z * wi + x] != 0 {
                blocked[((z - zi0) as f64 / TRAIL_CELL).floor() as usize * gw
                    + ((x - xi0) as f64 / TRAIL_CELL).floor() as usize] = 1;
            }
        }
    }
    let cell_of = |[x, z]: Pt| -> usize {
        let cz = ((z - z0) / TRAIL_CELL).floor().clamp(0.0, gd as f64 - 1.0);
        let cx = ((x - x0) / TRAIL_CELL).floor().clamp(0.0, gw as f64 - 1.0);
        cz as usize * gw + cx as usize
    };
    let centre = |i: usize| -> Pt {
        [
            x0 + ((i % gw) as f64 + 0.5) * TRAIL_CELL,
            z0 + ((i / gw) as f64 + 0.5) * TRAIL_CELL,
        ]
    };
    let mut on_road = vec![0u8; gw * gd];
    let mut starts: Vec<usize> = Vec::new();
    let mut start_point: HashMap<usize, Pt> = HashMap::new();
    for &r in &plan.roads {
        for &p in &roads[r].points {
            let i = cell_of(p);
            on_road[i] = 1;
            if blocked[i] == 0 && !start_point.contains_key(&i) {
                starts.push(i);
                start_point.insert(i, p);
            }
        }
    }
    let goal = cell_of(before);
    blocked[goal] = 0;
    let cost = |i: usize| {
        if blocked[i] != 0 {
            f64::INFINITY
        } else if on_road[i] != 0 {
            4.0
        } else {
            let c = centre(i);
            1.0 + f64::from(land.woods[land.cell(c[0], c[1])]) * 0.4
        }
    };
    let cells = astar(
        gw,
        gd,
        &cost,
        &starts,
        &|i| i == goal,
        &|i| dist(centre(i), before) / TRAIL_CELL,
        400_000,
        None,
    )?;
    let mut raw: Vec<Pt> = vec![start_point[&cells[0]]];
    raw.extend(cells[1..].iter().map(|&i| centre(i)));
    raw.push(before);
    raw.push(front);
    let clear = |pts: &[Pt]| {
        pts.iter().all(|&[x, z]| {
            !slots.iter().zip(&rects).any(|(s, r)| {
                s.index != slot.index
                    && x > r.x + 0.05
                    && x < r.x + r.w - 0.05
                    && z > r.z + 0.05
                    && z < r.z + r.d - 0.05
            }) && !(x >= 0.0
                && z >= 0.0
                && x < w
                && z < d
                && water[(z.floor() * w + x.floor()) as usize] != 0)
        })
    };
    let smooth = curve(&simplify(&raw, 0.9), 1.0, false);
    let points = if clear(&smooth) {
        smooth
    } else {
        evenly(&raw, 1.0)
    };
    Some(RoadPlan {
        points: points
            .iter()
            .map(|&[x, z]| [round2(x), round2(z)])
            .collect(),
        width: TRAIL_WIDTH,
        ends: [RoadEnd::Join, RoadEnd::Dead],
        name: None,
        lots: None,
        island: None,
        kind: Some(RoadKind::Trail),
        area: None,
        bridge: None,
        bridges: None,
        oneway: None,
        raised: None,
        crosses: None,
    })
}

/// The middle of a big world's area.
pub fn area_centre(a: &TownArea) -> Pt {
    centroid(&[[a.x, a.z], [a.x + a.w, a.z + a.d]])
}
