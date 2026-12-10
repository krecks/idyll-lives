// The landscape's water: the sea's sheet and a height field's ponds, lit as the game's surfaces are (`lit.wgsl`, the
// soft look, the haze), out of doors (no room's light, no lamps), see-through.
//
// The surface is rippled by a small tiling texture (`ripples`, made by `water.rs` `ripple_texels`), read two ways and
// blended by how fast the water runs (the flow map, `flow`, a texel a sample of the land):
//
// - Still water (lakes, the sea, a river's slack edges): two layers of ripples at different sizes drifting slowly two
//   ways (the second still with Reduce motion: `water_clock.y`).
// - Running water: the ripples carried along the flow, the flow map's usual two phases half a cycle apart, each
//   weighted out as it starts again, so the pattern never stretches away.
//
// The slope tilts the normal (the sky's reflection breaks up in it); a ripple's crest is a little lighter than its
// trough. The foam is where the flow map has it (the rapids), in streaks drawn out along the flow (its noise read three
// times back up the way it runs); it lightens the water, makes it opaque and rough. The sun's own highlight is held to
// a glint (`SUN_GLINT`, at most `SUN_MOST`; the sky's reflection as it is). Eleven reads a pixel, every one outside any
// branch (implicit derivatives want uniform control flow). The look's numbers are constants: `?tune=water` is not read
// (a live tune needs them in a uniform block). Over a basement in view it is dug away whole. Its depth written (with
// `depth=test` the sheet drew nothing from the lot's bundles, not chased).
//@ pipeline water passes=main blend=alpha depth=write layout=outdoor
#include "lib/vertex.wgsl"
#include "lit.wgsl"
#include "lib/outdoor.wgsl"
#include "cutaway.wgsl"

/// The water's base colour (#2F6F86, decoded), shallow-water tint and opacity, its gloss (1 - its roughness 0.12).
const COLOUR: vec3f = vec3f(0.024223, 0.160444, 0.242796);
const SHALLOW_COLOUR: vec3f = vec3f(0.10, 0.38, 0.42);
const OPACITY: f32 = 0.9;
const GLOSS: f32 = 0.88;
/// The two still layers' sizes (m a repeat) and drift (m/s along x, z), and how far their ripples tilt the water.
const STILL: f32 = 5.3;
const STILL_SMALL: f32 = 2.1;
const DRIFT: vec2f = vec2f(0.05, 0.022);
const DRIFT_SMALL: vec2f = vec2f(-0.031, 0.043);
const STILL_SLOPE: f32 = 0.08;
/// The running ripples' size (m), their tilt at the slowest and more at full speed; how fast the water runs at a
/// speed of 1 (m/s); a phase's length (s).
const RUN: f32 = 3.4;
const RUN_SLOPE: f32 = 0.1;
const RUN_FAST: f32 = 0.08;
const SPEED: f32 = 1.7;
const CYCLE: f32 = 1.4;
/// How much lighter a ripple's crest is than its trough, still and running.
const TONE: f32 = 0.16;
const RUN_TONE: f32 = 0.26;
/// The foam: its colour (linear) and gloss; its noise's size (m) and streak along the flow (m); from how far down the
/// noise it covers the water at a full rapid, over how much it fades in, at most; its shade in troughs and on crests.
const FOAM: vec3f = vec3f(0.78, 0.84, 0.84);
const FOAM_GLOSS: f32 = 0.3;
const FOAM_SIZE: f32 = 5.0;
const STREAK: f32 = 1.4;
const FOAM_REACH: f32 = 0.5;
const FOAM_EDGE: f32 = 0.18;
const FOAM_MOST: f32 = 0.85;
const FOAM_SHADE: vec2f = vec2f(0.75, 1.05);
/// The share of the sun's highlight the water keeps, and the most of it.
const SUN_GLINT: f32 = 0.25;
const SUN_MOST: f32 = 0.6;

struct VsOut {
    @builtin(position) clip: vec4f,
    @location(0) world: vec3f,
    @location(1) normal: vec3f,
}

@vertex
fn vs(v: VertexIn) -> VsOut {
    let i = instance_at(v.instance);
    let l = local_vertex(v);
    var o: VsOut;
    o.world = transform_point(i, l.pos);
    o.normal = transform_normal(i, l.normal);
    o.clip = frame.view_proj * vec4f(o.world, 1.0);
    if ((i.flags & FLAG_HIDDEN) != 0u) {
        o.clip = vec4f(0.0, 0.0, -2.0, 1.0);
    }
    return o;
}

/// The ripples at `uv`.
fn ripple(uv: vec2f) -> vec4f {
    return textureSample(ripples, repeat_smp, uv);
}

/// The foam's noise at `uv`, drawn out back up the flow (`step`: a tap's step in uv).
fn streak(uv: vec2f, step: vec2f) -> f32 {
    return (ripple(uv).a + ripple(uv - step).a + ripple(uv - step * 2.0).a) / 3.0;
}

