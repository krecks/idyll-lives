//! Surveying land, pond quads, ray to ground: a port of web/src/render/shared/landBake.ts (W0-079).
//!
//! The land as a height field (`game/land.ts`) on the renderer's side: surveyed from the land as it is drawn
//! (`bake_land`, in the render data worker), and what the drawing reads of it besides its heights: how far each
//! point is from the water's edge (`wet_distance`), the water standing above the sea's level as quads
//! (`pond_quads`), and where a ray from the eye meets the ground (`march_to_ground`, the brushes' picking).
//! Engine-neutral.

use client_base::js;
use client_worldgen::land::{
    COVER, COVER_CELL, LAND_CELL, Land, LandRect, NONE, SEA_CM, blank_land,
};

/// What `bake_land` reads of the landscape (`LandscapeLayout`): the land's height, the water's edge and the zones' cover.
pub trait BakeSource {
    fn ground(&self, x: f64, z: f64) -> f64;
    fn water_edge(&self, x: f64, z: f64) -> f64;
    /// What covers the ground at (x, z) (`COVER`).
    fn cover_at(&self, x: f64, z: f64) -> f64;
}

/// `Math.hypot(x, y, z)`.
fn hypot3(x: f64, y: f64, z: f64) -> f64 {
    libm::hypot(libm::hypot(x, y), z)
}

/// The land of a `w` x `d` m world as `layout` draws it: each sample's height its `ground` (rounded to the
/// centimetre), the sea's level (`SEA_CM`) on the samples past the water's edge, and each cover cell what the
/// zones have at its middle. Drawn from it (`LandscapeLayout.setLand`), the land stands where it stood.
pub fn bake_land(layout: &dyn BakeSource, w: f64, d: f64) -> Land {
    let mut land = blank_land(w, d, "drawn");
    let (cols, rows) = (land.cols as usize, land.rows as usize);
    for j in 0..rows {
        let z = j as f64 * LAND_CELL;
        let mut k = j * cols;
        for i in 0..cols {
            let x = i as f64 * LAND_CELL;
            // (An Int16Array store: the value is already clamped to its range.)
            land.h[k] = js::round(layout.ground(x, z) * 100.0).clamp(-32767.0, 32767.0) as i16;
            if layout.water_edge(x, z) > 0.0 {
                land.wl[k] = SEA_CM;
            }
            k += 1;
        }
    }
    let cw = ((cols as f64 * LAND_CELL) / COVER_CELL).ceil() as usize;
    let cd = land.cover.len() / cw;
    for j in 0..cd {
        for i in 0..cw {
            // (A Uint8Array store wraps.)
            land.cover[j * cw + i] = js::to_uint32(
                layout.cover_at((i as f64 + 0.5) * COVER_CELL, (j as f64 + 0.5) * COVER_CELL),
            ) as u8;
        }
    }
    land
}

/// A copy of `land` (its arrays its own).
pub fn copy_land(land: &Land) -> Land {
    land.clone()
}

/// Whether two lands hold the same heights, water, rivers' ways (none and all still alike) and cover.
pub fn same_land(a: &Land, b: &Land) -> bool {
    if a.cols != b.cols || a.rows != b.rows || a.cover.len() != b.cover.len() {
        return false;
    }
    let flow = |l: &Land, k: usize| l.flow.as_ref().map_or(0, |f| f[k]);
    for k in 0..a.h.len() {
        if a.h[k] != b.h[k] || a.wl[k] != b.wl[k] || flow(a, k) != flow(b, k) {
            return false;
        }
    }
    a.cover == b.cover
}

/// The whole of `land`'s samples.
pub fn full_rect(land: &Land) -> LandRect {
    LandRect {
        i0: 0.0,
        j0: 0.0,
        i1: land.cols,
        j1: land.rows,
    }
}

/// The box (m: x0, z0, x1, z1) a rectangle of samples spans, out to the samples beside it (whose heights it leans on).
pub fn rect_box(rect: &LandRect, pad: f64) -> [f64; 4] {
    [
        (rect.i0 - 1.0) * LAND_CELL - pad,
        (rect.j0 - 1.0) * LAND_CELL - pad,
        rect.i1 * LAND_CELL + pad,
        rect.j1 * LAND_CELL + pad,
    ]
}

/// Whether sample `k`'s water stands at the sea's level (the water sheet draws it).
fn sea_at(land: &Land, k: usize) -> bool {
    land.wl[k] == SEA_CM
}

/// Whether the sample `k` is under water: its water stands over its ground.
fn is_wet(land: &Land, k: usize) -> bool {
    land.wl[k] != NONE && land.wl[k] > land.h[k]
}

/// What `land_water` says: whether any sample is under water, and any at the sea's level.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LandWater {
    pub any: bool,
    pub sea: bool,
}

/// Whether any sample is under water, and any at the sea's level.
pub fn land_water(land: &Land) -> LandWater {
    let mut any = false;
    for k in 0..land.h.len() {
        let v = land.wl[k];
        if v == NONE || v <= land.h[k] {
            continue;
        }
        any = true;
        if v == SEA_CM {
            return LandWater { any, sea: true };
        }
    }
    LandWater { any, sea: false }
}

/// The land's highest sample (m).
pub fn land_top(land: &Land) -> f64 {
    let mut top = -32768.0;
    for &h in &land.h {
        if f64::from(h) > top {
            top = f64::from(h);
        }
    }
    top / 100.0
}

/// How far each sample is inside the water (m; below 0: out of it, that far from it): the distance to the nearest
/// sample on the other side (two chamfer passes each way), less half a sample's spacing, signed. `None` with no
/// water at all.
pub fn wet_distance(land: &Land) -> Option<Vec<f32>> {
    let (cols, rows) = (land.cols as usize, land.rows as usize);
    let mut wet = vec![0u8; cols * rows];
    let mut any = false;
    for k in 0..wet.len() {
        if land.wl[k] != NONE && land.wl[k] > land.h[k] {
            wet[k] = 1;
            any = true;
        }
    }
    if !any {
        return None;
    }
    let mut to_wet = chamfer(&wet, cols, rows, 1);
    let to_dry = chamfer(&wet, cols, rows, 0);
    let half = LAND_CELL / 2.0;
    for k in 0..wet.len() {
        to_wet[k] = if wet[k] != 0 {
            (f64::from(to_dry[k]) - half) as f32
        } else {
            (-(f64::from(to_wet[k]) - half)) as f32
        };
    }
    Some(to_wet)
}

/// Distance (m) from each sample to the nearest whose `mask` is `value` (two chamfer passes).
pub fn chamfer(mask: &[u8], gw: usize, gd: usize, value: u8) -> Vec<f32> {
    let mut dist = vec![0f32; gw * gd];
    let far = (gw + gd) as f64 * LAND_CELL;
    for i in 0..dist.len() {
        dist[i] = if mask[i] == value { 0.0 } else { far as f32 };
    }
    let c = LAND_CELL;
    let diag = c * std::f64::consts::SQRT_2;
    for z in 0..gd {
        for x in 0..gw {
            let i = z * gw + x;
            let mut v = f64::from(dist[i]);
            if x > 0 {
                v = v.min(f64::from(dist[i - 1]) + c);
            }
            if z > 0 {
                v = v.min(f64::from(dist[i - gw]) + c);
                if x > 0 {
                    v = v.min(f64::from(dist[i - gw - 1]) + diag);
                }
                if x + 1 < gw {
                    v = v.min(f64::from(dist[i - gw + 1]) + diag);
                }
            }
            dist[i] = v as f32;
        }
    }
    for z in (0..gd).rev() {
        for x in (0..gw).rev() {
            let i = z * gw + x;
            let mut v = f64::from(dist[i]);
            if x + 1 < gw {
                v = v.min(f64::from(dist[i + 1]) + c);
            }
            if z + 1 < gd {
                v = v.min(f64::from(dist[i + gw]) + c);
                if x + 1 < gw {
                    v = v.min(f64::from(dist[i + gw + 1]) + diag);
                }
                if x > 0 {
                    v = v.min(f64::from(dist[i + gw - 1]) + diag);
                }
            }
            dist[i] = v as f32;
        }
    }
    dist
}

