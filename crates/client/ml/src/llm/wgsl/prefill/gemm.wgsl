// The prompt's 4-bit block-32 GEMM: `gemv.wgsl` for TP tokens a dispatch, each weight block read once for all of
// them; per token the same sums in the same order as the GEMV. The input comes from `prep.wgsl` (normed if the GEMV
// norms it, each 8 as the nibbles take them, the block sums as the GEMV takes them). Prepended: K, ROWS, MODE (0
// write, 1 add into y, 2 y = silu(row r) · row r + ROWS), LANES, TP. Token t's input at x[t·K..], output at
// y[t·ROWS..].
const NB: u32 = K / 32u;
const ZROW: u32 = (K + 63u) / 64u;
const RPW: u32 = 256u / LANES;

@group(0) @binding(0) var<storage, read> x: array<vec4<f32>>;
@group(0) @binding(1) var<storage, read> bs: array<f32>;
@group(0) @binding(2) var<storage, read> wq: array<vec4<u32>>;
@group(0) @binding(3) var<storage, read> ws: array<f32>;
@group(0) @binding(4) var<storage, read> wz: array<u32>;
@group(0) @binding(5) var<storage, read_write> y: array<f32>;


const LO: vec4<u32> = vec4<u32>(0u, 8u, 16u, 24u);
const HI: vec4<u32> = vec4<u32>(4u, 12u, 20u, 28u);

fn zp(r: u32, b: u32) -> f32 {
  let i = r * ZROW + b / 2u;
  let byte = (wz[i / 4u] >> ((i % 4u) * 8u)) & 0xffu;
  return f32((byte >> ((b & 1u) * 4u)) & 15u);
}

// The input TH tokens at a time in workgroup memory: LANES blocks (one a lane) of each, read there by the 32 rows
// rather than each from global memory.
const TH: u32 = 8u;
const TILE: u32 = LANES * 8u;
var<workgroup> xs: array<vec4<f32>, TILE * TH>;

fn load_tile(lid: u32, b0: u32, t0: u32) {
  workgroupBarrier();
  // Laid out [token][j][lane]: the lanes of a row read 8 vec4s side by side (no bank conflicts).
  for (var v = lid; v < TILE * TH; v += 256u) {
    let tt = v / TILE;
    let lane = v % LANES;
    let j = (v % TILE) / LANES;
    xs[v] = x[(t0 + tt) * (K / 4u) + (b0 + lane) * 8u + j];
  }
  workgroupBarrier();
}

// A block's 32 weights as floats, in the order the nibbles hold them (no arrays: kept in registers).
struct Wt {
  l0: vec4<f32>, l1: vec4<f32>, l2: vec4<f32>, l3: vec4<f32>,
  h0: vec4<f32>, h1: vec4<f32>, h2: vec4<f32>, h3: vec4<f32>,
}

fn nib(w: u32, sh: vec4<u32>) -> vec4<f32> {
  return vec4<f32>((vec4<u32>(w) >> sh) & vec4<u32>(15u));
}

// One block's dot with one token's input (each 8 as the nibbles take them), from the tile; the GEMV's sum order.
fn tok(w: Wt, at: u32) -> f32 {
  var s = 0.0;
  s += dot(w.l0, xs[at]) + dot(w.h0, xs[at + LANES]);
  s += dot(w.l1, xs[at + 2u * LANES]) + dot(w.h1, xs[at + 3u * LANES]);
  s += dot(w.l2, xs[at + 4u * LANES]) + dot(w.h2, xs[at + 5u * LANES]);
  s += dot(w.l3, xs[at + 6u * LANES]) + dot(w.h3, xs[at + 7u * LANES]);
  return s;
}

// Four tokens (tile tokens k0.., the prompt's t0..): scale · (s - z · sx) each, the GEMV's term for its block.
fn four(w: Wt, lane: u32, b: u32, k0: u32, t0: u32, scale: f32, z: f32) -> vec4<f32> {
  let at = k0 * TILE + lane;
  let s = vec4<f32>(tok(w, at), tok(w, at + TILE), tok(w, at + 2u * TILE), tok(w, at + 3u * TILE));
  let sx = vec4<f32>(bs[t0 * NB + b], bs[(t0 + 1u) * NB + b], bs[(t0 + 2u) * NB + b], bs[(t0 + 3u) * NB + b]);
  return scale * (s - z * sx);
}

// TP = 16: four vec4 sums held in registers.
fn rows_dot(lid: u32, r: u32, lane: u32) -> array<f32, TP> {
  var a0 = vec4<f32>(0.0);
  var a1 = vec4<f32>(0.0);
  var a2 = vec4<f32>(0.0);
  var a3 = vec4<f32>(0.0);
  for (var b0 = 0u; b0 < NB; b0 += LANES) {
    let b = b0 + lane;
    let w = weights(r, b);
    let scale = ws[r * NB + b];
    let z = zp(r, b);
    load_tile(lid, b0, 0u);
    a0 += four(w, lane, b, 0u, 0u, scale, z);
    a1 += four(w, lane, b, 4u, 4u, scale, z);
    load_tile(lid, b0, 8u);
    a2 += four(w, lane, b, 0u, 8u, scale, z);
    a3 += four(w, lane, b, 4u, 12u, scale, z);
  }
  return array<f32, TP>(a0.x, a0.y, a0.z, a0.w, a1.x, a1.y, a1.z, a1.w, a2.x, a2.y, a2.z, a2.w, a3.x, a3.y, a3.z, a3.w);
}

