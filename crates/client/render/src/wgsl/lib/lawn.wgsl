// What the lawn's blades and the ground under them share (RUST-PLAN.md 3 "Grass blades and the lawn ground"; H-05;
// today's shaders/grass.ts): the lawn's block and maps (the first eight bindings of group 3 in the `ground` and `lawn`
// layout shapes, `lawn.rs` `Maps`),
// the look's numbers, the gusts, the lawn map's read, its tone and the grade.
#include "lib/bind.wgsl"

struct Lawn {
    // x: the wind's clock (s), y: its strength (0 still), zw: the way it blows (x, z).
    wind: vec4f,
    // xyz: the eye (game space); w: how far the blades reach (the ground blends to the lawn's colour towards it).
    eye: vec4f,
    // The colour texture's corner (x0, z0) and 1 / its size (m).
    area: vec4f,
    // xy: the town's ground (m; the mask's and the lawn map's extent, 0: no town), z: from how far round it the lawn's
    // tone fades out on the ground, w: to how far.
    town: vec4f,
    // x: the preset's share of the blades (`grassShare`), y: the share of the lawn map's tone drawn (less on a thinner
    // lawn), zw: the corner (game xz) of the blades' window of patches (`grass.rs`).
    look: vec4f,
    // The pad mask's corner (x0, z0) and size (texels, a metre each; 0: no mask).
    pads: vec4f,
    // x: the stand-in ground's material row; y: its instance flags (the dig's, `cutaway.wgsl`); z: the blades'
    // window's side (patches); w: free.
    ground: vec4u,
    // Up to 16 residents pushing the blades aside: x, z, strength each, the strongest first (0: none after).
    push: array<vec4f, 16>,
}

@group(3) @binding(0) var<uniform> lawn: Lawn;
// The land's colour (sRGB) and grassiness (alpha), a texel a metre; mipped.
@group(3) @binding(1) var lawn_colour: texture_2d<f32>;
// The town's lawn mask (r) and the ground's shade round what stands on it (g), `GRASS.town_texels` a metre.
@group(3) @binding(2) var lawn_town: texture_2d<f32>;
// The lawn's map (`lawn.rs`): r tone, g dryness, b bare earth, a rough; a texel a tile, mipped.
@group(3) @binding(3) var lawn_map: texture_2d<f32>;
// The gusts' noise (64², tileable; read with `lawn_repeat`).
@group(3) @binding(4) var lawn_gust: texture_2d<f32>;
// The lots the ground leaves out on a land the town follows: a byte a metre (`pads.rs` `pad_mask`).
@group(3) @binding(5) var lawn_pads: texture_2d<f32>;
@group(3) @binding(6) var lawn_clamp: sampler;
@group(3) @binding(7) var lawn_repeat: sampler;
// (Bindings 8 and up are the includer's: the blades' lists in `grass.wgsl`, the ground's own in `ground.wgsl`.)

const LAWN_LUM: vec3f = vec3f(0.2126, 0.7152, 0.0722);

// `GRASS` (`client_scene::nature::grass`): the patch (m), blades a patch at full density, full density within (m), the
// gusts (`GRASS.gust`: span, second octave's span and weight, speed, calm, strong; the second octave turned by `turn`).
const PATCH: f32 = 2.0;
const PER_PATCH: f32 = 448.0;
const NEAR: f32 = 20.0;
const GUST_SPAN: f32 = 56.0;
const GUST_SPAN2: f32 = 19.0;
const GUST_WEIGHT2: f32 = 0.35;
const GUST_SPEED: f32 = 4.5;
const GUST_CALM: f32 = 0.3;
const GUST_STRONG: f32 = 0.75;
const GUST_COS: f32 = 0.8253356149096783;
const GUST_SIN: f32 = 0.5646424733950354;
const GROUND_ALBEDO: f32 = 0.7;