/// `edge_water`'s kinds: no water near, the sea's (at `SEA_CM`), water above the sea's level (a pond, a river).
pub const EDGE_DRY: u8 = 0;
pub const EDGE_SEA: u8 = 1;
pub const EDGE_POND: u8 = 2;

/// Where water reaches the land's edge in a run no longer than `most` m along it (a river's or a stream's way out, not
/// a sea's coast): the side it leaves by (0: z = 0, 1: x = max, 2: z = max, 3: x = 0), the middle of the run along that
/// side and half its width (m, from the run's samples), whether it is the sea's (`SEA_CM`) or water above it, and its
/// highest level (m). Runs over a corner count on each side. The landscape past the edge opens into a valley there
/// (`LandscapeLayout.valley`).
#[derive(Clone, Debug, PartialEq)]
pub struct LandExit {
    pub side: u8,
    pub at: f64,
    pub half: f64,
    pub sea: bool,
    pub level: f64,
    /// A sea's way out wider than a river's (`sea_ways`): past the edge its channel widens as a sea river's does, but no valley opens round it.
    pub wide: Option<bool>,
}

pub fn land_exits(land: &Land, most: f64) -> Vec<LandExit> {
    let (cols, rows) = (land.cols as usize, land.rows as usize);
    let (h, wl) = (&land.h, &land.wl);
    let mut out = Vec::new();
    if cols < 2 || rows < 2 {
        return out;
    }
    let index = |side: u8, q: usize| match side {
        0 => q,
        1 => q * cols + cols - 1,
        2 => (rows - 1) * cols + q,
        _ => q * cols,
    };
    let sides: [(u8, usize); 4] = [(0, cols), (1, rows), (2, cols), (3, rows)];
    for (side, n) in sides {
        let mut start: isize = -1;
        for q in 0..=n {
            let wet = q < n && {
                let k = index(side, q);
                wl[k] != NONE && wl[k] > h[k]
            };
            if wet && start < 0 {
                start = q as isize;
            }
            if wet || start < 0 {
                continue;
            }
            // (The run from `start` to `q - 1`: its width reaches half a sample past each end, where the shore lies between.)
            let width = (q as f64 - start as f64) * LAND_CELL;
            if width <= most {
                let (mut sea, mut level) = (false, f64::NEG_INFINITY);
                for r in start as usize..q {
                    let v = wl[index(side, r)];
                    sea = sea || v == SEA_CM;
                    level = level.max(f64::from(v) / 100.0);
                }
                out.push(LandExit {
                    side,
                    at: ((start as f64 + q as f64 - 1.0) / 2.0) * LAND_CELL,
                    half: width / 2.0,
                    sea,
                    level,
                    wide: None,
                });
            }
            start = -1;
        }
    }
    out
}

/// Water reaching the edge in a run longer than this (m) is a coast: the land past it is left as it is.
pub const EXIT_MOST: f64 = 160.0;

/// The sea's ways out wider than a river's (`EXIT_MOST`) with land either side of them on the edge (a sea's channel
/// out through one side, not its coast round a corner): past the edge its channel widens as a sea river's does
/// (`valley_cap`'s wet), so its banks splay out into the haze rather than run on straight as the edge cut them; the land
/// beside it is the landscape's own (no valley), brought down to the water as the shore past the edge has it.
pub fn sea_ways(land: &Land) -> Vec<LandExit> {
    let (cols, rows) = (land.cols, land.rows);
    land_exits(land, f64::INFINITY)
        .into_iter()
        .filter(|e| {
            let length = ((if e.side == 0 || e.side == 2 {
                cols
            } else {
                rows
            }) - 1.0)
                * LAND_CELL;
            e.sea
                && 2.0 * e.half > EXIT_MOST
                && e.at - e.half > LAND_CELL
                && e.at + e.half < length - LAND_CELL
        })
        .map(|e| LandExit {
            wide: Some(true),
            ..e
        })
        .collect()
}

/// Past the edge the valley's ground comes down to it over this far (m): at the edge the land past it is the field's.
pub const VALLEY_IN: f64 = 60.0;
/// Beside a sea river's channel the valley's bank holds wholly from the edge on, easing to `VALLEY_IN`'s over this far (m).
pub const VALLEY_BANK: f64 = 14.0;
/// How fast (m a metre out) the valley's floor and the river's channel widen, either way.
const VALLEY_WIDEN: f64 = 0.5;
const CHANNEL_WIDEN: f64 = 0.12;
/// The valley's floor rises this much a metre out, and stands this far over the sea's level by a sea river's banks.
const VALLEY_RISE: f64 = 0.01;
const FLOOR_OVER: f64 = 0.6;
/// A sea river's banks rise this much a metre from its water up to the floor.
const BANK_GRADE: f64 = 0.12;
/// The valley's sides rise at most this much a metre across (tan: 26.6 degrees at the edge) easing to this (12.4 degrees) by `VALLEY_OUT` m out.
pub const VALLEY_STEEP: f64 = 0.5;
const VALLEY_GENTLE: f64 = 0.22;
const VALLEY_OUT: f64 = 260.0;

/// What `valley_cap` hands back: the cap and how far inside the exit's water.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CapWet {
    pub cap: f64,
    pub wet: f64,
}

/// The highest the land past the edge may stand `d` m out from it and `a` m across from the middle of `exit`, and how
/// far (m) it is inside the exit's water there (< 0 outside; a river above the sea's level ends at the edge: its width
/// carried on, dry): a river's way out opens into a valley, its floor and the channel of a sea river (the sea's level
/// `sea`, m) widening with the distance, its sides rising at no more than `VALLEY_STEEP` (gentler further out), so the
/// hills past the edge stand back from it. `out` takes both (no allocation).
pub fn valley_cap(exit: &LandExit, d: f64, a: f64, sea: f64, out: &mut CapWet) {
    let s = smoothstep01(d / VALLEY_IN);
    let grade = VALLEY_STEEP + (VALLEY_GENTLE - VALLEY_STEEP) * smoothstep01(d / VALLEY_OUT);
    if exit.sea {
        let floor = sea + FLOOR_OVER + d * VALLEY_RISE;
        let channel = exit.half + d * CHANNEL_WIDEN * s;
        let floor_half = channel + (floor - sea) / BANK_GRADE + d * VALLEY_WIDEN;
        out.wet = channel - a;
        if a < channel {
            out.cap = sea - 4.0_f64.min((channel - a) * 0.22 + (channel - a).powi(2) * 0.004);
        } else if a < floor_half {
            out.cap = floor.min(sea + (a - channel) * BANK_GRADE);
        } else {
            out.cap = floor + (a - floor_half) * grade;
        }
    } else {
        let floor = exit.level.max(sea) + END_BANK_OVER + d * VALLEY_RISE;
        let floor_half = exit.half + d * VALLEY_WIDEN;
        // (Its own width "wet": what the river ended behind goes on as the valley's floor.)
        out.wet = exit.half - a;
        out.cap = if a < floor_half {
            floor
        } else {
            floor + (a - floor_half) * grade
        };
    }
}

