//! Step 5's panel: who moves in and the home chosen.

use super::*;

/// Step 5's panel (`ChooseHome`): who moves in, the home chosen, the homes to choose from (first on a narrow canvas,
/// where they are the main control, else last).
pub(super) fn home_panel(b: &mut Build, s: &mut Setup) {
    let narrow = b.canvas()[0] <= STACKED;
    if narrow {
        homes_list(b, s, true);
    }
    let h = &s.home;
    let mut asks = Vec::new();
    group(b, &h.living, !narrow, |b| {
        b.add(
            El::text(
                &format!("The {}s", h.family),
                Style::new(18.0, 750).spaced(-0.01),
                TEXT_STRONG,
            )
            .key("family")
            .class("family"),
        );
        b.with(
            El::column()
                .key("members")
                .gap(8.0)
                .role("list")
                .class("members"),
            |b| {
                for m in &h.members {
                    b.with(
                        El::row()
                            .key(m.name.as_str())
                            .gap(10.0)
                            .align(AlignItems::CENTER)
                            .role("listitem"),
                        |b| {
                            face(b, m, 44.0);
                            person(b, m);
                        },
                    );
                }
            },
        );
        // (A household of the town's, not one made in Creation.)
        if h.rows.iter().any(|r| r.own) {
            hint(
                b,
                "Settled residents: most already have a job and know a few of the neighbours. They can stay, or move to a home for sale.",
            );
        }
    });
    let title = if h.heading.is_empty() {
        "A home"
    } else {
        h.heading.as_str()
    };
    group(b, title, false, |b| {
        if !h.chosen.is_empty() {
            if let Some(start) = h.start_with {
                let mut chosen = start;
                let options = [("The house", false), ("An empty lot", false)];
                if b.segmented_at("Start with", &options, &mut chosen, true, 13.0) {
                    asks.push(Ask::EmptyLot(chosen == 1));
                }
            }
            if let Some((size, sizes)) = &h.garden {
                let row = El::row()
                    .key("lot-size")
                    .gap(10.0)
                    .align(AlignItems::CENTER)
                    .justify(JustifyContent::SPACE_BETWEEN)
                    .class("lot-size");
                b.with(row, |b| {
                    sub(b, "Garden");
                    let mut chosen = *size;
                    if b.segmented_at("Garden", sizes, &mut chosen, false, 13.0) {
                        asks.push(Ask::Garden(chosen));
                    }
                });
            }
            home_card(b, h, &mut asks);
        } else if !h.hint.is_empty() {
            hint(b, &h.hint);
        }
        b.add(
            El::text(
                "Once you move in, the other homes for sale find households too, but for a few.",
                Style::new(12.0, 400).italic(),
                TEXT_MUTED,
            )
            .key("after")
            .wrapped()
            .leading(1.4)
            .class("hint after"),
        );
    });
    s.asks.extend(asks);
    if !narrow {
        homes_list(b, s, false);
    }
}

/// A member of the household moving (`.person`): their name in bold and what they do, their bonds in the household in
/// the accent, their traits and perks as chips.
pub(super) fn person(b: &mut Build, m: &Member) {
    let el = El::column()
        .key("person")
        .gap(2.0)
        .grow()
        .min_w(0.0)
        .class("person");
    b.with(el, |b| {
        let line = El::row()
            .key("who")
            .gap(4.0)
            .align(AlignItems::BASELINE)
            .access(Kind::Box, &format!("{} {}", m.name, m.about));
        b.with(line, |b| {
            b.add(El::text(&m.name, Style::new(13.0, 700), TEXT_STRONG).key("b"));
            b.add(
                El::text(&m.about, SMALL, TEXT_MUTED)
                    .key("about")
                    .cut()
                    .class("about"),
            );
        });
        if !m.bonds.is_empty() {
            b.add(
                El::text(&m.bonds, Style::new(12.0, 600), ACCENT)
                    .key("bond")
                    .wrapped()
                    .class("bond"),
            );
        }
        if !m.chips.is_empty() {
            b.with(El::row().key("tags").gap(3.0).wrap().class("tags"), |b| {
                for (i, (words, perk)) in m.chips.iter().enumerate() {
                    let fill = if *perk {
                        rgb(0xe9a23b, 0.16)
                    } else {
                        rgb(0x1d2230, 0.06)
                    };
                    b.add(
                        El::text(words, Style::new(11.0, 600), LEDE_INK)
                            .key(i)
                            .pad_xy(7.0, 1.0)
                            .bg(fill, RADIUS_PILL)
                            .class(if *perk { "perk" } else { "trait" }),
                    );
                }
            });
        }
    });
}

