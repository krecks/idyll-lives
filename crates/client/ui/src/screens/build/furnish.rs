//! The Furnish tab (`FurnishPanel`, `ItemCard`, `Thumb`, `ItemHoverCard`): the catalog in the dock, a row of
//! categories over a grid of item pictures with their prices; what an item is worth on pointing; the item in hand
//! and the owned thing picked on the lot get a card of their own above the dock (`detail.rs`).

use super::tiles::{GAP, TILE, category_chip, columns, picture, price_tag, tile_el};
use super::*;
use crate::kit::Field;
use client_base::content_types_a::ObjectDef;
use client_logic::buy_catalog::{Resident, collection_of, lovers_of, percent};

const ALL: &str = "";
const OTHER: &str = "·other";
const HOVER_W: f32 = 290.0;

/// The categories the catalog shows: the content's, and "Other" for items whose category is not listed.
fn categories(ui: &mut BuildUi, content: &Content) -> Rc<Vec<(String, String, Option<String>)>> {
    let key = (content.shop.len(), content.buy_categories.len());
    if let Some((cached_key, cached)) = &ui.categories_cache
        && *cached_key == key
    {
        return cached.clone();
    }
    let mut list: Vec<_> = content
        .buy_categories
        .iter()
        .map(|c| (c.id.clone(), c.label.clone(), c.icon.clone()))
        .collect();
    let known = |id: &Option<String>| {
        id.as_ref()
            .is_some_and(|id| content.buy_categories.iter().any(|c| &c.id == id))
    };
    if content.shop.iter().any(|o| !known(&o.category)) {
        list.push((OTHER.into(), "Other".into(), None));
    }
    let out = Rc::new(list);
    ui.categories_cache = Some((key, out.clone()));
    out
}

fn category_of<'a>(content: &'a Content, def: &'a ObjectDef) -> &'a str {
    match &def.category {
        Some(id) if content.buy_categories.iter().any(|c| c.id == *id) => id.as_str(),
        _ => OTHER,
    }
}

/// The household's residents as `loversOf` reads them.
pub(super) fn residents(g: &Game) -> Vec<Resident> {
    g.people
        .roster
        .iter()
        .filter(|s| {
            s.household >= 0.0
                && g.people
                    .households
                    .get(s.household as usize)
                    .is_some_and(|h| h.player)
        })
        .map(|s| Resident {
            name: s.name.clone(),
            traits: s.traits.clone(),
        })
        .collect()
}

fn residents_cached(ui: &mut BuildUi, g: &Game) -> Rc<Vec<Resident>> {
    let mut iter = g.people.roster.iter().filter(|s| {
        s.household >= 0.0
            && g.people
                .households
                .get(s.household as usize)
                .is_some_and(|h| h.player)
    });
    let unchanged = ui.residents_cache.iter().all(|c| {
        iter.next()
            .is_some_and(|s| c.name == s.name && c.traits == s.traits)
    }) && iter.next().is_none();
    if !unchanged {
        ui.residents_cache = Rc::new(residents(g));
    }
    ui.residents_cache.clone()
}

/// How many of item `def` stand at home (on its lot; a flat's on its own storey): counted once for every item when the
/// town's things change (the town has thousands; the catalog asks for each tile).
fn owned(ui: &mut BuildUi, g: &Game, def: &str) -> usize {
    let generation = g.place.generation();
    if ui.owned.0 != Some(generation) {
        let mut counts = HashMap::new();
        if let Some(home) = g.place.home_area {
            for o in g
                .place
                .objects
                .iter()
                .filter(|o| home.contains(o.x, o.z, 0.0))
            {
                *counts.entry(o.def.clone()).or_insert(0) += 1;
            }
        }
        ui.owned = (Some(generation), counts);
    }
    ui.owned.1.get(def).copied().unwrap_or(0)
}

