// Supertonic's layer steps (tts/plan.rs `Op`), one entry point each. Every dispatch binds the same three: its
// parameters (64 words at a dynamic offset), the weights (bytes as u32 words) and the arena (f32). `cpu.rs` is the
// reference: the same sums, in the same forms.

@group(0) @binding(0) var<storage, read> P: array<u32, 64>;
@group(0) @binding(1) var<storage, read> W: array<u32>;
@group(0) @binding(2) var<storage, read_write> A: array<f32>;

const NONE: u32 = 0xffffffffu;

fn pf(i: u32) -> f32 { return bitcast<f32>(P[i]); }
fn wf(byte: u32, i: u32) -> f32 { return bitcast<f32>(W[byte / 4u + i]); }

// Abramowitz and Stegun 7.1.26, as cpu.rs.
fn erf(x: f32) -> f32 {
    let a = abs(x);
    let t = 1.0 / (1.0 + 0.3275911 * a);
    let y = 1.0 - (((((1.061405429 * t - 1.453152027) * t) + 1.421413741) * t - 0.284496736) * t + 0.254829592) * t * exp(-a * a);
    return select(-y, y, x >= 0.0);
}

fn act(kind: u32, z: f32) -> f32 {
    switch kind {
        case 1u: { return z * (erf(z / 1.4142135) + 1.0) * 0.5; }
        case 2u: { return max(z, 0.0); }
        case 3u: { return tanh(z); }
        case 4u: { return select(z * wf(P[15], 0u), z, z >= 0.0); }
        default: { return z; }
    }
}

// ---- GEMM: 64 outputs × 32 rows a workgroup, k in blocks of 32 (one 8-bit scale block) ----
// 0 x, 1 xs, 2 conv, 3 cin, 4 dil, 5 pad, 6 rows, 7 k, 8 n, 9 f32 weights, 10 q or w, 11 s, 12 kp, 13 bias,
// 14 act, 15 prelu slope, 16 out, 17 os, 18 residual, 19 gamma, 20 add.
// Scalars, read back four and two at a time: a store to a dynamically indexed vector component in workgroup memory
// came out wrong through naga to Metal (only `.x` written).
var<workgroup> wsh: array<f32, 2048>;
var<workgroup> xsh: array<f32, 1024>;

fn xin(r: u32, k: u32) -> f32 {
    if (P[2] == 0u) {
        return A[P[0] + r * P[1] + k];
    }
    let cin = P[3];
    let j = k / cin;
    let f = clamp(i32(r) + i32(j * P[4]) - i32(P[5]), 0, i32(P[6]) - 1);
    return A[P[0] + u32(f) * cin + k % cin];
}

