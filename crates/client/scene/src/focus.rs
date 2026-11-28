//! Roaming: streamed chunks and the focus lot: a port of web/src/render/shared/focus.ts (W0-065).
//!
//! The roaming camera's share of the world: which 64 m chunks are
//! streamed in round the camera, and which lot is the focus, the one drawn in full (its house's
//! rooms, its things, the residents indoors).
//!
//! - Stream radius: `clamp(radius * 1.2 + 80, 120, 260)` m round the camera's target (times the
//!   preset's share, `OpenWorldQuality.stream`: Low's 0.7), the disc
//!   stretched ahead along the view (the far side of the frustum shows more of the town than the
//!   near side): a chunk whose nearest point is within the radius (ahead: 1.5 x the radius, inside
//!   the view's angle) comes in; it goes only once it is `HYSTERESIS` m further out, so a camera
//!   moving to and fro on a chunk edge doesn't stream it in and out.
//! - Focus lot: the plot under the target, else the nearest within `FOCUS_REACH` m; reported once
//!   the camera has settled on it for `SETTLE_MS` (a pan across the town doesn't build every lot it
//!   passes). While `pinned` (build mode, following a resident, the director's shots) the game
//!   chooses the focus itself and none is reported. Nor from the town view (past `TOWN_FROM`):
//!   from up there a lot is a few pixels, and a pan across the town
//!   would have one built in full wherever it rests. The focus lot there was stays.
//!
//! Engine-neutral: the renderer feeds it the camera each frame (`update`).

use std::collections::HashSet;

use client_base::chunks::{CHUNK, chunk_coords, chunk_id, distance_to_rect};
use client_base::js;
use client_base::lens::{TOWN_FROM, TOWN_FULL};
use client_base::noise::smooth;

/// Metres past the stream radius a chunk keeps streaming before it goes.
pub const HYSTERESIS: f64 = 32.0;
/// A lot this near the camera's target (m) can be the focus when no lot is under it.
pub const FOCUS_REACH: f64 = 12.0;
/// How long (ms) the camera stays on a lot before it becomes the focus.
pub const SETTLE_MS: f64 = 350.0;
/// The camera's target moving slower than this (m/s) has settled.
const SETTLED_SPEED: f64 = 3.0;

/// The stream radius (m) for a camera this far from its target, `scale` the preset's share of it (`OpenWorldQuality.stream`; the TS default is 1).
pub fn stream_radius(radius: f64, scale: f64) -> f64 {
    (radius * 1.2 + 80.0).max(120.0).min(260.0) * scale
}

/// The camera moving less than this (m, and radians of its turn) since the chunks were last worked out leaves them as they are.
const STILL: f64 = 0.01;

/// A lot as the focus needs it: its id and rectangle (tiles = m).
#[derive(Clone, Debug, PartialEq)]
pub struct FocusPlot {
    pub id: f64,
    pub x: f64,
    pub z: f64,
    pub w: f64,
    pub d: f64,
}

/// The camera as the stream sees it: its target on the ground, its distance, which way it looks (the eye's angle about the target) and its horizontal field of view.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StreamCamera {
    pub x: f64,
    pub z: f64,
    pub radius: f64,
    /// The orbit's alpha: the eye stands at target + (cos a, sin a) * horizontal distance, so it looks along (-cos a, -sin a).
    pub alpha: f64,
    /// Horizontal field of view (radians).
    pub fov_h: f64,
}

/// Distance (m) from a point to the nearest point of chunk `id`.
fn chunk_distance(id: f64, x: f64, z: f64) -> f64 {
    let (cx, cz) = chunk_coords(id);
    distance_to_rect(x, z, cx * CHUNK, cz * CHUNK, CHUNK, CHUNK)
}