/// Indices into `v.content.shop` that the search, wish, filters and category let through, sorted as chosen.
fn items(ui: &mut BuildUi, v: &View) -> Rc<Vec<usize>> {
    let content = v.content;
    let g = v.game;
    let only_affordable = ui.only_affordable && !g.place.creative;
    let residents = if ui.only_loved {
        Some(residents_cached(ui, g))
    } else {
        None
    };
    let funds_key = only_affordable.then(|| g.people.funds.floor() as i64);
    // (Compared in place: the key's copies are made only on a miss.)
    if let Some((k, cached)) = &ui.items_cache
        && k.shop_len == content.shop.len()
        && k.category == ui.category
        && k.query == ui.query
        && k.filter == g.live.buy_filter
        && k.sort == ui.sort
        && k.only_affordable == only_affordable
        && k.only_loved == ui.only_loved
        && k.funds_key == funds_key
        && match (&k.residents, &residents) {
            // (`residents_cached` swaps its Rc exactly when the residents change.)
            (Some(a), Some(b)) => Rc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        }
    {
        return cached.clone();
    }
    let key = ItemsKey {
        shop_len: content.shop.len(),
        category: ui.category.clone(),
        query: ui.query.clone(),
        filter: g.live.buy_filter.clone(),
        sort: ui.sort,
        only_affordable,
        only_loved: ui.only_loved,
        funds_key,
        residents: residents.clone(),
    };
    let filter = g.live.buy_filter.as_ref();
    let wanted = filter
        .and_then(|f| f.activity.as_deref())
        .and_then(|a| content.activity(a));
    let skill = filter.and_then(|f| f.skill.as_ref()?.as_deref());
    let terms: Vec<String> = ui
        .query
        .trim()
        .to_lowercase()
        .split_whitespace()
        .map(String::from)
        .collect();
    let mut out: Vec<usize> = Vec::new();
    for (idx, def) in content.shop.iter().enumerate() {
        // (Stairs are built with the Construct tab's Stairs tool.)
        if def.stairs == Some(true) {
            continue;
        }
        if ui.category != ALL && category_of(content, def) != ui.category {
            continue;
        }
        if only_affordable && !g.affords(def.price.unwrap_or(0.0)) {
            continue;
        }
        if let Some(rs) = &residents
            && lovers_of(content, def, rs).is_empty()
        {
            continue;
        }
        if let Some(act) = wanted
            && !content.offers(def, act, skill)
        {
            continue;
        }
        if let Some(defs) = filter.and_then(|f| f.defs.as_ref())
            && !defs.contains(&def.id)
        {
            continue;
        }
        if !terms.is_empty() {
            let Some(s) = ui.summary(content, &def.id) else {
                continue;
            };
            if !terms.iter().all(|t| s.haystack.contains(t.as_str())) {
                continue;
            }
        }
        out.push(idx);
    }
    match ui.sort {
        SortOrder::Default => {
            if ui.category != ALL {
                let groups = content
                    .buy_categories
                    .iter()
                    .find(|c| c.id == ui.category)
                    .map(|c| c.groups.as_deref().unwrap_or(&[]))
                    .unwrap_or(&[]);
                if !groups.is_empty() {
                    let rank = |d: &ObjectDef| {
                        groups
                            .iter()
                            .position(|g| Some(&g.id) == d.group.as_ref())
                            .unwrap_or(groups.len())
                    };
                    // (A stable sort: content order within each group.)
                    out.sort_by_key(|&i| rank(&content.shop[i]));
                }
            }
        }
        SortOrder::PriceAsc => {
            out.sort_by(|&a, &b| {
                let pa = content.shop[a].price.unwrap_or(0.0);
                let pb = content.shop[b].price.unwrap_or(0.0);
                pa.total_cmp(&pb)
            });
        }
        SortOrder::PriceDesc => {
            out.sort_by(|&a, &b| {
                let pa = content.shop[a].price.unwrap_or(0.0);
                let pb = content.shop[b].price.unwrap_or(0.0);
                pb.total_cmp(&pa)
            });
        }
    }
    let out = Rc::new(out);
    ui.items_cache = Some((key, out.clone()));
    out
}

pub(super) fn panel(b: &mut Build, ui: &mut BuildUi, v: &View) {
    const TIP: &str = "Make it home. Pick something to buy, then click on your lot to place it. Point at an item to see what it does for your household; a heart marks what suits someone's personality. Click something you own to move, recolour, upgrade or sell it.";
    let cats = categories(ui, v.content);
    let list = items(ui, v);
    let rect = dock(
        b,
        ui,
        v,
        "Furnish",
        Some(("furnish", TIP)),
        |b, ui| head(b, ui, v, &list),
        |b, ui| body(b, ui, v, &cats, &list),
    );
    if let Some(rect) = rect {
        cards(b, ui, v, rect);
    }
}

