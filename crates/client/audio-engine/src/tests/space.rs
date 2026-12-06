//! `web/tests/space.test.ts`'s cases through the mixer (RUST-PLAN.md 8.3 AU-02: "`space` cases pass against
//! `offline`"): each sound as heard in the middle of the picture plays through the engine's graph (wall, room,
//! the camera's distance) and comes out as `client_media::offline::spaced` works it out on the samples (the same
//! arithmetic as the browser's nodes; its own cases are in `client-media`), and passes the test's measures.

use super::*;
use client_base::lens::{DEFAULT_ORBIT, RADIUS_LIMITS};
use client_media::acoustics::{distance_cutoff, distance_gain, muffled};
use client_media::audio_catalog::{Group, Plays, every_sound, guard};
use client_media::audio_kinds::{ROOM_SIZES, ROOMS as SIZES, Stereo};
use client_media::loudness::loudness;
use client_media::offline::{Hearing, spaced};

const HZ: f64 = RATE as f64;

fn hear(name: &str) -> (Stereo, bool) {
    let l = every_sound().into_iter().find(|l| l.name == name).unwrap();
    ((l.heard)(HZ), l.plays == Plays::Loop)
}

fn lufs(s: &Stereo) -> f64 {
    loudness(&s.left, &s.right, HZ)
}

/// `sound` played through the world's bus from `from`: a loop once it has run long enough for its filters and
/// room to settle (one turn of it, from its start), a sound played once from its start to the end of its room's
/// tail.
fn through(sound: &Stereo, from: &Hearing, looped: bool) -> Stereo {
    let mut rig = Rig::new();
    rig.upload(0, &[&sound.left, &sound.right]);
    let mut tail = 0;
    let mut uploads = 1;
    let mut sends = None;
    if let Some(room) = from.room {
        let response = sound::rooms::response(room, HZ).unwrap();
        tail = response.left.len() - 1;
        let size = ROOM_SIZES.iter().position(|s| *s == room).unwrap() as u16;
        let send = SIZES.iter().find(|(s, _)| *s == room).unwrap().1.send as f32;
        rig.upload(1, &[&response.left, &response.right]);
        rig.send(wire::room(wire::WORLD, size, 1, send));
        sends = Some(size as u32);
        uploads += 1;
    }
    rig.settle(uploads);
    // (Every partition of the response transformed before the sound starts.)
    rig.run(40);
    let wall = muffled(from.muffle.unwrap_or(0.0));
    if let Some(r) = from.radius {
        rig.send(wire::mix(wire::DISTANCE_GAIN, distance_gain(r) as f32, 0.0));
        rig.send(wire::mix(
            wire::DISTANCE_CUTOFF,
            distance_cutoff(r) as f32,
            0.0,
        ));
    }
    rig.send(placed(0, 0, wire::WORLD, looped, 0));
    if let Some(size) = sends {
        rig.send(wire::set(0, wire::SEND + size, 1.0, 0.0));
    }
    rig.send(wire::set(0, wire::GAIN, wall.gain as f32, 0.0));
    rig.send(wire::set(
        0,
        wire::CUTOFF,
        wall.cutoff.min(HZ / 2.0) as f32,
        0.0,
    ));
    let n = sound.left.len();
    if looped {
        let warm = (RATE as usize + tail).div_ceil(n) * n;
        let (l, r) = rig.take(warm + n);
        Stereo {
            left: l[warm..].to_vec(),
            right: r[warm..].to_vec(),
        }
    } else {
        let (left, right) = rig.take(n + tail);
        Stereo { left, right }
    }
}

/// The worst difference between the two, against the louder's peak.
fn against(got: &Stereo, want: &Stereo) -> f32 {
    assert_eq!(got.left.len(), want.left.len());
    let mut worst = 0.0f32;
    let mut peak = 0.0f32;
    for (g, w) in got
        .left
        .iter()
        .zip(&want.left)
        .chain(got.right.iter().zip(&want.right))
    {
        worst = worst.max((g - w).abs());
        peak = peak.max(w.abs());
    }
    worst / peak
}

