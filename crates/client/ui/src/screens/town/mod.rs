//! The town view's screens (RUST-PLAN.md 4.3 "Town view", U-03): the tags over the residents, places, homes and
//! streets (`TownTags.svelte`, as overlay quads), the left column with the card of the tag clicked, "Today in …"
//! and the tag menu (`TownSide.svelte`), and the pin over the building the card is about (`ChosenPin.svelte`).
//!
//! The tags fade in with the town view's blend; the household's own come first and always, the rest by rank, each
//! kept near its point or hidden, all inside the screen and clear of the HUD's panels (`client_logic::tag_layout`).
//! Their words are worked out when the game's state changes; where they stand, each frame from the picture, laid out
//! again only when a point, a size, the screen or the panels changed since the last frame, and a tag's words are
//! measured only when they change (`Counts`).

pub mod places;
pub mod tags;

#[cfg(test)]
mod tests;

pub use places::{
    HomeForSale, homes_for_sale as homes_of, name_labels, open_state, open_text, town_places,
};
pub use tags::{Action, Anchor, TAG_ORDER, TownTag};

use crate::a11y::Kind;
use crate::kit::theme::*;
use crate::kit::{Build, Button, El};
use crate::layout::sense;
use crate::layout::taffy::AlignItems;
use crate::paint::rgb;
use crate::screens::live::{Counts, Hud, View, tool};
use crate::text::Style;
use client_base::protocol_town::{LotsAndFlats, lot_of};
use client_logic::format::WEEKDAYS;
use client_logic::game_state::{Chosen, ChosenKind, GameMode};
use client_logic::place::{lot_in_sentence, plot_info};
use client_logic::tag_layout::{Box as TagBox, TagSpot, layout_tags};
use client_logic::town_small::{
    MINE_SEEN, TAGS_FROM, TodayJob, TodayMember, TodayPlan, TodayRules, TodaySchool, event_text,
    mine_fade, next_events, tag_fade, wait_text,
};

/// A pill's stem (px), the margin kept from the screen's edge and round the HUD's panels.
const STEM: f64 = 10.0;
const EDGE_PX: f64 = 8.0;
const PANEL: f64 = 4.0;

/// A tag laid out: where it stands (its foot's middle), its size, and whether it was moved off its point.
#[derive(Clone, Debug, PartialEq)]
struct Placed {
    key: String,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    edge: bool,
}

/// The tags' state between frames.
#[derive(Default)]
pub struct Tags {
    /// The tags as the game's state says them, and what that was worked out from.
    list: Vec<TownTag>,
    made_from: Option<(u64, u64, u64, [bool; 5], bool, bool)>,
    away: Vec<(f64, String, String)>,
    /// The blend's fades (in steps of 0.05), the tags on (the rest come in), near (the household's own are seen).
    pub on: bool,
    pub fade: f64,
    pub mine: f64,
    pub near: bool,
    /// Each tag's words and size (px), measured when its words change.
    sizes: Vec<(String, String, f32, f32)>,
    /// What the last layout was given, and what it gave.
    laid_in: Vec<f64>,
    placed: Vec<Placed>,
    /// The HUD's panels no tag covers (px), from the last layout.
    panels: Vec<[f32; 4]>,
}

impl Tags {
    /// How many tags the game's state says, and how many are shown.
    pub fn shown(&self) -> (usize, usize) {
        (self.list.len(), self.placed.len())
    }

    /// Whether the tags follow the picture: frames must keep coming while the town view is in.
    pub fn live(&self) -> bool {
        self.near
    }

