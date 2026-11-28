// The lot's surfaces: house, placed things, cut-outs, glass, glows, films (RUST-PLAN.md 3; H-04's file).
//
// M0 stage, written with the lit core (H-01) so the first lot (R-05) has something real to draw with: the material
// row's two maps and scalars, the vertex and instance colours, a normal map, then `lit`. The surface features are
// H-04's and not here yet: plain finishes (roughness and metal in the vertex alpha), instance tints, patterns,
// finish layers, decals, the room's reflection. The rooms' and the underground's light, the cutaway and the preview's
// wall hole are H-03's (`rooms.wgsl`, `cutaway.wgsl`).
//@ pipeline house passes=main,mirror,prepass,sun,lamp vertex=house
//@ pipeline house_preview passes=main,mirror vertex=house defines=PREVIEW later
//@ pipeline object passes=main,mirror,prepass,sun,lamp
//@ pipeline object_cutout passes=main,mirror,prepass,sun,lamp cutout cull=none
//@ pipeline glass passes=main,mirror blend=alpha cull=none
//@ pipeline glow passes=main,mirror blend=add
//@ pipeline film passes=main blend=alpha later
#include "lib/vertex.wgsl"
// (Depth passes carry no light: their modules stay small.)
#if PASS_COLOR
#include "rooms.wgsl"
#endif

#if CUTOUT
/// Off where MSAA does alpha-to-coverage (a preset value: one compile each, RUST-PLAN.md 2.2).
override ALPHA_TEST: bool = true;
#endif

struct VsOut {
    @builtin(position) clip: vec4f,
    @location(0) world: vec3f,
    @location(1) normal: vec3f,
    @location(2) colour: vec4f,
    @location(3) uv: vec2f,
    @location(4) @interpolate(flat) slot: u32,
}

@vertex
fn vs(v: VertexIn) -> VsOut {
    let i = instance_at(v.instance);
    let l = local_vertex(v);
    var o: VsOut;
    o.world = transform_point(i, l.pos);
    o.normal = transform_normal(i, l.normal);
    o.colour = l.colour * unpack_colour(i.colour);
    o.uv = l.uv;
    o.slot = l.slot + (i.extra & 0xffu);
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
@fragment
fn fs(in: VsOut, @builtin(front_facing) front: bool) -> @location(0) vec4f {
    let mat = materials[in.slot];
    let uv = in.uv * mat.uv.xy + mat.uv.zw;
    // Sampled, and the derivatives taken, before any branch on a varying (Tint's uniformity rule, RUST-PLAN.md 3).
    let base = textureSample(albedo_maps, smp, uv, mat.layers.x);
    let bump = textureSample(normal_maps, smp, uv, mat.layers.y).xyz * 2.0 - 1.0;
    let dp1 = dpdx(in.world);
    let dp2 = dpdy(in.world);
    let duv1 = dpdx(uv);
    let duv2 = dpdy(uv);
    let alpha = base.a * in.colour.a;
#if PREVIEW
    // (Build mode's preview stands in for this stretch of the house's wall.)
    if (in_wall_hole(in.world)) {
        discard;
    }
#endif
#if CUTOUT
    if (ALPHA_TEST && alpha < 0.5) {
        discard;
    }
    // (A leaf card's normals are its crown's, the same seen from behind.)
    let normal = normalize(in.normal);
#else
    let normal = normalize(in.normal) * select(-1.0, 1.0, front);
#endif
    var s = surface_at(in.world, normal);
    s.n = bumped(normal, bump, mat.rough_metal.z, dp1, dp2, duv1, duv2);
    // Colour maps are not sRGB formats, and vertex and instance colours are sRGB: all decoded by pow 2.2.
    s.albedo = decode_colour(base.rgb) * decode_colour(in.colour.rgb);
    s.metal = mat.rough_metal.y;
    s.gloss = 1.0 - mat.rough_metal.x;
    s.contact = contact_at(in.clip);
    s.emissive = mat.emissive.rgb;
    return vec4f(lit_room(s), alpha);
}
#elif CUTOUT
@fragment
fn fs(in: VsOut) {
    let mat = materials[in.slot];
    let a = textureSample(albedo_maps, smp, in.uv * mat.uv.xy + mat.uv.zw, mat.layers.x).a * in.colour.a;
    if (a < 0.5) {
        discard;
    }
}
#endif
