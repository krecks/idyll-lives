//! The land brushes' palette (RUST-PLAN.md 4.3 "Town editor and land", U-07E; today's `LandPalette.svelte`): the tools
//! in four groups, the brush's size (1 to 120 m on a log scale) and strength (a mountain's height instead), one line
//! of what the tool does or why the last stroke stopped, Undo, Redo and "Reset the land" (asked first). Down step 1's
//! side panel (`row` false) or across Build mode's dock (`row`: `LandTools`). The mirror's classes are today's
//! (`.palette`, `.group`, `.tool`, `.slider`, `.value`, `.hint`), as `land.mjs` reads them.

use crate::a11y::Kind;
use crate::kit::path::Drawing;
use crate::kit::theme::*;
use crate::kit::widgets::FOCUSABLE;
use crate::kit::{Build, El};
use crate::layout::Look;
use crate::layout::taffy::{AlignItems, JustifyContent};
use crate::paint::{Color, rgb};
use crate::text::Style;
use client_logic::land_tools::BrushState;

/// The panel's padding (`--pad`).
const PAD: f32 = 18.0;
const EYEBROW_INK: Color = rgb(0x4a5163, 1.0);

/// What the palette shows: the brush in hand, the editor's stacks, whether the land can be put back, why the last
/// stroke stopped (None: the tool's own line), "Reset the land" asked; across a dock (`row`) or down a panel.
pub struct Palette<'a> {
    pub brush: BrushState,
    pub can_undo: bool,
    pub can_redo: bool,
    pub can_reset: bool,
    pub hint: Option<&'a str>,
    pub confirming: bool,
    pub row: bool,
    /// Its own Undo and Redo (the game's dock has them in its head instead).
    pub undo_redo: bool,
}

/// What the palette asked for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PaletteAsk {
    Brush(BrushState),
    Undo,
    Redo,
    Reset,
}

/// The land brushes' groups' tones (`LandPalette`'s `--tone`, `--tone-soft`): Shape, Water, Cover, Mountains.
const TONES: [(u32, f32); 4] = [
    (0xb07a2e, 0.14),
    (0x2f86c4, 0.13),
    (0x4f9a3a, 0.14),
    (0x6c6fa8, 0.15),
];
/// The sliders' fill (`--land`).
const LAND: Color = rgb(0x3f8f5a, 1.0);

/// A land tool's glyph (`LandPalette`'s, in a 24 × 24 box, stroked 1.8 wide with round ends).
fn tool_glyph(t: client_logic::land_tools::LandTool) -> &'static str {
    use client_logic::land_tools::LandTool as T;
    match t {
        T::Raise => "M2.5 20h19M4 20c2.5-6 13.5-6 16 0M12 13V4M8.8 7.2 12 4l3.2 3.2",
        T::Lower => "M2.5 11H6c1.5 7 10.5 7 12 0h3.5M12 3v8M8.8 7.8 12 11l3.2-3.2",
        T::Smooth => {
            "M2.5 9c2-3 4-3 6 0s4 3 6 0 4-3 7 0M2.5 17c2-1.2 4-1.2 6 0s4 1.2 6 0 4-1.2 7 0"
        }
        T::Flatten => "M2.5 18h19M8 4v8M5 9l3 3 3-3M16 4v8M13 9l3 3 3-3",
        T::Lake => {
            "M3 14c0-3.5 4-5.5 9-5.5s9 2 9 5.5-4 5.5-9 5.5-9-2-9-5.5zM8.5 14h4M13.5 16.5h2.5M12 2.5c1.6 2 2.5 3.3 2.5 4.4a2.5 2.5 0 0 1-5 0c0-1.1.9-2.4 2.5-4.4z"
        }
        T::River => "M6 2.5c4 4-3 7 1 11s1 8 1 8M15 2.5c4 4-3 7 1 11s1 8 1 8",
        T::Dry => "M12 3.5c3.2 4 5 6.8 5 9.5a5 5 0 0 1-10 0c0-2.7 1.8-5.5 5-9.5zM4 21 20 5",
        T::Woods => "M8 21v-4M8 17H3.5L8 8l4.5 9zM16.5 21v-3M16.5 18h-4l4-8.5 4 8.5zM2.5 21h19",
        T::Meadow => {
            "M4 21c0-3 .8-5 2-6.5M7 21c0-2.4-.3-4.4-1.4-6M12 21v-6.5M12 11.5a2 2 0 1 0 0-4a2 2 0 0 0 0 4zM17 21c0-3 1-4.6 2.5-5.6M20 21c-.3-2-1-3.3-2.2-4.2M2.5 21h19"
        }
        T::Fields => "M2.5 20 6.5 7h15l-4 13zM7.5 20l3.5-13M12.5 20 16 7M4.6 13.5h14.8",
        T::Clear => "M7.5 19.5h13M5 16l7.5-10 6 4.5-6.5 9H8zM9.2 10.4l6 4.5",
        T::Peak => "M2.5 20 10 7l3.5 6 2-3L21.5 20zM7.6 11.2l2.4 1.4 2.2-1.6",
        T::Range => "M1.5 20 6 12l2.5 3.5L13 6l3 5.5 1.5-2.5 5 11zM10.6 10.6 13 12l2-1.4",
        T::Level => "M2.5 20h19M4.5 20c2.5-4 5-6 7.5-6s5 2 7.5 6M12 3v7M8.8 6.8 12 10l3.2-3.2",
    }
}

