//! The garden fences, hedges and farm field fences a town puts up, on the grid: a port of web/src/game/gardenFences.ts
//! (`townFences` and its `joinPockets` by S-06, moved here from client-scene's street by G-05, which added
//! `fenceRuns`). The street draws them for a town from before real fences (client-scene `shown_fences`).

use crate::garage::Rect;
use client_base::protocol_build::Axis;
use client_base::{js, noise};
use std::collections::{HashMap, HashSet};

/// A number 0..1 from a spot and a salt (`render/shared/cars.ts` `hash`, client-scene `cars::hash`): the spot to 0.1 m.
pub fn hash(x: f64, z: f64, salt: f64) -> f64 {
    noise::hash(js::round(x * 10.0), js::round(z * 10.0), salt)
}

/// A fence or gate on a grid edge, as the town puts it up (style: a `fenceStyles` id).
#[derive(Clone, Debug, PartialEq)]
pub struct TownFence {
    pub axis: Axis,
    pub x: f64,
    pub z: f64,
    pub gate: bool,
    pub style: &'static str,
}

/// A plot as the fences see it (town tiles).
#[derive(Clone, Debug)]
pub struct FencePlot {
    pub rect: Rect,
    /// 0 north, 1 west, 2 south, 3 east.
    pub facing: f64,
    pub house: Option<[f64; 4]>,
    pub home: bool,
    pub drive: Option<Rect>,
    pub garage: Option<Rect>,
    pub fenced: bool,
}

/// A thing standing on the ground or a garage, and whether residents use it.
#[derive(Clone, Copy, Debug)]
pub struct Blocker {
    pub r: Rect,
    pub use_: bool,
}

pub struct FenceInput<'a> {
    pub plots: Vec<FencePlot>,
    pub fields: Vec<Rect>,
    /// Ground-storey wall edges and the edges in front of things: no fence goes on one (`edge_key`).
    pub walls: HashSet<(u8, i64, i64)>,
    pub blockers: Vec<Blocker>,
    pub paths: Vec<Rect>,
    pub on_road: Option<&'a dyn Fn(f64, f64) -> bool>,
}

const NARROW_GAP: f64 = 3.0;
const BESIDE_DRIVE: f64 = 1.5;
const DOOR_ROOM: f64 = 1.0;
pub const PICKET: &str = "picket";
pub const HEDGE: &str = "hedge";
pub const RAIL: &str = "rails";

/// An edge's key (`axis:x:z`).
pub fn edge_key(axis: Axis, x: f64, z: f64) -> (u8, i64, i64) {
    (
        if axis == Axis::H { 0 } else { 1 },
        (x * 1000.0).round() as i64,
        (z * 1000.0).round() as i64,
    )
}

fn local_rect(turned: bool, r: Rect) -> Rect {
    if turned {
        Rect {
            x: r.z,
            z: -(r.x + r.w),
            w: r.d,
            d: r.w,
        }
    } else {
        r
    }
}
fn town_point(turned: bool, x: f64, z: f64) -> (f64, f64) {
    if turned { (-z, x) } else { (x, z) }
}
fn overlaps(a: &Rect, b: &Rect, m: f64) -> bool {
    a.x - m < b.x + b.w && a.x + a.w + m > b.x && a.z - m < b.z + b.d && a.z + a.d + m > b.z
}
fn cell(v: f64) -> i64 {
    (v / 4.0).floor() as i64
}

struct Laid {
    i: usize,
    plot: Rect,
    turned: bool,
    front: f64,
    edge: f64,
    house: Option<[f64; 4]>,
    drive: Option<Rect>,
    garage: Option<Rect>,
    style: Option<&'static str>,
}

/// The fences in the order they were put up, edges taken away in place (a JS `Map`).
#[derive(Default)]
struct Out {
    list: Vec<Option<TownFence>>,
    at: HashMap<(u8, i64, i64), usize>,
}
impl Out {
    fn has(&self, k: &(u8, i64, i64)) -> bool {
        self.at.contains_key(k)
    }
    fn set(&mut self, f: TownFence) {
        let k = edge_key(f.axis, f.x, f.z);
        match self.at.get(&k) {
            Some(&i) => self.list[i] = Some(f),
            None => {
                self.at.insert(k, self.list.len());
                self.list.push(Some(f));
            }
        }
    }
    fn delete(&mut self, k: &(u8, i64, i64)) {
        if let Some(i) = self.at.remove(k) {
            self.list[i] = None;
        }
    }
    fn values(&self) -> impl Iterator<Item = &TownFence> {
        self.list.iter().flatten()
    }
}

