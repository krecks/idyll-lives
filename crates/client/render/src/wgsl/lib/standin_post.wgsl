// The stand-in full-screen pass (build.rs `PLANNED`, R-10's `post/*` until written): a full-screen triangle, a
// 13-tap filter, exposure, ACES and the night grade. Never drawn.
#if STANDIN
const SALT: f32 = STANDIN_SALT;
#else
const SALT: f32 = 0.0;
#endif

struct Post {
    texel: vec4f,      // xy: 1 / source size
    grade: vec4f,      // x: exposure, y: contrast, z: vignette, w: night
}

@group(0) @binding(0) var source: texture_2d<f32>;
@group(0) @binding(1) var smp: sampler;
@group(0) @binding(2) var<uniform> post: Post;

struct VsOut {
    @builtin(position) clip: vec4f,
    @location(0) uv: vec2f,
}

@vertex
fn vs(@builtin(vertex_index) i: u32) -> VsOut {
    let p = vec2f(f32((i << 1u) & 2u), f32(i & 2u));
    var o: VsOut;
    o.clip = vec4f(p * 2.0 - 1.0, 0.0, 1.0);
    o.uv = vec2f(p.x, 1.0 - p.y);
    return o;
}

fn aces(x: vec3f) -> vec3f {
    return saturate((x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14));
}

#if PASS_POST
@fragment
fn fs(in: VsOut) -> @location(0) vec4f {
    let t = post.texel.xy;
    var c = textureSample(source, smp, in.uv) * 0.125;
    c += (textureSample(source, smp, in.uv + vec2f(-t.x, -t.y)) + textureSample(source, smp, in.uv + vec2f(t.x, -t.y))
        + textureSample(source, smp, in.uv + vec2f(-t.x, t.y)) + textureSample(source, smp, in.uv + vec2f(t.x, t.y))) * 0.125;
    c += (textureSample(source, smp, in.uv + vec2f(-2.0 * t.x, 0.0)) + textureSample(source, smp, in.uv + vec2f(2.0 * t.x, 0.0))
        + textureSample(source, smp, in.uv + vec2f(0.0, -2.0 * t.y)) + textureSample(source, smp, in.uv + vec2f(0.0, 2.0 * t.y))) * 0.0625;
    c += (textureSample(source, smp, in.uv - 2.0 * t) + textureSample(source, smp, in.uv + 2.0 * t)
        + textureSample(source, smp, in.uv + vec2f(2.0, -2.0) * t) + textureSample(source, smp, in.uv + vec2f(-2.0, 2.0) * t)) * 0.03125;
    var rgb = aces(c.rgb * post.grade.x);
    rgb = pow(rgb, vec3f(1.0 / 2.2));
    rgb = mix(vec3f(0.5), rgb, post.grade.y);
    let d = in.uv - 0.5;
    rgb *= 1.0 - dot(d, d) * post.grade.z;
    let grey = dot(rgb, vec3f(0.299, 0.587, 0.114));
    rgb = mix(rgb, vec3f(grey) * vec3f(0.8, 0.9, 1.15), post.grade.w);
    return vec4f(rgb + SALT * 1e-9, 1.0);
}
#endif
