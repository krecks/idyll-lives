//! Picking (`pc/picking.ts`, `shared/buildingPick.ts`; inventory tools.md 1): analytic, on the CPU, in the client
//! worker beside the picture (section 1.1: plain calls, no mirror). A ray from the game camera through the pointer
//! (`client_scene::camera::GameCamera::ray`) meets the floor of the storey in view, the placed things' boxes (what is
//! drawn of each; a wall item that went with its wall is skipped, and so is the thing in hand) and the items' boxes
//! (a plate on a table is picked before the table). Residents are picked by the game on screen (`project`); a lot's
//! building by its footprint's prism (`building_at`). The last ray is kept for the drags that follow a pick.
//!
//! The world is drawn in render rows: an upper storey's lot rows lie over the ground's (shifted back by `row_of`)
//! and lifted by a storey's height, so what is answered in lot rows is shifted forth again.

use client_base::lens::WALL_HEIGHT;
use client_base::render_types::{GroundPoint, PickResult};

pub type V3 = [f64; 3];

/// A plate counts as on what it stands on when it is no farther than this along the ray (m).
pub const ITEM_REACH: f64 = 0.3;
/// The most storeys a lot with a look closed stands (`townBuildings.ts` `MOST_STOREYS`).
pub const MOST_STOREYS: f64 = 3.0;

/// A placed thing's box as drawn (`LotContents.placed`): its tiles' rectangle, its storey's floor `y0`, how high its
/// bottom is (a wall's or the ceiling's things) and its top.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PickBox {
    pub id: f64,
    pub min_x: f64,
    pub min_z: f64,
    pub max_x: f64,
    pub max_z: f64,
    pub y0: f64,
    pub bottom: f64,
    pub height: f64,
    /// Not picked (a wall item gone with its wall, the thing in hand).
    pub hidden: bool,
}

/// How picking reads the storeys (`PickView`): the storey in view, and the first lot row of each.
pub trait Storeys {
    fn storey(&self) -> f64;
    fn storey_of(&self, z: f64) -> f64;
    fn row_of(&self, k: f64) -> f64;
}

/// One storey, the ground's rows (the M0 lot).
pub struct Ground;

impl Storeys for Ground {
    fn storey(&self) -> f64 {
        0.0
    }
    fn storey_of(&self, _: f64) -> f64 {
        0.0
    }
    fn row_of(&self, _: f64) -> f64 {
        0.0
    }
}

/// The last pick's ray (game space, render rows; `dir` of unit length).
#[derive(Clone, Copy, Debug)]
pub struct Picker {
    pub origin: V3,
    pub dir: V3,
}

impl Default for Picker {
    fn default() -> Picker {
        Picker {
            origin: [0.0; 3],
            dir: [0.0, -1.0, 0.0],
        }
    }
}

impl Picker {
    /// What the ray (`origin`, `dir`) meets: the floor in view (lot rows), the nearest box of `placed`, the nearest
    /// item of `items` no farther than `ITEM_REACH` past that box. The ray is kept.
    pub fn pick(
        &mut self,
        origin: V3,
        dir: V3,
        view: &dyn Storeys,
        placed: &[PickBox],
        items: &[PickBox],
    ) -> PickResult {
        (self.origin, self.dir) = (origin, dir);
        let (o, d) = (origin, dir);
        let storey = view.storey();
        let floor = storey * WALL_HEIGHT;
        let ground = (d[1] < -1e-6 && o[1] > floor).then(|| {
            let t = (floor - o[1]) / d[1];
            GroundPoint {
                x: o[0] + d[0] * t,
                z: o[2] + d[2] * t + view.row_of(storey),
            }
        });
        let mut object_id = None;
        let mut nearest = f64::INFINITY;
        for p in placed.iter().filter(|p| !p.hidden) {
            let t = ray_box(
                o,
                d,
                [p.min_x, p.y0 + p.bottom, p.min_z],
                [p.max_x, p.y0 + p.height, p.max_z],
            );
            if t < nearest {
                nearest = t;
                object_id = Some(p.id);
            }
        }
        let mut item_id = None;
        let mut nearest_item = f64::INFINITY;
        for p in items.iter().filter(|p| !p.hidden) {
            let t = ray_box(
                o,
                d,
                [p.min_x, p.y0, p.min_z],
                [p.max_x, p.y0 + p.height, p.max_z],
            );
            if t < nearest_item && t <= nearest + ITEM_REACH {
                nearest_item = t;
                item_id = Some(p.id);
            }
        }
        PickResult {
            ground,
            object_id,
            item_id: Some(item_id),
        }
    }

