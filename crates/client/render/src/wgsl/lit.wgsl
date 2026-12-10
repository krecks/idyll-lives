// The lit core: the light on a surface, with the intermediate terms the look hooks into kept apart (`Light`: the sky's
// fill, the direct light, the ambient, the highlights, the reflection):
//
// - a light of colour c lights a surface to albedo · c · n·l (Lambert without 1 / π: `units.rs` SUN_UNITS has it);
// - its highlight is Blinn's (the game's materials shine by it) times the full Schlick term of v·h,
//   times `frame.look.y` (SPECULAR_UNITS);
// - the sky's fill is a hemispheric light, `mix(ground, sky, n·dir · 0.5 + 0.5)`, counted as direct light;
// - the sky's ambient is its nine harmonics less the surface's specularity;
// - the sky's reflection rises at a slant by Lagarde's roughness-aware Schlick;
// - the diffuse colour is the base colour less a dielectric's reflectance (× 0.96) and less its metal;
// - the AO map occludes the direct light as well as the ambient; contact shading the fill and the ambient in
//   full, direct light by `frame.look.w` of it, the highlights and reflections not at all;
// - then the soft ramp (`soft.wgsl`) or plain PBR, the emission, the haze (`fog.wgsl`).
//
// A surface's fragment stage fills a `Surface` and calls `lit`; one with its own lights or shares (rooms and lamps,
// residents, finish layers) calls the parts: `light_start`, `light_from`, `light_sun`, `light_end` (itself `light_pbr`,
// then `light_look`: a finish's layers go between the two).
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
    /// The soft look's saturation (1.15; skin has its own) and grazing rim weight (subtle on flat surfaces, stronger on residents and leaves).
    saturation: f32,
    rim: f32,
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
    s.rim = 0.10;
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

/// A normal map's texel `t` (-1..1) at `strength` on the mesh's normal `n`: x and y scaled, z left (`normalize(t · (b,
/// b, 1))`, as the textures were tuned), in the frame the surface's and the uv's screen derivatives give (no tangents
/// in the vertex formats). The derivatives are the caller's, taken before any branch on a varying.
fn bumped(n: vec3f, t: vec3f, strength: f32, dp1: vec3f, dp2: vec3f, duv1: vec2f, duv2: vec2f) -> vec3f {
    let m = normalize(t * vec3f(strength, strength, 1.0));
    let dp2perp = cross(dp2, n);
    let dp1perp = cross(n, dp1);
    let tangent = dp2perp * duv1.x + dp1perp * duv2.x;
    let bitangent = dp2perp * duv1.y + dp1perp * duv2.y;
    let denom = max(dot(tangent, tangent), dot(bitangent, bitangent));
    let inv = select(inverseSqrt(denom), 0.0, denom == 0.0);
    // The maps were tuned in the frame (-T, B, n) of render space, the game's mirrored in z; the mirror
    // turns both cross products once more: (T, -B, n) here.
    return normalize((tangent * m.x - bitangent * m.y) * inv + n * m.z);
}

/// `ao.wgsl`'s `EDGE`: texels this share of the fragment's depth off it give it none of their shade.
const CONTACT_EDGE: f32 = 0.015;

/// Contact shading's share of the light at a fragment (`@builtin(position)`, its w 1 / the depth): 1 where nothing is
/// near.
fn contact_at(position: vec4f) -> f32 {
    // The half-size map's four texels round the fragment, clamped half a texel in from its edges as a clamping sampler
    // would be (`smp` repeats), weighted as a linear filter would and by how near each texel's depth is to the
    // fragment's: a half-size texel on a thin thing (a tap, a bottle) gives nothing to the wall behind it, which would
    // ring it with light, nor the wall's to it. None near: the linear filter's (the "no contact" texel: 1).
    let size = vec2f(textureDimensions(ao_map));
    let uv = clamp(position.xy * frame.pixel.xy, 0.5 / size, 1.0 - 0.5 / size);
    // (A gather's order: (0, 1), (1, 1), (1, 0), (0, 0) of the footprint.)
    let shade = textureGather(0, ao_map, smp, uv);
    let code = textureGather(1, ao_map, smp, uv) + textureGather(2, ao_map, smp, uv) / 255.0;
    let f = fract(uv * size - 0.5);
    let linear = vec4f((1.0 - f.x) * f.y, f.x * f.y, f.x * (1.0 - f.y), (1.0 - f.x) * (1.0 - f.y));
    let depth = 1.0 / position.w;
    let off = (1.0 / code - 1.0 - depth) / (CONTACT_EDGE * depth);
    let w = linear * max(vec4f(0.0), 1.0 - off * off);
    let total = w.x + w.y + w.z + w.w;
    if (total < 1e-3) {
        return dot(shade, linear);
    }
    return dot(shade, w) / total;
}

