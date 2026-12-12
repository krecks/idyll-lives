//! The menus over the scene: a thing's pie menu and a resident's social menu. Neither has a backdrop: the world behind keeps its clicks and camera drags (a click on
//! the scene closes them: the session's), Escape closes them (the session's Escape ladder).

use super::{Hud, View, face, rel_track};
use crate::a11y::Kind;
use crate::kit::theme::*;
use crate::kit::{Build, Button, El};
use crate::layout::sense;
use crate::layout::taffy::{AlignItems, JustifyContent};
use crate::text::Style;
use client_base::protocol_command::ItemAction;
use client_logic::format::{
    Tone as ChanceTone, chance_label, chemistry_label, friend_label, romance_label,
};

/// The ring's radius (px).
const RADIUS: f32 = 96.0;
/// The entry that draws or opens curtains (-1 is a lamp's switch).
const CURTAINS: f64 = -2.0;

pub(super) fn pie(b: &mut Build, h: &mut Hud, v: &View) {
    let g = v.game;
    let Some(menu) = g.live.menu.clone() else {
        return;
    };
    let canvas = b.canvas();
    let n = menu.items.len().max(1) as f32;
    let radius = RADIUS + ((n - 6.0).max(0.0) * 10.0).min(44.0);
    // Keep the ring and wide pills inside the viewport.
    let pad_x = (radius + 110.0).min((canvas[0] / 2.0 - 8.0).max(radius));
    let pad_y = (radius + 36.0).min((canvas[1] / 2.0 - 8.0).max(radius));
    let cx = (menu.x as f32).clamp(pad_x, (canvas[0] - pad_x).max(pad_x));
    let cy = (menu.y as f32).clamp(pad_y, (canvas[1] - pad_y).max(pad_y));
    let actor_id = menu.ground.map_or(g.people.selected, |gr| gr.sim);
    let actor = g.people.sims.iter().find(|s| s.id == actor_id);
    let layer = El::new()
        .key(("pie", menu.object_id as i64, menu.item_id.map(|i| i as i64)))
        .cover()
        .access(Kind::Box, "")
        .role("menu")
        .named(&menu.title)
        .class("pie");
    b.with(layer, |b| {
        let title = match actor {
            Some(a) => format!("{} · {}", menu.title, a.name),
            None => menu.title.clone(),
        };
        let tw = b.rect(b.id_of("title")).map_or(120.0, |r| r[2]);
        let mut title_look = glass();
        title_look.color = GLASS_STRONG;
        title_look.radius = RADIUS_PILL;
        title_look.shadow = SHADOW_MD;
        b.add(
            El::text(&title, Style::new(12.5, 700), TEXT_STRONG)
                .key("title")
                .pad_xy(13.0, 6.0)
                .absolute(Some(cx - tw / 2.0), Some(cy - 14.0), None, None)
                .look(title_look)
                .access(Kind::Box, "")
                .class("title"),
        );
        let mut entries = Vec::new();
        for (i, item) in menu.items.iter().enumerate() {
            let poor = item.cost.is_some_and(|c| c > g.people.funds);
            let angle = -std::f32::consts::FRAC_PI_2 + i as f32 * std::f32::consts::TAU / n;
            let (dx, dy) = (angle.cos() * radius, angle.sin() * radius);
            let key = ("item", item.index as i64);
            let w = b.rect(b.id_of(key)).map_or(120.0, |r| r[2]);
            let id = b.id_of(key);
            let (hovered, _) = b.held(id);
            let enabled = !item.disabled && !poor;
            let lit = hovered && enabled;
            let mut item_look = glass();
            item_look.color = if lit { SURFACE } else { GLASS_STRONG };
            item_look.radius = RADIUS_PILL;
            item_look.border = if lit { 1.5 } else { 1.0 };
            item_look.border_color = if lit { ACCENT } else { GLASS_BORDER };
            item_look.shadow = if lit { SHADOW_MENU } else { SHADOW_MD };
            let mut el = El::row()
                .key(key)
                .gap(4.0)
                .h(34.0)
                .pad_xy(14.0, 0.0)
                .align(AlignItems::CENTER)
                .absolute(Some(cx + dx - w / 2.0), Some(cy + dy - 17.0), None, None)
                .look(item_look)
                .access(Kind::Button, &item.label)
                .role("menuitem")
                .class("item");
            if poor {
                el = el.tip(&format!(
                    "Can't afford — costs {}",
                    v.money(item.cost.unwrap_or(0.0))
                ));
            }
            el = if enabled {
                el.sense(sense::CLICK | sense::HOVER | sense::FOCUS | sense::KEYS)
            } else {
                el.attr("disabled", "").opacity(0.5)
            };
            if i == 0 {
                el = el.autofocus();
            }
            let r = b.with(el, |b| {
                b.add(El::text(
                    &item.label,
                    Style::new(13.0, 600),
                    if lit { ACCENT } else { TEXT_STRONG },
                ));
                if let Some(cost) = item.cost {
                    b.add(
                        El::text(
                            &format!(" · {}", v.money(cost)),
                            Style::new(12.0, 650),
                            if poor { BAD } else { GOOD },
                        )
                        .tabular(),
                    );
                }
            });
            if r.clicked {
                let (index, object, item_id, ground) =
                    (item.index, menu.object_id, menu.item_id, menu.ground);
                h.act(move |p| {
                    if let Some(gr) = ground {
                        p.walk_to(gr.sim, gr.x, gr.z);
                    } else if let Some(item) = item_id {
                        p.use_item(
                            item,
                            if index == 0.0 {
                                ItemAction::Eat
                            } else {
                                ItemAction::Clear
                            },
                        );
                    } else if index == CURTAINS {
                        p.draw_curtains(object);
                    } else if index < 0.0 {
                        p.switch_lamp(object);
                    } else {
                        p.use_object(object, index);
                    }
                });
            }
            entries.push((r, enabled));
        }
        b.menu_keys(&entries);
    });
}

