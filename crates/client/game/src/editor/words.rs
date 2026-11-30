//! The town editor's words for what it shows (`ui/townedit/words.ts`): what a lot is, what a removal takes with it.

use client_worldgen::edit::streets::Goes;
use client_worldgen::place_lots::{PlaceWhat, place_of_template};
use client_worldgen::places::{CIVIC, ZoneKind, civic_label, draft_area_size};
use client_worldgen::town::homes_on;
use client_worldgen::town_types::{LotSize, NeighbourhoodDraft, PlotSlot, SlotKind};
use std::collections::BTreeSet;

/// What a named place's lot of another kind than a civic place is (`places.ts` `ZONE`).
fn zone_kind(z: ZoneKind) -> &'static str {
    match z {
        ZoneKind::Shop => "Shop",
        ZoneKind::Cafe => "Café",
        ZoneKind::Restaurant => "Restaurant",
        ZoneKind::Office => "Offices",
        ZoneKind::Workshop => "Workshop",
        ZoneKind::Farm => "Farm shop",
    }
}

/// The first character upper-cased (`charAt(0).toUpperCase()`, over UTF-16 units: as the TS's, for the ASCII the
/// editor's clauses are written in).
pub fn upper_first(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

/// A sentence from an edit's reason (they are written as clauses: "it bends tighter than 9 m").
pub fn sentence(why: &str) -> String {
    let s = why.trim();
    if s.is_empty() {
        return String::new();
    }
    let end = if s.ends_with(['.', '!', '?']) {
        ""
    } else {
        "."
    };
    format!("{}{end}", upper_first(s))
}

/// How many of a thing, in words ("1 home", "3 homes").
pub fn count(n: usize, one: &str, many: Option<&str>) -> String {
    if n == 1 {
        format!("{n} {one}")
    } else {
        match many {
            Some(m) => format!("{n} {m}"),
            None => format!("{n} {one}s"),
        }
    }
}

/// A list in words: "a", "a and b", "a, b and c".
pub fn listed(items: &[String]) -> String {
    match items.len() {
        0 => String::new(),
        1 => items[0].clone(),
        n => format!("{} and {}", items[..n - 1].join(", "), items[n - 1]),
    }
}

/// What a lot is, in a word or two: a home, a farm, a building of flats, a public place's or an outdoor spot's kind,
/// a named place's (a civic place's called as one of its area's size in `draft`: a village's hall its village hall;
/// with flats over it, said so).
pub fn lot_kind(s: &PlotSlot, draft: Option<&NeighbourhoodDraft>) -> String {
    let what = if s.kind == SlotKind::Shop {
        place_of_template(&s.template)
    } else {
        None
    };
    if let Some(what) = what {
        let kind = match what {
            PlaceWhat::Civic(c) => civic_label(
                &CIVIC[c],
                draft.map_or(client_base::protocol_town::TownSize::Town, |d| {
                    draft_area_size(d, s.area.unwrap_or(0.0))
                }),
            )
            .to_string(),
            PlaceWhat::Zone(z) => zone_kind(z).to_string(),
        };
        return if s.upper.as_deref().is_some_and(|u| u.starts_with("over:")) {
            format!("{kind}, flats over it")
        } else {
            kind
        };
    }
    match s.kind {
        SlotKind::Flats => "Flats".into(),
        SlotKind::House => match s.lot {
            Some(LotSize::Farm) => "Farm".into(),
            Some(LotSize::Terrace) => "Terraced home".into(),
            _ if s.garden == Some(client_worldgen::housegen_types::GardenSize::Tight) => {
                "Town house".into()
            }
            Some(l) => format!("{} home", upper_first(l.name())),
            None => "A home".into(),
        },
        SlotKind::Outdoor => "Outdoor spot".into(),
        SlotKind::Shop => "Shop".into(),
        _ => "Public place".into(),
    }
}

/// The flats lot `s` holds, in words ("its 6 flats", "the 2 flats over it"); None: none (a house, a place with nothing
/// over it).
pub fn flats_line(s: &PlotSlot) -> Option<String> {
    if s.kind == SlotKind::House {
        return None;
    }
    let n = homes_on(s, true) as usize;
    if n == 0 {
        return None;
    }
    Some(if s.kind == SlotKind::Flats {
        format!("its {}", count(n, "flat", None))
    } else {
        format!("the {} over it", count(n, "flat", None))
    })
}

/// What a removal takes besides the thing itself (`streets.ts` `whatGoes`): other roads, bridges left leading nowhere,
/// homes (a house, each flat of a building of flats or over a place), other lots, parking spaces (their car parks
/// whole).
pub fn what_goes_line(draft: &NeighbourhoodDraft, goes: &Goes, road: usize) -> Vec<String> {
    let bridged: BTreeSet<usize> = goes.bridges.iter().copied().collect();
    let name = |r: usize| {
        draft
            .roads
            .get(r)
            .and_then(|r| r.name.clone())
            .unwrap_or_else(|| "a road".into())
    };
    let roads: Vec<String> = goes
        .roads
        .iter()
        .filter(|&&r| r != road && !bridged.contains(&r))
        .map(|&r| name(r))
        .collect();
    // (A `Set`: each bridge once, in the order met.)
    let mut seen = BTreeSet::new();
    let bridges: Vec<String> = goes
        .bridges
        .iter()
        .filter(|&&r| seen.insert(r) && r != road)
        .map(|&r| name(r))
        .collect();
    let homes: usize = goes
        .lots
        .iter()
        .map(|&i| draft.slots.get(i).map_or(0, |s| homes_on(s, true) as usize))
        .sum();
    let others = goes
        .lots
        .iter()
        .filter(|&&i| {
            draft
                .slots
                .get(i)
                .is_some_and(|s| s.kind != SlotKind::House && s.kind != SlotKind::Flats)
        })
        .count();
    let mut out = Vec::new();
    if !roads.is_empty() {
        out.push(format!(
            "{} left joined to nothing ({})",
            count(roads.len(), "road", None),
            listed(&roads)
        ));
    }
    if !bridges.is_empty() {
        out.push(format!(
            "{} left leading nowhere ({})",
            count(bridges.len(), "bridge", None),
            listed(&bridges)
        ));
    }
    if homes > 0 {
        out.push(count(homes, "home", None));
    }
    if others > 0 {
        out.push(count(others, "other lot", None));
    }
    if !goes.parking.is_empty() {
        out.push(count(goes.parking.len(), "parking space", None));
    }
    out
}

/// What a removal makes of the country roads it leaves a long dead end (`Goes.streets`), as a sentence; None: none.
pub fn made_streets_line(draft: &NeighbourhoodDraft, goes: &Goes) -> Option<String> {
    let names: Vec<String> = goes
        .streets
        .iter()
        .map(|&r| {
            draft
                .roads
                .get(r)
                .and_then(|r| r.name.clone())
                .unwrap_or_else(|| "a country road".into())
        })
        .collect();
    if names.is_empty() {
        return None;
    }
    Some(format!(
        "{}, left ending past a court, {} (no taxi turns round in a country road).",
        listed(&names),
        if names.len() == 1 {
            "becomes a street"
        } else {
            "become streets"
        }
    ))
}
