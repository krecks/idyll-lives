// The lot's surfaces: house, placed things, cut-outs, decals, glass, glows, films (RUST-PLAN.md 3; H-04's file;
// today's shaders/surface.ts, cutout.ts, envBrdf.ts's room picture, softLook.ts's layers in the combine).
//
// A lit surface's colour: its material row's albedo map × the entry's colour × the vertex colour × the instance's
// (all sRGB but the entry's, decoded by pow 2.2; with `FLAG_TINT_WHITE` the instance's only where the vertex colour
// is white: a parked car's paint), then a pattern (`MAT_STRIPES`, `MAT_WHITEWASH`); roughness and metalness the row's
// times its ARM map's (or from the vertex alpha: `MAT_FINISH_IN_ALPHA`, a street's plain finishes in one draw), the
// AO map's share; a plain metal's reflection never goes down (`MAT_PLAIN`); in a room of the lot in view the
// reflection is the room's picture, not the sky; a finish's layers (sheen, clear coat: the row's `sheen` and `coat`,
// left at zero on Low and with `?diag=nolayers`, `lot.rs`) over the PBR colour before the look. Cut-outs keep their
// leaves at every distance with a one-pixel edge, by alpha to coverage where the scene is multisampled. Glass keeps
// its highlights and reflections where it is see-through. Decals (road paint) are drawn a little towards the eye.
// Glows and films are unlit.
//
// The rooms' and the underground's light, the cutaway and the preview's wall hole are H-03's (`rooms.wgsl`,
// `cutaway.wgsl`).
//@ pipeline house passes=main,mirror,prepass,sun,lamp vertex=house
//@ pipeline house_preview passes=main,mirror vertex=house defines=PREVIEW later
//@ pipeline object passes=main,mirror,prepass,sun,lamp
//@ pipeline object_cutout passes=main,mirror,prepass,sun,lamp cutout cull=none
//@ pipeline decal passes=main,mirror bias=2,2
//@ pipeline glass passes=main,mirror blend=alpha depth=write defines=GLASS
//@ pipeline house_glass passes=main,mirror vertex=house blend=alpha depth=write defines=GLASS
//@ pipeline glow passes=main,mirror blend=add cull=none bias=4,0 defines=GLOW
//@ pipeline film passes=main blend=alpha defines=FILM later
#include "lib/vertex.wgsl"
// (Depth passes carry no light: their modules stay small.)
#if PASS_COLOR && !GLOW && !FILM
#include "rooms.wgsl"
#include "lamps.wgsl"
#elif PASS_COLOR
#include "fog.wgsl"
#endif

#if CUTOUT
/// Off where MSAA takes the cover as a sample mask (a preset value: one compile each, RUST-PLAN.md 2.2).
override ALPHA_TEST: bool = true;
#endif

/// The material row's flags (`layers.w`; `lot.rs` `mat`).
const MAT_PLAIN: u32 = 1u;
const MAT_FINISH_IN_ALPHA: u32 = 2u;
const MAT_STRIPES: u32 = 4u;
const MAT_WHITEWASH: u32 = 8u;
const MAT_PLANAR_UV: u32 = 16u;
const MAT_CLASSIC: u32 = 32u;
/// The instance's colour only where the vertex colour is white (`gpu::instances::flags::TINT_WHITE`).
const FLAG_TINT_WHITE: u32 = 128u;
/// Under this a vertex colour's channel is not white: 255 is 1, 254 under it.
const WHITE: f32 = 0.998;

struct VsOut {
    @builtin(position) clip: vec4f,
    @location(0) world: vec3f,
    @location(1) normal: vec3f,
    // The vertex colour as stored (sRGB; a plain finish's code in alpha).
    @location(2) colour: vec4f,
    @location(3) uv: vec2f,
    @location(4) @interpolate(flat) slot: u32,
    // The instance's colour where it applies (sRGB), else white; a glow's: x its strength past its colour.
    @location(5) tint: vec4f,
    // 1: the lamps light it (no `FLAG_NO_LAMPS`: the landscape and the street are kept out of them).
    @location(6) @interpolate(flat) lamps: u32,
}

/// A glow's strength past its colour (`LAMP_GLASS` for a lamp's glass): 256ths in `extra`'s high 16 bits, 0 for 1
/// (an 8-bit instance colour stops at 1; `lot::glow_extra`).
fn glow_strength(extra: u32) -> f32 {
    return max(1.0, select(1.0, f32(extra >> 16u) / 256.0, (extra >> 16u) != 0u));
}

