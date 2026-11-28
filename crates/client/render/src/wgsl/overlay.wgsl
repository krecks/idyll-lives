// What is laid over the scene unlit (RUST-PLAN.md 2.1, pass 11's blended layer; R-21's file): contact shadows, light
// pools, and the planned highlight, use overlay and land cursor rows.
//
// A contact shadow is black, its opacity the vertex colour's alpha: each shape a grid of vertices at its tile's texel
// centres (`contents.rs`), so the rasteriser's interpolation is the atlas's bilinear read. The other rows draw their
// colour as it comes until they are written (light pools: R-21 once S-06's `gardenPools` is ported).
//@ pipeline contact_shadow passes=main blend=premul cull=none defines=CONTACT
//@ pipeline house_contact passes=main vertex=house blend=premul cull=none bias=1,2 defines=CONTACT
//@ pipeline light_pool passes=main blend=add cull=none
//@ pipeline highlight passes=main blend=alpha later
//@ pipeline use_overlay passes=main blend=alpha vertex=none later
//@ pipeline land_cursor passes=main blend=alpha vertex=none later
#include "lib/vertex.wgsl"

struct VsOut {
    @builtin(position) clip: vec4f,
    @location(0) colour: vec4f,
}

@vertex
fn vs(v: VertexIn) -> VsOut {
    let i = instance_at(v.instance);
    let l = local_vertex(v);
    var o: VsOut;
    o.clip = frame.view_proj * vec4f(transform_point(i, l.pos), 1.0);
    o.colour = l.colour * unpack_colour(i.colour);
    if ((i.flags & FLAG_HIDDEN) != 0u) {
        o.clip = vec4f(0.0, 0.0, -2.0, 1.0);
    }
    return o;
}

@fragment
fn fs(in: VsOut) -> @location(0) vec4f {
#if CONTACT
    return vec4f(0.0, 0.0, 0.0, in.colour.a);
#else
    return in.colour;
#endif
}
