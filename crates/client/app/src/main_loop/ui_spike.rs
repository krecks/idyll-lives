//! `?probe=ui` in a bench build: the interface spike (RUST-PLAN.md U-01, GATE-2). A stand-in for the screens that
//! are not there yet, built on `client-ui`: a glass panel with text samples at the theme's small sizes and weights,
//! a button, a text field and a range (each mirrored for the browser by `client-shell`'s `mirror.rs`), and the F3
//! overlay with the renderer's numbers. The frame is pass 14 over a stand-in picture (`client_ui::paint`).
//! `tools/bench/rs-ui.mjs` drives it and reads what it knows as JSON in the page's title.
//!
//! `&load=N` adds N more glass panels of text (a busy HUD's worth of quads) for the pass-14 measure; `&plain=1`
//! makes the first panel plain white (the text samples beside the browser's), `&plain=2` every panel; `&bare=1`
//! draws nothing of the interface and `&compose=copy` copies the picture instead of composing it (pass 14's
//! floors). Keys: F3 the overlay; I runs 120 interface-only frames (a label changes each frame), S 120 scene frames.

use super::Size as Canvas;
use client_render::device::Gpu;
use client_render::frame::{Frame, Renderer};
use client_ui::a11y::{Mirror, Op, Role};
use client_ui::layout::taffy::NodeId;
use client_ui::layout::taffy::prelude::*;
use client_ui::layout::{Access, Element, Label, Look, Tree};
use client_ui::paint::{self, Atlas, Color, GLASS_BLUR, List, Painter, rgb};
use client_ui::text::{self, Text};
use client_web::events::{Input, PointerKind};
use client_web::worker::{self, Link, ToShell};
use js_sys::Array;
use serde_json::json;
use wasm_bindgen::prelude::*;

/// The theme's colours the spike uses.
const INK: Color = rgb(0x1c2430, 1.0);
const MUTED: Color = rgb(0x4a5568, 1.0);
const ACCENT: Color = rgb(0x5b7cfa, 1.0);
const ACCENT_HOVER: Color = rgb(0x4a6cf0, 1.0);
const ACCENT_PRESSED: Color = rgb(0x3a59d6, 1.0);
const WHITE: Color = [1.0; 4];
const FIELD: Color = [1.0, 1.0, 1.0, 0.9];
const LINE: Color = rgb(0x1c2430, 0.18);

/// The mirror's ids of the spike's widgets.
const COUNT: u32 = 1;
const FIELD_ID: u32 = 2;
const RANGE_ID: u32 = 3;
const STATUS_ID: u32 = 4;
const PANEL_ID: u32 = 5;

/// The text samples: the sizes at weight 500, then the weights that are no named cut.
const SAMPLE: &str = "Hamburgefonstiv 0123456789 Żółć Жд Ωλ";
const SAMPLES: [(f32, u16); 8] = [
    (11.0, 500),
    (11.5, 500),
    (12.0, 500),
    (12.5, 500),
    (13.0, 500),
    (12.0, 550),
    (12.0, 650),
    (12.0, 750),
];

/// The panel's content width, the range's thumb, and the frames a run lasts.
const WIDE: f32 = 352.0;
const THUMB: f32 = 16.0;
const RUN: u32 = 120;
/// The overlay's text is at most this old (ms) on a drawn frame.
const OVERLAY_MS: f64 = 250.0;

pub fn asked(url: &str) -> bool {
    url.split_once('?')
        .is_some_and(|(_, q)| q.split(['&', '#']).any(|p| p == "probe=ui"))
}

/// The number after `name=` in the URL (0 without one).
fn asked_number(url: &str, name: &str) -> u32 {
    url.split_once('?')
        .and_then(|(_, q)| {
            q.split(['&', '#'])
                .find_map(|p| p.strip_prefix(name)?.strip_prefix('='))
        })
        .and_then(|n| n.parse().ok())
        .unwrap_or(0)
}

