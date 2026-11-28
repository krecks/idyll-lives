//! LFM2.5 on one CPU thread: the reference the GPU path is checked against (native tests, against today's runtime's
//! ids), and the single-thread speed OD-19 is decided by (in wasm, simd128 from the target's flags).

use super::pack::{Pack, meta_num, meta_str};

/// A 4-bit matrix: `q` `[n][k/2]` (low nibble first), `s` `[n][k/32]`, `z` `[n][ceil(k/64)]` (two zero points a byte).
#[derive(Clone, Copy)]
pub struct Mat4<'a> {
    pub q: &'a [u8],
    pub s: &'a [f32],
    pub z: &'a [u8],
    pub n: usize,
    pub k: usize,
}

impl<'a> Mat4<'a> {
    pub fn of(p: &'a Pack, name: &str) -> Result<Self, String> {
        let q = p.u8(&format!("{name}.q"))?;
        let e = p.header.get(&format!("{name}.q"))?;
        let (n, k) = (e.dims[0] as usize, e.dims[1] as usize * 2);
        Ok(Mat4 {
            q,
            s: p.f32(&format!("{name}.s"))?,
            z: p.u8(&format!("{name}.z"))?,
            n,
            k,
        })
    }

    /// Row `r` dotted with `x`.
    #[inline]
    pub fn dot(&self, r: usize, x: &[f32]) -> f32 {
        let nb = self.k / 32;
        let zrow = self.k.div_ceil(64);
        let q = &self.q[r * self.k / 2..(r + 1) * self.k / 2];
        let mut total = 0.0;
        for b in 0..nb {
            let zp = ((self.z[r * zrow + b / 2] >> ((b & 1) * 4)) & 15) as f32;
            let xs = &x[b * 32..b * 32 + 32];
            let qs = &q[b * 16..b * 16 + 16];
            // Lanes the compiler keeps in vector registers (simd128 in wasm, NEON natively).
            let (mut lo, mut hi) = ([0f32; 16], [0f32; 16]);
            for i in 0..16 {
                lo[i] = (qs[i] & 15) as f32 * xs[2 * i];
                hi[i] = (qs[i] >> 4) as f32 * xs[2 * i + 1];
            }
            let (mut acc, mut xsum) = (0.0, 0.0);
            for i in 0..16 {
                acc += lo[i] + hi[i];
                xsum += xs[2 * i] + xs[2 * i + 1];
            }
            total += self.s[r * nb + b] * (acc - zp * xsum);
        }
        total
    }

    pub fn gemv(&self, x: &[f32], y: &mut [f32]) {
        for (r, out) in y.iter_mut().enumerate().take(self.n) {
            *out = self.dot(r, x);
        }
    }
}

pub fn rms_norm(x: &[f32], w: &[f32], eps: f32, out: &mut [f32]) {
    let ms = x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32;
    let inv = 1.0 / (ms + eps).sqrt();
    for i in 0..x.len() {
        out[i] = x[i] * inv * w[i];
    }
}

/// The shape, from the pack's meta.
#[derive(Clone, Debug)]
pub struct Shape {
    pub hidden: usize,
    pub ffn: usize,
    pub vocab: usize,
    pub layers: Vec<bool>,
    pub heads: usize,
    pub kv_heads: usize,
    pub head_dim: usize,
    pub positions: usize,
    pub eps: f32,
}

impl Shape {
    pub fn of(meta: &str) -> Result<Shape, String> {
        let n = |k: &str| meta_num(meta, k).ok_or(format!("pack meta: no {k}"));
        Ok(Shape {
            hidden: n("hidden")? as usize,
            ffn: n("ffn")? as usize,
            vocab: n("vocab")? as usize,
            layers: meta_str(meta, "layers")
                .ok_or("pack meta: no layers")?
                .chars()
                .map(|c| c == 'a')
                .collect(),
            heads: n("heads")? as usize,
            kv_heads: n("kv_heads")? as usize,
            head_dim: n("head_dim")? as usize,
            positions: n("positions")? as usize,
            eps: n("eps")? as f32,
        })
    }
}

