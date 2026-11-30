//! The kit page (RUST-PLAN.md U-02), a dev page in bench builds: `?probe=kit` shows every widget of
//! `client_ui::kit` over a stand-in picture, each with its side in the ARIA mirror (`client-shell`'s `mirror.rs`);
//! `tools/bench/rs-kit.mjs` checks role, name and keyboard path of each in the browser. `?probe=ui` shows the first
//! panel alone: U-01's interface spike made of the kit's widgets (text samples at the theme's small sizes and
//! weights, a button, a text field, a range, the F3 overlay), which `tools/bench/rs-ui.mjs` measures (GATE-2's
//! rows). Both say what they know as JSON in the page's title.
//!
//! `&load=N` adds N more glass panels of text (a busy HUD's worth of quads) for the pass-14 measure; `&plain=1`
//! makes the first panel plain white (the text samples beside the browser's), `&plain=2` every panel; `&bare=1`
//! draws nothing of the interface and `&compose=copy` copies the picture instead of composing it (pass 14's
//! floors); `&scale=1.5` sets the interface's scale; `&diag=noglass` draws glass without its blur. Keys: F3 the overlay; I runs 120 interface-only frames (a
//! label changes each frame), S 120 scene frames.
//!
//! Also here, for the screens to come: how the kit meets the shell (`input`, `heard`, `encode`).

use super::Size;
use client_render::device::Gpu;
use client_render::frame::{Frame, Renderer};
use client_ui::a11y::{Heard, Kind, Op};
use client_ui::kit::path::{self, Drawing};
use client_ui::kit::theme::{self, *};
use client_ui::kit::{
    Build, Button, Canvas, El, Field, Id, MenuItem, Pointer, Side, Tone, Ui, id_under,
};
use client_ui::layout::taffy::{AlignContent, AlignItems, JustifyContent};
use client_ui::layout::{Look, Paint};
use client_ui::paint::{Color, GLASS_BLUR, Painter, rgb};
use client_ui::screens::planner::{self, Planner};
use client_ui::text::{self, Text};
use client_web::events::{Input, PointerKind};
use client_web::worker::{self, Link, ToShell};
use js_sys::Array;
use serde_json::json;
use wasm_bindgen::prelude::*;

/// The keys this page keeps from the browser (the game pushes its own set: there Space and Tab are the game's).
const KEYS: [&str; 2] = ["F3", "F8"];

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
/// The samples' ink (GATE-2's: the tool reads it back).
const INK: Color = rgb(0x1c2430, 1.0);
/// The frames a run lasts, and how old the overlay's text is at most (ms) on a drawn frame.
const RUN: u32 = 120;
const OVERLAY_MS: f64 = 250.0;
/// The painter's image of the gallery's drawing.
const MAP: u32 = 1;

pub fn asked(url: &str) -> bool {
    url.split_once('?').is_some_and(|(_, q)| {
        q.split(['&', '#'])
            .any(|p| p == "probe=ui" || p == "probe=kit" || p == "probe=planner")
    })
}

/// The value after `name=` in the URL.
fn asked_value<'a>(url: &'a str, name: &str) -> Option<&'a str> {
    url.split_once('?').and_then(|(_, q)| {
        q.split(['&', '#'])
            .find_map(|p| p.strip_prefix(name)?.strip_prefix('='))
    })
}

fn asked_number(url: &str, name: &str) -> u32 {
    asked_value(url, name)
        .and_then(|n| n.parse().ok())
        .unwrap_or(0)
}

/// An input event from the shell given to the interface. Whether the interface took it (else it is the game's).
pub fn input(ui: &mut Ui, event: &Input) -> bool {
    match event {
        Input::Pointer {
            kind,
            x,
            y,
            button,
            clicks,
            ..
        } => {
            let kind = match kind {
                PointerKind::Down => Pointer::Down,
                // (The canvas is left for a widget's mirror element too, which lies on it: the place says which.)
                PointerKind::Move | PointerKind::Leave => Pointer::Move,
                PointerKind::Up => Pointer::Up,
                PointerKind::Cancel => Pointer::Cancel,
                PointerKind::Click => Pointer::Click(*clicks),
            };
            ui.pointer(kind, *x as f32, *y as f32, *button)
        }
        Input::Wheel {
            x,
            y,
            dy,
            delta_mode,
            ..
        } => ui.wheel(*x as f32, *y as f32, *dy as f32, *delta_mode),
        Input::Key {
            down: true,
            key,
            editable,
            mods,
            ..
        } => {
            // (Shift with an arrow key goes on as "Shift+ArrowUp": a planner block resizes by it.)
            if mods & client_web::events::SHIFT != 0 && key.starts_with("Arrow") {
                ui.key(&format!("Shift+{key}"), *editable)
            } else {
                ui.key(key, *editable)
            }
        }
        Input::Focus(false) => {
            ui.blur();
            false
        }
        _ => false,
    }
}

/// What happened on a mirror element: `[kind, id, value]` as the shell's `mirror.rs` numbers them.
pub fn heard(event: &Array) -> Option<Heard> {
    let id = event.get(1).as_f64()? as u32;
    let value = event.get(2);
    Some(match event.get(0).as_f64()? as u32 {
        0 => Heard::Activate(id),
        1 => Heard::Value(id, value.as_string()?),
        2 => Heard::Focus(id, value.as_bool()?),
        3 => Heard::Composing(id, value.as_bool()?),
        _ => return None,
    })
}