@compute @workgroup_size(256)
fn gemm(@builtin(workgroup_id) wg: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    let rows = P[6];
    let kk_all = P[7];
    let nn = P[8];
    let n0 = wg.x * 64u;
    let r0 = wg.y * 32u;
    let tn = li % 16u;
    let tr = li / 16u;
    var acc0 = vec4<f32>(0.0);
    var acc1 = vec4<f32>(0.0);
    let blocks = (kk_all + 31u) / 32u;
    for (var kb = 0u; kb < blocks; kb++) {
        if (P[9] == 0u) {
            let kp = P[12];
            for (var e = 0u; e < 2u; e++) {
                let word = e * 256u + li;
                let nl = word / 8u;
                let kw = word % 8u;
                let n = n0 + nl;
                var v = vec4<f32>(0.0);
                if (n < nn) {
                    let u = W[(P[10] + n * kp + kb * 32u + kw * 4u) / 4u];
                    let s = wf(P[11], n * (kp / 32u) + kb);
                    v = (vec4<f32>(f32(u & 255u), f32((u >> 8u) & 255u), f32((u >> 16u) & 255u), f32(u >> 24u)) - 128.0) * s;
                }
                for (var c = 0u; c < 4u; c++) {
                    wsh[(kw * 4u + c) * 64u + nl] = v[c];
                }
            }
        } else {
            for (var e = 0u; e < 8u; e++) {
                let idx = e * 256u + li;
                let nl = idx / 32u;
                let kq = idx % 32u;
                let n = n0 + nl;
                let k = kb * 32u + kq;
                var v = 0.0;
                if (n < nn && k < kk_all) {
                    v = wf(P[10], n * kk_all + k);
                }
                wsh[kq * 64u + nl] = v;
            }
        }
        for (var e = 0u; e < 4u; e++) {
            let idx = e * 256u + li;
            let rl = idx / 32u;
            let kq = idx % 32u;
            let r = r0 + rl;
            let k = kb * 32u + kq;
            var v = 0.0;
            if (r < rows && k < kk_all) {
                v = xin(r, k);
            }
            xsh[kq * 32u + rl] = v;
        }
        workgroupBarrier();
        for (var kq = 0u; kq < 32u; kq++) {
            let wb = kq * 64u + tn * 4u;
            let w4 = vec4<f32>(wsh[wb], wsh[wb + 1u], wsh[wb + 2u], wsh[wb + 3u]);
            let xb = kq * 32u + tr * 2u;
            acc0 += w4 * xsh[xb];
            acc1 += w4 * xsh[xb + 1u];
        }
        workgroupBarrier();
    }
    for (var i = 0u; i < 2u; i++) {
        let r = r0 + tr * 2u + i;
        if (r >= rows) {
            continue;
        }
        let a4 = select(acc1, acc0, i == 0u);
        for (var c = 0u; c < 4u; c++) {
            let n = n0 + tn * 4u + c;
            if (n >= nn) {
                continue;
            }
            var z = a4[c];
            if (P[13] != NONE) {
                z += wf(P[13], n);
            }
            var y = act(P[14], z);
            let at = P[16] + r * P[17] + n;
            if (P[18] != 0u) {
                var g = 1.0;
                if (P[19] != NONE) {
                    g = wf(P[19], n);
                }
                y = A[at] + g * y;
            }
            if (P[20] != NONE) {
                y += A[P[20] + n];
            }
            A[at] = y;
        }
    }
}

// ---- reductions over a row (256 threads, channels ≤ 512) ----
var<workgroup> red: array<f32, 256>;

fn sum256(v: f32, li: u32) -> f32 {
    red[li] = v;
    workgroupBarrier();
    for (var s = 128u; s > 0u; s >>= 1u) {
        if (li < s) {
            red[li] += red[li + s];
        }
        workgroupBarrier();
    }
    let out = red[0];
    workgroupBarrier();
    return out;
}

// LayerNorm of the (up to two) values a thread holds; writes them at `out`.
fn norm_out(v0: f32, v1: f32, c: u32, li: u32, out: u32, lnw: u32, lnb: u32) {
    let has1 = li + 256u < c;
    let has0 = li < c;
    let mean = sum256(select(0.0, v0, has0) + select(0.0, v1, has1), li) / f32(c);
    let d0 = select(0.0, v0 - mean, has0);
    let d1 = select(0.0, v1 - mean, has1);
    let var_ = sum256(d0 * d0 + d1 * d1, li) / f32(c);
    let inv = 1.0 / sqrt(var_ + 1e-6);
    if (has0) {
        A[out + li] = d0 * inv * wf(lnw, li) + wf(lnb, li);
    }
    if (has1) {
        A[out + li + 256u] = d1 * inv * wf(lnw, li + 256u) + wf(lnb, li + 256u);
    }
}

// DwLn: 0 x, 1 out, 2 batches, 3 frames, 4 c, 5 taps, 6 dil, 7 pad, 8 w, 9 b, 10 lnw, 11 lnb. A workgroup a row.
fn dw(ch: u32, b: u32, t: u32) -> f32 {
    let frames = P[3];
    let c = P[4];
    let taps = P[5];
    var acc = 0.0;
    for (var j = 0u; j < taps; j++) {
        let f = u32(clamp(i32(t) + i32(j * P[6]) - i32(P[7]), 0, i32(frames) - 1));
        acc += wf(P[8], ch * taps + j) * A[P[0] + (b * frames + f) * c + ch];
    }
    return acc + wf(P[9], ch);
}

