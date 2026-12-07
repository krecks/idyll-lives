//! Reaching up to things at fixed heights, standing (`STEP_IN` steps the user up to each and picks the size for
//! their height, as the street's clips): clean things put away in a wall cupboard, the longcase clock wound at its
//! dial, the songbird feeder's house filled from a scoop, lines written on the whiteboard, reaching down into the
//! chest freezer under its lid, and the doorbell pressed: a port of
//! characters/clips/reach.ts (S-03). Each size is fitted to a body of its share `s` of the reference skeleton's size
//! standing `to` m from the object's middle: the object's points (m: `x` to the user's right, `y` up, `z` from its
//! middle towards the user) divided by `s` give the clip's. They go up on tiptoe, lift the shoulder and lean in as
//! far as the hands need (`up_for`), and reach as far as they can if it is out of reach. The dishes, the key, the
//! scoop and the marker are mimed.

use super::dsl::{ClipDef, ClipOptions, PoseSpec, Vec3, cycle, mix, reference};
use super::games::{TKey, tiptoe, tk, track};
use super::idle::{StandOptions, TAU, bump, hang_arms, stand};
use super::ik::{ArmOptions, LegOptions, arm_ik, foot_ik, len, lerp_v, point_on, sub, wrist};
use super::street::{Fit, Fitted, SHARES_177, Size, sizes};
use super::uses::stoop_body;
use client_base::noise::smooth;
use std::sync::LazyLock;

/// The smallest share that reaches a wall cupboard's pulls or the clock's dial (a teen's; a child's doesn't).
const REACHES_UP: f64 = 0.75;
/// From the shoulder to the palm's centre, a little short of straight (m, reference skeleton).
const ARM: f64 = 0.57;
/// The most a reach goes up on tiptoe (m, the clip's), lifts the shoulder (deg) and leans in (deg).
struct Up {
    tip: f64,
    shrug: f64,
    lean: f64,
}
const UP: Up = Up {
    tip: 0.08,
    shrug: 18.0,
    lean: 34.0,
};

/// A point of the object (m: to the user's right, up, from its middle towards the user) in the clip's frame.
fn at(fit: &Fit, x: f64, y: f64, z: f64) -> Vec3 {
    [x / fit.s, y / fit.s, (fit.to - z) / fit.s]
}

/// A hand's place and how it is held (`arm_ik`'s options), `w` of the way there from hanging (default all).
#[derive(Clone, Copy)]
struct Hand {
    at: Vec3,
    w: Option<f64>,
    opts: ArmOptions,
}

fn hand_of(at: Vec3, w: Option<f64>, pole: Vec3, pronate: f64, hand: [f64; 3]) -> Hand {
    Hand {
        at,
        w,
        opts: ArmOptions::new().pole(pole).pronate(pronate).hand(hand),
    }
}

