//! Buying from a vendor and serving (sim-core `staff.rs`): `buy`, the customer at the front of a cart, a stall or a
//! counter, and `sell`, the vendor behind it, played together and as long as each other: a port of
//! characters/clips/serve.ts (S-03). In turn (`SERVE`, shares of the clip): the customer orders, the vendor listens
//! and nods; the vendor reaches into the goods, holds it out and hands it over; the customer takes it and pays.

use super::dsl::{ClipDef, ClipOptions, PoseSpec, Vec3, clip, key};
use super::idle::{ArmAt, StandOptions, hang_arms, stand};
use super::ik::{arm_ik, wrist};
use crate::spread;

/// Seconds of `buy` and `sell` (a served use's minutes at speed 1).
pub const SERVE_SECONDS: f64 = 5.0;
/// Where the clips are, as shares of them.
pub struct Serve {
    pub ordered: f64,
    pub reach: f64,
    pub picked: f64,
    pub handed: f64,
    pub paid: f64,
}
pub const SERVE: Serve = Serve {
    ordered: 0.24,
    reach: 0.3,
    picked: 0.42,
    handed: 0.62,
    paid: 0.84,
};
/// Who holds what changes hands, by clip and share of it: the vendor between picking it up and handing it over, the
/// customer from then.
pub fn handed(clip_name: &str) -> Option<[f64; 2]> {
    match clip_name {
        "sell" => Some([SERVE.picked, SERVE.handed]),
        "buy" => Some([SERVE.handed, 1.0]),
        _ => None,
    }
}

fn hands(body: &PoseSpec, l: Option<ArmAt>, r: Option<ArmAt>) -> PoseSpec {
    let mut out = body.clone();
    if let Some(mut l) = l {
        l.opts.pole = l.opts.pole.or(Some([-0.5, -1.0, -0.3]));
        out = out.merge(arm_ik('l', l.at, body, l.opts));
    }
    if let Some(mut r) = r {
        r.opts.pole = r.opts.pole.or(Some([0.5, -1.0, -0.3]));
        out = out.merge(arm_ik('r', r.at, body, r.opts));
    }
    out
}

fn a(at: Vec3, pronate: f64, hand: Vec3) -> ArmAt {
    ArmAt::at(at).pronate(pronate).hand(hand)
}

// The vendor: behind the counter (its top about 0.9-1 m up, half a metre ahead).
fn behind(f: impl FnOnce(&mut StandOptions)) -> PoseSpec {
    let mut o = StandOptions {
        lean: 4.0,
        fwd: 0.02,
        ..Default::default()
    };
    f(&mut o);
    stand(o)
}
/// Listening, the hands on the counter's edge.
fn listen(nod: f64) -> PoseSpec {
    hands(
        &behind(|o| o.head = [6.0 + 8.0 * nod, 0.0, 0.0]),
        Some(a([-0.2, 0.98, 0.34], 80.0, wrist('l', 10.0, 0.0))),
        Some(a([0.2, 0.98, 0.34], 80.0, wrist('r', 10.0, 0.0))),
    )
}
/// Down into the goods (turned a little to the right, where they are).
fn into(deep: f64) -> PoseSpec {
    hands(
        &behind(|o| {
            o.lean = 16.0 + 10.0 * deep;
            o.sink = 0.02 + 0.02 * deep;
            o.twist = -12.0;
            o.head = [16.0 + 8.0 * deep, -10.0, 0.0];
        }),
        Some(a([-0.2, 0.98, 0.32], 80.0, wrist('l', 10.0, 0.0))),
        Some(a(
            [0.16, 0.92 - 0.1 * deep, 0.48],
            70.0,
            wrist('r', -10.0, 0.0),
        )),
    )
}
/// Holding it out over the top.
fn hold_out(far: f64) -> PoseSpec {
    hands(
        &behind(|o| {
            o.lean = 8.0;
            o.fwd = 0.03;
            o.head = [4.0, 0.0, 0.0];
        }),
        Some(a([-0.2, 0.98, 0.32], 80.0, wrist('l', 10.0, 0.0))),
        Some(a(
            [0.12, 1.14, 0.38 + 0.2 * far],
            10.0,
            wrist('r', 15.0, 0.0),
        )),
    )
}
/// The hand out, palm up, for the money; then into the till or the tin at the side.
fn palm_up() -> PoseSpec {
    hands(
        &behind(|o| {
            o.lean = 6.0;
            o.head = [8.0, 0.0, 0.0];
        }),
        Some(a([-0.2, 0.98, 0.32], 80.0, wrist('l', 10.0, 0.0))),
        Some(a([0.1, 1.08, 0.46], -80.0, wrist('r', 20.0, 0.0))),
    )
}
fn till() -> PoseSpec {
    hands(
        &behind(|o| {
            o.lean = 10.0;
            o.twist = -18.0;
            o.head = [14.0, -18.0, 0.0];
        }),
        Some(a([-0.2, 0.98, 0.32], 80.0, wrist('l', 10.0, 0.0))),
        Some(a([0.3, 0.96, 0.3], 60.0, wrist('r', 0.0, 0.0))),
    )
}
fn rest() -> PoseSpec {
    spread!(behind(|_| {}), hang_arms(6.0, 7.0, 18.0))
}

