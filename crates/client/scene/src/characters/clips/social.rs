//! Socials' own body language, standing on the relaxed stance (`stand`, the feet planted): a port of
//! characters/clips/social.ts (S-03). The socials the runtime tells apart each have a gesture of their own instead
//! of the chat's `talk`, short and looping for as long as a turn of the conversation lasts. Then the reactions:
//! laughing, a shrug, being turned down (`rebuffed`) and turning someone down (`refuse`). And the phone held in
//! front (`phoneText`). An arm not gesturing hangs (`hang_arms`), blended into the gesture by its weight, so
//! nothing jumps as one fades in and out.

use super::dsl::{ClipDef, ClipOptions, PoseSpec, Rot, Vec3, cycle, mix};
use super::idle::{StandOptions, TAU, bump, hang_arms, stand};
use super::ik::{ArmOptions, arm_ik, lerp_v, on_body, wrist};
use client_base::noise::{lerp, smooth};

/// A hand placed by IK (`at`: the palm centre, on the body the numbers were written on), weighted `w` against the
/// hanging arm.
#[derive(Clone, Copy)]
struct Hand {
    at: Vec3,
    w: Option<f64>,
    pole: Option<Vec3>,
    pronate: Option<f64>,
    hand: Option<Rot>,
}

fn h(at: Vec3) -> Hand {
    Hand {
        at,
        w: None,
        pole: None,
        pronate: None,
        hand: None,
    }
}
impl Hand {
    fn w(mut self, w: f64) -> Hand {
        self.w = Some(w);
        self
    }
    fn pole(mut self, p: Vec3) -> Hand {
        self.pole = Some(p);
        self
    }
    fn pron(mut self, p: f64) -> Hand {
        self.pronate = Some(p);
        self
    }
    fn wr(mut self, side: char, flex: f64) -> Hand {
        self.hand = Some(wrist(side, flex, 0.0));
        self
    }
    fn wr2(mut self, side: char, flex: f64, dev: f64) -> Hand {
        self.hand = Some(wrist(side, flex, dev));
        self
    }
}

/// One side's bones of a pose.
fn side_of(spec: &PoseSpec, s: char) -> PoseSpec {
    let mut out = PoseSpec::new();
    for (k, v) in &spec.bones {
        if k.ends_with(&format!("_{s}")) {
            out.bones.insert(k.clone(), *v);
        }
    }
    out
}

/// Both arms on a body pose: each placed by IK, faded in by its weight from the hanging arm (`rest`).
fn arms(body: &PoseSpec, l: Hand, r: Hand, rest: Option<PoseSpec>) -> PoseSpec {
    let rest = rest.unwrap_or_else(|| hang_arms(5.0, 7.0, 16.0));
    let one = |s: char, hand: Hand| -> PoseSpec {
        let w = hand.w.unwrap_or(1.0);
        let own = side_of(&rest, s);
        if w <= 0.001 {
            return own;
        }
        let opts = ArmOptions {
            pole: Some(
                hand.pole
                    .unwrap_or([if s == 'l' { -0.4 } else { 0.4 }, -1.0, -0.2]),
            ),
            pronate: hand.pronate,
            hand: hand.hand,
            palm: true,
        };
        let ik = arm_ik(s, on_body(hand.at), body, opts);
        if w >= 0.999 { ik } else { mix(&own, &ik, w) }
    };
    body.clone().merge(one('l', l)).merge(one('r', r))
}

/// Two gestures in turn (weights `a` and `b`, not overlapping): the weight of either, and how far from the first to the second.
fn turn(a: f64, b: f64) -> (f64, f64) {
    let w = a + b;
    (w, if w > 1e-6 { b / w } else { 0.0 })
}

/// The shoulders raised (+) or dropped (-), degrees.
fn shoulders(body: PoseSpec, up: f64) -> PoseSpec {
    let l = body.get("clavicle_l").unwrap_or([0.0; 3]);
    let r = body.get("clavicle_r").unwrap_or([0.0; 3]);
    body.with("clavicle_l", [l[0], l[1], l[2] - up])
        .with("clavicle_r", [r[0], r[1], r[2] + up])
}

