//! The town's named places as lots: a port of web/src/game/placeLots.ts (G-02).
//!
//! A named place's building (a civic place, `places::CIVIC`, or a place of another kind, `places::zone`) is a public
//! `shop` lot built from a layout of its own (`houses.json` `parks` of kind `place`), dressed as its kind.
//! `place_template` / `place_of_template`, `place_unit`, `lot_name`, `lot_place_kind`, `slot_place`.

use client_base::content_types_b::CareerCategory;
use client_base::js;
use client_base::protocol_town::{LotLook, PlaceKind, TownArea, TownPlace, TownSize};
use serde::Serialize;

use crate::places::{
    CIVIC, Kind, LOT_HOURS, Namer, ZONE_KINDS, ZoneKind, hours_for, kind_hours, kind_work,
    lot_work, place_name, zone,
};
use crate::town_types::{
    LotSize, PlotSlot, PublicKind, PublicTemplate, SlotKind, Templates, Unplaced, plot_rect,
};

/// What a named place's lot is for: a civic place (its index into `CIVIC`), or a place of another kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum PlaceWhat {
    Civic(usize),
    Zone(ZoneKind),
}

fn pick<'a, T>(rand: &mut dyn FnMut() -> f64, list: &'a [T]) -> &'a T {
    &list[(rand() * list.len() as f64).floor() as usize]
}
fn r2(v: f64) -> f64 {
    js::round(v * 100.0) / 100.0
}

/// The town sizes, smallest first.
const SIZES: [TownSize; 4] = [
    TownSize::Hamlet,
    TownSize::Village,
    TownSize::Town,
    TownSize::City,
];

/// The layout a named place's lot is built from in a place of `size`: a civic place's own for the size (else the
/// nearest smaller size's, else larger), one of a kind's drawn from `rand` (`compact`: of its compact ones, if any).
pub fn place_template(
    what: PlaceWhat,
    size: TownSize,
    rand: &mut dyn FnMut() -> f64,
    compact: bool,
) -> String {
    match what {
        PlaceWhat::Zone(z) => {
            let z = zone(z);
            let list = if compact && !z.compact.is_empty() {
                z.compact
            } else {
                z.templates
            };
            if list.len() == 1 {
                list[0].into()
            } else {
                (*pick(rand, list)).into()
            }
        }
        PlaceWhat::Civic(c) => {
            let at = size as usize;
            let order = SIZES[..=at].iter().rev().chain(&SIZES[at + 1..]);
            order
                .filter_map(|s| CIVIC[c].templates[*s as usize])
                .next()
                .unwrap_or("")
                .into()
        }
    }
}

/// What a lot built from layout `template` is for, or None (the park, the sim's own shops, an outdoor spot).
pub fn place_of_template(template: &str) -> Option<PlaceWhat> {
    if let Some(c) = CIVIC
        .iter()
        .position(|c| c.templates.contains(&Some(template)))
    {
        return Some(PlaceWhat::Civic(c));
    }
    ZONE_KINDS
        .into_iter()
        .find(|&k| zone(k).templates.contains(&template) || zone(k).compact.contains(&template))
        .map(PlaceWhat::Zone)
}

/// How a lot of `kind` built from layout `p` looks from outside: the kind's use and roof, colours from `rand`, its real storeys.
fn dress_of(kind: &Kind, p: &PublicTemplate, rand: &mut dyn FnMut() -> f64) -> LotLook {
    let roof = *pick(rand, kind.roofs);
    LotLook {
        use_: kind.use_,
        storeys: if p.upper.is_some() { 2.0 } else { 1.0 },
        roof,
        look: (rand() * 1024.0).floor(),
    }
}

