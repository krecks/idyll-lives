// The interface's quads (RUST-PLAN.md 4.2, U-01), drawn in pass 14 over the composed picture: one instanced strip
// for everything. Kinds: 0 a rounded rectangle with an inside border, 1 a glyph from the atlas, 2 glass (the
// blurred picture under the tint) with its own soft shadow round it, 3 a soft shadow alone. Colours are CSS values
// with straight alpha; the output is premultiplied and blended as the browser blends, in the canvas' own (gamma)
// space.

struct U {
  // The canvas' size in pixels.
  size: vec2f,
  dir: vec2f,
  sigma: f32,
  pad0: f32,
  pad1: vec2f,
}
@group(0) @binding(0) var<uniform> u: U;
@group(0) @binding(1) var atlas: texture_2d<f32>;
@group(0) @binding(2) var smp: sampler;
@group(0) @binding(3) var glass: texture_2d<f32>;

struct I {
  // Left, top, width, height in canvas pixels.
  @location(0) rect: vec4f,
  // A glyph's box in the atlas, in texels. Glass: how far the quad reaches past the panel for its shadow, the
  // shadow's drop, its alpha.
  @location(1) uv: vec4f,
  @location(2) color: vec4f,
  @location(3) border: vec4f,
  // Corner radius, border width, kind, a shadow's blur.
  @location(4) params: vec4f,
}

struct V {
  @builtin(position) pos: vec4f,
  // From the rectangle's centre, in pixels.
  @location(0) local: vec2f,
  @location(1) uv: vec2f,
  @location(2) @interpolate(flat) color: vec4f,
  @location(3) @interpolate(flat) border: vec4f,
  @location(4) @interpolate(flat) params: vec4f,
  @location(5) @interpolate(flat) half: vec2f,
  @location(6) @interpolate(flat) extra: vec4f,
}

@vertex
fn vs(@builtin(vertex_index) i: u32, in: I) -> V {
  let c = vec2f(f32(i & 1u), f32(i >> 1u));
  let p = in.rect.xy + c * in.rect.zw;
  var out: V;
  out.pos = vec4f(p.x / u.size.x * 2.0 - 1.0, 1.0 - p.y / u.size.y * 2.0, 0.0, 1.0);
  out.local = (c - 0.5) * in.rect.zw;
  out.uv = mix(in.uv.xy, in.uv.zw, c);
  out.color = in.color;
  out.border = in.border;
  out.params = in.params;
  out.half = in.rect.zw * 0.5;
  out.extra = in.uv;
  return out;
}

// The theme's shadow colour (#141e32).
const SHADOW = vec3f(0.078, 0.118, 0.196);

// The distance to a rounded rectangle's edge (negative inside).
fn sd(p: vec2f, half: vec2f, r: f32) -> f32 {
  let q = abs(p) - half + r;
  return length(max(q, vec2f(0.0))) + min(max(q.x, q.y), 0.0) - r;
}

@fragment
fn fs(v: V) -> @location(0) vec4f {
  let kind = v.params.z;
  if kind == 1.0 {
    let a = textureLoad(atlas, vec2i(v.uv), 0).r * v.color.a;
    return vec4f(v.color.rgb * a, a);
  }
  if kind == 3.0 {
    // The quad is the box grown by the blur; the shadow fades across it.
    let blur = v.params.w;
    let a = (1.0 - smoothstep(-blur, blur, sd(v.local, v.half - blur, v.params.x))) * v.color.a;
    return vec4f(v.color.rgb * a, a);
  }
  var half = v.half;
  var under = vec4f(0.0);
  if kind == 2.0 {
    // One quad for the panel and the shadow round it: nothing is blended under the panel, which hides it.
    half = v.half - v.extra.x;
    let blur = v.params.w;
    let shade = (1.0 - smoothstep(-blur, blur, sd(v.local - vec2f(0.0, v.extra.y), half, v.params.x))) * v.extra.z;
    under = vec4f(SHADOW * shade, shade);
    if sd(v.local, half, v.params.x) >= 0.5 {
      return under;
    }
  }
  let d = sd(v.local, half, v.params.x);
  var fill = v.color;
  if kind == 2.0 {
    let back = textureSampleLevel(glass, smp, v.pos.xy / u.size, 0.0).rgb;
    fill = vec4f(mix(back, v.color.rgb, v.color.a), 1.0);
  }
  // The border lies inside the edge, over the fill.
  let edge = v.border.a * (1.0 - clamp(0.5 - (d + v.params.y), 0.0, 1.0)) * step(0.001, v.params.y);
  let a = edge + fill.a * (1.0 - edge);
  let cover = clamp(0.5 - d, 0.0, 1.0);
  return vec4f(v.border.rgb * edge + fill.rgb * fill.a * (1.0 - edge), a) * cover + under * (1.0 - a * cover);
}
