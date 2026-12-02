// The interface's quads (RUST-PLAN.md 4.2, U-01, U-02), drawn in pass 14 over the composed picture: instanced
// strips, one draw a clip window and image. Kinds (params.z):
//   0 a rounded rectangle with an inside border, and round it (in the same quad) its soft shadow
//   1 a glyph or a drawing's mask from the atlas
//   2 glass (the blurred picture under the tint), with border and shadow as 0
//   3 a soft shadow alone
//   4 a rounded rectangle filled from `color` to `border` along a direction
//   5 the same from the middle to the corners; with extra.x 1, to the box's sides (an ellipse), past them nothing,
//     halfway at extra.y of the way
//   6 a rounded part of an image
//   7 a ring's arc
//   8 a segment of a mountain's ghost's line (`kit::ghost`): its ends in uv (canvas pixels), the line's width in
//     params.x and its shadow's blur in params.w, whether it begins (1) or ends (2) its line in params.y
// Colours are CSS values with straight alpha; the output is premultiplied and blended as the browser blends, in the
// canvas' own (gamma) space.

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
@group(1) @binding(0) var image: texture_2d<f32>;

struct I {
  // Left, top, width, height in canvas pixels.
  @location(0) rect: vec4f,
  // 1: a glyph's box in the atlas, in texels. 0 and 2: how far the quad reaches past the box for its shadow, the
  // shadow's drop, its alpha, the box's opacity. 4: the direction (a unit vector). 6: the image's part (0..1).
  // 7: where the arc starts and how far it goes (turns, clockwise from the top), its thickness.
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
const TURN = 6.2831853;

// The distance to a rounded rectangle's edge (negative inside).
fn sd(p: vec2f, half: vec2f, r: f32) -> f32 {
  let q = abs(p) - half + r;
  return length(max(q, vec2f(0.0))) + min(max(q.x, q.y), 0.0) - r;
}

fn premultiplied(c: vec4f) -> vec4f {
  return vec4f(c.rgb * c.a, c.a);
}

// erf(x), within 1.2e-4 (Winitzki's).
fn erf(x: f32) -> f32 {
  let a = 0.147;
  let x2 = x * x;
  return sign(x) * sqrt(1.0 - exp(-x2 * (1.2732395 + a * x2) / (1.0 + a * x2)));
}

// Kind 8: the line (its colour, `width` wide) over its drop shadow (the border's colour: the line's alpha blurred by a
// Gaussian of `blur` across it). A pixel is the segment's whose nearest point is on it, and past an end only at its
// line's own ends (round caps), so the segments of a line draw each pixel once.
fn ghost_segment(v: V) -> vec4f {
  let a = v.extra.xy;
  let ab = v.extra.zw - a;
  let p = v.pos.xy;
  let t = dot(p - a, ab) / max(dot(ab, ab), 1e-6);
  let ends = u32(v.params.y);
  if (t < 0.0 && (ends & 1u) == 0u) || (t >= 1.0 && (ends & 2u) == 0u) {
    return vec4f(0.0);
  }
  let d = length(p - a - ab * clamp(t, 0.0, 1.0));
  let half = v.params.x * 0.5;
  let line = clamp(half + 0.5 - d, 0.0, 1.0) * v.color.a;
  let k = 1.0 / (max(v.params.w, 0.01) * 1.4142136);
  let blurred = 0.5 * (erf((d + half) * k) - erf((d - half) * k)) * v.color.a;
  let shadow = blurred * v.border.a * (1.0 - line);
  return vec4f(v.color.rgb * line + v.border.rgb * shadow, line + shadow);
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
  if kind == 8.0 {
    return ghost_segment(v);
  }
  if kind >= 4.0 {
    let cover = clamp(0.5 - sd(v.local, v.half, v.params.x), 0.0, 1.0);
    if kind == 4.0 {
      // (As CSS: the line through the middle along the direction, as long as the box's reach along it.)
      let reach = abs(v.extra.x) * v.half.x + abs(v.extra.y) * v.half.y;
      let t = clamp(dot(v.local, v.extra.xy) / max(reach, 0.001) * 0.5 + 0.5, 0.0, 1.0);
      return mix(premultiplied(v.color), premultiplied(v.border), t) * cover;
    }
    if kind == 5.0 {
      let r = length(v.local / max(v.half, vec2f(0.001)));
      if v.extra.x == 1.0 {
        let a = premultiplied(v.color);
        let b = premultiplied(v.border);
        let m = mix(a, b, 0.5);
        let mid = v.extra.y;
        let c = select(mix(m, b, clamp((r - mid) / max(1.0 - mid, 0.001), 0.0, 1.0)), mix(a, m, r / max(mid, 0.001)), r < mid);
        return c * cover;
      }
      let t = clamp(r / 1.41421, 0.0, 1.0);
      return mix(premultiplied(v.color), premultiplied(v.border), t) * cover;
    }
    if kind == 6.0 {
      // (Images hold colour times alpha.)
      return textureSampleLevel(image, smp, v.uv, 0.0) * vec4f(v.color.rgb, 1.0) * v.color.a * cover;
    }
    // 7: the ring's arc, its ends round.
    let width = v.extra.z;
    let radius = min(v.half.x, v.half.y) - width * 0.5;
    let start = v.extra.x * TURN;
    let sweep = v.extra.y * TURN;
    // The angle from the arc's start, clockwise from the top, in 0..TURN.
    let angle = atan2(v.local.x, -v.local.y) - start;
    let along = angle - floor(angle / TURN) * TURN;
    var d = abs(length(v.local) - radius) - width * 0.5;
    if along > sweep {
      // Past the end: the distance to the nearer end's round cap.
      let end = select(start, start + sweep, along - sweep < TURN - along);
      d = length(v.local - radius * vec2f(sin(end), -cos(end))) - width * 0.5;
    }
    return premultiplied(v.color) * clamp(0.5 - d, 0.0, 1.0);
  }
  // 0 and 2: one quad for the box and the shadow round it, so nothing is blended under the box, which hides it.
  let half = v.half - v.extra.x;
  let d = sd(v.local, half, v.params.x);
  var panel = vec4f(0.0);
  // How much of what lies under the box shows at this pixel.
  var through = 1.0;
  if d < 0.5 {
    var fill = v.color;
    if kind == 2.0 {
      let back = textureSampleLevel(glass, smp, v.pos.xy / u.size, 0.0).rgb;
      fill = vec4f(mix(back, v.color.rgb, v.color.a), 1.0);
    }
    // The border lies inside the edge, over the fill.
    let edge = v.border.a * (1.0 - clamp(0.5 - (d + v.params.y), 0.0, 1.0)) * step(0.001, v.params.y);
    let a = (edge + fill.a * (1.0 - edge)) * v.extra.w;
    let cover = clamp(0.5 - d, 0.0, 1.0);
    panel = vec4f((v.border.rgb * edge + fill.rgb * fill.a * (1.0 - edge)) * v.extra.w, a) * cover;
    through = 1.0 - a * cover;
  }
  // The shadow, only where it shows: not under an opaque box (most of a glass panel's pixels).
  if v.extra.x > 0.0 && through > 0.004 {
    let blur = v.params.w;
    let shade = (1.0 - smoothstep(-blur, blur, sd(v.local - vec2f(0.0, v.extra.y), half, v.params.x))) * v.extra.z;
    panel += vec4f(SHADOW * shade, shade) * through;
  }
  return panel;
}