fn label(words: &str, size: f32, weight: u16, color: Color) -> Element {
    Element {
        label: Some(Label::new(words, text::Style::new(size, weight), color)),
        ..Default::default()
    }
}

fn access(id: u32, role: Role, name: &str, value: &str) -> Option<Access> {
    Some(Access {
        id,
        role,
        name: name.into(),
        value: value.into(),
    })
}

fn fill(color: Color, radius: f32) -> Look {
    Look::Fill {
        color,
        radius,
        border: 0.0,
        border_color: [0.0; 4],
    }
}

fn column(gap: f32, pad: f32, width: Dimension) -> Style {
    Style {
        flex_direction: FlexDirection::Column,
        gap: Size::length(gap),
        padding: Rect::length(pad),
        size: Size {
            width,
            height: auto(),
        },
        flex_shrink: 0.0,
        ..Default::default()
    }
}

/// The spike's interface and its state.
pub struct Ui {
    text: Text,
    tree: Tree,
    list: List,
    atlas: Atlas,
    painter: Painter,
    mirror: Mirror,
    button: NodeId,
    status: NodeId,
    field: NodeId,
    range: NodeId,
    range_fill: NodeId,
    range_thumb: NodeId,
    range_value: NodeId,
    overlay: NodeId,
    overlay_lines: Vec<NodeId>,
    ticker: NodeId,
    samples: Vec<NodeId>,
    count: u32,
    name: String,
    volume: f64,
    hover: Option<NodeId>,
    pressed: Option<NodeId>,
    live: bool,
    composing: bool,
    overlay_on: bool,
    /// When the overlay's text was last made, and at how many drawn frames.
    overlay_at: f64,
    overlay_frames: u64,
    /// The tree changed: lay out and paint again.
    dirty: bool,
    /// The title's report is due.
    report: bool,
    /// The canvas the tree was last laid out for (CSS pixels and the ratio).
    laid: (f64, f64, f64),
    /// `&bare=1`: nothing is drawn of the interface (pass 14's floor: the picture alone).
    bare: bool,
    /// Frames left of a run: interface-only, scene.
    run: (u32, u32),
    ticks: u32,
    /// The interface's own work in a run (ms): frames with work, layout, paint, mirror.
    work: [f64; 4],
    /// The last frame's work (ms): layout, paint, mirror.
    last: [f64; 3],
}

