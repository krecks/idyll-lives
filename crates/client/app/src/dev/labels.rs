//! The dev pages' text over the scene (the TS pages' `#labels` spans and the clips page's `#controls`): a name under
//! each thing or resident, standing on its point (`translate(-50%, 0)`), the clips page's row of buttons (pressed:
//! `take_pressed`) and the pose bench's red line of problems. Laid out
//! by the interface kit over the page's picture (pass 14), each label placed again only when the camera moved it.
//! (The TS's labels are `12px system-ui`: the browser's, `Style::system`.)

use client_render::device::{Gpu, wgpu};
use client_render::frame::Frame;
use client_render::post::{Post, Top};
use client_ui::kit::{Build, Canvas, El, Ui};
use client_ui::layout::taffy::{AlignItems, JustifyContent};
use client_ui::paint::{Color, GLASS_BLUR, Painter, rgb};
use client_ui::text::Style;

/// How a label looks: the pages' dark tag (`#0008`, white, `padding: 1px 5px`, radius 4) or the clips page's light
/// pill (`rgba(255,255,255,.85)`, weight 600, `padding: 2px 8px`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Tag,
    Pill,
}

/// A label: its words and the world point (m) its top middle stands on.
#[derive(Clone, Debug, PartialEq)]
pub struct Label {
    pub text: String,
    pub at: [f64; 3],
    pub kind: Kind,
}

impl Label {
    pub fn tag(text: impl Into<String>, at: [f64; 3]) -> Label {
        Label {
            text: text.into(),
            at,
            kind: Kind::Tag,
        }
    }
}

/// What a page writes over its scene: labels, the clips page's buttons (their words, whether on; a `None` is the
/// row's 12 px gap), and a line of problems at the top (the pose bench's).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Words {
    pub labels: Vec<Label>,
    pub buttons: Vec<Option<(String, bool)>>,
    pub problems: Option<String>,
}

impl Words {
    pub fn is_empty(&self) -> bool {
        self.labels.is_empty() && self.buttons.is_empty() && self.problems.is_none()
    }
}

/// Where `p` shows on a canvas `w` × `h` (CSS pixels) for the pages' camera (an eye, its target, the vertical field of
/// view; +y up; left-handed as the renderer's). None behind the eye.
pub fn project(
    eye: [f64; 3],
    target: [f64; 3],
    fov: f64,
    p: [f64; 3],
    w: f64,
    h: f64,
) -> Option<[f64; 2]> {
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
    // (The game's left-handed view, `lot::look_at`: right is up × forward.)
    let right = unit(cross([0.0, 1.0, 0.0], forward));
    let up = cross(forward, right);
    let d = sub(p, eye);
    let depth = dot(d, forward);
    if depth <= 1e-6 {
        return None;
    }
    let t = (fov / 2.0).tan();
    let (qx, qy) = (
        dot(d, right) / (depth * t * (w / h)),
        dot(d, up) / (depth * t),
    );
    Some([(qx + 1.0) / 2.0 * w, (1.0 - qy) / 2.0 * h])
}

/// A dev page's camera as the labels need it: where it is, what it looks at, its lens, and the canvas (CSS pixels).
#[derive(Clone, Copy, Debug)]
pub struct Lens {
    pub eye: [f64; 3],
    pub target: [f64; 3],
    pub fov: f64,
    pub size: (f64, f64),
}

impl Lens {
    pub fn project(&self, p: [f64; 3]) -> Option<[f64; 2]> {
        project(self.eye, self.target, self.fov, p, self.size.0, self.size.1)
    }
}

/// The labels' layer: the interface, its painter, the words and where they were last placed.
pub struct Overlay {
    ui: Ui,
    painter: Painter,
    words: Words,
    places: Vec<Option<[f32; 2]>>,
    generation: u64,
    /// The button (its index in `Words::buttons`) pressed since the page last took it.
    pressed: Option<usize>,
}

