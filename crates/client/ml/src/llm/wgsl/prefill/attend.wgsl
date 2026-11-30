// The prompt's `attend` (HEADS × TP workgroups): `attend.wgsl`'s for token t at position st[0] + t over positions
// 0..=its own, q at q[t·HEADS·D..], scores at sc[t·HEADS·CTX..], out at o[t·HEADS·D..].
@group(0) @binding(0) var<storage, read> st: array<u32>;
@group(0) @binding(1) var<storage, read> q: array<f32>;
@group(0) @binding(2) var<storage, read> kv: array<f32>;
@group(0) @binding(3) var<storage, read_write> sc: array<f32>;
@group(0) @binding(4) var<storage, read_write> o: array<f32>;

var<workgroup> red: array<f32, 256>;

fn reduce_max(i: u32, v: f32) -> f32 {
  red[i] = v;
  workgroupBarrier();
  for (var s = 128u; s > 0u; s >>= 1u) {
    if (i < s) {
      red[i] = max(red[i], red[i + s]);
    }
    workgroupBarrier();
  }
  let out = red[0];
  workgroupBarrier();
  return out;
}

fn reduce_sum(i: u32, v: f32) -> f32 {
  red[i] = v;
  workgroupBarrier();
  for (var s = 128u; s > 0u; s >>= 1u) {
    if (i < s) {
      red[i] += red[i + s];
    }
    workgroupBarrier();
  }
  let out = red[0];
  workgroupBarrier();
  return out;
}

@compute @workgroup_size(256)
fn main(@builtin(local_invocation_index) i: u32, @builtin(workgroup_id) wg: vec3<u32>) {
  let head = wg.x;
  let tok = wg.y;
  let qo = tok * HEADS * D;
  let so = tok * HEADS * CTX;
  let kh = head / (HEADS / KVH);
  let n = min(st[0] + tok, CTX - 1u) + 1u;
  let scale = 1.0 / sqrt(f32(D));
  var m = -3.4e38;
  for (var p = i; p < n; p += 256u) {
    var d = 0.0;
    for (var e = 0u; e < D; e++) {
      d += q[qo + head * D + e] * kv[(kh * CTX + p) * D + e];
    }
    d *= scale;
    sc[so + head * CTX + p] = d;
    m = max(m, d);
  }
  let mx = reduce_max(i, m);
  var total = 0.0;
  for (var p = i; p < n; p += 256u) {
    let e = exp(sc[so + head * CTX + p] - mx);
    sc[so + head * CTX + p] = e;
    total += e;
  }
  let sum = reduce_sum(i, total);
  storageBarrier();
  let d = i % D;
  let g = i / D;
  var acc = 0.0;
  for (var p = g; p < n; p += 256u / D) {
    acc += sc[so + head * CTX + p] * kv[((KVH + kh) * CTX + p) * D + d];
  }
  red[i] = acc;
  workgroupBarrier();
  if (g == 0u) {
    var s = 0.0;
    for (var k = 0u; k < 256u / D; k++) {
      s += red[k * D + d];
    }
    o[qo + head * D + d] = s / sum;
  }
}
