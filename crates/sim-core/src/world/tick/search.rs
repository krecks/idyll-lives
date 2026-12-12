//! Searches and routes: what a tick may search, and re-routing after a change.

use crate::social;
use crate::world::{
    Activity, Ctx, ObjectInstance, PERSON_UNREACHABLE_TICKS, Phase, Sim, TaskKind, end_activity,
    walk_route,
};

/// The tiles a tick's searches may expand (`path::nodes_searched`) before those who may look for a
/// way wait for the next tick (open-world towns: a whole hamlet setting off at once). The
/// player's household and whoever is watched never wait, nor anyone who waited last tick.
pub const SEARCH_BUDGET: u64 = 150_000;

/// After a world is made or loaded, the ticks over which those out of view take their first
/// searches, each at their own (`clock::spread`): everyone's at once was the heaviest step of a
/// load in a Big town (460 M instructions of searches). A game minute.
pub const SETTLE_TICKS: u64 = crate::TICKS_PER_MINUTE;

/// The residents who may choose something to do on their own (`pick_autonomous`) in one tick; the
/// rest stay idle and choose on a later tick. After a load the whole town is idle at once and
/// would choose in the same tick (372 choices, 100 ms, in a Big town); a day averages a quarter of
/// a choice a tick. The player's household never waits.
pub const PICK_BUDGET: u32 = 4;

/// Idle this many ticks past `AUTONOMY_DELAY_TICKS`, a resident chooses whatever the tick's
/// choices left (`Picks`): the turn goes round only those stepped that tick, and one out of view,
/// on a turn every `LOD_TICKS` or `FAR_TICKS` (`lod.rs`), could find it past them on every turn of
/// theirs all through a burst. A round of a full town is shorter, so in view nobody needs it.
pub const PICK_WAIT_MOST: u32 = 10 * crate::TICKS_PER_MINUTE as u32;
const _: () = assert!(crate::world::MAX_SIMS as u32 / PICK_BUDGET + 1 < PICK_WAIT_MOST);

/// The tick's choices on their own (`World::picks`, `PICK_BUDGET`), in turn round the town:
/// residents go in order, so in a burst the first few would take every tick's choices and those
/// near the end (out of view, on a turn only every few ticks, `lod.rs`) wait it out.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Picks {
    left: u32,
    /// The first resident who may choose this tick: the first turned away last tick for want of
    /// choices left (0: nobody was). Those before wait for the turn to come round.
    from: u32,
    /// The first turned away this tick for want of choices left.
    refused: Option<u32>,
}

impl Picks {
    pub(crate) const fn new() -> Self {
        Picks {
            left: PICK_BUDGET,
            from: 0,
            refused: None,
        }
    }

    /// The tick's choices again, from the first turned away last tick.
    pub(crate) fn next_tick(&mut self) {
        *self = Picks {
            from: self.refused.unwrap_or(0),
            ..Picks::new()
        };
    }

    /// Whether resident `id` may choose now, counting the choice; `own`: the player's household,
    /// or one who has waited `PICK_WAIT_MOST`, who always may.
    pub(crate) fn take(&mut self, id: u32, own: bool) -> bool {
        if own {
            return true;
        }
        if id < self.from {
            return false;
        }
        if self.left == 0 {
            self.refused.get_or_insert(id);
            return false;
        }
        self.left -= 1;
        true
    }
}

/// Whether `sim`'s turn may look for a way somewhere: they're choosing or starting something,
/// or walking a way a change since may lie across. (Someone at something, talking or waiting
/// won't, until it ends.)
pub(crate) fn may_search(sim: &Sim, ctx: &Ctx) -> bool {
    match sim.current.as_ref().map(|a| &a.phase) {
        None => true,
        Some(Phase::Routing { .. }) => sim.nav_seen != ctx.nav_version && route_touched(sim, ctx),
        Some(_) => false,
    }
}

/// Whether a change to walking since they last looked (`Sim::nav_seen`, `World::nav_log`) may
/// lie across the rest of a walker's way: a tile round any stretch of it still ahead (from where
/// they stand to the next waypoint, and on between the waypoints), so a long walk by road isn't
/// planned again for a change far off it, even inside the box round all of it. Not walking:
/// true (nothing to keep).
pub(crate) fn route_touched(sim: &Sim, ctx: &Ctx) -> bool {
    let Some(Activity {
        phase: Phase::Routing { waypoints, next },
        ..
    }) = sim.current.as_ref()
    else {
        return true;
    };
    let Some(changes) = ctx.nav_log.changes_since(sim.nav_seen, ctx.nav_version) else {
        return true;
    };
    let changes: Vec<[i32; 4]> = changes.collect();
    let ahead = waypoints.get(*next..).unwrap_or_default();
    std::iter::once(&sim.pos)
        .chain(ahead)
        .zip(ahead)
        .any(|(a, b)| {
            let r = [
                a[0].min(b[0]).floor() as i32 - 1,
                a[1].min(b[1]).floor() as i32 - 1,
                a[0].max(b[0]).floor() as i32 + 2,
                a[1].max(b[1]).floor() as i32 + 2,
            ];
            changes.iter().any(|&c| crate::path::overlaps(c, r))
        })
}

/// A wall or something they walk through moved while they were on their way: their waypoints
/// may cross it now. Route again from where they stand, and if there's no way there any more,
/// give up (remembering it, if they chose it themselves).
pub(crate) fn reroute_after_change(sim: &mut Sim, ctx: &Ctx, objects: &mut [ObjectInstance]) {
    let Some(act) = sim.current.as_ref() else {
        return;
    };
    let Phase::Routing { waypoints, .. } = &act.phase else {
        return;
    };
    let Some(&target) = waypoints.last() else {
        return;
    };
    let task = act.task;
    let goal = (target[0].floor() as i32, target[1].floor() as i32);
    if let Some(waypoints) = walk_route(ctx, sim, goal, target) {
        if let Some(act) = sim.current.as_mut() {
            act.phase = Phase::Routing { waypoints, next: 0 };
        }
    } else {
        let directed = task.directed;
        // (A floor a tool was taken to: that floor, not the tool, out of reach.)
        let kind = match sim.sweep {
            Some((x, z)) if matches!(task.kind, TaskKind::Use { .. }) => TaskKind::Clean { x, z },
            _ => task.kind,
        };
        end_activity(sim, ctx.content, objects);
        if !directed {
            let retry = if matches!(task.kind, TaskKind::Social { .. } | TaskKind::Join { .. }) {
                PERSON_UNREACHABLE_TICKS
            } else {
                social::minutes_to_ticks(ctx.content.autonomy.retry_minutes)
            };
            sim.remember_unreachable(kind, ctx.tick + retry);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tick_lets_its_budget_of_choices_through_in_turn_round_the_town_and_the_players_always() {
        // Ten idle residents choosing in order (0..10) each tick: four a tick, the next four
        // from the first turned away, round to the start once the end had its turn.
        let mut picks = Picks::new();
        let mut chose: Vec<Vec<u32>> = Vec::new();
        for _ in 0..4 {
            picks.next_tick();
            chose.push((0..10).filter(|&id| picks.take(id, false)).collect());
            assert!(picks.take(0, true), "the player's household never waits");
        }
        assert_eq!(
            chose,
            [
                vec![0, 1, 2, 3],
                vec![4, 5, 6, 7],
                vec![8, 9],
                vec![0, 1, 2, 3]
            ]
        );
    }
}