// `LAWN` (shaders/grass.ts, chosen from picture sheets 2026-11-11).
// shortcut: constants, not the look block `?tune=lawn.*` writes; move them there when `?tune=` comes to the Rust client.
const LAWN_ROOT: f32 = 0.72;
const LAWN_TIP: f32 = 1.02;
const LAWN_SATURATION: f32 = 0.85;
const LAWN_UNDER: f32 = 0.76;
const LAWN_FAR: f32 = 0.8;
const LAWN_BLEND: vec2f = vec2f(0.45, 0.85);
const LAWN_SKY: vec2f = vec2f(0.85, 0.95);
const LAWN_YELLOW: f32 = 0.4;
const LAWN_VARY: f32 = 0.04;
const LAWN_GUST: f32 = 0.08;
const GRADE_SATURATION: f32 = 0.88;
const GRADE_VALUE: f32 = 0.95;
const GRADE_MAX_RG: f32 = 0.8;
const LAWN_TONE: f32 = 0.5;
const LAWN_DRY_TINT: vec3f = vec3f(0.22, 0.05, -0.13);
const LAWN_ROUGH: vec3f = vec3f(0.78, 0.88, 0.68);
const LAWN_MOWN: f32 = 1.0;
const LAWN_EARTH: vec3f = vec3f(0.17, 0.135, 0.085);
const LAWN_EARTH_EDGE: vec2f = vec2f(0.15, 0.7);
const LAWN_EARTH_RAGGED: f32 = 0.5;
const LAWN_SOFTEN: f32 = 0.6;
const LAWN_SHADE: f32 = 1.0;
const LAWN_NIGHT: vec2f = vec2f(0.4, 0.45);

/// The gusts' noise at `uv` (tiles), level 0 (no mips; the vertex stage and branches on varyings read it).
fn gust_texel(uv: vec2f) -> f32 {
    return textureSampleLevel(lawn_gust, lawn_repeat, uv, 0.0).r;
}

/// The gust at `p` (game xz, carried back along the wind), 0..1, as `gust_at`.
fn gust(p: vec2f) -> f32 {
    let turned = vec2f(p.x * GUST_COS - p.y * GUST_SIN, p.x * GUST_SIN + p.y * GUST_COS);
    return smoothstep(GUST_CALM, GUST_STRONG, (gust_texel(p / GUST_SPAN) + gust_texel(turned / GUST_SPAN2) * GUST_WEIGHT2) / (1.0 + GUST_WEIGHT2));
}

/// Daylight, 0 by night to 1 by day.
fn daylight() -> f32 {
    return frame.sky.w;
}

/// Whether `t` (a point over the town's size) is in the town.
fn in_town(t: vec2f) -> bool {
    return all(t >= vec2f(0.0)) && all(t < vec2f(1.0));
}

/// Where the lawn's map is read for `p` (game xz), a texel a tile: level across most of a tile and over to the next in
/// a smooth step taken twice about its edge, so a mown stripe has an edge and no filter's straight lines show.
fn lawn_uv(p: vec2f) -> vec2f {
    let s = p - 0.5;
    var f = fract(s);
    f = f * f * (3.0 - 2.0 * f);
    f = f * f * (3.0 - 2.0 * f);
    return (floor(s) + f + 0.5) / max(lawn.town.xy, vec2f(1.0));
}

/// How bare the earth is (0..1) where the map's blue is `b`, at `p` (game xz): its edge ragged by the gusts' noise,
/// standing still.
fn earth_at(b: f32, p: vec2f) -> f32 {
    if (b > 0.02) {
        return smoothstep(LAWN_EARTH_EDGE.x, LAWN_EARTH_EDGE.y, b + (gust_texel(p / 9.0 + vec2f(0.13, 0.71)) - 0.45) * LAWN_EARTH_RAGGED);
    }
    return 0.0;
}

/// `c` (linear) as the lawn's map texel `m` has it, by the share `w`: its tone, how dry and how rough.
fn mapped(c: vec3f, m: vec4f, w: f32) -> vec3f {
    let tone = 1.0 + (m.r * 2.0 - 1.0) * LAWN_TONE * lawn.look.y * mix(LAWN_NIGHT.x, 1.0, daylight());
    let tint = (vec3f(1.0) + (m.g * 2.0 - 1.0) * LAWN_DRY_TINT) * mix(vec3f(1.0), LAWN_ROUGH, m.a);
    return c * mix(vec3f(1.0), tone * tint, w);
}

/// `c` (linear) as the lawn's grade has it, by the share `w`.
fn graded(c: vec3f, w: f32) -> vec3f {
    var g = c;
    g.x = min(g.x, g.y * GRADE_MAX_RG);
    g = mix(vec3f(dot(g, LAWN_LUM)), g, GRADE_SATURATION) * GRADE_VALUE;
    return mix(c, g, w);
}

/// What the shade round what stands on the ground (`shade`, the mask's second channel) leaves of the light, less by night.
fn shaded(shade: f32) -> f32 {
    return 1.0 - shade * LAWN_SHADE * mix(LAWN_NIGHT.y, 1.0, daylight());
}
