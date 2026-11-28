//! Things out in the town used up against them: bent over a drinking fountain's spout, and round a climbing frame:
//! up its rope net and down its fireman's pole: a port of characters/clips/street.ts (S-03). Each comes in several
//! sizes, named by the height (cm) it is fitted to: the object's heights and depths are fixed, so each is fitted to
//! a body of its share `s` of the reference skeleton's size (1.77 m), standing `to` m from the object's middle.

use super::dsl::{ClipDef, ClipOptions, PoseSpec, Vec3, cycle, reference};
use super::idle::{TAU, breathe, bump};
use super::ik::{ArmOptions, LegOptions, arm_ik, foot_ik, lerp_v, point_on, ramp, turned, wrist};
use client_base::noise::smooth;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::LazyLock;

/// Where a user stands and how big they are: their share of the reference body's size, the feet's distance from the
/// object's middle, the ground's height there (m).
#[derive(Clone, Copy, Debug, Default)]
pub struct Fit {
    pub s: f64,
    pub to: f64,
    pub up: Option<f64>,
}

impl Fit {
    pub fn new(s: f64, to: f64) -> Fit {
        Fit { s, to, up: None }
    }
    pub fn up(mut self, up: f64) -> Fit {
        self.up = Some(up);
        self
    }
}

/// A fit that `sizes` scales to its legs.
pub trait Fitted: Clone {
    fn set_s(&mut self, s: f64);
    /// Where the fitted body stands (`s`, `to`, `up`).
    fn base(&self) -> Fit;
}
impl Fitted for Fit {
    fn set_s(&mut self, s: f64) {
        self.s = s;
    }
    fn base(&self) -> Fit {
        *self
    }
}

/// A size of a clip: its name, the shortest resident it is for (m: from half way to the next size down), and its fit.
#[derive(Clone, Debug)]
pub struct Size<F> {
    pub clip: String,
    pub min: f64,
    pub fit: F,
}

pub const REF_HEIGHT: f64 = 1.77;

/// A body's legs for its height, over the reference's: a child's are 0.9 of a grown-up's share, a teen's and a
/// grown-up's the same; in between from 1.25 m to 1.4 m.
pub fn leg_share(height: f64) -> f64 {
    0.9 + 0.1 * ((height - 1.25) / 0.15).max(0.0).min(1.0)
}

/// `Math.round`.
pub fn js_round(v: f64) -> f64 {
    (v + 0.5).floor()
}

/// The sizes of `name` for these shares of the reference body's height (the tallest first), each fitted by `fit` to
/// the height's share and then scaled by its legs (`s`, `leg_share`).
pub fn sizes<F: Fitted>(name: &str, shares: &[f64], fit: impl Fn(f64) -> F) -> Vec<Size<F>> {
    shares
        .iter()
        .enumerate()
        .map(|(i, &s)| {
            let mut f = fit(s);
            f.set_s(s * leg_share(s * REF_HEIGHT));
            Size {
                clip: format!("{name}{}", js_round(s * REF_HEIGHT * 100.0) as i64),
                min: if i < shares.len() - 1 {
                    ((s + shares[i + 1]) / 2.0) * REF_HEIGHT
                } else {
                    0.0
                },
                fit: f,
            }
        })
        .collect()
}
/// The shares `sizes` is used with: five sizes, 181 cm down to 112 (163, 147, 129 between).
pub const SHARES_181: [f64; 5] = [1.02, 0.92, 0.83, 0.73, 0.63];
/// Three sizes: 177, 147 and 112 cm.
pub const SHARES_177: [f64; 3] = [1.0, 0.83, 0.63];
/// Three sizes: 172, 147 and 112 cm.
pub const SHARES_172: [f64; 3] = [0.97, 0.83, 0.63];

#[derive(Clone, Copy, Debug)]
pub struct FountainFit {
    pub fit: Fit,
    /// The mouth up and to the front of the middle.
    pub mouth: [f64; 2],
    /// On tiptoe by this much (m, the clip's).
    pub tip: Option<f64>,
}
impl Fitted for FountainFit {
    fn set_s(&mut self, s: f64) {
        self.fit.s = s;
    }
    fn base(&self) -> Fit {
        self.fit
    }
}

/// The drinking fountain: the water arcs from the spout to its highest, 1.13 m, over the bowl's middle and falls to
/// the bowl at 0.1 m to the front; the bowl's rim is 1.0 m up, 0.22 m out. Five sizes, 1.81 m down to 1.12 m.
pub static FOUNTAIN: LazyLock<Vec<Size<FountainFit>>> = LazyLock::new(|| {
    sizes("fountainDrink", &SHARES_181, |s| {
        if s < 0.68 {
            FountainFit {
                fit: Fit::new(s, 0.27).up(0.08),
                mouth: [1.04, 0.09],
                tip: Some(0.035),
            }
        } else if s < 0.78 {
            FountainFit {
                fit: Fit::new(s, 0.29),
                mouth: [1.08, 0.07],
                tip: Some(0.035),
            }
        } else {
            FountainFit {
                fit: Fit::new(s, 0.27 + 0.44 * (s - 0.63)),
                mouth: [1.13, 0.04],
                tip: None,
            }
        }
    })
});
/// The mouth from the head's joint (m, reference skeleton at rest).
const MOUTH: Vec3 = [0.0, 0.04, 0.1];
/// The bowl's rim where the hands rest: out to either side, up, to the front of the middle (m).
const RIM: Vec3 = [0.19, 0.99, 0.06];