/// A land tool's glyph among the interface's drawings (named the first time it is asked for).
fn tool_icon(b: &mut Build, t: client_logic::land_tools::LandTool) -> u32 {
    let name = format!("setup.land.{}", t.name());
    b.ui.drawings.named(&name).unwrap_or_else(|| {
        let mut drawing = Drawing::new([0.0, 0.0, 24.0, 24.0]);
        drawing.stroke(tool_glyph(t), TEXT, 1.8);
        b.ui.drawings.name(&name, drawing)
    })
}

/// An arrow drawn the first time it is asked for (`name`: its drawing's, `d`: SVG path data in a 24 × 24 box).
fn arrow(b: &mut Build, name: &str, d: &str) -> u32 {
    b.ui.drawings.named(name).unwrap_or_else(|| {
        let mut drawing = Drawing::new([0.0, 0.0, 24.0, 24.0]);
        drawing.stroke(d, TEXT, 1.8);
        b.ui.drawings.name(name, drawing)
    })
}

/// A small ghost button (`.btn.ghost.small`): 30 px high, its icon (mirrored for Redo) and words at 12.5 px.
fn small_button(
    b: &mut Build,
    label: &str,
    icon: Option<u32>,
    disabled: bool,
    tip: &str,
    class: &str,
    danger: bool,
) -> bool {
    let (ink, look) = if danger {
        (TEXT_INVERSE, Look::fill(BAD, RADIUS_MD))
    } else {
        (TEXT, Look::NONE)
    };
    let mut el = El::row()
        .key(("small", label))
        .gap(5.0)
        .h(30.0)
        .pad_xy(10.0, 0.0)
        .fixed()
        .align(AlignItems::CENTER)
        .look(look)
        .access(Kind::Button, label)
        .class(class);
    if !tip.is_empty() {
        el = el.tip(tip);
    }
    el = if disabled {
        el.attr("disabled", "").opacity(0.45)
    } else {
        el.sense(FOCUSABLE)
    };
    b.with(el, |b| {
        if let Some(icon) = icon {
            b.add(El::icon(icon, 14.0, ink).key("icon"));
        }
        b.add(El::text(label, Style::new(12.5, 600), ink).key("label"));
    })
    .clicked
        && !disabled
}

