//! How residents move and what they play for what they do: a port of characters/actions.ts (S-03).

/// Hip roll (rad) while walking, per body.
pub fn gait_sway(body: &str) -> Option<f64> {
    match body {
        "female" => Some(0.07),
        "male" => Some(0.015),
        _ => None,
    }
}
/// Standing heights (metres) before a Sim's own height factor.
pub fn base_height(body: &str) -> Option<f64> {
    match body {
        "male" => Some(1.77),
        "female" => Some(1.67),
        _ => None,
    }
}
/// Larger jumps between frames snap instead of sliding.
pub const SNAP_DISTANCE: f64 = 1.6;
/// A placement that isn't a walk glides from where they're drawn to the snapshot's place over this long (s, real time).
pub const GLIDE_SECONDS: f64 = 0.05;
/// A frame this long after the last (s): back from a hidden tab or a long stall.
pub const STALL: f64 = 0.5;
/// The fastest walkers' trait, perk and emotion factors, and some slack.
pub const WALK_FASTEST: f64 = 1.5;
pub const WALK_SLACK: f64 = 1.2;
/// The walk, jog and run cycles play matched to the ground speed, up to this many times their own pace.
pub const GAIT_MAX_RATE: f64 = 3.0;
pub const RUN_MAX_RATE: f64 = 4.0;
pub const JOG_BACK: f64 = 0.8;
/// Locomotion cycles, slowest first.
pub const GEARS: [&str; 3] = ["walk", "jogAlong", "runAlong"];
pub const DEFAULT_FADE: f64 = 0.25;
