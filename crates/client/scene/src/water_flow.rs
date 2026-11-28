//! Water flow per land sample: a port of web/src/render/shared/waterFlow.ts (W0-080).

use crate::land_bake::chamfer;
use client_base::js;
use client_base::noise::{clamp01, smoothstep};
use client_base::pmath;
use client_worldgen::land::{LAND_CELL, Land, LandRect, NONE, SEA_CM, flow_of};

/// How the speed is worked out (`FLOW`): `narrow`, the half-width (m) at and under which water with a way runs at full
/// speed (wider, slower: as `narrow / half-width`), never under `slowest`; `widthReach`, how far (samples) round a
/// sample the water's half-width is looked for; at the shore it slows to `shoreSpeed` of itself over `shore` m; a drop
/// between neighbours from `drop[0]` m is a rapid, a full one from `drop[1]`, felt `rapidReach` samples up and down
/// from it. `fast` and `fastFoam`: foam where the water runs this fast and more, at most `fastFoam`.
pub struct Flow {
    pub narrow: f64,
    pub slowest: f64,
    pub width_reach: usize,
    pub shore: f64,
    pub shore_speed: f64,
    pub drop: [f64; 2],
    pub rapid_reach: usize,
    pub fast: f64,
    pub fast_foam: f64,
}

/// How the speed is worked out.
pub const FLOW: Flow = Flow {
    narrow: 6.0,
    slowest: 0.3,
    width_reach: 10,
    shore: 3.0,
    shore_speed: 0.15,
    drop: [0.2, 0.8],
    rapid_reach: 2,
    fast: 0.9,
    fast_foam: 0.02,
};

/// How far round a rectangle (samples) `water_flow` reads the land: the reach of everything it looks at, and room for the steps' ways.
pub const FLOW_MARGIN: f64 = 16.0;

/// The flow of a land's water, by sample (row-major, as the land).
#[derive(Clone, Debug, PartialEq)]
pub struct WaterFlow {
    pub cols: f64,
    pub rows: f64,
    /// The way (game space, unit length; 0, 0 where none).
    pub wx: Vec<f32>,
    pub wz: Vec<f32>,
    /// How fast (0..1).
    pub speed: Vec<f32>,
    /// How much foam (0..1).
    pub foam: Vec<f32>,
}

/// A generated river's course (`river_course`): the samples of its water (`member`), and by column of samples the way
/// it runs there (unit length, game space: along its middle line, towards its lower end).
#[derive(Clone, Debug, PartialEq)]
pub struct RiverCourse {
    pub member: Vec<u8>,
    pub tx: Vec<f32>,
    pub tz: Vec<f32>,
}

/// A still land's flow (every sample none).
pub fn still_flow(cols: f64, rows: f64) -> WaterFlow {
    let n = (cols * rows) as usize;
    WaterFlow {
        cols,
        rows,
        wx: vec![0.0; n],
        wz: vec![0.0; n],
        speed: vec![0.0; n],
        foam: vec![0.0; n],
    }
}

