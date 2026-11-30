//! Step 2's build-up: a port of web/src/game/edit/buildup.ts. A street built up with the town's other buildings (real
//! lots, as the generator lays them), those buildings cleared again, and a civic place put down by hand. Each is laid
//! by the generator's own dense pass and lot fill. See the TS's note.

use std::collections::BTreeSet;

use client_base::content_index::Content;
use client_base::js;
use client_base::protocol_town::{RoadKind, RoadPlan};
use client_base::road_kinds::{is_separated, kind_info};

use super::ground::{entries_of, front_of, in_centre, town_ground};
use super::lots::{
    LotChoice, add_lot, fill_street, remove_lots_edit, renumber, with_lot_place, with_place_name,
};
use super::{Edited, Made, mix, spec_for, stream};
use crate::built_surface::{CUT_MAX, ENTRY_MAX, RETAIN_MAX};
use crate::dense::{DenseDraft, DensePass, RowLimits, raise_places};
use crate::land::{LAND_CELL, Land, height_at};
use crate::place_lots::{PlaceWhat, place_of_template};
use crate::places::{CIVIC, civic_choices, civic_label, civic_too_big, draft_area_size, zone};
use crate::roads::{RoadIndex, lengths, point_at};
use crate::town_types::{
    LotSize, NeighbourhoodDraft, PlotSlot, Rect, SlotKind, Templates, plot_rect,
};

/// What goes along a street built up: homes from the lot mix, the town's other buildings, or both.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuildMode {
    Homes,
    Buildings,
    Both,
}

/// A build-up asked for: the road, what goes along it, and the seed its homes and buildings are drawn from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BuildUpOp {
    pub road: usize,
    pub mode: BuildMode,
    pub seed: f64,
}

/// A civic place put down by hand.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CivicOp {
    pub civic: usize,
    pub road: usize,
    pub s: f64,
    pub side: i8,
    pub seed: f64,
}

const INSIDE_SHARE: f64 = 0.5;
const NEAR_BOX: f64 = 10.0;
const SHARE_SPARSE: f64 = 0.85;
const SHARE_DENSE: f64 = 0.6;
const DENSITY_SPARSE: f64 = 0.25;
const DENSITY_DENSE: f64 = 0.85;
const PROFILE_REACH: f64 = 12.0;
const SLOPE_MARGIN: f64 = 0.5;
const PADS_MEET: f64 = 2.0 * ENTRY_MAX + RETAIN_MAX - 0.05;

/// A road's identity across edits, as the settle's marks know one: where it begins and ends (to the metre) and its kind.
pub fn road_key(r: &RoadPlan) -> String {
    let (a, b) = (r.points[0], r.points[r.points.len() - 1]);
    let k = crate::town_check::road_kind_name(r.kind.unwrap_or(RoadKind::Street));
    let n = |v: f64| js::number_to_string(js::round(v));
    format!("{},{} {},{} {k}", n(a[0]), n(a[1]), n(b[0]), n(b[1]))
}

// ---- where a road is ------------------------------------------------------------------------------

/// The area road `road` of `draft` is built up as: its own, else, for a country road, the area whose box it mostly runs
/// inside; -1 if none.
pub fn area_of_road(draft: &NeighbourhoodDraft, road: usize) -> i64 {
    let Some(r) = draft.roads.get(road) else {
        return -1;
    };
    if let Some(a) = r.area {
        return a as i64;
    }
    let areas = draft
        .open
        .as_ref()
        .map(|o| o.areas.as_slice())
        .unwrap_or(&[]);
    let ls = lengths(&r.points);
    let l = ls[ls.len() - 1];
    let n = (l / 4.0).ceil().max(2.0);
    let mut in_box = vec![0usize; areas.len()];
    let mut k = 0.0;
    while k <= n {
        let p = point_at(&r.points, (l * k) / n, &ls).p;
        for (i, a) in areas.iter().enumerate() {
            if p[0] >= a.x && p[0] <= a.x + a.w && p[1] >= a.z && p[1] <= a.z + a.d {
                in_box[i] += 1;
            }
        }
        k += 1.0;
    }
    let best = (0..in_box.len()).fold(0, |b, i| if in_box[i] > in_box[b] { i } else { b });
    if !areas.is_empty() && in_box[best] as f64 >= (n + 1.0) * INSIDE_SHARE {
        best as i64
    } else {
        -1
    }
}

