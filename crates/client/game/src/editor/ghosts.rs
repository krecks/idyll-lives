//! The ghosts of step 2's edits (`ui/townedit/ghosts.ts`): what the plan draft has that the town on screen hasn't yet,
//! and what it no longer has, until the town is built again with them.
//!
//! The two drafts are compared by what each thing is, not by its index: a lot by its rectangle, house and kind, a road
//! by its line.

use std::collections::{BTreeMap, BTreeSet};

use client_base::js;
use client_base::protocol_town::RoadPlan;
use client_base::render_types::{GhostLot, GhostLotTone, GhostRoad, GhostRoadTone, TownGhosts};
use client_worldgen::town_types::{NeighbourhoodDraft, PlotSlot, Rect, Templates, plot_rect};

/// What a tool or the session shows besides the edits' own ghosts (`Partial<TownGhosts>`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PartialGhosts {
    pub roads: Vec<GhostRoad>,
    pub lots: Vec<GhostLot>,
    pub boxes: Vec<client_base::render_types::GhostBox>,
}

impl From<TownGhosts> for PartialGhosts {
    fn from(g: TownGhosts) -> Self {
        PartialGhosts {
            roads: g.roads,
            lots: g.lots,
            boxes: g.boxes,
        }
    }
}

/// A lot's rectangle on the town (m).
pub fn lot_box(t: &Templates, s: &PlotSlot) -> Rect {
    plot_rect(t, s)
}

/// A lot ghost of a rectangle.
pub fn lot_ghost(b: &Rect, tone: GhostLotTone) -> GhostLot {
    GhostLot {
        x: b.x,
        z: b.z,
        w: b.w,
        d: b.d,
        tone,
    }
}

/// A road as a ghost ribbon (a new or laid one with a deck as the bridge's own).
pub fn road_ghost(r: &RoadPlan, tone: GhostRoadTone) -> GhostRoad {
    GhostRoad {
        points: r.points.clone(),
        width: r.width,
        tone: if r.bridge.is_some() && matches!(tone, GhostRoadTone::New | GhostRoadTone::Laid) {
            GhostRoadTone::Bridge
        } else {
            tone
        },
    }
}

fn lot_sig(t: &Templates, s: &PlotSlot) -> String {
    let r = plot_rect(t, s);
    format!(
        "{},{},{},{}|{}|{:?}|{}",
        js::number_to_string(r.x),
        js::number_to_string(r.z),
        js::number_to_string(r.w),
        js::number_to_string(r.d),
        s.facing as u8,
        s.kind,
        s.template
    )
}

fn box_sig(b: &Rect) -> String {
    format!(
        "{},{},{},{}",
        js::number_to_string(b.x),
        js::number_to_string(b.z),
        js::number_to_string(b.w),
        js::number_to_string(b.d)
    )
}

fn road_sig(r: &RoadPlan) -> String {
    format!(
        "{}|{:?}|{}|{}|{}",
        js::number_to_string(r.width),
        r.kind,
        r.oneway.unwrap_or(0),
        r.bridge
            .map(|b| format!(
                "{},{}",
                js::number_to_string(b[0]),
                js::number_to_string(b[1])
            ))
            .unwrap_or_default(),
        r.points
            .iter()
            .map(|[x, z]| format!("{},{}", js::to_fixed(*x, 2), js::to_fixed(*z, 2)))
            .collect::<Vec<_>>()
            .join(";")
    )
}

/// What `plan` changed from `shown` (the town on screen), as ghosts: None if nothing it shows changed (a rename,
/// say). A lot whose rectangle stays but whose house or kind changed is one `new` outline (not a `gone` under a `new`).
pub fn edit_ghosts(
    shown: &NeighbourhoodDraft,
    plan: &NeighbourhoodDraft,
    t: &Templates,
) -> Option<TownGhosts> {
    if std::ptr::eq(shown, plan) {
        return None;
    }
    let mut lots = Vec::new();
    let mut roads = Vec::new();
    if shown.slots != plan.slots {
        // (A `Map` in insertion order, the later of two equal signatures replacing the earlier.)
        fn order<'a>(
            t: &Templates,
            slots: &'a [PlotSlot],
        ) -> (Vec<String>, BTreeMap<String, &'a PlotSlot>) {
            let mut keys: Vec<String> = Vec::new();
            let mut map: BTreeMap<String, &PlotSlot> = BTreeMap::new();
            for s in slots {
                let sig = lot_sig(t, s);
                if map.insert(sig.clone(), s).is_none() {
                    keys.push(sig);
                }
            }
            (keys, map)
        }
        let (before_keys, before) = order(t, &shown.slots);
        let (after_keys, after) = order(t, &plan.slots);
        let mut fresh = BTreeSet::new();
        for sig in &after_keys {
            if before.contains_key(sig) {
                continue;
            }
            let b = plot_rect(t, after[sig]);
            fresh.insert(box_sig(&b));
            lots.push(lot_ghost(&b, GhostLotTone::New));
        }
        for sig in &before_keys {
            if after.contains_key(sig) {
                continue;
            }
            let b = plot_rect(t, before[sig]);
            if !fresh.contains(&box_sig(&b)) {
                lots.push(lot_ghost(&b, GhostLotTone::Gone));
            }
        }
    }
    if shown.roads != plan.roads {
        let before: BTreeSet<String> = shown.roads.iter().map(road_sig).collect();
        let after: BTreeSet<String> = plan.roads.iter().map(road_sig).collect();
        for r in &plan.roads {
            if !before.contains(&road_sig(r)) {
                roads.push(road_ghost(r, GhostRoadTone::Laid));
            }
        }
        for r in &shown.roads {
            if !after.contains(&road_sig(r)) {
                roads.push(road_ghost(r, GhostRoadTone::Bad));
            }
        }
    }
    if lots.is_empty() && roads.is_empty() {
        None
    } else {
        Some(TownGhosts {
            roads,
            lots,
            boxes: Vec::new(),
        })
    }
}

/// Ghosts drawn together: `over`'s after `under`'s (drawn last, on top).
pub fn join_ghosts(under: Option<&TownGhosts>, over: Option<&PartialGhosts>) -> Option<TownGhosts> {
    let Some(over) = over else {
        return under.cloned();
    };
    fn cat<T: Clone>(a: Option<&Vec<T>>, b: &[T]) -> Vec<T> {
        a.into_iter()
            .flatten()
            .cloned()
            .chain(b.iter().cloned())
            .collect()
    }
    let out = TownGhosts {
        roads: cat(under.map(|u| &u.roads), &over.roads),
        lots: cat(under.map(|u| &u.lots), &over.lots),
        boxes: cat(under.map(|u| &u.boxes), &over.boxes),
    };
    if out.roads.is_empty() && out.lots.is_empty() && out.boxes.is_empty() {
        None
    } else {
        Some(out)
    }
}
