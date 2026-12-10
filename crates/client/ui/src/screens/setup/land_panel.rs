//! Step 1's head and choices (the world's code, the places, the land's size and shape) and step 2's streets.

use super::*;

/// A field with a button at its end (`.name-field`).
fn name_field(key: &'static str, bad: bool, class: &str) -> El {
    El::row()
        .key(key)
        .gap(2.0)
        // (Its hairline is in the box, as the browser's `border` is: a pixel each side.)
        .pad_ltrb(4.0, 1.0, 4.0, 1.0)
        .align(AlignItems::CENTER)
        .w_full()
        .look(
            Look::fill(rgb(0xffffff, 0.62), RADIUS_MD)
                .border(1.0, if bad { BAD } else { HAIRLINE }),
        )
        .class(class)
}

/// Step 1's head: the world's code (typed, copied, rolled) and the land's line.
pub(super) fn land_head(b: &mut Build, s: &mut Setup) {
    sub(b, "World code");
    let class = if s.bad {
        "name-field code-field bad"
    } else {
        "name-field code-field"
    };
    // (Today's `.name-field`: a surface at 62 % and a hairline, the field bare in it, its buttons at its end.)
    let field = name_field("code-field", s.bad, class).pad_ltrb(12.0, 1.0, 4.0, 1.0);
    b.with(field, |b| {
        let mut value = s.typed.clone().unwrap_or_else(|| s.code.clone());
        b.with(El::new().key("code").grow().min_w(0.0), |b| {
            let typed = b.field(
                Field::new("World code")
                    .class("code")
                    .style(Style::new(16.0, 650).mono())
                    // (A code is ~15 letters; a pasted page would be measured letter by letter.)
                    .max(64)
                    .bare(),
                &mut value,
            );
            if typed.changed {
                s.typed = Some(value.clone());
                s.bad = false;
            }
            if typed.cancelled {
                s.typed = None;
                s.bad = false;
            } else if (typed.submitted || !typed.focused)
                && let Some(text) = s.typed.take()
            {
                // (Enter, or the field left with something typed: `change`.)
                s.asks.push(Ask::Code(text));
            }
        });
        // (`.copy`: 34 px high, 8 px either side, 12.5 px words.)
        let copy = El::row()
            .key("copy")
            .h(34.0)
            .pad_xy(8.0, 0.0)
            .fixed()
            .align(AlignItems::CENTER)
            .access(Kind::Button, "Copy")
            .tip("Copy the code")
            .class("btn ghost copy")
            .sense(FOCUSABLE);
        let copied = b.with(copy, |b| {
            b.add(El::text("Copy", Style::new(12.5, 650), EYEBROW_INK).key("words"));
        });
        if copied.clicked {
            s.asks.push(Ask::Copy);
        }
        let dice = b.ui.drawings.named("icon.ui.dice").unwrap_or(0);
        if b.button(
            Button::icon(dice, "Another land")
                .tip("Another land")
                .class("btn ghost roll"),
        )
        .clicked
        {
            s.asks.push(Ask::Another);
        }
    });
    hint(
        b,
        if s.bad {
            "Not a code: type a number, or paste a code such as river-mhs-k2x9q."
        } else {
            "A number or a code makes the world as generated, and its people. Your own changes to the land and the town are not in it."
        },
    );
    let tagline = s.tagline.clone();
    lede(b, &tagline);
}

/// Steps 2 and 3's head: the town's name (typed or rolled) and its line.
pub(super) fn name_head(b: &mut Build, s: &mut Setup) {
    // (`.name-field input`: 22 px, 750, bare in the field's surface.)
    let field = name_field("name-field", false, "name-field").pad_ltrb(12.0, 1.0, 4.0, 1.0);
    b.with(field, |b| {
        let placeholder = if s.ready { "" } else { "Naming the town…" };
        b.with(El::new().key("name").grow().min_w(0.0), |b| {
            if b.field(
                Field::new("Town name")
                    .placeholder(placeholder)
                    .max(24)
                    .style(Style::new(22.0, 750))
                    .bare(),
                &mut s.name,
            )
            .changed
            {
                s.asks.push(Ask::TownName(s.name.clone()));
            }
        });
        let dice = b.ui.drawings.named("icon.ui.dice").unwrap_or(0);
        if b.button(
            Button::icon(dice, "Another name")
                .tip("Another name")
                .class("btn ghost roll"),
        )
        .clicked
        {
            s.asks.push(Ask::RollName);
        }
    });
    let tagline = s.tagline.clone();
    lede(b, &tagline);
}

