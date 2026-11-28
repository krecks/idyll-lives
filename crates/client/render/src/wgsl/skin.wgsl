// The residents' skin pass (RUST-PLAN.md 2.1 pass 2, 2.2 "Residents"; R-06; today's vertex stage of
// shaders/character.ts): one dispatch over a flat list of jobs, each a (resident row, part mesh, vertex range), in
// the frame's compute pass before the cull. A job's vertices are skinned once into the resident's slot of the
// arena; every pass that draws the part reads them there (`lib/skinned.wgsl`) and skins nothing.
//
// The arena (`residents.rs`), in `vec4f`s:
//   0, 1            the header: x the first pose row, y the texels a row, z a row's first appearance texel, w the
//                   first unit (all whole numbers under 2^24)
//   pose0 ..        the pose rows (`client_scene::char_layout`): three texels a bone (its skinning matrix's rows),
//                   the appearance texels, the face's (channel, weight) pairs
//   units0 ..       a part mesh's vertices at rest, two `vec4f` each (fields, tone: read by the surfaces too), and
//                   the skinned slots, one `vec4f` a vertex: the position, and the normal as an octahedron's point
//                   in 12 bits a side (`oct`: a whole number under 2^24, so a float holds it as it is)
//
// What a vertex goes through, as today: the face morphs (`MORPH`), the cloth's ease off the skin (`BODY`, `CUT`; not
// the shadow-only copies), a shell's seated corrective (`CLOTH` and not `CUT`), the shadow-only copies drawn in along
// their normals (`CASTER`), the four bones' matrices, the hair's and hems' lag (`HAIR`, `CLOTH`). The position is
// divided by the weights' sum (today's fourth row of the summed matrices, through the perspective divide).
//@ compute skin entry=main layout=auto

const BONE_TEXELS: u32 = 3u;
/// The first (channel, weight) texel, after the appearance texels; the expression's texels, then all of them.
const PAIRS: u32 = 11u;
const EXPRESSION_TEXELS: i32 = 12;
const MORPH_TEXELS: i32 = 20;
/// The lag texels (`char_layout::SWAY_TEXEL`).
const SWAY_HAIR: u32 = 9u;
const SWAY_HEM: u32 = 10u;

// A job's flags (`residents.rs` `job`).
const BODY: u32 = 1u;
const CLOTH: u32 = 2u;
const CUT: u32 = 4u;
const HAIR: u32 = 8u;
const FAR: u32 = 16u;
const MORPH: u32 = 32u;
const CASTER: u32 = 64u;

struct Params {
    jobs: u32,
    // Vertices of all jobs, and the invocations a row of the dispatch has.
    total: u32,
    span: u32,
    // The arena's header.
    pose0: u32,
    width: u32,
    off: u32,
    units0: u32,
    // The texels of a part's morph header (`MorphSet::header_texels`).
    morph_header: u32,
}

struct Job {
    // Its first vertex in the dispatch (the jobs' counts summed), and its count.
    first: u32,
    count: u32,
    // Its part's first source vertex, its slot's first `vec4f` after `units0`, and its part's first vertex at rest
    // (two `vec4f` each from `units0`).
    src: u32,
    dst: u32,
    rest: u32,
    row: u32,
    flags: u32,
    pad: u32,
}

// A part's vertex at rest, 48 bytes: position, four bone indices (a byte each), normal, four weights (unorm8), the
// face morph block (x its first texel or -1, y the vertex's slot, z the slots a morph).
struct Source {
    pos: vec3f,
    joints: u32,
    normal: vec3f,
    weights: u32,
    morph: vec4f,
}

@group(0) @binding(0) var<uniform> params: Params;
@group(0) @binding(1) var<storage, read> jobs: array<Job>;
@group(0) @binding(2) var<storage, read> source: array<Source>;
// The set's face morphs, a texel each (`MorphSet::data`, its half floats widened).
@group(0) @binding(3) var<storage, read> morphs: array<vec4f>;
@group(0) @binding(4) var<storage, read_write> arena: array<vec4f>;

struct Skinned {
    pos: vec3f,
    normal: vec3f,
}

/// A unit normal as a point of the octahedron, 12 bits a side, in one whole number (`lib/skinned.wgsl` reads it).
fn oct(n: vec3f) -> f32 {
    var p = n.xy / (abs(n.x) + abs(n.y) + abs(n.z));
    if (n.z < 0.0) {
        p = (1.0 - abs(p.yx)) * select(vec2f(-1.0), vec2f(1.0), p >= vec2f(0.0));
    }
    let q = round((p * 0.5 + 0.5) * 4095.0);
    return q.x + q.y * 4096.0;
}