/// How far over its water a river above the sea's level ends at the edge (m, as `LandscapeLayout`'s `END_BANK`).
const END_BANK_OVER: f64 = 0.25;

/// Smoothstep of `t` clamped to 0..1.
fn smoothstep01(t: f64) -> f64 {
    let u = 1.0_f64.min(0.0_f64.max(t));
    u * u * (3.0 - 2.0 * u)
}

/// The place round the land's edge of boundary sample (`i`, `j`): from the corner (0, 0) along z = 0, then up x = max, back along z = max, down x = 0.
fn ring_at(cols: usize, rows: usize, i: usize, j: usize) -> usize {
    if j == 0 {
        return i;
    }
    if i == cols - 1 {
        return cols - 1 + j;
    }
    if j == rows - 1 {
        return cols - 1 + rows - 1 + (cols - 1 - i);
    }
    2 * (cols - 1) + rows - 1 + (rows - 1 - j)
}

/// The water round the land's edge, for the land past it (`LandscapeLayout.ground`): for each edge sample, in order
/// round the edge (`ring_at`), the kind of the nearest water on the edge within `reach` m of it along the edge (round
/// the corners too): `EDGE_SEA`, `EDGE_POND` or `EDGE_DRY`. Past the edge only the sea runs on; a pond or a river ends
/// there. `None` on a land too small to have a ring.
pub fn edge_water(land: &Land, reach: f64) -> Option<Vec<u8>> {
    let (cols, rows) = (land.cols as usize, land.rows as usize);
    if cols < 2 || rows < 2 {
        return None;
    }
    let n = 2 * (cols - 1) + 2 * (rows - 1);
    let mut kind = vec![0u8; n];
    let mut mark = |i: usize, j: usize| {
        let k = j * cols + i;
        if is_wet(land, k) {
            kind[ring_at(cols, rows, i, j)] = if sea_at(land, k) { EDGE_SEA } else { EDGE_POND };
        }
    };
    for i in 0..cols {
        mark(i, 0);
        mark(i, rows - 1);
    }
    for j in 1..rows - 1 {
        mark(0, j);
        mark(cols - 1, j);
    }
    let mut out = vec![0u8; n];
    let r = ((n / 2) as f64).min((reach / LAND_CELL).ceil()) as usize;
    for p in 0..n {
        for d in 0..=r {
            let a = kind[(p + d) % n];
            let v = if a != 0 { a } else { kind[(p + n - d) % n] };
            if v != 0 {
                out[p] = v;
                break;
            }
        }
    }
    Some(out)
}

/// `edge_water`'s kind at the edge sample nearest (x, z), a point past the land's edge; `EDGE_DRY` inside it.
pub fn edge_water_at(land: &Land, edge: Option<&[u8]>, x: f64, z: f64) -> u8 {
    let Some(edge) = edge else { return EDGE_DRY };
    let (cols, rows) = (land.cols, land.rows);
    let (fx, fz) = (x / LAND_CELL, z / LAND_CELL);
    if fx >= 0.0 && fz >= 0.0 && fx <= cols - 1.0 && fz <= rows - 1.0 {
        return EDGE_DRY;
    }
    // (The sample the point is past, on the edge: in a corner's square, the corner.)
    let i = (cols - 1.0).min(0.0_f64.max(js::round(fx))) as usize;
    let j = (rows - 1.0).min(0.0_f64.max(js::round(fz))) as usize;
    edge[ring_at(cols as usize, rows as usize, i, j)]
}

/// `wet_distance`'s field at (x, z): read between the samples, and past the land's edge the edge's carried on out
/// (deeper in water that reaches it, further from water that doesn't). `-Infinity` without water. With `edge`
/// (`edge_water`), only the sea runs on past it: other water reaching the edge ends there, the land past it as far from
/// the water as it is from the edge.
pub fn wet_edge_at(land: &Land, sd: Option<&[f32]>, x: f64, z: f64, edge: Option<&[u8]>) -> f64 {
    let Some(sd) = sd else {
        return f64::NEG_INFINITY;
    };
    let (cols, rows) = (land.cols, land.rows);
    let fx = x / LAND_CELL;
    let fz = z / LAND_CELL;
    let cx = (cols - 1.0).min(0.0_f64.max(fx));
    let cz = (rows - 1.0).min(0.0_f64.max(fz));
    let out = hypot2(fx - cx, fz - cz) * LAND_CELL;
    let i = cx.floor().min(0.0_f64.max(cols - 2.0));
    let j = cz.floor().min(0.0_f64.max(rows - 2.0));
    let (u, v) = (cx - i, cz - j);
    let (i1, j1) = (
        (i + 1.0).min(cols - 1.0) as usize,
        (j + 1.0).min(rows - 1.0) as usize,
    );
    let (i, j, c) = (i as usize, j as usize, cols as usize);
    let s = |k: usize| f64::from(sd[k]);
    let e = (s(j * c + i) * (1.0 - u) + s(j * c + i1) * u) * (1.0 - v)
        + (s(j1 * c + i) * (1.0 - u) + s(j1 * c + i1) * u) * v;
    if e > 0.0 && out > 0.0 && edge_water_at(land, edge, x, z) == EDGE_POND {
        return -out;
    }
    if e > 0.0 { e + out } else { e - out }
}

/// `Math.hypot(x, y)`.
fn hypot2(x: f64, y: f64) -> f64 {
    libm::hypot(x, y)
}

/// A rim of land along the edge between it and the sea is this many samples wide at most (`sea_rims`).
pub const RIM_SAMPLES: u8 = 2;
/// Where the sea behind a rim turns away from the edge (`sea_rims`): no sea `RIM_TURN` samples in within `RIM_ON` samples on (at about 20 degrees or more).
const RIM_TURN: u8 = 4;
const RIM_ON: isize = 8;
/// Past where the sea behind a rim turns away, the rim runs on while the sea is no more than this many samples in
/// (`sea_rims`): the far shore bending into the edge, to where it leaves the edge's blend (`nature.ts` `BLEND_IN`, 8 m).
const RIM_BEND: u8 = 6;

