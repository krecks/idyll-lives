//! A baby in someone's arms (`CUDDLE`, `CARRY`, `CHANGE` in `actions`; `residents` `cuddles` works out who holds whom
//! and how far along they are): the grown-up's pose over the crib and holding the baby, and where the baby is placed:
//! in the hands, cradled on the forearms, or on the changing pad.

use super::actions::{CHANGE, CRADLE, CUDDLE};
use super::pose::{Additive, Placement, add_rotation, qmul, rotate};
use super::rig::{SimRig, lie_back};
use super::seats::{PlacedObject, beds};
use client_base::noise::{clamp, lerp, smooth};
use std::collections::HashMap;

fn f(v: f32) -> f64 {
    f64::from(v)
}

/// A baby on the crib's changing pad (`CHANGE`): their placement as in the cot (as posed), moved to the pad beside it
/// (across the crib's middle from the cot, a little back, on the pad's top) and turned across it, about the body's
/// middle. `q` is 12 floats of scratch.
pub fn on_pad(pl: &mut Placement, q: &mut [f32], rig: &SimRig, crib: &PlacedObject) {
    let s = rig.scale;
    let my = rig.body.height * 0.5 * s;
    let mz = -lie_back(rig);
    rotate(pl.qx, pl.qy, pl.qz, pl.qw, 0.0, my, mz, q, 8);
    let x0 = pl.x + f(q[8]);
    let y0 = pl.y + f(q[9]);
    let z0 = pl.z + f(q[10]);
    // The crib's right (+x) and front (+z), as sim-core lays its slots out.
    let fr = (f64::from(crib.rot) * std::f64::consts::PI) / 2.0;
    let rx = fr.cos();
    let rz = -fr.sin();
    let across = (x0 - crib.cx) * rx + (z0 - crib.cz) * rz;
    let x = crib.cx - across * rx + CHANGE.back * fr.sin();
    let z = crib.cz - across * rz + CHANGE.back * fr.cos();
    let y = y0 + CHANGE.pad - beds().get("crib").map_or(0.56, |b| b.h);
    qmul(
        0.0,
        (CHANGE.turn / 2.0).sin(),
        0.0,
        (CHANGE.turn / 2.0).cos(),
        pl.qx,
        pl.qy,
        pl.qz,
        pl.qw,
        q,
        0,
    );
    (pl.qx, pl.qy, pl.qz, pl.qw) = (f(q[0]), f(q[1]), f(q[2]), f(q[3]));
    rotate(pl.qx, pl.qy, pl.qz, pl.qw, 0.0, my, mz, q, 8);
    pl.x = x - f(q[8]);
    pl.y = y - f(q[9]);
    pl.z = z - f(q[10]);
}

/// Where Sim row `i` (picking up or holding a baby) has the baby, as just posed: in their hands, or cradled on their
/// forearms. `t`: the posing scratch's world translations (`PoseScratch.world_t`), `c`: the cradle points (3 a row).
pub fn write_cradle(b: &HashMap<String, usize>, t: &[f32], c: &mut [f32], i: usize, rig: &SimRig) {
    // Reaching into the crib: between the hands; holding: half way along the forearms, a little forward.
    let h = smooth(rig.hold_w);
    for a in 0..3 {
        let hands = (f(t[b["hand_l"] * 3 + a]) + f(t[b["hand_r"] * 3 + a])) / 2.0;
        c[i * 3 + a] = lerp(
            hands,
            (hands + (f(t[b["lowerarm_l"] * 3 + a]) + f(t[b["lowerarm_r"] * 3 + a])) / 2.0) / 2.0,
            h,
        ) as f32;
    }
    c[i * 3] = (f(c[i * 3]) + rig.yaw.sin() * CRADLE.forward * rig.scale * h) as f32;
    c[i * 3 + 2] = (f(c[i * 3 + 2]) + rig.yaw.cos() * CRADLE.forward * rig.scale * h) as f32;
}

