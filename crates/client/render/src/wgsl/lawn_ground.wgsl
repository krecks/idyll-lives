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
// `DIG`: the ground dug away over a basement (`cutaway.wgsl` `dug`, flags `lawn.ground.y`), only while one is in view.
// (The depth passes draw the ground whole: the pads' and the dig's holes are the colour pass's alone.)
// The farmland and town-view colour maps over it are H-08's.
//@ pipeline stand_ground passes=main,prepass,sun vertex=terrain layout=lawn
//@ pipeline stand_ground_dig passes=main,prepass,sun vertex=terrain layout=lawn defines=LAWN,PADS,DIG later
//@ pipeline stand_lawn passes=main,prepass vertex=terrain layout=lawn defines=LAWN
//@ pipeline stand_pads passes=main,prepass vertex=terrain layout=lawn defines=LAWN,PADS
#include "lib/vertex.wgsl"
#include "lib/lawn.wgsl"
#if PASS_COLOR
#include "lit.wgsl"
#endif
#if DIG
#include "cutaway.wgsl"
#endif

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

#if LAWN
/// The ground's base colour `albedo` (linear) as the lawn has it at `q`; `vertex` the land's colour as stored, `cover`
/// the field's grassiness there (read before any branch), `dx`, `dy` the lawn map's change across a pixel.
fn lawn_ground(albedo_in: vec3f, q: vec3f, vertex: vec4f, cover_in: f32, dx: vec2f, dy: vec2f) -> vec3f {
    var albedo = albedo_in;
    var cover = cover_in;
    // The lawn's tone: wherever the land is lawn (the terrain's alpha), fading out past the field's margin.
    var share = vertex.a;
    let out = max(max(-q.xz, q.xz - lawn.town.xy), vec2f(0.0));
    share = share * (1.0 - smoothstep(lawn.town.z, lawn.town.w, length(out)));
    // (The lawn as the land has it, whatever stands on it: the map's tone and its earth go on under a bench.)
    let land = share;
    var shade = 0.0;
    // In town, as much as the blades grow there (none by a wall, under furniture or on a patio).
    if (cover + share > 0.0 && lawn.town.x > 0.0) {
        let tu = q.xz / lawn.town.xy;
        if (in_town(tu)) {
            let town = textureSampleLevel(lawn_town, lawn_clamp, tu, 0.0);
            cover = min(cover, town.r);
            share = min(share, town.r);
            shade = town.g;
        }
    }
    // (Only where the land has lawn: roads, fields and the rest of the landscape skip the gusts.)
    if (cover + land > 0.0) {
        let g = gust(q.xz - lawn.wind.zw * GUST_SPEED * lawn.wind.x) * lawn.wind.y;
        // As dark as the blades and the shade between them average, darker under the blades near the eye.
        let near = 1.0 - smoothstep(lawn.eye.w * LAWN_BLEND.x, lawn.eye.w * LAWN_BLEND.y, length(q - lawn.eye.xyz));
        let map = textureSampleGrad(lawn_map, lawn_clamp, lawn_uv(q.xz), dx, dy);
        let earth = earth_at(map.b, q.xz) * land;
        // The ground texture's own light and dark (about 1), and less of it under the lawn. (PlayCanvas's vertex colour
        // is decoded in its vertex stage, `vertexColorGamma`.)
        let flat = decode_colour(vertex.rgb) * GROUND_ALBEDO;
        let speck = dot(albedo, LAWN_LUM) / max(dot(flat, LAWN_LUM), 0.0001);
        albedo = mix(albedo, flat, LAWN_SOFTEN * land);
        albedo = mapped(albedo, map, land);
        albedo = graded(albedo, land);
        albedo = albedo * (1.0 - land * (1.0 - LAWN_FAR) - cover * (1.0 - earth) * near * (LAWN_FAR - LAWN_UNDER))
            * (1.0 + (g - GUST_CALM) * (0.65 * LAWN_GUST) * share);
        // Bare earth where the lawn is worn away.
        albedo = mix(albedo, LAWN_EARTH * speck, earth);
    }
    // The shade round what stands on the ground (walls, fences, things, trunks), as the blades have it.
    return albedo * shaded(shade);
}
#endif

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
    let town = max(lawn.town.xy, vec2f(1.0));
    let dx = dpdx(in.world.xz) / town;
    let dy = dpdy(in.world.xz) / town;
    // (Mipped: the field's texels don't shimmer far off.)
    let cover = textureSample(lawn_colour, lawn_clamp, (in.world.xz - lawn.area.xy) * lawn.area.zw).a;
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
    albedo = lawn_ground(albedo, in.world, in.colour, cover, dx, dy);
#endif
    s.albedo = albedo;
    s.metal = mat.rough_metal.y * arm.b;
    s.gloss = 1.0 - mat.rough_metal.x * arm.g + 0.0000001;
    s.ao = arm.r;
    s.emissive = mat.emissive.rgb;
    return vec4f(lit(s), 1.0);
}
#endif
