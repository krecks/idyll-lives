// The cull (RUST-PLAN.md 2.1 pass 3, 2.2 "Culling"; `gpu/cull.rs` runs it and holds the same rules on the CPU as
// the reference). Five dispatches in one compute pass, each over every view at once (x: the slots, the chunks or
// the batches; y: the view):
//
//   test     a bit a (slot, view): the instance is not hidden, has the view's flags, its sphere is inside the
//            view's planes, the slot's mesh is the one its distance chooses, and the slot's kind (indexed batch or
//            cluster) is the one the view draws that mesh by; a cluster's own sphere and normal cone on top. The
//            flags are asked of a table of their own first (a word an instance): the 64-byte row of an instance
//            they keep out of the view is never read.
//   sum      the bits of each chunk of 64 words counted.
//   prefix   a view's counts made running sums, chunk after chunk.
//   base     a batch's count into its indirect arguments, and how many slots are seen before its first.
//   scatter  the seen slots written into the batch's slice of the view's visible list, in slot order.
//
// A slot is an (instance, mesh) pair of an indexed batch or an (instance, cluster) pair of a cluster batch. The
// slots of a batch are in a row, in instance order, so the compaction keeps the order: the same picture every
// frame for instances at the same depth.
//
// Each step binds only the tables it uses (at most 6 storage buffers of the 8 a stage may have), so each has the
// layout its own bindings make.
//@ compute cull_test entry=test layout=auto
//@ compute cull_sum entry=sum layout=auto
//@ compute cull_prefix entry=prefix layout=auto
//@ compute cull_base entry=base layout=auto
//@ compute cull_scatter entry=scatter layout=auto

const NONE: u32 = 0xffffffffu;
// Instance flags (`gpu/instances.rs`).
const HIDDEN: u32 = 1u;
const CONE_OK: u32 = 32u;
const BOTH_FACES: u32 = 64u;
// View flags (`gpu/cull.rs`).
const VIEW_CLUSTERS: u32 = 1u;
const VIEW_CONES: u32 = 2u;
const VIEW_ORTHO: u32 = 4u;
const VIEW_OFF: u32 = 8u;
// Words of bits a chunk (`sum` counts a chunk; `before` adds chunks, then words).
const CHUNK: u32 = 64u;

struct View {
    // Inward planes (unit normal, distance): a sphere is outside when `dot(n, c) + d < -r` for one.
    planes: array<vec4f, 6>,
    // Where distances for the LOD are measured from (the eye; a shadow view's own centre), and their scale.
    lod: vec4f,
    // The eye (a perspective view), or the way the view looks (`VIEW_ORTHO`): for the clusters' cones.
    eye: vec4f,
    // Instance flags a drawn instance must have, and must not have.
    need: u32,
    skip: u32,
    flags: u32,
    pad: u32,
}