/// The palette (see the file's comment); what was asked of it this frame.
pub fn palette(b: &mut Build, p: &mut Palette) -> Vec<PaletteAsk> {
    use client_logic::land_tools::{
        HEIGHTS, LAND_GROUPS, has_height, has_strength, size_at, size_of, size_range, size_text,
        slider_at, tool_info,
    };
    let mut asks = Vec::new();
    let mut brush = p.brush;
    let row = p.row;
    let palette = if row {
        El::row().align(AlignItems::FLEX_START)
    } else {
        El::column()
    }
    .key("palette")
    .gap(12.0)
    .class(if row { "palette row" } else { "palette column" });
    b.with(palette, |b| {
        let groups = if row {
            El::row().fixed()
        } else {
            El::column().gap(10.0)
        };
        b.with(groups.key("groups").class("groups"), |b| {
            for (g, group) in LAND_GROUPS.iter().enumerate() {
                let (tone, soft) = TONES[g];
                let ink = rgb(tone, 1.0);
                // (The panel's `.group`: 12 px over, the pad either side, 14 under; a hairline over all but the first.)
                // (Across the dock: side by side, 9 px either side, a hairline before all but the first.)
                let section = El::column()
                    .key(group.label)
                    .min_w(0.0)
                    .named(group.label)
                    .class(&format!("group {}", group.label.to_lowercase()));
                let section = if row {
                    section
                        .gap(5.0)
                        .pad_ltrb(if g > 0 { 9.0 } else { 0.0 }, 0.0, 9.0, 0.0)
                } else {
                    section.gap(8.0).pad_ltrb(PAD, 12.0, PAD, 14.0)
                };
                b.with(section, |b| {
                    if g > 0 {
                        let rule = if row {
                            El::new()
                                .absolute(Some(0.0), Some(0.0), None, Some(0.0))
                                .w(1.0)
                        } else {
                            El::new()
                                .absolute(Some(0.0), Some(0.0), Some(0.0), None)
                                .h(1.0)
                        };
                        b.add(rule.key("rule").bg(HAIRLINE, 0.0));
                    }
                    b.add(
                        El::text(
                            &group.label.to_uppercase(),
                            Style::new(10.5, 650),
                            EYEBROW_INK,
                        )
                        .key("eyebrow")
                        .access(Kind::Box, group.label)
                        .class("eyebrow"),
                    );
                    let tools = if row { El::row() } else { El::new().grid(4) }
                        .key("tools")
                        .gap(3.0)
                        .role("radiogroup")
                        .named(&format!("{} tools", group.label))
                        .class("tools");
                    b.with(tools, |b| {
                        for t in group.tools {
                            let on = brush.tool == t.id;
                            let icon = tool_icon(b, t.id);
                            let item = El::column()
                                .key(t.label)
                                .gap(3.0)
                                .pad_ltrb(2.0, 5.0, 2.0, 4.0)
                                .min_w(0.0)
                                .align(AlignItems::CENTER)
                                .access(Kind::Button, t.label)
                                .role("radio")
                                .attr("aria-checked", on.to_string())
                                .tip(&format!("{}: {}", t.label, t.does))
                                .class(if on { "tool on" } else { "tool" })
                                .sense(FOCUSABLE);
                            let item = if row { item.w(52.0) } else { item };
                            let r = b.with(item, |b| {
                                if on {
                                    // (White, ringed in its tone 3 px out: `box-shadow: 0 0 0 3px`.)
                                    let ring = |key, inset: f32, look| {
                                        El::new()
                                            .key(key)
                                            .absolute(
                                                Some(inset),
                                                Some(inset),
                                                Some(inset),
                                                Some(inset),
                                            )
                                            .look(look)
                                    };
                                    b.add(ring(
                                        "ring",
                                        -3.0,
                                        Look::fill(rgb(tone, soft), RADIUS_SM + 3.0),
                                    ));
                                    b.add(ring(
                                        "fill",
                                        0.0,
                                        Look::fill(SURFACE, RADIUS_SM).border(1.0, rgb(tone, 0.35)),
                                    ));
                                }
                                let badge = El::new()
                                    .key("badge")
                                    .size(36.0, 30.0)
                                    .fixed()
                                    .center()
                                    .bg(if on { ink } else { rgb(tone, soft) }, 9.0)
                                    .class("badge");
                                b.with(badge, |b| {
                                    b.add(El::icon(icon, 22.0, if on { SURFACE } else { ink }));
                                });
                                b.add(
                                    El::text(
                                        t.label,
                                        Style::new(11.0, 650),
                                        if on { ink } else { TEXT_MUTED },
                                    )
                                    .key("label")
                                    .cut()
                                    .class("label"),
                                );
                            });
                            if r.clicked {
                                brush.tool = t.id;
                            }
                        }
                    });
                });
            }
        });
        let side = El::column().key("side").gap(9.0).min_w(0.0).class("side");
        // (Across the dock: the rest of its width, a hairline before it.)
        let side = if row {
            side.grow().pad_ltrb(10.0, 0.0, 0.0, 0.0)
        } else {
            side
        };
        b.with(side, |b| {
            if row {
                b.add(
                    El::new()
                        .key("rule")
                        .absolute(Some(0.0), Some(0.0), None, Some(0.0))
                        .w(1.0)
                        .bg(HAIRLINE, 0.0),
                );
            }
            let range = size_range(brush.tool);
            let size = size_of(&brush);
            b.with(El::column().key("sliders").gap(6.0).class("sliders"), |b| {
                let row = |key: &'static str, off: bool| {
                    El::row()
                        .key(key)
                        .gap(8.0)
                        .align(AlignItems::CENTER)
                        .opacity(if off { 0.5 } else { 1.0 })
                        .class(if off { "slider off" } else { "slider" })
                };
                let name = |b: &mut Build, words: &str| {
                    b.add(
                        El::text(words, Style::new(12.0, 600), TEXT)
                            .key("name")
                            .w(62.0)
                            .fixed()
                            .class("name"),
                    );
                };
                let value = |b: &mut Build, words: &str| {
                    let el = El::row()
                        .key("value")
                        .w(58.0)
                        .fixed()
                        .justify(JustifyContent::FLEX_END)
                        .access(Kind::Box, words)
                        .class("value tabular");
                    b.with(el, |b| {
                        b.add(
                            El::text(words, Style::new(11.5, 600).tabular(), TEXT_MUTED).key(words),
                        );
                    });
                };
                b.with(row("size", false), |b| {
                    name(b, "Size");
                    let mut at = slider_at(size, range);
                    b.with(El::new().key("input").grow().min_w(0.0), |b| {
                        if b.slider_in("Size", &mut at, [0.0, 1.0, 0.001], LAND) {
                            let g = client_logic::land_tools::group_of(brush.tool) as usize;
                            brush.sizes[g] = size_at(at, range);
                        }
                    });
                    value(b, &size_text(size));
                });
                if has_height(brush.tool) {
                    b.with(row("height", false), |b| {
                        name(b, "Height");
                        b.with(El::new().key("input").grow().min_w(0.0), |b| {
                            b.slider_in(
                                "Height",
                                &mut brush.height,
                                [HEIGHTS.min, HEIGHTS.max, 1.0],
                                LAND,
                            );
                        });
                        value(b, &format!("{} m", brush.height));
                    });
                } else {
                    let on = has_strength(brush.tool);
                    b.with(row("strength", !on), |b| {
                        name(b, "Strength");
                        b.with(El::new().key("input").grow().min_w(0.0), |b| {
                            b.slider_in("Strength", &mut brush.strength, [0.05, 1.0, 0.05], LAND);
                        });
                        let words = if on {
                            format!("{}%", (brush.strength * 100.0).round())
                        } else {
                            "—".into()
                        };
                        value(b, &words);
                    });
                }
            });
            // One line of what the tool does, or why the last stroke stopped (two lines kept for it).
            let (info, _) = tool_info(brush.tool);
            let (words, ink) = match p.hint {
                Some(h) => (h, rgb(0xa3552c, 1.0)),
                None => (info.does, TEXT_MUTED),
            };
            let line = format!("{} {words}", info.label);
            let hint = El::row()
                .key(("hint", p.hint.is_some()))
                .gap(3.0)
                .min_h(if row { 0.0 } else { 2.0 * 12.0 * 1.4 })
                .align(AlignItems::FLEX_START)
                .access(Kind::Box, &line)
                .class(if p.hint.is_some() {
                    "hint warn"
                } else {
                    "hint"
                });
            b.with(hint, |b| {
                b.add(
                    El::text(info.label, Style::new(12.0, 650), TEXT_STRONG)
                        .key("b")
                        .leading(1.4)
                        .fixed(),
                );
                b.add(
                    El::text(words, Style::new(12.0, 400), ink)
                        .key("words")
                        .wrapped()
                        .leading(1.4)
                        .grow()
                        .min_w(0.0),
                );
            });
            let actions = El::row()
                .key("actions")
                .gap(4.0)
                .align(AlignItems::CENTER)
                .class("actions");
            b.with(actions, |b| {
                if p.undo_redo {
                    let undo = Some(arrow(
                        b,
                        "setup.land.undo",
                        "M9 14 4 9l5-5M4 9h10.5a5.5 5.5 0 0 1 0 11H11",
                    ));
                    if small_button(
                        b,
                        "Undo",
                        undo,
                        !p.can_undo,
                        "Undo the last stroke (Ctrl+Z / ⌘Z)",
                        "btn ghost small",
                        false,
                    ) {
                        asks.push(PaletteAsk::Undo);
                    }
                    // (Today's undo arrow turned about, `.mirror`.)
                    let redo = Some(arrow(
                        b,
                        "setup.land.redo",
                        "M15 14 20 9l-5-5M20 9H9.5a5.5 5.5 0 0 0 0 11H13",
                    ));
                    if small_button(
                        b,
                        "Redo",
                        redo,
                        !p.can_redo,
                        "Redo (Ctrl+Shift+Z / ⌘⇧Z)",
                        "btn ghost small",
                        false,
                    ) {
                        asks.push(PaletteAsk::Redo);
                    }
                }
                b.add(El::new().key("gap").grow());
                if p.confirming {
                    let ask = El::row()
                        .key("confirm")
                        .gap(4.0)
                        .role("group")
                        .named("Reset the land?")
                        .class("confirm");
                    b.with(ask, |b| {
                        if small_button(b, "Reset all", None, false, "", "btn small danger", true) {
                            p.confirming = false;
                            asks.push(PaletteAsk::Reset);
                        }
                        if small_button(b, "Keep", None, false, "", "btn ghost small", false) {
                            p.confirming = false;
                        }
                    });
                } else if small_button(
                    b,
                    "Reset the land",
                    None,
                    !p.can_reset,
                    "Put the land back as it was",
                    "btn ghost small reset",
                    false,
                ) {
                    p.confirming = true;
                }
            });
        });
    });
    if brush != p.brush {
        p.brush = brush;
        asks.push(PaletteAsk::Brush(brush));
    }
    asks
}