/// The sky's ambient light on a surface facing `n` (nine harmonics).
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

/// The sky atlas' side.
const SKY_ATLAS: f32 = 512.0;
const SKY_PI: f32 = 3.141592653589793;

/// The shiny reflection's level for this pixel (`sky_level`), set by a fragment stage in uniform flow; 0 (the
/// sharpest) where none is. With it the direction it was taken for and its uv, which `reflected_sky` then reuses.
var<private> sky_shiny: f32 = 0.0;
var<private> sky_shiny_dir: vec3f = vec3f(0.0);
var<private> sky_shiny_uv: vec2f = vec2f(0.0);

/// The equirect (u, v) of a direction, v = 0 straight up.
fn sky_uv(dir: vec3f) -> vec2f {
    let a = select(0.0, atan2(dir.x, dir.z), any(dir.xz != vec2f(0.0)));
    return vec2f(a / (2.0 * SKY_PI) + 0.5, 0.5 - asin(clamp(dir.y, -1.0, 1.0)) / SKY_PI);
}

/// The shiny mip level of the sky seen along `dir`: derivatives, so in uniform flow only (`sky_shiny`).
/// (Its second read takes `fract` of the uv in texels.)
fn sky_level(dir: vec3f) -> f32 {
    sky_shiny_dir = dir;
    sky_shiny_uv = sky_uv(dir);
    let uv = sky_shiny_uv * SKY_ATLAS;
    let dx = dpdx(uv);
    let dy = dpdy(uv);
    let uv2 = vec2f(fract(uv.x + 0.5), uv.y);
    let dx2 = dpdx(uv2);
    let dy2 = dpdy(uv2);
    let maxd = min(max(dot(dx, dx), dot(dy, dy)), max(dot(dx2, dx2), dot(dy2, dy2)));
    return clamp(0.5 * log2(maxd) - 1.0, 0.0, 5.0);
}

/// A uv into an atlas rectangle (x, y, w, h as shares), a texel in from its edges.
fn sky_rect(uv: vec2f, rect: vec4f) -> vec2f {
    let seam = 1.0 / SKY_ATLAS;
    return vec2f(mix(rect.x + seam, rect.x + rect.z - seam, uv.x), mix(rect.y + seam, rect.y + rect.w - seam, uv.y));
}

/// A level's picture (the shiny levels along the diagonal, the rough ones down the left), decoded from RGBP after
/// the filtering.
fn sky_read(uv: vec2f, level: f32, shiny: bool) -> vec3f {
    let t = 1.0 / exp2(level);
    let at = sky_rect(uv, vec4f(select(0.0, 1.0 - t, shiny), 1.0 - t, t, t * 0.5));
    let raw = textureSampleLevel(sky_atlas, smp, at, 0.0);
    let c = raw.rgb * (-raw.a * 7.0 + 8.0);
    return c * c;
}

/// Gentle time-of-day chromatic shift for the prefiltered noon sky IBL, keeping midday neutral white.
fn sky_ibl_tint() -> vec3f {
    let lum = max(dot(frame.sky.rgb, LUM), 1e-3);
    let chroma = frame.sky.rgb / lum;
    let shift = clamp(chroma / vec3f(0.76, 0.96, 1.28), vec3f(0.6), vec3f(1.5));
    return mix(vec3f(1.0), shift, 0.45);
}

/// What the sky shows along `dir` to a surface of `gloss`, at the environment's strength: on the pre-filtered sky, the
/// shiny levels by the pixel's footprint (`sky_shiny`), the rough ones by the gloss.
fn reflected_sky(dir: vec3f, gloss: f32) -> vec3f {
    var uv = sky_shiny_uv;
    if (any(dir != sky_shiny_dir)) {
        uv = sky_uv(dir);
    }
    let level = saturate(1.0 - gloss) * 5.0;
    let il = floor(level);
    let il2 = floor(sky_shiny);
    let shiny = il == 0.0;
    var near = sky_read(uv, select(il, il2, shiny), shiny);
    if (shiny) {
        near = mix(near, sky_read(uv, il2 + 1.0, true), sky_shiny - il2);
    }
    var c = near;
    if (level > il) {
        c = mix(near, sky_read(uv, il + 1.0, false), level - il);
    }
    return c * frame.ground.w * sky_ibl_tint();
}