/// The river a generated world has across it, if it has one: the water at the sea's level that reaches both the
/// land's west and east edges and neither its north nor its south (the sea along a coast, an island's sea, reach one
/// of those). Its middle line by column, smoothed; it runs towards the end whose banks stand lower, or, as level,
/// one way or the other as the course leans (the same way every time for the same land). None without one.
pub fn river_course(land: &Land) -> Option<RiverCourse> {
    let (cols, rows) = (land.cols as usize, land.rows as usize);
    let (h, wl) = (&land.h, &land.wl);
    let sea = |k: usize| wl[k] == SEA_CM && wl[k] > h[k];
    let mut seen = vec![0u8; cols * rows];
    let mut member = vec![0u8; cols * rows];
    let mut queue: Vec<usize> = Vec::new();
    let mut any = false;
    for s in 0..seen.len() {
        if seen[s] != 0 || !sea(s) {
            continue;
        }
        // (One body of water: which edges it reaches.)
        queue.clear();
        queue.push(s);
        seen[s] = 1;
        let mut edges = 0;
        let mut q = 0;
        while q < queue.len() {
            let k = queue[q];
            q += 1;
            let (i, j) = (k % cols, k / cols);
            if i == 0 {
                edges |= 1;
            }
            if i == cols - 1 {
                edges |= 2;
            }
            if j == 0 {
                edges |= 4;
            }
            if j == rows - 1 {
                edges |= 8;
            }
            if i > 0 && seen[k - 1] == 0 && sea(k - 1) {
                seen[k - 1] = 1;
                queue.push(k - 1);
            }
            if i < cols - 1 && seen[k + 1] == 0 && sea(k + 1) {
                seen[k + 1] = 1;
                queue.push(k + 1);
            }
            if j > 0 && seen[k - cols] == 0 && sea(k - cols) {
                seen[k - cols] = 1;
                queue.push(k - cols);
            }
            if j < rows - 1 && seen[k + cols] == 0 && sea(k + cols) {
                seen[k + cols] = 1;
                queue.push(k + cols);
            }
        }
        if edges != 3 {
            continue;
        }
        any = true;
        for &k in &queue {
            member[k] = 1;
        }
    }
    if !any {
        return None;
    }
    // Its middle by column (in samples), and its banks' height either side.
    let mut mid = vec![f64::NAN; cols];
    let mut bank = vec![f64::NAN; cols];
    for i in 0..cols {
        let (mut sum, mut n, mut lo, mut hi) = (0.0, 0.0, rows as i64, -1i64);
        for j in 0..rows {
            if member[j * cols + i] == 0 {
                continue;
            }
            sum += j as f64;
            n += 1.0;
            lo = lo.min(j as i64);
            hi = hi.max(j as i64);
        }
        if n == 0.0 {
            continue;
        }
        mid[i] = sum / n;
        let (mut banks, mut m) = (0.0, 0.0);
        for j in [lo - 4, hi + 4] {
            if j < 0 || j >= rows as i64 || wl[j as usize * cols + i] != NONE {
                continue;
            }
            banks += f64::from(h[j as usize * cols + i]);
            m += 1.0;
        }
        if m != 0.0 {
            bank[i] = banks / m;
        }
    }
    // (A column the water misses, as a meander's loop may: its neighbours' middle.)
    for i in 0..cols {
        if !mid[i].is_nan() {
            continue;
        }
        let (mut a, mut b) = (i as i64 - 1, i as i64 + 1);
        while a >= 0 && mid[a as usize].is_nan() {
            a -= 1;
        }
        while b < cols as i64 && mid[b as usize].is_nan() {
            b += 1;
        }
        mid[i] = if a < 0 {
            mid[b as usize]
        } else if b >= cols as i64 {
            mid[a as usize]
        } else {
            let (ma, mb) = (mid[a as usize], mid[b as usize]);
            ma + ((mb - ma) * (i as i64 - a) as f64) / (b - a) as f64
        };
    }
    const SMOOTH: i64 = 8;
    let mut smooth = vec![0.0f64; cols];
    for i in 0..cols {
        let (mut sum, mut n) = (0.0, 0.0);
        for d in -SMOOTH..=SMOOTH {
            let c = (cols as i64 - 1).min(0i64.max(i as i64 + d));
            sum += mid[c as usize];
            n += 1.0;
        }
        smooth[i] = sum / n;
    }
    // Which way: towards the lower banks, the westmost sixth against the eastmost; level, as the course leans.
    let sixth = 1usize.max(cols / 6);
    let mean = |from: usize, to: usize| {
        let (mut sum, mut n) = (0.0, 0.0);
        for i in from..to {
            if !bank[i].is_nan() {
                sum += bank[i];
                n += 1.0;
            }
        }
        if n != 0.0 { sum / n } else { 0.0 }
    };
    let (west, east) = (mean(0, sixth), mean(cols - sixth, cols));
    let sign = if (west - east).abs() >= 20.0 {
        if east < west { 1.0 } else { -1.0 }
    } else if smooth[0] >= smooth[cols - 1] {
        1.0
    } else {
        -1.0
    };
    let mut tx = vec![0f32; cols];
    let mut tz = vec![0f32; cols];
    const SPAN: usize = 3;
    for i in 0..cols {
        let (a, b) = (i.saturating_sub(SPAN), (cols - 1).min(i + SPAN));
        let slope = if b > a {
            (smooth[b] - smooth[a]) / (b - a) as f64
        } else {
            0.0
        };
        let l = pmath::hypot(1.0, slope);
        tx[i] = ((sign * 1.0) / l) as f32;
        tz[i] = ((sign * slope) / l) as f32;
    }
    Some(RiverCourse { member, tx, tz })
}

