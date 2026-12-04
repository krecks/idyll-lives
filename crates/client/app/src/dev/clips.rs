//! The clips bench (`debug/clips.ts`, `/rs/?dev=clips`): models side by side, each part posed by the clips of its file
//! as the game plays them (`clipBench.ts`'s rules, `client_scene::object_motion::bench`), held at `t` for pictures.
//! `Spec` is the page's flags and its layout (pure, tested natively); `lot_view::dev_page` places the parts.
//!
//! Flags as the TS page has them: `keys` (default every model whose entry has `motions`), `clip` (only that one), `t`
//! (every clip held there), `cols`, `alpha`, `beta`, `radius`, `target` (a height, or x,y,z), `ground=0`, `still`.
//! `labels=0` leaves out the names. `Bench` runs the clips on the page's clock (held with `t`) and takes the buttons
//! (`labels.rs`): Play/Pause, Rest, Open, All clips and one a clip name, as `clips.ts`. Not here: `colors`,
//! `renderer=webgl`, the `__clips` hooks.

use super::labels::{Kind as LabelKind, Label, Words};
use super::query::Query;
use client_render::lot::Lot;
use client_scene::environment::{Lighting, RGB, XYZ};
use client_scene::model_clips::{Playing, part_pose};
use client_scene::object_motion::bench::{Kind, shown_clips, times};
use client_scene::objects::TemplateInfo;
use serde_json::Value;
use std::f64::consts::PI;
use std::rc::Rc;

/// Metres between the models, past their own sizes.
const GAP: f64 = 0.6;
/// The pages' lawn (`pcStage.ts` `lawn`'s default).
pub const LAWN: &str = "#6F9A3E";

/// The page's flags.
#[derive(Clone, Debug, PartialEq)]
pub struct Spec {
    pub keys: Vec<String>,
    pub clip: Option<String>,
    pub hold: Option<f64>,
    pub cols: Option<usize>,
    pub alpha: f64,
    pub beta: f64,
    pub radius: Option<f64>,
    pub target: Vec<f64>,
    pub ground: bool,
    /// The models' names over the scene (`labels=0`: none).
    pub labels: bool,
}

impl Spec {
    pub fn of(q: &Query) -> Result<Spec, String> {
        Ok(Spec {
            keys: q.list("keys").unwrap_or_default(),
            clip: q.get("clip").map(String::from),
            hold: q.num("t"),
            cols: q.num("cols").filter(|c| *c >= 1.0).map(|c| c as usize),
            alpha: q.num("alpha").unwrap_or(PI / 2.0),
            beta: q.num("beta").unwrap_or(1.1),
            radius: q.num("radius").filter(|r| *r > 0.0),
            target: q
                .get("target")
                .map(|t| t.split(',').filter_map(|x| x.parse().ok()).collect())
                .unwrap_or_default(),
            ground: q.get("ground") != Some("0"),
            labels: q.get("labels") != Some("0"),
        })
    }

    /// The stage's light (`clips.ts` `createStage`: sky 0.6, the sun along (-0.45, -1, -0.35); `pcStage.ts`'s sun of
    /// 3.2, its environment 0.9, the exposure 1.1).
    pub fn lighting() -> Lighting {
        let rgb = |r, g, b| RGB { r, g, b };
        let n = (0.45f64 * 0.45 + 1.0 + 0.35 * 0.35).sqrt();
        Lighting {
            sun_direction: XYZ {
                x: -0.45 / n,
                y: -1.0 / n,
                z: -0.35 / n,
            },
            sun_intensity: 3.2,
            sun_color: rgb(1.0, 0.96, 0.88),
            sky_intensity: 0.6,
            sky_color: rgb(1.0, 1.0, 1.0),
            ground_color: rgb(0.32, 0.36, 0.25),
            env_intensity: 0.9,
            exposure: 1.1,
            night: 0.0,
            sun_up: 1.0,
            lamps: 0.0,
            ..Lighting::default()
        }
    }
}

