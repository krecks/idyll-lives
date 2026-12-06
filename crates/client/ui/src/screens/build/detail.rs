//! An item's card (`ItemDetail`, `Turntable`, `ColorSwatches`): everything it is worth to the household; owned,
//! also repair, move, turn, resize back, sell, recolour and upgrade.

use super::furnish::{category_words, need_row, residents};
use super::*;
use client_base::content_types_a::{Layer, ObjectDef};
use client_base::protocol_build::ObjectPlacement;
use client_logic::buy_catalog::{collection_of, duration, lovers_of, percent, with_color};

/// Pixels of drag before the turntable's hint goes.
const STEP_PX: f32 = 18.0;

pub(super) fn detail(
    b: &mut Build,
    ui: &mut BuildUi,
    v: &View,
    def: &ObjectDef,
    owned: Option<&ObjectPlacement>,
    room: f32,
) {
    let g = v.game;
    let content = v.content;
    let Some(info) = ui.summary(content, &def.id) else {
        return;
    };
    let rules = g.place.catalog.as_ref().map(|c| c.object_rules.clone());
    let price = def.price.unwrap_or(0.0);
    let short = if owned.is_some() || g.place.creative {
        0.0
    } else {
        (price - g.people.funds).max(0.0)
    };
    let in_hand = owned.is_none()
        && g.build
            .placing
            .as_ref()
            .is_some_and(|p| p.def == def.id && p.object_id.is_none());
    let slots = (v.paint)(&def.model);
    let colors = match owned {
        Some(o) => o.colors.clone(),
        None if in_hand => g.build.placing.as_ref().and_then(|p| p.colors.clone()),
        None => None,
    };
    let creative = g.place.creative;
    let col = El::column()
        .key(("detail", def.id.as_str()))
        .gap(6.0)
        .w_full()
        .min_h(0.0);
    b.with(col, |b| {
        // The turntable: shorter for things owned, taller for the one just picked in the catalog.
        let width: f32 = 316.0;
        let aspect = if owned.is_some() {
            2.6
        } else if in_hand {
            1.15
        } else {
            1.45
        };
        let height = (width / aspect).min((room - 220.0).max(64.0));
        turntable(b, ui, v, def, colors.as_ref(), height);
        b.with(El::row().key("head").gap(8.0).w_full(), |b| {
            b.with(El::column().gap(1.0).grow().min_w(0.0), |b| {
                b.add(El::text(&def.name, Style::new(14.0, 650), TEXT_STRONG).wrapped());
                if let Some(c) = category_words(content, def) {
                    b.eyebrow(&c);
                }
            });
            match owned {
                Some(o) => {
                    if let (Some(worth), false) = (o.sell_value, creative) {
                        b.add(
                            El::text(
                                &format!("worth {}", cash(v, worth)),
                                Style::new(14.0, 700),
                                GOOD,
                            )
                            .tabular()
                            .fixed()
                            .tip("What selling returns"),
                        );
                    }
                }
                None => {
                    let words = if creative {
                        "Free".into()
                    } else {
                        cash(v, price)
                    };
                    b.add(
                        El::text(
                            &words,
                            Style::new(14.0, 700),
                            if short > 0.0 { BAD } else { GOOD },
                        )
                        .tabular()
                        .fixed(),
                    );
                }
            }
        });
        if short > 0.0 {
            b.add(El::text(
                &format!("Can't afford — {} short", cash(v, short)),
                Style::new(12.0, 600),
                BAD,
            ));
        }
        // The rest scrolls when the card is short of room.
        let body = El::column().key("body").gap(6.0).w_full().min_h(0.0);
        b.scroll(body, |b| {
            if let Some(d) = &def.description {
                b.add(El::text(d, SMALL, TEXT_MUTED).wrapped().leading(1.35));
            }
            if let Some(o) = owned {
                owned_block(b, ui, v, def, o);
            }
            let lovers = lovers_of(content, def, &residents(g));
            let collection = collection_of(content, def);
            if !lovers.is_empty() || collection.is_some() {
                b.with(El::row().key("love").gap(4.0).wrap().w_full(), |b| {
                    if !lovers.is_empty() {
                        let names: Vec<&str> = lovers.iter().map(String::as_str).collect();
                        let who = words::and_list(&names, ", ", " & ");
                        chip(
                            b,
                            &format!("{who} will love it"),
                            Some("build.heart"),
                            rgb(0xc2405f, 1.0),
                            rgb(0xe0607e, 0.14),
                        );
                    }
                    if let Some(c) = collection {
                        chip(
                            b,
                            &format!("{} collection", c.label),
                            Some(c.icon.as_str()),
                            TEXT_MUTED,
                            HAIRLINE,
                        );
                    }
                });
            }
            let quality = owned.map_or(0.0, |o| o.quality);
            let upgradable = rules
                .as_ref()
                .is_some_and(|r| def.price.is_some() && r.max_quality > 0.0);
            let upgrade_cost = rules
                .as_ref()
                .map_or(0.0, |r| client_base::js::round(price * r.upgrade_cost));
            let bills = content
                .economy
                .rent
                .as_ref()
                .and_then(|r| r.bills_rate)
                .unwrap_or(0.0);
            let added = if creative {
                0.0
            } else {
                client_base::js::round(if owned.is_some() { upgrade_cost } else { price } * bills)
            };
            if added > 0.0
                && (owned.is_none()
                    || (upgradable && rules.as_ref().is_some_and(|r| quality < r.max_quality)))
            {
                let words = format!(
                    "{} about {}/wk to your bills",
                    if owned.is_some() {
                        "Each upgrade adds"
                    } else {
                        "Adds"
                    },
                    cash(v, added)
                );
                b.add(El::text(&words, SMALL, TEXT_MUTED).tabular().wrapped());
            }
            if !slots.is_empty() && (owned.is_some() || in_hand) {
                b.with(
                    El::row()
                        .key("colour-head")
                        .gap(8.0)
                        .w_full()
                        .align(AlignItems::CENTER),
                    |b| {
                        let head = if slots.len() > 1 {
                            format!("COLOUR · {}", slots[0].label.to_uppercase())
                        } else {
                            "COLOUR".into()
                        };
                        b.add(El::text(&head, EYEBROW, TEXT_MUTED).grow());
                        let words = if slots.len() > 1 {
                            "Every part…"
                        } else {
                            "Up close…"
                        };
                        if b.button(
                            Button::new(words)
                                .tone(Tone::Ghost)
                                .tip("Colour each part, with the item up close"),
                        )
                        .clicked
                        {
                            let (id, object) = (def.id.clone(), owned.map(|o| o.id));
                            ui.ask(move |h| {
                                h.game_mut().build.customising =
                                    Some(client_logic::game_state::Customising {
                                        def: id,
                                        object_id: object,
                                    })
                            });
                        }
                    },
                );
                let main = slots[0].material.clone();
                let current = colors.as_ref().and_then(|c| c.get(&main)).cloned();
                if let Some(pick) = swatches(b, v, current.as_deref(), "Colour") {
                    let next = with_color(colors.as_ref(), &main, pick.as_deref());
                    match owned {
                        Some(o) => {
                            let id = o.id;
                            ui.ask(move |h| h.recolor(id, next.as_ref()));
                        }
                        None => ui.ask(move |h| h.color_placing(next)),
                    }
                }
                let others = slots[1..]
                    .iter()
                    .filter(|s| {
                        colors
                            .as_ref()
                            .is_some_and(|c| c.get(&s.material).is_some())
                    })
                    .count();
                if others > 0 {
                    let words = if others == 1 {
                        "1 more part coloured".to_string()
                    } else {
                        format!("{others} more parts coloured")
                    };
                    b.add(El::text(&words, SMALL, TEXT_MUTED));
                }
            }
            if let (true, Some(r)) = (upgradable, &rules) {
                quality_block(b, ui, v, owned, r, upgrade_cost);
            }
            let factor = rules
                .as_ref()
                .map_or(1.0, |r| 1.0 + r.quality_bonus * quality);
            if !info.boosts.is_empty() || !info.drains.is_empty() {
                let sub = if factor > 1.0 {
                    "PER USE · INCL. THE STARS' BONUS"
                } else {
                    "PER USE"
                };
                b.add(El::text(&format!("BOOSTS  {sub}"), EYEBROW, TEXT_MUTED));
                for n in &info.boosts {
                    let words = format!(
                        "{} · {}/h",
                        percent(n.per_use * factor),
                        percent(n.per_hour * factor)
                    );
                    need_row(
                        b,
                        &n.need.icon,
                        &n.need.label,
                        n.per_use * factor,
                        &words,
                        false,
                    );
                }
                for n in &info.drains {
                    need_row(
                        b,
                        &n.need.icon,
                        &n.need.label,
                        -n.per_use,
                        &percent(n.per_use),
                        true,
                    );
                }
            }
            let skill = |id: &str| content.skill(id);
            let label = |id: &str| skill(id).map_or(id.to_string(), |s| s.label.clone());
            if !info.trains.is_empty() {
                b.add(El::text("TRAINS", EYEBROW, TEXT_MUTED));
                b.with(El::row().key("trains").gap(4.0).wrap().w_full(), |b| {
                    for t in &info.trains {
                        chip(
                            b,
                            &label(&t.skill),
                            skill(&t.skill).map(|s| s.icon.as_str()),
                            ACCENT,
                            ACCENT_SOFT,
                        );
                    }
                });
            }
            let sim = g.people.selected_sim().cloned();
            let level = |id: &str| -> Option<f64> {
                let i = content.skills.iter().position(|s| s.id == id)?;
                Some(sim.as_ref()?.skills.get(i).copied().unwrap_or(0.0).floor())
            };
            if !info.better_with.is_empty() {
                b.with(El::row().key("better").gap(4.0).wrap().w_full(), |b| {
                    for s in &info.better_with {
                        let mut words = format!("Better with {}", label(s));
                        if let (Some(lv), Some(sim)) = (level(s), &sim) {
                            words += &format!(
                                " · {} {}",
                                sim.name.split(' ').next().unwrap_or(""),
                                words::js_num(lv)
                            );
                        }
                        chip(
                            b,
                            &words,
                            skill(s).map(|s| s.icon.as_str()),
                            rgb(0x9a6a10, 1.0),
                            rgb(0xf0b54a, 0.2),
                        );
                    }
                });
            }
            if !info.feelings.is_empty() {
                b.add(El::text("CAN MAKE THEM FEEL", EYEBROW, TEXT_MUTED));
                b.with(El::row().key("feelings").gap(4.0).wrap().w_full(), |b| {
                    for f in &info.feelings {
                        let mut words = f.label.clone();
                        if let (Some(s), true) = (&f.skill, f.min_skill > 0.0) {
                            words +=
                                &format!(" · needs {} {}", label(s), words::js_num(f.min_skill));
                        }
                        chip(
                            b,
                            &words,
                            f.icon.as_deref(),
                            rgb(0x8a44ad, 1.0),
                            rgb(0xc17be0, 0.16),
                        );
                    }
                });
            }
            if !info.actions.is_empty() {
                b.add(El::text("THINGS TO DO", EYEBROW, TEXT_MUTED));
                for (i, a) in info.actions.iter().enumerate() {
                    b.with(
                        El::row()
                            .key(("do", i))
                            .gap(6.0)
                            .w_full()
                            .align(AlignItems::CENTER),
                        |b| {
                            b.add(El::text(&a.label, SMALL, TEXT).grow().cut());
                            if let Some(s) = &a.skill {
                                b.icon(skill(s).map_or("", |s| s.icon.as_str()), 11.0, TEXT_MUTED);
                            }
                            b.add(
                                El::text(&duration(a.minutes), SMALL, TEXT_MUTED)
                                    .tabular()
                                    .fixed(),
                            );
                            if a.cost > 0.0 {
                                let ink = if a.cost > g.people.funds { BAD } else { TEXT };
                                b.add(
                                    El::text(
                                        &format!("{} per use", cash(v, a.cost)),
                                        Style {
                                            weight: 650,
                                            ..SMALL
                                        },
                                        ink,
                                    )
                                    .tabular()
                                    .fixed(),
                                );
                            }
                        },
                    );
                }
            }
            let facts = [
                (info.slots > 1.0)
                    .then(|| format!("Fits {} residents at once", words::js_num(info.slots))),
                (def.outdoors == Some(true)).then(|| "Goes outdoors".into()),
                (def.layer == Some(Layer::Surface))
                    .then(|| "Goes on tables, counters, desks and shelves".into()),
                def.surface
                    .is_some()
                    .then(|| "Small things stand on its top".into()),
                def.seat_at
                    .as_ref()
                    .filter(|s| !s.is_empty())
                    .map(|s| format!("Seat for {}: pull it up to one", words::seat_kinds(s))),
            ];
            for f in facts.into_iter().flatten() {
                b.add(El::text(&f, Style::new(11.0, 400), TEXT_MUTED).wrapped());
            }
        });
    });
}