/// An open hand, the fingers a little curled (gestures), and the fingers curled like claws (the prank's "boo").
fn open() -> PoseSpec {
    PoseSpec::new()
        .with("fingers_01", [0.0, 0.0, 12.0])
        .with("fingers_02", [0.0, 0.0, 10.0])
        .with("thumb_01", [4.0, 0.0, 4.0])
}
fn claw() -> PoseSpec {
    PoseSpec::new()
        .with("fingers_01", [0.0, 0.0, 35.0])
        .with("fingers_02", [0.0, 0.0, 60.0])
        .with("thumb_01", [10.0, -3.0, 10.0])
}

fn body(p: f64, o: StandOptions) -> PoseSpec {
    stand(StandOptions { breath: p, ..o })
}

fn so() -> StandOptions {
    StandOptions::default()
}

/// Compliment: the right hand opens out to the other, palm up ("you look lovely"), then two light claps of delight.
fn compliment_pose(p: f64) -> PoseSpec {
    let offer = bump(p, 0.02, 0.5, 0.12);
    let clap = bump(p, 0.52, 0.96, 0.1);
    let beat = ((p - 0.56) * TAU * 5.0).sin().max(0.0) * clap;
    let (rw, rk) = turn(offer, clap);
    let b = body(
        p,
        StandOptions {
            shift: 0.4 * (p * TAU).sin(),
            lean: 2.0,
            twist: 8.0 * offer,
            head: [4.0 * clap - 3.0 * offer, -6.0 * offer, 9.0 * offer],
            ..so()
        },
    );
    arms(
        &b,
        h([-0.03 - 0.05 * beat, 1.22, 0.3])
            .w(clap)
            .pron(5.0)
            .wr('l', -5.0),
        h(lerp_v(
            [0.26, 1.13 + 0.03 * (p * TAU * 3.0).sin(), 0.36],
            [0.03 + 0.05 * beat, 1.22, 0.3],
            rk,
        ))
        .w(rw)
        .pron(lerp(-80.0, 5.0, rk))
        .wr('r', lerp(-15.0, -5.0, rk)),
        None,
    )
    .merge(open())
}

/// Deep talk: leaning in, the fingertips together before the belly, then the chin on the right hand, the left arm
/// across under its elbow (thinking); slow nods.
fn deep_talk_pose(p: f64) -> PoseSpec {
    let think = bump(p, 0.5, 0.98, 0.14);
    let tap = 0.012 * (p * TAU * 6.0).sin() * (1.0 - think);
    let b = body(
        p,
        StandOptions {
            shift: -0.35 + 0.15 * (p * TAU).sin(),
            lean: 5.0,
            fwd: 0.015,
            depth: 1.3,
            head: [
                6.0 + 5.0 * (p * TAU * 2.0).sin() * (1.0 - think) - 6.0 * think,
                4.0 * think,
                6.0 * think,
            ],
            ..so()
        },
    );
    arms(
        &b,
        h(lerp_v([-0.03, 1.1, 0.25 + tap], [0.12, 1.12, 0.15], think))
            .pole([-0.3, -1.0, 0.0])
            .pron(10.0 + 60.0 * think)
            .wr('l', -20.0 + 45.0 * think),
        h(lerp_v([0.03, 1.1, 0.25 + tap], [0.03, 1.44, 0.17], think))
            .pole([0.5, -1.0, 0.1])
            .pron(10.0 - 30.0 * think)
            .wr('r', -25.0 - 30.0 * think),
        None,
    )
    .merge(open())
}

/// Flirting: the weight on one hip, the left hand on it, the right running through the hair behind the ear; a coy
/// tilt of the head.
fn flirt_pose(p: f64) -> PoseSpec {
    let hair = bump(p, 0.08, 0.62, 0.16);
    let b = body(
        p,
        StandOptions {
            shift: 0.75 + 0.2 * (p * TAU).sin(),
            twist: -6.0,
            head: [
                -2.0 + 4.0 * hair,
                6.0 - 4.0 * hair,
                12.0 + 4.0 * (p * TAU).sin(),
            ],
            ..so()
        },
    );
    arms(
        &b,
        h([-0.25, 0.98, -0.02])
            .pole([-1.0, -0.2, -0.6])
            .pron(60.0)
            .wr2('l', -30.0, 20.0),
        h([0.13, 1.6 - 0.04 * (p * TAU * 2.0).sin(), -0.03])
            .w(hair)
            .pole([1.0, -0.2, -0.3])
            .pron(-40.0)
            .wr('r', 20.0),
        None,
    )
    .merge(open())
}