/// A model on the bench: its name (no `model.`), what is known of it (its clips), its entry's `motions`, where it
/// stands (`place`), its parts' placements (one a template, in the template's order) and its label's point.
pub struct Benched {
    pub name: String,
    pub info: Rc<TemplateInfo>,
    pub motions: Option<Value>,
    pub place: [f64; 16],
    pub parts: Vec<usize>,
    pub label: [f64; 3],
}

impl Benched {
    /// Each part's matrix at `seconds` into the bench (`solo`, `hold` as `times`; `open`: every clip at its end), and
    /// the clip whose turn it is (`poseAll`).
    pub fn pose(
        &self,
        seconds: f64,
        solo: Option<&str>,
        hold: Option<f64>,
        open: bool,
    ) -> (Vec<[f64; 16]>, Option<String>) {
        let Some(motion) = &self.info.motion else {
            return (vec![self.place; self.parts.len()], None);
        };
        let shown = shown_clips(&motion.clips, self.motions.as_ref());
        let t = times(&shown, seconds, solo, hold);
        let playing: Vec<Playing> = (shown.iter())
            .filter_map(|c| {
                let time = match open {
                    true => c.clip.duration,
                    false => t.at.iter().find(|(n, _)| n == c.name)?.1,
                };
                let kind = (!open && c.playing.kind == Kind::Growth).then_some("growth");
                Some(Playing {
                    clip: c.clip,
                    time,
                    kind,
                })
            })
            .collect();
        let matrices = (0..self.parts.len())
            .map(|k| {
                let part = motion.parts.get(k).copied().unwrap_or(-1);
                let mut pose = [0f32; 16];
                match part >= 0 && part_pose(&playing, f64::from(part), &mut pose, 0) {
                    true => {
                        let mut m = self.place;
                        client_scene::math::multiply(&pose.map(f64::from), &self.place, &mut m);
                        m
                    }
                    false => self.place,
                }
            })
            .collect();
        (matrices, t.turn)
    }

    /// Its clips' names in the file's order, none when it has no clips.
    fn clip_names(&self) -> Vec<String> {
        self.info.motion.as_ref().map_or(Vec::new(), |m| {
            (shown_clips(&m.clips, self.motions.as_ref()).iter())
                .map(|c| c.name.to_string())
                .collect()
        })
    }
}

/// The running bench (`clips.ts`): the models, the page's clock (s), the clip time held (`t`, Rest, Open; None: they
/// run) and the clip played alone (`clip`, a name's button).
pub struct Bench {
    pub models: Vec<Benched>,
    pub seconds: f64,
    /// When the clock started (ms, `worker::now`; None: at the next frame), as `clips.ts`'s `started`.
    started: Option<f64>,
    pub hold: Option<f64>,
    pub solo: Option<String>,
    pub labels: bool,
    /// The clip names of every model, in the order met (a button each).
    names: Vec<String>,
    /// The parts are to be posed again (a button, the first frame).
    due: bool,
    /// The page's words as last made.
    pub words: Words,
}

impl Bench {
    pub fn new(models: Vec<Benched>, spec: &Spec) -> Bench {
        let mut names: Vec<String> = Vec::new();
        for n in models.iter().flat_map(Benched::clip_names) {
            if !names.contains(&n) {
                names.push(n);
            }
        }
        let mut bench = Bench {
            models,
            seconds: 0.0,
            started: None,
            hold: spec.hold,
            solo: spec.clip.clone(),
            labels: spec.labels,
            names,
            due: true,
            words: Words::default(),
        };
        let turns: Vec<_> = bench.models.iter().map(|m| bench.pose(m).1).collect();
        bench.words = bench.said(&turns);
        bench
    }

