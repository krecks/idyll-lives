//! The residents' animation clips, made in code (`dsl`) and baked when the character set loads: a port of
//! characters/clips/index.ts (S-03). Every name the runtime plays must be here. Arm and leg placement uses the IK
//! helpers in `ik` (on the reference skeleton, while the clips bake).

pub mod action;
pub mod baby;
pub mod dsl;
pub mod games;
pub mod garden;
pub mod idle;
pub mod ik;
pub mod lie;
pub mod locomotion;
pub mod low;
pub mod play;
pub mod props;
pub mod reach;
pub mod rides;
pub mod seated;
#[path = "self_.rs"]
pub mod self_;
pub mod serve;
pub mod shot;
pub mod social;
pub mod street;
pub mod uses;
pub mod work;

use super::data::{CharacterSet, Clip};
use dsl::ClipDef;

/// Every clip definition.
pub fn clip_defs() -> Vec<ClipDef> {
    let mut v = idle::idle_clips();
    v.extend(locomotion::locomotion_clips());
    v.extend(seated::seated_clips());
    v.extend(garden::garden_clips());
    v.extend(lie::lie_clips());
    v.extend(work::work_clips());
    v.extend(action::action_clips());
    v.extend(baby::baby_clips());
    v.extend(serve::serve_clips());
    v.extend(social::social_clips());
    v.extend(self_::self_clips());
    v.extend(props::prop_clips());
    v.extend(street::street_clips());
    v.extend(games::game_clips());
    v.extend(play::play_clips());
    v.extend(shot::shot_clips());
    v.extend(low::low_clips());
    v.extend(reach::reach_clips());
    v.extend(uses::use_clips());
    v.extend(rides::ride_clips());
    v
}

/// The set's clips, baked from the definitions.
pub fn build_clips(set: &CharacterSet) -> Vec<(String, Clip)> {
    dsl::bake(&clip_defs(), set).0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::characters::clips::locomotion::{turn_clip, turn_def};
    use crate::characters::data::testing::set;

    /// The TS client's baked clips (`tests/golden/make_clips.ts`): per clip its frames, speed, duration and a sample
    /// of `q` and `pelvis`.
    fn golden() -> serde_json::Value {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/clips.json");
        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
    }

    /// Every clip this port has equals the TS's: frames, loop, speed, duration; `q` within 3 of 32767 (a rounding
    /// edge hit by a last-bit difference in a sine), the pelvis within a micrometre.
    #[test]
    fn the_baked_clips_equal_the_ts_clips() {
        let set = set();
        let gold = golden();
        let mut clips: Vec<(String, Clip)> = build_clips(&set);
        let turns: Vec<_> = [30, 90, 180]
            .iter()
            .flat_map(|&d| [turn_def(d, true, false), turn_def(d, false, true)])
            .collect();
        clips.extend(dsl::bake(&turns, &set).0);
        assert!(!clips.is_empty());
        let mut missing = Vec::new();
        for name in gold.as_object().unwrap().keys() {
            if !clips.iter().any(|(n, _)| n == name) {
                missing.push(name.clone());
            }
        }
        for (name, c) in &clips {
            let g = &gold[name];
            assert!(g.is_object(), "{name}: not in the TS");
            assert_eq!(
                c.frames as u64,
                g["frames"].as_u64().unwrap(),
                "{name} frames"
            );
            assert_eq!(c.looped, g["loop"].as_bool().unwrap(), "{name} loop");
            assert!(
                (c.speed - g["speed"].as_f64().unwrap()).abs() < 1e-9,
                "{name} speed"
            );
            assert!(
                (c.duration - g["duration"].as_f64().unwrap()).abs() < 1e-9,
                "{name} duration"
            );
            let (len, step) = (
                g["q"]["len"].as_u64().unwrap() as usize,
                g["q"]["step"].as_u64().unwrap() as usize,
            );
            assert_eq!(c.q.len(), len, "{name} q length");
            let mut worst = 0i32;
            for (k, v) in g["q"]["v"].as_array().unwrap().iter().enumerate() {
                worst = worst.max((i32::from(c.q[k * step]) - v.as_i64().unwrap() as i32).abs());
            }
            assert!(worst <= 3, "{name}: q differs by {worst}");
            let (plen, pstep) = (
                g["pelvis"]["len"].as_u64().unwrap() as usize,
                g["pelvis"]["step"].as_u64().unwrap() as usize,
            );
            assert_eq!(c.pelvis.len(), plen, "{name} pelvis length");
            for (k, v) in g["pelvis"]["v"].as_array().unwrap().iter().enumerate() {
                let d = (f64::from(c.pelvis[k * pstep]) - v.as_f64().unwrap()).abs();
                assert!(d < 1e-6, "{name}: pelvis differs by {d}");
            }
        }
        assert!(
            missing.is_empty(),
            "clips of the TS this port lacks: {missing:?}"
        );
        let _ = turn_clip;
    }
}
