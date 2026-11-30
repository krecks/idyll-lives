//! What step 2 (Streets & zones) asks of the layout's own edits and figures, in one place (`ui/townedit/layoutApi.ts`):
//! the zones as drawn, the summary in a line, and the edits the generation side has none of: the Village tool's village
//! as streets and zones, and the panel's Clear all and Clear zones.

use std::collections::BTreeSet;

use client_base::render_types::UseKind;
use client_worldgen::edit::ground::open_without_bays;
use client_worldgen::edit::lots::remove_lots;
use client_worldgen::edit::uses::{no_use_cells, uses_of_draft};
use client_worldgen::edit::{Edited, Made};
use client_worldgen::open_draft::UseLayer;
use client_worldgen::proposal::UsesSummary;
use client_worldgen::town_types::{NeighbourhoodDraft, PlotSlot, SlotKind, Templates, plot_rect};
use client_worldgen::uses::{
    USE_CELL, pack_uses, unpack_uses, use_code, uses_for,
};

pub use client_worldgen::edit::uses::{UseStamp, needs_settle, paint_uses, road_reach};
pub use client_worldgen::proposal::{BUILD_REACH, hatched, uses_summary};

/// "Beside streets only": the brush paints only this near a road (m).
pub const BESIDE_STREETS: f64 = 40.0;

/// The layer a draft paints on: its own, else an empty one for its world.
pub fn layer_of(draft: &NeighbourhoodDraft) -> UseLayer {
    uses_of_draft(draft)
}

/// `draft` with `layer` as its uses.
fn set_uses(draft: &NeighbourhoodDraft, layer: UseLayer) -> NeighbourhoodDraft {
    let Some(open) = draft.open.as_ref() else {
        return draft.clone();
    };
    let mut out = draft.clone();
    out.open = Some(client_worldgen::open_draft::OpenWorldDraft {
        uses: Some(layer),
        ..open.clone()
    });
    out
}

/// `draft`'s zones as the overlay draws them: none on a road (nor on the water, `no_use_cells`), as Build puts nothing
/// there. A street drawn across zones leaves the cells under it painted (taken off it, it gives them back), and they
/// were drawn over its asphalt, a homes zone's orange tinting it brown. None: no zones.
pub fn shown_uses(draft: &NeighbourhoodDraft) -> Option<UseLayer> {
    let layer = draft.open.as_ref()?.uses.as_ref()?;
    let codes = unpack_uses(layer);
    let none = no_use_cells(draft);
    if !codes.iter().zip(&none).any(|(c, n)| *c != 0 && *n != 0) {
        return Some(layer.clone());
    }
    let kept: Vec<f64> = codes
        .iter()
        .zip(&none)
        .map(|(c, n)| if *n != 0 { 0.0 } else { *c as f64 })
        .collect();
    Some(pack_uses(&kept, layer.cols, layer.rows))
}

/// The summary in a line: "Homes ≈ 84 · Shops ≈ 12 · Parks 3 · Public 5".
pub fn summary_line(s: &UsesSummary) -> String {
    use client_base::js::number_to_string as n;
    format!(
        "Homes ≈ {} · Shops ≈ {} · Parks {} · Public {}",
        n(s.homes),
        n(s.shops),
        n(s.parks),
        n(s.public)
    )
}

// ---- the panel's and the Village tool's edits --------------------------------------------------------

/// The use a lot of the generator's stands for (`proposal.ts` maps them the same way); None: none (a farm).
fn use_of_lot(s: &PlotSlot) -> Option<UseKind> {
    use client_worldgen::town_types::LotSize;
    match s.kind {
        SlotKind::House => match s.lot {
            Some(LotSize::Farm) => None,
            Some(LotSize::Terrace) => Some(UseKind::Rows),
            _ => Some(UseKind::Homes),
        },
        SlotKind::Flats => Some(UseKind::Rows),
        SlotKind::Shop => Some(UseKind::Shops),
        _ => Some(UseKind::Green),
    }
}

