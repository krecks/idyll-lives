//! Step 2's lot edits: a port of web/src/game/edit/lots.ts. A lot added along a road (a home, a farm, a building of
//! flats, a public place, an outdoor spot, a named place), moved, a new street filled with homes, a lot's house, garden
//! or public place changed, a civic place's lot made another civic place, lots removed, and the houses along streets
//! numbered again. Each keeps the generator's own rules (see the TS's note).

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use client_base::content_index::Content;
use client_base::js;
use client_base::protocol_town::{RoadEnd, RoadKind, RoadPlan, TownPlace};

use super::ground::{RoadSpot, entries_of, front_of, in_centre, town_ground};
use super::{Edited, Made, made, off_rect, r2, spec_for, stream};
use crate::flats::{FlatsZone, flats_for, flats_template};
use crate::housegen_types::{GardenSize, weighted};
use crate::land::height_at;
use crate::macro_::{BEND, BEND_MOST, CORNER, TIGHT_BEND, TRAIL_WIDTH, place_reaches};
use crate::place_lots::{
    PlaceWhat, lot_name, lot_place_kind, place_of_template, place_unit, slot_place,
};
use crate::places::{
    CIVIC, Namer, by_need, civic_label, civic_of, civic_too_big, draft_area_size, hours_for,
    namer_for,
};
use crate::roads::{Pt, RoadIndex, left_of, lengths, road_meets, straight_around, tangent};
use crate::town::{
    At, Ground, LotPlacer, drives_out as drives_out_on, fits_lot, flats_id_of, frontage_of,
    fronting, generated_id, house_for, house_template, lot_at, wanted_lots,
};
use crate::town_types::{
    Dims, Facing, Frontage, LotSize, NeighbourhoodDraft, PlotSlot, Rect, SlotKind, Templates,
    Unplaced, plot_rect, slot_dims,
};
use crate::world::SizeSpec;
use client_base::protocol_town::PlaceKind;

/// What goes on a lot being added: a home of a size (with a garden), a farm, a building of flats, a public place or
/// outdoor spot (its template, `kind` `park`, `shop` or `outdoor`), or a named place of area `area`.
#[derive(Clone, Debug, PartialEq)]
pub enum LotChoice {
    House {
        size: LotSize,
        garden: Option<GardenSize>,
    },
    Farm,
    Flats,
    Public {
        kind: SlotKind,
        template: String,
    },
    Place {
        what: PlaceWhat,
        area: f64,
    },
}

/// A new lot (`LotChoice`) or a lot of the draft being moved (its slot).
#[derive(Clone, Debug, PartialEq)]
pub enum LotWhat {
    New(LotChoice),
    Slot(usize),
}

/// Where a lot would go (`can_place`): its rectangle on the town and the way it faces; a building of flats', what it is.
#[derive(Clone, Debug, PartialEq)]
pub struct LotFit {
    pub x: f64,
    pub z: f64,
    pub w: f64,
    pub d: f64,
    pub facing: Facing,
    pub about: Option<String>,
}

/// `fit_at`'s lot: its rectangle, facing, the middle of its front along its road and the frontage it is on.
struct Fit {
    r: Rect,
    facing: Facing,
    anchor: Option<f64>,
    f: Frontage,
}

// ---- identity -----------------------------------------------------------------------------------

/// A lot's identity across edits and re-settles: where it stands, to the whole metre.
pub fn lot_key(x: f64, z: f64) -> String {
    format!(
        "{},{}",
        js::number_to_string(js::round(x)),
        js::number_to_string(js::round(z))
    )
}

/// The slot index of the lot `key` names in `draft`, or None if it is gone.
pub fn slot_of(draft: &NeighbourhoodDraft, key: &str) -> Option<usize> {
    draft.slots.iter().position(|s| lot_key(s.x, s.z) == key)
}

// ---- the generator's rules ------------------------------------------------------------------------

/// Nor right at a road's ends (m; `frontageOf`).
const END: f64 = 4.0;

/// Where each road meets another (arc lengths along it), trails left out.
/// A set of roads and where each is met.
type KeptMeets = (Vec<RoadPlan>, HashMap<usize, Vec<f64>>);

fn meets_of(roads: &[RoadPlan]) -> HashMap<usize, Vec<f64>> {
    thread_local! {
        // shortcut: the last set of roads' kept per thread, compared by value; G-09 keys it by the draft's generation.
        static KEPT: std::cell::RefCell<Option<KeptMeets>> = const { std::cell::RefCell::new(None) };
    }
    if let Some(m) = KEPT.with(|k| {
        k.borrow()
            .as_ref()
            .filter(|(r, _)| r.as_slice() == roads)
            .map(|(_, m)| m.clone())
    }) {
        return m;
    }
    let m = meets_made(roads);
    KEPT.with(|k| *k.borrow_mut() = Some((roads.to_vec(), m.clone())));
    m
}

fn meets_made(roads: &[RoadPlan]) -> HashMap<usize, Vec<f64>> {
    let trail = |r: usize| roads[r].kind == Some(RoadKind::Trail);
    let own: Vec<usize> = (0..roads.len()).filter(|&r| !trail(r)).collect();
    road_meets(roads, own, 2.0, Some(&trail))
        .into_iter()
        .collect()
}

/// Whether a lot's middle may be at `s` along road `r`: off its corners and tight bends, and on a country road where
/// it runs straight.
fn off_corners(roads: &[RoadPlan], meets: &HashMap<usize, Vec<f64>>, r: usize, s: f64) -> bool {
    let road = &roads[r];
    let ls = lengths(&road.points);
    if !meets
        .get(&r)
        .is_none_or(|m| m.iter().all(|&m| (s - m).abs() >= CORNER))
    {
        return false;
    }
    if !straight_around(&road.points, s, CORNER / 2.0, TIGHT_BEND, &ls) {
        return false;
    }
    road.kind != Some(RoadKind::Country) || straight_around(&road.points, s, BEND, BEND_MOST, &ls)
}

/// Why no lot may front road `road` on `side` at all, or None.
fn no_lots_on(road: Option<&RoadPlan>, side: i8) -> Option<&'static str> {
    let Some(road) = road else {
        return Some("There is no road there.");
    };
    if road.kind == Some(RoadKind::Trail) {
        return Some("A footpath has no lots along it.");
    }
    if road.bridge.is_some() {
        return Some("No lot stands on a bridge.");
    }
    if road.lots.is_some_and(|l| l != side) {
        return Some("That side of the road looks out over the water.");
    }
    None
}

fn road_at(roads: &[RoadPlan], r: i64) -> Option<&RoadPlan> {
    if r < 0 { None } else { roads.get(r as usize) }
}

