// Holds code ported from Babylon.js 9.30: the image processing (`imageProcessingFunctions.fx`: `ACESFitted`,
// the vignette, contrast and colour curves).
// Copyright 2023 The Babylon.js team, Apache License 2.0; its licence and notice are in
// crates/tools/texts/Babylon.js-LICENSE and Babylon.js-NOTICE, and in a build's THIRD-PARTY-LICENSES.txt.
//
// The picture after the light (RUST-PLAN.md 2.1 passes 13 and 14, H-01; today's shaders/post.ts, ported from
// Babylon.js's image processing): the scene's linear colour to the display's. In the original's order: exposure;
// the vignette (multiplied, before tone mapping); ACES (Stephen Hill's fit); to gamma space by pow(x, 1 / 2.2), not
// the sRGB curve, and clamped; contrast; the colour curves (analytic); then the night grade (today's nightGrade.ts).
// Every step always runs, driven by `Post` (`units.rs` `PostBlock`): the look changes live and nothing compiles.
//
// `compose` writes the scene-size 8-bit picture (Low: FXAA reads it, R-10); `present` is the same straight to the
// canvas, upscaling as it reads (Medium and High, if R-10's shots match). An interface-only change draws `present`
// again from the kept picture.
//@ pipeline compose passes=post vertex=none target=ldr defines=TO_FXAA
//@ pipeline present passes=post vertex=none target=canvas

#include "post/block.wgsl"

const ACES_IN = mat3x3f(vec3f(0.59719, 0.07600, 0.02840), vec3f(0.35458, 0.90834, 0.13383), vec3f(0.04823, 0.01566, 0.83777));
const ACES_OUT = mat3x3f(vec3f(1.60475, -0.10208, -0.00327), vec3f(-0.53108, 1.10813, -0.07276), vec3f(-0.07367, -0.00605, 1.07602));

/// `ACESFitted`: input matrix, the RRT and ODT fit, output matrix, clamped.
fn aces_fitted(colour: vec3f) -> vec3f {
    let v = ACES_IN * colour;
    let a = v * (v + 0.0245786) - 0.000090537;
    let b = v * (0.983729 * v + 0.4329510) + 0.238081;
    return clamp(ACES_OUT * (a / b), vec3f(0.0), vec3f(1.0));
}

/// The display colour (gamma space) of the scene's linear `colour` at `uv` (0..1 across the picture).
fn image_processing(colour: vec3f, uv: vec2f) -> vec3f {
    var rgb = colour * post.tone.x;
    let at = vec3f((uv * 2.0 - 1.0) * post.vignette1.xy + post.vignette1.zw, 1.0);
    rgb *= mix(post.vignette2.rgb, vec3f(1.0), pow(dot(at, at), post.vignette2.w));
    rgb = aces_fitted(rgb);
    rgb = clamp(pow(rgb, vec3f(1.0 / 2.2)), vec3f(0.0), vec3f(1.0));
    if (post.tone.y < 1.0) {
        rgb = mix(vec3f(0.5), rgb, post.tone.y);
    } else {
        rgb = mix(rgb, rgb * rgb * (3.0 - 2.0 * rgb), post.tone.y - 1.0);
    }
    rgb = max(rgb, vec3f(0.0));
    let luma = clamp(dot(rgb, vec3f(0.2126, 0.7152, 0.0722)), 0.0, 1.0);
    let bend = clamp(vec2f(luma * 3.0 - 1.5, luma * -3.0 + 1.5), vec2f(0.0), vec2f(1.0));
    let curve = post.curve_neutral + bend.x * post.curve_positive - bend.y * post.curve_negative;
    return mix(vec3f(luma), rgb * curve.rgb, curve.a);
}

@fragment
fn fs(in: VsOut) -> @location(0) vec4f {
    let scene = textureSample(source, smp, in.uv).rgb;
    if (post.tone.w > 0.5) {
        // (The colour itself: the scene drew it encoded for the screen, `fog.wgsl` `shown`.)
        return vec4f(clamp(scene, vec3f(0.0), vec3f(1.0)), 1.0);
    }
    // The bloom (R-10) is added before the image processing, as PlayCanvas's compose adds it (0 by day).
    let bloomed = max(scene + textureSampleLevel(bloom_map, smp, in.uv, 0.0).rgb * post.bloom.x, vec3f(0.0));
    let shown = clamp(image_processing(bloomed, in.uv), vec3f(0.0), vec3f(1.0));
#if TO_FXAA
    // (The grade is the FXAA's, at its end.)
    return vec4f(shown, 1.0);
#else
    return vec4f(night_grade(shown, post.tone.z), 1.0);
#endif
}
