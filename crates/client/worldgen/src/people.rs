//! The town's people: a port of web/src/game/people.ts. The households that live in its homes, drawn from seeded
//! streams so the world code's people seed makes the same people every time (`people_streams`).
//!
//! Two waves: `populate` (on entering step 3) fills the homes as the town has always been filled, leaving a quarter of
//! them for the player to choose from; `fill_town` (on Move in) gives every home still for sale a household but a few of
//! the cheapest (`keep_for_sale`), up to `FILL_CAP` neighbours (`FillTier`); `fill_plan` says ahead of time who those
//! households are. `offered` picks the households step 3 offers, `neighbour_bonds` who among the neighbours know each
//! other, `rehouse` another household for one home.

use std::collections::{HashMap, HashSet};

use client_base::content_index::Content;
use client_base::household_types::HouseholdDraft;
use client_base::js;
use client_base::noise::{Mulberry32, mulberry32};
use client_base::pmath;

use crate::flats::flats_template;
use crate::household::{Palettes, SimBond, bedrooms_needed, random_household, residents_of};
use crate::price::{flat_price, home_price};
use crate::town::{Rand, flats_id_of, house_template, shuffled};
use crate::town_types::{DraftHousehold, LotSize, NeighbourhoodDraft, PlotSlot, Shell, SlotKind, Templates};
use crate::wealth::{Member, savings_of};

/// Residents the neighbours number at most, when someone asks for a number (the sim holds 768 residents).
pub const NEIGHBOUR_CAP: f64 = 720.0;
/// Neighbours a big world starts with when nobody asks for a number (~120 residents).
const BIG_START: f64 = 118.0;
/// Homes the first wave leaves for sale at the least, for the player to choose from (and a quarter of them if more).
const LEFT_TO_CHOOSE: f64 = 6.0;

/// The most households the first wave moves into a town of `homes` homes: all but those it leaves for the player.
pub fn households_at_most(homes: f64) -> f64 {
    0f64.max(homes - homes.min(LEFT_TO_CHOOSE.max((homes / 4.0).ceil())))
}

/// The residents the simulation holds at most (sim-core `MAX_SIMS`).
pub const SIM_RESIDENTS: f64 = 768.0;
/// Neighbours a world starts with at most once the player has moved in (`fill_town`, in full).
pub const FILL_CAP: f64 = 680.0;

/// How full the second wave fills the town: `Full` every home but the few kept, up to `FILL_CAP`; `Half` the main town
/// and the player's village in full, every other village half; `Near` the homes within 250 m in full, a third of the
/// others.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum FillTier {
    #[default]
    Full,
    Half,
    Near,
}

impl FillTier {
    /// The tier's neighbours at most, and the most residents its town grows to.
    fn limits(self) -> (f64, f64) {
        match self {
            FillTier::Full => (FILL_CAP, SIM_RESIDENTS),
            FillTier::Half => (500.0, 576.0),
            FillTier::Near => (340.0, 384.0),
        }
    }
}

/// The most residents a town filled at `tier` grows to by births and newcomers (the town file's `residentsMost`).
pub fn residents_most(tier: FillTier) -> f64 {
    tier.limits().1
}

/// The tier to fill the town at on a machine with the graphics preset `preset`: full on every one.
pub fn tier_for(_preset: Option<&str>) -> FillTier {
    FillTier::Full
}

/// Births and newcomers' room over the residents a town starts with, in a town not filled by `fill_town`.
const GROWTH_ROOM: f64 = SIM_RESIDENTS - FILL_CAP;
/// The most residents every town grew to before the sim's limit was raised (0.8.2 and earlier).
const OLD_LIMIT: f64 = 240.0;

/// The most residents a town grows to when nothing filled it: those it starts with and room for births and
/// newcomers, never under the 240 every town could grow to before.
pub fn default_residents_most(residents: f64) -> f64 {
    SIM_RESIDENTS.min(OLD_LIMIT.max(residents + GROWTH_ROOM))
}