/// Bent at the hips and the back by `bend` degrees, the hips `back` m forward of the feet, on tiptoe by `tip` m; the
/// head lifted to look at the water.
fn bent_body(bend: f64, back: f64, tip: f64, p: f64, turn: f64) -> PoseSpec {
    let b = breathe(p, 0.6);
    let hip = 0.45 * bend;
    let lean = bend - hip;
    // The face kept turned down towards the water (about 30 degrees past level), a little to one side.
    let head = [32.0 - 0.85 * bend, turn, -0.4 * turn];
    let bx = |k: &str| b.get(k).map_or(0.0, |v| v[0]);
    let body = PoseSpec::new()
        .with_move([
            0.0,
            tip - 0.015 * smooth(bend / 60.0) + b.mv.map_or(0.0, |v| v[1]),
            back,
        ])
        .with("pelvis", [hip, 0.0, 0.0])
        .with("spine_01", [lean * 0.35, 0.0, 0.0])
        .with("spine_02", [lean * 0.35 + bx("spine_02"), 0.0, 0.0])
        .with("spine_03", [lean * 0.3 + bx("spine_03"), 0.0, 0.0])
        .with_opt("clavicle_l", b.get("clavicle"))
        .with(
            "clavicle_r",
            [0.0, 0.0, -b.get("clavicle").map_or(0.0, |v| v[2])],
        )
        .with("neck_01", [head[0] * 0.4, head[1] * 0.35, head[2] * 0.3])
        .with("Head", [head[0] * 0.6, head[1] * 0.65, head[2] * 0.7]);
    // On tiptoe the heels come up about the balls of the feet (0.17 m ahead of the ankles).
    let toe = (tip / 0.17).min(0.9).asin();
    let ankle = [0.0, tip, -0.17 * (1.0 - toe.cos())];
    let deg = (toe * 180.0) / std::f64::consts::PI;
    body.clone()
        .merge(foot_ik(
            'l',
            ankle,
            &body,
            LegOptions::foot([deg, -4.0, 0.0]),
        ))
        .merge(foot_ik(
            'r',
            ankle,
            &body,
            LegOptions::foot([deg, 4.0, 0.0]),
        ))
}