/// The neighbours of sample `q` (column `i`, row `j` of a `w` x `d` window) that are wet, as (index, di, dj): west, east, north, south.
fn near(
    wet: &[u8],
    w: usize,
    d: usize,
    q: usize,
    i: usize,
    j: usize,
) -> [Option<(usize, i32, i32)>; 4] {
    [
        if i > 0 && wet[q - 1] != 0 {
            Some((q - 1, -1, 0))
        } else {
            None
        },
        if i < w - 1 && wet[q + 1] != 0 {
            Some((q + 1, 1, 0))
        } else {
            None
        },
        if j > 0 && wet[q - w] != 0 {
            Some((q - w, 0, -1))
        } else {
            None
        },
        if j < d - 1 && wet[q + w] != 0 {
            Some((q + w, 0, 1))
        } else {
            None
        },
    ]
}

/// The samples `lo..hi` (f64, as the TS rectangles) as indices, empty when none.
fn span(lo: f64, hi: f64) -> std::ops::Range<usize> {
    let (lo, hi) = (lo.max(0.0), hi);
    if hi <= lo {
        0..0
    } else {
        (lo as usize)..(hi as usize)
    }
}

/// The flow of `land`'s water over `rect` (samples; the whole land if not given), written into `into` (a new one if
/// not given; its other samples left as they were) and returned. `course`: the land's river (`river_course`), if it
/// has one. Read from the land within `FLOW_MARGIN` samples of `rect`.
pub fn water_flow(
    land: &Land,
    course: Option<&RiverCourse>,
    rect: Option<LandRect>,
    into: Option<WaterFlow>,
) -> WaterFlow {
    let (colsf, rowsf) = (land.cols, land.rows);
    let cols = colsf as usize;
    let (h, wl) = (&land.h, &land.wl);
    let mut out = match into {
        Some(f) if f.cols == colsf && f.rows == rowsf => f,
        _ => still_flow(colsf, rowsf),
    };
    let r = rect.unwrap_or(LandRect {
        i0: 0.0,
        j0: 0.0,
        i1: colsf,
        j1: rowsf,
    });
    let (i0f, j0f) = ((r.i0 - FLOW_MARGIN).max(0.0), (r.j0 - FLOW_MARGIN).max(0.0));
    let (i1f, j1f) = (colsf.min(r.i1 + FLOW_MARGIN), rowsf.min(r.j1 + FLOW_MARGIN));
    if i1f - i0f <= 0.0 || j1f - j0f <= 0.0 {
        return out;
    }
    let (i0, j0) = (i0f as usize, j0f as usize);
    let (w, d) = ((i1f - i0f) as usize, (j1f - j0f) as usize);
    let n = w * d;
    // The window's samples: wet or not, and each one's level.
    let mut wet = vec![0u8; n];
    let mut level = vec![0i16; n];
    let mut any_wet = false;
    for j in 0..d {
        for i in 0..w {
            let k = (j0 + j) * cols + i0 + i;
            if wl[k] == NONE || wl[k] <= h[k] {
                continue;
            }
            wet[j * w + i] = 1;
            level[j * w + i] = wl[k];
            any_wet = true;
        }
    }
    if !any_wet {
        clear(&mut out, &r);
        return out;
    }

    // How far each wet sample is from the shore (m: to the nearest dry sample, the shore half a sample short of it), and
    // the water's half-width round it (the furthest from the shore nearby).
    let shore = chamfer(&wet, w, d, 0);
    let half = widest(&shore, &wet, w, d, FLOW.width_reach);

    // The ways (`has`: 1 a river's, a drawn one's or a generated one's; 2 only the steps').
    let mut wx = vec![0f32; n];
    let mut wz = vec![0f32; n];
    let mut has = vec![0u8; n];
    let flow = land.flow.as_ref();
    for j in 0..d {
        for i in 0..w {
            let q = j * w + i;
            if wet[q] == 0 {
                continue;
            }
            let k = (j0 + j) * cols + i0 + i;
            let way = flow.and_then(|f| flow_of(f[k]));
            if let Some(way) = way {
                wx[q] = way[0] as f32;
                wz[q] = way[1] as f32;
                has[q] = 1;
            } else if let Some(c) = course.filter(|c| c.member[k] != 0) {
                wx[q] = c.tx[i0 + i];
                wz[q] = c.tz[i0 + i];
                has[q] = 1;
            }
        }
    }
    step_ways(&wet, &level, &mut has, &mut wx, &mut wz, w, d);
    // A sample of the same water at the same level with no way takes its neighbours', a few samples in.
    for _pass in 0..4 {
        let mut take: Vec<(usize, f64, f64, u8)> = Vec::new();
        for j in 0..d {
            for i in 0..w {
                let q = j * w + i;
                if wet[q] == 0 || has[q] != 0 {
                    continue;
                }
                let (mut sx, mut sz, mut kind) = (0.0f64, 0.0f64, 2u8);
                for (p, _, _) in near(&wet, w, d, q, i, j).into_iter().flatten() {
                    if has[p] == 0 || level[p] != level[q] {
                        continue;
                    }
                    sx += f64::from(wx[p]);
                    sz += f64::from(wz[p]);
                    kind = kind.min(has[p]);
                }
                let l = pmath::hypot(sx, sz);
                if l > 1e-3 {
                    take.push((q, sx / l, sz / l, kind));
                }
            }
        }
        if take.is_empty() {
            break;
        }
        for (q, x, z, kind) in take {
            wx[q] = x as f32;
            wz[q] = z as f32;
            has[q] = kind;
        }
    }
    // Smoothed a little (a drawn way's steps, the steps' corners), through the same water.
    for _pass in 0..2 {
        let (sx, sz) = (wx.clone(), wz.clone());
        for j in 0..d {
            for i in 0..w {
                let q = j * w + i;
                if has[q] == 0 {
                    continue;
                }
                let (mut ax, mut az) = (f64::from(sx[q]) * 2.0, f64::from(sz[q]) * 2.0);
                for (p, _, _) in near(&wet, w, d, q, i, j).into_iter().flatten() {
                    if has[p] != 0 {
                        ax += f64::from(sx[p]);
                        az += f64::from(sz[p]);
                    }
                }
                let l = pmath::hypot(ax, az);
                if l > 1e-3 {
                    wx[q] = (ax / l) as f32;
                    wz[q] = (az / l) as f32;
                }
            }
        }
    }

    // Rapids: where the level drops between neighbours, felt a little up and down from there.
    let mut rapid = vec![0f32; n];
    for j in 0..d {
        for i in 0..w {
            let q = j * w + i;
            if wet[q] == 0 {
                continue;
            }
            let mut drop = 0.0f64;
            for (p, _, _) in near(&wet, w, d, q, i, j).into_iter().flatten() {
                drop = drop.max((f64::from(level[q]) - f64::from(level[p])).abs() / 100.0);
            }
            rapid[q] = smoothstep(FLOW.drop[0], FLOW.drop[1], drop) as f32;
        }
    }
    let rapids = spread(&rapid, &wet, w, d, FLOW.rapid_reach);

    // Written out over `rect`.
    for j in span(r.j0, rowsf.min(r.j1)) {
        for i in span(r.i0, colsf.min(r.i1)) {
            let k = j * cols + i;
            let q = (j - j0) * w + (i - i0);
            if wet[q] == 0 {
                out.wx[k] = 0.0;
                out.wz[k] = 0.0;
                out.speed[k] = 0.0;
                out.foam[k] = 0.0;
                continue;
            }
            let rp = f64::from(rapids[q]);
            let mut speed = 0.0f64;
            if has[q] != 0 {
                let narrow = 1.0f64.min(FLOW.narrow / 0.1f64.max(f64::from(half[q])));
                speed = if has[q] == 1 {
                    FLOW.slowest.max(narrow)
                } else {
                    narrow * narrow
                };
                speed *= FLOW.shore_speed
                    + (1.0 - FLOW.shore_speed)
                        * smoothstep(0.0, FLOW.shore, f64::from(shore[q]) - LAND_CELL / 2.0);
                if rp > 0.0 {
                    speed = speed.max(0.5 + 0.5 * rp);
                }
            }
            out.wx[k] = if has[q] != 0 { wx[q] } else { 0.0 };
            out.wz[k] = if has[q] != 0 { wz[q] } else { 0.0 };
            out.speed[k] = speed as f32;
            out.foam[k] = clamp01(rp + FLOW.fast_foam * smoothstep(FLOW.fast, 1.0, speed)) as f32;
        }
    }
    out
}