fn head(b: &mut Build, ui: &mut BuildUi, v: &View, list: &[usize]) {
    if let Some(f) = &v.game.live.buy_filter {
        let el = El::row()
            .key("wish")
            .gap(5.0)
            .h(28.0)
            .pad_xy(11.0, 0.0)
            .fixed()
            .align(AlignItems::CENTER)
            .bg(ACCENT_SOFT, RADIUS_PILL)
            .access(Kind::Button, &f.label)
            .tip("Show everything")
            .sense(FOCUSABLE);
        if b.with(el, |b| {
            b.add(El::text(&f.label, Style::new(12.0, 600), ACCENT));
            b.icon("icon.ui.close", 10.0, ACCENT);
        })
        .clicked
        {
            ui.ask(|h| h.game_mut().live.buy_filter = None);
        }
    }
    b.add(El::spacer());
    if !v.game.place.creative
        && b.button(
            Button::new("Affordable")
                .small()
                .tone(Tone::Ghost)
                .on(ui.only_affordable)
                .pressed(ui.only_affordable)
                .tip("Show only items you can afford right now"),
        )
        .clicked
    {
        ui.only_affordable = !ui.only_affordable;
        ui.hovered = None;
    }
    if b.button(
        Button::new("Trait match")
            .with_icon(b.ui.drawings.named("build.heart"))
            .small()
            .tone(Tone::Ghost)
            .on(ui.only_loved)
            .pressed(ui.only_loved)
            .tip("Show items that suit a household member's personality"),
    )
    .clicked
    {
        ui.only_loved = !ui.only_loved;
        ui.hovered = None;
    }
    if b.button(
        Button::new(ui.sort.label())
            .small()
            .tone(Tone::Ghost)
            .on(ui.sort != SortOrder::Default)
            .tip("Cycle sort order: Default → Price low to high → Price high to low"),
    )
    .clicked
    {
        ui.sort = ui.sort.next();
        ui.hovered = None;
    }
    b.with(
        El::row()
            .key("search")
            .w(196.0)
            .min_w(120.0)
            .align(AlignItems::CENTER),
        |b| {
            let field = Field::new("Search furniture")
                .kind("search")
                .placeholder("Search furniture");
            let typed = b.field(field, &mut ui.query);
            if typed.changed {
                ui.hovered = None;
            }
            if typed.cancelled && !ui.query.is_empty() {
                ui.query.clear();
                b.ui.invalidate();
            }
            if typed.submitted {
                if let &[one] = list {
                    let id = v.content.shop[one].id.clone();
                    ui.ask(move |h| h.start_placing(&id));
                }
                b.focus(None);
            }
        },
    );
}

fn body(
    b: &mut Build,
    ui: &mut BuildUi,
    v: &View,
    cats: &[(String, String, Option<String>)],
    list: &[usize],
) {
    let col = El::column().key("body").gap(8.0).h(DOCK_BODY).w_full();
    b.with(col, |b| {
        // The categories: a tab row that scrolls sideways when the dock is narrow.
        let row = El::row()
            .key("cats")
            .gap(3.0)
            .h(28.0)
            .w_full()
            .fixed()
            .role("tablist")
            .named("Furniture category");
        b.scroll_x(row, |b| {
            let all = [(ALL, "Everything", Some("icon.ui.buy"))];
            let entries = all
                .iter()
                .map(|&(id, label, icon)| (id, label, icon))
                .chain(
                    cats.iter()
                        .map(|(id, label, icon)| (id.as_str(), label.as_str(), icon.as_deref())),
                );
            for (id, label, icon) in entries {
                let active = ui.category == id;
                let r = category_chip(b, id, icon.unwrap_or("icon.ui.buy"), label, active, |el| {
                    el.role("tab")
                        .attr("aria-selected", if active { "true" } else { "false" })
                        .tip(label)
                        .sense(FOCUSABLE)
                });
                if r.clicked && !active {
                    ui.play("tab");
                    ui.category = id.to_string();
                    ui.hovered = None;
                }
            }
        });
        grid(b, ui, v, list);
    });
}

