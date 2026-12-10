//! Creation: the household creator over New game's town. Down the left its members
//! (and the household's savings), in the middle the member edited on the renderer's creator stage (`CREATOR_IMAGE`) under
//! their nameplate, on the right the editor's tabs (Identity, Look, Traits, Perks, Bonds). The household itself and
//! every change to it are `client_logic::creator`'s; this draws its `View` and says what was asked (`Ask::Edit`).

use super::{Ask, Setup};
use crate::a11y::Kind;
use crate::kit::theme::*;
use crate::kit::widgets::FOCUSABLE;
use crate::kit::{Build, Button, El, Field, Move, Tone};
use crate::layout::taffy::{AlignItems, AlignSelf, JustifyContent};
use crate::layout::{Look, Paint, sense};
use crate::paint::{Color, rgb};
use crate::text::Style;
use client_base::household_types::FACE_GROUPS;
use client_logic::creator::{Card, Edit, Garment, Pick, Swatch, TABS, View};

/// The painter's image of the creator's stage (the renderer's `CreatorStage` drawn at its box's size).
pub const CREATOR_IMAGE: u32 = 0x4000_0004;

/// The creator as the app fills it: the household in words, the members' faces (in `PORTRAITS_IMAGE`), the stage
/// (drawn, framing the face), the voice's button and note; and what the screen says back: where the stage is and the
/// drag across it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Creator {
    pub view: View,
    pub faces: Vec<Option<[f32; 4]>>,
    pub staged: bool,
    pub face_framed: bool,
    pub hear: String,
    pub hearing: bool,
    pub voice_note: String,
    /// Where the stage shows (interface px: left, top, width, height), as last laid out; the drag across it.
    pub stage: Option<[f32; 4]>,
    pub drag: Option<[f32; 2]>,
    pub double: bool,
    /// The age being typed (taken when Enter is pressed or the field left).
    pub age_typed: Option<String>,
    /// When the stage first showed (ms): its hint fades after 5 s.
    pub shown_at: Option<f64>,
    /// Bitmask of open facial slider groups in the Look tab (None defaults to the first group open).
    pub face_groups: Option<u8>,
}

const NAMEPLATE: Style = Style::new(26.0, 700);
const PILL: Style = Style::new(14.0, 600);
const SAVINGS: Style = Style::new(20.0, 700);
const BAD_SOFT: Color = rgb(0xec6a5c, 0.12);
const WARN_INK: Color = rgb(0xb07a14, 1.0);
const PERK_SOFT: Color = rgb(0xf0b54a, 0.18);
const COST_SOFT: Color = rgb(0xf0b54a, 0.2);
const PILL_INK: Color = rgb(0x3b4254, 1.0);

/// `#rrggbb` as a colour (grey for anything else).
fn hex(c: &str) -> Color {
    let v = c
        .strip_prefix('#')
        .and_then(|h| u32::from_str_radix(h, 16).ok())
        .unwrap_or(0xcccccc);
    rgb(v, 1.0)
}

/// The creator over the whole screen.
pub fn screen(b: &mut Build, s: &mut Setup) {
    let Some(c) = s.creator.as_mut() else { return };
    let asks = &mut s.asks;
    let root = El::column()
        .key("cas")
        .cover()
        .pad_ltrb(28.0, 20.0, 28.0, 24.0)
        .gap(12.0)
        .class("cas scaled")
        .sense(sense::CLICK)
        .enter(Move::FADE);
    b.with(root, |b| {
        header(b, c, asks);
        // (Today's grid keeps the problems' row and its gap when there are none.)
        if c.view.problems.is_empty() {
            b.add(El::new().key("no-problems").h(0.0));
        } else {
            let el = El::row()
                .key("problems")
                .wrap()
                .gap(6.0)
                .role("alert")
                .class("problems");
            b.with(el, |b| {
                for p in &c.view.problems {
                    b.add(
                        El::text(p, Style::new(13.0, 550), BAD)
                            .key(p.as_str())
                            .access(Kind::Box, p)
                            .pad_xy(12.0, 6.0)
                            .bg(BAD_SOFT, RADIUS_PILL),
                    );
                }
            });
        }
        let main = El::row()
            .key("main")
            .grow()
            .min_h(0.0)
            .gap(20.0)
            .align(AlignItems::STRETCH);
        b.with(main, |b| {
            members(b, c, asks);
            stage(b, c, asks);
            editor(b, c, asks);
        });
    });
}

fn header(b: &mut Build, c: &mut Creator, asks: &mut Vec<Ask>) {
    let v = &c.view;
    let el = El::row().key("header").gap(20.0).align(AlignItems::CENTER);
    b.with(el, |b| {
        let back = b.ui.drawings.named("icon.ui.back");
        if b.button(
            Button::new(&v.back)
                .tone(Tone::Ghost)
                .with_icon(back)
                .class("btn ghost"),
        )
        .clicked
        {
            asks.push(Ask::CreatorBack);
        }
        b.with(
            El::column().key("title").grow().gap(4.0).class("title"),
            |b| {
                b.add(
                    El::text(&v.eyebrow.to_uppercase(), EYEBROW, TEXT_MUTED)
                        .key("eyebrow")
                        .access(Kind::Box, &v.eyebrow)
                        .class("eyebrow"),
                );
                let mut name = v.family.clone();
                let field = Field::new("Household name")
                    .placeholder("Household name")
                    .max(24)
                    .heading()
                    .class("input family");
                b.with(El::new().key("family").max_w(320.0).w_full(), |b| {
                    if b.field(field, &mut name).changed {
                        asks.push(Ask::Edit(Edit::Family(name)));
                    }
                });
            },
        );
        b.with(El::row().key("actions").gap(10.0).class("actions"), |b| {
            let dice = b.ui.drawings.named("icon.ui.dice");
            if b.button(
                Button::new("Surprise me")
                    .tone(Tone::Plain)
                    .with_icon(dice)
                    .class("btn"),
            )
            .clicked
            {
                asks.push(Ask::Edit(Edit::Surprise));
            }
            if super::way_on(b, &v.next, "", "btn primary", true, true, false) {
                asks.push(Ask::CreatorNext);
            }
        });
    });
}

