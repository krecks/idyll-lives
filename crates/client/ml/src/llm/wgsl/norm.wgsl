@group(0) @binding(0) var<storage, read> h: array<f32>;
@group(0) @binding(1) var<storage, read> w: array<f32>;
@group(0) @binding(2) var<storage, read_write> n: array<f32>;

var<workgroup> red: array<f32, 256>;

@compute @workgroup_size(256)
fn main(@builtin(local_invocation_index) i: u32) {
  var ss = 0.0;
  for (var a = i; a < H; a += 256u) {
    let v = 2.0 * h[a];
    ss += v * v;
  }
  red[i] = ss;
  workgroupBarrier();
  for (var s = 128u; s > 0u; s >>= 1u) {
    if (i < s) {
      red[i] += red[i + s];
    }
    workgroupBarrier();
  }
  let inv = 1.0 / sqrt(red[0] / f32(H) + EPS);
  for (var a = i; a < H; a += 256u) {
    n[a] = 2.0 * h[a] * inv * w[a];
  }
}
