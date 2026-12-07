//! Standing uses that need a clip of their own: bent down to a telescope's eyepiece and reaching up into a fruit
//! tree, both in sizes like the street's (the object's heights are fixed, so each size is fitted to a body of its
//! share `s` of the reference's size, standing `to` m from the object's middle); washing in the shower; and holding a
//! guitar or a ukulele across the body, strumming: a port of characters/clips/uses.ts (S-03).

use super::dsl::{ClipDef, ClipOptions, Key, PoseSpec, Vec3, clip, cycle, key, reference};
use super::idle::{StandOptions, TAU, breathe, bump, hang_arms, hang_arms_default, stand};
use super::ik::{
    ArmOptions, LegOptions, arm_ik, elbow, foot_ik, hang, len, lerp_v, point_on, ramp, sub, turned,
    wrist, wrist_roll,
};
use super::street::{Fit, Fitted, SHARES_177, SHARES_181, Size, sizes};
use crate::spread;
use client_base::noise::smooth;
use std::cell::Cell;
use std::rc::Rc;
use std::sync::LazyLock;

/// The telescope as it is used, its tube tilted up its `aim`: the eyecup is 0.755 m up and 0.27 m to the front of the
/// middle, looking out to the front and 20 degrees up; the eye is just off it (`EYECUP`, m up and to the front). The
/// tube there, where a hand steadies it, about 0.85 m up and 0.15 m out (`TUBE`).
const EYECUP: [f64; 2] = [0.765, 0.3];
const TUBE: [f64; 2] = [0.85, 0.15];
/// The gaze into the eyepiece: this far (deg) below level.
const SCOPE_GAZE: f64 = 20.0;
/// Sizes from 1.81 m down to 1.12 m, the feet nearer the eyepiece the smaller they are (less bent over it).
pub static EYEPIECE: LazyLock<Vec<Size<Fit>>> = LazyLock::new(|| {
    sizes("eyepiece", &SHARES_181, |s| {
        Fit::new(s, 0.54 + 0.41 * (s - 0.63))
    })
});

/// Bent over by `bend` degrees (the most of it at the hips), the knees giving as it deepens, the hips `back` m behind
/// the feet and moved `side` m to the left; the face kept `gaze` degrees below level; the feet planted a little apart.
pub(super) fn stoop_body(bend: f64, back: f64, side: f64, p: f64, gaze: f64) -> PoseSpec {
    let b = breathe(p, 0.7);
    let hip = 0.55 * bend;
    let lean = bend - hip;
    let sink = (bend - 35.0).max(0.0) * 0.0055;
    let neck = gaze - bend;
    let bx = |k: &str| b.get(k).map_or(0.0, |v| v[0]);
    let body = PoseSpec::new()
        .with_move([side, -sink + b.mv.map_or(0.0, |v| v[1]), back])
        .with("pelvis", [hip, 0.0, 0.0])
        .with("spine_01", [lean * 0.35, 0.0, 0.0])
        .with("spine_02", [lean * 0.35 + bx("spine_02"), 0.0, 0.0])
        .with("spine_03", [lean * 0.3 + bx("spine_03"), 0.0, 0.0])
        .with_opt("clavicle_l", b.get("clavicle"))
        .with(
            "clavicle_r",
            [0.0, 0.0, -b.get("clavicle").map_or(0.0, |v| v[2])],
        )
        .with("neck_01", [neck * 0.45, 0.0, 0.0])
        .with("Head", [neck * 0.55, 0.0, 0.0]);
    body.clone()
        .merge(foot_ik(
            'l',
            [-0.04, 0.0, 0.01],
            &body,
            LegOptions::foot([0.0, -8.0, 0.0]),
        ))
        .merge(foot_ik(
            'r',
            [0.04, 0.0, 0.01],
            &body,
            LegOptions::foot([0.0, 8.0, 0.0]),
        ))
}

/// At the telescope's eyepiece: bent down to it with the right eye at the eyecup (found while baking: the bend for the
/// height, the hips back or forward for the reach), the right hand steadying the tube and now and then turning the
/// focus, the left on the knee; once a loop the head comes up off it for a look at the sky and goes back.
fn eyepiece_pose(fit: Fit) -> impl Fn(f64) -> PoseSpec {
    let (s, to) = (fit.s, fit.to);
    let goal = [0.0, EYECUP[0] / s, (to - EYECUP[1]) / s];
    let bend = Cell::new(-1.0f64);
    let back = Cell::new(0.0f64);
    let eye = Cell::new([0.0f64; 3]);
    let tube = [0.07 / s, TUBE[0] / s, (to - TUBE[1]) / s];
    move |p| {
        if bend.get() < 0.0 {
            let rf = reference();
            let socket = rf.joint("eye_r");
            let head = rf.joint("Head");
            eye.set([
                socket[0] - head[0],
                socket[1] - head[1],
                socket[2] - head[2],
            ]);
            bend.set(30.0);
            for _ in 0..60 {
                let e = point_on(
                    &stoop_body(bend.get(), back.get(), -eye.get()[0], 0.0, SCOPE_GAZE),
                    "Head",
                    eye.get(),
                );
                bend.set((bend.get() + (e[1] - goal[1]) * 80.0).max(0.0).min(100.0));
                back.set((back.get() + (goal[2] - e[2]) * 0.8).max(-0.35).min(0.15));
            }
        }
        // Up off the eyepiece for a look at the sky (0.62 to 0.8 of the loop), and back.
        let up = bump(p, 0.62, 0.8, 0.06);
        let body = stoop_body(
            bend.get() - 12.0 * up,
            back.get(),
            -eye.get()[0] * (1.0 - up),
            p,
            SCOPE_GAZE - 45.0 * up,
        );
        let focus = bump(p, 0.15, 0.4, 0.06) * (p * TAU * 6.0).sin();
        // (On the left knee: just above its joint and in front.)
        let knee = point_on(&body, "calf_l", [0.0, 0.06, 0.06]);
        let r = arm_ik(
            'r',
            tube,
            &body,
            ArmOptions::new()
                .palm()
                .pole([0.8, -0.6, -0.2])
                .pronate(80.0 + 25.0 * focus)
                .hand(wrist('r', -10.0, 0.0)),
        );
        let l = arm_ik(
            'l',
            [knee[0], knee[1] + 0.03, knee[2] + 0.02],
            &body,
            ArmOptions::new()
                .palm()
                .pole([-0.8, -0.2, -0.5])
                .pronate(90.0)
                .hand(wrist('l', -15.0, 0.0)),
        );
        body.clone().merge(r).merge(l)
    }
}