/// A 1.5 px dashed border the size element `key` was laid out at last (a drawing named `name`, made again when that
/// changes): `border-style: dashed`.
fn dashed(b: &mut Build, key: &str, name: &str) -> Option<u32> {
    use crate::kit::path::{self, Drawing, Ink, Shape};
    let id = b.id_of(key);
    let [_, _, w, h] = b.rect(id)?;
    let view = [0.0, 0.0, w, h];
    Some(match b.ui.drawings.named(name) {
        Some(d) if b.ui.drawings.get(d).is_some_and(|d| d.view == view) => d,
        _ => {
            let mut d = Drawing::new(view);
            d.shapes.push(Shape {
                d: path::rect(0.75, 0.75, w - 1.5, h - 1.5, RADIUS_MD - 0.75),
                ink: Ink::Stroke {
                    width: 1.5,
                    dash: [4.5, 4.5],
                    round: false,
                },
                color: [1.0; 4],
            });
            b.ui.drawings.name(name, d)
        }
    })
}

/// A small pill on the town (the member count): its own surface.
fn glass_pill(words: &str) -> El {
    El::text(&words.to_uppercase(), EYEBROW, PILL_INK)
        .key(("pill", words))
        .pad_xy(11.0, 5.0)
        .align_self(AlignSelf::FLEX_START)
        .look(
            Look::fill(GLASS_MENU, RADIUS_PILL)
                .border(1.0, GLASS_MENU_BORDER)
                .shadow(SHADOW_SM),
        )
        .access(Kind::Box, words)
        .class("eyebrow")
}

fn members(b: &mut Build, c: &mut Creator, asks: &mut Vec<Ask>) {
    let v = &c.view;
    let el = El::column()
        .key("members")
        .w(240.0)
        .fixed()
        .gap(8.0)
        .class("members");
    b.with(el, |b| {
        b.add(glass_pill(&format!(
            "Members · {}/{}",
            v.members.len(),
            v.max_members
        )));
        for (i, m) in v.members.iter().enumerate() {
            let active = i == v.active;
            let row = El::row()
                .key(("member", i))
                .align(AlignItems::CENTER)
                .look(if active {
                    Look::fill(GLASS_STRONG, RADIUS_MD).shadow(SHADOW_SM)
                } else {
                    Look::NONE
                })
                .class(if active { "member active" } else { "member" });
            let hovered = b.held(b.id_of(("member", i))).0;
            b.with(row, |b| {
                let pick = El::row()
                    .key("pick")
                    .grow()
                    .gap(10.0)
                    .pad_xy(10.0, 8.0)
                    .align(AlignItems::CENTER)
                    .access(Kind::Button, &m.name)
                    .class("pick")
                    .sense(FOCUSABLE);
                if b.with(pick, |b| {
                    let face = c.faces.get(i).copied().flatten();
                    crate::screens::live::portrait(b, face, &m.name, None, 44.0);
                    b.with(El::column().key("meta").gap(3.0).class("meta"), |b| {
                        b.add(El::text(&m.name, STRONG, TEXT).key("b"));
                        if !m.job.is_empty() {
                            b.add(El::text(&m.job, SMALL, TEXT_MUTED).key("job").class("job"));
                        }
                        b.with(El::row().key("traits").gap(4.0).class("traits"), |b| {
                            for icon in &m.icons {
                                b.icon(icon, 13.0, TEXT_MUTED);
                            }
                        });
                    });
                })
                .clicked
                {
                    asks.push(Ask::Edit(Edit::Pick(i)));
                }
                if v.members.len() > 1 {
                    let close = b.ui.drawings.named("icon.ui.close");
                    let name = format!("Remove {}", m.name);
                    let el = El::row()
                        .key("remove")
                        .size(24.0, 24.0)
                        .fixed()
                        .center()
                        .margin(0.0, 0.0, 8.0, 0.0)
                        .opacity(if hovered { 1.0 } else { 0.0 })
                        .access(Kind::Button, "")
                        .named(&name)
                        .class("remove")
                        .sense(FOCUSABLE);
                    if b.with(el, |b| {
                        if let Some(id) = close {
                            b.add(El::icon(id, 12.0, TEXT_MUTED));
                        }
                    })
                    .clicked
                    {
                        asks.push(Ask::Edit(Edit::Remove(i)));
                    }
                }
            });
        }
        if v.members.len() < v.max_members {
            let plus = b.ui.drawings.named("icon.ui.plus");
            let dashes = dashed(b, "add", "setup.add");
            let el = El::row()
                .key("add")
                .gap(8.0)
                .pad(12.0)
                .align(AlignItems::CENTER)
                .look(Look::fill(GLASS_MENU, RADIUS_MD).shadow(SHADOW_SM))
                .access(Kind::Button, "Add member")
                .class("add")
                .sense(FOCUSABLE);
            if b.with(el, |b| {
                if let Some(id) = dashes {
                    b.add(El::new().key("dashes").cover().through().look(Look {
                        paint: Paint::Mask(id),
                        color: rgb(0x1d2230, 0.28),
                        ..Look::NONE
                    }));
                }
                if let Some(id) = plus {
                    b.add(El::icon(id, 16.0, PILL_INK));
                }
                b.add(El::text("Add member", Style::new(14.0, 650), PILL_INK).key("w"));
            })
            .clicked
            {
                asks.push(Ask::Edit(Edit::Add));
            }
        }
        if let Some(savings) = &v.savings {
            b.add(El::spacer());
            let el = El::column()
                .key("savings")
                .gap(2.0)
                .pad_xy(12.0, 10.0)
                .look(
                    Look::fill(GLASS_MENU, RADIUS_MD)
                        .border(1.0, GLASS_MENU_BORDER)
                        .shadow(SHADOW_SM),
                )
                .tip("What the grown-ups have put by from their work over the years")
                .class("savings");
            b.with(el, |b| {
                b.add(
                    El::text("SAVINGS", EYEBROW, TEXT_MUTED)
                        .key("e")
                        .class("eyebrow"),
                );
                b.add(El::text(savings, SAVINGS, TEXT).key("b"));
                b.add(
                    El::text(
                        "Buys your home; what's left comes along to spend.",
                        SMALL,
                        TEXT_MUTED,
                    )
                    .key("hint")
                    .wrapped()
                    .class("hint small"),
                );
            });
        }
    });
}

