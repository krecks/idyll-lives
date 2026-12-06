//! A building clicked in the play view (`Renderer.buildingAt`) as the town card's choice (`ui/town/chosen.ts`): what it
//! is, its icon, where its pin stands, who is inside now, and a building's flats (a building of flats', those over a
//! place), each with who lives there or its price. Pure: the town card gives it the game's views.

use std::collections::HashMap;

use client_base::protocol_town::{FlatInfo, Hours, PlaceKind, PlotInfo, PlotKind, TownPlace};
use client_base::render_types::BuildingHit;
use client_logic::game_state::{Chosen, ChosenKind};
use client_logic::place::{Lots, PlaceHousehold, flats_in, lot_title};
use client_ui::screens::town::places::{HomeForSale, open_state, open_text};
use client_ui::screens::town::tags::{TagWorld, whereabouts};
use client_worldgen::places::{CIVIC, civic_of};

/// A place's icon, by its kind.
fn kind_icon(k: PlaceKind) -> &'static str {
    match k {
        PlaceKind::Shop => "icon.ui.buy",
        PlaceKind::Cafe => "icon.need.hunger",
        PlaceKind::Restaurant => "icon.career.culinary",
        PlaceKind::Office => "icon.career.business",
        PlaceKind::School => "icon.career.education",
        PlaceKind::Church => "icon.category.community",
        PlaceKind::Park => "icon.category.garden",
        PlaceKind::Outdoor => "icon.category.outdoor",
        PlaceKind::Workshop => "icon.career.trades",
        PlaceKind::Farm => "icon.career.nature",
    }
}

/// What the choice reads of the town.
pub struct ChosenTown<'a> {
    pub places: &'a [TownPlace],
    pub plots: &'a [PlotInfo],
    /// The town's flats (`WorldStructure.flats`).
    pub flats: Option<&'a [FlatInfo]>,
    pub households: &'a [PlaceHousehold],
}

impl ChosenTown<'_> {
    fn lots(&self) -> Lots<'_> {
        Lots {
            plots: self.plots,
            flats: self.flats,
        }
    }
}

/// What a click on building `hit` chooses: its lot's place (a public lot's), else a building of flats, else the lot's
/// house.
pub fn chosen_of(hit: &BuildingHit, t: &ChosenTown) -> Option<Chosen> {
    let BuildingHit::Lot { plot } = hit;
    let p = t.plots.get(*plot as usize)?;
    if let Some(place) = t.places.iter().position(|pl| pl.plot == *plot) {
        return Some(Chosen {
            kind: ChosenKind::Place {
                place: place as f64,
                plot: Some(*plot),
            },
            title: t.places[place].name.clone(),
            detail: String::new(),
        });
    }
    if p.kind == Some(PlotKind::Flats) || !flats_in(&t.lots(), p.id).is_empty() {
        return Some(Chosen {
            kind: ChosenKind::Flats { plot: *plot },
            title: p.name.clone(),
            detail: String::new(),
        });
    }
    Some(Chosen {
        kind: ChosenKind::Home { plot: *plot },
        title: lot_title(p, t.households, Some("Empty house")),
        detail: String::new(),
    })
}

/// A flat on its building's card: its name there ("Flat 3"), its storey, who lives there ("The Coles"; None: nobody) and,
/// for sale, its price.
#[derive(Clone, Debug, PartialEq)]
pub struct FlatRow {
    pub plot: f64,
    pub name: String,
    pub storey: f64,
    pub who: Option<String>,
    /// Its price while it is for sale (`homes_for_sale`), else None.
    pub price: Option<f64>,
}

/// The flats of lot `lot` as its card lists them, by storey (`sale`: the homes for sale, priced).
pub fn flat_rows(lot: f64, t: &ChosenTown, sale: &[HomeForSale]) -> Vec<FlatRow> {
    let building = t.plots.get(lot as usize).map(|p| p.name.as_str());
    flats_in(&t.lots(), lot)
        .into_iter()
        .map(|f| {
            let hh = t.households.iter().find(|h| h.plot == Some(f.id));
            // (Its building's name goes without saying on its building's card.)
            let name = match building {
                Some(b) if !b.is_empty() && f.name.ends_with(&format!(", {b}")) => {
                    f.name[..f.name.len() - b.len() - 2].to_string()
                }
                _ => f.name.clone(),
            };
            FlatRow {
                plot: f.id,
                name,
                storey: f.storey,
                who: hh.map(|h| format!("The {}s", h.name)),
                price: if hh.is_some() {
                    None
                } else {
                    sale.iter().find(|s| s.plot == f.id).map(|s| s.price)
                },
            }
        })
        .collect()
}

/// A building of flats' card line: "4 flats · 1 for sale".
pub fn flats_detail(rows: &[FlatRow]) -> String {
    let free = rows.iter().filter(|r| r.who.is_none()).count();
    let mut parts = vec![format!(
        "{} {}",
        rows.len(),
        if rows.len() == 1 { "flat" } else { "flats" }
    )];
    if free > 0 {
        parts.push(format!("{free} for sale"));
    }
    parts.join(" · ")
}