/// Appearance texel `k` of resident `row`.
fn appearance(row: u32, k: u32) -> vec4f {
    return arena[params.pose0 + row * params.width + params.off + k];
}

/// The top's ease at fields `f` with its neckline's distance `neck` (`thin`: the least of it kept at the neckline).
fn top_ease(f: vec4f, neck: f32, ease: vec4f, t4: vec4f, thin: f32) -> f32 {
    return mix(0.004 + 0.016 * (1.0 - smoothstep(1.12, 1.30, f.y)), 0.007, clamp(f.x + 1.0, 0.0, 1.0))
        * (thin + (1.0 - thin) * smoothstep(0.0, 0.06, neck))
        * ease.x
        * (1.0 - ease.z * (1.0 - smoothstep(t4.w, t4.w + 0.04, f.y)));
}

fn bottom_ease(y: f32) -> f32 {
    return 0.004 + 0.006 * (1.0 - smoothstep(0.6, 0.88, y)) + 0.016 * (1.0 - smoothstep(0.12, 0.5, y));
}

/// Source vertex `src` (its fields and tone at unit `rest`) as resident `row` wears it.
fn skin_vertex(src: u32, rest: u32, row: u32, flags: u32) -> Skinned {
    let v = source[src];
    let fields = arena[params.units0 + rest * 2u];
    let tone = arena[params.units0 + rest * 2u + 1u];
    var local = v.pos;
    var normal = v.normal;

    // The face morphs: the expression's pairs, then the resident's own face. A first channel of -1: none this frame.
    if ((flags & MORPH) != 0u && v.morph.x >= 0.0 && appearance(row, PAIRS).x > -0.5) {
        let base = u32(v.morph.x + 0.5);
        let slot = u32(v.morph.y + 0.5);
        let count = u32(v.morph.z + 0.5);
        for (var k = 0; k < MORPH_TEXELS; k++) {
            let pw = appearance(row, PAIRS + u32(k));
            // (The expression's pairs come first, a weight of 0 after the last one used: on to the identity's.)
            if (k < EXPRESSION_TEXELS && abs(pw.y) < 0.0001) {
                k = EXPRESSION_TEXELS - 1;
                continue;
            }
            for (var j = 0; j < 2; j++) {
                let w = select(pw.y, pw.w, j == 1);
                if (abs(w) < 0.0001) {
                    continue;
                }
                let ch = u32(select(pw.x, pw.z, j == 1) + 0.5);
                let lf = morphs[base + ch / 4u][ch % 4u];
                if (lf < -0.5) {
                    continue;
                }
                let t = base + params.morph_header + (u32(lf + 0.5) * count + slot) * 2u;
                local += morphs[t].xyz * w;
                normal += morphs[t + 1u].xyz * w;
            }
        }
    }

    // Cloth stands off the body it is painted on, as far as the resident's garments are loose (texel 8).
    if ((flags & (BODY | CUT)) != 0u && (flags & CASTER) == 0u) {
        let ease = appearance(row, 8u);
        let t4 = appearance(row, 4u);
        let over = step(0.5, t4.x);
        // (Texel 8 a: 1 the bottom worn as a shell, 2 the top, 3 both.)
        let legs = step(0.5, ease.w - 2.0 * step(1.5, ease.w));
        let tops = step(1.5, ease.w);
        if ((flags & CUT) != 0u) {
            // A cut shell: off the skin by the garment's ease, as the cloth painted on the low-detail body is.
            let f = vec4f(tone.x, fields.w, tone.y, tone.z);
            let neck = min(f.z - appearance(row, 2u).w, f.w - appearance(row, 3u).w);
            let bottom_in = min(min(t4.w - f.y, f.y - appearance(row, 5u).w), (-0.5 - f.x) * 0.55);
            let top = top_ease(f, neck, ease, t4, 0.7) * (1.0 - legs * (1.0 - over) * smoothstep(-0.004, 0.02, bottom_in));
            let lift = mix(top, bottom_ease(f.y) * ease.y, step(0.5, fields.z));
            local += normalize(v.normal) * (lift * clamp(local.y / max(f.y, 0.05), 0.3, 1.2));
        } else if (ease.x + ease.y + ease.w > 0.0) {
            let f = fields;
            let neck = min(f.z - appearance(row, 2u).w, f.w - appearance(row, 3u).w);
            let top_in = min(min((appearance(row, 0u).w - f.x) * 0.55, f.y - appearance(row, 1u).w), neck);
            let bottom_in = min(min(t4.w - f.y, f.y - appearance(row, 5u).w), (-0.5 - f.x) * 0.55);
            // (A garment worn as a shell, near the camera: the shell is the cloth, the body under it is not.)
            let worn = select(vec2f(tops, legs), vec2f(0.0), (flags & FAR) != 0u);
            let top = top_ease(f, neck, ease, t4, 0.25) * smoothstep(-0.004, 0.004, top_in) * (1.0 - worn.x)
                * (1.0 - worn.y * (1.0 - over) * smoothstep(-0.004, 0.02, bottom_in));
            let bottom = bottom_ease(f.y) * smoothstep(-0.004, 0.004, bottom_in) * ease.y * (1.0 - worn.y);
            // Well inside a shell the skin is drawn in a little.
            let in_top = worn.x * smoothstep(0.02, 0.05, top_in);
            let in_bottom = worn.y * smoothstep(0.02, 0.05, bottom_in) * (1.0 - (1.0 - worn.x) * over * smoothstep(-0.03, 0.0, top_in));
            let size = clamp(local.y / max(f.y, 0.05), 0.3, 1.2);
            local += normalize(v.normal) * ((max(top, bottom) - 0.006 * max(in_top, in_bottom)) * size);
        }
    }
    // Seated: a shell's corrective (its tone) as far as the thighs are turned forward (texel 4 b).
    if ((flags & (CLOTH | CUT)) == CLOTH) {
        local += tone.xyz * appearance(row, 4u).z;
    }
    // The shadow-only copies are drawn in along their normals, the hands left as they are.
    if ((flags & CASTER) != 0u) {
        let inset = 0.012 * select(1.0, 1.0 - smoothstep(0.85, 1.0, fields.x), (flags & BODY) != 0u);
        local -= v.normal * inset;
    }

    // The bones' matrices (three rows each), weighted; one of no weight is not read.
    let j = vec4u(v.joints & 0xffu, (v.joints >> 8u) & 0xffu, (v.joints >> 16u) & 0xffu, v.joints >> 24u);
    let w = unpack4x8unorm(v.weights);
    let bones = params.pose0 + row * params.width;
    var r0 = vec4f(0.0);
    var r1 = vec4f(0.0);
    var r2 = vec4f(0.0);
    for (var k = 0u; k < 4u; k++) {
        if (k == 0u || w[k] > 0.0) {
            let o = bones + j[k] * BONE_TEXELS;
            r0 += arena[o] * w[k];
            r1 += arena[o + 1u] * w[k];
            r2 += arena[o + 2u] * w[k];
        }
    }
    var moved = vec3f(r0.w, r1.w, r2.w);

    // Hair and hems lag behind the body, never towards its own axis.
    if ((flags & (HAIR | CLOTH)) != 0u) {
        var lag: vec4f;
        var loose: f32;
        var column = 1.0;
        if ((flags & HAIR) != 0u) {
            lag = appearance(row, SWAY_HAIR);
            loose = tone.x;
            column = smoothstep(lag.w - 0.03, lag.w + 0.05, v.pos.y);
        } else {
            lag = appearance(row, SWAY_HEM);
            let reach = mix(0.12, 0.3, step(0.5, fields.z));
            loose = pow(clamp(1.0 - fields.x / reach, 0.0, 1.0), 1.5) * step(fields.z, 1.5)
                * (1.0 - smoothstep(lag.w - 0.1, lag.w, v.pos.y));
        }
        let d = lag.xyz * loose;
        let a = vec3f(v.pos.x * column, 0.0, v.pos.z);
        let away = vec3f(dot(r0.xyz, a), dot(r1.xyz, a), dot(r2.xyz, a));
        moved += d - away * (min(dot(d, away), 0.0) / max(dot(away, away), 1e-8));
    }

    var out: Skinned;
    out.pos = (vec3f(dot(r0.xyz, local), dot(r1.xyz, local), dot(r2.xyz, local)) + moved) / max(w.x + w.y + w.z + w.w, 1e-6);
    out.normal = normalize(vec3f(dot(r0.xyz, normal), dot(r1.xyz, normal), dot(r2.xyz, normal)));
    return out;
}

// --- the pass (what is above is also the measure's vertex-stage skinning: `residents.rs` tests) ---

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3u) {
    let index = id.y * params.span + id.x;
    if (index >= params.total) {
        return;
    }
    // The job the vertex is in: the last whose first vertex is not past it.
    var lo = 0u;
    var hi = params.jobs;
    for (var s = 0u; s < 20u && hi - lo > 1u; s++) {
        let mid = (lo + hi) / 2u;
        if (jobs[mid].first <= index) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    let job = jobs[lo];
    let k = index - job.first;
    let v = skin_vertex(job.src + k, job.rest + k, job.row, job.flags);
    arena[params.units0 + job.dst + k] = vec4f(v.pos, oct(v.normal));
}