/// Where the sea's far shore meets the land's edge behind a rim of land (`carried_wet_edge_at`): for each edge sample, in
/// order round the edge (`ring_at`), over 0 where it stands on a rim of land no more than `RIM_SAMPLES` wide between the
/// edge and the sea, that runs along the edge from where the sea reaches the edge to where the sea behind it turns away
/// from the edge (no sea `RIM_TURN` samples in within `RIM_ON` samples on), and on from it while the sea is no more than
/// `RIM_BEND` in (its far shore bending into the edge): how many samples along the edge it is from where that ends, and
/// one. A generated coast leaves one where it meets the edge at a slant and then turns away: the sea runs on along the
/// edge behind it for tens of metres. Not where the strip goes on widening along the edge (a coast meeting the edge at a
/// slant and staying along it, `shoreIn`'s), nor in a corner. `None` without the sea at the edge.
pub fn sea_rims(land: &Land, sd: Option<&[f32]>) -> Option<Vec<u16>> {
    let (cols, rows) = (land.cols as usize, land.rows as usize);
    let (h, wl) = (&land.h, &land.wl);
    let sd = sd?;
    if cols < 2 * RIM_TURN as usize || rows < 2 * RIM_TURN as usize {
        return None;
    }
    let n = 2 * (cols - 1) + 2 * (rows - 1);
    // How many samples in from each edge sample the sea is (0: at the edge; 99: none within `RIM_BEND`; the corners none).
    let mut depth = vec![99u8; n];
    let sea = |i: isize, j: isize| {
        let k = j as usize * cols + i as usize;
        wl[k] == SEA_CM && wl[k] > h[k] && sd[k] > 0.0
    };
    let mut side = |i: isize, j: isize, di: isize, dj: isize| {
        for m in 0..=RIM_BEND as isize {
            if sea(i + di * m, j + dj * m) {
                depth[ring_at(cols, rows, i as usize, j as usize)] = m as u8;
                return;
            }
        }
    };
    let (ci, rj) = (cols as isize, rows as isize);
    for i in 1..ci - 1 {
        side(i, 0, 0, 1);
        side(i, rj - 1, 0, -1);
    }
    for j in 1..rj - 1 {
        side(0, j, 1, 0);
        side(ci - 1, j, -1, 0);
    }
    let mut rims = vec![0u16; n];
    let mut any = false;
    let ni = n as isize;
    let at = |p: isize| depth[p.rem_euclid(ni) as usize];
    let turns = |from: isize, step: isize| (0..RIM_ON).any(|m| at(from + step * m) > RIM_TURN);
    let rim = |v: u8| (1..=RIM_SAMPLES).contains(&v);
    for p in 0..ni {
        // (Each run of rim from its first sample.)
        if !rim(at(p)) || rim(at(p - 1)) {
            continue;
        }
        let mut q = p;
        while q - p < ni && rim(at(q + 1)) {
            q += 1;
        }
        let on = at(p - 1) == 0 && turns(q + 1, 1);
        if on || (at(q + 1) == 0 && turns(p - 1, -1)) {
            // (And on where the sea behind it turns away, while it is no more than `RIM_BEND` in: its far shore bending into
            // the edge, the land between drawn into the sea past it as within 8 m of the edge it is, `nature.ts` `BLEND_IN`.)
            let step = if on { 1 } else { -1 };
            let mut end = if on { q } else { p };
            let mut k = 0;
            while k < ni && at(end + step) > RIM_SAMPLES && at(end + step) <= RIM_BEND {
                end += step;
                k += 1;
            }
            let mut r = if on { p } else { q };
            while r != end + step {
                rims[r.rem_euclid(ni) as usize] = ((end - r).abs() + 1) as u16;
                r += step;
            }
            any = true;
        }
    }
    if any { Some(rims) } else { None }
}

/// `wet_edge_at` as the water rounded past the land's edge takes it in (`roundedWater`): the same, but past one side of
/// the edge where it stands on a rim of land with the sea's far shore behind it (`sea_rims`), carried out as the sea: as
/// far into it as the edge there is from where that far shore meets the edge (along it), and deeper further out. Carried
/// out dry, that rim ended the sea past the edge where the edge itself was wet, and the sea inside ran on along the edge
/// behind the rim to its far shore: a square step. Past it now the sea runs on to where its far shore meets the edge,
/// rounded with the rest, and the rim goes under it (`LandscapeLayout.shoreIn`). (Carried as deep as the sea behind the
/// rim is, a few metres, the land past its far shore, as far from the water as it is, outweighed it in the rounding:
/// where the far shore bent into the edge, the shore past it came 10 m short of it.)
pub fn carried_wet_edge_at(
    land: &Land,
    sd: Option<&[f32]>,
    x: f64,
    z: f64,
    edge: Option<&[u8]>,
    rims: Option<&[u16]>,
) -> f64 {
    let e = wet_edge_at(land, sd, x, z, edge);
    let (Some(_), Some(rims)) = (sd, rims) else {
        return e;
    };
    if e >= 0.0 {
        return e;
    }
    let (cols, rows) = (land.cols, land.rows);
    let (fx, fz) = (x / LAND_CELL, z / LAND_CELL);
    let past_x = fx < 0.0 || fx > cols - 1.0;
    let past_z = fz < 0.0 || fz > rows - 1.0;
    if past_x == past_z {
        return e;
    }
    let i = (cols - 1.0).min(0.0_f64.max(js::round(fx))) as usize;
    let j = (rows - 1.0).min(0.0_f64.max(js::round(fz))) as usize;
    let along = rims[ring_at(cols as usize, rows as usize, i, j)];
    if along == 0 {
        return e;
    }
    let out = if past_x {
        (if fx < 0.0 { -fx } else { fx - (cols - 1.0) }) * LAND_CELL
    } else {
        (if fz < 0.0 { -fz } else { fz - (rows - 1.0) }) * LAND_CELL
    };
    f64::from(along) * LAND_CELL + out
}

/// A water edge's values (m past the shore: above 0 in the water) on a grid (`rounded_water`): cell (i, j)'s at
/// (`x0` + i * `cell`, `z0` + j * `cell`).
#[derive(Clone, Debug, PartialEq)]
pub struct WaterGrid {
    pub x0: f64,
    pub z0: f64,
    pub cell: f64,
    pub cols: usize,
    pub rows: usize,
    pub e: Vec<f32>,
}

/// `rounded_water`'s cells (m), and how many either way each of its three box blurs takes in.
pub const ROUND_CELL: f64 = 4.0;
pub const ROUND_CELLS: f64 = 8.0;
/// How far (m) a change in the water reaches in `rounded_water`'s grid, each way.
pub const ROUND_REACH: f64 = 3.0 * ROUND_CELLS * ROUND_CELL;

/// The water edge `edge` (m past the shore, above 0 in the water) over the box `x0`..`x1` x `z0`..`z1` (m), rounded: its
/// values on a `ROUND_CELL` m grid, blurred three times by a box `ROUND_CELLS` cells either way (about a Gaussian
/// 36 m wide), so its shore keeps its straight runs and its corners come out round, and a strip of land or water much
/// narrower than that between two of the other goes. The cells whose middles `held` keeps (the land's own, inside its
/// edge) stay as they are, the rest rounded against them: where those end the rounded water meets theirs. Read with
/// `water_grid_at`.
pub fn rounded_water(
    x0: f64,
    z0: f64,
    x1: f64,
    z1: f64,
    edge: &dyn Fn(f64, f64) -> f64,
    held: Option<&dyn Fn(f64, f64) -> bool>,
) -> WaterGrid {
    let cell = ROUND_CELL;
    let cols = 1.0_f64.max(((x1 - x0) / cell).ceil() + 1.0) as usize;
    let rows = 1.0_f64.max(((z1 - z0) / cell).ceil() + 1.0) as usize;
    let mut e = vec![0f32; cols * rows];
    for j in 0..rows {
        for i in 0..cols {
            e[j * cols + i] = edge(x0 + i as f64 * cell, z0 + j as f64 * cell) as f32;
        }
    }
    // (The cells `held` keeps as they are between the blurs: the rest round off against them, and meet them where they end.)
    let mut keep: Vec<usize> = Vec::new();
    if let Some(held) = held {
        for j in 0..rows {
            for i in 0..cols {
                if held(x0 + i as f64 * cell, z0 + j as f64 * cell) {
                    keep.push(j * cols + i);
                }
            }
        }
    }
    let kept: Vec<f32> = keep.iter().map(|&k| e[k]).collect();
    let mut line = vec![0f32; cols.max(rows)];
    for _pass in 0..3 {
        for j in 0..rows {
            box_blur(&mut e, j * cols, 1, cols, &mut line);
        }
        for i in 0..cols {
            box_blur(&mut e, i, cols, rows, &mut line);
        }
        for (n, &k) in keep.iter().enumerate() {
            e[k] = kept[n];
        }
    }
    WaterGrid {
        x0,
        z0,
        cell,
        cols,
        rows,
        e,
    }
}