#[test]
fn at_the_games_own_zoom_a_sound_is_as_it_was_made() {
    let (tv, looped) = hear("tv");
    let from = Hearing {
        radius: Some(DEFAULT_ORBIT.radius),
        ..Default::default()
    };
    let near = through(&tv, &from, looped);
    assert_eq!(spaced(&tv, HZ, &from, true), tv);
    // (Exact but for the panner's cos(π/2) of the other side and the limiter's make-up taken off.)
    let off = against(&near, &tv);
    assert!(off < 1e-6, "{off}");
}

#[test]
fn a_far_sound_is_that_much_quieter_to_the_ear_and_duller() {
    let (shower, looped) = hear("shower");
    let from = Hearing {
        radius: Some(RADIUS_LIMITS[1]),
        ..Default::default()
    };
    let far = through(&shower, &from, looped);
    let off = against(&far, &spaced(&shower, HZ, &from, looped));
    assert!(off < 1e-5, "{off}");
    let d = lufs(&far) - lufs(&shower);
    assert!(d < -12.0 && d > -16.0, "{d}");
}

#[test]
fn a_muffled_sound_is_quieter_and_has_lost_its_highs() {
    let (shower, looped) = hear("shower");
    let from = Hearing {
        muffle: Some(1.0),
        ..Default::default()
    };
    let through_wall = through(&shower, &from, looped);
    let off = against(&through_wall, &spaced(&shower, HZ, &from, looped));
    assert!(off < 1e-5, "{off}");
    assert!(lufs(&through_wall) - lufs(&shower) < -4.0);
    let highs = |s: &Stereo| {
        (1..s.left.len()).fold(0.0f64, |sum, i| {
            sum + (f64::from(s.left[i]) - f64::from(s.left[i - 1])).powi(2)
        })
    };
    assert!(highs(&through_wall) < highs(&shower) / 50.0);
}

#[test]
fn a_click_through_a_room_comes_back_as_the_rooms_response() {
    let left = sound::rooms::response("small", HZ).unwrap().left;
    let mut click = vec![0.0f32; 100];
    click[10] = 0.5;
    let both = Stereo {
        left: click.clone(),
        right: click,
    };
    let mut rig = Rig::new();
    let response = sound::rooms::response("small", HZ).unwrap();
    rig.upload(0, &[&both.left, &both.right]);
    rig.upload(1, &[&response.left, &response.right]);
    rig.send(wire::room(wire::WORLD, 0, 1, 1.0));
    rig.settle(2);
    rig.run(40);
    rig.send(placed(0, 0, wire::WORLD, false, 0));
    rig.send(wire::set(0, wire::SEND, 1.0, 0.0));
    let (out, _) = rig.take(100 + left.len() - 1);
    // (Both sides added half each: the click itself into the room.)
    for i in [0usize, 200, 1000, 5000] {
        let dry = if i == 0 { 0.5 } else { 0.0 };
        let want = dry + 0.5 * left[i];
        assert!(
            (out[10 + i] - want).abs() < 1e-6,
            "{i}: {} vs {want}",
            out[10 + i]
        );
    }
}

#[test]
fn in_a_room_a_sound_stays_within_the_mix_hardly_louder_than_dry() {
    let [low, high] = guard(Group::Things);
    // The loudest loop, the quietest, a sound of one channel, a game's knocks and a sound played once.
    for name in ["shower", "potteryWheel", "tv", "pool", "fridgeDoor"] {
        let (dry, looped) = hear(name);
        for size in ROOM_SIZES {
            let from = Hearing {
                room: Some(size),
                ..Default::default()
            };
            let wet = through(&dry, &from, looped);
            let off = against(&wet, &spaced(&dry, HZ, &from, looped));
            assert!(off < 1e-5, "{name} {size}: {off}");
            let loud = lufs(&wet);
            assert!(loud > low && loud < high, "{name} {size} {loud}");
            if looped {
                let d = loud - lufs(&dry);
                assert!(d > -0.1 && d < 0.6, "{name} {size} {d}");
            }
            let peak = wet.left.iter().fold(0.0f32, |p, v| p.max(v.abs()));
            assert!(peak < 1.0, "{name} {size} {peak}");
        }
    }
}
