// The bindings of the `scene` layout shape (src/pipelines.rs `Layouts`): what every scene surface may read.
// (H-01's frame.wgsl takes over the frame block; until then this struct stands for it.)

struct Frame {
    view_proj: mat4x4f,
    sun_proj: mat4x4f,
    eye: vec4f,        // xyz; w: the shown clock in seconds
    sun_dir: vec4f,    // xyz towards the sun; w: strength
    sun_colour: vec4f,
    sky: vec4f,
    ground: vec4f,
    fog: vec4f,        // rgb; w: density
    look: vec4f,       // x: Soft (1) or Classic (0); y: exposure; z: output mode; w: cloud strength
}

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
    bounce: vec4f,
    lamps: array<u32, 8>, // count in lamps[0], then up to 7 indices (shortcut: R-07 sets the real cap)
}

struct Lamp {
    pos: vec4f,        // xyz; w: range
    colour: vec4f,     // rgb; w: shadow layer + 1, 0 without
    dir: vec4f,        // xyz; w: cone cosine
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