/// Sweet talk: the hands clasped at the heart, leaning in and swaying; then the right reaches out softly towards the
/// other's arm.
fn sweet_talk_pose(p: f64) -> PoseSpec {
    let reach = bump(p, 0.52, 0.92, 0.14);
    let sway = (p * TAU).sin();
    let b = body(
        p,
        StandOptions {
            shift: 0.5 * sway,
            lean: 5.0,
            fwd: 0.02,
            twist: 4.0 * sway,
            head: [4.0, -5.0 * sway, 10.0 - 3.0 * sway],
            ..so()
        },
    );
    arms(
        &b,
        h([-0.02, 1.2, 0.2])
            .pole([-0.5, -1.0, -0.1])
            .pron(10.0)
            .wr('l', 10.0),
        h(lerp_v([0.03, 1.2, 0.22], [0.2, 1.22, 0.45], reach))
            .pole([0.5, -1.0, -0.1])
            .pron(10.0 + 40.0 * reach)
            .wr('r', 10.0 - 10.0 * reach),
        None,
    )
    .merge(open())
}

/// Arguing: leaning in, both palms up and shaken ("what?"), then the right hand chopping down hard twice.
fn argue_pose(p: f64) -> PoseSpec {
    let what = bump(p, 0.02, 0.48, 0.1);
    let chop = bump(p, 0.5, 0.98, 0.08);
    let down = ((p - 0.5) * TAU * 2.0).sin().abs();
    let shake = (p * TAU * 8.0).sin() * what;
    let (rw, rk) = turn(what, chop);
    let b = body(
        p,
        StandOptions {
            shift: 0.25 * (p * TAU).sin(),
            lean: 7.0,
            fwd: 0.02,
            twist: -8.0 * chop,
            head: [-6.0 + 6.0 * chop * down, 6.0 * shake, 0.0],
            ..so()
        },
    );
    arms(
        &b,
        h([-0.24 - 0.02 * shake, 1.18, 0.32])
            .w(what)
            .pron(-80.0)
            .wr('l', -20.0),
        h(lerp_v(
            [0.24 + 0.02 * shake, 1.18, 0.32],
            [0.12, 1.32 - 0.24 * down, 0.38],
            rk,
        ))
        .w(rw)
        .pron(lerp(-80.0, 0.0, rk))
        .wr('r', lerp(-20.0, 0.0, rk)),
        None,
    )
    .merge(open())
}

/// An insult: the chin up, the left hand on the hip, the right flicking out at the other, dismissive.
fn insult_pose(p: f64) -> PoseSpec {
    let flick = bump(p, 0.15, 0.7, 0.1);
    let snap = (std::f64::consts::PI * smooth((p - 0.3) / 0.25)).sin();
    let b = body(
        p,
        StandOptions {
            shift: -0.6,
            lean: -3.0,
            twist: 10.0 * flick,
            head: [-10.0, -10.0 + 6.0 * flick, -6.0],
            ..so()
        },
    );
    arms(
        &b,
        h([-0.25, 0.98, -0.02])
            .pole([-1.0, -0.2, -0.6])
            .pron(60.0)
            .wr2('l', -30.0, 20.0),
        h([0.24 + 0.08 * snap, 1.22, 0.38 + 0.06 * snap])
            .w(flick)
            .pron(40.0 + 60.0 * snap)
            .wr('r', -20.0 - 30.0 * snap),
        None,
    )
    .merge(open())
}

/// Apologising: the head bowed, the right hand flat on the heart; then both hands open low, palms up ("I'm sorry"),
/// the shoulders up.
fn apologize_pose(p: f64) -> PoseSpec {
    let heart = bump(p, 0.02, 0.5, 0.12);
    let opn = bump(p, 0.52, 0.98, 0.14);
    let (rw, rk) = turn(heart, opn);
    let b = shoulders(
        body(
            p,
            StandOptions {
                shift: 0.3 * (p * TAU).sin(),
                lean: 4.0,
                head: [16.0 - 4.0 * opn, 0.0, 6.0 * opn],
                ..so()
            },
        ),
        6.0 * opn,
    );
    arms(
        &b,
        h([-0.3, 1.04, 0.22]).w(opn).pron(-80.0).wr('l', -15.0),
        h(lerp_v([-0.05, 1.28, 0.14], [0.3, 1.04, 0.22], rk))
            .w(rw)
            .pole([lerp(0.6, 0.4, rk), -1.0, lerp(-0.3, -0.2, rk)])
            .pron(lerp(20.0, -80.0, rk))
            .wr('r', lerp(15.0, -15.0, rk)),
        None,
    )
    .merge(open())
}

