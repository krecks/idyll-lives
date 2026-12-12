use crate::Rand;
use crate::commands::{Mixer, S_UPLOADS_DONE};
use crate::feed::WorldView;
use crate::lifecycle::Lifecycle;
use crate::made::Inline;
use crate::sfx::Sfx;
use crate::testing::{Native, Rig, peak, run};
use crate::tests::scene::{Flat, Snap, content, game, last_level, ops, started};
use crate::wire;
use crate::world::WorldSound;
use client_base::protocol_build::ObjectPlacement;
use client_base::render_types::{DoorSound, SeenBird, SimStride};
use client_base::settings::DEFAULT_SETTINGS;
use client_base::storeys::StoreyLayout;
use std::rc::Rc;

/// The mixer and the world's sound, the volumes written.
fn stage() -> (Rig, WorldSound, Lifecycle) {
    let mut m = started();
    let mut lc = Lifecycle::new(true);
    lc.drain();
    lc.state(crate::lifecycle::Ctx::Running);
    crate::lifecycle::apply(&mut lc, &mut m, &DEFAULT_SETTINGS);
    (m, WorldSound::new(content(), 7), lc)
}

/// Updates every 100 ms of the frames' clock from `from` for `seconds`, a quantum run for each 2.67 ms of it.
fn play(
    m: &mut Rig,
    w: &mut WorldSound,
    snap: &Snap,
    view: &mut Flat,
    from: f64,
    seconds: f64,
) -> f64 {
    let mut now = from;
    let end = from + seconds * 1000.0;
    while now < end {
        w.update(m, true, &DEFAULT_SETTINGS, snap.frame(now), game(), view);
        run(m, 37);
        now += 100.0;
    }
    now
}

#[test]
fn a_resident_in_the_shower_is_heard_in_the_world() {
    let (mut m, mut w, _) = stage();
    let mut snap = Snap::new(12.0);
    snap.resident(0, 1.0, 10.0, 10.0, "shower");
    let mut view = Flat::new();
    let now = play(&mut m, &mut w, &snap, &mut view, 1000.0, 3.0);
    let heard = w.playing();
    assert_eq!(heard.loops.get("shower"), Some(&1.0), "{:?}", heard.loops);
    assert_eq!(w.playing().json()["loops"]["shower"], 1.0);
    // The loop plays on the world's bus, placed, from somewhere along it, at the catalogue's level.
    let plays: Vec<_> = ops(&m, wire::PLAY)
        .into_iter()
        .filter(|r| (r[0] >> 8) & 0xf == wire::WORLD)
        .collect();
    assert!(
        plays
            .iter()
            .any(|r| (r[0] >> 12) & 0xf == wire::PLACED && r[1] >> 31 == 1),
        "a placed loop"
    );
    let (l, r) = run(&mut m, 200);
    assert!(
        peak(&l) > 1e-3 && peak(&r) > 1e-3,
        "the shower is out of both sides"
    );
    assert_eq!(m.port.errors(), 0);
    // Two residents make it louder by the square root of two, one voice.
    snap.resident(1, 2.0, 11.0, 10.0, "shower");
    let before = ops(&m, wire::PLAY).len();
    play(&mut m, &mut w, &snap, &mut view, now, 1.0);
    assert_eq!(w.playing().loops.get("shower"), Some(&2.0));
    assert_eq!(
        ops(&m, wire::PLAY).len(),
        before,
        "no second voice for the same loop"
    );
    let want = 0.28 * 2f64.sqrt();
    let level = ops(&m, wire::SET)
        .into_iter()
        .rev()
        .find(|r| r[1] == wire::LEVEL)
        .expect("a level");
    assert!(
        (f64::from(f32::from_bits(level[2])) - want).abs() < 1e-5,
        "{}",
        f32::from_bits(level[2])
    );
}