fn stage(b: &mut Build, c: &mut Creator, asks: &mut Vec<Ask>) {
    let id = b.id_of("stage");
    c.stage = b.rect(id);
    let el = El::column()
        .key("stage")
        .grow()
        .min_w(0.0)
        .min_h(0.0)
        .align(AlignItems::CENTER)
        .justify(JustifyContent::FLEX_END)
        .class("stage")
        .sense(sense::CLICK | sense::DRAG);
    let staged = c.staged;
    let r = b.with(el, |b| {
        if staged {
            let mut img = El::new().key("picture").cover();
            img.look = Look {
                paint: Paint::Image {
                    id: CREATOR_IMAGE,
                    uv: [0.0, 0.0, 1.0, 1.0],
                },
                color: [1.0; 4],
                ..Look::NONE
            };
            b.add(img.through());
        }
        // The framing (`SimStage`'s `.zoom`): body or face.
        let zoom = El::column()
            .key("zoom")
            .absolute(None, Some(6.0), Some(6.0), None)
            .gap(2.0)
            .pad(4.0)
            .look(glass())
            .role("group")
            .named("Framing")
            .class("zoom glass");
        b.with(zoom, |b| {
            for (words, icon, on, to) in [
                ("Body", "icon.ui.body", !c.face_framed, 0.0),
                ("Face", "icon.ui.face", c.face_framed, 1.0),
            ] {
                let icon = b.ui.drawings.named(icon);
                let el = El::row()
                    .key(words)
                    .gap(6.0)
                    .h(32.0)
                    .pad_xy(10.0, 0.0)
                    .align(AlignItems::CENTER)
                    .look(if on {
                        Look::fill(SURFACE, RADIUS_SM).shadow(SHADOW_SM)
                    } else {
                        Look::NONE
                    })
                    .access(Kind::Button, words)
                    .attr("aria-pressed", on.to_string())
                    .class(if on { "on" } else { "" })
                    .sense(FOCUSABLE);
                let ink = if on { TEXT } else { TEXT_MUTED };
                if b.with(el, |b| {
                    if let Some(id) = icon {
                        b.add(El::icon(id, 16.0, ink));
                    }
                    b.add(El::text(words, Style::new(13.0, 600), ink).key("w"));
                })
                .clicked
                {
                    asks.push(Ask::Zoom(to));
                }
            }
        });
        // (`Drag to turn · scroll to zoom`, gone 5 s after the stage came: from 3.5 s it fades.)
        if staged {
            let since = b.now() - *c.shown_at.get_or_insert(b.now());
            let opacity = (1.0 - ((since - 3500.0) / 1500.0)).clamp(0.0, 1.0) as f32;
            if opacity > 0.0 {
                let hint = El::text(
                    "Drag to turn · scroll to zoom",
                    Style::new(12.0, 550),
                    TEXT_INVERSE,
                )
                .key("drag-hint")
                .absolute(None, Some(12.0), None, None)
                .align_self(AlignSelf::CENTER)
                .pad_xy(12.0, 5.0)
                .bg(rgb(0x141828, 0.42), RADIUS_PILL)
                .opacity(opacity)
                .through()
                .class("hint");
                b.add(hint);
            }
        }
        nameplate(b, c, asks);
    });
    c.drag = r.drag;
    c.double = r.double;
}

fn nameplate(b: &mut Build, c: &Creator, asks: &mut Vec<Ask>) {
    let v = &c.view;
    let el = El::column()
        .key("nameplate")
        .max_w(460.0)
        .gap(8.0)
        .pad_ltrb(18.0, 12.0, 18.0, 14.0)
        .align(AlignItems::CENTER)
        .look(glass())
        .class("nameplate glass");
    b.with(el, |b| {
        b.with(
            El::row()
                .key("h2")
                .gap(8.0)
                .wrap()
                .justify(JustifyContent::CENTER),
            |b| {
                b.add(El::text(&v.name, NAMEPLATE, TEXT).key("name").leading(1.15));
                b.add(
                    El::text(&v.family, Style::new(26.0, 500), TEXT_MUTED)
                        .key("family")
                        .leading(1.15),
                );
            },
        );
        if !v.chips.is_empty() {
            let row = El::row()
                .key("chips")
                .wrap()
                .gap(6.0)
                .justify(JustifyContent::CENTER)
                .class("chips");
            b.with(row, |b| {
                for (icon, label, perk) in &v.chips {
                    let (ink, fill) = if *perk {
                        (WARN_INK, PERK_SOFT)
                    } else {
                        (ACCENT, ACCENT_SOFT)
                    };
                    let el = El::row()
                        .key(label.as_str())
                        .gap(6.0)
                        .pad_xy(10.0, 5.0)
                        .align(AlignItems::CENTER)
                        .bg(fill, RADIUS_PILL)
                        .class(if *perk { "chip perk" } else { "chip" });
                    b.with(el, |b| {
                        b.icon(icon, 14.0, ink);
                        b.add(El::text(label, Style::new(12.0, 600), ink).key("w"));
                    });
                }
            });
        }
        let dice = b.ui.drawings.named("icon.ui.dice");
        if b.button(
            Button::new(&v.randomize)
                .tone(Tone::Plain)
                .with_icon(dice)
                .class("btn randomize"),
        )
        .clicked
        {
            asks.push(Ask::Edit(Edit::Randomize));
        }
    });
}

