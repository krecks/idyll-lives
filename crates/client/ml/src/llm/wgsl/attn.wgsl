// Attention over the cache. `rope` (HEADS + KVH workgroups of D threads): per head RMS norm, rotary halves (not
// interleaved), k and v into the cache at the position; q out. `attend` (HEADS workgroups): softmax(q·k / sqrt(D))
// over positions 0..=pos, weighted v. The cache: [2][KVH][CTX][D] (keys, then values).
@group(0) @binding(0) var<storage, read> st: array<u32>;
@group(0) @binding(1) var<storage, read> t: array<f32>;
@group(0) @binding(2) var<storage, read> nq: array<f32>;
@group(0) @binding(3) var<storage, read> nk: array<f32>;
@group(0) @binding(4) var<storage, read> cosb: array<f32>;
@group(0) @binding(5) var<storage, read> sinb: array<f32>;
@group(0) @binding(6) var<storage, read_write> q: array<f32>;
@group(0) @binding(7) var<storage, read_write> kv: array<f32>;

var<workgroup> red: array<f32, 256>;
var<workgroup> val: array<f32, 256>;

@compute @workgroup_size(64)
fn rope(@builtin(local_invocation_index) i: u32, @builtin(workgroup_id) wg: vec3<u32>) {
  let pos = st[0];
  let is_q = wg.x < HEADS;
  let head = select(wg.x - HEADS, wg.x, is_q);
  let base = select(HEADS * D + head * D, head * D, is_q);
  let v = t[base + i];
  red[i] = v * v;
  workgroupBarrier();
  for (var s = D / 2u; s > 0u; s >>= 1u) {
    if (i < s) {
      red[i] += red[i + s];
    }
    workgroupBarrier();
  }
  let inv = 1.0 / sqrt(red[0] / f32(D) + EPS);
  let w = select(nk[i], nq[i], is_q);
  val[i] = v * inv * w;
  workgroupBarrier();
  let half = D / 2u;
  let j = i % half;
  let c = cosb[pos * half + j];
  let s = sinb[pos * half + j];
  var r: f32;
  if (i < half) {
    r = val[i] * c - val[i + half] * s;
  } else {
    r = val[i] * c + val[i - half] * s;
  }
  if (is_q) {
    q[base + i] = r;
  } else {
    kv[(head * CTX + pos) * D + i] = r;
    kv[((KVH + head) * CTX + pos) * D + i] = t[(HEADS + KVH) * D + head * D + i];
  }
}