/// The homes left for sale once the town is filled, of `homes` in all: one in twenty, two at least.
pub fn keep_for_sale(homes: f64) -> f64 {
    2f64.max(js::round(homes * 0.05))
}

/// A 32-bit hash's last mixing step (MurmurHash3's), so nearby inputs land far apart.
fn scramble(mut h: u32) -> u32 {
    h ^= h >> 16;
    h = h.wrapping_mul(0x85ebca6b);
    h ^= h >> 13;
    h = h.wrapping_mul(0xc2b2ae35);
    h ^= h >> 16;
    h
}

/// One 32-bit number from several whole numbers, their order counting.
fn mix(parts: &[f64]) -> u32 {
    let mut h: u32 = 0x9e3779b9;
    for &p in parts {
        h = scramble((h ^ scramble(js::to_int32(p) as u32)).wrapping_add(0x6d2b79f5));
    }
    h
}

const ORDER: f64 = 1.0;
const LOT: f64 = 2.0;
const OFFER: f64 = 3.0;
const BONDS: f64 = 4.0;
const SIM: f64 = 5.0;

/// The people's random streams, all from one seed (the world code's people seed). Each stream is made afresh when
/// asked for, from its start.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PeopleStreams {
    /// The seed they come from.
    pub seed: u32,
    /// The seed of the neighbours' bonds (the assemble job's `random`).
    pub bonds: u32,
    /// The seed of the simulation's own dice (never 0).
    pub sim: u32,
}

impl PeopleStreams {
    /// Where the lot at (`x`, `z`) comes in the order the first wave picks homes in (lower first).
    pub fn order(&self, x: f64, z: f64) -> f64 {
        f64::from(mix(&[f64::from(self.seed), ORDER, js::round(x), js::round(z)]))
    }
    /// The household of the lot at (`x`, `z`) (`unit`: in its flat of that number), keyed by the lot's position.
    pub fn lot(&self, x: f64, z: f64, unit: Option<f64>) -> Mulberry32 {
        let (b, rx, rz) = (f64::from(self.seed), js::round(x), js::round(z));
        mulberry32(f64::from(match unit {
            None => mix(&[b, LOT, rx, rz]),
            Some(u) => mix(&[b, LOT, rx, rz, u + 1.0]),
        }))
    }
    /// Which residents step 3 offers, and in which order.
    pub fn offer(&self) -> Mulberry32 {
        mulberry32(f64::from(mix(&[f64::from(self.seed), OFFER])))
    }
}

/// The people's streams from `seed`.
pub fn people_streams(seed: f64) -> PeopleStreams {
    let base = js::to_uint32(seed);
    let sim = mix(&[f64::from(base), SIM]) >> 1;
    PeopleStreams { seed: base, bonds: mix(&[f64::from(base), BONDS]), sim: if sim == 0 { 1 } else { sim } }
}

/// The people's streams, or one stream standing in for all of them (Creation's dice).
pub enum People<'a, 'r> {
    Streams(&'a PeopleStreams),
    Rand(&'a mut Rand<'r>),
}

impl People<'_, '_> {
    fn order(&mut self, x: f64, z: f64) -> f64 {
        match self {
            People::Streams(s) => s.order(x, z),
            People::Rand(r) => r(),
        }
    }
    fn with_lot<T>(&mut self, x: f64, z: f64, unit: Option<f64>, f: impl FnOnce(&mut Rand) -> T) -> T {
        match self {
            People::Streams(s) => {
                let mut m = s.lot(x, z, unit);
                f(&mut || m.next())
            }
            People::Rand(r) => f(r),
        }
    }
}

/// Tries at a household for a home: one that fits it and can buy it, not too rich for it.
const HOUSEHOLD_TRIES: usize = 36;
/// Savings beyond this many times a home's price make a household too well off for it.
const RICH_FOR: f64 = 4.0;

/// A home a household may live in: a house's lot (`slot`, its index), or a flat of a building (`flat`: its index in
/// the building's flats). Its bedrooms and its price.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Home {
    pub slot: usize,
    pub flat: Option<f64>,
    pub bedrooms: f64,
    pub price: f64,
}

