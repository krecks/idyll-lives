use crate::commands::{BLIPS, S_UPLOADS_DONE};
use crate::made::Want;
use crate::testing::{peak, run};
use crate::tests::scene::{ops, started};
use crate::wire;

/// Quanta run (a tick before each) until `want` is uploaded.
fn until_ready(m: &mut crate::testing::Rig, want: &Want) -> crate::commands::Sound {
    for _ in 0..4000 {
        run(m, 1);
        if let Some(s) = m.sound(want) {
            return s;
        }
    }
    panic!("{want:?} never came");
}

#[test]
fn a_sound_is_made_uploaded_and_heard() {
    let mut m = started();
    let want = Want::blip("pick");
    assert!(m.sound(&want).is_none(), "asked for, not there yet");
    let s = until_ready(&mut m, &want);
    assert_eq!(s.channels, 1);
    assert!(m.stat(S_UPLOADS_DONE) >= 1);
    let v = m
        .play(&BLIPS, s, wire::EFFECTS, wire::DIRECT, false, 0.0, 0.0, 1.0)
        .expect("a voice");
    let (l, r) = run(&mut m, 40);
    assert!(
        peak(&l) > 0.01 && peak(&r) > 0.01,
        "the blip is out of both sides"
    );
    assert_eq!(m.port.errors(), 0);
    // It ran out: its voice is free again, and one more asks for no second making.
    run(&mut m, 4000);
    assert!(!m.on(v));
    let again = m.sound(&want).expect("kept");
    assert_eq!(again.id, s.id);
    assert_eq!(m.uploads, 1 + 3, "the blip and the three rooms, each once");
}

#[test]
fn a_setting_that_does_not_change_writes_nothing() {
    let mut m = started();
    let s = until_ready(&mut m, &Want::blip("pick"));
    let v = m
        .play(&BLIPS, s, wire::EFFECTS, wire::PANNED, true, 0.0, 0.0, 1.0)
        .expect("voice");
    m.set(v, wire::LEVEL, 0.4, 0.0);
    m.set(v, wire::LEVEL, 0.4, 0.0);
    m.set(v, wire::PAN, 0.0, 0.0);
    m.mix(wire::MASTER, 0.5, 0.0);
    m.mix(wire::MASTER, 0.5, 0.0);
    run(&mut m, 1);
    assert_eq!(
        ops(&m, wire::SET).len(),
        1,
        "the level once; a pan at the default is nothing"
    );
    assert_eq!(ops(&m, wire::MIX).len(), 1);
    m.stop(v);
    m.stop(v);
    run(&mut m, 1);
    assert_eq!(ops(&m, wire::STOP).len(), 1);
}

#[test]
fn the_rooms_connect_once_their_responses_are_made() {
    let mut m = started();
    assert!(!m.rooms_ready());
    for _ in 0..4000 {
        run(&mut m, 1);
        if m.rooms_ready() {
            break;
        }
    }
    assert!(m.rooms_ready());
    // Three sizes on the voices' and the world's bus.
    assert_eq!(ops(&m, wire::ROOM).len(), 6);
}

#[test]
fn a_hundred_songs_do_not_outgrow_the_arena() {
    use client_media::audio_kinds::Voice;
    let mut m = started();
    let bird = |seed: f64| Voice {
        species: "tit".into(),
        seed,
        pitch: 4000.0,
        pace: 1.0,
        near: 1.0,
    };
    let wants: Vec<Want> = (0..120)
        .map(|i| Want::song(&bird(1000.0 + f64::from(i)), 0))
        .collect();
    for w in &wants {
        m.sound(w);
    }
    for _ in 0..6000 {
        run(&mut m, 1);
        if m.queued() == 0 && m.kept().0 > 100 && m.stat(S_UPLOADS_DONE) as u32 == m.uploads {
            break;
        }
    }
    let (count, floats) = m.kept();
    assert!(
        m.evicted > 0,
        "{count} buffers hold {floats} floats and nothing was freed"
    );
    assert!(floats <= crate::commands::ARENA_FLOATS, "{floats}");
    assert_eq!(m.port.errors(), 0);
    // What was freed is asked for again, and comes.
    let first = &wants[0];
    assert!(m.sound(first).is_none() || m.evicted == 0);
    let back = until_ready(&mut m, first);
    assert!(back.secs > 0.5);
    assert_eq!(m.port.errors(), 0);
}

#[test]
fn a_clip_plays_on_the_voices_bus_and_the_world_gives_way() {
    use crate::commands::Place;
    use crate::voices::player::Clips;
    let mut m = started();
    let mut clips = Clips::default();
    // Half a second of a tone at the clips' own rate.
    let tone: Vec<f32> = (0..22050).map(|i| (i as f32 * 0.05).sin() * 0.5).collect();
    let id = clips
        .play(&mut m, true, tone, 44_100.0, Place::default())
        .expect("clip");
    let mut speaking = 0;
    let mut duck = 1.0f64;
    for _ in 0..500 {
        run(&mut m, 1);
        clips.tick(&mut m);
        speaking = speaking.max(m.stat(crate::commands::S_SPEAKING));
        duck = duck.min(f64::from(m.stat(crate::commands::S_DUCK)) / 1e6);
    }
    assert_eq!(speaking, 1);
    assert!(
        duck < 0.9,
        "the world is ducked while the clip speaks: {duck}"
    );
    assert_eq!(clips.take_ended(), vec![id], "and it ended");
    assert_eq!(m.port.errors(), 0);
    // A hidden tab ends clips at once.
    let tone: Vec<f32> = vec![0.1; 44_100];
    let id = clips
        .play(&mut m, true, tone, 44_100.0, Place::default())
        .expect("clip");
    for _ in 0..40 {
        run(&mut m, 1);
        clips.tick(&mut m);
    }
    assert_eq!(clips.count(), 1);
    clips.stop_all(&mut m);
    assert_eq!(clips.take_ended(), vec![id]);
}

#[test]
fn big_sounds_that_do_not_fit_together_take_turns_and_no_upload_is_refused() {
    use client_media::audio_kinds::{MUSIC, THINGS};
    let mut m = started();
    // The three pieces (15 MB each) and thirty of the things': 120 MB asked of a 40 MB arena, in turns, with one
    // loop playing the whole time (it is not freed under its voice).
    let held = until_ready(&mut m, &Want::sound("tap"));
    let v = m
        .play(
            &crate::commands::WORLD,
            held,
            wire::WORLD,
            wire::PANNED,
            true,
            0.0,
            0.0,
            1.0,
        )
        .expect("voice");
    // (The soundtrack's pieces are made a section at a time, never whole.)
    let soundtrack: Vec<&str> = client_media::audio_catalog::soundtrack_pieces().collect();
    let kinds: Vec<&str> = MUSIC
        .iter()
        .filter(|k| !soundtrack.contains(k))
        .chain(THINGS.iter().take(30))
        .copied()
        .collect();
    for round in 0..3 {
        for k in &kinds {
            let want = Want::sound(k);
            for _ in 0..3000 {
                run(&mut m, 4);
                if m.sound(&want).is_some() {
                    break;
                }
            }
        }
        assert_eq!(m.port.errors(), 0, "round {round}");
    }
    assert!(m.evicted > 10, "{}", m.evicted);
    assert!(m.on(v), "the loop playing was not freed");
    assert!(m.sound(&Want::sound("tap")).is_some());
    assert_eq!(m.port.errors(), 0);
}