    /// The tags' frame: the fades, the words when the state changed, the layout when anything it reads changed.
    /// Whether what is shown changed. `measure` gives a tag's words' width at a size and weight.
    pub(crate) fn frame(
        &mut self,
        v: &View,
        counts: &mut Counts,
        filters: [bool; 5],
        measure: &mut dyn FnMut(&str, f32, u16) -> f32,
    ) -> bool {
        let g = v.game;
        let live = g.live.mode == GameMode::Live;
        let blend = if live { v.picture.blend } else { 0.0 };
        let mut changed = false;
        let on = blend >= TAGS_FROM - 0.01;
        let fade = client_base::js::round(tag_fade(blend) * 20.0) / 20.0;
        let mine = client_base::js::round(mine_fade(blend) * 20.0) / 20.0;
        let near = mine >= MINE_SEEN;
        if (on, fade, mine, near) != (self.on, self.fade, self.mine, self.near) {
            (self.on, self.fade, self.mine, self.near) = (on, fade, mine, near);
            changed = true;
        }
        if !near {
            if !self.placed.is_empty() {
                self.placed.clear();
                changed = true;
            }
            self.laid_in.clear();
            return changed;
        }
        // The words, again only when what they say may have changed.
        let from = (
            g.people.generation(),
            g.clock.generation(),
            g.place.generation(),
            filters,
            on,
            near,
        );
        if self.made_from != Some(from) {
            self.made_from = Some(from);
            let (list, away) = make_tags(v, filters, on);
            if away != self.away {
                self.away = away;
                changed = true;
            }
            if list != self.list {
                self.list = list;
                changed = true;
            }
        }
        // Which are up, and where their points are on screen.
        let scale = f64::from(v.picture.scale.max(0.1));
        let [lx, lz] = v.picture.target;
        let radius = v.picture.radius;
        let chosen_key = v.town_hud.chosen.as_ref().and_then(|c| match c.kind {
            ChosenKind::Person { sim, .. } => Some(format!("p:{sim}")),
            ChosenKind::Place { place, .. } => Some(format!("pl:{place}")),
            _ => None,
        });
        let sales: Vec<(String, f64)> = self
            .list
            .iter()
            .filter_map(|t| match (t.kind, t.anchor) {
                ("sale", Anchor::At(x, z)) => Some((t.key.clone(), (x - lx).hypot(z - lz))),
                _ => None,
            })
            .collect();
        let sale_up = tags::nearest_few(&sales, tags::most_sales(radius));
        let areas = v
            .town_map
            .world
            .as_ref()
            .and_then(|w| w.meta.as_ref())
            .and_then(|m| m.areas.as_deref())
            .unwrap_or(&[]);
        let places_up = tags::places_in_view(&self.list, areas, [lx, lz], radius);
        let canvas = v.picture.canvas;
        let area = TagBox {
            l: EDGE_PX,
            t: EDGE_PX,
            r: f64::from(canvas[0]) - EDGE_PX,
            b: f64::from(canvas[1]) - EDGE_PX,
        };
        let mut spots: Vec<TagSpot> = Vec::new();
        let mut keys: Vec<usize> = Vec::new();
        let mut given: Vec<f64> = vec![area.l, area.t, area.r, area.b];
        for p in &self.panels {
            given.extend(p.iter().map(|x| f64::from(*x)));
        }
        for (i, t) in self.list.iter().enumerate() {
            if let Some([lo, hi]) = t.radius
                && (radius < lo || radius > hi)
            {
                continue;
            }
            let up = match t.kind {
                "sale" => sale_up.contains(&t.key),
                "places" => places_up.contains(&t.key),
                _ => true,
            };
            let wins = if Some(&t.key) == chosen_key.as_ref() {
                Some(0.0)
            } else if t.kind == "household" {
                Some(1.0)
            } else {
                None
            };
            if !up && wins.is_none() {
                continue;
            }
            let point = match t.anchor {
                Anchor::Sim(id) => (v.picture.spot)(id),
                Anchor::At(x, z) => Some([x, (v.picture.ground)(x, z), z]),
            };
            let Some([x, y, z]) = point else { continue };
            let Some([px, py]) = (v.picture.project)(x, y + t.lift, z) else {
                continue;
            };
            let (sx, sy) = (px / scale, py / scale);
            if sx < area.l || sx > area.r || sy < area.t || sy > area.b {
                continue;
            }
            // The words' size, measured when they change.
            let text = format!("{}|{}", t.title, t.detail);
            let (w, h) = match self.sizes.iter().find(|s| s.0 == t.key) {
                Some(s) if s.1 == text => (s.2, s.3),
                _ => {
                    counts.tag_measures += 1;
                    let name = t.kind == "names";
                    let (w, h) = if name {
                        (
                            measure(&t.title, if t.tone == "area" { 14.0 } else { 12.0 }, 700)
                                + 16.0,
                            20.0,
                        )
                    } else {
                        let words = measure(&t.title, 12.0, 700)
                            + if t.detail.is_empty() {
                                0.0
                            } else {
                                6.0 + measure(&t.detail, 11.0, 500)
                            };
                        (words + 28.0, 24.0)
                    };
                    self.sizes.retain(|s| s.0 != t.key);
                    self.sizes.push((t.key.clone(), text, w, h));
                    (w, h)
                }
            };
            let name = t.kind == "names";
            let held = self.placed.iter().any(|p| p.key == t.key);
            let hh = if name {
                f64::from(h)
            } else {
                f64::from(h) + STEM
            };
            let spot = TagSpot {
                sx,
                sy: if name { sy + f64::from(h) / 2.0 } else { sy },
                w: f64::from(w),
                h: hh,
                rank: tags::tag_rank(t),
                capped: false,
                wins,
                held,
                x: 0.0,
                y: 0.0,
                crowded: false,
            };
            given.extend([
                spot.sx,
                spot.sy,
                spot.w,
                spot.h,
                spot.rank,
                spot.wins.unwrap_or(-1.0),
                f64::from(u8::from(held)),
                i as f64,
            ]);
            spots.push(spot);
            keys.push(i);
        }
        if given == self.laid_in {
            counts.tag_skips += 1;
            return changed;
        }
        counts.tag_layouts += 1;
        self.laid_in = given;
        let blocks: Vec<TagBox> = self
            .panels
            .iter()
            .map(|p| TagBox {
                l: f64::from(p[0]) - PANEL,
                t: f64::from(p[1]) - PANEL,
                r: f64::from(p[0] + p[2]) + PANEL,
                b: f64::from(p[1] + p[3]) + PANEL,
            })
            .collect();
        layout_tags(&mut spots, &area, &blocks);
        let mut placed = Vec::new();
        for (s, i) in spots.iter().zip(keys) {
            if s.crowded {
                continue;
            }
            let t = &self.list[i];
            let name = t.kind == "names";
            let size = self
                .sizes
                .iter()
                .find(|x| x.0 == t.key)
                .map_or((0.0, 0.0), |x| (x.2, x.3));
            placed.push(Placed {
                key: t.key.clone(),
                x: s.x as f32,
                y: if name {
                    (s.y - s.h / 2.0) as f32
                } else {
                    s.y as f32
                },
                w: size.0,
                h: size.1,
                edge: !name && ((s.x - s.sx).abs() > 2.0 || (s.y - s.sy).abs() > 2.0),
            });
        }
        if placed != self.placed {
            self.placed = placed;
            changed = true;
        }
        changed
    }
}

