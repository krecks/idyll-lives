// The stand-in compute pass (build.rs `PLANNED`: the cull, skin, grass-cull and contact-shading kernels until written): a sphere
// against six planes and an ordered compaction through workgroup memory. Never dispatched.
#if STANDIN
const SALT: f32 = STANDIN_SALT;
#else
const SALT: f32 = 0.0;
#endif

struct View {
    planes: array<vec4f, 6>,
    count: vec4u,
}

@group(0) @binding(0) var<uniform> view: View;
@group(0) @binding(1) var<storage, read> spheres: array<vec4f>;
@group(0) @binding(2) var<storage, read_write> kept: array<u32>;
@group(0) @binding(3) var<storage, read_write> counts: array<atomic<u32>>;

var<workgroup> marks: array<u32, 64>;
var<workgroup> base: u32;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3u, @builtin(local_invocation_index) li: u32) {
    var keep = 0u;
    if (id.x < view.count.x) {
        let s = spheres[id.x];
        keep = 1u;
        for (var p = 0u; p < 6u; p++) {
            if (dot(view.planes[p].xyz, s.xyz) + view.planes[p].w < -s.w - SALT * 1e-9) {
                keep = 0u;
            }
        }
    }
    marks[li] = keep;
    workgroupBarrier();
    for (var step = 1u; step < 64u; step <<= 1u) {
        var v = marks[li];
        if (li >= step) {
            v += marks[li - step];
        }
        workgroupBarrier();
        marks[li] = v;
        workgroupBarrier();
    }
    if (li == 63u) {
        base = atomicAdd(&counts[0], marks[63]);
    }
    workgroupBarrier();
    if (keep == 1u) {
        kept[base + marks[li] - 1u] = id.x;
    }
}
