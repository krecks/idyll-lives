//! Where a car is drawn between two snapshots (the renderer places it there each frame):
//! along the way it went (sim-core `snapshot::car::TRAIL`, its poses tick by tick over the last few steps), not on the
//! straight line between them. At a faster speed a step runs many ticks (at super speed up to 60, some 50 m of
//! driving): on the straight line a car cut across the bends and turns it took, onto the wrong side of the road and
//! into the cars beside it. At normal speed a step is a tick, its way has no point between two snapshots, and a car
//! goes from one to the next on the curve the way each faces says (`on_stretch`), as between the points of its way.

use crate::characters::rig::lerp_angle;
use client_base::pmath;
use client_base::snapshot_layout::{SnapshotLayout, TrailLayout};

/// A car's middle on the ground and which way it faces (rad, as the snapshot's yaw).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WayPose {
    pub x: f64,
    pub z: f64,
    pub yaw: f64,
}

/// A snapshot's way for one car: `n` points from float `at` of `snap`, `stride` apart, laid out as `fields`.
#[derive(Clone, Debug)]
pub struct Way<'a> {
    pub snap: &'a [f32],
    pub at: usize,
    pub n: usize,
    pub stride: usize,
    pub fields: TrailLayout,
}

impl<'a> Way<'a> {
    /// No way: the straight line from the snapshot before.
    pub fn none() -> Way<'static> {
        Way {
            snap: &[],
            at: 0,
            n: 0,
            stride: 4,
            fields: TrailLayout {
                t: 0.0,
                x: 1.0,
                z: 2.0,
                yaw: 3.0,
            },
        }
    }

    pub fn is_none(&self) -> bool {
        self.n == 0
    }

    fn at(&self, point: usize, field: f64) -> f64 {
        f64::from(self.snap[self.at + point * self.stride + field as usize])
    }
}

/// Car row `o`'s way in `snap` (`car.trail`, `car.trailLen`), or none in a layout without ways.
pub fn way_of<'a>(snap: &'a [f32], layout: &SnapshotLayout, o: usize) -> Way<'a> {
    let (Some(f), Some(base), Some(stride), Some(trail)) = (
        &layout.car,
        layout.trail_base,
        layout.trail_stride,
        &layout.trail,
    ) else {
        return Way::none();
    };
    let (Some(at), Some(len)) = (f.trail, f.trail_len) else {
        return Way::none();
    };
    Way {
        snap,
        n: snap[o + len as usize] as i32 as usize,
        stride: stride as usize,
        at: (base + f64::from(snap[o + at as usize] as i32) * stride) as usize,
        fields: trail.clone(),
    }
}

/// Where a car is at `r` steps from the newest snapshot (`curr`, at 0), `prev` being where the one `steps` before it had
/// it: from -`steps` to 0 along its `way` (its points after `prev`, then `curr`); past 0 (the next snapshot late) on along
/// the last stretch of it, as far as it goes in `ahead` steps at most.
pub fn pose_on_way(
    prev: WayPose,
    curr: WayPose,
    way: &Way,
    steps: f64,
    r: f64,
    ahead: f64,
) -> WayPose {
    let f = &way.fields;
    let n = way.n;
    let from = -steps.max(0.0);
    let t = r.max(from).min(if ahead > 0.0 { ahead } else { 0.0 });
    // The stretch `t` is on: from point `a` (-1: `prev`) to point `b` (`n`: `curr`), the points before `prev` left out.
    let mut a: i64 = -1;
    let mut b = 0usize;
    while b < n && way.at(b, f.t) <= from {
        b += 1;
    }
    while b < n && way.at(b, f.t) < t {
        a = b as i64;
        b += 1;
    }
    // (Past `curr`: on along the last stretch.)
    if t > 0.0 {
        b = n;
    }
    let ta = if a < 0 { from } else { way.at(a as usize, f.t) };
    let tb = if b >= n { 0.0 } else { way.at(b, f.t) };
    let [ax, az, ayaw] = if a < 0 {
        [prev.x, prev.z, prev.yaw]
    } else {
        [
            way.at(a as usize, f.x),
            way.at(a as usize, f.z),
            way.at(a as usize, f.yaw),
        ]
    };
    let [bx, bz, byaw] = if b >= n {
        [curr.x, curr.z, curr.yaw]
    } else {
        [way.at(b, f.x), way.at(b, f.z), way.at(b, f.yaw)]
    };
    let k = if tb > ta { (t - ta) / (tb - ta) } else { 1.0 };
    on_stretch([ax, az, ayaw], [bx, bz, byaw], k).unwrap_or(WayPose {
        x: ax + (bx - ax) * k,
        z: az + (bz - az) * k,
        yaw: lerp_angle(ayaw, byaw, k),
    })
}