/// Why nothing may be built along road `road` of `draft` at all, or None.
pub fn not_built(draft: &NeighbourhoodDraft, road: usize) -> Option<String> {
    let Some(r) = draft.roads.get(road) else {
        return Some("there is no road there".into());
    };
    let name = r.name.clone().unwrap_or_else(|| "it".into());
    if r.kind == Some(RoadKind::Trail) {
        return Some("nothing is built along a footpath".into());
    }
    if is_separated(r.kind) {
        return Some("nothing is built along the motorway".into());
    }
    if r.bridge.is_some() {
        return Some("nothing is built on a bridge".into());
    }
    if area_of_road(draft, road) < 0 {
        return Some(format!(
            "{name} is {} out of the town and its villages: nothing is built along it",
            kind_info(r.kind).article
        ));
    }
    None
}

/// The share of the main town's frontage its homes take, by how dense the town is.
fn home_share(draft: &NeighbourhoodDraft) -> f64 {
    let density = spec_for(draft).density;
    let k = ((density - DENSITY_SPARSE) / (DENSITY_DENSE - DENSITY_SPARSE)).clamp(0.0, 1.0);
    SHARE_SPARSE + (SHARE_DENSE - SHARE_SPARSE) * k
}

// ---- the slope limits, judged ------------------------------------------------------------------

/// The slope limits judged on the land as laid, building by building (see the TS's `SlopeJudge`).
struct SlopeJudge<'a> {
    land: &'a Land,
    roads: &'a [RoadPlan],
    index: RoadIndex<'a>,
    lens: Vec<Vec<f64>>,
    pads: Vec<(Rect, f64)>,
}

impl<'a> SlopeJudge<'a> {
    fn new(land: &'a Land, roads: &'a [RoadPlan], standing: Vec<Rect>) -> Self {
        let mut j = SlopeJudge {
            land,
            roads,
            index: RoadIndex::new(roads),
            lens: roads.iter().map(|r| lengths(&r.points)).collect(),
            pads: Vec::new(),
        };
        for b in standing {
            if let Some(e) = j.entry_of(&b) {
                j.pads.push((b, e));
            }
        }
        j
    }

    /// The height of the road nearest a box's middle (not a trail) where it meets it, if one is near.
    fn entry_of(&self, b: &Rect) -> Option<f64> {
        let (cx, cz) = (b.x + b.w / 2.0, b.z + b.d / 2.0);
        let mut best: Option<(usize, f64, f64)> = None;
        for (road, m) in self.index.around(cx, cz, 40.0) {
            if self.roads[road].kind == Some(RoadKind::Trail) || best.is_some_and(|b| b.2 <= m.dist)
            {
                continue;
            }
            best = Some((road, m.s, m.dist));
        }
        let (road, s, _) = best?;
        let points = &self.roads[road].points;
        let ls = &self.lens[road];
        let l = ls[ls.len() - 1];
        let (mut sum, mut n) = (0.0, 0.0);
        let mut q = (s - PROFILE_REACH).max(0.0);
        while q <= l.min(s + PROFILE_REACH) {
            let p = point_at(points, q, ls).p;
            sum += height_at(self.land, p[0], p[1]);
            n += 1.0;
            q += LAND_CELL;
        }
        if n > 0.0 { Some(sum / n) } else { None }
    }

