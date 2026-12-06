//! Supertonic 3's four graphs as hand-written layers: each graph is a list of [`Op`]s over one f32 arena (the
//! activations) and the pack's weights, which the CPU (`cpu.rs`) or the GPU (`gpu.rs`, a dispatch an op) runs.
//! Activations are `[row][channel]`; the classifier-free guidance's two branches (text and style, then neither) are
//! the rows `0..F` and `F..2F`. Every mask of the graphs is all ones (one line, no padding) and is left out.

use crate::spike::pack::Header;

/// GELU, ReLU, tanh, or PReLU with one slope.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Act {
    None,
    Gelu,
    Relu,
    Tanh,
    /// The slope's byte offset in the weights.
    Prelu(u32),
}

/// A matrix in the weights: 8-bit blocks of 32 (`q` bytes, `s` f32 scales, `kp` the padded row length) or f32.
/// Offsets are bytes into the weights.
#[derive(Clone, Copy, Debug)]
pub enum Wt {
    Q8 { q: u32, s: u32, kp: u32 },
    F32 { w: u32 },
}

/// `y[r][n] = act(Σ_k x(r, k) W[n][k] + bias[n])`, then `out = out + gamma[n]·y` when `residual`, then `+ add[n]`.
/// `x(r, k)` is `x[r·xs + k]` (`xs` 0: every row reads one vector), or with `conv = (cin, dil, pad)` the dense
/// convolution's input `x[clamp(r + (k / cin)·dil - pad)][k % cin]` (edge padding, frames of `cin` channels).
#[derive(Clone, Copy, Debug)]
pub struct Gemm {
    pub x: u32,
    pub xs: u32,
    pub conv: Option<(u32, u32, u32)>,
    pub rows: u32,
    pub k: u32,
    pub n: u32,
    pub w: Wt,
    pub bias: Option<u32>,
    pub act: Act,
    pub out: u32,
    pub os: u32,
    pub residual: bool,
    pub gamma: Option<u32>,
    pub add: Option<u32>,
}

/// One layer step. Arena offsets and lengths are in f32s, weight offsets in bytes.
#[derive(Clone, Copy, Debug)]
pub enum Op {
    Gemm(Gemm),
    /// Depthwise convolution (edge padding `pad` before, the rest after, per batch of `frames` rows) and LayerNorm
    /// over the channels (eps 1e-6), `x` → `out`.
    DwLn {
        x: u32,
        out: u32,
        batches: u32,
        frames: u32,
        c: u32,
        taps: u32,
        dil: u32,
        pad: u32,
        w: u32,
        b: u32,
        lnw: u32,
        lnb: u32,
    },
    /// LayerNorm over the channels, in place (eps 1e-6).
    Ln {
        x: u32,
        rows: u32,
        c: u32,
        w: u32,
        b: u32,
    },
    /// Inference batch norm, in place (eps 1e-5).
    Bn {
        x: u32,
        rows: u32,
        c: u32,
        mean: u32,
        var: u32,
        w: u32,
        b: u32,
    },
    /// Softmax attention of each row's heads over its batch's keys: `q / div · k` (plus, with `rel`, the relative
    /// keys `emb_k[j - i + 4]` within 4 of the row, VITS), then the values (plus the relative values).
    Attend {
        q: u32,
        qs: u32,
        rows: u32,
        qpb: u32,
        k: u32,
        ks: u32,
        v: u32,
        vs: u32,
        kpb: u32,
        heads: u32,
        dim: u32,
        div: f32,
        rel: Option<(u32, u32)>,
        out: u32,
        os: u32,
        scratch: u32,
    },
    /// Rotary positions on each head's two halves, in place: row `r`'s position is `(r % rpb) / rpb`, the angle that
    /// times `theta[d]` (weights).
    Rope {
        x: u32,
        xs: u32,
        rows: u32,
        rpb: u32,
        heads: u32,
        dim: u32,
        theta: u32,
    },
    /// The flow step: `lat[t] += dt·(4·v[t] - 3·v[F + t])` over `frames × c`.
    Flow {
        lat: u32,
        v: u32,
        frames: u32,
        c: u32,
        dt: f32,
    },
    /// The latent unpacked to the vocoder's frames: `out[t·6 + j][c] = lat[t][c·6 + j] / scale · std[c] + mean[c]`.
    VocIn {
        lat: u32,
        out: u32,
        frames: u32,
        scale: u32,
        mean: u32,
        std: u32,
    },
    /// `to[i] = from[i]`, or `to[i] += from[i]` with `add`.
    Copy {
        from: u32,
        to: u32,
        len: u32,
        add: bool,
    },
    /// `len` f32s of the weights (byte offset `w`) to the arena.
    Load {
        w: u32,
        to: u32,
        len: u32,
    },
}

