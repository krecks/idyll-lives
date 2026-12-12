// The vertex formats (src/pipelines.rs `Vertex`): what a surface's vertex stage takes, by `VERTEX_*`
// (`*_POSITION`: the position alone, for depth passes).
#include "lib/pack.wgsl"
#include "lib/instance.wgsl"
#if VERTEX_HOUSE || VERTEX_HOUSE_POSITION
#include "cutaway.wgsl"
#endif

struct VertexIn {
    @builtin(vertex_index) vertex: u32,
    @builtin(instance_index) instance: u32,
#if VERTEX_STATIC || VERTEX_HOUSE
    @location(0) pos: vec3f,
    @location(1) normal: vec4i,
    @location(2) colour: vec4f,
    @location(3) uv: vec2f,
#endif
#if VERTEX_STATIC_POSITION || VERTEX_HOUSE_POSITION || VERTEX_TERRAIN_POSITION
    @location(0) pos: vec3f,
#endif
#if VERTEX_HOUSE || VERTEX_HOUSE_POSITION
    @location(4) cut: vec4u,
#endif
#if VERTEX_TERRAIN
    @location(0) pos: vec3f,
    @location(1) normal: vec4f,
    @location(2) colour: vec4f,
#endif
}

/// A vertex in the mesh's space, whatever its format.
struct Local {
    pos: vec3f,
    normal: vec3f,
    colour: vec4f,
    uv: vec2f,
    slot: u32,
}

fn local_vertex(v: VertexIn) -> Local {
    var l: Local;
#if VERTEX_STATIC || VERTEX_HOUSE
    l.pos = v.pos;
    l.normal = unpack_normal(v.normal);
    l.colour = v.colour;
    l.uv = v.uv;
    l.slot = unpack_slot(v.normal);
#endif
#if VERTEX_STATIC_POSITION || VERTEX_HOUSE_POSITION || VERTEX_TERRAIN_POSITION
    l.pos = v.pos;
    l.normal = vec3f(0.0, 1.0, 0.0);
    l.colour = vec4f(1.0);
#endif
#if VERTEX_HOUSE || VERTEX_HOUSE_POSITION
    // The wall mode in view (`cutaway.wgsl`; the shadow passes take the static format: the whole house casts).
    l.pos = cut_vertex(l.pos, v.cut, instance_at(v.instance).flags);
#endif
#if VERTEX_TERRAIN
    l.pos = v.pos;
    l.normal = normalize(v.normal.xyz);
    l.colour = v.colour;
    l.uv = v.pos.xz;
#endif
#if VERTEX_NONE
    // Pulled: two vec4f a vertex from the arena (position + packed normal, colour).
    let a = arena[v.vertex * 2u];
    let b = arena[v.vertex * 2u + 1u];
    l.pos = a.xyz;
    l.normal = normalize(unpack4x8snorm(bitcast<u32>(a.w)).xyz);
    l.colour = b;
    l.uv = b.xy;
#endif
    return l;
}