/// The frontage at `at` (snapped to the road's nearest point), or why there is none.
fn frontage_at(roads: &[RoadPlan], at: RoadSpot) -> Result<Frontage, &'static str> {
    let road = road_at(roads, at.road);
    if let Some(no) = no_lots_on(road, at.side) {
        return Err(no);
    }
    let road = road.unwrap();
    let ls = lengths(&road.points);
    let mut i = 0;
    while i + 1 < ls.len() && (ls[i + 1] - at.s).abs() <= (ls[i] - at.s).abs() {
        i += 1;
    }
    if ls[i] <= END || ls[i] >= ls[ls.len() - 1] - END {
        return Err("Too near the end of the road.");
    }
    let [nx, nz] = left_of(tangent(&road.points, i, 1));
    let side = at.side as f64;
    Ok(Frontage {
        road: at.road as f64,
        s: ls[i],
        side: at.side,
        p: road.points[i],
        n: [nx * side, nz * side],
        far: 0.0,
    })
}

/// Whether lot `u` is a named place's.
fn is_place_lot(kind: SlotKind, template: &str) -> bool {
    kind == SlotKind::Shop && place_of_template(template).is_some()
}

/// A lot as placed at `at` (`{ ...u, ...at }`).
pub(crate) fn placed(u: &Unplaced, index: f64, x: f64, z: f64, facing: Facing) -> PlotSlot {
    PlotSlot {
        index,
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

/// A slot as a lot to be placed (what of it `fit_at` reads).
pub(crate) fn unplaced(s: &PlotSlot) -> Unplaced {
    Unplaced {
        kind: s.kind,
        area: s.area,
        template: s.template.clone(),
        name: s.name.clone(),
        lot: s.lot,
        w: s.w,
        d: s.d,
        garden: s.garden,
        anchor: s.anchor,
        farm: s.farm.clone(),
        dress: s.dress.clone(),
        upper: s.upper.clone(),
    }
}

/// Where lot `u` goes if it fronts road spot `at` on `draft` (`except`: that lot left off the ground), as the
/// generator would put it there; or why not.
fn fit_at(
    draft: &NeighbourhoodDraft,
    t: &Templates,
    at: RoadSpot,
    u: &Unplaced,
    except: Option<usize>,
) -> Result<Fit, String> {
    let f = frontage_at(&draft.roads, at)?;
    let place = is_place_lot(u.kind, &u.template);
    // (A building of flats has no driveway either.)
    let drives = !place && u.kind != SlotKind::Flats;
    let road = f.road as usize;
    if !place && !off_corners(&draft.roads, &meets_of(&draft.roads), road, f.s) {
        return Err("Too near a corner or a bend.".into());
    }
    if u.kind == SlotKind::House
        && in_centre(draft, [f.p[0] + f.n[0] * 10.0, f.p[1] + f.n[1] * 10.0])
    {
        return Err(
            "The town centre's frontage is kept for its shops and buildings, not homes.".into(),
        );
    }
    let Dims { width, depth } = slot_dims(t, u);
    let ground = town_ground(draft, t, except);
    let Some(lot) = lot_at(&ground, &draft.roads[road], &f, width, depth, drives) else {
        return Err("There is no room for it here.".into());
    };
    if place && !place_reaches(t, &draft.roads[road], u, lot.x, lot.z, lot.facing) {
        return Err("It would stand too far back from the road here.".into());
    }
    if drives && !drives_out(&draft.roads, t, u, lot) {
        return Err("A car could not turn out of its driveway onto the road here.".into());
    }
    let r = plot_rect(t, &placed(u, 0.0, lot.x, lot.z, lot.facing));
    Ok(Fit {
        r,
        facing: lot.facing,
        anchor: lot.anchor,
        f,
    })
}

/// Whether a car can turn out of a house on lot `u` at `at` onto the road, with things' footprints from the
/// templates' object infos.
fn drives_out(roads: &[RoadPlan], t: &Templates, u: &Unplaced, at: At) -> bool {
    let index = RoadIndex::new(roads);
    let foot = |def: &str| {
        t.info
            .as_ref()
            .and_then(|i| i.get(def))
            .map_or([1.0, 1.0], |o| o.footprint)
    };
    drives_out_on(roads, &index, t, u, at, &foot)
}

// ---- the world's areas, places ---------------------------------------------------------------------

/// The area a lot fronting road `road` at `p` is in: the road's own, else the area whose box is nearest.
fn area_at(draft: &NeighbourhoodDraft, road: i64, [x, z]: Pt) -> f64 {
    if let Some(own) = road_at(&draft.roads, road).and_then(|r| r.area) {
        return own;
    }
    let mut best = 0.0;
    let mut far = f64::INFINITY;
    for (i, a) in draft
        .open
        .as_ref()
        .map(|o| o.areas.as_slice())
        .unwrap_or(&[])
        .iter()
        .enumerate()
    {
        let d = off_rect(&super::rect(a.x, a.z, a.w, a.d), [x, z]);
        if d < far {
            best = i as f64;
            far = d;
        }
    }
    best
}

/// The middle of area `a`'s box, else of the world.
fn middle_of(draft: &NeighbourhoodDraft, a: f64) -> Pt {
    match draft.open.as_ref().and_then(|o| o.areas.get(a as usize)) {
        Some(area) => [area.x + area.w / 2.0, area.z + area.d / 2.0],
        None => [draft.width / 2.0, draft.depth / 2.0],
    }
}

/// What `namer_in` names from: the content's last names, the area's streets (no trails), its name and size.
struct NamerParts {
    last: Vec<String>,
    streets: Vec<String>,
    town: String,
    size: client_base::protocol_town::TownSize,
}

fn namer_parts(draft: &NeighbourhoodDraft, content: &Content, area: f64) -> NamerParts {
    let last = if content.names.last.is_empty() {
        vec!["Smith".to_string()]
    } else {
        content.names.last.clone()
    };
    let streets = draft
        .roads
        .iter()
        .filter(|r| r.area == Some(area))
        .filter_map(|r| r.name.clone())
        .filter(|n| !n.is_empty() && !n.contains("Trail") && !n.contains("Path"))
        .collect();
    let town = draft
        .open
        .as_ref()
        .and_then(|o| o.areas.get(area as usize))
        .map_or(draft.name.clone(), |a| a.name.clone());
    NamerParts {
        last,
        streets,
        town,
        size: draft_area_size(draft, area),
    }
}

fn namer_of<'a>(
    p: &'a NamerParts,
    rand: &'a mut dyn FnMut() -> f64,
    taken: &'a mut HashSet<String>,
) -> Namer<'a> {
    namer_for(rand, &p.town, p.size, &p.last, &p.streets, taken)
}