/// The fruit trees' picked fruit: m to the picker's right (facing the tree), up (where the hand closes on it, `GRIP`
/// over its bottom) and to the front of the trunk, for each size of picker (`SHARES_177`: a grown-up, a teen, a child).
const GRIP_APPLE: f64 = 0.15;
const GRIP_LEMON: f64 = 0.13;
const FRUIT_APPLE: [Vec3; 3] = [
    [-0.06, 1.13 + GRIP_APPLE, 0.62],
    [-0.06, 1.13 + GRIP_APPLE, 0.62],
    [-0.06, 1.13 + GRIP_APPLE, 0.62],
];
const FRUIT_LEMON: [Vec3; 3] = [
    [-0.1, 1.62 + GRIP_LEMON, 0.6],
    [-0.15, 1.42 + GRIP_LEMON, 0.57],
    [0.12, 1.1 + GRIP_LEMON, 0.4],
];
/// The apples "Pick the apples" reaches up to, a size's each on the low boughs, from the tile in front, 1 m out from
/// the trunk, where the harvest is stood (not stepped in).
const HARVEST_APPLE: [Vec3; 3] = [
    [0.16, 1.75 + GRIP_APPLE, 0.62],
    [0.3, 1.45 + GRIP_APPLE, 0.62],
    [0.24, 1.12 + GRIP_APPLE, 0.78],
];

/// The pickers, and the feet's distance from the trunk for each (the shorter nearer, the fruit nearer overhead).
#[derive(Clone, Copy, Debug)]
pub struct PickFit {
    pub fit: Fit,
    pub fruit: Vec3,
}
impl Fitted for PickFit {
    fn set_s(&mut self, s: f64) {
        self.fit.s = s;
    }
    fn base(&self) -> Fit {
        self.fit
    }
}
fn size_of(s: f64) -> usize {
    if s > 0.9 {
        0
    } else if s > 0.7 {
        1
    } else {
        2
    }
}
pub static PICK_APPLE: LazyLock<Vec<Size<PickFit>>> = LazyLock::new(|| {
    sizes("pickApple", &SHARES_177, |s| PickFit {
        fit: Fit::new(
            s,
            if s > 0.9 {
                1.02
            } else if s > 0.7 {
                0.95
            } else {
                0.72
            },
        ),
        fruit: FRUIT_APPLE[size_of(s)],
    })
});
pub static PICK_LEMON: LazyLock<Vec<Size<PickFit>>> = LazyLock::new(|| {
    sizes("pickLemon", &SHARES_177, |s| PickFit {
        fit: Fit::new(
            s,
            if s > 0.9 {
                0.95
            } else if s > 0.7 {
                0.88
            } else {
                0.6
            },
        ),
        fruit: FRUIT_LEMON[size_of(s)],
    })
});
/// Picking the apples (the apple tree's harvest), a size each.
pub static PICK_HIGH: LazyLock<Vec<Size<PickFit>>> = LazyLock::new(|| {
    sizes("pickHigh", &SHARES_177, |s| PickFit {
        fit: Fit::new(s, 1.0),
        fruit: HARVEST_APPLE[size_of(s)],
    })
});
/// The picking clip's length (s), and when (shares of it) the hand reaches the fruit, twists it off and is down with it.
const PICK_S: f64 = 3.3;
struct PickAt {
    reach: f64,
    twist: f64,
    down: f64,
}
const PICK_AT: PickAt = PickAt {
    reach: 0.42,
    twist: 0.6,
    down: 0.82,
};

