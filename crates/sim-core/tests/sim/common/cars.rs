//! Cars' bodies seen from above, and how far two of a town's cars overlap where they're drawn.

use sim_core::World;

/// A body's corners (`at` its middle, facing `yaw`, `len` by `wid` m).
pub fn body(at: [f32; 2], yaw: f32, len: f32, wid: f32) -> [[f32; 2]; 4] {
    let (s, c) = yaw.sin_cos();
    let f = [s * len / 2.0, c * len / 2.0];
    let r = [c * wid / 2.0, -s * wid / 2.0];
    [
        [at[0] + f[0] + r[0], at[1] + f[1] + r[1]],
        [at[0] + f[0] - r[0], at[1] + f[1] - r[1]],
        [at[0] - f[0] - r[0], at[1] - f[1] - r[1]],
        [at[0] - f[0] + r[0], at[1] - f[1] + r[1]],
    ]
}

/// How deep two bodies overlap (m; below 0 apart): by the separating axes, the least overlap
/// along any side's normal.
pub fn depth(a: &[[f32; 2]; 4], b: &[[f32; 2]; 4]) -> f32 {
    let mut best = f32::INFINITY;
    for poly in [a, b] {
        for k in 0..2 {
            let (p, q) = (poly[k], poly[k + 1]);
            let n = [q[1] - p[1], p[0] - q[0]];
            let l = n[0].hypot(n[1]);
            let n = [n[0] / l, n[1] / l];
            let span = |r: &[[f32; 2]; 4]| {
                r.iter()
                    .map(|v| v[0] * n[0] + v[1] * n[1])
                    .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), x| {
                        (lo.min(x), hi.max(x))
                    })
            };
            let ((a0, a1), (b0, b1)) = (span(a), span(b));
            best = best.min(a1.min(b1) - a0.max(b0));
        }
    }
    best
}

/// How far two of `w`'s cars' bodies overlap at most where they're drawn, one of them on the move
/// (m; 0 or less: apart), and which.
pub fn cars_overlap(w: &World) -> (f32, usize, usize) {
    overlap_where(w, |_| true)
}

/// As `cars_overlap`, of the pairs one of which is `counted`.
pub fn overlap_where(w: &World, counted: impl Fn(usize) -> bool) -> (f32, usize, usize) {
    let shown: Vec<_> = w
        .cars
        .iter()
        .enumerate()
        .filter_map(|(k, c)| c.shown.map(|s| (k, s.2, body(s.0, s.1, c.len, c.wid))))
        .collect();
    let mut worst = (f32::NEG_INFINITY, 0, 0);
    for (i, a) in shown.iter().enumerate() {
        for b in &shown[i + 1..] {
            if (a.1 || b.1) && (counted(a.0) || counted(b.0)) {
                let d = depth(&a.2, &b.2);
                if d > worst.0 {
                    worst = (d, a.0, b.0);
                }
            }
        }
    }
    worst
}
