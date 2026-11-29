// The lit core (RUST-PLAN.md 3, H-01): the light on a surface, with the intermediate terms the look hooks into kept
// apart (`Light`: the sky's fill, the direct light, the ambient, the highlights, the reflection), as today's
// PlayCanvas standard material with the game's patches has them (render-plan/inventory/materials.md 1, 4, 8 to 10):
//
// - a light of colour c lights a surface to albedo · c · n·l (Lambert without 1 / π: `units.rs` SUN_UNITS has it);
// - its highlight is PlayCanvas's Blinn (the game's materials shine by it) times the full Schlick term of v·h,
//   times `frame.look.y` (SPECULAR_UNITS);
// - the sky's fill is a hemispheric light, `mix(ground, sky, n·dir · 0.5 + 0.5)`, counted as direct light;
// - the sky's ambient is its nine harmonics less the surface's specularity (PlayCanvas takes it off);
// - the sky's reflection rises at a slant by Lagarde's roughness-aware Schlick;
// - the diffuse colour is the base colour less a dielectric's reflectance (× 0.96) and less its metal;
// - the AO map occludes the direct light as well as the ambient; contact shading the fill and the ambient in
//   full, direct light by `frame.look.w` of it, the highlights and reflections not at all;
// - then the soft ramp (`soft.wgsl`) or plain PBR, the emission, the haze (`fog.wgsl`).
//
// A surface's fragment stage fills a `Surface` and calls `lit`; one with its own lights or shares (rooms and lamps:
// H-03, R-07; residents: H-02; finish layers: H-04) calls the parts: `light_start`, `light_from`, `light_sun`,
// `light_end` (itself `light_pbr`, then `light_look`: a finish's layers go between the two).
#include "lib/bind.wgsl"
#include "soft.wgsl"
#include "fog.wgsl"

/// What a dielectric reflects face on, and what is left of its base colour as diffuse.
const F0: f32 = 0.04;
const DIELECTRIC: f32 = 0.96;

struct Surface {
    world: vec3f,
    /// The shading normal (with its normal map) and the mesh's own (the sun map is read out along it).
    n: vec3f,
    ng: vec3f,
    /// Towards the eye.
    v: vec3f,
    /// The base colour, linear.
    albedo: vec3f,
    metal: f32,
    /// 1 - roughness.
    gloss: f32,
    /// The AO map's share of the light (1 without a map), and contact shading's at the pixel (1: none).
    ao: f32,
    contact: f32,
    emissive: vec3f,
    /// The soft look's saturation (1.15; skin has its own).
    saturation: f32,
}

struct Light {
    /// The sky's hemispheric fill on the surface.
    fill: vec3f,
    /// The sun's and the lamps' light on it, shadowed (not yet times the diffuse colour).
    direct: vec3f,
    /// The sky's ambient harmonics, less the specularity (not yet occluded).
    ambient: vec3f,
    /// The lights' highlights (not yet in the look's units).
    specular: vec3f,
    /// The sky's (or the room's) reflection, with its Fresnel term.
    reflection: vec3f,
}

/// A surface with nothing set but what is the same for most: for the fragment stage to fill in.
fn surface_at(world: vec3f, normal: vec3f) -> Surface {
    var s: Surface;
    s.world = world;
    s.n = normal;
    s.ng = normal;
    s.v = normalize(frame.eye.xyz - world);
    s.albedo = vec3f(1.0);
    s.metal = 0.0;
    s.gloss = 0.2;
    s.ao = 1.0;
    s.contact = 1.0;
    s.emissive = vec3f(0.0);
    s.saturation = 1.15;
    return s;
}

/// What the surface reflects face on: a dielectric's 4 %, a metal's own colour.
fn specularity(s: Surface) -> vec3f {
    return mix(vec3f(F0), s.albedo, s.metal);
}

/// The colour the soft look ramps and `?diag=albedo` shows: the base colour less what a dielectric reflects,
/// metals in their own.
fn base_colour(s: Surface) -> vec3f {
    return s.albedo * mix(DIELECTRIC, 1.0, s.metal);
}