/// `draft` with named place lot `slot` called as its place is (a farm shop keeps its farm's name), drawn from `rand`:
/// no other lot's name nor another place's. A lot that is no named place's is left as it is.
pub fn with_place_name(
    draft: &NeighbourhoodDraft,
    content: &Content,
    slot: usize,
    rand: &mut dyn FnMut() -> f64,
) -> NeighbourhoodDraft {
    let Some(s) = draft.slots.get(slot) else {
        return draft.clone();
    };
    let what = if is_place_lot(s.kind, &s.template) {
        place_of_template(&s.template)
    } else {
        None
    };
    let Some(what) = what else {
        return draft.clone();
    };
    let mut taken: HashSet<String> = draft
        .open
        .as_ref()
        .and_then(|o| o.places.as_ref())
        .into_iter()
        .flatten()
        .filter(|q| q.plot != slot as f64)
        .map(|q| q.name.clone())
        .chain(
            draft
                .slots
                .iter()
                .filter(|q| q.index != slot as f64)
                .map(|q| q.name.clone()),
        )
        .collect();
    let parts = namer_parts(draft, content, s.area.unwrap_or(0.0));
    let mut namer = namer_of(&parts, rand, &mut taken);
    let name = if what == PlaceWhat::Zone(crate::places::ZoneKind::Farm) {
        let own = s.name.clone();
        namer.unique(&mut |_| own.clone())
    } else {
        lot_name(&s.template, &mut namer).unwrap_or_else(|| s.name.clone())
    };
    if name == s.name {
        return draft.clone();
    }
    let mut out = draft.clone();
    for q in out.slots.iter_mut() {
        if q.index == slot as f64 {
            q.name = name.clone();
        }
    }
    out
}

/// `draft` with the place of public lot `slot` put in, in place of the one it had. Its name is the lot's, else, if
/// another place has it, with its area's name before it, else numbered.
pub fn with_lot_place(
    draft: &NeighbourhoodDraft,
    t: &Templates,
    content: &Content,
    slot: usize,
) -> NeighbourhoodDraft {
    let Some(open) = draft.open.as_ref() else {
        return draft.clone();
    };
    let Some(places) = open.places.as_ref() else {
        return draft.clone();
    };
    let had = places.iter().position(|q| q.plot == slot as f64);
    let s = &draft.slots[slot];
    let mut taken: HashSet<String> = places
        .iter()
        .enumerate()
        .filter(|(i, _)| Some(*i) != had)
        .map(|(_, q)| q.name.clone())
        .collect();
    let parts = namer_parts(draft, content, s.area.unwrap_or(0.0));
    let mut rand = stream(0.0);
    let mut namer = namer_of(&parts, &mut rand, &mut taken);
    let place = slot_place(
        &draft.name,
        &open.areas,
        t,
        &content.career_categories,
        s,
        Some(&mut namer),
    );
    let mut places = places.clone();
    match had {
        None => places.push(place),
        Some(i) => places[i] = place,
    }
    let mut out = draft.clone();
    out.open.as_mut().unwrap().places = Some(places);
    out
}

/// `draft` with the tag of lot `slot`'s place (if it has one) moved to it as it now stands, its area with it.
fn place_follows(draft: NeighbourhoodDraft, t: &Templates, slot: usize) -> NeighbourhoodDraft {
    let at = draft
        .open
        .as_ref()
        .and_then(|o| o.places.as_ref())
        .and_then(|p| p.iter().position(|q| q.plot == slot as f64));
    let Some(at) = at else { return draft };
    let s = draft.slots[slot].clone();
    let mut out = draft;
    let places = out.open.as_mut().unwrap().places.as_mut().unwrap();
    let old = &places[at];
    let r = plot_rect(t, &s);
    let front = [[0.5, 0.0], [0.0, 0.5], [0.5, 1.0], [1.0, 0.5]][s.facing as usize];
    let (x, z) = if matches!(old.kind, PlaceKind::Park | PlaceKind::Outdoor) {
        (r.x + r.w / 2.0, r.z + r.d / 2.0)
    } else {
        (r.x + r.w * front[0], r.z + r.d * front[1])
    };
    places[at] = TownPlace {
        x: r2(x),
        z: r2(z),
        area: s.area.unwrap_or(0.0),
        ..old.clone()
    };
    out
}

/// How high an outdoor lot's ground is levelled (m): the land's height at its middle, where the draft has its land.
fn pad_of(draft: &NeighbourhoodDraft, t: &Templates, s: &PlotSlot) -> f64 {
    let r = plot_rect(t, s);
    match draft.open.as_ref().and_then(|o| o.land.as_ref()) {
        Some(land) => js::round(height_at(land, r.x + r.w / 2.0, r.z + r.d / 2.0) * 10.0) / 10.0,
        None => 0.0,
    }
}

/// The trail into outdoor lot `s` from the road it fronts (`f`): from the road's middle to a metre inside its front.
fn trail_into(draft: &NeighbourhoodDraft, t: &Templates, s: &PlotSlot, f: &Frontage) -> RoadPlan {
    let [fx, fz] = front_of(t, s);
    let [nx, nz] = f.n;
    let names: Vec<&str> = draft
        .roads
        .iter()
        .filter_map(|r| r.name.as_deref())
        .collect();
    let mut name = format!("{} Trail", s.name);
    if names.contains(&name.as_str()) {
        name = format!("{} Path", s.name);
    }
    let mut k = 2;
    while names.contains(&name.as_str()) {
        name = format!("{} Trail {k}", s.name);
        k += 1;
    }
    RoadPlan {
        points: vec![[r2(f.p[0]), r2(f.p[1])], [r2(fx + nx), r2(fz + nz)]],
        width: TRAIL_WIDTH,
        ends: [RoadEnd::Join, RoadEnd::Dead],
        kind: Some(RoadKind::Trail),
        name: Some(name),
        area: Some(s.area.unwrap_or(0.0)),
        lots: None,
        island: None,
        bridge: None,
        bridges: None,
        oneway: None,
        raised: None,
        crosses: None,
    }
}

/// The trail leading to outdoor lot `slot` alone, or None: what goes when the lot moves.
fn own_trail(draft: &NeighbourhoodDraft, t: &Templates, slot: usize) -> Option<usize> {
    let r = plot_rect(t, &draft.slots[slot]);
    draft.roads.iter().enumerate().position(|(i, road)| {
        if road.kind != Some(RoadKind::Trail) {
            return false;
        }
        let end = road.points[road.points.len() - 1];
        if off_rect(&r, end) > 6.0 {
            return false;
        }
        if draft
            .slots
            .iter()
            .any(|s| s.index != slot as f64 && off_rect(&plot_rect(t, s), end) <= 6.0)
        {
            return false;
        }
        !draft.roads.iter().enumerate().any(|(j, o)| {
            j != i
                && [o.points[0], o.points[o.points.len() - 1]]
                    .iter()
                    .any(|&[x, z]| client_base::pmath::hypot(x - end[0], z - end[1]) < 3.0)
        })
    })
}

/// The draft lot `slot` is moved on: `draft`, or without the outdoor spot's own trail (its index).
fn move_base(
    draft: &NeighbourhoodDraft,
    t: &Templates,
    slot: usize,
) -> (NeighbourhoodDraft, Option<usize>) {
    let trail = if draft
        .slots
        .get(slot)
        .is_some_and(|s| s.kind == SlotKind::Outdoor)
    {
        own_trail(draft, t, slot)
    } else {
        None
    };
    match trail {
        None => (draft.clone(), None),
        Some(k) => {
            let mut base = draft.clone();
            base.roads.remove(k);
            (base, Some(k))
        }
    }
}

