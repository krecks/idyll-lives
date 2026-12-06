// 4-bit block-32 GEMV (MatMulNBits' layout: rows of K/2 bytes, low nibble first; an f32 scale and a 4-bit zero point
// a block). LANES lanes a row, 256 / LANES rows a workgroup; a lane reads a block at a time (16 bytes, one vec4
// load). With SHARED the (normed) input and its block sums sit in workgroup memory, made once a workgroup.
// Prepended by the host: K, ROWS, MODE (0 write, 1 add into y, 2 y = silu(row r) * row r + ROWS, 3 the output
// layer: `head.wgsl`'s `head_out`, appended), NORM (1: x RMS-normed by nw, after times PRE), PRE, EPS, LANES, SHARED.
const NB: u32 = K / 32u;
const ZROW: u32 = (K + 63u) / 64u;
const RPW: u32 = 256u / LANES;
const XS: u32 = select(1u, K / 4u, SHARED == 1u);
const BS: u32 = select(1u, NB, SHARED == 1u);

@group(0) @binding(0) var<storage, read> x: array<vec4<f32>>;
@group(0) @binding(1) var<storage, read> nw: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read> wq: array<vec4<u32>>;
@group(0) @binding(3) var<storage, read> ws: array<f32>;
@group(0) @binding(4) var<storage, read> wz: array<u32>;
@group(0) @binding(5) var<storage, read_write> y: array<f32>;

var<workgroup> red: array<f32, 256>;
var<workgroup> xw: array<vec4<f32>, XS>;
var<workgroup> bsum: array<f32, BS>;

const LO: vec4<u32> = vec4<u32>(0u, 8u, 16u, 24u);
const HI: vec4<u32> = vec4<u32>(4u, 12u, 20u, 28u);

fn zp(r: u32, b: u32) -> f32 {
  let i = r * ZROW + b / 2u;
  let byte = (wz[i / 4u] >> ((i % 4u) * 8u)) & 0xffu;
  return f32((byte >> ((b & 1u) * 4u)) & 15u);
}

fn xv(i: u32) -> vec4<f32> {
  if (SHARED == 1u) {
    return xw[i];
  }
  return x[i];
}

fn row_dot(r: u32, lane: u32) -> f32 {
  var acc = 0.0;
  for (var b = lane; b < NB; b += LANES) {
    let w = wq[r * NB + b];
    var s = 0.0;
    var sx = 0.0;
    for (var j = 0u; j < 4u; j++) {
      let u = vec4<u32>(w[j]);
      let lo = vec4<f32>((u >> LO) & vec4<u32>(15u));
      let hi = vec4<f32>((u >> HI) & vec4<u32>(15u));
      let xa = xv(b * 8u + j * 2u);
      let xb = xv(b * 8u + j * 2u + 1u);
      s += dot(lo, vec4<f32>(xa.x, xa.z, xb.x, xb.z)) + dot(hi, vec4<f32>(xa.y, xa.w, xb.y, xb.w));
      if (SHARED == 0u) {
        sx += dot(xa + xb, vec4<f32>(1.0));
      }
    }
    if (SHARED == 1u) {
      sx = bsum[b];
    }
    acc += ws[r * NB + b] * (s - zp(r, b) * sx);
  }
  return acc;
}

fn reduce(lid: u32, v: f32) -> f32 {
  if (LANES == 1u) {
    return v;
  }
  red[lid] = v;
  workgroupBarrier();
  for (var s = LANES / 2u; s > 0u; s >>= 1u) {
    if ((lid % LANES) < s) {
      red[lid] += red[lid + s];
    }
    workgroupBarrier();
  }
  let out = red[lid - lid % LANES];
  workgroupBarrier();
  return out;
}

@compute @workgroup_size(256)
fn main(@builtin(local_invocation_index) lid: u32, @builtin(workgroup_id) wg: vec3<u32>) {
  if (SHARED == 1u) {
    var inv = 1.0;
    if (NORM == 1u) {
      var ss = 0.0;
      for (var i = lid; i < K / 4u; i += 256u) {
        let v = x[i] * PRE;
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
      workgroupBarrier();
    }
    for (var i = lid; i < K / 4u; i += 256u) {
      var v = x[i];
      if (NORM == 1u) {
        v = v * PRE * inv * nw[i];
      }
      xw[i] = v;
    }
    workgroupBarrier();
    for (var b = lid; b < NB; b += 256u) {
      var t = vec4<f32>(0.0);
      for (var j = 0u; j < 8u; j++) {
        t += xw[b * 8u + j];
      }
      bsum[b] = dot(t, vec4<f32>(1.0));
    }
    workgroupBarrier();
  }
  let r = wg.x * RPW + lid / LANES;
  let lane = lid % LANES;
  let a = reduce(lid, row_dot(r, lane));
  if (MODE == 3u) {
    head_out(lid, wg.x, r, lane, a);
  } else if (MODE == 2u) {
    let u = reduce(lid, row_dot(r + ROWS, lane));
    if (lane == 0u) {
      y[r] = a / (1.0 + exp(-a)) * u;
    }
  } else if (lane == 0u) {
    if (MODE == 1u) {
      y[r] = y[r] + a;
    } else {
      y[r] = a;
    }
  }
}
