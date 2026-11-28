//! A body measured in its clips, once as it loads (`residents`): where the seated clips put the hips, where the legs
//! are in the clips whose feet are placed, the lying pose a quilt is draped over, and the heights clothes are cut at.
//! Skinned on the CPU with the residents' own posing (`pose`), engine-neutral: a port of characters/measure.ts (S-03).

use super::data::{BodyData, CharacterSet};
use super::outfit::OutfitFit;
use super::pose::{Additive, Placement, PoseScratch, reset_additive, sample_clip, skin};
use super::rig::bind_y;
use super::seat_fit::LegSide;
use super::seats::{LIE_BACK, LIE_CENTRE, LegFit, SeatFit, leg_clips};
use std::collections::HashMap;

/// The residents' posing scratch a measurement poses a body with (`Characters`' own; the poses it leaves there are its).
pub struct PoseKit<'a> {
    pub set: &'a CharacterSet,
    pub q_a: Vec<f32>,
    pub p_a: [f32; 3],
    pub add: Additive,
    pub scratch: PoseScratch,
}

impl<'a> PoseKit<'a> {
    pub fn new(set: &'a CharacterSet) -> PoseKit<'a> {
        let nb = set.bones.len();
        PoseKit {
            set,
            q_a: vec![0.0; nb * 4],
            p_a: [0.0; 3],
            add: super::pose::make_additive(nb),
            scratch: PoseScratch::new(nb),
        }
    }
}

/// A base body's heights for the towel, swimwear and an open jacket's shirt (`OutfitFit`), from its joints at rest.
pub fn outfit_fit(set: &CharacterSet, base: &BodyData) -> OutfitFit {
    let y = |bone: &str| bind_y(&base.inverse_bind, set.bone[bone]);
    OutfitFit {
        chest: (y("spine_03") + y("upperarm_l")) / 2.0,
        hip: y("thigh_l"),
        knee: y("calf_l"),
        neck: y("neck_01") - 0.01,
    }
}

/// The lying pose of a body.
pub struct Lying {
    pub positions: Vec<f32>,
    pub chest_z: f64,
    pub feet_z: f64,
    pub neck_z: f64,
}

fn at_rest(scale: f64) -> Placement<'static> {
    Placement {
        x: 0.0,
        y: 0.0,
        z: 0.0,
        qx: 0.0,
        qy: 0.0,
        qz: 0.0,
        qw: 1.0,
        scale,
        head: None,
        build: None,
        eyes: None,
    }
}

