//! Step 5's homes to choose from, the chips and figures under the stage, and the way on.

use super::*;

/// Step 5's homes as a list (`ChooseHome`'s `.homes` listbox) under a header that opens and closes it (open, and
/// first in the panel, on a narrow canvas): a building's flats under its name, each home a row to choose, its price
/// and whether it is too dear; the row under the pointer looks at its home on the stage.
pub(super) fn homes_list(b: &mut Build, s: &mut Setup, narrow: bool) {
    let h = &s.home;
    if h.rows.is_empty() {
        return;
    }
    let open = narrow || s.homes_open.unwrap_or(false);
    let (mut asked, mut hovered) = (None, None);
    if !narrow {
        b.add(
            El::new()
                .key("rule-list")
                .h(1.0)
                .w_full()
                .fixed()
                .bg(HAIRLINE, 0.0),
        );
    }
    let el = El::column()
        .key("list")
        .gap(8.0)
        .pad_ltrb(PAD, 12.0, PAD, 14.0)
        .class("group list");
    b.with(el, |b| {
        let toggle = El::row()
            .key("toggle")
            .gap(8.0)
            .pad_xy(0.0, 4.0)
            .margin(0.0, -4.0, 0.0, -4.0)
            .align(AlignItems::CENTER)
            .access(Kind::Button, "")
            .named(&h.list)
            .attr("aria-expanded", open.to_string())
            .attr("aria-controls", "home-list")
            .class("toggle")
            .sense(FOCUSABLE);
        let r = b.with(toggle, |b| {
            if let Some(id) = chevron(b, open) {
                b.add(El::icon(id, 14.0, TEXT_STRONG).key("chevron"));
            }
            b.add(
                El::text(&h.list.to_uppercase(), EYEBROW, EYEBROW_INK)
                    .key("eyebrow")
                    .grow()
                    .class("eyebrow"),
            );
            b.add(
                El::text(
                    &h.rows.len().to_string(),
                    Style::new(12.0, 700),
                    TEXT_STRONG,
                )
                .key("count")
                .pad_xy(8.0, 1.0)
                .bg(rgb(0x1d2230, 0.07), RADIUS_PILL)
                .class("count"),
            );
        });
        if r.clicked && !narrow {
            asked = Some(Ask::HomesOpen(!open));
        }
        if !open {
            return;
        }
        let list = El::column()
            .key("homes")
            .gap(1.0)
            .pad(3.0)
            .bg(rgb(0x1d2230, 0.04), RADIUS_MD)
            .role("listbox")
            .named("Homes to choose from")
            .attr("id", "home-list")
            .class("homes");
        let rows = |b: &mut Build| {
            let mut to = None;
            for (i, r) in h.rows.iter().enumerate() {
                if let Some(building) = &r.building {
                    b.add(
                        El::text(building, Style::new(11.0, 700), TEXT_MUTED)
                            .key(("building", r.key.as_str()))
                            .pad_ltrb(9.0, 8.0, 9.0, 2.0)
                            .role("presentation")
                            .class("building"),
                    );
                }
                let on = r.key == h.chosen;
                let id = b.id_of(r.key.as_str());
                let lit = !on && b.held(id).0;
                let class = format!(
                    "option{}{}{}",
                    if r.dear { " dear" } else { "" },
                    if r.own { " own" } else { "" },
                    if r.unit { " unit" } else { "" }
                );
                let fill = if on {
                    ACCENT
                } else if lit {
                    rgb(0xffffff, 0.75)
                } else {
                    CLEAR
                };
                let row = El::row()
                    .key(r.key.as_str())
                    .gap(9.0)
                    .pad_ltrb(if r.unit { 18.0 } else { 9.0 }, 6.0, 9.0, 6.0)
                    .align(AlignItems::CENTER)
                    .bg(fill, RADIUS_MD - 3.0)
                    .access(Kind::Button, "")
                    .role("option")
                    .named(format!("{} {}", r.title, r.price).trim())
                    .attr("aria-selected", on.to_string())
                    .attr("data-home", r.key.clone())
                    .class(&class)
                    .sense(FOCUSABLE | sense::KEYS);
                let (ink, small) = if on {
                    (TEXT_INVERSE, rgb(0xffffff, 0.85))
                } else {
                    (TEXT_STRONG, TEXT_MUTED)
                };
                let pressed = b.with(row, |b| {
                    // (A home for sale amber, one too dear a stone ring, their own the home's blue.)
                    let dot = El::new().key("dot").size(9.0, 9.0).fixed();
                    b.add(if r.own {
                        dot.bg(rgb(0x5b7cfa, 1.0), 4.5)
                    } else if r.dear {
                        dot.bg(CLEAR, 4.5).border(1.5, rgb(0xaaa498, 1.0))
                    } else {
                        dot.bg(rgb(0xffc761, 1.0), 4.5)
                    });
                    b.with(
                        El::column().key("addr").grow().min_w(0.0).class("addr"),
                        |b| {
                            b.add(
                                El::text(
                                    &r.title,
                                    Style {
                                        line: 1.2,
                                        ..Style::new(13.0, 700)
                                    },
                                    ink,
                                )
                                .key("t")
                                .cut(),
                            );
                            b.add(
                                El::text(
                                    &r.sub,
                                    Style {
                                        line: 1.2,
                                        ..Style::new(11.0, 400)
                                    },
                                    small,
                                )
                                .key("s")
                                .cut(),
                            );
                        },
                    );
                    b.with(
                        El::column()
                            .key("price")
                            .fixed()
                            .align(AlignItems::FLEX_END)
                            .class("price"),
                        |b| {
                            let price_ink = if r.dear && !on { TEXT_MUTED } else { ink };
                            if !r.price.is_empty() {
                                b.add(
                                    El::text(
                                        &r.price,
                                        Style {
                                            line: 1.2,
                                            ..Style::new(13.0, 650).tabular()
                                        },
                                        price_ink,
                                    )
                                    .key("p"),
                                );
                            }
                            if r.dear {
                                b.add(
                                    El::text(
                                        "too dear",
                                        Style {
                                            line: 1.2,
                                            ..Style::new(11.0, 650)
                                        },
                                        small,
                                    )
                                    .key("d"),
                                );
                            }
                        },
                    );
                });
                if pressed.clicked && !on {
                    asked = Some(Ask::Home(r.key.clone()));
                }
                if pressed.hovered || pressed.focused {
                    hovered = Some(r.slot);
                }
                // (The keys go along the list, as the listbox's: the row reached looked at on the stage.)
                let step: isize = match pressed.key.as_deref() {
                    Some("ArrowDown") => 1,
                    Some("ArrowUp") => -1,
                    Some("PageDown") => 8,
                    Some("PageUp") => -8,
                    Some("Home") => -(i as isize),
                    Some("End") => (h.rows.len() - 1 - i) as isize,
                    _ => 0,
                };
                if step != 0 {
                    to = Some((i as isize + step).clamp(0, h.rows.len() as isize - 1) as usize);
                }
            }
            if let Some(to) = to {
                let id = b.id_of(h.rows[to].key.as_str());
                b.focus(Some(id));
                hovered = Some(h.rows[to].slot);
            }
        };
        // (Its own scroll up to 320 px beside the world; as long as the panel lets it be on a narrow canvas.)
        if narrow {
            b.with(list, rows);
        } else {
            b.scroll(list.max_h(320.0), rows);
        }
        hint(b, "↑ ↓ look along the list · Enter choose");
    });
    ROW_HOVER.set(hovered);
    s.asks.extend(asked);
}