    /// Where the last ray meets the level `height` m above the floor in view (lot rows).
    pub fn pick_plane(&self, height: f64, view: &dyn Storeys) -> Option<[f64; 2]> {
        let (o, d) = (self.origin, self.dir);
        let storey = view.storey();
        let y = storey * WALL_HEIGHT + height;
        if d[1] > -1e-6 || o[1] <= y {
            return None;
        }
        let t = (y - o[1]) / d[1];
        Some([o[0] + d[0] * t, o[2] + d[2] * t + view.row_of(storey)])
    }

    /// Where the last ray meets wall line `line` (`h`: lot z, else x; in `storey_row`'s storey's rows): along it,
    /// and the height above that storey's floor.
    pub fn pick_on_wall(
        &self,
        h: bool,
        line: f64,
        storey_row: f64,
        view: &dyn Storeys,
    ) -> Option<[f64; 2]> {
        let (o, d) = (self.origin, self.dir);
        let k = view.storey_of(storey_row);
        let shift = view.row_of(k);
        let plane = if h { line - shift } else { line };
        let across = if h { d[2] } else { d[0] };
        if across.abs() < 1e-6 {
            return None;
        }
        let t = (plane - if h { o[2] } else { o[0] }) / across;
        if t <= 0.0 {
            return None;
        }
        let along = if h {
            o[0] + d[0] * t
        } else {
            o[2] + d[2] * t + shift
        };
        Some([along, o[1] + d[1] * t - k * WALL_HEIGHT])
    }
}

/// Thing `id`'s box as drawn: its height and how high its bottom is.
pub fn object_box(placed: &[PickBox], id: f64) -> Option<(f64, f64)> {
    placed
        .iter()
        .find(|p| p.id == id)
        .map(|p| (p.height, p.bottom))
}

/// Ray against an axis-aligned box (slab test): the distance along the ray to where it enters (0 inside), or
/// infinity.
pub fn ray_box(o: V3, d: V3, lo: V3, hi: V3) -> f64 {
    let (mut t_min, mut t_max) = (0.0f64, f64::INFINITY);
    for axis in 0..3 {
        if d[axis].abs() < 1e-9 {
            if o[axis] < lo[axis] || o[axis] > hi[axis] {
                return f64::INFINITY;
            }
            continue;
        }
        let mut t0 = (lo[axis] - o[axis]) / d[axis];
        let mut t1 = (hi[axis] - o[axis]) / d[axis];
        if t0 > t1 {
            std::mem::swap(&mut t0, &mut t1);
        }
        t_min = t_min.max(t0);
        t_max = t_max.min(t1);
        if t_min > t_max {
            return f64::INFINITY;
        }
    }
    t_min
}