/// Telling a joke: leaning in, the hands shaping the story; then the punchline, both arms thrown out wide, leaning back.
fn joke_pose(p: f64) -> PoseSpec {
    let tell = bump(p, 0.02, 0.5, 0.1);
    let punch = bump(p, 0.55, 0.95, 0.08);
    let s = (p * TAU * 4.0).sin();
    let (tw, tk) = turn(tell, punch);
    let b = body(
        p,
        StandOptions {
            shift: 0.3 * (p * TAU).sin(),
            lean: 6.0 * tell - 7.0 * punch,
            fwd: 0.02 * tell - 0.015 * punch,
            twist: 6.0 * s * tell,
            head: [5.0 * tell - 12.0 * punch, 6.0 * s * tell, 4.0 * punch],
            ..so()
        },
    );
    arms(
        &b,
        h(lerp_v([-0.13 - 0.03 * s, 1.15, 0.3], [-0.4, 1.3, 0.22], tk))
            .w(tw)
            .pron(lerp(-40.0, -80.0, tk))
            .wr('l', -15.0),
        h(lerp_v([0.13 - 0.03 * s, 1.15, 0.3], [0.4, 1.3, 0.22], tk))
            .w(tw)
            .pron(lerp(-40.0, -80.0, tk))
            .wr('r', -15.0),
        None,
    )
    .merge(open())
}

/// Introducing oneself: the right hand to one's own chest ("I'm ..."), then held out for a handshake, thumb up, pumping.
fn introduce_pose(p: f64) -> PoseSpec {
    let me = bump(p, 0.02, 0.42, 0.1);
    let shake = bump(p, 0.48, 0.96, 0.12);
    let pump = 0.025 * ((p - 0.5) * TAU * 6.0).sin() * shake;
    let (rw, rk) = turn(me, shake);
    let b = body(
        p,
        StandOptions {
            shift: 0.3 * (p * TAU).sin(),
            lean: 2.0 + 4.0 * shake,
            head: [6.0 * shake + 3.0 * me, 0.0, 4.0 * me],
            ..so()
        },
    );
    arms(
        &b,
        h([0.0, 0.0, 0.0]).w(0.0),
        h(lerp_v([0.01, 1.25, 0.15], [0.12, 1.05 + pump, 0.42], rk))
            .w(rw)
            .pole([lerp(0.6, 0.4, rk), -1.0, lerp(-0.3, -0.2, rk)])
            .pron(lerp(20.0, 0.0, rk))
            .wr('r', lerp(10.0, -5.0, rk)),
        None,
    )
    .merge(open())
}

/// Asking to be partners: the hands clasped low, the head down, shy; then both held out, palms up, the head up, hoping.
fn ask_partner_pose(p: f64) -> PoseSpec {
    let ask = bump(p, 0.5, 0.96, 0.14);
    let b = body(
        p,
        StandOptions {
            shift: 0.45 * (p * TAU * 2.0).sin() * (1.0 - ask),
            lean: 2.0 + 3.0 * ask,
            head: [12.0 - 16.0 * ask, 0.0, 8.0 * ask],
            ..so()
        },
    );
    arms(
        &b,
        h(lerp_v([-0.02, 1.0, 0.16], [-0.14, 1.1, 0.36], ask))
            .pole([-0.4, -1.0, -0.1])
            .pron(-30.0 - 50.0 * ask)
            .wr('l', 0.0),
        h(lerp_v([0.02, 1.0, 0.17], [0.14, 1.1, 0.36], ask))
            .pole([0.4, -1.0, -0.1])
            .pron(-30.0 - 50.0 * ask)
            .wr('r', 0.0),
        None,
    )
    .merge(open())
}