@compute @workgroup_size(256)
fn dwln(@builtin(workgroup_id) wg: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    let row = wg.x + wg.y * 65535u;
    if (row >= P[2] * P[3]) {
        return;
    }
    let b = row / P[3];
    let t = row % P[3];
    let c = P[4];
    var v0 = 0.0;
    var v1 = 0.0;
    if (li < c) {
        v0 = dw(li, b, t);
    }
    if (li + 256u < c) {
        v1 = dw(li + 256u, b, t);
    }
    norm_out(v0, v1, c, li, P[1] + row * c, P[10], P[11]);
}

// Ln: 0 x, 1 rows, 2 c, 3 w, 4 b. In place, a workgroup a row.
@compute @workgroup_size(256)
fn ln(@builtin(workgroup_id) wg: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    let row = wg.x + wg.y * 65535u;
    if (row >= P[1]) {
        return;
    }
    let c = P[2];
    let at = P[0] + row * c;
    var v0 = 0.0;
    var v1 = 0.0;
    if (li < c) {
        v0 = A[at + li];
    }
    if (li + 256u < c) {
        v1 = A[at + li + 256u];
    }
    norm_out(v0, v1, c, li, at, P[3], P[4]);
}

// ---- attention: a workgroup of 64 a (row, head) ----
// 0 q, 1 qs, 2 rows, 3 qpb, 4 k, 5 ks, 6 v, 7 vs, 8 kpb, 9 heads, 10 dim, 11 div, 12 rel, 13 ek, 14 ev, 15 out,
// 16 os, 17 scratch.
var<workgroup> qsh: array<f32, 128>;
var<workgroup> red64: array<f32, 64>;

fn reduce64(v: f32, li: u32, is_max: bool) -> f32 {
    red64[li] = v;
    workgroupBarrier();
    for (var s = 32u; s > 0u; s >>= 1u) {
        if (li < s) {
            red64[li] = select(red64[li] + red64[li + s], max(red64[li], red64[li + s]), is_max);
        }
        workgroupBarrier();
    }
    let out = red64[0];
    workgroupBarrier();
    return out;
}

@compute @workgroup_size(64)
fn attend(@builtin(workgroup_id) wg: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    let r = wg.x + wg.z * 65535u;
    let h = wg.y;
    let rows = P[2];
    if (r >= rows) {
        return;
    }
    let qpb = P[3];
    let kpb = P[8];
    let dim = P[10];
    let b = r / qpb;
    let i = i32(r % qpb);
    let rel = P[12] != 0u;
    for (var d = li; d < dim; d += 64u) {
        qsh[d] = A[P[0] + r * P[1] + h * dim + d] / pf(11);
    }
    workgroupBarrier();
    let sbase = P[17] + (r * P[9] + h) * kpb;
    var mx = -3.4e38;
    for (var j = li; j < kpb; j += 64u) {
        let kr = P[4] + (b * kpb + j) * P[5] + h * dim;
        var s = 0.0;
        for (var d = 0u; d < dim; d++) {
            s += qsh[d] * A[kr + d];
        }
        let m = i32(j) - i + 4;
        if (rel && m >= 0 && m <= 8) {
            var s2 = 0.0;
            for (var d = 0u; d < dim; d++) {
                s2 += qsh[d] * wf(P[13], u32(m) * dim + d);
            }
            s += s2;
        }
        A[sbase + j] = s;
        mx = max(mx, s);
    }
    mx = reduce64(mx, li, true);
    var sum = 0.0;
    for (var j = li; j < kpb; j += 64u) {
        let e = exp(A[sbase + j] - mx);
        A[sbase + j] = e;
        sum += e;
    }
    sum = reduce64(sum, li, false);
    storageBarrier();
    workgroupBarrier();
    for (var d = li; d < dim; d += 64u) {
        var acc = 0.0;
        for (var j = 0u; j < kpb; j++) {
            acc += A[sbase + j] * A[P[6] + (b * kpb + j) * P[7] + h * dim + d];
        }
        var racc = 0.0;
        if (rel) {
            for (var m = 0; m < 9; m++) {
                let j = i + m - 4;
                if (j >= 0 && j < i32(kpb)) {
                    racc += A[sbase + u32(j)] * wf(P[14], u32(m) * dim + d);
                }
            }
        }
        A[P[15] + r * P[16] + h * dim + d] = (acc + racc) / sum;
    }
}