/// The tags as the game's state says them (`TownTags.svelte`'s `tags`), and the household's members away at no
/// place (id, name, where).
fn make_tags(v: &View, filters: [bool; 5], on: bool) -> (Vec<TownTag>, Vec<(f64, String, String)>) {
    let g = v.game;
    let meta = v.town_map.world.as_ref().and_then(|w| w.meta.as_deref());
    let places = town_places(meta, &g.place.plots);
    let in_town = |id: f64| g.people.roster.iter().any(|r| r.id == id);
    let members: Vec<_> = g
        .people
        .sims
        .iter()
        .filter(|s| in_town(s.id) && v.players(s.household))
        .collect();
    let member_ids: Vec<f64> = members.iter().map(|s| s.id).collect();
    let gone = |id: f64| {
        g.people
            .roster
            .iter()
            .find(|r| r.id == id)
            .map(|r| r.gone.is_some())
    };
    let gender = |id: f64| {
        g.people
            .roster
            .iter()
            .find(|r| r.id == id)
            .map(|r| r.gender.clone())
    };
    let time = |m: f64| v.time(m);
    let pupil = |stage: Option<&str>| {
        stage.is_some_and(|st| {
            v.content
                .life_stages
                .iter()
                .any(|s| s.id == st && s.school == Some(true))
        })
    };
    let areas = meta.and_then(|m| m.areas.as_deref()).unwrap_or(&[]);
    let w = tags::TagWorld {
        sims: g.people.sims.iter().filter(|s| in_town(s.id)).collect(),
        roster_gone: &gone,
        gender: &gender,
        households: &g.people.households,
        lots: v.lots(),
        relationships: &g.people.relationships,
        places: &places,
        minute: g.clock.minute,
        weekday: g.clock.weekday,
        time: &time,
        days: &WEEKDAYS,
        pupil: &pupil,
        areas,
    };
    let (household, away) = tags::household_tags(&members, &w);
    let mut out = Vec::new();
    if filters[0] {
        out.extend(household);
        let home_plot = v.home();
        let home = home_plot.and_then(|h| {
            plot_info(
                &v.lots(),
                Some(lot_of(
                    &LotsAndFlats {
                        plots: &g.place.plots,
                        flats: Some(&g.place.flats),
                    },
                    h,
                )),
            )
        });
        if let Some(t) = tags::home_tag(home.as_ref(), &members, home_plot) {
            out.push(t);
        }
    }
    if !on {
        return (out, away);
    }
    let people = tags::your_people(&member_ids, &w, 16);
    if filters[1] {
        out.extend(tags::people_tags(&people, &w, v.home()));
    }
    if filters[2] {
        let mut yours: Vec<(f64, String)> =
            members.iter().map(|s| (s.id, s.name.clone())).collect();
        for p in &people {
            yours.push((
                p.sim,
                g.people
                    .sims
                    .iter()
                    .find(|s| s.id == p.sim)
                    .map_or(String::new(), |s| s.name.clone()),
            ));
        }
        out.extend(tags::place_tags(&w, &yours));
    }
    if filters[3] {
        let money = |n: f64| v.money(n);
        let homes = homes_for_sale(v);
        out.extend(tags::sale_tags(
            &homes,
            &v.lots(),
            if g.place.creative { None } else { Some(&money) },
        ));
    }
    if filters[4] {
        out.extend(tags::name_tags(&name_labels(meta)));
    }
    (out, away)
}

