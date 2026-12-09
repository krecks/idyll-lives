//! The dense pass: a port of web/src/game/dense.ts. What makes a town as built up as its size wants, every building a
//! real lot on a road's frontage (`LotPlacer`): along every street, by the kinds its zone draws (`KINDS`), homes on
//! tight gardens, terrace rows, flats buildings and the compact named places. The generator runs it after the homes,
//! the named places, the parking and the orchards (`macro.ts`); Build and the build-up tool make one from a draft
//! (`DenseDraft`): every lot standing is kept, the new ones are added after them.
//!
//! The TS keeps the land a pass may lay rows on (`within`) and the corner it keeps (`corner`) in fields while `lay` and
//! `approaches` run; here they are handed down to `rows_along`. A draft's pass needs its ground handed in (`edit/ground.ts`
//! `townGround` is G-08's).

use std::collections::{HashMap, HashSet};

use client_base::content_index::Content;
use client_base::noise::between;
use client_base::pmath;
use client_base::protocol_town::{BuildingUse, TownArea, TownPlace, TownSize};

use crate::centre::Centre;
use crate::flats::{FlatsZone, flats_for, flats_over_for, floors_for, storeys_of_id};
use crate::housegen_types::GardenSize;
use crate::place_lots::{PlaceWhat, place_of_template, place_unit, slot_place};
use crate::places::{ZoneKind, draft_area_size, hours_for, kind_hours, namer_for};
use crate::roads::{Pt, RoadIndex, inside, left_of, lengths, point_at, road_meets};
use crate::town::{Ground, LotPlacer, Rand, house_for, lot_at};
use crate::town_types::{
    Frontage, LotSize, NeighbourhoodDraft, PlotSlot, Rect, SlotKind, Templates, Unplaced,
    plot_rect, slot_dims,
};

/// Where a lot stands, which sets its kinds, gaps and the corner it keeps.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Zone {
    Centre,
    Town,
    Hamlet,
}

/// One of the areas a pass is made over: its name, box, middle and roads (indices into the roads).
#[derive(Clone, Debug, PartialEq)]
pub struct DenseArea {
    pub name: String,
    pub rect: Rect,
    pub centre: Pt,
    pub roads: Vec<usize>,
}

/// What a pass over a town being generated is made from.
pub struct DenseInput<'a> {
    pub content: &'a Content,
    pub t: &'a Templates,
    pub roads: &'a [crate::roads::RoadPlan],
    /// The areas (0: the main town).
    pub areas: Vec<DenseArea>,
    /// The lots so far, and the ground they take: the pass adds its own to them.
    pub lots: LotPlacer<'a>,
    pub centres: &'a [Centre],
    /// How much of a main town's land is built over, 0..1.
    pub density: f64,
    /// How big a town the main town is (its places' names).
    pub civic: TownSize,
}

/// What a pass over a town laid already is made from (Build, the build-up tool): its draft, the templates, the content,
/// and the ground its lots go down on (`edit/ground.ts` `townGround`, or one shared with lots laid beside it).
pub struct DenseDraft<'a> {
    pub draft: &'a NeighbourhoodDraft,
    pub t: &'a Templates,
    pub content: &'a Content,
    pub ground: Ground,
}

/// Lots of a row along a road (`DensePass::rows_along`): their slots' indices, the road, how far along it the row's
/// middle is and on which side, how far back its back is, its zone, and the kinds the row was limited to.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct Row {
    pub slots: Vec<usize>,
    pub r: usize,
    pub s: f64,
    pub side: i8,
    pub back: f64,
    pub zone: Zone,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kinds: Option<Vec<BuildingUse>>,
}

/// What the land a metre along and 6 m back from the sidewalk asks for (None: nothing there).
pub type KindsAt<'k> = &'k dyn Fn(Pt) -> Option<Vec<BuildingUse>>;

/// Where along its road a row goes (`from` to `to`; the whole road if not given) and what its lots may be.
#[derive(Default)]
pub struct RowLimits<'k> {
    pub from: Option<f64>,
    pub to: Option<f64>,
    pub kinds: Option<Vec<BuildingUse>>,
    pub kinds_at: Option<KindsAt<'k>>,
}

/// The kinds by where they stand, and how often each is drawn.
fn kinds(zone: Zone) -> &'static [(BuildingUse, f64)] {
    use BuildingUse::*;
    match zone {
        Zone::Centre => &[
            (Shop, 38.0),
            (Flats, 24.0),
            (Cafe, 12.0),
            (Restaurant, 8.0),
            (Office, 14.0),
            (Terrace, 4.0),
        ],
        Zone::Town => &[
            (House, 34.0),
            (Terrace, 38.0),
            (Flats, 8.0),
            (Shop, 3.0),
            (Workshop, 6.0),
            (Cafe, 1.0),
        ],
        Zone::Hamlet => &[
            (House, 58.0),
            (Terrace, 16.0),
            (Workshop, 8.0),
            (Shop, 4.0),
            (Cafe, 2.0),
        ],
    }
}

/// What a named place of each use is.
fn place_of(use_: BuildingUse) -> Option<ZoneKind> {
    Some(match use_ {
        BuildingUse::Shop => ZoneKind::Shop,
        BuildingUse::Cafe => ZoneKind::Cafe,
        BuildingUse::Restaurant => ZoneKind::Restaurant,
        BuildingUse::Office | BuildingUse::Hall => ZoneKind::Office,
        BuildingUse::Workshop => ZoneKind::Workshop,
        _ => return None,
    })
}

