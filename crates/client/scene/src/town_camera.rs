//! The camera past the town view threshold: a port of web/src/render/shared/townCamera.ts (W0-066).

use std::sync::LazyLock;

use client_base::lens::{LENS, RADIUS_LIMITS, TOWN_FROM, TOWN_FULL, TOWN_MAX, town_blend};
use client_base::noise::lerp;
use serde_json::json;

use crate::orbit::OrbitShape;
use crate::tune::tuned;

/// The haze from over the town (`?tune=haze.from:2` on the dev server).
/// - `town`: the share of the look's density left in the full town view (`town_fog`).
/// - `from`: where the haze begins there, a multiple of the camera's distance.
/// - `ramp`: how much sooner than the rest of the town view the start moves out (`town_fog_from`).
/// - `edge`: how much haze at least where the land ends in the picture (`land_edge`, `edge_fog`).
struct Haze {
    town: f64,
    from: f64,
    ramp: f64,
    edge: f64,
}

static HAZE: LazyLock<Haze> = LazyLock::new(|| {
    let base = json!({ "town": 0.25, "from": 1.5, "ramp": 2, "edge": 0.6 });
    let v = tuned("haze", &base);
    let n = |k: &str| v[k].as_f64().unwrap_or(f64::NAN);
    Haze {
        town: n("town"),
        from: n("from"),
        ramp: n("ramp"),
        edge: n("edge"),
    }
});

/// The tilt's limits in the full town view (rad from straight down).
pub const TOWN_BETA: [f64; 2] = [0.6, 1.0];
/// The share of the haze's density left in the full town view.
pub static TOWN_FOG: LazyLock<f64> = LazyLock::new(|| HAZE.town);
/// Where the haze begins in the full town view and the menus' town: this many times the camera's distance from its target.
pub static FOG_FROM: LazyLock<f64> = LazyLock::new(|| HAZE.from);
/// The least haze where the land ends in the picture, in the town view and the menus' town (0 none, 1 all).
pub static FOG_EDGE: LazyLock<f64> = LazyLock::new(|| HAZE.edge);
/// The orbit's radius limits with the town view: the play camera's nearest, the town view's farthest.
pub const TOWN_RADIUS_LIMITS: [f64; 2] = [RADIUS_LIMITS[0], TOWN_MAX];
/// The near plane's share of the camera's distance in the full town view (the play camera's: `LENS.near_share`).
pub const TOWN_NEAR_SHARE: f64 = 1.0 / 8.0;
/// How far past its target (m, a share of the radius) a town camera sees land near the top of the picture at a
/// middling tilt: what `town_inset` keeps on the land and its surroundings.
const REACH: f64 = 0.6;
/// The least the target can roam either way in the full town view (m): the pan bounds are never drawn in further.
const ROAM_LEAST: f64 = 96.0;

/// The tilt's limits for a camera `radius` m out, into `out`: `limits` (the play camera's) eased into `TOWN_BETA`.
pub fn town_beta(radius: f64, limits: [f64; 2], out: &mut [f64; 2]) {
    let b = town_blend(radius);
    out[0] = lerp(limits[0], limits[0].max(TOWN_BETA[0]), b);
    out[1] = lerp(limits[1], limits[1].min(TOWN_BETA[1]), b);
}

/// How far (m) the pan bounds are drawn in from each edge for a camera `radius` m out, over land `width` x `depth` m
/// with `margin` m of the bounds round it and `ring` m of landscape past its edge: the further out the camera, the
/// more of what lies past its target it sees, so the target stays that much further from the edge. Never so far that
/// less than `ROAM_LEAST` m is left to roam either way.
pub fn town_inset(radius: f64, width: f64, depth: f64, margin: f64, ring: f64) -> f64 {
    let b = town_blend(radius);
    if b <= 0.0 {
        return 0.0;
    }
    let most = (width.min(depth) / 2.0 + margin - ROAM_LEAST)
        .max(0.0)
        .max(0.0);
    b * most.min(margin.max(margin + REACH * radius - ring))
}

/// The wheel's zoom, as a multiple of the play camera's share of the radius: up to twice as fast in the full town view.
pub fn town_wheel(radius: f64) -> f64 {
    1.0 + town_blend(radius)
}

/// The zoom keys' speed, as a multiple of the play camera's (which is metres a frame, the same at any distance): past
/// `TOWN_FROM` it grows with the radius, and up to three times that in the full town view.
pub fn town_key_zoom(radius: f64) -> f64 {
    if radius <= TOWN_FROM {
        1.0
    } else {
        (radius / TOWN_FROM) * (1.0 + 2.0 * town_blend(radius))
    }
}

/// The haze's density for a camera `radius` m out, as a share of the look's: down to `TOWN_FOG` by `TOWN_FULL`,
/// and on the way there never more than keeps the middle of the picture as clear as it is from `TOWN_FROM`. Past
/// `TOWN_FULL` it thins on the same way (a ninth at `TOWN_MAX`).
pub fn town_fog(radius: f64) -> f64 {
    if radius <= TOWN_FROM {
        return 1.0;
    }
    if radius >= TOWN_FULL {
        return (*TOWN_FOG * TOWN_FULL) / radius;
    }
    (1.0 - (1.0 - *TOWN_FOG) * town_blend(radius)).min(TOWN_FROM / radius)
}

