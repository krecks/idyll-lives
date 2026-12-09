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
use crate::town_types::{
    HouseTemplate, Placement, PlannedRoom, PlotSlot, SlotKind, Templates, Wall, slot_dims,
};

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
pub fn price_parts(
    content: &Content,
    t: &Templates,
    slot: &PlotSlot,
    empty: bool,
) -> Option<PriceParts> {
    if slot.kind != SlotKind::House {
        return None;
    }
    let dims = slot_dims(t, slot);
    // The house as it stands for sale: furnished for nobody in particular (an empty lot has no template).
    let house = if empty {
        None
    } else {
        house_template(t, &slot.template, None)
    };
    Some(price_of(
        &thing_price(content),
        content.economy.home_price.as_ref(),
        house.as_deref(),
        dims.width,
        dims.depth,
    ))
}

/// The price of flat `unit` of the building `template` (0 if it has none).
pub fn flat_price(content: &Content, t: &Templates, template: &str, unit: usize) -> f64 {
    flat_price_parts(content, t, template, unit).map_or(0.0, |p| p.total)
}

/// The price of plot `slot`'s home (0 for a public place).
pub fn home_price(content: &Content, t: &Templates, slot: &PlotSlot, empty: bool) -> f64 {
    price_parts(content, t, slot, empty).map_or(0.0, |p| p.total)
}

#[cfg(test)]
mod tests {
    // web/tests/price.test.ts, and the TS's own prices of its generated worlds' lots (`goldens/g06.ts`).
    use super::*;
    use crate::housegen_types::GardenSize;
    use crate::town::fixtures::{Check, content, draft, goldens, templates};
    use crate::town::{EMPTY_LOT, flats_id_of, generated_id};
    use crate::town_types::{Door, Facing, LotSize};

