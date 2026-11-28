//! A resident's own face: the identity channels (`id.<name>` morphs after the expressions') at the weights of its
//! look (`Appearance.face`; a look without one gets a face from the resident's id, so nobody shares one): a port of
//! characters/identity.ts (S-03).
//!
//! The weights are static: `write_identity` puts them once, when the resident is built, into the row's identity
//! texels, which the vertex shader's morph loop reads after the expression's. The eyeballs turn on bones, so what the
//! face moves or sizes of them comes back as the bones' offsets (`pose::Placement.eyes`).

use super::data::{BodyData, MorphSet};
use crate::char_layout::IDENTITY_PAIRS;
use client_base::household_types::{Appearance, FACE_CHANNELS};
use client_base::js::imul;
use client_base::noise::mulberry32;
use std::collections::HashMap;

/// The seed stream of faces: their own, so looks made from a seed before faces existed stay as they were.
const FACE_SEED: i32 = 0x2f6b3a95;
/// The spread of `random_face` (its sum of three is +-1.5, 0.5 standard deviations wide).
const FACE_SPREAD: f64 = 0.72;

fn face_value(v: f64) -> f64 {
    (v.max(-1.0).min(1.0) * 100.0 + 0.5).floor() / 100.0
}

/// A face drawn from `rand`: each channel about the shared face's (roughly normal, most within +-0.6, none past 1).
pub fn random_face(rand: &mut dyn FnMut() -> f64) -> HashMap<String, f64> {
    FACE_CHANNELS
        .iter()
        .map(|c| {
            (
                c.name().to_string(),
                face_value((rand() + rand() + rand() - 1.5) * FACE_SPREAD),
            )
        })
        .collect()
}

/// The face of a resident whose look has none (older saves): always the same for an id, and nobody else's.
pub fn face_from_id(id: i32) -> HashMap<String, f64> {
    let mut rng = mulberry32(f64::from(
        imul(id.wrapping_add(1), 0x9e3779b1u32 as i32) ^ FACE_SEED,
    ));
    random_face(&mut || rng.next())
}

/// The face of a look: its own, or one made from `id`.
pub fn face_of(appearance: Option<&Appearance>, id: i32) -> HashMap<String, f64> {
    match appearance.and_then(|a| a.face.as_ref()) {
        Some(f) => f.entries().map(|(k, v)| (k.to_string(), *v)).collect(),
        None => face_from_id(id),
    }
}

/// Writes `face` on `body` as (channel, weight) pairs at `out[o..]` (`IDENTITY_PAIRS * 2` floats; the weights scaled
/// as far as the body's life stage takes them, `BodyData.face_scale`), and the eyeballs' share into `eyes` (4: the
/// right eye's centre x, y, z in metres, the left's x mirrored, and how much larger they are, of 1).
pub fn write_identity(
    morphs: &MorphSet,
    body: &BodyData,
    face: &HashMap<String, f64>,
    out: &mut [f32],
    o: usize,
    eyes: &mut [f32; 4],
) {
    let first = morphs.expressions;
    let moved = morphs.eyes.get(&body.family);
    eyes.fill(0.0);
    for k in 0..IDENTITY_PAIRS {
        let name = morphs.channels.get(first + k);
        let v = name.and_then(|n| face.get(&n[3..])).copied().unwrap_or(0.0);
        let w = (if v.is_finite() { v } else { 0.0 }).max(-1.0).min(1.0) * body.face_scale;
        out[o + k * 2] = if name.is_some() {
            (first + k) as f32
        } else {
            0.0
        };
        out[o + k * 2 + 1] = w as f32;
        if let Some(moved) = moved
            && w != 0.0
        {
            for c in 0..4 {
                eyes[c] = (f64::from(eyes[c]) + f64::from(moved[k * 4 + c]) * w) as f32;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::characters::data::golden::{misc, set_with_child};

    /// `faceOf` (a face from an id) and `writeIdentity` against the TS's (tests/golden/make_misc.ts).
    #[test]
    fn identity_equals_the_ts() {
        let set = set_with_child();
        let morphs = set.morphs.as_ref().unwrap();
        for g in misc()["identity"].as_array().unwrap() {
            let id = g["id"].as_i64().unwrap() as i32;
            let bn = g["body"].as_str().unwrap();
            let face = face_of(None, id);
            for (k, v) in g["face"].as_object().unwrap() {
                assert_eq!(face[k], v.as_f64().unwrap(), "face {id} {k}");
            }
            assert_eq!(face.len(), g["face"].as_object().unwrap().len());
            let mut out = vec![0f32; IDENTITY_PAIRS * 2];
            let mut eyes = [0f32; 4];
            write_identity(
                morphs,
                set.bodies.get(bn).unwrap(),
                &face,
                &mut out,
                0,
                &mut eyes,
            );
            for (i, w) in g["out"].as_array().unwrap().iter().enumerate() {
                let w = w.as_f64().unwrap();
                assert!((f64::from(out[i]) - w).abs() <= 1e-6, "{id} {bn} out[{i}]");
            }
            for (i, w) in g["eyes"].as_array().unwrap().iter().enumerate() {
                let w = w.as_f64().unwrap();
                assert!(
                    (f64::from(eyes[i]) - w).abs() <= 1e-6,
                    "{id} {bn} eyes[{i}]"
                );
            }
        }
    }
}
