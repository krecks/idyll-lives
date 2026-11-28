//! The finishes (`material.finish.*` in the base manifest, written by `cargo tex materials`) as the game draws them
//! (today's web/tests/finishes.test.ts, ported by H-04, the same cases and values):
//! - a plain one's roughness and metalness survive the vertex colour's alpha (`encode_finish`, read back as
//!   `wgsl/surface.wgsl` reads it under `MAT_FINISH_IN_ALPHA`), in a street mesh's 8 bits as in a model's floats;
//! - cloth's sheen and a lacquer's clear coat (`MaterialEntry.sheen_color`, `clearcoat`) are layers, drawn where the
//!   graphics preset has `finish_layers` and left out on Low, where those finishes are the surface under them;
//! - the shader carries the layers' reflections of the room.

use client_base::assets_types::MaterialEntry;
use client_base::quality::{GraphicsPreset, quality};
use client_render::lot::Surface;
use client_scene::geometry::encode_finish;
use serde_json::Value;

const MANIFEST: &str = include_str!("../../../../web/public/assets/manifest.json");
const SURFACE: &str = include_str!("../src/wgsl/surface.wgsl");

fn finishes() -> Vec<(String, MaterialEntry)> {
    let manifest: Value = serde_json::from_str(MANIFEST).expect("the manifest");
    let mut out: Vec<(String, MaterialEntry)> = manifest["entries"]
        .as_object()
        .expect("entries")
        .iter()
        .filter(|(k, e)| k.starts_with("material.finish.") && e["type"] == "material")
        .map(|(k, e)| (k.clone(), serde_json::from_value(e.clone()).expect(k)))
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

fn finish(name: &str) -> MaterialEntry {
    finishes()
        .into_iter()
        .find(|(k, _)| k == &format!("material.finish.{name}"))
        .unwrap_or_else(|| panic!("no finish {name}"))
        .1
}

/// The plain finish's alpha as the shader reads it back.
fn decode(alpha: f64) -> (f64, bool) {
    let metal = alpha >= 0.5;
    let roughness = ((alpha - if metal { 0.5 } else { 0.0 }) * 2.0).clamp(0.03, 1.0);
    (roughness, metal)
}

fn plain() -> Vec<(String, MaterialEntry)> {
    finishes()
        .into_iter()
        .filter(|(_, e)| e.texture.is_none() && e.alpha.unwrap_or(1.0) >= 1.0)
        .collect()
}

#[test]
fn the_manifest_has_the_plain_finishes_a_thing_can_be_made_of() {
    let names: Vec<String> = plain()
        .iter()
        .map(|(k, _)| k.replace("material.finish.", ""))
        .collect();
    for name in [
        "matte", "satin", "gloss", "metal", "chrome", "enamel", "ceramic", "plastic", "rubber",
        "brushed", "iron",
    ] {
        assert!(names.contains(&name.to_string()), "{name}");
    }
}

#[test]
fn the_shader_reads_the_alpha_as_it_is_decoded_here() {
    assert!(SURFACE.contains("s.metal = step(0.5, finish);"));
    assert!(SURFACE.contains("clamp((finish - 0.5 * step(0.5, finish)) * 2.0, 0.03, 1.0)"));
}

#[test]
fn each_ones_roughness_and_metalness_come_back_from_floats_and_from_8_bits() {
    // `encodeFinish` of each, from the TS (`bun -e`, 2026-11-28).
    let golden = [
        ("matte", 0.375),
        ("satin", 0.21),
        ("gloss", 0.06),
        ("metal", 0.66),
        ("chrome", 0.55),
        ("enamel", 0.09),
        ("ceramic", 0.05),
        ("plastic", 0.2),
        ("rubber", 0.45),
        ("brushed", 0.7),
        ("iron", 0.825),
        ("skin", 0.24),
        ("hair", 0.17),
    ];
    let plain = plain();
    assert_eq!(plain.len(), golden.len());
    for (key, e) in &plain {
        let (roughness, metallic) = (e.roughness.unwrap_or(0.8), e.metallic.unwrap_or(0.0));
        let alpha = encode_finish(roughness, metallic);
        let name = key.replace("material.finish.", "");
        let want = golden.iter().find(|g| g.0 == name).expect(key).1;
        assert_eq!(alpha, want, "{key}");
        let exact = decode(f64::from(alpha as f32));
        assert_eq!(exact.1, metallic >= 0.5, "{key}");
        assert!((exact.0 - roughness).abs() < 1e-6, "{key}");
        // (A street mesh's colours are bytes: a step of 1/255 of the alpha is 0.008 of roughness.)
        let byte = decode((alpha * 255.0).round() / 255.0);
        assert_eq!(byte.1, metallic >= 0.5, "{key}");
        assert!((byte.0 - roughness).abs() < 0.005, "{key}");
    }
}

#[test]
fn a_metal_never_reads_as_a_dielectric_in_8_bits_however_polished() {
    let mut roughness = 0.0;
    while roughness <= 1.0 {
        assert!(decode((encode_finish(roughness, 1.0) * 255.0).round() / 255.0).1);
        assert!(!decode((encode_finish(roughness, 0.0) * 255.0).round() / 255.0).1);
        roughness += 0.01;
    }
}

#[test]
fn the_manifest_sheen_on_cloth_a_clear_coat_on_lacquer_the_same_maps_as_the_finish_under_them() {
    let mut layered: Vec<String> = finishes()
        .into_iter()
        .filter(|(_, e)| e.sheen_color.is_some() || e.clearcoat.is_some())
        .map(|(k, _)| k.replace("material.finish.", ""))
        .collect();
    layered.sort();
    assert_eq!(layered, ["fabric", "lacquer", "velvet"]);
    // No download for velvet or lacquer: the fabric's and the wood's files.
    for (layer, under) in [("velvet", "fabric"), ("lacquer", "wood")] {
        let (a, b) = (finish(layer), finish(under));
        assert_eq!(a.texture, b.texture, "{layer} texture");
        assert_eq!(a.normal, b.normal, "{layer} normal");
        assert_eq!(a.arm, b.arm, "{layer} arm");
        assert_eq!(a.uv_scale, b.uv_scale, "{layer} uvScale");
        assert_eq!(a.roughness, b.roughness, "{layer} roughness");
        assert_eq!(a.metallic, b.metallic, "{layer} metallic");
        assert!(a.texture.is_some() && a.normal.is_some() && a.arm.is_some());
    }
    assert_eq!(finish("lacquer").clearcoat, Some(1.0));
    // (Velvet's sheen is the brighter: grey levels, compared as written.)
    assert!(finish("velvet").sheen_color > finish("fabric").sheen_color);
}

#[test]
fn off_on_low_on_from_medium() {
    let on = [
        GraphicsPreset::Low,
        GraphicsPreset::Medium,
        GraphicsPreset::High,
    ]
    .map(|p| quality(p).finish_layers);
    assert_eq!(on, [false, true, true]);
}

#[test]
fn where_the_preset_has_them_cloth_has_its_sheen_and_lacquer_its_coat() {
    let fabric = Surface::of(&finish("fabric"), true);
    assert!(fabric.sheen[..3].iter().all(|&c| c > 0.0));
    assert_eq!(
        fabric.sheen[3],
        finish("fabric").sheen_roughness.unwrap() as f32
    );
    let velvet = Surface::of(&finish("velvet"), true);
    assert!(velvet.sheen[0] > 0.0);
    assert!(velvet.sheen[0] > fabric.sheen[0]);
    let lacquer = Surface::of(&finish("lacquer"), true);
    assert_eq!(lacquer.coat[0], 1.0);
    // (The row holds the coat's roughness; the shader takes its gloss as 1 less it, PlayCanvas's inverted gloss.)
    assert_eq!(
        lacquer.coat[1],
        finish("lacquer").clearcoat_roughness.unwrap() as f32
    );
    assert!(SURFACE.contains("ly.coat_gloss = 1.0 - mat.coat.y"));
    assert_eq!(lacquer.sheen, [0.0; 4]);
    // The finishes without a layer are as they were: no lobe.
    for key in ["wood", "leather", "matte"] {
        let s = Surface::of(&finish(key), true);
        assert_eq!((s.sheen, s.coat), ([0.0; 4], [0.0; 2]), "{key}");
    }
    let plain = Surface::plain(1.0, 0.0);
    assert_eq!((plain.sheen, plain.coat), ([0.0; 4], [0.0; 2]));
}

#[test]
fn on_low_the_layered_finishes_are_the_surface_under_them() {
    for key in ["fabric", "velvet", "lacquer"] {
        let s = Surface::of(&finish(key), false);
        assert_eq!((s.sheen, s.coat), ([0.0; 4], [0.0; 2]), "{key}");
    }
    // Lacquer is then the wood, to the number.
    let (lacquer, wood) = (
        Surface::of(&finish("lacquer"), false),
        Surface::of(&finish("wood"), false),
    );
    assert_eq!(
        (lacquer.roughness, lacquer.metal, lacquer.uv_scale),
        (wood.roughness, wood.metal, wood.uv_scale)
    );
    assert_eq!(lacquer, wood);
}

#[test]
fn the_shader_has_the_layers_reflections_of_the_room() {
    // In a room of the lot in view (its id from 2), the sheen reflects the room all round, the coat its walls over
    // its floor, as the surface under them does; elsewhere the sky.
    assert!(SURFACE.contains("let room = here >= 2u;"));
    assert!(SURFACE.contains("select(reflected_sky(s.n, 0.0), vec3f(1.0), room)"));
    assert!(
        SURFACE
            .contains("select(reflected_sky(dir, ly.coat_gloss), vec3f(room_picture(dir)), room)")
    );
    // The layers are lit by the lights as the surface is, and the surface's own reflection is the room's there too.
    assert!(SURFACE.contains("light_layered_from(&l, &ly, s, frame.sun_dir.xyz, sun);"));
    assert!(SURFACE.contains("mirrored = room_picture(dir) * lagarde(s);"));
    assert!(SURFACE.contains("l.reflection = mirrored * room_around(l, s);"));
}
