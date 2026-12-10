//! Step 4's choices and the households to play down the view's right.

use super::*;

/// Step 4's choices: the game's mode and lifespan, how many neighbours live here.
pub(super) fn household_panel(b: &mut Build, s: &mut Setup) {
    // (Two to a row on a narrow canvas, as `options`.)
    let width = b.canvas()[0];
    let two = width > 560.0 && width <= STACKED;
    let option = |key: &'static str| {
        let el = El::column().key(key).gap(5.0).class("option");
        if two {
            el.grow().style(|st| st.flex_basis = Dimension::length(0.0))
        } else {
            el
        }
    };
    group(b, "Your game", true, |b| {
        let options = if two {
            El::row().gap(16.0).align(AlignItems::FLEX_START)
        } else {
            El::column().gap(8.0)
        };
        b.with(options.key("options").class("options"), |b| {
            b.with(option("game"), |b| {
                sub(b, "Game");
                let mut mode = s.mode;
                if b.segmented_at(
                    "Game",
                    &[("Living", false), ("Creative", false)],
                    &mut mode,
                    true,
                    13.0,
                ) {
                    s.asks.push(Ask::Mode(mode));
                }
                hint(
                    b,
                    if s.mode == 1 {
                        "Building is free. No rates or bills at home."
                    } else {
                        "Your residents earn the money to build with."
                    },
                );
            });
            b.with(option("lifespan"), |b| {
                sub(b, "Lifespan");
                let mut life = s.lifespan;
                let choices = [
                    ("Off", false),
                    ("Short", false),
                    ("Normal", false),
                    ("Long", false),
                ];
                if b.segmented_at("Lifespan", &choices, &mut life, true, 13.0) {
                    s.asks.push(Ask::Lifespan(life));
                }
                let words = s.lifespan_hint.clone();
                hint(b, &words);
            });
        });
    });
    group(b, "Neighbours", false, |b| {
        let (living, most) = s.households;
        sub(b, &format!("Households living here · {living}"));
        let mut count = living as f64;
        if b.slider("Households living here", &mut count, 0.0, most as f64, 1.0) {
            s.asks.push(Ask::Neighbours(count as usize));
        }
        hint(
            b,
            &format!(
                "{} residents in {living} households. More move into the homes left once you have chosen yours.",
                s.residents
            ),
        );
        let dice = b.ui.drawings.named("icon.ui.dice");
        if b.button(Button::new("New neighbours").with_icon(dice).class("btn"))
            .clicked
        {
            s.asks.push(Ask::NewNeighbours);
        }
    });
}