/// The tiles in rows, only those near the window built (`rows`): their pictures are asked for as they come in view.
fn grid(b: &mut Build, ui: &mut BuildUi, v: &View, list: &[usize]) {
    let g = v.game;
    let (cols, tile_w) = columns(b, b.id_of(("items", ui.category.as_str())));
    let rows = list.len().div_ceil(cols);
    if list.is_empty() {
        let el = El::row()
            .key(("items", ui.category.as_str()))
            .gap(8.0)
            .pad_xy(4.0, 12.0)
            .align(AlignItems::CENTER);
        b.with(el, |b| {
            let filtered = !ui.query.trim().is_empty()
                || g.live.buy_filter.is_some()
                || ui.only_affordable
                || ui.only_loved;
            if !filtered {
                b.add(El::text("Nothing here yet.", SMALL, TEXT_MUTED));
                return;
            }
            b.add(El::text("Nothing matches.", SMALL, TEXT_MUTED));
            let label = if g.live.buy_filter.is_some() || ui.only_affordable || ui.only_loved {
                "Clear filters"
            } else {
                "Clear search"
            };
            if b.button(Button::new(label).tone(Tone::Ghost)).clicked {
                ui.query.clear();
                ui.only_affordable = false;
                ui.only_loved = false;
                ui.ask(|h| h.game_mut().live.buy_filter = None);
            }
        });
        return;
    }
    let residents = residents_cached(ui, g);
    let mut hovered = None;
    let el = El::column()
        .key(("items", ui.category.as_str()))
        .role("list")
        .pad_ltrb(2.0, 2.0, 4.0, 2.0);
    let response = b.rows(el, rows, TILE + GAP, |b, r| {
        b.with(El::row().key("row").gap(GAP).h(TILE), |b| {
            for &idx in list.iter().skip(r * cols).take(cols) {
                let def = &v.content.shop[idx];
                let t = tile(b, ui, v, def, tile_w, &residents);
                if t.hovered || t.focused {
                    hovered = t.rect.map(|rect| (def.id.clone(), rect));
                }
            }
        });
    });
    // The hover card follows the tile pointed at (or focused); off the grid it goes.
    let dock = ui.dock_rect;
    let off = !response.hovered && hovered.is_none();
    let next = hovered.map(|(id, r)| {
        let at = dock.map_or(0.5, |d| (r[0] + r[2] / 2.0 - d[0]) / d[2].max(1.0));
        (id, at)
    });
    if next.is_some() || off {
        ui.hovered = next;
    }
}