/// A named place's lot before it is placed: its layout, its lot the layout's own, the layout's name, how it looks.
pub fn place_unit(
    t: &Templates,
    what: PlaceWhat,
    size: TownSize,
    rand: &mut dyn FnMut() -> f64,
    compact: bool,
) -> Result<Unplaced, String> {
    let template = place_template(what, size, rand, compact);
    let p = t
        .parks
        .iter()
        .find(|q| q.id == template)
        .filter(|p| p.kind == Some(PublicKind::Place))
        .ok_or_else(|| format!("no place layout \"{template}\""))?;
    let frame = p.lot.unwrap_or(t.plot);
    let kind = match what {
        PlaceWhat::Zone(z) => zone(z).kind,
        PlaceWhat::Civic(c) => CIVIC[c].kinds[size as usize].unwrap_or(CIVIC[c].kind),
    };
    Ok(Unplaced {
        kind: SlotKind::Shop,
        area: None,
        template,
        name: p.name.clone(),
        lot: Some(LotSize::Medium),
        w: Some(frame.width),
        d: Some(frame.depth),
        garden: None,
        anchor: None,
        farm: None,
        dress: Some(dress_of(&kind, p, rand)),
        upper: None,
    })
}

/// The name a named place's lot gets: a civic place's own, else one for a place of its kind, none twice. None: no named place's.
pub fn lot_name(template: &str, namer: &mut Namer) -> Option<String> {
    Some(match place_of_template(template)? {
        PlaceWhat::Civic(c) => namer.unique(&mut |n| (CIVIC[c].name)(n)),
        PlaceWhat::Zone(ZoneKind::Farm) => {
            namer.unique(&mut |n| format!("{}'s Farm Shop", n.last()))
        }
        PlaceWhat::Zone(z) => namer.unique(&mut |n| place_name(z.place(), n)),
    })
}

/// The kind of place public lot (`kind`, `template`) is.
pub fn lot_place_kind(kind: SlotKind, template: &str) -> PlaceKind {
    match place_of_template(template) {
        Some(PlaceWhat::Civic(c)) => CIVIC[c].place,
        Some(PlaceWhat::Zone(z)) => z.place(),
        None => match kind {
            SlotKind::Outdoor => PlaceKind::Outdoor,
            SlotKind::Park if template == "market" => PlaceKind::Shop,
            SlotKind::Park => PlaceKind::Park,
            _ if template == "cafe" => PlaceKind::Cafe,
            _ => PlaceKind::Shop,
        },
    }
}

/// The place public lot `slot` is (of a draft named `draft_name` with `areas`): its kind, name, tag, plot, hours
/// widened to its careers' shifts, careers and area. With `namer`, a name no other place has.
pub fn slot_place(
    draft_name: &str,
    areas: &[TownArea],
    t: &Templates,
    categories: &[CareerCategory],
    slot: &PlotSlot,
    namer: Option<&mut Namer>,
) -> TownPlace {
    let kind = lot_place_kind(slot.kind, &slot.template);
    let what = place_of_template(&slot.template);
    let area = slot.area.unwrap_or(0.0);
    let mut name = slot.name.clone();
    if let Some(namer) = namer {
        let area_name = areas
            .get(area as usize)
            .map_or(draft_name, |a| a.name.as_str())
            .to_string();
        let mut tries = 0;
        name = namer.unique(&mut |_| {
            tries += 1;
            if tries == 1 {
                slot.name.clone()
            } else {
                format!(
                    "{area_name} {}",
                    slot.name.strip_prefix("The ").unwrap_or(&slot.name)
                )
            }
        });
    }
    let r = plot_rect(t, slot);
    let open = matches!(kind, PlaceKind::Park | PlaceKind::Outdoor);
    let front = [[0.5, 0.0], [0.0, 0.5], [0.5, 1.0], [1.0, 0.5]][slot.facing as usize];
    let (x, z) = if open {
        (r.x + r.w / 2.0, r.z + r.d / 2.0)
    } else {
        (r.x + r.w * front[0], r.z + r.d * front[1])
    };
    let work: &[&str] = match what {
        Some(PlaceWhat::Civic(c)) => CIVIC[c].work,
        Some(PlaceWhat::Zone(_)) => kind_work(kind),
        None => lot_work(&slot.template),
    };
    let base = if what.is_some() {
        kind_hours(kind).unwrap_or(LOT_HOURS)
    } else {
        LOT_HOURS
    };
    TownPlace {
        name,
        kind,
        x: r2(x),
        z: r2(z),
        plot: slot.index,
        hours: (!open).then(|| hours_for(&base, work, categories)),
        work: (!work.is_empty()).then(|| work.iter().map(|s| s.to_string()).collect()),
        area,
    }
}