/// The mirror's ops as the shell's `mirror.rs` reads them.
pub fn encode(ops: &[Op]) -> Array {
    ops.iter()
        .map(|op| match op {
            Op::Remove(id) => Array::of2(&1.into(), &(*id).into()),
            Op::Order(parent, ids) => {
                let ids: Array = ids.iter().map(|id| JsValue::from(*id)).collect();
                Array::of3(&3.into(), &(*parent).into(), &ids)
            }
            Op::Focus(id) => Array::of2(&4.into(), &(*id).into()),
            Op::Set { node, value } => {
                let (kind, extra): (u32, [JsValue; 5]) = match node.kind {
                    Kind::Button => (0, Default::default()),
                    Kind::Text {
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
                    Kind::Range { min, max, step } => (
                        2,
                        [
                            min.into(),
                            max.into(),
                            step.into(),
                            JsValue::NULL,
                            JsValue::NULL,
                        ],
                    ),
                    Kind::Box => (3, Default::default()),
                    Kind::Select => (4, Default::default()),
                };
                let set = Array::of5(
                    &0.into(),
                    &node.id.into(),
                    &node.parent.into(),
                    &kind.into(),
                    &node.name.as_str().into(),
                );
                // (Null: the element keeps the value it holds.)
                set.push(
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
                let attrs = Array::new();
                for (name, value) in &node.attrs {
                    attrs.push(&(*name).into());
                    attrs.push(&value.as_str().into());
                }
                set.push(&attrs);
                set
            }
        })
        .collect()
}

/// What the page shows.
#[derive(Default)]
struct State {
    // The spike's panel.
    count: u32,
    name: String,
    volume: f64,
    live: bool,
    ticks: u32,
    overlay: bool,
    overlay_lines: Vec<String>,
    /// `&plain`, `&load`.
    plain: u32,
    load: u32,
    // The gallery (`?probe=kit`).
    gallery: bool,
    clicks: u32,
    walls: bool,
    one_way: bool,
    autosave: bool,
    speed: usize,
    page: usize,
    settings: usize,
    brush: f64,
    sim: String,
    search: String,
    seed: String,
    look: usize,
    dialog: bool,
    save_name: String,
    ask: bool,
    answer: Option<bool>,
    more: bool,
    picked: Option<usize>,
    popup: bool,
    toast_until: f64,
    goals: Vec<&'static str>,
    menu_pick: Option<&'static str>,
    submitted: u32,
    icons: Vec<(String, u32)>,
    /// The widgets the report says the places of.
    ids: [Id; 6],
    /// `?probe=planner`: the planner over a sample household (U-05).
    planner: Option<PlannerPage>,
}

impl PlannerPage {
    /// What the sim would do with a command, for the ones that change what the screen shows.
    fn apply(&mut self, cmd: &planner::Cmd) {
        use planner::Cmd;
        let as_routine = |r: &client_base::protocol_ui::RoutineIn, id: f64| client_base::protocol_ui::Routine {
            id: r.id.unwrap_or(id),
            activity: r.activity.clone(),
            skill: r.skill.clone(),
            days: r.days,
            start: r.start,
            minutes: r.minutes,
        };
        match cmd {
            Cmd::SetRoutines(whose, list) => {
                let mut next = 1000.0 + self.cmds.len() as f64;
                let made: Vec<_> = list
                    .iter()
                    .map(|r| {
                        next += 1.0;
                        as_routine(r, next)
                    })
                    .collect();
                match whose.and_then(|id| self.sims.iter_mut().find(|s| s.id == id)) {
                    Some(s) => {
                        if let Some(plan) = &mut s.plan {
                            plan.routines = made;
                        }
                    }
                    None => self.household = made,
                }
            }
            Cmd::SkipHousehold { sim, routine, skip } => {
                if let Some(plan) = self
                    .sims
                    .iter_mut()
                    .find(|s| s.id == *sim)
                    .and_then(|s| s.plan.as_mut())
                {
                    plan.skip_household.retain(|r| r != routine);
                    if *skip {
                        plan.skip_household.push(*routine);
                    }
                }
            }
            Cmd::MoveGoal(sim, from, to) => {
                if let Some(plan) = self
                    .sims
                    .iter_mut()
                    .find(|s| s.id == *sim)
                    .and_then(|s| s.plan.as_mut())
                    && *from < plan.goals.len()
                {
                    let goal = plan.goals.remove(*from);
                    plan.goals.insert((*to).min(plan.goals.len()), goal);
                }
            }
            Cmd::RemoveGoal(sim, at) => {
                if let Some(plan) = self
                    .sims
                    .iter_mut()
                    .find(|s| s.id == *sim)
                    .and_then(|s| s.plan.as_mut())
                    && *at < plan.goals.len()
                {
                    plan.goals.remove(*at);
                }
            }
            _ => {}
        }
    }
}

/// The planner page: the screen, the shipped content and the sample household it shows, and what it asked for.
struct PlannerPage {
    planner: Planner,
    content: client_base::content_index::Content,
    sims: Vec<client_base::protocol_ui::SimView>,
    household: Vec<client_base::protocol_ui::Routine>,
    /// What the screen asked the game to do, as the title says it.
    cmds: Vec<serde_json::Value>,
}

const BUTTON: usize = 0;
const FIELD: usize = 1;
const RANGE: usize = 2;
const OVERLAY: usize = 3;
const STATUS: usize = 4;
const PANEL: usize = 5;

fn panel(state: &State, first: bool) -> Look {
    let plain = state.plain == 2 || (first && state.plain == 1);
    if plain {
        Look::fill([1.0; 4], RADIUS_MD)
    } else {
        Look {
            radius: RADIUS_MD,
            ..theme::glass()
        }
    }
}

/// The spike's panel: GATE-2's samples and widgets, made of the kit.
fn spike(b: &mut Build, s: &mut State) {
    let look = panel(s, true);
    let el = El::column()
        .key("spike")
        .gap(8.0)
        .pad(14.0)
        .w(380.0)
        .fixed()
        .look(look)
        .role("group")
        .named("Interface spike");
    s.ids[PANEL] = b.id_of("spike");
    b.with(el, |b| {
        b.label("Interface spike", text::Style::new(13.0, 650), INK);
        for (i, (size, weight)) in SAMPLES.iter().enumerate() {
            b.add(El::text(SAMPLE, text::Style::new(*size, *weight), INK).key(("sample", i)));
        }
        b.with(El::row().gap(10.0), |b| {
            let pressed = b.button(Button::new("Count").primary());
            s.ids[BUTTON] = pressed.id;
            s.count += u32::from(pressed.clicks);
            let said = format!("Pressed {} times", s.count);
            let status = El::text(&said, SMALL, TEXT_MUTED)
                .key("status")
                .access(Kind::Box, &said)
                .role("status");
            s.ids[STATUS] = b.add(status).id;
        });
        s.ids[FIELD] = b.widget_id("field", "Street name");
        let typed = b.field(Field::new("Street name"), &mut s.name);
        s.live = typed.focused;
        b.with(El::row().gap(10.0), |b| {
            s.ids[RANGE] = b.widget_id("slider", "Volume");
            b.slider("Volume", &mut s.volume, 0.0, 100.0, 1.0);
            b.add(
                El::text(&format!("{}", s.volume), text::Style::new(12.0, 600), INK)
                    .tabular()
                    .w(28.0),
            );
        });
        b.label(
            &format!("tick {}", s.ticks),
            text::Style::new(11.0, 500),
            TEXT_MUTED,
        );
    });
}

/// A titled glass panel of the gallery.
fn section(b: &mut Build, look: Look, title: &str, width: f32, inside: impl FnOnce(&mut Build)) {
    let el = El::column()
        .key(title)
        .gap(10.0)
        .pad(14.0)
        .w(width)
        .fixed()
        .look(look)
        .role("group")
        .named(title);
    b.with(el, |b| {
        b.eyebrow(title);
        inside(b);
    });
}

/// Every widget of the kit.
fn gallery(b: &mut Build, s: &mut State) {
    let close = b.ui.drawings.named("kit.close").unwrap_or(0);
    let look = panel(s, false);
    section(b, look, "Buttons", 380.0, |b| {
        b.with(El::row().gap(8.0).wrap(), |b| {
            s.clicks += u32::from(b.button(Button::new("Save")).clicks);
            s.clicks += u32::from(b.button(Button::new("Apply").primary()).clicks);
            s.clicks += u32::from(b.button(Button::new("Cancel").tone(Tone::Ghost)).clicks);
            s.clicks += u32::from(b.button(Button::new("Delete").tone(Tone::Danger)).clicks);
            s.clicks += u32::from(
                b.button(Button::new("Remove").tone(Tone::DangerSolid))
                    .clicks,
            );
            s.clicks += u32::from(b.button(Button::new("Locked").disabled(true)).clicks);
            b.button(Button::new("Saving").busy(true));
            let icon = s.icons.first().map(|i| i.1);
            b.button(
                Button::new("With an icon")
                    .with_icon(icon)
                    .tip("An icon before the words"),
            );
            if b.button(
                Button::icon(close, "Walls")
                    .pressed(s.walls)
                    .tip("Walls up or down"),
            )
            .clicked
            {
                s.walls = !s.walls;
            }
        });
        s.clicks += u32::from(
            b.button(Button::new("Build the town").primary().large().wide())
                .clicks,
        );
        b.label(&format!("{} clicks", s.clicks), SMALL, TEXT_MUTED);
    });

    // The menus' entries, on dark glass as on the title screen.
    let menu = El::column()
        .key("menu")
        .gap(2.0)
        .pad(14.0)
        .w(300.0)
        .fixed()
        .look(theme::glass_dark())
        .role("group")
        .named("Menu");
    b.with(menu, |b| {
        let entries = [
            ("Continue", 1, true, ""),
            ("New game", 0, false, ""),
            ("Load", 0, false, "3"),
            ("Credits", 2, false, ""),
            ("Quit", 3, false, ""),
        ];
        let mut built = Vec::new();
        for (index, (label, variant, arrow, badge)) in entries.into_iter().enumerate() {
            let item = MenuItem {
                label,
                variant,
                arrow,
                badge,
                index: index as u32,
                ..MenuItem::default()
            };
            let response = b.menu_item(item);
            if response.clicked {
                s.menu_pick = Some(label);
            }
            built.push((response, true));
        }
        b.menu_keys(&built);
        let picked = format!("Picked: {}", s.menu_pick.unwrap_or("nothing"));
        b.add(El::text(&picked, SMALL, [1.0, 1.0, 1.0, 0.7]).margin(18.0, 8.0, 0.0, 0.0));
    });

    section(b, look, "Choices", 380.0, |b| {
        b.with(El::row().gap(10.0), |b| {
            b.toggle("One-way", &mut s.one_way);
            b.label("One-way", BODY, TEXT);
            b.add(El::spacer());
            b.checkbox("Autosave", &mut s.autosave);
        });
        let speeds = [
            ("Pause", false),
            ("Play", false),
            ("Fast", true),
            ("Faster", false),
        ];
        b.segmented("Speed", &speeds, &mut s.speed, true);
        b.tabs("Pages", &["Needs", "Skills", "Phone"], &mut s.page, false);
        b.with(El::row().gap(12.0).align(AlignItems::START), |b| {
            b.tabs("Settings pages", &["Performance", "Audio", "Controls"], &mut s.settings, true);
            let page = ["Performance", "Audio", "Controls"][s.settings.min(2)];
            b.add(
                El::text(&format!("{page}: a page of settings, wrapped at the room that is left beside the tabs."), SMALL, TEXT_MUTED)
                    .wrapped()
                    .grow(),
            );
        });
    });

    section(b, look, "Values", 300.0, |b| {
        b.with(El::row().gap(10.0), |b| {
            b.slider("Brush size", &mut s.brush, 1.0, 120.0, 1.0);
            b.add(
                El::text(&format!("{} m", s.brush), text::Style::new(12.0, 600), TEXT)
                    .tabular()
                    .w(44.0),
            );
        });
        let share = (s.brush / 120.0) as f32;
        b.meter("Hunger", share, GOOD, &format!("{:.0} %", share * 100.0));
        b.busy("Building the town", Some(share));
        b.busy("Looking for a way", None);
        b.with(El::row().gap(8.0), |b| {
            b.spinner(14.0);
            b.badge("Next load", ACCENT, ACCENT_SOFT);
            b.badge("3", TEXT_INVERSE, BAD);
        });
    });

    section(b, look, "Text", 380.0, |b| {
        let typed = b.field(
            Field::new("Sim name").placeholder("A name").max(24),
            &mut s.sim,
        );
        s.submitted += u32::from(typed.submitted);
        b.with(El::row().gap(8.0), |b| {
            b.field(
                Field::new("Search items")
                    .placeholder("Search")
                    .kind("search"),
                &mut s.search,
            );
            b.field(Field::new("Seed").kind("number").class("code"), &mut s.seed);
        });
        b.select("Look", &["Soft", "Sharp", "Plain"], &mut s.look);
        b.paragraph(
            "A paragraph wraps at its panel's width: the household moved in on a quiet street by the river.",
            SMALL,
            TEXT_MUTED,
        );
        b.add(
            El::text(
                "One line that is cut with an ellipsis where its panel ends, however long it is",
                BODY,
                TEXT,
            )
            .cut()
            .w_full(),
        );
        b.add(
            El::text(
                &format!("Submitted {} times · §12,480 · 07:45", s.submitted),
                SMALL,
                TEXT,
            )
            .tabular(),
        );
        b.with(El::row().gap(6.0).wrap(), |b| {
            for (name, id) in &s.icons {
                b.add(El::icon(*id, 20.0, TEXT).key(name).role("img").named(name));
            }
        });
    });

    section(b, look, "Over the screen", 300.0, |b| {
        b.with(El::row().gap(8.0).wrap(), |b| {
            s.dialog |= b.button(Button::new("Settings")).clicked;
            s.ask |= b.button(Button::new("Delete the save")).clicked;
            let more = b.button(Button::new("More"));
            s.more ^= more.clicked;
            if let (true, Some(anchor)) = (s.more, more.rect) {
                let entries = [
                    ("Rename", None, true),
                    ("Sell", None, false),
                    ("Move out", None, true),
                ];
                if let Some(out) = b.menu("More", anchor, Side::Below, Some(more.id), &entries) {
                    s.picked = out.or(s.picked);
                    s.more = false;
                }
            }
            let about = b.button(Button::new("About"));
            s.popup ^= about.clicked;
            if let (true, Some(anchor)) = (s.popup, about.rect) {
                let card = El::column()
                    .key("about")
                    .gap(6.0)
                    .pad(14.0)
                    .w(240.0)
                    .role("dialog")
                    .named("About");
                s.popup = !b.popup(card, anchor, Side::Right, Some(about.id), |b| {
                    b.label("A popup", STRONG, TEXT);
                    b.paragraph(
                        "No backdrop: the scene behind it keeps the pointer.",
                        SMALL,
                        TEXT_MUTED,
                    );
                });
            }
            if b.button(Button::new("Toast")).clicked {
                s.toast_until = b.now() + 2500.0;
            }
        });
        let answer = match s.answer {
            Some(true) => "deleted",
            Some(false) => "kept",
            None => "not asked",
        };
        let picked = s
            .picked
            .map_or("nothing", |i| ["Rename", "Sell", "Move out"][i]);
        b.label(
            &format!("Save: {answer} · menu: {picked}"),
            SMALL,
            TEXT_MUTED,
        );
    });

    section(b, look, "Lists", 300.0, |b| {
        b.with(El::column().h(160.0).bg(SURFACE_MUTED, RADIUS_SM), |b| {
            b.rows(
                El::column().key("jobs").role("list").named("Jobs"),
                1000,
                32.0,
                |b, i| {
                    let row = El::row()
                        .pad_xy(10.0, 0.0)
                        .h_full()
                        .gap(8.0)
                        .role("listitem")
                        .named(&format!("Job {}", i + 1));
                    b.with(row, |b| {
                        b.add(El::text(&format!("{:>4}", i + 1), SMALL, TEXT_MUTED).tabular());
                        b.label(&format!("Job {}", i + 1), BODY, TEXT);
                    });
                },
            );
        });
        let names = s.goals.clone();
        let moved = b.reorder(
            El::column().key("goals").role("list").named("Goals"),
            &names,
            32.0,
            |b, i| {
                b.label(names[i], BODY, TEXT);
            },
        );
        if let Some((from, to)) = moved {
            let goal = s.goals.remove(from);
            s.goals.insert(to, goal);
        }
    });

    section(b, look, "Drawing", 300.0, |b| {
        b.with(El::row().gap(10.0), |b| {
            b.image(MAP, 96.0, 64.0, 10.0, "A map");
            let mut sky = El::new().size(48.0, 64.0).fixed();
            sky.look = Look {
                paint: Paint::Linear {
                    to: rgb(0xffd9a0, 1.0),
                    angle: 180.0,
                },
                color: rgb(0x5b7cfa, 1.0),
                radius: 10.0,
                ..Look::NONE
            };
            b.add(sky);
            let mut sun = El::new().size(48.0, 48.0).fixed();
            sun.look = Look {
                paint: Paint::Radial {
                    to: rgb(0xf0b54a, 0.0),
                },
                color: rgb(0xf0b54a, 1.0),
                radius: 30.0,
                ..Look::NONE
            };
            b.add(sun);
            let mut arc = El::new().size(36.0, 36.0).fixed();
            arc.look = Look {
                paint: Paint::Arc {
                    start: 0.0,
                    sweep: 0.7,
                    width: 5.0,
                },
                color: GOOD,
                ..Look::NONE
            };
            b.add(arc);
        });
        // A container's breakpoint: the words follow the row's width, not the window's.
        b.with(
            El::row()
                .key("bar")
                .w_full()
                .pad(8.0)
                .bg(SURFACE_MUTED, RADIUS_SM),
            |b| {
                let wide = b.breakpoint(&[400.0]);
                b.label(
                    ["Narrow: under 400 px", "Wide: 400 px and more"][wide],
                    SMALL,
                    TEXT,
                );
            },
        );
    });
}

fn screen(b: &mut Build, s: &mut State) {
    let root = El::row()
        .cover()
        .pad(16.0)
        .gap(16.0)
        .wrap()
        .align(AlignItems::START)
        .style(|style| style.align_content = AlignContent::START);
    b.with(root, |b| {
        if s.planner.is_none() {
            spike(b, s);
        }
        if s.overlay {
            let look = panel(s, false);
            let el = El::column()
                .key("overlay")
                .gap(2.0)
                .pad(12.0)
                .fixed()
                .look(look);
            s.ids[OVERLAY] = b.id_of("overlay");
            let lines = &s.overlay_lines;
            b.with(el, |b| {
                for (i, line) in lines.iter().enumerate() {
                    b.add(
                        El::text(line, text::Style::new(11.5, 500), INK)
                            .tabular()
                            .key(i),
                    );
                }
            });
        }
        if s.gallery {
            gallery(b, s);
        }
        if let Some(p) = &mut s.planner {
            // (What changes each frame of the `I` run, as the spike's label does.)
            let ticks = format!("tick {}", s.ticks);
            b.add(
                El::text(&ticks, SMALL, TEXT_INVERSE)
                    .absolute(Some(8.0), Some(8.0), None, None)
                    .through(),
            );
            let data = planner::Data {
                content: &p.content,
                sims: &p.sims,
                household: &p.household,
                day: 3.0,
                clock24h: true,
                creative: false,
                broken: &[],
            };
            p.planner.view(b, &data);
        }
        // The load: panels of text, a busy HUD's worth, built once.
        for p in 0..s.load {
            let look = panel(s, false);
            b.memo(
                0,
                El::column()
                    .key(("load", p))
                    .gap(3.0)
                    .pad(12.0)
                    .w(300.0)
                    .fixed()
                    .look(look),
                |b| {
                    b.label(
                        &format!("Household {}", p + 1),
                        text::Style::new(13.0, 650),
                        INK,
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
                        b.label(&words, text::Style::new(12.0, 500), INK);
                    }
                },
            );
        }
    });
    if s.gallery {
        if s.toast_until > b.now() {
            b.with(
                El::column()
                    .cover()
                    .through()
                    .pad(24.0)
                    .justify(JustifyContent::END)
                    .align(AlignItems::CENTER),
                |b| {
                    b.toast("Saved");
                },
            );
        }
        if s.dialog {
            s.dialog = !b.modal("Settings", 440.0, |b| {
                b.with(El::column().gap(12.0), |b| {
                    b.field(Field::new("Save name").placeholder("A name for the save").autofocus(), &mut s.save_name);
                    b.checkbox("Autosave", &mut s.autosave);
                    b.paragraph("A dialog keeps the focus inside it, closes on Escape before the game sees the key, and gives the focus back.", SMALL, TEXT_MUTED);
                    b.button(Button::new("Reset this page").tone(Tone::Danger));
                });
            });
        }
        if s.ask {
            s.answer = b.confirm(
                "Delete the save?",
                "It cannot be brought back.",
                "Delete",
                true,
            );
            s.ask = s.answer.is_none();
        }
    }
}

/// The page: the interface, its painter, and the measures' state.
pub struct Page {
    ui: Ui,
    painter: Painter,
    state: State,
    composing: bool,
    text_focused: bool,
    /// When the overlay's text was last made, and at how many drawn frames.
    overlay_at: f64,
    overlay_frames: u64,
    /// The title's report is due.
    report: bool,
    /// `&bare=1`: nothing is drawn of the interface (pass 14's floor: the picture alone).
    bare: bool,
    /// Frames left of a run: interface-only, scene.
    run: (u32, u32),
    /// The interface's own work in a run (ms): frames with work, build, layout, paint, mirror.
    work: [f64; 5],
    /// The last frame's work (ms): layout (with the build), paint, mirror.
    last: [f64; 3],
    toast_shown: bool,
}

impl Page {
    /// The face fetched from the site's `assets`, the painter's pipelines made; the shell told the face.
    pub async fn new(gpu: &Gpu, link: &Link, url: &str, assets: &str) -> Result<Page, String> {
        let font_url = format!("{assets}/fonts/Inter.ttf");
        let font = client_web::fetch::fetch_bytes(&font_url)
            .await
            .map_err(|e| format!("the interface's font {font_url}: {e:?}"))?;
        let text = Text::new(font).ok_or("the interface's font is not a font")?;
        // (`&compose=copy`: pass 14 copies the picture instead of composing it, for the measure.)
        let mut painter = Painter::new(gpu, url.contains("compose=copy")).await;
        link.to_shell(&ToShell::Aria(Array::of1(&Array::of3(
            &2.into(),
            &font_url.as_str().into(),
            &text.family().into(),
        ))));
        link.to_shell(&ToShell::Rules {
            keys: KEYS.map(String::from).to_vec(),
            text_focused: false,
        });
        let mut ui = Ui::new(text);
        if let Some(scale) = asked_value(url, "scale").and_then(|s| s.parse().ok()) {
            ui.set_scale(scale);
        }
        let mut state = State {
            volume: 40.0,
            brush: 40.0,
            plain: asked_number(url, "plain"),
            load: asked_number(url, "load"),
            gallery: url.contains("probe=kit"),
            goals: vec![
                "Cook a meal",
                "Read a book",
                "Go for a jog",
                "Call a friend",
            ],
            ..State::default()
        };
        let planner_page = url.contains("probe=planner");
        if planner_page {
            let content = super::lot_view::content(url).await?;
            let content = client_base::content_index::Content::new(&content)
                .map_err(|e| format!("the content: {e}"))?;
            let mut planner = Planner::default();
            planner.show(match asked_value(url, "for") {
                Some("household") => None,
                Some(id) => id.parse().ok(),
                None => Some(1.0),
            });
            state.planner = Some(PlannerPage {
                planner,
                content,
                sims: planner::sample::sims(3),
                household: planner::sample::household(),
                cmds: Vec::new(),
            });
        }
        if state.gallery || planner_page {
            // Some of the icons (their files beside the font), and a drawing in many colours as an image.
            let manifest = client_web::fetch::fetch_text(&format!("{assets}/manifest.json"))
                .await
                .map_err(|e| format!("the manifest: {e:?}"))?;
            let manifest: serde_json::Value =
                serde_json::from_str(&manifest).map_err(|e| format!("the manifest: {e}"))?;
            let icons = manifest["entries"]
                .as_object()
                .or(manifest.as_object())
                .into_iter()
                .flatten()
                .filter(|(_, entry)| entry["type"] == "icon")
                .filter_map(|(name, entry)| {
                    Some((name.clone(), entry["url"].as_str()?.to_string()))
                })
                // (The gallery shows 24; the planner every one it may ask for.)
                .take(if planner_page { usize::MAX } else { 24 });
            for (name, file) in icons {
                let Ok(svg) = client_web::fetch::fetch_text(&format!("{assets}/{file}")).await
                else {
                    continue;
                };
                if let Some(drawing) = Drawing::svg(&svg) {
                    state
                        .icons
                        .push((name.clone(), ui.drawings.name(&name, drawing)));
                }
            }
            let mut map = Drawing::new([0.0, 0.0, 120.0, 80.0]);
            map.fill(
                path::rect(0.0, 0.0, 120.0, 80.0, 0.0),
                rgb(0xdfe9d2, 1.0),
                false,
            )
            .fill(
                format!(
                    "{}{}",
                    path::rect(8.0, 8.0, 60.0, 40.0, 4.0),
                    path::rect(20.0, 18.0, 20.0, 14.0, 2.0)
                ),
                rgb(0xb9d7a1, 1.0),
                true,
            )
            .fill("M70 60c10-14 30-14 50-4v24h-50z", rgb(0x9cc7e8, 1.0), false)
            .stroke("M0 56C30 50 60 70 120 40", [1.0; 4], 7.0)
            .stroke("M40 0v80", [1.0; 4], 5.0);
            map.shapes.push(path::Shape {
                d: "M84 0c0 30-10 50-30 80".into(),
                ink: path::Ink::Stroke {
                    width: 1.6,
                    dash: [5.0, 3.0],
                    round: false,
                },
                color: rgb(0x8a6f4a, 1.0),
            });
            map.fill(path::circle(40.0, 55.0, 4.0), ACCENT, false);
            painter.set_pixels(gpu, MAP, 240, 160, &map.pixels(240, 160));
        }
        Ok(Page {
            ui,
            painter,
            state,
            composing: false,
            text_focused: false,
            overlay_at: f64::NEG_INFINITY,
            overlay_frames: 0,
            report: true,
            bare: asked_number(url, "bare") == 1,
            run: (0, 0),
            work: [0.0; 5],
            last: [0.0; 3],
            toast_shown: false,
        })
    }

    /// An input event from the shell.
    pub fn event(&mut self, event: &Input, renderer: &mut Renderer) {
        self.report = true;
        if input(&mut self.ui, event) {
            return;
        }
        let Input::Key {
            down: true,
            repeat: false,
            code,
            editable: false,
            ..
        } = event
        else {
            return;
        };
        match code.as_str() {
            "KeyP" if self.state.planner.is_some() => {
                if let Some(p) = &mut self.state.planner {
                    p.planner.show(Some(1.0));
                }
                self.ui.invalidate();
            }
            "F3" => {
                self.state.overlay = !self.state.overlay;
                self.overlay_at = f64::NEG_INFINITY;
                self.ui.invalidate();
            }
            "KeyI" => {
                self.run = (RUN, 0);
                self.work = [0.0; 5];
            }
            "KeyS" => {
                self.run = (0, RUN);
                self.work = [0.0; 5];
                renderer.gate.scene_changed();
            }
            _ => {}
        }
    }

    /// What happened on a mirror element.
    pub fn hear(&mut self, event: &Array) {
        if let Some(heard) = heard(event) {
            self.ui.heard(heard);
        }
        self.report = true;
    }

    /// The interface's frame at `now`. Whether another frame is wanted without waiting for a message.
    pub fn frame(&mut self, now: f64, size: &Size, renderer: &mut Renderer, link: &Link) -> bool {
        let mut more = false;
        if self.run.0 > 0 {
            // An interface-only frame a refresh: one label changes.
            self.run.0 -= 1;
            self.state.ticks += 1;
            self.ui.invalidate();
            more = true;
        }
        if self.run.1 > 0 {
            self.run.1 -= 1;
            renderer.gate.scene_changed();
            more = true;
        }
        if let Some(p) = &self.state.planner {
            // (A send or a sync is waiting for its time.)
            if p.planner.due(now) {
                self.ui.invalidate();
            }
        }
        let frames = renderer.stats.frames;
        if self.state.overlay
            && frames != self.overlay_frames
            && now - self.overlay_at >= OVERLAY_MS
        {
            self.overlay_at = now;
            self.overlay_frames = frames;
            let lines = self.overlay_text(renderer);
            if lines != self.state.overlay_lines {
                self.state.overlay_lines = lines;
                self.ui.invalidate();
            }
        }
        // (The toast goes when its time is up: one more build then.)
        let toast = self.state.toast_until > now;
        if toast != self.toast_shown {
            self.toast_shown = toast;
            self.ui.invalidate();
        }
        more |= toast;
        // (`?diag=noglass`: glass without its blur.)
        self.ui.set_glass(!renderer.diag.has("noglass"));
        let canvas = Canvas {
            width: size.width as f32,
            height: size.height as f32,
            ratio: size.pixel_ratio as f32,
        };
        let state = &mut self.state;
        let out = self
            .ui
            .frame(now, canvas, worker::now, &mut |b| screen(b, state));
        if let Some(p) = &mut self.state.planner {
            // (After the build: the edit it just heard starts a timer.)
            more |= p.planner.pending();
            let asked = p.planner.take();
            if !asked.is_empty() {
                p.cmds
                    .extend(asked.iter().filter_map(|c| serde_json::to_value(c).ok()));
                // (The sim would answer: the sample takes the edits it is told, so the screen shows them.)
                for cmd in &asked {
                    p.apply(cmd);
                }
                self.ui.invalidate();
                self.report = true;
            }
        }
        if out.changed {
            if self.bare {
                self.ui.list.clear();
            }
            renderer.gate.interface_changed();
        }
        let start = worker::now();
        if !out.ops.is_empty() {
            link.to_shell(&ToShell::Aria(encode(&out.ops)));
        }
        let mirror = worker::now() - start;
        let focused = self.ui.text_focused();
        if focused != self.text_focused {
            self.text_focused = focused;
            link.to_shell(&ToShell::Rules {
                keys: KEYS.map(String::from).to_vec(),
                text_focused: focused,
            });
        }
        self.composing = self.ui.composing();
        if out.changed || !out.ops.is_empty() {
            let [build, layout, paint] = self.ui.work;
            self.last = [build + layout, paint, mirror];
            self.work[0] += 1.0;
            for (sum, ms) in self.work[1..]
                .iter_mut()
                .zip([build, layout, paint, mirror])
            {
                *sum += ms;
            }
            self.report = true;
        }
        more | out.more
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
                "interface {} quads in {} runs · build {:.2} ms · layout {:.2} ms · paint {:.2} ms · {} glyphs kept",
                self.ui.list.len(),
                self.ui.list.runs().len(),
                self.ui.work[0],
                self.ui.work[1],
                self.ui.work[2],
                self.ui.atlas.rasterised
            ),
        ]
    }

    /// The frame's passes: on a scene frame the stand-in picture and its glass copy, then pass 14.
    pub fn draw(&mut self, frame: &mut Frame, render: (u32, u32), pixel_ratio: f64) {
        self.painter
            .backdrop(frame, render, GLASS_BLUR * pixel_ratio as f32);
        self.painter
            .present(frame, &self.ui.list, &mut self.ui.atlas);
    }

    /// What the page knows, as JSON in the page's title, when something happened since the last report.
    pub fn report(&mut self, link: &Link, renderer: &Renderer, size: &Size, drawn: bool) {
        if !(self.report || drawn) {
            return;
        }
        self.report = false;
        let scale = self.ui.scale();
        let rect = |id: Id| self.ui.rect(id).map(|r| r.map(|v| v * scale).to_vec());
        let s = renderer.stats();
        let samples: Vec<_> = SAMPLES
            .iter()
            .enumerate()
            .map(|(i, (size, weight))| {
                let id = id_under(self.state.ids[PANEL], ("sample", i));
                json!({ "text": SAMPLE, "size": size, "weight": weight, "rect": rect(id) })
            })
            .collect();
        let (render_width, render_height, _) = renderer.render_size();
        let frames = self.work[0].max(1.0);
        let st = &self.state;
        let kit = json!({ "clicks": st.clicks, "walls": st.walls, "oneWay": st.one_way, "autosave": st.autosave,
            "speed": st.speed, "page": st.page, "settings": st.settings, "brush": st.brush, "sim": st.sim,
            "search": st.search, "seed": st.seed, "look": st.look, "dialog": st.dialog, "saveName": st.save_name,
            "ask": st.ask, "answer": st.answer, "more": st.more, "picked": st.picked, "popup": st.popup,
            "goals": st.goals, "menuPick": st.menu_pick, "submitted": st.submitted, "icons": st.icons.len(),
            "modal": self.ui.modal(), "tip": self.ui.tip_shown() });
        let planner = st.planner.as_ref().map(|p| json!({ "open": p.planner.open, "cmds": p.cmds,
            "pending": p.planner.pending() }));
        let work = json!({ "frames": self.work[0], "build": self.work[1] / frames, "layout": self.work[2] / frames,
            "paint": self.work[3] / frames, "mirror": self.work[4] / frames, "last": self.last });
        let rects = json!({ "button": rect(st.ids[BUTTON]), "field": rect(st.ids[FIELD]),
            "range": rect(st.ids[RANGE]), "overlay": rect(st.ids[OVERLAY]), "status": rect(st.ids[STATUS]) });
        let last = json!({ "draws": renderer.stats.last.draws, "passes": renderer.stats.last.passes,
            "writes": renderer.stats.last.writes });
        let passes: Vec<_> = renderer
            .timing
            .passes()
            .iter()
            .map(|(n, ms)| json!([n, ms]))
            .collect();
        let report = json!({
            "ui": true, "kit": st.gallery,
            "count": st.count, "name": st.name, "volume": st.volume, "live": st.live,
            "composing": self.composing, "overlay": st.overlay, "overlayText": st.overlay_lines,
            "run": [self.run.0, self.run.1],
            "frames": renderer.stats.frames, "submits": renderer.stats.submits, "held": renderer.stats.held,
            "quads": self.ui.list.len(), "runs": self.ui.list.runs().len(), "glyphs": self.ui.atlas.rasterised,
            "shapings": self.ui.text.shapings, "uploads": self.painter.uploads, "bytes": self.painter.bytes(),
            "counts": self.ui.counts, "workMs": work,
            "cpuMs": s.cpu_ms, "frameMs": s.frame_ms, "gpuMs": s.gpu_ms,
            "passes": passes, "coarse": renderer.timing.coarse(),
            "timing": format!("{:?}", renderer.timing.mode), "last": last,
            "canvas": renderer.gpu.size(), "render": [render_width, render_height], "ratio": size.pixel_ratio,
            "samples": samples, "rects": rects, "kitState": kit, "planner": planner,
        });
        link.to_shell(&ToShell::Title(report.to_string()));
    }
}