impl Ui {
    /// The face fetched from `font_url`, the painter's pipelines made, the tree built; the shell told the face.
    pub async fn new(gpu: &Gpu, link: &Link, url: &str, font_url: &str) -> Result<Ui, String> {
        let font = client_web::fetch::fetch_bytes(font_url)
            .await
            .map_err(|e| format!("the interface's font {font_url}: {e:?}"))?;
        let text = Text::new(font).ok_or("the interface's font is not a font")?;
        // (`&compose=copy`: pass 14 copies the picture instead of composing it, for the measure.)
        let painter = Painter::new(gpu, url.contains("compose=copy")).await;
        link.to_shell(&ToShell::Aria(Array::of1(&Array::of3(
            &2.into(),
            &font_url.into(),
            &text.family().into(),
        ))));

        // (`&plain=1`: plain white under the text samples, to compare them with the browser's; 2: no glass at all.)
        let plain = asked_number(url, "plain");
        let glass = if plain == 2 {
            fill(WHITE, 14.0)
        } else {
            Look::Glass { radius: 14.0 }
        };
        let mut tree = Tree::new(Style {
            padding: Rect::length(16.0),
            gap: Size::length(16.0),
            align_items: AlignItems::START,
            flex_wrap: FlexWrap::Wrap,
            align_content: AlignContent::START,
            ..Default::default()
        });
        let root = tree.root();
        let panel = tree.add(
            root,
            column(8.0, 14.0, length(WIDE + 28.0)),
            Element {
                look: if plain >= 1 { fill(WHITE, 14.0) } else { glass },
                access: access(PANEL_ID, Role::Group, "Interface spike", ""),
                ..Default::default()
            },
        );
        tree.add(
            panel,
            Style::default(),
            label("Interface spike", 13.0, 650, INK),
        );
        let samples = SAMPLES
            .iter()
            .map(|&(size, weight)| {
                tree.add(panel, Style::default(), label(SAMPLE, size, weight, INK))
            })
            .collect();

        let row = Style {
            gap: Size::length(10.0),
            align_items: AlignItems::CENTER,
            ..Default::default()
        };
        let counted = tree.add(panel, row.clone(), Element::default());
        let button = tree.add(
            counted,
            Style {
                padding: Rect {
                    left: length(12.0),
                    right: length(12.0),
                    top: length(6.0),
                    bottom: length(6.0),
                },
                ..Default::default()
            },
            Element {
                look: fill(ACCENT, 10.0),
                label: Some(Label::new("Count", text::Style::new(12.0, 600), WHITE)),
                access: access(COUNT, Role::Button, "Count", ""),
            },
        );
        let status = tree.add(
            counted,
            Style::default(),
            Element {
                access: access(STATUS_ID, Role::Status, "Pressed 0 times", ""),
                ..label("Pressed 0 times", 12.0, 500, MUTED)
            },
        );

        let field_style = text::Style::new(12.5, 500);
        let field = tree.add(
            panel,
            Style {
                size: Size {
                    width: percent(1.0),
                    height: length(30.0),
                },
                padding: Rect {
                    left: length(10.0),
                    right: length(10.0),
                    // (Where the browser centres a 12.5 px line in a 30 px field: its baseline 20 px down.)
                    top: length(7.0),
                    bottom: length(0.0),
                },
                ..Default::default()
            },
            Element {
                look: Look::Fill {
                    color: FIELD,
                    radius: 10.0,
                    border: 1.0,
                    border_color: LINE,
                },
                label: Some(Label::new("", field_style, INK)),
                access: access(
                    FIELD_ID,
                    Role::TextField {
                        size: field_style.size,
                        weight: field_style.weight,
                        color: 0x1c2430,
                        pad: 10.0,
                        live: false,
                    },
                    "Street name",
                    "",
                ),
            },
        );

        let ranged = tree.add(panel, row, Element::default());
        let range = tree.add(
            ranged,
            Style {
                size: Size {
                    width: length(WIDE - 40.0),
                    height: length(THUMB),
                },
                ..Default::default()
            },
            Element {
                access: access(
                    RANGE_ID,
                    Role::Range {
                        min: 0.0,
                        max: 100.0,
                        step: 1.0,
                    },
                    "Volume",
                    "40",
                ),
                ..Default::default()
            },
        );
        let bar = |left: f32, width: Dimension, top: f32, height: f32| Style {
            position: Position::Absolute,
            inset: Rect {
                left: length(left),
                top: length(top),
                right: auto(),
                bottom: auto(),
            },
            size: Size {
                width,
                height: length(height),
            },
            ..Default::default()
        };
        tree.add(
            range,
            bar(0.0, length(WIDE - 40.0), 5.0, 6.0),
            Element {
                look: fill(LINE, 3.0),
                ..Default::default()
            },
        );
        let range_fill = tree.add(
            range,
            bar(0.0, length(0.0), 5.0, 6.0),
            Element {
                look: fill(ACCENT, 3.0),
                ..Default::default()
            },
        );
        let range_thumb = tree.add(
            range,
            bar(0.0, length(THUMB), 0.0, THUMB),
            Element {
                look: Look::Fill {
                    color: WHITE,
                    radius: THUMB / 2.0,
                    border: 1.0,
                    border_color: LINE,
                },
                ..Default::default()
            },
        );
        let range_value = tree.add(
            ranged,
            Style::default(),
            Element {
                label: Some(Label::new("40", text::Style::new(12.0, 600).tabular(), INK)),
                ..Default::default()
            },
        );
        let ticker = tree.add(panel, Style::default(), label("tick 0", 11.0, 500, MUTED));

        // The F3 overlay: hidden until asked for.
        let overlay = tree.add(
            root,
            Style {
                display: Display::None,
                ..column(2.0, 12.0, auto())
            },
            Element {
                look: glass,
                ..Default::default()
            },
        );
        let overlay_lines = (0..5)
            .map(|_| {
                let mut line = label("", 11.5, 500, INK);
                if let Some(l) = &mut line.label {
                    l.style = l.style.tabular();
                }
                tree.add(overlay, Style::default(), line)
            })
            .collect();

        // The load: panels of text, a busy HUD's worth.
        for p in 0..asked_number(url, "load") {
            let glass = tree.add(
                root,
                column(3.0, 12.0, length(300.0)),
                Element {
                    look: glass,
                    ..Default::default()
                },
            );
            tree.add(
                glass,
                Style::default(),
                label(&format!("Household {}", p + 1), 13.0, 650, INK),
            );
            for line in 0..10 {
                let words = format!(
                    "Resident {} · {:02}:{:02} · §{},{:03} · mood {}",
                    line + 1,
                    (7 + line + p) % 24,
                    (p * 7 + line * 13) % 60,
                    1 + (p + line) % 9,
                    (p * 131 + line * 97) % 1000,
                    ["fine", "happy", "tired", "hungry"][((p + line) % 4) as usize]
                );
                tree.add(glass, Style::default(), label(&words, 12.0, 500, INK));
            }
        }

        let mut ui = Ui {
            text,
            tree,
            list: List::default(),
            atlas: Atlas::default(),
            painter,
            mirror: Mirror::default(),
            button,
            status,
            field,
            range,
            range_fill,
            range_thumb,
            range_value,
            overlay,
            overlay_lines,
            ticker,
            samples,
            count: 0,
            name: String::new(),
            volume: 40.0,
            hover: None,
            pressed: None,
            live: false,
            composing: false,
            overlay_on: false,
            overlay_at: f64::NEG_INFINITY,
            overlay_frames: 0,
            dirty: true,
            report: true,
            laid: (0.0, 0.0, 0.0),
            bare: asked_number(url, "bare") == 1,
            run: (0, 0),
            ticks: 0,
            work: [0.0; 4],
            last: [0.0; 3],
        };
        ui.set_volume(40.0);
        Ok(ui)
    }

