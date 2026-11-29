// The plants' shared parts (H-06): the wind, the leaves' tint, the land's veil and the sinking into it, for the
// plants' surfaces (`wind.wgsl`) and the trees' cards (`impostor.wgsl`).
#include "lib/bind.wgsl"
#include "lib/instance.wgsl"

/// A part grown from nothing: it bends but does not flutter (flat at rest, it stays hidden; `ModelMesh.windStill`).
const FLAG_WIND_STILL: u32 = 1u << 11u;

const WIND_DIR: vec2f = vec2f(0.8, 0.6);
const WIND_PHASE: vec2f = vec2f(0.21, 0.17);
/// The gusts: base, amplitude, rate, phase.
const WIND_GUST: vec4f = vec4f(0.6, 0.4, 0.37, 0.5);
/// The sway's two sines: weight, rate, phase.
const WIND_SWAY_A: vec3f = vec3f(0.7, 1.1, 1.0);
const WIND_SWAY_B: vec3f = vec3f(0.3, 2.3, 1.7);
/// `wind_kind`: bend (per m² of height), flutter amplitude (m), flutter speed, flutter ramp (1/m).
const WIND_BARK: vec4f = vec4f(0.0022, 0.0, 0.0, 0.0);
const WIND_LEAVES: vec4f = vec4f(0.0022, 0.012, 3.1, 1.5);

/// `LEAVES` (sRGB factors): the hue's two ends, the value's range, the tops, the undersides, the normal's height
/// from under to top, the petal and needle ranges, how much less of the top a conifer takes, the night's top, how far a
/// petal goes to grey by night.
const LEAF_WARM: vec3f = vec3f(1.14, 1.04, 0.76);
const LEAF_COOL: vec3f = vec3f(0.86, 0.98, 1.07);
const LEAF_VALUE: vec2f = vec2f(0.86, 1.1);
const LEAF_TOP: vec3f = vec3f(1.42, 1.38, 1.1);
const LEAF_UNDER: f32 = 0.8;
const LEAF_FACING: vec2f = vec2f(-0.5, 0.9);
const LEAF_PETAL: vec2f = vec2f(0.3, 0.7);
const LEAF_NEEDLE: vec2f = vec2f(0.24, 0.36);
const LEAF_NEEDLES: f32 = 0.75;
const LEAF_NIGHT: f32 = 1.2;
const LEAF_PETAL_NIGHT: f32 = 0.85;
/// The veil's band near the eye (`land_veil.rs` `VEIL_EDGE_SOFT`).
const VEIL_EDGE_SOFT: vec2f = vec2f(500.0, 1000.0);

/// The copy's column `k` of its transform (today's `instance_line1..4`).
fn column(i: Instance, k: u32) -> vec3f {
    return vec3f(i.m0[k], i.m1[k], i.m2[k]);
}

/// A plant's hash of where it stands, 0..1 (the impostors' cards take the same: keep it as it is).
fn plant_hash(i: Instance) -> f32 {
    return fract(sin(dot(column(i, 3u).xz, vec2f(12.9898, 78.233))) * 43758.5453);
}

/// A plant's own leaf tint (sRGB factors): its hue between `LEAF_WARM` and `LEAF_COOL` and its value, by its hash.
fn plant_tint(i: Instance) -> vec3f {
    let rnd = plant_hash(i);
    return mix(LEAF_WARM, LEAF_COOL, rnd) * (LEAF_VALUE.x + (LEAF_VALUE.y - LEAF_VALUE.x) * fract(rnd * 7.31));
}

/// `p` (the mesh's space) moved by the wind: `kind` as `WIND_BARK` or `WIND_LEAVES`.
fn wind_moved(i: Instance, p: vec3f, kind: vec4f) -> vec3f {
    let x = column(i, 0u);
    let z = column(i, 2u);
    let s2 = max(dot(x, x), 0.0001);
    let dir = vec3f(WIND_DIR.x, 0.0, WIND_DIR.y);
    let lw = vec3f(dot(dir, x), 0.0, dot(dir, z)) / s2;
    // (Flutter is in world metres, however far a moving part is scaled: a part grown from nothing is 1000x once grown.)
    let scale = max(vec3f(length(x), length(column(i, 1u)), length(z)), vec3f(0.0001));
    let t = frame.eye.w;
    let ph = dot(column(i, 3u).xz, WIND_PHASE);
    let h = max(p.y, 0.0);
    let gust = (WIND_GUST.x + WIND_GUST.y * sin(t * WIND_GUST.z + ph * WIND_GUST.w)) * frame.plants.x;
    let sway = (sin(t * WIND_SWAY_A.y + ph * WIND_SWAY_A.z) * WIND_SWAY_A.x
        + sin(t * WIND_SWAY_B.y + ph * WIND_SWAY_B.z) * WIND_SWAY_B.x) * gust;
    let fp = dot(p, vec3f(3.1, 1.7, 2.3)) + ph * 3.0;
    let flutter = select(1.0, 0.0, (i.flags & FLAG_WIND_STILL) != 0u);
    let fl = kind.y * flutter * min(h * kind.w, 1.0) * gust;
    let wave = vec3f(sin(t * kind.z + fp), 0.6 * sin(t * kind.z * 1.3 + fp * 1.3), cos(t * kind.z * 0.9 + fp));
    return p + lw * (sway * kind.x * h * h) + wave * fl / scale;
}

