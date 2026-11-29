// The grass's cull (RUST-PLAN.md 2.1 pass 3, 3 "Grass blades and the lawn ground"; R-14; `grass.rs` runs it and holds
// the same rule on the CPU as the reference). Three dispatches in the frame's one compute pass, over the window of
// 2 m patches round the eye (`window`: `side` × `side` cells, written by the CPU when the eye crosses a patch):
//
//   choose  a workgroup a row of the window. A cell: whether any grass grows in its patch, it is within the blades'
//           reach and its sphere inside the view's planes; then the blades the share at its nearest point asks for
//           (a blade past it is never emitted), in bunches of `BUNCH`, and its class (its blades' segments: 3, 2, 1,
//           as today's draws by distance). The bunches of its class before it in its row are counted in workgroup
//           memory; the row's sums a class go to `rows`.
//   bases   one invocation: the rows' sums made running sums, the classes laid one after another in `bunches` (their
//           firsts in its heads), the three draws' instance counts into their indirect arguments.
//   emit    a cell's bunches written into its class's list at its place: (cell, bunch), in cell order.
//
// The order is the cells' (row by row), the same every frame: no atomics, so equal-depth blades do not flicker and a
// shot is the same picture twice. `grass.wgsl` draws a class by one indexed indirect draw, an instance a bunch.
//@ compute grass_choose entry=choose layout=auto
//@ compute grass_bases entry=bases layout=auto
//@ compute grass_emit entry=emit layout=auto

// `GRASS` (`client_scene::nature::grass`): the patch (m), its blades at full density, full density within (m).
const PATCH: f32 = 2.0;
const PER_PATCH: f32 = 448.0;
const NEAR: f32 = 20.0;
// The blades a bunch (an instance of a draw); `grass.rs` `BUNCH`.
const BUNCH: u32 = 16u;
// A patch's sphere round its middle, 0.15 m over the ground (`pc/grass.ts`: the blades lean out of their patch).
const RADIUS: f32 = 1.9;
// The draws' blades (`GRASS.lods` 1 and 2): a patch that wants no more than these has blades of 2 segments, of 1.
const TWO: f32 = 317.0;
const ONE: f32 = 224.0;
// The eye's room the draws were chosen with (`pc/grass.ts` `SLACK`): kept in the segments' rule, so a blade has the
// segments it had.
const SLACK: f32 = 0.4;
// The window's side at most: a row is a workgroup.
const ROW: u32 = 128u;
// The words before the lists in `bunches`: each class's first.
const HEADS: u32 = 4u;

struct Params {
    // The view's planes, inward (unit normal, distance).
    planes: array<vec4f, 6>,
    // xyz: the eye; w: the blades' reach (m).
    eye: vec4f,
    // xy: the window's corner (game xz, m); z: the preset's share of the blades; w: the nearest class drawn.
    at: vec4f,
    // x: the window's side (cells).
    side: vec4u,
}

@group(0) @binding(0) var<uniform> params: Params;
// A cell: its ground's height at its corner, its slope along x and along z, 1 where any grass grows.
@group(0) @binding(1) var<storage, read> window: array<vec4f>;
// A cell: its class (2 bits), its bunches (5 bits), the bunches of its class before it in its row.
@group(0) @binding(2) var<storage, read_write> cells: array<u32>;
// A row: its bunches a class; after `bases`, those of the rows before it.
@group(0) @binding(3) var<storage, read_write> rows: array<vec4u>;
// The three draws' indirect arguments (five words each; word 1 is the instance count).
@group(0) @binding(4) var<storage, read_write> args: array<u32>;
// `HEADS` words (each class's first bunch), then the bunches: cell | bunch << 16.
@group(0) @binding(5) var<storage, read_write> bunches: array<u32>;

var<workgroup> row: array<u32, ROW>;

