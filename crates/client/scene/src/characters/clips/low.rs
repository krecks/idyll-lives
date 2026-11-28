//! Hands on low tops: seated at a coffee table on the kids' chair (`sitHandsLow` for a top less than `LOW_TOP` over
//! the seat), and kneeling at the train table (`STEP_IN`): a port of characters/clips/low.ts (S-03). Both in sizes,
//! as the street's: the top's height and distance are fixed, so each size is fitted to a body of its share `s` of the
//! reference skeleton's size, the object's metres divided by `s` giving the clip's; leant in as far as the hands
//! need (`lean_for`).

use super::dsl::{ClipDef, ClipOptions, PoseSpec, Vec3, cycle};
use super::garden::kneel_body;
use super::idle::{TAU, bump};
use super::ik::{ArmOptions, arm_ik, len, point_on, sub, wrist};
use super::seated::{SEAT_MOVE, SeatOptions, seated_body};
use super::street::{Fit, SHARES_177, Size, sizes};
use std::cell::Cell;
use std::sync::LazyLock;

/// From the shoulder to the palm's centre, a little short of straight (m, reference skeleton).
const ARM: f64 = 0.56;

/// The least lean (deg, up to `most`) of `make`'s body that brings each of `goals` (side, palm place) within reach,
/// all of it if they are out of reach.
fn lean_for(make: &dyn Fn(f64) -> PoseSpec, goals: &[(char, Vec3)], most: f64) -> f64 {
    let short = |lean: f64| -> f64 {
        let b = make(lean);
        goals
            .iter()
            .map(|(s, g)| len(sub(*g, point_on(&b, &format!("upperarm_{s}"), [0.0; 3]))) - ARM)
            .fold(f64::NEG_INFINITY, f64::max)
    };
    if short(0.0) <= 0.0 {
        return 0.0;
    }
    if short(most) > 0.0 {
        return most;
    }
    let (mut lo, mut hi) = (0.0, most);
    for _ in 0..14 {
        let mid = (lo + hi) / 2.0;
        if short(mid) > 0.0 {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    hi
}

// --- seated at a low top -------------------------------------------------------------------------

/// A top this low over the seat (m, for a body of the reference height) is reached with `sitHandsLow`. The one such:
/// the kids' chair (0.31 m) at the coffee table (0.42 m), its edge, with the chair pulled in until the knees meet it,
/// and 0.11 m over the seat.
pub const LOW_TOP: f64 = 0.2;
struct LowTop {
    over: f64,
    knees: f64,
    clear: f64,
    on: f64,
}
const LOW: LowTop = LowTop {
    over: 0.11,
    knees: 0.56,
    clear: 0.02,
    on: 0.15,
};
/// The seated clip's seat (m up; the runtime fits it to each body and seat) and its hips' place ahead (`SEAT_MOVE`).
const SEAT_Y: f64 = 0.45;
const LOW_S: f64 = 5.0;
pub static SIT_LOW: LazyLock<Vec<Size<Fit>>> =
    LazyLock::new(|| sizes("sitHandsLow", &SHARES_177, |s| Fit::new(s, 0.0)));

/// At a low top: bent well forward over it from the hips, the left hand flat on it holding the paper, the right
/// drawing (small strokes back and forth, now and then a longer one), the head down over them, now and then up for a
/// look round. The seat's pelvis is `sit`'s.
fn sit_low_pose(fit: Fit) -> impl Fn(f64) -> PoseSpec {
    let s = fit.s;
    // The top's height and its edge's place in the clip's frame, the hands `on` m in from the edge.
    let y = SEAT_Y + (LOW.over + 0.02) / s;
    let z = SEAT_MOVE[2] + LOW.knees + (LOW.clear + LOW.on) / s;
    let right = [0.1, y, z];
    let left = [-0.14, y - 0.005, z - 0.02];
    let lean_c = Cell::new(-1.0f64);
    let make = |l: f64, p: f64, head: Vec3| {
        seated_body(SeatOptions {
            breath: p,
            depth: Some(0.6),
            lean: l,
            tilt: Some(-6.0 + 0.35 * l),
            head,
            ..Default::default()
        })
    };
    move |p| {
        if lean_c.get() < 0.0 {
            lean_c.set(lean_for(
                &|l| make(l, 0.0, [0.0; 3]),
                &[('l', left), ('r', right)],
                55.0,
            ));
        }
        let lean = lean_c.get();
        let look = bump(p, 0.62, 0.88, 0.1);
        let body = make(lean, p, [18.0 - 30.0 * look, 5.0 * look, 0.0]);
        // Drawing: small strokes, a longer sweep once a loop.
        let stroke = 0.03 * (p * TAU * 15.0).sin() * (1.0 - look);
        let sweep = 0.06 * bump(p, 0.2, 0.45, 0.1) * (p * TAU * 2.0).sin();
        let l = arm_ik(
            'l',
            left,
            &body,
            ArmOptions::new()
                .palm()
                .pole([-0.6, -0.8, -0.3])
                .pronate(85.0)
                .hand(wrist('l', 10.0, 0.0)),
        );
        let r = arm_ik(
            'r',
            [
                right[0] + stroke + sweep,
                right[1] + 0.008 * (1.0 - look) * (p * TAU * 15.0).sin().abs(),
                right[2] + 0.02 * (p * TAU * 15.0).cos(),
            ],
            &body,
            ArmOptions::new()
                .palm()
                .pole([0.6, -0.8, -0.3])
                .pronate(60.0)
                .hand(wrist('r', -5.0, 0.0)),
        );
        body.clone().merge(l).merge(r)
    }
}

// --- kneeling at the train table ----------------------------------------------------------------

/// The train table: its top 0.44 m up (the track 0.012 m on it), its front edge 0.42 m out from the middle. Kneeling,
/// the knees `KNEE` m short of the edge; the knee joint is 0.123 m ahead of the feet's place (the kneel's, reference
/// skeleton), so `to` puts them there for each size. The track's ring runs round its right half, 0.3 m out at its
/// front (a lane there), the little town on the left half (the other lane).
struct Train {
    top: f64,
    track: f64,
    edge: f64,
    front: f64,
}
const TRAIN: Train = Train {
    top: 0.44,
    track: 0.012,
    edge: 0.42,
    front: 0.3,
};
const KNEE: f64 = 0.1;
pub static KNEEL_TABLE: LazyLock<Vec<Size<Fit>>> = LazyLock::new(|| {
    sizes("kneelTable", &SHARES_177, |s| {
        Fit::new(s, TRAIN.edge + KNEE + 0.123 * s)
    })
});
pub const KNEEL_LANES: [f64; 2] = [0.42, -0.45];
const KNEEL_S: f64 = 6.0;

/// Kneeling up at the table's edge, leant in over it: the right hand pushing an engine along the track's front and
/// back, the left on the top beside it (now and then moving a tree or a house); the head down at them, once a loop
/// sitting back a little for a look along the table.
fn kneel_table_pose(fit: Fit) -> impl Fn(f64) -> PoseSpec {
    let (s, to) = (fit.s, fit.to);
    let o = move |x: f64, y: f64, z: f64| -> Vec3 { [x / s, y / s, (to - z) / s] };
    // The engine's way: along the ring's front arc, 0.12 m either side of its middle.
    let engine = move |x: f64| -> Vec3 {
        o(
            x,
            TRAIN.top + TRAIN.track + 0.03,
            0.02 + (TRAIN.front * TRAIN.front - x * x).sqrt() - 0.01,
        )
    };
    let left = o(-0.2, TRAIN.top + 0.025, TRAIN.edge - 0.1);
    let lean_c = Cell::new(-1.0f64);
    let make = |l: f64, p: f64, twist: f64, head: Vec3| kneel_body(p, l, twist, head);
    move |p| {
        if lean_c.get() < 0.0 {
            lean_c.set(10.0f64.max(lean_for(
                &|l| make(l, 0.0, 0.0, [0.0; 3]),
                &[('l', left), ('r', engine(0.12)), ('r', engine(-0.12))],
                50.0,
            )));
        }
        let lean = lean_c.get();
        let back = bump(p, 0.7, 0.95, 0.08);
        let x = 0.12 * (p * TAU * 2.0).sin();
        let mv = bump(p, 0.3, 0.5, 0.06);
        let body = make(
            lean - 14.0 * back,
            p,
            -6.0 * (x / 0.12) * (1.0 - back),
            [16.0 - 20.0 * back, -10.0 * (x / 0.12) - 14.0 * back, 0.0],
        );
        let r = engine(x);
        // Lifted off the track while sitting back, the left hand moving a tree further along and back.
        let r_at = [r[0], r[1] + 0.12 * back, r[2] - 0.15 * back];
        let l_at = [
            left[0] - 0.06 * mv,
            left[1] + 0.05 * (std::f64::consts::PI * mv).sin(),
            left[2] + 0.04 * mv - 0.15 * back,
        ];
        let al = arm_ik(
            'l',
            l_at,
            &body,
            ArmOptions::new()
                .palm()
                .pole([-0.6, -0.8, -0.3])
                .pronate(80.0)
                .hand(wrist('l', 10.0, 0.0)),
        );
        let ar = arm_ik(
            'r',
            r_at,
            &body,
            ArmOptions::new()
                .palm()
                .pole([0.6, -0.8, -0.3])
                .pronate(80.0)
                .hand(wrist('r', 5.0, 0.0)),
        );
        body.clone().merge(al).merge(ar)
    }
}

pub fn low_clips() -> Vec<ClipDef> {
    let mut out = Vec::new();
    for s in SIT_LOW.iter() {
        out.push(cycle(
            &s.clip,
            ClipOptions::new(LOW_S, true),
            sit_low_pose(s.fit),
        ));
    }
    for s in KNEEL_TABLE.iter() {
        out.push(cycle(
            &s.clip,
            ClipOptions::new(KNEEL_S, true),
            kneel_table_pose(s.fit),
        ));
    }
    out
}
