// The haze (RUST-PLAN.md 3 "Fog"; today's shaders/fog.ts, after Babylon's PBR fog): exponential-squared by the
// eye's distance, not the depth along the view (as thick at the picture's sides as in its middle), counted from
// `frame.haze.x` m out, the factor taken into linear space (the 2.2: about 2.2 times as strong near).
// (The land's veil and the sky's colour behind it are H-07's.)
#include "lib/bind.wgsl"

/// What the haze leaves of a surface at `world`: 1 at the eye, 0 far off.
fn fog_left(world: vec3f) -> f32 {
    let x = max(0.0, distance(world, frame.eye.xyz) - frame.haze.x) * frame.fog.w;
    // pow(exp(-x²), 2.2)
    return exp(-2.2 * x * x);
}

fn fogged(colour: vec3f, world: vec3f) -> vec3f {
    return mix(frame.fog.rgb, colour, fog_left(world));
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
