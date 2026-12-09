// The output layer's end (the GEMV with MODE 3, appended by the host): the generation's rules on each logit as it is
// written, so the sampler reads them done: the repetition penalty on tokens written so far (a bit each, st[SEEN..]),
// then barred tokens to OUT: the reply's first token's barred starts (st[BARS..]), and while the reply has fewer
// sentences than asked, every token not plain (`subs`). Each workgroup's likeliest logit (the first of equals) goes
// to st[PART + 2 · workgroup] (its bits, its id): greedy picks among 2048 of them, not 65,536.
@group(0) @binding(6) var<storage, read_write> st: array<u32>;
@group(0) @binding(7) var<storage, read> subs: array<u32>;

const BARRED: u32 = 0xfffffffeu;
const OUT: f32 = -3.4028234e38;

var<workgroup> hv: array<f32, 256>;

fn bit(at: u32, id: u32) -> bool {
  return ((st[at + id / 32u] >> (id % 32u)) & 1u) == 1u;
}

fn head_out(lid: u32, g: u32, r: u32, lane: u32, a: f32) {
  var v = a;
  let pen = bitcast<f32>(st[9]);
  if (pen != 1.0 && bit(SEEN, r)) {
    v = select(v * pen, v / pen, v > 0.0);
  }
  let ss = st[7];
  let plain = st[6] > 0u && (ss >> 2u) + select(0u, 1u, (ss & 3u) != 0u) < st[6];
  if ((plain && subs[r] == BARRED) || (st[3] == 0u && bit(BARS, r))) {
    v = OUT;
  }
  if (lane == 0u) {
    y[r] = v;
  }
  hv[lid] = v;
  workgroupBarrier();
  if (lid == 0u) {
    var best = hv[0];
    var at = 0u;
    for (var j = 1u; j < RPW; j++) {
      if (hv[j * LANES] > best) {
        best = hv[j * LANES];
        at = j;
      }
    }
    st[PART + 2u * g] = bitcast<u32>(best);
    st[PART + 2u * g + 1u] = g * RPW + at;
  }
}
