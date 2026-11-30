// The prompt read TP tokens a dispatch (`gpu.rs` `read_prompt`): the same sums in the same order as a decode step's
// kernels, so a prompt read here leaves the state a step at a time would. st[12] is how many of the TP are real
// (the rest are worked out and thrown away: only their state writes are skipped); st[0] the first one's position.
// `embed` (H / 256 × TP workgroups): each token's row of the 4-bit embedding into h[t·H..].
@group(0) @binding(0) var<storage, read_write> st: array<u32>;
@group(0) @binding(1) var<storage, read> prompt: array<u32>;
@group(0) @binding(2) var<storage, read> eq: array<u32>;
@group(0) @binding(3) var<storage, read> es: array<f32>;
@group(0) @binding(4) var<storage, read> ez: array<u32>;
@group(0) @binding(5) var<storage, read_write> h: array<f32>;

fn byte_of(a: u32, word: u32) -> u32 {
  return (word >> ((a % 4u) * 8u)) & 0xffu;
}

@compute @workgroup_size(256)
fn main(@builtin(global_invocation_id) g: vec3<u32>) {
  let i = g.x;
  let t = g.y;
  let tok = prompt[min(st[0] + t, CTX - 1u)];
  let b = i / 32u;
  let qa = tok * (H / 2u) + i / 2u;
  let q = (byte_of(qa, eq[qa / 4u]) >> ((i & 1u) * 4u)) & 15u;
  let za = tok * ((H + 63u) / 64u) + b / 2u;
  let z = (byte_of(za, ez[za / 4u]) >> ((b & 1u) * 4u)) & 15u;
  h[t * H + i] = (f32(q) - f32(z)) * es[tok * (H / 32u) + b];
}

// `advance` (one thread): the position moves on by the dispatch's tokens, the next dispatch's count comes up.
@compute @workgroup_size(1)
fn advance() {
  st[0] = st[0] + st[12];
  st[11] = st[11] + 1u;
  st[12] = st[PLAN + st[11]];
}