/// A thing at home: its size, whether it is broken, and what can be done to it.
fn owned_block(b: &mut Build, ui: &mut BuildUi, v: &View, def: &ObjectDef, o: &ObjectPlacement) {
    let g = v.game;
    let creative = g.place.creative;
    b.with(El::column().key("owned").gap(6.0).w_full(), |b| {
        if def.stairs != Some(true) {
            let size = o.size.unwrap_or(if o.rot % 2.0 == 0.0 { [o.w, o.d] } else { [o.d, o.w] }).map(|t| t * 100.0);
            let mut words = format!("Size {} × {} m", words::metres(size[0]), words::metres(size[1]));
            if let Some(tall) = o.tall.filter(|t| *t != 0.0) {
                words += &format!(" · {} cm {}", words::js_num(tall.abs()), if tall > 0.0 { "taller" } else { "shorter" });
            }
            words += " · click it to move";
            b.add(El::text(&words, SMALL, TEXT_MUTED).wrapped());
        }
        if o.wear.unwrap_or(0.0) >= 1.0 {
            b.add(El::text("Broken. It doesn't work until it's repaired: a resident can do it, or pay for a quick fix.", SMALL, BAD).wrapped());
        }
        b.with(El::row().key("acts").gap(6.0).wrap().w_full(), |b| {
            let id = o.id;
            if let Some(cost) = o.repair_cost {
                let words = if creative { "Repair".into() } else { format!("Repair · {}", cash(v, cost)) };
                if small(b, &words, Tone::Primary, "Repair it now") {
                    ui.ask(move |h| h.repair(id));
                }
            }
            if g.build.placing.as_ref().and_then(|p| p.object_id) != Some(id) && small(b, "Move", Tone::Ghost, "") {
                ui.ask(move |h| h.start_moving(id));
            }
            if small(b, "Rotate", Tone::Ghost, "Rotate (R)") {
                ui.ask(|h| h.rotate_placing(false));
            }
            if (o.size.is_some() || o.tall.is_some()) && small(b, "Reset size", Tone::Ghost, "Back to its own size") {
                ui.ask(move |h| h.reset_size(id));
            }
            if v.content.turns(def) && small(b, "Turn 15°", Tone::Ghost, "Turn a little (Shift+R)") {
                ui.ask(|h| h.rotate_placing(true));
            }
            if let Some(worth) = o.sell_value {
                let words = if creative { "Sell".into() } else { format!("Sell · {}", cash(v, worth)) };
                if small(b, &words, Tone::Danger, "Sell (Delete)") {
                    ui.ask(move |h| h.sell(id));
                }
            }
        });
    });
}