// ---- what goes on a new lot ----------------------------------------------------------------------

/// The public places (not the outdoor ones, nor the named places' buildings) a lot of `frame` can be.
pub fn public_choices(t: &Templates, frame: Option<Dims>) -> Vec<String> {
    let frame = frame.unwrap_or(t.plot);
    t.parks
        .iter()
        .filter(|p| {
            let lot = p.lot.unwrap_or(t.plot);
            !matches!(
                p.kind,
                Some(crate::town_types::PublicKind::Outdoor)
                    | Some(crate::town_types::PublicKind::Place)
            ) && lot.width == frame.width
                && lot.depth == frame.depth
        })
        .map(|p| p.id.clone())
        .collect()
}

fn lot_size_of(name: &str) -> Option<LotSize> {
    Some(match name {
        "small" => LotSize::Small,
        "medium" => LotSize::Medium,
        "large" => LotSize::Large,
        "farm" => LotSize::Farm,
        "terrace" => LotSize::Terrace,
        _ => return None,
    })
}

fn garden_of(name: &str) -> Option<GardenSize> {
    Some(match name {
        "tight" => GardenSize::Tight,
        "snug" => GardenSize::Snug,
        "roomy" => GardenSize::Roomy,
        _ => return None,
    })
}

/// What `choice` puts on a new lot at road spot `at`, drawn from `seed`, or why it can't be.
fn unplaced_of(
    draft: &NeighbourhoodDraft,
    t: &Templates,
    choice: &LotChoice,
    seed: f64,
    at: RoadSpot,
) -> Result<Unplaced, String> {
    let mut rand = stream(seed);
    let blank = |kind: SlotKind,
                 template: String,
                 name: String,
                 lot: LotSize,
                 w: Option<f64>,
                 d: Option<f64>| Unplaced {
        kind,
        area: None,
        template,
        name,
        lot: Some(lot),
        w,
        d,
        garden: None,
        anchor: None,
        farm: None,
        dress: None,
        upper: None,
    };
    let garden = |rand: &mut dyn FnMut() -> f64| {
        weighted(&mut || rand(), &spec_for(draft).gardens)
            .and_then(|g| garden_of(&g))
            .unwrap_or(GardenSize::Roomy)
    };
    match choice {
        LotChoice::Flats => {
            let centre = frontage_at(&draft.roads, at)
                .is_ok_and(|f| in_centre(draft, [f.p[0] + f.n[0] * 10.0, f.p[1] + f.n[1] * 10.0]));
            let b = flats_for(
                t,
                if centre {
                    FlatsZone::Centre
                } else {
                    FlatsZone::Town
                },
                &mut rand,
            )
            .ok_or("This world has no buildings of flats.")?;
            let mut u = blank(
                SlotKind::Flats,
                b.template,
                b.name,
                LotSize::Medium,
                Some(b.w),
                Some(b.d),
            );
            u.dress = Some(b.dress);
            Ok(u)
        }
        LotChoice::House { size, garden: g } => {
            let g = match g {
                Some(g) => *g,
                None => garden(&mut rand),
            };
            let h = house_for(t, *size, g, &mut rand);
            let mut u = blank(SlotKind::House, h.template, String::new(), *size, h.w, h.d);
            u.garden = h.garden;
            Ok(u)
        }
        LotChoice::Farm => {
            if t.lot_sizes.as_ref().and_then(|l| l.get("farm")).is_none() {
                return Err("This world has no farm lots.".into());
            }
            let g = garden(&mut rand);
            let h = house_for(t, LotSize::Farm, g, &mut rand);
            let mut u = blank(
                SlotKind::House,
                h.template,
                String::new(),
                LotSize::Farm,
                h.w,
                h.d,
            );
            u.garden = h.garden;
            Ok(u)
        }
        LotChoice::Place { what, area } => {
            if matches!(what, PlaceWhat::Civic(c) if *c >= CIVIC.len()) {
                return Err("There is no such place.".into());
            }
            let mut u = place_unit(t, *what, draft_area_size(draft, *area), &mut rand, false)?;
            u.area = Some(*area);
            Ok(u)
        }
        LotChoice::Public {
            kind: asked,
            template,
        } => {
            let Some(p) = t.parks.iter().find(|q| q.id == *template) else {
                return Err(format!("There is no public place \"{template}\"."));
            };
            use crate::town_types::PublicKind;
            let kind = match p.kind {
                Some(PublicKind::Outdoor) => SlotKind::Outdoor,
                Some(PublicKind::Shop) => SlotKind::Shop,
                _ => SlotKind::Park,
            };
            if kind != *asked {
                let word = match asked {
                    SlotKind::Outdoor => "place out of doors",
                    SlotKind::Shop => "shop",
                    _ => "park",
                };
                return Err(format!("{} is not a {word}.", p.name));
            }
            let frame = if kind == SlotKind::Outdoor {
                p.lot.unwrap_or(t.plot)
            } else {
                t.plot
            };
            Ok(blank(
                kind,
                p.id.clone(),
                p.name.clone(),
                LotSize::Medium,
                Some(frame.width),
                Some(frame.depth),
            ))
        }
    }
}

/// A farm's name not yet in `draft`.
fn farm_name(
    draft: &NeighbourhoodDraft,
    content: &Content,
    rand: &mut dyn FnMut() -> f64,
) -> String {
    let taken: HashSet<&str> = draft.slots.iter().map(|s| s.name.as_str()).collect();
    let words: Vec<String> = content
        .names
        .worlds
        .as_ref()
        .and_then(|w| w.get("farm"))
        .map(|n| n.start.clone())
        .unwrap_or_else(|| vec!["Meadow".into(), "Barley".into(), "Clover".into()]);
    let words = crate::town::shuffled(&words, rand);
    if let Some(free) = words
        .iter()
        .map(|w| format!("{w} Farm"))
        .find(|n| !taken.contains(n.as_str()))
    {
        return free;
    }
    let mut k = 2;
    while taken.contains(format!("{} Farm {k}", words[0]).as_str()) {
        k += 1;
    }
    format!("{} Farm {k}", words[0])
}

// ---- the edits -------------------------------------------------------------------------------------

