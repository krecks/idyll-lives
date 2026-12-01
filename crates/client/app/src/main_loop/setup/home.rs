//! New game's step 5 in words (`ChooseHome.svelte`'s derived state): who is moving and what each does, the home
//! chosen with its choices (the house or an empty lot, the garden's size, the building's other flats), its figures and
//! what holds Move in back, the closest neighbours, the homes to choose from, the chips under the stage, the lots lit
//! and the tags over them.

use super::Label;
use client_base::content_index::Content;
use client_base::household_types::{HouseholdDraft, SimDraft};
use client_base::protocol_world::GameKind;
use client_logic::homes::{HomeOffer, HomeRef, home_rows, storey_name};
use client_ui::screens::setup::{FlatPick, Home, HomeRow, Member};
use client_worldgen::flats::{flat_name, flats_template};
use client_worldgen::housegen_types::{Furnishing, GARDEN_SIZES};
use client_worldgen::price::{flat_price_parts, price_parts};
use client_worldgen::town::{flats_id_of, house_template, with_garden};
use client_worldgen::town_types::{NeighbourhoodDraft, PlotSlot, Templates};
use std::collections::BTreeMap;

/// What step 5 shows: the panel and the chips, the figures over the stage, the lots lit (and those of them too dear),
/// the tags always shown (the home chosen, their home now) and those shown on a lot looked at.
pub(super) struct StepFive {
    pub ui: Home,
    pub figures: Vec<(String, String)>,
    pub lit: Vec<usize>,
    pub dear: Vec<usize>,
    pub labels: Vec<Label>,
    pub lot_labels: BTreeMap<usize, Label>,
}