/// Latent channels (24 × 6), the vocoder's samples a frame, its frames a latent frame.
pub const LATENT: u32 = 144;
pub const HOP: u32 = 512;
pub const CHUNK: u32 = 6;
/// Flow steps a line (`STEPS` in `supertonic.ts`: 6 is within a hair of the reference's 8).
pub const STEPS: usize = 6;
/// The positions table's length (`increments`): the longest text and latent the graphs take.
pub const MAX_LEN: usize = 1000;

/// Where the pack's tensors lie: GPU ones by byte offset from the weights' start (the pack's data).
pub struct Names<'a> {
    pub header: &'a Header,
}

impl<'a> Names<'a> {
    /// A tensor's byte offset in the weights.
    pub fn at(&self, name: &str) -> u32 {
        let e = self
            .header
            .get(name)
            .unwrap_or_else(|_| panic!("tts pack: no {name}"));
        (e.offset - self.header.data_at) as u32
    }

    /// A tensor's f32 count.
    pub fn len(&self, name: &str) -> u32 {
        self.header.get(name).map_or(0, |e| (e.bytes / 4) as u32)
    }

    pub fn has(&self, name: &str) -> bool {
        self.header.get(name).is_ok()
    }

    /// A matrix: 8-bit (`<m>.q`, `<m>.s`) or f32 (`<m>.weight`).
    pub fn wt(&self, m: &str) -> Wt {
        if self.has(&format!("{m}.q")) {
            let e = self.header.get(&format!("{m}.q")).unwrap();
            Wt::Q8 {
                q: self.at(&format!("{m}.q")),
                s: self.at(&format!("{m}.s")),
                kp: (e.dims[1] * e.dims[2]) as u32,
            }
        } else {
            Wt::F32 {
                w: self.at(&format!("{m}.weight")),
            }
        }
    }

    pub fn opt(&self, name: &str) -> Option<u32> {
        self.has(name).then(|| self.at(name))
    }
}

/// The arena's persistent part (made once at load, `load`) and a line's (`line`).
pub struct Plan {
    pub ops: Vec<Op>,
    /// Where the next tensor goes (set back to reuse what a finished part held).
    pub size: u32,
    /// The most the arena holds at once: what a backend must have.
    pub top: u32,
}

impl Plan {
    /// A plan whose tensors start at `size`.
    pub fn new(size: u32) -> Plan {
        Plan {
            ops: vec![],
            size,
            top: size,
        }
    }

    pub fn alloc(&mut self, n: u32) -> u32 {
        // 64-float steps keep every tensor 256-byte aligned (a GPU binding's offset rule, if it is ever bound alone).
        let at = self.size;
        self.size += n.next_multiple_of(64);
        self.top = self.top.max(self.size);
        at
    }

    fn gemm(&mut self, g: Gemm) {
        self.ops.push(Op::Gemm(g));
    }
}

fn mm(x: u32, rows: u32, k: u32, n: u32, w: Wt, bias: Option<u32>, out: u32) -> Gemm {
    Gemm {
        x,
        xs: k,
        conv: None,
        rows,
        k,
        n,
        w,
        bias,
        act: Act::None,
        out,
        os: n,
        residual: false,
        gamma: None,
        add: None,
    }
}

/// The persistent tensors: the style keys and special tokens (from the weights), the time vectors (the CPU writes
/// them, `[STEPS][4][512]`) and what the load program derives.
pub struct Fixed {
    pub text_special: u32,
    pub time: u32,
    /// The text encoder's two style keys, `[50][256]` each, tanh applied.
    pub te_keys: [u32; 2],
    /// The vector field's four style keys and values, `[100][256]` each (with style, then the special tokens).
    pub ve_keys: [u32; 4],
    pub ve_values: [u32; 4],
}

