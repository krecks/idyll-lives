//! Things on tops, seats at tables: a port of web/src/game/surfaces.ts (W0-046).
//!
//! Tops that things stand on, and seats at tables: the rules of sim-core `surface.rs`, for
//! previews in Buy mode and for laying out houses. The simulation re-checks everything.
//!
//! A thing on the `surface` layer stands at its tile's middle moved by its offset; the disc it
//! takes (its `radius`) lies wholly on one top (an object's `surface`: a rectangle of its `size`
//! at its `at`, turned and moved with the object), inside the margin along the edges, overlapping
//! nothing else standing there. Its host follows from where it stands. A seat with a `seatAt`
//! facing a top of one of those kinds is a seat at that table; seats used from `around` are used
//! from any free tile beside them.

use client_base::content_types_a::{
    Approach as Kind, InteractionDef, Layer, ObjectDef, Pose, Surface, SurfaceKind,
};
use client_base::{js, pmath};

/// What these rules read of an object type.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shape {
    pub footprint: Option<(f64, f64)>,
    pub layer: Option<Layer>,
    pub surface: Option<Surface>,
    pub radius: Option<f64>,
    pub approach: Option<Kind>,
    pub seat_at: Option<Vec<SurfaceKind>>,
    pub interactions: Option<Vec<InteractionDef>>,
}

impl From<&ObjectDef> for Shape {
    fn from(o: &ObjectDef) -> Shape {
        Shape {
            footprint: o.footprint,
            layer: o.layer,
            surface: o.surface.clone(),
            radius: o.radius,
            approach: o.approach,
            seat_at: o.seat_at.clone(),
            interactions: Some(o.interactions.clone()),
        }
    }
}

/// Object types by id, and the disc a thing on a top takes (the game's `Content`, or a house generator's view of it).
pub trait Shapes {
    /// Borrowed where the shapes are kept (the house generator asks thousands of times a house), else made.
    fn object(&self, id: &str) -> Option<std::borrow::Cow<'_, Shape>>;
    fn radius(&self, def: Option<&Shape>) -> f64;
}

/// Something placed: as the structure lists it (`ObjectPlacement`) or as a house layout does.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Placed {
    pub id: Option<f64>,
    pub def: String,
    pub x: f64,
    pub z: f64,
    pub rot: f64,
    pub turn: Option<f64>,
    pub offset: Option<[f64; 2]>,
    /// Resized: its footprint turned (tiles along x and z, as the structure lists it); absent: its kind's.
    pub w: Option<f64>,
    pub d: Option<f64>,
    /// Resized: its own size (centimetres across and deep before turning); absent: its footprint's.
    pub size: Option<[f64; 2]>,
    /// Centimetres taller (negative: shorter) than its kind.
    pub tall: Option<f64>,
}

/// Default margin along a top's edges (m).
const DEFAULT_INSET: f64 = 0.04;
/// Slack when checking a disc stays on a top: offsets are whole centimetres.
const SLACK: f64 = 0.006;

/// Surface kinds as bits (sim-core `SurfaceKind::bit`).
#[allow(dead_code)]
const KINDS: [SurfaceKind; 6] = [
    SurfaceKind::Table,
    SurfaceKind::Bar,
    SurfaceKind::Counter,
    SurfaceKind::Desk,
    SurfaceKind::Low,
    SurfaceKind::Shelf,
];

/// A top in the world: its middle, half its size, which way it's turned, and what it is.
#[derive(Clone, Debug)]
pub struct Top<'a> {
    pub host: &'a Placed,
    pub cx: f64,
    pub cz: f64,
    pub hw: f64,
    pub hd: f64,
    pub cos: f64,
    pub sin: f64,
    pub height: f64,
    pub kind: Option<SurfaceKind>,
    pub inset: f64,
}

/// Rotated footprint (tiles) of a thing of type `def` (`size`: its own, before turning).
pub fn size_of(def: Option<&Shape>, rot: f64, size: Option<[f64; 2]>) -> [f64; 2] {
    let [w, d] = size.unwrap_or_else(|| {
        def.and_then(|d| d.footprint)
            .map_or([1.0, 1.0], |(a, b)| [a, b])
    });
    if rot % 2.0 == 0.0 { [w, d] } else { [d, w] }
}

