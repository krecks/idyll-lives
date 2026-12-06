//! Lids on closed flats: a port of web/src/render/shared/flatLids.ts (W0-082).

// The parts of the building in view that may not be shown open (engine-neutral). A flats building (or a place with
// flats over it) is viewed as its lot, every flat of it on its own storey. A flat may be shown open or not by the
// game's rule (`mayOpen`, asked of its plot id), and so may a place's own ground floor under its flats. A part that
// may not keeps a lid over it, and nothing in it is drawn. (The TS `WeakMap` cache of `placeFloor` is left out.)

use std::collections::HashMap;

use client_base::protocol_town::{FlatInfo, PlotInfo, PlotKind};

use crate::geometry::Geo;

/// A closed part's lid: its colour (sRGB, a ceiling's plaster seen from above) and how thick (m).
const LID_COLOUR: &str = "#D6D1C7";
pub const LID_THICK: f64 = 0.15;

/// A rectangle of ground tiles (x, z its corner on the ground's rows).
#[derive(Clone, Debug, PartialEq)]
pub struct TileRect {
    pub x: f64,
    pub z: f64,
    pub w: f64,
    pub d: f64,
}

/// A part of the building in view that may not be shown open: a flat, or a place's ground floor; its plot, its storey, its tiles.
#[derive(Clone, Debug, PartialEq)]
pub struct ClosedPart {
    pub plot: f64,
    pub storey: f64,
    pub rects: Vec<TileRect>,
}

/// The lot viewed (`view`: its rectangle, as `Renderer.setWorld` has it), if it is one.
pub fn viewed_lot<'a>(plots: &'a [PlotInfo], view: Option<&TileRect>) -> Option<&'a PlotInfo> {
    let v = view?;
    plots
        .iter()
        .find(|p| p.x == v.x && p.z == v.z && p.w == v.w && p.d == v.d)
}

/// The flats of the lot viewed (`view`: its rectangle, as `Renderer.setWorld` has it); none for another lot or none.
pub fn viewed_flats<'a>(
    plots: &[PlotInfo],
    flats: Option<&'a [FlatInfo]>,
    view: Option<&TileRect>,
) -> Vec<&'a FlatInfo> {
    match viewed_lot(plots, view) {
        Some(lot) => flats
            .unwrap_or(&[])
            .iter()
            .filter(|f| f.of == lot.id)
            .collect(),
        None => Vec::new(),
    }
}

/// Those of `flats` that may not be shown open (`mayOpen` false for their plot id); none without a rule.
pub fn closed_flats<'a>(
    flats: &[&'a FlatInfo],
    may_open: Option<&dyn Fn(f64) -> bool>,
) -> Vec<&'a FlatInfo> {
    match may_open {
        Some(m) => flats.iter().copied().filter(|f| !m(f.id)).collect(),
        None => Vec::new(),
    }
}

/// A place's ground floor under its flats (`lot`, not a flats building's, with `flats` over it): its rooms on the
/// ground, but the flats' stair hall (the room under the landings their doors open off: the hall is the same on every
/// storey), as rectangles of tiles. `row_of`: the first row of storey `k`. None for a flats building or a lot with no
/// flats. `rooms`, `width`: the world's.
pub fn place_floor(
    rooms: &[u16],
    width: f64,
    lot: &PlotInfo,
    flats: &[&FlatInfo],
    row_of: &dyn Fn(f64) -> f64,
) -> Vec<TileRect> {
    if lot.kind == Some(PlotKind::Flats) || flats.is_empty() {
        return Vec::new();
    }
    let ground = row_of(0.0);
    let room = |x: f64, z: f64| -> u16 {
        let i = (ground + z) * width + x;
        if i >= 0.0 && i.fract() == 0.0 {
            rooms.get(i as usize).copied().unwrap_or(0)
        } else {
            0
        }
    };
    let mut hall: Vec<u16> = Vec::new();
    for f in flats {
        let z = f.door[1] - row_of(f.storey);
        if f.door[0] >= lot.x && f.door[0] < lot.x + lot.w && z >= lot.z && z < lot.z + lot.d {
            hall.push(room(f.door[0], z));
        }
    }
    hall.retain(|&r| r != 0);
    // (Row by row the runs of its tiles, then each run as tall as the rows under it have it alike.)
    let mut runs: Vec<TileRect> = Vec::new();
    let mut above: HashMap<(i64, i64), usize> = HashMap::new();
    let mut z = lot.z;
    while z < lot.z + lot.d {
        let mut here: HashMap<(i64, i64), usize> = HashMap::new();
        let mut x = lot.x;
        while x < lot.x + lot.w {
            let r = room(x, z);
            if r == 0 || hall.contains(&r) {
                x += 1.0;
                continue;
            }
            let mut e = x + 1.0;
            while e < lot.x + lot.w && room(e, z) != 0 && !hall.contains(&room(e, z)) {
                e += 1.0;
            }
            let key = (x as i64, e as i64);
            let run = match above.get(&key) {
                Some(&i) => {
                    runs[i].d += 1.0;
                    i
                }
                None => {
                    runs.push(TileRect {
                        x,
                        z,
                        w: e - x,
                        d: 1.0,
                    });
                    runs.len() - 1
                }
            };
            here.insert(key, run);
            x = e;
        }
        above = here;
        z += 1.0;
    }
    runs
}