/// A ConvNeXt block over `x` (`batches × frames` rows of `c`): depthwise `taps` at `dil` with `pad` before, LayerNorm,
/// `c → hidden` GELU, `hidden → c`, `gamma`, residual, then `+ add`.
#[allow(clippy::too_many_arguments)]
fn convnext(
    p: &mut Plan,
    nm: &Names,
    m: &str,
    x: u32,
    ln: u32,
    h: u32,
    (batches, frames, c, hidden): (u32, u32, u32, u32),
    (taps, dil, pad): (u32, u32, u32),
    add: Option<u32>,
) {
    let dw = if nm.has(&format!("{m}.dwconv.weight")) {
        format!("{m}.dwconv")
    } else {
        format!("{m}.dwconv.net")
    };
    p.ops.push(Op::DwLn {
        x,
        out: ln,
        batches,
        frames,
        c,
        taps,
        dil,
        pad,
        w: nm.at(&format!("{dw}.weight")),
        b: nm.at(&format!("{dw}.bias")),
        lnw: nm.at(&format!("{m}.norm.norm.weight")),
        lnb: nm.at(&format!("{m}.norm.norm.bias")),
    });
    let rows = batches * frames;
    let mut g1 = mm(
        ln,
        rows,
        c,
        hidden,
        nm.wt(&format!("{m}.pwconv1")),
        nm.opt(&format!("{m}.pwconv1.bias")),
        h,
    );
    g1.act = Act::Gelu;
    p.gemm(g1);
    let mut g2 = mm(
        h,
        rows,
        hidden,
        c,
        nm.wt(&format!("{m}.pwconv2")),
        nm.opt(&format!("{m}.pwconv2.bias")),
        x,
    );
    g2.residual = true;
    g2.gamma = Some(nm.at(&format!("{m}.gamma")));
    g2.add = add;
    p.gemm(g2);
}

/// A VITS encoder layer (relative self-attention in window 4, then a ReLU feed-forward, each with a residual and
/// LayerNorm) over `x` (`rows × c`).
#[allow(clippy::too_many_arguments)]
fn vits_layer(
    p: &mut Plan,
    nm: &Names,
    m: &str,
    l: usize,
    x: u32,
    rows: u32,
    c: u32,
    heads: u32,
    ffn: u32,
) {
    let a = format!("{m}.attn_layers.{l}");
    let qkv = p.alloc(rows * 3 * c);
    let att = p.alloc(rows * c);
    let h = p.alloc(rows * ffn);
    let scratch = p.alloc(rows * heads * rows);
    p.gemm(mm(
        x,
        rows,
        c,
        3 * c,
        nm.wt(&format!("{a}.qkv")),
        nm.opt(&format!("{a}.qkv.bias")),
        qkv,
    ));
    let dim = c / heads;
    p.ops.push(Op::Attend {
        q: qkv,
        qs: 3 * c,
        rows,
        qpb: rows,
        k: qkv + c,
        ks: 3 * c,
        v: qkv + 2 * c,
        vs: 3 * c,
        kpb: rows,
        heads,
        dim,
        div: (dim as f32).sqrt(),
        rel: Some((
            nm.at(&format!("{a}.emb_rel_k")),
            nm.at(&format!("{a}.emb_rel_v")),
        )),
        out: att,
        os: c,
        scratch,
    });
    let mut o = mm(
        att,
        rows,
        c,
        c,
        nm.wt(&format!("{a}.conv_o")),
        nm.opt(&format!("{a}.conv_o.bias")),
        x,
    );
    o.residual = true;
    p.gemm(o);
    let n1 = format!("{m}.norm_layers_1.{l}.norm");
    p.ops.push(Op::Ln {
        x,
        rows,
        c,
        w: nm.at(&format!("{n1}.weight")),
        b: nm.at(&format!("{n1}.bias")),
    });
    let f = format!("{m}.ffn_layers.{l}");
    let mut f1 = mm(
        x,
        rows,
        c,
        ffn,
        nm.wt(&format!("{f}.conv_1")),
        nm.opt(&format!("{f}.conv_1.bias")),
        h,
    );
    f1.act = Act::Relu;
    p.gemm(f1);
    let mut f2 = mm(
        h,
        rows,
        ffn,
        c,
        nm.wt(&format!("{f}.conv_2")),
        nm.opt(&format!("{f}.conv_2.bias")),
        x,
    );
    f2.residual = true;
    p.gemm(f2);
    let n2 = format!("{m}.norm_layers_2.{l}.norm");
    p.ops.push(Op::Ln {
        x,
        rows,
        c,
        w: nm.at(&format!("{n2}.weight")),
        b: nm.at(&format!("{n2}.bias")),
    });
}