/// Standing to reach up: on tiptoe by `tip` (m, the clip's), the chest lifting and leaning back `back` degrees, the
/// head tipped back `look` degrees to the hand (forward, if less than 0).
fn reach_body(tip: f64, back: f64, look: f64, p: f64) -> PoseSpec {
    let body = stand(StandOptions {
        breath: p,
        lean: -back,
        shift: 0.25,
        head: [-look, 4.0, 0.0],
        ..Default::default()
    });
    if tip <= 0.0 {
        return body;
    }
    let m = body.mv.unwrap();
    let lifted = body.with_move([m[0], m[1] + tip, m[2]]);
    // On tiptoe the heels come up about the balls of the feet (0.17 m ahead of the ankles).
    let toe = (tip / 0.17).min(0.9).asin();
    let ankle = [0.0, tip, -0.17 * (1.0 - toe.cos())];
    let deg = (toe * 180.0) / std::f64::consts::PI;
    lifted
        .clone()
        .merge(foot_ik(
            'l',
            ankle,
            &lifted,
            LegOptions::foot([deg, -4.0, 0.0]),
        ))
        .merge(foot_ik(
            'r',
            ankle,
            &lifted,
            LegOptions::foot([deg, 4.0, 0.0]),
        ))
        .with("ball_l", [-deg, 0.0, 0.0])
        .with("ball_r", [-deg, 0.0, 0.0])
}

/// Reaching for fruit at `at` (the clip's frame), found while baking: how high on tiptoe (enough for the right
/// shoulder to come within reach of it, at most 0.1 m), how far to lean back (for fruit over the shoulder) and to look
/// up at it from the eyes (down, at fruit below them).
fn reach_for(at: Vec3) -> Rc<dyn Fn() -> (f64, f64, f64)> {
    let found: Cell<Option<(f64, f64, f64)>> = Cell::new(None);
    Rc::new(move || {
        if let Some(f) = found.get() {
            return f;
        }
        let rf = reference();
        let eye = rf.joint("eye_r");
        let look = ((at[1] - eye[1]).atan2(at[2] - eye[2]) * 180.0) / std::f64::consts::PI;
        let back = 8.0
            * ((at[1] - rf.joint("upperarm_r")[1]) / 0.3)
                .max(0.0)
                .min(1.0);
        let arm = len(sub(rf.joint("upperarm_r"), rf.joint("lowerarm_r")))
            + len(sub(rf.joint("lowerarm_r"), rf.joint("hand_r")))
            + 0.06;
        let shoulder = point_on(&reach_body(0.0, back, look, 0.0), "upperarm_r", [0.0; 3]);
        let f = (
            (len(sub(at, shoulder)) - arm * 0.96).max(0.0).min(0.1),
            back,
            look,
        );
        found.set(Some(f));
        f
    })
}

/// Picking fruit from a tree: a look at it, the right hand up to it (on tiptoe if it is high for them, as far as they
/// reach if out of it), the left steadying the bough above; a twist off, and down to the chest with it (the `eat` clip
/// follows).
fn pick_keys(fit: PickFit) -> Vec<Key> {
    let (s, to, fruit) = (fit.fit.s, fit.fit.to, fit.fruit);
    let at = [fruit[0] / s, fruit[1] / s, (to - fruit[2]) / s];
    let bough = [at[0] - 0.16, at[1] + 0.2, at[2] - 0.03];
    let reach = reach_for(at);
    let rest = || spread!(stand(StandOptions::default()), hang_arms_default());
    let up = {
        let reach = reach.clone();
        move |t: f64, twist: f64, k: f64| -> PoseSpec {
            let (tip, back, look) = reach();
            let body = reach_body(tip * k, back * k, look + 10.0 * k, t);
            let r = arm_ik(
                'r',
                [at[0], at[1] - 0.03 * (1.0 - k), at[2]],
                &body,
                ArmOptions::new()
                    .palm()
                    .pole([0.7, -0.4, -0.6])
                    .pronate(-40.0 + 70.0 * twist)
                    .hand(wrist_roll('r', -25.0 + 15.0 * twist, 0.0, 0.0)),
            );
            let l = arm_ik(
                'l',
                bough,
                &body,
                ArmOptions::new()
                    .palm()
                    .pole([-0.7, -0.4, -0.6])
                    .pronate(40.0)
                    .hand(wrist('l', -20.0, 0.0)),
            );
            body.clone().merge(r).merge(l)
        }
    };
    let down = |t: f64, k: f64| -> PoseSpec {
        let body = stand(StandOptions {
            breath: t,
            shift: 0.2,
            head: [12.0 * k, 4.0 - 8.0 * k, 0.0],
            ..Default::default()
        });
        let r = arm_ik(
            'r',
            [0.08, 1.12, 0.3],
            &body,
            ArmOptions::new()
                .palm()
                .pole([0.6, -1.0, -0.3])
                .pronate(-50.0)
                .hand(wrist('r', 15.0, 0.0)),
        );
        spread!(body.clone(), hang_arms_default(), r)
    };
    let (u1, u2, u3, u4, u5) = (up.clone(), up.clone(), up.clone(), up.clone(), up);
    let r0 = reach.clone();
    vec![
        key(0.0, rest),
        key(0.12, move || {
            spread!(
                stand(StandOptions {
                    breath: 0.12,
                    shift: 0.2,
                    head: [-r0().2, 4.0, 0.0],
                    ..Default::default()
                }),
                hang_arms_default()
            )
        }),
        key(0.3, move || u1(0.3, 0.0, 0.6)),
        key(PICK_AT.reach, move || u2(PICK_AT.reach, 0.0, 1.0)),
        key(0.5, move || u3(0.5, 1.0, 1.0)),
        key(PICK_AT.twist, move || u4(PICK_AT.twist, 0.2, 1.0)),
        key(0.7, move || u5(0.7, 0.1, 0.5)),
        key(PICK_AT.down, move || down(PICK_AT.down, 1.0)),
        key(1.0, move || down(1.0, 0.6)),
    ]
}