impl Overlay {
    /// The interface's face from `assets` (`assets/fonts/Inter.ttf`, beside the hashed files) and its painter.
    pub async fn new(gpu: &Gpu, assets: &str) -> Result<Overlay, String> {
        let url = format!("{assets}/fonts/Inter.ttf");
        let font = client_web::fetch::fetch_bytes(&url)
            .await
            .map_err(|e| format!("the labels' font {url}: {e:?}"))?;
        let text = crate::browser_text::text(font).ok_or("the labels' font is not a font")?;
        Ok(Overlay {
            ui: Ui::new(text),
            painter: Painter::new(gpu, false).await,
            words: Words::default(),
            places: Vec::new(),
            generation: 0,
            pressed: None,
        })
    }

    /// The interface, for the pointer's events.
    pub fn ui(&mut self) -> &mut Ui {
        &mut self.ui
    }

    /// The button pressed since the last call (its index in `Words::buttons`).
    pub fn take_pressed(&mut self) -> Option<usize> {
        self.pressed.take()
    }

    /// The page's words (built again when they changed).
    pub fn set(&mut self, words: Words) {
        if words != self.words {
            self.words = words;
            self.generation += 1;
            self.ui.invalidate();
        }
    }

    /// A frame at `now` on `canvas` (CSS pixels): each label placed by `project`. Whether its picture changed.
    pub fn frame(
        &mut self,
        now: f64,
        canvas: Canvas,
        project: impl Fn([f64; 3]) -> Option<[f64; 2]>,
    ) -> bool {
        let places: Vec<_> = (self.words.labels.iter())
            .map(|l| project(l.at).map(|p| [p[0] as f32, p[1] as f32]))
            .collect();
        if places != self.places {
            self.places = places;
            self.generation += 1;
            self.ui.invalidate();
        }
        let Overlay {
            ui,
            words,
            places,
            generation,
            pressed,
            ..
        } = self;
        let out = ui.frame(now, canvas, client_web::worker::now, &mut |b| {
            if let Some(i) = build(b, words, places, *generation) {
                *pressed = Some(i);
            }
        });
        out.changed
    }

    /// The layer for the lot's pass 14 (a picture of `render` pixels).
    pub fn top(&mut self, render: (u32, u32)) -> impl Top + '_ {
        Over {
            overlay: self,
            render,
        }
    }
}

struct Over<'a> {
    overlay: &'a mut Overlay,
    render: (u32, u32),
}

impl Top for Over<'_> {
    fn before(&mut self, frame: &mut Frame, _: &Post) {
        let o = &mut *self.overlay;
        o.painter.fit(frame.gpu, self.render, GLASS_BLUR);
        o.painter.upload(frame, &o.ui.list, &mut o.ui.atlas);
    }

    fn draw(&mut self, pass: &mut wgpu::RenderPass<'_>, canvas: (u32, u32)) -> u32 {
        self.overlay
            .painter
            .quads(pass, &self.overlay.ui.list, canvas)
    }
}

