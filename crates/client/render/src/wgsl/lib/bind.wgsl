// The bindings of the `scene` layout shape (src/pipelines.rs `Layouts`): what every scene surface may read.
#include "frame.wgsl"

struct Instance {
    m0: vec4f,         // the 3 × 4 transform, by rows
    m1: vec4f,
    m2: vec4f,
    colour: u32,
    extra: u32,
    mesh: u32,
    flags: u32,
}

struct Material {
    layers: vec4u,     // albedo, normal, roughness-metal, emissive layers
    uv: vec4f,         // scale xy, offset zw
    rough_metal: vec4f,
    emissive: vec4f,
}

struct Room {
    bounce: vec4f,     // x: its lamps' bounce (0..1); w: the sky's share
    lamps: array<u32, 36>, // count in lamps[0], then up to 32 lamp indices (`lamps.rs` `LIST`)
}

struct Lamp {
    pos: vec4f,        // xyz; w: range
    colour: vec4f,     // rgb; w: shadow layer + 1, 0 without
    dir: vec4f,        // xyz: its way (zero all round)
    cone: vec4f,       // x, y: the inner and outer cone's cosines; z: its room in the mask; w: free
}

@group(0) @binding(0) var<uniform> frame: Frame;
@group(1) @binding(0) var<storage, read> instances: array<Instance>;
@group(1) @binding(1) var<storage, read> visible: array<u32>;
@group(1) @binding(2) var<storage, read> materials: array<Material>;
@group(1) @binding(3) var<storage, read> rooms: array<Room>;
@group(1) @binding(4) var<storage, read> lamps: array<Lamp>;
@group(1) @binding(5) var<storage, read> arena: array<vec4f>;
@group(2) @binding(0) var albedo_maps: texture_2d_array<f32>;
@group(2) @binding(1) var normal_maps: texture_2d_array<f32>;
@group(2) @binding(2) var smp: sampler;
@group(2) @binding(3) var sun_map: texture_depth_2d;
@group(2) @binding(4) var lamp_maps: texture_depth_2d_array;
@group(2) @binding(5) var cmp_smp: sampler_comparison;
@group(2) @binding(6) var room_mask: texture_2d<u32>;
@group(2) @binding(7) var ao_map: texture_2d<f32>;
