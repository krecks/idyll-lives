//! Chunks, hashes and grids: a port of web/src/render/shared/chunks.ts (W0-024).
//!
//! The renderer's stream chunks: the town cut into 64 m squares in town coordinates, chunk (cx, cz) covering x in
//! [cx·64, cx·64 + 64) and z in [cz·64, cz·64 + 64) on the ground storey. Engine-neutral: ids, rectangles and a small
//! grid index of rectangles (`RectGrid`). Chunk ids are `f64` as in JS.

use crate::js;
use crate::pmath;
use std::collections::HashMap;

/// Side of a stream chunk (m).
pub const CHUNK: f64 = 64.0;
/// Side of a far-LOD superchunk, the street's draw group (m).
pub const SUPERCHUNK: f64 = 128.0;

/// Offset that keeps chunk coordinates of things a little outside the town (roads running out of it) positive in an id.
const BIAS: f64 = 4096.0;
const SPAN: f64 = 8192.0;

/// The FNV-1a 32-bit offset basis, the default start of `hash_string` and `hash_numbers`.
pub const FNV_OFFSET: u32 = 0x811c_9dc5;

/// The id of chunk (cx, cz): one number, stable, for maps and sets.
pub fn chunk_id(cx: f64, cz: f64) -> f64 {
    (cx + BIAS) * SPAN + (cz + BIAS)
}

/// Chunk (cx, cz) of an id.
pub fn chunk_coords(id: f64) -> (f64, f64) {
    ((id / SPAN).floor() - BIAS, (id % SPAN) - BIAS)
}

/// The chunk a ground point (m) is in.
pub fn chunk_at(x: f64, z: f64) -> f64 {
    chunk_id((x / CHUNK).floor(), (z / CHUNK).floor())
}

/// The draw group (superchunk) a chunk belongs to, as a chunk id of its own grid.
pub fn group_of(id: f64) -> f64 {
    let (cx, cz) = chunk_coords(id);
    let k = SUPERCHUNK / CHUNK;
    chunk_id((cx / k).floor(), (cz / k).floor())
}

/// `Math.max` of three numbers (NaN if any is NaN).
fn max3(a: f64, b: f64, c: f64) -> f64 {
    if a.is_nan() || b.is_nan() || c.is_nan() {
        return f64::NAN;
    }
    a.max(b).max(c)
}

/// How far (m) a ground point (`x`, `z`) is from the rectangle from (`x0`, `z0`), `w` by `d` m (0 on it).
pub fn distance_to_rect(x: f64, z: f64, x0: f64, z0: f64, w: f64, d: f64) -> f64 {
    pmath::hypot(
        max3(x0 - x, 0.0, x - (x0 + w)),
        max3(z0 - z, 0.0, z - (z0 + d)),
    )
}

/// A ground point last looked from (the camera's target), so a still camera costs nothing: `moved` once it has gone `by` m or more along x or z.
#[derive(Debug, Clone, Copy)]
pub struct LookedFrom {
    x: f64,
    z: f64,
}

impl Default for LookedFrom {
    fn default() -> Self {
        Self::new()
    }
}

impl LookedFrom {
    pub fn new() -> Self {
        LookedFrom {
            x: f64::NAN,
            z: f64::NAN,
        }
    }

    /// Whether (`x`, `z`) is `by` m or more from the point last looked from along x or z (always, after `forget`): then it is looked from.
    pub fn moved(&mut self, x: f64, z: f64, by: f64) -> bool {
        if (x - self.x).abs() < by && (z - self.z).abs() < by {
            return false;
        }
        self.x = x;
        self.z = z;
        true
    }

    /// Looked from afresh next time (what is drawn changed).
    pub fn forget(&mut self) {
        self.x = f64::NAN;
    }
}

/// A rectangle on the ground (m): from (`x`, `z`), `w` along x and `d` along z.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub z: f64,
    pub w: f64,
    pub d: f64,
}

/// A chunk's rectangle (m).
pub fn chunk_rect(id: f64) -> Rect {
    let (cx, cz) = chunk_coords(id);
    Rect {
        x: cx * CHUNK,
        z: cz * CHUNK,
        w: CHUNK,
        d: CHUNK,
    }
}

/// The ids of the chunks a rectangle (m) touches.
pub fn chunks_in(x0: f64, z0: f64, x1: f64, z1: f64) -> Vec<f64> {
    let mut out = Vec::new();
    let mut cx = (x0 / CHUNK).floor();
    while cx <= (x1 / CHUNK).floor() {
        let mut cz = (z0 / CHUNK).floor();
        while cz <= (z1 / CHUNK).floor() {
            out.push(chunk_id(cx, cz));
            cz += 1.0;
        }
        cx += 1.0;
    }
    out
}

/// 32-bit FNV-1a over a string (its UTF-16 code units), for chunk keys. Start from `FNV_OFFSET` for the default.
pub fn hash_string(s: &str, h: u32) -> u32 {
    let mut h = h;
    for c in s.encode_utf16() {
        h = (h ^ c as u32).wrapping_mul(16777619);
    }
    h
}