// ---- element-wise steps: a thread an element ----
fn gid(g: vec3<u32>, n: vec3<u32>) -> u32 {
    return g.x + g.y * n.x * 256u;
}

// Rope: 0 x, 1 xs, 2 rows, 3 rpb, 4 heads, 5 dim, 6 theta.
@compute @workgroup_size(256)
fn rope(@builtin(global_invocation_id) g: vec3<u32>, @builtin(num_workgroups) nw: vec3<u32>) {
    let i = gid(g, nw);
    let half = P[5] / 2u;
    if (i >= P[2] * P[4] * half) {
        return;
    }
    let d = i % half;
    let h = (i / half) % P[4];
    let r = i / (half * P[4]);
    let pos = f32(r % P[3]) / f32(P[3]);
    let ang = pos * wf(P[6], d);
    let sn = sin(ang);
    let cs = cos(ang);
    let at = P[0] + r * P[1] + h * P[5];
    let x1 = A[at + d];
    let x2 = A[at + d + half];
    A[at + d] = x1 * cs - x2 * sn;
    A[at + d + half] = x1 * sn + x2 * cs;
}

// Flow: 0 lat, 1 v, 2 frames, 3 c, 4 dt.
@compute @workgroup_size(256)
fn flow(@builtin(global_invocation_id) g: vec3<u32>, @builtin(num_workgroups) nw: vec3<u32>) {
    let i = gid(g, nw);
    let n = P[2] * P[3];
    if (i >= n) {
        return;
    }
    A[P[0] + i] += pf(4) * (A[P[1] + i] * 4.0 - A[P[1] + n + i] * 3.0);
}

// VocIn: 0 lat, 1 out, 2 frames, 3 scale, 4 mean, 5 std.
@compute @workgroup_size(256)
fn vocin(@builtin(global_invocation_id) g: vec3<u32>, @builtin(num_workgroups) nw: vec3<u32>) {
    let i = gid(g, nw);
    if (i >= P[2] * 6u * 24u) {
        return;
    }
    let c = i % 24u;
    let tj = i / 24u;
    let t = tj / 6u;
    let j = tj % 6u;
    A[P[1] + i] = A[P[0] + t * 144u + c * 6u + j] / wf(P[3], 0u) * wf(P[5], c) + wf(P[4], c);
}

// Bn: 0 x, 1 rows, 2 c, 3 mean, 4 var, 5 w, 6 b.
@compute @workgroup_size(256)
fn bn(@builtin(global_invocation_id) g: vec3<u32>, @builtin(num_workgroups) nw: vec3<u32>) {
    let i = gid(g, nw);
    if (i >= P[1] * P[2]) {
        return;
    }
    let ch = i % P[2];
    let at = P[0] + i;
    A[at] = (A[at] - wf(P[3], ch)) / sqrt(wf(P[4], ch) + 1e-5) * wf(P[5], ch) + wf(P[6], ch);
}

// Copy: 0 from, 1 to, 2 len, 3 add.
@compute @workgroup_size(256)
fn copy(@builtin(global_invocation_id) g: vec3<u32>, @builtin(num_workgroups) nw: vec3<u32>) {
    let i = gid(g, nw);
    if (i >= P[2]) {
        return;
    }
    let v = A[P[0] + i];
    if (P[3] != 0u) {
        A[P[1] + i] += v;
    } else {
        A[P[1] + i] = v;
    }
}

// Load: 0 w (bytes), 1 to, 2 len.
@compute @workgroup_size(256)
fn load(@builtin(global_invocation_id) g: vec3<u32>, @builtin(num_workgroups) nw: vec3<u32>) {
    let i = gid(g, nw);
    if (i >= P[2]) {
        return;
    }
    A[P[1] + i] = wf(P[0], i);
}
