// The landscape's ground (RUST-PLAN.md 3 "Town ground map and farmland map", "Dig"; R-13's file; today's
// `material.ground` with `shaders/fieldGround.ts`, `townGround.ts` and `grass.ts`' `GAME_PAD_MASK`): the terrain tiles
// and the lots' slabs, in the static vertex format, out of doors (no room's light, no lamps), without contact shading
// (as today's ground: the blades would shade it in blotches).
//
// - Its colour: the ground map's albedo × the vertex colour (the terrain's, sRGB) × the entry's colour; then where the
//   land is lawn (the vertex colour's alpha) the blades' look carried on past them (`lib/lawn_ground.wgsl`: today's
//   `GAME_GRASS_GROUND`, on the tiles and the slabs alike); then the farmland's map over the box its fields
//   reach (`ground.field_area`); then the town's ground map at altitude by the town view's blend (`ground.town.x`; 0:
//   not read). Both maps are premultiplied sRGB, their alpha where they have something; drawn by the path renderer
//   (`ground/paths.rs`), clamped at their edges.
// - On a land the town follows, nothing of an instance with `FLAG_PADS` (the terrain) is drawn inside a lot
//   (`pad_mask`, a byte a metre over `ground.pad_area`): its pad is a slab of its own. The pre-pass discards there too.
// - `DIG`: what is over a basement in view is dug away (`cutaway.wgsl` `dug`).
//
// The maps are read with `textureSampleGrad`, their derivatives taken before any branch on a varying.
//@ pipeline ground passes=main,prepass layout=ground
//@ pipeline ground_dig passes=main,prepass layout=ground defines=DIG later
#include "lib/vertex.wgsl"
#if PASS_COLOR
#include "lit.wgsl"
#include "lib/lawn_ground.wgsl"
#endif
#if DIG
#include "cutaway.wgsl"
#endif

/// The ground's block (`ground/mod.rs` `GroundBlock`).
struct Ground {
    // The pad mask's corner (game space, m) and its size (texels: a metre each).
    pad_area: vec4f,
    // The farmland's map: its corner (m) and 1 / its size (m).
    field_area: vec4f,
    // The town's ground map: its corner and 1 / its size.
    town_area: vec4f,
    // x: the town view's blend of the town's map (0: not read).
    town: vec4f,
}

// (Bindings 0 to 6 are the lawn's: `lib/lawn.wgsl`. With the scene's 8 the fragment stage samples 15 textures of the
// 16 a stage may.)
@group(3) @binding(7) var pad_mask: texture_2d<f32>;
@group(3) @binding(8) var field_map: texture_2d<f32>;
@group(3) @binding(9) var town_map: texture_2d<f32>;
@group(3) @binding(10) var map_smp: sampler;
@group(3) @binding(11) var<uniform> ground: Ground;

/// The terrain: not drawn inside a lot's pad (`ground/mod.rs` `FLAG_PADS`).
const FLAG_PADS: u32 = 1u << 12u;

struct VsOut {
    @builtin(position) clip: vec4f,
    @location(0) world: vec3f,
    @location(1) normal: vec3f,
    @location(2) colour: vec4f,
    @location(3) uv: vec2f,
    @location(4) @interpolate(flat) slot: u32,
    @location(5) @interpolate(flat) flags: u32,
}

@vertex
fn vs(v: VertexIn) -> VsOut {
    let i = instance_at(v.instance);
    let l = local_vertex(v);
    var o: VsOut;
    o.world = transform_point(i, l.pos);
    o.normal = transform_normal(i, l.normal);
    o.colour = l.colour;
    o.uv = l.uv;
    o.slot = l.slot + (i.extra & 0xffu);
    o.flags = i.flags;
    o.clip = frame.view_proj * vec4f(o.world, 1.0);
    if ((i.flags & FLAG_HIDDEN) != 0u) {
        o.clip = vec4f(0.0, 0.0, -2.0, 1.0);
    }
    return o;
}

/// Whether the pad mask is set at `at` (game space).
fn masked(at: vec2f) -> bool {
    let t = floor(at - ground.pad_area.xy);
    if (t.x < 0.0 || t.y < 0.0 || t.x >= ground.pad_area.z || t.y >= ground.pad_area.w) {
        return false;
    }
    return textureLoad(pad_mask, vec2i(t), 0).r > 0.5;
}

/// The terrain's pixel wholly inside a lot's pad (`pad_mask`; `reach`: half the pixel's footprint on the ground, m).
/// A pixel on a lot's edge is drawn whole: the discard is the pixel's, not each sample's, and a pixel half on the
/// slab would leave its other samples empty (the sky through a seam, every metre or two along each lot).
fn on_pad(world: vec3f, flags: u32, reach: vec2f) -> bool {
    if ((flags & FLAG_PADS) == 0u || !masked(world.xz)) {
        return false;
    }
    return masked(world.xz + vec2f(reach.x, reach.y)) && masked(world.xz - vec2f(reach.x, reach.y))
        && masked(world.xz + vec2f(reach.x, -reach.y)) && masked(world.xz - vec2f(reach.x, -reach.y));
}