/// How much of the land's veil there is at `world` (0 clear, 1 whole): `frame.wgsl`'s `land_veil` and `veil_fade`,
/// as today's `fogPS` and `veilSinkCode` work it out.
fn veil_at(world: vec3f) -> f32 {
    let f = frame.veil_fade;
    // (Nothing to work out without a veil, as the game nearly always is.)
    if (f.y <= 0.0 && f.w <= 0.0) {
        return 0.0;
    }
    let out = length(max(abs(world.xz - frame.land_veil.xy) - frame.land_veil.zw, vec2f(0.0)));
    let eye = distance(world, frame.eye.xyz);
    let over = mix(f.x, max(f.w, 1e-3), smoothstep(VEIL_EDGE_SOFT.x, VEIL_EDGE_SOFT.y, eye));
    let strength = max(f.y, step(1e-6, f.w) * smoothstep(f.x - over, f.x, out));
    return strength * smoothstep(0.0, f.x, out) * smoothstep(0.0, f.z, eye);
}

/// `p` (the mesh's space) sunk about the copy's foot into the land as far as the veil takes where it stands: a dark
/// crown on a field gone to haze stood out as a dome.
fn veil_sunk(i: Instance, p: vec3f) -> vec3f {
    let left = 1.0 - veil_at(column(i, 3u));
    return p * (left * left);
}

/// What the plant's vertex `p` is moved to in the colour passes: the wind (`kind`), then the veil.
fn plant_moved(i: Instance, p: vec3f, kind: vec4f) -> vec3f {
    return veil_sunk(i, wind_moved(i, p, kind));
}

/// A leaf's vertex colour `stored` (sRGB, as the vertex has it) in its plant's tint, `normal` its world normal,
/// `daylight` 0 (night) to 1; stored again. Worked on the linear colour, as today's vertex stage has it there
/// (PlayCanvas's `vertexColorGamma` decodes it first), and clamped to 1 as its fragment stage takes it.
fn leaf_tinted(i: Instance, stored: vec4f, normal: vec3f, daylight: f32) -> vec4f {
    let c = pow(max(stored.rgb, vec3f(0.0)), vec3f(2.2));
    // (Leaves only: a petal, light already, keeps its colour.)
    let leaf = 1.0 - smoothstep(LEAF_PETAL.x, LEAF_PETAL.y, max(c.r, max(c.g, c.b)));
    var tint = mix(vec3f(1.0), plant_tint(i), leaf);
    // Lit from above: what faces the sky lighter and a little warmer, what faces the ground darker; less on a
    // conifer's blue-green needles (by how blue the green is).
    let up = smoothstep(LEAF_FACING.x, LEAF_FACING.y, normalize(normal).y);
    let needle = smoothstep(LEAF_NEEDLE.x, LEAF_NEEDLE.y, c.b / max(c.g, 0.0001));
    let top = mix(vec3f(LEAF_NIGHT), LEAF_TOP, daylight);
    tint *= mix(vec3f(LEAF_UNDER), mix(vec3f(1.0), top, leaf * (1.0 - LEAF_NEEDLES * needle)), up);
    var rgb = c * pow(tint, vec3f(2.2));
    // (By night a petal's colour goes most of the way to its grey: the night's grade spares what is warm.)
    let grey = dot(rgb, vec3f(0.2126, 0.7152, 0.0722));
    rgb = mix(rgb, vec3f(grey), (1.0 - leaf) * (1.0 - daylight) * LEAF_PETAL_NIGHT);
    return vec4f(pow(clamp(rgb, vec3f(0.0), vec3f(1.0)), vec3f(1.0 / 2.2)), stored.a);
}