fn editor(b: &mut Build, c: &mut Creator, asks: &mut Vec<Ask>) {
    let (tab, bonds_tab) = (c.view.tab, c.view.bonds_tab);
    let el = El::column()
        .key("editor")
        .w(460.0)
        .fixed()
        .min_h(0.0)
        .pad(8.0)
        .look(glass())
        .class("editor glass");
    b.with(el, |b| {
        let tabs = El::row()
            .key("tabs")
            .gap(2.0)
            .pad(3.0)
            .bg(HAIRLINE, RADIUS_MD)
            .role("tablist")
            .class("tabs");
        b.with(tabs, |b| {
            for (i, t) in TABS.iter().enumerate() {
                if i == 4 && !bonds_tab {
                    continue;
                }
                let on = i == tab;
                // (`flex: 1`: every tab as wide, whatever its words.)
                let el = El::text(t, Style::new(14.0, 600), if on { TEXT } else { TEXT_MUTED })
                    .key(*t)
                    .grow()
                    .min_w(0.0)
                    .style(|s| s.flex_basis = crate::layout::taffy::Dimension::length(0.0))
                    .h(34.0)
                    .centered()
                    .pad_ltrb(0.0, 8.0, 0.0, 0.0)
                    .look(if on {
                        Look::fill(SURFACE, RADIUS_SM).shadow(SHADOW_SM)
                    } else {
                        Look::NONE
                    })
                    .access(Kind::Button, t)
                    .role("tab")
                    .attr("aria-selected", on.to_string())
                    .class(if on { "active" } else { "" })
                    .sense(FOCUSABLE);
                if b.add(el).clicked {
                    asks.push(Ask::Edit(Edit::Tab(i)));
                }
            }
        });
        let pane = El::column()
            .key(("pane", tab))
            .gap(20.0)
            .pad_ltrb(10.0, 16.0, 10.0, 10.0)
            .class("pane");
        b.scroll(pane, |b| match tab {
            0 => identity(b, c, asks),
            1 => look(b, c, asks),
            2 => traits(b, &c.view, asks),
            4 => bonds(b, c, asks),
            _ => perks(b, &c.view, asks),
        });
    });
}

/// A field of the editor (`.field`): its eyebrow, then what is inside.
fn field(b: &mut Build, title: &str, inside: impl FnOnce(&mut Build)) {
    let el = El::column().key(("field", title)).gap(8.0).class("field");
    b.with(el, |b| {
        if !title.is_empty() {
            b.add(
                El::text(&title.to_uppercase(), EYEBROW, TEXT_MUTED)
                    .key("eyebrow")
                    .class("eyebrow"),
            );
        }
        inside(b);
    });
}

fn hint(b: &mut Build, words: &str, warn: bool) {
    // (The shipped face has no "→": "›" stands in.)
    let words = &words.replace('→', "›");
    b.add(
        El::text(words, SMALL, if warn { WARN_INK } else { TEXT_MUTED })
            .key(("hint", words))
            .wrapped()
            .leading(1.5)
            .class(if warn {
                "hint small warn"
            } else {
                "hint small"
            }),
    );
}

/// A pill (`.pill`, `.on` when chosen): a radio or a toggle. Whether it was pressed.
fn pill(b: &mut Build, words: &str, icon: Option<&str>, on: bool, radio: bool) -> bool {
    let (ink, look) = if on {
        (
            ACCENT,
            Look::fill(ACCENT_SOFT, RADIUS_PILL).border(1.5, ACCENT),
        )
    } else {
        (
            TEXT_MUTED,
            Look::fill(SURFACE, RADIUS_PILL).border(1.5, HAIRLINE),
        )
    };
    let mut el = El::row()
        .key(("pill", words))
        .gap(6.0)
        .h(32.0)
        .pad_xy(12.0, 0.0)
        .align(AlignItems::CENTER)
        .look(look)
        .access(Kind::Button, words)
        .class(if on { "pill on" } else { "pill" })
        .sense(FOCUSABLE);
    el = if radio {
        el.role("radio").attr("aria-checked", on.to_string())
    } else {
        el.attr("aria-pressed", on.to_string())
    };
    b.with(el, |b| {
        if let Some(icon) = icon {
            b.icon(icon, 14.0, ink);
        }
        b.add(El::text(words, PILL, ink).key("w"));
    })
    .clicked
}

/// A row of pills (`.chips-row`).
fn pills(b: &mut Build, label: &str, inside: impl FnOnce(&mut Build)) {
    let el = El::row()
        .key(("pills", label))
        .wrap()
        .gap(6.0)
        .role("radiogroup")
        .named(label)
        .class("chips-row");
    b.with(el, inside);
}