/// The Village tool's village in step 2 (`placed`, a `place_village` on `before`): its streets kept, its lots and car
/// parks taken off and the lots painted as the zones they stood for. A refusal as it was.
pub fn village_as_layout(before: &NeighbourhoodDraft, placed: Edited, t: &Templates) -> Edited {
    let Ok(placed) = placed else { return placed };
    let draft = &placed.draft;
    let Some(open) = draft.open.as_ref() else {
        return Ok(placed);
    };
    let area = open.areas.len() as i64 - 1;
    if area <= 0 || area < before.open.as_ref().map_or(0, |o| o.areas.len()) as i64 {
        return Ok(placed);
    }
    let area = area as usize;
    let lots: BTreeSet<usize> = draft
        .slots
        .iter()
        .filter(|s| s.area.unwrap_or(0.0) == area as f64)
        .map(|s| s.index as usize)
        .collect();
    let layer = layer_of(draft);
    let mut codes: Vec<f64> = unpack_uses(&layer).iter().map(|c| *c as f64).collect();
    let none = no_use_cells(draft);
    let (cols, rows) = (layer.cols as i64, layer.rows as i64);
    for &i in &lots {
        let Some(use_) = use_of_lot(&draft.slots[i]) else {
            continue;
        };
        let r = plot_rect(t, &draft.slots[i]);
        let mut j = (r.z / USE_CELL).floor() as i64;
        while (j as f64) < ((r.z + r.d) / USE_CELL).ceil() {
            let mut k = (r.x / USE_CELL).floor() as i64;
            while (k as f64) < ((r.x + r.w) / USE_CELL).ceil() {
                if k >= 0 && j >= 0 && k < cols && j < rows && none[(j * cols + k) as usize] == 0 {
                    codes[(j * cols + k) as usize] = use_code(use_);
                }
                k += 1;
            }
            j += 1;
        }
    }
    let bare = remove_lots(draft, &lots);
    let open = bare.open.as_ref().expect("a draft with zones");
    let bays: Vec<usize> = open
        .parking
        .iter()
        .enumerate()
        .filter(|(_, p)| p.area == area as f64)
        .map(|(i, _)| i)
        .collect();
    let mut zoned = open_without_bays(open, bays);
    zoned.uses = Some(pack_uses(&codes, layer.cols, layer.rows));
    let mut out = placed.clone();
    out.draft = NeighbourhoodDraft {
        open: Some(zoned),
        ..bare
    };
    Ok(out)
}

/// Clear zones: every zone gone, the streets as they are.
pub fn clear_zones(draft: &NeighbourhoodDraft) -> Edited {
    let Some(open) = draft.open.as_ref() else {
        return Err("this town has no zones".into());
    };
    let empty = uses_for(draft);
    if open.uses.as_ref().is_none_or(|u| u.cells.len() <= 2) {
        return Ok(Made::of(draft.clone(), Vec::new()));
    }
    Ok(Made::of(set_uses(draft, empty), Vec::new()))
}

/// Clear all: bare land to lay out from scratch. The main town's area is kept (where its centre is to be); every road
/// goes, every village, lot, place, car park and zone. The first street is then drawn in from the edge of the world
/// (the Street tool says so while the land is bare).
pub fn clear_all(draft: &NeighbourhoodDraft) -> Edited {
    let Some(open) = draft.open.as_ref() else {
        return Err("this town has no land to clear".into());
    };
    let lots: BTreeSet<usize> = draft.slots.iter().map(|s| s.index as usize).collect();
    let bare = remove_lots(draft, &lots);
    let areas = open.areas.iter().take(1).cloned().collect();
    let bo = bare.open.as_ref().expect("a draft with land");
    let cleared = NeighbourhoodDraft {
        roads: Vec::new(),
        greens: Vec::new(),
        open: Some(client_worldgen::open_draft::OpenWorldDraft {
            areas,
            parking: Vec::new(),
            car_parks: Some(Vec::new()),
            pads: Default::default(),
            places: Some(Vec::new()),
            centre: Some(Vec::new()),
            squares: Some(Vec::new()),
            uses: Some(uses_for(draft)),
            ..bo.clone()
        }),
        ..bare.clone()
    };
    Ok(Made::of(cleared, lots.into_iter().collect()))
}

/// A village moved in step 2 (`moved`, a `move_village` of `area` by `dx`, `dz` m on `before`): the zones in its box go
/// with it, by whole cells.
pub fn village_zones_moved(
    before: &NeighbourhoodDraft,
    moved: Edited,
    area: usize,
    dx: f64,
    dz: f64,
) -> Edited {
    let Ok(mut m) = moved else { return moved };
    let (Some(a), Some(layer)) = (
        before.open.as_ref().and_then(|o| o.areas.get(area)),
        before.open.as_ref().and_then(|o| o.uses.as_ref()),
    ) else {
        return Ok(m);
    };
    let (cols, rows) = (layer.cols as i64, layer.rows as i64);
    let was = unpack_uses(layer);
    let mut codes = was.clone();
    let di = client_base::js::round(dx / USE_CELL) as i64;
    let dj = client_base::js::round(dz / USE_CELL) as i64;
    let i0 = ((a.x / USE_CELL).floor() as i64).max(0);
    let i1 = (((a.x + a.w) / USE_CELL).ceil() as i64).min(cols - 1);
    let j0 = ((a.z / USE_CELL).floor() as i64).max(0);
    let j1 = (((a.z + a.d) / USE_CELL).ceil() as i64).min(rows - 1);
    for j in j0..=j1 {
        for i in i0..=i1 {
            codes[(j * cols + i) as usize] = 0;
        }
    }
    for j in j0..=j1 {
        for i in i0..=i1 {
            let (ti, tj) = (i + di, j + dj);
            if was[(j * cols + i) as usize] != 0 && ti >= 0 && tj >= 0 && ti < cols && tj < rows {
                codes[(tj * cols + ti) as usize] = was[(j * cols + i) as usize];
            }
        }
    }
    let codes: Vec<f64> = codes.iter().map(|c| *c as f64).collect();
    m.draft = set_uses(&m.draft, pack_uses(&codes, layer.cols, layer.rows));
    Ok(m)
}