/// A home's key (`slot:flat`).
fn key_of(slot: f64, flat: Option<f64>) -> (i64, Option<i64>) {
    (slot as i64, flat.map(|f| f as i64))
}

/// Every home of `town`: each house's lot, and each flat of a flats building or over a place.
pub fn homes_of(content: &Content, t: &Templates, town: &NeighbourhoodDraft) -> Vec<Home> {
    let mut out = Vec::new();
    for (i, s) in town.slots.iter().enumerate() {
        if s.kind == SlotKind::House {
            let bedrooms = house_template(t, &s.template, None).map_or(1.0, |h| h.bedrooms);
            out.push(Home { slot: i, flat: None, bedrooms, price: home_price(content, t, s, false) });
        }
        let id = flats_id_of(s);
        if id.is_empty() {
            continue;
        }
        let units = flats_template(t, id, &[]).map(|b| b.units).unwrap_or_default();
        for (flat, u) in units.iter().enumerate() {
            out.push(Home { slot: i, flat: Some(flat as f64), bedrooms: u.bedrooms, price: flat_price(content, t, id, flat) });
        }
    }
    out
}

fn cmp(a: f64, b: f64) -> std::cmp::Ordering {
    a.partial_cmp(&b).unwrap_or(std::cmp::Ordering::Equal)
}

/// Homes by where they are, a building's flats in turn (`byPlace`).
fn by_place(town: &NeighbourhoodDraft, a: &Home, b: &Home) -> std::cmp::Ordering {
    let (p, q) = (&town.slots[a.slot], &town.slots[b.slot]);
    cmp(p.x, q.x).then(cmp(p.z, q.z)).then(cmp(a.flat.unwrap_or(-1.0), b.flat.unwrap_or(-1.0)))
}

fn draft_household(household: HouseholdDraft, home: &Home) -> DraftHousehold {
    DraftHousehold { household, slot: home.slot as f64, flat: home.flat }
}

/// The first wave of neighbours: `count` households (default: as many as the town's homes allow, up to `BIG_START`
/// residents), each in a home that has room for it and that it could buy. A quarter of the homes, six at least, are
/// left for sale. The homes are picked in `people`'s order and filled dearest first; one no household turns up for
/// stays for sale. Each home's household comes from its lot's own stream (or from `people` itself: Creation's dice).
pub fn populate(content: &Content, palettes: &Palettes, t: &Templates, town: &NeighbourhoodDraft, count: Option<f64>, mut people: People) -> NeighbourhoodDraft {
    let most = if count.is_none() { BIG_START } else { NEIGHBOUR_CAP };
    let homes = homes_of(content, t, town);
    let wanted = 0f64.max(count.unwrap_or(homes.len() as f64).min(households_at_most(homes.len() as f64))) as usize;
    // The homes picked first; the others stand in for any of them nobody could buy. The town's cheapest home stays for
    // sale (if it can): a starter home within reach of a young household.
    let mut cheapest: Option<usize> = None;
    for (i, h) in homes.iter().enumerate() {
        if cheapest.is_none_or(|c| h.price < homes[c].price) {
            cheapest = Some(i);
        }
    }
    let rank: Vec<f64> = homes.iter().map(|h| people.order(town.slots[h.slot].x, town.slots[h.slot].z)).collect();
    let mut picked: Vec<usize> = (0..homes.len()).filter(|&i| Some(i) != cheapest).collect();
    picked.sort_by(|&a, &b| cmp(rank[a], rank[b]).then_with(|| by_place(town, &homes[a], &homes[b])));
    picked.extend(cheapest);
    let dearest_first = |list: &[usize]| {
        let mut l = list.to_vec();
        l.sort_by(|&a, &b| cmp(homes[b].price, homes[a].price));
        l
    };
    let cut = wanted.min(picked.len());
    let mut queue = dearest_first(&picked[..cut]);
    queue.extend(dearest_first(&picked[cut..]));
    let mut taken: Vec<String> = Vec::new();
    let mut households: Vec<DraftHousehold> = Vec::new();
    let mut residents = 0.0;
    for i in queue {
        if households.len() >= wanted || residents >= most {
            break;
        }
        let home = &homes[i];
        let s = &town.slots[home.slot];
        let found = people.with_lot(s.x, s.z, home.flat, |rand| household_for(content, palettes, home.bedrooms, home.price, most - residents, &taken, rand));
        let Some(household) = found else { continue };
        if !taken.contains(&household.name) {
            taken.push(household.name.clone());
        }
        residents += household.members.len() as f64;
        households.push(draft_household(household, home));
    }
    NeighbourhoodDraft { households, ..town.clone() }
}

