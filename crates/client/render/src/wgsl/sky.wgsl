// The sky:
//
// - `sky`: the dome, a sphere of `frame.outdoor.low.w` m round the eye, made here from the vertex index (no buffer).
//   Its colour is worked out per pixel along the eye's line (`fog.wgsl` `dome_colour`: the double linearising kept,
//   clamped to 1). Unlit, out of the haze, drawn after the opaque things and only where nothing nearer is (depth
//   tested, not written): what lies past its radius is hidden.
// - `clouds`: the band of clouds, an open tapered cylinder of 48 sides from about 3° to 32° over the horizon, turned
//   about y by `frame.outdoor.high.w`, the clouds' picture (`clouds`, the outdoor group) twice round it. The clouds
//   blend in twice (a doubled face): one draw here, at 1 - (1 - a)² (the same picture). Unlit, out of the haze, in
//   `frame.outdoor.clouds` (its w: drawn at all).
// - `land_haze`: the curtain closing the landscape's cut edge (the static vertex format, position only read), in the
//   dome's colour behind it, as the veil takes the land beside it to.
//@ pipeline sky passes=main,mirror vertex=none depth=test cull=none layout=lines
//@ pipeline clouds passes=main,mirror vertex=none blend=alpha depth=test cull=none layout=outdoor defines=CLOUDS
//@ pipeline land_haze passes=main vertex=static cull=none layout=lines later
#include "fog.wgsl"
#if CLOUDS
#include "lib/outdoor.wgsl"
#endif

/// The dome's sphere: segments round, rows from the top down.
const ROUND: u32 = 32u;
const ROWS: u32 = 16u;
/// The band: sides, its radius and the shares of it that are its top's radius, its height and its middle's height.
const SIDES: u32 = 48u;
const BAND: f32 = 0.94;
const BAND_TOP: f32 = 0.85;
const BAND_HEIGHT: f32 = 0.55;
const BAND_UP: f32 = 0.31;
const PI: f32 = 3.14159265;

struct VsOut {
    @builtin(position) clip: vec4f,
    // From the eye (the dome's, the band's) or the world position (the curtain's).
    @location(0) at: vec3f,
    @location(1) uv: vec2f,
}

/// Corner `k` (0..5) of a quad's two triangles: (0, 0) (1, 0) (0, 1), (1, 0) (1, 1) (0, 1).
fn corner(k: u32) -> vec2u {
    let c = array<vec2u, 6>(vec2u(0u, 0u), vec2u(1u, 0u), vec2u(0u, 1u), vec2u(1u, 0u), vec2u(1u, 1u), vec2u(0u, 1u));
    return c[k];
}

#if CLOUDS
/// The band's `vertex`-th vertex (6 a side), from the eye, and its uv (u twice round, v up from the picture's foot).
fn band_vertex(vertex: u32) -> VsOut {
    let side = vertex / 6u;
    let c = corner(vertex % 6u);
    let j = side + c.x;
    let up = f32(c.y);
    let r = frame.outdoor.low.w * BAND;
    let rr = r * mix(1.0, BAND_TOP, up);
    let a = f32(j) * 2.0 * PI / f32(SIDES);
    let p = vec3f(cos(-a) * rr, (up - 0.5) * r * BAND_HEIGHT + r * BAND_UP, sin(-a) * rr);
    // (A turn about y: the band's own space is the game's.)
    let t = frame.outdoor.high.w;
    let turned = vec3f(p.x * cos(t) + p.z * sin(t), p.y, -p.x * sin(t) + p.z * cos(t));
    var out: VsOut;
    out.clip = frame.view_proj * vec4f(frame.eye.xyz + turned, 1.0);
    out.at = turned;
    out.uv = vec2f(f32(j) / f32(SIDES) * 2.0, 1.0 - up);
    return out;
}

@vertex
fn vs(@builtin(vertex_index) vertex: u32) -> VsOut {
    return band_vertex(vertex);
}

@fragment
fn fs(v: VsOut) -> @location(0) vec4f {
    let texel = textureSample(clouds, repeat_smp, v.uv);
    let a = texel.a * frame.outdoor.clouds.w;
    return vec4f(shown(frame.outdoor.clouds.rgb * texel.rgb), 1.0 - (1.0 - a) * (1.0 - a));
}
#elif VERTEX_STATIC
#include "lib/vertex.wgsl"