/// Every fence and gate the town puts up (see the TS's rules).
pub fn town_fences(input: &FenceInput) -> Vec<TownFence> {
    let mut out = Out::default();
    let mut cells: HashMap<(i64, i64), Vec<Blocker>> = HashMap::new();
    for b in &input.blockers {
        for cx in cell(b.r.x)..=cell(b.r.x + b.r.w) {
            for cz in cell(b.r.z)..=cell(b.r.z + b.r.d) {
                cells.entry((cx, cz)).or_default().push(*b);
            }
        }
    }
    let file = |into: &mut HashMap<(i64, i64), Vec<Rect>>, r: &Rect, m: f64| {
        for cx in cell(r.x - m)..=cell(r.x + r.w + m) {
            for cz in cell(r.z - m)..=cell(r.z + r.d + m) {
                into.entry((cx, cz)).or_default().push(*r);
            }
        }
    };
    let mut path_cells = HashMap::new();
    for r in &input.paths {
        file(&mut path_cells, r, 0.0);
    }
    let mut drive_cells = HashMap::new();
    for p in &input.plots {
        if let Some(d) = &p.drive {
            file(&mut drive_cells, d, DOOR_ROOM + 1.0);
        }
    }
    let blocked_near = |r: &Rect, axis: Axis| {
        let across = |b: &Rect| {
            if axis == Axis::H {
                b.z < r.z + 0.05 && b.z + b.d > r.z + r.d - 0.05
            } else {
                b.x < r.x + 0.05 && b.x + b.w > r.x + r.w - 0.05
            }
        };
        for cx in cell(r.x)..=cell(r.x + r.w) {
            for cz in cell(r.z)..=cell(r.z + r.d) {
                if cells.get(&(cx, cz)).is_some_and(|l| {
                    l.iter()
                        .any(|b| overlaps(r, &b.r, 0.0) && (b.use_ || across(&b.r)))
                }) {
                    return true;
                }
            }
        }
        false
    };
    let beside_drive = |axis: Axis, x: f64, z: f64| {
        drive_cells
            .get(&(cell(x), cell(z)))
            .is_some_and(|l: &Vec<Rect>| {
                l.iter().any(|r| {
                    if axis == Axis::V {
                        return r.d >= r.w
                            && z < r.z + r.d
                            && z + 1.0 > r.z
                            && (if x <= r.x { r.x - x } else { x - (r.x + r.w) }) <= DOOR_ROOM;
                    }
                    r.w > r.d
                        && x < r.x + r.w
                        && x + 1.0 > r.x
                        && (if z <= r.z { r.z - z } else { z - (r.z + r.d) }) <= DOOR_ROOM
                })
            })
    };
    let allowed = |out: &Out, axis: Axis, x: f64, z: f64| {
        let key = edge_key(axis, x, z);
        if out.has(&key) || input.walls.contains(&key) {
            return false;
        }
        let thin = if axis == Axis::H {
            Rect {
                x: x + 0.05,
                z: z - 0.1,
                w: 0.9,
                d: 0.2,
            }
        } else {
            Rect {
                x: x - 0.1,
                z: z + 0.05,
                w: 0.2,
                d: 0.9,
            }
        };
        if blocked_near(&thin, axis) {
            return false;
        }
        let across = |r: &Rect| {
            if axis == Axis::H {
                r.x < x + 1.0 && r.x + r.w > x && r.z < z - 0.01 && r.z + r.d > z + 0.01
            } else {
                r.z < z + 1.0 && r.z + r.d > z && r.x < x - 0.01 && r.x + r.w > x + 0.01
            }
        };
        let (x1, z1) = if axis == Axis::H {
            (x + 1.0, z)
        } else {
            (x, z + 1.0)
        };
        for cx in cell(x)..=cell(x1) {
            for cz in cell(z)..=cell(z1) {
                if path_cells
                    .get(&(cx, cz))
                    .is_some_and(|l: &Vec<Rect>| l.iter().any(across))
                {
                    return false;
                }
            }
        }
        !beside_drive(axis, x, z)
    };
    let put = |out: &mut Out, axis: Axis, x: f64, z: f64, style: &'static str, gate: bool| {
        if !allowed(out, axis, x, z) {
            return false;
        }
        out.set(TownFence {
            axis,
            x,
            z,
            gate,
            style,
        });
        true
    };
    let edges_of = |ax: f64, az: f64, bx: f64, bz: f64| -> Vec<(Axis, f64, f64)> {
        let [ax, az, bx, bz] = [ax, az, bx, bz].map(client_base::js::round);
        let mut e = Vec::new();
        if az == bz {
            let mut x = f64::min(ax, bx);
            while x < f64::max(ax, bx) {
                e.push((Axis::H, x, az));
                x += 1.0;
            }
        } else if ax == bx {
            let mut z = f64::min(az, bz);
            while z < f64::max(az, bz) {
                e.push((Axis::V, ax, z));
                z += 1.0;
            }
        }
        e
    };
    let line = |out: &mut Out, a: (f64, f64), b: (f64, f64), style: &'static str| {
        for (axis, x, z) in edges_of(a.0, a.1, b.0, b.1) {
            put(out, axis, x, z, style, false);
        }
    };
    let stands_on = |x: f64, z: f64| {
        let tile = Rect {
            x: x + 0.05,
            z: z + 0.05,
            w: 0.9,
            d: 0.9,
        };
        cells
            .get(&(cell(x), cell(z)))
            .is_some_and(|l| l.iter().any(|b| overlaps(&tile, &b.r, 0.0)))
    };
    let passable = |(axis, x, z): (Axis, f64, f64)| {
        !stands_on(x, z)
            && if axis == Axis::H {
                !stands_on(x, z - 1.0)
            } else {
                !stands_on(x - 1.0, z)
            }
    };
    let gated = |out: &mut Out, a: (f64, f64), b: (f64, f64), style: &'static str| {
        let edges: Vec<_> = edges_of(a.0, a.1, b.0, b.1)
            .into_iter()
            .filter(|&(axis, x, z)| allowed(out, axis, x, z))
            .collect();
        if edges.is_empty() {
            return;
        }
        let mid = (edges.len() as i64 - 1) / 2;
        let mut g = mid;
        for k in 0..(edges.len() as i64 * 2) {
            let i = mid + (if k % 2 != 0 { -1 } else { 1 }) * ((k + 1) / 2);
            if i >= 0 && (i as usize) < edges.len() && passable(edges[i as usize]) {
                g = i;
                break;
            }
        }
        for (i, &(axis, x, z)) in edges.iter().enumerate() {
            put(out, axis, x, z, style, i as i64 == g);
        }
    };

    let fields = &input.fields;
    let plots = &input.plots;
    let fenced = |p: &FencePlot| p.home && p.house.is_some();
    let mut grown: Vec<Rect> = plots.iter().map(|p| p.rect).collect();
    for a in 0..plots.len() {
        if !fenced(&plots[a]) {
            continue;
        }
        for b in 0..plots.len() {
            if b == a || !fenced(&plots[b]) {
                continue;
            }
            let r = grown[a];
            let q = plots[b].rect;
            let along =
                |lo: f64, hi: f64, lo2: f64, hi2: f64| f64::min(hi, hi2) - f64::max(lo, lo2);
            let gap_x = q.x - (r.x + r.w);
            let gap_z = q.z - (r.z + r.d);
            let clear = |x0: f64, z0: f64, x1: f64, z1: f64| {
                let Some(on_road) = input.on_road else {
                    return true;
                };
                let mut z = z0.floor();
                while z < z1 {
                    let mut x = x0.floor();
                    while x < x1 {
                        if on_road(x + 0.5, z + 0.5) {
                            return false;
                        }
                        x += 1.0;
                    }
                    z += 1.0;
                }
                true
            };
            let free =
                |g: &Rect| (0..plots.len()).all(|o| o == a || !overlaps(g, &grown[o], -0.01));
            if gap_x > 0.01
                && gap_x <= NARROW_GAP
                && along(r.z, r.z + r.d, q.z, q.z + q.d) > 3.0
                && clear(
                    r.x + r.w,
                    f64::max(r.z, q.z),
                    q.x,
                    f64::min(r.z + r.d, q.z + q.d),
                )
                && free(&Rect { w: q.x - r.x, ..r })
            {
                grown[a].w = q.x - r.x;
            } else if gap_z > 0.01
                && gap_z <= NARROW_GAP
                && along(r.x, r.x + r.w, q.x, q.x + q.w) > 3.0
                && clear(
                    f64::max(r.x, q.x),
                    r.z + r.d,
                    f64::min(r.x + r.w, q.x + q.w),
                    q.z,
                )
                && free(&Rect { d: q.z - r.z, ..r })
            {
                grown[a].d = q.z - r.z;
            }
        }
    }
    let laid: Vec<Laid> = plots
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let turned = p.facing % 2.0 == 1.0;
            let own = local_rect(turned, p.rect);
            let plot = local_rect(turned, grown[i]);
            let front = if p.facing == 2.0 || p.facing == 1.0 {
                1.0
            } else {
                -1.0
            };
            let h = p.house.map(|h| {
                local_rect(
                    turned,
                    Rect {
                        x: h[0],
                        z: h[1],
                        w: h[2] - h[0],
                        d: h[3] - h[1],
                    },
                )
            });
            let farm = fields.iter().any(|f| overlaps(f, &p.rect, -0.01));
            let style = if !p.home || p.house.is_none() || !p.fenced {
                None
            } else if farm {
                Some(RAIL)
            } else if hash(own.x, own.z, 30.0) < 0.5 {
                Some(PICKET)
            } else if hash(own.x, own.z, 31.0) < 0.75 {
                Some(HEDGE)
            } else {
                None
            };
            Laid {
                i,
                plot,
                turned,
                front,
                edge: if front > 0.0 { plot.z + plot.d } else { plot.z },
                house: h.map(|h| [h.x, h.z, h.x + h.w, h.z + h.d]),
                drive: p.drive.map(|d| local_rect(turned, d)),
                garage: p.garage.map(|g| local_rect(turned, g)),
                style,
            }
        })
        .collect();
    // Who is beside whom along each street edge.
    let mut sides: Vec<(Option<usize>, Option<usize>)> = vec![(None, None); laid.len()];
    let mut rows: Vec<((bool, i64), Vec<usize>)> = Vec::new();
    for (i, l) in laid.iter().enumerate() {
        let k = (l.turned, (l.edge * 1000.0).round() as i64);
        match rows.iter_mut().find(|(rk, _)| *rk == k) {
            Some((_, row)) => row.push(i),
            None => rows.push((k, vec![i])),
        }
    }
    for (_, row) in &mut rows {
        row.sort_by(|a, b| {
            laid[*a]
                .plot
                .x
                .partial_cmp(&laid[*b].plot.x)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        for (k, &i) in row.iter().enumerate() {
            let l = &laid[i].plot;
            let left = if k > 0
                && (laid[row[k - 1]].plot.x + laid[row[k - 1]].plot.w - l.x).abs() < 0.01
            {
                Some(row[k - 1])
            } else {
                None
            };
            let right = if k + 1 < row.len() && (l.x + l.w - laid[row[k + 1]].plot.x).abs() < 0.01 {
                Some(row[k + 1])
            } else {
                None
            };
            sides[i] = (left, right);
        }
    }
    let depth = |o: &Laid, z: f64| (z - o.edge) * -o.front;
    let front_depth = |o: &Laid| {
        o.house
            .map_or(0.0, |h| depth(o, if o.front > 0.0 { h[3] } else { h[1] }))
    };
    let back_depth = |o: &Laid| {
        o.house
            .map_or(0.0, |h| depth(o, if o.front > 0.0 { h[1] } else { h[3] }))
    };
    let drive_depth = |o: &Laid, side: f64| {
        let mut v = 0.0_f64;
        let Some(h) = o.house else { return v };
        for r in [o.drive, o.garage].into_iter().flatten() {
            if !(if side > 0.0 {
                r.x >= h[2] - 0.01
            } else {
                r.x + r.w <= h[0] + 0.01
            }) {
                continue;
            }
            v = f64::max(v, f64::max(depth(o, r.z), depth(o, r.z + r.d)));
        }
        v
    };
    let needs = |o: &Laid, side: f64| {
        let drive = drive_depth(o, side);
        f64::max(front_depth(o), if drive != 0.0 { drive + 1.0 } else { 0.0 })
    };
    let start_of = |li: usize, side: f64| {
        let l = &laid[li];
        let other = if side > 0.0 { sides[li].1 } else { sides[li].0 };
        let mut v = needs(l, side);
        if let Some(o) = other {
            let o = &laid[o];
            if plots[o.i].home && o.house.is_some() {
                v = f64::max(v, needs(o, -side));
            }
        }
        let line = if side < 0.0 {
            l.plot.x
        } else {
            l.plot.x + l.plot.w
        };
        for (oi, o) in laid.iter().enumerate() {
            if oi == li {
                continue;
            }
            for t in [plots[o.i].drive, plots[o.i].garage].into_iter().flatten() {
                let r = local_rect(l.turned, t);
                let off = if side < 0.0 {
                    line - (r.x + r.w)
                } else {
                    r.x - line
                };
                if off < -0.01 || off > BESIDE_DRIVE || !overlaps(&r, &l.plot, BESIDE_DRIVE + 0.01)
                {
                    continue;
                }
                v = f64::max(v, f64::max(depth(l, r.z) + 1.0, depth(l, r.z + r.d) + 1.0));
            }
        }
        f64::min(l.plot.d, (v - 0.01).ceil())
    };

    for (li, l) in laid.iter().enumerate() {
        let (Some(style), Some(house)) = (l.style, l.house) else {
            continue;
        };
        let plot = l.plot;
        let farm = style == RAIL;
        let left = sides[li].0;
        let vz = |v: f64| l.edge - l.front * v;
        let at = |x: f64, z: f64| town_point(l.turned, x, z);
        let back = back_depth(l);
        for side in [-1.0, 1.0] {
            if side < 0.0 && left.is_some_and(|o| laid[o].style.is_some()) {
                continue;
            }
            let x = if side < 0.0 { plot.x } else { plot.x + plot.w };
            line(
                &mut out,
                at(x, vz(start_of(li, side))),
                at(x, vz(plot.d)),
                style,
            );
        }
        line(
            &mut out,
            at(plot.x, vz(plot.d)),
            at(plot.x + plot.w, vz(plot.d)),
            style,
        );
        if farm {
            continue;
        }
        for side in [-1.0, 1.0] {
            let v = start_of(li, side);
            if v >= plot.d {
                continue;
            }
            let (wx, px) = if side < 0.0 {
                (house[0], plot.x)
            } else {
                (house[2], plot.x + plot.w)
            };
            if (wx - px).abs() < 0.5 {
                continue;
            }
            if v > back {
                line(&mut out, at(wx, vz(back)), at(wx, vz(v)), style);
            }
            gated(&mut out, at(wx, vz(v)), at(px, vz(v)), style);
        }
    }

    for f in fields {
        let farm = plots
            .iter()
            .find(|p| p.house.is_some() && overlaps(f, &p.rect, -0.01));
        if farm.is_some_and(|p| !p.fenced) {
            continue;
        }
        let house = farm.and_then(|p| p.house);
        let gate_west = house.is_none_or(|h| (h[0] + h[2]) / 2.0 < f.x + f.w / 2.0);
        let gx = if gate_west { f.x } else { f.x + f.w };
        let mut k = 0.0;
        while k < f.d {
            let gz = f.z
                + (f.d / 2.0).floor()
                + (if k % 2.0 != 0.0 { -1.0 } else { 1.0 }) * (k / 2.0).ceil();
            if gz >= f.z && gz < f.z + f.d && put(&mut out, Axis::V, gx, gz, RAIL, true) {
                break;
            }
            k += 1.0;
        }
        line(&mut out, (f.x, f.z), (f.x + f.w, f.z), RAIL);
        line(&mut out, (f.x, f.z + f.d), (f.x + f.w, f.z + f.d), RAIL);
        line(&mut out, (f.x, f.z), (f.x, f.z + f.d), RAIL);
        line(&mut out, (f.x + f.w, f.z), (f.x + f.w, f.z + f.d), RAIL);
    }
    join_pockets(&mut out, plots, fields);
    out.values().cloned().collect()
}

/// Pockets of land on no plot that the fences round them and the houses shut in: each goes to a garden beside it.
fn join_pockets(out: &mut Out, plots: &[FencePlot], fields: &[Rect]) {
    if out.at.is_empty() {
        return;
    }
    let (mut w, mut d) = (0i64, 0i64);
    for f in out.values() {
        w = w.max(f.x as i64 + 3);
        d = d.max(f.z as i64 + 3);
    }
    let (wu, n) = (w as usize, (w * d) as usize);
    let mut on_plot = vec![0i32; n];
    let mut mark = |r: &Rect, k: i32| {
        let mut z = f64::max(0.0, r.z.floor());
        while z < f64::min((d - 1) as f64, (r.z + r.d).ceil()) {
            let mut x = f64::max(0.0, r.x.floor());
            while x < f64::min((w - 1) as f64, (r.x + r.w).ceil()) {
                on_plot[(z as usize + 1) * wu + x as usize + 1] = k;
                x += 1.0;
            }
            z += 1.0;
        }
    };
    for f in fields {
        mark(f, -1);
    }
    for (k, p) in plots.iter().enumerate() {
        mark(&p.rect, k as i32 + 1);
    }
    let mut solid = vec![0u8; n];
    for p in plots {
        let Some([x0, z0, x1, z1]) = p.house else {
            continue;
        };
        let mut z = f64::max(0.0, z0);
        while z < f64::min((d - 1) as f64, z1) {
            let mut x = f64::max(0.0, x0);
            while x < f64::min((w - 1) as f64, x1) {
                solid[(z as usize + 1) * wu + x as usize + 1] = 1;
                x += 1.0;
            }
            z += 1.0;
        }
    }
    let mut hh = vec![0u8; n];
    let mut vv = vec![0u8; n];
    for f in out.values() {
        if !f.gate {
            let i = (f.z as i64 + 1) as usize * wu + (f.x as i64 + 1) as usize;
            if f.axis == Axis::H {
                hh[i] = 1;
            } else {
                vv[i] = 1;
            }
        }
    }
    let look = |i: usize, each: &mut dyn FnMut(usize, bool, Axis, usize)| {
        let x = i % wu;
        if x > 0 {
            each(i - 1, vv[i] != 0, Axis::V, i);
        }
        if x < wu - 1 {
            each(i + 1, vv[i + 1] != 0, Axis::V, i + 1);
        }
        if i >= wu {
            each(i - wu, hh[i] != 0, Axis::H, i);
        }
        if i + wu < n {
            each(i + wu, hh[i + wu] != 0, Axis::H, i + wu);
        }
    };
    let mut label = vec![-1i32; n];
    struct Region {
        first: usize,
        plot: bool,
        open: bool,
    }
    let mut regions: Vec<Region> = Vec::new();
    let mut stack: Vec<usize> = Vec::with_capacity(n);
    for s in 0..n {
        if label[s] >= 0 || solid[s] != 0 {
            continue;
        }
        let id = regions.len() as i32;
        let mut region = Region {
            first: s,
            plot: false,
            open: false,
        };
        label[s] = id;
        stack.clear();
        stack.push(s);
        while let Some(i) = stack.pop() {
            if on_plot[i] != 0 {
                region.plot = true;
            }
            let x = i % wu;
            if x == 0 || i < wu {
                region.open = true;
            }
            let go = |j: usize, label: &mut Vec<i32>, stack: &mut Vec<usize>| {
                label[j] = id;
                stack.push(j);
            };
            if x > 0 && vv[i] == 0 && label[i - 1] < 0 && solid[i - 1] == 0 {
                go(i - 1, &mut label, &mut stack);
            }
            if x < wu - 1 && vv[i + 1] == 0 && label[i + 1] < 0 && solid[i + 1] == 0 {
                go(i + 1, &mut label, &mut stack);
            }
            if i >= wu && hh[i] == 0 && label[i - wu] < 0 && solid[i - wu] == 0 {
                go(i - wu, &mut label, &mut stack);
            }
            if i + wu < n && hh[i + wu] == 0 && label[i + wu] < 0 && solid[i + wu] == 0 {
                go(i + wu, &mut label, &mut stack);
            }
        }
        regions.push(region);
    }
    let mut gone: Vec<(u8, i64, i64)> = Vec::new();
    for (id, r) in regions.iter().enumerate() {
        if r.plot || r.open {
            continue;
        }
        let id = id as i32;
        let mut tiles: Vec<usize> = Vec::new();
        let mut seen: HashSet<usize> = HashSet::from([r.first]);
        let mut q = vec![r.first];
        let mut k = 0;
        while k < q.len() {
            tiles.push(q[k]);
            look(q[k], &mut |j, _, _, _| {
                if label[j] == id && seen.insert(j) {
                    q.push(j);
                }
            });
            k += 1;
        }
        let mut into = 0;
        for &i in &tiles {
            look(i, &mut |j, fenced, _, _| {
                if into == 0 && fenced && on_plot[j] > 0 {
                    into = on_plot[j];
                }
            });
        }
        if into == 0 {
            continue;
        }
        for &i in &tiles {
            look(i, &mut |j, fenced, axis, e| {
                if !fenced || on_plot[j] != into {
                    return;
                }
                gone.push(edge_key(axis, (e % wu) as f64 - 1.0, (e / wu) as f64 - 1.0));
            });
        }
    }
    // (The TS deletes as it goes; the fence grids `look` reads were made before, so the order makes no difference.)
    for k in gone {
        out.delete(&k);
    }
}

/// A run of fence as the town file gives it (`LotFile.fences`): a straight line of one style, or a gate on its own.
#[derive(Clone, Debug, PartialEq)]
pub struct FenceRun {
    pub line: [f64; 4],
    pub style: &'static str,
    pub gate: bool,
}

/// Fences as the town file gives them (`fenceRuns`): straight runs of one style, a gate on its own.
pub fn fence_runs(fences: &[TownFence]) -> Vec<FenceRun> {
    let at: HashMap<(u8, i64, i64), &TownFence> = fences
        .iter()
        .map(|f| (edge_key(f.axis, f.x, f.z), f))
        .collect();
    let mut done: HashSet<(u8, i64, i64)> = HashSet::new();
    let mut sorted: Vec<&TownFence> = fences.iter().collect();
    let h = |f: &TownFence| f.axis == Axis::H;
    sorted.sort_by(|a, b| {
        if h(a) == h(b) {
            if h(a) {
                (a.z - b.z)
                    .partial_cmp(&0.0)
                    .unwrap()
                    .then((a.x - b.x).partial_cmp(&0.0).unwrap())
            } else {
                (a.x - b.x)
                    .partial_cmp(&0.0)
                    .unwrap()
                    .then((a.z - b.z).partial_cmp(&0.0).unwrap())
            }
        } else if h(a) {
            std::cmp::Ordering::Less
        } else {
            std::cmp::Ordering::Greater
        }
    });
    let mut out = Vec::new();
    for f in sorted {
        if !done.insert(edge_key(f.axis, f.x, f.z)) {
            continue;
        }
        if f.gate {
            out.push(FenceRun {
                line: if h(f) {
                    [f.x, f.z, f.x + 1.0, f.z]
                } else {
                    [f.x, f.z, f.x, f.z + 1.0]
                },
                style: f.style,
                gate: true,
            });
            continue;
        }
        let mut n = 1.0;
        loop {
            let k = if h(f) {
                edge_key(f.axis, f.x + n, f.z)
            } else {
                edge_key(f.axis, f.x, f.z + n)
            };
            match at.get(&k) {
                Some(next) if !next.gate && next.style == f.style && !done.contains(&k) => {
                    done.insert(k);
                    n += 1.0;
                }
                _ => break,
            }
        }
        out.push(FenceRun {
            line: if h(f) {
                [f.x, f.z, f.x + n, f.z]
            } else {
                [f.x, f.z, f.x, f.z + n]
            },
            style: f.style,
            gate: false,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    // `fenceRuns` over seeded fences (g05.ts `rides.json` `runs`): runs of one style along both axes, gates on their own.
    #[test]
    fn fence_runs_match_the_goldens() {
        let g: Value = serde_json::from_str(include_str!("../goldens/rides.json")).unwrap();
        for case in g["runs"].as_array().unwrap() {
            let style = |s: &str| if s == "picket" { PICKET } else { HEDGE };
            let fences: Vec<TownFence> = case["fences"]
                .as_array()
                .unwrap()
                .iter()
                .map(|f| TownFence {
                    axis: if f["axis"] == "h" { Axis::H } else { Axis::V },
                    x: f["x"].as_f64().unwrap(),
                    z: f["z"].as_f64().unwrap(),
                    gate: f["kind"] == "gate",
                    style: style(f["style"].as_str().unwrap()),
                })
                .collect();
            let want: Vec<FenceRun> = case["runs"]
                .as_array()
                .unwrap()
                .iter()
                .map(|r| FenceRun {
                    line: serde_json::from_value(r["line"].clone()).unwrap(),
                    style: style(r["style"].as_str().unwrap()),
                    gate: r["gate"] == true,
                })
                .collect();
            assert_eq!(fence_runs(&fences), want);
        }
    }
}