/// Whether (`x`, `z`) is inside `poly` (even-odd).
fn inside_poly(poly: &[[f64; 2]], x: f64, z: f64) -> bool {
    let mut inside = false;
    let mut j = poly.len() - 1;
    for i in 0..poly.len() {
        let ([xi, zi], [xj, zj]) = (poly[i], poly[j]);
        if (zi > z) != (zj > z) && x < (xj - xi) * (z - zi) / (zj - zi) + xi {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// How tall a lot's house stands to its walls' top (m): its own storeys (`wall` m each), or a lot with a look closed
/// (a named place's, a flats building's) as the street draws it: its real storeys (`storey` m each, at most
/// `MOST_STOREYS`).
pub fn lot_walls_height(storeys: Option<f64>, look: bool, wall: f64, storey: f64) -> f64 {
    if look {
        storeys.unwrap_or(1.0).round().clamp(1.0, MOST_STOREYS) * storey
    } else {
        storeys.unwrap_or(1.0) * wall
    }
}

/// A rectangle `[x0, z0, x1, z1]` as a footprint.
pub fn rect_footprint(x0: f64, z0: f64, x1: f64, z1: f64) -> [[f64; 2]; 4] {
    [[x0, z0], [x1, z0], [x1, z1], [x0, z1]]
}

/// The distance along the ray (`o`, `d`) to where it enters the prism over `poly` from `y0` to `y1` (0 when it
/// starts inside), or infinity when it misses.
pub fn ray_prism(o: V3, d: V3, poly: &[[f64; 2]], y0: f64, y1: f64) -> f64 {
    if poly.len() < 3 {
        return f64::INFINITY;
    }
    // (The stretch of the ray between the two heights.)
    let (mut t0, mut t1) = (0.0, f64::INFINITY);
    if d[1].abs() < 1e-9 {
        if o[1] < y0 || o[1] > y1 {
            return f64::INFINITY;
        }
    } else {
        let mut a = (y0 - o[1]) / d[1];
        let mut b = (y1 - o[1]) / d[1];
        if a > b {
            std::mem::swap(&mut a, &mut b);
        }
        t0 = a.max(0.0);
        t1 = b;
        if t1 < t0 {
            return f64::INFINITY;
        }
    }
    // (Already over the footprint where that stretch starts: in through the top, or the bottom.)
    if inside_poly(poly, o[0] + d[0] * t0, o[2] + d[2] * t0) {
        return t0;
    }
    // (Else in through a wall: the nearest edge crossed within the stretch.)
    let mut best = f64::INFINITY;
    for i in 0..poly.len() {
        let [ax, az] = poly[i];
        let [bx, bz] = poly[(i + 1) % poly.len()];
        let (ex, ez) = (bx - ax, bz - az);
        let den = d[0] * ez - d[2] * ex;
        if den.abs() < 1e-12 {
            continue;
        }
        let (px, pz) = (ax - o[0], az - o[2]);
        let t = (px * ez - pz * ex) / den;
        let s = (px * d[2] - pz * d[0]) / den;
        if (0.0..=1.0).contains(&s) && t >= t0 && t <= t1 && t < best {
            best = t;
        }
    }
    best
}

/// A lot's building for `building_at`: its plot, footprint and the heights its prism spans.
pub struct Building<'a> {
    pub plot: f64,
    pub footprint: &'a [[f64; 2]],
    pub y0: f64,
    pub y1: f64,
}

/// The building the ray meets first (`PCR.buildingAt`): None where the viewed lot's own ground (`ground`, its
/// distance along the ray) is nearer, or nothing is met.
pub fn building_at(o: V3, d: V3, buildings: &[Building], ground: Option<f64>) -> Option<f64> {
    let mut best = (f64::INFINITY, None);
    for b in buildings {
        let t = ray_prism(o, d, b.footprint, b.y0, b.y1);
        if t < best.0 {
            best = (t, Some(b.plot));
        }
    }
    match ground {
        Some(g) if g < best.0 => None,
        _ => best.1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn norm(x: f64, y: f64, z: f64) -> V3 {
        let l = (x * x + y * y + z * z).sqrt();
        [x / l, y / l, z / l]
    }

    fn close(a: f64, b: f64, digits: i32) {
        // (bun's toBeCloseTo: |a - b| < 10^-digits / 2.)
        assert!((a - b).abs() < 10f64.powi(-digits) / 2.0, "{a} vs {b}");
    }

    // web/tests/buildingPick.test.ts, the same cases and values.
    #[test]
    fn a_ray_down_at_a_tall_roof_meets_it_short_of_the_ground_behind_it() {
        let b = rect_footprint(10.0, -5.0, 20.0, 5.0);
        let o = [-15.0, 42.0, 0.0];
        let d = norm(30.0, -30.0, 0.0);
        let t = ray_prism(o, d, &b, 0.0, 12.0);
        close(t, 30.0 * std::f64::consts::SQRT_2, 3);
        assert!(t < -o[1] / d[1]);
    }

    #[test]
    fn a_flatter_ray_in_through_the_wall_facing_it() {
        let b = rect_footprint(10.0, -5.0, 20.0, 5.0);
        let o = [-15.0, 14.0, 0.0];
        let d = norm(25.0, -5.0, 0.0);
        let t = ray_prism(o, d, &b, 0.0, 12.0);
        close(o[0] + d[0] * t, 10.0, 3);
        close(o[1] + d[1] * t, 9.0, 3);
    }

    #[test]
    fn in_through_the_top() {
        let b = rect_footprint(10.0, -5.0, 20.0, 5.0);
        close(
            ray_prism([15.0, 30.0, 0.0], [0.0, -1.0, 0.0], &b, 0.0, 12.0),
            18.0,
            6,
        );
    }

    #[test]
    fn a_miss_past_the_side_or_over_the_roof() {
        let b = rect_footprint(10.0, -5.0, 20.0, 5.0);
        let inf = f64::INFINITY;
        assert_eq!(
            ray_prism([0.0, 5.0, 20.0], norm(1.0, 0.0, 0.0), &b, 0.0, 12.0),
            inf
        );
        assert_eq!(
            ray_prism([0.0, 20.0, 0.0], norm(1.0, 0.0, 0.0), &b, 0.0, 12.0),
            inf
        );
        assert_eq!(
            ray_prism([0.0, 30.0, 0.0], norm(0.0, -1.0, 1.0), &b, 0.0, 12.0),
            inf
        );
    }

    #[test]
    fn an_ls_notch_is_no_building() {
        let l = [
            [0.0, 0.0],
            [10.0, 0.0],
            [10.0, 5.0],
            [5.0, 5.0],
            [5.0, 10.0],
            [0.0, 10.0],
        ];
        let down = [0.0, -1.0, 0.0];
        assert_eq!(
            ray_prism([8.0, 20.0, 8.0], down, &l, 0.0, 6.0),
            f64::INFINITY
        );
        close(ray_prism([2.0, 20.0, 8.0], down, &l, 0.0, 6.0), 14.0, 6);
        close(
            ray_prism([20.0, 3.0, 8.0], [-1.0, 0.0, 0.0], &l, 0.0, 6.0),
            15.0,
            6,
        );
    }

    #[test]
    fn a_lots_house_its_own_storeys_a_look_its_real_storeys_at_most_three() {
        close(lot_walls_height(None, false, 2.8, 3.0), 2.8, 6);
        close(lot_walls_height(Some(2.0), false, 2.8, 3.0), 5.6, 6);
        close(lot_walls_height(Some(1.0), true, 2.8, 3.0), 3.0, 6);
        close(lot_walls_height(Some(2.0), true, 2.8, 3.0), 6.0, 6);
        close(lot_walls_height(Some(5.0), true, 2.8, 3.0), 9.0, 6);
    }

    /// Two storeys, the upper's rows from 20.
    struct Two;
    impl Storeys for Two {
        fn storey(&self) -> f64 {
            1.0
        }
        fn storey_of(&self, z: f64) -> f64 {
            if z >= 20.0 { 1.0 } else { 0.0 }
        }
        fn row_of(&self, k: f64) -> f64 {
            k * 20.0
        }
    }

    /// The TS `Picker` in bun (a stub camera giving this ray, the upper storey in view, these boxes; goldens from
    /// `golden_picking.ts` beside this file).
    #[test]
    fn picks_as_the_ts_picker_does() {
        let o = [2.0, 12.0, -6.0];
        let d = norm(1.0, -2.0, 1.5);
        let placed = [
            PickBox {
                id: 1.0,
                min_x: 5.5,
                min_z: -1.0,
                max_x: 7.0,
                max_z: 1.0,
                y0: 2.8,
                bottom: 0.0,
                height: 0.8,
                hidden: false,
            },
            PickBox {
                id: 2.0,
                min_x: 5.5,
                min_z: -0.7,
                max_x: 6.0,
                max_z: 0.0,
                y0: 2.8,
                bottom: 1.5,
                height: 2.0,
                hidden: false,
            },
            PickBox {
                id: 3.0,
                min_x: 3.0,
                min_z: -3.0,
                max_x: 7.0,
                max_z: 3.0,
                y0: 2.8,
                bottom: 0.0,
                height: 0.5,
                hidden: true,
            },
        ];
        let items = [
            PickBox {
                id: 9.0,
                min_x: 5.4,
                min_z: -0.8,
                max_x: 6.0,
                max_z: 0.0,
                y0: 4.9,
                bottom: 0.0,
                height: 0.1,
                hidden: false,
            },
            PickBox {
                id: 8.0,
                min_x: 0.0,
                min_z: -9.0,
                max_x: 1.0,
                max_z: -8.0,
                y0: 2.8,
                bottom: 0.0,
                height: 0.1,
                hidden: false,
            },
        ];
        let mut p = Picker::default();
        let r = p.pick(o, d, &Two, &placed, &items);
        let g = r.ground.unwrap();
        close(g.x, 6.6, 9);
        close(g.z, 20.9, 9);
        assert_eq!(r.object_id, Some(2.0));
        assert_eq!(r.item_id, Some(Some(9.0)));
        let plane = p.pick_plane(0.5, &Two).unwrap();
        close(plane[0], 6.35, 9);
        close(plane[1], 20.525, 9);
        let wall = p.pick_on_wall(true, 21.0, 22.0, &Two).unwrap();
        close(wall[0], 6.666666666666666, 9);
        close(wall[1], -0.13333333333333197, 9);
        assert_eq!(p.pick_on_wall(false, 1.0, 0.0, &Two), None);
        assert_eq!(object_box(&placed, 2.0), Some((2.0, 1.5)));
    }
}