    /// Whether a lot on `b` keeps within the limits; kept as standing if it does.
    fn keep(&mut self, b: &Rect) -> bool {
        let Some(entry) = self.entry_of(b) else {
            return true;
        };
        let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
        let mut j = (b.z / LAND_CELL).ceil();
        while j <= ((b.z + b.d) / LAND_CELL).floor() {
            let mut i = (b.x / LAND_CELL).ceil();
            while i <= ((b.x + b.w) / LAND_CELL).floor() {
                let h = height_at(self.land, i * LAND_CELL, j * LAND_CELL);
                lo = lo.min(h);
                hi = hi.max(h);
                i += 1.0;
            }
            j += 1.0;
        }
        if !lo.is_finite() {
            let h = height_at(self.land, b.x + b.w / 2.0, b.z + b.d / 2.0);
            lo = h;
            hi = h;
        }
        let pad = (entry + ENTRY_MAX).min((entry - ENTRY_MAX).max((lo + hi) / 2.0));
        if (pad - lo).max(hi - pad) > CUT_MAX - SLOPE_MARGIN {
            return false;
        }
        let g = LAND_CELL;
        for (q, e) in &self.pads {
            let touches = b.x - g <= q.x + q.w
                && q.x - g <= b.x + b.w
                && b.z - g <= q.z + q.d
                && q.z - g <= b.z + b.d;
            if touches && (e - entry).abs() > PADS_MEET - SLOPE_MARGIN {
                return false;
            }
        }
        self.pads.push((b.clone(), entry));
        true
    }
}

// ---- the edits --------------------------------------------------------------------------------

/// `draft` with road `op.road` built up (see the TS's `buildUp`). `left_out`: buildings left out for the slopes.
pub fn build_up(
    draft: &NeighbourhoodDraft,
    t: &Templates,
    content: &Content,
    op: BuildUpOp,
) -> Edited {
    if let Some(no) = not_built(draft, op.road) {
        return Err(no);
    }
    let r = draft.roads[op.road].clone();
    let name = r.name.clone().unwrap_or_else(|| "it".into());
    let key = road_key(&r);
    let area = area_of_road(draft, op.road);

    // ---- the homes ----
    let mut next = draft.clone();
    let mut homes = 0;
    if op.mode != BuildMode::Buildings {
        if let Ok(filled) = fill_street(draft, t, content, op.road, mix(op.seed, &[&key, "lots"])) {
            // (None whose front is in the town centre.)
            let added: Vec<&PlotSlot> = filled.draft.slots[draft.slots.len()..]
                .iter()
                .filter(|s| !in_centre(draft, front_of(t, s)))
                .collect();
            let most = if op.mode == BuildMode::Both && area == 0 {
                js::round(added.len() as f64 * home_share(draft)) as usize
            } else {
                added.len()
            };
            let n = draft.slots.len();
            let mut with = draft.clone();
            with.slots
                .extend(added.iter().take(most).enumerate().map(|(k, s)| PlotSlot {
                    index: (n + k) as f64,
                    ..(*s).clone()
                }));
            next = renumber(&with, t, &[op.road as i64]);
            homes = most;
        }
        if op.mode == BuildMode::Homes {
            return if homes > 0 {
                Ok(Made::of(next, Vec::new()))
            } else {
                Err(format!("nothing more fits along {name}"))
            };
        }
    }

    // ---- the buildings: rows of lots along it in what the homes left ----
    let mut rand = stream(mix(op.seed, &[&key, "rows"]));
    let ground = town_ground(&next, t, None);
    let (slots, from) = {
        let mut pass = DensePass::of_draft(DenseDraft {
            draft: &next,
            t,
            content,
            ground,
        });
        let from = pass.count();
        let sides: Vec<i8> = r.lots.map_or(vec![1, -1], |l| vec![l]);
        pass.rows_along(
            area.max(0) as usize,
            op.road,
            &sides,
            &mut rand,
            None,
            &RowLimits::default(),
        );
        (pass.result().0, from)
    };
    // Only those near its area; and the ground judged.
    let bx = next
        .open
        .as_ref()
        .and_then(|o| o.areas.get(area.max(0) as usize))
        .cloned();
    let near = |s: &PlotSlot| {
        let Some(b) = bx.as_ref().filter(|_| r.area.is_none()) else {
            return true;
        };
        let c = plot_rect(t, s);
        let (x, z) = (c.x + c.w / 2.0, c.z + c.d / 2.0);
        x >= b.x - NEAR_BOX
            && z >= b.z - NEAR_BOX
            && x <= b.x + b.w + NEAR_BOX
            && z <= b.z + b.d + NEAR_BOX
    };
    let fresh: Vec<PlotSlot> = slots[from..].iter().filter(|s| near(s)).cloned().collect();
    let kept: Vec<PlotSlot> = match next.open.as_ref().and_then(|o| o.land.as_ref()) {
        Some(land) => {
            let mut judge = SlopeJudge::new(
                land,
                &next.roads,
                next.slots.iter().map(|s| plot_rect(t, s)).collect(),
            );
            fresh
                .iter()
                .filter(|s| judge.keep(&plot_rect(t, s)))
                .cloned()
                .collect()
        }
        None => fresh.clone(),
    };
    let left_out = fresh.len() - kept.len();
    if homes == 0 && kept.is_empty() {
        return Err(if left_out > 0 {
            format!("the ground along {name} is too steep for anything more to be built there")
        } else {
            format!("nothing more fits along {name}")
        });
    }
    let mut built = next.clone();
    built.slots = slots[..from].to_vec();
    built
        .slots
        .extend(kept.into_iter().enumerate().map(|(k, s)| PlotSlot {
            index: (from + k) as f64,
            ..s
        }));
    let with = with_buildings(&built, t, content, from, mix(op.seed, &[&key, "places"]));
    let mut out = Made::of(renumber(&with, t, &[op.road as i64]), Vec::new());
    if left_out > 0 {
        out.left_out = Some(left_out);
    }
    Ok(out)
}

