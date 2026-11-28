// The end of a step. `final_norm` (one workgroup): n = RMS(2h) · w (the export's last norm reads the residual added
// to itself). `sample` (one workgroup): repetition penalty on the reply's tokens, then the likeliest token
// (temperature 0) or a draw among the top-k by a radix select on the logits' order-keeping bits, cut to top-p,
// mulberry32 as today's sampler (game/noise); the token goes where the next embed reads it and the position moves
// on: no readback between tokens. `advance`: the position moves on (prompt steps).
struct Params {
  temperature: f32,
  top_p: f32,
  penalty: f32,
  top_k: u32,
}

@group(0) @binding(0) var<storage, read_write> st: array<u32>;
@group(0) @binding(1) var<storage, read_write> logits: array<f32>;
@group(0) @binding(2) var<storage, read_write> ids: array<u32>;
@group(0) @binding(3) var<uniform> P: Params;

var<workgroup> rv: array<f32, 256>;
var<workgroup> ri: array<u32, 256>;
var<workgroup> hist: array<atomic<u32>, 256>;
var<workgroup> prefix: u32;
var<workgroup> rem: u32;
var<workgroup> cand: array<u32, 64>;
var<workgroup> ncand: atomic<u32>;
var<workgroup> ties: array<u32, 64>;
var<workgroup> nties: atomic<u32>;

const MAXK: u32 = 40u;

fn finite(v: f32) -> bool {
  return v == v && abs(v) <= 3.4028234e38;
}

fn key(v: f32) -> u32 {
  let b = bitcast<u32>(v);
  return select(b | 0x80000000u, ~b, (b & 0x80000000u) != 0u);
}

fn rand() -> f32 {
  let a = st[4] + 0x6d2b79f5u;
  st[4] = a;
  var t = a;
  t = (t ^ (t >> 15u)) * (t | 1u);
  t ^= t + (t ^ (t >> 7u)) * (t | 61u);
  return f32(t ^ (t >> 14u)) / 4294967296.0;
}

@compute @workgroup_size(256)
fn sample(@builtin(local_invocation_index) i: u32) {
  let written = st[3];
  if (P.penalty != 1.0) {
    for (var a = i; a < written; a += 256u) {
      let id = ids[a];
      var first = true;
      for (var b = 0u; b < a; b++) {
        if (ids[b] == id) {
          first = false;
          break;
        }
      }
      if (first) {
        let s = logits[id];
        logits[id] = select(s * P.penalty, s / P.penalty, s > 0.0);
      }
    }
  }
  storageBarrier();
  workgroupBarrier();
  if (P.temperature <= 0.0) {
    var bv = -3.4028234e38;
    var bi = 0u;
    for (var a = i; a < V; a += 256u) {
      let v = logits[a];
      if (v > bv) {
        bv = v;
        bi = a;
      }
    }
    rv[i] = bv;
    ri[i] = bi;
    workgroupBarrier();
    for (var s = 128u; s > 0u; s >>= 1u) {
      if (i < s) {
        if (rv[i + s] > rv[i] || (rv[i + s] == rv[i] && ri[i + s] < ri[i])) {
          rv[i] = rv[i + s];
          ri[i] = ri[i + s];
        }
      }
      workgroupBarrier();
    }
    if (i == 0u) {
      finish(ri[0], written);
    }
    return;
  }
  if (i == 0u) {
    prefix = 0u;
    rem = clamp(P.top_k, 1u, MAXK);
    atomicStore(&ncand, 0u);
    atomicStore(&nties, 0u);
  }
  var mask = 0u;
  for (var round = 0u; round < 4u; round++) {
    let shift = 24u - round * 8u;
    atomicStore(&hist[i], 0u);
    let pre = workgroupUniformLoad(&prefix);
    for (var a = i; a < V; a += 256u) {
      let v = logits[a];
      if (finite(v)) {
        let k = key(v);
        if ((k & mask) == pre) {
          atomicAdd(&hist[(k >> shift) & 255u], 1u);
        }
      }
    }
    workgroupBarrier();
    if (i == 0u) {
      var r = rem;
      var d = 255u;
      loop {
        let c = atomicLoad(&hist[d]);
        if (c >= r || d == 0u) {
          break;
        }
        r -= c;
        d -= 1u;
      }
      prefix = pre | (d << shift);
      rem = r;
    }
    mask |= 255u << shift;
    workgroupBarrier();
  }
  let kth = workgroupUniformLoad(&prefix);
  for (var a = i; a < V; a += 256u) {
    let v = logits[a];
    if (finite(v)) {
      let k = key(v);
      if (k > kth) {
        let at = atomicAdd(&ncand, 1u);
        if (at < 64u) {
          cand[at] = a;
        }
      } else if (k == kth) {
        let at = atomicAdd(&nties, 1u);
        if (at < 64u) {
          ties[at] = a;
        }
      }
    }
  }
  workgroupBarrier();
  if (i != 0u) {
    return;
  }
  var n = min(atomicLoad(&ncand), 64u);
  // Ties at the k-th score: the lowest ids, as the sorted list keeps them.
  let nt = min(atomicLoad(&nties), 64u);
  for (var a = 1u; a < nt; a++) {
    let x = ties[a];
    var b = a;
    while (b > 0u && ties[b - 1u] > x) {
      ties[b] = ties[b - 1u];
      b -= 1u;
    }
    ties[b] = x;
  }
  for (var a = 0u; a < min(rem, nt) && n < 64u; a++) {
    cand[n] = ties[a];
    n += 1u;
  }
  if (n == 0u) {
    finish(0u, written);
    return;
  }
  // Best first, ties in token order.
  for (var a = 1u; a < n; a++) {
    let x = cand[a];
    let xv = logits[x];
    var b = a;
    while (b > 0u && (logits[cand[b - 1u]] < xv || (logits[cand[b - 1u]] == xv && cand[b - 1u] > x))) {
      cand[b] = cand[b - 1u];
      b -= 1u;
    }
    cand[b] = x;
  }
  let top = logits[cand[0]];
  var total = 0.0;
  for (var a = 0u; a < n; a++) {
    let w = exp((logits[cand[a]] - top) / P.temperature);
    rv[a] = w;
    total += w;
  }
  var keep = 0u;
  var acc = 0.0;
  while (keep < n && acc < P.top_p * total) {
    acc += rv[keep];
    keep += 1u;
  }
  keep = max(keep, 1u);
  var kept = 0.0;
  for (var a = 0u; a < keep; a++) {
    kept += rv[a];
  }
  var r = rand() * kept;
  var pick = cand[keep - 1u];
  for (var a = 0u; a < keep; a++) {
    r -= rv[a];
    if (r <= 0.0) {
      pick = cand[a];
      break;
    }
  }
  finish(pick, written);
}

fn finish(id: u32, written: u32) {
  st[1] = id;
  ids[written] = id;
  st[3] = written + 1u;
  st[0] = st[0] + 1u;
}

@compute @workgroup_size(1)
fn advance() {
  st[0] = st[0] + 1u;
}