/// The `n` values of `v` from `at`, `step` apart, each the mean of those `ROUND_CELLS` either way of it (the ends' carried on past them).
fn box_blur(v: &mut [f32], at: usize, step: usize, n: usize, line: &mut [f32]) {
    let r = ROUND_CELLS as isize;
    for k in 0..n {
        line[k] = v[at + k * step];
    }
    let get = |k: isize| f64::from(line[k.clamp(0, n as isize - 1) as usize]);
    let mut sum = 0.0;
    for k in -r..=r {
        sum += get(k);
    }
    for k in 0..n {
        v[at + k * step] = (sum / (2 * r + 1) as f64) as f32;
        let k = k as isize;
        sum += get(k + r + 1) - get(k - r);
    }
}

/// `grid` (`rounded_water`'s) as metres from its shore (above 0 in the water): the same shore (where it crosses 0), each
/// cell as far from it as it is, measured on the grid (from the cells by the shore, where it crosses between two of them,
/// on out by two chamfer passes). The rounded water past the land's edge is carried out from the edge deeper and
/// further from the water as it goes out (`wet_edge_at`), so rounded its values rose across its shore up to 14 m a metre
/// there, and what was laid by them as metres from it (a sandy bank, the land behind it rising no steeper than 19 degrees,
/// `LandscapeLayout.bank`) stood as a wall; this is what such things are measured by.
pub fn water_metres(grid: &WaterGrid) -> WaterGrid {
    let (cols, rows, cell, e) = (grid.cols, grid.rows, grid.cell, &grid.e);
    let far = (cols + rows) as f64 * cell;
    let mut d = vec![far as f32; cols * rows];
    // (By the shore: where it crosses between a cell and the next, as far from it as it crosses.)
    for j in 0..rows {
        for i in 0..cols {
            let k = j * cols + i;
            let v = f64::from(e[k]);
            if v == 0.0 {
                d[k] = 0.0;
                continue;
            }
            let (ii, jj) = (i as isize, j as isize);
            for (a, b) in [(ii - 1, jj), (ii + 1, jj), (ii, jj - 1), (ii, jj + 1)] {
                if a < 0 || b < 0 || a >= cols as isize || b >= rows as isize {
                    continue;
                }
                let w = f64::from(e[b as usize * cols + a as usize]);
                if (v > 0.0) != (w > 0.0) {
                    d[k] = f64::from(d[k]).min((v / (v - w)) * cell) as f32;
                }
            }
        }
    }
    let diag = cell * std::f64::consts::SQRT_2;
    let (ci, ri) = (cols as isize, rows as isize);
    let mut pass = |j0: isize, j1: isize, dj: isize, i0: isize, i1: isize, di: isize| {
        let mut j = j0;
        while j != j1 {
            let mut i = i0;
            while i != i1 {
                let k = j * ci + i;
                let mut v = f64::from(d[k as usize]);
                if i - di >= 0 && i - di < ci {
                    v = v.min(f64::from(d[(k - di) as usize]) + cell);
                }
                if j - dj >= 0 && j - dj < ri {
                    let up = k - dj * ci;
                    v = v.min(f64::from(d[up as usize]) + cell);
                    if i - di >= 0 && i - di < ci {
                        v = v.min(f64::from(d[(up - di) as usize]) + diag);
                    }
                    if i + di >= 0 && i + di < ci {
                        v = v.min(f64::from(d[(up + di) as usize]) + diag);
                    }
                }
                d[k as usize] = v as f32;
                i += di;
            }
            j += dj;
        }
    };
    pass(0, ri, 1, 0, ci, 1);
    pass(ri - 1, -1, -1, ci - 1, -1, -1);
    for k in 0..d.len() {
        if e[k] < 0.0 {
            d[k] = -d[k];
        }
    }
    WaterGrid {
        e: d,
        ..grid.clone()
    }
}

/// `grid`'s value at (x, z), read between its cells (its edge's past them).
pub fn water_grid_at(grid: &WaterGrid, x: f64, z: f64) -> f64 {
    let (cols, rows, e) = (grid.cols as f64, grid.rows as f64, &grid.e);
    let gx = (cols - 1.0).min(0.0_f64.max((x - grid.x0) / grid.cell));
    let gz = (rows - 1.0).min(0.0_f64.max((z - grid.z0) / grid.cell));
    let i = gx.floor().min(0.0_f64.max(cols - 2.0));
    let j = gz.floor().min(0.0_f64.max(rows - 2.0));
    let (u, v) = (gx - i, gz - j);
    let (i1, j1) = (
        (i + 1.0).min(cols - 1.0) as usize,
        (j + 1.0).min(rows - 1.0) as usize,
    );
    let (i, j, c) = (i as usize, j as usize, grid.cols);
    let s = |k: usize| f64::from(e[k]);
    (s(j * c + i) * (1.0 - u) + s(j * c + i1) * u) * (1.0 - v)
        + (s(j1 * c + i) * (1.0 - u) + s(j1 * c + i1) * u) * v
}

/// The cover cell's value at (x, z) (`COVER`; open off the land).
pub fn cover_at(land: &Land, x: f64, z: f64) -> u8 {
    let cw = ((land.cols * LAND_CELL) / COVER_CELL).ceil();
    let cd = land.cover.len() as f64 / cw;
    let i = (x / COVER_CELL).floor();
    let j = (z / COVER_CELL).floor();
    if i < 0.0 || j < 0.0 || i >= cw || j >= cd {
        COVER.open
    } else {
        land.cover[(j * cw + i) as usize]
    }
}

/// How far (m) a pond's water reaches up its bank past where the field's ground meets it: under the ground drawn there, no gap at the shore.
const SHORE_LAP: f64 = 0.08;

/// What `pond_quads` gives.
#[derive(Clone, Debug, PartialEq)]
pub struct PondQuads {
    pub positions: Vec<f32>,
    pub normals: Vec<f32>,
    pub indices: Vec<u32>,
    pub cells: usize,
}

