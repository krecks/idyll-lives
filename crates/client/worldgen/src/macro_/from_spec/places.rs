//! What the lots make of the world once they are down: the named places' names, the centre made the densest, and the
//! places the tags name.

use super::lots::civic_size;
use super::*;

/// The named places' names: each lot as its place is called, none twice.
pub(super) fn name_places(dr: &mut Draft) {
    let (content, spec, town_seed) = (dr.content, dr.spec, dr.town_seed);
    let slots = &mut dr.slots;
    let (plans, world_roads) = (&dr.plans, &dr.world_roads);
    let mut names_stream = mulberry32(xor_seed(town_seed, PLACE_NAMES));
    name_lots(content, slots, plans, world_roads, spec.civic, &mut || {
        names_stream.next()
    });
}

/// The centre made the densest: narrowed to its high street where the land round it is the emptier.
pub(super) fn densest_high_street(dr: &mut Draft) {
    let (t, spec) = (dr.t, dr.spec);
    let (w, d) = (dr.w, dr.d);
    let (wu, du) = (w as usize, d as usize);
    let (plans, slots, world_roads, water_mask, all_greens) = (
        &dr.plans,
        &dr.slots,
        &dr.world_roads,
        &dr.water_mask,
        &dr.all_greens,
    );
    let centre = &mut dr.centre;
    let rect_of = |s: &PlotSlot| plot_rect(t, s);
    if let (Some(c), false) = (centre.as_mut(), spec.classic) {
        {
            let built: Vec<(Rect, bool)> = slots
                .iter()
                .map(|s| {
                    (
                        rect_of(s),
                        s.dress.is_some()
                            && (s.kind == SlotKind::Shop || s.kind == SlotKind::Flats),
                    )
                })
                .collect();
            densest_centre(
                c,
                world_roads,
                wu,
                du,
                Some(water_mask),
                all_greens,
                &built,
                &plans[0].rect,
            );
        }
    }
}

/// The places the tags name.
pub(super) fn tag_places(dr: &mut Draft) {
    let (content, t, spec) = (dr.content, dr.t, dr.spec);
    let (plans, slots, world_roads) = (&dr.plans, &dr.slots, &dr.world_roads);
    let mut dense = || dr.dense_stream.next();
    let centre = &dr.centre;
    let areas_named: Vec<(String, Vec<usize>)> = plans
        .iter()
        .map(|a| (a.name.clone(), a.roads.clone()))
        .collect();
    let centre_areas: Vec<f64> = centre.iter().map(|c| c.area).collect();
    let size_of = |a: usize| civic_size(spec, a);
    let places = town_places(
        content,
        t,
        world_roads,
        &areas_named,
        slots,
        &centre_areas,
        &size_of,
        &mut dense,
    );
    dr.places = places;
}
