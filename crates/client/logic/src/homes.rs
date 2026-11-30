//! The homes of a new game's town as steps 4 and 5 see them (`ui/homes.ts`). A home is a house's lot, or one flat of a
//! building of flats or of the flats over a place (`HomeRef`: the building's slot and the flat's index in its template's
//! `units`, as `NeighbourhoodDraft::households` and the town file's `AssembleOptions::flat` name it). Which homes are for
//! sale, what each is called and costs, and the list Choose Home shows, a building's flats together. Pure.

use std::collections::{BTreeMap, BTreeSet};

use client_base::content_index::Content;
use client_worldgen::flats::{flat_name, flats_template};
use client_worldgen::people::homes_of;
use client_worldgen::town::flats_id_of;
use client_worldgen::town_types::{NeighbourhoodDraft, PlotSlot, Templates};

/// A home in a draft: a house's lot (`slot`), or flat `flat` of the building on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HomeRef {
    pub slot: usize,
    pub flat: Option<usize>,
}

impl HomeRef {
    /// A house's lot.
    pub fn house(slot: usize) -> Self {
        HomeRef { slot, flat: None }
    }
    /// Flat `flat` of the building on lot `slot`.
    pub fn flat(slot: usize, flat: usize) -> Self {
        HomeRef {
            slot,
            flat: Some(flat),
        }
    }
}

/// A home's key, one string a home: "12" for a house's lot, "12:3" for flat 3 of the building on lot 12.
pub fn home_key(h: HomeRef) -> String {
    match h.flat {
        None => format!("{}", h.slot),
        Some(f) => format!("{}:{f}", h.slot),
    }
}

/// Whether `a` and `b` are the same home (a flat is not its building's lot).
pub fn same_home(a: Option<HomeRef>, b: Option<HomeRef>) -> bool {
    matches!((a, b), (Some(a), Some(b)) if a == b)
}

/// A home as Choose Home offers it: where it is, what it is called, which storey a flat is on, its bedrooms and its price
/// (`people::homes_of`).
#[derive(Clone, Debug, PartialEq)]
pub struct HomeOffer {
    pub home: HomeRef,
    pub key: String,
    /// The lot it is on (a flat's building's).
    pub lot: PlotSlot,
    /// "Flat 2, Mill Court" for a flat, as the game names it; a house's lot's own name.
    pub name: String,
    /// A flat's storey (0: the ground floor).
    pub storey: Option<f64>,
    pub bedrooms: f64,
    pub price: f64,
}

/// A storey in words: "Ground floor", "Floor 1".
pub fn storey_name(storey: f64) -> String {
    if storey <= 0.0 {
        "Ground floor".into()
    } else {
        format!("Floor {}", client_base::js::number_to_string(storey))
    }
}

/// Every home of `town` (`people::homes_of`): each house's lot and each flat, with its name and a flat's storey.
pub fn home_offers(content: &Content, t: &Templates, town: &NeighbourhoodDraft) -> Vec<HomeOffer> {
    homes_of(content, t, town)
        .into_iter()
        .map(|h| {
            let lot = town.slots[h.slot].clone();
            match h.flat {
                None => {
                    let home = HomeRef::house(h.slot);
                    HomeOffer {
                        home,
                        key: home_key(home),
                        name: lot.name.clone(),
                        lot,
                        storey: None,
                        bedrooms: h.bedrooms,
                        price: h.price,
                    }
                }
                Some(flat) => {
                    let home = HomeRef::flat(h.slot, flat as usize);
                    let storey = flats_template(t, flats_id_of(&lot), &[])
                        .and_then(|b| b.units.get(flat as usize).map(|u| u.storey))
                        .unwrap_or(0.0);
                    HomeOffer {
                        home,
                        key: home_key(home),
                        name: flat_name(&lot.name, flat as usize),
                        lot,
                        storey: Some(storey),
                        bedrooms: h.bedrooms,
                        price: h.price,
                    }
                }
            }
        })
        .collect()
}