/// A baby in the arms of Sim row `h` (`CUDDLE`), `e` of the way (0..1) from lying in the crib (the placement as posed)
/// to cradled across their forearms, on the back with the head in the crook of the left arm, raised a little and turned
/// towards them. Moves the body's middle (half way up its back) with the hands and turns it about that. `q` is 12
/// floats of scratch.
#[allow(clippy::too_many_arguments)]
pub fn cradled(
    pl: &mut Placement,
    q: &mut [f32],
    c: &[f32],
    rig: &SimRig,
    holder: &SimRig,
    h: usize,
    e: f64,
) {
    let s = rig.scale;
    let my = rig.body.height * 0.5 * s;
    let mz = -lie_back(rig);
    // Lying in the crib: the middle.
    rotate(pl.qx, pl.qy, pl.qz, pl.qw, 0.0, my, mz, q, 8);
    let x0 = pl.x + f(q[8]);
    let y0 = pl.y + f(q[9]);
    let z0 = pl.z + f(q[10]);
    // In the arms: head towards the holder's left, along their front.
    let yaw = holder.yaw.cos().atan2(-holder.yaw.sin());
    let pitch = -std::f64::consts::FRAC_PI_2 + CRADLE.tilt;
    qmul(
        0.0,
        (yaw / 2.0).sin(),
        0.0,
        (yaw / 2.0).cos(),
        (pitch / 2.0).sin(),
        0.0,
        0.0,
        (pitch / 2.0).cos(),
        q,
        0,
    );
    qmul(
        f(q[0]),
        f(q[1]),
        f(q[2]),
        f(q[3]),
        0.0,
        (CRADLE.roll / 2.0).sin(),
        0.0,
        (CRADLE.roll / 2.0).cos(),
        q,
        4,
    );
    // Blended with the crib's (the shorter way round).
    let dot = pl.qx * f(q[4]) + pl.qy * f(q[5]) + pl.qz * f(q[6]) + pl.qw * f(q[7]);
    let sg = if dot < 0.0 { -1.0 } else { 1.0 };
    let mut qx = lerp(pl.qx, sg * f(q[4]), e);
    let mut qy = lerp(pl.qy, sg * f(q[5]), e);
    let mut qz = lerp(pl.qz, sg * f(q[6]), e);
    let mut qw = lerp(pl.qw, sg * f(q[7]), e);
    let len = (qx * qx + qy * qy + qz * qz + qw * qw).sqrt();
    let len = if len == 0.0 { 1.0 } else { len };
    qx /= len;
    qy /= len;
    qz /= len;
    qw /= len;
    // (In the hands soon after they start lifting, turned round over the whole lift; cut short, back over the rail
    // into the crib.)
    let at = smooth(clamp(e * 2.2, 0.0, 1.0));
    let x = lerp(x0, f(c[h * 3]), at);
    let y = lerp(y0, f(c[h * 3 + 1]) + CRADLE.lift * s, at)
        + (at * std::f64::consts::PI).sin() * if holder.cuddle_t < 0.0 { 0.2 } else { 0.04 };
    let z = lerp(z0, f(c[h * 3 + 2]), at);
    rotate(qx, qy, qz, qw, 0.0, my, mz, q, 8);
    pl.x = x - f(q[8]);
    pl.y = y - f(q[9]);
    pl.z = z - f(q[10]);
    pl.qx = qx;
    pl.qy = qy;
    pl.qz = qz;
    pl.qw = qw;
}