/// The list's chevron (`icon.ui.chevron` turned: right while the list is closed, down while it is open).
fn chevron(b: &mut Build, open: bool) -> Option<u32> {
    let (name, d) = if open {
        ("setup.chevron.down", "m6 9 6 6 6-6")
    } else {
        ("setup.chevron.right", "m9 6 6 6-6 6")
    };
    Some(b.ui.drawings.named(name).unwrap_or_else(|| {
        let mut drawing = Drawing::new([0.0, 0.0, 24.0, 24.0]);
        drawing.stroke(d, TEXT, 1.8);
        b.ui.drawings.name(name, drawing)
    }))
}

/// Under step 5's stage (`ChooseHome`'s `.below`, at the stage's bottom left): the chips that glide to the whole world,
/// the main town and each village (each with its homes lit), the choice of which homes are lit, and the legend (not
/// on a narrow canvas). The tags keep clear of it.
pub(super) fn below(b: &mut Build, s: &mut Setup) {
    let h = &s.home;
    if h.areas.is_empty() && h.rows.is_empty() {
        return;
    }
    let narrow = b.canvas()[0] <= STACKED;
    let mut asks = Vec::new();
    let el = El::column()
        .key("below")
        .absolute(Some(0.0), None, None, Some(0.0))
        .style(|st| st.max_size.width = crate::layout::taffy::LengthPercentageAuto::percent(1.0))
        .gap(8.0)
        .align(AlignItems::FLEX_START)
        .class("below")
        .enter(Move::RISE);
    let r = b.with(el, |b| {
        let bar = El::row()
            .key("jump")
            .gap(6.0)
            .wrap()
            .role("toolbar")
            .named("Look at")
            .class("jump");
        b.with(bar, |b| {
            let town = b.ui.drawings.named("icon.ui.town");
            if chip(
                b,
                ("world", "Whole world"),
                town,
                None,
                h.chip == Some(0),
                None,
            ) {
                asks.push(Ask::Shot(None));
            }
            let tip = if h.lit_choice && !h.lit_all {
                "within their savings"
            } else {
                "for sale"
            };
            for (k, (name, n)) in h.areas.iter().enumerate() {
                let count = (*n > 0).then(|| (*n, format!("{n} {tip}")));
                if chip(b, ("area", name), None, count, h.chip == Some(k + 1), None) {
                    asks.push(Ask::Shot(Some(k)));
                }
            }
        });
        let key = El::row()
            .key("key")
            .gap(6.0)
            .wrap()
            .align(AlignItems::CENTER)
            .class("key");
        b.with(key, |b| {
            if h.lit_choice {
                let group = El::row()
                    .key("lit")
                    .gap(6.0)
                    .wrap()
                    .role("radiogroup")
                    .named("Homes lit on the map")
                    .class("jump");
                b.with(group, |b| {
                    let within = Some((h.within, String::new()));
                    if chip(
                        b,
                        ("lit", "Within savings"),
                        None,
                        within,
                        !h.lit_all,
                        Some(!h.lit_all),
                    ) {
                        asks.push(Ask::LitAll(false));
                    }
                    let all = Some((h.for_sale, String::new()));
                    if chip(
                        b,
                        ("lit", "All for sale"),
                        None,
                        all,
                        h.lit_all,
                        Some(h.lit_all),
                    ) {
                        asks.push(Ask::LitAll(true));
                    }
                });
            }
            if !narrow {
                legend(b, h);
            }
        });
    });
    if let Some([x, y, w, hh]) = b.rect(r.id) {
        s.blocks.push([x, y, x + w, y + hh]);
    }
    s.asks.extend(asks);
}