/// Whether chunk `id` is within `r` of the camera, or within `ahead` * `r` inside its view's angle.
fn in_reach(id: f64, cam: &StreamCamera, r: f64, ahead: f64) -> bool {
    let d = chunk_distance(id, cam.x, cam.z);
    if d <= r {
        return true;
    }
    if d > r * ahead {
        return false;
    }
    let (cx, cz) = chunk_coords(id);
    let mx = (cx + 0.5) * CHUNK - cam.x;
    let mz = (cz + 0.5) * CHUNK - cam.z;
    // The angle between the view (along -(cos a, sin a)) and the chunk's middle, widened by the chunk's own half-width as seen from there.
    let along = -(mx * libm::cos(cam.alpha) + mz * libm::sin(cam.alpha));
    let h = libm::hypot(mx, mz);
    let dist = if h == 0.0 { 1.0 } else { h };
    let angle = libm::acos((along / dist).min(1.0).max(-1.0));
    let widen = libm::atan2(CHUNK * 0.71, dist);
    angle <= cam.fov_h / 2.0 + widen + 0.15
}

/// The ground rectangle the camera's target may roam (m).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounds {
    pub x0: f64,
    pub z0: f64,
    pub x1: f64,
    pub z1: f64,
}

/// A unit vector's two parts.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Heading {
    pub x: f64,
    pub z: f64,
}

#[derive(Clone, Copy, Debug)]
struct Last {
    x: f64,
    z: f64,
    t: f64,
}

pub struct Roam {
    /// The chunks streamed in (ids, `shared/chunks.ts`), in insertion order; a new set when it changes.
    pub chunks: Vec<f64>,
    /// The focus lot reported last (None: none yet).
    pub focus: Option<f64>,
    /// The game chooses the focus itself (build mode, following someone, the director): none is reported.
    pub pinned: bool,
    candidate: Option<f64>,
    since: f64,
    last: Option<Last>,
    /// The camera's ground speed (m/s), smoothed, and its way (unit vector): where to prefetch.
    pub speed: f64,
    pub heading: Heading,
    /// The bounds of what the stream covers (the town's chunks, and some way round): chunks outside are never streamed.
    bounds: Option<Bounds>,
    /// The preset's share of the stream radius (`OpenWorldQuality.stream`).
    pub stream_scale: f64,
    /// The camera the chunks were last worked out for (x, z, radius, alpha, fovH, scale; NaN: never): a camera standing still costs nothing.
    streamed_for: [f64; 6],
}

impl Default for Roam {
    fn default() -> Self {
        Self::new()
    }
}

impl Roam {
    pub fn new() -> Self {
        Roam {
            chunks: Vec::new(),
            focus: None,
            pinned: false,
            candidate: None,
            since: 0.0,
            last: None,
            speed: 0.0,
            heading: Heading::default(),
            bounds: None,
            stream_scale: 1.0,
            streamed_for: [f64::NAN; 6],
        }
    }

    /// Chunks are streamed only within this rectangle (m; None: anywhere).
    pub fn set_bounds(&mut self, b: Option<Bounds>) {
        self.bounds = b;
        self.streamed_for[0] = f64::NAN;
    }

    /// One frame: the chunks round the camera (true when the set changed) and the lot under it,
    /// reported through `on_focus` once settled. `now`: ms.
    pub fn update(
        &mut self,
        cam: &StreamCamera,
        now: f64,
        plot_at: &mut dyn FnMut(f64, f64, f64) -> Option<FocusPlot>,
        on_focus: &mut dyn FnMut(&FocusPlot) -> bool,
    ) -> bool {
        // How fast the target moves, and which way.
        if let Some(last) = &self.last {
            let dt = (now - last.t).max(1.0) / 1000.0;
            let dx = cam.x - last.x;
            let dz = cam.z - last.z;
            let v = libm::hypot(dx, dz) / dt;
            let k = 1.0 - libm::exp(-dt / 0.25);
            self.speed += (v - self.speed) * k;
            if v > 0.5 {
                let l = libm::hypot(dx, dz);
                self.heading.x += (dx / l - self.heading.x) * k;
                self.heading.z += (dz / l - self.heading.z) * k;
            }
        }
        self.last = Some(Last {
            x: cam.x,
            z: cam.z,
            t: now,
        });

        let changed = self.stream(cam);

        // The focus: under the target (or nearest), held a moment once the camera slows. (Not from the town view.)
        if !self.pinned && cam.radius <= TOWN_FROM {
            let plot = plot_at(cam.x, cam.z, FOCUS_REACH);
            let id = plot.as_ref().map(|p| p.id);
            if id != self.candidate {
                self.candidate = id;
                self.since = now;
            }
            // (Taken only if the game takes it: in build mode it keeps its own.)
            if let Some(p) = &plot
                && id != self.focus
                && self.speed < SETTLED_SPEED
                && now - self.since >= SETTLE_MS
                && on_focus(p)
            {
                self.focus = id;
            }
        } else {
            self.candidate = None;
        }
        changed
    }