/// The grown-up's side of a cuddle (`CUDDLE`), by its weights: bent over the crib's rail with the arms reaching down
/// into it; and holding the baby cradled in the arms, looking down at them, rocking from side to side.
pub fn cuddle_pose(add: &mut Additive, b: &HashMap<String, usize>, rig: &SimRig, time: f64) {
    let r = smooth(rig.reach_w);
    let h = smooth(rig.hold_w);
    if r > 0.001 {
        // Bent over the rail (the taller, the further), the arms down into the crib, a little in.
        let lean = CUDDLE.lean
            * clamp(
                1.0 + (rig.body.height * rig.scale - CUDDLE.height) * 1.2,
                0.75,
                1.4,
            );
        add_rotation(add, b["spine_01"], 1.0, 0.0, 0.0, lean * 0.67 * r);
        add_rotation(add, b["spine_02"], 1.0, 0.0, 0.0, lean * 0.33 * r);
        add_rotation(add, b["upperarm_l"], 0.0, 0.0, 1.0, 0.1 * r);
        add_rotation(add, b["upperarm_r"], 0.0, 0.0, 1.0, -0.1 * r);
        add_rotation(
            add,
            b["upperarm_l"],
            1.0,
            0.0,
            0.0,
            -(lean + CUDDLE.arms) * r,
        );
        add_rotation(
            add,
            b["upperarm_r"],
            1.0,
            0.0,
            0.0,
            -(lean + CUDDLE.arms) * r,
        );
        add_rotation(add, b["lowerarm_l"], 1.0, 0.0, 0.0, -0.15 * r);
        add_rotation(add, b["lowerarm_r"], 1.0, 0.0, 0.0, -0.15 * r);
        add_rotation(add, b["Head"], 1.0, 0.0, 0.0, 0.2 * r);
    }
    if h > 0.001 {
        // Rocking: slowly from side to side, the shoulders turning with it.
        let sway = (time * 2.1 + rig.seed * 6.0).sin() * h;
        add_rotation(add, b["spine_01"], 0.0, 0.0, 1.0, 0.035 * sway);
        add_rotation(add, b["spine_02"], 0.0, 1.0, 0.0, 0.14 * sway);
        // Cradling: elbows bent, the forearms across the front.
        add_rotation(add, b["upperarm_l"], 0.0, 0.0, 1.0, -0.15 * h);
        add_rotation(add, b["upperarm_r"], 0.0, 0.0, 1.0, 0.15 * h);
        add_rotation(add, b["upperarm_l"], 1.0, 0.0, 0.0, -0.15 * h);
        add_rotation(add, b["upperarm_r"], 1.0, 0.0, 0.0, -0.15 * h);
        add_rotation(add, b["lowerarm_l"], 1.0, 0.0, 0.0, -h);
        add_rotation(add, b["lowerarm_r"], 1.0, 0.0, 0.0, -h);
        add_rotation(add, b["lowerarm_l"], 0.0, 1.0, 0.0, 1.1 * h);
        add_rotation(add, b["lowerarm_r"], 0.0, 1.0, 0.0, -1.1 * h);
        // Feeding from a bottle: the right forearm up off the legs, the bottle in the hand over the baby (the teat
        // towards their head, not quite at the mouth: the arms are posed, not reached with IK).
        if rig.feeding {
            add_rotation(add, b["upperarm_r"], 1.0, 0.0, 0.0, -0.35 * h);
            add_rotation(add, b["lowerarm_r"], 1.0, 0.0, 0.0, -0.4 * h);
            add_rotation(add, b["lowerarm_r"], 0.0, 1.0, 0.0, -0.5 * h);
        }
        // Looking down at the baby (the head on the left).
        add_rotation(add, b["neck_01"], 1.0, 0.0, 0.0, 0.15 * h);
        add_rotation(add, b["Head"], 1.0, 0.0, 0.0, 0.3 * h);
        add_rotation(add, b["Head"], 0.0, 1.0, 0.0, -0.2 * h);
    }
}

#[cfg(test)]
mod tests {
    use super::super::data::testing::{public_bytes, set};
    use super::super::seats::Seat;
    use super::*;
    use std::f64::consts::FRAC_PI_4;