/// Picking the apples (the apple tree's harvest), twice a loop: a look up, the right hand up to an apple on the low
/// boughs (on tiptoe if it is high for them), a twist off and down with it to the left hand holding the gathered ones
/// at the hip.
fn pick_high_pose(fit: PickFit) -> impl Fn(f64) -> PoseSpec {
    let (s, to, fruit) = (fit.fit.s, fit.fit.to, fit.fruit);
    let at = [fruit[0] / s, fruit[1] / s, (to - fruit[2]) / s];
    let from = [0.14, 1.18, 0.3];
    let reach = reach_for(at);
    move |p| {
        let (tip, back, look) = reach();
        let n = (p * 2.0) % 1.0;
        let k = bump(n, 0.04, 0.5, 0.16);
        let twist = bump(n, 0.36, 0.5, 0.05);
        let body = reach_body(tip * k, back * 0.5 * k, 14.0 + (look - 14.0) * k, p);
        let l = arm_ik(
            'l',
            [-0.12, 0.98, 0.22],
            &body,
            ArmOptions::new()
                .pole([-0.5, -0.8, -0.5])
                .pronate(-30.0)
                .hand(wrist('l', 30.0, 0.0)),
        );
        let r = arm_ik(
            'r',
            lerp_v(from, at, k),
            &body,
            ArmOptions::new()
                .palm()
                .pole([0.7, -0.4, -0.6])
                .pronate(40.0 + 60.0 * twist)
                .hand(wrist('r', 10.0 + 20.0 * twist, 0.0)),
        );
        body.clone().merge(l).merge(r)
    }
}

/// Tending the climbing roses on the rose-arbour swing: from in front of a front post (`STEP_IN`'s lanes, 0.75 m
/// out, a child 0.58), the bloom cut there (its stem 1.15 m up and 0.35 m out) reached and snipped off twice a loop,
/// as the apples are picked, the cut ones held at the hip.
pub static CUT_ROSE: LazyLock<Vec<Size<PickFit>>> = LazyLock::new(|| {
    sizes("cutRose", &SHARES_177, |s| {
        if s > 0.7 {
            PickFit {
                fit: Fit::new(s, 0.75),
                fruit: [0.0, 1.15 + GRIP_LEMON, 0.35],
            }
        } else {
            PickFit {
                fit: Fit::new(s, 0.58),
                fruit: [0.0, 1.15 + 0.05, 0.35],
            }
        }
    })
});

/// The cookbook lectern: its open cookbook on the desk sloping 25 degrees to the front, the pages' lower corners
/// 1.02 m up and 0.12 m out from the middle, 0.17 m either side (`BOOK`); the reader stands at its place, 0.52 m out.
const BOOK_X: f64 = 0.17;
const BOOK_Y: f64 = 1.02;
const BOOK_Z: f64 = 0.12;
const BOOK_MID: Vec3 = [0.0, 1.09, -0.01];
pub static LECTERN: LazyLock<Vec<Size<Fit>>> =
    LazyLock::new(|| sizes("readLectern", &SHARES_177, |s| Fit::new(s, 0.52)));
const LECTERN_S: f64 = 6.0;

/// Reading at the lectern: leaning in a little, the hands resting on the book's lower corners, the head bowed to the
/// page; once a loop the left hand lifts the page on its side and lays it over to the right, and goes back to its corner.
fn lectern_pose(fit: Fit) -> impl Fn(f64) -> PoseSpec {
    let (s, to) = (fit.s, fit.to);
    let o = move |x: f64, y: f64, z: f64| -> Vec3 { [x / s, y / s, (to - z) / s] };
    let left = o(-BOOK_X, BOOK_Y, BOOK_Z);
    let right = o(BOOK_X, BOOK_Y, BOOK_Z);
    let over = o(0.0, BOOK_Y + 0.16, BOOK_Z - 0.08);
    let across = o(0.12, BOOK_Y + 0.05, BOOK_Z - 0.04);
    let mid = o(BOOK_MID[0], BOOK_MID[1], BOOK_MID[2]);
    let look = reach_for(mid);
    move |p| {
        let t = p * LECTERN_S;
        // The page turn: up off the corner, over the spine, down on the right, back to the corner.
        let lift = bump(t, 0.3, 1.5, 0.35);
        let lay = bump(t, 0.7, 1.9, 0.4);
        let l = lerp_v(lerp_v(left, over, lift), across, lay * (1.0 - 0.5 * lift));
        let down = look().2;
        let body = reach_body(0.0, -8.0, down + 6.0 * lift, p);
        let al = arm_ik(
            'l',
            l,
            &body,
            ArmOptions::new()
                .palm()
                .pole([-0.7, -0.6, -0.3])
                .pronate(80.0 - 40.0 * lift)
                .hand(wrist('l', -15.0 + 25.0 * lift, 0.0)),
        );
        let ar = arm_ik(
            'r',
            right,
            &body,
            ArmOptions::new()
                .palm()
                .pole([0.7, -0.6, -0.3])
                .pronate(80.0)
                .hand(wrist('r', -15.0, 0.0)),
        );
        body.clone().merge(al).merge(ar)
    }
}