struct Params {
    views: u32,
    // Slots in use (the table's length), and the rows a view has in `visible` and (a 32nd) in `bits`.
    slots: u32,
    slot_capacity: u32,
    // Batches in use, and the rows a view has in `bases` and `indirect`.
    batches: u32,
    batch_capacity: u32,
    pad0: u32,
    pad1: u32,
    pad2: u32,
    view: array<View, 16>,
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

struct Cluster {
    sphere: vec4f,
    cone: vec4f,
}

struct Slot {
    instance: u32,
    mesh: u32,
    cluster: u32,
    batch: u32,
}

struct Batch {
    first_slot: u32,
    slot_count: u32,
    pad0: u32,
    pad1: u32,
}

@group(0) @binding(0) var<uniform> params: Params;
@group(0) @binding(1) var<storage, read> instances: array<Instance>;
@group(0) @binding(2) var<storage, read> meshes: array<Mesh>;
@group(0) @binding(3) var<storage, read> clusters: array<Cluster>;
@group(0) @binding(4) var<storage, read> slots: array<Slot>;
@group(0) @binding(5) var<storage, read> batches: array<Batch>;
@group(0) @binding(6) var<storage, read_write> bits: array<u32>;
@group(0) @binding(7) var<storage, read_write> sums: array<u32>;
@group(0) @binding(8) var<storage, read_write> bases: array<u32>;
// Five words a (view, batch): the draw's indirect arguments; word 1 is the instance count.
@group(0) @binding(9) var<storage, read_write> indirect: array<u32>;
@group(0) @binding(10) var<storage, read_write> visible: array<u32>;
// An instance's flags alone (`gpu/instances.rs` `Instances::flags`): `instances[i].flags`, a word a row.
@group(0) @binding(11) var<storage, read> flag_rows: array<u32>;

// The view is culled this frame (one not drawn keeps its lists and counts as they were).
fn on(v: u32) -> bool {
    return v < params.views && (params.view[v].flags & VIEW_OFF) == 0u;
}

fn inside(v: u32, centre: vec3f, radius: f32) -> bool {
    for (var k = 0u; k < 6u; k++) {
        let plane = params.view[v].planes[k];
        if (dot(plane.xyz, centre) + plane.w < -radius) {
            return false;
        }
    }
    return true;
}

// What the cull knows of an instance in a view, before its slots are looked at.
struct Placed {
    // In the view (not hidden, the view's flags, its sphere inside the planes).
    seen: bool,
    // The mesh its distance chooses, and whether the view draws that mesh by its clusters.
    chosen: u32,
    pulled: bool,
    scale: f32,
}

// Whether an instance with `flags` is let into view `v` at all: not hidden, the view's flags.
fn let_in(flags: u32, v: u32) -> bool {
    let need = params.view[v].need;
    return (flags & HIDDEN) == 0u && (flags & need) == need && (flags & params.view[v].skip) == 0u;
}

fn place(inst: Instance, v: u32) -> Placed {
    var at = Placed(false, NONE, false, 1.0);
    if (!let_in(inst.flags, v)) {
        return at;
    }
    // The instance's sphere: its nearest mesh's, whatever mesh is drawn (every level agrees on what is seen).
    let near = meshes[inst.mesh];
    let c = vec4f(near.sphere.xyz, 1.0);
    let centre = vec3f(dot(inst.r0, c), dot(inst.r1, c), dot(inst.r2, c));
    let x = vec3f(inst.r0.x, inst.r1.x, inst.r2.x);
    let y = vec3f(inst.r0.y, inst.r1.y, inst.r2.y);
    let z = vec3f(inst.r0.z, inst.r1.z, inst.r2.z);
    at.scale = sqrt(max(dot(x, x), max(dot(y, y), dot(z, z))));
    if (!inside(v, centre, near.sphere.w * at.scale)) {
        return at;
    }
    // The mesh its distance chooses: near, far, card.
    let lod = params.view[v].lod;
    let d = distance(centre, lod.xyz) * lod.w;
    at.chosen = inst.mesh;
    if (near.far != NONE && d >= near.far_at) {
        at.chosen = near.far;
        let next = meshes[at.chosen];
        if (next.far != NONE && d >= next.far_at) {
            at.chosen = next.far;
        }
    }
    at.seen = true;
    at.pulled = (params.view[v].flags & VIEW_CLUSTERS) != 0u && meshes[at.chosen].cluster_count != 0u;
    return at;
}

// A cluster of a seen instance: its own sphere inside the planes, and its normal cone not turned away.
fn cluster_seen(inst: Instance, scale: f32, c: u32, v: u32) -> bool {
    let cluster = clusters[c];
    let p = vec4f(cluster.sphere.xyz, 1.0);
    let at = vec3f(dot(inst.r0, p), dot(inst.r1, p), dot(inst.r2, p));
    let radius = cluster.sphere.w * scale;
    if (!inside(v, at, radius)) {
        return false;
    }
    let flags = params.view[v].flags;
    if ((flags & VIEW_CONES) != 0u && (inst.flags & (CONE_OK | BOTH_FACES)) == CONE_OK && cluster.cone.w <= 1.0) {
        // (An even transform: the axis turned is `scale` long.)
        let axis = vec3f(dot(inst.r0.xyz, cluster.cone.xyz), dot(inst.r1.xyz, cluster.cone.xyz), dot(inst.r2.xyz, cluster.cone.xyz)) / scale;
        let eye = params.view[v].eye.xyz;
        if ((flags & VIEW_ORTHO) != 0u) {
            if (dot(eye, axis) >= cluster.cone.w) {
                return false;
            }
        } else {
            let to = at - eye;
            if (dot(to, axis) >= cluster.cone.w * length(to) + radius) {
                return false;
            }
        }
    }
    return true;
}

@compute @workgroup_size(64)
fn test(@builtin(global_invocation_id) id: vec3u) {
    let w = id.x;
    let v = id.y;
    if (!on(v) || w * 32u >= params.slots) {
        return;
    }
    let pulls = (params.view[v].flags & VIEW_CLUSTERS) != 0u;
    var word = 0u;
    // (A word's slots are mostly one instance's clusters: the instance is placed once.)
    var last = NONE;
    var inst: Instance;
    var at: Placed;
    for (var bit = 0u; bit < 32u; bit++) {
        let s = w * 32u + bit;
        if (s >= params.slots) {
            break;
        }
        let slot = slots[s];
        // Room to spare, or a cluster in a view that pulls none.
        if (slot.instance == NONE || (slot.cluster != NONE && !pulls)) {
            continue;
        }
        if (slot.instance != last) {
            last = slot.instance;
            at = Placed(false, NONE, false, 1.0);
            if (let_in(flag_rows[last], v)) {
                inst = instances[last];
                at = place(inst, v);
            }
        }
        // The slot's mesh is the one drawn, by the slot's kind (an indexed batch, or clusters).
        if (!at.seen || at.chosen != slot.mesh || (slot.cluster != NONE) != at.pulled) {
            continue;
        }
        if (slot.cluster == NONE || cluster_seen(inst, at.scale, slot.cluster, v)) {
            word |= 1u << bit;
        }
    }
    bits[v * (params.slot_capacity / 32u) + w] = word;
}

@compute @workgroup_size(64)
fn sum(@builtin(global_invocation_id) id: vec3u) {
    let chunk = id.x;
    let v = id.y;
    let words = (params.slots + 31u) / 32u;
    if (!on(v) || chunk * CHUNK >= words) {
        return;
    }
    let row = v * (params.slot_capacity / 32u);
    var n = 0u;
    for (var w = chunk * CHUNK; w < min(words, (chunk + 1u) * CHUNK); w++) {
        n += countOneBits(bits[row + w]);
    }
    sums[v * (params.slot_capacity / 32u / CHUNK + 1u) + chunk] = n;
}

// A view's sums made running: each chunk's becomes the seen slots before it.
@compute @workgroup_size(1)
fn prefix(@builtin(global_invocation_id) id: vec3u) {
    let v = id.y;
    if (id.x != 0u || !on(v)) {
        return;
    }
    // (A row has one more entry than chunks: the whole view's count, for a batch that ends with the last slot.)
    let row = v * (params.slot_capacity / 32u / CHUNK + 1u);
    let chunks = ((params.slots + 31u) / 32u + CHUNK - 1u) / CHUNK;
    var run = 0u;
    for (var c = 0u; c <= chunks; c++) {
        var n = 0u;
        if (c < chunks) {
            n = sums[row + c];
        }
        sums[row + c] = run;
        run += n;
    }
}

// The seen slots of view `v` before slot `s`.
fn before(v: u32, s: u32) -> u32 {
    let w = s / 32u;
    let chunk = w / CHUNK;
    let row = v * (params.slot_capacity / 32u);
    var n = sums[v * (params.slot_capacity / 32u / CHUNK + 1u) + chunk];
    for (var i = chunk * CHUNK; i < w; i++) {
        n += countOneBits(bits[row + i]);
    }
    let bit = s % 32u;
    if (bit != 0u) {
        n += countOneBits(bits[row + w] & ((1u << bit) - 1u));
    }
    return n;
}

@compute @workgroup_size(64)
fn base(@builtin(global_invocation_id) id: vec3u) {
    let b = id.x;
    let v = id.y;
    if (!on(v) || b >= params.batches) {
        return;
    }
    let batch = batches[b];
    let first = before(v, batch.first_slot);
    let i = v * params.batch_capacity + b;
    bases[i] = first;
    indirect[i * 5u + 1u] = before(v, batch.first_slot + batch.slot_count) - first;
}

@compute @workgroup_size(64)
fn scatter(@builtin(global_invocation_id) id: vec3u) {
    let w = id.x;
    let v = id.y;
    if (!on(v) || w * 32u >= params.slots) {
        return;
    }
    var word = bits[v * (params.slot_capacity / 32u) + w];
    if (word == 0u) {
        return;
    }
    var n = before(v, w * 32u);
    while (word != 0u) {
        let s = w * 32u + firstTrailingBit(word);
        word &= word - 1u;
        let slot = slots[s];
        let at = batches[slot.batch].first_slot + n - bases[v * params.batch_capacity + slot.batch];
        // An indexed batch's entry is the instance; a cluster batch's is the slot (its instance and cluster).
        visible[v * params.slot_capacity + at] = select(s, slot.instance, slot.cluster == NONE);
        n++;
    }
}