    /// Each model's name in front of it (with the clip whose turn it is), and the buttons: Play or Pause, Rest, Open,
    /// a gap, then All clips and one a clip name (the one playing alone on). `turns`: each model's clip whose turn it is.
    pub fn said(&self, turns: &[Option<String>]) -> Words {
        let mut words = Words::default();
        if self.labels {
            for (m, turn) in self.models.iter().zip(turns) {
                let text = match (m.clip_names().is_empty(), turn) {
                    (true, _) => format!("{} (no clips)", m.name),
                    (false, Some(turn)) => format!("{} \u{b7} {turn}", m.name),
                    (false, None) => m.name.clone(),
                };
                words.labels.push(Label {
                    text,
                    at: m.label,
                    kind: LabelKind::Pill,
                });
            }
        }
        let button = |text: &str, on: bool| Some((text.to_string(), on));
        words.buttons = vec![
            button(if self.hold.is_some() { "Play" } else { "Pause" }, false),
            button("Rest", false),
            button("Open", false),
            None,
            button("All clips", self.solo.is_none()),
        ];
        for name in &self.names {
            words
                .buttons
                .push(button(name, self.solo.as_deref() == Some(name)));
        }
        words
    }

    fn pose(&self, m: &Benched) -> (Vec<[f64; 16]>, Option<String>) {
        m.pose(self.seconds, self.solo.as_deref(), self.hold, false)
    }

    /// Button `n` of `Words::buttons` pressed (`clips.ts`'s handlers): the toggle plays from the start or holds at
    /// rest, Rest holds at 0, Open at the clips' ends, a clip button plays that clip alone from the start (All clips:
    /// every clip).
    pub fn press(&mut self, n: usize) {
        match n {
            0 if self.hold.is_none() => self.hold = Some(0.0),
            0 => (self.hold, self.started) = (None, None),
            1 => self.hold = Some(0.0),
            2 => self.hold = Some(f64::INFINITY),
            4 => (self.solo, self.started) = (None, None),
            n if n > 4 => {
                let Some(name) = self.names.get(n - 5) else {
                    return;
                };
                (self.solo, self.started) = (Some(name.clone()), None);
            }
            _ => return,
        }
        self.due = true;
    }

    /// A frame at `now` (ms, the page's clock): the parts posed while the clips run (or once after a button).
    /// Whether anything drawn changed.
    pub fn tick(&mut self, lot: &mut Lot, now: f64) -> bool {
        self.seconds = (now - *self.started.get_or_insert(now)) / 1000.0;
        if self.hold.is_some() && !self.due {
            return false;
        }
        self.due = false;
        let mut turns = Vec::new();
        for m in &self.models {
            let (matrices, turn) = self.pose(m);
            for (&placement, matrix) in m.parts.iter().zip(matrices) {
                lot.set_placement(placement, &matrix.map(|x| x as f32));
            }
            turns.push(turn);
        }
        self.words = self.said(&turns);
        true
    }
}

/// A model's box at rest (its outline on the floor, x and z; its height and bottom).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Model {
    pub lo: [f64; 3],
    pub hi: [f64; 3],
}

/// Where each model stands (x, z of its origin), and the rows' widest width and their depth.
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    pub at: Vec<[f64; 2]>,
    pub widest: f64,
    pub depth: f64,
    pub cols: usize,
}

/// Rows of `cols` (as many as fit seven, else about one and a half times as wide as deep), each centred, the first
/// model on the left as the camera sees it; each model's outline's middle on its spot.
pub fn layout(models: &[Model], cols: Option<usize>) -> Layout {
    let n = models.len();
    let cols = cols
        .unwrap_or(if n <= 7 {
            n
        } else {
            ((n as f64 * 1.5).sqrt()).ceil() as usize
        })
        .max(1);
    let size = |m: &Model| [m.hi[0] - m.lo[0], m.hi[2] - m.lo[2]];
    let mut at = vec![[0.0; 2]; n];
    let (mut depth, mut widest) = (0.0f64, 0.0f64);
    for row in 0..n.div_ceil(cols) {
        let line = row * cols..(row * cols + cols).min(n);
        let width = models[line.clone()].iter().map(|m| size(m)[0]).sum::<f64>()
            + GAP * (line.len() as f64 - 1.0);
        let deep = models[line.clone()]
            .iter()
            .map(|m| size(m)[1])
            .fold(f64::NEG_INFINITY, f64::max);
        let mut x = width / 2.0;
        for i in line {
            let m = &models[i];
            let [w, _] = size(m);
            at[i] = [
                x - w / 2.0 - (m.lo[0] + m.hi[0]) / 2.0,
                -depth - deep / 2.0 - (m.lo[2] + m.hi[2]) / 2.0,
            ];
            x -= w + GAP;
        }
        depth += deep + GAP * 2.0;
        widest = widest.max(width);
    }
    depth -= GAP * 2.0;
    for a in &mut at {
        a[1] += depth / 2.0;
    }
    Layout {
        at,
        widest,
        depth,
        cols,
    }
}