/// A small button (`.btn.small`): whether it was clicked.
fn small(b: &mut Build, words: &str, tone: Tone, tip: &str) -> bool {
    let mut button = Button::new(words).tone(tone);
    if !tip.is_empty() {
        button = button.tip(tip);
    }
    b.button(button).clicked
}

/// The stars, what each adds, and the upgrade button (`.quality`).
fn quality_block(
    b: &mut Build,
    ui: &mut BuildUi,
    v: &View,
    owned: Option<&ObjectPlacement>,
    r: &client_base::protocol_ui::ObjectRules,
    cost: f64,
) {
    let g = v.game;
    let quality = owned.map_or(0.0, |o| o.quality);
    let bonus = client_base::js::round(r.quality_bonus * 100.0);
    b.with(El::column().key("quality").gap(4.0).w_full(), |b| {
        b.with(El::row().gap(8.0).wrap().align(AlignItems::CENTER), |b| {
            let tip = format!(
                "Quality {} of {}",
                words::js_num(quality),
                words::js_num(r.max_quality)
            );
            b.with(
                El::row()
                    .key("stars")
                    .gap(1.0)
                    .fixed()
                    .role("img")
                    .named(&tip)
                    .tip(&tip),
                |b| {
                    for i in 0..r.max_quality.max(0.0) as usize {
                        b.icon(
                            if (i as f64) < quality {
                                "build.star"
                            } else {
                                "build.star.empty"
                            },
                            14.0,
                            WARN,
                        );
                    }
                },
            );
            let each = if g.place.creative {
                "free".into()
            } else {
                format!("{} a star", cash(v, cost))
            };
            b.add(
                El::text(
                    &format!(
                        "Each star +{}% to everything it gives · {each}",
                        words::js_num(bonus)
                    ),
                    SMALL,
                    TEXT_MUTED,
                )
                .wrapped(),
            );
        });
        let Some(o) = owned else { return };
        let blocker = if quality >= r.max_quality {
            Some("Already top quality".to_string())
        } else if !g.affords(cost) {
            Some(format!(
                "Can't afford — {} short",
                cash(v, cost - g.people.funds)
            ))
        } else {
            None
        };
        let words = if quality >= r.max_quality {
            "Top quality".to_string()
        } else {
            let price = if g.place.creative {
                String::new()
            } else {
                format!(" · {}", cash(v, cost))
            };
            format!("Upgrade to {} stars{price}", words::js_num(quality + 1.0))
        };
        let tip = blocker
            .clone()
            .unwrap_or_else(|| format!("Makes it {}% better, right away", words::js_num(bonus)));
        let icon = b.ui.drawings.named("icon.ui.upgrade");
        if b.button(
            Button::new(&words)
                .with_icon(icon)
                .disabled(blocker.is_some())
                .tip(&tip),
        )
        .clicked
        {
            let id = o.id;
            ui.ask(move |h| h.upgrade(id));
        }
        if let Some(why) = blocker.filter(|_| quality < r.max_quality) {
            b.add(El::text(
                &why,
                Style {
                    weight: 600,
                    ..SMALL
                },
                BAD,
            ));
        }
    });
}