/// The water above the sea's level over the cells (a cell: the square between four samples) whose corner (x0, z0)
/// lies in [x0, x1) x [z0, z1) (m): for each cell with a corner under such water, the part of it where the ground
/// (between its corners) is under the water, wound up as the ground is. The water stands at each wet corner's own
/// level and slopes between them (bilinear over the cell): flat on a pond, and where a river steps down from one
/// level to the next (or into the sea, whose corners count at its level) a rapid, not a step. A dry corner takes the
/// highest level of the water beside it (its eight neighbours), the same for every cell round it, so two cells meet
/// along their shared edge and the water has no gap between them. Its shore follows the field's (each cell's part
/// cut where the ground crosses the water, a line from edge to edge), however coarse the ground is drawn round it.
/// Each point's normal is the slope of the water there (straight up on a pond). `None` where there is none; the
/// sea's is the water sheet's.
pub fn pond_quads(land: &Land, x0: f64, z0: f64, x1: f64, z1: f64) -> Option<PondQuads> {
    let (cols, rows) = (land.cols as usize, land.rows as usize);
    let (h, wl) = (&land.h, &land.wl);
    let i0 = 0.0_f64.max((x0 / LAND_CELL).ceil()) as usize;
    let j0 = 0.0_f64.max((z0 / LAND_CELL).ceil()) as usize;
    let i1 = (land.cols - 1.0).min((x1 / LAND_CELL).ceil()).max(0.0) as usize;
    let j1 = (land.rows - 1.0).min((z1 / LAND_CELL).ceil()).max(0.0) as usize;
    let mut pos: Vec<f64> = Vec::new();
    let mut nrm: Vec<f64> = Vec::new();
    let mut idx: Vec<u32> = Vec::new();
    let mut cells = 0usize;
    let wet = |k: usize| is_wet(land, k);
    let pond = |k: usize| wet(k) && !sea_at(land, k);
    // The water's level at sample `k` (cm): its own where it is wet, else the highest of its wet neighbours'.
    let level_at = |k: usize| -> i16 {
        if wet(k) {
            return wl[k];
        }
        let (i, j) = (k % cols, k / cols);
        let mut top = NONE;
        for b in j.saturating_sub(1)..=(rows - 1).min(j + 1) {
            for a in i.saturating_sub(1)..=(cols - 1).min(i + 1) {
                let n = b * cols + a;
                if wet(n) && wl[n] > top {
                    top = wl[n];
                }
            }
        }
        top
    };
    let c = LAND_CELL;
    // (A cell's corners round it, the water's level at each (m), and how far under it each stands.)
    let mut lv = [0f64; 4];
    let mut under = [0f64; 4];
    let mut ring: Vec<f64> = Vec::new();
    for j in j0..j1 {
        for i in i0..i1 {
            let k = j * cols + i;
            // Round the cell: (i, j), (i + 1, j), (i + 1, j + 1), (i, j + 1).
            let corner = [k, k + 1, k + cols + 1, k + cols];
            if !pond(corner[0]) && !pond(corner[1]) && !pond(corner[2]) && !pond(corner[3]) {
                continue;
            }
            // (A dry sample is out of the water whatever its height: the cut stays short of one lower than the level.)
            for q in 0..4 {
                let kq = corner[q];
                lv[q] = f64::from(level_at(kq)) / 100.0;
                let u = lv[q] + SHORE_LAP - f64::from(h[kq]) / 100.0;
                under[q] = if wet(kq) { u } else { u.min(-SHORE_LAP) };
            }
            // The water's slope over the cell at (u, v) of it (its rise along x and along z, m a metre).
            let slope = |u: f64, v: f64| -> (f64, f64) {
                (
                    ((lv[1] - lv[0]) * (1.0 - v) + (lv[2] - lv[3]) * v) / c,
                    ((lv[3] - lv[0]) * (1.0 - u) + (lv[2] - lv[1]) * u) / c,
                )
            };
            // The cell's wet part: its corners under the water, and where each edge crosses it.
            ring.clear();
            for q in 0..4 {
                let (cu, cv) = (
                    if q == 1 || q == 2 { 1.0 } else { 0.0 },
                    if q >= 2 { 1.0 } else { 0.0 },
                );
                let n = (q + 1) % 4;
                let (nu, nv) = (
                    if n == 1 || n == 2 { 1.0 } else { 0.0 },
                    if n >= 2 { 1.0 } else { 0.0 },
                );
                if under[q] >= 0.0 {
                    ring.extend([cu, cv, lv[q]]);
                }
                if (under[q] >= 0.0) != (under[n] >= 0.0) {
                    let t = under[q] / (under[q] - under[n]);
                    ring.extend([
                        cu + (nu - cu) * t,
                        cv + (nv - cv) * t,
                        lv[q] + (lv[n] - lv[q]) * t,
                    ]);
                }
            }
            if ring.len() < 9 {
                continue;
            }
            cells += 1;
            let first = (pos.len() / 3) as u32;
            for v in (0..ring.len()).step_by(3) {
                let (u, w) = (ring[v], ring[v + 1]);
                pos.extend([(i as f64 + u) * c, ring[v + 2], (j as f64 + w) * c]);
                let (sx, sz) = slope(u, w);
                let l = hypot3(sx, 1.0, sz);
                nrm.extend([-sx / l, 1.0 / l, -sz / l]);
            }
            // (A fan, wound as the sheet is: front up.)
            let mut v = 1;
            while v + 1 < ring.len() / 3 {
                idx.extend([first, first + v as u32, first + v as u32 + 1]);
                v += 1;
            }
        }
    }
    if cells > 0 {
        Some(PondQuads {
            positions: pos.iter().map(|&v| v as f32).collect(),
            normals: nrm.iter().map(|&v| v as f32).collect(),
            indices: idx,
            cells,
        })
    } else {
        None
    }
}

/// A point or a direction in game space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Xyz {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

