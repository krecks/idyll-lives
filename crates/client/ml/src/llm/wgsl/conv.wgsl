// The short convolution of a conv layer (H threads): in_proj's output t = [B, C, x]; the state keeps the last two
// B·x columns; out = C · (taps · [s0, s1, B·x]).
@group(0) @binding(0) var<storage, read> t: array<f32>;
@group(0) @binding(1) var<storage, read> taps: array<f32>;
@group(0) @binding(2) var<storage, read_write> cs: array<f32>;
@group(0) @binding(3) var<storage, read_write> out: array<f32>;

@compute @workgroup_size(256)
fn main(@builtin(global_invocation_id) g: vec3<u32>) {
  let c = g.x;
  let bx = t[c] * t[2u * H + c];
  let s0 = cs[2u * c];
  let s1 = cs[2u * c + 1u];
  let y = taps[3u * c] * s0 + taps[3u * c + 1u] * s1 + taps[3u * c + 2u] * bx;
  cs[2u * c] = s1;
  cs[2u * c + 1u] = bx;
  out[c] = t[H + c] * y;
}
