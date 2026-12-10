//! A door leaf: its style, how it hangs on a jamb and the clearance it swings through.

pub(super) use super::*;

/// Point `p` (x, z) turned about y by `turn` radians about `pivot`.
pub(super) fn turn_y(p: P2, pivot: P2, turn: f64) -> P2 {
    let (c, s) = (pmath::cos(turn), pmath::sin(turn));
    let (dx, dz) = (p[0] - pivot[0], p[1] - pivot[1]);
    [pivot[0] + dx * c + dz * s, pivot[1] + dz * c - dx * s]
}

/// The point a turn about y carries `from` to `to` about.
pub(super) fn turn_about(from: P2, to: P2, turn: f64) -> P2 {
    let (c, s) = (pmath::cos(turn), pmath::sin(turn));
    let [rx, rz] = turn_y(from, [0.0, 0.0], turn);
    let (bx, bz) = (to[0] - rx, to[1] - rz);
    let a = 1.0 - c;
    let det = a * a + s * s;
    [(a * bx + s * bz) / det, (a * bz - s * bx) / det]
}

fn point_gap(p: P2, a: P2, b: P2) -> f64 {
    let (wx, wz) = (b[0] - a[0], b[1] - a[1]);
    let t = 0f64.max(1f64.min(((p[0] - a[0]) * wx + (p[1] - a[1]) * wz) / (wx * wx + wz * wz)));
    pmath::hypot(p[0] - a[0] - t * wx, p[1] - a[1] - t * wz)
}

fn segment_gap(a: P2, b: P2, c: P2, d: P2) -> f64 {
    let side = |o: P2, p: P2, q: P2| (p[0] - o[0]) * (q[1] - o[1]) - (p[1] - o[1]) * (q[0] - o[0]);
    if side(c, d, a) * side(c, d, b) < 0.0 && side(a, b, c) * side(a, b, d) < 0.0 {
        return 0.0;
    }
    point_gap(a, c, d)
        .min(point_gap(b, c, d))
        .min(point_gap(c, a, b))
        .min(point_gap(d, a, b))
}

/// How far a door leaf can swing open (a fraction of its quarter turn) and keep clear of `obstacles`.
pub(super) fn slant_clear(
    leaf: [P2; 2],
    knob: P2,
    pivot: P2,
    close: f64,
    obstacles: &[Obstacle],
) -> f64 {
    let mut open = 0.0;
    for deg in 0..=90 {
        let deg = deg as f64;
        let turn = close * (1.0 - deg / 90.0);
        let (a, b, k) = (
            turn_y(leaf[0], pivot, turn),
            turn_y(leaf[1], pivot, turn),
            turn_y(knob, pivot, turn),
        );
        for o in obstacles {
            let reach = o.r + LEAF_T / 2.0 + 0.01;
            if segment_gap(a, b, o.ends[0], o.ends[1]) < reach
                || point_gap(k, o.ends[0], o.ends[1]) < reach + 0.035
            {
                return open / 90.0;
            }
        }
        open = deg;
    }
    1.0
}