pub(super) fn social(b: &mut Build, h: &mut Hud, v: &View) {
    let g = v.game;
    let Some(menu) = g.live.social_menu.clone() else {
        return;
    };
    let Some(target) = g.people.roster.iter().find(|s| s.id == menu.target) else {
        return;
    };
    let household = (target.household >= 0.0)
        .then(|| g.people.households.get(target.household as usize))
        .flatten();
    let mine = household.is_some_and(|h| h.player);
    let rels = &g.people.relationships;
    let rel = rels
        .iter()
        .find(|r| r.a == g.people.selected && r.b == menu.target);
    let back = rels
        .iter()
        .find(|r| r.a == menu.target && r.b == g.people.selected);
    let canvas = b.canvas();
    let left = (menu.x as f32 + 16.0).min(canvas[0] - 340.0);
    let top = (menu.y as f32 - 120.0).max(70.0).min(canvas[1] - 460.0);
    let name = format!("Interact with {}", target.name);
    let panel = El::column()
        .key(("social", menu.target as i64))
        .w(320.0)
        .max_h(440.0)
        .gap(10.0)
        .pad(14.0)
        .absolute(Some(left), Some(top), None, None)
        .look(glass())
        .sense(sense::CLICK)
        .access(Kind::Box, "")
        .role("dialog")
        .named(&name)
        .class("social glass")
        .enter(crate::kit::Move::RISE);
    let id = target.id;
    let target_name = target.name.clone();
    b.with(panel, |b| {
        b.with(
            El::row().key("head").gap(10.0).align(AlignItems::CENTER),
            |b| {
                face(b, v, id, &target_name, None, 46.0);
                b.with(El::column().grow().min_w(0.0), |b| {
                    b.add(El::text(&target_name, Style::new(14.0, 700), TEXT_STRONG));
                    let sub = if mine {
                        "Your household".to_string()
                    } else {
                        format!("The {}s", household.map_or("", |h| h.name.as_str()))
                    };
                    super::muted(b, &sub, 12.0);
                });
                if b.button(Button::new(&format!("Look at {target_name}")).class("btn switch"))
                    .clicked
                {
                    h.act(move |p| p.inspect(Some(id)));
                }
            },
        );
        match rel {
            Some(rel) => {
                b.with(El::column().key("bars").gap(4.0).class("bars"), |b| {
                    b.with(
                        El::row().gap(8.0).justify(JustifyContent::SPACE_BETWEEN),
                        |b| {
                            b.add(
                                El::text(
                                    friend_label(
                                        rel.friendship,
                                        back.map_or(0.0, |b| b.friendship),
                                    ),
                                    Style::new(12.0, 600),
                                    TEXT,
                                )
                                .w(110.0),
                            );
                            b.with(El::new().grow(), |b| rel_track(b, rel.friendship, false));
                        },
                    );
                    if rel.romance > 0.0 || rel.partners {
                        b.with(El::row().gap(8.0), |b| {
                            b.add(
                                El::text(
                                    romance_label(Some(rel)).unwrap_or("Romance"),
                                    Style::new(12.0, 600),
                                    TEXT,
                                )
                                .w(110.0),
                            );
                            b.with(El::new().grow(), |b| rel_track(b, rel.romance, true));
                        });
                    }
                    super::muted(b, chemistry_label(rel.chemistry), 11.5);
                });
            }
            None => super::muted(b, "You haven't met yet.", 12.5),
        }
        b.scroll(
            El::column()
                .key("options")
                .gap(4.0)
                .grow()
                .min_h(0.0)
                .class("options"),
            |b| {
                let llm = v.llm_chosen();
                let tip = if llm {
                    format!("Say something to {target_name}")
                } else {
                    "Turn on voices with lines by the language model in Settings".to_string()
                };
                if option(
                    b,
                    "talk",
                    "icon.ui.voice",
                    "Talk…",
                    if llm { "type" } else { "model off" },
                    TEXT_MUTED,
                    !llm,
                    &tip,
                )
                .clicked
                {
                    h.act(move |p| p.open_talk(Some(id)));
                }
                let Some(options) = &menu.options else {
                    super::muted(b, "…", 12.0);
                    return;
                };
                for (cat, label) in [
                    ("friendly", "Friendly"),
                    ("romantic", "Romantic"),
                    ("mean", "Mean"),
                    ("makeup", "Make up"),
                ] {
                    let list: Vec<_> = options.iter().filter(|o| o.category == cat).collect();
                    if list.is_empty() {
                        continue;
                    }
                    b.with(El::column().key(cat).gap(2.0).class("list"), |b| {
                        b.eyebrow(label);
                        for o in list {
                            let c = chance_label(o.chance);
                            let ink = match c.tone {
                                ChanceTone::Good => GOOD,
                                ChanceTone::Bad => BAD,
                                _ => WARN,
                            };
                            let icon = v
                                .content
                                .social(o.index as usize)
                                .map_or("", |s| s.icon.as_str());
                            if option(
                                b,
                                o.index as i64,
                                icon,
                                &o.label,
                                c.text,
                                ink,
                                o.chance <= 0.0,
                                "",
                            )
                            .clicked
                            {
                                let index = o.index;
                                h.act(move |p| p.socialize(id, index));
                            }
                        }
                    });
                }
            },
        );
    });
}

/// One choice of the social menu: its icon, words, and the chance on the right.
#[allow(clippy::too_many_arguments)]
fn option(
    b: &mut Build,
    key: impl std::hash::Hash,
    icon: &str,
    label: &str,
    chance: &str,
    ink: crate::paint::Color,
    disabled: bool,
    tip: &str,
) -> crate::kit::Response {
    let id = b.id_of(("option", &key));
    let (hovered, _) = b.held(id);
    let mut el = El::row()
        .key(("option", key))
        .gap(8.0)
        .h(34.0)
        .pad_xy(10.0, 0.0)
        .bg(
            if hovered && !disabled {
                HAIRLINE
            } else {
                CLEAR
            },
            RADIUS_SM,
        )
        .access(Kind::Button, label)
        .class("option");
    if !tip.is_empty() {
        el = el.tip(tip);
    }
    el = if disabled {
        el.attr("disabled", "").opacity(0.45)
    } else {
        el.sense(sense::CLICK | sense::HOVER | sense::FOCUS)
    };
    b.with(el, |b| {
        b.icon(icon, 16.0, TEXT_MUTED);
        b.add(El::text(label, Style::new(13.0, 600), TEXT).grow());
        b.add(El::text(chance, Style::new(11.0, 650), ink));
    })
}