/// `draft` with its lots from slot `from` on (laid by the dense pass) made what the generator makes of them (see the
/// TS's `withBuildings`). Drawn from `seed`.
pub fn with_buildings(
    draft: &NeighbourhoodDraft,
    t: &Templates,
    content: &Content,
    from: usize,
    seed: f64,
) -> NeighbourhoodDraft {
    let mut rand = stream(seed);
    let mut fresh: Vec<PlotSlot> = draft.slots[from..].to_vec();
    let centres: Vec<Vec<crate::roads::Pt>> = draft
        .open
        .as_ref()
        .and_then(|o| o.centre.as_ref())
        .map_or(Vec::new(), |c| c.iter().map(|c| c.poly.clone()).collect());
    raise_places(t, &mut fresh, &centres, &mut rand);
    let mut next = draft.clone();
    next.slots.truncate(from);
    next.slots.extend(fresh.iter().cloned());
    for s in &fresh {
        if matches!(s.kind, SlotKind::House | SlotKind::Flats) {
            continue;
        }
        next = with_place_name(&next, content, s.index as usize, &mut rand);
        next = with_lot_place(&next, t, content, s.index as usize);
    }
    next
}

/// Whether lot `s` is one of the town's buildings the build-up lays rather than a home of the lot mix, a farm or a
/// place put down on its own.
pub fn is_town_building(s: &PlotSlot) -> bool {
    match s.kind {
        SlotKind::Flats => true,
        SlotKind::House => {
            s.lot == Some(LotSize::Terrace)
                || s.garden == Some(crate::housegen_types::GardenSize::Tight)
        }
        SlotKind::Shop => match place_of_template(&s.template) {
            Some(PlaceWhat::Zone(z)) => zone(z).compact.contains(&s.template.as_str()),
            _ => false,
        },
        _ => false,
    }
}

/// The town's buildings fronting road `road`, by slot index.
pub fn buildings_on(draft: &NeighbourhoodDraft, t: &Templates, road: usize) -> Vec<usize> {
    if draft.roads.get(road).is_none() {
        return Vec::new();
    }
    let spots = entries_of(draft, t);
    draft
        .slots
        .iter()
        .enumerate()
        .filter(|(i, s)| spots[*i].road == road as i64 && is_town_building(s))
        .map(|(_, s)| s.index as usize)
        .collect()
}

/// `draft` without the town's buildings fronting road `road`; refused if none fronts it, or where the town would lose
/// its last home.
pub fn clear_buildings(draft: &NeighbourhoodDraft, t: &Templates, road: usize) -> Edited {
    let Some(r) = draft.roads.get(road) else {
        return Err("there is no road there".into());
    };
    let on = buildings_on(draft, t, road);
    if on.is_empty() {
        return Err(format!(
            "nothing is built along {}",
            r.name.as_deref().unwrap_or("it")
        ));
    }
    remove_lots_edit(draft, &on.into_iter().collect::<BTreeSet<usize>>())
}

