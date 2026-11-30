//! What the Lot tool puts down (`ui/townedit/lotChoice.svelte.ts`), as its card sets it (`LotPick`): a home (a house of a
//! size with a garden, or a building of flats), a farm, a public place, an outdoor spot or a civic place.

use client_worldgen::edit::buildup::{CivicOffer, civic_offered};
use client_worldgen::edit::lots::{LotChoice, public_choices};
use client_worldgen::housegen_types::GardenSize;
use client_worldgen::place_lots::{PlaceWhat, place_template};
use client_worldgen::places::draft_area_size;
use client_worldgen::town_types::{Dims, NeighbourhoodDraft, PublicKind, SlotKind, Templates};

use super::tools::{HomeKind, LotGroup, LotPick};

/// About how big a building of flats' lot is (m), for its ghost where it can't go: each is drawn where it goes.
const FLATS_LOT: Dims = Dims {
    width: 20.0,
    depth: 24.0,
};

/// The outdoor spots' templates.
pub fn outdoor_choices(t: &Templates) -> Vec<String> {
    t.parks
        .iter()
        .filter(|p| p.kind == Some(PublicKind::Outdoor))
        .map(|p| p.id.clone())
        .collect()
}

/// The civic places area `area` of `draft` has not got (`buildup::civic_offered`): what the Lot tool may put down there.
pub fn civic_lacking(draft: &NeighbourhoodDraft, area: i64) -> Vec<CivicOffer> {
    civic_offered(draft, area)
}

/// The civic place the Lot tool puts down in area `area`: the one chosen if the area lacks it, else the first it lacks;
/// -1: none.
pub fn civic_chosen(draft: &NeighbourhoodDraft, pick: &LotPick, area: i64) -> i64 {
    let offered = civic_lacking(draft, area);
    if offered.iter().any(|c| c.civic as i64 == pick.civic) {
        pick.civic
    } else {
        offered.first().map_or(-1, |c| c.civic as i64)
    }
}

/// What `pick` puts down as a lot (`lots::LotChoice`), or None: a civic place, put down by `buildup::add_civic` (which of
/// them the area under the pointer lacks: `civic_chosen`).
pub fn choice_of(t: &Templates, c: &LotPick) -> Option<LotChoice> {
    match c.group {
        LotGroup::Home => Some(match c.home {
            HomeKind::Flats => LotChoice::Flats,
            HomeKind::House => LotChoice::House {
                size: c.size,
                garden: c.garden,
            },
        }),
        LotGroup::Farm => Some(LotChoice::Farm),
        LotGroup::Public => {
            let template = if c.place.is_empty() {
                public_choices(t, None)
                    .into_iter()
                    .next()
                    .unwrap_or_default()
            } else {
                c.place.clone()
            };
            let p = t.parks.iter().find(|q| q.id == template)?;
            Some(LotChoice::Public {
                kind: if p.kind == Some(PublicKind::Shop) {
                    SlotKind::Shop
                } else {
                    SlotKind::Park
                },
                template,
            })
        }
        LotGroup::Outdoor => {
            let template = if c.outdoor.is_empty() {
                outdoor_choices(t).into_iter().next()?
            } else {
                c.outdoor.clone()
            };
            Some(LotChoice::Public {
                kind: SlotKind::Outdoor,
                template,
            })
        }
        LotGroup::Civic => None,
    }
}

/// The size of the lot `pick` puts down (m), about: for its ghost where it can't go (a civic place's its layout's lot in
/// `draft`'s area under the pointer).
pub fn choice_size(t: &Templates, c: &LotPick, draft: Option<&NeighbourhoodDraft>) -> (f64, f64) {
    let frame: Option<Dims> = match c.group {
        LotGroup::Home => match c.home {
            HomeKind::Flats => Some(FLATS_LOT),
            HomeKind::House => t
                .lot_sizes
                .as_ref()
                .and_then(|s| s.get(c.size.name()))
                .copied(),
        },
        LotGroup::Farm => t.lot_sizes.as_ref().and_then(|s| s.get("farm")).copied(),
        LotGroup::Outdoor => {
            let id = if c.outdoor.is_empty() {
                outdoor_choices(t).into_iter().next().unwrap_or_default()
            } else {
                c.outdoor.clone()
            };
            t.parks.iter().find(|p| p.id == id).and_then(|p| p.lot)
        }
        _ => None,
    };
    if c.group == LotGroup::Civic
        && let Some(draft) = draft
    {
        let civic = civic_chosen(draft, c, c.civic_area);
        if civic >= 0 {
            let id = place_template(
                PlaceWhat::Civic(civic as usize),
                draft_area_size(draft, c.civic_area as f64),
                &mut || 0.0,
                false,
            );
            if let Some(lot) = t.parks.iter().find(|p| p.id == id).and_then(|p| p.lot) {
                return (lot.width, lot.depth);
            }
        }
    }
    let f = frame.unwrap_or(t.plot);
    (f.width, f.depth)
}

/// A garden size by its name on the card ("any" is none).
pub fn garden_named(name: &str) -> Option<GardenSize> {
    match name {
        "tight" => Some(GardenSize::Tight),
        "snug" => Some(GardenSize::Snug),
        "roomy" => Some(GardenSize::Roomy),
        "big" => Some(GardenSize::Big),
        _ => None,
    }
}
