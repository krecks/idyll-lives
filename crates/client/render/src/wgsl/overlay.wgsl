// What is laid over the scene unlit (RUST-PLAN.md 2.1, pass 11's blended layer; R-21's file): contact shadows, light
// pools, and the planned highlight, use overlay and land cursor rows.
//
// A contact shadow is black, its opacity the vertex colour's alpha: each shape a grid of vertices at its tile's texel
// centres (`contents.rs`), so the rasteriser's interpolation is the atlas's bilinear read; in PlayCanvas's own haze,
// as today's unlit black is (`materials.ts` `contactShadow` has `GAME_LOOK` off, so `shaders/fog.ts` leaves its
// `fogPS` alone: by the depth along the view, counted from the eye whatever `frame.haze.x`, the factor as it is, no
// veil; from the town view, where the game's haze starts far out, a kerb's shadow is the haze's blue, not a black
// line), and pulled towards the eye by its slope (`contactShadow`: `slopeDepthBias` -2). A light pool (R-17: the
// street's lamps') is today's `streetLightPools` material: its colour (the instance's, sRGB as PlayCanvas took the
// emissive) times a radial falloff from the middle of its UVs (today's 128² gradient texture, stops 255, 150, 40, 0
// at 0, 0.35, 0.7, 1 of the radius), added, unlit and out of the haze. The other rows draw their colour as it comes
// until they are written.
//@ pipeline contact_shadow passes=main blend=premul cull=none bias=0,2 defines=CONTACT
//@ pipeline house_contact passes=main vertex=house blend=premul cull=none bias=1,2 defines=CONTACT
//@ pipeline light_pool passes=main blend=add cull=none bias=0,4 defines=POOL
//@ pipeline highlight passes=main blend=alpha later
//@ pipeline use_overlay passes=main blend=alpha vertex=none later
//@ pipeline land_cursor passes=main blend=alpha vertex=none later
#include "lib/vertex.wgsl"
#include "fog.wgsl"

struct VsOut {
    @builtin(position) clip: vec4f,
    @location(0) colour: vec4f,
#if POOL
    @location(1) uv: vec2f,
#endif
    @location(2) world: vec3f,
}

@vertex
fn vs(v: VertexIn) -> VsOut {
    let i = instance_at(v.instance);
    let l = local_vertex(v);
    var o: VsOut;
    o.world = transform_point(i, l.pos);
    o.clip = frame.view_proj * vec4f(o.world, 1.0);
    o.colour = l.colour * unpack_colour(i.colour);
#if POOL
    o.uv = l.uv;
#endif
    if ((i.flags & FLAG_HIDDEN) != 0u) {
        o.clip = vec4f(0.0, 0.0, -2.0, 1.0);
    }
    return o;
}

@fragment
fn fs(in: VsOut) -> @location(0) vec4f {
#if CONTACT
    // (`in.clip.w` is 1 / the clip position's w: the depth along the view.)
    let x = frame.fog.w / in.clip.w;
    return vec4f(shown(frame.fog.rgb * (1.0 - exp(-x * x))) * in.colour.a, in.colour.a);
#elif POOL
    return vec4f(shown(decode_colour(in.colour.rgb) * pool_falloff(length(in.uv * 2.0 - 1.0))), 0.0);
#else
    return in.colour;
#endif
}

#if POOL
/// Today's pool gradient at `r` of the radius (0 past it): linear between its stops, as the canvas drew it.
fn pool_falloff(r: f32) -> f32 {
    let at = vec4f(0.0, 0.35, 0.7, 1.0);
    let v = vec4f(255.0, 150.0, 40.0, 0.0) / 255.0;
    if (r < at.y) {
        return mix(v.x, v.y, r / at.y);
    }
    if (r < at.z) {
        return mix(v.y, v.z, (r - at.y) / (at.z - at.y));
    }
    return mix(v.z, v.w, clamp((r - at.z) / (at.w - at.z), 0.0, 1.0));
}
#endif
