//! The Home tab (`HomePanel`): how the home is doing (the rooms are tinted by their scores on the floor plan
//! meanwhile): every room with its kind, size and scores, what the residents wish for it, what is broken, the family,
//! and what the home costs a week.

use super::*;
use crate::screens::planner::describe_home_wish;
use client_base::protocol_ui::RoomView;
use client_logic::format::{WEEKDAYS, clock};
use client_logic::room_overlay::{ROOM_FACTORS, room_name, score_color, weakest};

const FACTOR_LABELS: [&str; 5] = ["Size", "Light", "Decor", "Tidy", "Use"];

fn score(s: f64) -> Color {
    let [r, g, b] = score_color(s);
    [r as f32, g as f32, b as f32, 1.0]
}

/// A score as a pill of its colour.
fn pill(b: &mut Build, s: f64) {
    let words = words::js_num(client_base::js::round(s * 100.0));
    let el = El::text(&words, Style::new(12.0, 700), TEXT_INVERSE)
        .min_w(30.0)
        .pad_xy(7.0, 2.0)
        .centered()
        .fixed()
        .tabular()
        .bg(score(s), RADIUS_PILL);
    b.add(el);
}

pub(super) fn panel(b: &mut Build, ui: &mut BuildUi, v: &View) {
    let g = v.game;
    let content = v.content;
    let rooms: Vec<&RoomView> = {
        let mut r: Vec<&RoomView> = g.place.rooms.iter().map(|r| &**r).collect();
        r.sort_by(|a, b| {
            (a.garden as u8)
                .cmp(&(b.garden as u8))
                .then(a.scores[5].total_cmp(&b.scores[5]))
        });
        r
    };
    let inside: Vec<&RoomView> = g
        .place
        .rooms
        .iter()
        .map(|r| &**r)
        .filter(|r| !r.garden)
        .collect();
    let tiles: f64 = inside.iter().map(|r| r.tiles).sum();
    let overall =
        (tiles > 0.0).then(|| inside.iter().map(|r| r.scores[5] * r.tiles).sum::<f64>() / tiles);
    dock(
        b,
        ui,
        v,
        "Home",
        None,
        |b, _| {
            if let Some(o) = overall {
                b.with(
                    El::row()
                        .key("overall")
                        .gap(8.0)
                        .align(AlignItems::CENTER)
                        .fixed(),
                    |b| {
                        pill(b, o);
                        b.add(El::text(
                            "The house as a whole",
                            Style::new(13.0, 650),
                            TEXT,
                        ));
                    },
                );
            }
            b.add(El::spacer());
            let costs = if g.place.creative {
                Some("Creative · no rates or bills".to_string())
            } else {
                g.people.rent.map(|rent| {
                    let when = content
                        .economy
                        .rent
                        .as_ref()
                        .map_or("week".to_string(), |r| {
                            format!(
                                "{} at {}",
                                WEEKDAYS.get(r.weekday as usize).unwrap_or(&""),
                                clock(r.hour * 60.0, v.clock24h)
                            )
                        });
                    format!(
                        "Rates {} + bills {} every {when}",
                        cash(v, rent),
                        cash(v, g.people.bills.unwrap_or(0.0))
                    )
                })
            };
            if let Some(c) = costs {
                b.add(El::text(&c, SMALL, TEXT_MUTED).cut());
            }
        },
        |b, ui| body(b, ui, v, &rooms),
    );
}