fn pow5(x: f32) -> f32 {
    let x2 = x * x;
    return x2 * x2 * x;
}

/// A normal map's texel `t` (-1..1) at `strength` on the mesh's normal `n`: x and y scaled, z left
/// (`normalize(t · (b, b, 1))`, as the textures were tuned; today's shaders/bump.ts), in the frame the surface's
/// and the uv's screen derivatives give (no tangents in the vertex formats). The derivatives are the caller's, taken
/// before any branch on a varying.
fn bumped(n: vec3f, t: vec3f, strength: f32, dp1: vec3f, dp2: vec3f, duv1: vec2f, duv2: vec2f) -> vec3f {
    let m = normalize(t * vec3f(strength, strength, 1.0));
    let dp2perp = cross(dp2, n);
    let dp1perp = cross(n, dp1);
    let tangent = dp2perp * duv1.x + dp1perp * duv2.x;
    let bitangent = dp2perp * duv1.y + dp1perp * duv2.y;
    let denom = max(dot(tangent, tangent), dot(bitangent, bitangent));
    let inv = select(inverseSqrt(denom), 0.0, denom == 0.0);
    // PlayCanvas's frame on WebGPU is (-T, B, n) in its space (`tbnBasis` -1), the game's mirrored in z; the mirror
    // turns both cross products once more: (T, -B, n) here.
    return normalize((tangent * m.x - bitangent * m.y) * inv + n * m.z);
}

/// Contact shading's share of the light at a fragment (`@builtin(position)`): 1 where nothing is near.
fn contact_at(position: vec4f) -> f32 {
    // The half-size map read between its texels (R-10; today's occlusion target is linear-filtered), clamped half a
    // texel in from its edges as a clamping sampler would be (`smp` repeats).
    let edge = 0.5 / vec2f(textureDimensions(ao_map));
    let uv = clamp(position.xy * frame.pixel.xy, edge, 1.0 - edge);
    return textureSampleLevel(ao_map, smp, uv, 0.0).r;
}

/// The sky's ambient light on a surface facing `n` (PlayCanvas's harmonics, its order).
fn ambient_sky(n: vec3f) -> vec3f {
    let c = frame.sh[0].rgb
        + frame.sh[1].rgb * n.x
        + frame.sh[2].rgb * n.y
        + frame.sh[3].rgb * n.z
        + frame.sh[4].rgb * n.x * n.z
        + frame.sh[5].rgb * n.z * n.y
        + frame.sh[6].rgb * n.y * n.x
        + frame.sh[7].rgb * (3.0 * n.z * n.z - 1.0)
        + frame.sh[8].rgb * (n.x * n.x - n.y * n.y);
    return max(c, vec3f(0.0)) * frame.ground.w;
}

/// The sky's hemispheric fill on a surface facing `n`.
fn fill_sky(n: vec3f) -> vec3f {
    return mix(frame.ground.rgb, frame.sky.rgb, dot(n, frame.hemi.xyz) * 0.5 + 0.5);
}

/// What the sky shows along `dir` to a surface of `gloss`, at the environment's strength.
fn reflected_sky(dir: vec3f, gloss: f32) -> vec3f {
    // shortcut: the ambient harmonics along the reflection, what a fully rough surface reflects, whatever the gloss;
    // the pre-filtered sky (T-04's `cargo envconv`, a map R-04 binds) replaces the body at the P1 stage.
    return ambient_sky(dir);
}