/// 32-bit FNV-1a over numbers (rounded to millimetres), for what a chunk drew. Start from `FNV_OFFSET` for the default.
pub fn hash_numbers(values: &[f64], h: u32) -> u32 {
    let mut h = h;
    for &v in values {
        h = (h ^ js::to_uint32(js::round(v * 1000.0))).wrapping_mul(16777619);
    }
    h
}

/// An item with a ground rectangle, for `RectGrid`.
pub trait HasRect {
    fn rect(&self) -> Rect;
}

impl HasRect for Rect {
    fn rect(&self) -> Rect {
        *self
    }
}

/// Rectangles found by where they are: each in the cells of `cell` m it touches. `near` lists those
/// that may overlap a query rectangle (with a margin), each once.
pub struct RectGrid<T: HasRect> {
    cell: f64,
    items: Vec<T>,
    cells: HashMap<i64, Vec<usize>>,
    stamp: u32,
    seen: Vec<u32>,
}

impl<T: HasRect> RectGrid<T> {
    /// A grid of `cell` m cells (the TS default is 4).
    pub fn new(cell: f64) -> Self {
        RectGrid {
            cell,
            items: Vec::new(),
            cells: HashMap::new(),
            stamp: 0,
            seen: Vec::new(),
        }
    }

    fn key(cx: f64, cz: f64) -> i64 {
        ((cx + BIAS * 16.0) * SPAN * 16.0 + (cz + BIAS * 16.0)) as i64
    }

    pub fn add(&mut self, item: T) {
        let r = item.rect();
        let c = self.cell;
        let idx = self.items.len();
        let mut cx = (r.x / c).floor();
        while cx <= ((r.x + r.w) / c).floor() {
            let mut cz = (r.z / c).floor();
            while cz <= ((r.z + r.d) / c).floor() {
                self.cells.entry(Self::key(cx, cz)).or_default().push(idx);
                cz += 1.0;
            }
            cx += 1.0;
        }
        self.items.push(item);
        self.seen.push(0);
    }

    /// The items in the cells round rectangle `r` grown by `m`, each once.
    pub fn near(&mut self, r: &Rect, m: f64) -> Vec<&T> {
        let c = self.cell;
        let mut found: Vec<usize> = Vec::new();
        self.stamp += 1;
        let stamp = self.stamp;
        let mut cx = ((r.x - m) / c).floor();
        while cx <= ((r.x + r.w + m) / c).floor() {
            let mut cz = ((r.z - m) / c).floor();
            while cz <= ((r.z + r.d + m) / c).floor() {
                if let Some(list) = self.cells.get(&Self::key(cx, cz)) {
                    for &i in list {
                        if self.seen[i] == stamp {
                            continue;
                        }
                        self.seen[i] = stamp;
                        found.push(i);
                    }
                }
                cz += 1.0;
            }
            cx += 1.0;
        }
        found.into_iter().map(|i| &self.items[i]).collect()
    }
}

// not ported: roam.test.ts "chunks come in round the camera and go only past the hysteresis", "a preset's share of the
// stream radius streams fewer chunks", and the other roam cases: they test `Roam` (focus.ts, W0-065), chunks only as ids.

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_round_trip() {
        let id = chunk_at(500.0, -70.0);
        assert_eq!(chunk_coords(id), (7.0, -2.0));
        assert_eq!(chunk_id(7.0, -2.0), id);
        assert_eq!(group_of(id), chunk_id(3.0, -1.0));
        assert_eq!(
            chunk_rect(id),
            Rect {
                x: 448.0,
                z: -128.0,
                w: 64.0,
                d: 64.0
            }
        );
        assert_eq!(chunks_in(0.0, 0.0, 64.0, 10.0).len(), 2);
    }

    #[test]
    fn hashes_and_distance() {
        assert_eq!(hash_string("a", FNV_OFFSET), 0xe40c292c);
        assert_eq!(hash_string("", FNV_OFFSET), FNV_OFFSET);
        assert_eq!(
            hash_numbers(&[1.0], FNV_OFFSET),
            (FNV_OFFSET ^ 1000).wrapping_mul(16777619)
        );
        assert_eq!(distance_to_rect(0.0, 0.0, 3.0, 4.0, 1.0, 1.0), 5.0);
        assert_eq!(distance_to_rect(3.5, 4.5, 3.0, 4.0, 1.0, 1.0), 0.0);
    }

    #[test]
    fn looked_from_and_grid() {
        let mut l = LookedFrom::new();
        assert!(l.moved(0.0, 0.0, 1.0));
        assert!(!l.moved(0.5, 0.5, 1.0));
        l.forget();
        assert!(l.moved(0.5, 0.5, 1.0));
        let mut g = RectGrid::new(4.0);
        g.add(Rect {
            x: 0.0,
            z: 0.0,
            w: 10.0,
            d: 10.0,
        });
        g.add(Rect {
            x: 100.0,
            z: 100.0,
            w: 1.0,
            d: 1.0,
        });
        assert_eq!(
            g.near(
                &Rect {
                    x: 1.0,
                    z: 1.0,
                    w: 1.0,
                    d: 1.0
                },
                0.0
            )
            .len(),
            1
        );
        assert_eq!(
            g.near(
                &Rect {
                    x: 0.0,
                    z: 0.0,
                    w: 200.0,
                    d: 200.0
                },
                0.0
            )
            .len(),
            2
        );
    }
}