#[test]
fn two_showers_in_different_rooms_get_separate_spatial_voices() {
    let (mut m, mut w, _) = stage();
    let mut rooms = vec![0u16; 16 * 16];
    for z in 2..6 {
        for x in 2..6 {
            rooms[z * 16 + x] = 1;
        }
        for x in 10..14 {
            rooms[z * 16 + x] = 2;
        }
    }
    let world = WorldView {
        version: 1.0,
        width: 16.0,
        depth: 16.0,
        layout: StoreyLayout {
            depth: 16.0,
            ..Default::default()
        },
        rooms: &rooms,
        objects: &[],
        floors: None,
        meta: None,
    };
    w.set_world(&world, None);
    let mut snap = Snap::new(12.0);
    snap.resident(0, 1.0, 3.0, 3.0, "shower");
    snap.resident(1, 2.0, 12.0, 3.0, "shower");
    let mut view = Flat::new();
    view.radius = 8.0;
    play(&mut m, &mut w, &snap, &mut view, 1000.0, 3.0);
    assert_eq!(w.playing().loops.get("shower"), Some(&2.0));
    let shower_plays = ops(&m, wire::PLAY)
        .into_iter()
        .filter(|r| {
            (r[0] >> 8) & 0xf == wire::WORLD
                && (r[0] >> 12) & 0xf == wire::PLACED
                && r[1] >> 31 == 1
        })
        .count();
    // Both showers (room 1 and room 2) plus placed outdoor beds should yield >1 placed shower voice.
    assert!(
        shower_plays >= 4,
        "expected 2 shower voices + 2 beds, got {shower_plays}"
    );
}

#[test]
fn the_music_is_a_piece_by_the_hour_and_another_while_someone_dances() {
    let (mut m, mut w, _) = stage();
    let mut snap = Snap::new(12.0);
    snap.resident(0, 1.0, 10.0, 10.0, "dance");
    let mut view = Flat::new();
    let now = play(&mut m, &mut w, &snap, &mut view, 1000.0, 6.0);
    assert_eq!(
        w.playing().piece,
        Some("musicDance"),
        "{:?}",
        w.playing().piece
    );
    snap.resident(0, 1.0, 10.0, 10.0, "watch");
    snap.resident(1, 2.0, 11.0, 10.0, "watch");
    assert!(w.playing().loops.contains_key("music"));
    let _ = now;
}

#[test]
fn nothing_is_written_while_the_context_does_not_run_or_the_world_is_off() {
    let (mut m, mut w, _) = stage();
    let mut snap = Snap::new(12.0);
    snap.resident(0, 1.0, 10.0, 10.0, "shower");
    let mut view = Flat::new();
    let was = (ops(&m, wire::PLAY).len(), ops(&m, wire::SET).len());
    for i in 0..30 {
        w.update(
            &mut m,
            false,
            &DEFAULT_SETTINGS,
            snap.frame(1000.0 + f64::from(i) * 100.0),
            game(),
            &mut view,
        );
        run(&mut m, 5);
    }
    assert_eq!(
        (ops(&m, wire::PLAY).len(), ops(&m, wire::SET).len()),
        was,
        "no record, so nothing waits to play all at once on return"
    );
    let mut off = DEFAULT_SETTINGS.clone();
    off.world_sound = false;
    for i in 0..30 {
        w.update(
            &mut m,
            true,
            &off,
            snap.frame(5000.0 + f64::from(i) * 100.0),
            game(),
            &mut view,
        );
        run(&mut m, 5);
    }
    assert_eq!(ops(&m, wire::PLAY).len(), 0);
}

#[test]
fn a_walker_in_view_is_heard_putting_its_feet_down_once_a_strike() {
    let (mut m, mut w, _) = stage();
    let mut snap = Snap::new(12.0);
    snap.resident(0, 1.0, 10.0, 10.0, "walk");
    let mut view = Flat::new();
    // 0.45 through its stride at 2 cycles a second: the right heel is 25 ms off.
    view.strides = vec![Some(SimStride {
        phase: 0.45,
        rate: 2.0,
        gear: 0.0,
        bare: false,
    })];
    // Steps not made yet go by unheard; the sounds come while the clock runs.
    let mut now = 1000.0;
    for _ in 0..40 {
        w.update(
            &mut m,
            true,
            &DEFAULT_SETTINGS,
            snap.frame(now),
            game(),
            &mut view,
        );
        run(&mut m, 100);
        now += 100.0;
        // (The same strike is not started twice: a later look at the same phase is a later strike.)
        view.strides[0].as_mut().expect("stride").phase = 0.45;
    }
    assert!(w.steps.steps() >= 1, "steps: {}", w.steps.steps());
    assert_eq!(w.steps.walkers(), 1);
    let last = w.steps.recent().last().expect("a step").clone();
    assert_eq!(
        (last.surface, last.wear),
        ("grass", "shoe"),
        "no world: the ground is grass"
    );
    assert_eq!(m.port.errors(), 0);
    // Barefoot on the next ones.
    view.strides[0].as_mut().expect("stride").bare = true;
    for _ in 0..10 {
        w.update(
            &mut m,
            true,
            &DEFAULT_SETTINGS,
            snap.frame(now),
            game(),
            &mut view,
        );
        run(&mut m, 100);
        now += 100.0;
    }
    assert_eq!(w.steps.recent().last().expect("step").wear, "bare");
}