/// The home chosen (`.card`): its place, its name, what it is and its words, its building's other flats, its figures,
/// what holds Move in back, what moving does, the closest neighbours.
fn home_card(b: &mut Build, h: &Home, asks: &mut Vec<Ask>) {
    let el = El::column()
        .key(("card", h.chosen.as_str()))
        .gap(6.0)
        .class("card")
        // (`swap`: in from 10 px right as it fades in, each home chosen.)
        .enter(Move {
            opacity: 0.0,
            shift: [10.0, 0.0],
            ms: 360.0,
            delay: 0.0,
        });
    b.with(el, |b| {
        sub(b, &h.area);
        b.add(
            El::text(&h.name, Style::new(20.0, 700).spaced(-0.02), TEXT_STRONG)
                .key("h3")
                .wrapped()
                .class("name"),
        );
        if !h.kind.is_empty() {
            b.add(
                El::text(&h.kind, Style::new(14.0, 700), ACCENT)
                    .key("house")
                    .wrapped()
                    .class("house"),
            );
        }
        if !h.what.is_empty() {
            b.add(
                El::text(&h.what, Style::new(13.0, 400), rgb(0x4a5163, 1.0))
                    .key("what")
                    .wrapped()
                    .leading(1.45),
            );
        }
        if h.flats.len() > 1 {
            let el = El::new()
                .key("flats")
                .grid(2)
                .gap(5.0)
                .role("radiogroup")
                .named(&format!("Flats in {}", h.area))
                .class("flats");
            b.with(el, |b| {
                for f in &h.flats {
                    let (fill, ink, small) = if f.on {
                        (ACCENT, TEXT_INVERSE, rgb(0xffffff, 0.85))
                    } else {
                        (rgb(0x1d2230, 0.05), TEXT_STRONG, TEXT_MUTED)
                    };
                    let mut el = El::column()
                        .key(f.key.as_str())
                        .pad_xy(9.0, 5.0)
                        .bg(fill, RADIUS_MD)
                        .access(Kind::Button, "")
                        .role("radio")
                        .named(&format!("{} {}", f.title, f.sub))
                        .attr("aria-checked", f.on.to_string())
                        .class(&format!(
                            "{}{}",
                            if f.on { "on" } else { "" },
                            if f.dear { " dear" } else { "" }
                        ))
                        .sense(FOCUSABLE);
                    if f.dear {
                        el = el.opacity(0.6);
                    }
                    let r = b.with(el, |b| {
                        b.add(El::text(&f.title, Style::new(12.0, 700), ink).key("b"));
                        b.add(
                            El::text(&f.sub, Style::new(11.0, 400), small)
                                .key("small")
                                .cut(),
                        );
                    });
                    if r.clicked && !f.on {
                        asks.push(Ask::Home(f.key.clone()));
                    }
                }
            });
        }
        // (`dl`: a grid of the labels' column and the values'.)
        let dl = El::new()
            .key("dl")
            .style(|st| {
                st.display = crate::layout::taffy::Display::Grid;
                st.grid_template_columns = vec![
                    crate::layout::taffy::prelude::auto(),
                    crate::layout::taffy::prelude::fr(1.0),
                ];
                st.gap = crate::layout::taffy::Size {
                    width: crate::layout::taffy::LengthPercentage::length(14.0),
                    height: crate::layout::taffy::LengthPercentage::length(5.0),
                };
            })
            .margin(0.0, 6.0, 0.0, 6.0)
            .pad_xy(12.0, 10.0)
            .bg(rgb(0x1d2230, 0.05), RADIUS_MD)
            .class("dl");
        b.with(dl, |b| {
            for (label, value, small) in &h.lines {
                b.add(
                    El::text(label, Style::new(13.0, 400), TEXT_MUTED)
                        .key(("dt", label.as_str()))
                        .access(Kind::Box, &format!("{label} {value}"))
                        .class("line"),
                );
                b.with(El::column().key(("dd", label.as_str())).min_w(0.0), |b| {
                    b.add(
                        El::text(value, Style::new(13.0, 650), TEXT_STRONG)
                            .key("v")
                            .wrapped(),
                    );
                    if !small.is_empty() {
                        b.add(
                            El::text(small, Style::new(11.5, 500), TEXT_MUTED)
                                .key("parts")
                                .wrapped()
                                .class("parts"),
                        );
                    }
                });
            }
        });
        for w in &h.warn {
            b.add(
                // (A `p` in the card: `.card p`'s line height 1.45.)
                El::text(
                    w,
                    Style {
                        line: 1.45,
                        ..Style::new(12.5, 600)
                    },
                    BAD,
                )
                .key(("warn", w.as_str()))
                .wrapped()
                .pad_xy(10.0, 8.0)
                .bg(rgb(0xec6a5c, 0.12), RADIUS_MD)
                .role("status")
                .access(Kind::Box, w)
                .class("warn"),
            );
        }
        if !h.note.is_empty() {
            hint(b, &h.note);
        }
        if !h.neighbours.is_empty() {
            sub(b, "Closest neighbours");
            let ul = El::column()
                .key("near")
                .gap(3.0)
                .pad_ltrb(4.0, 0.0, 0.0, 0.0)
                .role("list")
                .class("near");
            b.with(ul, |b| {
                for (who, home) in &h.neighbours {
                    let li = El::row()
                        .key(who.as_str())
                        .align(AlignItems::BASELINE)
                        .role("listitem")
                        .access(Kind::Box, &format!("{who} · {home}"));
                    b.with(li, |b| {
                        b.add(
                            El::text("•", Style::new(13.0, 400), TEXT_STRONG)
                                .key("dot")
                                .w(14.0),
                        );
                        b.add(El::text(who, Style::new(13.0, 700), TEXT_STRONG).key("b"));
                        b.add(
                            El::text(&format!(" · {home}"), Style::new(13.0, 400), TEXT_STRONG)
                                .key("at")
                                .cut(),
                        );
                    });
                }
            });
        }
    });
}
