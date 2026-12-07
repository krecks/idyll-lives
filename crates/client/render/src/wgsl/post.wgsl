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

/// Stephen Hill's ACES fit ("ACESFitted", BakingLab, MIT): the input matrix, the RRT+ODT curve fit, the output
/// matrix, clamped.
fn aces_fitted(colour: vec3f) -> vec3f {
    let i = vec3f(
        dot(vec3f(0.59719, 0.35458, 0.04823), colour),
        dot(vec3f(0.07600, 0.90834, 0.01566), colour),
        dot(vec3f(0.02840, 0.13383, 0.83777), colour),
    );
    let f = (i * (i + 0.0245786) - 0.000090537) / (i * (0.983729 * i + 0.4329510) + 0.238081);
    let o = vec3f(
        dot(vec3f(1.60475, -0.53108, -0.07367), f),
        dot(vec3f(-0.10208, 1.10813, -0.00605), f),
        dot(vec3f(-0.00327, -0.07276, 1.07602), f),
    );
    return clamp(o, vec3f(0.0), vec3f(1.0));
}

/// The display colour (gamma space) of the scene's linear `colour` at `uv` (0..1 across the picture).
fn image_processing(colour: vec3f, uv: vec2f) -> vec3f {
    // Exposure, then a cos^4-law vignette: `p` is the pixel's place on a virtual pinhole camera's image plane.
    let p = (uv * 2.0 - 1.0) * post.vignette1.xy + post.vignette1.zw;
    let k = pow(dot(p, p) + 1.0, post.vignette2.w);
    var c = colour * post.tone.x * mix(post.vignette2.rgb, vec3f(1.0), k);
    c = clamp(pow(aces_fitted(c), vec3f(1.0 / 2.2)), vec3f(0.0), vec3f(1.0));
    // Contrast: below 1 towards mid grey, above 1 towards the smoothstep S-curve.
    let contrast = post.tone.y;
    if (contrast < 1.0) {
        c = mix(vec3f(0.5), c, contrast);
    } else {
        c = mix(c, c * c * (3.0 - 2.0 * c), contrast - 1.0);
    }
    c = max(c, vec3f(0.0));
    // The colour curves: highlights above luma 1/2, shadows below, blended over a third of the range.
    let luma = clamp(dot(c, vec3f(0.2126, 0.7152, 0.0722)), 0.0, 1.0);
    let high = clamp((luma - 0.5) * 3.0, 0.0, 1.0);
    let shadow = clamp((0.5 - luma) * 3.0, 0.0, 1.0);
    let curve = post.curve_neutral + high * post.curve_positive - shadow * post.curve_negative;
    return mix(vec3f(luma), c * curve.rgb, curve.a);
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
