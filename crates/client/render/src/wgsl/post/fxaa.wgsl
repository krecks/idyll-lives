// FXAA 3.11, quality preset 12 (RUST-PLAN.md 2.1 pass 13, R-10): Low's anti-aliasing, on the composed 8-bit picture (`compose`),
// onto the canvas, with the night grade at its end (the order: image processing, FXAA, grade). The `MALI` variant is
// dropped (RUST-PLAN.md 6, row 12).
//@ pipeline fxaa passes=post vertex=none target=canvas

#include "post/block.wgsl"

fn gameFxaaTex(c: vec2f) -> vec4f { return textureSampleLevel(source, smp, c, 0.0); }
fn gameFxaaOut(c: vec4f) -> vec4f { return vec4f(night_grade(clamp(c.rgb, vec3f(0.0), vec3f(1.0)), post.tone.z), 1.0); }
@fragment
fn fs(in: VsOut) -> @location(0) vec4f {
    // X-03 clean-room stub: see clean-room/spec/fxaa.md
    return gameFxaaOut(gameFxaaTex(in.uv));
}