#[test]
fn the_cars_driving_by_are_heard_nearest_first_and_a_door_shut_sounds_once() {
    let (mut m, mut w, _) = stage();
    let mut snap = Snap::new(12.0);
    let mut view = Flat::new();
    // A car crossing the middle of the picture at 10 m/s (frames 100 ms apart), another parked, a door open.
    snap.car(0, 2.0, 5.0, 10.0, 0.0);
    snap.car(1, 1.0, 12.0, 11.0, 1.0);
    let mut now = 1000.0;
    // (At normal speed, a tenth of a second's ticks a look: the cars' speed is timed by them.)
    snap.curr[sim_core::snapshot::header::SPEED] = 1.0;
    for i in 0..60 {
        snap.curr[sim_core::snapshot::header::TICK] = (i * sim_core::TICKS_PER_SECOND / 10) as f32;
        snap.car(0, 2.0, 5.0 + f32::from(i as u8) * 1.0, 10.0, 0.0);
        // The parked car's door shuts at the thirtieth look.
        snap.car(1, 1.0, 12.0, 11.0, if i < 30 { 1.0 } else { 0.0 });
        w.update(
            &mut m,
            true,
            &DEFAULT_SETTINGS,
            snap.frame(now),
            game(),
            &mut view,
        );
        run(&mut m, 37);
        now += 100.0;
    }
    let said = w.outside.heard();
    assert_eq!(said.driving, 1);
    assert!(
        said.cars.first().is_some_and(|c| c.0 == 0 && c.1 > 5.0),
        "{:?}",
        said.cars
    );
    assert_eq!(said.events, 1, "the door");
    assert!(w.playing().json()["outside"]["events"] == 1);
    assert_eq!(m.port.errors(), 0);
}

#[test]
fn birds_sing_in_the_dawn_chorus_and_a_bird_in_view_lifts_its_head() {
    let (mut m, mut w, _) = stage();
    let snap = Snap::new(6.0);
    let mut view = Flat::new();
    view.birds = vec![SeenBird {
        id: 41.0,
        song: "finch".into(),
        x: 10.0,
        y: 2.0,
        z: 10.0,
        perched: true,
        distance: 6.0,
    }];
    let mut now = 1000.0;
    for _ in 0..1500 {
        w.update(
            &mut m,
            true,
            &DEFAULT_SETTINGS,
            snap.frame(now),
            game(),
            &mut view,
        );
        run(&mut m, 37);
        now += 100.0;
        if !view.sung.is_empty() {
            break;
        }
    }
    let panned_world: Vec<_> = ops(&m, wire::PLAY)
        .into_iter()
        .filter(|r| {
            (r[0] >> 8) & 0xf == wire::WORLD
                && (r[0] >> 12) & 0xf == wire::PANNED
                && r[1] >> 31 == 0
        })
        .collect();
    assert!(!panned_world.is_empty(), "a song played");
    assert!(view.sung.iter().all(|(id, secs)| *id == 41 && *secs > 0.5));
    assert_eq!(m.port.errors(), 0);
}