/// One catalog tile (`ItemCard`, `Thumb`): the picture filling it, the price small in a corner; the name in the
/// mirror's label.
fn tile(
    b: &mut Build,
    ui: &mut BuildUi,
    v: &View,
    def: &ObjectDef,
    width: f32,
    residents: &[Resident],
) -> Response {
    let g = v.game;
    let price = def.price.unwrap_or(0.0);
    let affordable = g.affords(price);
    let short = if g.place.creative {
        0.0
    } else {
        (price - g.people.funds).max(0.0)
    };
    let active = g
        .build
        .placing
        .as_ref()
        .is_some_and(|p| p.def == def.id && p.object_id.is_none());
    let count = owned(ui, g, &def.id);
    let lovers = lovers_of(v.content, def, residents);
    let mut label = format!(
        "{}, {}",
        def.name,
        if g.place.creative {
            "free".into()
        } else {
            cash(v, price)
        }
    );
    if !affordable {
        label += &format!(", {} short", cash(v, short));
    }
    let id = b.id_of(def.id.as_str());
    let shell = tile_el(b, def.id.as_str(), id, width, active);
    // A tile scrolled back into view is built anew; its picture, kept in the atlas, shows at once (the fade is for
    // one that comes while the tile is shown).
    let shown = b.rect(id).is_some();
    let mut el = shell
        .access(Kind::Button, "")
        .named(&label)
        .class("card")
        .sense(FOCUSABLE);
    if !affordable {
        el = el.attr("aria-disabled", "true");
    }
    let r = b.with(el, |b| {
        let pad = El::new()
            .absolute(Some(4.0), Some(4.0), Some(4.0), Some(4.0))
            .center()
            .opacity(if affordable { 1.0 } else { 0.55 });
        b.with(pad, |b| {
            if !picture(b, ui, v, def, width, !affordable, shown) {
                let glyph = ui.summary(v.content, &def.id).and_then(|s| {
                    s.boosts.first().map(|b| b.need.icon.clone()).or_else(|| {
                        s.trains
                            .first()
                            .and_then(|t| Some(v.content.skill(&t.skill)?.icon.clone()))
                    })
                });
                b.icon(
                    glyph.as_deref().unwrap_or("icon.ui.buy"),
                    30.0,
                    faded_accent(),
                );
            }
        });
        let badge = |b: &mut Build, words: &str, name: &str, ink: Color, left: bool| {
            let at = if left {
                (Some(5.0), None)
            } else {
                (None, Some(5.0))
            };
            let el = El::text(words, Style::new(10.0, 700), ink)
                .absolute(at.0, Some(5.0), at.1, None)
                .h(18.0)
                .min_w(18.0)
                .pad_ltrb(4.0, 2.0, 4.0, 0.0)
                .centered()
                .look(Look::fill(GLASS_STRONG, RADIUS_PILL).shadow(SHADOW_SM))
                .role("img")
                .named(name);
            b.add(el);
        };
        if count > 0 {
            badge(
                b,
                &format!("×{count}"),
                &format!("You have {count}"),
                TEXT_MUTED,
                true,
            );
        }
        if !lovers.is_empty() {
            let names: Vec<&str> = lovers.iter().map(String::as_str).collect();
            let name = format!("{} will love this", words::and_list(&names, ", ", " and "));
            let el = El::row()
                .absolute(None, Some(5.0), Some(5.0), None)
                .size(18.0, 18.0)
                .center()
                .look(Look::fill(GLASS_STRONG, RADIUS_PILL).shadow(SHADOW_SM))
                .role("img")
                .named(&name);
            b.with(el, |b| b.icon("build.heart", 11.0, LOVE));
        }
        if active {
            let el = El::text("In hand", Style::new(10.0, 700), TEXT_INVERSE)
                .absolute(Some(width / 2.0 - 25.0), Some(6.0), None, None)
                .pad_xy(7.0, 1.0)
                .bg(ACCENT, RADIUS_PILL);
            b.add(el);
        }
        price_tag(b, v, price, "");
    });
    if r.clicked {
        if affordable {
            ui.play("pick");
            ui.over = false;
            ui.hovered = None;
            let id = def.id.clone();
            ui.ask(move |h| h.start_placing(&id));
        } else {
            ui.play("error");
            ui.cant_afford = Some((
                format!("Need {} more for {}", cash(v, short), def.name),
                b.now() + 1800.0,
            ));
        }
    }
    r
}

fn faded_accent() -> Color {
    crate::paint::faded(ACCENT, 0.55)
}

/// The cards in the room above the dock: the hover card over the tile pointed at, kept to the left of the pinned
/// card (the owned thing picked, or what is in hand) at the right.
fn cards(b: &mut Build, ui: &mut BuildUi, v: &View, dock: [f32; 4]) {
    let g = v.game;
    let canvas = b.canvas();
    let room = (dock[1] - 8.0 - TOP).max(0.0);
    let bottom = canvas[1] - dock[1] + 8.0;
    let moving = g
        .build
        .placing
        .as_ref()
        .and_then(|p| p.object_id)
        .and_then(|id| g.place.objects.iter().find(|o| o.id == id));
    let selected = g
        .build
        .buy_selection
        .and_then(|id| g.place.objects.iter().find(|o| o.id == id));
    let pinned = match moving.or(selected) {
        Some(o) => v.content.object(&o.def).map(|d| (d, Some(o.clone()))),
        None => g
            .build
            .placing
            .as_ref()
            .filter(|p| p.object_id.is_none())
            .and_then(|p| v.content.object(&p.def))
            .map(|d| (d, None)),
    };
    let pinned_w = 340f32.min(dock[2]);
    let folded = g.build.placing.is_some() && !ui.over;
    if let Some((id, at)) = ui.hovered.clone().filter(|_| !folded)
        && let Some(def) = v.content.object(&id)
    {
        let mut left = (at * dock[2]).clamp(HOVER_W / 2.0 + 5.0, dock[2] - HOVER_W / 2.0 - 5.0);
        if pinned.is_some() {
            left = left
                .max(HOVER_W / 2.0 + 5.0)
                .min(dock[2] - pinned_w - 8.0 - HOVER_W / 2.0);
        }
        if pinned.is_none() || dock[2] >= 640.0 {
            hover_card(
                b,
                ui,
                v,
                def,
                [dock[0] + left - HOVER_W / 2.0, bottom],
                room,
            );
        }
    }
    if let Some((def, owned)) = pinned {
        let label = if moving.is_some() || owned.is_none() {
            "In hand"
        } else {
            "Picked"
        };
        let el = El::column()
            .key("pinned")
            .absolute(
                None,
                None,
                Some(canvas[0] - dock[0] - dock[2]),
                Some(bottom),
            )
            .w(pinned_w)
            .max_h(room.min(520.0))
            .pad_xy(12.0, 10.0)
            .clip()
            .look(Look {
                color: GLASS_STRONG,
                ..glass()
            })
            .role("region")
            .named(label)
            .sense(sense::CLICK | sense::WHEEL)
            .enter(Move::RISE);
        let picked = moving.is_none() && owned.is_some();
        b.with(el, |b| {
            let (name, tip) = if picked {
                ("Put down", "Done (Esc)")
            } else {
                ("Put it back", "Put it back (Esc)")
            };
            let close = El::row()
                .key("close")
                .absolute(None, Some(8.0), Some(8.0), None)
                .size(24.0, 24.0)
                .center()
                .look(Look::fill(SURFACE, 12.0).shadow(SHADOW_SM))
                .access(Kind::Button, "")
                .named(name)
                .tip(tip)
                .sense(FOCUSABLE);
            super::detail::detail(b, ui, v, def, owned.as_deref(), room.min(520.0));
            if b.with(close, |b| b.icon("icon.ui.close", 12.0, TEXT_MUTED))
                .clicked
            {
                if picked {
                    ui.ask(|h| h.game_mut().build.buy_selection = None);
                } else {
                    ui.ask(|h| h.cancel_placing());
                }
            }
        });
    }
}

