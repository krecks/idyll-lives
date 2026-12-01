//! What follows the roaming camera (`PlayCanvasRenderer.ts` `roamFrame`; interface.md 11) beside the chunks
//! themselves (`client_scene::focus::Roam`): the plot under its target (`plotNear`, `PlotFinder`), the rectangle
//! the simulation keeps in full detail (`reportWatch`), and the sun map's square (`followShadows`).

use crate::sun_shadow::Square;
use client_base::chunks::{CHUNK, HasRect, Rect, RectGrid, chunk_coords, distance_to_rect};
use client_base::js;
use client_base::protocol_town::PlotInfo;
use client_base::render_types::ViewRect;
use client_scene::focus::FocusPlot;
use std::rc::Rc;

/// How far round the watch rectangle the simulation keeps residents in full detail (m: sim-core `lod::VIEW_MARGIN`).
pub const DETAIL_MARGIN: f64 = 5.0;
/// At super speed the full-detail area is only this many chunks round the camera's.
pub const TIGHT_CHUNKS: f64 = 1.0;
/// The sun's map reaches this far (m) past the viewed lot's corners.
pub const SHADOW_MARGIN: f64 = 10.0;

fn focus(i: usize, p: &PlotInfo) -> FocusPlot {
    FocusPlot {
        id: i as f64,
        x: p.x,
        z: p.z,
        w: p.w,
        d: p.d,
    }
}

/// The plot (by index) under a ground point, else the nearest within `reach` m; every plot is looked at
/// (`f64::INFINITY`: the lot nearest the camera, a big world's view when none is given).
pub fn plot_near(plots: &[PlotInfo], x: f64, z: f64, reach: f64) -> Option<FocusPlot> {
    let mut best = None;
    let mut best_d = reach;
    for (i, p) in plots.iter().enumerate() {
        let d = distance_to_rect(x, z, p.x, p.z, p.w, p.d);
        if d < best_d || (d == 0.0 && best.is_none()) {
            (best, best_d) = (Some(i), d);
        }
    }
    best.map(|i| focus(i, &plots[i]))
}

struct Cell(Rect, usize);

impl HasRect for Cell {
    fn rect(&self) -> Rect {
        self.0
    }
}

/// `plot_near` for the roaming camera, each frame: the plots in a grid of 16 m cells (made once a world), and the
/// last answer kept while the point, the reach and the world are the same (a still camera asks nothing of the grid).
/// The same plot as `plot_near` gives for a finite reach.
pub struct PlotFinder {
    plots: Option<Rc<Vec<PlotInfo>>>,
    grid: RectGrid<Cell>,
    asked: [f64; 3],
    answer: Option<FocusPlot>,
}

impl Default for PlotFinder {
    fn default() -> PlotFinder {
        PlotFinder {
            plots: None,
            grid: RectGrid::new(16.0),
            asked: [f64::NAN; 3],
            answer: None,
        }
    }
}

impl PlotFinder {
    pub fn find(
        &mut self,
        plots: &Rc<Vec<PlotInfo>>,
        x: f64,
        z: f64,
        reach: f64,
    ) -> Option<FocusPlot> {
        if !self.plots.as_ref().is_some_and(|p| Rc::ptr_eq(p, plots)) {
            self.plots = Some(plots.clone());
            self.grid = RectGrid::new(16.0);
            for (i, p) in plots.iter().enumerate() {
                let rect = Rect {
                    x: p.x,
                    z: p.z,
                    w: p.w,
                    d: p.d,
                };
                self.grid.add(Cell(rect, i));
            }
            self.asked[0] = f64::NAN;
        }
        if self.asked == [x, z, reach] {
            return self.answer.clone();
        }
        self.asked = [x, z, reach];
        if !reach.is_finite() {
            self.answer = plot_near(plots, x, z, reach);
            return self.answer.clone();
        }
        // (In plot order, as `plot_near` goes: the first of plots as near wins.)
        let mut best: Option<usize> = None;
        let mut best_d = reach;
        let at = Rect {
            x,
            z,
            w: 0.0,
            d: 0.0,
        };
        for Cell(r, i) in self.grid.near(&at, reach) {
            let d = distance_to_rect(x, z, r.x, r.z, r.w, r.d);
            if d < best_d
                || (d == best_d && best.is_some_and(|b| *i < b))
                || (d == 0.0 && best.is_none())
            {
                (best, best_d) = (Some(*i), d);
            }
        }
        self.answer = best.map(|i| focus(i, &plots[i]));
        self.answer.clone()
    }
}