/// The item turning on the card (`Turntable`): drawn live by the app (`Stage`) and turned by dragging across it, a
/// soft placeholder until its first picture.
fn turntable(
    b: &mut Build,
    ui: &mut BuildUi,
    v: &View,
    def: &ObjectDef,
    colors: Option<&PartColors>,
    height: f32,
) {
    let id = b.id_of("turntable");
    let rect = b.rect(id);
    let el = El::new()
        .key("turntable")
        .h(height)
        .w_full()
        .fixed()
        .center()
        .clip()
        .look(Look {
            paint: crate::layout::Paint::Radial {
                to: rgb(0xe3e7f0, 1.0),
            },
            color: [1.0; 4],
            radius: RADIUS_SM,
            ..Look::NONE
        })
        .role("img")
        .named("Preview")
        .sense(sense::CLICK | sense::DRAG | sense::HOVER);
    let staged = v.staged;
    let turned = ui.turned.as_deref() == Some(def.model.as_str());
    let r = b.with(el, |b| {
        if staged {
            let mut img = El::new().cover();
            img.look = Look {
                paint: crate::layout::Paint::Image {
                    id: STAGE_IMAGE,
                    uv: [0.0, 0.0, 1.0, 1.0],
                },
                color: [1.0; 4],
                ..Look::NONE
            };
            b.add(img.through());
            if !turned {
                let hint = El::text("Drag to turn", Style::new(11.0, 600), TEXT_MUTED)
                    .absolute(None, None, Some(8.0), Some(6.0))
                    .through();
                b.add(hint);
            }
        } else {
            b.icon("icon.ui.buy", 34.0, crate::paint::faded(ACCENT, 0.55));
        }
    });
    let drag = r.drag;
    if drag.is_some_and(|d| d[0].abs() >= STEP_PX) {
        ui.turned = Some(def.model.clone());
    }
    if let Some(rect) = rect {
        ui.stage = Some(Stage {
            model: def.model.clone(),
            footprint: def.footprint.map_or([1.0, 1.0], |f| [f.0, f.1]),
            colors: colors.cloned(),
            rect,
            drag,
            turntable: true,
        });
    }
}