/// Under the shower (the water falls from overhead, the head under it): when (shares of a round) the hair is
/// lathered, rinsed, the body turned a quarter to the left and soaped (the left arm, the right, the chest), turned
/// back, the face rinsed.
const SHOWER_S: f64 = 14.0;
struct Shower {
    lather: [f64; 2],
    rinse: [f64; 2],
    turn: [f64; 2],
    soap: [f64; 2],
    back: [f64; 2],
    face: [f64; 2],
}
const SHOWER: Shower = Shower {
    lather: [0.04, 0.3],
    rinse: [0.3, 0.4],
    turn: [0.4, 0.48],
    soap: [0.48, 0.68],
    back: [0.68, 0.76],
    face: [0.76, 0.92],
};
/// The turn's yaw (deg, + to the right), and the steps: each foot's times and turn. A child turns the chest instead:
/// their hips are wider for their legs than the clips' reference's, so turned over planted feet they would slide.
const SHOWER_TURN: f64 = -50.0;
const SHOWER_TWIST: f64 = -40.0;
/// The shortest resident (m) who showers turning round (`shower`); shorter, `showerChild`.
pub const SHOWER_CHILD: f64 = 1.29;
struct Step {
    side: char,
    t: [f64; 2],
    from: f64,
    to: f64,
}
const SHOWER_STEPS: [Step; 4] = [
    Step {
        side: 'l',
        t: [0.405, 0.435],
        from: 0.0,
        to: 1.0,
    },
    Step {
        side: 'r',
        t: [0.44, 0.47],
        from: 0.0,
        to: 1.0,
    },
    Step {
        side: 'r',
        t: [0.685, 0.715],
        from: 1.0,
        to: 0.0,
    },
    Step {
        side: 'l',
        t: [0.72, 0.75],
        from: 1.0,
        to: 0.0,
    },
];

/// A foot's ankle offset from rest with the body turned `yaw` degrees about its middle (and the foot turned with it).
fn turned_foot(side: char, yaw: f64) -> Vec3 {
    let a = reference().joint(&format!("foot_{side}"));
    let t = turned(a, yaw);
    [t[0] - a[0], 0.0, t[2] - a[2]]
}