/// Residents step 3 offers at the least (all of them if there are fewer) and at the most.
const OFFER_LEAST: f64 = 10.0;
const OFFER_MOST: f64 = 30.0;

/// The slots of the resident households step 3 offers to play, in the order it shows them: all of them if there are
/// ten or fewer, else six in ten of them, between 10 and 30 (and `most` at most). Each next one is the household least
/// like those already chosen, the offer's stream breaking ties (`offer`: `PeopleStreams::offer`, or one running on).
pub fn offered(town: &NeighbourhoodDraft, offer: &mut Rand, most: Option<f64>) -> Vec<f64> {
    let all = &town.households;
    let n = all.len() as f64;
    let wanted = most.unwrap_or(OFFER_MOST).min(if n <= OFFER_LEAST { n } else { OFFER_LEAST.max(OFFER_MOST.min(js::round(n * 0.6))) });
    let traits = |h: &DraftHousehold| -> Vec<String> {
        let (members, bonds) = (&h.household.members, &h.household.bonds);
        let eldest = members.iter().fold(0f64, |m, x| m.max(x.age));
        let slot = town.slots.get(h.slot as usize);
        let has = |p: &str| bonds.iter().any(|b| b.preset == p);
        vec![
            format!("size {}", members.len()),
            format!("couple {}", has("partners")),
            format!("children {}", has("parent")),
            format!("siblings {}", has("siblings")),
            format!("age {}", if eldest < 35.0 { "young" } else if eldest < 60.0 { "settled" } else { "elder" }),
            format!("lot {}", slot.and_then(|s| s.lot).unwrap_or(LotSize::Medium).name()),
            format!("town {}", slot.and_then(|s| s.area).unwrap_or(0.0) == 0.0),
        ]
    };
    let list: Vec<(f64, Vec<String>)> = all.iter().map(|h| (h.slot, traits(h))).collect();
    let mut pool = shuffled(&list, offer);
    let mut seen: HashMap<String, f64> = HashMap::new();
    let mut chosen = Vec::new();
    while (chosen.len() as f64) < wanted && !pool.is_empty() {
        // (The first of the best, so the stream's order breaks ties.)
        let (mut best, mut best_score) = (0, -1.0);
        for (i, p) in pool.iter().enumerate() {
            let score = p.1.iter().fold(0.0, |sum, k| sum + 1.0 / (1.0 + seen.get(k).copied().unwrap_or(0.0)));
            if score > best_score {
                (best, best_score) = (i, score);
            }
        }
        let pick = pool.remove(best);
        for k in &pick.1 {
            *seen.entry(k.clone()).or_insert(0.0) += 1.0;
        }
        chosen.push(pick.0);
    }
    chosen
}

/// How `fill_plan` and `fill_town` fill: at which tier, the neighbours at most in full (`FILL_CAP` by default), family
/// names none of their households takes (the player's), and the player's flat on their slot.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct FillOptions {
    pub tier: FillTier,
    pub cap: Option<f64>,
    pub avoid: Vec<String>,
    pub flat: Option<f64>,
}

