//! The town editor's edits over the town before it is built again with them (`townGhosts.ts`, U-07D): streets as
//! ribbons (a soft fill between two bright edges; red where they may not go; a bridge stretch pale, with planks across
//! it), lots as outlines over a faint fill (new; red where one may not go; one to be removed grey, its building under a
//! dark veil), villages' boxes as dashed bands. Draped over the land `LIFT` m up, unlit and clear of the haze, into the
//! overlays' `veil` list (depth tested, blended).
//!
//! From far out a street's ghost would be under a pixel across: they are drawn no thinner on screen than `MIN_HALF_PX`
//! and `MIN_LINE_PX` at the scale given (m a CSS px where the camera looks), in steps of √2.

use super::mesh::{Mesh, rgba, shape};
use client_base::render_types::{GhostBoxTone, GhostLotTone, GhostRoadTone, TownGhosts};

/// How high over the ground the ghosts hang (m), and a road's: above the road surfaces laid on it (the TS's 0.18 with a
/// depth bias, which the overlays' veil has not).
const LIFT: f64 = 0.3;
const ROAD_LIFT: f64 = 0.8;
const STEP: f64 = 2.0;
const CELL: f64 = 4.0;
const BOX_CELL: f64 = 8.0;
const EDGE: f64 = 0.45;
const LOT_INSET: f64 = 0.35;
const LOT_LINE: f64 = 0.5;
const BOX_LINE: f64 = 1.4;
const DASH: f64 = 6.0;
const PLANK_EVERY: f64 = 3.0;
const PLANK: f64 = 0.5;
const MIN_HALF_PX: f64 = 5.0;
const MIN_LINE_PX: f64 = 1.5;
const OUTLINE_PX: f64 = 1.4;
const SCALE_FROM: f64 = 0.1;
const STOREY: f64 = 3.0;
const ROOF: f64 = 3.2;
const SLOT: u16 = shape::PLAIN | shape::NO_FOG;

/// A tone: its sRGB colour, its fill's alpha and its edge's.
struct Tone {
    rgb: [f64; 3],
    fill: f64,
    edge: f64,
}

const fn tone(r: u8, g: u8, b: u8, fill: f64, edge: f64) -> Tone {
    Tone {
        rgb: [r as f64 / 255.0, g as f64 / 255.0, b as f64 / 255.0],
        fill,
        edge,
    }
}

const NEW: Tone = tone(143, 211, 255, 0.28, 0.95);
const BAD: Tone = tone(239, 83, 80, 0.34, 1.0);
const BRIDGE: Tone = tone(242, 226, 184, 0.4, 1.0);
const GONE: Tone = tone(150, 156, 166, 0.42, 0.85);
const LAID: Tone = tone(78, 82, 88, 0.88, 0.95);
const PICK: Tone = tone(143, 211, 255, 0.0, 1.0);
const JOIN: Tone = tone(93, 187, 99, 0.3, 1.0);
const VEIL: ([f64; 3], f64) = ([24.0 / 255.0, 27.0 / 255.0, 32.0 / 255.0], 0.55);

fn road_tone(t: GhostRoadTone) -> &'static Tone {
    match t {
        GhostRoadTone::New => &NEW,
        GhostRoadTone::Bad => &BAD,
        GhostRoadTone::Bridge => &BRIDGE,
        GhostRoadTone::Laid => &LAID,
        GhostRoadTone::Pick => &PICK,
        GhostRoadTone::Join => &JOIN,
    }
}

/// The scale (m a CSS px) in steps of √2, rounded up; none under `SCALE_FROM`.
pub fn stepped(metres_per_px: f64) -> f64 {
    if metres_per_px.is_nan() || metres_per_px < SCALE_FROM {
        return 0.0;
    }
    let s = std::f64::consts::SQRT_2;
    s.powf((metres_per_px.ln() / s.ln() - 1e-9).ceil())
}

/// A polyline cut into pieces no longer than `step`; `closed`: back to its first point.
fn resample(points: &[[f64; 2]], step: f64, closed: bool) -> Vec<[f64; 2]> {
    let n = points.len();
    let mut out = Vec::new();
    if n == 0 {
        return out;
    }
    let last = if closed { n } else { n - 1 };
    for k in 0..last {
        let ([ax, az], [bx, bz]) = (points[k], points[(k + 1) % n]);
        let pieces = ((bx - ax).hypot(bz - az) / step).ceil().max(1.0) as usize;
        for i in 0..pieces {
            let f = i as f64 / pieces as f64;
            out.push([ax + (bx - ax) * f, az + (bz - az) * f]);
        }
    }
    if !closed {
        out.push(points[n - 1]);
    }
    out
}