/// Step 4's households to play, down the view's right `top` px under its top (None: stacked, under the world, across
/// the frame).
pub(super) fn offer(b: &mut Build, s: &mut Setup, top: Option<f32>) {
    // (The cards `repeat(auto-fill, minmax(240px, 1fr))`; stacked, `minmax(210px, 1fr)` across the frame.)
    let (el, width, least) = match top {
        Some(top) => {
            let width = offer_width(b.canvas()[0]);
            let el = El::column()
                .absolute(None, Some(top), Some(0.0), Some(0.0))
                .w(width);
            (el, width, 240.0)
        }
        None => {
            let width = b.canvas()[0] - STACKED_PAD[0] - STACKED_PAD[2];
            let el = El::column()
                .grow()
                .style(|st| (st.flex_basis, st.flex_grow) = (Dimension::length(0.0), 1.3));
            (el, width, 210.0)
        }
    };
    let columns = (((width - 30.0 + 8.0) / (least + 8.0)).floor() as u16).max(1);
    let el = el
        .key("offer")
        // (The glass' 1 px border.)
        .pad(1.0)
        .look(glass_menu())
        .clip()
        .class("offer menu-glass")
        .named("Households to play");
    let offer = b.with(el, |b| {
        let head = El::row()
            .key("offer-head")
            // (`.offer`'s `padding: 12px 8px 8px 14px` round `.offer-head`'s `0 6px 10px 2px`.)
            .pad_ltrb(16.0, 12.0, 14.0, 10.0)
            .gap(8.0)
            .align(AlignItems::CENTER)
            .justify(JustifyContent::SPACE_BETWEEN)
            .class("offer-head");
        b.with(head, |b| {
            b.add(
                El::text("WHO YOU COULD PLAY", EYEBROW, EYEBROW_INK)
                    .key("eyebrow")
                    .class("eyebrow"),
            );
            let dice = b.ui.drawings.named("icon.ui.dice");
            let tip = if s.all_shown {
                "Every household here is shown"
            } else {
                ""
            };
            let others = Button::new("Show others")
                .tone(Tone::Ghost)
                .small()
                .with_icon(dice)
                .disabled(s.all_shown)
                .tip(tip)
                .class("btn ghost small");
            if b.button(others).clicked && !s.all_shown {
                s.asks.push(Ask::ShowOthers);
            }
        });
        // (Keyed by the page shown: another page starts at the top, as `showOthers` scrolls up.)
        let page = s.offers.first().map(|o| o.key.clone());
        let cards = El::column()
            .key(("cards", page))
            .gap(8.0)
            // (`.offer`'s padding round `.cards`' `2px 6px 6px 2px`.)
            .pad_ltrb(16.0, 2.0, 14.0, 14.0)
            .class("cards");
        b.scroll(cards, |b| {
            own_card(b, s.own.as_ref(), &mut s.asks);
            if s.offers.is_empty() {
                let words = "Nobody lives here yet: you will be the first to move in.";
                b.add(
                    El::text(words, SMALL, TEXT_MUTED)
                        .key("empty")
                        .wrapped()
                        .class("empty"),
                );
            }
            b.with(El::new().key("grid").grid(columns).gap(8.0), |b| {
                for i in 0..s.offers.len() {
                    card(b, s, i);
                }
            });
        });
    });
    // (The tags keep clear of it: where the last layout put it.)
    if let Some([x, y, w, h]) = b.rect(offer.id) {
        s.blocks.push([x, y, x + w, y + h]);
    }
}

/// The player's own household (`.card.own`): "Create your own" (first and across the columns, a dashed accent border
/// round the accent's tint, a plus in an accent disc) until one is made in Creation, then the household made, to change
/// or to choose (`.made`).
fn own_card(b: &mut Build, own: Option<&Offer>, asks: &mut Vec<Ask>) {
    // (The dashed border: a drawing the card's size, laid out last time; made again when that changes.)
    let id = b.id_of("own");
    let dashes = b.rect(id).filter(|_| own.is_none()).map(|[_, _, w, h]| {
        let view = [0.0, 0.0, w, h];
        match b.ui.drawings.named("setup.own") {
            Some(d) if b.ui.drawings.get(d).is_some_and(|d| d.view == view) => d,
            _ => {
                let mut d = Drawing::new(view);
                d.shapes.push(Shape {
                    d: path::rect(0.5, 0.5, w - 1.0, h - 1.0, RADIUS_MD - 0.5),
                    ink: Ink::Stroke {
                        width: 1.0,
                        dash: [3.0, 3.0],
                        round: false,
                    },
                    color: [1.0; 4],
                });
                b.ui.drawings.name("setup.own", d)
            }
        }
    });
    let mut card = El::row()
        .key("own")
        .gap(14.0)
        .align(AlignItems::CENTER)
        .bg(rgb(0x5b7cfa, 0.084), RADIUS_MD);
    card = match own {
        // (The 1 px border takes room: a look's border, or the dashes, are only drawn.)
        Some(_) => card
            .pad(1.0)
            .look(Look::fill(rgb(0x5b7cfa, 0.084), RADIUS_MD).border(1.0, rgb(0x5b7cfa, 0.45)))
            .class("card own made"),
        None => card
            .pad(13.0)
            .access(Kind::Button, "")
            .named("Create your own")
            .class("card own pick create")
            .sense(FOCUSABLE),
    };
    let r = b.with(card, |b| {
        if let Some(id) = dashes {
            b.add(El::new().key("dashes").cover().look(Look {
                paint: Paint::Mask(id),
                color: rgb(0x5b7cfa, 0.45),
                ..Look::NONE
            }));
        }
        let Some(o) = own else {
            let plus = El::new()
                .key("plus")
                .size(40.0, 40.0)
                .fixed()
                .center()
                .bg(ACCENT, 20.0)
                .class("plus");
            b.with(plus, |b| b.icon("icon.ui.plus", 22.0, TEXT_INVERSE));
            b.with(El::column().key("info").gap(2.0).grow().min_w(0.0), |b| {
                b.add(El::text("Create your own", STRONG, TEXT_STRONG).key("b"));
                let words = "Make a household in Creation, then choose its home.";
                b.add(
                    El::text(words, Style::new(12.0, 550), TEXT_MUTED)
                        .key("w")
                        .wrapped()
                        .class("where"),
                );
            });
            return;
        };
        let name = format!("Choose your own household, the {}s", o.name);
        let pick = El::row()
            .key("pick")
            .grow()
            .min_w(0.0)
            .gap(14.0)
            .pad(12.0)
            .align(AlignItems::CENTER)
            .access(Kind::Button, "")
            .named(&name)
            .class("pick")
            .sense(FOCUSABLE);
        let chose = b.with(pick, |b| {
            b.with(El::row().key("faces").class("faces"), |b| {
                for (k, m) in o.members.iter().enumerate() {
                    let over =
                        El::new()
                            .key(k)
                            .margin(if k == 0 { 0.0 } else { -12.0 }, 0.0, 0.0, 0.0);
                    b.with(over, |b| face(b, m, 36.0));
                }
            });
            b.with(El::column().key("info").gap(2.0).grow().min_w(0.0), |b| {
                b.add(El::text(&format!("The {}s", o.name), STRONG, TEXT_STRONG).key("b"));
                b.add(
                    El::text("Your own household", Style::new(12.0, 550), TEXT_MUTED)
                        .key("w")
                        .class("where"),
                );
                let names: Vec<&str> = o.members.iter().map(|m| m.name.as_str()).collect();
                b.add(
                    El::text(&names.join(", "), Style::new(12.0, 550), TEXT_MUTED)
                        .key("m")
                        .cut()
                        .class("members"),
                );
            });
        });
        if chose.clicked {
            asks.push(Ask::ChooseOwn);
        }
        let acts = El::row()
            .key("card-actions")
            .gap(6.0)
            .pad_ltrb(0.0, 0.0, 10.0, 0.0)
            .align(AlignItems::CENTER)
            .class("card-actions");
        b.with(acts, |b| {
            let change = Button::new("Change")
                .tone(Tone::Ghost)
                .class("btn ghost small");
            if b.button(change).clicked {
                asks.push(Ask::Create);
            }
            if way_on(b, "Choose →", "", "btn small go", true, false, false) {
                asks.push(Ask::ChooseOwn);
            }
        });
    });
    if own.is_none() && r.clicked {
        asks.push(Ask::Create);
    }
}

