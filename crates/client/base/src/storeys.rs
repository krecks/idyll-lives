//! Storey rows and object helpers.

use crate::js;
use crate::snapshot_layout::SnapshotLayout;

/// A float of the snapshot, as `snapshot[i]` reads it: past the end (or a NaN/fractional index) is `undefined`, `None`.
fn at(snapshot: &[f32], i: f64) -> Option<f64> {
    if i >= 0.0 && i.fract() == 0.0 && i < snapshot.len() as f64 {
        Some(snapshot[i as usize] as f64)
    } else {
        None
    }
}

/// `v | 0` of a possibly missing element (`undefined | 0` is 0).
fn or_zero(v: Option<f64>) -> f64 {
    js::to_int32(v.unwrap_or(f64::NAN)) as f64
}

/// The newest thing (highest object id) a resident in `snapshot` uses or walks to, -1 if none. Ids
/// are never reused (sim-core `next_object_id`), so one above the highest the main thread was sent
/// is a thing it hasn't heard of yet (the sim worker then sends the world at once).
pub fn newest_object_used(snapshot: &[f32], layout: &SnapshotLayout) -> f64 {
    let mut newest = -1.0_f64;
    let count = or_zero(at(snapshot, layout.header.sim_count));
    let mut i = 0.0;
    while i < count {
        let v = or_zero(at(
            snapshot,
            layout.header_len + i * layout.sim_stride + layout.sim.object,
        ));
        newest = newest.max(v);
        i += 1.0;
    }
    newest
}

/// Rows of the town itself (the ground storey; see `WorldStructure.storeyDepth`).
pub fn ground_depth(world: &StoreyLayout) -> f64 {
    world.storey_depth.unwrap_or(world.depth)
}

/// What `storey_of_row` and `storey_row` need of a world.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct StoreyLayout {
    pub depth: f64,
    pub storey_depth: Option<f64>,
    pub storeys: Option<f64>,
    pub basement: Option<f64>,
}

/// Whether the lot holds more than the ground's rows (storeys above, or a basement).
fn layered(world: &StoreyLayout) -> bool {
    (world.storeys.unwrap_or(1.0) > 1.0 || world.basement.is_some()) && ground_depth(world) > 0.0
}

/// The storey a lot row is on (0: the ground, -1: the basement).
pub fn storey_of_row(world: &StoreyLayout, z: f64) -> f64 {
    if !layered(world) {
        return 0.0;
    }
    let k = 0.0_f64.max((z / ground_depth(world)).floor());
    match world.basement {
        Some(b) if k >= b => {
            if k == b {
                -1.0
            } else {
                k - 1.0
            }
        }
        _ => k,
    }
}

/// The first lot row of storey `k` (the basement: -1).
pub fn storey_row(world: &StoreyLayout, k: f64) -> f64 {
    if !layered(world) {
        return 0.0;
    }
    let b = world.basement;
    let block = if k < 0.0 {
        b.unwrap_or(0.0)
    } else if b.is_some_and(|b| k >= b) {
        k + 1.0
    } else {
        k
    };
    block * ground_depth(world)
}

/// The lowest storey: -1 with a basement, else 0 (the ground).
pub fn lowest_storey(basement: Option<f64>) -> f64 {
    if basement.is_some() { -1.0 } else { 0.0 }
}

/// Whether storey `k` shows while storey `view` is in view: the ground up to it, or (viewing the
/// basement) the basement alone.
pub fn storey_shown(k: f64, view: f64) -> bool {
    if view < 0.0 {
        k == view
    } else {
        k >= 0.0 && k <= view
    }
}

/// Whether storey `k` stands with its walls up whatever the wall mode while storey `view` is in view: one under it
/// (from the ground up), which the storey in view stands on, seen as from outside; only that one is cut away or down.
pub fn walls_up(k: f64, view: f64) -> bool {
    (0.0..view).contains(&k)
}

/// How far an object can stand off the middle of its footprint (centimetres per axis; sim-core `MAX_OFFSET`).
pub const MAX_OFFSET: f64 = 50.0;