    /// The game set the focus itself (a lot shown for build mode, a resident followed).
    pub fn set_focus(&mut self, id: Option<f64>) {
        self.focus = id;
        self.candidate = id;
    }

    /// The chunks round the camera, with hysteresis. True when the set changed. Worked out again only
    /// once the camera moved (`STILL`): for the same camera the answer is the same set (a chunk kept by
    /// the hysteresis is kept again), so a still camera skips the couple of hundred chunks it would test.
    fn stream(&mut self, cam: &StreamCamera) -> bool {
        let f = self.streamed_for;
        if (cam.x - f[0]).abs() < STILL
            && (cam.z - f[1]).abs() < STILL
            && (cam.radius - f[2]).abs() < STILL
            && (cam.alpha - f[3]).abs() < STILL * 0.1
            && cam.fov_h == f[4]
            && self.stream_scale == f[5]
        {
            return false;
        }
        self.streamed_for = [
            cam.x,
            cam.z,
            cam.radius,
            cam.alpha,
            cam.fov_h,
            self.stream_scale,
        ];
        let r = stream_radius(cam.radius, self.stream_scale);
        let reach = r * 1.5 + HYSTERESIS;
        let b = self.bounds;
        let x0 = (b.map_or(f64::NEG_INFINITY, |b| b.x0).max(cam.x - reach) / CHUNK).floor();
        let x1 = (b.map_or(f64::INFINITY, |b| b.x1).min(cam.x + reach) / CHUNK).floor();
        let z0 = (b.map_or(f64::NEG_INFINITY, |b| b.z0).max(cam.z - reach) / CHUNK).floor();
        let z1 = (b.map_or(f64::INFINITY, |b| b.z1).min(cam.z + reach) / CHUNK).floor();
        let had: HashSet<u64> = self.chunks.iter().map(|c| c.to_bits()).collect();
        let mut next: Vec<f64> = Vec::new();
        let mut cx = x0;
        while cx <= x1 {
            let mut cz = z0;
            while cz <= z1 {
                let id = chunk_id(cx, cz);
                let was = had.contains(&id.to_bits());
                if in_reach(id, cam, if was { r + HYSTERESIS } else { r }, 1.5) {
                    next.push(id);
                }
                cz += 1.0;
            }
            cx += 1.0;
        }
        // (Every id is pushed once, so the sets are equal when the sizes are and every id of one is in the other.)
        if next.len() == self.chunks.len() && next.iter().all(|c| had.contains(&c.to_bits())) {
            return false;
        }
        self.chunks = next;
        true
    }
}

/// What `pan_bounds` reads of a world: `meta.world.size` is flattened to `world_size`.
#[derive(Clone, Debug, Default)]
pub struct PanWorld {
    pub width: f64,
    pub depth: f64,
    pub storey_depth: Option<f64>,
    pub world_size: Option<String>,
}

/// The ground rectangle the camera's target may roam (m): a big world's whole land and 20 m
/// round it, else the town and 60 m round it.
pub fn pan_bounds(world: &PanWorld) -> Bounds {
    let big = world.world_size.as_deref() == Some("big");
    let m = if big { 20.0 } else { 60.0 };
    let d = world.storey_depth.unwrap_or(world.depth);
    Bounds {
        x0: -m,
        z0: -m,
        x1: world.width + m,
        z1: d + m,
    }
}

/// The longest a flight from or to the town view takes (s).
const FAR_LONGEST: f64 = 3.4;
/// In a flight from or to the town view, the share of its time the way there takes when the camera comes down, the
/// zoom when it goes up (the other starts that much later): at a zoom of `FAR_STAGGER_ZOOM` times and more; less the
/// smaller the zoom, none (both all the time) without one.
const FAR_LEAD: f64 = 0.7;
const FAR_STAGGER_ZOOM: f64 = 4.0;