/// Showering: lathering the hair with both hands, the head bowed; rinsing it, the face up to the water and the hands
/// smoothing it back; a quarter turn in two steps, soaping the left arm, the right and the chest; back round, and the
/// face rinsed, the hands wiping the water down it.
fn shower_at(p: f64, turn: f64, twist: f64) -> PoseSpec {
    let s = SHOWER;
    let lather = bump(p, s.lather[0], s.lather[1], 0.03);
    let rinse = bump(p, s.rinse[0], s.rinse[1], 0.025);
    let soap = bump(p, s.soap[0], s.soap[1], 0.025);
    let face = bump(p, s.face[0], s.face[1], 0.025);
    let turn_k = ramp(p, s.turn[0], s.turn[1]) * (1.0 - ramp(p, s.back[0], s.back[1]));
    let yaw = turn * turn_k;
    let scrub = (p * TAU * 34.0).sin();
    // The head: bowed lathering, back into the water rinsing.
    let nod = 14.0 * lather - 24.0 * rinse - 18.0 * face + 6.0 * soap;
    // (The hips kept still but for the turn, the weight a little on the right: the planted feet stay put.)
    let body0 = stand(StandOptions {
        breath: p * 4.0,
        depth: 0.6,
        sink: 0.012,
        shift: 0.15,
        twist: twist * turn_k,
        head: [
            nod + 2.0 * scrub * lather,
            4.0 * (p * TAU * 3.0).sin() * soap + 0.6 * twist * turn_k,
            0.0,
        ],
        lean: -3.0 * (rinse + face) + 6.0 * soap,
        ..Default::default()
    });
    // (The breath in the chest only: the hips move only to turn.)
    let m0 = body0.mv.unwrap();
    let p0 = body0.get("pelvis").unwrap();
    let body = body0
        .clone()
        .with_move([m0[0], -0.012, m0[2]])
        .with("pelvis", [p0[0], p0[1] + yaw, p0[2]]);
    // The feet: planted where they last stepped, lifted between (the turn's two steps there and back).
    let feet = |side: char| -> PoseSpec {
        let mut at = 0.0;
        let mut lift = 0.0;
        for st in &SHOWER_STEPS {
            if st.side != side {
                continue;
            }
            if p >= st.t[1] {
                at = st.to;
            } else if p > st.t[0] {
                // Up first, across, and down onto the new place.
                let u = (p - st.t[0]) / (st.t[1] - st.t[0]);
                at = st.from + (st.to - st.from) * smooth((u - 0.2) / 0.6);
                lift = (std::f64::consts::PI * u).sin() * 0.045;
            }
        }
        let off = turned_foot(side, turn * at);
        let sx = if side == 'l' { -1.0 } else { 1.0 };
        foot_ik(
            side,
            [off[0], off[1] + lift, off[2]],
            &body,
            LegOptions::foot([lift * 150.0, turn * at + 4.0 * sx, 0.0]),
        )
    };
    let legs = feet('l').merge(feet('r'));
    let head = |x: f64, y: f64, z: f64| -> Vec3 { point_on(&body, "Head", [x, y, z]) };
    // The arms at rest by the sides, and each task's hand places (palms on the scalp, smoothing back, on the arms,
    // down the face).
    let rest = hang_arms(4.0, 9.0, 18.0);
    let body_rest = body.clone().merge(rest.clone());
    let side = |sx: f64| -> PoseSpec {
        let k = if sx < 0.0 { 'l' } else { 'r' };
        let o = if sx < 0.0 { 0.0 } else { std::f64::consts::PI };
        let scalp = head(
            sx * 0.075 + 0.015 * (p * TAU * 34.0 + o).cos(),
            0.15 + 0.015 * (p * TAU * 34.0 + o).sin(),
            0.0,
        );
        // Smoothing the hair back: from the forehead over the crown to the nape, twice.
        let back = ((p - s.rinse[0]) / (s.rinse[1] - s.rinse[0])) * 2.0 % 1.0;
        let smooth_back = head(
            sx * 0.05,
            0.12 + 0.06 * (std::f64::consts::PI * back).sin(),
            0.1 - 0.2 * back,
        );
        // Wiping the face: the palms down it from the brow to the chin, twice.
        let wipe = ((p - s.face[0]) / (s.face[1] - s.face[0])) * 2.0 % 1.0;
        let down = head(sx * 0.045, 0.11 - 0.14 * wipe, 0.13);
        let w = lather + rinse + face;
        let at = if lather != 0.0 {
            scalp
        } else if rinse != 0.0 {
            smooth_back
        } else {
            down
        };
        if w > 0.01 {
            arm_ik(
                k,
                lerp_v(
                    point_on(&body_rest, &format!("hand_{k}"), [0.0; 3]),
                    at,
                    smooth(1.0f64.min(w)),
                ),
                &body,
                ArmOptions::new()
                    .palm()
                    .pole([sx * 1.0, 0.1, -0.2])
                    .pronate(if lather != 0.0 { 20.0 } else { -10.0 })
                    .hand(wrist(k, -20.0, 0.0)),
            )
        } else {
            PoseSpec::new()
        }
    };
    // Soaping: the right hand along the left arm (held a little out), then the left along the right, then both over the chest.
    let mut arms = spread!(rest.clone(), side(-1.0), side(1.0));
    if soap > 0.01 {
        let u = (p - s.soap[0]) / (s.soap[1] - s.soap[0]);
        let rub = (p * TAU * 26.0).sin();
        if u < 0.4 {
            let held = body
                .clone()
                .with("upperarm_l", hang('l', 25.0, 22.0))
                .with("lowerarm_l", elbow('l', 35.0, 40.0))
                .with("hand_l", wrist('l', 10.0, 0.0));
            let along = 0.15 + 0.6 * (0.5 + 0.5 * ((u / 0.4) * std::f64::consts::PI * 3.0).sin());
            let on = if along < 0.5 {
                point_on(
                    &held,
                    "upperarm_l",
                    [
                        -0.14 * (along / 0.5) * 2.0,
                        -0.14 * (along / 0.5) * 2.0,
                        0.05,
                    ],
                )
            } else {
                point_on(
                    &held,
                    "lowerarm_l",
                    [
                        -0.18 * (along - 0.5) * 2.0,
                        -0.18 * (along - 0.5) * 2.0,
                        0.05,
                    ],
                )
            };
            let r = arm_ik(
                'r',
                lerp_v(point_on(&body_rest, "hand_r", [0.0; 3]), on, soap),
                &body,
                ArmOptions::new()
                    .palm()
                    .pole([0.6, -0.8, -0.3])
                    .pronate(60.0)
                    .hand(wrist('r', 10.0, 0.0)),
            );
            arms = rest
                .clone()
                .with_opt("upperarm_l", held.get("upperarm_l"))
                .with_opt("lowerarm_l", held.get("lowerarm_l"))
                .with_opt("hand_l", held.get("hand_l"))
                .merge(r);
        } else if u < 0.8 {
            let held = body
                .clone()
                .with("upperarm_r", hang('r', 25.0, 22.0))
                .with("lowerarm_r", elbow('r', 35.0, 40.0))
                .with("hand_r", wrist('r', 10.0, 0.0));
            let along =
                0.15 + 0.6 * (0.5 + 0.5 * (((u - 0.4) / 0.4) * std::f64::consts::PI * 3.0).sin());
            let on = if along < 0.5 {
                point_on(
                    &held,
                    "upperarm_r",
                    [
                        0.14 * (along / 0.5) * 2.0,
                        -0.14 * (along / 0.5) * 2.0,
                        0.05,
                    ],
                )
            } else {
                point_on(
                    &held,
                    "lowerarm_r",
                    [
                        0.18 * (along - 0.5) * 2.0,
                        -0.18 * (along - 0.5) * 2.0,
                        0.05,
                    ],
                )
            };
            let l = arm_ik(
                'l',
                lerp_v(point_on(&body_rest, "hand_l", [0.0; 3]), on, soap),
                &body,
                ArmOptions::new()
                    .palm()
                    .pole([-0.6, -0.8, -0.3])
                    .pronate(60.0)
                    .hand(wrist('l', 10.0, 0.0)),
            );
            arms = rest
                .clone()
                .with_opt("upperarm_r", held.get("upperarm_r"))
                .with_opt("lowerarm_r", held.get("lowerarm_r"))
                .with_opt("hand_r", held.get("hand_r"))
                .merge(l);
        } else {
            let chest = |sx: f64| -> Vec3 {
                point_on(
                    &body,
                    "spine_03",
                    [
                        sx * 0.07 + 0.03 * rub,
                        -0.05 + 0.05 * (p * TAU * 26.0).cos(),
                        0.14,
                    ],
                )
            };
            let l = arm_ik(
                'l',
                lerp_v(point_on(&body_rest, "hand_l", [0.0; 3]), chest(-1.0), soap),
                &body,
                ArmOptions::new()
                    .palm()
                    .pole([-0.8, -0.8, -0.2])
                    .pronate(70.0)
                    .hand(wrist('l', 10.0, 0.0)),
            );
            let r = arm_ik(
                'r',
                lerp_v(point_on(&body_rest, "hand_r", [0.0; 3]), chest(1.0), soap),
                &body,
                ArmOptions::new()
                    .palm()
                    .pole([0.8, -0.8, -0.2])
                    .pronate(70.0)
                    .hand(wrist('r', 10.0, 0.0)),
            );
            arms = spread!(rest.clone(), l, r);
        }
    }
    spread!(body.clone(), legs, arms)
}