/// A 3 × 3 filter of a depth map (four linear compare reads): the lit share at `uv`, depth `z`.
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
    // 0 inside the circle inscribed in the map, to exactly 1 at its edge (smoothstep's upper edge 1 reaches 1).
    let fade = smoothstep(1.0 - frame.sun_map.z, 1.0, saturate(dot(c.xy, c.xy)));
    // No map, or past its edge: lit, without the four reads (PERF-1: the wide view's main pass 6 % shorter. Other
    // skips of reads behind a branch, tried there, were slower than the reads: measure build against build).
    if (frame.sun_dir.w <= 0.0 || fade >= 1.0) {
        return 1.0;
    }
    let lit = shadow_pcf3(c.xy * vec2f(0.5, -0.5) + 0.5, saturate(c.z) + 0.0001);
    return mix(1.0, mix(lit, 1.0, fade), frame.sun_dir.w);
}

/// The Blinn highlight (normalised) of a light whose half vector with the eye is `h`.
fn blinn(gloss: f32, n: vec3f, h: vec3f) -> f32 {
    let power = max(exp2(gloss * 11.0), 0.0001);
    return pow(max(dot(h, n), 0.0), power) * (power + 2.0) / 8.0;
}

/// GGX microfacet specular (NDF times Smith height-correlated visibility, scaled to the look's `SPECULAR_UNITS`).
fn ggx(gloss: f32, n: vec3f, v: vec3f, l: vec3f, h: vec3f) -> f32 {
    let r = clamp(1.0 - gloss, 0.04, 1.0);
    let a = r * r;
    let a2 = a * a;
    let nh = max(dot(n, h), 0.0);
    let nl = max(dot(n, l), 1e-4);
    let nv = max(dot(n, v), 1e-4);
    let denom = nh * nh * (a2 - 1.0) + 1.0;
    let d = a2 / (SKY_PI * denom * denom);
    let gv = nl * sqrt(nv * nv * (1.0 - a2) + a2);
    let gl = nv * sqrt(nl * nl * (1.0 - a2) + a2);
    let vis = 0.5 / max(gv + gl, 1e-4);
    return d * vis * SKY_PI;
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

/// Adds a light: `to` towards it (unit), `colour` its light on a surface square on to it here (shadowed, fallen off). A
/// row with `OWN_LIGHT` (residents, quilts) gives each light's diffuse share and highlight itself: `own_diffuse(s,
/// to)`, `own_shine(s, to, h, c)`.
fn light_from(l: ptr<function, Light>, s: Surface, to: vec3f, colour: vec3f) {
    light_add(l, s, to, colour, 1.0);
}

/// `light_from`, its highlight `highlights` of what it would be (0: a light that gives none).
fn light_add(l: ptr<function, Light>, s: Surface, to: vec3f, colour: vec3f, highlights: f32) {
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
    let shine = ggx(s.gloss, s.n, s.v, to, h);
#endif
    (*l).specular += c * (highlights * shine) * (spec + (1.0 - spec) * pow5(1.0 - saturate(dot(s.v, h))));
}

/// Adds the sun (or the moon) with its cast shadow, `share` of it (1 out of doors; a room's share of the sky's light
/// and a basement's are `rooms.wgsl`'s).
fn light_sun(l: ptr<function, Light>, s: Surface, share: f32) {
    light_from(l, s, frame.sun_dir.xyz, frame.sun_colour.rgb * (share * sun_shadow(s.world, s.ng) * cloud_shade(s.world)));
    // A preview studio's other lights (none in the game): no shadows.
    for (var i = 0u; i < u32(frame.extra[1].w); i++) {
        let to = frame.extra[2u * i];
        light_add(l, s, to.xyz, frame.extra[2u * i + 1u].rgb * share, to.w);
    }
}

/// The share of the sun a cloud's shadow leaves at `world` (the map read where the point stands, render space's x and
/// z, the game's z mirrored; `frame.cloud.w` 0 at night, on Low and with `noclouds`).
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
    // The reflection is occluded twice: whole, its weight (a) with its colour, and the look gives the contact back to
    // the colour alone. (Measured on the village: roofs, road and lawn were 1 to 3.5 of 255 lighter without it.)
    return diffuse * light_falling(l, s) + diffuse * l.ambient * (s.ao * s.contact)
        + l.specular * (frame.look.y * shine) + l.reflection * (shine * s.ao * s.contact);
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
        colour = soft_look(pbr, diffuse_colour(s) * light_falling(l, s), base_colour(s), dot(s.n, s.v), s.saturation, s.rim);
    }
    return shown(fogged(colour + s.emissive, s.world));
}

/// The surface's colour under the sky and the sun: out of doors, or in a room by day with no room light yet.
fn lit(s: Surface) -> vec3f {
    var l = light_start(s);
    light_sun(&l, s, 1.0);
    return light_end(l, s);
}