/// Every sample of `rect` still.
fn clear(out: &mut WaterFlow, rect: &LandRect) {
    let cols = out.cols as usize;
    for j in span(rect.j0, out.rows.min(rect.j1)) {
        for i in span(rect.i0, out.cols.min(rect.i1)) {
            let k = j * cols + i;
            out.wx[k] = 0.0;
            out.wz[k] = 0.0;
            out.speed[k] = 0.0;
            out.foam[k] = 0.0;
        }
    }
}

/// The ways of water that steps down: on a level with lower water beside it, from where it drops (each such sample
/// towards the lower water) back through the samples of that level (each towards the nearer of its neighbours to the
/// drop). Samples with a way already are left as they are, and not gone through.
fn step_ways(
    wet: &[u8],
    level: &[i16],
    has: &mut [u8],
    wx: &mut [f32],
    wz: &mut [f32],
    w: usize,
    d: usize,
) {
    let n = w * d;
    let mut dist = vec![-1i32; n];
    let mut queue: Vec<usize> = Vec::new();
    for j in 0..d {
        for i in 0..w {
            let q = j * w + i;
            if wet[q] == 0 || has[q] != 0 {
                continue;
            }
            let (mut sx, mut sz) = (0.0f64, 0.0f64);
            for (p, di, dj) in near(wet, w, d, q, i, j).into_iter().flatten() {
                let drop = i32::from(level[q]) - i32::from(level[p]);
                if drop > 0 {
                    sx += f64::from(di * drop);
                    sz += f64::from(dj * drop);
                }
            }
            let l = pmath::hypot(sx, sz);
            if l <= 0.0 {
                continue;
            }
            wx[q] = (sx / l) as f32;
            wz[q] = (sz / l) as f32;
            has[q] = 2;
            dist[q] = 0;
            queue.push(q);
        }
    }
    if queue.is_empty() {
        return;
    }
    let mut t = 0;
    while t < queue.len() {
        let q = queue[t];
        t += 1;
        let (i, j) = (q % w, q / w);
        for (p, _, _) in near(wet, w, d, q, i, j).into_iter().flatten() {
            if dist[p] >= 0 || has[p] != 0 || level[p] != level[q] {
                continue;
            }
            dist[p] = dist[q] + 1;
            queue.push(p);
        }
    }
    // Down the distance to the drop (the steepest way among the neighbours on the same level).
    let at = |p: usize, q: usize| {
        if dist[p] >= 0 && level[p] == level[q] {
            dist[p]
        } else {
            dist[q]
        }
    };
    for j in 0..d {
        for i in 0..w {
            let q = j * w + i;
            if dist[q] <= 0 {
                continue;
            }
            let gx = (if i > 0 && wet[q - 1] != 0 {
                at(q - 1, q)
            } else {
                dist[q]
            }) - (if i < w - 1 && wet[q + 1] != 0 {
                at(q + 1, q)
            } else {
                dist[q]
            });
            let gz = (if j > 0 && wet[q - w] != 0 {
                at(q - w, q)
            } else {
                dist[q]
            }) - (if j < d - 1 && wet[q + w] != 0 {
                at(q + w, q)
            } else {
                dist[q]
            });
            let l = pmath::hypot(f64::from(gx), f64::from(gz));
            if l <= 0.0 {
                continue;
            }
            wx[q] = (f64::from(gx) / l) as f32;
            wz[q] = (f64::from(gz) / l) as f32;
            has[q] = 2;
        }
    }
}