// The customer: at the front, facing it.
fn front(f: impl FnOnce(&mut StandOptions)) -> PoseSpec {
    let mut o = StandOptions {
        lean: 2.0,
        ..Default::default()
    };
    f(&mut o);
    stand(o)
}
/// Pointing at what they'd like, a nod.
fn order(beat: f64) -> PoseSpec {
    hands(
        &front(|o| {
            o.head = [8.0 + 6.0 * beat, 4.0, 0.0];
            o.twist = 4.0;
        }),
        None,
        Some(a([0.12, 1.16, 0.4], 20.0, wrist('r', -10.0, 0.0))),
    )
}
fn wait_for() -> PoseSpec {
    spread!(
        front(|o| {
            o.shift = 0.3;
            o.head = [6.0, 0.0, 0.0];
        }),
        hang_arms(4.0, 7.0, 16.0)
    )
}
/// Reaching out for it, then holding it in front.
fn take() -> PoseSpec {
    hands(
        &front(|o| {
            o.lean = 6.0;
            o.fwd = 0.03;
            o.head = [6.0, 0.0, 0.0];
        }),
        None,
        Some(a([0.1, 1.12, 0.48], 10.0, wrist('r', 15.0, 0.0))),
    )
}
fn holding() -> PoseSpec {
    hands(
        &front(|o| o.head = [10.0, 0.0, 0.0]),
        None,
        Some(a([0.16, 1.02, 0.28], 0.0, wrist('r', 20.0, 0.0))),
    )
}
/// Paying with the other hand while holding it.
fn pay(out: f64) -> PoseSpec {
    hands(
        &front(|o| {
            o.lean = 4.0 + 3.0 * out;
            o.head = [8.0, 0.0, 0.0];
        }),
        Some(a(
            [-0.1, 1.05 + 0.08 * out, 0.26 + 0.22 * out],
            -60.0 * out,
            wrist('l', 10.0, 0.0),
        )),
        Some(a([0.16, 1.02, 0.28], 0.0, wrist('r', 20.0, 0.0))),
    )
}

pub fn serve_clips() -> Vec<ClipDef> {
    let s = SERVE;
    vec![
        clip(
            "sell",
            ClipOptions::new(SERVE_SECONDS, false),
            vec![
                key(0.0, || listen(0.0)),
                key(0.08, || listen(1.0)),
                key(0.14, || listen(0.0)),
                key(s.ordered, || listen(0.3)),
                key(s.reach, || into(0.4)),
                key(s.picked - 0.04, || into(1.0)),
                key(s.picked + 0.02, || into(0.5)),
                key(s.handed - 0.08, || hold_out(0.6)),
                key(s.handed, || hold_out(1.0)),
                key(s.handed + 0.06, palm_up),
                key(s.paid, palm_up),
                key(s.paid + 0.08, till),
                key(1.0, rest),
            ],
        ),
        clip(
            "buy",
            ClipOptions::new(SERVE_SECONDS, false),
            vec![
                key(0.0, || order(0.0)),
                key(0.08, || order(1.0)),
                key(0.16, || order(0.0)),
                key(s.ordered, || order(0.5)),
                key(s.ordered + 0.08, wait_for),
                key(s.handed - 0.08, wait_for),
                key(s.handed, take),
                key(s.handed + 0.06, holding),
                key(s.handed + 0.12, || pay(1.0)),
                key(s.paid, || pay(1.0)),
                key(s.paid + 0.08, || pay(0.0)),
                key(1.0, holding),
            ],
        ),
    ]
}
