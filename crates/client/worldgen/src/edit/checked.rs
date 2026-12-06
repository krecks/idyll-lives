//! The town checks on a town nobody lives in yet, straight from its draft: a port of web/src/game/edit/checked.ts.
//! `checked_town` writes the part of a town file the checks read as `assemble_town` would write it, with nobody living
//! there; `edited_problems` is what step 2's `edit` job checks.

use client_base::content_index::Content;
use client_base::protocol_town::RoadKind;

use crate::land_edit::wet_tile;
use crate::roads::road_exits;
use crate::town::{homes_on, plot_kind_of};
use crate::town_check::{
    CheckedArea, CheckedMeta, CheckedPlot, CheckedTown, Problems, town_problems,
};
use crate::town_types::{NeighbourhoodDraft, SlotKind, Templates, plot_rect};
use crate::world::Expected;
use client_base::protocol_town::TownSize;

/// A plot kind as the town file writes it.
pub(crate) fn plot_kind_word(k: client_base::protocol_town::PlotKind) -> String {
    serde_json::to_value(k)
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_default()
}

/// The part of `draft`'s town file the checks read, written as `assemble_town` writes it, with nobody living there.
pub fn checked_town<'a>(draft: &'a NeighbourhoodDraft, t: &Templates) -> CheckedTown<'a> {
    let open = draft.open.as_ref();
    let (w, d) = (draft.width, draft.depth);
    let plots = draft
        .slots
        .iter()
        .map(|s| {
            let r = plot_rect(t, s);
            CheckedPlot {
                x: r.x,
                z: r.z,
                w: r.w,
                d: r.d,
                public: s.kind != SlotKind::House && s.kind != SlotKind::Flats,
                area: Some(s.area.unwrap_or(0.0)),
                kind: Some(plot_kind_word(plot_kind_of(s))),
            }
        })
        .collect();
    let lot_looks: Vec<usize> = draft
        .slots
        .iter()
        .filter(|s| s.dress.is_some())
        .map(|s| s.index as usize)
        .collect();
    // (A place's ways out are where its roads, not its footpaths, leave the world; a classic town's, any road's.)
    let exits = if open.is_some() {
        let ways: Vec<_> = draft
            .roads
            .iter()
            .filter(|r| r.kind != Some(RoadKind::Trail))
            .cloned()
            .collect();
        road_exits(&ways, w, d)
    } else {
        road_exits(&draft.roads, w, d)
    };
    let land = open.and_then(|o| o.land.as_ref());
    CheckedTown {
        width: w,
        depth: d,
        plots,
        walls: Vec::new(),
        exits,
        sims: Vec::new(),
        households: Vec::new(),
        roads: Some(draft.roads.clone()),
        areas: open.map(|o| {
            o.areas
                .iter()
                .map(|a| CheckedArea {
                    name: a.name.clone(),
                    x: a.x,
                    z: a.z,
                    w: a.w,
                    d: a.d,
                })
                .collect()
        }),
        water: open.map(|o| o.water.clone()),
        land_wet: land.map(|land| {
            Box::new(move |x: f64, z: f64| {
                x >= 0.0 && z >= 0.0 && x < w && z < d && wet_tile(land, x.floor(), z.floor())
            }) as Box<dyn Fn(f64, f64) -> bool + 'a>
        }),
        meta: CheckedMeta {
            roads: Some(draft.roads.clone()),
            paths: None,
            facing: Some(draft.slots.iter().map(|s| s.facing as u8 as f64).collect()),
            zones: open.map(|o| o.zones.iter().map(|z| (z.kind, z.poly.clone())).collect()),
            greens: Some(draft.greens.clone()),
            places: open.and_then(|o| o.places.clone()),
            centre: open.and_then(|o| o.centre.clone()),
            lot_looks: (!lot_looks.is_empty()).then_some(lot_looks),
        },
        parking: open.map(|o| o.parking.clone()),
        car_parks: open.and_then(|o| o.car_parks.clone()),
    }
}

/// The checks of how the generator fills a town, which an edited town needn't keep.
fn generated_only(line: &str) -> bool {
    line.starts_with("the centre's open land is ") || line == "the main town has no centre"
}

/// What is wrong with an edited town: its layout checked as every generated world's is, but nothing asked of how
/// filled it is, only that a town or a city has somewhere for every career to work; and fewer than two homes is hard.
pub fn edited_problems(draft: &NeighbourhoodDraft, t: &Templates, content: &Content) -> Problems {
    let size = draft
        .world
        .as_ref()
        .and_then(|w| w.options.as_ref())
        .map(|o| o.town);
    let expect = Expected {
        built: 0.0,
        empty: None,
        meadow: false,
        quarters: 0.0,
        homes: 0.0,
        careers: matches!(size, Some(TownSize::Town) | Some(TownSize::City)),
        exits: None,
    };
    let careers: Vec<String> = content
        .career_categories
        .iter()
        .map(|c| c.id.clone())
        .collect();
    let found = town_problems(
        &checked_town(draft, t),
        Some(&expect),
        false,
        &careers,
        false,
    );
    let homes = draft.slots.iter().fold(0.0, |n, s| n + homes_on(s, true));
    let mut hard: Vec<String> = found
        .hard
        .into_iter()
        .filter(|l| !generated_only(l))
        .collect();
    if homes < 2.0 {
        hard.push(format!(
            "fewer than two homes ({})",
            client_base::js::number_to_string(homes)
        ));
    }
    Problems {
        hard,
        soft: found.soft,
    }
}