/// `draft` with civic place `op.civic` put down by hand fronting road `op.road` at `op.s` along it (to the metre) on
/// `op.side` (see the TS's `addCivic`; its per-draft memo is left out).
pub fn add_civic(
    draft: &NeighbourhoodDraft,
    t: &Templates,
    content: &Content,
    op: CivicOp,
) -> Edited {
    civic_at(
        draft,
        t,
        content,
        CivicOp {
            s: js::round(op.s),
            ..op
        },
    )
}

fn civic_at(draft: &NeighbourhoodDraft, t: &Templates, content: &Content, op: CivicOp) -> Edited {
    let Some(c) = CIVIC.get(op.civic) else {
        return Err("there is no such civic place".into());
    };
    if let Some(no) = not_built(draft, op.road) {
        return Err(no.replacen("nothing is built", "no civic place goes", 1));
    }
    let r = &draft.roads[op.road];
    if r.lots.is_some_and(|l| l != op.side) {
        return Err("that side of the road looks out over the water".into());
    }
    let area = area_of_road(draft, op.road) as f64;
    let size = draft_area_size(draft, area);
    let label = civic_label(c, size).to_lowercase();
    let wh = draft
        .open
        .as_ref()
        .and_then(|o| o.areas.get(area as usize))
        .map_or(draft.name.clone(), |a| a.name.clone());
    if civic_too_big(c, size) {
        return Err(format!("{wh} is too small for a {label}"));
    }
    if !civic_choices(draft, area)
        .iter()
        .any(|k| k.index == op.civic)
    {
        return Err(format!("{wh} has a {label} already"));
    }
    let at = super::ground::RoadSpot {
        road: op.road as i64,
        s: op.s,
        side: op.side,
    };
    let choice = LotChoice::Place {
        what: PlaceWhat::Civic(op.civic),
        area,
    };
    let seed = mix(op.seed, &[&road_key(r), "civic", &op.civic.to_string()]);
    match add_lot(draft, t, content, at, &choice, seed) {
        Err(e) if e == "There is no room for it here." => {
            Err(format!("there is no room for the {label} here"))
        }
        other => other,
    }
}

/// A civic place an area may be given by hand: its index into `CIVIC` and what it is called.
#[derive(Clone, Debug, PartialEq)]
pub struct CivicOffer {
    pub civic: usize,
    pub label: &'static str,
}

/// The civic places area `area` of `draft` may be given by hand.
pub fn civic_offered(draft: &NeighbourhoodDraft, area: i64) -> Vec<CivicOffer> {
    if area < 0 {
        return Vec::new();
    }
    civic_choices(draft, area as f64)
        .into_iter()
        .map(|c| CivicOffer {
            civic: c.index,
            label: c.name,
        })
        .collect()
}

/// A street just drawn (`drawn`, made by `draw_street` on `before`) built up as `mode` asks: each road it made built up
/// by `build_up`, its seed drawn from `seed`. One edit.
pub fn built_along(
    before: &NeighbourhoodDraft,
    drawn: Edited,
    t: &Templates,
    content: &Content,
    mode: BuildMode,
    seed: f64,
) -> Edited {
    let drawn = drawn?;
    let fresh: Vec<usize> = match &drawn.made {
        Some(m) => m.clone(),
        None => (0..drawn.draft.roads.len())
            .filter(|&i| !before.roads.contains(&drawn.draft.roads[i]))
            .collect(),
    };
    let mut draft = drawn.draft.clone();
    let mut left_out = 0;
    for (k, &road) in fresh.iter().enumerate() {
        let s = js::to_uint32(seed + k as f64 * 0x9e37_79b1_u32 as f64) as f64;
        let Ok(e) = build_up(
            &draft,
            t,
            content,
            BuildUpOp {
                road,
                mode,
                seed: s,
            },
        ) else {
            continue;
        };
        left_out += e.left_out.unwrap_or(0);
        draft = e.draft;
    }
    let mut out = Made::of(draft, drawn.cleared);
    out.made = Some(fresh);
    if left_out > 0 {
        out.left_out = Some(left_out);
    }
    Ok(out)
}