/// A cell's class and bunches (`grass.rs` `chosen` is the same rule), 0: nothing drawn.
fn chosen(x: u32, y: u32) -> u32 {
    let cell = window[y * params.side.x + x];
    if (cell.w < 0.5) {
        return 0u;
    }
    let corner = params.at.xy + vec2f(f32(x), f32(y)) * PATCH;
    let eye = params.eye.xyz;
    let slope = cell.yz;
    let mid = cell.x + (slope.x + slope.y) * (PATCH * 0.5);
    // Its nearest point: of its square, and as near in height as its slope brings a corner.
    let flat = max(max(corner - eye.xz, eye.xz - (corner + PATCH)), vec2f(0.0));
    let up = max(abs(eye.y - mid) - (abs(slope.x) + abs(slope.y)) * (PATCH * 0.5), 0.0);
    let d = length(vec3f(flat.x, up, flat.y));
    if (d > params.eye.w) {
        return 0u;
    }
    let centre = vec3f(corner.x + PATCH * 0.5, mid + 0.15, corner.y + PATCH * 0.5);
    for (var k = 0u; k < 6u; k++) {
        let plane = params.planes[k];
        if (dot(plane.xyz, centre) + plane.w < -RADIUS) {
            return 0u;
        }
    }
    // A blade is drawn while (its number + 0.5) / PER_PATCH is under the share at its own root, never over this one.
    let blades = clamp(ceil(min(1.0, NEAR / max(d, 0.001)) * params.at.z * PER_PATCH - 0.5), 0.0, PER_PATCH);
    let want = min(1.0, NEAR / max(d - SLACK, 0.001)) * params.at.z * PER_PATCH;
    var kind = 0u;
    if (want <= TWO) {
        kind = 1u;
    }
    if (want <= ONE) {
        kind = 2u;
    }
    kind = max(kind, u32(params.at.w));
    return kind | (((u32(blades) + BUNCH - 1u) / BUNCH) << 2u);
}

@compute @workgroup_size(128, 1, 1)
fn choose(@builtin(local_invocation_id) local: vec3u, @builtin(workgroup_id) group: vec3u) {
    let side = params.side.x;
    let x = local.x;
    var mine = 0u;
    if (x < side) {
        mine = chosen(x, group.y);
    }
    row[x] = mine;
    workgroupBarrier();
    if (x >= side) {
        return;
    }
    var before = 0u;
    if (mine != 0u) {
        for (var i = 0u; i < x; i++) {
            let other = row[i];
            if ((other & 3u) == (mine & 3u)) {
                before += other >> 2u;
            }
        }
    }
    cells[group.y * side + x] = mine | (before << 7u);
    if (x == 0u) {
        var sums: array<u32, 4>;
        for (var i = 0u; i < side; i++) {
            sums[row[i] & 3u] += row[i] >> 2u;
        }
        rows[group.y] = vec4u(sums[0], sums[1], sums[2], 0u);
    }
}

@compute @workgroup_size(1)
fn bases() {
    var total = vec3u(0u);
    for (var y = 0u; y < params.side.x; y++) {
        let sums = rows[y].xyz;
        rows[y] = vec4u(total, 0u);
        total += sums;
    }
    bunches[0] = HEADS;
    bunches[1] = HEADS + total.x;
    bunches[2] = HEADS + total.x + total.y;
    args[1] = total.x;
    args[6] = total.y;
    args[11] = total.z;
}

@compute @workgroup_size(8, 8, 1)
fn emit(@builtin(global_invocation_id) id: vec3u) {
    let side = params.side.x;
    if (id.x >= side || id.y >= side) {
        return;
    }
    let at = id.y * side + id.x;
    let cell = cells[at];
    let count = (cell >> 2u) & 31u;
    if (count == 0u) {
        return;
    }
    let kind = cell & 3u;
    let first = bunches[kind] + rows[id.y][kind] + (cell >> 7u);
    for (var m = 0u; m < count; m++) {
        bunches[first + m] = at | (m << 16u);
    }
}