/// The ve style attention blocks, the text attention blocks.
const VE_STYLE: [usize; 4] = [5, 11, 17, 23];
const VE_TEXT: [usize; 4] = [3, 9, 15, 21];

/// The load program: the style keys (tanh of their projections) and the special tokens' values.
pub fn load(nm: &Names) -> (Plan, Fixed) {
    let mut p = Plan::new(0);
    let te_key_in = p.alloc(50 * 256);
    let ve_key_in = p.alloc(100 * 256);
    let ve_value_special = p.alloc(50 * 256);
    let text_special = p.alloc(256);
    let time = p.alloc((STEPS * 4 * 512) as u32);
    let load = |p: &mut Plan, name: &str, to: u32| {
        p.ops.push(Op::Load {
            w: nm.at(name),
            to,
            len: nm.len(name),
        })
    };
    load(
        &mut p,
        "te:style_encoder.style_token_layer.style_key",
        te_key_in,
    );
    load(&mut p, "ve:style_key", ve_key_in);
    load(
        &mut p,
        "ve:uncond_masker.style_key_special_token",
        ve_key_in + 50 * 256,
    );
    load(
        &mut p,
        "ve:uncond_masker.style_value_special_token",
        ve_value_special,
    );
    load(&mut p, "ve:uncond_masker.text_special_token", text_special);
    let mut te_keys = [0; 2];
    for (i, k) in te_keys.iter_mut().enumerate() {
        *k = p.alloc(50 * 256);
        let m = format!(
            "te:speech_prompted_text_encoder.attention{}.W_key.linear",
            i + 1
        );
        let mut g = mm(
            te_key_in,
            50,
            256,
            256,
            nm.wt(&m),
            nm.opt(&format!("{m}.bias")),
            *k,
        );
        g.act = Act::Tanh;
        p.gemm(g);
    }
    let (mut ve_keys, mut ve_values) = ([0; 4], [0; 4]);
    for (i, b) in VE_STYLE.iter().enumerate() {
        ve_keys[i] = p.alloc(100 * 256);
        ve_values[i] = p.alloc(100 * 256);
        let m = format!("ve:vector_field.main_blocks.{b}.attention");
        let mut g = mm(
            ve_key_in,
            100,
            256,
            256,
            nm.wt(&format!("{m}.W_key.linear")),
            nm.opt(&format!("{m}.W_key.linear.bias")),
            ve_keys[i],
        );
        g.act = Act::Tanh;
        p.gemm(g);
        p.gemm(mm(
            ve_value_special,
            50,
            256,
            256,
            nm.wt(&format!("{m}.W_value.linear")),
            nm.opt(&format!("{m}.W_value.linear.bias")),
            ve_values[i] + 50 * 256,
        ));
    }
    (
        p,
        Fixed {
            text_special,
            time,
            te_keys,
            ve_keys,
            ve_values,
        },
    )
}

/// The first part of a line (`n` text ids): the duration predictor's encoder (`n + 1` rows, the sentence token
/// first) and the text encoder.
pub struct Front {
    pub dp_x: u32,
    pub dp_c: u32,
    pub te_x: u32,
    pub style: u32,
    /// The text encoding, `[n][256]`.
    pub text_emb: u32,
}

