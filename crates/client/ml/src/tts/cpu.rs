//! The ops on one CPU thread: the reference the GPU is checked against, and the CPU path (OD-19). Its maths is
//! `libm`'s (not the platform's), so its samples are the same on every machine (check:voice pins them).

use super::plan::{Act, Gemm, Op, Wt};

/// Abramowitz and Stegun 7.1.26 (|error| < 1.5e-7), as the shader has it.
#[allow(clippy::excessive_precision)]
pub fn erf(x: f32) -> f32 {
    let a = x.abs();
    let t = 1.0 / (1.0 + 0.3275911 * a);
    let y = 1.0
        - (((((1.061405429 * t - 1.453152027) * t) + 1.421413741) * t - 0.284496736) * t
            + 0.254829592)
            * t
            * libm::expf(-a * a);
    if x >= 0.0 { y } else { -y }
}

fn f32_at(w: &[u8], byte: u32, i: u32) -> f32 {
    let at = (byte + i * 4) as usize;
    f32::from_le_bytes(w[at..at + 4].try_into().unwrap())
}

/// The activation and epilogue of one output, as the shader has them.
#[inline]
pub fn act(a: Act, z: f32, w: &[u8]) -> f32 {
    match a {
        Act::None => z,
        Act::Gelu => z * (erf(z / std::f32::consts::SQRT_2) + 1.0) * 0.5,
        Act::Relu => z.max(0.0),
        Act::Tanh => libm::tanhf(z),
        Act::Prelu(s) => {
            if z >= 0.0 {
                z
            } else {
                z * f32_at(w, s, 0)
            }
        }
    }
}

fn gemm(g: &Gemm, w: &[u8], a: &mut [f32]) {
    let (rows, k, n) = (g.rows as usize, g.k as usize, g.n as usize);
    // The input rows, materialised (a convolution's taps laid out as its weights are).
    let mut x = vec![0f32; rows * k];
    for r in 0..rows {
        for kk in 0..k {
            x[r * k + kk] = match g.conv {
                None => a[g.x as usize + r * g.xs as usize + kk],
                Some((cin, dil, pad)) => {
                    let (j, c) = (kk / cin as usize, kk % cin as usize);
                    let f = (r as i64 + (j * dil as usize) as i64 - pad as i64)
                        .clamp(0, rows as i64 - 1);
                    a[g.x as usize + f as usize * cin as usize + c]
                }
            };
        }
    }
    let mut row = vec![0f32; k];
    for o in 0..n {
        match g.w {
            Wt::Q8 { q, s, kp } => {
                let nb = kp as usize / 32;
                for (kk, v) in row.iter_mut().enumerate() {
                    let b = q as usize + o * kp as usize + kk;
                    *v = (w[b] as f32 - 128.0) * f32_at(w, s, (o * nb + kk / 32) as u32);
                }
            }
            Wt::F32 { w: at } => {
                for (kk, v) in row.iter_mut().enumerate() {
                    *v = f32_at(w, at, (o * k + kk) as u32);
                }
            }
        }
        let bias = g.bias.map_or(0.0, |b| f32_at(w, b, o as u32));
        let gamma = g.gamma.map_or(1.0, |b| f32_at(w, b, o as u32));
        for r in 0..rows {
            let xr = &x[r * k..(r + 1) * k];
            let mut acc = [0f32; 8];
            let (xc, xt) = xr.as_chunks::<8>();
            let (wc, wt) = row.as_chunks::<8>();
            for (a8, b8) in xc.iter().zip(wc) {
                for i in 0..8 {
                    acc[i] += a8[i] * b8[i];
                }
            }
            let mut sum: f32 = acc.iter().sum();
            for (a1, b1) in xt.iter().zip(wt) {
                sum += a1 * b1;
            }
            let mut y = act(g.act, sum + bias, w);
            let at = g.out as usize + r * g.os as usize + o;
            if g.residual {
                y = a[at] + gamma * y;
            }
            if let Some(add) = g.add {
                y += a[add as usize + o];
            }
            a[at] = y;
        }
    }
}

fn layer_norm(v: &mut [f32], lw: &[f32], lb: &[f32], eps: f32) {
    let c = v.len() as f32;
    let mean = v.iter().sum::<f32>() / c;
    let var = v.iter().map(|x| (x - mean) * (x - mean)).sum::<f32>() / c;
    let inv = 1.0 / (var + eps).sqrt();
    for (i, x) in v.iter_mut().enumerate() {
        *x = (*x - mean) * inv * lw[i] + lb[i];
    }
}

fn floats(w: &[u8], at: u32, n: u32) -> Vec<f32> {
    (0..n).map(|i| f32_at(w, at, i)).collect()
}