/// Rotated footprint (tiles) of a placed thing, resized or not.
pub fn placed_size(content: &dyn Shapes, o: &Placed) -> [f64; 2] {
    match (o.w, o.d) {
        (Some(w), Some(d)) if w != 0.0 && d != 0.0 => [w, d],
        _ => size_of(content.object(&o.def).as_deref(), o.rot, None),
    }
}

/// A placed thing's own footprint before turning (tiles across and deep).
pub fn footprint_of(content: &dyn Shapes, o: &Placed) -> [f64; 2] {
    let [w, d] = placed_size(content, o);
    if o.rot % 2.0 == 0.0 { [w, d] } else { [d, w] }
}

/// A placed thing's own size before turning (centimetres across and deep).
pub fn own_size(content: &dyn Shapes, o: &Placed) -> [f64; 2] {
    if let Some(s) = o.size {
        return [s[0], s[1]];
    }
    let [w, d] = footprint_of(content, o);
    [w * 100.0, d * 100.0]
}

/// Where a placed thing's middle is, its offset included (tiles).
pub fn middle_of(content: &dyn Shapes, o: &Placed) -> [f64; 2] {
    let [w, d] = placed_size(content, o);
    let off = o.offset.unwrap_or([0.0, 0.0]);
    [
        o.x + w / 2.0 + off[0] / 100.0,
        o.z + d / 2.0 + off[1] / 100.0,
    ]
}

/// The top of a placed thing with a `surface`.
pub fn top_of<'a>(content: &dyn Shapes, o: &'a Placed) -> Option<Top<'a>> {
    let def = content.object(&o.def)?;
    let s = def.surface.as_ref()?;
    let a = (o.rot * std::f64::consts::PI) / 2.0
        + ((o.turn.unwrap_or(0.0)) * std::f64::consts::PI) / 180.0;
    let (cos, sin) = (pmath::cos(a), pmath::sin(a));
    let [mx, mz] = middle_of(content, o);
    // Resized, the top grows with the footprint (its margins stay) and rises with the height (sim-core `Top::of`).
    let kind = def.footprint.map_or([1.0, 1.0], |(a, b)| [a, b]);
    let own_cm = own_size(content, o);
    let own = [own_cm[0] / 100.0, own_cm[1] / 100.0];
    let sz = s.size.map_or(kind, |(a, b)| [a, b]);
    let (w, d) = (
        f64::max(0.1, sz[0] + own[0] - kind[0]),
        f64::max(0.1, sz[1] + own[1] - kind[1]),
    );
    let at = s.at.map_or([0.0, 0.0], |(a, b)| [a, b]);
    let (ax, az) = ((at[0] * own[0]) / kind[0], (at[1] * own[1]) / kind[1]);
    let height = f64::max(0.05, s.height + o.tall.unwrap_or(0.0) / 100.0);
    Some(Top {
        host: o,
        cx: mx + ax * cos + az * sin,
        cz: mz - ax * sin + az * cos,
        hw: w / 2.0,
        hd: d / 2.0,
        cos,
        sin,
        height,
        kind: s.kind,
        inset: s.inset.unwrap_or(DEFAULT_INSET),
    })
}

/// A point in a top's own frame (x to its right, z to its front).
pub fn local_of(top: &Top, x: f64, z: f64) -> [f64; 2] {
    let (dx, dz) = (x - top.cx, z - top.cz);
    [dx * top.cos - dz * top.sin, dx * top.sin + dz * top.cos]
}

/// Whether a point is over a top at all.
pub fn covers(top: &Top, x: f64, z: f64) -> bool {
    let [lx, lz] = local_of(top, x, z);
    lx.abs() < top.hw && lz.abs() < top.hd
}

/// Whether a disc of `radius` at a point lies on a top, inside the margin along its edges.
pub fn holds(top: &Top, x: f64, z: f64, radius: f64) -> bool {
    let [lx, lz] = local_of(top, x, z);
    let m = top.inset + radius;
    lx.abs() <= top.hw - m + SLACK && lz.abs() <= top.hd - m + SLACK
}

/// Whether a placed thing stands on a top (the `surface` layer).
pub fn on_top(content: &dyn Shapes, o: &Placed) -> bool {
    content.object(&o.def).and_then(|d| d.layer) == Some(Layer::Surface)
}

/// Why a thing can't stand somewhere on a surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Misfit {
    NoTop,
    OverEdge,
    Crowded,
}

/// The thing being moved, which `fit_on_top` leaves out: the placed thing itself or its id.
#[derive(Clone, Copy, Debug)]
pub enum Skip<'a> {
    Placed(&'a Placed),
    Id(f64),
}