/// A guitar held across the body: its body against the belly a little to the right (`GUITAR_BODY`, m from the spine's
/// base: to the right, up, out in front), the neck out to the left in the plane of the body, tilted up 30 degrees and
/// angled 13 degrees forward (`GUITAR_NECK`), the left hand on it `reach` m along (about the third fret: 0.55 m on a
/// guitar, 0.27 on a ukulele); the right forearm over the body's upper edge, the hand strumming over the sound hole.
const GUITAR_BODY: Vec3 = [0.08, -0.03, 0.17];
const GUITAR_NECK: Vec3 = [-0.844, 0.5, 0.195];
pub struct GuitarReach {
    pub long: f64,
    pub short: f64,
}
pub const GUITAR_REACH: GuitarReach = GuitarReach {
    long: 0.55,
    short: 0.27,
};
/// A short one (a ukulele) is held this much higher, up at the chest.
const GUITAR_UP_SHORT: f64 = 0.12;

/// Playing a guitar (`reach`: the neck's length to the left hand; held `up` m higher): two bars of down-up strums,
/// the head bent to the strings, nodding, the left hand shifting along the neck.
fn strum_pose(reach: f64, up: f64) -> impl Fn(f64) -> PoseSpec {
    move |p| {
        let nod = (p * TAU * 2.0).sin();
        let body = stand(StandOptions {
            breath: p,
            shift: 0.3 + 0.1 * (p * TAU).sin(),
            lean: 4.0,
            twist: 4.0,
            head: [18.0 + 3.0 * nod, -14.0, -4.0],
            ..Default::default()
        });
        let base = point_on(&body, "spine_01", [0.0; 3]);
        let b = [
            base[0] + GUITAR_BODY[0],
            base[1] + GUITAR_BODY[1] + up,
            base[2] + GUITAR_BODY[2],
        ];
        // The fretting hand moves up the neck and back once a loop (a chord change).
        let fret = reach * (1.0 - 0.12 * bump(p, 0.45, 0.95, 0.1));
        let l = [
            b[0] + GUITAR_NECK[0] * fret,
            b[1] + GUITAR_NECK[1] * fret - 0.02,
            b[2] + GUITAR_NECK[2] * fret + 0.04,
        ];
        // Down-up strums, four a loop: over the sound hole, a hand's width out from the face.
        let strum = (p * TAU * 4.0).sin();
        let r = [b[0] - 0.05, b[1] + 0.02 + 0.06 * strum, b[2] + 0.09];
        let al = arm_ik(
            'l',
            l,
            &body,
            ArmOptions::new()
                .palm()
                .pole([-0.5, -1.0, -0.2])
                .pronate(-70.0)
                .hand(wrist('l', 25.0, 10.0)),
        );
        let ar = arm_ik(
            'r',
            r,
            &body,
            ArmOptions::new()
                .palm()
                .pole([0.7, 0.3, -0.6])
                .pronate(70.0)
                .hand(wrist('r', 10.0 + 12.0 * strum, 0.0)),
        );
        body.clone().merge(al).merge(ar)
    }
}

/// The vibration plate: stood on its deck (content `stand`, 0.12 m up) at the middle, facing its column; its grips,
/// bars running fore and aft, 0.26 m to either side, 0.96 m over the deck and 0.12 m ahead (`PLATE_GRIP`, m: across,
/// up from the deck, ahead). A size per height.
const PLATE_GRIP: Vec3 = [0.26, 0.96, 0.12];
pub static PLATE_HOLD: LazyLock<Vec<Size<Fit>>> =
    LazyLock::new(|| sizes("plateHold", &SHARES_177, |s| Fit::new(s, 0.0)));