/// Homes this near the player's (m), in the same area, are filled first: the player's own street, roughly.
const STREET_NEAR: f64 = 80.0;
/// Households each village gets before the main town's homes are filled.
const VILLAGE_FIRST: usize = 2;
/// The `near` tier fills every home this near the player's (m), or the main town's middle.
const TIER_NEAR: f64 = 250.0;

/// Who the second wave would move in, home by home (see `fill_town`): for every home still for sale but the
/// `keep_for_sale` cheapest and the player's (`player_slot`; none yet when furnishing ahead), a household from its
/// lot's stream, while the neighbours number no more than the cap. The player's street first, then two in each
/// village, then the main town from the player's home (or its middle) outwards, then the rest. Where the households
/// would pass the cap, the smallest homes take one or two people instead. A tier below full then leaves some for sale.
pub fn fill_plan(content: &Content, palettes: &Palettes, t: &Templates, town: &NeighbourhoodDraft, player_slot: Option<usize>, streams: &PeopleStreams, options: &FillOptions) -> Vec<DraftHousehold> {
    let FillOptions { tier, cap, avoid, flat: player_flat } = options;
    let cap = cap.unwrap_or(FILL_CAP);
    let all = homes_of(content, t, town);
    let (homes, _) = for_sale_of(&all, town, player_slot, *player_flat);
    // The order they move in.
    let areas = town.open.as_ref().map(|o| o.areas.as_slice()).unwrap_or(&[]);
    let middle = |k: usize| areas.get(k).map_or([town.width / 2.0, town.depth / 2.0], |a| [a.x + a.w / 2.0, a.z + a.d / 2.0]);
    let player = player_slot.map(|p| &town.slots[p]);
    let from = player.map_or_else(|| middle(0), |p| [p.x, p.z]);
    let slot = |h: &Home| -> &PlotSlot { &town.slots[h.slot] };
    let far = |h: &Home, [x, z]: [f64; 2]| pmath::hypot(slot(h).x - x, slot(h).z - z);
    let area_of = |h: &Home| slot(h).area.unwrap_or(0.0);
    let street: HashSet<usize> = match player {
        Some(p) => (0..homes.len())
            .filter(|&i| area_of(&homes[i]) == p.area.unwrap_or(0.0) && far(&homes[i], from) <= STREET_NEAR)
            .collect(),
        None => HashSet::new(),
    };
    let mut village_first: HashSet<usize> = HashSet::new();
    for (k, a) in areas.iter().enumerate() {
        if k == 0 || a.kind != client_base::protocol_town::TownAreaKind::Hamlet {
            continue;
        }
        let at = middle(k);
        let mut own: Vec<usize> = (0..homes.len()).filter(|&i| area_of(&homes[i]) == k as f64 && !street.contains(&i)).collect();
        own.sort_by(|&p, &q| cmp(far(&homes[p], at), far(&homes[q], at)).then_with(|| by_place(town, &homes[p], &homes[q])));
        village_first.extend(own.into_iter().take(VILLAGE_FIRST));
    }
    let band = |i: usize| {
        if street.contains(&i) {
            0
        } else if village_first.contains(&i) {
            1
        } else if area_of(&homes[i]) == 0.0 {
            2
        } else {
            3
        }
    };
    let mut order: Vec<usize> = (0..homes.len()).collect();
    order.sort_by(|&a, &b| {
        band(a)
            .cmp(&band(b))
            .then(cmp(far(&homes[a], from), far(&homes[b], from)))
            .then_with(|| by_place(town, &homes[a], &homes[b]))
    });

    // Each home's household as it would naturally be, in that order (the family names taken in it).
    let mut taken: HashSet<String> = avoid.iter().cloned().chain(town.households.iter().map(|h| h.household.name.clone())).collect();
    // (Once every family name is taken, a household may share a neighbour's: never one `avoid` names.)
    let names = |taken: &HashSet<String>| -> Vec<String> {
        if content.names.last.iter().any(|n| !taken.contains(n)) { taken.iter().cloned().collect() } else { avoid.clone() }
    };
    let roll = |h: &Home, room: f64, taken: &HashSet<String>| {
        let s = slot(h);
        let mut m = streams.lot(s.x, s.z, h.flat);
        household_for(content, palettes, h.bedrooms, h.price, room, &names(taken), &mut || m.next())
    };
    let mut drawn: HashMap<usize, HouseholdDraft> = HashMap::new();
    for &i in &order {
        let Some(household) = roll(&homes[i], 4.0, &taken) else { continue };
        taken.insert(household.name.clone());
        drawn.insert(i, household);
    }
    // Smaller households in the smallest homes while the total would pass the cap: one or two people, then one.
    let size = |h: &HouseholdDraft| h.members.len() as f64;
    let already = town
        .households
        .iter()
        .filter(|h| !(Some(h.slot as usize) == player_slot && h.flat == *player_flat))
        .fold(0.0, |n, h| n + size(&h.household));
    let mut total = already + order.iter().filter_map(|i| drawn.get(i)).fold(0.0, |n, h| n + size(h));
    let mut smallest: Vec<usize> = (0..homes.len()).filter(|i| drawn.contains_key(i)).collect();
    smallest.sort_by(|&a, &b| {
        cmp(homes[a].bedrooms, homes[b].bedrooms)
            .then(cmp(homes[a].price, homes[b].price))
            .then_with(|| by_place(town, &homes[a], &homes[b]))
    });
    for most in [2.0, 1.0] {
        for &i in &smallest {
            if total <= cap {
                break;
            }
            let before = drawn[&i].clone();
            if size(&before) <= most {
                continue;
            }
            taken.remove(&before.name);
            let household = roll(&homes[i], most, &taken).unwrap_or_else(|| before.clone());
            taken.insert(household.name.clone());
            total -= size(&before) - size(&household);
            drawn.insert(i, household);
        }
    }
    // The homes the tier fills: all of them in full; else those it fills in full, and of the others in each area the
    // first half (or third) in each lot's own order.
    let whole = |i: usize| match tier {
        FillTier::Half => area_of(&homes[i]) == 0.0 || player.is_some_and(|p| area_of(&homes[i]) == p.area.unwrap_or(0.0)),
        _ => far(&homes[i], from) <= TIER_NEAR,
    };
    let mut some: HashSet<usize> = HashSet::new();
    if *tier != FillTier::Full {
        let share = if *tier == FillTier::Half { 0.5 } else { 1.0 / 3.0 };
        let mut rest: Vec<(f64, Vec<usize>)> = Vec::new();
        for &i in &order {
            if drawn.contains_key(&i) && !whole(i) {
                let a = area_of(&homes[i]);
                match rest.iter_mut().find(|(k, _)| *k == a) {
                    Some((_, l)) => l.push(i),
                    None => rest.push((a, vec![i])),
                }
            }
        }
        for (_, list) in rest {
            let mut ranked = list.clone();
            let o = |i: usize| streams.order(slot(&homes[i]).x, slot(&homes[i]).z);
            ranked.sort_by(|&a, &b| cmp(o(a), o(b)).then_with(|| by_place(town, &homes[a], &homes[b])));
            some.extend(ranked.into_iter().take((list.len() as f64 * share).ceil() as usize));
        }
    }
    let fills = |i: usize| *tier == FillTier::Full || whole(i) || some.contains(&i);
    let limit = if *tier == FillTier::Full { cap } else { cap.min(tier.limits().0) };
    // Moved in in order, while there is room.
    let mut plan = Vec::new();
    let mut residents = already;
    for &i in &order {
        let Some(household) = drawn.get(&i) else { continue };
        if !fills(i) || residents + size(household) > limit {
            continue;
        }
        residents += size(household);
        plan.push(draft_household(household.clone(), &homes[i]));
    }
    plan
}