/// Where the haze begins (m from the eye) for a camera `radius` m out: at the eye up to `TOWN_FROM` (the play camera's
/// haze), eased out to `FOG_FROM` times the radius halfway into the town view (`HAZE.ramp`) and on from there.
pub fn town_fog_from(radius: f64) -> f64 {
    *FOG_FROM * radius * (1.0f64).min(HAZE.ramp * town_blend(radius))
}

/// How far (m) from an eye at (`ex`, `ey`, `ez`), looking along `alpha` (the orbit's azimuth: it looks towards
/// -(cos a, sin a)), the land `x0`..`x1` x `z0`..`z1` ends: along the middle of the picture and along its sides
/// (`spread` rad either way, half the lens's width), the nearest of the three. Past it there is only the sky's dome.
/// Infinity when none of the three crosses the land ahead.
#[allow(clippy::too_many_arguments)]
pub fn land_edge(
    ex: f64,
    ey: f64,
    ez: f64,
    alpha: f64,
    spread: f64,
    x0: f64,
    z0: f64,
    x1: f64,
    z1: f64,
) -> f64 {
    let mut nearest = f64::INFINITY;
    for i in -1..=1 {
        let a = alpha + f64::from(i) * spread;
        let fx = -libm::cos(a);
        let fz = -libm::sin(a);
        // (The line along it is between each pair of sides from where it enters to where it leaves; it leaves the
        // land at the first of the two exits, if it was in it by then.)
        let out = slab(ex, fx, x0, x1, false).min(slab(ez, fz, z0, z1, false));
        if out > 0.0 && out >= slab(ex, fx, x0, x1, true).max(slab(ez, fz, z0, z1, true)) {
            nearest = nearest.min(out);
        }
    }
    libm::hypot(nearest, ey)
}

/// Where a line from `e` going `f` a metre enters (`enter`) or leaves the band `lo`..`hi` (m along it; +-Infinity along it).
fn slab(e: f64, f: f64, lo: f64, hi: f64, enter: bool) -> f64 {
    if f.abs() < 1e-9 {
        return if e >= lo && e <= hi {
            if enter {
                f64::NEG_INFINITY
            } else {
                f64::INFINITY
            }
        } else if enter {
            f64::INFINITY
        } else {
            f64::NEG_INFINITY
        };
    }
    let a = (lo - e) / f;
    let b = (hi - e) / f;
    if enter { a.min(b) } else { a.max(b) }
}

/// The least haze density (per m) for a camera `radius` m out whose haze begins `from` m out and whose land ends
/// `edge` m off (`land_edge`), tilted `beta` from straight down: what lies at the edge `FOG_EDGE` haze, so the land
/// fades out before it ends on the sky's dome. Only from above: a low camera (the main menu's) sees the land end as
/// the horizon, hills against the sky, and a haze that hid them took the far half of the picture with it.
pub fn edge_fog(radius: f64, from: f64, edge: f64, beta: f64) -> f64 {
    let above = 1.0 - (1.0f64).min(((beta - 1.05) / 0.2).max(0.0));
    if !edge.is_finite() || above <= 0.0 {
        return 0.0;
    }
    (above * libm::sqrt(-libm::log(1.0 - *FOG_EDGE) / 2.2))
        / (radius / 2.0).max(edge - from).max(1.0)
}

/// The menus' town's haze density for a camera `radius` m out, as a share of the look's: the full town view's
/// (`town_fog` past `TOWN_FULL`, the look's own nearer than `TOWN_FOG * TOWN_FULL`), a third of that round a mountain
/// town, whose peaks all round are what the picture is for.
pub fn menu_fog(radius: f64, mountainous: bool) -> f64 {
    (1.0f64).min((*TOWN_FOG * TOWN_FULL) / radius.max(1.0)) * if mountainous { 0.35 } else { 1.0 }
}

/// Where the menus' town's haze begins (m from the eye) for a camera `radius` m out: the full town view's, at any distance.
pub fn menu_fog_from(radius: f64) -> f64 {
    *FOG_FROM * radius
}

/// The ways round the eye `town_clearance` looks at the land.
const AROUND: [[f64; 2]; 4] = [[1.0, 0.0], [-1.0, 0.0], [0.0, 1.0], [0.0, -1.0]];

/// How far (m) an eye at (`ex`, `ey`, `ez`) `radius` m out is over the land (`ground`): under it, and as far round it
/// as the town view's near plane reaches (`TOWN_NEAR_SHARE` of the radius) each way, the highest. `town_near`'s
/// clearance.
pub fn town_clearance(
    ex: f64,
    ey: f64,
    ez: f64,
    radius: f64,
    ground: &dyn Fn(f64, f64) -> f64,
) -> f64 {
    let r = radius * TOWN_NEAR_SHARE;
    let mut top = ground(ex, ez);
    for [ox, oz] in AROUND {
        top = top.max(ground(ex + ox * r, ez + oz * r));
    }
    ey - top
}

/// The near plane (m) for a camera `radius` m out whose eye is `clearance` m over the land under it: the play
/// camera's (`LENS.near_share` of the radius, never under `LENS.near`) eased out to `TOWN_NEAR_SHARE` of the radius,
/// and never more than half the eye's height over the land (a hill under a tilted camera stays whole). `b`: how far
/// into the town view (`town_blend`; the menus' town is always fully in it); `None` is `town_blend(radius)`.
pub fn town_near(radius: f64, clearance: f64, b: Option<f64>) -> f64 {
    let b = b.unwrap_or_else(|| town_blend(radius));
    let play = LENS.near.max(radius * LENS.near_share);
    if b <= 0.0 {
        return play;
    }
    play.max((radius * lerp(LENS.near_share, TOWN_NEAR_SHARE, b)).min(clearance / 2.0))
}