/// Where a lot would go at road spot `at` (`what`: a new lot, its house drawn from `seed`, or a lot being moved), or
/// why it can't go there.
pub fn can_place(
    draft: &NeighbourhoodDraft,
    t: &Templates,
    at: RoadSpot,
    what: &LotWhat,
    seed: f64,
) -> Result<LotFit, String> {
    let lot_fit = |f: Fit, about: Option<String>| LotFit {
        x: f.r.x,
        z: f.r.z,
        w: f.r.w,
        d: f.r.d,
        facing: f.facing,
        about,
    };
    match what {
        LotWhat::Slot(slot) => {
            let Some(s) = draft.slots.get(*slot) else {
                return Err("There is no such lot.".into());
            };
            if s.lot == Some(LotSize::Terrace) {
                return Err("A terraced house stays in its row.".into());
            }
            let (base, trail) = move_base(draft, t, *slot);
            let at = match trail {
                Some(k) if at.road == k as i64 => {
                    return Err("A footpath has no lots along it.".into());
                }
                Some(k) if at.road > k as i64 => RoadSpot {
                    road: at.road - 1,
                    ..at
                },
                _ => at,
            };
            fit_at(&base, t, at, &unplaced(s), Some(*slot)).map(|f| lot_fit(f, None))
        }
        LotWhat::New(choice) => {
            let u = unplaced_of(draft, t, choice, seed, at)?;
            let fit = fit_at(draft, t, at, &u, None)?;
            let about = if u.kind == SlotKind::Flats {
                flats_template(t, &u.template, &[]).map(|f| f.description)
            } else {
                None
            };
            Ok(lot_fit(fit, about))
        }
    }
}

/// `draft` with a lot of `choice` at `at`, its house drawn from `seed`: where `can_place` says it fits (see the TS's
/// `addLot`).
pub fn add_lot(
    draft: &NeighbourhoodDraft,
    t: &Templates,
    content: &Content,
    at: RoadSpot,
    choice: &LotChoice,
    seed: f64,
) -> Edited {
    let u0 = unplaced_of(draft, t, choice, seed, at)?;
    let fit = fit_at(draft, t, at, &u0, None)?;
    let mut rand = stream((js::to_uint32(seed) ^ 0x5bd1_e995) as f64);
    let area = match choice {
        LotChoice::Place { area, .. } => *area,
        _ => area_at(draft, at.road, fit.f.p),
    };
    let mut u = Unplaced {
        area: Some(area),
        ..u0.clone()
    };
    if u0.lot == Some(LotSize::Farm) {
        u.name = farm_name(draft, content, &mut rand);
    }
    if u0.kind == SlotKind::Outdoor {
        let area_name = draft
            .open
            .as_ref()
            .and_then(|o| o.areas.get(area as usize))
            .map_or(draft.name.clone(), |a| a.name.clone());
        u.name = format!("{area_name} {}", u0.name);
    }
    // (Put down by the generator's own placer: a farm's fields and farmyard drawn round its house.)
    let mut placer = LotPlacer::new(
        content,
        t,
        town_ground(draft, t, None),
        &draft.roads,
        [0.0, 0.0],
        true,
    );
    let i = placer.put(
        &u,
        At {
            x: fit.r.x,
            z: fit.r.z,
            facing: fit.facing,
            anchor: fit.anchor,
        },
        Some(&fit.f),
        None,
        &mut rand,
    );
    let slot = PlotSlot {
        index: draft.slots.len() as f64,
        ..placer.slots[i].clone()
    };
    let index = draft.slots.len();
    let mut with = draft.clone();
    with.slots.push(slot.clone());
    let mut next = with_place_name(&with, content, index, &mut rand);
    if slot.kind != SlotKind::House && slot.kind != SlotKind::Flats {
        next = with_lot_place(&next, t, content, index);
    }
    if slot.kind == SlotKind::Outdoor && next.open.is_some() {
        let trail = trail_into(&next, t, &slot, &fit.f);
        let pad = pad_of(&next, t, &slot);
        next.roads.push(trail);
        if let Some(o) = next.open.as_mut() {
            o.pads.insert(index as u32, pad);
        }
    }
    if slot.kind == SlotKind::House {
        next = renumber(&next, t, &[at.road]);
    }
    made(next)
}

/// `draft` with the lot on `slot` moved to `at`, keeping its house, garden, kind, farm and household (see the TS's
/// `moveLot`).
pub fn move_lot(draft: &NeighbourhoodDraft, t: &Templates, slot: usize, at: RoadSpot) -> Edited {
    let Some(old) = draft.slots.get(slot) else {
        return Err("There is no such lot.".into());
    };
    if old.lot == Some(LotSize::Terrace) {
        return Err("A terraced house stays in its row.".into());
    }
    let from = entries_of(draft, t).get(slot).map_or(-1, |e| e.road);
    let (base, trail) = move_base(draft, t, slot);
    if trail.is_some_and(|k| at.road == k as i64) {
        return Err("A footpath has no lots along it.".into());
    }
    let to = match trail {
        Some(k) if at.road > k as i64 => at.road - 1,
        _ => at.road,
    };
    let left = if trail.is_some() { -1 } else { from };
    let fit = fit_at(
        &base,
        t,
        RoadSpot { road: to, ..at },
        &unplaced(old),
        Some(slot),
    )?;
    let area = area_at(&base, to, fit.f.p);
    let moved = PlotSlot {
        x: fit.r.x,
        z: fit.r.z,
        facing: fit.facing,
        anchor: fit.anchor,
        area: Some(area),
        ..old.clone()
    };
    let mut next = base;
    for s in next.slots.iter_mut() {
        if s.index == slot as f64 {
            *s = moved.clone();
        }
    }
    next = place_follows(next, t, slot);
    if moved.kind == SlotKind::Outdoor && next.open.is_some() {
        let trail = trail_into(&next, t, &moved, &fit.f);
        let pad = pad_of(&next, t, &moved);
        next.roads.push(trail);
        if let Some(o) = next.open.as_mut() {
            o.pads.insert(slot as u32, pad);
        }
    }
    if moved.kind == SlotKind::House {
        let roads: Vec<i64> = if left >= 0 && left != to {
            vec![left, to]
        } else {
            vec![to]
        };
        next = renumber(&next, t, &roads);
    }
    made(next)
}

