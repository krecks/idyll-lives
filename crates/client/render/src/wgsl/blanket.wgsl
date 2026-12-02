// The bed quilts (RUST-PLAN.md 3 "Residents"; today's shaders/blanket.ts and `characterMaterial.ts` `blanketMaterial`):
// one quilt mesh a body, a copy per resident asleep in a bed, in that bed's colours.
//
// Per copy (`residents.rs`): its transform; in `colour` its bed's bedding colour (sRGB bytes, decoded by pow 2.2:
// `quiltTint`, over the cover's grey, not over the turned-down sheet band); in `extra` from bit 8 the stretch and from
// bit 20 the pull (mm over -2.048 m, 12 bits each). The stretch moves the quilt past the toes towards the bed's foot end (between the
// header's toe and foot-edge z, `View::quilt_range`, the arena's second `vec4f`), so one mesh fits beds of any length;
// the pull is how far up it is drawn (local z): the rest folds down under that line, flat on the mattress. Both apply in
// the shadow passes too (the quilt's shadow is its shape's).
//
// The cover's quilting is today's canvas drawn as a function of the uv (u across, v metres from the top edge): diamond
// stitch lines 0.16 m apart, a soft puff between them, the sheet band with its piped edge; filtered by the pixel's
// footprint as the mipmapped canvas was. The cloth's sheen is PlayCanvas's (Charlie's, white at 0.45, gloss 0.12).
//@ pipeline blanket passes=main,mirror,prepass,sun,lamp cull=none defines=OWN_LIGHT
#include "lib/vertex.wgsl"
#if PASS_COLOR
#include "rooms.wgsl"
#include "lamps.wgsl"
#endif

/// `blanket::SHEET`: the turned-down sheet band (m from the top edge).
const SHEET: f32 = 0.17;
/// `blanket::COVER`: the cover's grey byte.
const COVER: f32 = 230.0;
/// The quilting's period (m), as the canvas's 0.16 · its 256 px a metre.
const STITCH: f32 = 0.16;
/// The canvas's pixels a metre (512 px over 2 m).
const PX_M: f32 = 256.0;
/// The sheen: its colour (linear) and gloss (PlayCanvas's `sheen`, `sheenGloss`).
const SHEEN: f32 = 0.45;
const SHEEN_GLOSS: f32 = 0.12;

struct VsOut {
    @builtin(position) clip: vec4f,
    @location(0) world: vec3f,
    @location(1) normal: vec3f,
    @location(2) uv: vec2f,
    // The bedding colour (sRGB as stored).
    @location(3) @interpolate(flat) tint: vec4f,
}

/// The quilt's local position folded under its pull and stretched past the toes.
fn fitted(p_in: vec3f, extra: u32) -> vec3f {
    let stretch = f32((extra >> 8u) & 0xfffu) / 1000.0 - 2.048;
    let pull = f32(extra >> 20u) / 1000.0 - 2.048;
    var p = p_in;
    if (p.z < pull) {
        p = vec3f(p.x, 0.0, pull);
    }
    let range = arena[1].xy;
    p.z += stretch * smoothstep(range.x, range.y, p.z);
    return p;
}

@vertex
fn vs(v: VertexIn) -> VsOut {
    let i = instance_at(v.instance);
    let l = local_vertex(v);
    var o: VsOut;
    o.world = transform_point(i, fitted(l.pos, i.extra));
    o.normal = transform_normal(i, l.normal);
    o.uv = l.uv;
    o.tint = unpack_colour(i.colour);
#if PASS_SHADOW
    o.clip = frame.sun_proj * vec4f(o.world, 1.0);
#else
    o.clip = frame.view_proj * vec4f(o.world, 1.0);
#endif
    if ((i.flags & FLAG_HIDDEN) != 0u) {
        o.clip = vec4f(0.0, 0.0, -2.0, 1.0);
    }
    return o;
}

#if PASS_COLOR
/// The sheen's highlights, added up light by light (`own_shine`), before the combine.
var<private> sheen_light: vec3f = vec3f(0.0);

fn own_diffuse(s: Surface, to: vec3f) -> f32 {
    return max(dot(s.n, to), 0.0);
}

/// PlayCanvas's `getLightSpecularSheen` (Charlie's distribution, Neubelt's visibility; `sheenGloss` as its roughness).
fn own_shine(s: Surface, to: vec3f, h: vec3f, c: vec3f) -> f32 {
    let inv_r = 1.0 / (SHEEN_GLOSS * SHEEN_GLOSS);
    var cos2h = max(dot(s.n, h), 0.0);
    cos2h *= cos2h;
    let sin2h = max(1.0 - cos2h, 0.0078125);
    let d = (2.0 + inv_r) * pow(sin2h, inv_r * 0.5) / (2.0 * 3.141592653589793);
    let nv = max(dot(s.n, s.v), 0.000001);
    let nl = max(dot(s.n, to), 0.000001);
    sheen_light += c * d / (4.0 * (nl + nv - nl * nv));
    return blinn(s.gloss, s.n, h);
}