/// The homes nobody lives in, priced.
pub fn homes_for_sale(v: &View) -> Vec<HomeForSale> {
    let g = v.game;
    let households: Vec<Option<f64>> = g.people.households.iter().map(|h| h.plot).collect();
    places::homes_for_sale(
        &g.place.plots,
        &households,
        v.content.economy.home_price.as_ref(),
        &g.place.flats,
    )
}

/// A home for sale in words (the town map's): "For sale · from $120,000 · 2 floors, 96 m² of house on 12 × 16 m".
pub fn sale_text(v: &View, h: &HomeForSale) -> String {
    let r = |x: f64| client_base::js::number_to_string(client_base::js::round(x));
    let n = client_base::js::number_to_string;
    let price = if h.price != 0.0 && !v.game.place.creative {
        format!("from {}", v.money(h.price))
    } else {
        String::new()
    };
    let size = if h.flat {
        format!("a flat of {} m²", r(h.floor))
    } else {
        let house = if h.floor != 0.0 {
            format!(
                "{}{} m² of house",
                if h.storeys > 1.0 {
                    format!("{} floors, ", n(h.storeys))
                } else {
                    String::new()
                },
                r(h.floor)
            )
        } else {
            "an empty lot".into()
        };
        format!("{house} on {} × {} m", n(h.w), n(h.d))
    };
    ["For sale".to_string(), price, size]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" · ")
}

fn tone_of(tone: &str) -> ([f32; 4], [f32; 4]) {
    match tone {
        "mine" => (ACCENT, TEXT_INVERSE),
        "person" => (rgb(0xd9577f, 1.0), TEXT_INVERSE),
        "place" => (rgb(0x2f8f5b, 1.0), TEXT_INVERSE),
        "closed" => (rgb(0x8b95ad, 1.0), TEXT_INVERSE),
        "sale" => (rgb(0xf0b54a, 1.0), TEXT_STRONG),
        _ => ([0.0; 4], TEXT_STRONG),
    }
}

/// The tags over the town (`TownTags.svelte`): under everything else.
pub(crate) fn tags(b: &mut Build, h: &mut Hud, v: &View) {
    // (The panels no tag covers: the HUD's glass, from the last layout.)
    let panels: Vec<[f32; 4]> = [
        "left",
        "clockzone",
        "right",
        "strip",
        "simpanel",
        "journal",
        "feed",
        "town",
        "side",
        "place",
    ]
    .iter()
    .filter_map(|k| b.rect(b.id_of(*k)))
    .collect();
    let t = &mut h.tags;
    t.panels = panels;
    if !t.near || v.game.live.mode != GameMode::Live {
        return;
    }
    let layer = El::new()
        .key("tags")
        .cover()
        .access(Kind::Box, "")
        .named("Town")
        .class("tags");
    let placed = t.placed.clone();
    let list = t.list.clone();
    let (fade, mine) = (t.fade as f32, t.mine as f32);
    b.with(layer, |b| {
        for p in &placed {
            let Some(tag) = list.iter().find(|x| x.key == p.key) else {
                continue;
            };
            let alpha = if tag.kind == "household" { mine } else { fade };
            let name = tag.kind == "names";
            let el = El::column()
                .align(AlignItems::CENTER)
                .key(p.key.as_str())
                .absolute(
                    Some(p.x - p.w / 2.0),
                    Some(p.y - if name { p.h / 2.0 } else { p.h + STEM as f32 }),
                    None,
                    None,
                )
                .opacity(alpha)
                .access(Kind::Box, "")
                .class(if name {
                    "pin name"
                } else if tag.kind == "household" {
                    "pin own"
                } else {
                    "pin"
                });
            let r = b.with(el, |b| {
                if name {
                    let size = if tag.tone == "area" { 14.0 } else { 12.0 };
                    b.add(
                        El::text(&tag.title, Style::new(size, 700), TEXT_STRONG)
                            .pad_xy(6.0, 1.0)
                            .bg(rgb(0xffffff, 0.55), RADIUS_PILL)
                            .through(),
                    );
                    return;
                }
                let (dot, ink) = tone_of(tag.tone);
                let mut pill = El::row()
                    .key("tag")
                    .gap(5.0)
                    .h(24.0)
                    .pad_xy(9.0, 0.0)
                    .align(AlignItems::CENTER)
                    .look(
                        crate::layout::Look::fill(GLASS_STRONG, RADIUS_PILL)
                            .border(1.0, GLASS_BORDER)
                            .shadow(SHADOW_SM),
                    );
                let tip = if tag.detail.is_empty() {
                    tag.title.clone()
                } else {
                    format!("{} · {}", tag.title, tag.detail)
                };
                pill = if tag.action.is_some() {
                    pill.access(Kind::Button, &tag.title)
                        .class(&format!("tag {}", tag.tone))
                        .tip(&tip)
                        .sense(sense::CLICK | sense::HOVER | sense::FOCUS)
                } else {
                    pill.access(Kind::Box, &tag.title)
                        .class(&format!("tag {}", tag.tone))
                };
                let r = b.with(pill, |b| {
                    b.add(
                        El::new()
                            .size(7.0, 7.0)
                            .fixed()
                            .bg(if dot[3] > 0.0 { dot } else { TEXT_MUTED }, 3.5),
                    );
                    b.add(El::text(&tag.title, Style::new(12.0, 700), TEXT_STRONG).leading(1.2));
                    if !tag.detail.is_empty() {
                        b.add(
                            El::text(&tag.detail, Style::new(11.0, 500), TEXT_MUTED).leading(1.2),
                        );
                    }
                });
                let _ = ink;
                if !p.edge {
                    b.add(
                        El::new()
                            .key("stem")
                            .w(2.0)
                            .h(STEM as f32)
                            .bg(GLASS_STRONG, 1.0)
                            .through(),
                    );
                }
                if r.clicked
                    && let Some(a) = tag.action
                {
                    choose(h, v, tag, a);
                }
            });
            let _ = r;
        }
    });
}