/// Of `all` (`homes_of` `town`), those for sale once the first wave lives in its own and the player in theirs: those the
/// second wave fills, and the `keep_for_sale` cheapest it leaves for sale.
fn for_sale_of(all: &[Home], town: &NeighbourhoodDraft, player_slot: Option<usize>, player_flat: Option<f64>) -> (Vec<Home>, Vec<Home>) {
    let lived: HashSet<(i64, Option<i64>)> = town.households.iter().map(|h| key_of(h.slot, h.flat)).collect();
    let mine = player_slot.map(|p| key_of(p as f64, player_flat));
    let for_sale: Vec<Home> = all
        .iter()
        .filter(|h| {
            let k = key_of(h.slot as f64, h.flat);
            !lived.contains(&k) && Some(k) != mine
        })
        .copied()
        .collect();
    let mut cheap = for_sale.clone();
    cheap.sort_by(|a, b| cmp(a.price, b.price).then_with(|| by_place(town, a, b)));
    cheap.truncate(keep_for_sale(all.len() as f64) as usize);
    let homes = for_sale.into_iter().filter(|h| !cheap.contains(h)).collect();
    (homes, cheap)
}

/// The homes still for sale (`forSaleOf`'s `kept`): the few cheapest the second wave leaves.
pub fn kept_for_sale(content: &Content, t: &Templates, town: &NeighbourhoodDraft, player_slot: Option<usize>, player_flat: Option<f64>) -> Vec<Home> {
    for_sale_of(&homes_of(content, t, town), town, player_slot, player_flat).1
}

