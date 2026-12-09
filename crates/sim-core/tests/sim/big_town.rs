//! A town much bigger than the game ships: 34 houses on two streets with furnished yards
//! (thousands of objects) and as many residents as a town holds, everyone with free will. It
//! must keep going like the small town does, most of it at lower detail (`lod.rs`).

use crate::common;
use common::TICKS_PER_HOUR;

use common::Layout;
use sim_core::World;
use sim_core::path::NavGrid;
use sim_core::world::{MAX_SIMS, Phase};
const LAYOUT: Layout = Layout {
    columns: 9,
    streets: 2,
    yards: true,
    max_residents: MAX_SIMS,
};

/// The big town, looked at like the game does: the player's home is in view. With `lod` off,
/// everyone is updated at full detail anyway.
fn big_town(seed: u64, lod: bool) -> World {
    let content = common::content();
    let town = common::town_with(&content, seed, 2, LAYOUT);
    let mut w = World::from_json(&content, &town, seed as u32).expect("the big town loads");
    w.lod = lod;
    let home = w
        .households
        .iter()
        .find(|h| h.player)
        .and_then(|h| h.plot)
        .expect("the player has a home");
    common::look_at(&mut w, home);
    w
}

/// Runs `hours` game hours, checking the world every hour; returns the average of everyone's
/// needs, sampled every few ticks out of step with lower detail's turns and the hour.
fn run(w: &mut World, hours: u64) -> f64 {
    let n = w.content.needs.len();
    let (mut needs, mut samples) = (0.0, 0);
    for _ in 0..hours {
        for t in 0..TICKS_PER_HOUR {
            w.tick_once();
            if t % 37 != 5 {
                continue;
            }
            for s in w.sims.iter().filter(|s| s.here()) {
                needs += (s.needs[..n].iter().sum::<f32>() / n as f32) as f64;
                samples += 1;
            }
        }
        common::check(w);
    }
    needs / samples as f64
}

/// Everyone on `plot` who isn't using something stands where they can (on the right storey).
fn sensible_on(w: &World, plot: u32) {
    let nav = NavGrid {
        lot: &w.lot,
        blocked: w.blocked(),
        stairs: w.stair_map(),
        kept_off: &[],
        steps: None,
    };
    for s in &w.sims {
        let (x, z) = s.tile();
        if !s.here() || s.away_until.is_some() || w.plot_at(x, z) != Some(plot) {
            continue;
        }
        // (Walkable on the storey they're on: upstairs that's inside a room, or on the stairs.)
        let using = s
            .current()
            .is_some_and(|a| matches!(a.phase, Phase::Using { .. }));
        if !using {
            assert!(
                nav.tile_free(x, z),
                "{} stands somewhere nobody can at {x},{z}",
                s.name
            );
        }
    }
}

#[test]
fn a_big_town_keeps_going() {
    let mut w = big_town(3, true);
    assert!(w.objects.len() >= 1500, "only {} objects", w.objects.len());
    assert!(w.sims.len() >= 60, "only {} residents", w.sims.len());
    let needs = run(&mut w, 6);
    // Most of the town is at lower detail; people got on with their day.
    let full = (0..w.sims.len()).filter(|&i| w.full_detail(i)).count();
    assert!(
        full < w.sims.len() / 2,
        "{full} of {} at full detail",
        w.sims.len()
    );
    assert!(w.sims.iter().any(|s| s.current().is_some()));
    assert!(needs > 0.4);
    // Looking at another lot: whoever is there catches up at once and stands somewhere
    // sensible.
    for plot in [5, 12, 20, 27] {
        common::look_at(&mut w, plot);
        w.tick_once();
        sensible_on(&w, plot);
        run(&mut w, 1);
    }
}
