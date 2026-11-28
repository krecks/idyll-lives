// The measure's draw shader (`gpu/measure.rs`, R-02): the two draw paths of the GPU-driven core with a sun-lit
// vertex colour, enough to see the scene and to time its geometry. The game's surfaces are H-01's.
//
// `FIRST` is replaced by the entry's place in the view's visible list: `instance` where the device has
// `indirect-first-instance` (the draw's first instance is the batch's slice), else `first.value + instance`.

struct ViewBlock {
    view_proj: mat4x4f,
    sun: vec4f,
}

struct Instance {
    r0: vec4f,
    r1: vec4f,
    r2: vec4f,
    colour: u32,
    extra: u32,
    mesh: u32,
    flags: u32,
}

struct Slot {
    instance: u32,
    mesh: u32,
    cluster: u32,
    batch: u32,
}

struct Mesh {
    sphere: vec4f,
    first_index: u32,
    index_count: u32,
    base_vertex: u32,
    vertex_count: u32,
    first_cluster: u32,
    cluster_count: u32,
    far: u32,
    far_at: f32,
}

// The static vertex's 32 bytes as the storage buffer reads them.
struct Packed {
    x: f32,
    y: f32,
    z: f32,
    // Normal x and y (snorm16 each); normal z and the material slot.
    nxy: u32,
    nz_slot: u32,
    colour: u32,
    u: f32,
    v: f32,
}

struct First {
    value: u32,
    pad0: u32,
    pad1: u32,
    pad2: u32,
}

@group(0) @binding(0) var<uniform> view: ViewBlock;
@group(0) @binding(1) var<storage, read> instances: array<Instance>;
@group(0) @binding(2) var<storage, read> visible: array<u32>;
@group(0) @binding(3) var<storage, read> slots: array<Slot>;
@group(0) @binding(4) var<storage, read> meshes: array<Mesh>;
@group(0) @binding(5) var<storage, read> indices: array<u32>;
@group(0) @binding(6) var<storage, read> vertices: array<Packed>;
//FIRST @group(1) @binding(0) var<uniform> first: First;

// Triangles a cluster (the draw has three times as many vertices), and the pipeline's own tint.
override CLUSTER_TRIS: u32 = 128u;
override TINT: f32 = 0.0;

struct Out {
    @builtin(position) clip: vec4f,
    @location(0) normal: vec3f,
    @location(1) colour: vec4f,
}

fn placed(inst: Instance, position: vec3f, normal: vec3f, colour: vec4f, slot: u32) -> Out {
    let p = vec4f(position, 1.0);
    var out: Out;
    out.clip = view.view_proj * vec4f(dot(inst.r0, p), dot(inst.r1, p), dot(inst.r2, p), 1.0);
    out.normal = vec3f(dot(inst.r0.xyz, normal), dot(inst.r1.xyz, normal), dot(inst.r2.xyz, normal));
    // (A shade a material slot and a pipeline, to tell merged parts and batches apart by eye.)
    let shade = 0.82 + 0.18 * fract(f32(slot) * 0.618 + TINT * 0.381);
    out.colour = vec4f(colour.rgb * shade, colour.a);
    return out;
}

@vertex
fn indexed(
    @location(0) position: vec3f,
    @location(1) normal: vec4f,
    @location(2) slot: vec4u,
    @location(3) colour: vec4f,
    @location(4) uv: vec2f,
    @builtin(instance_index) instance: u32,
) -> Out {
    return placed(instances[visible[FIRST]], position, normal.xyz, colour, slot.w);
}

fn signed16(bits: u32) -> f32 {
    return max(f32(i32(bits << 16u) >> 16u) / 32767.0, -1.0);
}

@vertex
fn pulled(@builtin(vertex_index) vertex: u32, @builtin(instance_index) instance: u32) -> Out {
    let slot = slots[visible[FIRST]];
    let mesh = meshes[slot.mesh];
    let index = ((slot.cluster - mesh.first_cluster) * CLUSTER_TRIS) * 3u + vertex;
    if (index >= mesh.index_count) {
        // Past the mesh's last triangle: three vertices in one place, nothing drawn.
        var out: Out;
        out.clip = vec4f(0.0, 0.0, 0.0, 1.0);
        return out;
    }
    let v = vertices[mesh.base_vertex + indices[mesh.first_index + index]];
    let normal = vec3f(signed16(v.nxy), signed16(v.nxy >> 16u), signed16(v.nz_slot));
    return placed(instances[slot.instance], vec3f(v.x, v.y, v.z), normal, unpack4x8unorm(v.colour), v.nz_slot >> 16u);
}

@fragment
fn lit(in: Out) -> @location(0) vec4f {
    let light = 0.4 + 0.6 * max(dot(normalize(in.normal), view.sun.xyz), 0.0);
    return vec4f(in.colour.rgb * light, in.colour.a);
}
