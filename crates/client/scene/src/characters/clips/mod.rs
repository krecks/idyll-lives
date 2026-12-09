//! The residents' animation clips, made in code (`dsl`) and baked when the character set loads. Every name the runtime
//! plays must be here. Arm and leg placement uses the IK helpers in `ik` (on the reference skeleton, while the clips
//! bake).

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