/// The place grid's columns beside the world: arrows go across by one (wrapping round), up and down by a row.
const ROW: usize = 3;

/// The place grid's columns on a canvas `canvas` wide: `ROW`, else (stacked) as many as `repeat(auto-fill,
/// minmax(68px, 1fr))` with 4 px gaps fits across the stacked panel (all nine at the narrow layout's widest).
pub(super) fn place_columns(canvas: f32, step: Step) -> usize {
    if !stacked(canvas, step) {
        return ROW;
    }
    let inner = canvas - STACKED_PAD[0] - STACKED_PAD[2] - 2.0 - 2.0 * PAD;
    (((inner + 4.0) / 72.0).floor() as usize).max(1)
}

/// Where an arrow key goes from place `at` of `n` in a grid `row` across (None: off the grid, or not an arrow).
pub fn place_key(key: &str, at: usize, n: usize, row: usize) -> Option<usize> {
    let step: i64 = match key {
        "ArrowRight" => 1,
        "ArrowLeft" => -1,
        "ArrowDown" => row as i64,
        "ArrowUp" => -(row as i64),
        _ => return None,
    };
    if step.abs() == 1 {
        return Some((at as i64 + step).rem_euclid(n as i64) as usize);
    }
    usize::try_from(at as i64 + step).ok().filter(|t| *t < n)
}

/// Step 1's choices: the place, the land's size, hills and woods; or (Shape the land) the brushes. A switch between
/// the two first.
pub(super) fn land_panel(b: &mut Build, s: &mut Setup) {
    let switch = El::column()
        .key("switch")
        .pad_ltrb(PAD, 12.0, PAD, 10.0)
        .class("switch");
    b.with(switch, |b| {
        let mut chosen = usize::from(s.shape.on);
        let shapeless = s.figures.is_empty();
        if b.segmented_at(
            "Panel",
            &[("Land", false), ("Shape the land", shapeless)],
            &mut chosen,
            true,
            13.0,
        ) {
            s.asks.push(Ask::Shape(chosen == 1));
        }
    });
    if s.shape.on {
        return shape_panel(b, s);
    }
    let row = place_columns(b.canvas()[0], s.step);
    let narrow = row != ROW;
    group(b, "Place", true, |b| {
        let grid = El::new()
            .key("places")
            .grid(row as u16)
            .gap(if narrow { 4.0 } else { 6.0 })
            .role("radiogroup")
            .named("Place")
            .attr("data-columns", row.to_string())
            .class("places");
        let mut picked = None;
        b.with(grid, |b| {
            for (i, (label, _)) in s.places.iter().enumerate() {
                let on = i == s.place;
                // (Today's: white and ringed in the accent when chosen, else the surface at 40 %.)
                let look = if on {
                    Look::fill(SURFACE, RADIUS_MD).border(1.5, rgb(0x5b7cfa, 0.55))
                } else {
                    Look::fill(rgb(0xffffff, 0.4), RADIUS_MD)
                };
                let item = El::column()
                    .key(i)
                    .gap(4.0)
                    .pad_xy(if narrow { 0.0 } else { 4.0 }, 6.0)
                    .align(AlignItems::CENTER)
                    .look(look)
                    .access(Kind::Button, label)
                    .role("radio")
                    .attr("aria-checked", on.to_string())
                    .attr("tabindex", if on { "0" } else { "-1" })
                    .class(if on { "place on" } else { "place" })
                    .sense(FOCUSABLE | sense::KEYS);
                let glyph = place_glyph(b, i);
                let ink = if on { ACCENT } else { EYEBROW_INK };
                let r = b.with(item, |b| {
                    let well = El::new()
                        .key("glyph")
                        .size(50.0, 30.0)
                        .fixed()
                        .center()
                        .bg(if on { ACCENT_SOFT } else { SURFACE_MUTED }, RADIUS_SM)
                        .class("glyph");
                    b.with(well, |b| {
                        if let Some(d) = glyph {
                            b.add(El::icon(d, 38.0, ink).h(25.0));
                        }
                    });
                    let words = El::text(
                        label,
                        Style::new(if narrow { 11.0 } else { 12.0 }, 600),
                        if on { ACCENT } else { TEXT_STRONG },
                    );
                    b.add(words.key("label").cut().class("label"));
                });
                if r.clicked {
                    picked = Some(i);
                }
                if let Some(to) = r
                    .key
                    .as_deref()
                    .and_then(|k| place_key(k, i, s.places.len(), row))
                {
                    picked = Some(to);
                    let id = b.id_of(to);
                    b.focus(Some(id));
                }
            }
        });
        if let Some(i) = picked.filter(|i| *i != s.place) {
            s.asks.push(Ask::Place(i));
        }
        let blurb = s.places.get(s.place).map_or("", |p| p.1);
        b.add(
            El::text(
                blurb,
                Style {
                    weight: 550,
                    ..SMALL
                },
                TEXT_MUTED,
            )
            .key("blurb")
            // (Two lines kept for it, `min-height: 2lh`: the options under it don't jump as places change.)
            .min_h(2.0 * 12.5 * 1.4)
            .wrapped()
            .leading(1.4)
            .class("blurb"),
        );
    });
    group(b, "Your land", false, |b| {
        options(b, &s.land, &mut s.asks);
        hint(
            b,
            "The town and its villages are laid on it in the next step.",
        );
    });
}

