//! The town a layout builds, before its land is settled.

use super::*;

mod changed;
mod lots;
mod town;

use crate::open_draft::OpenWorldDraft;
use crate::proposal::Stretch;
use crate::world::WorldSpec;
use changed::{Stretched, areas_and_stretches, built_again, nearest_in, what_stays};

/// The town being laid out from a layout, once its changes are known: the layout's inputs, what changed of the
/// proposal's town, the frontage with land painted along it, and the dense pass with the placers lending it their
/// ground.
struct Laying<'a> {
    t: &'a Templates,
    content: &'a Content,
    base: Option<&'a Proposal>,
    open: &'a OpenWorldDraft,
    seed: f64,
    w: f64,
    d: f64,
    cols: usize,
    rows: usize,
    full: bool,
    /// The land's uses, and the cells to be built again.
    codes: &'a [u8],
    dirty: &'a [u8],
    touched: &'a BTreeSet<i64>,
    cleared: &'a [PlotSlot],
    draft: &'a NeighbourhoodDraft,
    areas: &'a [TownArea],
    area_rects: &'a [Rect],
    stretches: &'a [(Stretch, usize)],
    /// The uses painted where to be built again, and the draft's roads.
    mask: &'a [u8],
    roads: &'a [RoadPlan],
    spec: WorldSpec,
    // The frontage (`frontage_by_area`).
    fronted_roads: Vec<usize>,
    town_fronts: Vec<usize>,
    meets: HashMap<usize, Vec<f64>>,
    lens: HashMap<usize, Vec<f64>>,
    by_area: Vec<Vec<Frontage>>,
    built_along: BTreeSet<usize>,
    // The lots laid so far: the pass, the placers beside it, and what each step leaves for the next.
    pass: DensePass<'a>,
    pass_from: usize,
    placers: Vec<LotPlacer<'a>>,
    green_parks: BTreeSet<usize>,
    fresh_rows: Vec<f64>,
    trails: Vec<RoadPlan>,
}

/// The use code (0: none) of the painted cell at (`x`, `z`).
fn code_in(mask: &[u8], cols: usize, rows: usize, x: f64, z: f64) -> u8 {
    let (ci, cj) = ((x / USE_CELL).floor(), (z / USE_CELL).floor());
    if ci >= 0.0 && cj >= 0.0 && ci < cols as f64 && cj < rows as f64 {
        mask[(cj * cols as f64 + ci) as usize]
    } else {
        0
    }
}

/// The slots of the placers, those `current` still lays and the pass, from the pass's `pass_from`th on.
fn new_slots(
    pass_from: usize,
    placers: &[LotPlacer],
    current: &[&LotPlacer],
    pass: &DensePass,
) -> Vec<PlotSlot> {
    let mut out: Vec<PlotSlot> = placers
        .iter()
        .flat_map(|p| p.slots.iter().cloned())
        .collect();
    for p in current {
        out.extend(p.slots.iter().cloned());
    }
    out.extend(pass.lots.slots[pass_from..].iter().cloned());
    out
}

/// The dense pass over a town laid already, putting a lot down only where its use is painted.
fn lay_pass<'a>(
    draft: &'a NeighbourhoodDraft,
    t: &'a Templates,
    content: &'a Content,
    mask: &'a [u8],
    cols: usize,
    rows: usize,
) -> DensePass<'a> {
    let ground = town_ground(draft, t, None);
    let mut pass = DensePass::of_draft(DenseDraft {
        draft,
        t,
        content,
        ground,
    });
    pass.allow = Some(Box::new(move |r: &Rect, u: BuildingUse| {
        use_of(u).is_some_and(|kind| painted(mask, &poly_cells(&rect_poly(r), cols, rows), kind))
    }));
    pass
}

/// The town `plan` (step 2's layout) builds, before its land is settled. `base`: the
/// proposal it was laid out from (None: everything zoned is built from the uses).
pub fn lay_out_uses(
    base: Option<&Proposal>,
    plan: &NeighbourhoodDraft,
    t: &Templates,
    content: &Content,
    seed: f64,
) -> NeighbourhoodDraft {
    let Some(open) = plan.open.as_ref().filter(|o| !o.areas.is_empty()) else {
        return plan.clone();
    };
    let (w, d) = (plan.width, plan.depth);
    let layer = uses_of_draft(plan);
    let (cols, rows) = (layer.cols as usize, layer.rows as usize);
    let painted0 = unpack_uses(&layer);
    // (Land zoned too far from a road builds nothing, but a green that becomes an outdoor spot.)
    let mut codes = painted0.clone();
    let far = hatched(plan);
    for k in 0..codes.len() {
        if far[k] != 0 {
            codes[k] = 0;
        }
    }
    let full = base.is_none() || seed != PROPOSAL_SEED;
    let town = base.map(|b| without_uses(b.built_plan.as_ref().unwrap_or(&b.built)));
    let (mut dirty, zoned) = built_again(base, &codes, &painted0, full, cols, rows);
    let (draft, mut touched, cleared) = what_stays(
        open,
        plan,
        t,
        &town,
        &mut dirty,
        &zoned,
        full,
        (w, d, cols, rows),
    );
    let Stretched {
        draft,
        areas,
        area_rects,
        stretches,
        made_villages,
    } = areas_and_stretches(draft, &town, content, seed, &dirty, full, &mut touched);
    // ---- where new things go: the land painted a use, and to be built again ----
    let mask: Vec<u8> = (0..codes.len())
        .map(|k| if dirty[k] != 0 { codes[k] } else { 0 })
        .collect();
    let roads: Vec<RoadPlan> = draft.roads.clone();
    let pass = lay_pass(&draft, t, content, &mask, cols, rows);
    let pass_from = pass.count();
    let mut lay = Laying {
        t,
        content,
        base,
        open,
        seed,
        w,
        d,
        cols,
        rows,
        full,
        codes: &codes,
        dirty: &dirty,
        touched: &touched,
        cleared: &cleared,
        draft: &draft,
        areas: &areas,
        area_rects: &area_rects,
        stretches: &stretches,
        mask: &mask,
        roads: &roads,
        spec: spec_for(&draft),
        fronted_roads: Vec::new(),
        town_fronts: Vec::new(),
        meets: HashMap::new(),
        lens: HashMap::new(),
        by_area: Vec::new(),
        built_along: BTreeSet::new(),
        pass,
        pass_from,
        placers: Vec::new(),
        green_parks: BTreeSet::new(),
        fresh_rows: Vec::new(),
        trails: Vec::new(),
    };
    lay.frontage_by_area();
    lay.green_parks();
    lay.fresh_rows();
    lay.farm_shops();
    lay.lots_by_area();
    lay.town_buildings();
    lay.infill();
    lay.outdoor_spots();
    let mut next = lay.into_next();
    // ---- parking in each area changed; a village with too few lots goes with the nearest area ----
    let mut villages: Vec<usize> = made_villages.clone();
    villages.extend(
        touched
            .iter()
            .filter(|&&a| a > 0 && !made_villages.contains(&(a as usize)))
            .map(|&a| a as usize),
    );
    villages.sort();
    let touched_u: BTreeSet<usize> = touched
        .iter()
        .filter(|&&a| a >= 0)
        .map(|&a| a as usize)
        .collect();
    next = fold_small_villages(
        &parked_again(&next, t, content, &touched_u, seed),
        &villages,
        t,
    );
    // ---- the houses numbered along every street ----
    let every: Vec<i64> = (0..next.roads.len() as i64).collect();
    renumber(&next, t, &every)
}