/// The lying pose of a body (scale 1, slot frame: x across, y above the mattress, z towards the feet), skinned on the
/// CPU once for the blanket: the `lie` clip sleeping Sims play (or `clip`: `lieCurl`, curled up on a sofa). Also
/// returns the chest line, the toes' z and the neck's.
pub fn lying_pose(kit: &mut PoseKit, body: &BodyData, clip: &str) -> Lying {
    let set = kit.set;
    let b = &set.bone;
    let nb = set.bones.len();
    let mut mats = vec![0f32; nb * 16];
    let mut head = [0f32; 3];
    let c = set
        .clips
        .get(clip)
        .or_else(|| set.clips.get("lie"))
        .or_else(|| set.clips.get("idle"))
        .expect("a lying clip");
    sample_clip(set, c, 0.0, &mut kit.q_a, &mut kit.p_a);
    reset_additive(&mut kit.add);
    let sp = (-std::f64::consts::FRAC_PI_4).sin();
    let cp = (-std::f64::consts::FRAC_PI_4).cos();
    // (As `lie_back`: a smaller body than its family's base body lies lower.)
    let family = set
        .bodies
        .get(&body.family)
        .map_or(body.height, |f| f.height);
    let place = Placement {
        x: 0.0,
        y: LIE_BACK * (body.height / family),
        z: LIE_CENTRE,
        qx: sp,
        qy: 0.0,
        qz: 0.0,
        qw: cp,
        scale: 1.0,
        head: None,
        build: None,
        eyes: None,
    };
    skin(
        set,
        body,
        &kit.q_a,
        &kit.p_a,
        &kit.add,
        &place,
        &mut kit.scratch,
        &mut mats,
        0,
        &mut head,
        false,
    );
    let wt = &kit.scratch.world_t;
    let chest_z =
        f64::from(wt[b["upperarm_l"] * 3 + 2]).max(f64::from(wt[b["upperarm_r"] * 3 + 2])) + 0.07;
    let neck_z = f64::from(wt[b["neck_01"] * 3 + 2]);
    reset_additive(&mut kit.add);
    // The body plus the clothes that stand off it most (skirts, boots).
    let mut names: Vec<String> = body.body_chunks.keys().cloned().collect();
    names.push("bottom.skirt".into());
    names.push("shoes.boots".into());
    let parts: Vec<_> = names.iter().filter_map(|k| body.parts.get(k)).collect();
    let total: usize = parts.iter().map(|p| p.positions.len() / 3).sum();
    let mut out = vec![0f32; total * 3];
    let mut feet_z = f64::NEG_INFINITY;
    let mut base = 0;
    for (pi, part) in parts.iter().enumerate() {
        let n = part.positions.len() / 3;
        for v in 0..n {
            let (px, py, pz) = (
                f64::from(part.positions[v * 3]),
                f64::from(part.positions[v * 3 + 1]),
                f64::from(part.positions[v * 3 + 2]),
            );
            let (mut x, mut y, mut z) = (0.0, 0.0, 0.0);
            for k in 0..4 {
                let w = f64::from(part.weights[v * 4 + k]);
                if w <= 0.0 {
                    continue;
                }
                let m = part.joints[v * 4 + k] as usize * 16;
                let g = |i: usize| f64::from(mats[m + i]);
                x += w * (g(0) * px + g(4) * py + g(8) * pz + g(12));
                y += w * (g(1) * px + g(5) * py + g(9) * pz + g(13));
                z += w * (g(2) * px + g(6) * py + g(10) * pz + g(14));
            }
            out[(base + v) * 3] = x as f32;
            out[(base + v) * 3 + 1] = y as f32;
            out[(base + v) * 3 + 2] = z as f32;
            if pi == 0 && z > feet_z {
                feet_z = z;
            }
        }
        base += n;
    }
    Lying {
        positions: out,
        chest_z,
        feet_z,
        neck_z,
    }
}

/// Where each leg is in the clips whose feet are placed (`leg_clips`), at their start (body space, scale 1).
pub fn measure_legs(kit: &mut PoseKit, body: &BodyData) -> HashMap<String, LegFit> {
    let set = kit.set;
    let b = &set.bone;
    let mut tmp = vec![0f32; set.bones.len() * 16];
    let mut head = [0f32; 3];
    let mut fits = HashMap::new();
    // The ankles' height standing (the idle's first frame), for feet on the floor.
    sample_clip(
        set,
        set.clips.get("idle").unwrap(),
        0.0,
        &mut kit.q_a,
        &mut kit.p_a,
    );
    reset_additive(&mut kit.add);
    skin(
        set,
        body,
        &kit.q_a,
        &kit.p_a,
        &kit.add,
        &at_rest(1.0),
        &mut kit.scratch,
        &mut tmp,
        0,
        &mut head,
        false,
    );
    let ankle = f64::from(kit.scratch.world_t[b["foot_l"] * 3 + 1]);
    for key in leg_clips() {
        let Some(clip) = set.clips.get(&key) else {
            continue;
        };
        sample_clip(set, clip, 0.0, &mut kit.q_a, &mut kit.p_a);
        reset_additive(&mut kit.add);
        skin(
            set,
            body,
            &kit.q_a,
            &kit.p_a,
            &kit.add,
            &at_rest(1.0),
            &mut kit.scratch,
            &mut tmp,
            0,
            &mut head,
            false,
        );
        let t = &kit.scratch.world_t;
        let side = |thigh: usize, calf: usize, foot: usize| -> LegSide {
            let g = |i: usize| f64::from(t[i]);
            let (hy, hz, ky, kz, ay, az) = (
                g(thigh * 3 + 1),
                g(thigh * 3 + 2),
                g(calf * 3 + 1),
                g(calf * 3 + 2),
                g(foot * 3 + 1),
                g(foot * 3 + 2),
            );
            LegSide {
                hy,
                hz,
                l1: (ky - hy).hypot(kz - hz),
                l2: (ay - ky).hypot(az - kz),
                t0: (kz - hz).atan2(hy - ky),
                c0: (az - kz).atan2(ky - ay),
            }
        };
        let g = |i: usize| f64::from(t[i]);
        fits.insert(
            key,
            LegFit {
                l: side(b["thigh_l"], b["calf_l"], b["foot_l"]),
                r: side(b["thigh_r"], b["calf_r"], b["foot_r"]),
                spine: [g(b["spine_01"] * 3 + 1), g(b["spine_01"] * 3 + 2)],
                head: [g(b["Head"] * 3 + 1), g(b["Head"] * 3 + 2)],
                ankle,
            },
        );
    }
    fits
}