/// Where a thing of `radius` with its middle at `(x, z)` would stand: the top taking the whole
/// disc, with nothing else on a top in the way (`skip`: the thing being moved).
pub fn fit_on_top<'a>(
    content: &dyn Shapes,
    objects: &'a [Placed],
    x: f64,
    z: f64,
    radius: f64,
    skip: Option<Skip>,
) -> Result<Top<'a>, Misfit> {
    let mut under = false;
    let mut host: Option<Top<'a>> = None;
    for o in objects {
        let Some(top) = top_of(content, o) else {
            continue;
        };
        if !covers(&top, x, z) {
            continue;
        }
        under = true;
        if holds(&top, x, z, radius) {
            host = Some(top);
            break;
        }
    }
    let Some(host) = host else {
        return Err(if under {
            Misfit::OverEdge
        } else {
            Misfit::NoTop
        });
    };
    let skipped = |o: &Placed| match skip {
        None => false,
        Some(Skip::Id(n)) => o.id == Some(n),
        Some(Skip::Placed(p)) => std::ptr::eq(o, p) || (p.id.is_some() && p.id == o.id),
    };
    for o in objects {
        if skipped(o) || !on_top(content, o) {
            continue;
        }
        let [ox, oz] = middle_of(content, o);
        if pmath::hypot(ox - x, oz - z)
            < content.radius(content.object(&o.def).as_deref()) + radius - SLACK
        {
            return Err(Misfit::Crowded);
        }
    }
    Ok(host)
}

/// A point as a tile and an offset (centimetres off its middle), as things on tops are placed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    pub x: f64,
    pub z: f64,
    pub offset: [f64; 2],
}

/// A point as a tile and an offset (centimetres off its middle), as things on tops are placed.
pub fn spot_at(x: f64, z: f64) -> Spot {
    let (tx, tz) = (x.floor(), z.floor());
    let cm = |v: f64| js::round(v * 100.0).clamp(-50.0, 50.0);
    Spot {
        x: tx,
        z: tz,
        offset: [cm(x - tx - 0.5), cm(z - tz - 0.5)],
    }
}