/// Runs `ops` over `a` (the arena) with `w` (the weights).
pub fn run(ops: &[Op], w: &[u8], a: &mut [f32]) {
    for op in ops {
        match *op {
            Op::Gemm(ref g) => gemm(g, w, a),
            Op::DwLn {
                x,
                out,
                batches,
                frames,
                c,
                taps,
                dil,
                pad,
                w: dw,
                b,
                lnw,
                lnb,
            } => {
                let (lw, lb) = (floats(w, lnw, c), floats(w, lnb, c));
                let (ww, bb) = (floats(w, dw, c * taps), floats(w, b, c));
                let mut v = vec![0f32; c as usize];
                for bt in 0..batches {
                    for t in 0..frames {
                        for ch in 0..c as usize {
                            let mut acc = 0f32;
                            for j in 0..taps {
                                let f = (t as i64 + (j * dil) as i64 - pad as i64)
                                    .clamp(0, frames as i64 - 1)
                                    as u32;
                                acc += ww[ch * taps as usize + j as usize]
                                    * a[(x + (bt * frames + f) * c) as usize + ch];
                            }
                            v[ch] = acc + bb[ch];
                        }
                        layer_norm(&mut v, &lw, &lb, 1e-6);
                        let at = (out + (bt * frames + t) * c) as usize;
                        a[at..at + c as usize].copy_from_slice(&v);
                    }
                }
            }
            Op::Ln {
                x,
                rows,
                c,
                w: lw,
                b,
            } => {
                let (lw, lb) = (floats(w, lw, c), floats(w, b, c));
                for r in 0..rows {
                    let at = (x + r * c) as usize;
                    layer_norm(&mut a[at..at + c as usize], &lw, &lb, 1e-6);
                }
            }
            Op::Bn {
                x,
                rows,
                c,
                mean,
                var,
                w: bw,
                b,
            } => {
                let (m, v, bw, bb) = (
                    floats(w, mean, c),
                    floats(w, var, c),
                    floats(w, bw, c),
                    floats(w, b, c),
                );
                for r in 0..rows {
                    for ch in 0..c as usize {
                        let at = (x + r * c) as usize + ch;
                        a[at] = (a[at] - m[ch]) / (v[ch] + 1e-5).sqrt() * bw[ch] + bb[ch];
                    }
                }
            }
            Op::Attend {
                q,
                qs,
                rows,
                qpb,
                k,
                ks,
                v,
                vs,
                kpb,
                heads,
                dim,
                div,
                rel,
                out,
                os,
                ..
            } => {
                let (ek, ev) = match rel {
                    Some((ek, ev)) => (floats(w, ek, 9 * dim), floats(w, ev, 9 * dim)),
                    None => (vec![], vec![]),
                };
                let mut s = vec![0f32; kpb as usize];
                let mut qv = vec![0f32; dim as usize];
                for r in 0..rows {
                    let (b, i) = (r / qpb, (r % qpb) as i64);
                    for h in 0..heads {
                        for d in 0..dim {
                            qv[d as usize] = a[(q + r * qs + h * dim + d) as usize] / div;
                        }
                        let mut max = f32::NEG_INFINITY;
                        for j in 0..kpb {
                            let kr = (k + (b * kpb + j) * ks + h * dim) as usize;
                            let mut dot = 0f32;
                            for d in 0..dim as usize {
                                dot += qv[d] * a[kr + d];
                            }
                            let rel_at = j as i64 - i + 4;
                            if !ek.is_empty() && (0..9).contains(&rel_at) {
                                let mut r2 = 0f32;
                                for d in 0..dim as usize {
                                    r2 += qv[d] * ek[rel_at as usize * dim as usize + d];
                                }
                                dot += r2;
                            }
                            s[j as usize] = dot;
                            max = max.max(dot);
                        }
                        let mut sum = 0f32;
                        for e in s.iter_mut() {
                            *e = libm::expf(*e - max);
                            sum += *e;
                        }
                        for d in 0..dim as usize {
                            let mut acc = 0f32;
                            for j in 0..kpb {
                                acc += s[j as usize]
                                    * a[(v + (b * kpb + j) * vs + h * dim) as usize + d];
                            }
                            let mut racc = 0f32;
                            if !ev.is_empty() {
                                for m in 0..9i64 {
                                    let j = i + m - 4;
                                    if (0..kpb as i64).contains(&j) {
                                        racc += s[j as usize] * ev[m as usize * dim as usize + d];
                                    }
                                }
                            }
                            a[(out + r * os + h * dim) as usize + d] = (acc + racc) / sum;
                        }
                    }
                }
            }
            Op::Rope {
                x,
                xs,
                rows,
                rpb,
                heads,
                dim,
                theta,
            } => {
                let th = floats(w, theta, dim / 2);
                for r in 0..rows {
                    let pos = (r % rpb) as f32 / rpb as f32;
                    for h in 0..heads {
                        for d in 0..(dim / 2) as usize {
                            let ang = pos * th[d];
                            let (sn, cs) = (libm::sinf(ang), libm::cosf(ang));
                            let at = (x + r * xs + h * dim) as usize;
                            let (x1, x2) = (a[at + d], a[at + d + dim as usize / 2]);
                            a[at + d] = x1 * cs - x2 * sn;
                            a[at + d + dim as usize / 2] = x1 * sn + x2 * cs;
                        }
                    }
                }
            }
            Op::Flow {
                lat,
                v,
                frames,
                c,
                dt,
            } => {
                for i in 0..(frames * c) as usize {
                    let (vc, vu) = (a[v as usize + i], a[(v + frames * c) as usize + i]);
                    a[lat as usize + i] += dt * (vc * 4.0 - vu * 3.0);
                }
            }
            Op::VocIn {
                lat,
                out,
                frames,
                scale,
                mean,
                std,
            } => {
                let (sc, m, sd) = (f32_at(w, scale, 0), floats(w, mean, 24), floats(w, std, 24));
                for t in 0..frames as usize {
                    for j in 0..6 {
                        for c in 0..24 {
                            a[out as usize + (t * 6 + j) * 24 + c] =
                                a[lat as usize + t * 144 + c * 6 + j] / sc * sd[c] + m[c];
                        }
                    }
                }
            }
            Op::Copy { from, to, len, add } => {
                for i in 0..len as usize {
                    let v = a[from as usize + i];
                    if add {
                        a[to as usize + i] += v;
                    } else {
                        a[to as usize + i] = v;
                    }
                }
            }
            Op::Load { w: at, to, len } => {
                for i in 0..len {
                    a[(to + i) as usize] = f32_at(w, at, i);
                }
            }
        }
    }
}