/// `draft` with homes along road `road`, drawn from `seed`: the world's lot mix at its gaps, as many as its frontage
/// holds, nearest its area's middle first, off the corners and tight bends, none in a town centre. Refused if none
/// fits.
pub fn fill_street(
    draft: &NeighbourhoodDraft,
    t: &Templates,
    content: &Content,
    road: usize,
    seed: f64,
) -> Edited {
    let r = draft.roads.get(road);
    if let Some(no) = no_lots_on(r, r.and_then(|r| r.lots).unwrap_or(1)) {
        return Err(no.into());
    }
    let r = r.unwrap();
    let spec = spec_for(draft);
    let mut rand = stream(seed);
    let ls = lengths(&r.points);
    let mid = crate::roads::point_at(&r.points, ls[ls.len() - 1] / 2.0, &ls).p;
    let area = area_at(draft, road as i64, mid);
    let centre = middle_of(draft, area);
    let meets = meets_of(&draft.roads);
    let frontage: Vec<Frontage> = frontage_of(&draft.roads, Some(&[road]), centre, &mut rand)
        .into_iter()
        .filter(|f| {
            off_corners(&draft.roads, &meets, road, f.s)
                && !in_centre(draft, [f.p[0] + f.n[0] * 10.0, f.p[1] + f.n[1] * 10.0])
        })
        .collect();
    let mut placer = LotPlacer::new(
        content,
        t,
        town_ground(draft, t, None),
        &draft.roads,
        spec.gaps,
        true,
    );
    // A few homes at a time, until a batch finds no room at all (the frontage is full).
    let batch = SizeSpec {
        lots: 4.0,
        places: Some([0.0, 0.0]),
        farms: Some([0.0, 0.0]),
        ..spec.town.clone()
    };
    let mut k = 0;
    while !frontage.is_empty() && k < 40 {
        let before = placer.slots.len();
        let wanted = wanted_lots(content, t, &spec, &batch, &mut rand, false, &[]);
        placer.place(&wanted, &frontage, &[], centre, Some(area), true, &mut rand);
        if placer.slots.len() == before {
            break;
        }
        k += 1;
    }
    if placer.slots.is_empty() {
        return Err("There is no room for homes along it.".into());
    }
    let n = draft.slots.len();
    let mut next = draft.clone();
    next.slots
        .extend(placer.slots.iter().enumerate().map(|(k, s)| PlotSlot {
            index: (n + k) as f64,
            ..s.clone()
        }));
    made(renumber(&next, t, &[road as i64]))
}

/// `draft` with house `template` on lot `slot` in the lot it cuts for it, its front kept where it was; refused where
/// it doesn't fit there or no car could drive out.
fn refit(draft: &NeighbourhoodDraft, t: &Templates, slot: usize, template: &str) -> Edited {
    let old = &draft.slots[slot];
    let Some(h) = house_template(t, template, None) else {
        return Err("There is no such house.".into());
    };
    let generated = template.starts_with("gen:");
    let parts: Vec<&str> = template.split(':').collect();
    let size = if generated {
        parts.get(1).and_then(|s| lot_size_of(s))
    } else {
        Some(old.lot.unwrap_or(LotSize::Medium))
    };
    let Some(size) = size else {
        return Err("There is no such house.".into());
    };
    if !generated && !fits_lot(t, &h, size) {
        return Err("That house does not fit a lot of this size.".into());
    }
    // (A generated house's lot is cut to it; a fixed layout's is its size's.)
    let mut s = PlotSlot {
        template: template.to_string(),
        lot: Some(size),
        w: None,
        d: None,
        garden: None,
        ..old.clone()
    };
    if let Some(lot) = h.lot {
        s.w = Some(lot.width);
        s.d = Some(lot.depth);
    }
    if generated && let Some(g) = parts.get(3).and_then(|g| garden_of(g)) {
        s.garden = Some(g);
    }
    let was = plot_rect(t, old);
    let now = plot_rect(t, &s);
    // The front stays on the street, its middle where it was cut round (`anchor`).
    let front = [was.z, was.x, was.z + was.d, was.x + was.w][old.facing as usize];
    let odd = (old.facing as u8) % 2 == 1;
    let anchor = old.anchor.unwrap_or(if odd {
        was.z + was.d / 2.0
    } else {
        was.x + was.w / 2.0
    });
    let at = fronting(old.facing, front, anchor, now.w, now.d);
    if !free_beyond(&town_ground(draft, t, Some(slot)), &at, &was) {
        return Err("There is no room for it here.".into());
    }
    s.x = at.x;
    s.z = at.z;
    s.anchor = Some(anchor);
    if !drives_out(
        &draft.roads,
        t,
        &unplaced(&s),
        At {
            x: s.x,
            z: s.z,
            facing: s.facing,
            anchor: s.anchor,
        },
    ) {
        return Err("A car could not turn out of its driveway onto the road here.".into());
    }
    let mut next = draft.clone();
    for q in next.slots.iter_mut() {
        if q.index == slot as f64 {
            *q = s.clone();
        }
    }
    made(next)
}

/// Whether lot `r`, cut again from `was`, is clear a metre inside the land's edge past what it took already.
fn free_beyond(ground: &Ground, r: &Rect, was: &Rect) -> bool {
    if r.x < 1.0
        || r.z < 1.0
        || r.x + r.w > ground.w as f64 - 1.0
        || r.z + r.d > ground.d as f64 - 1.0
    {
        return false;
    }
    let mut z = r.z;
    while z < r.z + r.d {
        let mut x = r.x;
        while x < r.x + r.w {
            let own = x >= was.x && x < was.x + was.w && z >= was.z && z < was.z + was.d;
            if !own && ground.taken_at(x + 0.5, z + 0.5) {
                return false;
            }
            x += 1.0;
        }
        z += 1.0;
    }
    true
}

/// `draft` with another house (`template`) on home `slot`, its lot cut for it with its front where it was. Not a
/// farm's or a terraced house's.
pub fn another_house(
    draft: &NeighbourhoodDraft,
    t: &Templates,
    slot: usize,
    template: &str,
) -> Edited {
    let Some(old) = draft.slots.get(slot).filter(|s| s.kind == SlotKind::House) else {
        return Err("That is not a home.".into());
    };
    if old.lot == Some(LotSize::Farm) {
        return Err("A farm keeps its farmhouse.".into());
    }
    if old.lot == Some(LotSize::Terrace) {
        return Err("A terraced house stays in its row.".into());
    }
    if old.template == template {
        return Err("That house is there already.".into());
    }
    if template.starts_with("gen:")
        && !matches!(
            template.split(':').nth(1),
            Some("small" | "medium" | "large")
        )
    {
        return Err("That house is not a home of its own.".into());
    }
    refit(draft, t, slot, template)
}

/// `draft` with the garden on home `slot` made `garden`: its lot cut again round the same house with its front where
/// it was. A generated house's only; not a farm's or a terraced house's.
pub fn set_garden(
    draft: &NeighbourhoodDraft,
    t: &Templates,
    slot: usize,
    garden: GardenSize,
) -> Edited {
    let Some(old) = draft.slots.get(slot).filter(|s| s.kind == SlotKind::House) else {
        return Err("That is not a home.".into());
    };
    if old.lot == Some(LotSize::Farm) {
        return Err("A farm's garden is its fields.".into());
    }
    if old.lot == Some(LotSize::Terrace) {
        return Err("A terraced house stays in its row.".into());
    }
    if !old.template.starts_with("gen:") {
        return Err("This house has a garden of its own size.".into());
    }
    if old.garden == Some(garden) {
        return Err("It has that garden already.".into());
    }
    match refit(draft, t, slot, &with_garden_id(&old.template, garden)) {
        Err(e) if e == "There is no room for it here." => {
            Err("There is no room for that garden here.".into())
        }
        other => other,
    }
}

/// A generated house's id with another garden.
pub fn with_garden_id(template: &str, garden: GardenSize) -> String {
    let parts: Vec<&str> = template.split(':').collect();
    let size = parts
        .get(1)
        .and_then(|s| lot_size_of(s))
        .unwrap_or(LotSize::Medium);
    generated_id(
        size,
        js::to_number(parts.get(2).copied().unwrap_or("")),
        Some(garden),
    )
}