/// `town` once the player has moved into `player_slot`: the second wave moved into the homes still for sale (`fill_plan`),
/// the homes nobody moved into but those kept for sale made shells, and the most residents it grows to set.
pub fn fill_town(content: &Content, palettes: &Palettes, t: &Templates, town: &NeighbourhoodDraft, player_slot: usize, streams: &PeopleStreams, options: &FillOptions) -> NeighbourhoodDraft {
    let mut households = town.households.clone();
    households.extend(fill_plan(content, palettes, t, town, Some(player_slot), streams, options));
    let filled = NeighbourhoodDraft { households, ..town.clone() };
    let (homes, _) = for_sale_of(&homes_of(content, t, town), &filled, Some(player_slot), options.flat);
    let shells: Vec<Shell> = homes.iter().map(|h| Shell { slot: h.slot as f64, flat: h.flat }).collect();
    NeighbourhoodDraft {
        residents_most: Some(residents_most(options.tier)),
        shells: if shells.is_empty() { filled.shells.clone() } else { Some(shells) },
        ..filled
    }
}

/// Ties a neighbour has with the others, on average.
const TIES: f64 = 35.0;
/// In a smaller town, the share of the others a neighbour knows.
const TIES_SHARE: f64 = 0.3;
/// How quickly knowing someone falls off with how far apart they live (m): half as likely this far away.
const TIES_NEAR: f64 = 60.0;

