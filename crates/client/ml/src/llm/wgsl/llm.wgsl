// LFM2.5's other decode kernels. Prepended by the host: H (hidden), HEADS, KVH, D (head dim), CTX (positions the
// cache holds), EPS, V (vocab). `st` is the run's state, written by the GPU between steps: [0] position, [1] the
// last token written, [2] where the prompt ends, [3] tokens written, [4] the sampler's mulberry32 state, [5] the
// first step that met a logit not a number, plus one, [6] sentences asked for, [7] sentences so far (`sample.wgsl`),
// [9] the repetition penalty's bits; from [64] the bits of tokens written, of barred starts, and the output layer's
// workgroups' likeliest (`head.wgsl`).

@group(0) @binding(0) var<storage, read_write> st: array<u32>;

// ---- embed: the token's row of the 4-bit embedding into h (H threads)
@group(0) @binding(1) var<storage, read> prompt: array<u32>;
@group(0) @binding(2) var<storage, read> eq: array<u32>;
@group(0) @binding(3) var<storage, read> es: array<f32>;
@group(0) @binding(4) var<storage, read> ez: array<u32>;
@group(0) @binding(5) var<storage, read_write> h: array<f32>;

fn byte_of(a: u32, word: u32) -> u32 {
  return (word >> ((a % 4u) * 8u)) & 0xffu;
}

@compute @workgroup_size(256)
fn embed(@builtin(global_invocation_id) g: vec3<u32>) {
  let i = g.x;
  let pos = st[0];
  let tok = select(st[1], prompt[pos], pos < st[2]);
  let b = i / 32u;
  let qa = tok * (H / 2u) + i / 2u;
  let q = (byte_of(qa, eq[qa / 4u]) >> ((i & 1u) * 4u)) & 15u;
  let za = tok * ((H + 63u) / 64u) + b / 2u;
  let z = (byte_of(za, ez[za / 4u]) >> ((b & 1u) * 4u)) & 15u;
  h[i] = (f32(q) - f32(z)) * es[tok * (H / 32u) + b];
}