/// What a catalog item is worth to the household at a glance (`ItemHoverCard`), over the tile pointed at.
fn hover_card(b: &mut Build, ui: &mut BuildUi, v: &View, def: &ObjectDef, at: [f32; 2], room: f32) {
    let g = v.game;
    let Some(info) = ui.summary(v.content, &def.id) else {
        return;
    };
    let price = def.price.unwrap_or(0.0);
    let short = if g.place.creative {
        0.0
    } else {
        (price - g.people.funds).max(0.0)
    };
    let lovers = lovers_of(v.content, def, &residents_cached(ui, g));
    let count = owned(ui, g, &def.id);
    let collection = collection_of(v.content, def);
    let bills = v
        .content
        .economy
        .rent
        .as_ref()
        .and_then(|r| r.bills_rate)
        .unwrap_or(0.0);
    let added = if g.place.creative {
        0.0
    } else {
        client_base::js::round(price * bills)
    };
    let paintable = !(v.paint)(&def.model).is_empty();
    let facts: Vec<String> = [
        (info.slots > 1.0).then(|| format!("Fits {} at once", words::js_num(info.slots))),
        info.use_cost
            .as_ref()
            .map(|c| format!("+{} per use", cash(v, c.min))),
        paintable.then(|| "Any colour".to_string()),
        (count > 0).then(|| format!("You have {count}")),
        (added > 0.0).then(|| format!("~{}/wk bills", cash(v, added))),
    ]
    .into_iter()
    .flatten()
    .collect();
    let el = El::column()
        .key("hover")
        .absolute(Some(at[0]), None, None, Some(at[1]))
        .w(HOVER_W)
        .max_h(room)
        .clip()
        .gap(6.0)
        .pad_xy(12.0, 10.0)
        .look(Look {
            color: GLASS_STRONG,
            ..glass()
        })
        .role("tooltip")
        .through()
        .enter(Move::RISE.over(FAST));
    b.with(el, |b| {
        b.with(El::row().key("head").gap(8.0).w_full(), |b| {
            b.with(El::column().gap(1.0).grow().min_w(0.0), |b| {
                b.add(El::text(&def.name, Style::new(13.0, 650), TEXT_STRONG).wrapped());
                if let Some(c) = category_words(v.content, def) {
                    b.eyebrow(&c);
                }
            });
            let words = if g.place.creative {
                "Free".into()
            } else {
                cash(v, price)
            };
            b.add(
                El::text(
                    &words,
                    Style::new(13.0, 700),
                    if short > 0.0 { BAD } else { GOOD },
                )
                .tabular()
                .fixed(),
            );
        });
        if short > 0.0 {
            b.add(El::text(
                &format!("{} short", cash(v, short)),
                Style::new(12.0, 600),
                BAD,
            ));
        }
        if let Some(d) = &def.description {
            b.add(El::text(d, SMALL, TEXT_MUTED).wrapped().leading(1.35));
        }
        if !info.boosts.is_empty() || !info.drains.is_empty() {
            b.with(El::column().key("needs").gap(3.0).w_full(), |b| {
                for n in info.boosts.iter().take(4) {
                    need_row(
                        b,
                        &n.need.icon,
                        &n.need.label,
                        n.per_use,
                        &percent(n.per_use),
                        false,
                    );
                }
                for n in info.drains.iter().take(2) {
                    need_row(
                        b,
                        &n.need.icon,
                        &n.need.label,
                        -n.per_use,
                        &percent(n.per_use),
                        true,
                    );
                }
            });
        }
        let feelings: Vec<_> = info.feelings.iter().take(3).collect();
        if !info.trains.is_empty()
            || !info.better_with.is_empty()
            || !feelings.is_empty()
            || !lovers.is_empty()
            || collection.is_some()
        {
            b.with(El::row().key("chips").gap(4.0).wrap().w_full(), |b| {
                if !lovers.is_empty() {
                    b.chip(
                        &lovers.join(" & "),
                        Some("build.heart"),
                        rgb(0xc2405f, 1.0),
                        rgb(0xe0607e, 0.14),
                    );
                }
                for t in &info.trains {
                    let s = v.content.skill(&t.skill);
                    let label = s.map_or(t.skill.as_str(), |s| s.label.as_str());
                    b.chip(
                        &format!("Trains {label}"),
                        s.map(|s| s.icon.as_str()),
                        ACCENT,
                        ACCENT_SOFT,
                    );
                }
                for id in &info.better_with {
                    let s = v.content.skill(id);
                    let label = s.map_or(id.as_str(), |s| s.label.as_str());
                    b.chip(
                        &format!("Better with {label}"),
                        s.map(|s| s.icon.as_str()),
                        rgb(0x9a6a10, 1.0),
                        rgb(0xf0b54a, 0.2),
                    );
                }
                for f in &feelings {
                    b.chip(
                        &f.label,
                        f.icon.as_deref(),
                        rgb(0x8a44ad, 1.0),
                        rgb(0xc17be0, 0.16),
                    );
                }
                if let Some(c) = collection {
                    b.chip(&c.label, Some(c.icon.as_str()), TEXT_MUTED, HAIRLINE);
                }
            });
        }
        if !facts.is_empty() {
            b.add(El::text(&facts.join(" · "), Style::new(11.0, 400), TEXT_MUTED).wrapped());
        }
    });
}