#[test]
fn doors_and_curtains_sound_where_they_are_in_the_picture() {
    let (mut m, mut w, _) = stage();
    let snap = Snap::new(12.0);
    let mut view = Flat::new();
    // The world's structure: a house lot, nothing else.
    let world = WorldView {
        version: 1.0,
        width: 40.0,
        depth: 40.0,
        layout: StoreyLayout {
            depth: 40.0,
            ..Default::default()
        },
        rooms: &vec![0u16; 1600],
        objects: &[],
        floors: None,
        meta: None,
    };
    w.set_world(&world, None);
    let mut now = 1000.0;
    // Sounds first (made while the door is still).
    for _ in 0..20 {
        w.update(
            &mut m,
            true,
            &DEFAULT_SETTINGS,
            snap.frame(now),
            game(),
            &mut view,
        );
        run(&mut m, 200);
        now += 100.0;
    }
    view.doors = vec![DoorSound {
        x: 10.0,
        row: 10.0,
        shut: false,
        gate: false,
    }];
    w.update(
        &mut m,
        true,
        &DEFAULT_SETTINGS,
        snap.frame(now),
        game(),
        &mut view,
    );
    let (l, r) = run(&mut m, 60);
    assert!(peak(&l) > 1e-4 || peak(&r) > 1e-4, "the door is heard");
    assert!(
        w.playing().once.iter().any(|(k, _)| *k == "doorOpen"),
        "{:?}",
        w.playing().once
    );
    // Paused or far out: none.
    let before = w.playing().once.len();
    view.doors = vec![DoorSound {
        x: 10.0,
        row: 10.0,
        shut: true,
        gate: false,
    }];
    let mut paused = game();
    paused.speed = 0.0;
    w.update(
        &mut m,
        true,
        &DEFAULT_SETTINGS,
        snap.frame(now + 200.0),
        paused,
        &mut view,
    );
    assert_eq!(w.playing().once.len(), before);
}

#[test]
fn a_fountain_on_the_lot_in_view_sounds_by_itself() {
    let (mut m, mut w, _) = stage();
    let snap = Snap::new(12.0);
    let mut view = Flat::new();
    let object: ObjectPlacement = serde_json::from_value(serde_json::json!({
        "id": 5, "def": "garden.fountain", "x": 10, "z": 10, "rot": 0, "w": 2, "d": 2, "quality": 0
    }))
    .expect("an object");
    let world = WorldView {
        version: 1.0,
        width: 40.0,
        depth: 40.0,
        layout: StoreyLayout {
            depth: 40.0,
            ..Default::default()
        },
        rooms: &vec![0u16; 1600],
        objects: &[Rc::new(object)],
        floors: None,
        meta: None,
    };
    let lot = client_base::render_types::ViewRect {
        x: 0.0,
        z: 0.0,
        w: 40.0,
        d: 40.0,
    };
    w.set_world(&world, Some(lot));
    play(&mut m, &mut w, &snap, &mut view, 1000.0, 4.0);
    assert_eq!(
        w.playing().loops.get("fountain"),
        Some(&1.0),
        "{:?}",
        w.playing().loops
    );
    // The town shown instead of the lot: not heard.
    let mut town = game();
    town.town_open = true;
    w.update(
        &mut m,
        true,
        &DEFAULT_SETTINGS,
        snap.frame(9000.0),
        town,
        &mut view,
    );
    assert!(w.playing().loops.is_empty());
}

#[test]
fn a_picture_that_stopped_fades_everything_out_and_comes_back_with_the_next_update() {
    let (mut m, mut w, _) = stage();
    let mut snap = Snap::new(12.0);
    snap.resident(0, 1.0, 10.0, 10.0, "shower");
    let mut view = Flat::new();
    play(&mut m, &mut w, &snap, &mut view, 1000.0, 3.0);
    let sets = ops(&m, wire::SET).len();
    w.hush(&mut m, 500.0, true);
    run(&mut m, 1);
    assert_eq!(ops(&m, wire::SET).len(), sets, "not yet stale");
    w.hush(&mut m, 2500.0, true);
    run(&mut m, 1);
    assert!(ops(&m, wire::SET).len() > sets, "faded out");
    let zero = ops(&m, wire::SET)
        .into_iter()
        .rev()
        .take(3)
        .any(|r| r[1] == wire::LEVEL && f32::from_bits(r[2]) == 0.0);
    assert!(zero);
}