/// A lot with no driveway stands with its middle this far from a junction at least (m).
pub const NEAR_CORNER: f64 = 9.0;
/// A lot along a country road into town keeps this far from a junction (m).
const COUNTRY_CORNER: f64 = 40.0;
/// How far into a stretch a lot with a driveway stands from a junction (m, `macro.ts` `CORNER`).
const CORNER: f64 = 18.0;
/// Of a centre's shops, cafés and restaurants, the share with flats over them; elsewhere.
const OVER_CENTRE: f64 = 1.0;
const OVER_TOWN: f64 = 0.6;
/// The designs of the homes on tight gardens and of the terraced houses a pass lays.
const DESIGNS: usize = 16;
/// How far a lot set by hand looks for a road to front (m from the road's edge).
const FILL_REACH: f64 = 30.0;
/// A centre's buildings of flats stand at least this far apart along each side of a street (m).
const FLATS_APART: f64 = 50.0;

fn range(rand: &mut Rand, lo: f64, hi: f64) -> f64 {
    lo + (hi - lo) * rand()
}

/// How far a point is from a box (0 inside it).
fn off_box(r: &Rect, [x, z]: Pt) -> f64 {
    pmath::hypot(
        (r.x - x).max(0.0).max(x - r.x - r.w),
        (r.z - z).max(0.0).max(z - r.z - r.d),
    )
}

/// The land a row may go on (the land 6 m back from a road's edge, in area `a`).
type Within<'w> = &'w dyn Fn(usize, Pt) -> bool;

/// What else a lot must be to go down by hand (Build keeps each to the land painted its use).
pub type Allow<'a> = Box<dyn Fn(&Rect, BuildingUse) -> bool + 'a>;

/// The dense pass (see the module's note).
pub struct DensePass<'a> {
    /// What else a lot must be to go down (by hand only); anything if unset.
    pub allow: Option<Allow<'a>>,
    content: &'a Content,
    t: &'a Templates,
    roads: &'a [crate::roads::RoadPlan],
    areas: Vec<DenseArea>,
    pub lots: LotPlacer<'a>,
    outlines: Vec<Vec<Pt>>,
    density: f64,
    sizes: Vec<TownSize>,
    index: RoadIndex<'a>,
    /// Where each road is met by another (m along it).
    meets: HashMap<usize, Vec<f64>>,
    before: usize,
    places_before: Vec<TownPlace>,
    designs: Option<Vec<f64>>,
}

impl<'a> DensePass<'a> {
    /// A pass over a town being generated.
    pub fn new(input: DenseInput<'a>) -> Self {
        let civic = input.civic;
        let sizes = (0..input.areas.len().max(1))
            .map(|a| {
                if a == 0 {
                    civic
                } else if civic == TownSize::Hamlet {
                    TownSize::Hamlet
                } else {
                    TownSize::Village
                }
            })
            .collect();
        Self::made(
            input.content,
            input.t,
            input.roads,
            input.areas,
            input.lots,
            input.centres.iter().map(|c| c.poly.clone()).collect(),
            input.density,
            sizes,
            Vec::new(),
        )
    }

