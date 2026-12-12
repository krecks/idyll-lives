// The wall cutaway, Build mode's wall hole and the dug-out ground.
// None of them applies in the shadow passes: the house casts with its walls at full height in every wall mode (the
// sun comes in through windows and doorways), and the sun's rows of a house take the static format (`build.rs`).
//
// - The cut (`cut_vertex`, the vertex stage of `vertex=house`): the wall-cut stream (`Geo`'s `cut`, u8 × 4 a vertex)
//   is mask A, kind, mask B, sink (mm). A vertex is cut when the camera looks along a direction set in both masks
//   (`frame.rooms.cut.z`'s look bits), or every wall is down (`.x`), unless its instance has `FLAG_WALLS_UP` (a storey
//   under the one in view: it stands whole, the storey in view on it). Kind 1 (`CUT_CLAMP`) clamps it to the stub
//   height (`.y`, in the mesh's own space: a storey's) less its sink (an eased wall top's faces and its chamfer's
//   foot); kind 2 (`CUT_HIDE`: window frames and panes, the wall above and beside an opening, door leaves) sends every vertex
//   of it to one point, so its triangles have no area and nothing is drawn. (Lowering it below the floor hid it under
//   the ground only on the ground storey: an upper storey's came down into the rooms below.)
// - The hole (`in_wall_hole`, only in `house_preview`'s fragment stage: a `discard` kept off the main opaque
//   pipeline): what lies within `hole_span.x` of the segment `hole`, between heights `.y` and `.z`.
// - The dig (`dug`, for the ground's dig variant): fragments of a landscape draw (instance flag `FLAG_DIG`) inside the
//   rectangle `dig` above `dig_span.y` while `dig_span.x` is on; `FLAG_DIG_WHOLE` (the water's) at any height, or the
//   sea's sheet under the land would show in the pit.
#include "lib/bind.wgsl"

/// A vertex's kind in the wall-cut stream (`geometry.rs` `Cut`).
const CUT_KEEP: u32 = 0u;
const CUT_CLAMP: u32 = 1u;
const CUT_HIDE: u32 = 2u;
/// Where a hidden vertex goes (the mesh's space).
const CUT_POINT: vec3f = vec3f(0.0, -2.0, 0.0);

/// Instance flags of the dig (`rooms.rs` `flags`; bits 8 and up are the shading packages').
const FLAG_DIG: u32 = 1u << 8u;
const FLAG_DIG_WHOLE: u32 = 1u << 9u;
/// A house draw kept whole whatever the wall mode (`rooms.rs` `flags::WALLS_UP`).
const FLAG_WALLS_UP: u32 = 1u << 17u;

/// Where a house vertex at `p` (its mesh's space) stands in the wall mode in view, by its wall-cut stream `cut` and
/// its instance's `flags`.
fn cut_vertex(p: vec3f, cut: vec4u, flags: u32) -> vec3f {
    let c = frame.rooms.cut;
    let look = u32(c.z);
    if ((flags & FLAG_WALLS_UP) != 0u || (c.x < 0.5 && ((cut.x & look) == 0u || (cut.z & look) == 0u))) {
        return p;
    }
    if (cut.y == CUT_HIDE) {
        return CUT_POINT;
    }
    if (cut.y == CUT_CLAMP) {
        return vec3f(p.x, min(p.y, c.y - f32(cut.w) * 0.001), p.z);
    }
    return p;
}

/// Whether `p` (game space) is in the stretch of wall Build mode's preview stands in for.
fn in_wall_hole(p: vec3f) -> bool {
    let span = frame.rooms.hole_span;
    if (span.x <= 0.0) {
        return false;
    }
    let h = frame.rooms.hole;
    let ab = h.zw - h.xy;
    let t = dot(p.xz - h.xy, ab) / max(dot(ab, ab), 1e-6);
    let off = p.xz - (h.xy + ab * t);
    return t >= 0.0 && t <= 1.0 && dot(off, off) < span.x * span.x && p.y > span.y && p.y < span.z;
}

/// Whether a fragment at `p` of an instance with `flags` is dug away.
fn dug(p: vec3f, flags: u32) -> bool {
    let r = frame.rooms.dig;
    let whole = (flags & FLAG_DIG_WHOLE) != 0u;
    return ((flags & FLAG_DIG) != 0u || whole) && frame.rooms.dig_span.x > 0.5 && (p.y > frame.rooms.dig_span.y || whole)
        && p.x > r.x && p.x < r.z && p.z > r.y && p.z < r.w;
}