/// Standing on the plate holding both grips, the knees soft, the weight shifting a little while it shakes.
fn plate_pose(fit: Fit) -> impl Fn(f64) -> PoseSpec {
    let s = fit.s;
    move |p| {
        let body = stand(StandOptions {
            shift: 0.25 * (p * TAU).sin(),
            breath: p,
            lean: 3.0,
            head: [6.0, 3.0 * (p * TAU).sin(), 0.0],
            ..Default::default()
        });
        let grip = |sx: f64| -> Vec3 {
            [
                (sx * PLATE_GRIP[0]) / s,
                PLATE_GRIP[1] / s,
                PLATE_GRIP[2] / s,
            ]
        };
        let l = arm_ik(
            'l',
            grip(-1.0),
            &body,
            ArmOptions::new()
                .palm()
                .pole([-0.5, -1.0, -0.4])
                .pronate(10.0)
                .hand(wrist('l', 0.0, 0.0)),
        );
        let r = arm_ik(
            'r',
            grip(1.0),
            &body,
            ArmOptions::new()
                .palm()
                .pole([0.5, -1.0, -0.4])
                .pronate(10.0)
                .hand(wrist('r', 0.0, 0.0)),
        );
        body.clone().merge(l).merge(r)
    }
}

/// Warming up at a fire (`warmHands`): seconds round, and the hands held out to it (model space, m: across, up, out).
const WARM_S: f64 = 7.0;
const WARM_OUT: Vec3 = [0.17, 1.0, 0.45];

/// Warming up standing at a fire (a fire pit): leant a little towards it, the hands held out over it, palms to the
/// flames, turned now and then; then brought together and rubbed, and held out again.
fn warm_pose(p: f64) -> PoseSpec {
    let rub = bump(p, 0.5, 0.86, 0.1);
    let turn = (p * TAU * 2.0).sin() * (1.0 - rub);
    let scrub = (p * TAU * 14.0).sin() * rub;
    let body = stand(StandOptions {
        shift: 0.4 * (p * TAU).sin(),
        breath: p * 2.0,
        lean: 7.0 - 3.0 * rub,
        head: [14.0 - 6.0 * rub, 4.0 * (p * TAU).sin(), 0.0],
        ..Default::default()
    });
    let out = |sx: f64| -> Vec3 {
        [
            sx * (WARM_OUT[0] + 0.02 * turn * sx),
            WARM_OUT[1] + 0.01 * turn,
            WARM_OUT[2],
        ]
    };
    let together = |sx: f64| -> Vec3 { [sx * 0.035, 1.07 + 0.03 * scrub * sx, 0.3 + 0.01 * scrub] };
    let at = |sx: f64| lerp_v(out(sx), together(sx), rub);
    let l = arm_ik(
        'l',
        at(-1.0),
        &body,
        ArmOptions::new()
            .pole([-0.4, -1.0, -0.3])
            .pronate(75.0 - 75.0 * rub + 12.0 * turn)
            .hand(wrist('l', -35.0 + 35.0 * rub, 0.0)),
    );
    let r = arm_ik(
        'r',
        at(1.0),
        &body,
        ArmOptions::new()
            .pole([0.4, -1.0, -0.3])
            .pronate(75.0 - 75.0 * rub - 12.0 * turn)
            .hand(wrist('r', -35.0 + 35.0 * rub, 0.0)),
    );
    spread!(body.clone(), l, r)
}

pub fn use_clips() -> Vec<ClipDef> {
    let mut out = Vec::new();
    for s in EYEPIECE.iter() {
        out.push(cycle(
            &s.clip,
            ClipOptions::new(6.0, true),
            eyepiece_pose(s.fit),
        ));
    }
    for s in PICK_APPLE.iter().chain(PICK_LEMON.iter()) {
        out.push(clip(
            &s.clip,
            ClipOptions::new(PICK_S, false),
            pick_keys(s.fit),
        ));
    }
    for s in PICK_HIGH.iter().chain(CUT_ROSE.iter()) {
        out.push(cycle(
            &s.clip,
            ClipOptions::new(3.2, true),
            pick_high_pose(s.fit),
        ));
    }
    for s in LECTERN.iter() {
        out.push(cycle(
            &s.clip,
            ClipOptions::new(LECTERN_S, true),
            lectern_pose(s.fit),
        ));
    }
    out.push(cycle(
        "shower",
        ClipOptions::new(SHOWER_S, true).open(),
        |p| shower_at(p, SHOWER_TURN, 0.0),
    ));
    out.push(cycle(
        "showerChild",
        ClipOptions::new(SHOWER_S, true).open(),
        |p| shower_at(p, 0.0, SHOWER_TWIST),
    ));
    out.push(cycle(
        "strum",
        ClipOptions::new(2.0, true),
        strum_pose(GUITAR_REACH.long, 0.0),
    ));
    out.push(cycle(
        "strumShort",
        ClipOptions::new(2.0, true),
        strum_pose(GUITAR_REACH.short, GUITAR_UP_SHORT),
    ));
    out.push(cycle(
        "warmHands",
        ClipOptions::new(WARM_S, true).open(),
        warm_pose,
    ));
    for s in PLATE_HOLD.iter() {
        out.push(cycle(
            &s.clip,
            ClipOptions::new(3.0, true),
            plate_pose(s.fit),
        ));
    }
    out
}