    fn set_volume(&mut self, volume: f64) {
        self.volume = volume.clamp(0.0, 100.0).round();
        let track = WIDE - 40.0;
        let left = (self.volume / 100.0) as f32 * (track - THUMB);
        let mut style = self.tree.style(self.range_thumb);
        style.inset.left = length(left);
        self.tree.set_style(self.range_thumb, style);
        let mut style = self.tree.style(self.range_fill);
        style.size.width = length(left + THUMB / 2.0);
        self.tree.set_style(self.range_fill, style);
        let value = format!("{}", self.volume);
        self.tree.set_text(self.range_value, &value);
        if let Some(access) = &mut self.tree.element_mut(self.range).access {
            access.value = value;
        }
        self.dirty = true;
    }

    /// The range's value under a pointer at `x` (CSS pixels).
    fn drag(&mut self, x: f64) {
        let Some([left, _, width, _]) = self.tree.rect(self.range) else {
            return;
        };
        let along = (x as f32 - left - THUMB / 2.0) / (width - THUMB);
        self.set_volume(f64::from(along) * 100.0);
    }

    fn counted(&mut self) {
        self.count += 1;
        let words = format!("Pressed {} times", self.count);
        self.tree.set_text(self.status, &words);
        if let Some(access) = &mut self.tree.element_mut(self.status).access {
            access.name = words;
        }
        self.dirty = true;
    }

    /// The button's colour for the pointer over it or down on it.
    fn button_look(&mut self) {
        let color = if self.pressed == Some(self.button) {
            ACCENT_PRESSED
        } else if self.hover == Some(self.button) {
            ACCENT_HOVER
        } else {
            ACCENT
        };
        let look = fill(color, 10.0);
        if self.tree.element(self.button).look != look {
            self.tree.element_mut(self.button).look = look;
            self.dirty = true;
        }
    }