    /// A pass over a town laid already: its lots standing taken, the new ones put down after them with no gap.
    pub fn of_draft(input: DenseDraft<'a>) -> Self {
        let DenseDraft {
            draft,
            t,
            content,
            ground,
        } = input;
        let open = draft.open.as_ref();
        let areas: Vec<DenseArea> = open
            .map(|o| o.areas.as_slice())
            .unwrap_or(&[])
            .iter()
            .enumerate()
            .map(|(i, a)| DenseArea {
                name: a.name.clone(),
                rect: Rect {
                    x: a.x,
                    z: a.z,
                    w: a.w,
                    d: a.d,
                    look: None,
                },
                centre: [a.x + a.w / 2.0, a.z + a.d / 2.0],
                roads: draft
                    .roads
                    .iter()
                    .enumerate()
                    .filter(|(_, r)| {
                        r.area == Some(i as f64)
                            && r.kind != Some(client_base::protocol_town::RoadKind::Trail)
                    })
                    .map(|(k, _)| k)
                    .collect(),
            })
            .collect();
        let mut lots = LotPlacer::new(content, t, ground, &draft.roads, [0.0, 0.0], true);
        lots.slots.extend(draft.slots.iter().cloned());
        let outlines = open
            .and_then(|o| o.centre.as_ref())
            .map(|c| c.iter().map(|c| c.poly.clone()).collect())
            .unwrap_or_default();
        let sizes = (0..areas.len().max(1))
            .map(|a| draft_area_size(draft, a as f64))
            .collect();
        let places = open.and_then(|o| o.places.clone()).unwrap_or_default();
        Self::made(
            content,
            t,
            &draft.roads,
            areas,
            lots,
            outlines,
            0.6,
            sizes,
            places,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn made(
        content: &'a Content,
        t: &'a Templates,
        roads: &'a [crate::roads::RoadPlan],
        areas: Vec<DenseArea>,
        lots: LotPlacer<'a>,
        outlines: Vec<Vec<Pt>>,
        density: f64,
        sizes: Vec<TownSize>,
        places_before: Vec<TownPlace>,
    ) -> Self {
        let before = lots.slots.len();
        // (Every road's; the others are read at their points only.)
        let meets = road_meets(roads, 0..roads.len(), 0.0, None)
            .into_iter()
            .collect();
        DensePass {
            allow: None,
            content,
            t,
            roads,
            areas,
            lots,
            outlines,
            density,
            sizes,
            index: RoadIndex::new(roads),
            meets,
            before,
            places_before,
            designs: None,
        }
    }

    /// How many lots there are so far (a draft's among them).
    pub fn count(&self) -> usize {
        self.lots.slots.len()
    }

    fn size_of(&self, a: usize) -> TownSize {
        self.sizes
            .get(a)
            .copied()
            .unwrap_or(self.sizes[self.sizes.len() - 1])
    }

    /// The designs a pass's homes are of: `DESIGNS` numbers drawn from `rand` the first time.
    fn pool(&mut self, rand: &mut Rand) -> Vec<f64> {
        self.designs.get_or_insert_with(|| designs(rand)).clone()
    }

    fn centre_at(&self, p: Pt) -> bool {
        self.outlines.iter().any(|poly| inside(poly, p[0], p[1]))
    }

    fn zone_at(&self, a: usize, p: Pt) -> Zone {
        if self.centre_at(p) {
            Zone::Centre
        } else if a == 0 {
            Zone::Town
        } else {
            Zone::Hamlet
        }
    }

    /// A use of `zone`'s drawn by its weight (`kinds`: of those only; None if the zone has none of them).
    fn pick_use(zone: Zone, rand: &mut Rand, only: Option<&[BuildingUse]>) -> Option<BuildingUse> {
        let list: Vec<(BuildingUse, f64)> = kinds(zone)
            .iter()
            .filter(|(k, _)| {
                only.is_none_or(|o| {
                    o.contains(k) || (*k == BuildingUse::Office && o.contains(&BuildingUse::Hall))
                })
            })
            .copied()
            .collect();
        if list.is_empty() {
            return None;
        }
        let mut r = rand() * list.iter().fold(0.0, |n, (_, w)| n + w);
        for (k, w) in &list {
            r -= w;
            if r <= 0.0 {
                return Some(*k);
            }
        }
        Some(list[0].0)
    }

    /// What a lot of `use_` in area `a` and `zone` is before it is placed: one lot, or a row of them.
    fn units_of(
        &mut self,
        use_: BuildingUse,
        a: usize,
        zone: Zone,
        rand: &mut Rand,
    ) -> Vec<Unplaced> {
        let t = self.t;
        let area = Some(a as f64);
        match use_ {
            BuildingUse::House => {
                let pool = self.pool(rand);
                let h = house_for(
                    t,
                    LotSize::Small,
                    GardenSize::Tight,
                    &mut pooled(&pool, rand),
                );
                let mut u = crate::town::house_unit("", LotSize::Small, h);
                u.area = area;
                vec![u]
            }
            BuildingUse::Terrace => {
                let n = between(&mut || rand(), [2.0, 4.0]);
                let pool = self.pool(rand);
                terrace_units(t, n as usize, a, &mut pooled(&pool, rand))
            }
            BuildingUse::Flats => match flats_for(
                t,
                if zone == Zone::Centre {
                    FlatsZone::Centre
                } else {
                    FlatsZone::Town
                },
                rand,
            ) {
                // (Until flats are made: a terrace row stands in.)
                None => {
                    let n = between(&mut || rand(), [3.0, 4.0]);
                    let pool = self.pool(rand);
                    terrace_units(t, n as usize, a, &mut pooled(&pool, rand))
                }
                Some(f) => vec![Unplaced {
                    kind: SlotKind::Flats,
                    area,
                    template: f.template,
                    name: f.name,
                    lot: Some(LotSize::Medium),
                    w: Some(f.w),
                    d: Some(f.d),
                    garden: None,
                    anchor: None,
                    farm: None,
                    dress: Some(f.dress),
                    upper: None,
                }],
            },
            _ => {
                let Some(what) = place_of(use_) else {
                    return Vec::new();
                };
                let size = self.size_of(a);
                let mut u = place_unit(t, PlaceWhat::Zone(what), size, rand, true)
                    .expect("every zoned place has its layouts");
                u.area = area;
                vec![u]
            }
        }
    }

    /// Whether frontage at `s` along road `r` is `far` m from every junction along it.
    fn off_junctions(&self, r: usize, s: f64, far: f64) -> bool {
        self.meets
            .get(&r)
            .is_none_or(|m| m.iter().all(|m| (s - m).abs() >= far))
    }

    /// Whether the land 3 m past the verge of road `r` at `s` on `side` is taken already.
    fn taken_at(&self, r: usize, s: f64, side: i8, ls: &[f64]) -> bool {
        let [x, z] = self.back_at(r, s, side, ls, 3.5);
        self.lots.ground.taken_at(x, z)
    }

    /// The point `metres` back from the edge of road `r` at `s` on `side`.
    fn back_at(&self, r: usize, s: f64, side: i8, ls: &[f64], metres: f64) -> Pt {
        let f = self.frontage(r, s, side, ls);
        let reach = self.roads[r].width / 2.0 + metres;
        [f.p[0] + f.n[0] * reach, f.p[1] + f.n[1] * reach]
    }

    /// Frontage of road `r` at `s` on `side`, its middle on the road's middle line.
    fn frontage(&self, r: usize, s: f64, side: i8, ls: &[f64]) -> Frontage {
        let at = point_at(&self.roads[r].points, s, ls);
        Frontage {
            road: r as f64,
            s,
            side,
            p: at.p,
            n: left_of(at.t).map(|v| v * f64::from(side)),
            far: 0.0,
        }
    }

    /// Units `us` (one lot or a row) put down fronting road `r` with their middle `s` m along it on `side`, if they fit
    /// there, their middle off the junctions and wherever `allow` lets them: their slots' indices (none if they don't).
    #[allow(clippy::too_many_arguments)]
    fn put(
        &mut self,
        us: &[Unplaced],
        r: usize,
        s: f64,
        side: i8,
        ls: &[f64],
        use_: BuildingUse,
        grow: f64,
        corner: f64,
    ) -> Vec<usize> {
        let t = self.t;
        let f = self.frontage(r, s, side, ls);
        let drives = us.len() == 1
            && us[0].kind == SlotKind::House
            && us[0].garden != Some(GardenSize::Tight);
        if !self.off_junctions(
            r,
            s,
            (if drives { CORNER } else { NEAR_CORNER }).max(corner),
        ) {
            return Vec::new();
        }
        if us.len() > 1 {
            if let Some(allow) = &self.allow {
                let w = us.iter().fold(0.0, |n, u| n + slot_dims(t, u).width);
                let d = us
                    .iter()
                    .map(|u| slot_dims(t, u).depth)
                    .fold(f64::NEG_INFINITY, f64::max);
                let Some(at) = lot_at(&self.lots.ground, &self.roads[r], &f, w, d, true) else {
                    return Vec::new();
                };
                let row = PlotSlot {
                    index: 0.0,
                    kind: SlotKind::House,
                    area: None,
                    template: String::new(),
                    name: String::new(),
                    x: at.x,
                    z: at.z,
                    facing: at.facing,
                    lot: Some(LotSize::Terrace),
                    w: Some(w),
                    d: Some(d),
                    garden: None,
                    anchor: None,
                    farm: None,
                    dress: None,
                    upper: None,
                };
                if !allow(&plot_rect(t, &row), use_) {
                    return Vec::new();
                }
            }
            return self.lots.place_row(us, &[f], us[0].area);
        }
        let u = &us[0];
        let dims = slot_dims(t, u);
        let Some(at) = lot_at(
            &self.lots.ground,
            &self.roads[r],
            &f,
            dims.width,
            dims.depth,
            drives,
        ) else {
            return Vec::new();
        };
        if drives && !self.lots.drives_out(u, at) {
            return Vec::new();
        }
        if let Some(allow) = &self.allow {
            let s = PlotSlot {
                index: 0.0,
                kind: u.kind,
                area: u.area,
                template: u.template.clone(),
                name: String::new(),
                x: at.x,
                z: at.z,
                facing: at.facing,
                lot: u.lot,
                w: u.w,
                d: u.d,
                garden: None,
                anchor: None,
                farm: None,
                dress: None,
                upper: None,
            };
            if !allow(&plot_rect(t, &s), use_) {
                return Vec::new();
            }
        }
        vec![self.lots.put(u, at, Some(&f), Some(grow), &mut || 0.5)]
    }

    /// A row of lots along road `road` (of area `area`) on each of `sides`: the centre's shoulder to shoulder, the rest
    /// with gaps, each of its zone's kinds (`zone`: that zone all along). `limits`: see `RowLimits`. The rows as laid.
    pub fn rows_along(
        &mut self,
        area: usize,
        road: usize,
        sides: &[i8],
        rand: &mut Rand,
        zone: Option<Zone>,
        limits: &RowLimits,
    ) -> Vec<Row> {
        self.rows_in(area, road, sides, rand, zone, limits, None, 0.0)
    }

    #[allow(clippy::too_many_arguments)]
    fn rows_in(
        &mut self,
        area: usize,
        r: usize,
        sides: &[i8],
        rand: &mut Rand,
        zone: Option<Zone>,
        limits: &RowLimits,
        within: Option<Within>,
        corner: f64,
    ) -> Vec<Row> {
        let density = self.density;
        let ls = lengths(&self.roads[r].points);
        let ll = ls[ls.len() - 1];
        let end = (ll - 4.0).min(limits.to.unwrap_or(f64::INFINITY));
        let mut rows = Vec::new();
        struct Pending {
            units: Vec<Unplaced>,
            use_: BuildingUse,
            w: f64,
            key: (Zone, Option<Vec<BuildingUse>>),
            misses: u32,
        }
        for &side in sides {
            let mut s = match limits.from {
                None => 4.0 + rand() * 4.0,
                Some(from) => 4f64.max(from + rand()),
            };
            // (The lots drawn and not yet placed: tried on along the road till they go down.)
            let mut pending: Option<Pending> = None;
            while s < end {
                // (The land 6 m back from the road's edge, a metre on: what it asks for, and which zone it is.)
                let probe = |me: &Self, k: f64| me.back_at(r, k.min(ll), side, &ls, 6.0);
                if let Some(w) = within
                    && !w(area, probe(self, s))
                {
                    s += 4.0;
                    continue;
                }
                let kinds_here: Option<Vec<BuildingUse>> = match limits.kinds_at {
                    Some(f) => match f(probe(self, s + 1.0)) {
                        None => {
                            s += 2.0;
                            continue;
                        }
                        some => some,
                    },
                    None => limits.kinds.clone(),
                };
                // (Quickly past frontage a lot already takes.)
                if self.taken_at(r, s + 1.0, side, &ls) {
                    s += 2.0;
                    continue;
                }
                let z = zone.unwrap_or_else(|| self.zone_at(area, probe(self, s)));
                let key = (z, kinds_here.clone());
                if pending
                    .as_ref()
                    .is_none_or(|p| p.key != key || p.misses > 4)
                {
                    let use_ = Self::pick_use(z, rand, kinds_here.as_deref());
                    let units = match use_ {
                        Some(u) => self.units_of(u, area, z, rand),
                        None => Vec::new(),
                    };
                    let Some(use_) = use_.filter(|_| !units.is_empty()) else {
                        s += 3.0;
                        pending = None;
                        continue;
                    };
                    let w = units
                        .iter()
                        .fold(0.0, |n, u| n + slot_dims(self.t, u).width);
                    pending = Some(Pending {
                        units,
                        use_,
                        w,
                        key,
                        misses: 0,
                    });
                }
                let p = pending.as_mut().unwrap();
                let (w, use_) = (p.w, p.use_);
                if s + w > end || self.taken_at(r, s + w - 1.0, side, &ls) {
                    s += 2.0;
                    p.misses += 1;
                    continue;
                }
                let units = p.units.clone();
                let laid = self.put(
                    &units,
                    r,
                    s + w / 2.0,
                    side,
                    &ls,
                    use_,
                    if z == Zone::Centre { 0.0 } else { 1.0 },
                    corner,
                );
                if laid.is_empty() {
                    s += 2.0;
                    pending.as_mut().unwrap().misses += 1;
                    continue;
                }
                pending = None;
                let back = units
                    .iter()
                    .map(|u| slot_dims(self.t, u).depth)
                    .fold(f64::NEG_INFINITY, f64::max);
                rows.push(Row {
                    slots: laid,
                    r,
                    s: s + w / 2.0,
                    side,
                    back,
                    zone: z,
                    kinds: kinds_here.clone(),
                });
                s += w + match z {
                    Zone::Centre => 0.0,
                    Zone::Town => between(&mut || rand(), [0.0, 2.0]),
                    Zone::Hamlet => between(&mut || rand(), [1.0, 4.0]),
                };
                // (Now and then a gap after it: the more the further out. Where the land asks for kinds, its gaps are where it asks for none.)
                let skip = match z {
                    Zone::Centre => 0.0,
                    Zone::Town => 0.12 * (1.2 - density),
                    Zone::Hamlet => 0.25,
                };
                if limits.kinds_at.is_none() && rand() < skip {
                    s += range(rand, 6.0, 14.0);
                }
            }
        }
        rows
    }

    /// Buildings of flats on the streets of area `area`'s centre, `most` at most, before its named places go down there:
    /// each where a street has room for one in the centre, `FLATS_APART` m from the last along that side at least. How
    /// many went down.
    pub fn centre_flats(&mut self, rand: &mut Rand, most: usize, area: usize) -> usize {
        if self.outlines.is_empty() || area >= self.areas.len() {
            return 0;
        }
        let mut laid = 0;
        for r in self.areas[area].roads.clone() {
            if self.roads[r].kind == Some(client_base::protocol_town::RoadKind::Trail) {
                continue;
            }
            let ls = lengths(&self.roads[r].points);
            let ll = ls[ls.len() - 1];
            // (The land 6 m back from the road's edge: whether it is the centre's.)
            let in_centre = |me: &Self, s: f64, side: i8| {
                me.centre_at(me.back_at(r, s.min(ll), side, &ls, 6.0))
            };
            let sides: Vec<i8> = self.roads[r].lots.map_or(vec![1, -1], |s| vec![s]);
            for side in sides {
                let mut units: Option<Vec<Unplaced>> = None;
                let (mut s, mut last) = (4.0, f64::NEG_INFINITY);
                while s < ll - 4.0 && laid < most {
                    if s - last < FLATS_APART
                        || !in_centre(self, s, side)
                        || self.taken_at(r, s + 1.0, side, &ls)
                    {
                        s += 2.0;
                        continue;
                    }
                    if units.is_none() {
                        units = Some(self.units_of(BuildingUse::Flats, area, Zone::Centre, rand));
                    }
                    let us = units.clone().unwrap();
                    if us.first().map(|u| u.kind) != Some(SlotKind::Flats) {
                        return laid;
                    }
                    let w = slot_dims(self.t, &us[0]).width;
                    if s + w > ll - 4.0
                        || !in_centre(self, s + w, side)
                        || self.taken_at(r, s + w - 1.0, side, &ls)
                    {
                        s += 2.0;
                        continue;
                    }
                    if self
                        .put(&us, r, s + w / 2.0, side, &ls, BuildingUse::Flats, 0.0, 0.0)
                        .is_empty()
                    {
                        s += 2.0;
                        continue;
                    }
                    laid += 1;
                    last = s;
                    s += w;
                    units = None;
                    s += 2.0;
                }
            }
        }
        laid
    }

    /// A lot of area `area` near each of `points` (set by hand), of the kinds the land there asks for, on the frontage
    /// of the road nearest it, else of the next nearest within reach. The slots laid, by index.
    pub fn fill_points(
        &mut self,
        area: usize,
        points: &[Pt],
        rand: &mut Rand,
        kinds_at: KindsAt,
    ) -> Vec<usize> {
        let mut out = Vec::new();
        for &p in points {
            let Some(only) = kinds_at(p) else { continue };
            let mut near: Vec<(usize, crate::roads::Around)> = self
                .index
                .around(p[0], p[1], FILL_REACH + 10.0)
                .into_iter()
                .filter(|(road, hit)| {
                    self.roads[*road].kind != Some(client_base::protocol_town::RoadKind::Trail)
                        && hit.dist - self.roads[*road].width / 2.0 <= FILL_REACH
                })
                .collect();
            near.sort_by(|a, b| {
                a.1.dist
                    .partial_cmp(&b.1.dist)
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            if near.is_empty() {
                continue;
            }
            let zone = self.zone_at(area, p);
            let Some(use_) = Self::pick_use(zone, rand, Some(&only)) else {
                continue;
            };
            let units = self.units_of(use_, area, zone, rand);
            if units.is_empty() {
                continue;
            }
            for (road, hit) in near {
                let ls = lengths(&self.roads[road].points);
                let at = point_at(&self.roads[road].points, hit.s, &ls);
                // (The side the point is on: `left_of` the road's way is side 1.)
                let [lx, lz] = left_of(at.t);
                let side = if (p[0] - at.p[0]) * lx + (p[1] - at.p[1]) * lz >= 0.0 {
                    1
                } else {
                    -1
                };
                let laid = self.put(&units, road, hit.s, side, &ls, use_, 0.0, 0.0);
                if !laid.is_empty() {
                    out.extend(laid);
                    break;
                }
            }
        }
        out
    }

    /// The generator's pass: rows along every road of every area (`areas`: of those only), both sides, each zone's
    /// kinds; `only`: where the land 6 m back from the road's edge is in it.
    pub fn lay(&mut self, rand: &mut Rand, areas: Option<&[usize]>, only: Option<Within>) {
        for a in 0..self.areas.len() {
            if areas.is_some_and(|l| !l.contains(&a)) {
                continue;
            }
            for r in self.areas[a].roads.clone() {
                if self.roads[r].kind == Some(client_base::protocol_town::RoadKind::Trail) {
                    continue;
                }
                let sides: Vec<i8> = self.roads[r].lots.map_or(vec![1, -1], |s| vec![s]);
                self.rows_in(a, r, &sides, rand, None, &RowLimits::default(), only, 0.0);
            }
        }
    }

    /// Rows along the country roads (`roads`) where they come into an area: each stretch whose land 6 m back from the
    /// road's edge `only` lets be, that area's, as its outskirts are built along a road into town.
    pub fn approaches(&mut self, rand: &mut Rand, roads: &[usize], only: Within) {
        let rects: Vec<Rect> = self.areas.iter().map(|a| a.rect.clone()).collect();
        let near = |p: Pt| {
            (0..rects.len()).fold(0, |k, i| {
                if off_box(&rects[i], p) < off_box(&rects[k], p) {
                    i
                } else {
                    k
                }
            })
        };
        for &r in roads {
            let ls = lengths(&self.roads[r].points);
            // (Each road's area: the one nearest its middle; `only` keeps it to the land near that one.)
            let pts = &self.roads[r].points;
            let a = near(point_at(pts, ls[ls.len() - 1] / 2.0, &ls).p);
            let mut ks = vec![a];
            for k in [near(pts[0]), near(pts[pts.len() - 1])] {
                if !ks.contains(&k) {
                    ks.push(k);
                }
            }
            for k in ks {
                let within = |_: usize, p: Pt| near(p) == k && only(k, p);
                self.rows_in(
                    k,
                    r,
                    &[1, -1],
                    rand,
                    Some(if k == 0 { Zone::Town } else { Zone::Hamlet }),
                    &RowLimits::default(),
                    Some(&within),
                    COUNTRY_CORNER,
                );
            }
        }
    }

    /// Every lot (a draft's first, then the new) and the places of the public ones (a draft's as they were, then the new
    /// lots').
    pub fn result(&self) -> (Vec<PlotSlot>, Vec<TownPlace>) {
        let slots = self.lots.slots.clone();
        let name = self.areas.first().map_or("", |a| a.name.as_str());
        let areas = town_areas(&self.areas);
        let mut places = self.places_before.clone();
        for s in slots[self.before..]
            .iter()
            .filter(|s| s.kind == SlotKind::Shop)
        {
            places.push(slot_place(
                name,
                &areas,
                self.t,
                &self.content.career_categories,
                s,
                None,
            ));
        }
        (slots, places)
    }
}

/// The areas as `slot_place` reads them (their names; the TS's `{ name, open: { areas } }`).
fn town_areas(areas: &[DenseArea]) -> Vec<TownArea> {
    areas
        .iter()
        .map(|a| TownArea {
            name: a.name.clone(),
            kind: client_base::protocol_town::TownAreaKind::Hamlet,
            x: a.rect.x,
            z: a.rect.z,
            w: a.rect.w,
            d: a.rect.d,
        })
        .collect()
}

/// `DESIGNS` numbers drawn from `rand`: the designs a street's or a terrace's houses are of (`pooled`).
pub fn designs(rand: &mut Rand) -> Vec<f64> {
    (0..DESIGNS).map(|_| rand()).collect()
}

/// `rand`, but each draw one of `pool` (`designs`).
pub fn pooled<'p>(pool: &'p [f64], rand: &'p mut Rand) -> impl FnMut() -> f64 + 'p {
    move || pool[(rand() * pool.len() as f64).floor() as usize]
}

/// A row of `n` terraced houses of area `area` (`row_house`, drawn from `rand`), before they are placed; fewer where
/// none is made.
pub fn terrace_units(t: &Templates, n: usize, area: usize, rand: &mut Rand) -> Vec<Unplaced> {
    (0..n)
        .filter_map(|_| row_house(t, rand))
        .map(|h| {
            let mut u = crate::town::house_unit("", LotSize::Terrace, h);
            u.area = Some(area as f64);
            u
        })
        .collect()
}

/// A terraced house and its lot (`house_for` on a terrace lot): one generated. None: none in 40 draws.
pub fn row_house(t: &Templates, rand: &mut Rand) -> Option<crate::town::HouseFor> {
    (0..40)
        .map(|_| house_for(t, LotSize::Terrace, GardenSize::Snug, rand))
        .find(|h| h.template.starts_with("gen:"))
}

/// What stands over the named places of `slots`, drawn from `rand`: flats over most of a centre's shops, cafés and
/// restaurants, two storeys of them in a centre mostly, one elsewhere; an office's or a hall's own real floors over it.
/// `centres`: the centres' outlines.
pub fn raise_places(t: &Templates, slots: &mut [PlotSlot], centres: &[Vec<Pt>], rand: &mut Rand) {
    for s in slots.iter_mut() {
        if s.kind != SlotKind::Shop || s.upper.is_some() {
            continue;
        }
        let Some(dress) = s.dress.clone() else {
            continue;
        };
        if place_of_template(&s.template).is_none() {
            continue;
        }
        let use_ = dress.use_;
        let r = plot_rect(t, s);
        let in_centre = centres
            .iter()
            .any(|poly| inside(poly, r.x + r.w / 2.0, r.z + r.d / 2.0));
        let storeys = if in_centre && rand() < 0.7 { 3.0 } else { 2.0 };
        let id = match use_ {
            BuildingUse::Shop | BuildingUse::Cafe | BuildingUse::Restaurant => {
                if rand() < if in_centre { OVER_CENTRE } else { OVER_TOWN } {
                    flats_over_for(t, &s.template, storeys, rand)
                } else {
                    None
                }
            }
            BuildingUse::Office | BuildingUse::Hall => floors_for(
                t,
                &s.template,
                if use_ == BuildingUse::Hall {
                    "hall"
                } else {
                    "office"
                },
                storeys,
                rand,
            ),
            _ => None,
        };
        let Some(id) = id else { continue };
        s.dress = Some(client_base::protocol_town::LotLook {
            storeys: storeys_of_id(&id),
            ..dress
        });
        s.upper = Some(id);
    }
}

/// The places of a town's public lots (`slot_place`): a named place's as its lot is called, another's (the sim's own
/// shops, the park) as its lot is unless a place has that name already. Then every career not working in a main town
/// yet goes to its first office. `areas`: the town's (name, roads); `centres`: the main towns' areas; `size_of`: how
/// big a place each area is for its names.
#[allow(clippy::too_many_arguments)]
pub fn town_places(
    content: &Content,
    t: &Templates,
    roads: &[crate::roads::RoadPlan],
    areas: &[(String, Vec<usize>)],
    slots: &[PlotSlot],
    centres: &[f64],
    size_of: &dyn Fn(usize) -> TownSize,
    rand: &mut Rand,
) -> Vec<TownPlace> {
    let categories = &content.career_categories;
    let smith = vec!["Smith".to_string()];
    let last_names: &[String] = if content.names.last.is_empty() {
        &smith
    } else {
        &content.names.last
    };
    let name = areas.first().map_or("", |a| a.0.as_str());
    let town_areas: Vec<TownArea> = areas
        .iter()
        .map(|a| TownArea {
            name: a.0.clone(),
            kind: client_base::protocol_town::TownAreaKind::Hamlet,
            x: 0.0,
            z: 0.0,
            w: 0.0,
            d: 0.0,
        })
        .collect();
    let mut taken: HashSet<String> = slots
        .iter()
        .filter(|s| s.kind == SlotKind::Shop && s.dress.is_some())
        .map(|s| s.name.clone())
        .collect();
    let streets_of = |a: usize| -> Vec<String> {
        areas[a]
            .1
            .iter()
            .filter_map(|&r| roads[r].name.clone())
            .filter(|n| !n.is_empty() && !n.contains("Trail") && !n.contains("Path"))
            .collect()
    };
    let mut places: Vec<TownPlace> = Vec::new();
    for s in slots {
        if s.kind == SlotKind::House || s.kind == SlotKind::Flats {
            continue;
        }
        if s.dress.is_some() {
            places.push(slot_place(name, &town_areas, t, categories, s, None));
        } else {
            let a = s.area.unwrap_or(0.0) as usize;
            let streets = streets_of(a);
            let mut namer = namer_for(
                &mut *rand,
                &areas[a].0,
                size_of(a),
                last_names,
                &streets,
                &mut taken,
            );
            places.push(slot_place(
                name,
                &town_areas,
                t,
                categories,
                s,
                Some(&mut namer),
            ));
        }
    }
    // Every career a resident may hold works somewhere in each main town: any its places leave out go to its first office.
    for &a in centres {
        let here: Vec<usize> = (0..places.len()).filter(|&i| places[i].area == a).collect();
        let Some(office) = here
            .iter()
            .copied()
            .find(|&i| places[i].kind == client_base::protocol_town::PlaceKind::Office)
        else {
            continue;
        };
        for c in categories {
            if here
                .iter()
                .any(|&i| places[i].work.as_ref().is_some_and(|w| w.contains(&c.id)))
            {
                continue;
            }
            let p = &mut places[office];
            let mut work = p.work.clone().unwrap_or_default();
            work.push(c.id.clone());
            let base = p
                .hours
                .clone()
                .or_else(|| kind_hours(client_base::protocol_town::PlaceKind::Office))
                .expect("an office has hours");
            p.hours = Some(hours_for(&base, &work, categories));
            p.work = Some(work);
        }
    }
    places
}

#[cfg(test)]
mod tests {
    // No TS test: the dense pass held to the TS's own on its generated worlds (`goldens/g06.ts`), over their roads as the
    // generator runs it (`DenseInput`) and over the drafts as Build runs it (`DenseDraft`, the draft's ground the TS's
    // `townGround`, G-08's).
    use super::*;
    use crate::land_masks::unrle;
    use crate::town::fixtures::{Check, content, draft, goldens, templates};
    use client_base::noise::mulberry32;
    use client_base::protocol_town::RoadKind;

    fn mask_text(mask: &[u8]) -> String {
        crate::land_masks::rle(mask)
            .iter()
            .map(|v| client_base::js::number_to_string(*v))
            .collect::<Vec<_>>()
            .join(",")
    }

    #[test]
    fn the_dense_pass_matches_the_golden() {
        let (c, t) = (content(), templates());
        let mut check = Check::new();
        for g in goldens()["dense"].as_array().unwrap() {
            let label = g["label"].as_str().unwrap();
            let town = draft(if label.contains("village") {
                "village"
            } else {
                "hamlet"
            });
            let civic: TownSize = serde_json::from_value(g["civic"].clone()).unwrap();
            let seed = g["seed"].as_f64().unwrap();
            let mut rng = mulberry32(seed);
            let rand = &mut || rng.next();
            let open = town.open.as_ref().unwrap();
            let areas: Vec<DenseArea> = open
                .areas
                .iter()
                .enumerate()
                .map(|(i, a)| DenseArea {
                    name: a.name.clone(),
                    rect: Rect {
                        x: a.x,
                        z: a.z,
                        w: a.w,
                        d: a.d,
                        look: None,
                    },
                    centre: [a.x + a.w / 2.0, a.z + a.d / 2.0],
                    roads: town
                        .roads
                        .iter()
                        .enumerate()
                        .filter(|(_, r)| {
                            r.area == Some(i as f64) && r.kind != Some(RoadKind::Trail)
                        })
                        .map(|(k, _)| k)
                        .collect(),
                })
                .collect();
            let ground = Ground::new(
                town.width as usize,
                town.depth as usize,
                &town.roads,
                &town.greens,
            );
            let lots = LotPlacer::new(c, t, ground, &town.roads, [0.0, 0.0], true);
            let centres = open.high_streets.clone().unwrap_or_default();
            let mut pass = DensePass::new(DenseInput {
                content: c,
                t,
                roads: &town.roads,
                areas: areas.clone(),
                lots,
                centres: &centres,
                density: 0.6,
                civic,
            });
            check.same(
                &format!("{label} flats"),
                pass.centre_flats(rand, 3, 0) as f64,
                g["flats"].as_f64().unwrap(),
            );
            pass.lay(rand, None, None);
            let country: Vec<usize> = town
                .roads
                .iter()
                .enumerate()
                .filter(|(_, r)| r.kind == Some(RoadKind::Country))
                .map(|(k, _)| k)
                .collect();
            pass.approaches(rand, &country, &|_, _| true);
            let (slots, places) = pass.result();
            check.canon(&format!("{label} slots"), &slots, &g["slots"]);
            check.same(
                &format!("{label} count"),
                slots.len() as f64,
                g["count"].as_f64().unwrap(),
            );
            check.canon(&format!("{label} places"), &places, &g["places"]);
            let mut raised = slots.clone();
            let outlines: Vec<Vec<Pt>> = open
                .centre
                .iter()
                .flatten()
                .map(|c| c.poly.clone())
                .collect();
            raise_places(t, &mut raised, &outlines, rand);
            check.canon(&format!("{label} raised"), &raised, &g["raised"]);
            let named_areas: Vec<(String, Vec<usize>)> = areas
                .iter()
                .map(|a| (a.name.clone(), a.roads.clone()))
                .collect();
            let size_of = |a: usize| if a == 0 { civic } else { TownSize::Village };
            let named = town_places(
                c,
                t,
                &town.roads,
                &named_areas,
                &raised,
                &[0.0],
                &size_of,
                rand,
            );
            check.canon(&format!("{label} named"), &named, &g["named"]);
            check.text(
                &format!("{label} ground"),
                mask_text(&pass.lots.ground.mask()),
                &g["ground"],
            );
            // A draft's pass.
            let runs: Vec<f64> = serde_json::from_value(g["mask"].clone()).unwrap();
            let mut dground = Ground::new(
                town.width as usize,
                town.depth as usize,
                &town.roads,
                &town.greens,
            );
            dground.block(&unrle(&runs, (town.width * town.depth) as usize));
            let sparse = NeighbourhoodDraft {
                slots: town.slots[..24].to_vec(),
                ..town.clone()
            };
            let mut dpass = DensePass::of_draft(DenseDraft {
                draft: &sparse,
                t,
                content: c,
                ground: dground,
            });
            let r0 = areas[0].roads[0];
            let use_ = |k: &[BuildingUse]| k.to_vec();
            let limits = RowLimits {
                from: Some(10.0),
                to: Some(160.0),
                kinds: Some(use_(&[
                    BuildingUse::House,
                    BuildingUse::Terrace,
                    BuildingUse::Shop,
                ])),
                kinds_at: None,
            };
            let rows = dpass.rows_along(0, r0, &[1, -1], rand, None, &limits);
            check.canon(&format!("{label} rows"), &rows, &g["rows"]);
            let kinds_at = |p: Pt| {
                (((p[0] / 40.0).floor() + (p[1] / 40.0).floor()) % 3.0 != 0.0)
                    .then(|| use_(&[BuildingUse::Terrace, BuildingUse::Flats, BuildingUse::Cafe]))
            };
            let limits = RowLimits {
                kinds_at: Some(&kinds_at),
                ..Default::default()
            };
            let rows2 = dpass.rows_along(
                0,
                areas[0].roads[1 % areas[0].roads.len()],
                &[1],
                rand,
                Some(Zone::Town),
                &limits,
            );
            check.canon(&format!("{label} rows2"), &rows2, &g["rows2"]);
            // (Points 8 m past a road's edge, either side, along the main town's roads.)
            let points: Vec<Pt> = (0..16)
                .map(|i| {
                    let r = &town.roads[areas[0].roads[i % areas[0].roads.len()]];
                    let at = point_at(&r.points, 20.0 + i as f64 * 13.0, &lengths(&r.points));
                    let [lx, lz] = left_of(at.t);
                    let k = (r.width / 2.0 + 8.0) * if i % 2 == 1 { 1.0 } else { -1.0 };
                    [at.p[0] + lx * k, at.p[1] + lz * k]
                })
                .collect();
            let filled = dpass.fill_points(0, &points, rand, &kinds_at);
            check.same(
                &format!("{label} filled"),
                filled.iter().map(|&i| i as f64).collect::<Vec<_>>(),
                serde_json::from_value::<Vec<f64>>(g["filled"].clone()).unwrap(),
            );
            let (slots, places) = dpass.result();
            check.canon(&format!("{label} draft slots"), &slots, &g["draftSlots"]);
            check.canon(&format!("{label} draft places"), &places, &g["draftPlaces"]);
            let mut r = mulberry32(seed);
            check.same(
                &format!("{label} designs"),
                designs(&mut || r.next()),
                serde_json::from_value::<Vec<f64>>(g["designs"].clone()).unwrap(),
            );
        }
        check.done("dense");
    }
}
