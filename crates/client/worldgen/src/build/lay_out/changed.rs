//! What a layout changes of the proposal's town: what is built again, what of the proposal's town stays, and the areas
//! and stretches to fill.

use super::*;

/// The area nearest `p`, by the distance to its box.
pub(super) fn nearest_in(area_rects: &[Rect], p: Pt) -> usize {
    (0..area_rects.len()).fold(0, |k, i| {
        if off_rect(&area_rects[i], p) < off_rect(&area_rects[k], p) {
            i
        } else {
            k
        }
    })
}

/// What is built again: the cells whose use changed (all of them in a full build), and the cells zoned at all.
pub(super) fn built_again(
    base: Option<&Proposal>,
    codes: &[u8],
    painted0: &[u8],
    full: bool,
    cols: usize,
    rows: usize,
) -> (Vec<u8>, Option<Vec<u8>>) {
    let mut dirty = vec![0u8; codes.len()];
    let mut zoned: Option<Vec<u8>> = None;
    if full {
        dirty.fill(1);
        zoned = Some(painted0.iter().map(|&c| (c != 0) as u8).collect());
    } else {
        let was = unpack_uses(&uses_of_draft(&base.unwrap().plan));
        for k in 0..codes.len() {
            if painted0[k] != was[k] {
                dirty[k] = 1;
            }
        }
        dirty = grown(&dirty, cols, rows, DIRTY_GROW);
    }
    (dirty, zoned)
}

/// What of the proposal's town stays: its lots, trails and car parks that the new layout leaves be. The draft of the
/// town so far, the areas touched, and the lots cleared. The land those stood on is built again too (`dirty`).
#[allow(clippy::too_many_arguments)]
pub(super) fn what_stays(
    open: &OpenWorldDraft,
    plan: &NeighbourhoodDraft,
    t: &Templates,
    town: &Option<NeighbourhoodDraft>,
    dirty: &mut [u8],
    zoned: &Option<Vec<u8>>,
    full: bool,
    (w, d, cols, rows): (f64, f64, usize, usize),
) -> (NeighbourhoodDraft, BTreeSet<i64>, Vec<PlotSlot>) {
    let mut draft_open = open.clone();
    draft_open.places = Some(Vec::new());
    draft_open.parking = Vec::new();
    draft_open.car_parks = Some(Vec::new());
    draft_open.pads = Default::default();
    let mut draft = NeighbourhoodDraft {
        slots: Vec::new(),
        households: Vec::new(),
        open: Some(draft_open),
        diagnostics: Some(Diagnostics {
            dropped: Vec::new(),
            roads: plan.diagnostics.as_ref().and_then(|g| g.roads.clone()),
            villages: None,
            pieces: None,
            slopes: None,
            motorway: None,
        }),
        ..plan.clone()
    };
    let mut touched: BTreeSet<i64> = BTreeSet::new();
    let mut cleared: Vec<PlotSlot> = Vec::new();
    if let Some(town) = town.as_ref().filter(|t| t.open.is_some()) {
        let tops = town.open.as_ref().unwrap();
        let area_map: Vec<i64> = tops
            .areas
            .iter()
            .map(|a| {
                open.areas
                    .iter()
                    .position(|b| b.name == a.name)
                    .map_or(-1, |i| i as i64)
            })
            .collect();
        let (gone_lots, gone_trails) =
            cleared_for(town, plan, t, dirty, zoned.as_deref(), &area_map);
        let amap = |a: f64| area_map[a as usize];
        for &i in &gone_lots {
            touched.insert(amap(town.slots[i].area.unwrap_or(0.0)));
        }
        cleared.extend(gone_lots.iter().map(|&i| PlotSlot {
            area: Some(amap(town.slots[i].area.unwrap_or(0.0)) as f64),
            ..town.slots[i].clone()
        }));
        // (The land what was cleared stood on is built again too.)
        if !full {
            for &i in &gone_lots {
                for k in rect_cells(&plot_rect(t, &town.slots[i]), cols, rows) {
                    dirty[k] = 1;
                }
            }
        }
        let left = remove_lots(town, &gone_lots);
        let lo = left.open.as_ref().unwrap();
        // (Its car parks whose area stays and whose bays are all clear of the layout's roads, each whole.)
        let ground = Ground::new(w as usize, d as usize, &plan.roads, &plan.greens);
        let drop: Vec<usize> = (0..lo.parking.len())
            .filter(|&i| {
                amap(lo.parking[i].area) < 0
                    || !ground.free(
                        &bay_rect(lo.parking[i].x, lo.parking[i].z, lo.parking[i].yaw),
                        0.0,
                        false,
                    )
            })
            .collect();
        let (kept_bays, kept_parks) = without_bays(&lo.parking, lo.car_parks.as_deref(), drop);
        let parking: Vec<ParkingBay> = kept_bays
            .into_iter()
            .map(|p| ParkingBay {
                area: amap(p.area) as f64,
                ..p
            })
            .collect();
        let car_parks: Vec<CarPark> = kept_parks
            .unwrap_or_default()
            .into_iter()
            .map(|p| CarPark {
                area: amap(p.area) as f64,
                ..p
            })
            .collect();
        let roads: Vec<RoadPlan> = plan
            .roads
            .iter()
            .enumerate()
            .filter(|(i, _)| !gone_trails.contains(i))
            .map(|(_, r)| r.clone())
            .collect();
        draft.roads = roads;
        draft.slots = left
            .slots
            .iter()
            .map(|s| PlotSlot {
                area: Some(amap(s.area.unwrap_or(0.0)) as f64),
                ..s.clone()
            })
            .collect();
        let o = draft.open.as_mut().unwrap();
        o.places = Some(
            lo.places
                .clone()
                .unwrap_or_default()
                .into_iter()
                .map(|p| client_base::protocol_town::TownPlace {
                    area: amap(p.area) as f64,
                    ..p
                })
                .collect(),
        );
        o.pads = lo.pads.clone();
        o.parking = parking;
        o.car_parks = Some(car_parks);
    }
    touched.remove(&-1);

    (draft, touched, cleared)
}