/// The most either end of a stretch may face off the straight line between them (rad) for it to be drawn on a curve.
/// On a bend each end faces half its turn off that line: a tick's turn at 20 a second is up to some 17° on a tight
/// corner. Further off (stepping sideways, a jump, a step of many ticks round a junction) it stays the straight line.
const CURVE_MOST: f64 = 20.0 * std::f64::consts::PI / 180.0;

/// Where a car is `k` of the way from pose `a` to `b` ([x, z, yaw]; past 1, on beyond `b`) on a bend: on the curve
/// leaving `a` and reaching `b` the way each faces (a cubic Hermite), facing along it. On the straight line between them
/// it slid sideways as its nose turned from one to the other. None: not a bend (`CURVE_MOST`), the straight line.
fn on_stretch(a: [f64; 3], b: [f64; 3], k: f64) -> Option<WayPose> {
    use crate::characters::rig::wrap_angle;
    let (dx, dz) = (b[0] - a[0], b[1] - a[1]);
    let len = pmath::hypot(dx, dz);
    if len < 1e-6 {
        return None;
    }
    let chord = pmath::atan2(dx, dz);
    // (Backing up it goes the other way from where it faces.)
    let back = if wrap_angle(chord - a[2]).abs() > std::f64::consts::FRAC_PI_2 {
        std::f64::consts::PI
    } else {
        0.0
    };
    let (ya, yb) = (a[2] + back, b[2] + back);
    if wrap_angle(chord - ya).abs() > CURVE_MOST || wrap_angle(chord - yb).abs() > CURVE_MOST {
        return None;
    }
    let (ma, mb) = (
        [len * pmath::sin(ya), len * pmath::cos(ya)],
        [len * pmath::sin(yb), len * pmath::cos(yb)],
    );
    if k >= 1.0 {
        // (Past `b`: on the way it faces there.)
        let on = k - 1.0;
        return Some(WayPose {
            x: b[0] + mb[0] * on,
            z: b[1] + mb[1] * on,
            yaw: b[2],
        });
    }
    let (k2, k3) = (k * k, k * k * k);
    let (h00, h10, h01, h11) = (
        2.0 * k3 - 3.0 * k2 + 1.0,
        k3 - 2.0 * k2 + k,
        -2.0 * k3 + 3.0 * k2,
        k3 - k2,
    );
    // (Their slopes: the way it goes there.)
    let (d00, d10, d11) = (
        6.0 * k2 - 6.0 * k,
        3.0 * k2 - 4.0 * k + 1.0,
        3.0 * k2 - 2.0 * k,
    );
    let (gx, gz) = (
        d00 * (a[0] - b[0]) + d10 * ma[0] + d11 * mb[0],
        d00 * (a[1] - b[1]) + d10 * ma[1] + d11 * mb[1],
    );
    // (Kept on the same turn as the ends', as the straight line's `lerp_angle` keeps it.)
    let near = lerp_angle(a[2], b[2], k);
    Some(WayPose {
        x: h00 * a[0] + h10 * ma[0] + h01 * b[0] + h11 * mb[0],
        z: h00 * a[1] + h10 * ma[1] + h01 * b[1] + h11 * mb[1],
        yaw: near + wrap_angle(pmath::atan2(gx, gz) - back - near),
    })
}