/// A chip under the stage (`.chip`): its words (keyed by `key`), an icon before them, a count after them (with its
/// title), whether it is on; `radio`: a radio (its `aria-checked`) rather than a button (`aria-pressed`). Pressed.
pub(super) fn chip(
    b: &mut Build,
    key: (&str, &str),
    icon: Option<u32>,
    count: Option<(usize, String)>,
    on: bool,
    radio: Option<bool>,
) -> bool {
    let words = key.1;
    let id = b.id_of(("chip", key.0, words));
    let lit = !on && b.held(id).0;
    let (fill, ink, border) = if on {
        (ACCENT, TEXT_INVERSE, CLEAR)
    } else if lit {
        (SURFACE, TEXT_STRONG, GLASS_MENU_BORDER)
    } else {
        (GLASS_MENU, TEXT_STRONG, GLASS_MENU_BORDER)
    };
    let mut el = El::row()
        .key(("chip", key.0, words))
        .gap(6.0)
        .h(32.0)
        .pad_xy(12.0, 0.0)
        .align(AlignItems::CENTER)
        .fixed()
        .look(Look {
            paint: Paint::Glass,
            ..Look::fill(fill, RADIUS_PILL)
                .border(1.0, border)
                .shadow(SHADOW_SM)
        })
        .access(Kind::Button, words)
        .class(if on { "chip on" } else { "chip" })
        .sense(FOCUSABLE);
    el = match radio {
        Some(checked) => el.role("radio").attr("aria-checked", checked.to_string()),
        None => el.attr("aria-pressed", on.to_string()),
    };
    b.with(el, |b| {
        if let Some(icon) = icon {
            b.add(El::icon(icon, 14.0, ink).key("icon"));
        }
        b.add(El::text(words, Style::new(13.0, 650), ink).key("words"));
        if let Some((n, title)) = &count {
            let fill = if on {
                rgb(0xffffff, 0.25)
            } else {
                rgb(0xe9a23b, 0.3)
            };
            let mut n = El::text(&n.to_string(), Style::new(11.0, 750), ink)
                .key("n")
                .centered()
                .min_w(18.0)
                .pad_xy(5.0, 0.0)
                .bg(fill, RADIUS_PILL)
                .class("n");
            if !title.is_empty() {
                n = n.attr("title", title.clone());
            }
            b.add(n);
        }
    })
    .clicked
}

