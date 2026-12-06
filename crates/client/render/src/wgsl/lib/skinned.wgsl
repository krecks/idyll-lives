// A resident's vertex as the skin pass left it (`skin.wgsl`, R-06): what a `vertex=none` surface of a part reads in
// place of skinning. A part is one instanced draw for everyone wearing it; an instance's row has the resident's pose
// row in `colour` (bit 16: the low-detail body) and, in `extra`, its slot's place less the part's first vertex (so `extra + vertex_index` is the
// vertex's `vec4f` of the slot: the draw's base vertex is the part's first vertex at rest).
#include "lib/instance.wgsl"

struct SkinnedVertex {
    // Game space.
    pos: vec3f,
    normal: vec3f,
    // The part's per-vertex fields and tone (`MeshPart`), as at rest.
    fields: vec4f,
    tone: vec4f,
    // The resident's pose row.
    row: u32,
    // The low-detail body (`residents::job::FAR`: painted whatever shell is worn near the camera).
    far: bool,
}

/// In an instance's `colour` beside the row: the part is the low-detail body (`residents::FAR_BIT`).
const FAR_BIT: u32 = 1u << 16u;

/// The normal `skin.wgsl`'s `oct` packed.
fn unoct(f: f32) -> vec3f {
    let y = floor(f / 4096.0);
    let p = vec2f(f - y * 4096.0, y) / 4095.0 * 2.0 - 1.0;
    let z = 1.0 - abs(p.x) - abs(p.y);
    let t = max(-z, 0.0);
    return normalize(vec3f(p - select(vec2f(-t), vec2f(t), p >= vec2f(0.0)), z));
}

fn skinned_vertex(i: Instance, vertex: u32) -> SkinnedVertex {
    let units0 = u32(arena[0].w);
    let skinned = arena[units0 + i.extra + vertex];
    let rest = units0 + vertex * 2u;
    var v: SkinnedVertex;
    v.pos = skinned.xyz;
    v.normal = unoct(skinned.w);
    v.fields = arena[rest];
    v.tone = arena[rest + 1u];
    v.row = i.colour & 0xffffu;
    v.far = (i.colour & FAR_BIT) != 0u;
    return v;
}

/// Appearance texel `k` of resident `row` (`client_scene::char_layout`: 0 skin, 1 top, 2 bottom, 3 hair, …).
fn resident_texel(row: u32, k: u32) -> vec4f {
    let h = arena[0];
    return arena[u32(h.x) + row * u32(h.y) + u32(h.z) + k];
}