/// An object's colour (`ColorSwatches`): "as made" and the content's palette, a radio group. The pick, if one
/// was made (`Some(None)`: as made).
pub(super) fn swatches(
    b: &mut Build,
    v: &View,
    color: Option<&str>,
    label: &str,
) -> Option<Option<String>> {
    let current = color.map(str::to_lowercase);
    let mut picked = None;
    b.with(
        El::column().key(("swatches", label)).gap(4.0).w_full(),
        |b| {
            let group = El::row()
                .key("row")
                .gap(4.0)
                .wrap()
                .pad_xy(2.0, 3.0)
                .role("radiogroup")
                .named(label);
            b.with(group, |b| {
                let made = current.is_none();
                let swatch = |key: &str, fill: Color, on: bool, name: &str| {
                    El::row()
                        .key(key.to_string())
                        .size(24.0, 24.0)
                        .center()
                        .fixed()
                        .look(Look::fill(fill, 7.0).border(
                            if on { 2.0 } else { 1.0 },
                            if on { ACCENT } else { rgb(0, 0.12) },
                        ))
                        .access(Kind::Button, "")
                        .role("radio")
                        .named(name)
                        .attr("aria-checked", on.to_string())
                        .tip(name)
                        .sense(FOCUSABLE)
                };
                let r = b.with(swatch("made", SURFACE, made, "As made"), |b| {
                    b.icon("build.made", 12.0, TEXT_MUTED)
                });
                if r.clicked && !made {
                    picked = Some(None);
                }
                for c in &v.content.object_colors {
                    let on = current.as_deref() == Some(c.color.to_lowercase().as_str());
                    if b.add(swatch(&c.id, rgb(words::hex(&c.color), 1.0), on, &c.label))
                        .clicked
                        && !on
                    {
                        picked = Some(Some(c.color.to_lowercase()));
                    }
                }
            });
            let name = words::color_name(v.content, current.as_deref());
            b.with(El::row().key("chosen").gap(0.0), |b| {
                b.add(El::text(&name, Style::new(12.0, 650), TEXT));
                b.add(El::text(" · free, it works the same", SMALL, TEXT_MUTED));
            });
        },
    );
    picked
}