fn body(b: &mut Build, ui: &mut BuildUi, v: &View, rooms: &[&RoomView]) {
    let g = v.game;
    let content = v.content;
    let residents: Vec<_> = g
        .people
        .sims
        .iter()
        .filter(|s| {
            s.household >= 0.0
                && g.people
                    .households
                    .get(s.household as usize)
                    .is_some_and(|h| h.player)
        })
        .collect();
    // Wishes for another room, with who has them.
    let mut other: Vec<(String, Vec<String>)> = Vec::new();
    for s in &residents {
        for w in s.plan.as_ref().map_or(&[][..], |p| &p.home_wishes) {
            if w.another.is_some() {
                let text = describe_home_wish(content, w).text;
                match other.iter_mut().find(|o| o.0 == text) {
                    Some(o) => o.1.push(s.name.clone()),
                    None => other.push((text, vec![s.name.clone()])),
                }
            }
        }
    }
    let home = g.place.home_area;
    let broken: Vec<_> = g
        .place
        .objects
        .iter()
        .filter(|o| {
            o.wear.unwrap_or(0.0) >= 1.0
                && home
                    .is_some_and(|h| o.x >= h.x && o.z >= h.z && o.x < h.x + h.w && o.z < h.z + h.d)
        })
        .collect();
    let members: Vec<_> = g
        .people
        .sims
        .iter()
        .filter(|s| s.household == g.people.home)
        .collect();
    let grown = members
        .iter()
        .any(|s| content.is_adult(s.age.unwrap_or(30.0)));
    let room_left = (members.len() as f64) < content.rules.max_household;
    let cost = if g.place.creative {
        0.0
    } else {
        content.adoption_cost.unwrap_or(0.0)
    };
    let adopt = content.adoption_cost.is_some() && grown;
    let row = El::row().key("body").gap(10.0).w_full().h(DOCK_BODY);
    b.with(row, |b| {
        if g.people.expecting.is_some() || adopt || !broken.is_empty() || !other.is_empty() {
            let side = El::column().key("side").gap(8.0);
            b.with(El::column().key("side-box").w(300.0).h_full().fixed(), |b| {
                b.scroll(side, |b| {
                if g.people.expecting.is_some() || adopt {
                    section(b, "family", SURFACE, |b| {
                        b.add(El::text("Family", Style::new(13.0, 700), TEXT));
                        if let Some(e) = &g.people.expecting {
                            let names: Vec<String> = e
                                .parents
                                .iter()
                                .filter_map(|id| g.people.roster.iter().find(|s| s.id == *id).map(|s| s.name.clone()))
                                .collect();
                            let names: Vec<&str> = names.iter().map(String::as_str).collect();
                            let who = if names.is_empty() { "They".into() } else { words::and_list(&names, " and ", " and ") };
                            let due = (e.due - g.clock.day + 1.0).max(0.0);
                            let when = if due <= 1.0 { " any day now".into() } else { format!(" in about {} days", words::js_num(due)) };
                            b.add(El::text(&format!("{who} are expecting a baby{when}."), SMALL, TEXT).wrapped());
                        }
                        if adopt {
                            let off = !room_left || g.people.funds < cost;
                            b.with(El::row().gap(6.0), |b| {
                                if b.button(Button::new("Adopt a baby").disabled(off)).clicked {
                                    ui.ask(|h| h.adopt(false));
                                }
                                if b.button(Button::new("Adopt a child").disabled(off)).clicked {
                                    ui.ask(|h| h.adopt(true));
                                }
                            });
                            let words = format!("{}{}", if cost != 0.0 { cash(v, cost) } else { "Free".into() }, if room_left { "" } else { " · no room for another" });
                            b.add(El::text(&words, SMALL, TEXT_MUTED));
                        }
                    });
                }
                if !broken.is_empty() {
                    section(b, "broken", crate::kit::theme::mix(SURFACE, BAD, 0.1), |b| {
                        b.add(El::text("Broken", Style::new(13.0, 700), TEXT));
                        for o in &broken {
                            let name = content.object(&o.def).map_or(o.def.clone(), |d| d.name.clone());
                            b.with(El::row().key(o.id.to_bits()).gap(6.0).w_full().align(AlignItems::CENTER), |b| {
                                b.add(El::text(&name, SMALL, TEXT).grow().cut());
                                let words = match o.repair_cost {
                                    Some(c) if !g.place.creative => format!("Repair · {}", cash(v, c)),
                                    _ => "Repair".into(),
                                };
                                if b.button(Button::new(&words).primary()).clicked {
                                    let id = o.id;
                                    ui.ask(move |h| h.repair(id));
                                }
                            });
                        }
                        b.add(El::text("Broken things don't work. Residents fix them in time, or pay for a quick fix.", SMALL, TEXT_MUTED).wrapped());
                    });
                }
                for (text, names) in &other {
                    section(b, text, ACCENT_SOFT, |b| {
                        b.add(El::text(text, STRONG, TEXT).wrapped());
                        b.add(El::text(&format!("{} found it taken when they needed it", names.join(" & ")), SMALL, TEXT_MUTED).wrapped());
                    });
                }
            });
            });
        }
        let list = El::column().key("rooms").gap(8.0).grow().min_w(0.0).h_full();
        b.scroll(list, |b| {
            if rooms.is_empty() {
                b.add(El::text("No rooms yet. Build walls around a space and it becomes a room.", SMALL, TEXT_MUTED).wrapped());
                return;
            }
            // (Cards at least 230 wide, as many to a row as fit.)
            let width = b.rect(b.id()).map_or(900.0, |r| r[2]);
            let per = (((width + 8.0) / 238.0).floor() as usize).max(1);
            for (ri, chunk) in rooms.chunks(per).enumerate() {
                b.with(El::row().key(("r", ri)).gap(8.0).w_full(), |b| {
                    for r in chunk {
                        room_card(b, v, r, &residents);
                    }
                    for _ in chunk.len()..per {
                        b.add(El::new().grow().style(|s| s.flex_basis = crate::layout::taffy::Dimension::length(0.0)));
                    }
                });
            }
        });
    });
}

fn section(b: &mut Build, key: &str, fill: Color, inside: impl FnOnce(&mut Build)) {
    let el = El::column()
        .key(key)
        .gap(6.0)
        .pad(10.0)
        .w_full()
        .look(Look::fill(fill, RADIUS_SM).shadow(SHADOW_SM))
        .role("group")
        .named(key);
    b.with(el, inside);
}