/// "Not enough beds" (`ChooseHome`'s modal), while Move in asks it: Cancel, or Move in anyway.
pub(super) fn beds(b: &mut Build, s: &mut Setup) {
    let (Some(words), true) = (s.home.beds.clone(), s.home.asking_beds) else {
        return;
    };
    let mut go = None;
    let closed = b.modal("Not enough beds", 460.0, |b| {
        b.add(
            El::text(&words, BODY, TEXT)
                .key("p")
                .wrapped()
                .leading(1.45),
        );
        let row = El::row()
            .key("actions")
            .gap(10.0)
            .margin(0.0, 18.0, 0.0, 0.0)
            .justify(JustifyContent::FLEX_END)
            .class("actions");
        b.with(row, |b| {
            if b.button(Button::new("Cancel").tone(Tone::Ghost)).clicked {
                go = Some(false);
            }
            if b.button(Button::new("Move in anyway").primary()).clicked {
                go = Some(true);
            }
        });
    });
    if closed || go.is_some() {
        s.home.asking_beds = false;
    }
    if go == Some(true) {
        s.asks.push(Ask::MoveIn);
    }
}

/// What the colours on the stage say, and how the camera is moved (`.legend`).
fn legend(b: &mut Build, h: &Home) {
    let el = El::row()
        .key("legend")
        .gap(6.0)
        .wrap()
        // (`padding: 7px 14px` inside the glass' 1 px border.)
        .pad_xy(15.0, 8.0)
        .align(AlignItems::CENTER)
        .look(Look {
            radius: RADIUS_PILL,
            ..glass_menu()
        })
        .attr("aria-hidden", "true")
        .class("legend menu-glass");
    let ink = LEDE_INK;
    let words = Style::new(12.0, 550);
    b.with(el, |b| {
        let swatch = |b: &mut Build, key: &str, dear: bool| {
            let el = El::new().key(key).size(10.0, 10.0).fixed();
            b.add(if dear {
                el.margin(6.0, 0.0, 0.0, 0.0)
                    .bg(CLEAR, 5.0)
                    .border(1.5, rgb(0xaaa498, 1.0))
            } else {
                el.bg(rgb(0xffc761, 1.0), 5.0)
            });
        };
        swatch(b, "sale", false);
        let lit = if h.lit_choice {
            "Within their savings"
        } else {
            "For sale"
        };
        b.add(El::text(lit, words, ink).key("lit"));
        if h.lit_choice && h.lit_all {
            swatch(b, "dear", true);
            b.add(El::text("More than they have", words, ink).key("dear-words"));
        }
        b.add(
            El::new()
                .key("sep")
                .size(1.0, 14.0)
                .margin(4.0, 0.0, 4.0, 0.0)
                .fixed()
                .bg(HAIRLINE, 0.0),
        );
        b.add(
            El::text(
                "Click a home to look closer · drag to turn · right-drag to move · scroll to zoom",
                words,
                ink,
            )
            .key("how"),
        );
    });
}