pub fn front(p: &mut Plan, nm: &Names, fx: &Fixed, n: u32) -> Front {
    let r = n + 1;
    let dp_x = p.alloc(r * 64);
    let dp_c = p.alloc(r * 64);
    let te_x = p.alloc(n * 256);
    let style = p.alloc(50 * 256);
    let token = "dp:sentence_encoder.sentence_token";
    p.ops.push(Op::Load {
        w: nm.at(token),
        to: dp_x,
        len: nm.len(token),
    });
    let mark = p.size;
    {
        let ln = p.alloc(r * 64);
        let h = p.alloc(r * 256);
        for i in 0..6 {
            let m = format!("dp:sentence_encoder.convnext.convnext.{i}");
            convnext(p, nm, &m, dp_x, ln, h, (1, r, 64, 256), (5, 1, 2), None);
        }
        p.ops.push(Op::Copy {
            from: dp_x,
            to: dp_c,
            len: r * 64,
            add: false,
        });
        for l in 0..2 {
            vits_layer(
                p,
                nm,
                "dp:sentence_encoder.attn_encoder",
                l,
                dp_x,
                r,
                64,
                2,
                256,
            );
        }
    }
    p.size = mark;
    let te_c = p.alloc(n * 256);
    {
        let ln = p.alloc(n * 256);
        let h = p.alloc(n * 1024);
        for (i, d) in [1, 1, 2, 2, 4, 4].into_iter().enumerate() {
            let m = format!("te:text_encoder.convnext.convnext.{i}");
            convnext(
                p,
                nm,
                &m,
                te_x,
                ln,
                h,
                (1, n, 256, 1024),
                (5, d, 2 * d),
                None,
            );
        }
        p.ops.push(Op::Copy {
            from: te_x,
            to: te_c,
            len: n * 256,
            add: false,
        });
        for l in 0..4 {
            vits_layer(
                p,
                nm,
                "te:text_encoder.attn_encoder",
                l,
                te_x,
                n,
                256,
                4,
                1024,
            );
        }
        p.ops.push(Op::Copy {
            from: te_c,
            to: te_x,
            len: n * 256,
            add: true,
        });
    }
    // The speech-prompted part: two attentions over the style (tanh keys), each added to the encoder's output.
    let q = p.alloc(n * 256);
    let a = p.alloc(n * 256);
    let x1 = p.alloc(n * 256);
    let v = p.alloc(50 * 256);
    let scratch = p.alloc(n * 2 * 50);
    for (i, &key) in fx.te_keys.iter().enumerate() {
        let m = format!("te:speech_prompted_text_encoder.attention{}", i + 1);
        p.gemm(mm(
            style,
            50,
            256,
            256,
            nm.wt(&format!("{m}.W_value.linear")),
            nm.opt(&format!("{m}.W_value.linear.bias")),
            v,
        ));
        let src = if i == 0 { te_x } else { x1 };
        p.gemm(mm(
            src,
            n,
            256,
            256,
            nm.wt(&format!("{m}.W_query.linear")),
            nm.opt(&format!("{m}.W_query.linear.bias")),
            q,
        ));
        p.ops.push(Op::Attend {
            q,
            qs: 256,
            rows: n,
            qpb: n,
            k: key,
            ks: 256,
            v,
            vs: 256,
            kpb: 50,
            heads: 2,
            dim: 128,
            div: 16.0,
            rel: None,
            out: a,
            os: 256,
            scratch,
        });
        let to = if i == 0 {
            p.ops.push(Op::Copy {
                from: te_x,
                to: x1,
                len: n * 256,
                add: false,
            });
            x1
        } else {
            te_x
        };
        let mut o = mm(
            a,
            n,
            256,
            256,
            nm.wt(&format!("{m}.out_fc.linear")),
            nm.opt(&format!("{m}.out_fc.linear.bias")),
            to,
        );
        o.residual = true;
        p.gemm(o);
    }
    p.ops.push(Op::Ln {
        x: te_x,
        rows: n,
        c: 256,
        w: nm.at("te:speech_prompted_text_encoder.norm.norm.weight"),
        b: nm.at("te:speech_prompted_text_encoder.norm.norm.bias"),
    });
    // What the back part reads (the encodings, the style) lies before `mark`; the rest is free again.
    p.size = mark;
    Front {
        dp_x,
        dp_c,
        te_x,
        style,
        text_emb: te_x,
    }
}

/// The second part: the vector field's `STEPS` passes over the latent (`f` frames, written by the CPU at `lat`
/// first) and the vocoder; the samples (`f · 6 · 512`) at `wav`.
pub struct Back {
    pub lat: u32,
    pub wav: u32,
}