/// For each wet sample, the largest of `field` within `reach` samples (along each axis, through the wet).
fn widest(field: &[f32], wet: &[u8], w: usize, d: usize, reach: usize) -> Vec<f32> {
    let mut across = vec![0f32; w * d];
    for j in 0..d {
        for i in 0..w {
            let mut m = 0.0f64;
            for a in i.saturating_sub(reach)..=(w - 1).min(i + reach) {
                if wet[j * w + a] != 0 {
                    m = m.max(f64::from(field[j * w + a]));
                }
            }
            across[j * w + i] = m as f32;
        }
    }
    let mut out = vec![0f32; w * d];
    for j in 0..d {
        for i in 0..w {
            if wet[j * w + i] == 0 {
                continue;
            }
            let mut m = 0.0f64;
            for b in j.saturating_sub(reach)..=(d - 1).min(j + reach) {
                m = m.max(f64::from(across[b * w + i]));
            }
            out[j * w + i] = m as f32;
        }
    }
    out
}

/// `field` spread out through the wet samples `reach` samples each way, falling off with the distance.
fn spread(field: &[f32], wet: &[u8], w: usize, d: usize, reach: usize) -> Vec<f32> {
    let mut out = field.to_vec();
    for j in 0..d {
        for i in 0..w {
            let v = f64::from(field[j * w + i]);
            if v == 0.0 {
                continue;
            }
            for b in j.saturating_sub(reach)..=(d - 1).min(j + reach) {
                for a in i.saturating_sub(reach)..=(w - 1).min(i + reach) {
                    let p = b * w + a;
                    if wet[p] == 0 {
                        continue;
                    }
                    let f = v
                        * (1.0
                            - pmath::hypot(a as f64 - i as f64, b as f64 - j as f64)
                                / (reach as f64 + 1.0));
                    if f > f64::from(out[p]) {
                        out[p] = f as f32;
                    }
                }
            }
        }
    }
    out
}