/// PlayCanvas's 3 × 3 filter of a depth map (four linear compare reads): the lit share at `uv`, depth `z`.
fn shadow_pcf3(uv_in: vec2f, z: f32) -> f32 {
    let size = frame.sun_map.x;
    let inv = 1.0 / size;
    let uv = uv_in * size;
    let base_temp = floor(uv + 0.5);
    let s = uv.x + 0.5 - base_temp.x;
    let t = uv.y + 0.5 - base_temp.y;
    let base = (base_temp - vec2f(0.5)) * inv;
    let uw0 = 3.0 - 2.0 * s;
    let uw1 = 1.0 + 2.0 * s;
    let vw0 = 3.0 - 2.0 * t;
    let vw1 = 1.0 + 2.0 * t;
    let u0 = ((2.0 - s) / uw0 - 1.0) * inv + base.x;
    let u1 = (s / uw1 + 1.0) * inv + base.x;
    let v0 = ((2.0 - t) / vw0 - 1.0) * inv + base.y;
    let v1 = (t / vw1 + 1.0) * inv + base.y;
    var sum = uw0 * vw0 * textureSampleCompareLevel(sun_map, cmp_smp, vec2f(u0, v0), z);
    sum += uw1 * vw0 * textureSampleCompareLevel(sun_map, cmp_smp, vec2f(u1, v0), z);
    sum += uw0 * vw1 * textureSampleCompareLevel(sun_map, cmp_smp, vec2f(u0, v1), z);
    sum += uw1 * vw1 * textureSampleCompareLevel(sun_map, cmp_smp, vec2f(u1, v1), z);
    return sum / 16.0;
}

/// The share of the sun that reaches `world` (1: all of it): the sun map read a little out along the mesh's
/// normal `ng`, lit outside the map and fading to lit over the last of its radius². The map is reversed-Z (1
/// nearest the sun, cleared to 0) and `cmp_smp` compares greater-or-equal with linear filtering.
fn sun_shadow(world: vec3f, ng: vec3f) -> f32 {
    let lift = frame.sun_map.y * saturate(1.0 - dot(ng, frame.sun_dir.xyz));
    let c = frame.sun_proj * vec4f(world + ng * lift, 1.0);
    let fade = smoothstep(1.0 - frame.sun_map.z, 1.00000012, saturate(dot(c.xy, c.xy)));
    // No map, or past its edge: lit, without the four reads (PERF-1: the wide view's main pass 6 % shorter. Other
    // skips of reads behind a branch, tried there, were slower than the reads: measure build against build).
    if (frame.sun_dir.w <= 0.0 || fade >= 1.0) {
        return 1.0;
    }
    let lit = shadow_pcf3(c.xy * vec2f(0.5, -0.5) + 0.5, saturate(c.z) + 0.0001);
    return mix(1.0, mix(lit, 1.0, fade), frame.sun_dir.w);
}

/// PlayCanvas's Blinn highlight (normalised) of a light whose half vector with the eye is `h`.
fn blinn(gloss: f32, n: vec3f, h: vec3f) -> f32 {
    let power = max(exp2(gloss * 11.0), 0.0001);
    return pow(max(dot(h, n), 0.0), power) * (power + 2.0) / 8.0;
}

/// The light before any light source: the sky's fill and ambient, and its reflection.
fn light_start(s: Surface) -> Light {
    var l: Light;
    let spec = specularity(s);
    l.fill = fill_sky(s.n);
    l.direct = vec3f(0.0);
    l.ambient = ambient_sky(s.n) * (1.0 - spec);
    l.specular = vec3f(0.0);
    l.reflection = reflected_sky(reflect(-s.v, s.n), s.gloss) * lagarde(s);
    return l;
}

/// Lagarde's term, the share of what is around a surface it reflects: F0 + (max(gloss, F0) - F0) · (1 - n·v)⁵.
fn lagarde(s: Surface) -> vec3f {
    let f0 = max(specularity(s), vec3f(0.001));
    let slant = pow5(1.0 - saturate(dot(s.v, s.n)));
    return f0 + (max(vec3f(s.gloss), f0) - f0) * slant;
}