/// Where an object's middle stands (tiles): the middle of its footprint, moved by its `offset`.
pub fn object_centre(x: f64, z: f64, w: f64, d: f64, offset: Option<[f64; 2]>) -> (f64, f64) {
    let [ox, oz] = offset.unwrap_or([0.0, 0.0]);
    (x + w / 2.0 + ox / 100.0, z + d / 2.0 + oz / 100.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::snapshot_layout::{HeaderLayout, SimLayout};

    fn layout() -> SnapshotLayout {
        SnapshotLayout {
            header_len: 2.0,
            sim_stride: 3.0,
            header: HeaderLayout {
                sim_count: 0.0,
                ..Default::default()
            },
            sim: SimLayout {
                id: 0.0,
                x: 1.0,
                object: 2.0,
                ..Default::default()
            },
            ..Default::default()
        }
    }

    /// A snapshot of residents using these things (-1: none), with a stale row past the count.
    fn snapshot(objects: &[i32]) -> Vec<f32> {
        let mut v = vec![objects.len() as f32, 0.0];
        for (id, o) in objects.iter().enumerate() {
            v.extend([id as f32, 0.0, *o as f32]);
        }
        v.extend([0.0, 0.0, 99.0]);
        v
    }

    #[test]
    fn the_highest_id_any_resident_uses_or_walks_to() {
        assert_eq!(
            newest_object_used(&snapshot(&[4, -1, 17, 9]), &layout()),
            17.0
        );
    }

    #[test]
    fn none_is_minus_one() {
        assert_eq!(newest_object_used(&snapshot(&[-1, -1]), &layout()), -1.0);
        assert_eq!(newest_object_used(&snapshot(&[]), &layout()), -1.0);
    }

    #[test]
    fn storey_rows() {
        let w = StoreyLayout {
            depth: 40.0,
            storey_depth: Some(10.0),
            storeys: Some(3.0),
            basement: Some(1.0),
        };
        assert_eq!(storey_of_row(&w, 5.0), 0.0);
        assert_eq!(storey_of_row(&w, 15.0), -1.0);
        assert_eq!(storey_of_row(&w, 25.0), 1.0);
        assert_eq!(storey_row(&w, -1.0), 10.0);
        assert_eq!(storey_row(&w, 0.0), 0.0);
        assert_eq!(storey_row(&w, 1.0), 20.0);
        // Recorded values.
        assert_eq!(
            [35.0, 39.5, -1.0].map(|z| storey_of_row(&w, z)),
            [2.0, 2.0, 0.0]
        );
        assert_eq!(storey_row(&w, 2.0), 30.0);
        let flat = StoreyLayout {
            depth: 10.0,
            ..Default::default()
        };
        assert_eq!(storey_of_row(&flat, 25.0), 0.0);
        assert_eq!(storey_row(&flat, 2.0), 0.0);
        assert_eq!(ground_depth(&w), 10.0);
        assert_eq!(ground_depth(&flat), 10.0);
    }

    #[test]
    fn shown_and_centre() {
        assert_eq!(lowest_storey(Some(2.0)), -1.0);
        assert_eq!(lowest_storey(None), 0.0);
        assert!(
            storey_shown(1.0, 2.0)
                && !storey_shown(3.0, 2.0)
                && !storey_shown(0.0, -1.0)
                && storey_shown(-1.0, -1.0)
        );
        assert!(
            walls_up(0.0, 1.0)
                && walls_up(1.0, 2.0)
                && !walls_up(1.0, 1.0)
                && !walls_up(0.0, 0.0)
                && !walls_up(-1.0, 0.0)
                && !walls_up(-1.0, -1.0)
        );
        assert_eq!(
            object_centre(2.0, 3.0, 2.0, 4.0, Some([50.0, -50.0])),
            (3.5, 4.5)
        );
        assert_eq!(object_centre(2.0, 3.0, 2.0, 4.0, None), (3.0, 5.0));
        assert_eq!(
            object_centre(1.0, 1.0, 1.0, 1.0, Some([120.0, -0.3])),
            (2.7, 1.497)
        );
    }
}