fn weights(r: u32, b: u32) -> Wt {
  let q = wq[r * NB + b];
  return Wt(nib(q.x, LO), nib(q.y, LO), nib(q.z, LO), nib(q.w, LO), nib(q.x, HI), nib(q.y, HI), nib(q.z, HI), nib(q.w, HI));
}

struct Two {
  a: array<f32, TP>,
  u: array<f32, TP>,
}

// MODE 2: rows r and r + ROWS in one pass over the input's tiles.
fn rows_dot2(lid: u32, r: u32, lane: u32) -> Two {
  var a0 = vec4<f32>(0.0);
  var a1 = vec4<f32>(0.0);
  var a2 = vec4<f32>(0.0);
  var a3 = vec4<f32>(0.0);
  var u0 = vec4<f32>(0.0);
  var u1 = vec4<f32>(0.0);
  var u2 = vec4<f32>(0.0);
  var u3 = vec4<f32>(0.0);
  let r2 = r + ROWS;
  for (var b0 = 0u; b0 < NB; b0 += LANES) {
    let b = b0 + lane;
    let w = weights(r, b);
    let v = weights(r2, b);
    let sw = ws[r * NB + b];
    let zw = zp(r, b);
    let sv = ws[r2 * NB + b];
    let zv = zp(r2, b);
    load_tile(lid, b0, 0u);
    a0 += four(w, lane, b, 0u, 0u, sw, zw);
    a1 += four(w, lane, b, 4u, 4u, sw, zw);
    u0 += four(v, lane, b, 0u, 0u, sv, zv);
    u1 += four(v, lane, b, 4u, 4u, sv, zv);
    load_tile(lid, b0, 8u);
    a2 += four(w, lane, b, 0u, 8u, sw, zw);
    a3 += four(w, lane, b, 4u, 12u, sw, zw);
    u2 += four(v, lane, b, 0u, 8u, sv, zv);
    u3 += four(v, lane, b, 4u, 12u, sv, zv);
  }
  return Two(
    array<f32, TP>(a0.x, a0.y, a0.z, a0.w, a1.x, a1.y, a1.z, a1.w, a2.x, a2.y, a2.z, a2.w, a3.x, a3.y, a3.z, a3.w),
    array<f32, TP>(u0.x, u0.y, u0.z, u0.w, u1.x, u1.y, u1.z, u1.w, u2.x, u2.y, u2.z, u2.w, u3.x, u3.y, u3.z, u3.w),
  );
}

// Each row's lanes summed for RT tokens at once (the GEMV's tree, per token: one barrier a step for all of them).
const RT: u32 = 4u;
var<workgroup> rt: array<f32, 256u * RT>;

fn reduce_tokens(lid: u32, v: ptr<function, array<f32, TP>>, t0: u32) -> array<f32, RT> {
  for (var k = 0u; k < RT; k++) {
    rt[k * 256u + lid] = (*v)[t0 + k];
  }
  workgroupBarrier();
  for (var s = LANES / 2u; s > 0u; s >>= 1u) {
    if ((lid % LANES) < s) {
      for (var k = 0u; k < RT; k++) {
        rt[k * 256u + lid] += rt[k * 256u + lid + s];
      }
    }
    workgroupBarrier();
  }
  var out: array<f32, RT>;
  let base = lid - lid % LANES;
  for (var k = 0u; k < RT; k++) {
    out[k] = rt[k * 256u + base];
  }
  workgroupBarrier();
  return out;
}

@compute @workgroup_size(256)
fn main(@builtin(local_invocation_index) lid: u32, @builtin(workgroup_id) wg: vec3<u32>) {
  let r = wg.x * RPW + lid / LANES;
  let lane = lid % LANES;
  var a: array<f32, TP>;
  var u: array<f32, TP>;
  if (MODE == 2u) {
    let two = rows_dot2(lid, r, lane);
    a = two.a;
    u = two.u;
  } else {
    a = rows_dot(lid, r, lane);
  }
  for (var t0 = 0u; t0 < TP; t0 += RT) {
    let at = reduce_tokens(lid, &a, t0);
    var ut: array<f32, RT>;
    if (MODE == 2u) {
      ut = reduce_tokens(lid, &u, t0);
    }
    if (lane == 0u) {
      for (var k = 0u; k < RT; k++) {
        let o = (t0 + k) * ROWS + r;
        if (MODE == 2u) {
          y[o] = at[k] / (1.0 + exp(-at[k])) * ut[k];
        } else if (MODE == 1u) {
          y[o] = y[o] + at[k];
        } else {
          y[o] = at[k];
        }
      }
    }
  }
}