    /// A baby on their back in the cot (half the crib, 2 m by 1), head to the crib's front, moved onto the changing
    /// pad: they lie level, as high over the pad as they lay over the mattress, head and feet within the crib, on its
    /// other half; at each of the crib's four turns.
    #[test]
    fn a_baby_moved_onto_the_changing_pad_lies_level_on_it_within_the_crib() {
        let mut s = set();
        let mesh = s.bodies.get("male").unwrap().stages["baby"].mesh.clone();
        let buf = public_bytes(&format!("assets/characters/{mesh}"));
        s.add_stage("male", "baby", &buf).expect("baby stage");
        let body = s.bodies.get("male.baby").unwrap().clone();
        let rig = SimRig::new(1, "baby".into(), body, 1.0, 1.0, 0.0, 1.0, 1.0, 0);
        let (tall, my, mz) = (rig.body.height, rig.body.height * 0.5, -lie_back(&rig));
        let bed = beds()["crib"].h;
        for rot in 0..4 {
            let fr = f64::from(rot) * std::f64::consts::FRAC_PI_2;
            let (w, d) = if rot % 2 == 0 { (2.0, 1.0) } else { (1.0, 2.0) };
            let (cx, cz) = (3.0 + w / 2.0, 5.0 + d / 2.0);
            let right = [fr.cos(), -fr.sin()];
            let crib = PlacedObject {
                def: "crib".into(),
                how: None,
                rot,
                yaw: fr,
                seat: Seat::default(),
                stand: None,
                held: None,
                lift: 0.0,
                restful: true,
                built_in: false,
                quilt: None,
                footstool: None,
                ride: None,
                cx,
                cz,
                min_x: 3.0,
                min_z: 5.0,
                max_x: 3.0 + w,
                max_z: 5.0 + d,
            };
            // on their back (a quarter turn about x), then the crib's turn
            let mut q = [0f32; 12];
            let (h, f) = (-FRAC_PI_4, fr / 2.0);
            qmul(
                0.0,
                f.sin(),
                0.0,
                f.cos(),
                h.sin(),
                0.0,
                0.0,
                h.cos(),
                &mut q,
                0,
            );
            let q0 = [0, 1, 2, 3].map(|i| f64::from(q[i]));
            rotate(q0[0], q0[1], q0[2], q0[3], 0.0, my, mz, &mut q, 8);
            let middle = [cx - 0.5 * right[0], bed + 0.1, cz - 0.5 * right[1]];
            let mut pl = Placement {
                x: middle[0] - f64::from(q[8]),
                y: middle[1] - f64::from(q[9]),
                z: middle[2] - f64::from(q[10]),
                qx: q0[0],
                qy: q0[1],
                qz: q0[2],
                qw: q0[3],
                scale: 1.0,
                head: None,
                build: None,
                eyes: None,
            };
            on_pad(&mut pl, &mut q, &rig, &crib);
            let at = |v: [f64; 3], q: &mut [f32; 12]| {
                rotate(pl.qx, pl.qy, pl.qz, pl.qw, v[0], v[1], v[2], q, 8);
                [
                    pl.x + f64::from(q[8]),
                    pl.y + f64::from(q[9]),
                    pl.z + f64::from(q[10]),
                ]
            };
            let (feet, head, mid) = (
                at([0.0; 3], &mut q),
                at([0.0, tall, 0.0], &mut q),
                at([0.0, my, mz], &mut q),
            );
            assert!(
                (head[1] - feet[1]).abs() < 1e-4,
                "rot {rot}: not level, {head:?} {feet:?}"
            );
            assert!(
                (mid[1] - (CHANGE.pad + 0.1)).abs() < 1e-4,
                "rot {rot}: {mid:?}"
            );
            for p in [feet, head] {
                assert!(
                    (3.0..=3.0 + w).contains(&p[0]) && (5.0..=5.0 + d).contains(&p[2]),
                    "rot {rot}: {p:?} off the crib"
                );
            }
            assert!(
                (mid[0] - cx) * right[0] + (mid[2] - cz) * right[1] > 0.0,
                "rot {rot}: {mid:?}"
            );
        }
    }
}