    /// An input event from the shell.
    pub fn event(&mut self, event: &Input, renderer: &mut Renderer) {
        match event {
            Input::Pointer {
                kind, x, y, button, ..
            } => {
                let hit = self.tree.hit(*x as f32, *y as f32);
                match kind {
                    PointerKind::Down if *button == 0 => {
                        self.pressed = hit;
                        if hit == Some(self.range) {
                            self.drag(*x);
                        }
                    }
                    PointerKind::Move if self.pressed == Some(self.range) => self.drag(*x),
                    PointerKind::Up if *button == 0 => {
                        if self.pressed == Some(self.button) && hit == Some(self.button) {
                            self.counted();
                        }
                        self.pressed = None;
                    }
                    PointerKind::Cancel => self.pressed = None,
                    _ => {}
                }
                self.hover = hit;
                self.button_look();
            }
            Input::Key {
                down: true,
                repeat: false,
                code,
                editable: false,
                ..
            } => match code.as_str() {
                "F3" => {
                    self.overlay_on = !self.overlay_on;
                    let mut style = self.tree.style(self.overlay);
                    style.display = if self.overlay_on {
                        Display::Flex
                    } else {
                        Display::None
                    };
                    self.tree.set_style(self.overlay, style);
                    self.overlay_at = f64::NEG_INFINITY;
                    self.dirty = true;
                }
                "KeyI" => {
                    self.run = (RUN, 0);
                    self.work = [0.0; 4];
                }
                "KeyS" => {
                    self.run = (0, RUN);
                    self.work = [0.0; 4];
                    renderer.gate.scene_changed();
                }
                _ => {}
            },
            Input::Focus(false) => self.pressed = None,
            _ => {}
        }
        self.report = true;
    }

    /// What happened on a mirror element: `[kind, id, value]` as the shell's `mirror.rs` numbers them.
    pub fn hear(&mut self, event: &Array, link: &Link) {
        let (kind, id) = (
            event.get(0).as_f64().unwrap_or(-1.0) as i32,
            event.get(1).as_f64().unwrap_or(0.0) as u32,
        );
        let value = event.get(2);
        match (kind, id) {
            // A keyboard or assistive click.
            (0, COUNT) => self.counted(),
            // A form element's value: the element holds it already.
            (1, FIELD_ID) => {
                self.name = value.as_string().unwrap_or_default();
                self.mirror.heard(FIELD_ID, &self.name);
                self.tree.set_text(self.field, &self.name);
                if let Some(access) = &mut self.tree.element_mut(self.field).access {
                    access.value.clone_from(&self.name);
                }
                self.dirty = true;
            }
            (1, RANGE_ID) => {
                let told = value.as_string().unwrap_or_default();
                self.mirror.heard(RANGE_ID, &told);
                self.set_volume(told.parse().unwrap_or(self.volume));
            }
            // The text field took or lost the focus: it shows its text itself while it has it.
            (2, FIELD_ID) => {
                self.live = value.as_bool() == Some(true);
                let element = self.tree.element_mut(self.field);
                if let Some(label) = &mut element.label {
                    label.hidden = self.live;
                }
                if let Some(Access {
                    role: Role::TextField { live, .. },
                    ..
                }) = &mut element.access
                {
                    *live = self.live;
                }
                link.to_shell(&ToShell::Rules {
                    keys: super::GAME_KEYS.map(String::from).to_vec(),
                    text_focused: self.live,
                });
                self.dirty = true;
            }
            (3, FIELD_ID) => self.composing = value.as_bool() == Some(true),
            _ => {}
        }
        self.report = true;
    }