/// The page's labels and buttons, as the TS pages' style sheets have them: the button pressed, if one was.
fn build(
    b: &mut Build,
    words: &Words,
    places: &[Option<[f32; 2]>],
    generation: u64,
) -> Option<usize> {
    const WHITE: Color = rgb(0xffffff, 1.0);
    const INK: Color = rgb(0x000000, 1.0);
    b.memo(
        generation,
        El::new().cover().through().key("dev-labels"),
        |b| {
            for (n, (label, at)) in words.labels.iter().zip(places).enumerate() {
                let Some(at) = at else { continue };
                // (An anchor of no size at the point: the label centred across it, hanging under it.)
                let anchor = El::column()
                    .absolute(Some(at[0]), Some(at[1]), None, None)
                    .size(0.0, 0.0)
                    .align(AlignItems::CENTER)
                    .justify(JustifyContent::FLEX_START)
                    .key(n);
                b.with(anchor, |b| {
                    let (tag, words) = match label.kind {
                        Kind::Tag => (
                            El::row()
                                .fixed()
                                .pad_ltrb(5.0, 1.0, 5.0, 1.0)
                                .bg(rgb(0x000000, 0.533), 4.0),
                            El::text(
                                &label.text,
                                Style {
                                    line: 1.25,
                                    ..Style::new(12.0, 400).system()
                                },
                                WHITE,
                            ),
                        ),
                        Kind::Pill => (
                            El::row()
                                .fixed()
                                .pad_ltrb(8.0, 2.0, 8.0, 2.0)
                                .bg(rgb(0xffffff, 0.85), 999.0),
                            El::text(
                                &label.text,
                                Style {
                                    line: 1.25,
                                    ..Style::new(12.0, 600).system()
                                },
                                INK,
                            ),
                        ),
                    };
                    b.with(tag, |b| {
                        b.add(words);
                    });
                });
            }
        },
    );
    // (Outside the labels' cover, which lets the pointer through: these take it.)
    let mut pressed = None;
    if !words.buttons.is_empty() {
        // (`#controls`: 12 px in from the left, top and right, wrapping, 6 px apart.)
        let row = El::row()
            .absolute(Some(12.0), Some(12.0), Some(12.0), None)
            .wrap()
            .gap(6.0)
            .key("dev-buttons");
        b.with(row, |b| {
            for (n, button) in words.buttons.iter().enumerate() {
                let Some((text, on)) = button else {
                    b.add(El::new().size(12.0, 1.0));
                    continue;
                };
                let (bg, ink) = match on {
                    true => (rgb(0x2f3236, 1.0), WHITE),
                    false => (rgb(0xffffff, 0.9), INK),
                };
                let r = b.with(
                    El::row()
                        .fixed()
                        .pad_ltrb(12.0, 5.0, 12.0, 5.0)
                        .bg(bg, 999.0)
                        .clickable()
                        .key(n),
                    |b| {
                        b.add(El::text(
                            text,
                            Style {
                                line: 1.25,
                                ..Style::new(12.0, 600).system()
                            },
                            ink,
                        ));
                    },
                );
                if r.clicked {
                    pressed = Some(n);
                }
            }
        });
    }
    if let Some(problems) = &words.problems {
        // (`debug/poses.ts`: a label at 50 %, 8 px down, `#a00d`, 14 px.)
        let anchor = El::column()
            .absolute(Some(0.0), Some(8.0), Some(0.0), None)
            .align(AlignItems::CENTER)
            .through()
            .key("dev-problems");
        b.with(anchor, |b| {
            b.with(
                El::row()
                    .fixed()
                    .pad_ltrb(5.0, 1.0, 5.0, 1.0)
                    .bg(rgb(0xaa0000, 0.867), 4.0),
                |b| {
                    b.add(El::text(
                        problems,
                        Style {
                            line: 1.25,
                            ..Style::new(14.0, 400).system()
                        },
                        WHITE,
                    ));
                },
            );
        });
    }
    pressed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_target_shows_in_the_middle_and_right_is_right() {
        let (eye, target) = ([0.0, 0.0, 5.0], [0.0; 3]);
        let mid = project(eye, target, 0.8, target, 1600.0, 900.0).expect("in front");
        assert!((mid[0] - 800.0).abs() < 1e-9 && (mid[1] - 450.0).abs() < 1e-9);
        // Looking down -z (left-handed), +x is on the left of the picture and +y above the middle.
        let p = project(eye, target, 0.8, [1.0, 1.0, 0.0], 1600.0, 900.0).expect("in front");
        let t = 0.4f64.tan() * 5.0;
        assert!((p[0] - (800.0 - 800.0 / (t * 16.0 / 9.0))).abs() < 1e-6);
        assert!((p[1] - (450.0 - 450.0 / t)).abs() < 1e-6);
        assert!(project(eye, target, 0.8, [0.0, 0.0, 6.0], 1600.0, 900.0).is_none());
    }
}