/// Where a ray from `origin` along `dir` (unit length, game space) first meets the ground `height` gives: marched
/// in `step` m steps until it is below the ground, then bisected between the last two. `None` if it starts under the
/// ground, or doesn't meet it within `reach` m (or rises past `top`, the land's highest, without meeting it).
/// The TS defaults are `reach` 6000, `step` 2 and `top` `Infinity`.
pub fn march_to_ground(
    origin: Xyz,
    dir: Xyz,
    height: &dyn Fn(f64, f64) -> f64,
    reach: f64,
    step: f64,
    top: f64,
) -> Option<Xyz> {
    let below = |t: f64| origin.y + dir.y * t <= height(origin.x + dir.x * t, origin.z + dir.z * t);
    if below(0.0) {
        return None;
    }
    let mut t0 = 0.0;
    let mut t = step;
    while t <= reach + step {
        if dir.y >= 0.0 && origin.y + dir.y * t > top {
            return None;
        }
        if !below(t) {
            t0 = t;
            t += step;
            continue;
        }
        let (mut a, mut b) = (t0, t);
        for _ in 0..24 {
            let m = (a + b) / 2.0;
            if below(m) {
                b = m;
            } else {
                a = m;
            }
        }
        let (x, z) = (origin.x + dir.x * b, origin.z + dir.z * b);
        return Some(Xyz {
            x,
            y: height(x, z),
            z,
        });
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use client_worldgen::land::cover_span;
    use std::collections::HashMap;

    fn close(a: f64, x: f64, digits: i32) -> bool {
        (a - x).abs() < 0.5 * 10f64.powi(-digits)
    }

    /// A flat, dry land `n` samples a side, 2 m up.
    fn flat(n: usize) -> Land {
        Land {
            cols: n as f64,
            rows: n as f64,
            h: vec![200; n * n],
            wl: vec![NONE; n * n],
            cover: vec![0; (cover_span(n as f64) * cover_span(n as f64)) as usize],
            flow: None,
            seeded: "drawn".to_string(),
            edited: false,
        }
    }

    #[test]
    fn its_edge_inside_the_water_above_0_outside_below_carried_on_past_the_edge() {
        let mut land = flat(64);
        for j in 10..20 {
            for i in 10..20 {
                land.wl[j * 64 + i] = 300;
            }
        }
        let sd = wet_distance(&land);
        assert!(sd.is_some());
        let sd = sd.as_deref();
        assert!(wet_edge_at(&land, sd, 30.0, 30.0, None) > 0.0);
        assert!(wet_edge_at(&land, sd, 4.0, 4.0, None) < 0.0);
        assert!(close(
            wet_edge_at(&land, sd, 80.0, 30.0, None),
            -(80.0 - 38.0) + 1.0,
            0
        ));
        assert!(wet_distance(&flat(64)).is_none());
        assert_eq!(wet_edge_at(&land, None, 0.0, 0.0, None), f64::NEG_INFINITY);
    }

    #[test]
    fn water_above_the_seas_level_is_a_quad_a_cell_at_its_level_the_seas_is_left_to_the_sheet() {
        // A pond at 3 m over 4 x 3 samples 2 m up, in land 4 m up; and the sea over a strip.
        let mut land = flat(64);
        land.h.fill(400);
        for j in 10..13 {
            for i in 10..14 {
                (land.h[j * 64 + i], land.wl[j * 64 + i]) = (200, 300);
            }
        }
        for j in 40..64 {
            for i in 0..64 {
                (land.h[j * 64 + i], land.wl[j * 64 + i]) = (-100, SEA_CM);
            }
        }
        let quads = pond_quads(&land, 0.0, 0.0, 128.0, 128.0).unwrap();
        // (Every cell with a corner in it: 5 x 4.)
        assert_eq!(quads.cells, 5 * 4);
        for v in (1..quads.positions.len()).step_by(3) {
            assert_eq!(quads.positions[v], 3.0);
        }
        // Wound as the sheet (front up), and cut where the ground meets the level: halfway (and a lap up the bank)
        // between a sample under 1 m of it and one 1 m over it.
        let p = &quads.positions;
        let pf = |i: usize| f64::from(p[i]);
        for t in (0..quads.indices.len()).step_by(3) {
            let (a, b, c) = (
                quads.indices[t] as usize,
                quads.indices[t + 1] as usize,
                quads.indices[t + 2] as usize,
            );
            assert!(
                (pf(b * 3) - pf(a * 3)) * (pf(c * 3 + 2) - pf(a * 3 + 2))
                    - (pf(b * 3 + 2) - pf(a * 3 + 2)) * (pf(c * 3) - pf(a * 3))
                    > 0.0
            );
        }
        let (mut x0, mut x1) = (f64::INFINITY, f64::NEG_INFINITY);
        for v in (0..p.len()).step_by(3) {
            (x0, x1) = (x0.min(pf(v)), x1.max(pf(v)));
        }
        assert!(close(x0, 20.0 - 1.08, 5));
        assert!(close(x1, 26.0 + 1.08, 5));
        // Split between two tiles, each cell once.
        let (a, b) = (
            pond_quads(&land, 0.0, 0.0, 20.0, 128.0).unwrap(),
            pond_quads(&land, 20.0, 0.0, 128.0, 128.0).unwrap(),
        );
        assert_eq!(a.cells + b.cells, quads.cells);
        // None where only the sea is.
        assert!(pond_quads(&land, 0.0, 70.0, 128.0, 128.0).is_none());
        // A sample at the level, not under it, is dry.
        land.wl[..40 * 64].fill(NONE);
        land.wl[5] = 400;
        assert!(pond_quads(&land, 0.0, 0.0, 128.0, 70.0).is_none());
    }

    #[test]
    fn a_river_stepping_down_slopes_between_its_levels_and_its_cells_meet_with_no_gap() {
        // A channel along x over land 2 m up, its bed at 0: the water at 1.2 m west of x 60, 0.8 m east of it (a step
        // between neighbouring samples), then at the sea's level east of x 100 (the sea's own samples left to the sheet).
        let mut land = flat(64);
        land.h.fill(200);
        for j in 28..36 {
            for i in 4..60 {
                let k = j * 64 + i;
                land.h[k] = if i < 50 { 0 } else { -100 };
                land.wl[k] = if i * 2 < 60 {
                    120
                } else if i * 2 < 100 {
                    80
                } else {
                    SEA_CM
                };
            }
        }
        let quads = pond_quads(&land, 0.0, 0.0, 128.0, 128.0).unwrap();
        let (p, n, indices) = (&quads.positions, &quads.normals, &quads.indices);
        // Across the step, the water slopes from one level down to the next over the cell between them, its normal
        // leaning downstream; flat (straight up) away from it.
        let (mut rapid, mut flat_up) = (0, 0);
        for v in (0..p.len()).step_by(3) {
            let (x, y) = (f64::from(p[v]), f64::from(p[v + 1]));
            assert!(y >= f64::from(SEA_CM) / 100.0 - 1e-6);
            assert!(y <= 1.2 + 1e-6);
            // (The cells from x 58 to 60: their points at 1.2 m on the west side and down to 0.8 m on the east, leaning east.)
            if (58.0..=60.0).contains(&x) && n[v] > 0.1 {
                if x == 58.0 {
                    assert!(close(y, 1.2, 6));
                }
                if x == 60.0 && (y - 0.8).abs() < 1e-6 {
                    rapid += 1;
                }
            }
            if x < 50.0 && x > 20.0 {
                assert!(close(y, 1.2, 6));
                assert_eq!(n[v + 1], 1.0);
                flat_up += 1;
            }
        }
        assert!(rapid > 0);
        assert!(flat_up > 0);
        // No gap: every edge only one triangle has lies on the shore (the water there within a lap of the ground), never
        // out in the water between two cells (but where it meets the sea's sheet).
        let key = |a: usize| {
            format!(
                "{},{},{}",
                js::to_fixed(f64::from(p[a * 3]), 4),
                js::to_fixed(f64::from(p[a * 3 + 1]), 4),
                js::to_fixed(f64::from(p[a * 3 + 2]), 4)
            )
        };
        let mut edges: HashMap<String, u32> = HashMap::new();
        for t in (0..indices.len()).step_by(3) {
            for (a, b) in [
                (indices[t], indices[t + 1]),
                (indices[t + 1], indices[t + 2]),
                (indices[t + 2], indices[t]),
            ] {
                let mut pair = [key(a as usize), key(b as usize)];
                pair.sort();
                *edges.entry(pair.join("|")).or_insert(0) += 1;
            }
        }
        let mut open = 0;
        for (id, count) in &edges {
            if *count != 1 {
                continue;
            }
            open += 1;
            let pts: Vec<Vec<f64>> = id
                .split('|')
                .map(|s| s.split(',').map(|v| v.parse().unwrap()).collect())
                .collect();
            let (a, b) = (&pts[0], &pts[1]);
            // (Where the river meets the sea: the sheet goes on from there.)
            if a[1] == f64::from(SEA_CM) / 100.0 && b[1] == f64::from(SEA_CM) / 100.0 {
                continue;
            }
            let (mx, my, mz) = (
                (a[0] + b[0]) / 2.0,
                (a[1] + b[1]) / 2.0,
                (a[2] + b[2]) / 2.0,
            );
            let (i, j) = ((mx / LAND_CELL).floor(), (mz / LAND_CELL).floor());
            let (u, v) = (mx / LAND_CELL - i, mz / LAND_CELL - j);
            let (i, j) = (i as usize, j as usize);
            let hh = |k: usize| f64::from(land.h[k]);
            let g = ((hh(j * 64 + i) * (1.0 - u) + hh(j * 64 + i + 1) * u) * (1.0 - v)
                + (hh((j + 1) * 64 + i) * (1.0 - u) + hh((j + 1) * 64 + i + 1) * u) * v)
                / 100.0;
            assert!((my - g).abs() < 0.6);
        }
        assert!(open > 0);
    }

    #[test]
    fn each_edge_sample_knows_the_nearest_water_along_the_edge_round_the_corners() {
        let mut land = flat(64);
        let mut wet = |i: usize, j: usize, level: i16| {
            (land.h[j * 64 + i], land.wl[j * 64 + i]) = (-200, level)
        };
        // A river 5 samples wide out through the east side (x = 63), rows 20..24; the sea along the south (z = 0) from x 0 to 9.
        for j in 20..=24 {
            for i in 40..64 {
                wet(i, j, 100);
            }
        }
        for i in 0..10 {
            wet(i, 0, SEA_CM);
        }
        let edge = edge_water(&land, 8.0);
        let edge = edge.as_deref();
        // (Past the east side by its rows; 8 m along it is 4 samples.)
        let east = |j: f64| edge_water_at(&land, edge, 63.0 * LAND_CELL + 5.0, j * LAND_CELL);
        assert_eq!(
            [
                east(22.0),
                east(20.0),
                east(16.0),
                east(15.0),
                east(28.0),
                east(29.0)
            ],
            [
                EDGE_POND, EDGE_POND, EDGE_POND, EDGE_DRY, EDGE_POND, EDGE_DRY
            ]
        );
        // The sea, south of the land, and round its corner up the west side.
        assert_eq!(edge_water_at(&land, edge, 8.0, -30.0), EDGE_SEA);
        assert_eq!(edge_water_at(&land, edge, -10.0, 6.0), EDGE_SEA);
        assert_eq!(edge_water_at(&land, edge, -10.0, 20.0), EDGE_DRY);
        // Inside the land's samples: none.
        assert_eq!(edge_water_at(&land, edge, 60.0, 44.0), EDGE_DRY);
        // Past the river's end the land is dry, its sand round the end only; past the sea, the sea.
        let sd = wet_distance(&land);
        let sd = sd.as_deref();
        assert!(close(
            wet_edge_at(&land, sd, 63.0 * LAND_CELL + 4.0, 44.0, edge),
            -4.0,
            6
        ));
        assert!(wet_edge_at(&land, sd, 63.0 * LAND_CELL + 4.0, 44.0, None) > 0.0);
        assert!(wet_edge_at(&land, sd, 8.0, -30.0, edge) > 30.0);
    }

    #[test]
    fn a_straight_shore_stays_where_it_was_a_square_corner_comes_out_round_the_land_kept_where_it_is_held()
     {
        let grid = |edge: &dyn Fn(f64, f64) -> f64, held: Option<&dyn Fn(f64, f64) -> bool>| {
            rounded_water(-200.0, -200.0, 200.0, 200.0, edge, held)
        };
        // The sea east of x = 10.
        let straight = grid(&|x, _| x - 10.0, None);
        for z in [-60.0, 0.0, 60.0] {
            assert!(close(water_grid_at(&straight, 10.0, z), 0.0, 3));
            assert!(close(water_grid_at(&straight, 30.0, z), 20.0, 3));
        }
        // The sea north-east of a square corner of the land at (0, 0): from the corner along the diagonal, the shore moved
        // out into the water (the land's corner rounded off), and far along either side as it was.
        let corner = |x: f64, z: f64| {
            if x > 0.0 && z > 0.0 {
                x.min(z)
            } else {
                -libm::hypot(x.min(0.0), z.min(0.0))
            }
        };
        let round = grid(&corner, None);
        assert!(water_grid_at(&round, 0.0, 0.0) < -4.0);
        assert!(water_grid_at(&round, 6.0, 6.0) < 0.0);
        assert!(water_grid_at(&round, 20.0, 20.0) > 0.0);
        for at in [120.0, 140.0] {
            assert!(water_grid_at(&round, at, 0.0).abs() < 1.0);
            assert!(water_grid_at(&round, 0.0, at).abs() < 1.0);
        }
        // Held west of x = 0: there as it was, and the rest met there.
        let held = grid(&corner, Some(&|x, _| x <= 0.0));
        for (x, z) in [(0.0, 0.0), (-20.0, 40.0), (-4.0, -60.0)] {
            assert!(close(water_grid_at(&held, x, z), corner(x, z), 5));
        }
        // (Read between the cells: halfway, the mean.)
        assert!(close(
            water_grid_at(&straight, 12.0, 0.0),
            (water_grid_at(&straight, 8.0, 0.0) + water_grid_at(&straight, 16.0, 0.0)) / 2.0,
            5
        ));
    }

    #[test]
    fn metres_from_the_rounded_shore_whatever_its_values_rose_by_across_it() {
        // A grid of `edge` over a 400 m square round (0, 0), 4 m cells, as `rounded_water` lays one out.
        let grid = |edge: &dyn Fn(f64, f64) -> f64| {
            let (cols, rows) = (101usize, 101usize);
            let mut e = vec![0f32; cols * rows];
            for j in 0..rows {
                for i in 0..cols {
                    e[j * cols + i] = edge(-200.0 + i as f64 * 4.0, -200.0 + j as f64 * 4.0) as f32;
                }
            }
            WaterGrid {
                x0: -200.0,
                z0: -200.0,
                cell: 4.0,
                cols,
                rows,
                e,
            }
        };
        // A shore along x = 10 whose values rise 14 a metre across it (as the rounded water's did far past the edge).
        let m = water_metres(&grid(&|x, _| (x - 10.0) * 14.0));
        for z in [-80.0, 0.0, 60.0] {
            for x in [-60.0, -12.0, 0.0, 9.0, 11.0, 30.0, 90.0] {
                assert!((water_grid_at(&m, x, z) - (x - 10.0)).abs() < 0.6);
            }
        }
        // A round pond 60 m across (its values 5 a metre): metres from its shore, within the chamfer's 8 %.
        let pond = water_metres(&grid(&|x, z| (30.0 - libm::hypot(x, z)) * 5.0));
        for (x, z) in [
            (0.0, 0.0),
            (20.0, 0.0),
            (0.0, -45.0),
            (60.0, 60.0),
            (-100.0, 20.0),
        ] {
            let want = 30.0 - libm::hypot(x, z);
            assert!((water_grid_at(&pond, x, z) - want).abs() < 1.0 + want.abs() * 0.08);
        }
    }

    fn hill(x: f64, z: f64) -> f64 {
        10.0 * (-((x - 50.0).powi(2) + z.powi(2)) / 400.0).exp()
    }

    #[test]
    fn marched_and_bisected_to_where_it_crosses() {
        let origin = Xyz {
            x: 0.0,
            y: 30.0,
            z: 0.0,
        };
        let len = libm::hypot(1.0, -0.5);
        let hit = march_to_ground(
            origin,
            Xyz {
                x: 1.0 / len,
                y: -0.5 / len,
                z: 0.0,
            },
            &hill,
            6000.0,
            2.0,
            f64::INFINITY,
        )
        .unwrap();
        assert!((origin.y - 0.5 * hit.x - hill(hit.x, hit.z)).abs() < 1e-3);
        assert!(close(hit.y, hill(hit.x, hit.z), 9));
        // (The hill's near face, before its top at 50.)
        assert!(hit.x < 50.0);
    }

    #[test]
    fn none_looking_up_nor_from_under_the_ground() {
        assert!(
            march_to_ground(
                Xyz {
                    x: 0.0,
                    y: 5.0,
                    z: 0.0
                },
                Xyz {
                    x: 0.0,
                    y: 1.0,
                    z: 0.0
                },
                &hill,
                500.0,
                2.0,
                f64::INFINITY
            )
            .is_none()
        );
        assert!(
            march_to_ground(
                Xyz {
                    x: 50.0,
                    y: 5.0,
                    z: 0.0
                },
                Xyz {
                    x: 0.0,
                    y: -1.0,
                    z: 0.0
                },
                &hill,
                6000.0,
                2.0,
                f64::INFINITY
            )
            .is_none()
        );
    }

    // not ported: landBake.test.ts "the land surveyed" (all five cases) needs LandscapeLayout (nature)
    // not ported: landBake.test.ts "an island's survey" needs LandscapeLayout (nature)
    // not ported: landBake.test.ts "a river through the edge ends there ..." and "a generated land reaches the edge only with the sea ..." need LandscapeLayout and landEdit
    // not ported: landBake.test.ts "where the sea leaves the land ..." (the water past the edge rounded) needs LandscapeLayout
    // not ported: landBake.test.ts "a coast meeting the edge at a slant" needs LandscapeLayout
    // not ported: landBake.test.ts "the sea's far shore meeting the edge behind a rim of land" (all three cases) needs LandscapeLayout
    // not ported: landBake.test.ts "a sea's way out wider than a river's ..." needs LandscapeLayout
    // not ported: landBake.test.ts "a river's way out opens into a valley" (all three cases) needs LandscapeLayout
    // not ported: landBake.test.ts "a coast is no way out" needs LandscapeLayout
    // not ported: landBake.test.ts "woods on a field grow square by square" needs LandscapeLayout and CountryRoads
}