/// The camera's target and distance.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Target {
    pub x: f64,
    pub z: f64,
    pub radius: f64,
}

/// A smooth flight of the camera's target to a point (the town map's "look here"): eased out and in,
/// longer the further it goes (0.6 s, up to 2.2 s across a big world), rising on the way when far.
///
/// From or to the town view (either end past `TOWN_FROM`: a town tag's click, `townView.goTo`) it is a flight of
/// its own kind: the distance changes by a share a second, not by metres (down from 600 m to 24 m a metre-wise
/// glide would spend its last second falling the last 300 m), which takes longer the bigger the zoom (up to
/// `FAR_LONGEST` s). Coming down, the way there leads and the zoom lands on the place; going up, the zoom leads
/// and the way follows. A long way from low down rises to a cruising height first (up to `TOWN_FULL`).
#[derive(Clone, Debug, Default)]
pub struct Flight {
    from: Target,
    to: Target,
    t: f64,
    duration: f64,
    /// From or to the town view.
    far: bool,
    pub active: bool,
}

impl Flight {
    pub fn new() -> Self {
        Self::default()
    }

    /// `cut`: Reduce motion is on: the camera is there on the next step, without the flight.
    pub fn start(
        &mut self,
        from_x: f64,
        from_z: f64,
        from_radius: f64,
        to_x: f64,
        to_z: f64,
        to_radius: f64,
        cut: bool,
    ) {
        self.from = Target {
            x: from_x,
            z: from_z,
            radius: from_radius,
        };
        self.to = Target {
            x: to_x,
            z: to_z,
            radius: to_radius,
        };
        let d = libm::hypot(to_x - from_x, to_z - from_z);
        self.far = from_radius.max(to_radius) > TOWN_FROM;
        self.duration = if cut {
            0.0
        } else if self.far {
            FAR_LONGEST.min(0.6 + d / 400.0 + 0.45 * libm::log(to_radius / from_radius).abs())
        } else {
            2.2f64.min(0.6 + d / 400.0)
        };
        self.t = 0.0;
        self.active = true;
    }

    pub fn stop(&mut self) {
        self.active = false;
    }

    /// The flight's end moves (who it flies to walks on): it lands where they are now.
    pub fn aim(&mut self, x: f64, z: f64) {
        if !self.active {
            return;
        }
        self.to.x = x;
        self.to.z = z;
    }

    /// Steps the flight by `dt` s: where the target and radius are now.
    pub fn step(&mut self, dt: f64, out: &mut Target) -> bool {
        if !self.active {
            return false;
        }
        self.t = if self.duration > 0.0 {
            1.0f64.min(self.t + dt / self.duration)
        } else {
            1.0
        };
        let s = smooth(self.t);
        let d = libm::hypot(self.to.x - self.from.x, self.to.z - self.from.z);
        if self.far {
            self.step_far(s, d, out);
        } else {
            // Up and over a long way: the camera rises by up to a third of the distance, half way.
            let lift = if self.t >= 1.0 {
                0.0
            } else {
                60.0f64.min(d / 3.0) * libm::sin(std::f64::consts::PI * s)
            };
            out.x = self.from.x + (self.to.x - self.from.x) * s;
            out.z = self.from.z + (self.to.z - self.from.z) * s;
            out.radius = self.from.radius + (self.to.radius - self.from.radius) * s + lift;
        }
        if self.t >= 1.0 {
            self.active = false;
        }
        true
    }