/// A click on a tag: the camera glides there; the household's resident is selected, your people and places open a
/// card, a home for sale opens on the town map.
fn choose(h: &mut Hud, v: &View, tag: &TownTag, a: Action) {
    let at = match tag.anchor {
        Anchor::Sim(id) => (v.picture.spot)(id).map(|p| [p[0], p[2]]),
        Anchor::At(x, z) => Some([x, z]),
    };
    let (title, detail) = (tag.title.clone(), tag.detail.clone());
    let meta = v.town_map.world.as_ref().and_then(|w| w.meta.as_deref());
    let place_plot = |i: usize| {
        town_places(meta, &v.game.place.plots)
            .get(i)
            .map(|p| p.plot)
    };
    match a {
        Action::Select(sim) => {
            if let Some([x, z]) = at {
                h.act(move |p| p.glide(x, z, None, Some(sim)));
            }
        }
        Action::Home => {
            if let Some([x, z]) = at {
                h.act(move |p| p.glide(x, z, Some(24.0), None));
            }
        }
        Action::Person { sim, plot } => {
            h.act(move |p| {
                if let Some([x, z]) = at {
                    p.glide(x, z, Some(60.0), None);
                }
                p.town_hud_mut().chosen = Some(Chosen {
                    kind: ChosenKind::Person { sim, plot },
                    title,
                    detail,
                });
            });
        }
        Action::Place(place) => {
            let plot = place_plot(place);
            h.act(move |p| {
                if let Some([x, z]) = at {
                    p.glide(x, z, Some(60.0), None);
                }
                p.town_hud_mut().chosen = Some(Chosen {
                    kind: ChosenKind::Place {
                        place: place as f64,
                        plot,
                    },
                    title,
                    detail,
                });
            });
        }
        Action::Sale(plot) => {
            h.act(move |p| {
                if let Some([x, z]) = at {
                    p.glide(x, z, Some(60.0), None);
                }
                p.town_hud_mut().chosen = None;
                p.town_map_mut().pick = Some(plot);
                let live = &mut p.game_mut().live;
                live.town_open = true;
                live.journal_open = false;
            });
        }
    }
}

/// Where the card's choice stands (its building's middle, its lift over the ground) and its icon.
fn chosen_anchor(v: &View, c: &Chosen) -> Option<([f64; 2], f64, &'static str)> {
    let g = v.game;
    let meta = v.town_map.world.as_ref().and_then(|w| w.meta.as_deref());
    let lot = |plot: f64| {
        plot_info(
            &v.lots(),
            Some(lot_of(
                &LotsAndFlats {
                    plots: &g.place.plots,
                    flats: Some(&g.place.flats),
                },
                plot,
            )),
        )
    };
    let of_lot = |plot: f64, icon| {
        let p = lot(plot)?;
        let [x0, z0, x1, z1] = p.house.unwrap_or([p.x, p.z, p.x + p.w, p.z + p.d]);
        Some((
            [(x0 + x1) / 2.0, (z0 + z1) / 2.0],
            3.0 + 3.0 * p.storeys.unwrap_or(1.0),
            icon,
        ))
    };
    match c.kind {
        ChosenKind::Person { .. } => None,
        ChosenKind::Place { place, .. } => {
            let places = town_places(meta, &g.place.plots);
            let p = places.get(place as usize)?;
            of_lot(p.plot, "icon.ui.town").or(Some(([p.x, p.z], 7.0, "icon.ui.town")))
        }
        ChosenKind::Flats { plot } => of_lot(plot, "icon.ui.home"),
        ChosenKind::Home { plot } => of_lot(plot, "icon.ui.home"),
    }
}

