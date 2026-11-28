// A resident's vertex as the skin pass left it (`skin.wgsl`, R-06): what a `vertex=none` surface of a part reads in
// place of skinning. A part is one instanced draw for everyone wearing it; an instance's row has the resident's pose
// row in `colour` and, in `extra`, its slot's first unit less the part's own (so `extra + vertex_index` is the vertex's
// unit: the draw's base vertex is the part's first unit at rest).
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
}

fn skinned_vertex(i: Instance, vertex: u32) -> SkinnedVertex {
    let units0 = u32(arena[0].w);
    let at = units0 + (i.extra + vertex) * 2u;
    let rest = units0 + vertex * 2u;
    var v: SkinnedVertex;
    v.pos = arena[at].xyz;
    v.normal = arena[at + 1u].xyz;
    v.fields = arena[rest];
    v.tone = arena[rest + 1u];
    v.row = i.colour;
    return v;
}

/// Appearance texel `k` of resident `row` (`client_scene::char_layout`: 0 skin, 1 top, 2 bottom, 3 hair, …).
fn resident_texel(row: u32, k: u32) -> vec4f {
    let h = arena[0];
    return arena[u32(h.x) + row * u32(h.y) + u32(h.z) + k];
}