/// Breaking up: the right hand rubbing the brow, the head down; then both hands, palms down, sweeping apart ("it's over").
fn break_up_pose(p: f64) -> PoseSpec {
    let brow = bump(p, 0.02, 0.46, 0.12);
    let cut = bump(p, 0.52, 0.98, 0.1);
    let apart = smooth((p - 0.58) / 0.22);
    let (rw, rk) = turn(brow, cut);
    let b = body(
        p,
        StandOptions {
            shift: -0.4,
            lean: 3.0,
            head: [14.0 * brow - 4.0 * cut, 0.0, 0.0],
            ..so()
        },
    );
    arms(
        &b,
        h([-0.06 - 0.26 * apart, 1.12, 0.34])
            .w(cut)
            .pron(85.0)
            .wr('l', -5.0),
        h(lerp_v(
            [0.06 + 0.02 * (p * TAU * 6.0).sin(), 1.58, 0.16],
            [0.06 + 0.26 * apart, 1.12, 0.34],
            rk,
        ))
        .w(rw)
        .pole([lerp(0.8, 0.4, rk), -1.0, -0.2])
        .pron(lerp(-20.0, 85.0, rk))
        .wr('r', lerp(20.0, -5.0, rk)),
        None,
    )
    .merge(open())
}

/// A prank: crouched and creeping in, then up with both clawed hands by the head ("boo!"), then a laugh and a point
/// at the other.
fn prank_pose(p: f64) -> PoseSpec {
    let creep = bump(p, 0.0, 0.38, 0.1);
    let boo = bump(p, 0.36, 0.66, 0.06);
    let laugh = bump(p, 0.66, 1.0, 0.1);
    let bounce = (p * TAU * 6.0).sin().abs() * laugh;
    let (tw, tk) = turn(boo, laugh);
    let b = body(
        p,
        StandOptions {
            sink: 0.06 * creep + 0.01 * bounce,
            lean: 12.0 * creep - 6.0 * boo + 6.0 * laugh,
            fwd: 0.03 * boo,
            head: [
                -6.0 * creep - 8.0 * boo - 8.0 * laugh + 4.0 * bounce,
                0.0,
                0.0,
            ],
            ..so()
        },
    );
    arms(
        &b,
        h(lerp_v([-0.22, 1.55, 0.25], [-0.04, 1.08, 0.16], tk))
            .w(tw)
            .pron(lerp(-90.0, 20.0, tk))
            .wr('l', lerp(-30.0, 0.0, tk)),
        h(lerp_v([0.22, 1.55, 0.25], [0.18, 1.25, 0.42], tk))
            .w(tw)
            .pron(lerp(-90.0, 0.0, tk))
            .wr('r', lerp(-30.0, 0.0, tk)),
        None,
    )
    .merge(mix(&open(), &claw(), boo))
}

/// Laughing: the head thrown back, the shoulders shaking, a hand on the belly; bent over once with a slap of the thigh.
fn laugh_pose(p: f64) -> PoseSpec {
    let fold = bump(p, 0.45, 0.8, 0.12);
    let shake = (p * TAU * 7.0).sin().abs();
    let b = shoulders(
        body(
            p,
            StandOptions {
                shift: 0.3 * (p * TAU).sin(),
                lean: -5.0 + 16.0 * fold + 2.0 * shake,
                head: [-14.0 + 18.0 * fold + 5.0 * shake, 0.0, 4.0],
                ..so()
            },
        ),
        3.0 * shake,
    );
    arms(
        &b,
        h([-0.2, 0.86, 0.2]).w(fold).pron(40.0).wr('l', 0.0),
        h([0.02, 1.07, 0.15])
            .pole([0.6, -1.0, -0.3])
            .pron(30.0)
            .wr('r', 10.0),
        None,
    )
    .merge(open())
}

/// A shrug: the shoulders up, the forearms out with the palms up, the head tilted; and down again.
fn shrug_pose(p: f64) -> PoseSpec {
    let up = bump(p, 0.1, 0.75, 0.2);
    let b = shoulders(
        body(
            p,
            StandOptions {
                shift: -0.3,
                lean: -1.0,
                head: [0.0, -4.0 * up, 12.0 * up],
                ..so()
            },
        ),
        12.0 * up,
    );
    arms(
        &b,
        h([-0.34, 1.04, 0.2]).w(up).pron(-85.0).wr('l', -20.0),
        h([0.34, 1.04, 0.2]).w(up).pron(-85.0).wr('r', -20.0),
        None,
    )
    .merge(open())
}

/// Turned down: the shoulders dropped, the head bowed and turned aside, a sigh; a hand rubbing the back of the neck.
fn rebuffed_pose(p: f64) -> PoseSpec {
    let neck = bump(p, 0.35, 0.85, 0.15);
    let b = shoulders(
        body(
            p,
            StandOptions {
                shift: -0.7,
                lean: 6.0,
                depth: 2.0,
                head: [20.0, -14.0 + 4.0 * neck, -5.0],
                ..so()
            },
        ),
        -6.0 + 3.0 * neck,
    );
    arms(
        &b,
        h([0.0, 0.0, 0.0]).w(0.0),
        h([0.06 + 0.015 * (p * TAU * 6.0).sin(), 1.5, -0.05])
            .w(neck)
            .pole([0.5, 0.3, 1.0])
            .pron(-60.0)
            .wr('r', 40.0),
        Some(hang_arms(9.0, 4.0, 12.0)),
    )
}