/// Who among the neighbours already know each other: friends, rivals and acquaintances, as pairs of residents (indexes
/// into the sims, `sims[i]`: resident i's household) with the bond's preset. Each resident from `from` on has about
/// `TIES` ties, likelier with people living near (`homes`: each household's home). One roll of `rand` a pair; a preset
/// not among `presets` is left out.
pub fn neighbour_bonds(sims: &[usize], homes: &[[f64; 2]], rand: &mut Rand, from: usize, presets: Option<&[String]>) -> Vec<SimBond> {
    let mut out = Vec::new();
    let n = sims.len();
    let ties = TIES.min(TIES_SHARE * (n as f64 - from as f64 - 1.0));
    if ties <= 0.0 {
        return out;
    }
    // How likely two households' people are to know each other, by how far apart they live.
    let hh = homes.len();
    let mut near = vec![0.0; hh * hh];
    for i in 0..hh {
        for j in i + 1..hh {
            let w = TIES_NEAR / (TIES_NEAR + pmath::hypot(homes[i][0] - homes[j][0], homes[i][1] - homes[j][1]));
            near[i * hh + j] = w;
            near[j * hh + i] = w;
        }
    }
    // (Each resident's sum of them over everyone else: a pair's chance is its share of both sums.)
    let mut weight = vec![0.0; n];
    for a in from..n {
        for b in from..n {
            if sims[a] != sims[b] {
                weight[a] += near[sims[a] * hh + sims[b]];
            }
        }
    }
    for a in from..n {
        for b in a + 1..n {
            if sims[a] == sims[b] {
                continue;
            }
            let roll = rand();
            let p = 1f64.min(((ties * near[sims[a] * hh + sims[b]]) / 2.0) * (1.0 / weight[a] + 1.0 / weight[b]));
            if !(roll < p) {
                continue;
            }
            let kind = roll / p;
            let preset = if kind < 0.1 { "rivals" } else if kind < 0.3 { "friends" } else { "acquaintances" };
            if presets.is_none_or(|p| p.iter().any(|x| x == preset)) {
                out.push(SimBond { a: a as f64, b: b as f64, preset: preset.to_string() });
            }
        }
    }
    out
}

/// A household for a home with `bedrooms` that costs `price`, of `room` residents at most: it fits, has saved enough
/// to buy it, and preferably isn't many times richer than it needs to be. A dear home looks mostly among older
/// households. Every roll from `rand`. None if none turns up.
pub fn household_for(content: &Content, palettes: &Palettes, bedrooms: f64, price: f64, room: f64, avoid: &[String], rand: &mut Rand) -> Option<HouseholdDraft> {
    let mut size = 1f64.max(4f64.min(bedrooms + (rand() * 2.0).floor()).min(room));
    let mut best: Option<(HouseholdDraft, f64)> = None;
    // A home dearer than two young grown-ups between jobs could buy goes mostly to an older household.
    let young = content.adult_stages().first().map_or(18.0, |s| s.from) + 7.0;
    let dear = price > savings_of(content, &[Member { age: young, job: None }, Member { age: young, job: None }]);
    let mut misfits = 0;
    for _ in 0..HOUSEHOLD_TRIES {
        let older = if dear { rand() < 0.8 } else { rand() < 0.2 };
        let household = random_household(content, palettes, Some(size as usize), avoid, older, rand);
        if bedrooms_needed(&residents_of(content, &household)) > bedrooms {
            misfits += 1;
            if misfits % 6 == 0 && size > 1.0 {
                size -= 1.0;
            }
            continue;
        }
        let members: Vec<Member> = household.members.iter().map(|m| Member { age: m.age, job: m.job.as_ref() }).collect();
        let savings = savings_of(content, &members);
        if savings < price {
            continue;
        }
        if savings <= price.max(1.0) * RICH_FOR {
            return Some(household);
        }
        if best.as_ref().is_none_or(|b| savings < b.1) {
            best = Some((household, savings));
        }
    }
    best.map(|b| b.0)
}

/// Another household for the home on `slot` (one that fits it and can buy it), with a name none of `avoid` has; any
/// household of `size` if none turns up. Its rolls come from `rand`.
#[allow(clippy::too_many_arguments)]
pub fn rehouse(content: &Content, palettes: &Palettes, t: &Templates, town: &NeighbourhoodDraft, slot: usize, size: usize, avoid: &[String], rand: &mut Rand) -> HouseholdDraft {
    let found = town.slots.get(slot).and_then(|s| {
        let bedrooms = house_template(t, &s.template, None).map_or(1.0, |h| h.bedrooms);
        household_for(content, palettes, bedrooms, home_price(content, t, s, false), NEIGHBOUR_CAP, avoid, rand)
    });
    found.unwrap_or_else(|| random_household(content, palettes, Some(size), avoid, false, rand))
}