/// A resident's face (`.face`): their portrait once drawn (an `img` in the mirror), else their initials.
/// Round and ringed in white over a small shadow (`size` with the ring).
pub(super) fn face(b: &mut Build, m: &Member, size: f32) {
    let el = El::new()
        .key(("face", m.name.as_str()))
        .size(size, size)
        .fixed()
        .bg(SURFACE, size / 2.0)
        .shadow(SHADOW_SM)
        .attr("title", m.name.clone())
        .class("face");
    // (`color-mix(in srgb, var(--skin, #d9c3b0) 26%, var(--surface-muted))`.)
    let under = mix(SURFACE_MUTED, rgb(m.skin.unwrap_or(0xd9c3b0), 1.0), 0.26);
    b.with(el, |b| {
        crate::screens::live::portrait_on(b, m.face, &m.name, Some(SURFACE), size, under);
        if m.face.is_some() {
            // (The tools wait for each face's `img`: one over the drawn picture, drawing nothing.)
            b.add(
                El::new()
                    .key("img")
                    .cover()
                    .through()
                    .role("img")
                    .named(&m.name),
            );
        }
    });
}

/// The world beside the panel: its figures, the way on, step 4's cards, the making panel.
pub(super) fn view(b: &mut Build, s: &mut Setup) {
    // (The figures make way for the buttons at `NO_FIGURES` and under.)
    let figures = b.canvas()[0] > NO_FIGURES;
    b.with(
        El::new()
            .key("view")
            .grow()
            .min_w(0.0)
            .h_full()
            .class("view"),
        |b| {
            if figures && !s.figures.is_empty() {
                let stats = El::row()
                    .key("stats")
                    .absolute(Some(0.0), Some(6.0), None, None)
                    .gap(6.0)
                    .wrap()
                    .max_w(b.canvas()[0] * 0.45)
                    .class("stats")
                    .named("In figures");
                b.with(stats, |b| {
                    for (i, (bold, words)) in s.figures.iter().enumerate() {
                        let chip = El::row()
                            .key(i)
                            .gap(4.0)
                            .pad_xy(10.0, 5.0)
                            .look(Look {
                                paint: Paint::Glass,
                                ..Look::fill(GLASS_MENU, RADIUS_PILL)
                                    .border(1.0, GLASS_MENU_BORDER)
                                    .shadow(SHADOW_SM)
                            })
                            .access(Kind::Box, &format!("{bold} {words}"));
                        b.with(chip, |b| {
                            b.add(El::text(bold, Style::new(12.0, 750), TEXT_STRONG).key("b"));
                            b.add(El::text(words, Style::new(12.0, 550), LEDE_INK).key("w"));
                        });
                    }
                });
            }
            actions(b, s);
            if s.step == Step::Household {
                offer(b, s, Some(56.0));
            }
            if s.step == Step::Home {
                below(b, s);
                beds(b, s);
            }
            if let Some(m) = &s.making {
                making(b, m);
            }
        },
    );
}

