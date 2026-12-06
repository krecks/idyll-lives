// A mirror's glass (R-12, `mirrors.rs`; today's `mirrors.ts` `GLASS_EMISSIVE`): the unit square (or the disc of 40
// sides) in its face's plane, unlit, showing its reflection looked up through the game camera's view × projection of
// when the reflection was drawn: the reflection in gamma space times 0.92, plus a hint of the glass's tint, back to
// linear (the image processing comes after, on the whole picture).
//@ pipeline mirror_glass passes=main vertex=none layout=post cull=none

struct Glass {
    view_proj: mat4x4f,
    lookup: mat4x4f,
    face: mat4x4f,
    // rgb: the tint; w 1: a disc.
    tint: vec4f,
}

@group(0) @binding(0) var reflection: texture_2d<f32>;
@group(0) @binding(1) var smp: sampler;
@group(0) @binding(2) var<uniform> glass: Glass;

struct VsOut {
    @builtin(position) clip: vec4f,
    @location(0) world: vec3f,
}

const TAU = 6.283185307179586;
const SIDES = 40u;

@vertex
fn vs(@builtin(vertex_index) i: u32) -> VsOut {
    var at: vec2f;
    if (glass.tint.w > 0.5) {
        // Triangle t: the centre and two points of the rim.
        let t = i / 3u;
        let k = i % 3u;
        let a = f32(t + select(0u, 1u, k == 1u)) / f32(SIDES) * TAU;
        at = select(vec2f(cos(a), sin(a)) * 0.5, vec2f(0.0), k == 0u);
    } else {
        var corner = array(vec2f(-0.5, -0.5), vec2f(0.5, 0.5), vec2f(0.5, -0.5), vec2f(-0.5, -0.5), vec2f(-0.5, 0.5), vec2f(0.5, 0.5));
        at = corner[i];
    }
    let world = (glass.face * vec4f(at, 0.0, 1.0)).xyz;
    return VsOut(glass.view_proj * vec4f(world, 1.0), world);
}

@fragment
fn fs(in: VsOut) -> @location(0) vec4f {
    let c = glass.lookup * vec4f(in.world, 1.0);
    let seen = textureSampleLevel(reflection, smp, c.xy / c.w, 0.0).rgb;
    return vec4f(pow(pow(max(seen, vec3f(0.0)), vec3f(1.0 / 2.2)) * 0.92 + glass.tint.rgb, vec3f(2.2)), 1.0);
}