/// The camera's target and radius (`clips.ts`): from the front a little above, at most 0.75 m up for things on the
/// floor, the middle of things that all hang higher, or `target`; then, without `radius`, out until `corners` (every
/// part's box as placed, at rest and open) are on screen clear of the buttons along the top (`aspect`: the canvas's).
pub fn frame(
    spec: &Spec,
    models: &[Model],
    layout: &Layout,
    corners: &[[f64; 3]],
    aspect: f64,
    fov: f64,
) -> ([f64; 3], f64) {
    let tallest = models.iter().map(|m| m.hi[1]).fold(1.0, f64::max);
    let top = models
        .iter()
        .map(|m| m.hi[1])
        .fold(f64::NEG_INFINITY, f64::max);
    let lowest = models.iter().map(|m| m.lo[1]).fold(f64::INFINITY, f64::min);
    let mut aim = [
        0.0,
        if lowest > 0.3 {
            (lowest + top) / 2.0
        } else {
            0.75f64.min(tallest / 2.0)
        },
        0.0,
    ];
    match spec.target[..] {
        [y] => aim[1] = y,
        [x, y, z] => aim = [x, y, z],
        _ => {}
    }
    let mut radius = spec
        .radius
        .unwrap_or_else(|| 2.6f64.max(layout.widest * 0.75 + layout.depth * 0.8 + tallest * 0.4));
    if spec.radius.is_none() && !corners.is_empty() {
        let seen = |aim: [f64; 3], radius: f64| {
            corners
                .iter()
                .all(|&p| in_view(p, aim, radius, spec.alpha, spec.beta, aspect, fov))
        };
        if !seen(aim, radius) {
            if spec.target.is_empty() {
                let (lo, hi) = corners
                    .iter()
                    .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), p| {
                        (a.min(p[1]), b.max(p[1]))
                    });
                aim[1] = (lo + hi) / 2.0;
            }
            for _ in 0..80 {
                if seen(aim, radius) {
                    break;
                }
                radius *= 1.04;
            }
        }
    }
    (aim, radius)
}