/// The pin over the building the card is about (`ChosenPin.svelte`); in the town view a place's own tag stands there.
pub(crate) fn chosen_pin(b: &mut Build, h: &mut Hud, v: &View) {
    let Some(c) = &v.town_hud.chosen else { return };
    if h.tags.on && matches!(c.kind, ChosenKind::Place { .. }) {
        return;
    }
    let Some(([x, z], lift, icon)) = chosen_anchor(v, c) else {
        return;
    };
    let scale = v.picture.scale.max(0.1);
    let ground = (v.picture.ground)(x, z);
    // (Over its roof; off the screen there, lower down its walls.)
    let Some([px, py]) = [1.0, 0.5, 0.0]
        .iter()
        .find_map(|f| (v.picture.project)(x, ground + lift * f, z))
    else {
        return;
    };
    let canvas = b.canvas();
    let w = b.rect(b.id_of("pin")).map_or(120.0, |r| r[2]);
    let x = (px as f32 / scale).clamp(8.0 + w / 2.0, canvas[0] - 8.0 - w / 2.0);
    let y = (py as f32 / scale).clamp(8.0 + 44.0, canvas[1] - 8.0);
    let drawing = b.ui.drawings.named(icon);
    b.with(
        El::row()
            .key("pin")
            .gap(5.0)
            .h(26.0)
            .pad_xy(9.0, 0.0)
            .absolute(Some(x - w / 2.0), Some(y - 26.0 - STEM as f32), None, None)
            .look(
                crate::layout::Look::fill(GLASS_STRONG, RADIUS_PILL)
                    .border(1.0, ACCENT)
                    .shadow(SHADOW_SM),
            )
            .through()
            .access(Kind::Box, "")
            .attr("aria-hidden", "true")
            .class("pin"),
        |b| {
            if let Some(d) = drawing {
                b.add(El::icon(d, 13.0, ACCENT));
            }
            b.add(El::text(&c.title, Style::new(12.0, 700), TEXT_STRONG).leading(1.2));
        },
    );
    h.tags.near |= false;
}

/// The town view's left column (`TownSide.svelte`): the card of the tag clicked, "Today in …", the tag menu.
pub(crate) fn side(b: &mut Build, h: &mut Hud, v: &View) {
    let g = v.game;
    let chosen = v.town_hud.chosen.clone();
    let on = h.tags.on;
    if chosen.is_none() && !on {
        return;
    }
    let fade = if on {
        (h.tags.fade as f32).max(0.001)
    } else {
        1.0
    };
    let col = El::column()
        .key("side")
        .w(300.0)
        .gap(GAP)
        .absolute(Some(EDGE), Some(crate::screens::live::TOP), None, None)
        .class("side");
    b.with(col, |b| {
        if let Some(c) = &chosen {
            card(b, h, v, c);
        }
        if !on {
            return;
        }
        let meta = v.town_map.world.as_ref().and_then(|w| w.meta.as_deref());
        let home = v.home().and_then(|p| plot_info(&v.lots(), Some(p)));
        let areas = meta.and_then(|m| m.areas.as_deref()).unwrap_or(&[]);
        let town = match (&home, areas.is_empty()) {
            (Some(h), false) => areas
                .get(places::area_at(h.x + h.w / 2.0, h.z + h.d / 2.0, areas))
                .map(|a| a.name.clone()),
            _ => None,
        }
        .or_else(|| meta.and_then(|m| m.name.clone()))
        .unwrap_or_else(|| "town".into());
        let content = v.content;
        let members: Vec<TodayMember> = v
            .members()
            .iter()
            .filter(|s| g.people.roster.iter().any(|r| r.id == s.id))
            .map(|s| TodayMember {
                id: s.id,
                name: s.name.clone(),
                job: s.job.as_ref().map(|j| TodayJob {
                    days: j.days.clone(),
                    start_hour: j.start_hour,
                }),
                pupil: s.stage.clone().flatten().is_some_and(|st| {
                    content
                        .life_stages
                        .iter()
                        .any(|l| l.id == st && l.school == Some(true))
                }),
                plan: s.plan.as_ref().map(|p| TodayPlan {
                    routines: p.routines.clone(),
                    skip_household: p.skip_household.clone(),
                }),
            })
            .collect();
        let rules = TodayRules {
            school: content.school.as_ref().map(|s| TodaySchool {
                start: s.start,
                days: s.days.clone(),
            }),
            visits: content
                .activities
                .iter()
                .filter(|a| a.visit == Some(true))
                .map(|a| a.id.clone())
                .collect(),
            household_routines: g.people.household_routines.clone(),
        };
        let events: Vec<_> = next_events(&members, &rules, g.clock.minute, g.clock.weekday)
            .into_iter()
            .take(3)
            .collect();
        let name = format!("Today in {town}");
        b.with(
            El::column()
                .key("today")
                .gap(6.0)
                .pad(12.0)
                .look(glass())
                .opacity(fade)
                .sense(sense::CLICK)
                .access(Kind::Box, "")
                .role("region")
                .named(&name)
                .class("card glass today fades"),
            |b| {
                b.eyebrow(&name);
                if events.is_empty() {
                    crate::screens::live::muted(b, "Nothing planned.", 12.0);
                }
                for e in &events {
                    b.with(
                        El::row().key((e.sim as i64, event_text(e.kind))).gap(8.0),
                        |b| {
                            b.add(
                                El::text(&v.time(e.minute), Style::new(12.0, 650), TEXT)
                                    .tabular()
                                    .w(64.0),
                            );
                            b.add(
                                El::text(
                                    &format!("{} · {}", e.name, event_text(e.kind)),
                                    Style::new(12.0, 550),
                                    TEXT,
                                )
                                .grow()
                                .wrapped(),
                            );
                            b.add(El::text(
                                &wait_text(e.wait, e.in_days, g.clock.weekday, &WEEKDAYS),
                                Style::new(11.0, 500),
                                TEXT_MUTED,
                            ));
                        },
                    );
                }
                for (id, who, text) in &h.tags.away {
                    b.add(
                        El::text(
                            &format!("{who} · {text}"),
                            Style::new(12.0, 500),
                            TEXT_MUTED,
                        )
                        .key(*id as i64)
                        .wrapped(),
                    );
                }
            },
        );
        const LABELS: [&str; 5] = ["Household", "People", "Places", "For sale", "Names"];
        b.with(
            El::row()
                .key("filters")
                .gap(4.0)
                .pad(6.0)
                .wrap()
                .look(glass())
                .opacity(fade)
                .sense(sense::CLICK)
                .access(Kind::Box, "")
                .role("group")
                .named("Tags")
                .class("filters glass fades"),
            |b| {
                for (i, kind) in TAG_ORDER.iter().enumerate() {
                    let shown = v.filters[i];
                    if b.button(
                        Button::new(LABELS[i])
                            .tone(crate::kit::Tone::Ghost)
                            .pressed(shown)
                            .class("chip"),
                    )
                    .clicked
                    {
                        h.toggle_tag(kind);
                    }
                }
            },
        );
    });
}