#[test]
fn blips_keep_their_gaps_and_play_only_when_sound_runs_and_is_on() {
    let mut m = started();
    let mut sfx = Sfx::default();
    let s = &DEFAULT_SETTINGS;
    // The first asks for the sound; once made, it sounds, a repeat within the debounce does not.
    assert!(!sfx.play(&mut m, true, s, "pick", 100.0));
    for _ in 0..200 {
        run(&mut m, 1);
    }
    assert!(sfx.play(&mut m, true, s, "pick", 1000.0));
    assert!(!sfx.play(&mut m, true, s, "pick", 1030.0), "within 45 ms");
    assert!(sfx.play(&mut m, true, s, "pick", 1060.0));
    // Money shares a clock and a 1.5 s gap.
    assert!(
        !sfx.play(&mut m, false, s, "moneyIn", 2000.0),
        "not running"
    );
    assert!(
        !sfx.play(&mut m, true, s, "moneyOut", 2500.0),
        "the same clock as moneyIn, 500 ms on"
    );
    let mut off = s.clone();
    off.sound = false;
    assert!(!sfx.play(&mut m, true, &off, "pick", 9000.0));
    let (l, _) = run(&mut m, 30);
    assert!(peak(&l) > 0.0);
    assert_eq!(m.port.errors(), 0);
    let _ = (
        Rand::new(1),
        Native::new(),
        Inline::default(),
        S_UPLOADS_DONE,
    );
    let _: Option<Mixer<Native, Inline>> = None;
}

#[test]
fn the_hooks_answer_as_recorded() {
    use crate::hooks;
    let c = content();
    let shower = hooks::sound_of_use(&c, "shower", Some("shower"), None, None);
    assert_eq!(shower["loop"], "shower");
    let nothing = hooks::sound_of_use(&c, "nonexistent", None, None, None);
    assert!(nothing["loop"].is_null() && nothing["end"].is_null() && nothing["ambient"].is_null());
    let fountain = hooks::sound_of_use(&c, "garden.fountain", None, None, None);
    assert_eq!(fountain["ambient"], "fountain");
    let mut m = started();
    assert!(hooks::mix(&m, false, &DEFAULT_SETTINGS).is_null());
    run(&mut m, 3);
    let mix = hooks::mix(&m, true, &DEFAULT_SETTINGS);
    assert_eq!(mix["speaking"], 0);
    assert_eq!(mix["duck"], 1.0);
    assert_eq!(mix["limiting"], 0.0);
    assert_eq!(mix["effects"], 0.5);
    assert_eq!(mix["music"], 1.0);
}

#[test]
fn rain_weather_spawns_sound_only_after_day_zero() {
    use client_base::weather::weather_at;

    let (mut m, mut w, _) = stage();
    let placed_world = |rig: &Rig| {
        ops(rig, wire::PLAY)
            .into_iter()
            .filter(|r| (r[0] >> 8) & 0xf == wire::WORLD && (r[0] >> 12) & 0xf == wire::PLACED)
            .count()
    };
    let clear = Snap::new(12.0);
    let mut view = Flat::new();
    let now = play(&mut m, &mut w, &clear, &mut view, 1000.0, 0.5);
    let before = placed_world(&m);
    assert_eq!(before, 2, "only bed and crickets on clear day 0");

    let (day, min) = (1..14)
        .flat_map(|d| (0..24).map(move |h| (f64::from(d), f64::from(h * 60 + 30))))
        .find(|&(d, mm)| weather_at(d, mm).rain > 0.15)
        .expect("rain epoch within 14 days");
    let mut rainy = Snap::new(min / 60.0);
    rainy.curr[rainy.layout.header.day as usize] = day as f32;
    let now = play(&mut m, &mut w, &rainy, &mut view, now, 1.5);
    assert_eq!(placed_world(&m), before + 1, "rain bed spawned once");

    // Under the soundtrack (Build mode's) the rain is kept down to its share, and comes back after.
    let rain = ops(&m, wire::PLAY)
        .into_iter()
        .rev()
        .find(|r| (r[0] >> 8) & 0xf == wire::WORLD && (r[0] >> 12) & 0xf == wire::PLACED)
        .unwrap()[0]
        >> 16;
    let level = |rig: &Rig| last_level(rig, rain).unwrap();
    let full = level(&m);
    assert!(full > 0.0);
    w.under_music(true);
    let now = play(&mut m, &mut w, &rainy, &mut view, now, 0.5);
    assert!(
        (level(&m) - full * client_media::audio_catalog::AMBIENCE.under_music).abs() < 1e-5,
        "{} {full}",
        level(&m)
    );
    w.under_music(false);
    play(&mut m, &mut w, &rainy, &mut view, now, 0.5);
    assert!((level(&m) - full).abs() < 1e-5);
}