/// A household's home as the draft names it.
fn home_of(h: &client_worldgen::town_types::DraftHousehold) -> HomeRef {
    HomeRef {
        slot: h.slot as usize,
        flat: h.flat.map(|f| f as usize),
    }
}

/// Whether a household lives in home `h` (a household of a flat lives in that flat, not on its building's lot).
pub fn lived_in(town: &NeighbourhoodDraft, h: HomeRef) -> bool {
    town.households.iter().any(|x| home_of(x) == h)
}

/// The homes of `town` nobody lives in: houses and flats for sale (`home_offers`).
pub fn homes_for_sale(
    content: &Content,
    t: &Templates,
    town: &NeighbourhoodDraft,
) -> Vec<HomeOffer> {
    let lived: BTreeSet<String> = town
        .households
        .iter()
        .map(|h| home_key(home_of(h)))
        .collect();
    home_offers(content, t, town)
        .into_iter()
        .filter(|h| !lived.contains(&h.key))
        .collect()
}

/// Choose Home's list: the household's own home first (`from`), then the main town's homes, then each village's, cheapest
/// first; a building's flats together, where its cheapest flat would come, in storey order.
pub fn home_rows(homes: &[HomeOffer], from: Option<HomeRef>) -> Vec<HomeOffer> {
    let mut cheapest: BTreeMap<usize, f64> = BTreeMap::new();
    for h in homes {
        if h.home.flat.is_some() && !same_home(Some(h.home), from) {
            let e = cheapest.entry(h.home.slot).or_insert(f64::INFINITY);
            *e = e.min(h.price);
        }
    }
    let own = |h: &HomeOffer| u8::from(same_home(Some(h.home), from));
    let price = |h: &HomeOffer| {
        if h.home.flat.is_none() || own(h) == 1 {
            h.price
        } else {
            cheapest[&h.home.slot]
        }
    };
    let mut out = homes.to_vec();
    out.sort_by(|a, b| {
        own(b)
            .cmp(&own(a))
            .then(
                a.lot
                    .area
                    .unwrap_or(0.0)
                    .total_cmp(&b.lot.area.unwrap_or(0.0)),
            )
            .then(price(a).total_cmp(&price(b)))
            .then(a.home.slot.cmp(&b.home.slot))
            .then(a.storey.unwrap_or(0.0).total_cmp(&b.storey.unwrap_or(0.0)))
            .then(a.home.flat.unwrap_or(0).cmp(&b.home.flat.unwrap_or(0)))
    });
    out
}

/// The home a click on lot `slot` chooses among `homes` (those to choose from): the one chosen already if it is on that
/// lot, else the household's own (`from`), else the cheapest the household can afford (`dear` says which it can't), else
/// the cheapest. None if none of them is on the lot.
pub fn home_on_lot<'a>(
    homes: &'a [HomeOffer],
    slot: usize,
    chosen: Option<HomeRef>,
    from: Option<HomeRef>,
    dear: &dyn Fn(&HomeOffer) -> bool,
) -> Option<&'a HomeOffer> {
    let here: Vec<&HomeOffer> = homes.iter().filter(|h| h.home.slot == slot).collect();
    if here.is_empty() {
        return None;
    }
    let pick = here
        .iter()
        .find(|h| same_home(Some(h.home), chosen))
        .or_else(|| here.iter().find(|h| same_home(Some(h.home), from)));
    if let Some(p) = pick {
        return Some(p);
    }
    let mut by_price = here;
    by_price.sort_by(|a, b| {
        a.price
            .total_cmp(&b.price)
            .then(a.home.flat.unwrap_or(0).cmp(&b.home.flat.unwrap_or(0)))
    });
    by_price
        .iter()
        .find(|h| !dear(h))
        .or_else(|| by_price.first())
        .copied()
}
