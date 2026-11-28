// One Supertonic ConvNeXt block on [C][T] (channels, frames). `dwln` (a workgroup a frame): depthwise conv (KS taps,
// DIL apart, PADL zeros before) and LayerNorm over the channels into ln [T][C]. `pw1`, `pw2`: 8-bit block-32 GEMM
// (`[N][K/32][32]` bytes, zero 128, a scale a block), 32 rows x 8 lanes a workgroup, TT frames a thread;
// pw1: g = GELU(W1·ln + b1) [T][F]; pw2: out[c][t] = x[c][t] + gamma[c] (W2·g + b2). Prepended: C, F, T, KS, DIL,
// PADL, EPS, K, N, TT.
@group(0) @binding(0) var<storage, read> xin: array<f32>;
@group(0) @binding(1) var<storage, read> p0: array<f32>;
@group(0) @binding(2) var<storage, read> p1: array<f32>;
@group(0) @binding(3) var<storage, read> p2: array<f32>;
@group(0) @binding(4) var<storage, read> p3: array<f32>;
@group(0) @binding(5) var<storage, read_write> yout: array<f32>;

var<workgroup> red: array<f32, 256>;

fn sum256(i: u32, v: f32) -> f32 {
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

// p0 taps [C][KS], p1 bias, p2 ln weight, p3 ln bias.
@compute @workgroup_size(256)
fn dwln(@builtin(local_invocation_index) i: u32, @builtin(workgroup_id) wg: vec3<u32>) {
  let t = wg.x;
  var v: array<f32, 2>;
  var s = 0.0;
  for (var h = 0u; h < 2u; h++) {
    let c = i + h * 256u;
    var acc = p1[c];
    for (var k = 0u; k < KS; k++) {
      let at = i32(t) + i32(k * DIL) - i32(PADL);
      if (at >= 0 && at < i32(T)) {
        acc += p0[c * KS + k] * xin[c * T + u32(at)];
      }
    }
    v[h] = acc;
    s += acc;
  }
  let mean = sum256(i, s) / f32(C);
  var q = 0.0;
  for (var h = 0u; h < 2u; h++) {
    let d = v[h] - mean;
    q += d * d;
  }
  let inv = 1.0 / sqrt(sum256(i, q) / f32(C) + EPS);
  for (var h = 0u; h < 2u; h++) {
    let c = i + h * 256u;
    yout[t * C + c] = (v[h] - mean) * inv * p2[c] + p3[c];
  }
}

fn erf(x: f32) -> f32 {
  // Abramowitz and Stegun 7.1.26 (|error| < 1.5e-7); the CPU reference uses the same.
  let a = abs(x);
  let t = 1.0 / (1.0 + 0.3275911 * a);
  let y = 1.0 - (((((1.061405429 * t - 1.453152027) * t) + 1.421413741) * t - 0.284496736) * t + 0.254829592) * t * exp(-a * a);
  return select(-y, y, x >= 0.0);
}

const NB: u32 = K / 32u;

@group(1) @binding(0) var<storage, read> wq: array<vec4<u32>>;
@group(1) @binding(1) var<storage, read> ws: array<f32>;
// The GEMM's input again (the buffer of group 0's xin), read four at a time.
@group(1) @binding(2) var<storage, read> x4: array<vec4<f32>>;

fn gemm(r: u32, lane: u32, t0: u32, acc: ptr<function, array<f32, TT>>) {
  for (var b = lane; b < NB; b += 8u) {
    let s = ws[r * NB + b];
    for (var h = 0u; h < 2u; h++) {
      let w = wq[(r * NB + b) * 2u + h];
      for (var j = 0u; j < 4u; j++) {
        let u = vec4<u32>(w[j]);
        let q = (vec4<f32>((u >> vec4<u32>(0u, 8u, 16u, 24u)) & vec4<u32>(255u)) - vec4<f32>(128.0)) * s;
        let k4 = (b * 32u + h * 16u + j * 4u) / 4u;
        for (var f = 0u; f < TT; f++) {
          let t = min(t0 + f, T - 1u);
          (*acc)[f] += dot(q, x4[t * (K / 4u) + k4]);
        }
      }
    }
  }
}

fn reduce8(i: u32, v: f32) -> f32 {
  red[i] = v;
  workgroupBarrier();
  for (var s = 4u; s > 0u; s >>= 1u) {
    if ((i % 8u) < s) {
      red[i] += red[i + s];
    }
    workgroupBarrier();
  }
  let out = red[i - i % 8u];
  workgroupBarrier();
  return out;
}

// pw1: xin = ln [T][C], p0 = b1; out g [T][F].
@compute @workgroup_size(256)
fn pw1(@builtin(local_invocation_index) i: u32, @builtin(workgroup_id) wg: vec3<u32>) {
  let r = wg.x * 32u + i / 8u;
  let lane = i % 8u;
  let t0 = wg.y * TT;
  var acc: array<f32, TT>;
  gemm(r, lane, t0, &acc);
  for (var f = 0u; f < TT; f++) {
    let v = reduce8(i, acc[f]);
    let t = t0 + f;
    if (lane == 0u && t < T) {
      let z = v + p0[r];
      yout[t * N + r] = 0.5 * z * (1.0 + erf(z * 0.70710678118654752));
    }
  }
}

// pw2: xin = g [T][F], p0 = b2, p1 = gamma, p2 = the block's input [C][T]; out [C][T].
@compute @workgroup_size(256)
fn pw2(@builtin(local_invocation_index) i: u32, @builtin(workgroup_id) wg: vec3<u32>) {
  let r = wg.x * 32u + i / 8u;
  let lane = i % 8u;
  let t0 = wg.y * TT;
  var acc: array<f32, TT>;
  gemm(r, lane, t0, &acc);
  for (var f = 0u; f < TT; f++) {
    let v = reduce8(i, acc[f]);
    let t = t0 + f;
    if (lane == 0u && t < T) {
      yout[r * T + t] = p2[r * T + t] + p1[r] * (v + p0[r]);
    }
  }
}