    /// A flight from or to the town view at `s` (eased time) over `d` m.
    fn step_far(&self, s: f64, d: f64, out: &mut Target) {
        let (from, to, t) = (self.from, self.to, self.t);
        let ratio = to.radius / from.radius;
        // The one that leads takes `lead` of the time from the start; the other as long, to the end.
        let lead = 1.0
            - (1.0 - FAR_LEAD) * 1.0f64.min(libm::log(ratio).abs() / libm::log(FAR_STAGGER_ZOOM));
        let first = smooth(1.0f64.min(t / lead));
        let second = smooth(0.0f64.max((t - (1.0 - lead)) / lead));
        let down = ratio < 1.0;
        let way = if down { first } else { second };
        let zoom = if down { second } else { first };
        // Up to cruising height over a long way, when both ends are lower than that.
        let lift = if t >= 1.0 {
            0.0
        } else {
            0.0f64.max(TOWN_FULL.min(d * 0.6) - from.radius.max(to.radius))
                * libm::sin(std::f64::consts::PI * s)
        };
        out.x = from.x + (to.x - from.x) * way;
        out.z = from.z + (to.z - from.z) * way;
        out.radius = if t >= 1.0 {
            to.radius
        } else {
            from.radius * libm::pow(ratio, zoom) + lift
        };
    }
}

/// A big world's warm-up builds and draws this many lots besides the one in view (`PlayCanvasRenderer.warmGame`).
pub const WARM_LOTS: f64 = 6.0;
/// A lot adding fewer new kinds than this isn't worth its build (a quarter to half a second behind the
/// loading screen): what it would have warmed is made when first seen, a frame or two's work.
pub const WARM_MIN_GAIN: f64 = 3.0;

/// A lot of a `WarmWorld`; `house`: whether it has one (the TS tests the field's truthiness).
#[derive(Clone, Debug, PartialEq)]
pub struct WarmPlot {
    pub x: f64,
    pub z: f64,
    pub w: f64,
    pub d: f64,
    pub house: bool,
}

/// A wall of a `WarmWorld`; `form`: whether it has one (truthy: a half wall).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WarmWall {
    pub x: f64,
    pub z: f64,
    pub faces: Option<Vec<f64>>,
    pub form: bool,
}

/// An opening of a `WarmWorld`.
#[derive(Clone, Debug, PartialEq)]
pub struct WarmOpening {
    pub x: f64,
    pub z: f64,
    pub kind: String,
    pub style: Option<f64>,
}

/// A thing of a `WarmWorld`.
#[derive(Clone, Debug, PartialEq)]
pub struct WarmObject {
    pub x: f64,
    pub z: f64,
    pub def: String,
}

/// What `warm_lots` reads of a world: its lots and what stands on them (rows of upper storeys below the ground's, `storey_depth` apart).
#[derive(Clone, Debug, Default)]
pub struct WarmWorld {
    pub plots: Vec<WarmPlot>,
    pub storey_depth: Option<f64>,
    pub depth: f64,
    pub walls: Vec<WarmWall>,
    pub openings: Vec<WarmOpening>,
    /// Rows of at least `[x, z, covering]`.
    pub floors: Vec<Vec<f64>>,
    pub objects: Vec<WarmObject>,
}

/// A lot's rectangle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LotRect {
    pub x: f64,
    pub z: f64,
    pub w: f64,
    pub d: f64,
}