/// What the water's maps make of a point: the slope tilting it, its tone, its foam, the foam's tone, and depth (m).
struct Water {
    slope: vec2f,
    tone: f32,
    foam: f32,
    foam_tone: f32,
    depth: f32,
}

fn water_at(p: vec2f) -> Water {
    let o = frame.outdoor;
    let t = o.water_clock.x;
    let f = textureSample(flow, clamp_smp, p * o.water_area.xy + o.water_area.zw);
    // The way times the speed (128 still), and the speed.
    let way = (f.rg * 255.0 - vec2f(128.0)) / 127.0;
    let speed = clamp(length(way), 0.0, 1.0);
    // Still water: two layers drifting two ways.
    let a = ripple(p / STILL + DRIFT * (t / STILL));
    let b = ripple(p / STILL_SMALL + DRIFT_SMALL * (t * o.water_clock.y / STILL_SMALL) + vec2f(0.37, 0.71));
    var slope = (a.rg * 2.0 - vec2f(1.0) + (b.rg * 2.0 - vec2f(1.0)) * 0.6) * STILL_SLOPE;
    // Running water: the ripples carried along the flow, two phases half a cycle apart.
    let phase = t / CYCLE;
    let p0 = fract(phase);
    let p1 = fract(phase + 0.5);
    let w = abs(1.0 - 2.0 * p0);
    let moved = way * (SPEED * CYCLE);
    let c = ripple((p - moved * p0) / RUN);
    let d = ripple((p - moved * p1) / RUN + vec2f(0.5, 0.5));
    let e = mix(c, d, w);
    let run = smoothstep(0.02, 0.2, speed);
    slope = mix(slope, (e.rg * 2.0 - vec2f(1.0)) * (RUN_SLOPE + RUN_FAST * speed), run);
    let h = mix(a.b * 0.5 + b.b * 0.5, e.b, run);
    var out: Water;
    out.slope = slope;
    out.tone = 1.0 + (h - 0.5) * mix(TONE, RUN_TONE, run);
    // The foam: its noise carried as the ripples are, drawn out back up the flow, its contrast given back (three reads
    // averaged are flatter than one).
    let step = way / max(length(way), 0.05) * (STREAK / FOAM_SIZE);
    let n0 = streak((p - moved * p0) / FOAM_SIZE, step);
    let n1 = streak((p - moved * p1) / FOAM_SIZE + vec2f(0.31, 0.77), step);
    let n = clamp((mix(n0, n1, w) - 0.5) * 1.7 + 0.5, 0.0, 1.0);
    let foam_from = 1.0 - f.b * FOAM_REACH;
    out.foam = smoothstep(foam_from, foam_from + FOAM_EDGE, n) * smoothstep(0.0, 0.05, f.b) * FOAM_MOST;
    out.foam_tone = FOAM_SHADE.x + (FOAM_SHADE.y - FOAM_SHADE.x) * n;
    out.depth = f.a * 3.0;
    return out;
}

@fragment
fn fs(v: VsOut) -> @location(0) vec4f {
    let w = water_at(v.world.xz);
    let ng = normalize(v.normal);
    // (The ripples' slope tilts the normal: their height falls along it.)
    var s = surface_at(v.world, normalize(ng - vec3f(w.slope.x, 0.0, w.slope.y)));
    s.ng = ng;
    let absorb = 1.0 - exp(-w.depth * 1.45);
    let base_water = mix(SHALLOW_COLOUR, COLOUR, absorb) * w.tone;
    let shore_band = smoothstep(0.45, 0.04, w.depth) * smoothstep(0.0, 0.03, w.depth);
    let lap = smoothstep(0.35, 0.85, 0.5 + 0.5 * sin(w.depth * 16.0 - frame.outdoor.water_clock.x * 2.1 + w.foam_tone * 6.0));
    let shore_foam = shore_band * (0.35 + 0.55 * lap) * 0.65;
    let total_foam = clamp(max(w.foam, shore_foam), 0.0, 0.92);
    let shore_alpha = smoothstep(0.0, 0.25, w.depth);
    s.albedo = mix(base_water, FOAM * w.foam_tone, total_foam);
    s.gloss = mix(GLOSS, FOAM_GLOSS, total_foam);
    s.contact = contact_at(v.clip);
    var l = light_start(s);
    light_sun(&l, s, 1.0);
    // The sun's own highlight held to a glint (the lights' only: the sky's reflection is `l.reflection`).
    l.specular = min(l.specular * SUN_GLINT, vec3f(SUN_MOST));
    // Dug away at any height over a basement in view (`cutaway.wgsl`'s `FLAG_DIG_WHOLE`: the sea's sheet runs under
    // the land and would show in the pit), after every read.
    if (dug(v.world, FLAG_DIG_WHOLE)) {
        discard;
    }
    return vec4f(light_end(l, s), mix(OPACITY * shore_alpha, 1.0, total_foam * 0.9));
}
