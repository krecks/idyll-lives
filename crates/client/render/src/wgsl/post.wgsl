// The picture after the light (RUST-PLAN.md 2.1 passes 13 and 14, H-01; today's shaders/post.ts): the scene's
// linear colour to the display's. In this order: exposure;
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

/// Stephen Hill's ACES fit (clean-room/spec/image-processing.md 3).
fn aces_fitted(colour: vec3f) -> vec3f {
    // X-03 clean-room stub: see clean-room/spec/image-processing.md
    return clamp(colour, vec3f(0.0), vec3f(1.0));
}

/// The display colour (gamma space) of the scene's linear `colour` at `uv` (0..1 across the picture).
fn image_processing(colour: vec3f, uv: vec2f) -> vec3f {
    // X-03 clean-room stub: see clean-room/spec/image-processing.md
    return clamp(pow(max(aces_fitted(colour * post.tone.x), vec3f(0.0)), vec3f(1.0 / 2.2)), vec3f(0.0), vec3f(1.0));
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