/// A slider with its scale under it (`.slider`: low, the label, high).
fn slider(
    b: &mut Build,
    label: &str,
    low: &str,
    high: &str,
    value: f64,
    range: (f64, f64, f64),
) -> Option<f64> {
    let mut v = value;
    let mut changed = false;
    b.with(
        El::column()
            .key(("slider", label))
            .min_w(0.0)
            .gap(4.0)
            .class("slider"),
        |b| {
            changed = b.slider(label, &mut v, range.0, range.1, range.2);
            b.with(
                El::row()
                    .key("scale")
                    .justify(JustifyContent::SPACE_BETWEEN)
                    .class("scale"),
                |b| {
                    // (`font-size: 12px` at the line's normal height: 1.2 of it.)
                    b.add(El::text(low, SMALL, TEXT_MUTED).key("lo").leading(1.2));
                    if !label.is_empty() {
                        b.add(
                            El::text(label, Style::new(12.0, 600), TEXT)
                                .key("b")
                                .leading(1.2),
                        );
                    }
                    b.add(El::text(high, SMALL, TEXT_MUTED).key("hi").leading(1.2));
                },
            );
        },
    );
    changed.then_some(v)
}

/// A small icon button (`.btn` with an icon alone, `padding: 0 12px`; named for the mirror and its tip).
fn icon_button(b: &mut Build, icon: &str, name: &str, disabled: bool) -> bool {
    let icon = b.ui.drawings.named(icon);
    let mut el = El::row()
        .key(("icon-button", name))
        .h(40.0)
        .pad_xy(12.0, 0.0)
        .fixed()
        .align(AlignItems::CENTER)
        .look(crate::kit::theme::surface())
        .access(Kind::Button, "")
        .named(name)
        .tip(name)
        .class("btn");
    el = if disabled {
        el.attr("disabled", "").opacity(0.45)
    } else {
        el.sense(FOCUSABLE)
    };
    b.with(el, |b| {
        if let Some(id) = icon {
            b.add(El::icon(id, 18.0, TEXT));
        }
    })
    .clicked
        && !disabled
}

fn identity(b: &mut Build, c: &mut Creator, asks: &mut Vec<Ask>) {
    let v = &c.view;
    field(b, "First name", |b| {
        b.with(El::row().key("row").gap(8.0).class("row"), |b| {
            let mut name = v.first_name.clone();
            b.with(El::new().key("name").grow(), |b| {
                if b.field(
                    Field::new("First name")
                        .placeholder("Name")
                        .max(16)
                        .class("input"),
                    &mut name,
                )
                .changed
                {
                    asks.push(Ask::Edit(Edit::Name(name)));
                }
            });
            if icon_button(b, "icon.ui.dice", "Random name", false) {
                asks.push(Ask::Edit(Edit::RandomName));
            }
        });
    });
    if !v.stages.is_empty() {
        field(b, "Age", |b| {
            let options: Vec<(&str, bool)> =
                v.stages.iter().map(|(l, _)| (l.as_str(), false)).collect();
            let mut chosen = v.stages.iter().position(|s| s.1).unwrap_or(usize::MAX);
            if b.segmented("Life stage", &options, &mut chosen, false) {
                asks.push(Ask::Edit(Edit::Stage(chosen)));
            }
            b.with(
                El::row()
                    .key("age-row")
                    .gap(8.0)
                    .align(AlignItems::CENTER)
                    .class("age-row"),
                |b| {
                    let mut typed = c
                        .age_typed
                        .clone()
                        .unwrap_or_else(|| client_base::js::number_to_string(v.age));
                    let mut done = None;
                    b.with(El::new().key("age").w(64.0).fixed(), |b| {
                        let t = b.field(
                            Field::new("Age in years").kind("number").class("input age"),
                            &mut typed,
                        );
                        // (Taken when typed, Enter or the field left, not each key: 45 to 52 passes through 5, which
                        // would drop a job.)
                        if t.changed {
                            done = Some(None);
                        }
                        if t.submitted || (!t.focused && c.age_typed.is_some()) {
                            if let Ok(n) = typed.trim().parse::<f64>() {
                                asks.push(Ask::Edit(Edit::Age(n.clamp(v.ages.0, v.ages.1))));
                            }
                            done = Some(Some(()));
                        }
                    });
                    match done {
                        Some(Some(())) => c.age_typed = None,
                        Some(None) => c.age_typed = Some(typed),
                        None => {}
                    }
                    b.add(
                        El::text("years old", BODY, TEXT_MUTED)
                            .key("w")
                            .class("hint"),
                    );
                },
            );
        });
    }
    if let Some(w) = &v.work {
        field(b, "Work", |b| {
            b.with(El::column().key("work").gap(6.0).class("work"), |b| {
                let fields: Vec<&str> = w.fields.iter().map(String::as_str).collect();
                let mut i = w.field;
                if b.select("Field of work", &fields, &mut i) {
                    asks.push(Ask::Edit(Edit::Field(i)));
                }
                if !w.tracks.is_empty() {
                    let tracks: Vec<&str> = w.tracks.iter().map(String::as_str).collect();
                    let mut i = w.track;
                    if b.select("Career", &tracks, &mut i) {
                        asks.push(Ask::Edit(Edit::Track(i)));
                    }
                    let levels: Vec<&str> = w.levels.iter().map(String::as_str).collect();
                    let mut i = w.level;
                    if b.select("Position", &levels, &mut i) {
                        asks.push(Ask::Edit(Edit::Level(i)));
                    }
                }
            });
            hint(b, &w.hint, false);
        });
    }
    if !v.genders.is_empty() {
        field(b, "Gender", |b| {
            let options: Vec<(&str, bool)> =
                v.genders.iter().map(|(l, _)| (l.as_str(), false)).collect();
            let mut chosen = v.genders.iter().position(|g| g.1).unwrap_or(usize::MAX);
            if b.segmented("Gender", &options, &mut chosen, false) {
                asks.push(Ask::Edit(Edit::Gender(chosen)));
            }
        });
        if v.adult {
            field(b, "Attracted to", |b| {
                b.with(
                    El::row()
                        .key("chips-row")
                        .wrap()
                        .gap(6.0)
                        .class("chips-row"),
                    |b| {
                        for (i, (icon, label, on)) in v.attraction.iter().enumerate() {
                            if pill(b, label, Some(icon), *on, false) {
                                asks.push(Ask::Edit(Edit::Attraction(i)));
                            }
                        }
                    },
                );
                hint(b, &v.attraction_hint, false);
            });
        } else {
            hint(
                b,
                "Who they fall for is a question for when they grow up.",
                false,
            );
        }
    }
    field(b, "Voice", |b| {
        pills(b, "Voice", |b| {
            if pill(b, "Own", None, v.own_voice.1, true) {
                asks.push(Ask::Edit(Edit::Voice(None)));
            }
            for (name, on) in &v.voices {
                if pill(b, name, None, *on, true) {
                    asks.push(Ask::Edit(Edit::Voice(Some(name.clone()))));
                }
            }
        });
        use client_base::voices::{
            VOICE_RANGE_DEPTH as D, VOICE_RANGE_PITCH as P, VOICE_RANGE_SPEED as S,
        };
        if let Some(x) = slider(b, "Pitch", "Lower", "Higher", v.pitch, (P[0], P[1], 0.01)) {
            asks.push(Ask::Edit(Edit::Pitch(x)));
        }
        if let Some(x) = slider(b, "Speed", "Slower", "Faster", v.speed, (S[0], S[1], 0.01)) {
            asks.push(Ask::Edit(Edit::Speed(x)));
        }
        if let Some(x) = slider(
            b,
            "Depth",
            "Smaller",
            "Larger",
            v.depth,
            (2.0 - D[1], 2.0 - D[0], 0.01),
        ) {
            asks.push(Ask::Edit(Edit::Depth(x)));
        }
        b.with(El::row().key("hear-row").gap(8.0).class("row"), |b| {
            let speak = b.ui.drawings.named("icon.ui.speed1");
            b.with(El::new().key("hear").grow(), |b| {
                if b.button(
                    Button::new(&c.hear)
                        .tone(Tone::Plain)
                        .with_icon(speak)
                        .disabled(c.hearing)
                        .wide()
                        .class("btn hear"),
                )
                .clicked
                    && !c.hearing
                {
                    asks.push(Ask::Hear);
                }
            });
            if icon_button(b, "icon.ui.dice", "Random voice", false) {
                asks.push(Ask::Edit(Edit::RandomVoice));
            }
            if icon_button(b, "icon.ui.undo", "Default voice", !v.voice_changed) {
                asks.push(Ask::Edit(Edit::ResetVoice));
            }
        });
        if v.baby {
            hint(
                b,
                "Babies don't talk yet: this is how they'll sound as a child.",
                false,
            );
        }
        if !c.voice_note.is_empty() {
            hint(b, &c.voice_note, false);
        }
    });
    b.add(
        El::text(&v.traits_hint, BODY, TEXT_MUTED)
            .key("traits-hint")
            .wrapped()
            .leading(1.5)
            .class("hint"),
    );
}

