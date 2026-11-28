// Bloom on the lights (RUST-PLAN.md 2.1 pass 12, R-10): today's PlayCanvas bloom (`FramePassBloom`, its downsample
// and upsample chunks), drawn only at night. The resolved scene is box-filtered to half size (`bloom_half`, negative
// values dropped); then halved again level by level by a 13-tap filter (`bloom_first` keeps only what is above the
// threshold, with a soft knee; `bloom_down` the rest), and added back up the chain by a 9-tap tent (`bloom_up`, blended
// onto each level's own downsample). The compose adds level 0 (`post.wgsl`).
//@ pipeline bloom_half passes=post vertex=none defines=BOX later
//@ pipeline bloom_first passes=post vertex=none defines=PREFILTER later
//@ pipeline bloom_down passes=post vertex=none later
//@ pipeline bloom_up passes=post vertex=none blend=add defines=UP later

#include "post/block.wgsl"

fn at(uv: vec2f) -> vec3f {
    return textureSampleLevel(source, smp, uv, 0.0).rgb;
}

@fragment
fn fs(in: VsOut) -> @location(0) vec4f {
    let t = 1.0 / vec2f(textureDimensions(source));
    let x = t.x;
    let y = t.y;
    let u = in.uv;
#if BOX
    let value = max(at(u), vec3f(0.0));
#elif UP
    var value = at(u) * 0.25;
    value += (at(u + vec2f(0.0, y)) + at(u + vec2f(-x, 0.0)) + at(u + vec2f(x, 0.0)) + at(u - vec2f(0.0, y))) * 0.125;
    value += (at(u + vec2f(-x, y)) + at(u + vec2f(x, y)) + at(u - vec2f(x, y)) + at(u + vec2f(x, -y))) * 0.0625;
#else
    var value = at(u) * 0.125;
    value += (at(u + vec2f(-2.0 * x, 2.0 * y)) + at(u + vec2f(2.0 * x, 2.0 * y)) + at(u - 2.0 * t) + at(u + vec2f(2.0 * x, -2.0 * y))) * 0.03125;
    value += (at(u + vec2f(0.0, 2.0 * y)) + at(u + vec2f(-2.0 * x, 0.0)) + at(u + vec2f(2.0 * x, 0.0)) + at(u - vec2f(0.0, 2.0 * y))) * 0.0625;
    value += (at(u + vec2f(-x, y)) + at(u + t) + at(u - t) + at(u + vec2f(x, -y))) * 0.125;
#endif
#if PREFILTER
    let luminance = max(value.r, max(value.g, value.b));
    let threshold = post.bloom.y;
    let knee = post.bloom.z;
    var soft = clamp(luminance - threshold + knee, 0.0, 2.0 * knee);
    soft = soft * soft / (4.0 * knee + 1e-4);
    value *= clamp(max(soft, luminance - threshold) / max(luminance, 1e-4), 0.0, 1.0);
#endif
    return vec4f(value, 1.0);
}
