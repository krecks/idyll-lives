//! Turning on the spot (`residents`): a resident standing still who has to face a way well off the one they face (a
//! thing they've come to use, someone who talks to them) steps round to it with a turn clip (`clips::locomotion`
//! `turn_clip`), the size nearest the turn, rather than pivoting on planted feet: a port of characters/turns.ts
//! (S-03). The turn itself is the runtime's: the Sim's yaw follows the clip's steps (`turn_share`) from where it
//! started to the way wanted, whatever the size played. Smaller turns pivot, as before.

use super::clips::dsl::bake;
use super::clips::locomotion::{turn_angles, turn_clip, turn_def, turn_share};
use super::data::{CharacterSet, Clip};
use super::rig::{SimRig, wrap_angle};
use std::rc::Rc;

/// Turns smaller than this (rad) pivot on the planted feet; from this on they step round.
pub const TURN_MIN: f64 = 35.0 * std::f64::consts::PI / 180.0;
/// The crossfade into a turn and out of it (s).
pub const TURN_FADE: f64 = 0.2;

/// Whether `key` is a turn on the spot (`^turn[LR]\d`).
pub fn is_turn(key: &str) -> bool {
    let b = key.as_bytes();
    b.len() > 5
        && key.starts_with("turn")
        && (b[4] == b'L' || b[4] == b'R')
        && b[5].is_ascii_digit()
}

/// The turn clip `key` (`turn_clip`'s name for one of `turn_angles`), baked into `set` if it isn't there yet; None for
/// any other name.
pub fn turn_clip_in(set: &mut CharacterSet, key: &str) -> Option<Rc<Clip>> {
    if let Some(have) = set.clips.get(key) {
        return Some(have.clone());
    }
    let rest = key.strip_prefix("turn")?;
    let right = match rest.as_bytes().first()? {
        b'R' => true,
        b'L' => false,
        _ => return None,
    };
    let rest = &rest[1..];
    let (digits, child) = match rest.strip_suffix("Child") {
        Some(d) => (d, true),
        None => (rest, false),
    };
    if digits.is_empty() || !digits.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let deg: i32 = digits.parse().ok()?;
    if !turn_angles().contains(&deg) {
        return None;
    }
    let clip = Rc::new(bake(&[turn_def(deg, right, child)], set).get(key)?.clone());
    set.clips.insert(key.to_string(), clip.clone());
    Some(clip)
}

/// The yaw of a resident turning on the spot this frame, or None when they aren't (they pivot as before). `still`:
/// standing free, nothing else turning them; `face`: the way they should face; `child`: a child's turn clips, baked
/// into `set` the first time one is needed. Starts a turn when `face` is `TURN_MIN` or more off, and drops one no
/// longer `still` (a walk takes over, from the yaw it had got to).
pub fn turn_on_spot(
    set: &mut CharacterSet,
    rig: &mut SimRig,
    still: bool,
    face: f64,
    child: bool,
) -> Option<f64> {
    if !still {
        rig.turn_key.clear();
        return None;
    }
    if rig.turn_key.is_empty() {
        let by = wrap_angle(face - rig.yaw);
        if by.abs() < TURN_MIN {
            return None;
        }
        let deg = (by.abs() * 180.0) / std::f64::consts::PI;
        let angles = turn_angles();
        rig.turn_deg = angles.iter().fold(angles[0], |best, &a| {
            if (f64::from(a) - deg).abs() < (f64::from(best) - deg).abs() {
                a
            } else {
                best
            }
        });
        // (+ yaw turns the body towards its +x, its right.)
        rig.turn_key = turn_clip(rig.turn_deg, by > 0.0, child);
        let key = rig.turn_key.clone();
        turn_clip_in(set, &key);
        rig.turn_from = rig.yaw;
        rig.turn_by = by;
        rig.turn_started = false;
    }
    Some(turn_yaw(rig))
}

/// The yaw of a resident turning on the spot, where their turn clip has got to (again once it has advanced this frame:
/// the feet stay put only with the yaw of the frame they're drawn at).
pub fn turn_yaw(rig: &SimRig) -> f64 {
    let clip = if rig.turn_started && rig.cur.key == rig.turn_key {
        rig.cur.clip.as_ref()
    } else {
        None
    };
    let p = clip.map_or(0.0, |c| 1.0f64.min(rig.cur.time / c.duration));
    wrap_angle(rig.turn_from + rig.turn_by * turn_share(rig.turn_deg, p))
}

/// Whether the turn `rig` is making has played to its end (`choose` then goes on with what they do).
pub fn turn_done(rig: &SimRig) -> bool {
    rig.turn_started
        && rig.cur.key == rig.turn_key
        && rig
            .cur
            .clip
            .as_ref()
            .is_some_and(|c| rig.cur.time >= c.duration)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::characters::data::golden::set_with_child;
    use crate::characters::rig::{copy_player, player};

    #[test]
    fn turns_are_baked_when_asked_for_and_tracked() {
        assert!(
            is_turn("turnR90") && is_turn("turnL180Child") && !is_turn("turn") && !is_turn("walk")
        );
        let mut set = set_with_child();
        assert!(set.clips.get("turnR35").is_none());
        let clip = turn_clip_in(&mut set, "turnR35").unwrap();
        assert!(set.clips.get("turnR35").is_some());
        assert!((clip.duration - super::super::clips::locomotion::turn_seconds(35)).abs() < 0.04);
        assert!(
            turn_clip_in(&mut set, "turnR37").is_none() && turn_clip_in(&mut set, "walk").is_some()
        );
        // A turn of 90 degrees starts a clip and ends where it was asked to.
        let body = set.bodies.get("male").unwrap().clone();
        let mut rig = SimRig::new(1, "x".into(), body, 1.0, 1.0, 0.0, 1.0, 1.0, 0);
        let yaw =
            turn_on_spot(&mut set, &mut rig, true, std::f64::consts::FRAC_PI_2, false).unwrap();
        assert!(yaw.abs() < 1e-9 && rig.turn_key == "turnR90" && rig.turn_deg == 90);
        rig.turn_started = true;
        rig.cur = player();
        let c = set.clips.get("turnR90").unwrap().clone();
        rig.cur.clip = Some(c.clone());
        rig.cur.key = "turnR90".into();
        rig.cur.time = c.duration;
        assert!((turn_yaw(&rig) - std::f64::consts::FRAC_PI_2).abs() < 1e-9);
        assert!(turn_done(&rig));
        let _ = copy_player;
        assert!(
            turn_on_spot(&mut set, &mut rig, false, 0.0, false).is_none()
                && rig.turn_key.is_empty()
        );
    }
}