/// A row of colour swatches (`.swatches`, a radio group).
fn swatches(b: &mut Build, label: &str, list: &[Pick], key: Swatch, asks: &mut Vec<Ask>) {
    let el = El::row()
        .key(("swatches", label))
        .wrap()
        .gap(8.0)
        .role("radiogroup")
        .named(label)
        .class("swatches");
    b.with(el, |b| {
        for (colour, on) in list {
            let name = format!("{label} {colour}");
            let el = El::new()
                .key(colour.as_str())
                .size(34.0, 34.0)
                .fixed()
                .look(Look::fill(hex(colour), 17.0).border(1.0, rgb(0, 0.08)))
                .access(Kind::Button, "")
                .named(&name)
                .role("radio")
                .attr("aria-checked", on.to_string())
                .class(if *on { "swatch selected" } else { "swatch" })
                .sense(FOCUSABLE);
            let r = b.with(el, |b| {
                if *on {
                    // (`0 0 0 2px surface, 0 0 0 4px accent`.)
                    b.add(
                        El::new()
                            .key("ring")
                            .absolute(Some(-4.0), Some(-4.0), Some(-4.0), Some(-4.0))
                            .look(Look::fill(CLEAR, 21.0).border(2.0, ACCENT))
                            .through(),
                    );
                    b.add(
                        El::new()
                            .key("gap")
                            .absolute(Some(-2.0), Some(-2.0), Some(-2.0), Some(-2.0))
                            .look(Look::fill(CLEAR, 19.0).border(2.0, SURFACE))
                            .through(),
                    );
                }
            });
            if r.clicked && !*on {
                asks.push(Ask::Edit(Edit::Swatch(key, colour.clone())));
            }
        }
    });
}

/// Garments as pills (a radio group).
fn garments(
    b: &mut Build,
    label: &str,
    list: &[(String, String, bool)],
    key: Garment,
    asks: &mut Vec<Ask>,
) {
    pills(b, label, |b| {
        for (part, words, on) in list {
            if pill(b, words, None, *on, true) && !*on {
                asks.push(Ask::Edit(Edit::Garment(key, part.clone())));
            }
        }
    });
}

