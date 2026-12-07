// Holds code ported from Babylon.js 9.30: the PBR fog (`fogFragment.fx`).
// Copyright 2023 The Babylon.js team, Apache License 2.0; its licence and notice are in
// crates/tools/texts/Babylon.js-LICENSE and Babylon.js-NOTICE, and in a build's THIRD-PARTY-LICENSES.txt.
//
// The haze (RUST-PLAN.md 3 "Fog"; today's shaders/fog.ts, after Babylon's PBR fog): exponential-squared by the
// eye's distance, not the depth along the view (as thick at the picture's sides as in its middle), counted from
// `frame.haze.x` m out, the factor taken into linear space (the 2.2: about 2.2 times as strong near).
// Then the land's veil (H-07; today's `setLandVeil`, shared/landVeil.ts): what stands in it goes to the sky's dome
// behind it, not to the haze's one colour, so the far hills meet the sky in the sky's colour.
#include "lib/bind.wgsl"

/// The dome's colour goes from the horizon's to the zenith's over this band of a direction's height (its sine);
/// the glow round the sun is these shares of its colour at these powers of the cosine from it, from `GLOW_FROM` up
/// (shared/skyMap.ts `SKY_BAND`, `SKY_GLOW`, `GLOW_FROM`).
const SKY_BAND: vec2f = vec2f(0.02, 0.75);
const SKY_GLOW: vec4f = vec4f(0.55, 6.0, 0.6, 48.0);
const GLOW_FROM: f32 = -0.05;
/// Near its edge the veil rises to whole over `veil_fade.w` m, over its whole band from these distances from the
/// eye on (shared/landVeil.ts `VEIL_EDGE_SOFT`).
const VEIL_EDGE_SOFT: vec2f = vec2f(500.0, 1000.0);

/// The sky's dome along `d` (unit, game space), linear: the horizon's colour to the zenith's and the glow round the
/// sun, decoded twice, as the look was tuned with it (today's `domeColour`). Worked out per pixel: today's dome has it
/// at the vertices of a 32-segment sphere and between them.
fn dome_colour(d: vec3f) -> vec3f {
    let o = frame.outdoor;
    let s = max(0.0, dot(d, o.sun.xyz));
    let g = select(0.0, pow(s, SKY_GLOW.y) * SKY_GLOW.x + pow(s, SKY_GLOW.w) * SKY_GLOW.z, d.y > GLOW_FROM);
    let c = max(mix(o.low.rgb, o.high.rgb, smoothstep(SKY_BAND.x, SKY_BAND.y, d.y)) + o.glow.rgb * g, vec3f(0.0));
    return pow(pow(c, vec3f(2.2)), vec3f(2.2));
}

/// What the haze leaves of a surface at `world`: 1 at the eye, 0 far off.
fn fog_left(world: vec3f) -> f32 {
    let x = max(0.0, distance(world, frame.eye.xyz) - frame.haze.x) * frame.fog.w;
    // pow(exp(-x²), 2.2)
    return exp(-2.2 * x * x);
}

/// How much of the land's veil lies on `world`: 0 to 1, 0 without a veil (the game over its landscape). What
/// stands in it sinks by it too (H-06's veil sink: the copy scaled by `(1 - veiled)²` about its foot).
fn veiled(world: vec3f) -> f32 {
    let f = frame.outdoor.veil_fade;
    // (A uniform branch: nothing to work out without a veil, as the game nearly always is.)
    if (f.y <= 0.0 && f.w <= 0.0) {
        return 0.0;
    }
    let out = length(max(abs(world.xz - frame.outdoor.veil.xy) - frame.outdoor.veil.zw, vec2f(0.0)));
    let eye = distance(world, frame.eye.xyz);
    let over = mix(f.x, max(f.w, 1e-3), smoothstep(VEIL_EDGE_SOFT.x, VEIL_EDGE_SOFT.y, eye));
    let strength = max(f.y, step(1e-6, f.w) * smoothstep(f.x - over, f.x, out));
    return strength * smoothstep(0.0, f.x, out) * smoothstep(0.0, f.z, eye);
}

/// `colour` at `world` in the haze, then in the veil (the dome's colour behind it).
fn fogged(colour: vec3f, world: vec3f) -> vec3f {
    let hazed = mix(frame.fog.rgb, colour, fog_left(world));
    let veil = veiled(world);
    if (veil > 0.0) {
        return mix(hazed, dome_colour(normalize(world - frame.eye.xyz)), veil);
    }
    return hazed;
}

/// A fragment's colour as the scene's target takes it: linear; or, in the views that show the colour itself
/// (`?diag=linear`, `albedo`, `normals`: `frame.look.z` from 4), encoded for the screen there and then, as today's
/// client draws them straight onto the canvas: what is blended over a surface there blends in gamma space.
fn shown(colour: vec3f) -> vec3f {
    if (frame.look.z >= 4.0) {
        return pow(max(colour, vec3f(0.0)), vec3f(1.0 / 2.2));
    }
    return colour;
}