enum Layer<'a> {
    Conv {
        inp: Mat4<'a>,
        out: Mat4<'a>,
        taps: &'a [f32],
        state: Vec<f32>,
    },
    Attn {
        qkv: Mat4<'a>,
        o: Mat4<'a>,
        qn: &'a [f32],
        kn: &'a [f32],
        k: Vec<f32>,
        v: Vec<f32>,
    },
}

struct Block<'a> {
    norm_op: &'a [f32],
    norm_ffn: &'a [f32],
    gu: Mat4<'a>,
    down: Mat4<'a>,
    layer: Layer<'a>,
}

/// The model on the CPU with its state (conv columns, KV cache) at `pos`.
pub struct CpuLlm<'a> {
    pub shape: Shape,
    embed: Mat4<'a>,
    blocks: Vec<Block<'a>>,
    final_norm: &'a [f32],
    cos: &'a [f32],
    sin: &'a [f32],
    pub pos: usize,
}

impl<'a> CpuLlm<'a> {
    /// `ctx`: positions the KV cache holds (at most the model's).
    pub fn new(p: &'a Pack, ctx: usize) -> Result<Self, String> {
        let mut shape = Shape::of(&p.header.meta)?;
        if ctx > shape.positions {
            return Err(format!(
                "spike: {ctx} positions, the model reads {}",
                shape.positions
            ));
        }
        shape.positions = ctx;
        let mut blocks = vec![];
        for (l, &attn) in shape.layers.iter().enumerate() {
            let layer = if attn {
                let cache = shape.positions * shape.kv_heads * shape.head_dim;
                Layer::Attn {
                    qkv: Mat4::of(p, &format!("L{l}.qkv"))?,
                    o: Mat4::of(p, &format!("L{l}.o"))?,
                    qn: p.f32(&format!("L{l}.qn"))?,
                    kn: p.f32(&format!("L{l}.kn"))?,
                    k: vec![0.0; cache],
                    v: vec![0.0; cache],
                }
            } else {
                Layer::Conv {
                    inp: Mat4::of(p, &format!("L{l}.in"))?,
                    out: Mat4::of(p, &format!("L{l}.out"))?,
                    taps: p.f32(&format!("L{l}.conv"))?,
                    state: vec![0.0; shape.hidden * 2],
                }
            };
            blocks.push(Block {
                norm_op: p.f32(&format!("L{l}.norm_op"))?,
                norm_ffn: p.f32(&format!("L{l}.norm_ffn"))?,
                gu: Mat4::of(p, &format!("L{l}.gu"))?,
                down: Mat4::of(p, &format!("L{l}.down"))?,
                layer,
            });
        }
        Ok(CpuLlm {
            embed: Mat4::of(p, "embed")?,
            blocks,
            final_norm: p.f32("final_norm")?,
            cos: p.f32("cos")?,
            sin: p.f32("sin")?,
            pos: 0,
            shape,
        })
    }

    /// The token's row of the embedding.
    fn embed_row(&self, id: usize, out: &mut [f32]) {
        let e = &self.embed;
        let (nb, zrow) = (e.k / 32, e.k.div_ceil(64));
        for b in 0..nb {
            let zp = ((e.z[id * zrow + b / 2] >> ((b & 1) * 4)) & 15) as f32;
            let s = e.s[id * nb + b];
            for i in 0..16 {
                let q = e.q[id * e.k / 2 + b * 16 + i];
                out[b * 32 + 2 * i] = ((q & 15) as f32 - zp) * s;
                out[b * 32 + 2 * i + 1] = ((q >> 4) as f32 - zp) * s;
            }
        }
    }

    fn rope(&self, x: &mut [f32]) {
        let half = self.shape.head_dim / 2;
        let (c, s) = (&self.cos[self.pos * half..], &self.sin[self.pos * half..]);
        for i in 0..half {
            let (a, b) = (x[i], x[i + half]);
            x[i] = a * c[i] - b * s[i];
            x[i + half] = b * c[i] + a * s[i];
        }
    }

