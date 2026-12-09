//! Seated legs fitted to the body and the seat (`perch` and `seat_legs` in residents). The seated clips are made for a
//! 0.45 m seat on the reference body, so a shorter body's feet would hang above the floor, a lower seat's go through
//! it, and short thighs on a deep seat end inside its cushion. The runtime moves the hips forward on a deep seat
//! (`perch`), as far as the knees need to clear its front, and turns each leg so the ankle comes down to the floor
//! (`feet_down`, `leg_turn`): the thigh sloping down off the seat's front by `SEAT_FIT.slope` at most, then the feet
//! hang. Body space, scale 1, in the y-z plane (+z forward). Pure maths, shared with the checker.

use super::clips::street::REF_HEIGHT;
use client_base::noise::clamp;

/// A leg in a clip (`measureLegs`; body space, scale 1, in the y-z plane): the hip's height and depth, the thigh's and
/// the calf's lengths and their directions (rad from straight down towards the front).
#[derive(Clone, Copy, Debug, Default)]
pub struct LegSide {
    pub hy: f64,
    pub hz: f64,
    pub l1: f64,
    pub l2: f64,
    pub t0: f64,
    pub c0: f64,
}

/// - `slope`: how far (rad) the thigh may slope down from the clip's (about level) to reach the floor.
/// - `clear`: how far (m, for a body of the reference height) the knee joint comes past a seat's front.
/// - `rim`: the hips stay this far (m, likewise) behind a seat's front, the buttocks on the seat.
/// - `stretch`: relaxing (`relax`, `nap`, `watch`), the feet this much further forward (m, likewise).
pub struct SeatFitK {
    pub slope: f64,
    pub clear: f64,
    pub rim: f64,
    pub stretch: f64,
}
pub const SEAT_FIT: SeatFitK = SeatFitK {
    slope: 0.3,
    clear: 0.08,
    rim: 0.16,
    stretch: 0.12,
};

/// Turns a leg (`fit`) so its ankle reaches (`y`, `z`) (the knee bent forward; out of reach, straightened towards it):
/// the thigh's and the calf's rotations about x into `out` (the calf's relative to the turned thigh), added to the
/// clip's (a positive x rotation swings a limb from +z towards -y).
pub fn leg_turn(fit: &LegSide, y: f64, z: f64, out: &mut [f64; 2]) {
    let LegSide { hy, hz, l1, l2, .. } = *fit;
    let r = clamp(
        (y - hy).hypot(z - hz),
        (l1 - l2).abs() + 0.01,
        l1 + l2 - 0.002,
    );
    // Direction angles from straight down (-y) towards the front (+z).
    let d = (z - hz).atan2(hy - y);
    let thigh = d + clamp((l1 * l1 + r * r - l2 * l2) / (2.0 * l1 * r), -1.0, 1.0).acos();
    let calf = d - clamp((l2 * l2 + r * r - l1 * l1) / (2.0 * l2 * r), -1.0, 1.0).acos();
    out[0] = fit.t0 - thigh;
    out[1] = fit.c0 - calf - out[0];
}

/// How far forward (m, body scale 1) the hips move on a seat whose top ends `depth` m (body scale 1) ahead of the
/// seated pelvis joint (at `pelvis_z`): until the knee joint is `SEAT_FIT.clear` past it, keeping the hips
/// `SEAT_FIT.rim` behind it. `size`: the body's height over the reference's.
pub fn perch(fit: &LegSide, pelvis_z: f64, depth: f64, size: f64) -> f64 {
    // (The knee as far back as it comes with the thigh sloping down to the floor: `feet_down`.)
    let knee = fit.hz + fit.l1 * (fit.t0 - SEAT_FIT.slope).sin() - pelvis_z;
    clamp(
        depth + SEAT_FIT.clear * size - knee,
        0.0,
        0f64.max(depth - SEAT_FIT.rim * size),
    )
}

/// Where the ankle goes (body space, scale 1) for the foot to stand on the floor, the ankle `floor` m up (body space:
/// its standing height less the root's height over the floor): below the clip's ankle, `stretch` m further forward.
/// Out of reach with the thigh sloping down `SEAT_FIT.slope` more than the clip's, the shin hangs straight down from
/// the knee there instead.
pub fn feet_down(fit: &LegSide, floor: f64, stretch: f64) -> [f64; 2] {
    let z = fit.hz + fit.l1 * fit.t0.sin() + fit.l2 * fit.c0.sin() + stretch;
    let t = fit.t0 - SEAT_FIT.slope;
    let knee = [fit.hy - fit.l1 * t.cos(), fit.hz + fit.l1 * t.sin()];
    let lowest = knee[0] - fit.l2;
    if floor >= lowest {
        [floor, z]
    } else {
        [lowest, z.min(knee[1] + 0.02)]
    }
}

/// A body's height over the reference's (`SEAT_FIT`'s lengths are the reference's).
pub fn seat_size(height: f64) -> f64 {
    height / REF_HEIGHT
}