/// Standing, reaching up: on tiptoe by `tip` (m, the clip's), the shoulders lifted `shrug` degrees (the side
/// reaching most, `side`, all of it), the back leant in `lean` degrees (the hips back to keep over the feet), the head
/// looking `head` (nod, turn, tilt); the weight to the right by `shift`.
fn up_body(tip: f64, shrug: f64, lean: f64, head: Vec3, p: f64, shift: f64, side: f64) -> PoseSpec {
    let b = stand(StandOptions {
        breath: p,
        depth: 0.6,
        lean,
        shift,
        head,
        fwd: -0.0018 * lean.max(0.0),
        ..Default::default()
    });
    let cl = b.get("clavicle_l").unwrap_or([0.0; 3]);
    let cr = b.get("clavicle_r").unwrap_or([0.0; 3]);
    let body = b
        .with(
            "clavicle_l",
            [
                cl[0],
                cl[1],
                cl[2] - shrug * if side < 0.0 { 1.0 } else { 0.4 },
            ],
        )
        .with(
            "clavicle_r",
            [
                cr[0],
                cr[1],
                cr[2] + shrug * if side > 0.0 { 1.0 } else { 0.4 },
            ],
        );
    if tip <= 0.0005 {
        return body;
    }
    let m = body.mv.unwrap();
    let lifted = body.with_move([m[0], m[1] + tip, m[2]]);
    let (ankle, deg) = tiptoe(tip);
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

/// Looking ahead, a little down (the clip's frame).
const AHEAD: Vec3 = [0.0, 1.45, 1.5];
/// Where a hanging hand's palm is, about (the clip's frame).
const REST_L: Vec3 = [-0.2, 0.9, 0.06];
const REST_R: Vec3 = [0.2, 0.9, 0.06];

#[derive(Default)]
struct UpOpts {
    lean: Option<f64>,
    shift: Option<f64>,
    tip: Option<bool>,
}

/// The body for reaching the hands' places (a None hand hangs): how far up on tiptoe, the shoulder lifted and leant
/// in, the least that brings each place within reach, found by halving along one path, all of it if out of reach;
/// `lean` more leant in anyway. The head looks at `look`. A hand on its way from hanging (`w` under 1) goes from where
/// the hanging hand's palm is, so it leaves and comes back to it.
fn up_for(l: Option<Hand>, r: Option<Hand>, look: Option<Vec3>, p: f64, o: UpOpts) -> PoseSpec {
    let mut goals: Vec<(char, Vec3)> = Vec::new();
    if let Some(l) = l {
        goals.push(('l', lerp_v(REST_L, l.at, l.w.unwrap_or(1.0))));
    }
    if let Some(r) = r {
        goals.push(('r', lerp_v(REST_R, r.at, r.w.unwrap_or(1.0))));
    }
    let top = goals.iter().fold(0.0f64, |a, (_, g)| a.max(g[1]));
    // (How much of the path is up on tiptoe: places above about the shoulders' height; how far it leans in: as far as
    // a place is out in front of the shoulders.)
    let high = ((top - 1.3) / 0.25).max(0.0).min(1.0);
    let out = goals.iter().fold(0.0f64, |a, (_, g)| a.max(g[2]));
    let most = UP.lean * (1.0 - high + high * ((out - 0.3) / 0.3).max(0.0).min(1.0));
    let side = match (l, r) {
        (Some(l), Some(r)) => {
            if r.w.unwrap_or(1.0) * r.at[1] >= l.w.unwrap_or(1.0) * l.at[1] {
                1.0
            } else {
                -1.0
            }
        }
        (None, Some(_)) => 1.0,
        _ => -1.0,
    };
    let shift = o.shift.unwrap_or(0.2);
    let lean_at = |u: f64| {
        o.lean.unwrap_or(0.0) + most * (high * (2.0 * u - 1.0).max(0.0) + (1.0 - high) * u)
    };
    let tipping = if o.tip == Some(false) { 0.0 } else { UP.tip };
    let make = |u: f64, head: Vec3| {
        up_body(
            tipping * high * 1.0f64.min(2.0 * u),
            UP.shrug * high * 1.0f64.min(2.0 * u),
            lean_at(u),
            head,
            p,
            shift,
            side,
        )
    };
    let short = |u: f64| -> f64 {
        let b = make(u, [0.0; 3]);
        goals
            .iter()
            .map(|(s, g)| len(sub(*g, point_on(&b, &format!("upperarm_{s}"), [0.0; 3]))) - ARM)
            .fold(-1.0, f64::max)
    };
    let mut u = 0.0;
    if !goals.is_empty() && short(0.0) > 0.0 {
        let (mut lo, mut hi) = (0.0, 1.0);
        if short(1.0) > 0.0 {
            lo = hi;
        } else {
            for _ in 0..12 {
                let mid = (lo + hi) / 2.0;
                if short(mid) > 0.0 {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
        }
        let _ = lo;
        u = hi;
    }
    // The head turned and nodded to the place looked at, from the eyes (the lean already pitches it a third).
    let mut head = [6.0, 0.0, 0.0];
    if let Some(look) = look {
        let eye = point_on(&make(u, [0.0; 3]), "Head", [0.0, 0.08, 0.08]);
        let d = sub(look, eye);
        let elev = (d[1].atan2(d[0].hypot(d[2])) * 180.0) / std::f64::consts::PI;
        head = [
            (-elev - 0.3 * lean_at(u)).min(40.0).max(-45.0),
            ((d[0].atan2(d[2]) * 180.0) / std::f64::consts::PI) * 0.8,
            0.0,
        ];
    }
    hands_on(make(u, head), l, r)
}

/// The hands at their places on `body` (a None hand hangs; one on its way from hanging, `w` under 1, blended from the
/// hanging arm).
fn hands_on(body: PoseSpec, l: Option<Hand>, r: Option<Hand>) -> PoseSpec {
    let hang = body.clone().merge(hang_arms(5.0, 8.0, 16.0));
    let rf = reference();
    let arm = |s: char, h: Option<Hand>| -> PoseSpec {
        let Some(h) = h else { return PoseSpec::new() };
        let sx = if s == 'l' { -1.0 } else { 1.0 };
        let w = h.w.unwrap_or(1.0);
        let mut opts = h.opts;
        opts.palm = true;
        opts.pole = opts.pole.or(Some([0.7 * sx, -0.6, -0.4]));
        if w >= 1.0 {
            return arm_ik(s, h.at, &body, opts);
        }
        // (On the way from hanging: placed along the way from the hanging palm, and blended from the hanging arm.)
        let from = point_on(
            &hang,
            &format!("hand_{s}"),
            [rf.grip[0] * -sx, rf.grip[1], rf.grip[2]],
        );
        let mut own = PoseSpec::new();
        for b in ["upperarm", "lowerarm", "hand"] {
            let k = format!("{b}_{s}");
            own = own.with_opt(k.clone(), hang.get(&k));
        }
        mix(&own, &arm_ik(s, lerp_v(from, h.at, w), &body, opts), w)
    };
    hang.clone().merge(arm('l', l)).merge(arm('r', r))
}

/// A hand's track (in seconds; a None place: hanging).
type HTrack = Vec<(f64, Option<Vec3>)>;

/// Its place at `t` (held from the nearest place while hanging) and how far from hanging it is (0 hanging, 1 at it).
fn placed(keys: &HTrack, t: f64) -> (Vec3, f64) {
    // (A hand going back to hanging holds its last place, one coming from it the next.)
    let k: Vec<TKey<Vec3>> = keys
        .iter()
        .enumerate()
        .map(|(i, (kt, v))| {
            let place = v
                .or(if i > 0 { keys[i - 1].1 } else { None })
                .or_else(|| keys[i..].iter().find_map(|(_, n)| *n))
                .unwrap_or(REST_R);
            tk(*kt, place)
        })
        .collect();
    let w: Vec<TKey<f64>> = keys
        .iter()
        .map(|(kt, v)| tk(*kt, if v.is_some() { 1.0 } else { 0.0 }))
        .collect();
    (track(&k, t), track(&w, t))
}

/// A track's hand at `t` (None while it hangs), held as `opts` say.
fn hand_on(keys: &HTrack, t: f64, opts: ArmOptions) -> Option<Hand> {
    let (place, w) = placed(keys, t);
    if w > 0.001 {
        Some(Hand {
            at: place,
            w: Some(w),
            opts,
        })
    } else {
        None
    }
}

// --- wall cupboards -----------------------------------------------------------------------------

/// A cupboard's door that opens: its hinge and pull (m to the user's right), the pull's height and depth, the hand
/// that opens it. They open 100 degrees in 0.8 s as the use starts and close after 1.5 s more.
#[derive(Clone, Copy, Debug)]
pub struct Door {
    hand: char,
    hinge: f64,
    pull: f64,
    y: f64,
    z: f64,
}
/// A cupboard: its doors, where the stack is taken from (the worktop under it, the china cabinet's base) and put (the
/// shelf), and how far from its middle the user stands, by their share of the size.
#[derive(Clone, Copy, Debug)]
pub struct Cupboard {
    doors: &'static [Door],
    from: Vec3,
    shelf: Vec3,
    to: fn(f64) -> f64,
}
const WALL_PULL_Y: f64 = 1.56;
const WALL_PULL_Z: f64 = -0.04;
static WALL_DOORS: [Door; 2] = [
    Door {
        hand: 'r',
        hinge: 0.487,
        pull: 0.06,
        y: WALL_PULL_Y,
        z: WALL_PULL_Z,
    },
    Door {
        hand: 'l',
        hinge: -0.487,
        pull: -0.06,
        y: WALL_PULL_Y,
        z: WALL_PULL_Z,
    },
];
static GLASS_DOORS: [Door; 1] = [Door {
    hand: 'l',
    hinge: -0.48,
    pull: -0.04,
    y: 1.6,
    z: -0.02,
}];
static CORNER_DOORS: [Door; 1] = [Door {
    hand: 'r',
    hinge: 0.47,
    pull: -0.06,
    y: 1.6,
    z: -0.02,
}];
static HUTCH_DOORS: [Door; 1] = [Door {
    hand: 'r',
    hinge: 0.43,
    pull: 0.04,
    y: 1.45,
    z: -0.03,
}];
fn to_wall(s: f64) -> f64 {
    0.36 + 0.08 * s
}
fn to_hutch(s: f64) -> f64 {
    0.33 + 0.08 * s
}
/// The cupboards (`STEP_IN`), by name, in the TS's order.
pub fn cupboards() -> [(&'static str, Cupboard); 4] {
    [
        // Over a 0.6 m deep worktop (its front about 0.17 m out): the toes up to it.
        (
            "putAway",
            Cupboard {
                doors: &WALL_DOORS,
                from: [0.0, 0.95, 0.08],
                shelf: [0.0, 1.51, -0.24],
                to: to_wall,
            },
        ),
        (
            "putAwayGlass",
            Cupboard {
                doors: &GLASS_DOORS,
                from: [0.0, 0.95, 0.08],
                shelf: [-0.18, 1.51, -0.25],
                to: to_wall,
            },
        ),
        (
            "putAwayCorner",
            Cupboard {
                doors: &CORNER_DOORS,
                from: [0.1, 0.95, 0.08],
                shelf: [0.16, 1.51, -0.24],
                to: to_wall,
            },
        ),
        // The china cabinet stands on the floor, its base's top 0.9 m up and 0.09 m out.
        (
            "putAwayHutch",
            Cupboard {
                doors: &HUTCH_DOORS,
                from: [0.0, 0.93, -0.04],
                shelf: [0.2, 1.43, -0.2],
                to: to_hutch,
            },
        ),
    ]
}
/// The cupboards by object def (`STEP_IN`).
pub const CUPBOARD_OF: [(&str, &str); 4] = [
    ("wallCabinet", "putAway"),
    ("wallCabinetGlass", "putAwayGlass"),
    ("wallCabinetCorner", "putAwayCorner"),
    ("chinaCabinet", "putAwayHutch"),
];
#[derive(Clone, Copy, Debug)]
pub struct CupboardFit {
    pub fit: Fit,
    pub cupboard: Cupboard,
}
impl Fitted for CupboardFit {
    fn set_s(&mut self, s: f64) {
        self.fit.s = s;
    }
    fn base(&self) -> Fit {
        self.fit
    }
}
/// The sizes of each cupboard's clip by name.
type PutAway = Vec<(&'static str, Vec<Size<CupboardFit>>)>;
pub static PUT_AWAY: LazyLock<PutAway> = LazyLock::new(|| {
    cupboards()
        .into_iter()
        .map(|(name, c)| {
            (
                name,
                sizes(name, &SHARES_177, move |s| CupboardFit {
                    fit: Fit::new(s, (c.to)(s)),
                    cupboard: c,
                }),
            )
        })
        .collect()
});
/// A cupboard's sizes by its name.
pub fn put_away(name: &str) -> Option<&'static Vec<Size<CupboardFit>>> {
    PUT_AWAY.iter().find(|(n, _)| *n == name).map(|(_, v)| v)
}
const CUPBOARD_S: f64 = 3.2;

/// A door's pull opened `deg` degrees (towards the user, about its hinge), m in the object's frame, and a hand's
/// place on it a little in front.
fn pull_at(d: &Door, deg: f64) -> Vec3 {
    let a = (deg * std::f64::consts::PI) / 180.0;
    [
        d.hinge + (d.pull - d.hinge) * a.cos(),
        d.y,
        d.z + (d.pull - d.hinge).abs() * a.sin() + 0.03,
    ]
}

/// Putting clean things away: up to the pulls (on tiptoe as far as needed) and the doors drawn open along their
/// swing, the hands down to the stack on the worktop, lifted up and slid onto the shelf, out again, and a door pushed
/// shut as it closes. A child, who can't reach, puts the stack on the worktop's back under it, looking up.
fn cupboard_pose(fit: CupboardFit) -> impl Fn(f64) -> PoseSpec {
    let (s, c) = (fit.fit.s, fit.cupboard);
    let reaches = s >= REACHES_UP;
    let f = fit.fit;
    let o = move |v: [f64; 3]| at(&f, v[0], v[1], v[2]);
    let from = move |dx: f64| o([c.from[0] + dx, c.from[1], c.from[2]]);
    let put = if reaches {
        c.shelf
    } else {
        [
            c.shelf[0],
            c.from[1] + 0.02,
            c.shelf[2] + (c.from[2] - c.shelf[2]) * 0.45,
        ]
    };
    let shelf = move |dx: f64, dy: f64, dz: f64| o([put[0] + dx, put[1] + dy, put[2] + dz]);
    let mut tracks: [HTrack; 2] = [Vec::new(), Vec::new()];
    // The stack in both hands, under it, the palms up.
    let stack = |side: char| if side == 'l' { -0.11 } else { 0.11 };
    for (idx, side) in ['l', 'r'].into_iter().enumerate() {
        let door = c.doors.iter().find(|d| d.hand == side);
        let mut keys: HTrack = vec![(0.0, None)];
        match door {
            Some(d) if reaches => {
                keys.push((0.45, Some(o(pull_at(d, 0.0)))));
                keys.push((0.6, Some(o(pull_at(d, 0.0)))));
                for (t, deg) in [(0.75, 15.0), (0.9, 32.0), (1.05, 48.0)] {
                    keys.push((t, Some(o(pull_at(d, deg)))));
                }
            }
            _ => keys.push((0.9, None)),
        }
        keys.push((1.4, Some(from(stack(side)))));
        keys.push((1.55, Some(from(stack(side)))));
        keys.push((1.95, Some(shelf(stack(side), 0.06, 0.14))));
        keys.push((2.15, Some(shelf(stack(side), 0.0, 0.0))));
        keys.push((2.3, Some(shelf(stack(side), 0.02, 0.16))));
        if let Some(d) = door
            && reaches
        {
            // Its door pushed shut along its swing (the model's closes from 2.3 s to 3.1 s).
            for (t, deg) in [(2.55, 70.0), (2.75, 45.0), (2.95, 15.0)] {
                keys.push((t, Some(o(pull_at(d, deg)))));
            }
        }
        keys.push((CUPBOARD_S, None));
        tracks[idx] = keys;
    }
    // Up at the doors (a child at the shelf out of reach), down to the stack, up with it to the shelf, at the door shutting.
    let up = if reaches {
        o([0.0, c.doors[0].y, c.doors[0].z])
    } else {
        o([0.0, c.shelf[1] + 0.1, c.shelf[2]])
    };
    let look_keys = vec![
        tk(0.0, up),
        tk(1.05, up),
        tk(1.4, from(0.0)),
        tk(1.6, from(0.0)),
        tk(1.95, shelf(0.0, 0.05, 0.0)),
        tk(2.35, shelf(0.0, 0.05, 0.0)),
        tk(2.7, up),
        tk(CUPBOARD_S, up),
    ];
    move |p| {
        let t = p * CUPBOARD_S;
        // The palms up under the stack while it is carried; on a pull, the fist thumb up.
        let carry = bump(t, 1.25, 2.4, 0.12);
        let hand = |side: char| {
            let sx = if side == 'l' { -1.0 } else { 1.0 };
            let idx = if side == 'l' { 0 } else { 1 };
            hand_on(
                &tracks[idx],
                t,
                ArmOptions::new()
                    .pronate(10.0 - 80.0 * carry)
                    .pole([0.75 * sx, -0.7, -0.3 + 0.2 * carry])
                    .hand(wrist(side, -10.0 * carry, 0.0)),
            )
        };
        up_for(
            hand('l'),
            hand('r'),
            Some(track(&look_keys, t)),
            p,
            UpOpts {
                lean: Some(4.0 * carry),
                shift: Some(0.15),
                tip: None,
            },
        )
    }
}

// --- the longcase clock ---------------------------------------------------------------------------

/// The grandfather clock: the dial 1.77 m up, its face 0.044 m behind the middle; the winding holes either side under
/// its middle (`HOLES`), the hood's left side (`HOOD`, where the other hand steadies it), and the trunk door's window
/// from 0.6 to 1.4 m, 0.08 m behind the middle (a child's hands in at the weights' chains, `CHAINS`).
const HOLES: Vec3 = [0.065, 1.7, -0.044 + 0.07];
const HOOD: Vec3 = [-0.25, 1.74, -0.03];
const CHAIN_X: f64 = 0.06;
const CHAIN_Y: [f64; 2] = [0.78, 1.08];
const CHAIN_Z: f64 = -0.12;
pub static CLOCK: LazyLock<Vec<Size<Fit>>> = LazyLock::new(|| {
    sizes("windClock", &SHARES_177, |s| {
        Fit::new(
            s,
            if s > 0.9 {
                0.35
            } else if s > 0.7 {
                0.3
            } else {
                0.25
            },
        )
    })
});
const CLOCK_S: f64 = 4.5;

/// Winding the clock: up to the dial, the key into the right-hand hole and four turns of the wrist, across to the
/// left-hand one and four more, the left hand on the hood's side; down, and a look at the time. A child pulls the
/// weights' chains up hand over hand through the trunk door's window.
fn clock_pose(fit: Fit) -> Box<dyn Fn(f64) -> PoseSpec> {
    let s = fit.s;
    let o = move |x: f64, y: f64, z: f64| at(&fit, x, y, z);
    if s < REACHES_UP {
        return Box::new(move |p| {
            let t = p * CLOCK_S;
            // Four pulls, a hand each in turn: up the chain, closed on it, down.
            let n = ((t - 0.4) / 0.9).min(3.999).max(0.0);
            let k = n % 1.0;
            let right = n.floor() % 2.0 == 0.0;
            let on = bump(t, 0.2, 4.1, 0.35);
            let (low, high) = (CHAIN_Y[0], CHAIN_Y[1]);
            let pull = |mine: bool| {
                if mine {
                    high - (high - low) * (std::f64::consts::FRAC_PI_2 * k).sin()
                } else {
                    low + (high - low) * k
                }
            };
            let hand = |side: char, mine: bool| -> Option<Hand> {
                if on < 0.001 {
                    return None;
                }
                let sx = if side == 'l' { -1.0 } else { 1.0 };
                Some(hand_of(
                    o(sx * CHAIN_X, pull(mine), CHAIN_Z),
                    Some(on),
                    [0.8 * sx, -0.8, -0.2],
                    0.0,
                    wrist(side, 10.0, 0.0),
                ))
            };
            up_for(
                hand('l', !right),
                hand('r', right),
                Some(o(0.0, 0.95, CHAIN_Z)),
                p,
                UpOpts {
                    lean: Some(6.0),
                    ..Default::default()
                },
            )
        });
    }
    let right = o(HOLES[0], HOLES[1], HOLES[2]);
    let left = o(-HOLES[0], HOLES[1], HOLES[2]);
    let hood = o(HOOD[0], HOOD[1], HOOD[2]);
    let r_track: HTrack = vec![
        (0.0, None),
        (0.55, Some(right)),
        (2.05, Some(right)),
        (2.4, Some(left)),
        (3.9, Some(left)),
        (4.35, None),
        (CLOCK_S, None),
    ];
    let l_track: HTrack = vec![
        (0.0, None),
        (0.5, Some(hood)),
        (3.9, Some(hood)),
        (4.35, None),
        (CLOCK_S, None),
    ];
    Box::new(move |p| {
        let t = p * CLOCK_S;
        // Four turns of the key in each hole: the wrist rolls and comes back for the next.
        let turning = bump(t, 0.6, 2.0, 0.08) + bump(t, 2.45, 3.85, 0.08);
        let roll = 45.0 * (((t - 0.6) / 0.35) * TAU).sin() * turning;
        let r = hand_on(
            &r_track,
            t,
            ArmOptions::new()
                .pronate(20.0 + roll)
                .pole([0.8, -0.6, -0.2])
                .hand(wrist('r', -15.0, 0.0)),
        );
        let l = hand_on(
            &l_track,
            t,
            ArmOptions::new()
                .pronate(70.0)
                .pole([-0.8, -0.6, -0.2])
                .hand(wrist('l', -10.0, 0.0)),
        );
        let look = lerp_v(
            o(0.0, 1.77, -0.04),
            placed(&r_track, t.max(0.55).min(3.9)).0,
            bump(t, 0.25, 4.1, 0.3),
        );
        up_for(l, r, Some(look), p, UpOpts::default())
    })
}

// --- the bird feeder ------------------------------------------------------------------------------

/// The songbird feeder, used from its post (`STEP_IN`'s lane): its house 1.38 to 1.58 m up, its front 0.13 m behind
/// the middle and its middle 0.22 m, the roof lifted for a refill; the seed tray round the post at 1.38 m, its front
/// 0.06 m behind the middle.
const HOUSE_TOP: f64 = 1.6;
const HOUSE_MID: f64 = -0.22;
const TRAY: Vec3 = [0.0, 1.41, -0.08];
pub static FEEDER: LazyLock<Vec<Size<Fit>>> = LazyLock::new(|| {
    sizes("fillFeeder", &SHARES_177, |s| {
        Fit::new(
            s,
            if s > 0.9 {
                0.25
            } else if s > 0.7 {
                0.22
            } else {
                0.18
            },
        )
    })
});
const FEEDER_S: f64 = 4.0;

/// Filling the feeder: the left hand steadying the house, the scoop (mimed, in the right) up over its open top and
/// tipped twice to pour, down to the hip again. A child, who can't reach the house, tips it onto the tray.
fn feeder_pose(fit: Fit) -> impl Fn(f64) -> PoseSpec {
    let s = fit.s;
    let o = move |x: f64, y: f64, z: f64| at(&fit, x, y, z);
    let reaches = s >= REACHES_UP;
    let over = if reaches {
        o(0.03, HOUSE_TOP + 0.1, HOUSE_MID + 0.03)
    } else {
        o(TRAY[0] + 0.05, TRAY[1], TRAY[2])
    };
    let side = if reaches {
        o(-0.13, 1.47, HOUSE_MID)
    } else {
        o(-0.12, TRAY[1] - 0.02, TRAY[2] - 0.04)
    };
    let low = [0.17, 1.0, 0.2];
    let r_keys: Vec<TKey<Vec3>> = vec![
        tk(0.0, low),
        tk(0.7, [over[0] + 0.04, over[1] - 0.06, over[2] - 0.06]),
        tk(1.0, over),
        tk(2.3, over),
        tk(2.7, [over[0] + 0.03, over[1] - 0.04, over[2] - 0.05]),
        tk(3.4, low),
        tk(FEEDER_S, low),
    ];
    let l_track: HTrack = vec![
        (0.0, None),
        (0.6, Some(side)),
        (2.6, Some(side)),
        (3.2, None),
        (FEEDER_S, None),
    ];
    move |p| {
        let t = p * FEEDER_S;
        // Tipped to pour twice, and back level.
        let tip = bump(t, 1.05, 1.6, 0.15) + bump(t, 1.7, 2.25, 0.15);
        let r = hand_of(
            track(&r_keys, t),
            None,
            [0.8, -0.6, -0.3],
            -20.0 + 90.0 * tip,
            wrist('r', -10.0 + 10.0 * tip, 15.0 * tip),
        );
        let l = hand_on(
            &l_track,
            t,
            ArmOptions::new()
                .pronate(80.0)
                .pole([-0.8, -0.6, -0.3])
                .hand(wrist('l', -10.0, 0.0)),
        );
        up_for(
            l,
            Some(r),
            Some(lerp_v(AHEAD, over, bump(t, 0.2, 3.1, 0.4))),
            p,
            UpOpts::default(),
        )
    }
}

// --- the whiteboard -------------------------------------------------------------------------------

/// The office whiteboard: the board from 1.11 to 1.69 m up, its face 0.4155 m behind the middle; the marker's tip on
/// it with the fist 0.065 m off (`PEN`). Three lines are written, the highest a little over the shoulders and lower
/// the smaller the writer (`lines`, m up).
const FACE: f64 = -0.4155;
const PEN: f64 = 0.065;
#[derive(Clone, Copy, Debug)]
pub struct BoardFit {
    pub fit: Fit,
    pub lines: [f64; 3],
}
impl Fitted for BoardFit {
    fn set_s(&mut self, s: f64) {
        self.fit.s = s;
    }
    fn base(&self) -> Fit {
        self.fit
    }
}
pub static BOARD: LazyLock<Vec<Size<BoardFit>>> = LazyLock::new(|| {
    sizes("writeBoard", &SHARES_177, |s| {
        if s > 0.9 {
            BoardFit {
                fit: Fit::new(s, 0.04),
                lines: [1.52, 1.43, 1.34],
            }
        } else if s > 0.7 {
            BoardFit {
                fit: Fit::new(s, -0.02),
                lines: [1.43, 1.35, 1.27],
            }
        } else {
            BoardFit {
                fit: Fit::new(s, -0.08),
                lines: [1.3, 1.23, 1.16],
            }
        }
    })
});
const BOARD_S: f64 = 6.0;
/// A line written from `x0` to `x1` (m, to the user's right) in this long (s), then the hand back to the next line's start.
const LINE_X0: f64 = -0.14;
const LINE_X1: f64 = 0.24;
const LINE_WRITE: f64 = 1.55;
const LINE_BACK: f64 = 0.45;

/// Writing on the whiteboard: three lines left to right at the board, the letters' strokes up and down and the marker
/// lifted between words, back to the start of the next one lower; the weight and the head going with the hand, the
/// other hand holding the cap at the waist.
fn board_pose(fit: BoardFit) -> impl Fn(f64) -> PoseSpec {
    let f = fit.fit;
    let o = move |x: f64, y: f64, z: f64| at(&f, x, y, z);
    let each = LINE_WRITE + LINE_BACK;
    move |p| {
        let t = p * BOARD_S;
        let i = 2.0f64.min((t / each).floor()) as usize;
        let u = t - i as f64 * each;
        let x;
        let mut y = fit.lines[i];

        let off = if u < LINE_WRITE {
            let k = u / LINE_WRITE;
            x = LINE_X0 + (LINE_X1 - LINE_X0) * k;
            // Letters: up and down strokes; a gap (the marker off the board) between words.
            y += 0.018 * (k * TAU * 11.0).sin();
            0.025 * bump(k, 0.3, 0.36, 0.02) + 0.025 * bump(k, 0.66, 0.72, 0.02)
        } else {
            // Off the board and back to the left, down to the next line (or round to the first).
            let k = smooth(1.0f64.min((u - LINE_WRITE) / LINE_BACK));
            let next = fit.lines[(i + 1) % 3];
            x = LINE_X1 + (LINE_X0 - LINE_X1) * k;
            y += (next - y) * k;
            0.06 * (std::f64::consts::PI * k).sin()
        };
        let pen = o(x, y, FACE + PEN + off);
        let r = hand_of(pen, None, [0.8, -0.6, -0.2], 40.0, wrist('r', 15.0, 0.0));
        let l = hand_of(
            [-0.1, 1.02, 0.22],
            None,
            [-0.5, -1.0, -0.2],
            60.0,
            wrist('l', 20.0, 0.0),
        );
        up_for(
            Some(l),
            Some(r),
            Some(pen),
            p,
            UpOpts {
                shift: Some(0.3 * (x / 0.2)),
                tip: Some(false),
                lean: None,
            },
        )
    }
}

// --- the chest freezer ----------------------------------------------------------------------------

/// The chest freezer (`crates/art/wet/src/kitchen/freezers.rs`, 2 x 1, 0.68 m deep against the wall): the box's rim
/// 0.82 m up, its front's face 0.25 m out from the middle; the lid hinged along its back (0.845 m up, 0.41 m behind
/// the middle), its handle at the front, 0.68 m from the hinge. The lid lifts 85 degrees in 1.2 s as the use starts (`lid_open`), stays up 3.5 s and
/// comes down in 1.2 s. Used from `CHEST_TO` m out (`actions::stand_back`), the toes at the box.
struct Lid {
    y: f64,
    z: f64,
    dy: f64,
    dz: f64,
    deg: f64,
    open: f64,
    held: f64,
}
const LID: Lid = Lid {
    y: 0.845,
    z: -0.41,
    dy: 0.015,
    dz: 0.68,
    deg: 85.0,
    open: 1.2,
    held: 3.5,
};
pub const CHEST_TO: f64 = 0.45;
pub static CHEST: LazyLock<Vec<Size<Fit>>> =
    LazyLock::new(|| sizes("chestFetch", &SHARES_177, |s| Fit::new(s, CHEST_TO)));
const CHEST_S: f64 = 6.4;

/// The lid's lift (deg) `t` s into the use.
fn lid_at(t: f64) -> f64 {
    let shut = LID.open + LID.held;
    LID.deg
        * if t < LID.open {
            smooth(t / LID.open)
        } else if t < shut {
            1.0
        } else {
            1.0 - smooth((t - shut) / LID.open)
        }
}

/// The lid's handle `x` m to the user's right, `t` s into the use (m: the object's frame).
fn lid_handle(t: f64, x: f64) -> Vec3 {
    let a = lid_at(t).to_radians();
    [
        x,
        LID.y + LID.dz * a.sin() + LID.dy * a.cos(),
        LID.z + LID.dz * a.cos() - LID.dy * a.sin(),
    ]
}

/// Where the hands go into the well (m, the object's frame: the right's; the left's mirrored), by the size: a
/// grown-up's near its floor, a child's just under the rim.
fn well_of(s: f64) -> Vec3 {
    if s > 0.9 {
        [0.13, 0.4, -0.08]
    } else if s > 0.7 {
        [0.13, 0.48, -0.02]
    } else {
        [0.12, 0.62, 0.1]
    }
}

/// Getting something out of the chest freezer: the right hand to the lid's handle, lifting it with it as it swings up
/// and letting it go on; bent over the rim (from the hips, the knees giving), both hands down into the well, rummaging
/// and taking hold; straightening up with it at the chest; the right hand up to meet the lid as it comes down and
/// lowering it shut, back to the side. The smaller let it go sooner going up and meet it lower coming down.
fn chest_pose(fit: Fit) -> impl Fn(f64) -> PoseSpec {
    let s = fit.s;
    let o = move |v: Vec3| at(&fit, v[0], v[1], v[2]);
    let w = well_of(s);
    let well = move |sx: f64, dx: f64, dz: f64| o([sx * w[0] + dx, w[1], w[2] + dz]);
    let rim = move |sx: f64| o([sx * 0.15, 0.95, 0.22]);
    let held = |sx: f64| -> Vec3 { [sx * 0.08, 1.12, 0.3] };
    let stoop = |bend: f64, p: f64, gaze: f64| stoop_body(bend, -0.0016 * bend, 0.0, p, gaze);
    // How far bent over the rim for the hands to be in the well (found while baking, at the first pose): the
    // shoulders within an arm of it.
    let deep_found = std::cell::Cell::new(-1.0f64);
    let deep = move || {
        if deep_found.get() < 0.0 {
            let mut d = 10.0;
            while d < 85.0
                && len(sub(
                    well(1.0, 0.0, 0.0),
                    point_on(&stoop(d, 0.0, 60.0), "upperarm_r", [0.0; 3]),
                )) > ARM
            {
                d += 1.0;
            }
            deep_found.set(d);
        }
        deep_found.get()
    };
    // The lid lifted with the hand as far as the size reaches up (the times it is let go at and caught at, coming down).
    let (lets, caught) = if s > 0.9 {
        (0.7, 5.25)
    } else if s > 0.7 {
        (0.5, 5.4)
    } else {
        (0.4, 5.55)
    };
    let r_track: HTrack = vec![
        (0.0, None),
        (0.3, Some(o(lid_handle(0.3f64.min(lets - 0.15), 0.12)))),
        (lets, Some(o(lid_handle(lets, 0.12)))),
        (1.0, None),
        (1.25, Some(rim(1.0))),
        (1.5, Some(well(1.0, 0.0, 0.0))),
        (1.9, Some(well(1.0, -0.04, 0.04))),
        (2.4, Some(well(1.0, 0.03, -0.02))),
        (2.8, Some(well(1.0, 0.0, 0.0))),
        (3.1, Some(rim(1.0))),
        (3.5, Some(held(1.0))),
        (caught - 0.35, Some(held(1.0))),
        (caught, Some(o(lid_handle(caught, 0.12)))),
        (5.9, Some(o(lid_handle(5.9, 0.12)))),
        (6.3, None),
        (CHEST_S, None),
    ];
    let l_track: HTrack = vec![
        (0.0, None),
        (1.0, None),
        (1.25, Some(rim(-1.0))),
        (1.5, Some(well(-1.0, 0.0, 0.0))),
        (2.0, Some(well(-1.0, 0.03, 0.0))),
        (2.5, Some(well(-1.0, 0.0, 0.03))),
        (2.8, Some(well(-1.0, 0.0, 0.0))),
        (3.1, Some(rim(-1.0))),
        (3.5, Some(held(-1.0))),
        (5.7, Some(held(-1.0))),
        (6.2, None),
        (CHEST_S, None),
    ];
    let gazes: Vec<TKey<f64>> = [
        (0.0, 20.0),
        (0.5, 30.0),
        (1.0, 10.0),
        (1.5, 65.0),
        (2.8, 65.0),
        (3.5, 25.0),
        (caught, -15.0),
        (5.9, 35.0),
        (CHEST_S, 20.0),
    ]
    .map(|(t, v)| tk(t, v))
    .to_vec();
    move |p| {
        let t = p * CHEST_S;
        let d = deep();
        let bends = [
            (0.0, 6.0),
            (0.5, 14.0),
            (1.0, 8.0),
            (1.5, d),
            (2.8, d),
            (3.5, 8.0),
            (caught, 4.0),
            (5.9, 16.0),
            (CHEST_S, 6.0),
        ]
        .map(|(t, v)| tk(t, v));
        // The palms down into the well and on the handle; up under what is held at the chest (the right's till it
        // goes to the lid).
        let hand = |side: char, keys: &HTrack| {
            let sx = if side == 'l' { -1.0 } else { 1.0 };
            let hold = bump(
                t,
                3.2,
                if side == 'l' { 6.1 } else { caught - 0.05 },
                0.3,
            );
            hand_on(
                keys,
                t,
                ArmOptions::new()
                    .pronate(70.0 - 80.0 * hold)
                    .pole([0.75 * sx, -0.7, -0.3])
                    .hand(wrist(side, -10.0, 0.0)),
            )
        };
        hands_on(
            stoop(track(&bends, t), p, track(&gazes, t)),
            hand('l', &l_track),
            hand('r', &r_track),
        )
    }
}

// --- the doorbell ---------------------------------------------------------------------------------

/// The doorbell (`crates/art/rooms/src/decor/fittings.rs`, on the wall, its face 0.43 m behind the middle): the button
/// 1.34 m up, its face 0.394 m behind the middle. Stood up to it (`STEP_IN`), the feet nearer the smaller they are, as
/// at the whiteboard; the fingertips 0.085 m ahead of the palm's centre.
const BELL_Y: f64 = 1.34;
const BELL_Z: f64 = -0.394;
const BELL_TIPS: f64 = 0.085;
// (A child, 1.12 m, stretches up for it on tiptoe and doesn't quite reach.)
pub static PRESS: LazyLock<Vec<Size<Fit>>> = LazyLock::new(|| {
    sizes("pressBell", &SHARES_177, |s| {
        Fit::new(
            s,
            if s > 0.9 {
                0.06
            } else if s > 0.7 {
                0.0
            } else {
                -0.06
            },
        )
    })
});
const PRESS_S: f64 = 4.0;

/// Ringing: the right hand up to the button, a short press with the fingertips and off; down, and waiting at the door.
fn press_pose(fit: Fit) -> impl Fn(f64) -> PoseSpec {
    let off = at(&fit, 0.0, BELL_Y, BELL_Z + BELL_TIPS + 0.05);
    let on = at(&fit, 0.0, BELL_Y, BELL_Z + BELL_TIPS);
    let r_track: HTrack = vec![
        (0.0, None),
        (0.55, Some(off)),
        (0.68, Some(on)),
        (0.9, Some(on)),
        (1.05, Some(off)),
        (1.6, None),
        (PRESS_S, None),
    ];
    move |p| {
        let t = p * PRESS_S;
        let r = hand_on(
            &r_track,
            t,
            ArmOptions::new()
                .pronate(15.0)
                .pole([0.8, -0.7, -0.2])
                .hand(wrist('r', -20.0, 0.0)),
        );
        up_for(
            None,
            r,
            Some(lerp_v(AHEAD, on, bump(t, 0.2, 1.4, 0.3))),
            p,
            UpOpts::default(),
        )
    }
}

pub fn reach_clips() -> Vec<ClipDef> {
    let mut out = Vec::new();
    for (_, sz) in PUT_AWAY.iter() {
        for s in sz {
            out.push(cycle(
                &s.clip,
                ClipOptions::new(CUPBOARD_S, true),
                cupboard_pose(s.fit),
            ));
        }
    }
    for s in CLOCK.iter() {
        let f = clock_pose(s.fit);
        out.push(cycle(&s.clip, ClipOptions::new(CLOCK_S, true), f));
    }
    for s in FEEDER.iter() {
        out.push(cycle(
            &s.clip,
            ClipOptions::new(FEEDER_S, true),
            feeder_pose(s.fit),
        ));
    }
    for s in BOARD.iter() {
        out.push(cycle(
            &s.clip,
            ClipOptions::new(BOARD_S, true),
            board_pose(s.fit),
        ));
    }
    for s in CHEST.iter() {
        out.push(cycle(
            &s.clip,
            ClipOptions::new(CHEST_S, true),
            chest_pose(s.fit),
        ));
    }
    for s in PRESS.iter() {
        out.push(cycle(
            &s.clip,
            ClipOptions::new(PRESS_S, true).open(),
            press_pose(s.fit),
        ));
    }
    out
}
