// The picture under the interface (RUST-PLAN.md 2.1 pass 14, U-01): the kept HDR picture composed onto the canvas,
// and its blurred quarter-size copy for glass. `scene` is a stand-in for the scene's pass until the renderer keeps
// a real picture (R-05, R-10); `tone` is a stand-in for R-10's compose maths with the same kinds of steps.

struct U {
  // The target's size in pixels.
  size: vec2f,
  // `down`: one source texel in uv. `blur`: one texel along the pass' axis in uv.
  dir: vec2f,
  // `blur`: the Gaussian's sigma in texels.
  sigma: f32,
  pad0: f32,
  pad1: vec2f,
}
@group(0) @binding(0) var<uniform> u: U;
@group(0) @binding(1) var src: texture_2d<f32>;
@group(0) @binding(2) var smp: sampler;

struct V {
  @builtin(position) pos: vec4f,
  @location(0) uv: vec2f,
}

@vertex
fn full(@builtin(vertex_index) i: u32) -> V {
  let p = vec2f(f32((i << 1u) & 2u), f32(i & 2u));
  var out: V;
  out.pos = vec4f(p * 2.0 - 1.0, 0.0, 1.0);
  out.uv = vec2f(p.x, 1.0 - p.y);
  return out;
}

// A sky over fields with a few bright lamps, linear HDR: edges and highlights for the glass to blur.
@fragment
fn scene(v: V) -> @location(0) vec4f {
  let cell = floor(v.uv * u.size / (u.size.y / 22.0));
  let h = fract(sin(dot(cell, vec2f(12.9898, 78.233))) * 43758.5453);
  let sky = mix(vec3f(0.30, 0.50, 0.95), vec3f(0.95, 0.98, 1.20), v.uv.y * 2.0);
  let ground = mix(vec3f(0.08, 0.30, 0.07), vec3f(0.55, 0.42, 0.16), h) + step(0.96, h) * 6.0;
  return vec4f(mix(sky, ground, step(0.45, v.uv.y)), 1.0);
}

// Exposure, vignette, ACES (fitted), gamma 1/2.2, contrast.
fn tone(hdr: vec3f, uv: vec2f) -> vec3f {
  let d = uv - 0.5;
  var c = hdr * 1.1 * (1.0 - 0.35 * dot(d, d));
  c = clamp((c * (2.51 * c + 0.03)) / (c * (2.43 * c + 0.59) + 0.14), vec3f(0.0), vec3f(1.0));
  c = pow(c, vec3f(1.0 / 2.2));
  return clamp((c - 0.5) * 1.04 + 0.5, vec3f(0.0), vec3f(1.0));
}

// Pass 14's first draw: the kept picture composed and scaled to the canvas in one step.
@fragment
fn compose(v: V) -> @location(0) vec4f {
  return vec4f(tone(textureSampleLevel(src, smp, v.uv, 0.0).rgb, v.uv), 1.0);
}

// Pass 14's first draw when the composed picture itself is kept (2.1 pass 13's target): a copy scaled to the
// canvas. Here it copies the HDR stand-in as it is: the picture is wrong, the work is that of the copy.
@fragment
fn copy(v: V) -> @location(0) vec4f {
  return vec4f(textureSampleLevel(src, smp, v.uv, 0.0).rgb, 1.0);
}

// The quarter-size copy, composed: four linear taps are the 4 × 4 box.
@fragment
fn down(v: V) -> @location(0) vec4f {
  var c = tone(textureSampleLevel(src, smp, v.uv + u.dir * vec2f(-1.0, -1.0), 0.0).rgb, v.uv);
  c += tone(textureSampleLevel(src, smp, v.uv + u.dir * vec2f(1.0, -1.0), 0.0).rgb, v.uv);
  c += tone(textureSampleLevel(src, smp, v.uv + u.dir * vec2f(-1.0, 1.0), 0.0).rgb, v.uv);
  c += tone(textureSampleLevel(src, smp, v.uv + u.dir * vec2f(1.0, 1.0), 0.0).rgb, v.uv);
  return vec4f(c * 0.25, 1.0);
}

// One axis of the Gaussian: two texels a linear tap.
@fragment
fn blur(v: V) -> @location(0) vec4f {
  let k = 1.0 / (2.0 * u.sigma * u.sigma);
  let reach = i32(ceil(u.sigma * 2.5));
  var c = textureSampleLevel(src, smp, v.uv, 0.0).rgb;
  var w = 1.0;
  for (var i = 1; i <= reach; i += 2) {
    let a = exp(-f32(i * i) * k);
    let b = exp(-f32((i + 1) * (i + 1)) * k);
    let at = u.dir * ((f32(i) * a + f32(i + 1) * b) / (a + b));
    c += (textureSampleLevel(src, smp, v.uv + at, 0.0).rgb + textureSampleLevel(src, smp, v.uv - at, 0.0).rgb) * (a + b);
    w += 2.0 * (a + b);
  }
  return vec4f(c / w, 1.0);
}