fn look(b: &mut Build, c: &mut Creator, asks: &mut Vec<Ask>) {
    let v = &c.view;
    field(b, "Skin tone", |b| {
        swatches(b, "Skin tone", &v.skin, Swatch::Skin, asks)
    });
    field(b, "Eyes", |b| {
        swatches(b, "Eye colour", &v.eyes, Swatch::Eyes, asks)
    });
    field(b, "", |b| {
        let mut mask = c.face_groups.unwrap_or(1);
        let all_mask = (1u8 << FACE_GROUPS.len()).saturating_sub(1);
        let all_open = mask == all_mask;
        b.with(
            El::row()
                .key("face-head")
                .align(AlignItems::CENTER)
                .justify(JustifyContent::SPACE_BETWEEN)
                .class("pane-head"),
            |b| {
                b.add(
                    El::text("FACE", EYEBROW, TEXT_MUTED)
                        .key("e")
                        .class("eyebrow"),
                );
                b.with(El::row().key("row").gap(8.0).class("row"), |b| {
                    if b.button(
                        Button::new(if all_open { "Collapse" } else { "All" })
                            .small()
                            .tone(Tone::Ghost),
                    )
                    .clicked
                    {
                        mask = if all_open { 1 } else { all_mask };
                    }
                    if icon_button(b, "icon.ui.dice", "Random face", false) {
                        asks.push(Ask::Edit(Edit::RollFace));
                    }
                    if icon_button(b, "icon.ui.undo", "Even face", !v.face_changed) {
                        asks.push(Ask::Edit(Edit::ResetFace));
                    }
                });
            },
        );
        for (gi, g) in FACE_GROUPS.iter().enumerate() {
            let bit = 1u8 << gi;
            let open = mask & bit != 0;
            let prefix = if open { "▾" } else { "▸" };
            let header = El::row()
                .key(("group", g.name))
                .gap(6.0)
                .pad_xy(6.0, 4.0)
                .align(AlignItems::CENTER)
                .justify(JustifyContent::SPACE_BETWEEN)
                .bg(if open { CLEAR } else { HAIRLINE }, RADIUS_SM)
                .access(Kind::Button, g.name)
                .attr("aria-expanded", open.to_string())
                .class("face-group")
                .sense(FOCUSABLE);
            if b.with(header, |b| {
                b.add(El::text(
                    &format!("{prefix} {}", g.name),
                    Style::new(12.0, 600),
                    if open { TEXT } else { TEXT_MUTED },
                ));
                b.add(El::text(
                    &format!("{}", g.channels.len()),
                    Style::new(11.0, 500),
                    TEXT_MUTED,
                ));
            })
            .clicked
            {
                mask ^= bit;
            }
            if open {
                b.with(
                    El::new()
                        .key(("grid", g.name))
                        .grid(2)
                        .gap(10.0)
                        .class("face-grid"),
                    |b| {
                        for ch in g.channels {
                            let now = v
                                .face
                                .iter()
                                .find(|(c, _)| *c == ch.id)
                                .map_or(0.0, |f| f.1);
                            if let Some(x) =
                                slider(b, ch.label, ch.low, ch.high, now, (-1.0, 1.0, 0.05))
                            {
                                asks.push(Ask::Edit(Edit::Face(ch.id, x)));
                            }
                        }
                    },
                );
            }
        }
        c.face_groups = Some(mask);
        if v.baby {
            hint(
                b,
                "A baby's face is still round: more of this shows as they grow.",
                false,
            );
        }
    });
    field(b, "Hair", |b| {
        pills(b, "Hairstyle", |b| {
            for (style, words, on) in &v.hair {
                if pill(b, words, None, *on, true) && !*on {
                    asks.push(Ask::Edit(Edit::Hair(*style)));
                }
            }
        });
        swatches(b, "Hair colour", &v.hair_colour, Swatch::Hair, asks);
        if let Some(beard) = v.beard {
            pills(b, "Facial hair", |b| {
                if pill(b, "Clean-shaven", None, !beard, true) {
                    asks.push(Ask::Edit(Edit::Beard(false)));
                }
                if pill(b, "Beard", None, beard, true) {
                    asks.push(Ask::Edit(Edit::Beard(true)));
                }
            });
        }
    });
    field(b, "Top", |b| {
        garments(b, "Top", &v.tops, Garment::Top, asks);
        swatches(b, "Top colour", &v.body, Swatch::Body, asks);
    });
    field(b, "Bottom", |b| {
        garments(b, "Bottom", &v.bottoms, Garment::Bottom, asks);
        swatches(
            b,
            "Bottom colour",
            &v.bottom_colour,
            Swatch::BottomColor,
            asks,
        );
        if v.skirt_hint {
            hint(
                b,
                "Babies wear a romper in their top's colour: the skirt is for when they're older.",
                false,
            );
        }
    });
    field(b, "Shoes", |b| {
        garments(b, "Shoes", &v.shoes, Garment::Shoes, asks);
        swatches(b, "Shoe colour", &v.shoes_colour, Swatch::ShoesColor, asks);
    });
    field(b, "Height", |b| {
        if let Some(x) = slider(b, "Height", "Shorter", "Taller", v.height, (0.9, 1.1, 0.01)) {
            asks.push(Ask::Edit(Edit::Height(x)));
        }
    });
    field(b, "Build", |b| {
        if let Some(x) = slider(b, "Build", "Slimmer", "Broader", v.build, (0.85, 1.2, 0.01)) {
            asks.push(Ask::Edit(Edit::Build(x)));
        }
    });
}