/// Whether `p` is on screen for an orbit (`lot_view`'s pages' camera: the eye at the target plus `radius` along alpha
/// and beta), its screen x within 0.95 and y from -0.95 to 0.86.
fn in_view(
    p: [f64; 3],
    target: [f64; 3],
    radius: f64,
    alpha: f64,
    beta: f64,
    aspect: f64,
    fov: f64,
) -> bool {
    let eye = [
        target[0] + radius * alpha.cos() * beta.sin(),
        target[1] + radius * beta.cos(),
        target[2] + radius * alpha.sin() * beta.sin(),
    ];
    let sub = |a: [f64; 3], b: [f64; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let cross = |a: [f64; 3], b: [f64; 3]| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let unit = |a: [f64; 3]| {
        let l = dot(a, a).sqrt();
        [a[0] / l, a[1] / l, a[2] / l]
    };
    let forward = unit(sub(target, eye));
    let right = unit(cross(forward, [0.0, 1.0, 0.0]));
    let up = cross(right, forward);
    let d = sub(p, eye);
    let depth = dot(d, forward);
    if depth <= 0.0 {
        return false;
    }
    let t = (fov / 2.0).tan();
    let (qx, qy) = (
        dot(d, right) / (depth * t * aspect),
        dot(d, up) / (depth * t),
    );
    qx.abs() <= 0.95 && (-0.95..=0.86).contains(&qy)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn boxed(w: f64, h: f64, d: f64) -> Model {
        Model {
            lo: [-w / 2.0, 0.0, -d / 2.0],
            hi: [w / 2.0, h, d / 2.0],
        }
    }

    #[test]
    fn the_shot_set_stands_in_one_row_and_fits_the_screen() {
        let spec = Spec::of(&Query::of(
            "http://x/rs/?dev=clips&keys=model.fridge,model.sofa,model.wardrobe,model.shower&t=0.6",
        ))
        .expect("flags");
        assert_eq!(
            (spec.keys.len(), spec.hold, spec.alpha),
            (4, Some(0.6), PI / 2.0)
        );
        let models = [
            boxed(0.8, 1.8, 0.7),
            boxed(2.0, 0.9, 0.9),
            boxed(1.0, 2.0, 0.6),
            boxed(1.0, 2.1, 1.0),
        ];
        let l = layout(&models, spec.cols);
        assert_eq!(l.cols, 4);
        // One row, left to right as seen from the front (+z): x falls along it, all at z 0, 0.6 m apart.
        assert!(l.at.windows(2).all(|w| w[0][0] > w[1][0]));
        assert!(l.at.iter().all(|a| a[1].abs() < 1e-9));
        assert!((l.widest - (4.8 + 3.0 * GAP)).abs() < 1e-9);
        let corners: Vec<[f64; 3]> = models
            .iter()
            .zip(&l.at)
            .flat_map(|(m, a)| {
                (0..8).map(move |k| {
                    [
                        a[0] + if k & 1 == 0 { m.lo[0] } else { m.hi[0] },
                        if k & 2 == 0 { m.lo[1] } else { m.hi[1] },
                        a[1] + if k & 4 == 0 { m.lo[2] } else { m.hi[2] },
                    ]
                })
            })
            .collect();
        let (aim, radius) = frame(&spec, &models, &l, &corners, 16.0 / 9.0, 0.8);
        assert!(corners.iter().all(|&p| in_view(
            p,
            aim,
            radius,
            spec.alpha,
            spec.beta,
            16.0 / 9.0,
            0.8
        )));
        assert!(radius >= 2.6);
    }

    #[test]
    fn the_buttons_hold_play_and_pick_a_clip_as_the_ts_page() {
        let spec = Spec::of(&Query::of("http://x/rs/?dev=clips&t=0.6")).expect("flags");
        let mut b = Bench::new(Vec::new(), &spec);
        b.names = vec!["open".into(), "spin".into()];
        let on = |b: &Bench| {
            (b.said(&[]).buttons.iter())
                .map(|x| {
                    x.as_ref().map_or("-".to_string(), |(t, on)| {
                        format!("{t}{}", if *on { "*" } else { "" })
                    })
                })
                .collect::<Vec<_>>()
                .join(" ")
        };
        assert_eq!(on(&b), "Play Rest Open - All clips* open spin");
        b.started = Some(3000.0);
        b.press(0);
        assert_eq!((b.hold, b.started), (None, None));
        assert_eq!(on(&b), "Pause Rest Open - All clips* open spin");
        b.press(6);
        assert_eq!(b.solo.as_deref(), Some("spin"));
        assert_eq!(on(&b), "Pause Rest Open - All clips open spin*");
        b.press(2);
        assert_eq!(b.hold, Some(f64::INFINITY));
        b.press(0);
        assert_eq!(b.hold, None);
        b.press(0);
        assert_eq!(b.hold, Some(0.0));
        b.press(4);
        assert_eq!(b.solo, None);
        b.press(3);
        b.press(99);
        assert_eq!((b.hold, b.solo.as_deref()), (Some(0.0), None));
    }

    #[test]
    fn many_models_take_rows_about_half_again_as_wide_as_deep() {
        let models = vec![boxed(1.0, 1.0, 1.0); 12];
        let l = layout(&models, None);
        assert_eq!(l.cols, 5);
        assert!((l.depth - (3.0 + 4.0 * GAP)).abs() < 1e-9);
    }
}