    /// The interface's frame at `now`: the overlay's numbers, layout and paint when something changed, the
    /// mirror's changes told. Whether another frame is wanted without waiting for a message.
    pub fn frame(&mut self, now: f64, size: &Canvas, renderer: &mut Renderer, link: &Link) -> bool {
        let mut more = false;
        if self.run.0 > 0 {
            // An interface-only frame a refresh: one label changes.
            self.run.0 -= 1;
            self.ticks += 1;
            self.tree
                .set_text(self.ticker, &format!("tick {}", self.ticks));
            self.dirty = true;
            more = true;
        }
        if self.run.1 > 0 {
            self.run.1 -= 1;
            renderer.gate.scene_changed();
            more = true;
        }
        let frames = renderer.stats.frames;
        if self.overlay_on && frames != self.overlay_frames && now - self.overlay_at >= OVERLAY_MS {
            self.overlay_at = now;
            self.overlay_frames = frames;
            for (node, words) in self
                .overlay_lines
                .clone()
                .into_iter()
                .zip(self.overlay_text(renderer))
            {
                self.dirty |= self.tree.set_text(node, &words);
            }
        }
        let canvas = (size.width, size.height, size.pixel_ratio);
        let mut work = [0.0; 3];
        if (self.dirty || canvas != self.laid) && size.width > 0.0 {
            self.dirty = false;
            self.laid = canvas;
            let start = worker::now();
            self.tree
                .layout(&mut self.text, size.width as f32, size.height as f32);
            let laid = worker::now();
            paint::draw(
                &mut self.list,
                &self.tree,
                &mut self.text,
                &mut self.atlas,
                size.pixel_ratio as f32,
            );
            if self.bare {
                self.list.clear();
            }
            work = [laid - start, worker::now() - laid, 0.0];
            renderer.gate.interface_changed();
        }
        let start = worker::now();
        let (ops, waiting) = self.mirror.diff(now, &self.tree.nodes());
        if !ops.is_empty() {
            link.to_shell(&ToShell::Aria(encode(&ops)));
        }
        work[2] = worker::now() - start;
        if work[0] > 0.0 || !ops.is_empty() {
            self.last = work;
            self.work[0] += 1.0;
            for (sum, ms) in self.work[1..].iter_mut().zip(work) {
                *sum += ms;
            }
        }
        // (The mirror's slower nodes wait for their tick: asked again until they are told.)
        more | waiting
    }

    /// The F3 overlay's lines from the renderer's numbers.
    fn overlay_text(&self, renderer: &Renderer) -> Vec<String> {
        let s = renderer.stats();
        let gpu = match s.gpu_ms {
            Some(ms) if renderer.timing.coarse() => format!("GPU {ms:.1} ms (coarse)"),
            Some(ms) => format!("GPU {ms:.2} ms"),
            None => "GPU —".into(),
        };
        let passes: Vec<String> = renderer
            .timing
            .passes()
            .iter()
            .map(|(name, ms)| format!("{name} {ms:.2}"))
            .collect();
        vec![
            format!(
                "{:.0} fps · frame {:.1} ms · CPU {:.2} ms",
                s.fps, s.frame_ms, s.cpu_ms
            ),
            format!("{gpu} · {}", passes.join(" · ")),
            format!(
                "{}×{} at {:.0} % · {} · {} · {:.0} Hz",
                s.render_width,
                s.render_height,
                s.render_scale * 100.0,
                s.backend,
                s.preset,
                s.refresh_hz
            ),
            format!(
                "draws {} · passes {} · writes {} · held {}",
                renderer.stats.last.draws,
                renderer.stats.last.passes,
                renderer.stats.last.writes,
                renderer.stats.held
            ),
            format!(
                "interface {} quads · layout {:.2} ms · paint {:.2} ms · {} glyphs kept",
                self.list.len(),
                self.last[0],
                self.last[1],
                self.atlas.rasterised
            ),
        ]
    }

    /// The frame's passes: on a scene frame the stand-in picture and its glass copy, then pass 14.
    pub fn draw(&mut self, frame: &mut Frame, render: (u32, u32), pixel_ratio: f64) {
        self.painter
            .backdrop(frame, render, GLASS_BLUR * pixel_ratio as f32);
        self.painter.present(frame, &self.list, &mut self.atlas);
    }