/// The flow of `rect` (samples) as texels of the flow map (`pc/water.ts`), RGBA8 row-major into `into`: R and G the way
/// times the speed (x and z, 128 still), B the foam, A 255. `border` texels of still water round the land (the map is
/// `cols + 2 border` across): read clamped at its edge, the map has no flow past the land. (The TS default is 0.)
pub fn flow_texels(flow: &WaterFlow, rect: &LandRect, into: &mut [u8], border: usize) {
    let cols = flow.cols as usize;
    let across = cols + 2 * border;
    for j in span(rect.j0, flow.rows.min(rect.j1)) {
        for i in span(rect.i0, flow.cols.min(rect.i1)) {
            let k = j * cols + i;
            let t = ((j + border) * across + i + border) * 4;
            let s = f64::from(flow.speed[k]);
            into[t] = js::round(128.0 + 127.0 * f64::from(flow.wx[k]) * s) as u8;
            into[t + 1] = js::round(128.0 + 127.0 * f64::from(flow.wz[k]) * s) as u8;
            into[t + 2] = js::round(255.0 * f64::from(flow.foam[k])) as u8;
            into[t + 3] = 255;
        }
    }
}

/// The samples `water_flow` reads for `rect`, and so the ones whose flow a change there may change: `rect` out by `FLOW_MARGIN`, cut to the land.
pub fn flow_reach(land: &Land, rect: &LandRect) -> LandRect {
    LandRect {
        i0: (rect.i0 - FLOW_MARGIN).max(0.0),
        j0: (rect.j0 - FLOW_MARGIN).max(0.0),
        i1: land.cols.min(rect.i1 + FLOW_MARGIN),
        j1: land.rows.min(rect.j1 + FLOW_MARGIN),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use client_worldgen::land::blank_land;

    fn at(land: &Land, x: f64, z: f64) -> usize {
        (js::round(z / LAND_CELL) * land.cols + js::round(x / LAND_CELL)) as usize
    }

    /// A `size` m land at `height` m everywhere.
    fn flat(size: f64, height: f64) -> Land {
        let mut land = blank_land(size, size, "drawn");
        land.h.fill((height * 100.0) as i16);
        land
    }

    fn whole(land: &Land) -> LandRect {
        LandRect {
            i0: 0.0,
            j0: 0.0,
            i1: land.cols,
            j1: land.rows,
        }
    }

    // A channel 12 m wide along x: level 1.6 m west of x 100, 0.6 m east of it (no way drawn).
    fn step_land() -> Land {
        let mut land = flat(256.0, 3.0);
        let cols = land.cols as usize;
        for j in 0..land.rows as usize {
            for i in 0..cols {
                let (x, z) = (i as f64 * LAND_CELL, j as f64 * LAND_CELL);
                if (z - 128.0).abs() > 6.0 || x < 20.0 || x > 236.0 {
                    continue;
                }
                let k = j * cols + i;
                land.wl[k] = if x < 100.0 { 160 } else { 60 };
                land.h[k] = -50;
            }
        }
        land
    }

    #[test]
    fn a_step_foams_and_runs_fast_where_the_level_drops() {
        let land = step_land();
        let flow = water_flow(&land, None, None, None);
        let k = at(&land, 98.0, 128.0);
        assert!(flow.foam[k] > 0.9);
        assert!(flow.speed[k] > 0.9);
        assert!(flow.wx[k] > 0.95);
        // Upstream, the higher water runs towards the step; well away from it there is no foam.
        for x in [30.0, 60.0, 90.0] {
            assert!(flow.wx[at(&land, x, 128.0)] > 0.9);
        }
        assert_eq!(flow.foam[at(&land, 60.0, 128.0)], 0.0);
        // Downstream, the lower water has nowhere lower to go: it lies still.
        assert_eq!(flow.speed[at(&land, 180.0, 128.0)], 0.0);
    }

    #[test]
    fn the_flow_map_way_times_speed_about_128_foam_in_blue() {
        let land = step_land();
        let flow = water_flow(&land, None, None, None);
        let mut texels = vec![0u8; (land.cols * land.rows) as usize * 4];
        flow_texels(&flow, &whole(&land), &mut texels, 0);
        let k = at(&land, 98.0, 128.0);
        assert!(texels[k * 4] > 240);
        assert!((i32::from(texels[k * 4 + 1]) - 128).abs() < 12);
        assert!(texels[k * 4 + 2] > 230);
        let still = at(&land, 180.0, 128.0);
        assert_eq!(
            [
                texels[still * 4],
                texels[still * 4 + 1],
                texels[still * 4 + 2]
            ],
            [128, 128, 0]
        );
    }

    #[test]
    fn with_a_still_border_round_the_land() {
        let land = step_land();
        let flow = water_flow(&land, None, None, None);
        let (cols, rows) = (land.cols as usize, land.rows as usize);
        let across = cols + 2;
        let mut texels = vec![0u8; across * (rows + 2) * 4];
        flow_texels(&flow, &whole(&land), &mut texels, 1);
        let (i, j) = (
            js::round(98.0 / LAND_CELL) as usize,
            js::round(128.0 / LAND_CELL) as usize,
        );
        assert!(texels[((j + 1) * across + i + 1) * 4] > 240);
        for t in 0..across {
            assert_eq!(texels[t * 4 + 3], 0);
        }
        for r in 0..rows + 2 {
            assert_eq!(texels[(r * across + across - 1) * 4 + 3], 0);
        }
    }

    #[test]
    fn a_lake_a_river_runs_out_of_runs_towards_the_river_but_slows_in_the_lake() {
        // A lake 50 m across at 1.2 m, a channel 8 m wide out of its east side at 0.6 m.
        let mut land = flat(256.0, 3.0);
        let cols = land.cols as usize;
        for j in 0..land.rows as usize {
            for i in 0..cols {
                let (x, z) = (i as f64 * LAND_CELL, j as f64 * LAND_CELL);
                let k = j * cols + i;
                if pmath::hypot(x - 80.0, z - 128.0) < 25.0 {
                    land.h[k] = -50;
                    land.wl[k] = 120;
                } else if (104.0..230.0).contains(&x) && (z - 128.0).abs() <= 4.0 {
                    land.h[k] = -50;
                    land.wl[k] = 60;
                }
            }
        }
        let flow = water_flow(&land, None, None, None);
        assert!(flow.wx[at(&land, 100.0, 128.0)] > 0.9);
        assert!(flow.speed[at(&land, 100.0, 128.0)] > 0.5);
        assert!(flow.speed[at(&land, 70.0, 128.0)] < 0.1);
    }

    #[test]
    fn a_dry_land_has_no_river_and_no_flow() {
        let land = flat(64.0, 3.0);
        assert!(river_course(&land).is_none());
        let flow = water_flow(&land, None, None, None);
        assert!(flow.speed.iter().all(|&s| s == 0.0));
        let r = flow_reach(
            &land,
            &LandRect {
                i0: 4.0,
                j0: 4.0,
                i1: 10.0,
                j1: 40.0,
            },
        );
        assert_eq!((r.i0, r.j0, r.i1, r.j1), (0.0, 0.0, 26.0, 32.0));
    }

    // not ported: waterFlow.test.ts "a generated river runs along its course..." needs macro (landDraft)
    // not ported: waterFlow.test.ts "still water: a lake and the sea have no way..." needs landEdit (LandEditor)
    // not ported: waterFlow.test.ts "a drawn river runs along the drag..." needs landEdit (LandEditor)
    // not ported: waterFlow.test.ts "a rectangle worked out on its own is the whole land worked out there" needs landEdit (LandEditor)
}
