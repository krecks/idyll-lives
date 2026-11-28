// Line-list debug pipelines (`dev` only, RUST-PLAN.md 2.2): wireframes and the inspect page's overlays.
// Vertex: position f32 × 3 and colour unorm8 × 4 (16 B).
//@ pipeline lines passes=main vertex=lines blend=alpha depth=test lines dev later
//@ pipeline lines_over passes=main vertex=lines blend=alpha depth=always lines dev later

struct Frame {
    view_proj: mat4x4f,
}

@group(0) @binding(0) var<uniform> frame: Frame;

struct VsOut {
    @builtin(position) clip: vec4f,
    @location(0) colour: vec4f,
}

@vertex
fn vs(@location(0) pos: vec3f, @location(1) colour: vec4f) -> VsOut {
    return VsOut(frame.view_proj * vec4f(pos, 1.0), colour);
}

@fragment
fn fs(in: VsOut) -> @location(0) vec4f {
    return in.colour;
}