/// Pelvis height / forward offset of the seated and lying poses (body space, scale 1): `sit`'s, or `key`'s (`sitFloor`).
pub fn measure_sit(kit: &mut PoseKit, body: &BodyData, key: &str) -> SeatFit {
    let set = kit.set;
    let mut tmp = vec![0f32; set.bones.len() * 16];
    let mut head = [0f32; 3];
    sample_clip(
        set,
        set.clips.get(key).unwrap(),
        0.0,
        &mut kit.q_a,
        &mut kit.p_a,
    );
    reset_additive(&mut kit.add);
    skin(
        set,
        body,
        &kit.q_a,
        &kit.p_a,
        &kit.add,
        &at_rest(1.0),
        &mut kit.scratch,
        &mut tmp,
        0,
        &mut head,
        false,
    );
    let p = set.bone["pelvis"] * 3;
    let (y, z) = (
        f64::from(kit.scratch.world_t[p + 1]),
        f64::from(kit.scratch.world_t[p + 2]),
    );
    // The pelvis joint rests `seatDrop` above the seat surface (sets without it: ~11 cm).
    SeatFit {
        y: y - body.seat_drop.unwrap_or(0.11),
        z,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::characters::blanket::{DROP, STRETCH, quilt_geometry, quilt_tint};
    use crate::characters::data::golden::{misc, set_with_child};

    fn near(what: &str, got: f64, want: &serde_json::Value, tol: f64) {
        let w = want.as_f64().unwrap_or_else(|| panic!("{what}: {want}"));
        assert!(
            (got - w).abs() <= tol * (1.0 + w.abs()),
            "{what}: {got} against {w}"
        );
    }

    /// `outfitFit`, `lyingPose`, `measureLegs`, `measureSit` and the quilt draped on the lying pose against the TS's
    /// (tests/golden/make_misc.ts `measure`).
    #[test]
    fn measures_equal_the_ts() {
        let set = set_with_child();
        let g = &misc()["measure"];
        let mut kit = PoseKit::new(&set);
        for (i, bn) in ["male", "female", "male.child"].iter().enumerate() {
            let body = set.bodies.get(bn).unwrap().clone();
            let want = &g[i];
            let base = set.bodies.get(&body.family).unwrap().clone();
            let fit = outfit_fit(&set, &base);
            for (k, v) in [
                ("chest", fit.chest),
                ("hip", fit.hip),
                ("knee", fit.knee),
                ("neck", fit.neck),
            ] {
                near(&format!("{bn} fit {k}"), v, &want["fit"][k], 1e-9);
            }
            for (n, clip) in ["lie", "lieCurl"].iter().enumerate() {
                let l = lying_pose(&mut kit, &body, clip);
                let w = &want["lying"][n];
                near(
                    &format!("{bn} {clip} chestZ"),
                    l.chest_z,
                    &w["chestZ"],
                    1e-6,
                );
                near(&format!("{bn} {clip} feetZ"), l.feet_z, &w["feetZ"], 1e-6);
                near(&format!("{bn} {clip} neckZ"), l.neck_z, &w["neckZ"], 1e-6);
                assert_eq!(l.positions.len() as u64, w["count"].as_u64().unwrap());
                for (k, v) in w["sample"].as_array().unwrap().iter().enumerate() {
                    near(
                        &format!("{bn} {clip} position {k}"),
                        f64::from(l.positions[k * w["step"].as_u64().unwrap() as usize]),
                        v,
                        1e-5,
                    );
                }
                let q = quilt_geometry(
                    &l.positions,
                    l.chest_z,
                    l.feet_z,
                    if n == 0 { STRETCH } else { 0.1 },
                    if n == 0 { DROP } else { 0.2 },
                    n == 0,
                );
                let wq = &w["quilt"];
                near("footZ", q.foot_z, &wq["footZ"], 1e-6);
                near("toeZ", q.toe_z, &wq["toeZ"], 1e-6);
                near("topZ", q.top_z, &wq["topZ"], 1e-6);
                assert_eq!(
                    (q.positions.len() as u64, q.indices.len() as u64),
                    (
                        wq["positions"].as_u64().unwrap(),
                        wq["indices"].as_u64().unwrap()
                    )
                );
                for (k, v) in wq["psample"].as_array().unwrap().iter().enumerate() {
                    near(
                        &format!("{bn} {clip} quilt position {k}"),
                        f64::from(q.positions[k * wq["pstep"].as_u64().unwrap() as usize]),
                        v,
                        1e-5,
                    );
                }
                for (k, v) in wq["usample"].as_array().unwrap().iter().enumerate() {
                    near(
                        &format!("{bn} {clip} quilt uv {k}"),
                        f64::from(q.uvs[k * wq["ustep"].as_u64().unwrap() as usize]),
                        v,
                        1e-5,
                    );
                }
                let isum: u64 = q.indices.iter().map(|v| u64::from(*v)).sum();
                assert_eq!(
                    isum,
                    wq["isum"].as_u64().unwrap(),
                    "{bn} {clip} quilt indices"
                );
            }
            let legs = measure_legs(&mut kit, &body);
            for (key, w) in want["legs"].as_object().unwrap() {
                let l = legs.get(key).unwrap_or_else(|| panic!("{key}"));
                near(&format!("{bn} {key} ankle"), l.ankle, &w["ankle"], 1e-6);
                for (side, s) in [("l", &l.l), ("r", &l.r)] {
                    for (k, v) in [
                        ("hy", s.hy),
                        ("hz", s.hz),
                        ("l1", s.l1),
                        ("l2", s.l2),
                        ("t0", s.t0),
                        ("c0", s.c0),
                    ] {
                        near(&format!("{bn} {key} {side}.{k}"), v, &w[side][k], 1e-6);
                    }
                }
                near("spine y", l.spine[0], &w["spine"][0], 1e-6);
                near("head z", l.head[1], &w["head"][1], 1e-6);
            }
            assert_eq!(legs.len(), want["legs"].as_object().unwrap().len());
            for (key, w) in want["sit"].as_object().unwrap() {
                let s = measure_sit(&mut kit, &body, key);
                near(&format!("{bn} sit {key} y"), s.y, &w["y"], 1e-6);
                near(&format!("{bn} sit {key} z"), s.z, &w["z"], 1e-6);
            }
        }
        let mut tint = [0f32; 3];
        quilt_tint("#E7E0D4", &mut tint, 0);
        for k in 0..3 {
            near("tint", f64::from(tint[k]), &g[5]["tint"][k], 1e-6);
        }
    }
}