/// The card of the tag clicked.
fn card(b: &mut Build, h: &mut Hud, v: &View, c: &Chosen) {
    let g = v.game;
    let me = g.people.selected_sim().cloned();
    let meta = v.town_map.world.as_ref().and_then(|w| w.meta.as_deref());
    let places = town_places(meta, &g.place.plots);
    let plot = match c.kind {
        ChosenKind::Person { plot, .. } | ChosenKind::Place { plot, .. } => plot,
        ChosenKind::Flats { plot } | ChosenKind::Home { plot } => Some(plot),
    };
    let home = v.home();
    let hours = match (plot, &c.kind) {
        (Some(_), _) => places::lot_hours(plot, &g.place.plots, &places),
        (None, ChosenKind::Place { place, .. }) => {
            places.get(*place as usize).and_then(|p| p.hours.as_ref())
        }
        _ => None,
    };
    let time = |m: f64| v.time(m);
    let visit_why = match (&me, plot) {
        (None, _) => Some("Nobody selected".to_string()),
        (_, None) => Some("Nowhere to visit".to_string()),
        (Some(me), Some(p)) if me.plot == Some(p) => Some(format!("{} is there", me.name)),
        (Some(me), _) => {
            places::closed_why(hours, g.clock.minute, g.clock.weekday, &time, &WEEKDAYS)
                .or_else(|| me.homebound.clone())
        }
    };
    let call = v.content.phone_actions.iter().position(|a| a.id == "call");
    let call_why = match (&c.kind, &me) {
        (ChosenKind::Person { sim, .. }, Some(me)) => match (call, &me.phone) {
            (None, _) | (_, None) => Some("No phones in this town".to_string()),
            (Some(_), Some(phone)) if phone.off.is_some() => phone.off.clone(),
            (Some(call), Some(phone)) => match phone.contacts.iter().find(|x| x.id == *sim) {
                None => Some(format!("Not in {}'s phone", me.name)),
                Some(contact) => contact.why.get(call).cloned().flatten(),
            },
        },
        (ChosenKind::Person { .. }, None) => Some("Nobody selected".to_string()),
        _ => None,
    };
    let detail = match c.kind {
        ChosenKind::Place { place, .. } => {
            places.get(place as usize).map_or(c.detail.clone(), |p| {
                let open = open_text(
                    open_state(hours, g.clock.minute, g.clock.weekday),
                    g.clock.weekday,
                    &time,
                    &WEEKDAYS,
                );
                if open.is_empty() {
                    p.name.clone()
                } else {
                    open
                }
            })
        }
        ChosenKind::Home { plot } => match g
            .people
            .households
            .iter()
            .position(|hh| hh.plot == Some(plot))
        {
            None => "Nobody lives here".into(),
            Some(hh) => {
                let names: Vec<_> = g
                    .people
                    .roster
                    .iter()
                    .filter(|s| s.household == hh as f64)
                    .map(|s| s.name.clone())
                    .collect();
                if names.is_empty() {
                    String::new()
                } else {
                    format!("Home of {}", names.join(", "))
                }
            }
        },
        _ => c.detail.clone(),
    };
    let look_plot = match c.kind {
        ChosenKind::Home { .. } | ChosenKind::Place { .. } => plot,
        _ => None,
    };
    let looking =
        look_plot.is_some() && g.place.look_inside == look_plot && g.place.view_plot == look_plot;
    let visit_to =
        plot_info(&v.lots(), plot).map_or(String::new(), |p| lot_in_sentence(&p, &v.households()));
    let is_flats = matches!(c.kind, ChosenKind::Flats { .. });
    let why = [
        if plot.is_some() && !is_flats {
            visit_why.as_ref().map(|w| format!("Visit: {w}"))
        } else {
            None
        },
        call_why.as_ref().map(|w| format!("Call: {w}")),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(" · ");
    let icon = chosen_anchor(v, c).map(|a| a.2);
    b.with(
        El::column()
            .key("chosen")
            .gap(8.0)
            .pad(12.0)
            .look(glass())
            .sense(sense::CLICK)
            .access(Kind::Box, "")
            .role("region")
            .named(&c.title)
            .class("card glass chosen"),
        |b| {
            b.with(El::row().key("head").gap(6.0), |b| {
                if let (Some(icon), false) = (icon, matches!(c.kind, ChosenKind::Person { .. })) {
                    b.icon(icon, 15.0, ACCENT);
                }
                b.add(
                    El::text(&c.title, Style::new(14.0, 700), TEXT_STRONG)
                        .grow()
                        .wrapped(),
                );
                if tool(b, "icon.ui.close", "Close", "", false, None, false, 26.0).clicked {
                    let inside = g.place.look_inside.is_some();
                    h.act(move |p| {
                        p.town_hud_mut().chosen = None;
                        if inside {
                            p.look_inside(None);
                        }
                    });
                }
            });
            if !detail.is_empty() {
                crate::screens::live::muted(b, &detail, 12.0);
            }
            b.with(El::row().key("actions").gap(6.0).wrap(), |b| {
                if let (Some(p), false) = (plot, plot == home || is_flats) {
                    let label = me
                        .as_ref()
                        .map_or("Visit".to_string(), |m| format!("{}: visit", m.name));
                    let tip = visit_why.clone().unwrap_or_else(|| {
                        format!(
                            "{} goes to {visit_to}",
                            me.as_ref().map_or("", |m| m.name.as_str())
                        )
                    });
                    if b.button(
                        Button::new(&label)
                            .primary()
                            .with_icon(b.ui.drawings.named("icon.ui.home"))
                            .disabled(visit_why.is_some())
                            .tip(&tip)
                            .class("btn small primary"),
                    )
                    .clicked
                    {
                        h.act(move |pl| {
                            pl.visit(p);
                            pl.town_hud_mut().chosen = None;
                        });
                    }
                }
                if looking {
                    if b.button(
                        Button::new("Close up")
                            .with_icon(b.ui.drawings.named("icon.ui.wallsUp"))
                            .tip("Close the house up again")
                            .class("btn small"),
                    )
                    .clicked
                    {
                        h.act(|p| p.look_inside(None));
                    }
                } else if let Some(lp) = look_plot.filter(|lp| g.place.view_plot != Some(*lp))
                    && b.button(
                        Button::new("Look inside")
                            .with_icon(b.ui.drawings.named("icon.ui.wallsDown"))
                            .tip("Show the rooms inside")
                            .class("btn small"),
                    )
                    .clicked
                {
                    h.act(move |p| p.look_inside(Some(lp)));
                }
                if let (ChosenKind::Person { sim, .. }, Some(call)) = (&c.kind, call) {
                    let sim = *sim;
                    let tip = call_why.clone().unwrap_or_else(|| {
                        format!(
                            "{} calls {}",
                            me.as_ref().map_or("", |m| m.name.as_str()),
                            c.title
                        )
                    });
                    if b.button(
                        Button::new("Call")
                            .with_icon(b.ui.drawings.named("icon.ui.phone"))
                            .disabled(call_why.is_some())
                            .tip(&tip)
                            .class("btn small"),
                    )
                    .clicked
                    {
                        h.act(move |p| {
                            p.phone(call as f64, Some(sim));
                            p.town_hud_mut().chosen = None;
                        });
                    }
                }
            });
            if !why.is_empty() {
                crate::screens::live::muted(b, &why, 11.5);
            }
        },
    );
}
