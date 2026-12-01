//! The colour studio over Build mode (`CustomiseColours`): the item live on the left, turned by dragging, its parts
//! on the right, each with the palette and "as made". Nothing changes in the world until Done: then a thing at home
//! is recoloured (one edit, one undo) or the new purchase in hand takes the colours. Cancel (or Escape) leaves it.

use super::detail::swatches;
use super::*;
use client_logic::buy_catalog::with_color;

/// Colours compared as sets (their order does not count).
fn same(a: Option<&PartColors>, b: Option<&PartColors>) -> bool {
    let sorted = |c: Option<&PartColors>| {
        let mut v: Vec<(String, String)> = c.map_or(Vec::new(), |c| {
            c.entries()
                .map(|(k, v)| (k.to_string(), v.clone()))
                .collect()
        });
        v.sort();
        v
    };
    sorted(a) == sorted(b)
}

pub(super) fn panel(b: &mut Build, ui: &mut BuildUi, v: &View) {
    let g = v.game;
    let Some(c) = &g.build.customising else {
        ui.studio = None;
        return;
    };
    // The thing went (sold, undone) or left the hand: nothing to colour any more.
    let owned = c
        .object_id
        .and_then(|id| g.place.objects.iter().find(|o| o.id == id));
    let in_hand = g
        .build
        .placing
        .as_ref()
        .filter(|p| p.object_id.is_none() && p.def == c.def);
    if (c.object_id.is_some() && owned.is_none()) || (c.object_id.is_none() && in_hand.is_none()) {
        ui.ask(|h| h.game_mut().build.customising = None);
        return;
    }
    let Some(def) = v.content.object(&c.def) else {
        return;
    };
    if ui
        .studio
        .as_ref()
        .is_none_or(|s| s.def != c.def || s.object != c.object_id)
    {
        let before = match owned {
            Some(o) => o.colors.clone(),
            None => in_hand.and_then(|p| p.colors.clone()),
        };
        ui.studio = Some(Studio {
            def: c.def.clone(),
            object: c.object_id,
            draft: before.clone(),
            before,
            part: None,
        });
    }
    let slots = (v.paint)(&def.model);
    let canvas = b.canvas();
    let side = 400f32.min(canvas[0] * 0.42);
    let title = format!("Colours of the {}", def.name);
    let layer = El::row()
        .key("studio")
        .cover()
        .gap(16.0)
        .pad(16.0)
        .look(Look {
            paint: crate::layout::Paint::Linear {
                to: rgb(0xd6cec2, 0.92),
                angle: 180.0,
            },
            color: rgb(0xf3ece2, 0.86),
            ..Look::NONE
        })
        .role("dialog")
        .named(&title)
        .attr("aria-modal", "true")
        .sense(sense::CLICK | sense::WHEEL)
        .enter(Move::FADE.over(FAST));
    b.portal(layer, |b| {
        let st = ui.studio.as_mut().expect("made above");
        // The stage: the item live, turned by dragging across it.
        let id = b.id_of("stage");
        let rect = b.rect(id);
        let stage = El::new()
            .key("stage")
            .grow()
            .h_full()
            .clip()
            .look(Look {
                paint: crate::layout::Paint::Radial {
                    to: rgb(0xffffff, 0.0),
                },
                color: rgb(0xffffff, 0.75),
                radius: 18.0,
                ..Look::NONE
            })
            .role("img")
            .named(&format!("The {}", def.name))
            .sense(sense::CLICK | sense::DRAG);
        let staged = v.staged;
        let draft = st.draft.clone();
        let mut reset = false;
        let r = b.with(stage, |b| {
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
            }
            let hint = El::text("Drag to turn", Style::new(13.0, 650), TEXT_MUTED)
                .absolute(None, None, None, Some(14.0))
                .align_self(crate::layout::taffy::AlignSelf::CENTER)
                .pad_xy(12.0, 4.0)
                .bg(SURFACE, RADIUS_PILL)
                .through();
            b.with(
                El::row()
                    .key("hint-row")
                    .absolute(Some(0.0), None, Some(0.0), Some(14.0))
                    .center()
                    .through(),
                |b| {
                    b.add(hint);
                },
            );
            let corner = El::row()
                .key("reset")
                .absolute(Some(12.0), Some(12.0), None, None);
            b.with(corner, |b| {
                let none = draft.as_ref().is_none_or(PartColors::is_empty);
                reset = b
                    .button(
                        Button::new("Reset all")
                            .tone(Tone::Plain)
                            .disabled(none)
                            .tip("Every part as it's made"),
                    )
                    .clicked;
            });
        });
        if reset {
            st.draft = None;
        }
        if let Some(rect) = rect {
            ui.stage = Some(Stage {
                model: def.model.clone(),
                footprint: def.footprint.map_or([1.0, 1.0], |f| [f.0, f.1]),
                colors: st.draft.clone(),
                rect,
                drag: r.drag,
                turntable: false,
            });
        }
        // The parts, each with its palette when chosen.
        let st = ui.studio.as_mut().expect("made above");
        let coloured = slots
            .iter()
            .filter(|s| {
                st.draft
                    .as_ref()
                    .is_some_and(|d| d.get(&s.material).is_some())
            })
            .count();
        let chosen = st
            .part
            .clone()
            .or_else(|| slots.first().map(|s| s.material.clone()));
        let panel = El::column()
            .key("panel")
            .w(side)
            .fixed()
            .h_full()
            .gap(12.0)
            .pad(18.0)
            .look(Look {
                radius: 18.0,
                ..glass()
            })
            .sense(sense::CLICK);
        let mut done = None;
        b.with(panel, |b| {
            b.with(El::column().key("header").gap(2.0), |b| {
                b.eyebrow("Colours");
                b.add(El::text(&def.name, HEADING, TEXT_STRONG).wrapped());
                let words = if coloured > 0 {
                    format!("{coloured} of {} parts coloured", slots.len())
                } else {
                    "As made".into()
                };
                b.add(
                    El::text(
                        &format!("{words} · free, it works the same"),
                        SMALL,
                        TEXT_MUTED,
                    )
                    .wrapped(),
                );
            });
            let parts = El::column()
                .key("parts")
                .gap(4.0)
                .w_full()
                .role("radiogroup")
                .named("Parts");
            b.scroll(parts, |b| {
                for s in &slots {
                    let open = chosen.as_deref() == Some(s.material.as_str());
                    let color = st.draft.as_ref().and_then(|d| d.get(&s.material)).cloned();
                    let el = El::column()
                        .key(s.material.as_str())
                        .w_full()
                        .bg(if open { SURFACE } else { CLEAR }, 12.0);
                    b.with(el, |b| {
                        let row = El::row()
                            .key("row")
                            .gap(10.0)
                            .pad_xy(10.0, 8.0)
                            .w_full()
                            .align(AlignItems::CENTER)
                            .access(Kind::Button, &s.label)
                            .role("radio")
                            .attr("aria-checked", open.to_string())
                            .sense(FOCUSABLE);
                        let fill = color
                            .as_deref()
                            .map_or(SURFACE, |c| rgb(words::hex(c), 1.0));
                        let r = b.with(row, |b| {
                            b.with(
                                El::row()
                                    .size(22.0, 22.0)
                                    .center()
                                    .fixed()
                                    .look(Look::fill(fill, 7.0).border(1.0, rgb(0, 0.12))),
                                |b| {
                                    if color.is_none() {
                                        b.icon("build.made", 12.0, TEXT_MUTED);
                                    }
                                },
                            );
                            b.add(El::text(&s.label, STRONG, TEXT).grow().cut());
                            b.add(
                                El::text(
                                    &words::color_name(v.content, color.as_deref()),
                                    SMALL,
                                    TEXT_MUTED,
                                )
                                .fixed(),
                            );
                        });
                        if r.clicked {
                            st.part = Some(s.material.clone());
                        }
                        if open {
                            b.with(
                                El::column()
                                    .key("pick")
                                    .pad_ltrb(10.0, 0.0, 10.0, 10.0)
                                    .w_full(),
                                |b| {
                                    if let Some(pick) = swatches(
                                        b,
                                        v,
                                        color.as_deref(),
                                        &format!("Colour of the {}", s.label.to_lowercase()),
                                    ) {
                                        st.part = Some(s.material.clone());
                                        st.draft = with_color(
                                            st.draft.as_ref(),
                                            &s.material,
                                            pick.as_deref(),
                                        );
                                    }
                                },
                            );
                        }
                    });
                }
            });
            b.with(
                El::row()
                    .key("footer")
                    .gap(8.0)
                    .w_full()
                    .justify(crate::layout::taffy::JustifyContent::END),
                |b| {
                    if b.button(Button::new("Cancel").tone(Tone::Ghost)).clicked {
                        done = Some(false);
                    }
                    if b.button(Button::new("Done").primary()).clicked {
                        done = Some(true);
                    }
                },
            );
        });
        // Escape is the session's (it closes the studio as Cancel).
        if let Some(done) = done {
            let changed = !same(st.draft.as_ref(), st.before.as_ref());
            let colors = st.draft.clone().filter(|c| !c.is_empty());
            let object = st.object;
            if done && changed {
                ui.play("paint");
                ui.ask(move |h| match object {
                    Some(id) => h.recolor(id, colors.as_ref()),
                    None => h.color_placing(colors),
                });
            }
            ui.ask(|h| h.game_mut().build.customising = None);
        }
    });
}