/// "Seating · Sofas".
pub(super) fn category_words(content: &Content, def: &ObjectDef) -> Option<String> {
    let c = content
        .buy_categories
        .iter()
        .find(|c| Some(&c.id) == def.category.as_ref())?;
    let group = c
        .groups
        .as_ref()
        .and_then(|g| g.iter().find(|g| Some(&g.id) == def.group.as_ref()));
    Some(match group {
        Some(g) => format!("{} · {}", c.label, g.label),
        None => c.label.clone(),
    })
}

/// A need an item fills (or drains): its icon, name, a bar to `share` of its width and the words.
pub(super) fn need_row(
    b: &mut Build,
    icon: &str,
    label: &str,
    share: f64,
    words: &str,
    drain: bool,
) {
    let ink = if drain { TEXT_MUTED } else { TEXT };
    b.with(
        El::row()
            .key(label)
            .gap(6.0)
            .w_full()
            .align(AlignItems::CENTER),
        |b| {
            b.with(El::row().size(13.0, 13.0).fixed().center(), |b| {
                b.icon(icon, 13.0, ink)
            });
            b.add(El::text(label, SMALL, ink).w(64.0).cut());
            let fill = if drain { BAD } else { GOOD };
            b.with(El::new().h(5.0).grow().clip().bg(HAIRLINE, 3.0), |b| {
                let w = share.clamp(0.0, 1.0) as f32;
                b.add(
                    El::new()
                        .h_full()
                        .style(|s| s.size.width = crate::layout::taffy::Dimension::percent(w))
                        .bg(fill, 3.0),
                );
            });
            b.add(
                El::text(words, Style::new(12.0, 650), ink)
                    .tabular()
                    .fixed(),
            );
        },
    );
}