/// Step 5 for the household moving from `from` (None: made in Creation), the home chosen for it (`chosen`; None: its
/// own), the house cleared (`empty`), every home for sale lit (`all`), in a game of `mode`. `homes`: every home of
/// the town (`home_offers`), `held`: the keys of those lived in (sorted). `member`: a member as step 4's cards show
/// them (their face).
#[allow(clippy::too_many_arguments)]
pub(super) fn step_five(
    (content, t): (&Content, &Templates),
    town: &NeighbourhoodDraft,
    (from, household): (Option<HomeRef>, &HouseholdDraft),
    (chosen, empty, all, mode): (Option<HomeRef>, bool, bool, GameKind),
    (homes, held): (&[HomeOffer], &[String]),
    member: &mut dyn FnMut(&SimDraft) -> Member,
) -> StepFive {
    let currency = &content.economy.currency;
    let money = |v: f64| client_logic::format::money(v, currency);
    let creative = mode == GameKind::Creative;
    let name = household.name.as_str();
    let areas: Vec<String> = town
        .open
        .as_ref()
        .map(|o| o.areas.iter().map(|a| a.name.clone()).collect())
        .unwrap_or_default();
    let area_of = |s: &PlotSlot| s.area.unwrap_or(0.0) as usize;
    let area_name = |s: &PlotSlot| {
        areas
            .get(area_of(s))
            .filter(|n| !n.is_empty())
            .cloned()
            .unwrap_or_else(|| town.name.clone())
    };
    let home_name = |h: HomeRef| {
        let s = &town.slots[h.slot];
        h.flat
            .map_or_else(|| s.name.clone(), |f| flat_name(&s.name, f))
    };
    let same = |o: &HomeOffer, h: Option<HomeRef>| Some(o.home) == h;

    // The homes for sale, and what can be chosen: their own first, then those.
    let vacant: Vec<&HomeOffer> = homes
        .iter()
        .filter(|o| held.binary_search(&o.key).is_err())
        .collect();
    let choosable: Vec<HomeOffer> = homes
        .iter()
        .filter(|o| same(o, from))
        .chain(vacant.iter().copied())
        .cloned()
        .collect();
    let jobs: Vec<client_worldgen::wealth::Member> = household
        .members
        .iter()
        .map(|m| client_worldgen::wealth::Member {
            age: m.age,
            job: m.job.as_ref(),
        })
        .collect();
    let savings = client_worldgen::wealth::savings_of(content, &jobs);
    let dear = |o: &HomeOffer| !creative && !same(o, from) && o.price > savings;
    let dear_count = vacant.iter().filter(|o| dear(o)).count();
    let lit_choice = !creative && dear_count > 0;
    let show_all = !lit_choice || all;
    let mut lit: Vec<usize> = vacant
        .iter()
        .filter(|o| show_all || !dear(o))
        .map(|o| o.home.slot)
        .collect();
    lit.dedup();
    let dear_lots: Vec<usize> = if lit_choice && show_all {
        let within: std::collections::HashSet<usize> = vacant
            .iter()
            .filter(|o| !dear(o))
            .map(|o| o.home.slot)
            .collect();
        let mut d: Vec<usize> = vacant
            .iter()
            .map(|o| o.home.slot)
            .filter(|s| !within.contains(s))
            .collect();
        d.dedup();
        d
    } else {
        Vec::new()
    };

    // The home chosen (their own, or one for sale), and whether they stay.
    let selected = chosen
        .or(from)
        .and_then(|c| choosable.iter().find(|o| o.home == c));
    let staying = selected.is_some_and(|o| same(o, from));
    let flat = selected.and_then(|o| o.home.flat);
    let building = selected
        .filter(|_| flat.is_some())
        .and_then(|o| flats_template(t, flats_id_of(&o.lot), &[]));
    let unit = building
        .as_ref()
        .zip(flat)
        .and_then(|(b, f)| b.units.get(f));
    let house = selected
        .filter(|_| flat.is_none())
        .and_then(|o| house_template(t, &o.lot.template, None));
    let empty_lot = !staying && selected.is_some() && flat.is_none() && (empty || house.is_none());
    let parts = selected.filter(|_| !staying).and_then(|o| match flat {
        None => price_parts(content, t, &o.lot, empty_lot),
        Some(f) => flat_price_parts(content, t, flats_id_of(&o.lot), f),
    });
    let too_dear = !creative && parts.as_ref().is_some_and(|p| p.total > savings);
    let own_price = from
        .and_then(|f| homes.iter().find(|o| o.home == f))
        .map(|o| o.price);

    // Their bed places as the home would be furnished for them (`bedPlaces`; their own or an empty lot: none asked).
    let residents = client_worldgen::household::residents_of(content, household);
    let sleepers = client_worldgen::household::sleepers_of(&residents);
    let beds = selected
        .filter(|_| !staying && !empty_lot && !content.sleep_tags.is_empty())
        .and_then(|o| {
            let furnished = Furnishing::Residents(residents.clone());
            let defs: Vec<String> = match flat {
                Some(f) => {
                    let mut who = vec![None; f + 1];
                    who[f] = Some(furnished);
                    let b = flats_template(t, flats_id_of(&o.lot), &who)?;
                    b.units
                        .get(f)?
                        .layout
                        .objects
                        .iter()
                        .map(|p| p.def.clone())
                        .collect()
                }
                None => {
                    let h = house_template(t, &o.lot.template, Some(&furnished))?;
                    let floors = [
                        Some(&h.objects),
                        h.upper.as_ref().map(|u| &u.objects),
                        h.basement.as_ref().map(|u| &u.objects),
                    ];
                    floors
                        .into_iter()
                        .flatten()
                        .flatten()
                        .map(|p| p.def.clone())
                        .collect()
                }
            };
            let sleep: Vec<&str> = content.sleep_tags.iter().map(String::as_str).collect();
            let (mut places, mut couples) = (0.0, 0.0);
            for def in defs.iter().filter_map(|d| content.object(d)) {
                if !content.offers_tags(def, &sleep) {
                    continue;
                }
                let slots = def.slots.unwrap_or(1.0);
                if slots > 1.0 && def.interactions.iter().any(|i| i.conceive == Some(true)) {
                    places += 1.0;
                    couples += slots - 1.0;
                } else {
                    places += slots;
                }
            }
            Some(places + couples.min(residents.couples))
        });
    let shortage = beds.filter(|b| sleepers > *b);

    // Who is moving.
    let members = household
        .members
        .iter()
        .map(|m| Member {
            about: about(content, m),
            bonds: bonds_of(&household.bonds, &m.uid, &|u| {
                household
                    .members
                    .iter()
                    .find(|m| m.uid == u)
                    .map(|m| m.name.clone())
            }),
            chips: m
                .traits
                .iter()
                .map(|id| {
                    (
                        content.trait_(id).map_or(id.clone(), |t| t.label.clone()),
                        false,
                    )
                })
                .chain(m.perks.iter().map(|id| {
                    (
                        content.perk(id).map_or(id.clone(), |p| p.label.clone()),
                        true,
                    )
                }))
                .collect(),
            ..member(m)
        })
        .collect();

    // The home chosen's card.
    let mut ui = Home {
        family: name.to_string(),
        members,
        living: from.map_or_else(
            || "Moving in".into(),
            |f| format!("Living at {}", home_name(f)),
        ),
        staying,
        ..Home::default()
    };
    if let Some(o) = selected {
        ui.heading = if staying {
            "Their home"
        } else {
            "The home chosen"
        }
        .into();
        ui.chosen = o.key.clone();
        ui.area = area_name(&o.lot);
        ui.name = o.name.clone();
        if house.is_some() && !staying && flat.is_none() {
            ui.start_with = Some(usize::from(empty));
        }
        let garden = o.lot.garden.filter(|_| flat.is_none());
        if let Some(g) = garden
            .filter(|_| o.lot.lot != Some(client_worldgen::town_types::LotSize::Farm) && !staying)
        {
            let sizes = GARDEN_SIZES
                .iter()
                .map(|&v| {
                    let label = match v {
                        client_worldgen::housegen_types::GardenSize::Tight => "Tight",
                        client_worldgen::housegen_types::GardenSize::Snug => "Snug",
                        client_worldgen::housegen_types::GardenSize::Roomy => "Roomy",
                        client_worldgen::housegen_types::GardenSize::Big => "Big",
                    };
                    (
                        label,
                        v != g && with_garden(t, town, o.home.slot, v) == *town,
                    )
                })
                .collect();
            let at = GARDEN_SIZES
                .iter()
                .position(|v| *v == g)
                .unwrap_or(usize::MAX);
            ui.garden = Some((at, sizes));
        }
        match (unit, building.as_ref()) {
            (Some(u), Some(b)) => {
                ui.kind = format!("A flat · {}", storey_name(u.storey));
                let (lead, up) = if u.storey == 0.0 {
                    ("On the ground floor of", "")
                } else if b.place.is_some() {
                    ("Over", " and up its stairs")
                } else {
                    ("Upstairs in", " and up its stairs")
                };
                ui.what = format!(
                    "{lead} {}, in at the building's street door{up}. No garden of its own: inside, the walls and the furniture are theirs to change.",
                    o.lot.name
                );
            }
            _ if empty_lot => {
                ui.kind = "An empty lot".into();
                ui.what = "The house is cleared away: build your own from the ground up.".into();
            }
            _ => {
                if let Some(h) = &house {
                    ui.kind = h.name.clone();
                    ui.what = h.description.clone();
                }
            }
        }
        // The building's flats to choose from, by storey.
        if flat.is_some() {
            let here: Vec<HomeOffer> = choosable
                .iter()
                .filter(|h| h.home.slot == o.home.slot)
                .cloned()
                .collect();
            ui.flats = home_rows(&here, None)
                .iter()
                .map(|f| {
                    let beds = client_base::js::number_to_string(f.bedrooms);
                    let tail = if same(f, from) {
                        " · theirs".to_string()
                    } else if creative {
                        String::new()
                    } else {
                        format!(" · {}", money(f.price))
                    };
                    FlatPick {
                        key: f.key.clone(),
                        title: format!("Flat {}", f.home.flat.unwrap_or(0) + 1),
                        sub: format!(
                            "{} · {beds} bed{}{tail}",
                            storey_name(f.storey.unwrap_or(0.0)),
                            if f.bedrooms == 1.0 { "" } else { "s" }
                        ),
                        on: f.key == o.key,
                        dear: dear(f),
                    }
                })
                .collect();
        }
        // Its figures (`dl`).
        let dims = match unit {
            Some(u) => Some((u.rect.w, u.rect.d)),
            None => {
                let d = client_worldgen::town_types::slot_dims(t, &o.lot);
                Some((d.width, d.depth))
            }
        };
        let mut lines: Vec<(String, String, String)> = Vec::new();
        let n = client_base::js::number_to_string;
        if let Some((w, d)) = dims {
            let rates = content
                .economy
                .rent
                .as_ref()
                .map(|r| {
                    format!(
                        " · rates {} a week",
                        money(r.base + (r.per_tile * w * d).round())
                    )
                })
                .unwrap_or_default();
            let label = if unit.is_some() { "Flat" } else { "Lot" };
            lines.push((
                label.into(),
                format!("{} × {} m{rates}", n(w), n(d)),
                String::new(),
            ));
        }
        if let (Some(u), Some(b)) = (unit, building.as_ref()) {
            lines.push(("Bedrooms".into(), n(u.bedrooms), String::new()));
            let flats = b.units.len();
            lines.push((
                "Building".into(),
                format!(
                    "{flats} flat{} · {} storeys",
                    if flats == 1 { "" } else { "s" },
                    n(b.storeys)
                ),
                String::new(),
            ));
        } else if let Some(h) = house.as_ref().filter(|_| !empty_lot) {
            lines.push(("Bedrooms".into(), n(h.bedrooms), String::new()));
        }
        if staying
            && !creative
            && let Some(p) = own_price
        {
            lines.push(("Bought for".into(), money(p), String::new()));
        }
        if let Some(p) = parts.as_ref().filter(|_| !creative) {
            let small = if p.house != 0.0 || p.furniture != 0.0 {
                format!(
                    "land {} · {} {} · furniture {}",
                    money(p.land),
                    if unit.is_some() { "flat" } else { "house" },
                    money(p.house),
                    money(p.furniture)
                )
            } else {
                String::new()
            };
            lines.push(("Price".into(), money(p.total), small));
        }
        if !creative {
            lines.push(("Saved".into(), money(savings), String::new()));
        }
        let budget = if creative {
            "Free: this is a Creative game".to_string()
        } else if staying {
            money(client_worldgen::wealth::household_funds(
                content,
                savings,
                own_price.unwrap_or(0.0),
                false,
            ))
        } else {
            money(client_worldgen::wealth::household_funds(
                content,
                savings,
                parts.as_ref().map_or(0.0, |p| p.total),
                empty_lot,
            ))
        };
        lines.push((
            if staying { "To spend" } else { "To build with" }.into(),
            budget,
            String::new(),
        ));
        ui.lines = lines;
        if let Some(p) = parts.as_ref().filter(|_| too_dear) {
            let then = if empty && unit.is_none() {
                ""
            } else if unit.is_some() {
                " Choose a home that costs less."
            } else {
                " Start on an empty lot, or choose a home that costs less."
            };
            ui.warn.push(format!(
                "Too expensive: the {name}s have {} saved, {} short.{then}",
                money(savings),
                money(p.total - savings)
            ));
        }
        if let Some(b) = shortage {
            let n = client_base::js::number_to_string;
            ui.beds = Some(format!(
                "{} people are moving in, but this home has {} bed place{}. Extra residents will share a bed or sleep on the floor until you add beds.",
                n(sleepers),
                n(b),
                if b == 1.0 { "" } else { "s" }
            ));
            ui.warn.push(format!(
                "Only {} bed place{} for {} sleepers. You can still move in: they'll share a bed or sleep on the floor until you add beds.",
                n(b),
                if b == 1.0 { "" } else { "s" },
                n(sleepers)
            ));
        }
        if let Some(f) = from.filter(|_| !staying) {
            ui.note = format!(
                "Their home at {} goes up for sale, and another household may move in.",
                home_name(f)
            );
        }
        // The closest neighbours: the households nearest the home chosen (not theirs).
        let (x, z) = (o.lot.x, o.lot.z);
        let mut near: Vec<(f64, String, String)> = town
            .households
            .iter()
            .filter_map(|h| {
                let r = HomeRef {
                    slot: h.slot as usize,
                    flat: h.flat.map(|f| f as usize),
                };
                if Some(r) == from || r == o.home {
                    return None;
                }
                let s = town.slots.get(r.slot)?;
                Some((
                    (s.x - x).hypot(s.z - z),
                    format!("The {}s", h.household.name),
                    home_name(r),
                ))
            })
            .collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        ui.neighbours = near.into_iter().take(3).map(|(_, a, b)| (a, b)).collect();
    } else if !vacant.is_empty() {
        let within = if creative {
            String::new()
        } else {
            format!(
                ": {} within the {} they've saved",
                vacant.len() - dear_count,
                money(savings)
            )
        };
        ui.hint = format!(
            "Choose one of the {} homes for sale on the map, houses and flats{within}. The chips under the map take you to the town and each village.",
            vacant.len()
        );
    } else {
        ui.hint = "Every home is taken. Go back and remove a neighbour household.".into();
    }
    ui.shut = if selected.is_none() {
        Some("Choose a home first".into())
    } else if too_dear {
        Some(format!("The {name}s can't afford this home"))
    } else {
        None
    };

    // The homes to choose from.
    let bedrooms = |o: &HomeOffer| {
        if o.home.flat.is_none() && house_template(t, &o.lot.template, None).is_none() {
            return "An empty lot".to_string();
        }
        let n = client_base::js::number_to_string(o.bedrooms);
        format!("{n} bedroom{}", if o.bedrooms == 1.0 { "" } else { "s" })
    };
    let rows = home_rows(&choosable, from);
    let for_sale = |slot: usize| {
        rows.iter()
            .filter(|r| r.home.slot == slot && !same(r, from))
            .count()
    };
    ui.list = if from.is_none() {
        "Homes for sale"
    } else {
        "Homes to choose from"
    }
    .into();
    ui.rows = rows
        .iter()
        .enumerate()
        .map(|(i, r)| {
            let own = same(r, from);
            let first = i == 0 || rows[i - 1].home.slot != r.home.slot || same(&rows[i - 1], from);
            let building = (r.home.flat.is_some() && first).then(|| {
                if own {
                    r.lot.name.clone()
                } else {
                    let n = for_sale(r.home.slot);
                    format!(
                        "{} · {n} flat{} for sale",
                        r.lot.name,
                        if n == 1 { "" } else { "s" }
                    )
                }
            });
            HomeRow {
                key: r.key.clone(),
                slot: r.home.slot,
                building,
                title: match r.home.flat {
                    None => r.name.clone(),
                    Some(f) => format!("Flat {} · {}", f + 1, storey_name(r.storey.unwrap_or(0.0))),
                },
                sub: if own {
                    "Their home".into()
                } else {
                    format!("{} · {}", area_name(&r.lot), bedrooms(r))
                },
                price: if own || creative {
                    String::new()
                } else {
                    money(r.price)
                },
                dear: dear(r),
                own,
                unit: r.home.flat.is_some(),
            }
        })
        .collect();

    // Under the stage: each area with its homes lit, which are lit.
    ui.areas = areas
        .iter()
        .enumerate()
        .map(|(k, a)| {
            let n = vacant
                .iter()
                .filter(|o| area_of(&o.lot) == k && (show_all || !dear(o)))
                .count();
            (
                if a.is_empty() {
                    town.name.clone()
                } else {
                    a.clone()
                },
                n,
            )
        })
        .collect();
    (ui.lit_choice, ui.lit_all) = (lit_choice, all);
    (ui.within, ui.for_sale) = (vacant.len() - dear_count, vacant.len());

    let mut figures = vec![(vacant.len().to_string(), "for sale".to_string())];
    if !creative {
        figures.push((
            (vacant.len() - dear_count).to_string(),
            "within their savings".into(),
        ));
    }
    if areas.len() > 1 {
        let v = areas.len() - 1;
        figures.push((
            v.to_string(),
            if v == 1 { "village" } else { "villages" }.into(),
        ));
    }

    // The tags: the home chosen and their home now always; any other lot's while it is looked at.
    let mut labels = Vec::new();
    if let Some(o) = selected {
        let sub = if staying {
            "Their home".to_string()
        } else if empty_lot {
            "An empty lot".into()
        } else {
            match o.storey {
                Some(st) => format!("Your new home · {}", storey_name(st)),
                None => "Your new home".into(),
            }
        };
        labels.push(Label {
            plot: o.home.slot,
            title: format!("The {name}s"),
            sub,
            kind: "mine",
        });
    }
    if let Some(f) = from.filter(|f| selected.is_none_or(|o| o.home.slot != f.slot)) {
        labels.push(Label {
            plot: f.slot,
            title: format!("The {name}s"),
            sub: "Their home now".into(),
            kind: "home",
        });
    }
    let mut lot_labels = BTreeMap::new();
    for s in &town.slots {
        let plot = s.index as usize;
        let sale: Vec<&&HomeOffer> = vacant.iter().filter(|h| h.home.slot == plot).collect();
        let flats: Vec<&&HomeOffer> = sale
            .iter()
            .copied()
            .filter(|h| h.home.flat.is_some())
            .collect();
        let label = if !flats.is_empty() {
            // A building's flats for sale: how many, from what price, how many bedrooms.
            let cheapest = flats.iter().map(|h| h.price).fold(f64::INFINITY, f64::min);
            let mut beds: Vec<f64> = flats.iter().map(|h| h.bedrooms).collect();
            beds.sort_by(f64::total_cmp);
            beds.dedup();
            let n = client_base::js::number_to_string;
            let price = if creative {
                String::new()
            } else {
                format!(
                    " · {}{}",
                    if flats.len() > 1 { "from " } else { "" },
                    money(cheapest)
                )
            };
            let count = if flats.len() == 1 {
                "Flat".to_string()
            } else {
                format!("{} flats", flats.len())
            };
            let (lo, hi) = (beds[0], beds[beds.len() - 1]);
            let words = if beds.len() > 1 {
                format!("{}–{}", n(lo), n(hi))
            } else {
                n(lo)
            };
            let too = if flats.iter().all(|h| dear(h)) {
                " · more than they have"
            } else {
                ""
            };
            Label {
                plot,
                title: format!("{count} for sale{price}"),
                sub: format!(
                    "{words} bedroom{} · {}{too}",
                    if hi == 1.0 { "" } else { "s" },
                    s.name
                ),
                kind: "sale",
            }
        } else if let Some(h) = town
            .households
            .iter()
            .find(|h| h.slot as usize == plot)
            .filter(|_| s.kind == client_worldgen::town_types::SlotKind::House)
        {
            Label {
                plot,
                title: format!("The {}s", h.household.name),
                sub: s.name.clone(),
                kind: "home",
            }
        } else if let Some(home) = sale.first() {
            let title = if creative {
                "For sale".to_string()
            } else {
                format!("For sale · {}", money(home.price))
            };
            let too = if dear(home) {
                " · more than they have"
            } else {
                ""
            };
            Label {
                plot,
                title,
                sub: format!("{}{too}", bedrooms(home)),
                kind: "sale",
            }
        } else {
            Label {
                plot,
                title: s.name.clone(),
                sub: if area_of(s) > 0 {
                    area_name(s)
                } else {
                    String::new()
                },
                kind: "park",
            }
        };
        lot_labels.insert(plot, label);
    }

    StepFive {
        ui,
        figures,
        lit,
        dear: dear_lots,
        labels,
        lot_labels,
    }
}

