//! What a home costs: a port of web/src/game/price.ts. The land (by the lot's size), the house (by its floor, every
//! storey and the basement) and what's in it, as `economy.homePrice` sets them; a flat is its share of its building's
//! land, its own floor at a flat's rate (`FLAT_FLOOR`) and what's in it.
//!
//! The parts a house and a flat are priced by came with G-05; `price_parts`, `home_price` and `flat_price` (a town's
//! slots) with G-06.

use client_base::content_index::Content;
use client_base::content_types_b::HomePrice;
use client_base::pmath;

use crate::flats::{FlatsTemplate, flats_template};
use crate::town::house_template;
use crate::town_types::{HouseTemplate, Placement, PlannedRoom, PlotSlot, SlotKind, Templates, Wall, slot_dims};

/// A home's price and what it's made of ($).
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize)]
pub struct PriceParts {
    pub land: f64,
    pub house: f64,
    pub furniture: f64,
    pub total: f64,
}

/// One storey as the price reads it.
struct Floor<'a> {
    walls: &'a [Wall],
    objects: &'a [Placement],
    rooms: Option<&'a [PlannedRoom]>,
}

/// Tiles of floor on one storey: its rooms as planned (generated houses), else the box its walls enclose.
fn floor_tiles(f: &Floor) -> f64 {
    if let Some(rooms) = f.rooms.filter(|r| !r.is_empty()) {
        return rooms.iter().fold(0.0, |n, r| n + r.w * r.d);
    }
    if f.walls.is_empty() {
        return 0.0;
    }
    let xs = f.walls.iter().flat_map(|w| [w[0], w[2]]);
    let zs = f.walls.iter().flat_map(|w| [w[1], w[3]]);
    let span = |v: &mut dyn Iterator<Item = f64>| {
        let (lo, hi) = v.fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), x| {
            (lo.min(x), hi.max(x))
        });
        hi - lo
    };
    span(&mut xs.into_iter()) * span(&mut zs.into_iter())
}

/// The price of `house` (none: an empty lot) on a `width` × `depth` lot, from `rates` (missing: homes are free).
pub fn price_of(
    object_price: &dyn Fn(&str) -> f64,
    rates: Option<&HomePrice>,
    house: Option<&HouseTemplate>,
    width: f64,
    depth: f64,
) -> PriceParts {
    let Some(rates) = rates else {
        return PriceParts::default();
    };
    let mut floors = Vec::new();
    if let Some(h) = house {
        floors.push(Floor {
            walls: &h.walls,
            objects: &h.objects,
            rooms: h.rooms.as_deref(),
        });
        for s in [&h.upper, &h.basement].into_iter().flatten() {
            floors.push(Floor {
                walls: &s.walls,
                objects: &s.objects,
                rooms: s.rooms.as_deref(),
            });
        }
    }
    parts_of(object_price, rates, width * depth, &floors, 1.0)
}

/// A flat's floor costs this share of a house's a tile.
pub const FLAT_FLOOR: f64 = 0.25;

/// The price of flat `unit` of building `b` from `rates`: its share of the building's land, its floor
/// (`FLAT_FLOOR`) and what's in it.
pub fn flat_price_of(
    object_price: &dyn Fn(&str) -> f64,
    rates: Option<&HomePrice>,
    b: &FlatsTemplate,
    unit: usize,
) -> PriceParts {
    let (Some(rates), Some(flat)) = (rates, b.units.get(unit)) else {
        return PriceParts::default();
    };
    let l = &flat.layout;
    let floor = Floor {
        walls: &l.walls,
        objects: &l.objects,
        rooms: Some(&l.rooms),
    };
    parts_of(
        object_price,
        rates,
        flat_land_share(
            b.lot.width * b.lot.depth,
            b.units.len() as f64,
            b.place.is_some(),
        ),
        &[floor],
        FLAT_FLOOR,
    )
}

/// A flat's share of its building's lot (`lot_tiles`): the lot shared evenly by its `flats`, and the place under them.
pub fn flat_land_share(lot_tiles: f64, flats: f64, over_place: bool) -> f64 {
    lot_tiles / (flats + if over_place { 1.0 } else { 0.0 })
}

/// The land (`tiles` of it) and the house (`floor` tiles of floor, `share` of a house's rate a tile), not rounded.
pub fn land_and_built(rates: &HomePrice, tiles: f64, floor: f64, share: f64) -> (f64, f64) {
    (
        rates.per_tile * tiles,
        share
            * rates.per_floor_tile
            * floor
            * pmath::pow(
                floor / rates.size_ref.unwrap_or(100.0),
                rates.size_premium.unwrap_or(0.0),
            ),
    )
}

/// A price rounded to the rates' step (`round`).
pub fn round_price(rates: &HomePrice, price: f64) -> f64 {
    let step = rates.round.max(1.0);
    client_base::js::round(price / step) * step
}

fn parts_of(
    object_price: &dyn Fn(&str) -> f64,
    rates: &HomePrice,
    tiles: f64,
    floors: &[Floor],
    share: f64,
) -> PriceParts {
    let (land, built) = land_and_built(
        rates,
        tiles,
        floors.iter().fold(0.0, |n, f| n + floor_tiles(f)),
        share,
    );
    let round = client_base::js::round;
    let (land, built) = (round(land), round(built));
    let furniture = round(
        rates.furniture
            * floors.iter().fold(0.0, |n, f| {
                n + f.objects.iter().fold(0.0, |m, o| m + object_price(&o.def))
            }),
    );
    PriceParts {
        land,
        house: built,
        furniture,
        total: round_price(rates, land + built + furniture),
    }
}

/// The price of flat `unit` of the building of flats or the flats over a place `template`; None if it has no such
/// flat.
pub fn flat_price_parts(
    content: &Content,
    t: &Templates,
    template: &str,
    unit: usize,
) -> Option<PriceParts> {
    let b = flats_template(t, template, &[])?;
    b.units.get(unit)?;
    Some(flat_price_of(
        &thing_price(content),
        content.economy.home_price.as_ref(),
        &b,
        unit,
    ))
}

/// A thing's price in `content` (0 if it has none).
fn thing_price(content: &Content) -> impl Fn(&str) -> f64 + '_ {
    |def| content.object(def).and_then(|o| o.price).unwrap_or(0.0)
}

/// The price of plot `slot`'s home (`empty`: its lot alone, the house cleared away); None for a public place. A farm's
/// fields and farmyard are part of its lot, so they're priced as land.
pub fn price_parts(content: &Content, t: &Templates, slot: &PlotSlot, empty: bool) -> Option<PriceParts> {
    if slot.kind != SlotKind::House {
        return None;
    }
    let dims = slot_dims(t, slot);
    // The house as it stands for sale: furnished for nobody in particular (an empty lot has no template).
    let house = if empty { None } else { house_template(t, &slot.template, None) };
    Some(price_of(&thing_price(content), content.economy.home_price.as_ref(), house.as_deref(), dims.width, dims.depth))
}

/// The price of flat `unit` of the building `template` (0 if it has none).
pub fn flat_price(content: &Content, t: &Templates, template: &str, unit: usize) -> f64 {
    flat_price_parts(content, t, template, unit).map_or(0.0, |p| p.total)
}

/// The price of plot `slot`'s home (0 for a public place).
pub fn home_price(content: &Content, t: &Templates, slot: &PlotSlot, empty: bool) -> f64 {
    price_parts(content, t, slot, empty).map_or(0.0, |p| p.total)
}