/// The nine places' glyphs, in `WORLD_KINDS`' order as `Setup::places` lists them: SVG path
/// data in a 48 × 32 box, stroked 2 wide with round ends.
const PLACE_GLYPHS: [&str; 9] = [
    // Countryside: rolling hills, a church and a tree on them, a lane winding up. (Each arc with its own letter: the
    // rasteriser stops at one that repeats the last's.)
    "M2 18c6-5 13-6 20-3M22 15c7-4 16-4 24 0M9 15v-4h4v4M9 11l2-5 2 5M38 13V11M35 8a3 3 0 1 1 6 0a3 3 0 1 1-6 0M2 27h44M22 27c-1-2 0-4 3-5s3-3 1-4",
    // Farmland.
    "M6 27V15l9-7 9 7v12M11 27v-6h8v6M30 27V9a4 4 0 0 1 8 0v18M2 27h44M38 18h6M41 15v12",
    // Seaside.
    "M14 17V9l6-5 6 5v8M4 21c3-2 5-2 8 0s5 2 8 0 5-2 8 0 5 2 8 0 5-2 8 0M4 27c3-2 5-2 8 0s5 2 8 0 5-2 8 0 5 2 8 0 5-2 8 0",
    // Lakeside.
    "M8 23c0-4 7-6 16-6s16 2 16 6-7 5-16 5-16-1-16-5zM14 23h8M28 25h4M38 15V7M38 7l-4 6h8z",
    // River valley: a humpbacked bridge over the water.
    "M2 17c10-7 34-7 44 0M2 21c10-5 34-5 44 0M15 27c0-4 4-6 9-6s9 2 9 6M2 27c2 0 3-1 5-1s3 1 5 1M36 27c2 0 3-1 5-1s3 1 5 1",
    // Mountains.
    "M2 27 16 7l8 11 6-7 16 16zM12 13l4 3 3-3M27 15l3 2 3-2",
    // Forest.
    "M10 27V21M10 21l-6 0 6-9 6 9zM10 14l-4 0 4-7 4 7zM24 27V19M24 19h-7l7-12 7 12zM38 27V21M38 21h-6l6-9 6 9zM38 14h-4l4-7 4 7zM2 27h44",
    // Heath: a tor on the moor's brow, tufts of heather.
    "M2 21c5-4 11-6 17-7M28 14c7 1 13 3 18 7M19 14v-3h3V8h5v3h2v3zM6 27l-1-4M8 27v-5M10 27l1-4M22 27l-1-3M24 27v-4M26 27l1-3M38 27l-1-4M40 27v-5M42 27l1-4",
    // Island: a lighthouse, the sea all round.
    "M8 23c2-6 8-9 16-9s14 3 16 9M2 27c3-2 5-2 8 0s5 2 8 0 5-2 8 0 5 2 8 0 5-2 8 0M2 23h3M43 23h3M21 14l1-8h4l1 8M21 6h6M24 6V3",
];

/// Place `i`'s glyph among the interface's drawings (named the first time it is asked for).
fn place_glyph(b: &mut Build, i: usize) -> Option<u32> {
    let d = PLACE_GLYPHS.get(i)?;
    let name = format!("setup.place.{i}");
    Some(b.ui.drawings.named(&name).unwrap_or_else(|| {
        let mut drawing = crate::kit::path::Drawing::new([0.0, 0.0, 48.0, 32.0]);
        drawing.stroke(*d, TEXT, 2.0);
        b.ui.drawings.name(&name, drawing)
    }))
}

