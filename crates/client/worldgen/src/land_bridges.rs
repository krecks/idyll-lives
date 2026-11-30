//! Bridges the land's water brushes make in the game (Build mode's Land tab): a port of web/src/game/landBridges.ts
//! (G-04). Where a stroke's water now crosses a road, the road is bridged there along it as it runs, if it may be
//! (`bridges::bridgeable`); else the stroke is refused with why.

use std::collections::BTreeMap;

use crate::bridges::{BRIDGE_SPAN, DECK_PAST, bridgeable, wet_spans};
use crate::roads::{RoadPlan, bridge_spans, lengths, round2};
use crate::town_types::Rect;
use client_base::protocol_town::RoadKind;

/// A road whose bridges a stroke changed: its list before and after.
#[derive(Clone, Debug, PartialEq)]
pub struct BridgeChange {
    pub road: usize,
    pub before: Vec<[f64; 2]>,
    pub after: Vec<[f64; 2]>,
}

/// The bridges the water in `wet` (1 m tiles, `w` × `d`, the walkers' mask) asks of `roads`: for each road it crosses
/// where it has no deck, a deck over the water and `DECK_PAST` m either side; or why one may not be bridged.
/// Trails are left: a footpath through water is a ford. (The TS's `bridgesOrWhy`.)
pub fn bridges_or_why(
    roads: &[RoadPlan],
    plots: &[Rect],
    wet: &[u8],
    w: f64,
    d: f64,
) -> Result<(Vec<RoadPlan>, Vec<BridgeChange>), String> {
    let mut changes: Vec<BridgeChange> = Vec::new();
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
                .any(|&[a, b]| span[0] >= a - 0.5 && span[1] <= b + 0.5)
            {
                continue;
            }
            if let Some(why) = bridgeable(&r.points, span, roads, plots, BRIDGE_SPAN, 4.0) {
                return Err(format!(
                    "Water can't cross {} there: {}.",
                    r.name.as_deref().unwrap_or("the road"),
                    why
                ));
            }
            let ls = lengths(&r.points);
            fresh.push([
                round2(f64::max(0.0, span[0] - DECK_PAST)),
                round2(f64::min(ls[ls.len() - 1], span[1] + DECK_PAST)),
            ]);
        }
        if fresh.is_empty() {
            continue;
        }
        let before: Vec<[f64; 2]> = r.bridges.clone().unwrap_or_default();
        let mut after = before.clone();
        after.extend(fresh);
        after.sort_by(|a, b| a[0].partial_cmp(&b[0]).unwrap_or(std::cmp::Ordering::Equal));
        out[road] = RoadPlan {
            bridges: Some(after.clone()),
            ..r.clone()
        };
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
pub fn bridges_meta(changes: &[BridgeChange], after: bool) -> BTreeMap<usize, Vec<[f64; 2]>> {
    changes
        .iter()
        .map(|c| {
            (
                c.road,
                if after {
                    c.after.clone()
                } else {
                    c.before.clone()
                },
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    //! web/tests/landBridges.test.ts, the same cases and values.
    use super::*;
    use crate::roads::RoadEnd;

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
        RoadPlan {
            points: (0..=200).map(|k| [k as f64, 100.0]).collect(),
            width: 7.0,
            ends: [RoadEnd::Out, RoadEnd::Out],
            name: Some("Mill Road".into()),
            lots: None,
            island: None,
            kind: Some(RoadKind::Country),
            area: None,
            bridge: None,
            bridges: None,
            oneway: None,
            raised: None,
            crosses: None,
        }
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
        assert_eq!(
            bridges_or_why(&roads, &[], &river(90, 102), W, D)
                .unwrap()
                .1,
            vec![]
        );
        assert!(
            bridges_or_why(&[road()], &[], &river(40, 120), W, D)
                .unwrap_err()
                .contains("Water can't cross Mill Road there")
        );
        // A lot where the deck would stand: refused.
        let lot = Rect {
            x: 92.0,
            z: 104.0,
            w: 10.0,
            d: 10.0,
            look: None,
        };
        assert!(
            bridges_or_why(&[road()], &[lot], &river(90, 102), W, D)
                .unwrap_err()
                .contains("lot")
        );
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
        assert_eq!(
            with_bridges(
                &[RoadPlan {
                    bridges: Some(vec![[1.0, 2.0]]),
                    ..road()
                }],
                &changes,
                false
            )[0]
            .bridges,
            None
        );
        assert_eq!(
            bridges_meta(&changes, true),
            BTreeMap::from([(0, vec![[88.0, 104.0]])])
        );
    }
}