/// Drinking from the fountain's arc: bent over the bowl with the mouth at the water (found while baking), both hands
/// on the rim; a sip now and then.
fn fountain_pose(fit: FountainFit) -> impl Fn(f64) -> PoseSpec {
    let (s, to, mouth) = (fit.fit.s, fit.fit.to, fit.mouth);
    let up = fit.fit.up.unwrap_or(0.0);
    // The targets in the clip's metres, from the feet (+z towards the fountain).
    let goal = [0.0, (mouth[0] - up) / s, (to - mouth[1]) / s];
    let tip = fit.tip.unwrap_or(0.0);
    // (Found on the first frame baked: the reference skeleton is there only while baking.)
    let bend = Cell::new(-1.0f64);
    let back = Cell::new(0.0f64);
    let rim = move |sx: f64| [(sx * RIM[0]) / s, (RIM[1] - up) / s, (to - RIM[2]) / s];
    move |p| {
        if bend.get() < 0.0 {
            bend.set(30.0);
            for _ in 0..40 {
                let m = point_on(
                    &bent_body(bend.get(), back.get(), tip, 0.0, 0.0),
                    "Head",
                    MOUTH,
                );
                bend.set((bend.get() + (m[1] - goal[1]) * 90.0).max(0.0).min(95.0));
                back.set((back.get() + (goal[2] - m[2]) * 0.8).max(-0.25).min(0.18));
            }
        }
        // Two sips a loop: down to the water and up a little between them.
        let sip = bump(p, 0.05, 0.45, 0.12) + bump(p, 0.55, 0.95, 0.12);
        let body = bent_body(
            bend.get() - 4.0 + 4.0 * sip,
            back.get(),
            tip,
            p,
            10.0 + 3.0 * (p * TAU).sin(),
        );
        let l = arm_ik(
            'l',
            rim(-1.0),
            &body,
            ArmOptions::new()
                .palm()
                .pole([-0.9, -0.3, -0.3])
                .pronate(85.0)
                .hand(wrist('l', -25.0, 0.0)),
        );
        let r = arm_ik(
            'r',
            rim(1.0),
            &body,
            ArmOptions::new()
                .palm()
                .pole([0.9, -0.3, -0.3])
                .pronate(85.0)
                .hand(wrist('r', -25.0, 0.0)),
        );
        body.merge(l).merge(r)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ClimbFit {
    pub fit: Fit,
    pub reach: f64,
    /// A child's hips are wider for its legs than the reference's: the feet are placed for those of the size's
    /// users, `foot_ik`'s `wide`.
    pub wide: f64,
}
impl Fitted for ClimbFit {
    fn set_s(&mut self, s: f64) {
        self.fit.s = s;
    }
    fn base(&self) -> Fit {
        self.fit
    }
}

/// The climbing frame: a rope net up its front, from the deck's edge down to the ground 0.96 m out, its ropes across
/// 0.21 m apart from 4 cm up, 0.9 m wide; above it the deck (its top 1.13 m up) to 0.9 m out, under a roof whose
/// front beam is 2.2 m up at 0.85 m out; the fireman's pole 0.55 m to the right of the middle, 0.95 m out, up to 2.05 m.
pub static CLIMB: LazyLock<Vec<Size<ClimbFit>>> = LazyLock::new(|| {
    sizes("climb", &SHARES_172, |s| ClimbFit {
        fit: Fit::new(s, 0.9 + 0.24 * s),
        reach: if s < 0.7 { 3.0 } else { 4.0 },
        wide: if s < 0.7 {
            0.024
        } else if s > 0.9 {
            0.004
        } else {
            0.0
        },
    })
});
/// Where the climbers go up the net: m to the frame's right of its middle (their feet's middle).
pub const CLIMB_LANES: [f64; 2] = [-0.53, -0.1];
/// The clip of size `clip` for lane `lane` (an index of `CLIMB_LANES`).
pub fn climb_clip(clip: &str, lane: usize) -> String {
    format!("{clip}{}", ['a', 'b'][lane])
}
/// A round's length (s).
const CLIMB_S: f64 = 13.0;
const RUNG: f64 = 0.208;
const RUNG0: f64 = 0.04;
const RUNGS: f64 = 6.0;
/// The net's depth from the middle at a height (m): 0.96 at the ground, 0.86 at the top.
fn net_z(y: f64) -> f64 {
    0.96 - (0.1 * (y - RUNG0)) / (RUNG * (RUNGS - 1.0))
}
const DECK: [f64; 2] = [1.12, 0.9];
/// The deck's top (m), the pole, and how high on it a hand may go.
const DECK_TOP: f64 = 1.13;
struct Pole {
    x: f64,
    z: f64,
    r: f64,
    top: f64,
}
const POLE: Pole = Pole {
    x: 0.55,
    z: 0.95,
    r: 0.025,
    top: 1.98,
};
/// Room under the roof over the deck where the climbers go (m), and the top of the head from its joint.
const HEADROOM: f64 = 1.0;
const HEAD_TOP: Vec3 = [0.0, 0.19, 0.02];
/// Ropes climbed before going over onto the deck.
const CLIMB_ROPES: f64 = 3.0;

/// When each part of a round happens (shares of it), per lane.
struct Round {
    net: f64,
    mount: f64,
    wait: f64,
    cross: f64,
    swing: f64,
    slide: f64,
    land: f64,
    back: f64,
}
const ROUND: [Round; 2] = [
    Round {
        net: 0.22,
        mount: 0.32,
        wait: 0.34,
        cross: 0.45,
        swing: 0.52,
        slide: 0.58,
        land: 0.62,
        back: 0.93,
    },
    Round {
        net: 0.22,
        mount: 0.32,
        wait: 0.5,
        cross: 0.58,
        swing: 0.65,
        slide: 0.71,
        land: 0.75,
        back: 0.94,
    },
];
/// How far in from the deck's edge each lane goes across it (m out from the middle): the first behind the second.
const DECK_Z: [f64; 2] = [0.42, 0.7];
/// How far out (m) they walk back round to the net, clear of someone on it.
const BACK_Z: f64 = 1.62;

/// A limb's hold: from `t0` to `t1` (shares of the round) it is at `at` (the clip's metres; None: a hand free, by the
/// side), the foot turned `yaw` degrees; between holds it moves on, lifted.
#[derive(Clone, Copy)]
struct Hold {
    t0: f64,
    t1: f64,
    at: Option<Vec3>,
    yaw: Option<f64>,
}
fn hold(t0: f64, t1: f64, at: Option<Vec3>) -> Hold {
    Hold {
        t0,
        t1,
        at,
        yaw: None,
    }
}
fn hold_y(t0: f64, t1: f64, at: Vec3, yaw: f64) -> Hold {
    Hold {
        t0,
        t1,
        at: Some(at),
        yaw: Some(yaw),
    }
}
/// A key of the body: at `t`, the pelvis at `at` (the clip's metres), turned `yaw` and leant forward `lean` degrees.
#[derive(Clone, Copy)]
struct BodyKey {
    t: f64,
    at: Vec3,
    yaw: f64,
    lean: f64,
}
fn bk(t: f64, at: Vec3, yaw: f64, lean: f64) -> BodyKey {
    BodyKey { t, at, yaw, lean }
}

/// A track of holds at `p`: where the limb is (`free` for a free hand), how far it is lifted off (0..1 between
/// holds), and its yaw.
fn hold_at(holds: &[Hold], p: f64, free: Vec3) -> (Vec3, f64, f64) {
    for i in 0..holds.len() {
        let h = holds[i];
        if p >= h.t0 && p <= h.t1 {
            return (h.at.unwrap_or(free), 0.0, h.yaw.unwrap_or(0.0));
        }
        if let Some(n) = holds.get(i + 1)
            && p > h.t1
            && p < n.t0
        {
            let u = smooth((p - h.t1) / (n.t0 - h.t1));
            // (Lifted clear until it is all but there.)
            return (
                lerp_v(h.at.unwrap_or(free), n.at.unwrap_or(free), u),
                (std::f64::consts::PI * u).sin().sqrt(),
                h.yaw.unwrap_or(0.0) + (n.yaw.unwrap_or(0.0) - h.yaw.unwrap_or(0.0)) * u,
            );
        }
    }
    let last = holds[holds.len() - 1];
    (last.at.unwrap_or(free), 0.0, last.yaw.unwrap_or(0.0))
}

/// The body's keys at `p`: eased from key to key.
fn body_at(keys: &[BodyKey], p: f64) -> BodyKey {
    let mut i = 0;
    while i < keys.len() - 2 && p > keys[i + 1].t {
        i += 1;
    }
    let (a, b) = (keys[i], keys[i + 1]);
    let u = smooth((p - a.t) / (b.t - a.t).max(1e-6));
    BodyKey {
        t: p,
        at: lerp_v(a.at, b.at, u),
        yaw: a.yaw + (b.yaw - a.yaw) * u,
        lean: a.lean + (b.lean - a.lean) * u,
    }
}

/// The climber's body: the pelvis at `at` (the clip's metres), turned `yaw` and leant over `lean` degrees (the head
/// kept up), as on the net by `on_it`, the head turned `look` degrees.
fn climb_body(at: Vec3, yaw: f64, lean: f64, on_it: f64, look: f64) -> PoseSpec {
    let rest_p = reference().joint("pelvis");
    PoseSpec::new()
        .with_move([at[0] - rest_p[0], at[1] - rest_p[1], at[2] - rest_p[2]])
        .with("pelvis", [8.0 * on_it + lean * 0.45, yaw, 0.0])
        .with("spine_01", [3.0 * on_it + lean * 0.2, 0.0, 0.0])
        .with("spine_02", [3.0 * on_it + lean * 0.2, 0.0, 0.0])
        .with("spine_03", [2.0 * on_it + lean * 0.15, 0.0, 0.0])
        .with("neck_01", [-6.0 * on_it - lean * 0.4, look, 0.0])
        .with("Head", [-10.0 * on_it - lean * 0.4, 3.0 * look, 0.0])
}

struct Made {
    body: Vec<BodyKey>,
    lf: Vec<Hold>,
    rf: Vec<Hold>,
    lh: Vec<Hold>,
    rh: Vec<Hold>,
}

struct OnNet {
    pelvis: Vec3,
    lf: Vec3,
    rf: Vec3,
    lh: Vec3,
    rh: Vec3,
}

/// A round on the climbing frame from lane `lane`: up the net, hands and feet in turn three ropes, over the edge
/// onto the deck and a look round, across the deck ducking under the roof to the pole, hands on it and round it, the
/// legs round it as it slides down, a landing with bent knees, and back round, out clear of the net, to step on again
/// where the round began.
fn climb_pose(fit: ClimbFit, lane: usize) -> impl Fn(f64) -> PoseSpec {
    let (s, to, reach) = (fit.fit.s, fit.fit.to, fit.reach);
    let lx = CLIMB_LANES[lane];
    let r = &ROUND[lane];
    // The frame's metres (to its right of the middle, up, out from it) in the clip's (from the start, +z towards the frame).
    let cc = move |x: f64, y: f64, z: f64| -> Vec3 { [(lx - x) / s, y / s, (to - z) / s] };
    let made: Rc<RefCell<Option<Made>>> = Rc::new(RefCell::new(None));

    // --- on the net (the clip's metres; c ropes climbed) ---
    let rope = move |k: f64| -> [f64; 2] {
        if k > RUNGS - 1.0 + 1e-6 {
            return [DECK[0] / s, (to - DECK[1]) / s];
        }
        let y = RUNG0 + RUNG * k;
        [y / s, (to - net_z(y)) / s]
    };
    let along = move |k: f64| -> [f64; 3] {
        let a = k.floor();
        let t = k - a;
        let [y0, z0] = rope(a);
        let [y1, z1] = rope(a + 1.0);
        [
            y0 + (y1 - y0) * t,
            z0 + (z1 - z0) * t,
            (std::f64::consts::PI * t).sin() * 0.06,
        ]
    };
    let step = |c: f64, at: f64| {
        let x = c - at;
        let f = x.floor();
        f + smooth((x - f) / 0.22)
    };
    // On the net, `c` ropes up: the pelvis (absolute), and the limbs (ankles absolute, palms).
    let on_net = move |c: f64| -> OnNet {
        let rh = 1.0 + reach + step(c, 0.0);
        let lf = 1.0 + step(c, 0.25);
        let lh = 1.0 + reach + step(c, 0.5);
        let rf = 1.0 + step(c, 0.75);
        let [foot_y, foot_z, _] = along(lf.min(rf));
        let shift = 0.025 * ((c + 0.1) * std::f64::consts::PI).sin();
        let ankle = |sx: f64, k: f64| -> Vec3 {
            let [y, z, off] = along(k);
            [sx * (0.11 / s), y + 0.078, z - 0.15 - off]
        };
        let palm = |sx: f64, k: f64| -> Vec3 {
            let [y, z, off] = along(k);
            [sx * (0.17 / s), y + 0.03, z - 0.03 - off]
        };
        // (The hips 0.56 m over the lower foot and 0.4 m back from it, as the rest pose's are over the feet.)
        let rest = reference().joint("pelvis");
        OnNet {
            pelvis: [
                rest[0] + shift,
                foot_y + 0.56 - 0.947 + rest[1],
                rest[2] + foot_z - 0.4,
            ],
            lf: ankle(-1.0, lf),
            rf: ankle(1.0, rf),
            lh: palm(-1.0, lh),
            rh: palm(1.0, rh),
        }
    };

    let make = move || -> Made {
        let rf_ = reference();
        let rest_p = rf_.joint("pelvis");
        let pz = rest_p[2];
        let ank = 0.085;
        // Ducking under the roof on the deck (the top of the head no more than `HEADROOM` over it, clear of its
        // front beam): leant over as far as the body's height needs, the rest in the knees.
        let lean = 50.0f64.min(((1.77 * s - HEADROOM) * 90.0).max(0.0));
        let mut crouch = 0.92;
        while crouch > 0.42
            && point_on(
                &climb_body([0.0, crouch, pz], 0.0, lean, 0.0, 0.0),
                "Head",
                HEAD_TOP,
            )[1] > HEADROOM / s
        {
            crouch -= 0.01;
        }
        let top = on_net(CLIMB_ROPES);
        let start = on_net(0.0);
        let mut body: Vec<BodyKey> = Vec::new();
        let mut lf: Vec<Hold> = Vec::new();
        let mut rf: Vec<Hold> = Vec::new();
        let mut lh: Vec<Hold> = Vec::new();
        let mut rh: Vec<Hold> = Vec::new();
        // The pelvis at a place on the frame (its metres) at height `h` (the clip's metres) over `floor` (m).
        let pp = |x: f64, floor: f64, z: f64, h: f64| -> Vec3 {
            let c = cc(x, floor, z);
            [c[0], c[1] + h, c[2] + pz]
        };
        // A foot on `floor` (m) beside a body at (x, z) of the frame turned `yaw`, `side` to its right and `fwd` ahead.
        let ff = |x: f64, floor: f64, z: f64, yaw: f64, side: f64, fwd: f64| -> Vec3 {
            let c = cc(x, floor, z);
            let r = turned([side, 0.0, fwd], yaw);
            [c[0] + r[0], c[1] + ank, c[2] + r[2]]
        };
        let deck = DECK_TOP;
        let z_d = DECK_Z[lane];
        let x_p = POLE.x;
        // 1. Up the net: the clip's own steps (`on_net`) until `net`.
        // 2. Over the edge: hands onto the deck, up over it leaning in, a foot each onto it, up into a crouch.
        let m0 = r.net;
        let m = |k: f64| m0 + (r.mount - m0) * k;
        body.push(bk(0.0, start.pelvis, 0.0, 0.0));
        body.push(bk(m0, top.pelvis, 0.0, 0.0));
        body.push(bk(m(0.5), pp(lx, deck, DECK[1] + 0.05, 0.25), 0.0, 50.0));
        body.push(bk(r.mount, pp(lx, deck, z_d, crouch), 0.0, lean));
        let hand = |side: f64, x: f64, y: f64, z: f64| -> Vec3 {
            let c = cc(x, y, z);
            [c[0] + side * 0.2, c[1], c[2]]
        };
        lh.push(hold(0.0, m0, Some(top.lh)));
        lh.push(hold(
            m(0.15),
            m(0.7),
            Some(hand(-1.0, lx, deck + 0.02, DECK[1] - 0.25)),
        ));
        rh.push(hold(0.0, m0, Some(top.rh)));
        rh.push(hold(
            m(0.1),
            m(0.75),
            Some(hand(1.0, lx, deck + 0.02, DECK[1] - 0.22)),
        ));
        rf.push(hold(0.0, m(0.3), Some(top.rf)));
        rf.push(hold(
            m(0.6),
            0.0,
            Some(ff(lx, deck, z_d + 0.12, 0.0, 0.1, 0.0)),
        ));
        lf.push(hold(0.0, m(0.55), Some(top.lf)));
        lf.push(hold(
            m(0.85),
            0.0,
            Some(ff(lx, deck, z_d + 0.05, 0.0, -0.1, 0.0)),
        ));
        lh.push(hold(m(0.95), r.cross + 0.2 * (r.swing - r.cross), None));
        rh.push(hold(m(0.95), r.cross + 0.25 * (r.swing - r.cross), None));
        // 3. A look round; then a quarter turn to the right of the frame and across the deck, crouched, and a
        // quarter turn more to face out at the pole.
        let c0 = r.wait;
        let c1 = r.cross;
        let cr = |k: f64| c0 + (c1 - c0) * k;
        body.push(bk(c0, pp(lx, deck, z_d, crouch), 0.0, lean));
        body.push(bk(cr(0.15), pp(lx, deck, z_d, crouch), -90.0, lean));
        body.push(bk(cr(0.8), pp(x_p, deck, z_d, crouch), -90.0, lean));
        body.push(bk(c1, pp(x_p, deck, z_d, crouch), -180.0, lean));
        // Footsteps: turning on the spot, then steps of about 0.3 m (the body's), then turning to face out.
        let feet_deck = |x: f64, yaw: f64| {
            (
                ff(x, deck, z_d, yaw, -0.1, 0.0),
                ff(x, deck, z_d, yaw, 0.1, 0.0),
            )
        };
        let turn_a = feet_deck(lx, -90.0);
        rf.last_mut().unwrap().t1 = cr(0.04);
        lf.last_mut().unwrap().t1 = cr(0.1);
        rf.push(hold_y(cr(0.1), cr(0.17), turn_a.1, -90.0));
        lf.push(hold_y(cr(0.15), cr(0.22), turn_a.0, -90.0));
        let span = x_p - lx;
        let n = 2.0f64.max(js_round(span / (0.3 * s))) as i32;
        for k in 1..=n {
            let x = lx + (span * f64::from(k)) / f64::from(n);
            let t = cr(0.15 + (0.65 * f64::from(k)) / f64::from(n));
            let f = feet_deck(x, -90.0);
            if k % 2 == 1 {
                rf.push(hold_y(t, t + 0.04 * (c1 - c0), f.1, -90.0));
            } else {
                lf.push(hold_y(t, t + 0.04 * (c1 - c0), f.0, -90.0));
            }
            // (The hips between the feet as each lands.)
            body.push(bk(
                t,
                pp(
                    lx + (span * (f64::from(k) - 0.5)) / f64::from(n),
                    deck,
                    z_d,
                    crouch,
                ),
                -90.0,
                lean,
            ));
        }
        let last = feet_deck(x_p, -90.0);
        if n % 2 == 1 {
            lf.push(hold_y(cr(0.84), cr(0.86), last.0, -90.0));
        } else {
            rf.push(hold_y(cr(0.84), cr(0.86), last.1, -90.0));
        }
        let out = feet_deck(x_p, -180.0);
        rf.push(hold_y(cr(0.92), 0.0, out.1, -180.0));
        lf.push(hold_y(c1, 0.0, out.0, -180.0));
        // 4. Hands on the pole (the left above), round it to the left: the body hung from it, out over the edge,
        // round to the outside facing the frame; the legs round it.
        let s0 = c1;
        let s1 = r.swing;
        let sw = |k: f64| s0 + (s1 - s0) * k;
        let h_top = POLE.top.min(deck + crouch * s + 0.5 * s);
        let h_low = h_top - 0.2 * s;
        let ring = 0.08 * s + 0.1;
        // Round the pole: f from 0 (inside, facing out) to 1 (outside, facing in), by its left (the middle's side).
        let round = |f: f64| -> (f64, f64, f64) {
            let a = std::f64::consts::PI * f;
            (
                x_p - ring * a.sin(),
                POLE.z - ring * a.cos(),
                -180.0 + 180.0 * f,
            )
        };
        let hang = h_top - 0.86 * s;
        let grip = |y: f64, f: f64, side: f64| -> Vec3 {
            // On the pole, on the side towards the body, a hand's width apart.
            let (rx, rz, ryaw) = round(f);
            let (dx, dz) = (rx - x_p, rz - POLE.z);
            let d = dx.hypot(dz);
            let d = if d == 0.0 { 1.0 } else { d };
            let c = cc(
                x_p + (dx / d) * POLE.r * 1.6,
                y,
                POLE.z + (dz / d) * POLE.r * 1.6,
            );
            let side3 = turned([side * 0.02 / s, 0.0, 0.0], ryaw);
            [c[0] + side3[0], c[1], c[2] + side3[2]]
        };
        lh.push(hold(sw(0.25), sw(0.3), Some(grip(h_top, 0.0, 0.0))));
        rh.push(hold(sw(0.3), sw(0.35), Some(grip(h_low, 0.0, 0.0))));
        rf.last_mut().unwrap().t1 = sw(0.38);
        lf.last_mut().unwrap().t1 = sw(0.42);
        for k in 1..=6 {
            let f = f64::from(k) / 6.0;
            let t = sw(0.35 + 0.65 * f);
            let (rx, rz, ryaw) = round(f);
            // Stepping round on the deck's edge, still ducking under the roof's edge, until out past it, then
            // hanging from the hands.
            let down = smooth((f - 0.3) / 0.6);
            body.push(bk(
                t,
                pp(
                    rx,
                    0.0,
                    rz,
                    crouch + deck / s + (hang / s - crouch - deck / s) * down,
                ),
                ryaw,
                lean + (5.0 - lean) * down,
            ));
            lh.push(hold(t, t, Some(grip(h_top, f, 0.0))));
            rh.push(hold(t, t, Some(grip(h_low, f, 0.0))));
            if f <= 0.5 {
                rf.push(hold_y(t, t, ff(rx, deck, rz, ryaw, 0.1, -0.05), ryaw));
                lf.push(hold_y(
                    t + 0.01,
                    t + 0.01,
                    ff(rx, deck, rz, ryaw, -0.1, -0.05),
                    ryaw,
                ));
            }
        }
        // The legs round the pole: the ankles crossed behind it, a little below the knees' height.
        let wrapped = |y: f64, side: f64| -> Vec3 {
            let (_, _, ryaw) = round(1.0);
            let c = cc(x_p, y, POLE.z);
            let o = turned([side * 0.05 / s, 0.0, 0.03 / s], ryaw);
            [c[0] + o[0], c[1], c[2] + o[2]]
        };
        let wrap_y = hang - 0.62 * s;
        rf.push(hold(s1, s1, Some(wrapped(wrap_y, 0.6))));
        lf.push(hold(s1, s1, Some(wrapped(wrap_y - 0.04 * s, -0.6))));
        // 5. Down the pole, hands and legs round it; the feet let go just before the ground.
        let d1 = r.slide;
        let land = 0.84 * s;
        let y_land = land;
        let r1 = round(1.0);
        body.push(bk(d1, pp(r1.0, 0.0, r1.1, y_land / s), 0.0, 5.0));
        let drop = hang - y_land;
        lh.push(hold(d1, d1, Some(grip(h_top - drop, 1.0, 0.0))));
        rh.push(hold(d1, d1, Some(grip(h_low - drop, 1.0, 0.0))));
        let slide_at = |k: f64| s1 + (d1 - s1) * k;
        rf.push(hold(
            slide_at(0.75),
            slide_at(0.75),
            Some(wrapped(wrap_y - drop * 0.75, 0.6)),
        ));
        lf.push(hold(
            slide_at(0.75),
            slide_at(0.75),
            Some(wrapped(wrap_y - 0.04 * s - drop * 0.75, -0.6)),
        ));
        // 6. Landed: feet either side of the pole's foot, knees giving; hands off it.
        let o = round(1.0);
        let g = (
            ff(o.0, 0.0, o.1, 0.0, -0.12, -0.04),
            ff(o.0, 0.0, o.1, 0.0, 0.12, -0.04),
        );
        let l1 = r.land;
        rf.push(hold_y(d1, l1 + 0.01, g.1, 0.0));
        lf.push(hold_y(d1, l1 + 0.02, g.0, 0.0));
        body.push(bk(
            d1 + (l1 - d1) * 0.4,
            pp(o.0, 0.0, o.1, (y_land - 0.08 * s) / s),
            0.0,
            12.0,
        ));
        body.push(bk(l1, pp(o.0, 0.0, o.1, 0.92), 0.0, 0.0));
        lh.push(hold(
            d1 + (l1 - d1) * 0.3,
            d1 + (l1 - d1) * 0.3,
            Some(grip(h_top - drop - 0.05 * s, 1.0, 0.0)),
        ));
        rh.push(hold(
            d1 + (l1 - d1) * 0.2,
            d1 + (l1 - d1) * 0.2,
            Some(grip(h_low - drop - 0.05 * s, 1.0, 0.0)),
        ));
        lh.push(hold(
            d1 + (l1 - d1) * 0.6,
            r.back + (1.0 - r.back) * 0.1,
            None,
        ));
        rh.push(hold(
            d1 + (l1 - d1) * 0.5,
            r.back + (1.0 - r.back) * 0.2,
            None,
        ));
        // 7. Back: two steps back from the pole, a quarter turn, across, a quarter turn back to the net, in.
        let b0 = l1;
        let b1 = r.back;
        let bkf = |k: f64| b0 + (b1 - b0) * k;
        let z_b = BACK_Z;
        let x_s = lx;
        let start_c = start.pelvis;
        // Where they stand on the ground before stepping on: under the start's pelvis, a little back.
        let z_in = to + 0.08;
        body.push(bk(bkf(0.18), pp(o.0, 0.0, z_b, 0.9), 0.0, 0.0));
        body.push(bk(bkf(0.27), pp(o.0, 0.0, z_b, 0.9), 90.0, 0.0));
        body.push(bk(bkf(0.75), pp(x_s, 0.0, z_b, 0.9), 90.0, 0.0));
        body.push(bk(bkf(0.84), pp(x_s, 0.0, z_b, 0.9), 0.0, 0.0));
        body.push(bk(b1, pp(x_s, 0.0, z_in, 0.92), 0.0, 0.0));
        let gf = |x: f64, z: f64, yaw: f64| {
            (ff(x, 0.0, z, yaw, -0.1, 0.0), ff(x, 0.0, z, yaw, 0.1, 0.0))
        };
        let mut steps: Vec<(f64, char, Vec3, f64)> = Vec::new();
        let mid = (o.1 + z_b) / 2.0;
        steps.push((bkf(0.05), 'r', gf(o.0, mid, 0.0).1, 0.0));
        steps.push((bkf(0.12), 'l', gf(o.0, z_b, 0.0).0, 0.0));
        steps.push((bkf(0.18), 'r', gf(o.0, z_b, 0.0).1, 0.0));
        steps.push((bkf(0.22), 'l', gf(o.0, z_b, 90.0).0, 90.0));
        steps.push((bkf(0.27), 'r', gf(o.0, z_b, 90.0).1, 90.0));
        let across = o.0 - x_s;
        let na = 2.0f64.max(js_round(across / (0.42 * s))) as i32;
        for k in 1..=na {
            let x = o.0 - (across * f64::from(k)) / f64::from(na);
            let f = gf(x, z_b, 90.0);
            let t = bkf(0.27 + (0.48 * f64::from(k)) / f64::from(na));
            steps.push((
                t,
                if k % 2 == 1 { 'l' } else { 'r' },
                if k % 2 == 1 { f.0 } else { f.1 },
                90.0,
            ));
            body.push(bk(
                t,
                pp(
                    o.0 - (across * (f64::from(k) - 0.5)) / f64::from(na),
                    0.0,
                    z_b,
                    0.9,
                ),
                90.0,
                0.0,
            ));
        }
        let fin = gf(x_s, z_b, 90.0);
        steps.push((
            bkf(0.78),
            if na % 2 == 1 { 'r' } else { 'l' },
            if na % 2 == 1 { fin.1 } else { fin.0 },
            90.0,
        ));
        steps.push((bkf(0.81), 'l', gf(x_s, z_b, 0.0).0, 0.0));
        steps.push((bkf(0.84), 'r', gf(x_s, z_b, 0.0).1, 0.0));
        steps.push((bkf(0.92), 'l', gf(x_s, (z_b + z_in) / 2.0, 0.0).0, 0.0));
        steps.push((b1, 'r', gf(x_s, z_in, 0.0).1, 0.0));
        steps.push((b1 + 0.01, 'l', gf(x_s, z_in, 0.0).0, 0.0));
        let mut prev_l = lf.len() - 1;
        let mut prev_r = rf.len() - 1;
        for (t, side, at, yaw) in steps {
            let dur = 0.3 / CLIMB_S;
            let list = if side == 'l' { &mut lf } else { &mut rf };
            let prev = if side == 'l' { prev_l } else { prev_r };
            list[prev].t1 = list[prev].t0.max(t - dur);
            list.push(hold_y(t, t, at, yaw));
            if side == 'l' {
                prev_l = list.len() - 1;
            } else {
                prev_r = list.len() - 1;
            }
        }
        // 8. On again: hands up onto the ropes, the right foot onto the second rope, then the left.
        body.push(bk(1.0, start_c, 0.0, 0.0));
        rf[prev_r].t1 = b1 + (1.0 - b1) * 0.3;
        lf[prev_l].t1 = b1 + (1.0 - b1) * 0.55;
        rf.push(hold(b1 + (1.0 - b1) * 0.65, 1.0, Some(start.rf)));
        lf.push(hold(1.0, 1.0, Some(start.lf)));
        rh.push(hold(b1 + (1.0 - b1) * 0.35, 1.0, Some(start.rh)));
        lh.push(hold(b1 + (1.0 - b1) * 0.2, 1.0, Some(start.lh)));
        body.sort_by(|a, b| a.t.partial_cmp(&b.t).unwrap_or(std::cmp::Ordering::Equal));
        Made {
            body,
            lf,
            rf,
            lh,
            rh,
        }
    };

    move |p| {
        if made.borrow().is_none() {
            let m = make();
            *made.borrow_mut() = Some(m);
        }
        let made = made.borrow();
        let made = made.as_ref().unwrap();
        let rf_ = reference();
        let rd = &ROUND[lane];
        let net = p < rd.net;
        let c = CLIMB_ROPES * ramp(p, 0.0, rd.net);
        let n = on_net(c);
        let k = body_at(&made.body, p);
        let at = if net { n.pelvis } else { k.at };
        let yaw = if net { 0.0 } else { k.yaw };
        let lean = if net { 0.0 } else { k.lean };
        // On the net: the hips back, the back and head up to the hands; elsewhere upright (and leant over).
        let on_it = if net {
            1.0
        } else {
            1.0 - ramp(p, rd.net, rd.mount) + ramp(p, rd.back, 1.0)
        };
        let look = bump(p, rd.mount, rd.wait + 0.02, 0.03);
        let body = climb_body(at, yaw, lean, on_it, 10.0 * look * (p * TAU * 6.0).sin());
        let foot = |side: char, holds: &[Hold], net_at: Vec3| -> PoseSpec {
            let sx = if side == 'l' { -1.0 } else { 1.0 };
            let (h_at, h_lift, h_yaw) = hold_at(holds, p, [0.0; 3]);
            let a = if net { net_at } else { h_at };
            let lift = if net { 0.0 } else { h_lift * 0.07 };
            let rest = rf_.joint(&format!("foot_{side}"));
            let pole = lerp_v(
                turned([0.25 * sx, 0.0, 1.0], yaw),
                [0.6 * sx, 0.0, 0.8],
                on_it,
            );
            let wrap = p > rd.cross + 0.3 * (rd.swing - rd.cross) && p < rd.slide;
            foot_ik(
                side,
                [a[0] - rest[0], a[1] + lift - rest[1], a[2] - rest[2]],
                &body,
                LegOptions {
                    pole: Some(if wrap {
                        turned([0.9 * sx, 0.0, 0.45], yaw)
                    } else {
                        pole
                    }),
                    foot: Some([
                        if wrap { 30.0 } else { 0.0 },
                        (if net { 0.0 } else { h_yaw }) + 10.0 * sx * (0.3 + 0.7 * on_it),
                        0.0,
                    ]),
                    wide: Some(fit.wide),
                },
            )
        };
        let arm = |side: char, holds: &[Hold], net_at: Vec3| -> PoseSpec {
            let sx = if side == 'l' { -1.0 } else { 1.0 };
            // Free across the deck and after the landing: by the sides, swinging a little.
            let free = turned(
                [
                    sx * 0.2,
                    -0.27,
                    0.06 + 0.04
                        * (p * TAU * 9.0 + if sx > 0.0 { 0.0 } else { std::f64::consts::PI }).sin(),
                ],
                yaw,
            );
            let target = if net {
                net_at
            } else {
                hold_at(
                    holds,
                    p,
                    [at[0] + free[0], at[1] + free[1], at[2] + free[2]],
                )
                .0
            };
            arm_ik(
                side,
                target,
                &body,
                ArmOptions::new()
                    .palm()
                    .pole(turned([0.8 * sx, -0.6, -0.3], yaw))
                    .pronate(80.0)
                    .hand(wrist(side, -20.0, 0.0)),
            )
        };
        body.clone()
            .merge(foot('l', &made.lf, n.lf))
            .merge(foot('r', &made.rf, n.rf))
            .merge(arm('l', &made.lh, n.lh))
            .merge(arm('r', &made.rh, n.rh))
    }
}

pub fn street_clips() -> Vec<ClipDef> {
    let mut out = Vec::new();
    for s in FOUNTAIN.iter() {
        out.push(cycle(
            &s.clip,
            ClipOptions::new(3.0, true),
            fountain_pose(s.fit),
        ));
    }
    for s in CLIMB.iter() {
        for lane in 0..CLIMB_LANES.len() {
            out.push(cycle(
                &climb_clip(&s.clip, lane),
                ClipOptions::new(CLIMB_S, true),
                climb_pose(s.fit, lane),
            ));
        }
    }
    out
}
