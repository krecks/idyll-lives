//! What of the proposal's town stays when the layout changes: ways, own trails, what a change clears.

use super::*;

// ---- what of the proposal's town stays ---------------------------------------------------------------

/// The edge of the nearest road but a footpath to `p`, on `index`'s roads; Infinity if none within 60 m.
fn to_way(index: &RoadIndex, roads: &[RoadPlan], p: Pt) -> f64 {
    let mut best = f64::INFINITY;
    for (r, hit) in index.around(p[0], p[1], 60.0) {
        if roads[r].kind != Some(RoadKind::Trail) {
            best = best.min(hit.dist - roads[r].width / 2.0);
        }
    }
    best
}

/// The footpath outdoor lot `s` is at the end of (its end within 6 m of it).
pub(super) fn own_trail(roads: &[RoadPlan], t: &Templates, s: &PlotSlot) -> Option<usize> {
    let r = plot_rect(t, s);
    roads.iter().position(|road| {
        road.kind == Some(RoadKind::Trail)
            && off_rect(&r, road.points[road.points.len() - 1]) <= 6.0
    })
}

/// What of the proposal's town is cleared for the layout `plan`: lots, and the footpaths
/// that led to the outdoor spots cleared (by their index in `plan`).
pub(super) fn cleared_for(
    town: &NeighbourhoodDraft,
    plan: &NeighbourhoodDraft,
    t: &Templates,
    dirty: &[u8],
    zoned: Option<&[u8]>,
    area_map: &[i64],
) -> (BTreeSet<usize>, BTreeSet<usize>) {
    let layer = uses_of_draft(plan);
    let (cols, rows) = (layer.cols as usize, layer.rows as usize);
    let mut lots = BTreeSet::new();
    let mut trails = BTreeSet::new();
    let ids: BTreeSet<String> = plan.roads.iter().map(road_id).collect();
    let same = town.roads.len() == plan.roads.len()
        && town.roads.iter().all(|r| ids.contains(&road_id(r)));
    // (The roads but the footpaths.)
    let ways: Vec<RoadPlan> = plan
        .roads
        .iter()
        .filter(|r| r.kind != Some(RoadKind::Trail))
        .cloned()
        .collect();
    let ground = Ground::new(
        plan.width as usize,
        plan.depth as usize,
        &ways,
        &plan.greens,
    );
    let (was, now) = (RoadIndex::new(&town.roads), RoadIndex::new(&plan.roads));
    let over = |cells: &[usize], mask: &[u8]| cells.iter().any(|&c| mask[c] == 1);
    for s in &town.slots {
        let r = plot_rect(t, s);
        let farm = s.lot == Some(LotSize::Farm);
        let mask = match zoned {
            Some(z) if farm => z,
            _ => dirty,
        };
        let mut gone = area_map[s.area.unwrap_or(0.0) as usize] < 0
            || over(&rect_cells(&r, cols, rows), mask)
            || !ground.free(&r, 0.0, true);
        if !gone && s.kind == SlotKind::Outdoor {
            gone = own_trail(&town.roads, t, s)
                .is_none_or(|k| !ids.contains(&road_id(&town.roads[k])));
        } else if !gone && !same {
            let f = front_of(t, s);
            gone = to_way(&now, &plan.roads, f) > to_way(&was, &town.roads, f) + 0.5;
        }
        if !gone {
            continue;
        }
        lots.insert(s.index as usize);
        if s.kind == SlotKind::Outdoor
            && let Some(k) = own_trail(&plan.roads, t, s)
        {
            trails.insert(k);
        }
    }
    (lots, trails)
}
