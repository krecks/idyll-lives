// The ground (RUST-PLAN.md 3; H-05; today's `material.ground` on the terrain with shaders/grass.ts
// `GAME_GRASS_GROUND` and `GAME_PAD_MASK`): the terrain format (position, normal, the land's colour with its lawn
// share in alpha), its material row the lawn block's (`lawn.ground.x`: the ground's map, normal map and ARM laid along
// xz, times the land's colour, sRGB decoded), lit out of doors: no room's light, no lamps, no contact shading (it
// shaded the ground under the blades in blotches). The vertices are in the world (the tiles are not moved).
//
// `LAWN`: where the land is lawn the ground carries the blades' look on past them (`grass.wgsl`): the shade under the
// blades near the eye blending out towards their reach, the lawn's tone, the gusts as a slight lightening, the lawn's
// map (tone, dryness, rough land, bare earth with a ragged edge), less of the ground texture's own speckle, the grade;
// then the shade round what stands on the ground. Colour only: the ground doesn't move.
// `PADS`: no ground inside a lot on a land the town follows (its pad is a slab of its own): `lawn_pads`, a byte a metre.
// `DIG`: the ground dug away over a basement (`cutaway.wgsl` `dug`, flags `lawn.ground.y`), only while one is in view:
// the stand-in's lawn and pads (a small world's lot, the only one whose lawn has a mesh), not the stand-in alone.
// (The depth passes draw the ground whole: the pads' and the dig's holes are the colour pass's alone.)
// The farmland and town-view colour maps over it are H-08's.
//@ pipeline stand_ground passes=main,prepass,sun vertex=terrain layout=lawn
//@ pipeline stand_lawn passes=main,prepass vertex=terrain layout=lawn defines=LAWN,DIG
//@ pipeline stand_pads passes=main,prepass vertex=terrain layout=lawn defines=LAWN,PADS,DIG
#include "lib/vertex.wgsl"
#include "lib/lawn.wgsl"
#if PASS_COLOR
#include "lit.wgsl"
#endif
#if PASS_COLOR && LAWN
#include "lib/lawn_ground.wgsl"
#endif
#if DIG
#include "cutaway.wgsl"
#endif

// The lots the ground leaves out on a land the town follows: a byte a metre (`pads.rs` `pad_mask`).
@group(3) @binding(7) var lawn_pads: texture_2d<f32>;

struct VsOut {
    @builtin(position) clip: vec4f,
    @location(0) world: vec3f,
    @location(1) normal: vec3f,
    // The land's colour as stored (sRGB), its lawn share in alpha.
    @location(2) colour: vec4f,
}

@vertex
fn vs(v: VertexIn) -> VsOut {
    let l = local_vertex(v);
    var o: VsOut;
    o.world = l.pos;
    o.normal = l.normal;
    o.colour = l.colour;
#if PASS_SHADOW
    o.clip = frame.sun_proj * vec4f(o.world, 1.0);
#else
    o.clip = frame.view_proj * vec4f(o.world, 1.0);
#endif
    return o;
}

#if PASS_COLOR
const MAP_SMALL: u32 = 0x10000u;

/// A map at its layer of its array (as `surface.wgsl`'s).
fn map_at(layer: u32, uv: vec2f, dx: vec2f, dy: vec2f) -> vec4f {
    if ((layer & MAP_SMALL) != 0u) {
        return textureSampleGrad(small_maps, smp, uv, layer & 0xFFFFu, dx, dy);
    }
    return textureSampleGrad(big_maps, smp, uv, layer, dx, dy);
}

@fragment
fn fs(in: VsOut, @builtin(front_facing) front: bool) -> @location(0) vec4f {
    let mat = materials[lawn.ground.x];
    let uv = in.world.xz * mat.uv.xy + mat.uv.zw;
    // The derivatives and the mipped reads before any branch on a varying (Tint's uniformity rule, RUST-PLAN.md 3).
    let dp1 = dpdx(in.world);
    let dp2 = dpdy(in.world);
    let duv1 = dpdx(uv);
    let duv2 = dpdy(uv);
    let base = map_at(mat.layers.x, uv, duv1, duv2);
    let bump = map_at(mat.layers.y, uv, duv1, duv2).xyz * 2.0 - 1.0;
    let arm = select(vec3f(1.0), map_at(mat.layers.z, uv, duv1, duv2).rgb, mat.layers.z != 0u);
#if LAWN
    let lawn_d = lawn_derivatives(in.world);
    let cover = lawn_cover(in.world);
#endif
#if PADS
    // (Inside a lot the ground is its pad's slab.)
    let pad = floor(in.world.xz - lawn.pads.xy);
    if (all(pad >= vec2f(0.0)) && all(pad < lawn.pads.zw)) {
        if (textureLoad(lawn_pads, vec2i(pad), 0).r > 0.5) {
            discard;
        }
    }
#endif
#if DIG
    if (dug(in.world, lawn.ground.y)) {
        discard;
    }
#endif
    let normal = normalize(in.normal) * select(-1.0, 1.0, front);
    var s = surface_at(in.world, normal);
    s.n = bumped(normal, bump, mat.rough_metal.z, dp1, dp2, duv1, duv2);
    var albedo = decode_colour(base.rgb) * decode_colour(in.colour.rgb) * mat.colour.rgb;
#if LAWN
    albedo = lawn_ground(albedo, in.world, in.colour, cover, lawn_d.xy, lawn_d.zw);
#endif
    s.albedo = albedo;
    s.metal = mat.rough_metal.y * arm.b;
    s.gloss = 1.0 - mat.rough_metal.x * arm.g + 0.0000001;
    s.ao = arm.r;
    s.emissive = mat.emissive.rgb;
    return vec4f(lit(s), 1.0);
}
#endif