/// Up to `max` lots with houses (besides `home`) that between them show the most of what a big
/// world's houses are made of (wall coverings, half walls, floors, door and window styles, things):
/// each in turn the one adding the most not yet seen (none once a lot adds less than `WARM_MIN_GAIN`). The warm-up
/// builds each in full behind the loading veil, so a lot the roaming camera settles on later makes
/// few pipelines in play (`PlayCanvasRenderer.warmGame`). `gains`: how many new kinds each one adds.
pub fn warm_lots(
    world: &WarmWorld,
    home: Option<(f64, f64)>,
    max: f64,
    mut gains: Option<&mut Vec<f64>>,
) -> Vec<LotRect> {
    let dd = world.storey_depth.unwrap_or(world.depth);
    let is_home = |x: f64, z: f64| home.is_some_and(|h| x == h.0 && z == h.1);
    let lots: Vec<&WarmPlot> = world
        .plots
        .iter()
        .filter(|p| p.house || is_home(p.x, p.z))
        .collect();
    let at = |p: &WarmPlot, x: f64, z: f64| {
        x >= p.x && x < p.x + p.w && z % dd >= p.z && z % dd < p.z + p.d
    };
    let what: Vec<HashSet<String>> = lots
        .iter()
        .map(|p| {
            let mut s = HashSet::new();
            for e in &world.walls {
                if at(p, e.x, e.z) {
                    let faces = e.faces.clone().unwrap_or_else(|| vec![0.0, 0.0]);
                    for (i, f) in faces.iter().enumerate() {
                        s.insert(format!(
                            "f{}:{}{}",
                            i,
                            js::number_to_string(*f),
                            if e.form { ":half" } else { "" }
                        ));
                    }
                }
            }
            for o in &world.openings {
                if at(p, o.x, o.z) {
                    s.insert(format!(
                        "o{}:{}",
                        o.kind,
                        js::number_to_string(o.style.unwrap_or(0.0))
                    ));
                }
            }
            for f in &world.floors {
                if at(p, f[0], f[1]) {
                    s.insert(format!("c{}", js::number_to_string(f[2])));
                }
            }
            for o in &world.objects {
                if at(p, o.x, o.z) {
                    s.insert(format!("t{}", o.def));
                }
            }
            s
        })
        .collect();
    // (The home's own is warmed anyway.)
    let mut seen: HashSet<String> = HashSet::new();
    for (i, p) in lots.iter().enumerate() {
        if is_home(p.x, p.z) {
            seen.extend(what[i].iter().cloned());
        }
    }
    let mut out: Vec<LotRect> = Vec::new();
    while (out.len() as f64) < max {
        let mut best: Option<usize> = None;
        let mut gain = 0usize;
        for (i, s) in what.iter().enumerate() {
            if is_home(lots[i].x, lots[i].z) {
                continue;
            }
            let n = s.iter().filter(|k| !seen.contains(*k)).count();
            if n > gain {
                best = Some(i);
                gain = n;
            }
        }
        let Some(best) = best else { break };
        if (gain as f64) < WARM_MIN_GAIN {
            break;
        }
        if let Some(g) = gains.as_deref_mut() {
            g.push(gain as f64);
        }
        seen.extend(what[best].iter().cloned());
        let p = lots[best];
        out.push(LotRect {
            x: p.x,
            z: p.z,
            w: p.w,
            d: p.d,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use client_base::chunks::chunk_at;

    fn cam(x: f64, z: f64, radius: f64) -> StreamCamera {
        StreamCamera {
            x,
            z,
            radius,
            alpha: 0.0,
            fov_h: 1.1,
        }
    }
    fn up(r: &mut Roam, c: StreamCamera, now: f64) -> bool {
        r.update(&c, now, &mut |_, _, _| None, &mut |_| true)
    }
    fn sorted(r: &Roam) -> Vec<u64> {
        let mut v: Vec<f64> = r.chunks.clone();
        v.sort_by(|a, b| a.partial_cmp(b).unwrap());
        v.iter().map(|c| c.to_bits()).collect()
    }
    fn has(r: &Roam, id: f64) -> bool {
        r.chunks.contains(&id)
    }

    #[test]
    fn stream_radius_grows_within_120_to_260() {
        assert_eq!(stream_radius(6.0, 1.0), 120.0);
        assert_eq!(stream_radius(60.0, 1.0), 152.0);
        assert_eq!(stream_radius(400.0, 1.0), 260.0);
    }

    #[test]
    fn chunks_come_in_and_go_past_the_hysteresis() {
        let mut roam = Roam::new();
        assert!(up(&mut roam, cam(500.0, 500.0, 30.0), 0.0));
        assert!(has(&roam, chunk_at(500.0, 500.0)));
        let r = stream_radius(30.0, 1.0);
        let behind_x = 500.0 + r - 1.0;
        let edge = ((behind_x + 1.0) / CHUNK).floor() * CHUNK;
        let mut near = Roam::new();
        up(&mut near, cam(edge - r + 1.0, 500.0, 30.0), 0.0);
        assert!(has(&near, chunk_at(edge + 1.0, 500.0)));
        up(
            &mut near,
            cam(edge - r - HYSTERESIS / 2.0, 500.0, 30.0),
            16.0,
        );
        assert!(has(&near, chunk_at(edge + 1.0, 500.0)));
        up(
            &mut near,
            cam(edge - r - HYSTERESIS - 4.0, 500.0, 30.0),
            32.0,
        );
        assert!(!has(&near, chunk_at(edge + 1.0, 500.0)));
    }

    #[test]
    fn a_presets_share_streams_fewer_chunks() {
        assert!((stream_radius(60.0, 0.7) - 152.0 * 0.7).abs() < 0.005);
        let mut full = Roam::new();
        let mut low = Roam::new();
        low.stream_scale = 0.7;
        up(&mut full, cam(1000.0, 1000.0, 60.0), 0.0);
        up(&mut low, cam(1000.0, 1000.0, 60.0), 0.0);
        assert!(low.chunks.len() < full.chunks.len());
        for id in &low.chunks {
            assert!(has(&full, *id));
        }
    }

    #[test]
    fn a_still_camera_keeps_the_set_and_a_moved_one_works_it_out_again() {
        let mut roam = Roam::new();
        up(&mut roam, cam(500.0, 500.0, 30.0), 0.0);
        let first = roam.chunks.clone();
        assert!(!up(&mut roam, cam(500.0, 500.0, 30.0), 16.0));
        assert!(!up(&mut roam, cam(500.001, 500.0, 30.0), 32.0));
        assert_eq!(roam.chunks, first);
        let mut x = 500.0;
        let mut t = 48.0;
        while x < 500.0 + CHUNK * 3.0 {
            x += 0.004;
            up(&mut roam, cam(x, 500.0, 30.0), t);
            if roam.chunks != first {
                break;
            }
            t += 16.0;
        }
        assert_ne!(roam.chunks, first);
        let mut moved = Roam::new();
        up(&mut moved, cam(500.0, 500.0, 30.0), 0.0);
        up(&mut moved, cam(x, 500.0, 30.0), 16.0);
        assert_eq!(sorted(&roam), sorted(&moved));
        assert!(up(&mut roam, cam(900.0, 500.0, 30.0), 2000.0));
        assert!(has(&roam, chunk_at(900.0, 500.0)));
    }

    #[test]
    fn more_is_streamed_ahead_than_behind() {
        let mut roam = Roam::new();
        up(&mut roam, cam(1000.0, 1000.0, 60.0), 0.0);
        let r = stream_radius(60.0, 1.0);
        assert!(has(&roam, chunk_at(1000.0 - r - 66.0, 1000.0)));
        assert!(!has(&roam, chunk_at(1000.0 + r + 66.0, 1000.0)));
    }

    #[test]
    fn the_focus_lot_is_reported_once_settled_and_only_if_taken() {
        let plot = FocusPlot {
            id: 7.0,
            x: 0.0,
            z: 0.0,
            w: 20.0,
            d: 20.0,
        };
        let mut roam = Roam::new();
        let mut seen: Vec<f64> = Vec::new();
        let mut taking = false;
        let step = |roam: &mut Roam, now: f64, taking: bool, seen: &mut Vec<f64>| {
            let p = plot.clone();
            roam.update(
                &cam(10.0, 10.0, 30.0),
                now,
                &mut |x, z, _| {
                    if (0.0..20.0).contains(&x) && (0.0..20.0).contains(&z) {
                        Some(p.clone())
                    } else {
                        None
                    }
                },
                &mut |p| {
                    seen.push(p.id);
                    taking
                },
            );
        };
        step(&mut roam, 0.0, taking, &mut seen);
        step(&mut roam, SETTLE_MS / 2.0, taking, &mut seen);
        assert_eq!(seen, Vec::<f64>::new());
        step(&mut roam, SETTLE_MS + 1.0, taking, &mut seen);
        assert_eq!(seen, vec![7.0]);
        assert_eq!(roam.focus, None);
        taking = true;
        step(&mut roam, SETTLE_MS + 20.0, taking, &mut seen);
        assert_eq!(roam.focus, Some(7.0));
        step(&mut roam, SETTLE_MS + 40.0, taking, &mut seen);
        assert_eq!(seen, vec![7.0, 7.0]);
        roam.pinned = true;
        roam.set_focus(None);
        step(&mut roam, 2000.0, taking, &mut seen);
        assert_eq!(seen, vec![7.0, 7.0]);
    }

    #[test]
    fn a_flight_eases_to_its_end_rising_when_far() {
        let mut f = Flight::new();
        f.start(0.0, 0.0, 30.0, 600.0, 0.0, 30.0, false);
        let mut out = Target::default();
        let mut peak: f64 = 0.0;
        let mut i = 0;
        while i < 400 && f.active {
            f.step(1.0 / 60.0, &mut out);
            peak = peak.max(out.radius);
            i += 1;
        }
        assert!((out.x - 600.0).abs() < 0.5e-5);
        assert!((out.radius - 30.0).abs() < 0.5e-5);
        assert!(peak > 60.0);
    }

    #[test]
    fn with_reduce_motion_a_flight_is_a_cut() {
        let mut f = Flight::new();
        f.start(0.0, 0.0, 30.0, 600.0, 0.0, 40.0, true);
        let mut out = Target::default();
        assert!(f.step(1.0 / 60.0, &mut out));
        assert_eq!(
            out,
            Target {
                x: 600.0,
                z: 0.0,
                radius: 40.0
            }
        );
        assert!(!f.active);
    }

    #[test]
    fn pan_bounds_cases() {
        let b = pan_bounds(&PanWorld {
            width: 200.0,
            depth: 600.0,
            storey_depth: Some(150.0),
            world_size: None,
        });
        assert_eq!(
            b,
            Bounds {
                x0: -60.0,
                z0: -60.0,
                x1: 260.0,
                z1: 210.0
            }
        );
        let big = pan_bounds(&PanWorld {
            width: 1000.0,
            depth: 1000.0,
            storey_depth: None,
            world_size: Some("big".into()),
        });
        assert_eq!(
            big,
            Bounds {
                x0: -20.0,
                z0: -20.0,
                x1: 1020.0,
                z1: 1020.0
            }
        );
    }

    fn plot(x: f64) -> WarmPlot {
        WarmPlot {
            x,
            z: 0.0,
            w: 10.0,
            d: 10.0,
            house: true,
        }
    }
    fn wall(x: f64, z: f64, a: f64, b: f64) -> WarmWall {
        WarmWall {
            x,
            z,
            faces: Some(vec![a, b]),
            form: false,
        }
    }
    fn opening(x: f64, z: f64, kind: &str, style: Option<f64>) -> WarmOpening {
        WarmOpening {
            x,
            z,
            kind: kind.into(),
            style,
        }
    }

    #[test]
    fn warm_lots_adds_the_most_unseen() {
        let world = WarmWorld {
            plots: vec![
                plot(0.0),
                plot(10.0),
                plot(20.0),
                WarmPlot {
                    house: false,
                    ..plot(30.0)
                },
                plot(40.0),
            ],
            storey_depth: None,
            depth: 10.0,
            walls: vec![
                wall(1.0, 1.0, 1.0, 2.0),
                wall(11.0, 1.0, 1.0, 2.0),
                wall(21.0, 1.0, 3.0, 4.0),
                wall(41.0, 11.0, 5.0, 5.0),
            ],
            openings: vec![
                opening(22.0, 1.0, "window", Some(2.0)),
                opening(23.0, 1.0, "door", None),
                opening(42.0, 11.0, "window", Some(3.0)),
            ],
            floors: vec![vec![12.0, 2.0, 7.0]],
            objects: vec![WarmObject {
                x: 31.0,
                z: 1.0,
                def: "sofa".into(),
            }],
        };
        assert!(WARM_MIN_GAIN > 1.0);
        assert!(WARM_MIN_GAIN <= 3.0);
        let mut gains = Vec::new();
        let xs: Vec<f64> = warm_lots(&world, Some((0.0, 0.0)), 5.0, Some(&mut gains))
            .iter()
            .map(|p| p.x)
            .collect();
        assert_eq!(xs, vec![20.0, 40.0]);
        assert_eq!(gains, vec![4.0, 3.0]);
        let xs: Vec<f64> = warm_lots(&world, Some((0.0, 0.0)), 1.0, None)
            .iter()
            .map(|p| p.x)
            .collect();
        assert_eq!(xs, vec![20.0]);
    }

    // (roam.test.ts's OrbitControls cases, "the middle button" and "the target stays on the land", are in orbit.rs.)
}