/// The simulation's full-detail area: the chunks streamed in, as a tile rectangle on the ground.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Watch {
    /// Kept to the chunks round the camera's (super speed: `setDetailTight`; report again when it changes).
    pub tight: bool,
    chunk: Option<(f64, f64)>,
    /// The rectangle last reported (x0, z0, x1, z1).
    pub rect: Option<[f64; 4]>,
}

impl Watch {
    /// The rectangle for the chunks streamed in (`Roam::chunks`) with the camera's target at (`x`, `z`), clamped to
    /// the town (`width`, the ground's `depth`): what the simulation is told (`SimBridge::set_watch`, in a big
    /// world). None with no chunk: nothing is told.
    pub fn report(
        &mut self,
        chunks: &[f64],
        x: f64,
        z: f64,
        width: f64,
        depth: f64,
    ) -> Option<[f64; 4]> {
        if chunks.is_empty() {
            return None;
        }
        let (mut x0, mut z0, mut x1, mut z1) = (
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        );
        for &id in chunks {
            let (cx, cz) = chunk_coords(id);
            x0 = x0.min(cx * CHUNK);
            z0 = z0.min(cz * CHUNK);
            x1 = x1.max((cx + 1.0) * CHUNK);
            z1 = z1.max((cz + 1.0) * CHUNK);
        }
        let (cx, cz) = ((x / CHUNK).floor(), (z / CHUNK).floor());
        self.chunk = Some((cx, cz));
        if self.tight {
            x0 = x0.max((cx - TIGHT_CHUNKS) * CHUNK);
            z0 = z0.max((cz - TIGHT_CHUNKS) * CHUNK);
            x1 = x0.max(x1.min((cx + TIGHT_CHUNKS + 1.0) * CHUNK));
            z1 = z0.max(z1.min((cz + TIGHT_CHUNKS + 1.0) * CHUNK));
        }
        let rect = [x0.max(0.0), z0.max(0.0), x1.min(width), z1.min(depth)];
        self.rect = Some(rect);
        Some(rect)
    }

    /// Kept tight and the camera's target is in another chunk than at the last report: report again.
    pub fn left_chunk(&self, x: f64, z: f64) -> bool {
        self.tight && self.chunk != Some(((x / CHUNK).floor(), (z / CHUNK).floor()))
    }

    /// Whether a resident at (`x`, `z`) is in the full-detail area (the rectangle and `DETAIL_MARGIN` round it):
    /// out of it the simulation moves residents only now and then, and one it reaches catches up in a jump,
    /// hidden meanwhile. Everywhere before the first report.
    pub fn in_detail(&self, x: f64, z: f64) -> bool {
        self.rect.is_none_or(|[x0, z0, x1, z1]| {
            x >= x0 - DETAIL_MARGIN
                && z >= z0 - DETAIL_MARGIN
                && x <= x1 + DETAIL_MARGIN
                && z <= z1 + DETAIL_MARGIN
        })
    }
}

/// How far (m) the land in a square (`half` m round (`x`, `z`)) rises or falls from `y` at most; 0 on a land
/// without a height field (`ground`: None).
pub fn relief_round(
    ground: Option<&dyn Fn(f64, f64) -> f64>,
    x: f64,
    z: f64,
    half: f64,
    y: f64,
) -> f64 {
    let Some(ground) = ground else {
        return 0.0;
    };
    let mut most: f64 = 0.0;
    for j in -4..=4 {
        for i in -4..=4 {
            let at = ground(x + f64::from(i) * half / 4.0, z + f64::from(j) * half / 4.0);
            most = most.max((at - y).abs());
        }
    }
    most
}