/// The far plane (m) for a camera `radius` m out whose eye is at (`ex`, `ey`, `ez`): `far` (the preset's) eased out
/// to past the furthest corner of the rectangle `x0`..`x1` x `z0`..`z1` (the land and the landscape round it), so the
/// whole world is drawn from the full town view. Never nearer than `far`. `b`: as `town_near`'s.
#[allow(clippy::too_many_arguments)]
pub fn town_far(
    radius: f64,
    far: f64,
    ex: f64,
    ey: f64,
    ez: f64,
    x0: f64,
    z0: f64,
    x1: f64,
    z1: f64,
    b: Option<f64>,
) -> f64 {
    let b = b.unwrap_or_else(|| town_blend(radius));
    if b <= 0.0 {
        return far;
    }
    let dx = (ex - x0).abs().max((ex - x1).abs());
    let dz = (ez - z0).abs().max((ez - z1).abs());
    // (Some way past the corner: hills rise there, and the sky's dome stands just inside the plane.)
    let whole = libm::hypot(libm::hypot(dx, ey), dz) * 1.05 + 60.0;
    far.max(lerp(far, whole, b))
}

/// The orbit's shape for a land `width` x `depth` m whose pan bounds lie `margin` m round it, `ring` m of landscape
/// past its edge (`OrbitControls.shape`).
pub struct TownShape {
    width: f64,
    depth: f64,
    margin: f64,
    ring: f64,
}

impl OrbitShape for TownShape {
    fn beta(&self, radius: f64, limits: [f64; 2], out: &mut [f64; 2]) {
        town_beta(radius, limits, out);
    }
    fn inset(&self, radius: f64) -> f64 {
        town_inset(radius, self.width, self.depth, self.margin, self.ring)
    }
    fn wheel(&self, radius: f64) -> f64 {
        town_wheel(radius)
    }
    fn key_zoom(&self, radius: f64) -> f64 {
        town_key_zoom(radius)
    }
}

/// The orbit's shape for a land `width` x `depth` m whose pan bounds lie `margin` m round it, `ring` m of landscape
/// past its edge (`OrbitControls.shape`).
pub fn town_orbit(width: f64, depth: f64, margin: f64, ring: f64) -> Box<dyn OrbitShape> {
    Box::new(TownShape {
        width,
        depth,
        margin,
        ring,
    })
}