    /// What the spike knows, as JSON in the page's title, when something happened since the last report.
    pub fn report(&mut self, link: &Link, renderer: &Renderer, size: &Canvas, drawn: bool) {
        if !(self.report || drawn) {
            return;
        }
        self.report = false;
        let rect = |node: NodeId| self.tree.rect(node).map(|r| r.to_vec());
        let s = renderer.stats();
        let samples: Vec<_> = self
            .samples
            .iter()
            .zip(SAMPLES)
            .map(|(node, (size, weight))| json!({ "text": SAMPLE, "size": size, "weight": weight, "rect": rect(*node) }))
            .collect();
        let (render_width, render_height, _) = renderer.render_size();
        let frames = self.work[0].max(1.0);
        let report = json!({
            "ui": true,
            "count": self.count, "name": self.name, "volume": self.volume, "live": self.live,
            "composing": self.composing, "overlay": self.overlay_on,
            "overlayText": self.overlay_lines.iter().filter_map(|n| self.tree.element(*n).label.as_ref())
                .map(|l| l.text.clone()).collect::<Vec<_>>(),
            "run": [self.run.0, self.run.1],
            "frames": renderer.stats.frames, "submits": renderer.stats.submits, "held": renderer.stats.held,
            "quads": self.list.len(), "glyphs": self.atlas.rasterised, "shapings": self.text.shapings,
            "uploads": self.painter.uploads, "bytes": self.painter.bytes(),
            "workMs": { "frames": self.work[0], "layout": self.work[1] / frames, "paint": self.work[2] / frames,
                "mirror": self.work[3] / frames, "last": self.last },
            "cpuMs": s.cpu_ms, "frameMs": s.frame_ms, "gpuMs": s.gpu_ms,
            "passes": renderer.timing.passes().iter().map(|(n, ms)| json!([n, ms])).collect::<Vec<_>>(),
            "coarse": renderer.timing.coarse(),
            "timing": format!("{:?}", renderer.timing.mode),
            "last": { "draws": renderer.stats.last.draws, "passes": renderer.stats.last.passes,
                "writes": renderer.stats.last.writes },
            "canvas": renderer.gpu.size(), "render": [render_width, render_height], "ratio": size.pixel_ratio,
            "samples": samples,
            "rects": { "button": rect(self.button), "field": rect(self.field), "range": rect(self.range),
                "overlay": rect(self.overlay), "status": rect(self.status) },
        });
        link.to_shell(&ToShell::Title(report.to_string()));
    }
}

/// The mirror's ops as the shell's `mirror.rs` reads them.
fn encode(ops: &[Op]) -> Array {
    ops.iter()
        .map(|op| match op {
            Op::Remove(id) => Array::of2(&1.into(), &(*id).into()),
            Op::Set { node, value } => {
                let (role, extra): (u32, [JsValue; 5]) = match node.role {
                    Role::Button => (0, Default::default()),
                    Role::TextField {
                        size,
                        weight,
                        color,
                        pad,
                        live,
                    } => (
                        1,
                        [
                            size.into(),
                            weight.into(),
                            color.into(),
                            pad.into(),
                            live.into(),
                        ],
                    ),
                    Role::Range { min, max, step } => (
                        2,
                        [
                            min.into(),
                            max.into(),
                            step.into(),
                            JsValue::NULL,
                            JsValue::NULL,
                        ],
                    ),
                    Role::Status => (3, Default::default()),
                    Role::Group => (4, Default::default()),
                };
                let set = Array::of5(
                    &0.into(),
                    &node.id.into(),
                    &role.into(),
                    &node.name.as_str().into(),
                    // (Null: the element keeps the value it holds.)
                    &value
                        .then(|| JsValue::from(node.value.as_str()))
                        .unwrap_or(JsValue::NULL),
                );
                for v in node.rect {
                    set.push(&v.into());
                }
                for v in &extra {
                    set.push(v);
                }
                set
            }
        })
        .collect()
}
