// A prompt GEMM's input (TP workgroups, one a token): x[t·K..] RMS-normed by nw after times PRE (NORM 1) or as it
// is, into xn with each 8 inputs as the weights' nibbles take them (the even ones, then the odd ones: the GEMM's dots
// read them without a shuffle), and each 32-block's input sum into bs as the decode GEMV takes it (SHARED: its
// workgroup-memory sums; else the sums on the way). Prepended: K, NORM, PRE, EPS, SHARED.
const NB: u32 = K / 32u;

@group(0) @binding(0) var<storage, read> x: array<vec4<f32>>;
@group(0) @binding(1) var<storage, read> nw: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read_write> xn: array<vec4<f32>>;
@group(0) @binding(3) var<storage, read_write> bs: array<f32>;

var<workgroup> red: array<f32, 256>;

@compute @workgroup_size(256)
fn main(@builtin(local_invocation_index) lid: u32, @builtin(workgroup_id) wg: vec3<u32>) {
  let base = wg.x * (K / 4u);
  var inv = 1.0;
  if (NORM == 1u) {
    var ss = 0.0;
    for (var i = lid; i < K / 4u; i += 256u) {
      let v = x[base + i] * PRE;
      ss += dot(v, v);
    }
    red[lid] = ss;
    workgroupBarrier();
    for (var s = 128u; s > 0u; s >>= 1u) {
      if (lid < s) {
        red[lid] += red[lid + s];
      }
      workgroupBarrier();
    }
    inv = 1.0 / sqrt(red[0] / f32(K) + EPS);
  }
  for (var q = lid; q < K / 8u; q += 256u) {
    var a = x[base + 2u * q];
    var b = x[base + 2u * q + 1u];
    if (NORM == 1u) {
      a = a * PRE * inv * nw[2u * q];
      b = b * PRE * inv * nw[2u * q + 1u];
    }
    xn[base + 2u * q] = vec4<f32>(a.x, a.z, b.x, b.z);
    xn[base + 2u * q + 1u] = vec4<f32>(a.y, a.w, b.y, b.w);
  }
  for (var bl = lid; bl < NB; bl += 256u) {
    var t = vec4<f32>(0.0);
    var sx = 0.0;
    for (var j = 0u; j < 8u; j++) {
      var v = x[base + bl * 8u + j];
      if (NORM == 1u) {
        v = v * PRE * inv * nw[bl * 8u + j];
      }
      t += v;
      if (j % 2u == 1u) {
        sx += dot(x[base + bl * 8u + j - 1u] + v, vec4<f32>(1.0));
      }
    }
    bs[wg.x * NB + bl] = select(sx, dot(t, vec4<f32>(1.0)), SHARED == 1u);
  }
}