/// PlayCanvas's `addReflectionSheen`: the sky along the normal, by the sheen's share at this n·v.
fn sheen_reflection(s: Surface) -> vec3f {
    let nv = dot(s.n, s.v);
    let g = SHEEN_GLOSS;
    let a = select(-8.48 * g * g + 14.3 * g - 9.95, -339.2 * g * g + 161.4 * g - 25.9, g < 0.25);
    let b = select(1.97 * g * g - 3.27 * g + 0.72, 44.0 * g * g - 23.7 * g + 3.26, g < 0.25);
    let add = select(0.1 * (g - 0.25), 0.0, g < 0.25);
    return reflected_sky(s.n, 0.0) * saturate(exp(a * nv + b) + add);
}

/// A line of the canvas `width` px wide at every `phase` of the period (`d`: px across the lines, `fw` its footprint):
/// its cover, evened out into its mean where the pixel spans the period's texels (the canvas's mips).
fn stitch_line(d: f32, phase: f32, width: f32, fw: f32) -> f32 {
    // (The canvas's lines start a period apart along x, so across them, at 45°, they are that over √2 apart.)
    let period = STITCH * PX_M * 0.7071;
    let x = abs(fract((d - phase) / period + 0.5) - 0.5) * period;
    let line = clamp((width * 0.5 - x) / fw + 0.5, 0.0, 1.0) * min(width / fw, 1.0);
    return mix(line, width / period, smoothstep(0.25, 1.0, fw / period));
}

/// The canvas's colour at `uv` (bytes / 255, before the pow 2.2 decode).
fn quilt_texel(uv: vec2f) -> vec3f {
    // (The canvas: x across, y up from the foot as it was drawn, v down from the top: y = 512 - v · 256. Clamped to
    // its edge texels as the texture's addressing: past u 1, down the drapes, its edge column runs on as stripes.)
    let x = clamp(uv.x * 512.0, 0.5, 511.5);
    let y = clamp(512.0 - uv.y * PX_M, 0.5, 511.5);
    // (Lines at 45°: across them, x ∓ y over √2. Each line's footprint is the pixel's across it, as the canvas's
    // anisotropic filtering reads the lines along their length.)
    let across = array<f32, 2>((x - y) * 0.7071, (x + y) * 0.7071);
    let fws = array<f32, 2>(max(fwidth(across[0]), 1e-4), max(fwidth(across[1]), 1e-4));
    let half = STITCH * PX_M * 0.5;
    var c = vec3f(COVER / 255.0);
    for (var k = 0; k < 2; k++) {
        let d = across[k];
        let fw = fws[k];
        // (The dark stitch, 2 px, then the light puff 6 px between two stitches; the canvas's alphas.)
        c = mix(c, vec3f(40.0 / 255.0), 0.35 * stitch_line(d, half * 0.7071, 2.0, fw));
        c = mix(c, vec3f(1.0), 0.12 * stitch_line(d, 0.0, 6.0, fw));
    }
    // The sheet band (v under SHEET), its 3 px piping under it and a 2 px line 3 cm from the top, painted over.
    let row = uv.y * PX_M;
    let fr = max(fwidth(row), 1e-4);
    let sheet = SHEET * PX_M;
    c = mix(c, vec3f(238.0, 235.0, 228.0) / 255.0, span(row, -1.0, sheet, fr));
    c = mix(c, vec3f(201.0, 195.0, 184.0) / 255.0, span(row, sheet, sheet + 3.0, fr));
    c = mix(c, vec3f(217.0, 212.0, 203.0) / 255.0, span(row, 0.03 * PX_M, 0.03 * PX_M + 2.0, fr));
    return c;
}

/// How much of a pixel `fr` rows high at `row` lies between rows `a` and `b`.
fn span(row: f32, a: f32, b: f32, fr: f32) -> f32 {
    return clamp(min(row - a, b - row) / fr + 0.5, 0.0, 1.0) * min((b - a) / fr, 1.0);
}

@fragment
fn fs(in: VsOut) -> @location(0) vec4f {
    // (Derivatives first, in uniform flow.)
    var albedo = pow(quilt_texel(in.uv), vec3f(2.2));
    albedo *= select(vec3f(1.0), pow(in.tint.rgb, vec3f(2.2)), in.uv.y >= SHEET);
    // (Both sides drawn and lit: the turned-down edge shows its inside. By the side the eye is on: the quilt's mesh
    // winds the other way from the models', so `front_facing` is no guide.)
    let n = normalize(in.normal);
    let normal = n * select(-1.0, 1.0, dot(n, frame.eye.xyz - in.world) >= 0.0);
    var s = surface_at(in.world, normal);
    s.albedo = albedo;
    s.gloss = SHEEN_GLOSS;
    s.contact = contact_at(in.clip);
    let here = room_here(s.world, s.n);
    var sun_share = 1.0;
    var l = light_room_sky(s, here, &sun_share);
    light_lamps(&l, s, here);
    light_sun(&l, s, sun_share);
    // PlayCanvas's combine with a sheen: the rest scaled down by the sheen's 0.157 of itself, the sheen's light over it.
    let pbr = light_pbr(l, s) * (1.0 - SHEEN * 0.157) + (sheen_light * frame.look.y + sheen_reflection(s)) * SHEEN;
    return vec4f(light_look(pbr, l, s), 1.0);
}
#endif