/// Whether a lot is a park (its place one: the town park, a playground; not a market).
fn is_park(s: &PlotSlot) -> bool {
    s.kind == SlotKind::Park && lot_place_kind(s.kind, &s.template) == PlaceKind::Park
}

/// `draft` with the public lot on `slot` made another public place of its size (`template`, one of
/// `public_choices`). The town's last park stays one.
pub fn swap_place(
    draft: &NeighbourhoodDraft,
    t: &Templates,
    content: &Content,
    slot: usize,
    template: &str,
) -> Edited {
    let Some(old) = draft
        .slots
        .get(slot)
        .filter(|s| matches!(s.kind, SlotKind::Park | SlotKind::Shop))
    else {
        return Err("That is not a public place.".into());
    };
    if is_place_lot(old.kind, &old.template) {
        return Err("A named place's lot is built for it.".into());
    }
    if old.template == template {
        return Err("It is that place already.".into());
    }
    let p = t.parks.iter().find(|q| q.id == template);
    let Some(p) = p.filter(|_| {
        public_choices(t, Some(slot_dims(t, old)))
            .iter()
            .any(|c| c == template)
    }) else {
        return Err("That place does not go on a lot of this size.".into());
    };
    let kind = if p.kind == Some(crate::town_types::PublicKind::Shop) {
        SlotKind::Shop
    } else {
        SlotKind::Park
    };
    let s = PlotSlot {
        kind,
        template: template.to_string(),
        name: p.name.clone(),
        ..old.clone()
    };
    if is_park(old)
        && !is_park(&s)
        && !draft
            .slots
            .iter()
            .any(|q| q.index != slot as f64 && is_park(q))
    {
        return Err("The town keeps its last park.".into());
    }
    let mut next = draft.clone();
    next.slots[slot] = s;
    made(with_lot_place(&next, t, content, slot))
}

// ---- civic places ---------------------------------------------------------------------------------

/// A civic place's lot made one of another size is tried this far apart (m) along its road.
const SWAP_STEP: f64 = 2.0;

/// Which civic place lot `s` is (an index into `CIVIC`), or -1.
pub fn civic_of_lot(s: Option<&PlotSlot>) -> i64 {
    match s
        .filter(|s| is_place_lot(s.kind, &s.template))
        .and_then(|s| place_of_template(&s.template))
    {
        Some(PlaceWhat::Civic(c)) => c as i64,
        _ => -1,
    }
}

/// A civic place a lot may become: its index into `CIVIC` and its card label.
#[derive(Clone, Debug, PartialEq)]
pub struct CivicSwap {
    pub civic: usize,
    pub label: &'static str,
}

/// The civic places civic place lot `slot` may become: those its area doesn't have yet, of its area's size, by need.
pub fn civic_swaps(draft: &NeighbourhoodDraft, slot: usize) -> Vec<CivicSwap> {
    let s = draft.slots.get(slot);
    let was = civic_of_lot(s);
    if was < 0 {
        return Vec::new();
    }
    let area = s.unwrap().area.unwrap_or(0.0);
    let others: Vec<&TownPlace> = draft
        .open
        .as_ref()
        .and_then(|o| o.places.as_ref())
        .into_iter()
        .flatten()
        .filter(|p| p.area == area && p.plot != slot as f64)
        .collect();
    let mut has: HashSet<i64> = HashSet::from([was]);
    has.extend(others.iter().map(|p| civic_of(Some(p)) as i64));
    has.extend(
        draft
            .slots
            .iter()
            .filter(|q| q.area.unwrap_or(0.0) == area && q.index != slot as f64)
            .map(|q| civic_of_lot(Some(q))),
    );
    let size = draft_area_size(draft, area);
    let open: Vec<usize> = (0..CIVIC.len())
        .filter(|&i| !has.contains(&(i as i64)) && !civic_too_big(&CIVIC[i], size))
        .collect();
    let employed: HashSet<String> = others
        .iter()
        .flat_map(|p| p.work.iter().flatten().cloned())
        .collect();
    by_need(&open, &employed)
        .into_iter()
        .map(|civic| CivicSwap {
            civic,
            label: civic_label(&CIVIC[civic], size),
        })
        .collect()
}

/// `draft` with civic place lot `slot` made civic place `civic` (see the TS's `swapCivic`).
pub fn swap_civic(
    draft: &NeighbourhoodDraft,
    t: &Templates,
    content: &Content,
    slot: usize,
    civic: usize,
    seed: f64,
) -> Edited {
    let old = draft.slots.get(slot);
    let was = civic_of_lot(old);
    if was < 0 {
        return Err("That is not a civic place.".into());
    }
    let old = old.unwrap();
    let Some(c) = CIVIC.get(civic) else {
        return Err("There is no such civic place.".into());
    };
    let area = old.area.unwrap_or(0.0);
    let size = draft_area_size(draft, area);
    let label = civic_label(c, size).to_lowercase();
    if was as usize == civic {
        return Err(format!("It is a {label} already."));
    }
    let wh = draft
        .open
        .as_ref()
        .and_then(|o| o.areas.get(area as usize))
        .map_or(draft.name.clone(), |a| a.name.clone());
    if civic_too_big(c, size) {
        return Err(format!("{wh} is too small for a {label}."));
    }
    if !civic_swaps(draft, slot).iter().any(|k| k.civic == civic) {
        return Err(format!("{wh} has a {label} already."));
    }
    let mut rand = stream(seed);
    let mut u = place_unit(t, PlaceWhat::Civic(civic), size, &mut rand, false)?;
    u.area = Some(area);
    let old_place = draft
        .open
        .as_ref()
        .and_then(|o| o.places.as_ref())
        .and_then(|p| p.iter().find(|p| p.plot == slot as f64));
    let extra: Vec<String> = old_place
        .and_then(|p| p.work.clone())
        .unwrap_or_default()
        .into_iter()
        .filter(|w| !CIVIC[was as usize].work.contains(&w.as_str()))
        .collect();
    let (a, b) = (slot_dims(t, old), slot_dims(t, &u));
    let mut at = slot;
    let mut cleared = Vec::new();
    let mut next;
    if a.width == b.width && a.depth == b.depth {
        // The same lot, built from the other layout.
        next = draft.clone();
        let s = &mut next.slots[slot];
        s.template = u.template.clone();
        s.name = u.name.clone();
        if u.dress.is_some() {
            s.dress = u.dress.clone();
        }
    } else {
        // Taken up, and put down where it met its road, else as near there along it as it fits.
        let spot = entries_of(draft, t)[slot];
        let without = remove_lots(draft, &BTreeSet::from([slot]));
        let mut fit: Option<Result<Fit, String>> = None;
        let mut k = 0.0;
        while spot.road >= 0 && k <= b.width / 2.0 && !matches!(fit, Some(Ok(_))) {
            let tries: Vec<f64> = if k != 0.0 {
                vec![spot.s + k, spot.s - k]
            } else {
                vec![spot.s]
            };
            for s in tries {
                let f = fit_at(&without, t, RoadSpot { s, ..spot }, &u, None);
                let ok = f.is_ok();
                fit = Some(f);
                if ok {
                    break;
                }
            }
            k += SWAP_STEP;
        }
        let Some(Ok(fit)) = fit else {
            return Err(format!("There is no room for the {label} here."));
        };
        let mut placer = LotPlacer::new(
            content,
            t,
            town_ground(&without, t, None),
            &without.roads,
            [0.0, 0.0],
            true,
        );
        let i = placer.put(
            &u,
            At {
                x: fit.r.x,
                z: fit.r.z,
                facing: fit.facing,
                anchor: fit.anchor,
            },
            Some(&fit.f),
            None,
            &mut rand,
        );
        let s = PlotSlot {
            index: without.slots.len() as f64,
            ..placer.slots[i].clone()
        };
        at = without.slots.len();
        next = without;
        next.slots.push(s);
        cleared = vec![slot];
    }
    next = with_lot_place(
        &with_place_name(&next, content, at, &mut rand),
        t,
        content,
        at,
    );
    if !extra.is_empty()
        && let Some(places) = next.open.as_mut().and_then(|o| o.places.as_mut())
    {
        for p in places.iter_mut().filter(|p| p.plot == at as f64) {
            let mut work = p.work.clone().unwrap_or_default();
            for w in &extra {
                if !work.contains(w) {
                    work.push(w.clone());
                }
            }
            p.work = Some(work);
            if let Some(h) = &p.hours {
                p.hours = Some(hours_for(h, &extra, &content.career_categories));
            }
        }
    }
    Ok(Made::of(next, cleared))
}

