// The path renderer's shader (`ground/paths.rs`; made there, not a row of the table: its stencil states are its own): vertices in the map's pixels, drawn into a square of it at a time;
// each draw's paint (a colour, or a two-stop radial gradient in user space) premultiplied by its alpha and the
// global alpha. And the mips: each level a box filter of the one before.

struct Square {
    // Its corner and size (pixels).
    at: vec4f,
}

struct Param {
    colour: vec4f,
    second: vec4f,
    // (x0, y0, r0, kind: 0 a colour, 1 radial), (x1, y1, r1, the global alpha)
    start: vec4f,
    end: vec4f,
    // Device to user space: (a, b, c, d), (e, f, the stops' offsets).
    inv: vec4f,
    inv2: vec4f,
}

@group(0) @binding(0) var<uniform> square: Square;
@group(0) @binding(1) var<storage, read> params: array<Param>;

struct VsOut {
    @builtin(position) clip: vec4f,
    @location(0) @interpolate(flat) draw: u32,
}

@vertex
fn vs(@location(0) at: vec2f, @location(1) draw: u32) -> VsOut {
    let t = (at - square.at.xy) / square.at.zw;
    var o: VsOut;
    o.clip = vec4f(t.x * 2.0 - 1.0, 1.0 - t.y * 2.0, 0.0, 1.0);
    o.draw = draw;
    return o;
}

/// The radial gradient's share at user point `p` (Canvas2D's two circles: the largest t with p on circle(t)).
fn radial(p: vec2f, from_c: vec3f, to_c: vec3f) -> f32 {
    let cd = to_c.xy - from_c.xy;
    let dr = to_c.z - from_c.z;
    let pd = p - from_c.xy;
    let a = dot(cd, cd) - dr * dr;
    let b = dot(pd, cd) + from_c.z * dr;
    let c = dot(pd, pd) - from_c.z * from_c.z;
    if (abs(a) < 1e-6) {
        return c / (2.0 * b);
    }
    let q = sqrt(max(b * b - a * c, 0.0));
    let t0 = (b + q) / a;
    let t1 = (b - q) / a;
    // (The larger root whose radius is not negative.)
    let hi = max(t0, t1);
    return select(min(t0, t1), hi, from_c.z + hi * dr >= 0.0);
}

@fragment
fn fs_paint(in: VsOut) -> @location(0) vec4f {
    let p = params[in.draw];
    var c = p.colour;
    if (p.start.w > 0.5) {
        let at = in.clip.xy + square.at.xy;
        let user = vec2f(p.inv.x * at.x + p.inv.z * at.y + p.inv2.x, p.inv.y * at.x + p.inv.w * at.y + p.inv2.y);
        let t = clamp((radial(user, p.start.xyz, p.end.xyz) - p.inv2.z) / max(p.inv2.w - p.inv2.z, 1e-6), 0.0, 1.0);
        // (Interpolated premultiplied, as Canvas2D does.)
        let a = mix(p.colour.a, p.second.a, t);
        let rgb = mix(p.colour.rgb * p.colour.a, p.second.rgb * p.second.a, t);
        c = vec4f(rgb / max(a, 1e-6), a);
    }
    let a = c.a * p.end.w;
    return vec4f(c.rgb * a, a);
}

@fragment
fn fs_none(in: VsOut) {
}

struct MipOut {
    @builtin(position) clip: vec4f,
    @location(0) uv: vec2f,
}

@group(0) @binding(2) var from_level: texture_2d<f32>;
@group(0) @binding(3) var smp: sampler;

@vertex
fn vs_mip(@builtin(vertex_index) i: u32) -> MipOut {
    let uv = vec2f(f32((i << 1u) & 2u), f32(i & 2u));
    var o: MipOut;
    o.clip = vec4f(uv * vec2f(2.0, -2.0) + vec2f(-1.0, 1.0), 0.0, 1.0);
    o.uv = uv;
    return o;
}

@fragment
fn fs_mip(in: MipOut) -> @location(0) vec4f {
    return textureSampleLevel(from_level, smp, in.uv, 0.0);
}