/// Half a pixel's footprint on the ground at `world` (before any branch: Tint's uniformity rule).
fn footprint(world: vec3f) -> vec2f {
    return 0.5 * (abs(dpdx(world.xz)) + abs(dpdy(world.xz)));
}

#if PASS_COLOR
/// A material's layer in the small map array has this bit (`lot.rs` `SMALL`).
const MAP_SMALL: u32 = 0x10000u;

fn map_at(layer: u32, uv: vec2f, dx: vec2f, dy: vec2f) -> vec4f {
    if ((layer & MAP_SMALL) != 0u) {
        return textureSampleGrad(small_maps, smp, uv, layer & 0xFFFFu, dx, dy);
    }
    return textureSampleGrad(big_maps, smp, uv, layer, dx, dy);
}

/// `albedo` with a premultiplied sRGB map `m` laid over it by `share` of its alpha, where `uv` is inside it.
fn laid(albedo: vec3f, m: vec4f, uv: vec2f, share: f32) -> vec3f {
    let inside = step(0.0, uv.x) * step(0.0, uv.y) * step(uv.x, 1.0) * step(uv.y, 1.0);
    let c = pow(m.rgb / max(m.a, 0.001), vec3f(2.2));
    return mix(albedo, c, clamp(m.a, 0.0, 1.0) * inside * share);
}

@fragment
fn fs(in: VsOut, @builtin(front_facing) front: bool) -> @location(0) vec4f {
    let mat = materials[in.slot];
    let uv = in.uv * mat.uv.xy + mat.uv.zw;
    // The derivatives taken before any branch on a varying (Tint's uniformity rule, RUST-PLAN.md 3).
    let dp1 = dpdx(in.world);
    let dp2 = dpdy(in.world);
    let duv1 = dpdx(uv);
    let duv2 = dpdy(uv);
    let field_uv = (in.world.xz - ground.field_area.xy) * ground.field_area.zw;
    let town_uv = (in.world.xz - ground.town_area.xy) * ground.town_area.zw;
    let field_d = vec4f(dpdx(field_uv), dpdy(field_uv));
    let town_d = vec4f(dpdx(town_uv), dpdy(town_uv));
    let base = map_at(mat.layers.x, uv, duv1, duv2);
    let bump = map_at(mat.layers.y, uv, duv1, duv2).xyz * 2.0 - 1.0;
    let arm = select(vec3f(1.0), map_at(mat.layers.z, uv, duv1, duv2).rgb, mat.layers.z != 0u);
    let lawn_d = lawn_derivatives(in.world);
    let cover = lawn_cover(in.world);
    if (on_pad(in.world, in.flags, footprint(in.world))) {
        discard;
    }
#if DIG
    if (dug(in.world, in.flags)) {
        discard;
    }
#endif
    let normal = normalize(in.normal) * select(-1.0, 1.0, front);
    var s = surface_at(in.world, normal);
    s.n = bumped(normal, bump, mat.rough_metal.z, dp1, dp2, duv1, duv2);
    var albedo = decode_colour(base.rgb) * decode_colour(in.colour.rgb) * mat.colour.rgb;
    albedo = lawn_ground(albedo, in.world, in.colour, cover, lawn_d.xy, lawn_d.zw);
    // (Each map read only where it can show: the farmland's inside its box, the town's in the town view. Grad reads,
    // their derivatives taken above: allowed under a branch.)
    if (all(field_uv >= vec2f(0.0)) && all(field_uv <= vec2f(1.0))) {
        albedo = laid(albedo, textureSampleGrad(field_map, map_smp, field_uv, field_d.xy, field_d.zw), field_uv, 1.0);
    }
    if (ground.town.x > 0.0) {
        albedo = laid(albedo, textureSampleGrad(town_map, map_smp, town_uv, town_d.xy, town_d.zw), town_uv, ground.town.x);
    }
    s.albedo = albedo;
    s.metal = mat.rough_metal.y * arm.b;
    s.gloss = 1.0 - mat.rough_metal.x * arm.g + 0.0000001;
    s.ao = arm.r;
    s.emissive = mat.emissive.rgb;
    return vec4f(lit(s), 1.0);
}
#else
@fragment
fn fs(in: VsOut) {
    if (on_pad(in.world, in.flags, footprint(in.world))) {
        discard;
    }
#if DIG
    if (dug(in.world, in.flags)) {
        discard;
    }
#endif
}
#endif