/// Free places on a top for a thing of `radius`, nearest its middle first, `step` metres apart
/// (the TS default is 0.1): for laying out tops (a vase in the middle of the table, books along a shelf).
pub fn free_spots(
    content: &dyn Shapes,
    objects: &[Placed],
    top: &Top,
    radius: f64,
    step: f64,
) -> Vec<Spot> {
    let m = top.inset + radius;
    let (rx, rz) = (top.hw - m, top.hd - m);
    if rx < 0.0 || rz < 0.0 {
        return Vec::new();
    }
    let mut found: Vec<(f64, Spot)> = Vec::new();
    let mut iz = -(rz / step).floor();
    while iz <= (rz / step).floor() {
        let mut ix = -(rx / step).floor();
        while ix <= (rx / step).floor() {
            let (lx, lz) = (ix * step, iz * step);
            let spot = spot_at(
                top.cx + lx * top.cos + lz * top.sin,
                top.cz - lx * top.sin + lz * top.cos,
            );
            let (x, z) = (
                spot.x + 0.5 + spot.offset[0] / 100.0,
                spot.z + 0.5 + spot.offset[1] / 100.0,
            );
            if is_top(&fit_on_top(content, objects, x, z, radius, None), top) {
                found.push((pmath::hypot(lx, lz), spot));
            }
            ix += 1.0;
        }
        iz += 1.0;
    }
    found.sort_by(|a, b| {
        (a.0 - b.0)
            .partial_cmp(&0.0)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    found.into_iter().map(|f| f.1).collect()
}

fn is_top(fit: &Result<Top, Misfit>, top: &Top) -> bool {
    matches!(fit, Ok(f) if std::ptr::eq(f.host, top.host))
}

/// The tile in front of a footprint (min corner, rotated size `w`×`d`), where it's used from.
pub fn front_tile(x: f64, z: f64, w: f64, d: f64, rot: f64) -> [f64; 2] {
    let mx = x + ((w - 1.0) / 2.0).floor();
    let mz = z + ((d - 1.0) / 2.0).floor();
    let fronts = [[mx, z + d], [x + w, mz], [mx, z - 1.0], [x - 1.0, mz]];
    fronts[quarter(rot)]
}

/// `rot % 4` as an index.
fn quarter(rot: f64) -> usize {
    (rot % 4.0) as usize
}

/// The tiles a 1×1 thing at (`x`, `z`) turned `rot` reaches over beside its own (content `overhang`, `[right,
/// front]` as it's turned: an arc lamp's shade), as the simulation has them (`ObjectInstance::overhang_tiles`).
pub fn overhang_tiles(overhang: Option<&[(f64, f64)]>, x: f64, z: f64, rot: f64) -> Vec<[f64; 2]> {
    let [[rx, rz], [fx, fz]] = [
        [[1.0, 0.0], [0.0, 1.0]],
        [[0.0, -1.0], [1.0, 0.0]],
        [[-1.0, 0.0], [0.0, -1.0]],
        [[0.0, 1.0], [-1.0, 0.0]],
    ][quarter(rot)];
    overhang
        .unwrap_or(&[])
        .iter()
        .map(|&(r, f)| [x + r * rx + f * fx, z + r * rz + f * fz])
        .collect()
}

/// The pairs of neighbouring tiles an arm from (`x`, `z`) to each of `tiles` crosses, along the row then the column (sim-core `overhang_edges`): no wall may stand between them.
pub fn overhang_edges(tiles: &[[f64; 2]], x: f64, z: f64) -> Vec<[[f64; 2]; 2]> {
    let mut edges = Vec::new();
    for &[tx, tz] in tiles {
        let mut at = [x, z];
        while at[0] != tx || at[1] != tz {
            let next = if at[0] != tx {
                [at[0] + (tx - at[0]).signum(), at[1]]
            } else {
                [at[0], at[1] + (tz - at[1]).signum()]
            };
            edges.push([at, next]);
            at = next;
        }
    }
    edges
}

/// A tile a resident could use a footprint from, and the tile of its own it's next to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Approach {
    pub tile: [f64; 2],
    pub inner: [f64; 2],
}

/// The tiles beside a footprint a resident could use it from, best first (sim-core
/// `approach_tiles`): the front (and, along an even front edge, the other middle tile: the
/// simulation uses that one should the front be taken), then (seats used from `around`) behind,
/// left and right of its middle; a seat behind the work (`behind`: a desk) behind, left and right
/// of it, then its front (and the other middle tile), so it may stand with its screen to a wall. Each comes with the tile of its own it's next to; the caller
/// checks it's free and open.
pub fn approach_candidates(
    def: Option<&Shape>,
    x: f64,
    z: f64,
    rot: f64,
    size: Option<[f64; 2]>,
) -> Vec<Approach> {
    let [w, d] = size_of(def, rot, size);
    let kind = def.and_then(|d| d.approach);
    if kind != Some(Kind::Around) && kind != Some(Kind::Behind) {
        let front = front_tile(x, z, w, d, rot);
        let r = quarter(rot);
        let at = Approach {
            tile: front,
            inner: [
                front[0] - [0.0, 1.0, 0.0, -1.0][r],
                front[1] - [1.0, 0.0, -1.0, 0.0][r],
            ],
        };
        return match other_middle(&at, rot, w, d) {
            Some(next) => vec![at, next],
            None => vec![at],
        };
    }
    let (cx, cz) = (x + ((w - 1.0) / 2.0).floor(), z + ((d - 1.0) / 2.0).floor());
    // Beside each side (+z, +x, -z, -x).
    let sides = [
        Approach {
            tile: [cx, z + d],
            inner: [cx, z + d - 1.0],
        },
        Approach {
            tile: [x + w, cz],
            inner: [x + w - 1.0, cz],
        },
        Approach {
            tile: [cx, z - 1.0],
            inner: [cx, z],
        },
        Approach {
            tile: [x - 1.0, cz],
            inner: [x, cz],
        },
    ];
    let r = quarter(rot);
    // A seat behind the work (a desk, sat at from behind it): behind, left, right, then its front
    // (and along an even front edge the other middle tile, as the front swaps when the house is turned).
    if kind == Some(Kind::Behind) {
        let mut order: Vec<Approach> = [(r + 2) % 4, (r + 3) % 4, (r + 1) % 4, r]
            .iter()
            .map(|&i| sides[i])
            .collect();
        if let Some(next) = other_middle(&sides[r], rot, w, d) {
            order.push(next);
        }
        return order;
    }
    [r, (r + 2) % 4, (r + 3) % 4, (r + 1) % 4]
        .iter()
        .map(|&i| sides[i])
        .collect()
}

/// Along an even front edge (rotated size `w`×`d`), the other middle tile beside the front one `at`; None along an odd one.
fn other_middle(at: &Approach, rot: f64, w: f64, d: f64) -> Option<Approach> {
    let [ax, az, n] = if rot % 2.0 == 0.0 {
        [1.0, 0.0, w]
    } else {
        [0.0, 1.0, d]
    };
    if n % 2.0 != 0.0 {
        return None;
    }
    Some(Approach {
        tile: [at.tile[0] + ax, at.tile[1] + az],
        inner: [at.inner[0] + ax, at.inner[1] + az],
    })
}

/// Where a resident will use a footprint from as things stand (sim-core `approach_tile`): the first
/// of its `approach_candidates` that can be stood on (`standable`: free, and open to the tile of its
/// own it's next to), so the other middle tile when the front is taken. None: none can be. `out`
/// is which way the tile lies from the footprint, in quarter turns as `rot`.
pub fn approach_tile(
    def: Option<&Shape>,
    x: f64,
    z: f64,
    rot: f64,
    size: Option<[f64; 2]>,
    standable: &dyn Fn(&Approach) -> bool,
) -> Option<([f64; 2], i32)> {
    let found = approach_candidates(def, x, z, rot, size)
        .into_iter()
        .find(|c| standable(c))?;
    let (dx, dz) = (
        found.tile[0] - found.inner[0],
        found.tile[1] - found.inner[1],
    );
    let out = if dz > 0.0 {
        0
    } else if dx > 0.0 {
        1
    } else if dz < 0.0 {
        2
    } else {
        3
    };
    Some((found.tile, out))
}

/// A top that is sat at by a use of its own (a dining set with its chairs, a desk with its chair built in): no other seat is pulled up to it (sim-core `seats_itself`).
pub fn seats_itself(def: Option<&Shape>) -> bool {
    def.and_then(|d| d.interactions.as_ref())
        .is_some_and(|v| v.iter().any(|i| i.pose == Some(Pose::Sit)))
}

/// The top a seat with a `seatAt` faces (sim-core `faced_table`): the one over the tile in front of
/// it, of a kind it tucks under, on the same storey (`storey_depth`: rows per storey, 0 for one)
/// with no wall between (`wall_between`).
pub fn faced_table<'a>(
    content: &dyn Shapes,
    objects: &'a [Placed],
    seat: &Placed,
    wall_between: &dyn Fn(f64, f64, f64, f64) -> bool,
    storey_depth: f64,
) -> Option<&'a Placed> {
    let def = content.object(&seat.def)?;
    let kinds = def.seat_at.clone().unwrap_or_default();
    if kinds.is_empty() {
        return None;
    }
    // (Only its footprint and approach are read.)
    let fronted = Shape {
        approach: Some(Kind::Front),
        footprint: def.footprint,
        ..Shape::default()
    };
    let Approach { tile, inner } = approach_candidates(
        Some(&fronted),
        seat.x,
        seat.z,
        seat.rot,
        Some(footprint_of(content, seat)),
    )[0];
    let storey = |z: f64| {
        if storey_depth > 0.0 {
            (z / storey_depth).floor()
        } else {
            0.0
        }
    };
    if storey(tile[1]) != storey(inner[1]) || wall_between(inner[0], inner[1], tile[0], tile[1]) {
        return None;
    }
    for o in objects {
        let host = content.object(&o.def);
        let Some(s) = host.as_ref().and_then(|h| h.surface.as_ref()) else {
            continue;
        };
        if !s.kind.is_some_and(|k| kinds.contains(&k)) {
            continue;
        }
        let [ow, od] = placed_size(content, o);
        // (A table or desk with seats of its own, a dining set or a desk with its chair built in: none.)
        if tile[0] >= o.x && tile[1] >= o.z && tile[0] < o.x + ow && tile[1] < o.z + od {
            return if seats_itself(host.as_deref()) {
                None
            } else {
                Some(o)
            };
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tiles(v: &[[f64; 2]]) -> Vec<[f64; 2]> {
        v.to_vec()
    }

    // The tiles a thing reaches over beside its own (content `overhang`: the arc lamp's shade), as build mode and the
    // house generator find them.
    #[test]
    fn overhang_tiles_the_tile_in_front_turns_with_the_thing() {
        // rot 0 faces +z, 1 +x, 2 -z, 3 -x.
        let got: Vec<_> = [0.0, 1.0, 2.0, 3.0]
            .iter()
            .map(|&r| overhang_tiles(Some(&[(0.0, 1.0)]), 5.0, 5.0, r))
            .collect();
        assert_eq!(
            got,
            vec![
                tiles(&[[5.0, 6.0]]),
                tiles(&[[6.0, 5.0]]),
                tiles(&[[5.0, 4.0]]),
                tiles(&[[4.0, 5.0]])
            ]
        );
    }

    #[test]
    fn overhang_tiles_its_right_turns_with_it_too() {
        let got: Vec<_> = [0.0, 1.0, 2.0, 3.0]
            .iter()
            .map(|&r| overhang_tiles(Some(&[(1.0, 0.0)]), 5.0, 5.0, r))
            .collect();
        assert_eq!(
            got,
            vec![
                tiles(&[[6.0, 5.0]]),
                tiles(&[[5.0, 4.0]]),
                tiles(&[[4.0, 5.0]]),
                tiles(&[[5.0, 6.0]])
            ]
        );
    }

    /// Object types by id, for a handful of shapes.
    struct Few(Vec<(&'static str, Shape)>);

    impl Shapes for Few {
        fn object(&self, id: &str) -> Option<std::borrow::Cow<'_, Shape>> {
            self.0
                .iter()
                .find(|(k, _)| *k == id)
                .map(|(_, s)| std::borrow::Cow::Borrowed(s))
        }
        fn radius(&self, def: Option<&Shape>) -> f64 {
            def.and_then(|d| d.radius).unwrap_or(0.12)
        }
    }

    fn top(kind: SurfaceKind, size: (f64, f64), at: (f64, f64)) -> Shape {
        Shape {
            footprint: Some((2.0, 1.0)),
            surface: Some(Surface {
                height: 0.75,
                kind: Some(kind),
                inset: None,
                size: Some(size),
                at: Some(at),
                dressed: None,
            }),
            ..Shape::default()
        }
    }

    fn kettle() -> Shape {
        Shape {
            footprint: Some((1.0, 1.0)),
            layer: Some(Layer::Surface),
            radius: Some(0.13),
            ..Shape::default()
        }
    }

    // A thing on a top stands on its middle whatever the top is (a desk's top is shallow, so only its middle band
    // takes a disc: 0.5 m deep, 0.04 m of margin and a 0.13 m radius leave 8 cm each way).
    #[test]
    fn a_kettle_stands_on_the_middle_of_a_desk_and_of_a_table() {
        let content = Few(vec![
            ("desk", top(SurfaceKind::Desk, (1.54, 0.5), (0.0, 0.2))),
            ("table", top(SurfaceKind::Table, (0.84, 0.75), (0.0, 0.1))),
            ("kettle", kettle()),
        ]);
        let desk = Placed {
            def: "desk".into(),
            x: 21.0,
            z: 24.0,
            ..Placed::default()
        };
        let table = Placed {
            def: "table".into(),
            x: 21.0,
            z: 26.0,
            ..Placed::default()
        };
        let objects = vec![desk, table];
        let kettle = content.object("kettle").unwrap().into_owned();
        let r = content.radius(Some(&kettle));
        let desk_top = top_of(&content, &objects[0]).unwrap();
        let table_top = top_of(&content, &objects[1]).unwrap();
        let mid = |t: &Top| (t.cx, t.cz);
        let (dx, dz) = mid(&desk_top);
        let (tx, tz) = mid(&table_top);
        assert_eq!(
            fit_on_top(&content, &objects, dx, dz, r, None).map(|t| (t.hw, t.hd)),
            Ok((desk_top.hw, desk_top.hd))
        );
        assert!(fit_on_top(&content, &objects, tx, tz, r, None).is_ok());
    }

    #[test]
    fn overhang_tiles_none_without_an_overhang() {
        assert!(overhang_tiles(None, 5.0, 5.0, 0.0).is_empty());
    }

    #[test]
    fn overhang_edges_along_the_row_then_the_column() {
        assert_eq!(
            overhang_edges(&[[7.0, 6.0]], 5.0, 5.0),
            vec![
                [[5.0, 5.0], [6.0, 5.0]],
                [[6.0, 5.0], [7.0, 5.0]],
                [[7.0, 5.0], [7.0, 6.0]]
            ]
        );
    }
}
