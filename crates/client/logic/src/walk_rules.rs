//! Walk mode steering: a port of web/src/game/walk.ts:13-69 (W0-108).

use client_base::pmath;
use client_base::snapshot_layout::SnapshotLayout;
use std::f64::consts::PI;

/// How far ahead of the walker each steer aims (tiles): far enough to keep walking between steers.
pub const AHEAD: f64 = 1.2;
/// How often a held key steers again (ms).
pub const STEER_MS: f64 = 150.0;
/// A/D's turn (rad/s).
pub const TURN: f64 = (120.0 * PI) / 180.0;
/// A drag's look (rad per CSS px).
pub const LOOK: f64 = 0.005;
pub const PITCH_MOST: f64 = PI / 3.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WalkKey {
    W,
    A,
    S,
    D,
    Q,
    E,
}

/// The keys that move (F, besides, uses or talks).
pub const WALK_KEYS: [WalkKey; 6] = [
    WalkKey::W,
    WalkKey::A,
    WalkKey::S,
    WalkKey::D,
    WalkKey::Q,
    WalkKey::E,
];

/// The way the held keys walk (unit, game x/z), or None standing; and the turn (-1 left, 1 right, 0).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MoveDir {
    pub dir: Option<[f64; 2]>,
    pub turn: f64,
}

/// The way the held keys walk (unit, game x/z), or null standing; and the turn (-1 left, 1 right, 0).
pub fn move_dir(held: &[WalkKey], heading: f64) -> MoveDir {
    let h = |k: WalkKey| if held.contains(&k) { 1.0 } else { 0.0 };
    let ahead = h(WalkKey::W) - h(WalkKey::S);
    // (Game z is the engine's -z: to the right of the heading is -π/2, so D turns the heading down.)
    let side = h(WalkKey::E) - h(WalkKey::Q);
    let turn = h(WalkKey::D) - h(WalkKey::A);
    let (fx, fz) = (pmath::cos(heading), pmath::sin(heading));
    let (rx, rz) = (fz, -fx);
    let x = fx * ahead + rx * side;
    let z = fz * ahead + rz * side;
    let len = pmath::hypot(x, z);
    MoveDir {
        dir: if len > 0.0 {
            Some([x / len, z / len])
        } else {
            None
        },
        turn,
    }
}

/// Resident `id`'s snapshot row and where they stand (tiles), or None when not on the map (away at work, gone).
pub fn where_is(snap: &[f32], layout: &SnapshotLayout, id: f64) -> Option<(usize, f32, f32)> {
    let count = snap[layout.header.sim_count as usize] as usize;
    for i in 0..count {
        let o = layout.header_len as usize + i * layout.sim_stride as usize;
        if snap[o + layout.sim.id as usize] as f64 == id {
            return if snap[o + layout.sim.away as usize] != 0.0 {
                None
            } else {
                Some((
                    i,
                    snap[o + layout.sim.x as usize],
                    snap[o + layout.sim.z as usize],
                ))
            };
        }
    }
    None
}

/// Whether (`x`, `z`) is within `reach` tiles of `me` and within 30° of the way they face (`heading`).
pub fn in_front(me: (f64, f64), heading: f64, x: f64, z: f64, reach: f64) -> bool {
    let (dx, dz) = (x - me.0, z - me.1);
    let d = pmath::hypot(dx, dz);
    d <= reach
        && (d < 0.3
            || (dx * pmath::cos(heading) + dz * pmath::sin(heading)) / d >= pmath::cos(PI / 6.0))
}

/// Whether a wall stands across the way from (`ax`, `az`) to (`bx`, `bz`) (tiles), by `wall_between` of each pair of
/// neighbouring tiles it passes; a diagonal step is blocked only when both ways round it are.
pub fn wall_on_line(
    ax: f64,
    az: f64,
    bx: f64,
    bz: f64,
    wall_between: &dyn Fn(f64, f64, f64, f64) -> bool,
) -> bool {
    let steps = (pmath::hypot(bx - ax, bz - az) / 0.1).ceil();
    let (mut px, mut pz) = (ax.floor(), az.floor());
    let mut i = 1.0;
    while i <= steps {
        let (cx, cz) = (
            (ax + ((bx - ax) * i) / steps).floor(),
            (az + ((bz - az) * i) / steps).floor(),
        );
        i += 1.0;
        if cx == px && cz == pz {
            continue;
        }
        if cx != px && cz != pz {
            if (wall_between(px, pz, cx, pz) || wall_between(cx, pz, cx, cz))
                && (wall_between(px, pz, px, cz) || wall_between(px, cz, cx, cz))
            {
                return true;
            }
        } else if wall_between(px, pz, cx, cz) {
            return true;
        }
        (px, pz) = (cx, cz);
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use WalkKey::*;

    fn near(v: Option<[f64; 2]>, x: f64, z: f64) {
        let v = v.unwrap();
        assert!((v[0] - x).abs() < 0.005);
        assert!((v[1] - z).abs() < 0.005);
    }

    #[test]
    fn w_s_walk_along_the_heading_q_e_across_it() {
        near(move_dir(&[W], 0.0).dir, 1.0, 0.0);
        near(move_dir(&[S], 0.0).dir, -1.0, 0.0);
        near(move_dir(&[E], 0.0).dir, 0.0, -1.0);
        near(move_dir(&[Q], 0.0).dir, 0.0, 1.0);
        near(move_dir(&[W], PI / 2.0).dir, 0.0, 1.0);
        near(
            move_dir(&[W, E], 0.0).dir,
            std::f64::consts::FRAC_1_SQRT_2,
            -std::f64::consts::FRAC_1_SQRT_2,
        );
    }

    #[test]
    fn nothing_held_or_opposites_stands_a_d_only_turn() {
        assert_eq!(move_dir(&[], 0.0).dir, None);
        assert_eq!(move_dir(&[W, S], 0.0).dir, None);
        assert_eq!(
            move_dir(&[A], 0.0),
            MoveDir {
                dir: None,
                turn: -1.0
            }
        );
        assert_eq!(move_dir(&[D], 0.0).turn, 1.0);
    }

    #[test]
    fn a_wall_on_the_line_is_in_the_way_a_corner_only_when_both_ways_round_are() {
        // A wall between tiles x 2 and 3 (any z).
        let wall = |ax: f64, _: f64, bx: f64, _: f64| ax.max(bx) == 3.0 && ax != bx;
        assert!(wall_on_line(2.5, 0.5, 3.5, 0.5, &wall));
        assert!(!wall_on_line(0.5, 0.5, 2.9, 1.5, &wall));
        assert!(!wall_on_line(3.2, 0.5, 3.8, 5.5, &wall));
        // Diagonally through a corner: one way round open, so not blocked.
        let corner = |ax: f64, az: f64, bx: f64, bz: f64| {
            ax != bx && ax.max(bx) == 1.0 && az == 0.0 && bz == 0.0
        };
        assert!(!wall_on_line(0.9, 0.9, 1.1, 1.1, &corner));
    }

    #[test]
    fn f_reaches_whoever_is_in_front_near_enough() {
        let me = (0.0, 0.0);
        assert!(in_front(me, 0.0, 1.5, 0.3, 2.5));
        assert!(!in_front(me, 0.0, 1.5, 1.5, 2.5));
        assert!(!in_front(me, 0.0, -1.0, 0.0, 2.5));
        assert!(!in_front(me, 0.0, 3.0, 0.0, 2.5));
        assert!(in_front(me, PI / 2.0, 0.0, 2.0, 2.5));
    }
}