/// A door leaf, in a style: `panel`, `oak`, `halfGlass` or `glass`, `width` wide, laid by `put`.
pub(super) fn leaf(
    looks: &HouseLooks,
    style: Option<f64>,
    front: bool,
    scheme: &Scheme,
    mask: u32,
    head: f64,
    trim: &mut Geo,
    wood: &mut Geo,
    glass: &mut Geo,
    put: &Put,
    width: f64,
) {
    let def = looks.doors.get(style.unwrap_or(0.0) as usize);
    let leaf_kind = def.map_or(DoorLeaf::Panel, |d| d.leaf);
    let colour = def.and_then(|d| d.color.clone());
    for g in [&mut *trim, &mut *wood, &mut *glass] {
        g.cutting(Cut::Hide, mask, LOOK::All);
    }
    let paint = colour.clone().unwrap_or_else(|| {
        if front {
            scheme.accent.clone()
        } else {
            "#EDEAE2".into()
        }
    });
    let top = head - 0.03;
    let at = put.at;
    let faces: [&dyn Fn(f64, f64, f64) -> V3; 2] =
        [&|l, y, d| at(LEAF_T / 2.0 - d, y, l), &|l, y, d| {
            at(LEAF_T / 2.0 + d, y, l)
        }];
    if leaf_kind == DoorLeaf::Oak || leaf_kind == DoorLeaf::Panel {
        let (g, col) = if leaf_kind == DoorLeaf::Oak {
            (&mut *wood, colour.unwrap_or_else(|| OAK.into()))
        } else {
            (&mut *trim, paint)
        };
        g.color(&col, 1.0);
        for face in faces {
            board(
                g,
                face,
                0.0,
                width,
                0.01,
                top,
                LEAF_T / 2.0,
                "a0 a1 y1",
                "y0",
                None,
                None,
            );
        }
        g.color(&shade(&col, 1.08), 1.0);
        let mid = width / 2.0;
        for (y0, y1) in [(0.15, 0.95), (1.15, 1.95)] {
            for (l0, l1) in [(0.1, mid - 0.04), (mid + 0.04, width - 0.1)] {
                for face in faces {
                    board(
                        g,
                        &|l, y, d| face(l, y, LEAF_T / 2.0 + d),
                        l0,
                        l1,
                        y0,
                        y1,
                        0.01,
                        "",
                        "",
                        None,
                        None,
                    );
                }
            }
        }
    } else {
        let glass_from = if leaf_kind == DoorLeaf::HalfGlass {
            1.05
        } else {
            0.22
        };
        let stile = if leaf_kind == DoorLeaf::HalfGlass {
            0.1
        } else {
            0.08
        };
        trim.color(&paint, 1.0);
        for face in faces {
            board(
                trim,
                face,
                0.0,
                width,
                0.01,
                glass_from,
                LEAF_T / 2.0,
                "a0 a1 y1",
                "y0",
                None,
                None,
            );
            board(
                trim,
                face,
                0.0,
                stile,
                glass_from,
                top,
                LEAF_T / 2.0,
                "a0 a1 y1",
                "y0",
                None,
                None,
            );
            board(
                trim,
                face,
                width - stile,
                width,
                glass_from,
                top,
                LEAF_T / 2.0,
                "a0 a1 y1",
                "y0",
                None,
                None,
            );
            board(
                trim,
                face,
                stile,
                width - stile,
                top - 0.1,
                top,
                LEAF_T / 2.0,
                "y1",
                "a0 a1",
                None,
                None,
            );
            if leaf_kind == DoorLeaf::Glass {
                board(
                    trim,
                    face,
                    stile,
                    width - stile,
                    1.08,
                    1.12,
                    LEAF_T / 2.0,
                    "y1",
                    "a0 a1",
                    None,
                    None,
                );
            }
        }
        (put.pane)(glass, glass_from, top - 0.1, stile, width - stile);
    }
    // A brass handle on both faces, every arris eased.
    trim.color("#B39A62", 1.0);
    let was = trim.ease;
    trim.easing(EASE);
    (put.bx)(
        trim,
        -0.027,
        LEAF_T + 0.027,
        1.0,
        1.05,
        width - 0.12,
        width - 0.07,
        true,
    );
    trim.easing(was);
    trim.color(TRIM, 1.0);
}

/// A leaf hung on a jamb of its edge (`hang`).
#[derive(Clone, Copy)]
pub(super) struct Hung {
    pub(super) far: bool,
    pub(super) into: f64,
    pub(super) hinge: f64,
    pub(super) lo: f64,
    pub(super) hi: f64,
    pub(super) close: f64,
    pub(super) pivot: P2,
    pub(super) ahead: f64,
    pub(super) room: f64,
}