// ---- numbering and removal -------------------------------------------------------------------------

/// `draft` with the houses along `roads` numbered again as `LotPlacer.number` numbers them: by where each meets its
/// road, odd on the road's left and even on its right, from its start; farms keep their names.
pub fn renumber(draft: &NeighbourhoodDraft, t: &Templates, roads: &[i64]) -> NeighbourhoodDraft {
    let spots = entries_of(draft, t);
    let mut named: BTreeMap<usize, String> = BTreeMap::new();
    let mut seen: Vec<i64> = Vec::new();
    for &r in roads {
        if seen.contains(&r) {
            continue;
        }
        seen.push(r);
        let Some(name) = road_at(&draft.roads, r).and_then(|x| x.name.clone()) else {
            continue;
        };
        let mut along: Vec<(usize, RoadSpot)> = draft
            .slots
            .iter()
            .enumerate()
            .filter(|(i, s)| {
                s.kind == SlotKind::House && s.lot != Some(LotSize::Farm) && spots[*i].road == r
            })
            .map(|(i, _)| (i, spots[i]))
            .collect();
        along.sort_by(|a, b| {
            a.1.s
                .partial_cmp(&b.1.s)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        for side in [1i8, -1] {
            for (k, (i, _)) in along.iter().filter(|a| a.1.side == side).enumerate() {
                named.insert(
                    *i,
                    format!("{} {name}", k * 2 + if side > 0 { 1 } else { 2 }),
                );
            }
        }
    }
    if !named.iter().any(|(&i, n)| draft.slots[i].name != *n) {
        return draft.clone();
    }
    let mut out = draft.clone();
    for (i, n) in named {
        out.slots[i].name = n;
    }
    out
}

/// Whether lot `s` is somebody's home, or holds homes.
fn holds_homes(s: &PlotSlot) -> bool {
    s.kind == SlotKind::House || !flats_id_of(s).is_empty()
}

/// Why the lots on `lots` (slot indices) may not all go from `draft`, or None: the town keeps its last home and its
/// last park.
pub fn removal_refused(draft: &NeighbourhoodDraft, lots: &BTreeSet<usize>) -> Option<&'static str> {
    let left: Vec<&PlotSlot> = draft
        .slots
        .iter()
        .filter(|s| !lots.contains(&(s.index as usize)))
        .collect();
    if !left.iter().any(|s| holds_homes(s)) && draft.slots.iter().any(holds_homes) {
        return Some("The town keeps its last home.");
    }
    if !left.iter().any(|s| is_park(s)) && draft.slots.iter().any(is_park) {
        return Some("The town keeps its last park.");
    }
    None
}

/// `remove_lots` as an edit: refused if it would take the town's last home or last park.
pub fn remove_lots_edit(draft: &NeighbourhoodDraft, lots: &BTreeSet<usize>) -> Edited {
    if let Some(why) = removal_refused(draft, lots) {
        return Err(why.into());
    }
    Ok(Made::of(
        remove_lots(draft, lots),
        lots.iter().copied().collect(),
    ))
}

/// `draft` without the lots on `lots` (slot indices): the slots left numbered again from 0, and the households, the
/// shells, the pads, the places and the car parks that name them with them (a car park by a big place that goes stays,
/// serving none). No refusal here.
pub fn remove_lots(draft: &NeighbourhoodDraft, lots: &BTreeSet<usize>) -> NeighbourhoodDraft {
    let kept: Vec<&PlotSlot> = draft
        .slots
        .iter()
        .filter(|s| !lots.contains(&(s.index as usize)))
        .collect();
    let renumber: HashMap<usize, usize> = kept
        .iter()
        .enumerate()
        .map(|(i, s)| (s.index as usize, i))
        .collect();
    let re = |n: f64| renumber.get(&(n as usize)).map(|&i| i as f64);
    let slots = kept
        .iter()
        .enumerate()
        .map(|(i, s)| PlotSlot {
            index: i as f64,
            ..(*s).clone()
        })
        .collect();
    let households = draft
        .households
        .iter()
        .filter_map(|h| {
            re(h.slot).map(|slot| crate::town_types::DraftHousehold { slot, ..h.clone() })
        })
        .collect();
    let shells = draft.shells.as_ref().map(|list| {
        list.iter()
            .filter_map(|h| re(h.slot).map(|slot| crate::town_types::Shell { slot, ..*h }))
            .collect()
    });
    let mut out = NeighbourhoodDraft {
        slots,
        households,
        shells,
        ..draft.clone()
    };
    let Some(open) = out.open.as_mut() else {
        return out;
    };
    open.pads = open
        .pads
        .iter()
        .filter_map(|(&k, &v)| renumber.get(&(k as usize)).map(|&i| (i as u32, v)))
        .collect();
    if let Some(places) = open.places.as_mut() {
        *places = places
            .iter()
            .filter_map(|q| re(q.plot).map(|plot| TownPlace { plot, ..q.clone() }))
            .collect();
    }
    if let Some(parks) = open.car_parks.as_mut() {
        for p in parks.iter_mut() {
            if let Some(serves) = p.serves
                && re(serves) != Some(serves)
            {
                p.serves = re(serves);
            }
        }
    }
    out
}
