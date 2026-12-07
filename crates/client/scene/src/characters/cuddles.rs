//! A baby in someone's arms (`CUDDLE`, `CARRY`, `CHANGE` in `actions`; `residents` `cuddles` works out who holds whom
//! and how far along they are): the grown-up's pose over the crib and holding the baby, and where the baby is placed:
//! in the hands, cradled on the forearms, or on the changing pad: a port of characters/cuddles.ts (S-03).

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
    use super::*;
    use crate::characters::data::golden::{misc, set_with_child};
    use crate::characters::pose::make_additive;

    fn rig_of(
        set: &super::super::data::CharacterSet,
        name: &str,
        yaw: f64,
        reach: f64,
        hold: f64,
        feeding: bool,
        cuddle_t: f64,
    ) -> SimRig {
        let body = set.bodies.get(name).unwrap().clone();
        let mut rig = SimRig::new(3, "x".into(), body, 1.02, 1.0, 0.0, 1.0, 1.0, 0);
        (rig.yaw, rig.reach_w, rig.hold_w, rig.feeding, rig.cuddle_t) =
            (yaw, reach, hold, feeding, cuddle_t);
        rig
    }

    /// A cuddle's pose, the cradle's points, a baby carried (`cradled`) and laid on the pad (`on_pad`) against the TS's
    /// (tests/golden/make_misc.ts `cuddles`).
    #[test]
    fn cuddles_equal_the_ts() {
        let set = set_with_child();
        let g = &misc()["cuddles"];
        let nb = set.bones.len();
        // The holder: a grown-up, reaching and holding, feeding; the baby: the child body stands in for it.
        let mut holder = rig_of(&set, "male", 0.8, 0.7, 0.9, true, 0.5);
        holder.seed = 0.2;
        let baby = rig_of(&set, "male.child", 0.1, 0.0, 0.0, false, -1.0);
        let mut add = make_additive(nb);
        cuddle_pose(&mut add, &set.bone, &holder, 1.3);
        for (i, w) in g["add"].as_array().unwrap().iter().enumerate() {
            assert!(
                (f64::from(add.q[i]) - w.as_f64().unwrap()).abs() < 1e-6,
                "add {i}"
            );
        }
        let t: Vec<f32> = (0..nb * 3).map(|k| (k as f32 * 0.37).sin()).collect();
        let mut c = vec![0f32; 6];
        write_cradle(&set.bone, &t, &mut c, 1, &holder);
        for (i, w) in g["cradle"].as_array().unwrap().iter().enumerate() {
            assert!(
                (f64::from(c[i]) - w.as_f64().unwrap()).abs() < 1e-6,
                "cradle {i}"
            );
        }
        let mut q = [0f32; 12];
        let mut pl = Placement {
            x: 1.0,
            y: 0.5,
            z: -2.0,
            qx: 0.0,
            qy: 0.3f64.sin(),
            qz: 0.0,
            qw: 0.3f64.cos(),
            scale: 1.0,
            head: None,
            build: None,
            eyes: None,
        };
        cradled(&mut pl, &mut q, &c, &baby, &holder, 1, 0.6);
        for (i, v) in [pl.x, pl.y, pl.z, pl.qx, pl.qy, pl.qz, pl.qw]
            .iter()
            .enumerate()
        {
            assert!(
                (v - g["cradled"][i].as_f64().unwrap()).abs() < 1e-6,
                "cradled {i}: {v}"
            );
        }
        let crib = PlacedObject {
            def: "crib".into(),
            how: None,
            rot: 1,
            yaw: 0.0,
            seat: Default::default(),
            stand: None,
            held: None,
            lift: 0.0,
            restful: true,
            built_in: false,
            quilt: None,
            footstool: None,
            ride: None,
            cx: 2.0,
            cz: 3.0,
            min_x: 0.0,
            min_z: 0.0,
            max_x: 0.0,
            max_z: 0.0,
        };
        let mut pl = Placement {
            x: 1.0,
            y: 0.5,
            z: -2.0,
            qx: 0.0,
            qy: 0.3f64.sin(),
            qz: 0.0,
            qw: 0.3f64.cos(),
            scale: 1.0,
            head: None,
            build: None,
            eyes: None,
        };
        on_pad(&mut pl, &mut q, &baby, &crib);
        for (i, v) in [pl.x, pl.y, pl.z, pl.qx, pl.qy, pl.qz, pl.qw]
            .iter()
            .enumerate()
        {
            assert!(
                (v - g["pad"][i].as_f64().unwrap()).abs() < 1e-6,
                "pad {i}: {v}"
            );
        }
    }
}