/// The layout or the town in a line (`.hint.summary`).
pub(super) fn summary(b: &mut Build, s: &Setup) {
    let words = if s.summary.is_empty() {
        " "
    } else {
        s.summary.as_str()
    };
    b.add(
        El::text(
            words,
            Style {
                weight: 550,
                ..SMALL
            },
            TEXT_MUTED,
        )
        .key("summary")
        .wrapped()
        .leading(1.4)
        .attr("data-summary", "")
        .class("hint summary"),
    );
}

/// The question asked before a choice throws the player's work away (`SetupConfirm`, in `.asked` over the panel's
/// choices): what goes, then its no and its yes (`.btn.small`, the yes in red).
pub(super) fn asked(b: &mut Build, s: &mut Setup) {
    let Some(q) = s.asked.clone() else { return };
    let el = El::column()
        .key("confirm")
        .gap(8.0)
        // (`padding: 10px 12px` inside the glass' 1 px border.)
        .pad_xy(13.0, 11.0)
        .margin(PAD, 12.0, PAD, 10.0)
        .look(glass_menu())
        .role("alertdialog")
        .named("Your changes to the town")
        .class("confirm menu-glass")
        .enter(Move::RISE);
    let mut answer = None;
    b.with(el, |b| {
        b.add(
            El::text(&q.text, Style::new(12.5, 550), TEXT_STRONG)
                .key("text")
                .wrapped()
                .leading(1.4)
                .access(Kind::Box, &q.text),
        );
        let row = El::row()
            .key("row")
            .gap(6.0)
            .justify(JustifyContent::FLEX_END)
            .class("row");
        b.with(row, |b| {
            if b.button(Button::new(&q.no).small().class("btn small"))
                .clicked
            {
                answer = Some(false);
            }
            let yes = Button::new(&q.yes)
                .small()
                .tone(Tone::DangerSolid)
                .class("btn small danger");
            if b.button(yes).clicked {
                answer = Some(true);
            }
        });
    });
    if let Some(a) = answer {
        s.asks.push(Ask::Answer(a));
    }
}

/// Step 2's choices: the town and the villages, another layout, the town moved.
pub(super) fn streets_panel(b: &mut Build, s: &mut Setup) {
    asked(b, s);
    group(b, "Your town's layout", true, |b| {
        summary(b, s);
        options(b, &s.town, &mut s.asks);
        if !s.ruled_out.is_empty() {
            let words = s.ruled_out.clone();
            hint(b, &words);
        }
        let dice = b.ui.drawings.named("icon.ui.dice");
        b.with(button_row("row"), |b| {
            let again = Button::new("Propose again")
                .with_icon(dice)
                .disabled(s.making.is_some())
                .class("btn");
            if row_button(b, again) {
                s.asks.push(Ask::ProposeAgain);
            }
            let icon = b.ui.drawings.named("icon.ui.move");
            let class = if s.moving { "btn on" } else { "btn" };
            let mover = Button::new("Move the town")
                .with_icon(icon)
                .pressed(s.moving)
                .on(s.moving)
                .disabled(s.making.is_some() || s.figures.is_empty())
                .class(class);
            if row_button(b, mover) {
                s.asks.push(Ask::MoveTown);
            }
        });
        // (Clear all and Clear zones are the editor's edits.)
        if let Some(e) = &mut s.editor {
            let off = e.off || s.making.is_some();
            let trash = b.ui.drawings.named("icon.ui.trash");
            let eraser = b.ui.drawings.named("icon.ui.eraser");
            b.with(button_row("clear"), |b| {
                let all = Button::new("Clear all")
                    .with_icon(trash)
                    .disabled(off)
                    .tip("Every road, village and zone gone: bare land")
                    .class("btn");
                if row_button(b, all) {
                    e.asks.push(super::super::editor::EditAsk::ClearAll);
                }
                let zones = Button::new("Clear zones")
                    .with_icon(eraser)
                    .disabled(off || !e.zoned)
                    .tip("Every zone gone, the streets kept")
                    .class("btn");
                if row_button(b, zones) {
                    e.asks.push(super::super::editor::EditAsk::ClearZones);
                }
            });
        }
        if s.moving {
            let words = "Click the land where the town should go. Esc leaves it where it is.";
            b.add(
                El::text(words, SMALL, TEXT_MUTED)
                    .key("moving")
                    .wrapped()
                    .leading(1.4)
                    .access(Kind::Box, words)
                    .role("status")
                    .class("hint"),
            );
        }
    });
    editor_slot(b, s);
}