/// The areas, and the stretches to fill: the areas the draft needs made, the dirty stretches of road sorted by area,
/// and each area whose land changed noted in `touched`; each changed area's parking is laid again after.
pub(super) fn areas_and_stretches(
    mut draft: NeighbourhoodDraft,
    town: &Option<NeighbourhoodDraft>,
    content: &Content,
    seed: f64,
    dirty: &[u8],
    full: bool,
    touched: &mut BTreeSet<i64>,
) -> Stretched {
    let base_ids: BTreeSet<String> = town
        .as_ref()
        .map_or(BTreeSet::new(), |t| t.roads.iter().map(road_id).collect());
    let fresh: BTreeSet<usize> = (0..draft.roads.len())
        .filter(|&i| !base_ids.contains(&road_id(&draft.roads[i])))
        .collect();
    let (made_draft, made_villages) = areas_for(&draft, content, seed, Some(dirty), Some(&fresh));
    draft = made_draft;
    let areas: Vec<TownArea> = draft.open.as_ref().unwrap().areas.clone();
    let area_rects: Vec<Rect> = areas.iter().map(area_rect).collect();
    let nearest_area = |p: Pt| nearest_in(&area_rects, p);
    let mut stretches: Vec<(crate::proposal::Stretch, usize)> =
        stretches_of(&draft, Some(dirty), Some(&fresh))
            .into_iter()
            .filter(|st| st.dirty)
            .map(|st| {
                let a = draft.roads[st.road]
                    .area
                    .map_or_else(|| nearest_area(st.mid), |a| a as usize);
                (st, a)
            })
            .collect();
    stretches.sort_by(|x, y| {
        x.1.cmp(&y.1).then_with(|| {
            let dx =
                dist(x.0.mid, middle(&area_rects[x.1])) - dist(y.0.mid, middle(&area_rects[y.1]));
            dx.partial_cmp(&0.0).unwrap_or(std::cmp::Ordering::Equal)
        })
    });
    for (_, a) in &stretches {
        touched.insert(*a as i64);
    }
    for &i in &fresh {
        if let Some(a) = draft.roads.get(i).and_then(|r| r.area) {
            touched.insert(a as i64);
        }
    }
    for &v in &made_villages {
        touched.insert(v as i64);
    }
    if full {
        for a in 0..areas.len() {
            touched.insert(a as i64);
        }
    }

    // (Each changed area's parking is laid again after.)
    {
        let o = draft.open.as_ref().unwrap();
        let drop: Vec<usize> = (0..o.parking.len())
            .filter(|&i| touched.contains(&(o.parking[i].area as i64)))
            .collect();
        let o2 = open_without_bays(o, drop);
        draft.open = Some(o2);
    }
    Stretched {
        draft,
        areas,
        area_rects,
        stretches,
        made_villages,
    }
}

/// What `areas_and_stretches` makes: the draft with its areas, their boxes, the stretches to fill (each with its area)
/// and the villages made.
pub(super) struct Stretched {
    pub(super) draft: NeighbourhoodDraft,
    pub(super) areas: Vec<TownArea>,
    pub(super) area_rects: Vec<Rect>,
    pub(super) stretches: Vec<(crate::proposal::Stretch, usize)>,
    pub(super) made_villages: Vec<usize>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nearest_in_picks_the_area_whose_box_is_nearest() {
        let areas = [rect(0.0, 0.0, 10.0, 10.0), rect(100.0, 0.0, 10.0, 10.0)];
        assert_eq!(nearest_in(&areas, [95.0, 5.0]), 1);
        assert_eq!(nearest_in(&areas, [12.0, 5.0]), 0);
        // Inside a box is nearest it, a tie goes to the first.
        assert_eq!(nearest_in(&areas, [5.0, 5.0]), 0);
    }
}