    fn rates() -> &'static HomePrice {
        content().economy.home_price.as_ref().unwrap()
    }

    fn slot(template: &str, w: Option<f64>, d: Option<f64>, kind: SlotKind) -> PlotSlot {
        PlotSlot {
            index: 0.0,
            kind,
            area: None,
            template: template.into(),
            name: "Plot".into(),
            x: 0.0,
            z: 0.0,
            facing: Facing::North,
            lot: Some(LotSize::Medium),
            w,
            d,
            garden: None,
            anchor: None,
            farm: None,
            dress: None,
            upper: None,
        }
    }
    fn house(template: &str, w: f64, d: f64) -> PlotSlot {
        slot(template, Some(w), Some(d), SlotKind::House)
    }

    fn thing_price(def: &str) -> f64 {
        content().object(def).and_then(|o| o.price).unwrap_or(0.0)
    }

    /// A one-room house, `w` × `d` tiles, with `things` in it.
    fn boxed(w: f64, d: f64, things: &[&str]) -> HouseTemplate {
        HouseTemplate {
            id: "box".into(),
            name: "Box".into(),
            description: String::new(),
            bedrooms: 1.0,
            walls: vec![
                [2.0, 2.0, 2.0 + w, 2.0],
                [2.0 + w, 2.0, 2.0 + w, 2.0 + d],
                [2.0 + w, 2.0 + d, 2.0, 2.0 + d],
                [2.0, 2.0 + d, 2.0, 2.0],
            ],
            doors: Vec::<Door>::new(),
            windows: None,
            objects: things
                .iter()
                .enumerate()
                .map(|(i, def)| Placement {
                    def: def.to_string(),
                    x: 3.0 + i as f64,
                    z: 3.0,
                    rot: 0.0,
                    turn: None,
                    offset: None,
                    plot: None,
                })
                .collect(),
            spawns: vec![],
            upper: None,
            basement: None,
            rooms: None,
            class: None,
            lot: None,
        }
    }

    fn priced() -> &'static client_base::content_types_a::ObjectDef {
        content()
            .object_list
            .iter()
            .find(|o| o.price.unwrap_or(0.0) > 0.0)
            .unwrap()
    }

    /// What `floor` tiles of house cost (a bigger house more a tile: `sizePremium`).
    fn built(floor: f64) -> f64 {
        let r = rates();
        client_base::js::round(
            r.per_floor_tile
                * floor
                * pmath::pow(
                    floor / r.size_ref.unwrap_or(100.0),
                    r.size_premium.unwrap_or(0.0),
                ),
        )
    }

    #[test]
    fn the_rates_are_in_the_content() {
        assert!(rates().per_tile > 0.0 && rates().per_floor_tile > 0.0 && rates().round > 0.0);
    }

    #[test]
    fn a_bigger_lot_costs_more_for_the_same_house() {
        let (c, t) = (content(), templates());
        let (small, big) = (
            price_parts(c, t, &house("maple", 20.0, 20.0), false).unwrap(),
            price_parts(c, t, &house("maple", 30.0, 30.0), false).unwrap(),
        );
        assert!(big.land > small.land);
        assert_eq!(big.land, rates().per_tile * 30.0 * 30.0);
        assert_eq!((big.house, big.furniture), (small.house, small.furniture));
        assert!(big.total > small.total);
        assert_eq!(big.total % rates().round, 0.0);
    }

    #[test]
    fn a_bigger_house_costs_more_on_the_same_lot() {
        let (c, t, r) = (content(), templates(), Some(rates()));
        let (small, big) = (
            price_of(&thing_price, r, Some(&boxed(6.0, 6.0, &[])), 30.0, 30.0),
            price_of(&thing_price, r, Some(&boxed(10.0, 8.0, &[])), 30.0, 30.0),
        );
        assert_eq!(small.house, built(36.0));
        assert_eq!(big.house, built(80.0));
        assert!(big.total > small.total);
        assert!(big.house / 80.0 > small.house / 36.0);
        let mut tall = boxed(6.0, 6.0, &[]);
        tall.upper = Some(crate::town_types::Storey {
            walls: boxed(6.0, 6.0, &[]).walls,
            doors: vec![],
            windows: None,
            objects: vec![],
            rooms: None,
        });
        tall.basement = Some(crate::town_types::Storey {
            walls: vec![],
            doors: vec![],
            windows: None,
            objects: vec![],
            rooms: Some(vec![PlannedRoom {
                kind: "storage".into(),
                x: 2.0,
                z: 2.0,
                w: 3.0,
                d: 4.0,
            }]),
        });
        assert_eq!(
            price_of(&thing_price, r, Some(&tall), 30.0, 30.0).house,
            built(36.0 + 36.0 + 12.0)
        );
        let (cottage, bigger) = (
            price_parts(c, t, &house("maple", 30.0, 26.0), false).unwrap(),
            price_parts(c, t, &house("oakridge", 30.0, 26.0), false).unwrap(),
        );
        assert!(bigger.house > cottage.house);
    }

    #[test]
    fn more_furniture_costs_more() {
        let r = Some(rates());
        let p = priced();
        let (bare, furnished) = (
            price_of(&thing_price, r, Some(&boxed(6.0, 6.0, &[])), 30.0, 30.0),
            price_of(
                &thing_price,
                r,
                Some(&boxed(6.0, 6.0, &[&p.id, &p.id])),
                30.0,
                30.0,
            ),
        );
        assert_eq!(bare.furniture, 0.0);
        assert_eq!(
            furnished.furniture,
            client_base::js::round(rates().furniture * 2.0 * p.price.unwrap())
        );
        assert!(furnished.total >= bare.total);
        assert_eq!(
            price_of(
                &thing_price,
                r,
                Some(&boxed(6.0, 6.0, &["no.such.thing"])),
                30.0,
                30.0
            )
            .furniture,
            0.0
        );
    }

    #[test]
    fn a_generated_house_is_priced_with_its_storeys_and_what_it_is_furnished_with() {
        let id = generated_id(LotSize::Large, 4242.0, Some(GardenSize::Roomy));
        let parts = price_parts(content(), templates(), &house(&id, 32.0, 28.0), false).unwrap();
        assert!(parts.house > 0.0 && parts.furniture > 0.0);
        assert_eq!(
            parts.total,
            client_base::js::round((parts.land + parts.house + parts.furniture) / rates().round)
                * rates().round
        );
    }

    #[test]
    fn an_empty_lot_costs_the_land_alone() {
        let (c, t) = (content(), templates());
        let land =
            client_base::js::round(rates().per_tile * 24.0 * 22.0 / rates().round) * rates().round;
        assert_eq!(
            price_parts(c, t, &house("maple", 24.0, 22.0), true),
            Some(PriceParts {
                land: rates().per_tile * 24.0 * 22.0,
                house: 0.0,
                furniture: 0.0,
                total: land
            })
        );
        assert_eq!(home_price(c, t, &house(EMPTY_LOT, 24.0, 22.0), false), land);
        assert!(home_price(c, t, &house("maple", 24.0, 22.0), false) > land);
    }

    #[test]
    fn a_public_place_has_no_price() {
        let (c, t) = (content(), templates());
        assert_eq!(
            price_parts(
                c,
                t,
                &slot("park", Some(30.0), Some(26.0), SlotKind::Park),
                false
            ),
            None
        );
        assert_eq!(
            price_parts(
                c,
                t,
                &slot("shop", Some(30.0), Some(26.0), SlotKind::Shop),
                false
            ),
            None
        );
        assert_eq!(
            home_price(
                c,
                t,
                &slot("park", Some(30.0), Some(26.0), SlotKind::Park),
                false
            ),
            0.0
        );
    }

    #[test]
    fn the_generated_worlds_lots_are_priced_as_in_the_golden() {
        let (c, t) = (content(), templates());
        let mut check = Check::new();
        for (k, name) in ["hamlet", "village"].into_iter().enumerate() {
            let town = draft(name);
            let rows: Vec<(f64, Option<PriceParts>, Option<PriceParts>)> = town
                .slots
                .iter()
                .map(|s| {
                    (
                        s.index,
                        price_parts(c, t, s, false),
                        price_parts(c, t, s, true),
                    )
                })
                .collect();
            check.canon(&format!("priced {k}"), &rows, &goldens()["priced"][k]);
            let flats: Vec<(f64, Vec<Option<PriceParts>>)> = town
                .slots
                .iter()
                .filter(|s| !flats_id_of(s).is_empty())
                .map(|s| {
                    (
                        s.index,
                        (0..6)
                            .map(|u| flat_price_parts(c, t, flats_id_of(s), u))
                            .collect(),
                    )
                })
                .collect();
            check.canon(
                &format!("flat prices {k}"),
                &flats,
                &goldens()["flatPrices"][k],
            );
        }
        check.done("prices");
    }
}
