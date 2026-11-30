// The prompt's `rope` ((HEADS + KVH) × TP workgroups): `attn.wgsl`'s for token t at position st[0] + t, its q/k/v
// at t_[t·NQ..], q out at q[t·HEADS·D..]; k and v go into the cache only for the real tokens (st[12]).
@group(0) @binding(0) var<storage, read> st: array<u32>;
@group(0) @binding(1) var<storage, read> t_: array<f32>;
@group(0) @binding(2) var<storage, read> nq: array<f32>;
@group(0) @binding(3) var<storage, read> nk: array<f32>;
@group(0) @binding(4) var<storage, read> cosb: array<f32>;
@group(0) @binding(5) var<storage, read> sinb: array<f32>;
@group(0) @binding(6) var<storage, read_write> q: array<f32>;
@group(0) @binding(7) var<storage, read_write> kv: array<f32>;

const NQ: u32 = (HEADS + 2u * KVH) * D;

var<workgroup> red: array<f32, 256>;
var<workgroup> val: array<f32, 256>;

@compute @workgroup_size(64)
fn main(@builtin(local_invocation_index) i: u32, @builtin(workgroup_id) wg: vec3<u32>) {
  let tok = wg.y;
  let pos = min(st[0] + tok, CTX - 1u);
  let is_q = wg.x < HEADS;
  let head = select(wg.x - HEADS, wg.x, is_q);
  let base = select(HEADS * D + head * D, head * D, is_q);
  let v = t_[tok * NQ + base + i];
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
    q[tok * HEADS * D + base + i] = r;
  } else if (tok < st[12]) {
    kv[(head * CTX + pos) * D + i] = r;
    kv[((KVH + head) * CTX + pos) * D + i] = t_[tok * NQ + (HEADS + KVH) * D + head * D + i];
  }
}