/// The sun map's square: round the viewed lot while the camera looks at it; once it roams off it, round the
/// camera's target, snapped to 8 m (it moves in steps, drawn again each), half a side of
/// `clamp(0.9 · radius + 15, 30, 70)` m. Heights are drawn ones (game space): `lot_y` the viewed lot's floor (the
/// datum), `ground` the land's (None: a land without a height field, flat at 0).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShadowFollow {
    on_lot: bool,
    /// The roaming square's middle and half side, in 8 m steps, as last set.
    roam: [f64; 3],
    /// The menus' town's square (`overview`): its middle's height and its half side, as last set.
    over: [f64; 2],
}

impl Default for ShadowFollow {
    fn default() -> ShadowFollow {
        ShadowFollow {
            on_lot: true,
            roam: [0.0; 3],
            over: [0.0; 2],
        }
    }
}

type Ground<'a> = Option<&'a dyn Fn(f64, f64) -> f64>;

impl ShadowFollow {
    /// A world is built: the square round its view (the whole town without one), `SHADOW_MARGIN` past its corners.
    pub fn built(
        &mut self,
        view: Option<&ViewRect>,
        width: f64,
        depth: f64,
        lot_y: f64,
        ground: Ground,
    ) -> Square {
        (self.on_lot, self.over) = (true, [f64::NAN; 2]);
        let (cx, cz, w, d) = view.map_or((width / 2.0, depth / 2.0, width, depth), |v| {
            (v.x + v.w / 2.0, v.z + v.d / 2.0, v.w, v.d)
        });
        let r = w.hypot(d) / 2.0 + SHADOW_MARGIN;
        square(cx, cz, r, lot_y, relief_round(ground, cx, cz, r, lot_y))
    }

    /// Each frame, the camera's target at (`x`, `z`), `radius` from its eye: the new square when it changed (no
    /// allocation, numbers compared).
    pub fn follow(
        &mut self,
        view: Option<&ViewRect>,
        (x, z): (f64, f64),
        radius: f64,
        lot_y: f64,
        ground: Ground,
    ) -> Option<Square> {
        let v = view?;
        if x >= v.x - 4.0 && z >= v.z - 4.0 && x <= v.x + v.w + 4.0 && z <= v.z + v.d + 4.0 {
            if self.on_lot {
                return None;
            }
            return Some(self.built(view, 0.0, 0.0, lot_y, ground));
        }
        let (sx, sz) = (js::round(x / 8.0) * 8.0, js::round(z / 8.0) * 8.0);
        let half = (0.9 * radius + 15.0).clamp(30.0, 70.0);
        let at = [sx, sz, js::round(half / 8.0)];
        if !self.on_lot && self.roam == at {
            return None;
        }
        (self.on_lot, self.roam, self.over) = (false, at, [f64::NAN; 2]);
        // (On a land with relief, round the ground there, deep enough for the land's rise and fall in the square.)
        let y = ground.map_or(0.0, |g| g(sx, sz));
        Some(square(
            sx,
            sz,
            half,
            y,
            relief_round(ground, sx, sz, half, y),
        ))
    }

    /// The menus' town (`sunShadows.ts` `setOverview`: PlayCanvas fits the map round the view itself, one cascade,
    /// `ShadowRendererDirectional.cull`): the square round the sphere that holds the camera's view from its `near`
    /// plane to `SHADOW_DISTANCE` (or its `far` plane), about the middle of that stretch. The camera at `eye`
    /// looks at `target` (as drawn), `fov` rad up and down, `aspect` wide. In `OVERVIEW_STEP`s, so a drifting
    /// camera draws the map again a step at a time; the new square when it changed. `follow` sets its own again
    /// afterwards.
    pub fn overview(
        &mut self,
        eye: [f64; 3],
        target: [f64; 3],
        (near, far): (f64, f64),
        fov: f64,
        aspect: f64,
    ) -> Option<Square> {
        let far = far.min(SHADOW_DISTANCE);
        let to: [f64; 3] = std::array::from_fn(|k| target[k] - eye[k]);
        let len = to.iter().map(|x| x * x).sum::<f64>().sqrt().max(1e-9);
        let mid = (near + far) / 2.0;
        let c: [f64; 3] = std::array::from_fn(|k| eye[k] + to[k] / len * mid);
        // (The far corners are the furthest from the middle.)
        let up = (fov / 2.0).tan() * far;
        let radius = ((far - mid).powi(2) + up * up * (1.0 + aspect * aspect)).sqrt();
        let step = |x: f64| js::round(x / OVERVIEW_STEP) * OVERVIEW_STEP;
        // (A step's room for the middle's own steps along the three axes.)
        let (c, radius) = (
            c.map(step),
            (radius / OVERVIEW_STEP).ceil() * OVERVIEW_STEP + OVERVIEW_STEP,
        );
        let same = !self.on_lot && self.roam[..2] == [c[0], c[2]] && self.over == [c[1], radius];
        // (No roaming square is this one: `follow` sets its own again.)
        (self.on_lot, self.roam, self.over) = (false, [c[0], c[2], f64::NAN], [c[1], radius]);
        (!same).then(|| square(c[0], c[2], radius, c[1], 0.0))
    }
}

