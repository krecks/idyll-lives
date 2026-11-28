// The picture after the light (RUST-PLAN.md 2.1 passes 13 and 14, H-01; today's shaders/post.ts, ported from
// Babylon.js's image processing): the scene's linear colour to the display's. In the original's order: exposure;
// the vignette (multiplied, before tone mapping); ACES (Stephen Hill's fit); to gamma space by pow(x, 1 / 2.2), not
// the sRGB curve, and clamped; contrast; the colour curves (analytic); then the night grade (today's nightGrade.ts).
// Every step always runs, driven by `Post` (`units.rs` `PostBlock`): the look changes live and nothing compiles.
//
// `compose` writes the scene-size 8-bit picture (Low: FXAA reads it, R-10); `present` is the same straight to the
// canvas, upscaling as it reads (Medium and High, if R-10's shots match). An interface-only change draws `present`
// again from the kept picture.
//@ pipeline compose passes=post vertex=none target=ldr
//@ pipeline present passes=post vertex=none target=canvas

struct Post {
    // x: exposure. y: contrast. z: the night grade's amount (0: none; where FXAA follows, the grade is its own).
    // w: 1 for the colour itself (no image processing or grade: `?diag=linear`, `albedo`, `normals`), else 0.
    tone: vec4f,
    // The vignette (Babylon's `vignetteSettings1`, `2`): the view position's scale and offset; the colour and power.
    vignette1: vec4f,
    vignette2: vec4f,
    // The colour curves (`vCameraColorCurveNeutral`, `Positive`, `Negative`).
    curve_neutral: vec4f,
    curve_positive: vec4f,
    curve_negative: vec4f,
    // rgb: the night grade's tint.
    night_tint: vec4f,
}

@group(0) @binding(0) var source: texture_2d<f32>;
@group(0) @binding(1) var smp: sampler;
@group(0) @binding(2) var<uniform> post: Post;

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

/// The moonlight grade, in display space: the dark, not warm tones lose their colour and take the tint; warm pixels
/// (lamplight) and very bright ones keep theirs.
fn night_grade(c: vec3f, amount: f32) -> vec3f {
    let l = dot(c, vec3f(0.299, 0.587, 0.114));
    let hi = max(c.r, max(c.g, c.b));
    let keep = max(smoothstep(0.02, 0.14, c.r - c.b) * smoothstep(0.08, 0.3, hi), smoothstep(0.62, 0.9, hi));
    let moon = mix(vec3f(l), c, 0.18) * post.night_tint.rgb;
    return mix(c, mix(moon, c, keep), amount);
}

struct VsOut {
    @builtin(position) clip: vec4f,
    @location(0) uv: vec2f,
}

/// One triangle over the whole target.
@vertex
fn vs(@builtin(vertex_index) i: u32) -> VsOut {
    let p = vec2f(f32((i << 1u) & 2u), f32(i & 2u));
    return VsOut(vec4f(p * 2.0 - 1.0, 0.0, 1.0), vec2f(p.x, 1.0 - p.y));
}

@fragment
fn fs(in: VsOut) -> @location(0) vec4f {
    let scene = textureSample(source, smp, in.uv).rgb;
    if (post.tone.w > 0.5) {
        return vec4f(pow(clamp(scene, vec3f(0.0), vec3f(1.0)), vec3f(1.0 / 2.2)), 1.0);
    }
    let shown = clamp(image_processing(scene, in.uv), vec3f(0.0), vec3f(1.0));
    return vec4f(night_grade(shown, post.tone.z), 1.0);
}
