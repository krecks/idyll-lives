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
    layers: vec4u,     // x: albedo, y: normal, z: ARM (AO, roughness, metalness), each a layer of a map array; w: MAT_*
    uv: vec4f,         // scale xy, offset zw
    rough_metal: vec4f, // x: roughness, y: metalness (both times the ARM map's), z: normal strength, w: cut-out at
    emissive: vec4f,   // rgb (linear); w: free
    colour: vec4f,     // rgb: the entry's colour (linear), times the maps and the vertex colour; w: free
    sheen: vec4f,      // a finish's layers: the sheen's colour (linear; black: none), w its roughness;
    coat: vec4f,       // x: the clear coat (0: none), y: its roughness; zw: free
}

struct Room {
    bounce: vec4f,     // x: its lamps' bounce (0..1); w: the sky's share
    lamps: array<u32, 36>, // count in lamps[0], then up to 32 lamp indices (`lamps.rs` `LIST`)
}

struct Lamp {
    pos: vec4f,        // xyz; w: range
    colour: vec4f,     // rgb; w: shadow layer + 1, 0 without
    dir: vec4f,        // xyz: its way (zero all round)
    cone: vec4f,       // x, y: the inner and outer cone's cosines; z: its room in the mask; w: its shadows' strength
    shadow: mat4x4f,   // the world to its shadow layer's clip space (reversed-Z), while colour.w > 0
}

@group(0) @binding(0) var<uniform> frame: Frame;
@group(1) @binding(0) var<storage, read> instances: array<Instance>;
@group(1) @binding(1) var<storage, read> visible: array<u32>;
@group(1) @binding(2) var<storage, read> materials: array<Material>;
@group(1) @binding(3) var<storage, read> rooms: array<Room>;
@group(1) @binding(4) var<storage, read> lamps: array<Lamp>;
@group(1) @binding(5) var<storage, read> arena: array<vec4f>;
// The maps (albedo, normal, ARM), an array a size class: a material's layer is in the big one, or with `MAP_SMALL`
// in the small one (`lot.rs` `MAP_SIZES`, `SMALL`); layer 0 of each is white.
@group(2) @binding(0) var big_maps: texture_2d_array<f32>;
@group(2) @binding(1) var small_maps: texture_2d_array<f32>;
@group(2) @binding(2) var smp: sampler;
@group(2) @binding(3) var sun_map: texture_depth_2d;
@group(2) @binding(4) var lamp_maps: texture_depth_2d_array;
@group(2) @binding(5) var cmp_smp: sampler_comparison;
@group(2) @binding(6) var room_mask: texture_2d<u32>;
@group(2) @binding(7) var ao_map: texture_2d<f32>;
// The sky's reflections pre-filtered (`assets/sky.rs`, T-04): PlayCanvas's environment atlas in game space, RGBP.
@group(2) @binding(8) var sky_atlas: texture_2d<f32>;
// How much of a cloud is over a point (`sky.rs` `cloud_cover`, R-16): tiling, read with `smp` at its one level.
@group(2) @binding(9) var cloud_map: texture_2d<f32>;
// The trees' cards' pictures (`plants/bake.rs`; read by `impostor.wgsl` alone): four layers a tree model (the colour by
// day, by night, the normals, the surface), `rgba8unorm-srgb` (every layer: decoded before filtering), and their
// sampler (linear, the nearer mipmap, clamped: today's `impostors.ts` pictures').
@group(2) @binding(10) var card_maps: texture_2d_array<f32>;
@group(2) @binding(11) var card_smp: sampler;