/// Each point's way across (a unit normal, its left, mitred at a bend up to twice).
fn normals(path: &[[f64; 2]], closed: bool) -> Vec<[f64; 2]> {
    let n = path.len();
    let seg = |i: usize| {
        let (a, b) = (path[i], path[(i + 1) % n]);
        let l = (b[0] - a[0]).hypot(b[1] - a[1]);
        let l = if l > 0.0 { l } else { 1.0 };
        [-(b[1] - a[1]) / l, (b[0] - a[0]) / l]
    };
    (0..n)
        .map(|i| {
            let before = if i > 0 {
                seg(i - 1)
            } else if closed {
                seg(n - 1)
            } else {
                seg(0)
            };
            let after = if i < n - 1 || closed {
                seg(i)
            } else {
                seg(n - 2)
            };
            let (nx, nz) = (before[0] + after[0], before[1] + after[1]);
            let l = nx.hypot(nz);
            if l < 1e-6 {
                return before;
            }
            let (nx, nz) = (nx / l, nz / l);
            let k = (1.0 / (nx * after[0] + nz * after[1]).max(0.5)).min(2.0);
            [nx * k, nz * k]
        })
        .collect()
}

/// What the ghosts are draped over, and the building on a lot (its box `[x0, z0, x1, z1]` and storeys) to veil.
pub struct Drape<'a> {
    pub height: &'a dyn Fn(f64, f64) -> f64,
    pub house: &'a dyn Fn(f64, f64) -> Option<([f64; 4], f64)>,
    /// M a CSS px where the camera looks (`stepped`).
    pub scale: f64,
}

struct Writer<'a, 'b> {
    out: &'a mut Mesh,
    d: &'a Drape<'b>,
    lift: f64,
}

impl Writer<'_, '_> {
    fn least(&self, m: f64, px: f64) -> f64 {
        m.max(px * self.d.scale)
    }

    fn vertex(&mut self, x: f64, y: f64, z: f64, rgb: [f64; 3], alpha: f64) -> u32 {
        self.out
            .vertex([x, y, z], rgba(rgb, alpha), [0.0, 0.0], SLOT)
    }

    fn quad(&mut self, a: u32, b: u32, c: u32, d: u32) {
        self.out.indices.extend_from_slice(&[a, b, c, a, c, d]);
    }

    #[allow(clippy::too_many_arguments)] // (the TS's `band`)
    /// A box's edge alone, `OUTLINE_PX` thick on screen (the TS's `.ghost path`: white at 85 %, 1.4 px).
    fn outline(&mut self, [x, z, w, d]: [f64; 4]) {
        let path = resample(
            &[[x, z], [x + w, z], [x + w, z + d], [x, z + d]],
            STEP,
            true,
        );
        let line = self.least(0.0, OUTLINE_PX);
        self.band(
            &path,
            &normals(&path, true),
            (-line / 2.0, line / 2.0),
            ([1.0; 3], 0.85),
            true,
            None,
        );
    }

    fn band(
        &mut self,
        path: &[[f64; 2]],
        ns: &[[f64; 2]],
        (a, b): (f64, f64),
        (rgb, alpha): ([f64; 3], f64),
        closed: bool,
        skip: Option<&dyn Fn(usize) -> bool>,
    ) {
        let n = path.len();
        let first = self.out.vertices.len() as u32;
        for i in 0..n {
            let ([x, z], [nx, nz]) = (path[i], ns[i]);
            for off in [a, b] {
                let (px, pz) = (x + nx * off, z + nz * off);
                let y = (self.d.height)(px, pz) + self.lift;
                self.vertex(px, y, pz, rgb, alpha);
            }
        }
        let pieces = if closed { n } else { n.saturating_sub(1) };
        for i in 0..pieces {
            if skip.is_some_and(|s| s(i)) {
                continue;
            }
            let j = ((i + 1) % n) as u32;
            let i = i as u32;
            self.quad(
                first + i * 2,
                first + j * 2,
                first + j * 2 + 1,
                first + i * 2 + 1,
            );
        }
    }

    fn fill(&mut self, [x, z, w, d]: [f64; 4], cell: f64, rgb: [f64; 3], alpha: f64) {
        if alpha <= 0.0 {
            return;
        }
        let nx = (w / cell).ceil().max(1.0) as u32;
        let nz = (d / cell).ceil().max(1.0) as u32;
        let first = self.out.vertices.len() as u32;
        for j in 0..=nz {
            for i in 0..=nx {
                let (px, pz) = (
                    x + w * f64::from(i) / f64::from(nx),
                    z + d * f64::from(j) / f64::from(nz),
                );
                let y = (self.d.height)(px, pz) + self.lift;
                self.vertex(px, y, pz, rgb, alpha);
            }
        }
        for j in 0..nz {
            for i in 0..nx {
                let a = first + j * (nx + 1) + i;
                self.quad(a, a + 1, a + nx + 2, a + nx + 1);
            }
        }
    }