fn room_card(
    b: &mut Build,
    v: &View,
    r: &RoomView,
    residents: &[&std::sync::Arc<client_base::protocol_ui::SimView>],
) {
    let content = v.content;
    let kind = r
        .kind
        .filter(|k| *k >= 0.0)
        .and_then(|k| content.room_kinds.get(k as usize));
    let icon = if r.garden {
        "icon.category.garden".to_string()
    } else {
        kind.and_then(|k| k.icon.clone())
            .unwrap_or_else(|| "icon.ui.room".into())
    };
    let name = room_name(content, r);
    let el = El::column()
        .key((r.garden, r.id.to_bits()))
        .gap(6.0)
        .pad(10.0)
        .grow()
        .style(|s| s.flex_basis = crate::layout::taffy::Dimension::length(0.0))
        .look(Look::fill(SURFACE, RADIUS_SM).shadow(SHADOW_SM))
        .role("group")
        .named(&name);
    b.with(el, |b| {
        b.with(
            El::row()
                .key("head")
                .gap(8.0)
                .w_full()
                .align(AlignItems::CENTER),
            |b| {
                b.with(
                    El::row()
                        .size(24.0, 24.0)
                        .center()
                        .fixed()
                        .bg(crate::paint::faded(score(r.scores[5]), 0.2), 8.0),
                    |b| b.icon(&icon, 15.0, score(r.scores[5])),
                );
                b.add(El::text(&name, Style::new(13.0, 700), TEXT).grow().cut());
                b.add(
                    El::text(
                        &format!("{} m²", words::js_num(client_base::js::round(r.tiles))),
                        SMALL,
                        TEXT_MUTED,
                    )
                    .tabular()
                    .fixed(),
                );
                pill(b, r.scores[5]);
            },
        );
        let weak = weakest(r);
        b.with(El::row().key("factors").gap(6.0).w_full(), |b| {
            for (i, f) in ROOM_FACTORS.iter().enumerate() {
                let s = r.scores[i];
                let label = FACTOR_LABELS[i];
                let tip = format!(
                    "{label}: {}",
                    words::js_num(client_base::js::round(s * 100.0))
                );
                let ink = if weak == Some(*f) { BAD } else { TEXT_MUTED };
                b.with(El::column().key(*f).gap(2.0).grow().tip(&tip), |b| {
                    b.add(El::text(label, Style::new(10.5, 650), ink));
                    b.with(El::new().h(5.0).w_full().clip().bg(HAIRLINE, 3.0), |b| {
                        let w = s.clamp(0.0, 1.0) as f32;
                        b.add(
                            El::new()
                                .h_full()
                                .style(|st| {
                                    st.size.width = crate::layout::taffy::Dimension::percent(w)
                                })
                                .bg(score(s), 3.0),
                        );
                    });
                });
            }
        });
        if !r.garden {
            let plural = |n: f64, one: &str, many: &str| {
                format!("{} {}", words::js_num(n), if n == 1.0 { one } else { many })
            };
            let mut words = format!(
                "{} · {}",
                plural(r.windows, "window", "windows"),
                plural(r.lamps, "lamp", "lamps")
            );
            if r.dirt > 0.05 {
                words += &format!(
                    " · {}% dirty",
                    words::js_num(client_base::js::round(r.dirt * 100.0))
                );
            }
            b.add(El::text(&words, SMALL, TEXT_MUTED));
        }
        let mut notes = Vec::new();
        if r.mixed {
            notes.push("Two rooms in one".to_string());
        }
        if let (Some(kind), Some(missing)) = (kind, r.missing) {
            let need = kind
                .essentials
                .as_ref()
                .and_then(|e| e.get(missing as usize))
                .map_or(String::new(), |e| e.join(" or "));
            notes.push(format!("Missing something for {need}"));
        }
        if !r.garden && r.kind.is_none() {
            notes.push("Nothing in it says what it is for".into());
        }
        if r.dirt >= 0.3 {
            notes.push("Needs tidying".into());
        }
        for n in notes {
            b.add(El::text(&n, Style::new(11.5, 600), WARN).wrapped());
        }
        // Who wishes what for rooms of this kind.
        let id = if r.garden {
            Some("garden".to_string())
        } else {
            kind.map(|k| k.id.clone())
        };
        let mut wishes: Vec<(String, Vec<String>)> = Vec::new();
        for s in residents {
            for w in s.plan.as_ref().map_or(&[][..], |p| &p.home_wishes) {
                if w.factor.is_some() && w.room == id {
                    let text = describe_home_wish(content, w).text;
                    match wishes.iter_mut().find(|o| o.0 == text) {
                        Some(o) => o.1.push(s.name.clone()),
                        None => wishes.push((text, vec![s.name.clone()])),
                    }
                }
            }
        }
        for (text, names) in wishes {
            b.add(
                El::text(
                    &format!("{}: {}", names.join(" & "), text.to_lowercase()),
                    Style::new(11.5, 600),
                    ACCENT,
                )
                .wrapped(),
            );
        }
    });
}
