// What every full-screen pass of the post chain binds (the `post` layout, src/pipelines.rs `Layouts`): its source,
// a clamping linear sampler, the post block (`units.rs` `PostBlock`) and a second picture (the compose's bloom; the
// source again where a pass has none). Also the one triangle over the target and the night grade, which the compose
// and the FXAA share.

struct Post {
    // x: exposure. y: contrast. z: the night grade's amount (0: none). w: 1 for the colour itself (no image
    // processing or grade: `?diag=linear`, `albedo`, `normals`), else 0.
    tone: vec4f,
    // The vignette: the view position's scale and offset; the colour and power.
    vignette1: vec4f,
    vignette2: vec4f,
    // The colour curves (neutral, positive, negative).
    curve_neutral: vec4f,
    curve_positive: vec4f,
    curve_negative: vec4f,
    // rgb: the night grade's tint.
    night_tint: vec4f,
    // The bloom: x how much of it the compose adds (0 by day: its passes are not drawn), y the threshold its first
    // downsample keeps above, z the soft knee (half the threshold).
    bloom: vec4f,
}

@group(0) @binding(0) var source: texture_2d<f32>;
@group(0) @binding(1) var smp: sampler;
@group(0) @binding(2) var<uniform> post: Post;
@group(0) @binding(3) var bloom_map: texture_2d<f32>;

struct VsOut {
    @builtin(position) clip: vec4f,
    @location(0) uv: vec2f,
}

/// One triangle over the whole target; `uv` 0..1 from the top left.
@vertex
fn vs(@builtin(vertex_index) i: u32) -> VsOut {
    let p = vec2f(f32((i << 1u) & 2u), f32(i & 2u));
    return VsOut(vec4f(p * 2.0 - 1.0, 0.0, 1.0), vec2f(p.x, 1.0 - p.y));
}

/// The moonlight grade, in display space: the dark, not warm tones lose their colour and
/// take the tint; warm pixels (lamplight) and very bright ones keep theirs.
fn night_grade(c: vec3f, amount: f32) -> vec3f {
    let l = dot(c, vec3f(0.299, 0.587, 0.114));
    let hi = max(c.r, max(c.g, c.b));
    let keep = max(smoothstep(0.02, 0.14, c.r - c.b) * smoothstep(0.08, 0.3, hi), smoothstep(0.62, 0.9, hi));
    let moon = mix(vec3f(l), c, 0.18) * post.night_tint.rgb;
    return mix(c, mix(moon, c, keep), amount);
}

/// Interleaved Gradient Noise sub-LSB dither to break 8-bit sky and gradient banding.
fn screen_dither(px: vec2f) -> f32 {
    let ign = fract(52.9829189 * fract(dot(px, vec2f(0.06711056, 0.00583715))));
    return (ign - 0.5) / 255.0;
}