@vertex
fn vs(v: VertexIn) -> VsOut {
    let i = instance_at(v.instance);
    var l = local_vertex(v);
#if WIND && PASS_COLOR
    // A plant (`wind.wgsl`): moved by the wind and sunk in the veil; still in the shadow passes.
    l.pos = plant_moved(i, l.pos, WIND_KIND);
#endif
    var o: VsOut;
    o.world = transform_point(i, l.pos);
    o.normal = transform_normal(i, l.normal);
    o.slot = l.slot + (i.extra & 0xffu);
    o.uv = l.uv;
    if ((materials[o.slot].layers.w & MAT_PLANAR_UV) != 0u) {
        o.uv = l.pos.xz;
    }
    var tint = unpack_colour(i.colour);
    if ((i.flags & FLAG_TINT_WHITE) != 0u && min(l.colour.r, min(l.colour.g, l.colour.b)) < WHITE) {
        tint = vec4f(1.0);
    }
    o.colour = l.colour;
    o.tint = tint;
#if LEAVES && PASS_COLOR
    o.colour = leaf_tinted(i, l.colour, o.normal, frame.sky.w);
    // (The cards' bake keeps how much of its plant's tint each leaf takes: `plants/bake.rs`, the surface picture's blue.)
    if ((u32(frame.look.z) & 3u) == 3u) {
        o.tint.a = leaf_share(pow(max(l.colour.rgb, vec3f(0.0)), vec3f(2.2)));
    }
#endif
#if GLOW
    // The instance's colour times the glow's (its alpha up to 1 too); what is past 1 multiplies the emission.
    o.colour = l.colour * tint;
    o.tint = vec4f(glow_strength(i.extra));
#endif
    o.lamps = u32((i.flags & FLAG_NO_LAMPS) == 0u);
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

/// A material's layer in the small map array has this bit (`lot.rs` `SMALL`).
const MAP_SMALL: u32 = 0x10000u;

/// A map (albedo, normal or ARM) read at its layer of its array, by `uv`'s change across a pixel (`dx`, `dy`: taken
/// before any branch on a varying, so the read may stand under one).
fn map_at(layer: u32, uv: vec2f, dx: vec2f, dy: vec2f) -> vec4f {
    if ((layer & MAP_SMALL) != 0u) {
        return textureSampleGrad(small_maps, smp, uv, layer & 0xFFFFu, dx, dy);
    }
    return textureSampleGrad(big_maps, smp, uv, layer, dx, dy);
}

/// The side of a layer's array in texels.
fn map_side(layer: u32) -> f32 {
    return f32(select(textureDimensions(big_maps).x, textureDimensions(small_maps).x, (layer & MAP_SMALL) != 0u));
}

#if CUTOUT
/// A cut-out's alpha made to hold (today's cutout.ts): raised a quarter of itself for each mip level the map is drawn
/// at (`texel`: the uv in the map's texels), gone within 2.4 m of the eye in the colour passes, then stretched by its
/// own change across a pixel to an edge one pixel wide. Derivatives in uniform flow: call it before any branch.
fn cutout_alpha(alpha_in: f32, texel: vec2f, world: vec3f) -> f32 {
    let dx = dpdx(texel);
    let dy = dpdy(texel);
    let level = max(0.0, 0.5 * log2(max(dot(dx, dx), dot(dy, dy))));
    var alpha = alpha_in * (1.0 + 0.25 * level);
#if PASS_COLOR
    alpha *= smoothstep(1.2, 2.4, distance(frame.eye.xyz, world));
#endif
    return clamp((alpha - 0.5) / max(fwidth(alpha), 0.0001) + 0.5, 0.0, 1.0);
}

/// The test's threshold: the entry's `cutout` (0.5 where the row has none), at most 1/8 under alpha to coverage.
fn cutout_at(mat: Material) -> f32 {
    let cut = select(0.5, mat.rough_metal.w, mat.rough_metal.w > 0.0);
#if PASS_COLOR
    return select(min(cut, 0.125), cut, ALPHA_TEST);
#else
    return cut;
#endif
}
#endif

#if PASS_COLOR && !GLOW && !FILM
/// Wallpaper's faint stripes 12.5 cm apart along the wall (by world position: walls along x and z alike), fading where
/// they would be finer than a pixel or two. `at`: (x + z) · 8, `width`: its `fwidth`.
fn stripes(albedo: vec3f, at: f32, width: f32) -> vec3f {
    let fade = clamp(1.5 - width * 3.0, 0.0, 1.0);
    return albedo * (1.0 - 0.12 * fade * smoothstep(0.35, 0.65, 0.5 + 0.5 * cos(6.2831853 * at)));
}

/// Wood limed pale, its grain still showing.
fn whitewash(albedo: vec3f) -> vec3f {
    return vec3f(1.0) - (vec3f(1.0) - mix(albedo, vec3f(dot(albedo, vec3f(0.3, 0.59, 0.11))), 0.3)) * 0.65;
}

/// The unit picture of a room a glossy thing reflects along `dir` (envBrdf.ts `ROOM`): its walls and ceiling 1, its
/// floor 0.45, turning over half the direction's height; `room_around` gives it the room's light.
fn room_picture(dir: vec3f) -> f32 {
    return mix(0.45, 1.0, smoothstep(-0.5, 0.5, dir.y));
}

/// What a room's walls give back of the light that reaches the surface (`ROOM.wall`).
fn room_around(l: Light, s: Surface) -> vec3f {
    return (light_falling(l, s) + l.ambient * (s.ao * s.contact)) * 0.7;
}

/// A finish's layers (today's PlayCanvas sheen and clear coat lobes, `materials.ts` `layer`).
struct Layers {
    /// The sheen's colour (linear; black: none) and its roughness, taken as PlayCanvas's sheen gloss is (as it is).
    sheen: vec3f,
    sheen_rough: f32,
    /// The clear coat (0: none) and its gloss.
    coat: f32,
    coat_gloss: f32,
    /// The lights' highlights in each (not yet in the look's units).
    sheen_light: vec3f,
    coat_light: vec3f,
}

fn layers_of(mat: Material) -> Layers {
    var ly: Layers;
    ly.sheen = mat.sheen.rgb;
    ly.sheen_rough = mat.sheen.w + 0.0000001;
    ly.coat = mat.coat.x;
    ly.coat_gloss = 1.0 - mat.coat.y + 0.0000001;
    ly.sheen_light = vec3f(0.0);
    ly.coat_light = vec3f(0.0);
    return ly;
}

fn coat_fresnel(cos_theta: f32) -> f32 {
    return 0.04 + 0.96 * pow5(1.0 - saturate(cos_theta));
}

/// Adds a light to the layers (`to` towards it, `colour` its light square on): the sheen's Charlie lobe and the
/// coat's Blinn on the mesh's own normal, as PlayCanvas's `getLightSpecularSheen` and clear coat have them.
fn layers_from(ly: ptr<function, Layers>, s: Surface, to: vec3f, colour: vec3f) {
    let c = colour * max(dot(s.n, to), 0.0);
    let h = normalize(to + s.v);
    let r = (*ly).sheen_rough;
    let inv = 1.0 / (r * r);
    let cos2h = pow(max(dot(s.n, h), 0.0), 2.0);
    let d = (2.0 + inv) * pow(max(1.0 - cos2h, 0.0078125), inv * 0.5) / 6.2831853;
    let nv = max(dot(s.n, s.v), 0.000001);
    let nl = max(dot(s.n, to), 0.000001);
    (*ly).sheen_light += c * (d / (4.0 * (nl + nv - nl * nv)));
    (*ly).coat_light += c * blinn((*ly).coat_gloss, s.ng, h) * coat_fresnel(dot(s.v, h));
}

/// A light on a layered surface: on the surface and on its layers (R-07's lamps call this for such a surface).
fn light_layered_from(l: ptr<function, Light>, ly: ptr<function, Layers>, s: Surface, to: vec3f, colour: vec3f) {
    light_from(l, s, to, colour);
    layers_from(ly, s, to, colour);
}

/// `pbr` under the layers (PlayCanvas's `combineColor`): the sheen over it, then the coat; their highlights in the
/// look's units; their reflections the sky's, or in a room (`room`) its picture as bright as the room's light.
fn layered(pbr: vec3f, l: Light, ly: Layers, s: Surface, room: bool) -> vec3f {
    var ret = pbr;
    let units = frame.look.y;
    let around = select(vec3f(1.0), room_around(l, s), room);
    let sheen_max = max(ly.sheen.r, max(ly.sheen.g, ly.sheen.b));
    if (sheen_max > 0.0) {
        let g = ly.sheen_rough;
        let nv = dot(s.n, s.v);
        let a = select(-8.48 * g * g + 14.3 * g - 9.95, -339.2 * g * g + 161.4 * g - 25.9, g < 0.25);
        let b = select(1.97 * g * g - 3.27 * g + 0.72, 44.0 * g * g - 23.7 * g + 3.26, g < 0.25);
        let dg = exp(a * nv + b) + select(0.1 * (g - 0.25), 0.0, g < 0.25);
        let sky = select(reflected_sky(s.n, 0.0), vec3f(1.0), room);
        let reflection = sky * saturate(dg) * around;
        ret = ret * (1.0 - sheen_max * 0.157) + (ly.sheen_light * units + reflection) * ly.sheen;
    }
    if (ly.coat > 0.0) {
        let dir = reflect(-s.v, s.ng);
        let f = coat_fresnel(dot(s.v, s.ng));
        let sky = select(reflected_sky(dir, ly.coat_gloss), vec3f(room_picture(dir)), room);
        let reflection = sky * f * around;
        ret = ret * (1.0 - f * ly.coat) + (ly.coat_light * units + reflection) * ly.coat;
    }
    return ret;
}

#if CUTOUT
// A cut-out's cover as its sample mask: the scene's `rg11b10ufloat` has no alpha for alpha to coverage to read
// (WebGPU refuses the pipeline). As many of the 4 samples as the alpha's share; all of them under the alpha test.
struct Cut {
    @location(0) colour: vec4f,
    @builtin(sample_mask) mask: u32,
}

@fragment
fn fs(in: VsOut, @builtin(front_facing) front: bool) -> Cut {
    let colour = shade(in, front);
    return Cut(colour, select((1u << u32(colour.a * 4.0 + 0.5)) - 1u, 0xfu, ALPHA_TEST));
}
#else
@fragment
fn fs(in: VsOut, @builtin(front_facing) front: bool) -> @location(0) vec4f {
    return shade(in, front);
}
#endif

fn shade(in: VsOut, front: bool) -> vec4f {
    let mat = materials[in.slot];
    let flags = mat.layers.w;
    let uv = in.uv * mat.uv.xy + mat.uv.zw;
    // The derivatives taken before any branch on a varying (Tint's uniformity rule, RUST-PLAN.md 3).
    let dp1 = dpdx(in.world);
    let dp2 = dpdy(in.world);
    let duv1 = dpdx(uv);
    let duv2 = dpdy(uv);
    let base = map_at(mat.layers.x, uv, duv1, duv2);
    let bump = map_at(mat.layers.y, uv, duv1, duv2).xyz * 2.0 - 1.0;
    // (Layer 0: no ARM map, the scalars alone.)
    let arm = select(vec3f(1.0), map_at(mat.layers.z, uv, duv1, duv2).rgb, mat.layers.z != 0u);
    let stripe_at = (in.world.x + in.world.z) * 8.0;
    let stripe_width = fwidth(stripe_at);
    let in_alpha = (flags & MAT_FINISH_IN_ALPHA) != 0u;
    // (With MSAA a pixel's centre off a far sliver's edge has the vertex colour extrapolated far past 0..1: a white
    // speck on small things in the town view. Kept in 0..1; at the centroid instead the edges differ from the TS's.)
    let vertex = saturate(in.colour);
    var alpha = base.a * select(vertex.a, 1.0, in_alpha);
#if PREVIEW
    // (Build mode's preview stands in for this stretch of the house's wall.)
    if (in_wall_hole(in.world)) {
        discard;
    }
#endif
#if CUTOUT
    alpha = cutout_alpha(alpha, uv * map_side(mat.layers.x), in.world);
    if (alpha < cutout_at(mat)) {
        discard;
    }
    // (A leaf card's normals are its crown's, the same seen from behind.)
    let normal = normalize(in.normal);
#else
    let normal = normalize(in.normal) * select(-1.0, 1.0, front);
#endif
    var s = surface_at(in.world, normal);
    s.n = bumped(normal, bump, mat.rough_metal.z, dp1, dp2, duv1, duv2);
    // (The shiny reflection's level from this pixel's footprint: derivatives, here in uniform flow.)
    sky_shiny = sky_level(reflect(-s.v, s.n));
    // Colour maps are not sRGB formats, and vertex and instance colours are sRGB: all decoded by pow 2.2.
    var albedo = decode_colour(base.rgb) * decode_colour(vertex.rgb) * decode_colour(in.tint.rgb) * mat.colour.rgb;
    if ((flags & MAT_STRIPES) != 0u) {
        albedo = stripes(albedo, stripe_at, stripe_width);
    }
    if ((flags & MAT_WHITEWASH) != 0u) {
        albedo = whitewash(albedo);
    }
    s.albedo = albedo;
    var rough = mat.rough_metal.x * arm.g;
    s.metal = mat.rough_metal.y * arm.b;
    if (in_alpha) {
        // `encodeFinish`: alpha from 0.5 a metal, the rest twice the roughness.
        let finish = vertex.a;
        s.metal = step(0.5, finish);
        rough = clamp((finish - 0.5 * step(0.5, finish)) * 2.0, 0.03, 1.0);
    }
    s.gloss = 1.0 - rough + 0.0000001;
    s.ao = arm.r;
#if WIND
    // (No contact shading among leaves and twigs: today's `withoutContact`.)
    s.contact = 1.0;
#else
    s.contact = contact_at(in.clip);
#endif
    s.emissive = mat.emissive.rgb;

    let here = room_here(s.world, s.n);
    var sun_share = 1.0;
    var l = light_room_sky(s, here, &sun_share);
    if (in.lamps != 0u) {
        light_lamps(&l, s, here);
    }
    // A plain metal reflects no ground: a reflection that would go down goes up instead, flattened to the horizon.
    let dir = reflect(-s.v, s.n);
    if ((flags & MAT_PLAIN) != 0u && s.metal >= 0.5 && dir.y < 0.0) {
        l.reflection = reflected_sky(normalize(vec3f(dir.x, dir.y * -0.3, dir.z)), s.gloss) * lagarde(s);
    }
    var ly = layers_of(mat);
    let sun = frame.sun_colour.rgb * (sun_share * sun_shadow(s.world, s.ng) * cloud_shade(s.world));
    light_layered_from(&l, &ly, s, frame.sun_dir.xyz, sun);
    let room = here >= 2u;
    // (What a see-through thing's opacity takes of its reflection: in a room the room's unit picture, as PlayCanvas
    // has it there, before the room's light.)
    var mirrored = l.reflection;
    if (room) {
        mirrored = room_picture(dir) * lagarde(s);
        l.reflection = mirrored * room_around(l, s);
    }
    let pbr = layered(light_pbr(l, s), l, ly, s, room);
    var colour = light_look(pbr, l, s);
#if WIND
    // The trees' cards' bake (`plants/bake.rs`; today's `GAME_DIAG_SURFACE`): the occlusion, the glossiness and the
    // leaf's share of its plant's tint, as they are.
    if ((u32(frame.look.z) & 3u) == 3u) {
#if LEAVES
        let share = in.tint.a;
#else
        let share = 0.0;
#endif
        colour = shown(pow(vec3f(s.ao, s.gloss, share), vec3f(2.2)));
    }
#endif
    if ((flags & MAT_CLASSIC) != 0u) {
        // (Plain PBR in every look and view: the dev pages' lawn.)
        colour = shown(fogged(pbr + s.emissive, s.world));
    }
#if GLASS
    // See-through, its highlights and reflections kept (PlayCanvas's `opacityFadesSpecular` off). Its fronts only,
    // and written to the depth, as today's glass is: a table top's far side or the shelf under it would lay a
    // second sheet over the first.
    var shine = dot(l.specular + mirrored, LUM);
    if (frame.look.z >= 4.0) {
        // (The views that show the colour itself take it decoded, as PlayCanvas does drawing onto the canvas.)
        shine = pow(shine, 2.2);
    }
    alpha = clamp(alpha + shine, 0.0, 1.0);
#endif
    return vec4f(colour, alpha);
}
#elif PASS_COLOR
/// Glows and films: unlit. A glow's colour (the glow's times the instance's, linearised once more as the look was
/// tuned) at its strength, added on top out of the haze; a film's (the vertex's times the instance's) blended by its
/// alpha in the haze.
@fragment
fn fs(in: VsOut) -> @location(0) vec4f {
#if GLOW
    return vec4f(shown(decode_colour(in.colour.rgb) * in.tint.x * min(in.colour.a, 1.0)), 1.0);
#else
    let c = in.colour * in.tint;
    return vec4f(shown(fogged(decode_colour(c.rgb), in.world)), c.a);
#endif
}
#elif CUTOUT
@fragment
fn fs(in: VsOut) {
    let mat = materials[in.slot];
    let uv = in.uv * mat.uv.xy + mat.uv.zw;
    let base = map_at(mat.layers.x, uv, dpdx(uv), dpdy(uv));
    let alpha = cutout_alpha(base.a * in.colour.a, uv * map_side(mat.layers.x), in.world);
    if (alpha < cutout_at(mat)) {
        discard;
    }
}
#endif
