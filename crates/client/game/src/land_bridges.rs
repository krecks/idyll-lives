//! Bridges the land's water brushes make in the game (Build mode's Land tab; `game/landBridges.ts`): where a stroke's
//! water now crosses a road, the road is bridged there, along it as it runs (not made straight nor split, as the
//! street tool's bridges are: the simulation's roads stay as they are), if it may be (`bridges::bridgeable`: 45 m of
//! deck at most, straight, no junction or lot on it); else the stroke is refused with why. A road's new decks join
//! its `RoadPlan.bridges`; the command carries each changed road's whole list (`ShapeLandMeta.roads`), and the
//! decks' tiles stay dry in the water mask the simulation walks (`LandEditor::water`, once given the roads).

use client_base::protocol_command::ShapeLandRoad;
use client_base::protocol_town::{RoadKind, RoadPlan};
use client_worldgen::bridges::{BRIDGE_SPAN, DECK_PAST, bridgeable, wet_spans};
use client_worldgen::roads_basics::{lengths, round2};
use client_worldgen::roads_index::bridge_spans;
use client_worldgen::town_types::Rect;
use std::collections::BTreeMap;

/// A road whose bridges a stroke changed: its list before and after.
#[derive(Clone, Debug, PartialEq)]
pub struct BridgeChange {
    pub road: usize,
    pub before: Vec<[f64; 2]>,
    pub after: Vec<[f64; 2]>,
}

/// The bridges the water in `wet` (1 m tiles, `w` × `d`, the walkers' mask: the decks there are already dry) asks of
/// `roads` (lots `plots`, `[x, z, w, d]`): for each road it crosses where it has no deck, a deck over the water and
/// `DECK_PAST` m either side; or why one of them may not be bridged. Trails are left: a footpath through water is a
/// ford.
pub fn bridges_or_why(
    roads: &[RoadPlan],
    plots: &[[f64; 4]],
    wet: &[u8],
    w: f64,
    d: f64,
) -> Result<(Vec<RoadPlan>, Vec<BridgeChange>), String> {
    let plots: Vec<Rect> = plots
        .iter()
        .map(|&[x, z, w, d]| Rect {
            x,
            z,
            w,
            d,
            look: None,
        })
        .collect();
    let mut changes = Vec::new();
    let mut out = roads.to_vec();
    for (road, r) in roads.iter().enumerate() {
        if r.kind == Some(RoadKind::Trail) || r.points.len() < 2 {
            continue;
        }
        let decks = bridge_spans(r);
        let mut fresh: Vec<[f64; 2]> = Vec::new();
        for span in wet_spans(&r.points, wet, w, d) {
            if decks
                .iter()
                .any(|[a, b]| span[0] >= a - 0.5 && span[1] <= b + 0.5)
            {
                continue;
            }
            if let Some(why) = bridgeable(&r.points, span, roads, &plots, BRIDGE_SPAN, 4.0) {
                let name = r.name.as_deref().unwrap_or("the road");
                return Err(format!("Water can't cross {name} there: {why}."));
            }
            let ls = lengths(&r.points);
            fresh.push([
                round2((span[0] - DECK_PAST).max(0.0)),
                round2((span[1] + DECK_PAST).min(ls[ls.len() - 1])),
            ]);
        }
        if fresh.is_empty() {
            continue;
        }
        let before = r.bridges.clone().unwrap_or_default();
        let mut after = before.clone();
        after.extend(fresh);
        after.sort_by(|a, b| a[0].total_cmp(&b[0]));
        out[road].bridges = Some(after.clone());
        changes.push(BridgeChange {
            road,
            before,
            after,
        });
    }
    Ok((out, changes))
}

/// `roads` with each changed road's bridges as `changes` had them (`after`, else before): what undo and redo put back.
pub fn with_bridges(roads: &[RoadPlan], changes: &[BridgeChange], after: bool) -> Vec<RoadPlan> {
    let mut out = roads.to_vec();
    for c in changes {
        let list = if after { &c.after } else { &c.before };
        out[c.road].bridges = (!list.is_empty()).then(|| list.clone());
    }
    out
}

/// The command's `meta.roads` for `changes` (`after`, else before): each changed road's whole list.
pub fn bridges_meta(changes: &[BridgeChange], after: bool) -> BTreeMap<u32, ShapeLandRoad> {
    changes
        .iter()
        .map(|c| {
            let bridges = if after { &c.after } else { &c.before };
            (
                c.road as u32,
                ShapeLandRoad {
                    bridges: bridges.clone(),
                },
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: f64 = 200.0;
    const D: f64 = 200.0;

    /// Water across the world between x `x0` and `x1`.
    fn river(x0: usize, x1: usize) -> Vec<u8> {
        let mut wet = vec![0u8; (W * D) as usize];
        for z in 0..D as usize {
            for x in x0..x1 {
                wet[z * W as usize + x] = 1;
            }
        }
        wet
    }

    fn road() -> RoadPlan {
        serde_json::from_value(serde_json::json!({
            "points": (0..=200).map(|k| [k as f64, 100.0]).collect::<Vec<_>>(),
            "width": 7, "ends": ["out", "out"], "kind": "country", "name": "Mill Road"
        }))
        .expect("a road")
    }

    #[test]
    fn water_across_a_road_bridges_it_there_across_a_wider_one_the_stroke_is_refused() {
        let (roads, changes) = bridges_or_why(&[road()], &[], &river(90, 102), W, D).unwrap();
        assert_eq!(
            changes,
            vec![BridgeChange {
                road: 0,
                before: vec![],
                after: vec![[88.0, 103.75]]
            }]
        );
        assert_eq!(roads[0].bridges, Some(vec![[88.0, 103.75]]));
        // (Its deck is dry now: the same water asks nothing more.)
        let (_, again) = bridges_or_why(&roads, &[], &river(90, 102), W, D).unwrap();
        assert!(again.is_empty());
        let wide = bridges_or_why(&[road()], &[], &river(40, 120), W, D).unwrap_err();
        assert!(wide.contains("Water can't cross Mill Road there"), "{wide}");
        // A lot where the deck would stand: refused.
        let lot = bridges_or_why(
            &[road()],
            &[[92.0, 104.0, 10.0, 10.0]],
            &river(90, 102),
            W,
            D,
        )
        .unwrap_err();
        assert!(lot.contains("lot"), "{lot}");
    }

    #[test]
    fn undo_and_redo_put_the_list_back_the_command_carries_the_whole_list() {
        let changes = [BridgeChange {
            road: 0,
            before: vec![],
            after: vec![[88.0, 104.0]],
        }];
        assert_eq!(
            with_bridges(&[road()], &changes, true)[0].bridges,
            Some(vec![[88.0, 104.0]])
        );
        let mut had = road();
        had.bridges = Some(vec![[1.0, 2.0]]);
        assert_eq!(with_bridges(&[had], &changes, false)[0].bridges, None);
        assert_eq!(
            bridges_meta(&changes, true)[&0].bridges,
            vec![[88.0, 104.0]]
        );
    }
}