@vertex
fn vs(v: VertexIn) -> VsOut {
    var out: VsOut;
    out.clip = frame.view_proj * vec4f(v.pos, 1.0);
    out.at = v.pos - frame.eye.xyz;
    out.uv = vec2f(0.0);
    return out;
}

@fragment
fn fs(v: VsOut) -> @location(0) vec4f {
    return vec4f(shown(dome_colour(normalize(v.at))), 1.0);
}
#else
/// The dome's `vertex`-th vertex (6 a quad, `ROUND` quads a row), from the eye.
@vertex
fn vs(@builtin(vertex_index) vertex: u32) -> VsOut {
    let quad = vertex / 6u;
    let c = corner(vertex % 6u);
    let a = f32(quad / ROUND + c.y) * PI / f32(ROWS);
    let b = f32(quad % ROUND + c.x) * 2.0 * PI / f32(ROUND);
    let d = vec3f(sin(a) * cos(b), cos(a), sin(a) * sin(b));
    var out: VsOut;
    out.clip = frame.view_proj * vec4f(frame.eye.xyz + d * frame.outdoor.low.w, 1.0);
    out.at = d;
    out.uv = vec2f(0.0);
    return out;
}

/// Deterministic 3D grid starfield hash (avoids polar pinching at zenith).
fn star_hash(p: vec3f) -> vec4f {
    var q = fract(p * vec3f(0.1031, 0.1030, 0.0973));
    q += dot(q, q.yxz + 33.33);
    let r = fract((q.xxy + q.yxx) * q.zyx);
    let w = fract((q.x + q.y) * q.z + 0.417);
    return vec4f(r, w);
}

@fragment
fn fs(v: VsOut) -> @location(0) vec4f {
    let d = normalize(v.at);
    var col = min(dome_colour(d), vec3f(1.0));
    let sun_dir = normalize(frame.outdoor.sun.xyz);
    let sd = dot(d, sun_dir);
    let day = saturate(frame.sky.w);
    let night = saturate(1.0 - day);
    if (day > 0.02 && d.y > -0.02) {
        let disc = smoothstep(0.99935, 0.99972, sd);
        let corona = pow(max(sd, 0.0), 380.0) * 0.35;
        let vis = smoothstep(-0.02, 0.04, d.y);
        let sun_tint = mix(vec3f(1.0, 0.72, 0.42), vec3f(1.0, 0.98, 0.92), smoothstep(0.05, 0.35, sun_dir.y));
        col += sun_tint * ((disc * 1.6 + corona) * day * vis);
    }
    if (night > 0.05 && d.y > 0.02) {
        let up = smoothstep(0.02, 0.12, d.y);
        let moon_disc = smoothstep(0.99945, 0.99978, sd);
        let moon_halo = pow(max(sd, 0.0), 140.0) * 0.22;
        let m_shade = 0.88 + 0.12 * sin(d.x * 260.0 + d.z * 190.0);
        col += vec3f(0.84, 0.90, 1.0) * ((moon_disc * 1.2 * m_shade + moon_halo) * night * up);
        let sky_up = smoothstep(0.06, 0.30, d.y) * smoothstep(0.985, 0.92, sd);
        if (sky_up > 0.001) {
            let cell = floor(d * 170.0);
            let h = star_hash(cell);
            if (h.w > 0.945) {
                let local = fract(d * 170.0) - (0.25 + 0.5 * h.xyz);
                let dist = length(local);
                let point = smoothstep(0.24, 0.03, dist);
                let twinkle = 0.72 + 0.28 * sin(frame.eye.w * (1.5 + 3.0 * h.x) + h.y * 62.83);
                let mag = pow((h.w - 0.945) / 0.055, 1.4);
                let star_col = mix(vec3f(0.82, 0.89, 1.0), vec3f(1.0, 0.92, 0.78), h.z);
                col += star_col * (point * twinkle * mag * 0.95 * night * night * sky_up);
            }
        }
    }
    return vec4f(shown(col), 1.0);
}
#endif