pub fn back(p: &mut Plan, nm: &Names, fx: &Fixed, fr: &Front, n: u32, f: u32) -> Back {
    let lat = p.alloc(f * LATENT);
    let r = 2 * f;
    let mark = p.size;
    let x = p.alloc(r * 512);
    let ln = p.alloc(r * 512);
    let h = p.alloc(r * 2048);
    let q = p.alloc(r * 512);
    let a = p.alloc(r * 512);
    let v = p.alloc(r * LATENT);
    let scratch = p.alloc(r * 8 * n.max(50));
    let mut kv = [0; 4];
    for (i, b) in VE_TEXT.iter().enumerate() {
        kv[i] = p.alloc(2 * n * 1024);
        let m = format!("ve:vector_field.main_blocks.{b}.attn.W_kv.linear");
        let (w, bias) = (nm.wt(&m), nm.opt(&format!("{m}.bias")));
        p.gemm(mm(fr.text_emb, n, 256, 1024, w, bias, kv[i]));
        let mut u = mm(fx.text_special, n, 256, 1024, w, bias, kv[i] + n * 1024);
        u.xs = 0;
        p.gemm(u);
        p.ops.push(Op::Rope {
            x: kv[i],
            xs: 1024,
            rows: 2 * n,
            rpb: n,
            heads: 8,
            dim: 64,
            theta: nm.at("ve:vector_field.main_blocks.3.attn.theta"),
        });
    }
    for (i, b) in VE_STYLE.iter().enumerate() {
        let m = format!("ve:vector_field.main_blocks.{b}.attention.W_value.linear");
        p.gemm(mm(
            fr.style,
            50,
            256,
            256,
            nm.wt(&m),
            nm.opt(&format!("{m}.bias")),
            fx.ve_values[i],
        ));
    }
    let vf = "ve:vector_field";
    for step in 0..STEPS {
        p.gemm(mm(
            lat,
            f,
            LATENT,
            512,
            nm.wt(&format!("{vf}.proj_in.net")),
            None,
            x,
        ));
        p.ops.push(Op::Copy {
            from: x,
            to: x + f * 512,
            len: f * 512,
            add: false,
        });
        for g in 0..4 {
            let base = g * 6;
            for (i, d) in [1, 2, 4, 8].into_iter().enumerate() {
                let m = format!("{vf}.main_blocks.{base}.convnext.{i}");
                let add = (i == 3).then_some(fx.time + ((step * 4 + g) * 512) as u32);
                convnext(p, nm, &m, x, ln, h, (2, f, 512, 2048), (5, d, 2 * d), add);
            }
            convnext(
                p,
                nm,
                &format!("{vf}.main_blocks.{}.convnext.0", base + 2),
                x,
                ln,
                h,
                (2, f, 512, 2048),
                (5, 1, 2),
                None,
            );
            // Text attention, rotary positions on both sides.
            let m = format!("{vf}.main_blocks.{}.attn", base + 3);
            p.gemm(mm(
                x,
                r,
                512,
                512,
                nm.wt(&format!("{m}.W_query.linear")),
                nm.opt(&format!("{m}.W_query.linear.bias")),
                q,
            ));
            p.ops.push(Op::Rope {
                x: q,
                xs: 512,
                rows: r,
                rpb: f,
                heads: 8,
                dim: 64,
                theta: nm.at("ve:vector_field.main_blocks.3.attn.theta"),
            });
            p.ops.push(Op::Attend {
                q,
                qs: 512,
                rows: r,
                qpb: f,
                k: kv[g],
                ks: 1024,
                v: kv[g] + 512,
                vs: 1024,
                kpb: n,
                heads: 8,
                dim: 64,
                div: 16.0,
                rel: None,
                out: a,
                os: 512,
                scratch,
            });
            let mut o = mm(
                a,
                r,
                512,
                512,
                nm.wt(&format!("{m}.out_fc.linear")),
                nm.opt(&format!("{m}.out_fc.linear.bias")),
                x,
            );
            o.residual = true;
            p.gemm(o);
            let nn = format!("{vf}.main_blocks.{}.norm.norm", base + 3);
            p.ops.push(Op::Ln {
                x,
                rows: r,
                c: 512,
                w: nm.at(&format!("{nn}.weight")),
                b: nm.at(&format!("{nn}.bias")),
            });
            convnext(
                p,
                nm,
                &format!("{vf}.main_blocks.{}.convnext.0", base + 4),
                x,
                ln,
                h,
                (2, f, 512, 2048),
                (5, 1, 2),
                None,
            );
            // Style attention (tanh keys, made at load).
            let m = format!("{vf}.main_blocks.{}.attention", base + 5);
            p.gemm(mm(
                x,
                r,
                512,
                256,
                nm.wt(&format!("{m}.W_query.linear")),
                nm.opt(&format!("{m}.W_query.linear.bias")),
                q,
            ));
            p.ops.push(Op::Attend {
                q,
                qs: 256,
                rows: r,
                qpb: f,
                k: fx.ve_keys[g],
                ks: 256,
                v: fx.ve_values[g],
                vs: 256,
                kpb: 50,
                heads: 2,
                dim: 128,
                div: 16.0,
                rel: None,
                out: a,
                os: 256,
                scratch,
            });
            let mut o = mm(
                a,
                r,
                256,
                512,
                nm.wt(&format!("{m}.out_fc.linear")),
                nm.opt(&format!("{m}.out_fc.linear.bias")),
                x,
            );
            o.residual = true;
            p.gemm(o);
            let nn = format!("{vf}.main_blocks.{}.norm.norm", base + 5);
            p.ops.push(Op::Ln {
                x,
                rows: r,
                c: 512,
                w: nm.at(&format!("{nn}.weight")),
                b: nm.at(&format!("{nn}.bias")),
            });
        }
        for i in 0..4 {
            convnext(
                p,
                nm,
                &format!("{vf}.last_convnext.convnext.{i}"),
                x,
                ln,
                h,
                (2, f, 512, 2048),
                (5, 1, 2),
                None,
            );
        }
        p.gemm(mm(
            x,
            r,
            512,
            LATENT,
            nm.wt(&format!("{vf}.proj_out.net")),
            None,
            v,
        ));
        p.ops.push(Op::Flow {
            lat,
            v,
            frames: f,
            c: LATENT,
            dt: 1.0 / STEPS as f32,
        });
    }
    // The vocoder, over the vector field's scratch.
    p.size = mark;
    let t = f * CHUNK;
    let vin = p.alloc(t * 24);
    let vx = p.alloc(t * 512);
    let vln = p.alloc(t * 512);
    let vh = p.alloc(t * 2048);
    let wav = p.alloc(t * HOP);
    p.ops.push(Op::VocIn {
        lat,
        out: vin,
        frames: f,
        scale: nm.at("voc:normalizer.scale"),
        mean: nm.at("voc:latent_mean"),
        std: nm.at("voc:latent_std"),
    });
    let d = "voc:decoder";
    let mut e = mm(
        vin,
        t,
        7 * 24,
        512,
        nm.wt(&format!("{d}.embed.net")),
        nm.opt(&format!("{d}.embed.net.bias")),
        vx,
    );
    e.conv = Some((24, 1, 6));
    p.gemm(e);
    for (i, dil) in [1, 2, 4, 1, 2, 4, 1, 1, 1, 1].into_iter().enumerate() {
        convnext(
            p,
            nm,
            &format!("{d}.convnext.{i}"),
            vx,
            vln,
            vh,
            (1, t, 512, 2048),
            (7, dil, 6 * dil),
            None,
        );
    }
    let bn = format!("{d}.final_norm.norm");
    p.ops.push(Op::Bn {
        x: vx,
        rows: t,
        c: 512,
        mean: nm.at(&format!("{bn}.running_mean")),
        var: nm.at(&format!("{bn}.running_var")),
        w: nm.at(&format!("{bn}.weight")),
        b: nm.at(&format!("{bn}.bias")),
    });
    let mut h1 = mm(
        vx,
        t,
        3 * 512,
        2048,
        nm.wt(&format!("{d}.head.layer1.net")),
        nm.opt(&format!("{d}.head.layer1.net.bias")),
        vh,
    );
    h1.conv = Some((512, 1, 2));
    h1.act = Act::Prelu(nm.at("voc:decoder.head.act.weight"));
    p.gemm(h1);
    p.gemm(mm(
        vh,
        t,
        2048,
        HOP,
        nm.wt(&format!("{d}.head.layer2")),
        None,
        wav,
    ));
    Back { lat, wav }
}