/// The way on, at the view's top right.
pub(super) fn actions(b: &mut Build, s: &mut Setup) {
    // (Stacked: first in the view, over the world, at its left.)
    let el = El::row().key("actions");
    let stacked = stacked(b.canvas()[0], s.step);
    let el = if stacked {
        el.fixed().wrap()
    } else {
        el.absolute(None, Some(0.0), Some(0.0), None)
    };
    let el = el.gap(10.0).align(AlignItems::CENTER).class("actions");
    let busy = s.making.is_some() || s.waiting || !s.ready;
    b.with(el, |b| {
        // Its glow behind it, the world lighter round it (`.actions::before`; none stacked).
        if !stacked {
            let paper = |a| rgb(0xfcf9f3, a);
            b.add(
                El::new()
                    .key("glow")
                    .absolute(Some(-90.0), Some(-60.0), Some(-60.0), Some(-50.0))
                    .look(Look {
                        paint: Paint::RadialSides {
                            to: paper(0.0),
                            mid: 0.55,
                        },
                        color: paper(0.7),
                        ..Look::NONE
                    }),
            );
        }
        let chosen = s
            .focus
            .as_ref()
            .and_then(|k| s.offers.iter().find(|o| &o.key == k));
        let (words, class, live, ask) = match s.step {
            Step::Land | Step::Streets | Step::Town => {
                let next = client_logic::new_game::STEPS[s.step as usize]
                    .next
                    .unwrap_or("");
                let next = match (s.leaving, s.step) {
                    (true, Step::Streets) => "Bringing the streets up to date…",
                    (true, _) => "Bringing the town up to date…",
                    _ => next,
                };
                (
                    next.to_string(),
                    "btn primary",
                    !busy && !s.leaving && s.blocked.is_empty(),
                    Ask::Next,
                )
            }
            Step::Household => match chosen {
                Some(o) => (
                    format!("Play the {}s →", o.name),
                    "btn primary",
                    true,
                    Ask::Play(o.key.clone()),
                ),
                None => match &s.own {
                    Some(own) => (
                        format!("The {}s: choose a home →", own.name),
                        "btn primary",
                        true,
                        Ask::ChooseOwn,
                    ),
                    None => (
                        "Create your own →".to_string(),
                        "btn primary",
                        s.ready,
                        Ask::Create,
                    ),
                },
            },
            // (A home chosen and within their savings; "Move in" unless they stay in their own.)
            Step::Home => (
                if s.home.staying {
                    format!("Play the {}s →", s.home.family)
                } else {
                    "Move in →".to_string()
                },
                "btn primary move-in",
                s.ready && s.home.shut.is_none(),
                Ask::MoveIn,
            ),
        };
        if !s.blocked.is_empty() && matches!(s.step, Step::Streets | Step::Town) {
            let words = s.blocked.clone();
            b.add(
                El::text(&words, Style::new(12.5, 600), rgb(0xa3552c, 1.0))
                    .key("blocked")
                    .pad_xy(12.0, 6.0)
                    .bg(rgb(0xffffff, 0.8), RADIUS_PILL)
                    .access(Kind::Box, &words)
                    .role("status")
                    .class("blocked"),
            );
        }
        if way_on(b, &words, "", class, live, true, false) && live {
            // (Fewer bed places than sleepers: asked first, `ChooseHome`'s "Not enough beds".)
            if ask == Ask::MoveIn && s.home.beds.is_some() {
                s.home.asking_beds = true;
            } else {
                s.asks.push(ask);
            }
        }
    });
}

/// A button on (`.btn.primary`, or a card's small `.go`): its words, the arrow they end in drawn (the shipped face has
/// no "→"; the mirror's text keeps it, as the tools read it). `lit`: a `.go` in the accent (its card chosen; under the
/// pointer too), else in the accent's tint. Whether it was pressed.
pub(super) fn way_on(
    b: &mut Build,
    words: &str,
    name: &str,
    class: &str,
    live: bool,
    primary: bool,
    lit: bool,
) -> bool {
    let label = words.strip_suffix(" →").unwrap_or(words);
    let arrow = (label.len() != words.len())
        .then(|| b.ui.drawings.named("setup.arrow"))
        .flatten();
    let lit = lit || b.held(b.id_of(("way-on", words))).0;
    let (ink, look, height) = if primary {
        (
            TEXT_INVERSE,
            Look::fill(ACCENT, RADIUS_MD).shadow(SHADOW_SM),
            40.0,
        )
    } else if lit {
        (TEXT_INVERSE, Look::fill(ACCENT, RADIUS_MD), 30.0)
    } else {
        (ACCENT, Look::fill(ACCENT_SOFT, RADIUS_MD), 30.0)
    };
    let mut el = El::row()
        .key(("way-on", words))
        .gap(6.0)
        .h(height)
        .pad_xy(if primary { 18.0 } else { 11.0 }, 0.0)
        .align(AlignItems::CENTER)
        .fixed()
        .look(look)
        .access(Kind::Button, words)
        .class(class);
    if !name.is_empty() {
        el = el.named(name);
    }
    el = if live {
        el.sense(FOCUSABLE)
    } else {
        el.attr("disabled", "").opacity(0.45)
    };
    let style = if primary {
        STRONG
    } else {
        Style::new(12.5, 700)
    };
    b.with(el, |b| {
        b.add(El::text(label, style, ink).key("label"));
        if let Some(id) = arrow {
            b.add(El::icon(id, if primary { 16.0 } else { 14.0 }, ink).key("arrow"));
        }
    })
    .clicked
}
