//! The host's rules (`host.ts` has no tests: these are its rules as written) and a New game made as steps 1 to 4
//! open, through the town jobs as the worker runs them.

use super::*;
use crate::jobs::run_town_job;
use client_worldgen::shipped::{content, palettes, templates};

fn load(id: &str, at: f64) -> StartRequest {
    StartRequest::Load {
        save_id: id.into(),
        saved_at: at,
    }
}

#[test]
fn the_same_request_is_the_same_game_while_it_runs() {
    let mut host = Host::default();
    assert!(host.prepare(&load("a", 1.0), true));
    assert!(!host.prepare(&load("a", 1.0), true));
    assert_eq!(host.prepared(), Some(&load("a", 1.0)));
    // (A newer write of the slot, another save, or a game whose simulation stopped: a new one.)
    assert!(host.prepare(&load("a", 2.0), true));
    assert!(host.prepare(&load("b", 2.0), true));
    assert!(host.prepare(&load("b", 2.0), false));
    // Continue on the prepared one shows it; it is live, no longer prepared.
    assert!(!host.start(&load("b", 2.0), true));
    assert_eq!(host.prepared(), None);
    assert_eq!(host.live(), Some(&load("b", 2.0)));
    assert!(host.release());
    assert!(!host.release());
    assert!(host.start(&load("c", 0.0), true));
}

#[test]
fn the_renderer_draws_while_something_is_shown_or_prepared() {
    let mut host = Host::default();
    assert!(!host.active());
    host.prepare(&load("a", 1.0), true);
    assert!(host.active(), "a game being prepared builds on frames");
    host.ready();
    assert!(!host.active(), "prepared and built: nothing shown");
    host.show_town(Some(ShownTown {
        seed: Some(1.0),
        width: 600.0,
    }));
    assert!(host.active());
    host.show_town(None);
    host.start(&load("a", 1.0), true);
    assert!(host.active());
    assert!(host.cover(true));
    assert!(!host.cover(true));
    assert!(host.covered());
    assert!(host.cover(false));
}

#[test]
fn a_game_flies_in_from_its_own_town_and_fades_in_from_another() {
    let data = data();
    let (code, town) = world();
    let request = default_request(&data, &code, &town).expect("a household offered");
    let new = StartRequest::New(Box::new(request.clone()));
    let mut host = Host::default();
    // No town behind the menus (their picture): shown at once.
    host.start(&new, true);
    assert_eq!(host.arrive(false), Arrival::Reveal);
    let own = ShownTown {
        seed: request.town.seed,
        width: request.town.width,
    };
    host.show_town(Some(own));
    assert_eq!(host.arrive(false), Arrival::FlyIn(FLY_IN));
    // The town goes with the arrival.
    assert_eq!(host.arrive(false), Arrival::Reveal);
    host.show_town(Some(own));
    assert_eq!(host.arrive(true), Arrival::Veil, "less motion: no flight");
    host.show_town(Some(ShownTown {
        seed: Some(-1.0),
        width: own.width,
    }));
    assert_eq!(host.arrive(false), Arrival::Veil);
    host.start(&load("a", 1.0), true);
    host.show_town(Some(own));
    assert_eq!(
        host.arrive(false),
        Arrival::Veil,
        "a save is never the menus' town"
    );
}

#[test]
fn a_manifests_palettes_are_the_shipped_ones() {
    let m: serde_json::Value =
        serde_json::from_str(&client_base::testing::public_file("assets/manifest.json"))
            .expect("the manifest");
    assert_eq!(&palettes_of(&m), palettes());
    assert_eq!(
        palettes_of(&serde_json::json!({})).skin,
        vec!["#CCCCCC".to_string()]
    );
}

fn data() -> GameData {
    GameData {
        content: content().clone(),
        palettes: palettes().clone(),
        templates: templates().clone(),
    }
}

/// The world step 1 opens with for seed 2026, made whole as the town worker makes it.
fn world() -> (Chosen, NeighbourhoodDraft) {
    let (code, job) = default_world(2026.0);
    let made = run_town_job(content(), templates(), &job, &mut |_| true).expect("a world");
    let TownResult::World(laid) = made else {
        panic!("not a world")
    };
    (code, laid.draft)
}

#[test]
fn a_new_game_as_the_steps_open_assembles_a_town_file() {
    let data = data();
    let (code, town) = world();
    let request = default_request(&data, &code, &town).expect("a household offered");
    assert!(request.existing, "the town's household stays in its home");
    assert!(request.fill);
    assert_eq!(request.people_seed, Some(people_seed_of(&code.code())));
    let slot = request.home.slot;
    assert!(
        request
            .town
            .households
            .iter()
            .any(|h| h.slot as usize == slot && h.household == request.household)
    );
    let mut m = client_base::noise::mulberry32(1.0);
    let filled = town_on_move_in(
        &data.content,
        &data.palettes,
        &data.templates,
        &request,
        &mut || m.next(),
        FillTier::Full,
    );
    assert!(filled.households.len() > request.town.households.len());
    let bonds = f64::from(people_streams(f64::from(request.people_seed.unwrap())).bonds);
    let job = assemble_job(&request, (*filled).clone(), bonds);
    let TownJob::Assemble {
        options, slot: s, ..
    } = &job
    else {
        panic!("not an assemble job")
    };
    assert_eq!(
        (options.mode.as_str(), options.lifespan.as_str()),
        ("living", "normal")
    );
    assert!(options.existing);
    assert_eq!(*s, slot);
    let made = run_town_job(content(), templates(), &job, &mut |_| true).expect("a town file");
    let TownResult::Assemble { lot } = made else {
        panic!("not a town file")
    };
    let file: serde_json::Value = serde_json::from_str(&lot).expect("JSON");
    assert!(
        lot.contains(request.household.name.trim()),
        "the player's household is in it"
    );
    assert!(file.is_object());
}
