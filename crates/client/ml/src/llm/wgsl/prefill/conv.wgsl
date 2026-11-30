// The prompt's short convolution (H threads, each a channel through the dispatch's tokens in order): `conv.wgsl`
// with in_proj's outputs at t[tok·3H..]; the state moves on only for the real tokens (st[12]).
@group(0) @binding(0) var<storage, read> t: array<f32>;
@group(0) @binding(1) var<storage, read> taps: array<f32>;
@group(0) @binding(2) var<storage, read_write> cs: array<f32>;
@group(0) @binding(3) var<storage, read_write> out: array<f32>;
@group(0) @binding(4) var<storage, read> st: array<u32>;

@compute @workgroup_size(256)
fn main(@builtin(global_invocation_id) g: vec3<u32>) {
  let c = g.x;
  let n = st[12];
  var s0 = cs[2u * c];
  var s1 = cs[2u * c + 1u];
  for (var k = 0u; k < TP; k++) {
    let at = k * 3u * H;
    let bx = t[at + c] * t[at + 2u * H + c];
    let y = taps[3u * c] * s0 + taps[3u * c + 1u] * s1 + taps[3u * c + 2u] * bx;
    if (k < n) {
      s0 = s1;
      s1 = bx;
    }
    out[k * H + c] = t[at + H + c] * y;
  }
  cs[2u * c] = s0;
  cs[2u * c + 1u] = s1;
}