    fn road(&mut self, points: &[[f64; 2]], width: f64, t: &Tone, bridge: bool) {
        if points.len() < 2 {
            return;
        }
        let path = resample(points, STEP, false);
        let ns = normals(&path, false);
        let half = self.least(width / 2.0, MIN_HALF_PX);
        let edge = self.least(EDGE, MIN_LINE_PX).min(half / 2.0);
        if t.fill > 0.0 {
            self.band(
                &path,
                &ns,
                (-half + edge, half - edge),
                (t.rgb, t.fill),
                false,
                None,
            );
        }
        self.band(
            &path,
            &ns,
            (-half, -half + edge),
            (t.rgb, t.edge),
            false,
            None,
        );
        self.band(
            &path,
            &ns,
            (half - edge, half),
            (t.rgb, t.edge),
            false,
            None,
        );
        if !bridge {
            return;
        }
        // (Planks across the deck, one every `PLANK_EVERY` m along it.)
        let (mut along, mut next) = (0.0, PLANK_EVERY / 2.0);
        for w in path.windows(2) {
            let ([ax, az], [bx, bz]) = (w[0], w[1]);
            let l = (bx - ax).hypot(bz - az);
            while l > 0.0 && next <= along + l {
                let f = (next - along) / l;
                let (x, z) = (ax + (bx - ax) * f, az + (bz - az) * f);
                let (ux, uz) = ((bx - ax) / l, (bz - az) / l);
                let (nx, nz) = (-uz, ux);
                let c = [
                    (-PLANK / 2.0, -half + edge),
                    (PLANK / 2.0, -half + edge),
                    (PLANK / 2.0, half - edge),
                    (-PLANK / 2.0, half - edge),
                ]
                .map(|(u, v)| {
                    let (px, pz) = (x + ux * u + nx * v, z + uz * u + nz * v);
                    let y = (self.d.height)(px, pz) + self.lift;
                    self.vertex(px, y, pz, t.rgb, t.edge * 0.8)
                });
                self.quad(c[0], c[1], c[2], c[3]);
                next += PLANK_EVERY;
            }
            along += l;
        }
    }

    fn lot(&mut self, r: [f64; 4], t: &Tone) {
        self.fill(r, CELL, t.rgb, t.fill);
        let [x, z, w, d] = r;
        let (x0, z0, x1, z1) = (
            x + LOT_INSET,
            z + LOT_INSET,
            x + w - LOT_INSET,
            z + d - LOT_INSET,
        );
        if x1 <= x0 || z1 <= z0 {
            return;
        }
        let path = resample(&[[x0, z0], [x1, z0], [x1, z1], [x0, z1]], STEP, true);
        let line = self.least(LOT_LINE, MIN_LINE_PX);
        self.band(
            &path,
            &normals(&path, true),
            (-line / 2.0, line / 2.0),
            (t.rgb, t.edge),
            true,
            None,
        );
    }

    fn boxed(&mut self, r: [f64; 4], t: &Tone) {
        self.fill(r, BOX_CELL, t.rgb, t.fill * 0.4);
        let [x, z, w, d] = r;
        let path = resample(
            &[[x, z], [x + w, z], [x + w, z + d], [x, z + d]],
            STEP,
            true,
        );
        let mut at = vec![0.0];
        for i in 1..path.len() {
            at.push(at[i - 1] + (path[i][0] - path[i - 1][0]).hypot(path[i][1] - path[i - 1][1]));
        }
        let gap = |i: usize| (at[i] / DASH).floor() as i64 % 2 == 1;
        let line = self.least(BOX_LINE, MIN_LINE_PX);
        self.band(
            &path,
            &normals(&path, true),
            (-line / 2.0, line / 2.0),
            (t.rgb, t.edge),
            true,
            Some(&gap),
        );
    }