/// What a card calls a civic place (`CIVIC`: "Fire station", "School"; a village's hall its "Village hall", as its name
/// says), "" for any other: a shop's or a café's name says what it is.
pub fn place_label(place: Option<&TownPlace>) -> String {
    let Some(p) = place else { return String::new() };
    let Some(c) = usize::try_from(civic_of(Some(p))).ok().map(|i| &CIVIC[i]) else {
        return String::new();
    };
    let name = p.name.to_lowercase();
    c.labels
        .iter()
        .flatten()
        .find(|l| name.contains(&l.to_lowercase()))
        .copied()
        .unwrap_or(c.label)
        .to_string()
}

/// A place's card line: what it is (`place_label`) and whether it's open at `minute` of `weekday` with `hours` (its lot's):
/// "Fire station · open till 17:00", "School · closed · opens Mon 08:00", "open till 18:00".
pub fn place_detail(
    place: Option<&TownPlace>,
    hours: Option<&Hours>,
    minute: f64,
    weekday: f64,
    time: &dyn Fn(f64) -> String,
    days: &[&str],
) -> String {
    [
        place_label(place),
        open_text(open_state(hours, minute, weekday), weekday, time, days),
    ]
    .into_iter()
    .filter(|s| !s.is_empty())
    .collect::<Vec<_>>()
    .join(" · ")
}

/// The choice's icon (`Icon` name).
pub fn chosen_icon(c: &Chosen, places: &[TownPlace]) -> &'static str {
    match c.kind {
        ChosenKind::Place { place, .. } => places
            .get(place as usize)
            .map_or("icon.ui.town", |p| kind_icon(p.kind)),
        ChosenKind::Home { .. } | ChosenKind::Flats { .. } => "icon.ui.home",
        ChosenKind::Person { .. } => "icon.ui.face",
    }
}

/// Where the choice's pin stands: over its building's middle (town metres), `lift` m over the ground; None for a person.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Anchor {
    pub x: f64,
    pub z: f64,
    pub lift: f64,
}

pub fn chosen_anchor(c: &Chosen, places: &[TownPlace], plots: &[PlotInfo]) -> Option<Anchor> {
    match c.kind {
        ChosenKind::Place { place, .. } => {
            let p = places.get(place as usize)?;
            Some(Anchor {
                x: p.x,
                z: p.z,
                lift: 7.0,
            })
        }
        ChosenKind::Home { plot } | ChosenKind::Flats { plot } => {
            let p = plots.get(plot as usize)?;
            let [x0, z0, x1, z1] = p.house.unwrap_or([p.x, p.z, p.x + p.w, p.z + p.d]);
            Some(Anchor {
                x: (x0 + x1) / 2.0,
                z: (z0 + z1) / 2.0,
                lift: 3.0 + 3.0 * p.storeys.unwrap_or(1.0),
            })
        }
        ChosenKind::Person { .. } => None,
    }
}

/// Who is in it now: yours (household and your people: id -> name) by name, how many others.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Inside {
    pub names: Vec<String>,
    pub others: usize,
}

/// Who is inside the choice now: at the place (on its lot, or working there: `whereabouts`, as the place tags count them,
/// and in the flats over it), in the house (on its lot, not away), or in a building of flats (in its flats, its hall or
/// its yard). None for a person.
pub fn who_is_in(c: &Chosen, w: &TagWorld, yours: &HashMap<u64, String>) -> Option<Inside> {
    let (place, plot) = match c.kind {
        ChosenKind::Person { .. } => return None,
        ChosenKind::Place { place, plot } => (Some(place as usize), plot),
        ChosenKind::Flats { plot } | ChosenKind::Home { plot } => (None, Some(plot)),
    };
    let building = matches!(c.kind, ChosenKind::Flats { .. } | ChosenKind::Place { .. });
    let mut out = Inside::default();
    // (A place's lot, for the flats over it: who is home in one of them is in the building too.)
    let lot = match place {
        Some(p) => w.places.get(p).map(|p| p.plot).or(plot),
        None => plot,
    };
    for s in &w.sims {
        let at = match s.plot {
            Some(p) if building => Some(client_base::protocol_town::lot_of(
                &client_base::protocol_town::LotsAndFlats {
                    plots: w.lots.plots,
                    flats: w.lots.flats,
                },
                p,
            )),
            other => other,
        };
        let upstairs = place.is_some()
            && lot.is_some()
            && at == lot
            && s.plot != lot
            && s.away_until.is_none();
        let there = match place {
            Some(p) => whereabouts(s, w).place == Some(p) || upstairs,
            None => at == plot && s.away_until.is_none(),
        };
        if !there {
            continue;
        }
        match yours.get(&(s.id as u64)) {
            Some(name) => out.names.push(name.clone()),
            None => out.others += 1,
        }
    }
    Some(out)
}

/// `who_is_in` in words: "Mika, Ines and 3 others inside", "Nobody inside now".
pub fn inside_text(inside: &Inside) -> String {
    let Inside { names, others } = inside;
    if names.is_empty() && *others == 0 {
        return "Nobody inside now".into();
    }
    let mut parts: Vec<String> = names.clone();
    if *others > 0 {
        let word = if names.is_empty() {
            if *others == 1 { "person" } else { "people" }
        } else if *others == 1 {
            "other"
        } else {
            "others"
        };
        parts.push(format!("{others} {word}"));
    }
    let list = if parts.len() > 1 {
        format!(
            "{} and {}",
            parts[..parts.len() - 1].join(", "),
            parts[parts.len() - 1]
        )
    } else {
        parts[0].clone()
    };
    format!("{list} inside")
}