/// Household `i`'s card: its faces, price band, where and who; a look at their home, and Play.
pub(super) fn card(b: &mut Build, s: &mut Setup, i: usize) {
    let o = &s.offers[i];
    let focus = s.focus.as_deref() == Some(o.key.as_str());
    // (Today's: white at 55 % in a hairline; looked at, white in the accent at 55 % with a 3 px ring of its tint; under
    // the pointer white at 85 %.)
    let id = b.id_of(o.key.as_str());
    let look = if focus {
        Look::fill(SURFACE, RADIUS_MD)
            .border(1.0, rgb(0x5b7cfa, 0.55))
            .shadow(SHADOW_SM)
    } else if b.held(id).0 {
        Look::fill(rgb(0xffffff, 0.85), RADIUS_MD).border(1.0, HAIRLINE)
    } else {
        Look::fill(rgb(0xffffff, 0.55), RADIUS_MD).border(1.0, HAIRLINE)
    };
    // (`min-width: 0`: its column's own width, its lines cut short within it.)
    // (Its 1 px border takes room as a CSS border does: a look's border is only drawn.)
    let el = El::column()
        .key(o.key.as_str())
        .min_w(0.0)
        .pad(1.0)
        .look(look)
        .attr("data-home", o.key.clone())
        .class(if focus { "card focus" } else { "card" });
    let mut asked = None;
    b.with(el, |b| {
        let name = format!("Look at the {}s' home", o.name);
        // (`flex: 1`: a card shorter than its row's grows here, its Play at the bottom.)
        let pick = El::column()
            .key("pick")
            .grow()
            .gap(8.0)
            .pad_ltrb(10.0, 10.0, 10.0, 4.0)
            .access(Kind::Button, "")
            .named(&name)
            .attr("aria-pressed", focus.to_string())
            .class("pick")
            .sense(FOCUSABLE);
        let r = b.with(pick, |b| {
            let top = El::row()
                .key("top")
                .gap(6.0)
                .align(AlignItems::CENTER)
                .justify(JustifyContent::SPACE_BETWEEN);
            b.with(top, |b| {
                b.with(El::row().key("faces").class("faces"), |b| {
                    // (Each over the one before by 12 px.)
                    for (k, m) in o.members.iter().enumerate() {
                        let over = El::new().key(k).margin(
                            if k == 0 { 0.0 } else { -12.0 },
                            0.0,
                            0.0,
                            0.0,
                        );
                        b.with(over, |b| face(b, m, 40.0));
                    }
                });
                if let Some((band, words)) = &o.band {
                    // (Today's: a grey pill, the band's coins gold, the rest the muted ink at 28 %.)
                    let pill = El::row()
                        .key("band")
                        .gap(1.0)
                        .pad_xy(8.0, 3.0)
                        .bg(rgb(0x1d2230, 0.06), RADIUS_PILL)
                        .fixed()
                        .named(words)
                        .class("band");
                    b.with(pill, |b| {
                        for n in 1..=3u8 {
                            let ink = if n <= *band {
                                rgb(0x8a6a1f, 1.0)
                            } else {
                                rgb(0x5a6274, 0.28)
                            };
                            b.add(El::text("$", Style::new(12.0, 750), ink).key(n));
                        }
                    });
                }
            });
            // (`.info`: the name, where, who.)
            let info = El::column().key("info").gap(2.0).min_w(0.0).class("info");
            b.with(info, |b| {
                b.add(
                    El::text(
                        &format!("The {}s", o.name),
                        Style::new(14.0, 700),
                        TEXT_STRONG,
                    )
                    .key("name"),
                );
                let where_ = format!("{} · {}", o.street, o.place);
                b.with(
                    El::row()
                        .key("where-row")
                        .gap(6.0)
                        .align(AlignItems::CENTER),
                    |b| {
                        b.add(
                            El::text(&where_, Style::new(12.0, 550), TEXT_MUTED)
                                .key("where")
                                .cut()
                                .min_w(0.0)
                                .class("where"),
                        );
                        if o.village {
                            // (Inline after the words, the line cut at its end: the badge gives up its room before
                            // the address does.)
                            let mut badge =
                                El::text("village", Style::new(11.0, 550), rgb(0x2f6a3e, 1.0))
                                    .key("village")
                                    .pad_xy(6.0, 1.0)
                                    .bg(rgb(0x468c5a, 0.14), RADIUS_PILL)
                                    .cut()
                                    .class("village");
                            badge.style.flex_shrink = 1000.0;
                            b.add(badge);
                        }
                    },
                );
                b.with(
                    El::column()
                        .key("members")
                        .margin(0.0, 2.0, 0.0, 0.0)
                        .class("members"),
                    |b| {
                        // (Who in the ink, their traits muted: `.member` and its `em`.)
                        let words = Style::new(12.5, 400);
                        for m in &o.members {
                            let line = if m.traits.is_empty() {
                                m.who.clone()
                            } else {
                                format!("{} · {}", m.who, m.traits)
                            };
                            let row = El::row()
                                .key(m.name.as_str())
                                .min_w(0.0)
                                .access(Kind::Box, &line)
                                .class("member");
                            b.with(row, |b| {
                                b.add(El::text(&m.who, words, TEXT_STRONG).key("who").fixed());
                                if !m.traits.is_empty() {
                                    b.add(
                                        El::text(&format!(" · {}", m.traits), words, TEXT_MUTED)
                                            .key("em")
                                            .cut(),
                                    );
                                }
                            });
                        }
                    },
                );
            });
        });
        if r.clicked {
            asked = Some(Ask::Look(o.key.clone()));
        }
        b.with(
            El::row()
                .key("card-actions")
                .pad_ltrb(8.0, 0.0, 8.0, 8.0)
                .justify(JustifyContent::END)
                .class("card-actions"),
            |b| {
                if way_on(
                    b,
                    "Play →",
                    &format!("Play the {}s", o.name),
                    "btn small go",
                    true,
                    false,
                    focus,
                ) {
                    asked = Some(Ask::Play(o.key.clone()));
                }
            },
        );
    });
    s.asks.extend(asked);
}