    /// Reads one token at `pos` and moves on; the logits when `logits` is given.
    pub fn step(&mut self, id: usize, logits: Option<&mut [f32]>) {
        let sh = self.shape.clone();
        let (h, d) = (sh.hidden, sh.head_dim);
        let mut x = vec![0.0; h];
        self.embed_row(id, &mut x);
        let mut n = vec![0.0; h];
        let mut big = vec![0.0; 2 * sh.ffn];
        let mut act = vec![0.0; sh.ffn];
        let mut y = vec![0.0; h];
        let pos = self.pos;
        let mut blocks = std::mem::take(&mut self.blocks);
        for b in &mut blocks {
            rms_norm(&x, b.norm_op, sh.eps, &mut n);
            match &mut b.layer {
                Layer::Conv {
                    inp,
                    out,
                    taps,
                    state,
                } => {
                    let t = &mut big[..3 * h];
                    inp.gemv(&n, t);
                    for c in 0..h {
                        let bx = t[c] * t[2 * h + c];
                        let conv = taps[c * 3] * state[c * 2]
                            + taps[c * 3 + 1] * state[c * 2 + 1]
                            + taps[c * 3 + 2] * bx;
                        state[c * 2] = state[c * 2 + 1];
                        state[c * 2 + 1] = bx;
                        n[c] = t[h + c] * conv;
                    }
                    out.gemv(&n, &mut y);
                }
                Layer::Attn {
                    qkv,
                    o,
                    qn,
                    kn,
                    k,
                    v,
                } => {
                    let (nq, nkv) = (sh.heads * d, sh.kv_heads * d);
                    let mut t = vec![0.0; nq + 2 * nkv];
                    qkv.gemv(&n, &mut t);
                    let mut q = t[..nq].to_vec();
                    for hd in 0..sh.heads {
                        let mut tmp = vec![0.0; d];
                        rms_norm(&q[hd * d..(hd + 1) * d], qn, sh.eps, &mut tmp);
                        self.rope(&mut tmp);
                        q[hd * d..(hd + 1) * d].copy_from_slice(&tmp);
                    }
                    for kh in 0..sh.kv_heads {
                        let mut tmp = vec![0.0; d];
                        rms_norm(&t[nq + kh * d..nq + (kh + 1) * d], kn, sh.eps, &mut tmp);
                        self.rope(&mut tmp);
                        let at = (kh * sh.positions + pos) * d;
                        k[at..at + d].copy_from_slice(&tmp);
                        v[at..at + d]
                            .copy_from_slice(&t[nq + nkv + kh * d..nq + nkv + (kh + 1) * d]);
                    }
                    let scale = 1.0 / (d as f32).sqrt();
                    let group = sh.heads / sh.kv_heads;
                    for hd in 0..sh.heads {
                        let kh = hd / group;
                        let qh = &q[hd * d..(hd + 1) * d];
                        let scores: Vec<f32> = (0..=pos)
                            .map(|p| {
                                let kr = &k[(kh * sh.positions + p) * d..][..d];
                                qh.iter().zip(kr).map(|(a, b)| a * b).sum::<f32>() * scale
                            })
                            .collect();
                        let max = scores.iter().cloned().fold(f32::MIN, f32::max);
                        let w: Vec<f32> = scores.iter().map(|s| (s - max).exp()).collect();
                        let total: f32 = w.iter().sum();
                        for i in 0..d {
                            n[hd * d + i] = (0..=pos)
                                .map(|p| w[p] * v[(kh * sh.positions + p) * d + i])
                                .sum::<f32>()
                                / total;
                        }
                    }
                    o.gemv(&n[..nq], &mut y);
                }
            }
            for i in 0..h {
                x[i] += y[i];
            }
            rms_norm(&x, b.norm_ffn, sh.eps, &mut n);
            b.gu.gemv(&n, &mut big);
            for i in 0..sh.ffn {
                let g = big[i];
                act[i] = g / (1.0 + (-g).exp()) * big[sh.ffn + i];
            }
            b.down.gemv(&act, &mut y);
            for i in 0..h {
                x[i] += y[i];
            }
        }
        self.blocks = blocks;
        if let Some(out) = logits {
            // The export's last norm reads the residual added to itself.
            for v in &mut x {
                *v *= 2.0;
            }
            rms_norm(&x, self.final_norm, sh.eps, &mut n);
            self.embed.gemv(&n, out);
        }
        self.pos += 1;
    }
}

pub fn argmax(xs: &[f32]) -> usize {
    let mut best = 0;
    for i in 1..xs.len() {
        if xs[i] > xs[best] {
            best = i;
        }
    }
    best
}
