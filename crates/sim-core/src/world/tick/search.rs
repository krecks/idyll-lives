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

thread_local! {
    static PICKS_LEFT: std::cell::Cell<u32> = const { std::cell::Cell::new(PICK_BUDGET) };
}

/// A new tick: its choices (`PICK_BUDGET`) are all left.
pub(crate) fn begin_picks() {
    PICKS_LEFT.set(PICK_BUDGET);
}

/// Whether a resident may choose now, counting the choice against the tick's (`PICK_BUDGET`);
/// `own`: the player's household, who always may.
pub(crate) fn take_pick(own: bool) -> bool {
    let left = PICKS_LEFT.get();
    if own {
        return true;
    }
    PICKS_LEFT.set(left.saturating_sub(1));
    left > 0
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
    fn a_tick_lets_its_budget_of_choices_through_and_the_players_always() {
        begin_picks();
        let others: Vec<bool> = (0..PICK_BUDGET + 2).map(|_| take_pick(false)).collect();
        assert_eq!(others.iter().filter(|&&p| p).count(), PICK_BUDGET as usize);
        assert!(!others[PICK_BUDGET as usize], "over the budget: next tick");
        assert!(take_pick(true), "the player's household never waits");
        begin_picks();
        assert!(take_pick(false), "a new tick has its budget again");
    }
}