#[test]
fn paused_diegetic_stereo_does_not_silence_build_soundtrack() {
    let (mut m, mut w, _) = stage();
    let mut snap = Snap::new(12.0);
    snap.resident(0, 1.0, 10.0, 10.0, "dance");
    let mut view = Flat::new();
    let now = play(&mut m, &mut w, &snap, &mut view, 1000.0, 6.0);
    assert!(w.music_playing(), "live stereo should report audible music");

    // Entering Build mode pauses the simulation (speed 0): the stereo loop stays kept for resume,
    // but must NOT report audible diegetic music or it would mute the Build soundtrack.
    let mut paused_game = game();
    paused_game.speed = 0.0;
    for step in 0..5 {
        w.update(
            &mut m,
            true,
            &DEFAULT_SETTINGS,
            snap.frame(now + f64::from(step) * 100.0),
            paused_game,
            &mut view,
        );
        run(&mut m, 37);
    }
    assert!(
        !w.music_playing(),
        "paused stereo must not block non-diegetic Build soundtrack"
    );
}

#[test]
fn birds_and_room_tone_duck_under_soundtrack() {
    let (mut m, mut w, _) = stage();
    let dawn = Snap::new(6.5);
    let mut view = Flat::new();
    let bird_voices = crate::commands::BIRDS.0;
    let last_bird_level = |rig: &Rig| -> Option<(u32, f64)> {
        let play = ops(rig, wire::PLAY)
            .into_iter()
            .rev()
            .find(|r| bird_voices.contains(&((r[0] >> 16) as u16)))?;
        let voice = play[0] >> 16;
        Some((voice, last_level(rig, voice)?))
    };

    // Let a dawn bird start singing at full volume, then enable soundtrack ducking.
    let mut now = 1000.0;
    let mut started = None;
    for _ in 0..80 {
        now = play(&mut m, &mut w, &dawn, &mut view, now, 0.2);
        if let Some((v, lvl)) = last_bird_level(&m)
            && lvl > 0.0
        {
            started = Some((v, lvl));
            break;
        }
    }
    let (voice, full) = started.expect("a dawn bird sang");
    w.under_music(true);
    let now = play(&mut m, &mut w, &dawn, &mut view, now, 0.2);
    let ducked = last_level(&m, voice).expect("ducked bird level");
    assert!(
        (ducked - full * client_media::audio_catalog::AMBIENCE.under_music).abs() < 1e-5,
        "bird level {ducked} vs expected {}",
        full * client_media::audio_catalog::AMBIENCE.under_music
    );

    // Room tone (indoors) also ducks under the soundtrack.
    // Flat::camera() focuses on (10, 10), so place room 1 around it.
    let mut rooms = vec![0u16; 20 * 20];
    for z in 6..15 {
        for x in 6..15 {
            rooms[z * 20 + x] = 1;
        }
    }
    w.set_world(
        &WorldView {
            version: 1.0,
            width: 20.0,
            depth: 20.0,
            layout: StoreyLayout {
                depth: 20.0,
                ..Default::default()
            },
            rooms: &rooms,
            objects: &[],
            floors: None,
            meta: None,
        },
        None,
    );
    view.radius = 8.0;
    w.under_music(false);
    let now = play(&mut m, &mut w, &dawn, &mut view, now, 0.4);
    let world_voices = crate::commands::WORLD.0;
    let rt_voice = ops(&m, wire::PLAY)
        .into_iter()
        .find(|r| {
            world_voices.contains(&((r[0] >> 16) as u16))
                && (r[0] >> 8) & 0xf == wire::WORLD
                && (r[0] >> 12) & 0xf == wire::PANNED
        })
        .expect("room tone played")[0]
        >> 16;
    let rt_level = |rig: &Rig| last_level(rig, rt_voice).unwrap();
    let rt_full = rt_level(&m);
    assert!(rt_full > 0.0, "room tone audible indoors");
    w.under_music(true);
    play(&mut m, &mut w, &dawn, &mut view, now, 0.4);
    assert!(
        (rt_level(&m) - rt_full * client_media::audio_catalog::AMBIENCE.under_music).abs() < 1e-5,
        "room tone {} vs {}",
        rt_level(&m),
        rt_full * client_media::audio_catalog::AMBIENCE.under_music
    );
}