/// "34 · Junior Developer": a resident's age and what they do.
fn about(content: &Content, m: &SimDraft) -> String {
    let retired = m.age >= content.retire_at;
    let work = if !content.is_adult(m.age) {
        content
            .stage_of(m.age)
            .map(|s| s.label.clone())
            .unwrap_or_default()
    } else if let Some(job) = &m.job {
        format!(
            "{}{}",
            if retired { "Retired " } else { "" },
            client_worldgen::wealth::job_title(content, job)
        )
    } else if retired {
        "Retired".into()
    } else {
        "Between jobs".into()
    };
    format!("{} · {work}", client_base::js::number_to_string(m.age))
}

/// "Partner of Ben", "Child of Ann and Ben", "Sibling of Joe": a member's bonds within the household.
fn bonds_of(
    bonds: &[client_base::household_types::Bond],
    uid: &str,
    name_of: &dyn Fn(&str) -> Option<String>,
) -> String {
    // (A parent bond runs from the child, `a`, to the parent, `b`.)
    let others = |preset: &str, side: Option<bool>| -> Vec<String> {
        bonds
            .iter()
            .filter(|b| {
                b.preset == preset
                    && match side {
                        None => b.a == uid || b.b == uid,
                        Some(true) => b.a == uid,
                        Some(false) => b.b == uid,
                    }
            })
            .filter_map(|b| name_of(if b.a == uid { &b.b } else { &b.a }))
            .collect()
    };
    [
        ("Partner of", others("partners", None)),
        ("Child of", others("parent", Some(true))),
        ("Parent of", others("parent", Some(false))),
        ("Sibling of", others("siblings", None)),
    ]
    .into_iter()
    .filter(|(_, list)| !list.is_empty())
    .map(|(label, list)| format!("{label} {}", list.join(" and ")))
    .collect::<Vec<_>>()
    .join(" · ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_member_s_bonds_name_the_others_in_the_household() {
        let bond = |a: &str, b: &str, preset: &str| client_base::household_types::Bond {
            a: a.into(),
            b: b.into(),
            preset: preset.into(),
        };
        let bonds = [
            bond("a", "b", "partners"),
            bond("c", "a", "parent"),
            bond("c", "b", "parent"),
        ];
        let names = |u: &str| {
            Some(
                match u {
                    "a" => "Ann",
                    "b" => "Ben",
                    _ => "Cat",
                }
                .to_string(),
            )
        };
        assert_eq!(
            bonds_of(&bonds, "a", &names),
            "Partner of Ben · Parent of Cat"
        );
        assert_eq!(bonds_of(&bonds, "c", &names), "Child of Ann and Ben");
    }
}