/// Adds a light: `to` towards it (unit), `colour` its light on a surface square on to it here (shadowed, fallen off).
/// A row with `OWN_LIGHT` (residents, quilts: H-02) gives each light's diffuse share and highlight itself, as today's
/// per-material `lightDiffuseLambertPS` and `lightSpecularBlinnPS` do: `own_diffuse(s, to)`, `own_shine(s, to, h, c)`.
fn light_from(l: ptr<function, Light>, s: Surface, to: vec3f, colour: vec3f) {
#if OWN_LIGHT
    let c = colour * own_diffuse(s, to);
#else
    let c = colour * max(dot(s.n, to), 0.0);
#endif
    (*l).direct += c;
    let h = normalize(to + s.v);
    let spec = specularity(s);
#if OWN_LIGHT
    let shine = own_shine(s, to, h, c);
#else
    let shine = blinn(s.gloss, s.n, h);
#endif
    (*l).specular += c * shine * (spec + (1.0 - spec) * pow5(1.0 - saturate(dot(s.v, h))));
}

/// Adds the sun (or the moon) with its cast shadow, `share` of it (1 out of doors; a room's share of the sky's light
/// and a basement's are H-03's).
fn light_sun(l: ptr<function, Light>, s: Surface, share: f32) {
    light_from(l, s, frame.sun_dir.xyz, frame.sun_colour.rgb * (share * sun_shadow(s.world, s.ng) * cloud_shade(s.world)));
}

/// The share of the sun a cloud's shadow leaves at `world` (today's shaders/clouds.ts: the map read where the point
/// stands, PlayCanvas's x and z, the game's z mirrored; `frame.cloud.w` 0 at night, on Low and with `noclouds`).
fn cloud_shade(world: vec3f) -> f32 {
    let uv = vec2f(world.x, -world.z) * frame.cloud.z + frame.cloud.xy;
    return 1.0 - frame.cloud.w * textureSampleLevel(cloud_map, smp, uv, 0.0).r;
}

/// The surface's colour under `l`: occlusion, the look's units, PBR or the soft ramp, then the emission and the haze;
/// or what `frame.look.z` asks for instead (the base colour, the normal: no light, no haze).
fn light_end(l: Light, s: Surface) -> vec3f {
    return light_look(light_pbr(l, s), l, s);
}

/// The light that falls on the surface (the fill and the direct light), occluded: what the diffuse colour takes.
fn light_falling(l: Light, s: Surface) -> vec3f {
    return (l.fill * s.contact + l.direct * mix(1.0, s.contact, frame.look.w)) * s.ao;
}

fn diffuse_colour(s: Surface) -> vec3f {
    return s.albedo * ((1.0 - s.metal) * DIELECTRIC);
}

/// The plain PBR colour under `l`: diffuse, ambient, highlights in the look's units, reflection. (A finish's layers
/// go over it before `light_look`: `surface.wgsl`.)
fn light_pbr(l: Light, s: Surface) -> vec3f {
    // Contact shading is for the light that falls on a surface: highlights and reflections keep theirs, or a tap a
    // hand from the wall, which is all reflection, goes black.
    let shine = s.ao * s.contact / max(s.contact, 0.05);
    let diffuse = diffuse_colour(s);
    return diffuse * light_falling(l, s) + diffuse * l.ambient * (s.ao * s.contact)
        + (l.specular * frame.look.y + l.reflection) * shine;
}

/// `pbr` as shown: PBR or the soft ramp, then the emission and the haze; or what `frame.look.z` asks for instead
/// (the base colour, the normal: no light, no haze).
fn light_look(pbr: vec3f, l: Light, s: Surface) -> vec3f {
    let mode = u32(frame.look.z) & 3u;
    if (mode == 1u) {
        return shown(max(base_colour(s), vec3f(0.0)));
    }
    if (mode == 2u) {
        return shown(pow(s.n * 0.5 + 0.5, vec3f(2.2)));
    }
    var colour = pbr;
    if (frame.look.x > 0.5) {
        colour = soft_look(pbr, diffuse_colour(s) * light_falling(l, s), base_colour(s), dot(s.n, s.v), s.saturation);
    }
    return shown(fogged(colour + s.emissive, s.world));
}

/// The surface's colour under the sky and the sun: out of doors, or in a room by day with no room light yet.
fn lit(s: Surface) -> vec3f {
    var l = light_start(s);
    light_sun(&l, s, 1.0);
    return light_end(l, s);
}