/// Trait or perk cards, two a row (`.cards`). Whether a card was pressed, its id.
fn cards(b: &mut Build, list: &[Card]) -> Option<String> {
    let mut pressed = None;
    b.with(
        El::new().key("cards").grid(2).gap(8.0).class("cards"),
        |b| {
            for card in list {
                let look = if card.selected {
                    Look::fill(rgb(0xeff2fe, 1.0), RADIUS_MD)
                        .border(1.5, ACCENT)
                        .shadow(SHADOW_SM)
                } else {
                    Look::fill(SURFACE, RADIUS_MD).shadow(SHADOW_SM)
                };
                let mut el = El::column()
                    .key(card.id.as_str())
                    .min_w(0.0)
                    .gap(4.0)
                    .pad(12.0)
                    .align(AlignItems::FLEX_START)
                    .look(look)
                    .access(Kind::Button, &card.label)
                    .tip(&card.desc)
                    .class(if card.selected {
                        "card selected"
                    } else {
                        "card"
                    });
                el = if card.disabled {
                    el.attr("disabled", "").opacity(0.45)
                } else {
                    el.sense(FOCUSABLE)
                };
                let r = b.with(el, |b| {
                    let icon = El::new()
                        .key("icon")
                        .size(34.0, 34.0)
                        .fixed()
                        .center()
                        .margin(0.0, 0.0, 0.0, 4.0)
                        .bg(SURFACE_MUTED, 10.0)
                        .class("card-icon");
                    b.with(icon, |b| b.icon(&card.icon, 20.0, ACCENT));
                    b.with(El::row().key("b").gap(6.0).align(AlignItems::CENTER), |b| {
                        b.add(El::text(&card.label, STRONG, TEXT).key("label"));
                        if let Some(cost) = card.cost {
                            b.add(
                                El::text(
                                    &client_base::js::number_to_string(cost),
                                    Style::new(11.0, 600),
                                    WARN_INK,
                                )
                                .key("cost")
                                .pad_xy(7.0, 1.0)
                                .bg(COST_SOFT, RADIUS_PILL)
                                .class("cost"),
                            );
                        }
                    });
                    b.add(
                        El::text(&card.desc, SMALL, TEXT_MUTED)
                            .key("desc")
                            .wrapped()
                            .leading(1.4)
                            .class("desc"),
                    );
                });
                if r.clicked && !card.disabled {
                    pressed = Some(card.id.clone());
                }
            }
        },
    );
    pressed
}

fn traits(b: &mut Build, v: &View, asks: &mut Vec<Ask>) {
    b.with(
        El::row()
            .key("head")
            .align(AlignItems::CENTER)
            .justify(JustifyContent::SPACE_BETWEEN)
            .class("pane-head"),
        |b| {
            b.with(El::row().key("count").gap(0.0), |b| {
                b.add(El::text(&v.trait_count.to_string(), STRONG, TEXT).key("n"));
                b.add(El::text(&format!(" / {} traits", v.max_traits), BODY, TEXT).key("of"));
            });
            b.add(
                El::text(&format!("Pick at least {}", v.min_traits), BODY, TEXT_MUTED)
                    .key("min")
                    .class("muted"),
            );
        },
    );
    if let Some(id) = cards(b, &v.traits) {
        asks.push(Ask::Edit(Edit::Trait(id)));
    }
}

fn perks(b: &mut Build, v: &View, asks: &mut Vec<Ask>) {
    b.with(
        El::row()
            .key("head")
            .align(AlignItems::CENTER)
            .justify(JustifyContent::SPACE_BETWEEN)
            .class("pane-head"),
        |b| {
            b.with(El::row().key("left").gap(0.0), |b| {
                let left = client_base::js::number_to_string(v.perk_points - v.spent);
                b.add(El::text(&left, STRONG, TEXT).key("n"));
                b.add(
                    El::text(&format!(" of {} points left", v.perk_points), BODY, TEXT).key("of"),
                );
            });
            b.with(El::row().key("points").gap(4.0).class("points"), |b| {
                for i in 0..v.perk_points as usize {
                    let used = (i as f64) < v.spent;
                    b.add(
                        El::new()
                            .key(i)
                            .size(18.0, 8.0)
                            .fixed()
                            .bg(if used { WARN } else { HAIRLINE }, RADIUS_PILL)
                            .class(if used { "used" } else { "" }),
                    );
                }
            });
        },
    );
    if let Some(id) = cards(b, &v.perks) {
        asks.push(Ask::Edit(Edit::Perk(id)));
    }
}

fn bonds(b: &mut Build, c: &Creator, asks: &mut Vec<Ask>) {
    let v = &c.view;
    b.add(
        El::text(&v.bonds_hint, BODY, TEXT_MUTED)
            .key("hint")
            .wrapped()
            .leading(1.5)
            .class("hint"),
    );
    for row in &v.bonds {
        let el = El::column()
            .key(("bond", row.uid.as_str()))
            .gap(8.0)
            .pad(12.0)
            .look(Look::fill(SURFACE, RADIUS_MD).shadow(SHADOW_SM))
            .class("field bond");
        b.with(el, |b| {
            b.with(
                El::row()
                    .key("head")
                    .gap(10.0)
                    .align(AlignItems::CENTER)
                    .class("bond-head"),
                |b| {
                    let face = c.faces.get(row.index).copied().flatten();
                    crate::screens::live::portrait(b, face, &row.name, None, 36.0);
                    b.add(El::text(&row.name, STRONG, TEXT).key("b"));
                },
            );
            let label = format!("Bond with {}", row.name);
            let el = El::row()
                .key("pick")
                .wrap()
                .gap(6.0)
                .role("radiogroup")
                .named(&label)
                .class("bond-pick");
            b.with(el, |b| {
                for (value, words) in &row.options {
                    let on = *value == row.chosen;
                    if pill(b, words, None, on, false) && !on {
                        asks.push(Ask::Edit(Edit::Bond(row.uid.clone(), value.clone())));
                    }
                }
            });
            if let Some(w) = &row.warning {
                hint(b, w, true);
            }
            if let Some((note, warn)) = &row.note {
                hint(b, note, *warn);
            }
        });
    }
}