/// The parts of the building in view (`lot`, its `flats`) that may not be shown open now (`mayOpen` false for their
/// plot: each flat, and the lot itself for a place's ground floor under its flats, `place_floor`); none without a rule.
pub fn closed_parts(
    rooms: &[u16],
    width: f64,
    lot: Option<&PlotInfo>,
    flats: &[&FlatInfo],
    may_open: Option<&dyn Fn(f64) -> bool>,
    row_of: &dyn Fn(f64) -> f64,
) -> Vec<ClosedPart> {
    let (Some(m), Some(lot)) = (may_open, lot) else {
        return Vec::new();
    };
    let mut out: Vec<ClosedPart> = closed_flats(flats, may_open)
        .iter()
        .map(|f| ClosedPart {
            plot: f.id,
            storey: f.storey,
            rects: vec![TileRect {
                x: f.x,
                z: f.z,
                w: f.w,
                d: f.d,
            }],
        })
        .collect();
    if lot.kind != Some(PlotKind::Flats) && !flats.is_empty() && !m(lot.id) {
        let rects = place_floor(rooms, width, lot, flats, row_of);
        if !rects.is_empty() {
            out.push(ClosedPart {
                plot: lot.id,
                storey: 0.0,
                rects,
            });
        }
    }
    out
}

/// Whether ground point (`x`, `z`, on the ground's rows) on storey `k` is in one of `parts`.
pub fn in_closed(parts: &[ClosedPart], x: f64, z: f64, k: f64) -> bool {
    for p in parts {
        if p.storey != k {
            continue;
        }
        for r in &p.rects {
            if x >= r.x && x < r.x + r.w && z >= r.z && z < r.z + r.d {
                return true;
            }
        }
    }
    false
}