    fn veil(&mut self, [x, z, w, d]: [f64; 4]) {
        let Some(([x0, z0, x1, z1], storeys)) = (self.d.house)(x + w / 2.0, z + d / 2.0) else {
            return;
        };
        let top = storeys.max(1.0) * STOREY + ROOF;
        let m = 0.3;
        let (a0, b0, a1, b1) = (x0 - m, z0 - m, x1 + m, z1 + m);
        let h = self.d.height;
        let y0 = h(a0, b0).min(h(a1, b0)).min(h(a1, b1)).min(h(a0, b1)) - 0.2;
        let y1 = h((a0 + a1) / 2.0, (b0 + b1) / 2.0) + top + m;
        let (rgb, alpha) = VEIL;
        for (ax, az, bx, bz) in [
            (a0, b0, a1, b0),
            (a1, b0, a1, b1),
            (a1, b1, a0, b1),
            (a0, b1, a0, b0),
        ] {
            let q = [(ax, y0, az), (bx, y0, bz), (bx, y1, bz), (ax, y1, az)]
                .map(|(x, y, z)| self.vertex(x, y, z, rgb, alpha));
            self.quad(q[0], q[1], q[2], q[3]);
        }
        let q = [(a0, b0), (a1, b0), (a1, b1), (a0, b1)]
            .map(|(x, z)| self.vertex(x, y1, z, rgb, alpha));
        self.quad(q[0], q[1], q[2], q[3]);
    }
}

/// `ghosts` written into `out` (the overlays' veil list), draped as `d` says.
pub fn town_ghosts(out: &mut Mesh, ghosts: &TownGhosts, d: &Drape) {
    let mut w = Writer { out, d, lift: LIFT };
    for b in &ghosts.boxes {
        let r = [b.x, b.z, b.w, b.d];
        match b.tone {
            GhostBoxTone::New => w.boxed(r, &NEW),
            GhostBoxTone::Bad => w.boxed(r, &BAD),
            GhostBoxTone::Outline => w.outline(r),
        }
    }
    for l in &ghosts.lots {
        let r = [l.x, l.z, l.w, l.d];
        match l.tone {
            GhostLotTone::New => w.lot(r, &NEW),
            GhostLotTone::Bad => w.lot(r, &BAD),
            GhostLotTone::Gone => {
                w.lot(r, &GONE);
                w.veil(r);
            }
        }
    }
    w.lift = ROAD_LIFT;
    for r in &ghosts.roads {
        w.road(
            &r.points,
            r.width,
            road_tone(r.tone),
            r.tone == GhostRoadTone::Bridge,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use client_base::render_types::{GhostLot, GhostRoad};

    #[test]
    fn a_street_and_a_lot_make_bands_draped_over_the_land() {
        let g = TownGhosts {
            roads: vec![GhostRoad {
                points: vec![[0.0, 0.0], [10.0, 0.0]],
                width: 7.0,
                tone: GhostRoadTone::Bridge,
            }],
            lots: vec![GhostLot {
                x: 0.0,
                z: 10.0,
                w: 8.0,
                d: 8.0,
                tone: GhostLotTone::Gone,
            }],
            boxes: vec![],
        };
        let mut m = Mesh::default();
        let d = Drape {
            height: &|x, _| x * 0.1,
            house: &|_, _| Some(([1.0, 11.0, 7.0, 17.0], 2.0)),
            scale: stepped(0.05),
        };
        town_ghosts(&mut m, &g, &d);
        assert!(!m.indices.is_empty() && m.indices.len() % 3 == 0);
        assert!(m.indices.iter().all(|i| (*i as usize) < m.vertices.len()));
        // (Draped: a vertex at x = 10 is 1 m higher than one at x = 0, both `LIFT` over the land.)
        let at = |x: f32| {
            m.vertices
                .iter()
                .find(|v| (v.position[0] - x).abs() < 1e-4 && v.position[2] < 5.0)
                .map(|v| v.position[1])
        };
        assert!((at(10.0).unwrap() - at(0.0).unwrap() - 1.0).abs() < 1e-4);
        assert_eq!(stepped(1.0), 1.0);
        assert!((stepped(1.2) - 2f64.sqrt()).abs() < 1e-9);
        assert_eq!(stepped(0.01), 0.0);
    }

    #[test]
    fn an_outlined_box_is_its_white_edge_alone() {
        let g = TownGhosts {
            roads: vec![],
            lots: vec![],
            boxes: vec![client_base::render_types::GhostBox {
                x: 0.0,
                z: 0.0,
                w: 200.0,
                d: 100.0,
                tone: GhostBoxTone::Outline,
            }],
        };
        let mut m = Mesh::default();
        let d = Drape {
            height: &|_, _| 0.0,
            house: &|_, _| None,
            scale: stepped(2.0),
        };
        town_ghosts(&mut m, &g, &d);
        assert!(!m.indices.is_empty());
        // (No fill inside; every vertex on the edge, white at 85 %, as wide as 1.4 px at 2 m a px.)
        for v in &m.vertices {
            let [x, _, z] = v.position.map(f64::from);
            let edge = x
                .abs()
                .min((x - 200.0).abs())
                .min(z.abs())
                .min((z - 100.0).abs());
            assert!(edge <= 1.4 + 1e-3, "{x} {z}");
            assert_eq!(v.colour, rgba([1.0; 3], 0.85));
        }
    }
}