/// How far the menus' town's sun map reaches from the camera (m; `PlayCanvasRenderer.ts`: `shadowDistance`).
pub const SHADOW_DISTANCE: f64 = 400.0;
/// The menus' town's sun map moves and grows in steps of this (m).
const OVERVIEW_STEP: f64 = 8.0;

fn square(x: f64, z: f64, half: f64, y: f64, relief: f64) -> Square {
    Square {
        centre: [x as f32, y as f32, z as f32],
        radius: half as f32,
        relief: relief as f32,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use client_base::chunks::chunk_id;

    fn plot(x: f64, z: f64, w: f64, d: f64) -> PlotInfo {
        serde_json::from_value(
            serde_json::json!({ "id": 0, "name": "", "x": x, "z": z, "w": w, "d": d,
            "public": false, "entry": null, "house": null }),
        )
        .expect("a plot")
    }

    #[test]
    fn the_plot_under_a_point_else_the_nearest_in_reach() {
        let plots = Rc::new(vec![
            plot(0.0, 0.0, 10.0, 10.0),
            plot(20.0, 0.0, 10.0, 10.0),
            // (Over the first's corner: the first of plots a point is on wins.)
            plot(8.0, 8.0, 10.0, 10.0),
            plot(300.0, 300.0, 20.0, 20.0),
        ]);
        let mut finder = PlotFinder::default();
        for (x, z, reach, want) in [
            (5.0, 5.0, 12.0, Some(0.0)),
            (9.0, 9.0, 12.0, Some(0.0)),
            (12.0, 12.0, 12.0, Some(2.0)),
            (16.0, 2.0, 12.0, Some(1.0)),
            // As near to two: the first.
            (15.0, 2.0, 12.0, Some(0.0)),
            (100.0, 100.0, 12.0, None),
            // Exactly `reach` off is out of reach.
            (42.0, 5.0, 12.0, None),
            (41.9, 5.0, 12.0, Some(1.0)),
            (100.0, 100.0, f64::INFINITY, Some(1.0)),
            (290.0, 310.0, 12.0, Some(3.0)),
        ] {
            let near = plot_near(&plots, x, z, reach).map(|p| p.id);
            assert_eq!(near, want, "({x}, {z}) within {reach}");
            assert_eq!(
                finder.find(&plots, x, z, reach).map(|p| p.id),
                want,
                "the finder at ({x}, {z})"
            );
            assert_eq!(
                finder.find(&plots, x, z, reach).map(|p| p.id),
                want,
                "asked again"
            );
        }
        let p = finder.find(&plots, 22.0, 3.0, 12.0).expect("on the second");
        assert_eq!((p.x, p.z, p.w, p.d), (20.0, 0.0, 10.0, 10.0));
        // Another world: its plots.
        let other = Rc::new(vec![plot(20.0, 0.0, 4.0, 4.0)]);
        assert_eq!(
            finder.find(&other, 22.0, 3.0, 12.0).map(|p| (p.id, p.w)),
            Some((0.0, 4.0))
        );
    }

    #[test]
    fn the_watch_rectangle_is_the_chunks_streamed_in() {
        let mut w = Watch::default();
        assert!(w.in_detail(-999.0, 5.0));
        assert_eq!(w.report(&[], 100.0, 100.0, 512.0, 512.0), None);
        // Chunks 0..=3 by 1..=2 (64 m each) in a town of 200 by 512.
        let chunks: Vec<f64> = (0..4)
            .flat_map(|cx| (1..3).map(move |cz| chunk_id(f64::from(cx), f64::from(cz))))
            .collect();
        assert_eq!(
            w.report(&chunks, 100.0, 100.0, 200.0, 512.0),
            Some([0.0, 64.0, 200.0, 192.0])
        );
        // Chunks past the town's edge on the low side are clamped to it.
        let low = [chunk_id(-1.0, -1.0), chunk_id(0.0, 0.0)];
        assert_eq!(
            w.report(&low, 10.0, 10.0, 512.0, 512.0),
            Some([0.0, 0.0, 64.0, 64.0])
        );
        assert!(w.in_detail(69.0, -5.0) && !w.in_detail(69.1, 0.0) && !w.in_detail(10.0, -5.1));
        // Kept tight: the camera's chunk and one round it.
        let wide: Vec<f64> = (0..8)
            .flat_map(|cx| (0..8).map(move |cz| chunk_id(f64::from(cx), f64::from(cz))))
            .collect();
        assert!(!w.left_chunk(300.0, 200.0));
        w.tight = true;
        assert_eq!(
            w.report(&wide, 300.0, 200.0, 512.0, 512.0),
            Some([192.0, 128.0, 384.0, 320.0])
        );
        assert!(!w.left_chunk(319.0, 255.0) && w.left_chunk(320.0, 200.0));
        // (At the town's corner the tight rectangle is clamped too.)
        assert_eq!(
            w.report(&wide, 500.0, 10.0, 512.0, 512.0),
            Some([384.0, 0.0, 512.0, 128.0])
        );
    }

    #[test]
    fn the_sun_square_follows_the_camera_off_the_lot() {
        let view = ViewRect {
            x: 100.0,
            z: 200.0,
            w: 30.0,
            d: 40.0,
        };
        let mut s = ShadowFollow::default();
        // Built: round the lot, 10 m past its corners (half its diagonal is 25 m).
        let lot = s.built(Some(&view), 512.0, 512.0, 1.5, None);
        assert_eq!(
            (lot.centre, lot.radius, lot.relief),
            ([115.0, 1.5, 220.0], 35.0, 0.0)
        );
        // No view: the whole town.
        let town = ShadowFollow::default().built(None, 60.0, 80.0, 0.0, None);
        assert_eq!((town.centre, town.radius), ([30.0, 0.0, 40.0], 60.0));
        // On the lot and 4 m round it: as it is.
        assert_eq!(s.follow(Some(&view), (96.0, 244.0), 24.0, 1.5, None), None);
        // Off it: round the target, snapped to 8 m, 0.9 r + 15 m (at least 30, at most 70).
        let off = s
            .follow(Some(&view), (95.9, 220.0), 24.0, 1.5, None)
            .expect("moved");
        assert_eq!((off.centre, off.radius), ([96.0, 0.0, 224.0], 36.6));
        // Within the same 8 m step and the same step of the half side: as it is.
        assert_eq!(s.follow(Some(&view), (93.0, 221.0), 26.0, 1.5, None), None);
        assert_eq!(
            s.follow(Some(&view), (60.0, 221.0), 4.0, 1.5, None)
                .map(|q| (q.centre, q.radius)),
            Some(([64.0, 0.0, 224.0], 30.0))
        );
        assert_eq!(
            s.follow(Some(&view), (60.0, 221.0), 500.0, 1.5, None)
                .map(|q| q.radius),
            Some(70.0)
        );
        // Back on the lot: its square again, once.
        assert_eq!(
            s.follow(Some(&view), (110.0, 210.0), 24.0, 1.5, None)
                .map(|q| q.radius),
            Some(35.0)
        );
        assert_eq!(s.follow(Some(&view), (110.0, 210.0), 24.0, 1.5, None), None);
        // No lot in view: nothing follows.
        assert_eq!(s.follow(None, (0.0, 0.0), 24.0, 0.0, None), None);
    }

    #[test]
    fn the_menus_towns_square_holds_the_view_out_to_the_shadow_distance() {
        let view = ViewRect {
            x: 100.0,
            z: 200.0,
            w: 30.0,
            d: 40.0,
        };
        let mut s = ShadowFollow::default();
        s.built(Some(&view), 512.0, 512.0, 0.0, None);
        // A camera 100 m up looking level along +z, its planes 10 and 1600 m out: the view from 10 to 400 m.
        let (fov, aspect) = (0.7f64, 16.0 / 9.0);
        let pose = ([0.0, 100.0, 0.0], [0.0, 100.0, 50.0]);
        let q = s
            .overview(pose.0, pose.1, (10.0, 1600.0), fov, aspect)
            .expect("set");
        // Round the middle of that stretch (205 m out), in 8 m steps.
        assert_eq!(
            (q.centre, q.radius, q.relief),
            ([0.0, 104.0, 208.0], 368.0, 0.0)
        );
        // Every corner of the stretch is in the sphere.
        let up = (fov / 2.0).tan();
        for (d, x, y) in [
            (10.0, 1.0, 1.0),
            (400.0, 1.0, 1.0),
            (400.0, -1.0, -1.0),
            (400.0, 1.0, -1.0),
        ] {
            let corner = [x * up * aspect * d, 100.0 + y * up * d, d];
            let from = (0..3)
                .map(|k| (corner[k] - f64::from(q.centre[k])).powi(2))
                .sum::<f64>()
                .sqrt();
            assert!(from <= f64::from(q.radius), "{corner:?} {from}");
        }
        // A far plane nearer than the shadow distance bounds it.
        let near = ShadowFollow::default()
            .overview(pose.0, pose.1, (10.0, 90.0), fov, aspect)
            .expect("set");
        assert_eq!(near.centre, [0.0, 104.0, 48.0]);
        // The same view, and one within the same step: as it is.
        assert_eq!(
            s.overview(pose.0, pose.1, (10.0, 1600.0), fov, aspect),
            None
        );
        assert_eq!(
            s.overview(
                [1.0, 100.0, 1.0],
                [1.0, 100.0, 50.0],
                (10.0, 1600.0),
                fov,
                aspect
            ),
            None
        );
        // Back in the game: the lot's square again, once; and the menus' again after it.
        assert_eq!(
            s.follow(Some(&view), (110.0, 210.0), 24.0, 0.0, None)
                .map(|q| q.radius),
            Some(35.0)
        );
        assert_eq!(s.follow(Some(&view), (110.0, 210.0), 24.0, 0.0, None), None);
        assert!(
            s.overview(pose.0, pose.1, (10.0, 1600.0), fov, aspect)
                .is_some()
        );
        // And after a roaming square.
        assert!(
            s.follow(Some(&view), (0.0, 208.0), 24.0, 0.0, None)
                .is_some()
        );
        assert!(
            s.overview(pose.0, pose.1, (10.0, 1600.0), fov, aspect)
                .is_some()
        );
    }

    #[test]
    fn on_relief_the_square_stands_on_the_ground_there() {
        // A slope of 10 % along x.
        let ground = |x: f64, _: f64| x * 0.1;
        let view = ViewRect {
            x: 100.0,
            z: 200.0,
            w: 30.0,
            d: 40.0,
        };
        let mut s = ShadowFollow::default();
        let lot = s.built(Some(&view), 512.0, 512.0, 11.5, Some(&ground));
        // 35 m either side of x = 115 at 10 %: 3.5 m up and down from the pad.
        assert!((lot.relief - 3.5).abs() < 1e-5 && lot.centre[1] == 11.5);
        let off = s
            .follow(Some(&view), (40.0, 220.0), 24.0, 11.5, Some(&ground))
            .expect("moved");
        assert!((off.centre[1] - 4.0).abs() < 1e-6 && (off.relief - 3.66).abs() < 1e-5);
        assert_eq!(relief_round(None, 0.0, 0.0, 30.0, 5.0), 0.0);
    }
}