/// The lids of `parts` (those closed), by storey (in the order the storeys first came): on storey `k` a slab over each
/// one's tiles at the top of its walls (`wall` m a storey), in the lot's frame (the ground's rows, its floor at 0).
/// Drawn lower as the walls are (`PlayCanvasRenderer.applyStoreys`).
pub fn flat_lids(parts: &[ClosedPart], wall: f64) -> Vec<(f64, Geo)> {
    let mut out: Vec<(f64, Geo)> = Vec::new();
    for p in parts {
        let at = match out.iter().position(|(k, _)| *k == p.storey) {
            Some(i) => i,
            None => {
                let mut g = Geo::new();
                g.color(LID_COLOUR, 1.0);
                out.push((p.storey, g));
                out.len() - 1
            }
        };
        let y = (p.storey + 1.0) * wall;
        for r in &p.rects {
            out[at].1.r#box(
                r.x,
                y,
                r.z,
                r.x + r.w,
                y + LID_THICK,
                r.z + r.d,
                "ny",
                false,
            );
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: usize = 40;
    const STOREY: usize = 40;
    const BUILDING: f64 = 0.0;

    fn row_of(k: f64) -> f64 {
        k * STOREY as f64
    }

    /// The fixture's rooms (`realTown`): each flat's main room and bathroom, the hall; a storey's own numbers.
    fn rooms() -> Vec<u16> {
        let mut rooms = vec![0u16; W * STOREY * 4];
        for k in 0..2usize {
            let o = k * STOREY;
            let n = (k * 5) as u16;
            let mut room = |x0: usize, z0: usize, x1: usize, z1: usize, v: u16| {
                for z in z0..z1 {
                    for x in x0..x1 {
                        rooms[(z + o) * W + x] = v;
                    }
                }
            };
            room(5, 8, 12, 17, n + 1);
            room(5, 8, 8, 11, n + 2);
            room(15, 8, 22, 17, n + 3);
            room(19, 8, 22, 11, n + 4);
            room(12, 8, 15, 17, n + 5);
        }
        rooms
    }

    fn flats() -> Vec<FlatInfo> {
        (1..=4)
            .map(|id| {
                let i = id - 1;
                let (left, storey) = (i % 2 == 0, (i / 2) as f64);
                FlatInfo {
                    id: id as f64,
                    of: BUILDING,
                    storey,
                    x: if left { 5.0 } else { 15.0 },
                    z: 8.0,
                    w: 7.0,
                    d: 9.0,
                    name: format!("Flat {id}, Mill Court"),
                    door: [
                        if left { 12.0 } else { 14.0 },
                        15.0 + storey * STOREY as f64,
                    ],
                }
            })
            .collect()
    }

    fn plot(kind: PlotKind, public: bool) -> PlotInfo {
        PlotInfo {
            id: BUILDING,
            name: "Mill Court".into(),
            x: 4.0,
            z: 4.0,
            w: 20.0,
            d: 26.0,
            public,
            entry: Some([13.5, 17.5]),
            house: Some([5.0, 8.0, 22.0, 17.0]),
            roof: None,
            storeys: Some(2.0),
            hours: None,
            kind: Some(kind),
        }
    }

    fn view_of(lot: &PlotInfo) -> TileRect {
        TileRect {
            x: lot.x,
            z: lot.z,
            w: lot.w,
            d: lot.d,
        }
    }

    fn ids(v: &[&FlatInfo]) -> Vec<f64> {
        v.iter().map(|f| f.id).collect()
    }

    #[test]
    fn the_flats_of_the_building_in_view() {
        let plots = vec![plot(PlotKind::Flats, false)];
        let all = flats();
        let fl = Some(all.as_slice());
        let lot = &plots[0];
        let view = view_of(lot);
        let rm = rooms();

        // are the viewed lot's flats; another lot, or none, has none
        assert_eq!(
            viewed_lot(&plots, Some(&view)).map(|p| p.id),
            Some(BUILDING)
        );
        assert_eq!(
            ids(&viewed_flats(&plots, fl, Some(&view))),
            vec![1.0, 2.0, 3.0, 4.0]
        );
        let moved = TileRect {
            x: view.x + 1.0,
            ..view.clone()
        };
        assert!(viewed_flats(&plots, fl, Some(&moved)).is_empty());
        assert!(viewed_flats(&plots, fl, None).is_empty());

        // those that may not be shown open are closed; without a rule none is
        let vf = viewed_flats(&plots, fl, Some(&view));
        let open = |p: f64| p == 1.0 || p == 3.0;
        assert_eq!(ids(&closed_flats(&vf, Some(&open))), vec![2.0, 4.0]);
        let parts = closed_parts(&rm, W as f64, Some(lot), &vf, Some(&open), &row_of);
        assert_eq!(
            parts.iter().map(|p| p.plot).collect::<Vec<_>>(),
            vec![2.0, 4.0]
        );
        assert!(closed_parts(&rm, W as f64, Some(lot), &vf, None, &row_of).is_empty());

        // a flats building's own ground (its hall and yard) is never closed
        let none = |_: f64| false;
        let parts = closed_parts(&rm, W as f64, Some(lot), &vf, Some(&none), &row_of);
        assert_eq!(
            parts.iter().map(|p| p.plot).collect::<Vec<_>>(),
            vec![1.0, 2.0, 3.0, 4.0]
        );
        assert!(place_floor(&rm, W as f64, lot, &vf, &row_of).is_empty());

        // a point in a closed flat is on its storey only, its rectangle on the ground's rows
        let not4 = |p: f64| p != 4.0;
        let closed = closed_parts(&rm, W as f64, Some(lot), &vf, Some(&not4), &row_of);
        assert!(in_closed(&closed, 18.5, 12.5, 1.0));
        assert!(!in_closed(&closed, 18.5, 12.5, 0.0));
        assert!(!in_closed(&closed, 8.5, 12.5, 1.0));
        assert!(!in_closed(&closed, 13.5, 12.5, 1.0));

        // a lid over each closed flat at the top of its walls, by storey
        let only1 = |p: f64| p == 1.0;
        let lids = flat_lids(
            &closed_parts(&rm, W as f64, Some(lot), &vf, Some(&only1), &row_of),
            2.8,
        );
        let mut keys: Vec<f64> = lids.iter().map(|(k, _)| *k).collect();
        keys.sort_by(|a, b| a.partial_cmp(b).unwrap());
        assert_eq!(keys, vec![0.0, 1.0]);
        let bx = |k: f64| {
            let g = &lids.iter().find(|(s, _)| *s == k).unwrap().1;
            let p = g.pos();
            let axis = |a: usize| -> Vec<f64> { p.iter().skip(a).step_by(3).copied().collect() };
            let min = |v: &[f64]| v.iter().copied().fold(f64::INFINITY, f64::min);
            let max = |v: &[f64]| v.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            let (xs, ys, zs) = (axis(0), axis(1), axis(2));
            [min(&xs), max(&xs), min(&ys), min(&zs), max(&zs)]
        };
        assert_eq!(bx(0.0), [15.0, 22.0, 2.8, 8.0, 17.0]);
        assert_eq!(bx(1.0), [5.0, 22.0, 5.6, 8.0, 17.0]);
    }

    #[test]
    fn a_place_with_flats_over_it() {
        let rm = rooms();
        let lot = plot(PlotKind::Shop, true);
        let all: Vec<FlatInfo> = flats().into_iter().filter(|f| f.storey == 1.0).collect();
        let plots = vec![lot.clone()];
        let view = view_of(&lot);
        let vf = viewed_flats(&plots, Some(all.as_slice()), Some(&view));

        // its ground floor is its rooms there but the flats' stair hall
        let rects = place_floor(&rm, W as f64, &lot, &vf, &row_of);
        let mut tiles = std::collections::HashSet::new();
        for r in &rects {
            let mut z = r.z;
            while z < r.z + r.d {
                let mut x = r.x;
                while x < r.x + r.w {
                    tiles.insert((x as i64, z as i64));
                    x += 1.0;
                }
                z += 1.0;
            }
        }
        assert_eq!(tiles.len(), 2 * 7 * 9);
        assert!(tiles.contains(&(5, 8)) && tiles.contains(&(21, 16)));
        assert!(
            !(tiles.contains(&(13, 12)) || tiles.contains(&(4, 12)) || tiles.contains(&(13, 17)))
        );
        assert_eq!(
            rects,
            vec![
                TileRect {
                    x: 5.0,
                    z: 8.0,
                    w: 7.0,
                    d: 9.0
                },
                TileRect {
                    x: 15.0,
                    z: 8.0,
                    w: 7.0,
                    d: 9.0
                }
            ]
        );

        // stays closed while its flats are open unless it may be shown itself; then the hall and the shop open
        let only3 = |p: f64| p == 3.0;
        let parts = closed_parts(&rm, W as f64, Some(&lot), &vf, Some(&only3), &row_of);
        assert_eq!(
            parts.iter().map(|p| (p.plot, p.storey)).collect::<Vec<_>>(),
            vec![(4.0, 1.0), (BUILDING, 0.0)]
        );
        assert!(in_closed(&parts, 8.5, 12.5, 0.0));
        assert!(!in_closed(&parts, 13.5, 12.5, 0.0));
        let or_shop = |p: f64| p == 3.0 || p == BUILDING;
        let parts = closed_parts(&rm, W as f64, Some(&lot), &vf, Some(&or_shop), &row_of);
        assert_eq!(parts.iter().map(|p| p.plot).collect::<Vec<_>>(), vec![4.0]);
    }
}