/// Turning someone down (a hug, a kiss): leaning away, the head drawn back and turned aside, the right hand up, palm
/// out, between them.
fn refuse_pose(p: f64) -> PoseSpec {
    let push = 0.02 * (p * TAU * 2.0).sin();
    let b = body(
        p,
        StandOptions {
            shift: -0.6,
            lean: -9.0,
            fwd: -0.04,
            twist: -8.0,
            head: [-6.0, -22.0 + 3.0 * (p * TAU).sin(), 6.0],
            ..so()
        },
    );
    arms(
        &b,
        h([-0.12, 1.15, 0.16])
            .pole([-0.5, -1.0, -0.2])
            .pron(30.0)
            .wr('l', 10.0),
        h([0.1, 1.36, 0.42 + push])
            .pole([0.5, -1.0, -0.2])
            .pron(0.0)
            .wr('r', -65.0),
        None,
    )
    .merge(open())
}

/// Texting and scrolling: the phone in both hands before the chest, the head bowed over it, the thumbs tapping and swiping.
fn phone_text_pose(p: f64) -> PoseSpec {
    let swipe = bump(p, 0.55, 0.78, 0.06);
    let tap_r = (p * TAU * 9.0).sin().max(0.0) * (1.0 - swipe);
    let tap_l = (p * TAU * 9.0 + 2.0).sin().max(0.0) * (1.0 - swipe);
    let b = body(
        p,
        StandOptions {
            shift: 0.35 * (p * TAU).sin(),
            lean: 4.0,
            head: [
                26.0 + 2.0 * (p * TAU * 2.0).sin(),
                2.0 * (p * TAU).sin(),
                0.0,
            ],
            ..so()
        },
    );
    arms(
        &b,
        h([-0.045, 1.16, 0.27])
            .pole([-0.5, -1.0, -0.1])
            .pron(-55.0)
            .wr('l', -10.0),
        h([0.045, 1.16 + 0.01 * swipe, 0.27])
            .pole([0.5, -1.0, -0.1])
            .pron(-55.0)
            .wr('r', -10.0),
        None,
    )
    .with("fingers_01", [0.0, 0.0, 55.0])
    .with("fingers_02", [0.0, 0.0, 45.0])
    .with("thumb_01_l", [8.0 + 6.0 * tap_l, -3.0, 10.0])
    .with("thumb_02_l", [18.0 + 16.0 * tap_l, -10.0, -15.0])
    .with(
        "thumb_01_r",
        [
            8.0 + 6.0 * tap_r + 4.0 * swipe,
            -3.0,
            10.0 + 10.0 * (std::f64::consts::PI * swipe).sin(),
        ],
    )
    .with("thumb_02_r", [18.0 + 16.0 * tap_r, -10.0, -15.0])
}

pub fn social_clips() -> Vec<ClipDef> {
    let o = |s: f64| ClipOptions::new(s, true).open();
    vec![
        cycle("compliment", o(3.0), compliment_pose),
        cycle("deepTalk", o(4.0), deep_talk_pose),
        cycle("flirt", o(3.2), flirt_pose),
        cycle("sweetTalk", o(3.4), sweet_talk_pose),
        cycle("argue", o(2.2), argue_pose),
        cycle("insult", o(2.4), insult_pose),
        cycle("apologize", o(3.4), apologize_pose),
        cycle("joke", o(2.8), joke_pose),
        cycle("introduce", o(3.0), introduce_pose),
        cycle("askPartner", o(3.2), ask_partner_pose),
        cycle("breakUp", o(3.0), break_up_pose),
        cycle("prank", o(2.6), prank_pose),
        cycle("laugh", o(2.0), laugh_pose),
        cycle("shrug", o(2.4), shrug_pose),
        cycle("rebuffed", ClipOptions::new(2.6, true), rebuffed_pose),
        cycle("refuse", o(2.4), refuse_pose),
        cycle("phoneText", ClipOptions::new(3.0, true), phone_text_pose),
    ]
}