/// The radius a flight to a town point ends at when none is asked for: near enough to see who is there, no nearer than the camera is.
pub fn town_arrival(radius: f64, to_resident: bool) -> f64 {
    if to_resident {
        radius.min(24.0)
    } else {
        radius.max(24.0).min(40.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::focus::{Flight, FocusPlot, Roam, SETTLE_MS, StreamCamera, Target};
    use crate::orbit::{OrbitControls, OrbitLimits, PanBounds};
    use client_base::lens::BETA_LIMITS;

    const RING: f64 = 260.0;
    const FRAME: f64 = 1000.0 / 60.0;

    fn close(a: f64, x: f64, d: i32) -> bool {
        (a - x).abs() < 0.5 * 10f64.powi(-d)
    }

    /// The game's orbit over a big world, as the renderer sets it up.
    fn orbit(alpha: f64, beta: f64, radius: f64) -> OrbitControls {
        let mut o = OrbitControls::new(
            alpha,
            beta,
            radius,
            OrbitLimits {
                radius: TOWN_RADIUS_LIMITS,
                beta: BETA_LIMITS,
            },
        );
        o.wheel_delta_percentage = 0.012;
        o.panning_sensibility = 90.0;
        o.map_panning = true;
        o.pan_radius = Some(24.0);
        o.set_inertia(0.82);
        o.set_panning_inertia(0.82);
        o.pan_bounds = Some(PanBounds {
            x0: -20.0,
            z0: -20.0,
            x1: 1044.0,
            z1: 1044.0,
        });
        o.shape = Some(town_orbit(1024.0, 1024.0, 20.0, RING));
        o.target.x = 512.0;
        o.target.z = 512.0;
        o
    }

    /// The same orbit as the play camera has always been: its own limits, no town view.
    fn play_orbit(alpha: f64, beta: f64, radius: f64) -> OrbitControls {
        let mut o = orbit(alpha, beta, radius);
        o.limits = OrbitLimits {
            radius: RADIUS_LIMITS,
            beta: BETA_LIMITS,
        };
        o.shape = None;
        o
    }

    #[test]
    fn up_to_town_from_nothing_differs_from_the_play_camera() {
        assert_eq!(town_blend(TOWN_FROM), 0.0);
        let mut out = [0.0, 0.0];
        for r in [RADIUS_LIMITS[0], 24.0, RADIUS_LIMITS[1], TOWN_FROM] {
            town_beta(r, BETA_LIMITS, &mut out);
            assert_eq!(out, BETA_LIMITS);
            assert_eq!(town_inset(r, 1024.0, 1024.0, 20.0, RING), 0.0);
            assert_eq!(town_wheel(r), 1.0);
            assert_eq!(town_key_zoom(r), 1.0);
            assert_eq!(town_fog(r), 1.0);
            assert_eq!(town_fog_from(r), 0.0);
            assert_eq!(
                town_near(r, 1000.0, None),
                LENS.near.max(r * LENS.near_share)
            );
            assert_eq!(
                town_far(
                    r, 2600.0, 0.0, 50.0, 0.0, -260.0, -260.0, 1284.0, 1284.0, None
                ),
                2600.0
            );
        }
    }

    #[test]
    fn the_wheel_goes_out_to_town_max_and_no_further_without_a_jump_on_the_way() {
        let mut o = orbit(0.0, 1.3, 24.0);
        let (mut last_radius, mut last_beta) = (o.radius, o.beta);
        let (mut passed, mut notches) = (false, 0);
        let mut f = 0;
        while f < 4000 && o.radius < TOWN_MAX {
            if f % 6 == 0 {
                o.wheel_event(100.0, false);
                notches += 1;
            }
            o.step(FRAME, 1.0);
            assert!(o.radius / last_radius < 1.06);
            assert!((o.beta - last_beta).abs() < 0.02);
            if last_radius <= TOWN_FROM && o.radius > TOWN_FROM {
                passed = true;
            }
            last_radius = o.radius;
            last_beta = o.beta;
            f += 1;
        }
        assert!(passed);
        assert_eq!(o.radius, TOWN_MAX);
        assert!(notches < 60);
        for _ in 0..60 {
            o.step(FRAME, 1.0);
        }
        assert_eq!(o.radius, TOWN_MAX);
    }

    #[test]
    fn the_tilt_eases_into_the_birds_eye_range_and_comes_back_as_the_camera_comes_in() {
        let mut o = orbit(0.0, 1.3, 60.0);
        o.step(FRAME, 1.0);
        assert_eq!(o.beta, 1.3);
        o.radius = (TOWN_FROM + TOWN_FULL) / 2.0;
        o.step(FRAME, 1.0);
        assert!(o.beta < 1.3);
        assert!(o.beta > TOWN_BETA[1]);
        o.radius = TOWN_FULL;
        o.step(FRAME, 1.0);
        assert!(close(o.beta, TOWN_BETA[1], 2));
        o.radius = TOWN_MAX;
        o.step(FRAME, 1.0);
        assert!(close(o.beta, TOWN_BETA[1], 2));
        // Back in: the tilt the player had.
        o.radius = 60.0;
        o.step(FRAME, 1.0);
        assert_eq!(o.beta, 1.3);
        // A steep one is lifted to the range's other end, and comes back too.
        let mut steep = orbit(0.0, 0.35, TOWN_MAX);
        steep.step(FRAME, 1.0);
        assert!(close(steep.beta, TOWN_BETA[0], 2));
        steep.radius = 40.0;
        steep.step(FRAME, 1.0);
        assert_eq!(steep.beta, 0.35);
    }

    #[test]
    fn a_shape_set_once_the_camera_is_in_use_starts_from_the_tilt_and_the_target_it_has() {
        let mut o = play_orbit(0.0, 0.86, 24.0);
        o.target.x = 700.0;
        o.target.z = 300.0;
        for _ in 0..5 {
            o.step(FRAME, 1.0);
        }
        o.limits = OrbitLimits {
            radius: TOWN_RADIUS_LIMITS,
            beta: BETA_LIMITS,
        };
        o.shape = Some(town_orbit(1024.0, 1024.0, 20.0, RING));
        o.step(FRAME, 1.0);
        assert_eq!([o.beta, o.target.x, o.target.z], [0.86, 700.0, 300.0]);
        // And another world's shape, set while the camera is held in the town view, keeps what it holds back.
        o.radius = TOWN_MAX;
        o.target.x = 1000.0;
        o.step(FRAME, 1.0);
        let held = o.target.x;
        assert!(held < 1000.0);
        o.shape = Some(town_orbit(1024.0, 1024.0, 20.0, RING));
        o.step(FRAME, 1.0);
        assert_eq!(o.target.x, held);
        o.radius = 24.0;
        o.step(FRAME, 1.0);
        assert_eq!(o.target.x, 1000.0);
    }

    #[test]
    fn the_target_is_held_over_land_the_further_out_the_camera_is_and_given_back_on_the_way_in() {
        let mut o = orbit(0.0, 0.86, 24.0);
        o.target.x = 960.0;
        o.target.z = 40.0;
        o.step(FRAME, 1.0);
        assert_eq!([o.target.x, o.target.z], [960.0, 40.0]);
        let (mut lx, mut lz, mut lr) = (o.target.x, o.target.z, o.radius);
        let mut r = 24.0;
        while r < TOWN_MAX {
            o.radius = r;
            o.step(FRAME, 1.0);
            assert!((lx - o.target.x).max(o.target.z - lz) < 0.7 * (r - lr) + 1e-6);
            assert!(o.target.x <= lx);
            assert!(o.target.z >= lz);
            (lx, lz, lr) = (o.target.x, o.target.z, r);
            r *= 1.02;
        }
        o.radius = TOWN_MAX;
        o.step(FRAME, 1.0);
        let inset = town_inset(TOWN_MAX, 1024.0, 1024.0, 20.0, RING);
        assert!(close(o.target.x, 1044.0 - inset, 2));
        assert!(close(o.target.z, -20.0 + inset, 2));
        assert!(o.target.x < 1024.0 - 200.0);
        assert!(1044.0 - inset - 512.0 >= 96.0 - 1e-9);
        o.radius = 24.0;
        o.step(FRAME, 1.0);
        assert_eq!([o.target.x, o.target.z], [960.0, 40.0]);
    }

    // (The TS test's canvas: its listeners' bodies are the orbit's own methods.)
    fn wheel(o: &mut OrbitControls, delta_y: f64) {
        o.wheel_event(delta_y, false);
    }
    fn key(o: &mut OrbitControls, code: i32, down: bool) {
        o.key_event(code, false, false, false, down);
    }
    fn drag(o: &mut OrbitControls, button: i32, dx: f64, dy: f64) {
        o.pointer_down(1, button, false, 0.0, 0.0);
        o.pointer_move(1, dx, dy);
        o.pointer_up(1);
    }

    #[test]
    fn the_same_input_moves_the_play_camera_the_same_with_the_town_view_or_without() {
        let (mut a, mut b) = (orbit(0.0, 0.86, 24.0), play_orbit(0.0, 0.86, 24.0));
        for f in 0..240 {
            for c in [&mut a, &mut b] {
                if f < 12 {
                    wheel(c, 100.0);
                }
                match f {
                    40 => drag(c, 0, 180.0, -90.0),
                    70 => drag(c, 2, -240.0, 130.0),
                    100 => key(c, 189, true),
                    130 => key(c, 189, false),
                    150 => key(c, 187, true),
                    200 => key(c, 187, false),
                    _ => {}
                }
            }
            a.step(FRAME, 1.0);
            b.step(FRAME, 1.0);
            assert!(a.radius < TOWN_FROM);
            assert_eq!(
                [a.alpha, a.beta, a.radius, a.target.x, a.target.z],
                [b.alpha, b.beta, b.radius, b.target.x, b.target.z]
            );
        }
        assert_ne!(a.radius, 24.0);
    }

    #[test]
    fn a_tilt_the_player_sets_in_the_town_view_is_theirs_from_then_on() {
        let mut o = orbit(0.0, 1.3, TOWN_FULL);
        o.step(FRAME, 1.0);
        assert!(close(o.beta, TOWN_BETA[1], 2));
        drag(&mut o, 0, 0.0, 250.0);
        for _ in 0..120 {
            o.step(FRAME, 1.0);
        }
        let set = o.beta;
        assert!(set < TOWN_BETA[1] - 0.1);
        assert!(set >= TOWN_BETA[0]);
        o.radius = 50.0;
        o.step(FRAME, 1.0);
        assert!((o.beta - set).abs() < 0.01);
    }

    #[test]
    fn a_pan_in_the_town_view_moves_on_from_where_the_camera_is_held_and_stays_the_players() {
        let mut o = orbit(-std::f64::consts::FRAC_PI_2, 0.86, 700.0);
        o.target.x = 1000.0;
        o.target.z = 512.0;
        o.step(FRAME, 1.0);
        let held = o.target.x;
        assert!(held < 1000.0);
        drag(&mut o, 2, 300.0, 0.0);
        for _ in 0..90 {
            o.step(FRAME, 1.0);
        }
        let moved = o.target.x;
        assert!((moved - held).abs() > 20.0);
        assert!(moved < held);
        o.radius = 30.0;
        o.step(FRAME, 1.0);
        assert_eq!(o.target.x, moved);
    }

    #[test]
    fn a_drag_pans_the_view_as_far_across_the_screen_at_any_distance() {
        let across = |radius: f64| {
            let mut o = orbit(-std::f64::consts::FRAC_PI_2, 0.86, radius);
            o.step(FRAME, 1.0);
            let from = o.target.x;
            drag(&mut o, 2, 100.0, 0.0);
            for _ in 0..200 {
                o.step(FRAME, 1.0);
            }
            (o.target.x - from).abs() / (2.0 * radius * libm::tan(LENS.fov / 2.0))
        };
        let play = across(60.0);
        assert!(play > 0.01);
        for r in [TOWN_FROM, 250.0, TOWN_FULL, 700.0] {
            assert!(close(across(r), play, 6));
        }
    }

    #[test]
    fn the_zoom_keys_keep_their_pace_in_the_play_range_and_keep_up_with_the_distance_past_it() {
        // Seconds to zoom out from `from` to `to` with the key held.
        let secs = |from: f64, to: f64| {
            let mut o = orbit(0.0, 0.86, from);
            key(&mut o, 189, true);
            let mut f = 0;
            while f < 60 * 120 && o.radius < to {
                o.step(FRAME, 1.0);
                f += 1;
            }
            f as f64 / 60.0
        };
        let play = secs(24.0, RADIUS_LIMITS[1]);
        assert!(play > 3.0);
        let town = secs(TOWN_FROM, TOWN_MAX);
        assert!(town < 12.0);
        assert!(town > 3.0);
        assert!(close(town_key_zoom(TOWN_FROM + 0.5), 1.0, 1));
        assert!(close(town_wheel(TOWN_FROM + 0.5), 1.0, 3));
    }

    #[test]
    fn the_players_pan_or_zoom_is_noticed_once_a_turn_is_not() {
        let mut o = orbit(0.0, 0.86, 24.0);
        assert!(!o.take_moved());
        drag(&mut o, 0, 50.0, 10.0);
        o.step(FRAME, 1.0);
        assert!(!o.take_moved());
        wheel(&mut o, 100.0);
        assert!(o.take_moved());
        assert!(!o.take_moved());
        drag(&mut o, 2, 30.0, 0.0);
        assert!(o.take_moved());
        key(&mut o, 189, true);
        o.step(FRAME, 1.0);
        key(&mut o, 189, false);
        assert!(o.take_moved());
        assert!(!o.take_moved());
    }

    #[test]
    fn the_haze_thins_to_a_quarter_by_town_full_and_the_middle_never_gets_hazier_on_the_way_out() {
        assert!(close(town_fog(TOWN_FULL), *TOWN_FOG, 2));
        let clear = |r: f64| libm::exp(-((r * 0.0032 * town_fog(r)).powi(2)));
        let mut last = 1.0;
        let mut r = TOWN_FROM;
        while r <= TOWN_MAX {
            let f = town_fog(r);
            assert!(f <= last);
            assert!(last - f < 0.05);
            assert!(clear(r) >= clear(TOWN_FROM) - 1e-9);
            last = f;
            r += 5.0;
        }
        assert!(close(clear(TOWN_MAX), clear(TOWN_FULL), 2));
        assert!(clear(TOWN_MAX) > 0.85);
    }

    #[test]
    fn the_haze_begins_past_the_town_in_the_town_view_moving_out_smoothly() {
        let clear = |d: f64, r: f64| {
            libm::exp(-2.2 * ((d - town_fog_from(r)).max(0.0) * 0.0032 * town_fog(r)).powi(2))
        };
        let mut last = 0.0;
        let mut r = TOWN_FROM;
        while r <= TOWN_MAX {
            let from = town_fog_from(r);
            assert!(from >= last);
            assert!(from - last < *FOG_FROM * 5.0 * 4.0);
            assert!(clear(r, r) >= clear(TOWN_FROM, TOWN_FROM) - 1e-9);
            if town_blend(r) >= 0.5 {
                assert_eq!(clear(r, r), 1.0);
            }
            last = from;
            r += 5.0;
        }
        assert!(close(town_fog_from(TOWN_FULL), *FOG_FROM * TOWN_FULL, 2));
        for r in [TOWN_FULL, 650.0, TOWN_MAX] {
            assert_eq!(clear(r * 1.5, r), 1.0);
        }
    }

    #[test]
    fn the_menus_town_has_the_full_town_views_haze_at_any_distance_thinner_round_mountains() {
        for r in [40.0, 120.0, 300.0, 640.0, 1100.0] {
            assert!(close(menu_fog_from(r), *FOG_FROM * r, 2));
            assert!(menu_fog(r, false) <= 1.0);
            assert!(close(menu_fog(r, true), menu_fog(r, false) * 0.35, 2));
        }
        assert!(close(menu_fog(TOWN_FULL, false), *TOWN_FOG, 2));
        assert!(close(menu_fog(TOWN_MAX, false), town_fog(TOWN_MAX), 2));
        assert_eq!(menu_fog(40.0, false), 1.0);
    }

    #[test]
    fn where_the_land_ends_ahead_the_nearest_of_the_pictures_middle_and_sides() {
        let (x0, z0, x1, z1) = (-RING, -RING, 1024.0 + RING, 1024.0 + RING);
        assert!(close(
            land_edge(512.0, 500.0, 512.0, 0.0, 0.0, x0, z0, x1, z1),
            libm::hypot(512.0 + RING, 500.0),
            2
        ));
        assert!(
            land_edge(512.0, 500.0, 512.0, 0.0, 0.6, x0, z0, x1, z1)
                <= land_edge(512.0, 500.0, 512.0, 0.0, 0.0, x0, z0, x1, z1)
        );
        assert!(close(
            land_edge(
                1024.0 + RING + 300.0,
                500.0,
                512.0,
                0.0,
                0.0,
                x0,
                z0,
                x1,
                z1
            ),
            libm::hypot(1024.0 + 2.0 * RING + 300.0, 500.0),
            2
        ));
        assert_eq!(
            land_edge(-RING - 300.0, 500.0, 512.0, 0.0, 0.0, x0, z0, x1, z1),
            f64::INFINITY
        );
    }

    #[test]
    fn the_land_fades_by_its_edge_seen_from_above_not_on_a_low_cameras_horizon() {
        let r = 900.0;
        let from = *FOG_FROM * r;
        let haze =
            |d: f64, density: f64| 1.0 - libm::exp(-2.2 * ((d - from).max(0.0) * density).powi(2));
        assert!(close(
            haze(2600.0, edge_fog(r, from, 2600.0, 0.8)),
            *FOG_EDGE,
            2
        ));
        assert!(close(
            haze(from + r / 2.0, edge_fog(r, from, from - 100.0, 0.8)),
            *FOG_EDGE,
            2
        ));
        assert_eq!(edge_fog(r, from, 2600.0, 1.32), 0.0);
        assert_eq!(edge_fog(r, from, f64::INFINITY, 0.8), 0.0);
    }

    #[test]
    fn the_menus_town_has_the_full_town_views_planes_at_any_distance() {
        let (x0, z0, x1, z1) = (-RING, -RING, 1024.0 + RING, 1024.0 + RING);
        let (ex, ey, ez) = (100.0, 110.0, 300.0);
        assert!(
            town_far(440.0, 1600.0, ex, ey, ez, x0, z0, x1, z1, Some(1.0))
                > libm::hypot(libm::hypot(x1 - ex, ey), z1 - ez)
        );
        assert!(close(
            town_near(440.0, 110.0, Some(1.0)),
            (440.0 * TOWN_NEAR_SHARE).min(55.0),
            2
        ));
    }

    #[test]
    fn the_near_plane_moves_out_with_the_town_view_never_past_half_the_eyes_height_over_the_land() {
        assert!(close(
            town_near(TOWN_MAX, 600.0, None),
            TOWN_MAX * TOWN_NEAR_SHARE,
            2
        ));
        assert!(close(
            town_near(TOWN_FULL, 250.0, None),
            TOWN_FULL * TOWN_NEAR_SHARE,
            2
        ));
        assert_eq!(town_near(TOWN_MAX, 100.0, None), 50.0);
        assert_eq!(town_near(TOWN_MAX, 10.0, None), TOWN_MAX * LENS.near_share);
        let mut last = town_near(TOWN_FROM, 1e4, None);
        let mut r = TOWN_FROM;
        while r <= TOWN_MAX {
            let n = town_near(r, 1e4, None);
            assert!(n >= last);
            assert!(n - last < 2.5);
            last = n;
            r += 5.0;
        }
    }

    #[test]
    fn the_roads_keep_their_depth_from_the_full_town_view() {
        for r in [TOWN_FULL, 650.0, TOWN_MAX] {
            let height = r * libm::cos(TOWN_BETA[1]);
            let near = town_near(r, height, None);
            let furthest = height / libm::cos(TOWN_BETA[1] + LENS.fov / 2.0);
            let step = (furthest * furthest) / (near * 2f64.powi(24));
            assert!(step < 0.5 * 0.012 * libm::cos(TOWN_BETA[1]));
        }
    }

    #[test]
    fn the_far_plane_reaches_past_the_whole_world_from_the_full_town_view_the_presets_kept_in_play()
    {
        let (x0, z0, x1, z1) = (-RING, -RING, 1024.0 + RING, 1024.0 + RING);
        let (ex, ey, ez) = (1024.0 + 600.0, 560.0, 1024.0 + 300.0);
        let far = town_far(TOWN_MAX, 1800.0, ex, ey, ez, x0, z0, x1, z1, None);
        assert!(far > libm::hypot(libm::hypot(ex - x0, ey), ez - z0));
        assert_eq!(
            town_far(TOWN_FROM, 1800.0, ex, ey, ez, x0, z0, x1, z1, None),
            1800.0
        );
        assert_eq!(
            town_far(
                TOWN_MAX, 1600.0, 60.0, 500.0, 60.0, -150.0, -150.0, 270.0, 270.0, None
            ),
            1600.0
        );
        let mut last = 1800.0;
        let mut r = TOWN_FROM;
        while r <= TOWN_FULL {
            let f = town_far(r, 1800.0, ex, ey, ez, x0, z0, x1, z1, None);
            assert!(f >= last);
            last = f;
            r += 5.0;
        }
    }

    #[test]
    fn where_a_flight_to_a_town_point_ends_when_no_radius_is_asked_for() {
        assert_eq!(town_arrival(600.0, false), 40.0);
        assert_eq!(town_arrival(30.0, false), 30.0);
        assert_eq!(town_arrival(10.0, false), 24.0);
        assert_eq!(town_arrival(600.0, true), 24.0);
        assert_eq!(town_arrival(12.0, true), 12.0);
    }

    #[test]
    fn the_land_beside_the_eye_counts_as_far_as_the_near_plane_reaches() {
        let gorge = |_x: f64, z: f64| if (z - 480.0).abs() < 9.0 { -4.0 } else { 100.0 };
        let radius = 300.0;
        assert!(close(
            town_clearance(1100.0, 65.0, 480.0, radius, &gorge),
            -35.0,
            6
        ));
        assert!(close(
            town_near(radius, 65.0 - gorge(1100.0, 480.0), Some(1.0)),
            34.5,
            6
        ));
        assert_eq!(
            town_near(
                radius,
                town_clearance(1100.0, 65.0, 480.0, radius, &gorge),
                Some(1.0)
            ),
            LENS.near.max(radius * LENS.near_share)
        );
        assert!(close(
            town_clearance(1100.0, 165.0, 300.0, radius, &gorge),
            65.0,
            6
        ));
    }

    fn fly(f: &mut Flight) -> Vec<Target> {
        let mut out = Target::default();
        let mut path = Vec::new();
        while f.step(1.0 / 60.0, &mut out) {
            path.push(out);
        }
        path
    }
    fn end(x: f64, z: f64, radius: f64) -> Target {
        Target { x, z, radius }
    }

    #[test]
    fn a_flight_inside_the_play_range_is_the_one_it_always_was() {
        let mut f = Flight::new();
        f.start(10.0, 10.0, 30.0, 310.0, 10.0, 40.0, false);
        let path = fly(&mut f);
        assert_eq!(
            path.len() as f64,
            client_base::js::round((0.6 + 300.0 / 400.0) * 60.0)
        );
        assert!(path[path.len() / 2].radius > 80.0);
        assert_eq!(*path.last().unwrap(), end(310.0, 10.0, 40.0));
    }

    #[test]
    fn down_from_the_town_view_the_way_there_leads_the_zoom_lands_on_it_and_the_end_is_exact() {
        let mut f = Flight::new();
        f.start(512.0, 512.0, 600.0, 212.0, 512.0, 24.0, false);
        let path = fly(&mut f);
        let secs = path.len() as f64 / 60.0;
        assert!(secs > 2.2);
        assert!(secs <= 3.6);
        assert_eq!(*path.last().unwrap(), end(212.0, 512.0, 24.0));
        let (mut lx, mut lr) = (512.0, 600.0);
        for p in &path {
            assert!(p.x <= lx + 1e-9);
            assert!(p.radius <= lr + 1e-9);
            assert!(lr / p.radius < 1.08);
            (lx, lr) = (p.x, p.radius);
        }
        let arrived = path.iter().position(|p| (p.x - 212.0).abs() < 3.0).unwrap();
        assert!(path[arrived].radius > 24.0 * 3.0);
    }

    #[test]
    fn up_into_the_town_view_the_zoom_leads() {
        let mut f = Flight::new();
        f.start(100.0, 100.0, 30.0, 700.0, 700.0, 500.0, false);
        let path = fly(&mut f);
        assert_eq!(*path.last().unwrap(), end(700.0, 700.0, 500.0));
        let half = path.iter().position(|p| p.x >= 400.0).unwrap();
        assert!(path[half].radius > 200.0);
    }

    #[test]
    fn a_long_way_from_low_down_rises_to_cruise_before_it_comes_down() {
        let mut f = Flight::new();
        f.start(100.0, 100.0, 130.0, 900.0, 100.0, 40.0, false);
        let path = fly(&mut f);
        assert!(
            path.iter()
                .map(|p| p.radius)
                .fold(f64::NEG_INFINITY, f64::max)
                > 250.0
        );
        assert_eq!(*path.last().unwrap(), end(900.0, 100.0, 40.0));
    }

    #[test]
    fn a_flight_lands_on_someone_who_walked_on_meanwhile() {
        let mut f = Flight::new();
        f.start(512.0, 512.0, 500.0, 300.0, 300.0, 24.0, false);
        let mut out = Target::default();
        let (mut x, mut last_x) = (300.0, 512.0);
        while f.active {
            x += 0.05;
            f.aim(x, 300.0);
            f.step(1.0 / 60.0, &mut out);
            assert!((out.x - last_x).abs() < 8.0);
            last_x = out.x;
        }
        assert!(close(out.x, x, 2));
        assert_eq!(out.radius, 24.0);
    }

    #[test]
    fn reduce_motion_there_at_once() {
        let mut f = Flight::new();
        f.start(512.0, 512.0, 700.0, 100.0, 100.0, 24.0, true);
        let mut out = Target::default();
        assert!(f.step(1.0 / 60.0, &mut out));
        assert_eq!(out, end(100.0, 100.0, 24.0));
        assert!(!f.active);
    }

    fn plots() -> [FocusPlot; 2] {
        [
            FocusPlot {
                id: 7.0,
                x: 500.0,
                z: 500.0,
                w: 20.0,
                d: 20.0,
            },
            FocusPlot {
                id: 9.0,
                x: 700.0,
                z: 500.0,
                w: 20.0,
                d: 20.0,
            },
        ]
    }
    fn plot_at(x: f64, z: f64) -> Option<FocusPlot> {
        plots()
            .into_iter()
            .find(|p| x >= p.x && x < p.x + p.w && z >= p.z && z < p.z + p.d)
    }
    fn roam_cam(x: f64, radius: f64) -> StreamCamera {
        StreamCamera {
            x,
            z: 510.0,
            radius,
            alpha: 0.0,
            fov_h: 1.1,
        }
    }

    #[test]
    fn above_town_from_no_lot_becomes_the_focus_the_one_there_was_stays() {
        let mut roam = Roam::new();
        let mut taken: Vec<f64> = Vec::new();
        let up = |roam: &mut Roam, x: f64, radius: f64, now: f64, taken: &mut Vec<f64>| {
            roam.update(
                &roam_cam(x, radius),
                now,
                &mut |x, z, _| plot_at(x, z),
                &mut |p| {
                    taken.push(p.id);
                    true
                },
            );
        };
        up(&mut roam, 510.0, 30.0, 0.0, &mut taken);
        up(&mut roam, 510.0, 30.0, SETTLE_MS + 20.0, &mut taken);
        assert_eq!(taken, vec![7.0]);
        let mut t = 1000.0;
        while t < 6000.0 {
            up(&mut roam, 710.0, 400.0, t, &mut taken);
            t += 100.0;
        }
        assert_eq!(taken, vec![7.0]);
        assert_eq!(roam.focus, Some(7.0));
        up(&mut roam, 710.0, 60.0, 6100.0, &mut taken);
        up(&mut roam, 710.0, 60.0, 6200.0 + SETTLE_MS, &mut taken);
        assert_eq!(taken, vec![7.0, 9.0]);
    }

    #[test]
    fn the_stream_of_chunks_stays_the_size_it_has_at_the_play_cameras_farthest() {
        let (mut low, mut high) = (Roam::new(), Roam::new());
        low.update(
            &roam_cam(512.0, 180.0),
            0.0,
            &mut |x, z, _| plot_at(x, z),
            &mut |_| true,
        );
        high.update(
            &roam_cam(512.0, TOWN_MAX),
            0.0,
            &mut |x, z, _| plot_at(x, z),
            &mut |_| true,
        );
        assert_eq!(high.chunks.len(), low.chunks.len());
    }
}
