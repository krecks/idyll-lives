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
use crate::town_types::{
    DraftHousehold, LotSize, NeighbourhoodDraft, PlotSlot, Shell, SlotKind, Templates,
};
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
        f64::from(mix(&[
            f64::from(self.seed),
            ORDER,
            js::round(x),
            js::round(z),
        ]))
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
    PeopleStreams {
        seed: base,
        bonds: mix(&[f64::from(base), BONDS]),
        sim: if sim == 0 { 1 } else { sim },
    }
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
    fn with_lot<T>(
        &mut self,
        x: f64,
        z: f64,
        unit: Option<f64>,
        f: impl FnOnce(&mut Rand) -> T,
    ) -> T {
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
            out.push(Home {
                slot: i,
                flat: None,
                bedrooms,
                price: home_price(content, t, s, false),
            });
        }
        let id = flats_id_of(s);
        if id.is_empty() {
            continue;
        }
        let units = flats_template(t, id, &[])
            .map(|b| b.units)
            .unwrap_or_default();
        for (flat, u) in units.iter().enumerate() {
            out.push(Home {
                slot: i,
                flat: Some(flat as f64),
                bedrooms: u.bedrooms,
                price: flat_price(content, t, id, flat),
            });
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
    cmp(p.x, q.x)
        .then(cmp(p.z, q.z))
        .then(cmp(a.flat.unwrap_or(-1.0), b.flat.unwrap_or(-1.0)))
}

fn draft_household(household: HouseholdDraft, home: &Home) -> DraftHousehold {
    DraftHousehold {
        household,
        slot: home.slot as f64,
        flat: home.flat,
    }
}

/// The first wave of neighbours: `count` households (default: as many as the town's homes allow, up to `BIG_START`
/// residents), each in a home that has room for it and that it could buy. A quarter of the homes, six at least, are
/// left for sale. The homes are picked in `people`'s order and filled dearest first; one no household turns up for
/// stays for sale. Each home's household comes from its lot's own stream (or from `people` itself: Creation's dice).
pub fn populate(
    content: &Content,
    palettes: &Palettes,
    t: &Templates,
    town: &NeighbourhoodDraft,
    count: Option<f64>,
    mut people: People,
) -> NeighbourhoodDraft {
    let most = if count.is_none() {
        BIG_START
    } else {
        NEIGHBOUR_CAP
    };
    let homes = homes_of(content, t, town);
    let wanted = 0f64.max(
        count
            .unwrap_or(homes.len() as f64)
            .min(households_at_most(homes.len() as f64)),
    ) as usize;
    // The homes picked first; the others stand in for any of them nobody could buy. The town's cheapest home stays for
    // sale (if it can): a starter home within reach of a young household.
    let mut cheapest: Option<usize> = None;
    for (i, h) in homes.iter().enumerate() {
        if cheapest.is_none_or(|c| h.price < homes[c].price) {
            cheapest = Some(i);
        }
    }
    let rank: Vec<f64> = homes
        .iter()
        .map(|h| people.order(town.slots[h.slot].x, town.slots[h.slot].z))
        .collect();
    let mut picked: Vec<usize> = (0..homes.len()).filter(|&i| Some(i) != cheapest).collect();
    picked
        .sort_by(|&a, &b| cmp(rank[a], rank[b]).then_with(|| by_place(town, &homes[a], &homes[b])));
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
        let found = people.with_lot(s.x, s.z, home.flat, |rand| {
            household_for(
                content,
                palettes,
                home.bedrooms,
                home.price,
                most - residents,
                &taken,
                rand,
            )
        });
        let Some(household) = found else { continue };
        if !taken.contains(&household.name) {
            taken.push(household.name.clone());
        }
        residents += household.members.len() as f64;
        households.push(draft_household(household, home));
    }
    NeighbourhoodDraft {
        households,
        ..town.clone()
    }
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
    let wanted = most.unwrap_or(OFFER_MOST).min(if n <= OFFER_LEAST {
        n
    } else {
        OFFER_LEAST.max(OFFER_MOST.min(js::round(n * 0.6)))
    });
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
            format!(
                "age {}",
                if eldest < 35.0 {
                    "young"
                } else if eldest < 60.0 {
                    "settled"
                } else {
                    "elder"
                }
            ),
            format!(
                "lot {}",
                slot.and_then(|s| s.lot).unwrap_or(LotSize::Medium).name()
            ),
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
            let score = p.1.iter().fold(0.0, |sum, k| {
                sum + 1.0 / (1.0 + seen.get(k).copied().unwrap_or(0.0))
            });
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
pub fn fill_plan(
    content: &Content,
    palettes: &Palettes,
    t: &Templates,
    town: &NeighbourhoodDraft,
    player_slot: Option<usize>,
    streams: &PeopleStreams,
    options: &FillOptions,
) -> Vec<DraftHousehold> {
    let FillOptions {
        tier,
        cap,
        avoid,
        flat: player_flat,
    } = options;
    let cap = cap.unwrap_or(FILL_CAP);
    let all = homes_of(content, t, town);
    let (homes, _) = for_sale_of(&all, town, player_slot, *player_flat);
    // The order they move in.
    let areas = town
        .open
        .as_ref()
        .map(|o| o.areas.as_slice())
        .unwrap_or(&[]);
    let middle = |k: usize| {
        areas
            .get(k)
            .map_or([town.width / 2.0, town.depth / 2.0], |a| {
                [a.x + a.w / 2.0, a.z + a.d / 2.0]
            })
    };
    let player = player_slot.map(|p| &town.slots[p]);
    let from = player.map_or_else(|| middle(0), |p| [p.x, p.z]);
    let slot = |h: &Home| -> &PlotSlot { &town.slots[h.slot] };
    let far = |h: &Home, [x, z]: [f64; 2]| pmath::hypot(slot(h).x - x, slot(h).z - z);
    let area_of = |h: &Home| slot(h).area.unwrap_or(0.0);
    let street: HashSet<usize> = match player {
        Some(p) => (0..homes.len())
            .filter(|&i| {
                area_of(&homes[i]) == p.area.unwrap_or(0.0) && far(&homes[i], from) <= STREET_NEAR
            })
            .collect(),
        None => HashSet::new(),
    };
    let mut village_first: HashSet<usize> = HashSet::new();
    for (k, a) in areas.iter().enumerate() {
        if k == 0 || a.kind != client_base::protocol_town::TownAreaKind::Hamlet {
            continue;
        }
        let at = middle(k);
        let mut own: Vec<usize> = (0..homes.len())
            .filter(|&i| area_of(&homes[i]) == k as f64 && !street.contains(&i))
            .collect();
        own.sort_by(|&p, &q| {
            cmp(far(&homes[p], at), far(&homes[q], at))
                .then_with(|| by_place(town, &homes[p], &homes[q]))
        });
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
    let mut taken: HashSet<String> = avoid
        .iter()
        .cloned()
        .chain(town.households.iter().map(|h| h.household.name.clone()))
        .collect();
    // (Once every family name is taken, a household may share a neighbour's: never one `avoid` names.)
    let names = |taken: &HashSet<String>| -> Vec<String> {
        if content.names.last.iter().any(|n| !taken.contains(n)) {
            taken.iter().cloned().collect()
        } else {
            avoid.clone()
        }
    };
    let roll = |h: &Home, room: f64, taken: &HashSet<String>| {
        let s = slot(h);
        let mut m = streams.lot(s.x, s.z, h.flat);
        household_for(
            content,
            palettes,
            h.bedrooms,
            h.price,
            room,
            &names(taken),
            &mut || m.next(),
        )
    };
    let mut drawn: HashMap<usize, HouseholdDraft> = HashMap::new();
    for &i in &order {
        let Some(household) = roll(&homes[i], 4.0, &taken) else {
            continue;
        };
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
    let mut total = already
        + order
            .iter()
            .filter_map(|i| drawn.get(i))
            .fold(0.0, |n, h| n + size(h));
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
        FillTier::Half => {
            area_of(&homes[i]) == 0.0
                || player.is_some_and(|p| area_of(&homes[i]) == p.area.unwrap_or(0.0))
        }
        _ => far(&homes[i], from) <= TIER_NEAR,
    };
    let mut some: HashSet<usize> = HashSet::new();
    if *tier != FillTier::Full {
        let share = if *tier == FillTier::Half {
            0.5
        } else {
            1.0 / 3.0
        };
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
            ranked.sort_by(|&a, &b| {
                cmp(o(a), o(b)).then_with(|| by_place(town, &homes[a], &homes[b]))
            });
            some.extend(
                ranked
                    .into_iter()
                    .take((list.len() as f64 * share).ceil() as usize),
            );
        }
    }
    let fills = |i: usize| *tier == FillTier::Full || whole(i) || some.contains(&i);
    let limit = if *tier == FillTier::Full {
        cap
    } else {
        cap.min(tier.limits().0)
    };
    // Moved in in order, while there is room.
    let mut plan = Vec::new();
    let mut residents = already;
    for &i in &order {
        let Some(household) = drawn.get(&i) else {
            continue;
        };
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
fn for_sale_of(
    all: &[Home],
    town: &NeighbourhoodDraft,
    player_slot: Option<usize>,
    player_flat: Option<f64>,
) -> (Vec<Home>, Vec<Home>) {
    let lived: HashSet<(i64, Option<i64>)> = town
        .households
        .iter()
        .map(|h| key_of(h.slot, h.flat))
        .collect();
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
    let homes = for_sale
        .into_iter()
        .filter(|h| !cheap.contains(h))
        .collect();
    (homes, cheap)
}

/// The homes still for sale (`forSaleOf`'s `kept`): the few cheapest the second wave leaves.
pub fn kept_for_sale(
    content: &Content,
    t: &Templates,
    town: &NeighbourhoodDraft,
    player_slot: Option<usize>,
    player_flat: Option<f64>,
) -> Vec<Home> {
    for_sale_of(&homes_of(content, t, town), town, player_slot, player_flat).1
}

/// `town` once the player has moved into `player_slot`: the second wave moved into the homes still for sale (`fill_plan`),
/// the homes nobody moved into but those kept for sale made shells, and the most residents it grows to set.
pub fn fill_town(
    content: &Content,
    palettes: &Palettes,
    t: &Templates,
    town: &NeighbourhoodDraft,
    player_slot: usize,
    streams: &PeopleStreams,
    options: &FillOptions,
) -> NeighbourhoodDraft {
    let mut households = town.households.clone();
    households.extend(fill_plan(
        content,
        palettes,
        t,
        town,
        Some(player_slot),
        streams,
        options,
    ));
    let filled = NeighbourhoodDraft {
        households,
        ..town.clone()
    };
    let (homes, _) = for_sale_of(
        &homes_of(content, t, town),
        &filled,
        Some(player_slot),
        options.flat,
    );
    let shells: Vec<Shell> = homes
        .iter()
        .map(|h| Shell {
            slot: h.slot as f64,
            flat: h.flat,
        })
        .collect();
    NeighbourhoodDraft {
        residents_most: Some(residents_most(options.tier)),
        shells: if shells.is_empty() {
            filled.shells.clone()
        } else {
            Some(shells)
        },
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
pub fn neighbour_bonds(
    sims: &[usize],
    homes: &[[f64; 2]],
    rand: &mut Rand,
    from: usize,
    presets: Option<&[String]>,
) -> Vec<SimBond> {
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
            let w = TIES_NEAR
                / (TIES_NEAR + pmath::hypot(homes[i][0] - homes[j][0], homes[i][1] - homes[j][1]));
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
            let p = 1f64.min(
                ((ties * near[sims[a] * hh + sims[b]]) / 2.0) * (1.0 / weight[a] + 1.0 / weight[b]),
            );
            // (Not `roll >= p`: a pair whose chance is NaN is passed over, as in the TS.)
            #[allow(clippy::neg_cmp_op_on_partial_ord)]
            if !(roll < p) {
                continue;
            }
            let kind = roll / p;
            let preset = if kind < 0.1 {
                "rivals"
            } else if kind < 0.3 {
                "friends"
            } else {
                "acquaintances"
            };
            if presets.is_none_or(|p| p.iter().any(|x| x == preset)) {
                out.push(SimBond {
                    a: a as f64,
                    b: b as f64,
                    preset: preset.to_string(),
                });
            }
        }
    }
    out
}

/// A household for a home with `bedrooms` that costs `price`, of `room` residents at most: it fits, has saved enough
/// to buy it, and preferably isn't many times richer than it needs to be. A dear home looks mostly among older
/// households. Every roll from `rand`. None if none turns up.
pub fn household_for(
    content: &Content,
    palettes: &Palettes,
    bedrooms: f64,
    price: f64,
    room: f64,
    avoid: &[String],
    rand: &mut Rand,
) -> Option<HouseholdDraft> {
    let mut size = 1f64.max(4f64.min(bedrooms + (rand() * 2.0).floor()).min(room));
    let mut best: Option<(HouseholdDraft, f64)> = None;
    // A home dearer than two young grown-ups between jobs could buy goes mostly to an older household.
    let young = content.adult_stages().first().map_or(18.0, |s| s.from) + 7.0;
    let dear = price
        > savings_of(
            content,
            &[
                Member {
                    age: young,
                    job: None,
                },
                Member {
                    age: young,
                    job: None,
                },
            ],
        );
    let mut misfits = 0;
    for _ in 0..HOUSEHOLD_TRIES {
        let older = if dear { rand() < 0.8 } else { rand() < 0.2 };
        let household =
            random_household(content, palettes, Some(size as usize), avoid, older, rand);
        if bedrooms_needed(&residents_of(content, &household)) > bedrooms {
            misfits += 1;
            if misfits % 6 == 0 && size > 1.0 {
                size -= 1.0;
            }
            continue;
        }
        let members: Vec<Member> = household
            .members
            .iter()
            .map(|m| Member {
                age: m.age,
                job: m.job.as_ref(),
            })
            .collect();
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
pub fn rehouse(
    content: &Content,
    palettes: &Palettes,
    t: &Templates,
    town: &NeighbourhoodDraft,
    slot: usize,
    size: usize,
    avoid: &[String],
    rand: &mut Rand,
) -> HouseholdDraft {
    let found = town.slots.get(slot).and_then(|s| {
        let bedrooms = house_template(t, &s.template, None).map_or(1.0, |h| h.bedrooms);
        household_for(
            content,
            palettes,
            bedrooms,
            home_price(content, t, s, false),
            NEIGHBOUR_CAP,
            avoid,
            rand,
        )
    });
    found.unwrap_or_else(|| random_household(content, palettes, Some(size), avoid, false, rand))
}

#[cfg(test)]
mod tests {
    // web/tests/seededPeople.test.ts, and the TS's own households for the same seeds (`goldens/g06.ts`), to the byte.
    use super::*;
    use crate::household::random_household;
    use crate::town::fixtures::{
        Check, content, draft, file_canon, goldens, households_text, palettes, templates,
    };
    use crate::town::{AssembleOptions, assemble_town, vacant_slots};
    use crate::town_types::Facing;
    use client_base::protocol_town::{TownArea, TownAreaKind};
    use serde_json::{Value, json};

    /// A town of the shipped fixed houses on a grid: a main town of `size` homes (`rows` a row) and a village of twelve.
    fn grid_town(size: usize, rows: usize) -> NeighbourhoodDraft {
        let kinds = [
            ("maple", LotSize::Small),
            ("willow", LotSize::Medium),
            ("oakridge", LotSize::Large),
        ];
        let mut slots: Vec<PlotSlot> = Vec::new();
        let mut add = |x: f64, z: f64, area: f64| {
            let (template, lot) = kinds[slots.len() % 3];
            slots.push(PlotSlot {
                index: slots.len() as f64,
                kind: SlotKind::House,
                area: Some(area),
                template: template.into(),
                name: format!("{} Grid Road", slots.len() + 1),
                x,
                z,
                facing: Facing::North,
                lot: Some(lot),
                w: None,
                d: None,
                garden: None,
                anchor: None,
                farm: None,
                dress: None,
                upper: None,
            });
        };
        for i in 0..size {
            add(
                40.0 + (i % rows) as f64 * 30.0,
                40.0 + (i / rows) as f64 * 40.0,
                0.0,
            );
        }
        for i in 0..12 {
            add(
                640.0 + (i % 4) as f64 * 30.0,
                80.0 + (i / 4) as f64 * 40.0,
                1.0,
            );
        }
        let area = |name: &str, x, z, w, d| TownArea {
            name: name.into(),
            kind: TownAreaKind::Hamlet,
            x,
            z,
            w,
            d,
        };
        let open = crate::open_draft::OpenWorldDraft {
            areas: vec![
                area(
                    "Grid",
                    0.0,
                    0.0,
                    320.0,
                    if rows == 8 { 320.0 } else { 600.0 },
                ),
                area("Outlying", 600.0, 40.0, 160.0, 160.0),
            ],
            zones: vec![],
            water: vec![],
            pads: Default::default(),
            parking: vec![],
            car_parks: None,
            places: None,
            centre: None,
            high_streets: None,
            squares: None,
            relief: None,
            heights: None,
            land: None,
            plan: None,
            site: None,
            gentle: None,
            uses: None,
        };
        NeighbourhoodDraft {
            name: "Grid".into(),
            size: None,
            width: 800.0,
            depth: if rows == 8 { 400.0 } else { 640.0 },
            slots,
            roads: vec![],
            greens: vec![],
            households: vec![],
            shells: None,
            residents_most: None,
            seed: None,
            world: None,
            open: Some(open),
            diagnostics: None,
        }
    }

    fn grid(size: usize) -> NeighbourhoodDraft {
        grid_town(size, 8)
    }

    struct Waves {
        first: NeighbourhoodDraft,
        offer: Vec<f64>,
        home: usize,
        filled: NeighbourhoodDraft,
        streams: PeopleStreams,
    }

    /// Both waves of a town's people from `seed`, the player moving into the first home left, and whom step 3 offers.
    fn people(town: &NeighbourhoodDraft, seed: f64, cap: Option<f64>) -> Waves {
        let (c, t, p) = (content(), templates(), palettes());
        let streams = people_streams(seed);
        let first = populate(c, p, t, town, None, People::Streams(&streams));
        let mut o = streams.offer();
        let offer = offered(&first, &mut || o.next(), None);
        let home = vacant_slots(&first)[0].index as usize;
        let filled = fill_town(
            c,
            p,
            t,
            &first,
            home,
            &streams,
            &FillOptions {
                cap,
                ..Default::default()
            },
        );
        Waves {
            first,
            offer,
            home,
            filled,
            streams,
        }
    }

    fn residents(town: &NeighbourhoodDraft, but: Option<usize>) -> f64 {
        town.households
            .iter()
            .filter(|h| Some(h.slot as usize) != but)
            .fold(0.0, |n, h| n + h.household.members.len() as f64)
    }

    fn player() -> HouseholdDraft {
        let mut r = mulberry32(1.0);
        random_household(content(), palettes(), Some(2), &[], false, &mut || r.next())
    }

    fn town_file(town: &NeighbourhoodDraft, home: usize, bonds: u32) -> Value {
        let mut r = mulberry32(f64::from(bonds));
        serde_json::from_str(
            &assemble_town(
                content(),
                templates(),
                town,
                &player(),
                home,
                &AssembleOptions::default(),
                &mut || r.next(),
            )
            .unwrap(),
        )
        .unwrap()
    }

    fn homes_json(town: &NeighbourhoodDraft) -> Value {
        Value::Array(
            homes_of(content(), templates(), town)
                .iter()
                .map(|h| {
                    let mut o = json!({ "slot": h.slot, "bedrooms": h.bedrooms, "price": h.price });
                    if let Some(f) = h.flat {
                        o["flat"] = json!(f);
                    }
                    o
                })
                .collect(),
        )
    }

    #[test]
    fn the_grid_towns_people_are_the_tss() {
        let (c, t, p) = (content(), templates(), palettes());
        let mut check = Check::new();
        for g in goldens()["grid"].as_array().unwrap() {
            let label = g["label"].as_str().unwrap();
            let words: Vec<&str> = label.split(' ').collect();
            let size: usize = if words.len() == 3 {
                words[1].parse().unwrap()
            } else {
                48
            };
            let town = grid(size);
            let w = people(&town, g["seed"].as_f64().unwrap(), None);
            check.same(
                &format!("{label} streams"),
                json!({ "seed": w.streams.seed, "bonds": w.streams.bonds, "sim": w.streams.sim }),
                g["streams"].clone(),
            );
            check.text(
                &format!("{label} first"),
                households_text(&w.first.households, usize::MAX),
                &g["first"],
            );
            check.same(
                &format!("{label} first count"),
                w.first.households.len() as f64,
                g["firstCount"].as_f64().unwrap(),
            );
            check.same(
                &format!("{label} offer"),
                w.offer.clone(),
                g["offer"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|v| v.as_f64().unwrap())
                    .collect::<Vec<_>>(),
            );
            check.same(
                &format!("{label} home"),
                w.home as f64,
                g["home"].as_f64().unwrap(),
            );
            check.text(
                &format!("{label} filled"),
                households_text(&w.filled.households, w.first.households.len()),
                &g["filled"],
            );
            check.same(
                &format!("{label} filled count"),
                w.filled.households.len() as f64,
                g["filledCount"].as_f64().unwrap(),
            );
            check.canon(
                &format!("{label} shells"),
                &w.filled.shells.clone().unwrap_or_default(),
                &g["shells"],
            );
            check.same(
                &format!("{label} most"),
                w.filled.residents_most,
                g["residentsMost"].as_f64(),
            );
            check.canon(&format!("{label} homes"), &homes_json(&town), &g["homes"]);
            for (k, tier) in [FillTier::Half, FillTier::Near].into_iter().enumerate() {
                let plan = fill_plan(
                    c,
                    p,
                    t,
                    &w.first,
                    Some(w.home),
                    &w.streams,
                    &FillOptions {
                        tier,
                        ..Default::default()
                    },
                );
                check.text(
                    &format!("{label} tier {k}"),
                    households_text(&plan, 0),
                    &g["tiers"][k],
                );
            }
            let ahead = fill_plan(
                c,
                p,
                t,
                &w.first,
                None,
                &w.streams,
                &FillOptions {
                    cap: Some(10_000.0),
                    ..Default::default()
                },
            );
            check.text(
                &format!("{label} ahead"),
                households_text(&ahead, 0),
                &g["ahead"],
            );
        }
        for g in goldens()["bonds"].as_array().unwrap() {
            let (households, per) = (
                g["households"].as_f64().unwrap() as usize,
                g["per"].as_f64().unwrap() as usize,
            );
            let homes: Vec<[f64; 2]> = (0..households)
                .map(|i| [(i % 12) as f64 * 40.0, (i / 12) as f64 * 40.0])
                .collect();
            let sims: Vec<usize> = (0..households)
                .flat_map(|h| std::iter::repeat_n(h, per))
                .collect();
            let mut r = mulberry32(3.0);
            let bonds = neighbour_bonds(&sims, &homes, &mut || r.next(), 0, None);
            check.text(
                &format!("bonds {households}"),
                client_base::js::stringify(&bonds),
                &g["hash"],
            );
        }
        let w = people(&grid(96), 8.0, None);
        let mut r = mulberry32(f64::from(w.streams.bonds));
        let file = assemble_town(
            c,
            t,
            &w.filled,
            &player(),
            w.home,
            &AssembleOptions::default(),
            &mut || r.next(),
        )
        .unwrap();
        check.text("grid file", file_canon(&file), &goldens()["gridFile"]);
        check.done("grid");
    }

    // ---- seededPeople.test.ts ----

    #[test]
    fn the_same_seed_makes_the_same_households_offer_and_fill_twice_another_seed_others() {
        for town in [grid(48), draft("hamlet")] {
            let (a, b) = (people(&town, 2026.0, None), people(&town, 2026.0, None));
            assert_eq!(b.first.households, a.first.households);
            assert_eq!(b.offer, a.offer);
            assert_eq!(b.filled.households, a.filled.households);
            assert!(a.filled.households.len() > a.first.households.len());
            assert_ne!(
                people(&town, 2027.0, None).filled.households,
                a.filled.households
            );
        }
    }

    #[test]
    fn one_seeds_households_are_as_pinned() {
        // (The TS test's sha256 pins of `JSON.stringify` are those of the TS's own text, which `the_grid_towns_people_are_the_tss`
        // holds this one to byte for byte: its counts and first name here.)
        let w = people(&grid(48), 7.0, None);
        assert_eq!(w.first.households.len(), 45);
        assert_eq!(w.filled.households.len(), 56);
        assert_eq!(w.offer.len(), 27);
        assert_eq!(w.filled.households[0].household.name, "Lima");
    }

    #[test]
    fn taking_away_a_lot_elsewhere_leaves_a_homes_household_alone() {
        let town = grid(48);
        let before = people(&town, 99.0, None);
        let mut fewer = town.clone();
        fewer.slots.pop();
        for (i, s) in fewer.slots.iter_mut().enumerate() {
            s.index = i as f64;
        }
        let after = people(&fewer, 99.0, None);
        let by_place = |d: &NeighbourhoodDraft| -> HashMap<(i64, i64), HouseholdDraft> {
            d.households
                .iter()
                .map(|h| {
                    (
                        (
                            d.slots[h.slot as usize].x as i64,
                            d.slots[h.slot as usize].z as i64,
                        ),
                        h.household.clone(),
                    )
                })
                .collect()
        };
        let (was, now) = (by_place(&before.filled), by_place(&after.filled));
        let both: Vec<_> = was.keys().filter(|k| now.contains_key(k)).collect();
        assert!(both.len() > 40);
        for k in &both {
            assert_eq!(now[k].members, was[k].members);
        }
        let first_in = |d: &NeighbourhoodDraft| {
            let s = &d.slots[d.households[0].slot as usize];
            (s.x as i64, s.z as i64)
        };
        assert_eq!(first_in(&after.first), first_in(&before.first));
        assert_eq!(now[&first_in(&after.first)], was[&first_in(&before.first)]);
    }

    #[test]
    fn after_move_in_every_home_but_the_kept_cheapest_is_lived_in_up_to_the_cap() {
        for (k, town) in [grid(48), draft("hamlet")].into_iter().enumerate() {
            let w = people(&town, 5.0, None);
            let homes = homes_of(content(), templates(), &town);
            let key = |slot: f64, flat: Option<f64>| (slot as i64, flat.map(|f| f as i64));
            let vacant = |d: &NeighbourhoodDraft| -> Vec<Home> {
                homes
                    .iter()
                    .filter(|h| {
                        !d.households
                            .iter()
                            .any(|q| key(q.slot, q.flat) == key(h.slot as f64, h.flat))
                    })
                    .copied()
                    .collect()
            };
            let n = homes.len() as f64;
            assert!(vacant(&w.first).len() as f64 >= 6f64.max((n / 4.0).ceil()));
            let left: Vec<Home> = vacant(&w.filled)
                .into_iter()
                .filter(|h| key(h.slot as f64, h.flat) != key(w.home as f64, None))
                .collect();
            assert_eq!(left.len() as f64, keep_for_sale(n));
            assert!(residents(&w.filled, Some(w.home)) <= FILL_CAP);
            let price: HashMap<_, f64> = homes
                .iter()
                .map(|h| (key(h.slot as f64, h.flat), h.price))
                .collect();
            let moved: Vec<f64> = w.filled.households[w.first.households.len()..]
                .iter()
                .map(|h| price[&key(h.slot, h.flat)])
                .collect();
            let most_left = left.iter().fold(f64::NEG_INFINITY, |m, h| m.max(h.price));
            assert!(most_left <= moved.iter().fold(f64::INFINITY, |m, p| m.min(*p)));
            if k == 0 {
                assert_eq!(
                    w.filled
                        .households
                        .iter()
                        .filter(|h| town.slots[h.slot as usize].area == Some(1.0))
                        .count(),
                    12
                );
            }
        }
    }

    #[test]
    fn near_the_cap_the_fill_stops_there_with_smaller_households_the_village_and_the_players_street_first()
     {
        let (c, t, p) = (content(), templates(), palettes());
        let town = grid(96);
        let w = people(&town, 12.0, None);
        let first = &w.first;
        let cap = residents(first, None) + 20.0;
        let streams = people_streams(12.0);
        let plan = fill_plan(
            c,
            p,
            t,
            first,
            Some(w.home),
            &streams,
            &FillOptions {
                cap: Some(cap),
                ..Default::default()
            },
        );
        let total = residents(first, None)
            + plan
                .iter()
                .fold(0.0, |n, q| n + q.household.members.len() as f64);
        assert!(total <= cap && total >= cap - 1.0);
        assert!(plan.iter().all(|q| q.household.members.len() <= 2));
        assert!(
            plan.iter()
                .filter(|q| first.slots[q.slot as usize].area == Some(1.0))
                .count()
                >= 2
        );
        let at = &first.slots[w.home];
        let near = |slot: f64| {
            pmath::hypot(
                first.slots[slot as usize].x - at.x,
                first.slots[slot as usize].z - at.z,
            ) <= 80.0
        };
        assert!(near(plan[0].slot));
        let ahead: HashMap<i64, HouseholdDraft> = fill_plan(
            c,
            p,
            t,
            first,
            None,
            &streams,
            &FillOptions {
                cap: Some(10_000.0),
                ..Default::default()
            },
        )
        .into_iter()
        .map(|q| (q.slot as i64, q.household))
        .collect();
        for q in fill_plan(
            c,
            p,
            t,
            first,
            Some(w.home),
            &streams,
            &FillOptions {
                cap: Some(10_000.0),
                ..Default::default()
            },
        ) {
            assert_eq!(
                ahead.get(&(q.slot as i64)).map(|h| &h.members),
                Some(&q.household.members)
            );
        }
    }

    struct Ties {
        mean: f64,
        bonds: Vec<SimBond>,
        sims: Vec<usize>,
        homes: Vec<[f64; 2]>,
    }

    fn ties(households: usize, per: usize, spacing: f64) -> Ties {
        let homes: Vec<[f64; 2]> = (0..households)
            .map(|i| [(i % 12) as f64 * spacing, (i / 12) as f64 * spacing])
            .collect();
        let sims: Vec<usize> = (0..households)
            .flat_map(|h| std::iter::repeat_n(h, per))
            .collect();
        let mut r = mulberry32(3.0);
        let bonds = neighbour_bonds(&sims, &homes, &mut || r.next(), 0, None);
        let mut count = vec![0.0; sims.len()];
        for b in &bonds {
            assert_ne!(sims[b.a as usize], sims[b.b as usize]);
            count[b.a as usize] += 1.0;
            count[b.b as usize] += 1.0;
        }
        Ties {
            mean: count.iter().sum::<f64>() / sims.len() as f64,
            bonds,
            sims,
            homes,
        }
    }

    #[test]
    fn each_neighbour_knows_about_35_others_likelier_those_living_near_a_small_town_three_in_ten() {
        for (households, per) in [(59, 2), (75, 2), (280, 2), (340, 2)] {
            let m = ties(households, per, 40.0).mean;
            assert!(m > 32.0 && m < 38.0, "{households}: {m}");
        }
        let t = ties(280, 2, 40.0);
        let far = |a: usize, b: usize| {
            let (p, q) = (t.homes[t.sims[a]], t.homes[t.sims[b]]);
            pmath::hypot(p[0] - q[0], p[1] - q[1])
        };
        let mut pairs = Vec::new();
        for a in (0..t.sims.len()).step_by(7) {
            for b in (a + 1..t.sims.len()).step_by(5) {
                if t.sims[a] != t.sims[b] {
                    pairs.push(far(a, b));
                }
            }
        }
        let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len() as f64;
        let tied: Vec<f64> = t
            .bonds
            .iter()
            .map(|b| far(b.a as usize, b.b as usize))
            .collect();
        assert!(mean(&tied) < mean(&pairs) * 0.8);
        let share = |p: &str| {
            t.bonds.iter().filter(|b| b.preset == p).count() as f64 / t.bonds.len() as f64
        };
        assert!(share("rivals") > 0.07 && share("rivals") < 0.13);
        assert!(share("friends") > 0.16 && share("friends") < 0.24);
        let small = ties(15, 2, 40.0).mean;
        assert!(small > 0.3 * 29.0 * 0.75 && small < 0.3 * 29.0 * 1.25);
    }

    #[test]
    fn the_town_file_holds_about_35_ties_a_neighbour_none_for_a_newly_arrived_household() {
        let w = people(&grid(96), 8.0, None);
        let file = town_file(&w.filled, w.home, w.streams.bonds);
        let sims = file["sims"].as_array().unwrap().len();
        let mut count = vec![0.0; sims];
        for r in file["relationships"].as_array().unwrap() {
            if !["friends", "rivals", "acquaintances"].contains(&r["preset"].as_str().unwrap()) {
                continue;
            }
            count[r["a"].as_f64().unwrap() as usize] += 1.0;
            count[r["b"].as_f64().unwrap() as usize] += 1.0;
        }
        let n = player().members.len();
        assert!(count[..n].iter().all(|c| *c == 0.0));
        let neighbours = &count[n..];
        let mean = neighbours.iter().sum::<f64>() / neighbours.len() as f64;
        assert!(neighbours.len() > 118);
        assert!(mean > 31.0 && mean < 39.0, "{mean}");
    }

    fn big() -> &'static (
        NeighbourhoodDraft,
        PeopleStreams,
        NeighbourhoodDraft,
        usize,
        NeighbourhoodDraft,
    ) {
        static B: std::sync::OnceLock<(
            NeighbourhoodDraft,
            PeopleStreams,
            NeighbourhoodDraft,
            usize,
            NeighbourhoodDraft,
        )> = std::sync::OnceLock::new();
        B.get_or_init(|| {
            let (c, t, p) = (content(), templates(), palettes());
            let town = grid(600);
            let streams = people_streams(21.0);
            let first = populate(c, p, t, &town, None, People::Streams(&streams));
            let home = vacant_slots(&first)[0].index as usize;
            let filled = fill_town(c, p, t, &first, home, &streams, &FillOptions::default());
            (town, streams, first, home, filled)
        })
    }

    #[test]
    fn a_full_fill_of_a_big_town_lights_every_home_but_the_kept_under_fill_cap_the_smallest_homes_in_ones_and_twos()
     {
        let (c, t, p) = (content(), templates(), palettes());
        let (town, streams, first, home, filled) = big();
        let houses = town
            .slots
            .iter()
            .filter(|s| s.kind == SlotKind::House)
            .count();
        assert_eq!(houses, 612);
        let left = vacant_slots(filled)
            .into_iter()
            .filter(|s| s.index as usize != *home)
            .count();
        assert_eq!(left as f64, keep_for_sale(houses as f64));
        let total = residents(filled, Some(*home));
        assert!(total <= FILL_CAP && total > FILL_CAP - 4.0);
        let natural: HashMap<i64, HouseholdDraft> = fill_plan(
            c,
            p,
            t,
            first,
            Some(*home),
            streams,
            &FillOptions {
                cap: Some(10_000.0),
                ..Default::default()
            },
        )
        .into_iter()
        .map(|q| (q.slot as i64, q.household))
        .collect();
        assert!(
            residents(first, None)
                + natural
                    .values()
                    .fold(0.0, |n, h| n + h.members.len() as f64)
                > FILL_CAP + 20.0
        );
        let moved = &filled.households[first.households.len()..];
        let bedrooms = |slot: f64| {
            if town.slots[slot as usize].template == "oakridge" {
                2
            } else {
                1
            }
        };
        let smaller: Vec<_> = moved
            .iter()
            .filter(|h| h.household.members.len() < natural[&(h.slot as i64)].members.len())
            .collect();
        assert!(!smaller.is_empty());
        for s in &smaller {
            for h in moved {
                if bedrooms(h.slot) < bedrooms(s.slot) {
                    assert!(h.household.members.len() <= 2);
                }
            }
        }
        assert_eq!(filled.residents_most, Some(SIM_RESIDENTS));
    }

    #[test]
    fn a_smaller_tier_is_the_full_fills_people_in_fewer_homes_under_its_own_limit() {
        let (c, t, p) = (content(), templates(), palettes());
        let mid = grid(160);
        let mid_streams = people_streams(22.0);
        let mid_first = populate(c, p, t, &mid, None, People::Streams(&mid_streams));
        let mid_home = vacant_slots(&mid_first)[0].index as usize;
        let (bt, bs, bf, bh, _) = big();
        for (town, streams, first, home, is_mid) in [
            (bt, bs, bf, *bh, false),
            (&mid, &mid_streams, &mid_first, mid_home, true),
        ] {
            let full: HashMap<i64, HouseholdDraft> =
                fill_plan(c, p, t, first, Some(home), streams, &FillOptions::default())
                    .into_iter()
                    .map(|q| (q.slot as i64, q.household))
                    .collect();
            let at = &town.slots[home];
            let mut counts = Vec::new();
            for tier in [FillTier::Half, FillTier::Near] {
                let plan = fill_plan(
                    c,
                    p,
                    t,
                    first,
                    Some(home),
                    streams,
                    &FillOptions {
                        tier,
                        ..Default::default()
                    },
                );
                let slots: HashSet<i64> = plan.iter().map(|q| q.slot as i64).collect();
                counts.push(plan.len());
                assert!(plan.len() < full.len());
                for q in &plan {
                    assert_eq!(Some(&q.household), full.get(&(q.slot as i64)));
                }
                let filled = fill_town(
                    c,
                    p,
                    t,
                    first,
                    home,
                    streams,
                    &FillOptions {
                        tier,
                        ..Default::default()
                    },
                );
                assert_eq!(filled.residents_most, Some(residents_most(tier)));
                assert!(residents(&filled, Some(home)) < residents_most(tier));
                if !is_mid {
                    continue;
                }
                let in_full: Vec<&PlotSlot> =
                    full.keys().map(|&s| &town.slots[s as usize]).collect();
                if tier == FillTier::Half {
                    for s in in_full.iter().filter(|s| s.area == Some(0.0)) {
                        assert!(slots.contains(&(s.index as i64)));
                    }
                    let village: Vec<_> = in_full.iter().filter(|s| s.area == Some(1.0)).collect();
                    assert_eq!(
                        village
                            .iter()
                            .filter(|s| slots.contains(&(s.index as i64)))
                            .count(),
                        village.len().div_ceil(2)
                    );
                } else {
                    for s in in_full
                        .iter()
                        .filter(|s| pmath::hypot(s.x - at.x, s.z - at.z) <= 250.0)
                    {
                        assert!(slots.contains(&(s.index as i64)));
                    }
                }
            }
            assert!(counts[1] < counts[0]);
        }
    }

    #[test]
    fn the_town_file_says_the_most_residents_the_town_grows_to() {
        let (c, t, p) = (content(), templates(), palettes());
        let hamlet = draft("hamlet");
        let w = people(&hamlet, 31.0, None);
        assert_eq!(
            town_file(&w.filled, w.home, w.streams.bonds)["residentsMost"].as_f64(),
            Some(SIM_RESIDENTS)
        );
        let near = fill_town(
            c,
            p,
            t,
            &w.first,
            w.home,
            &w.streams,
            &FillOptions {
                tier: FillTier::Near,
                ..Default::default()
            },
        );
        assert_eq!(
            town_file(&near, w.home, w.streams.bonds)["residentsMost"].as_f64(),
            Some(residents_most(FillTier::Near))
        );
        let unfilled = town_file(&w.first, w.home, w.streams.bonds);
        assert_eq!(
            unfilled["residentsMost"].as_f64(),
            Some(default_residents_most(
                unfilled["sims"].as_array().unwrap().len() as f64
            ))
        );
        assert_eq!(default_residents_most(120.0), 240.0);
        assert_eq!(
            default_residents_most(400.0),
            400.0 + SIM_RESIDENTS - FILL_CAP
        );
        assert_eq!(default_residents_most(760.0), SIM_RESIDENTS);
        assert!(
            [Some("low"), Some("medium"), Some("high"), None]
                .into_iter()
                .all(|q| tier_for(q) == FillTier::Full)
        );
    }

    #[test]
    fn step_3_offers_all_of_ten_or_fewer_else_six_in_ten_between_10_and_30_all_different() {
        let streams = people_streams(4.0);
        let w = people(&grid(96), 4.0, None);
        let take = |n: usize| NeighbourhoodDraft {
            households: w.first.households[..n].to_vec(),
            ..w.first.clone()
        };
        let offer = |town: &NeighbourhoodDraft, most: Option<f64>| {
            let mut o = streams.offer();
            offered(town, &mut || o.next(), most)
        };
        let mut seven = offer(&take(7), None);
        seven.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let mut slots: Vec<f64> = take(7).households.iter().map(|h| h.slot).collect();
        slots.sort_by(|a, b| a.partial_cmp(b).unwrap());
        assert_eq!(seven, slots);
        assert_eq!(offer(&take(10), None).len(), 10);
        assert_eq!(offer(&take(14), None).len(), 10);
        assert_eq!(offer(&take(30), None).len(), 18);
        assert!(w.first.households.len() > 50);
        let all = offer(&w.first, None);
        assert_eq!(all.len(), 30);
        assert_eq!(
            all.iter().map(|s| *s as i64).collect::<HashSet<_>>().len(),
            30
        );
        assert_eq!(offer(&w.first, Some(12.0)).len(), 12);
        let sizes: HashSet<usize> = all[..4]
            .iter()
            .map(|s| {
                w.first
                    .households
                    .iter()
                    .find(|h| h.slot == *s)
                    .unwrap()
                    .household
                    .members
                    .len()
            })
            .collect();
        assert!(sizes.len() > 1);
    }

    // ---- householdOffer.test.ts, moveIn.test.ts and homes.test.ts: what of them is the people's (the screens' own
    // helpers, `ui/newGame.ts` and `ui/homes.ts`, are G-13's: `moveInRequest`, `townOnMoveIn` (`fill_town` with the
    // player's name avoided), `householdsAhead` (`fill_plan` with no home chosen), `offerPage`, `homeRows`, `homeOnLot`) ----

    type Key = (i64, Option<i64>);
    fn key(slot: f64, flat: Option<f64>) -> Key {
        (slot as i64, flat.map(|f| f as i64))
    }
    /// The homes for sale (`homesForSale`): every home but those lived in, and but `but`.
    fn for_sale(town: &NeighbourhoodDraft, but: Option<Key>) -> Vec<Home> {
        let lived: HashSet<Key> = town
            .households
            .iter()
            .map(|h| key(h.slot, h.flat))
            .collect();
        homes_of(content(), templates(), town)
            .into_iter()
            .filter(|h| {
                !lived.contains(&key(h.slot as f64, h.flat))
                    && Some(key(h.slot as f64, h.flat)) != but
            })
            .collect()
    }

    #[test]
    fn the_neighbours_slider_ends_where_the_first_wave_stops() {
        let (c, t, p) = (content(), templates(), palettes());
        let world = draft("village");
        let homes = homes_of(c, t, &world).len() as f64;
        let most = households_at_most(homes);
        assert_eq!(most, homes - 6f64.max((homes / 4.0).ceil()));
        let streams = people_streams(5150.0);
        assert!(
            populate(c, p, t, &world, Some(most + 5.0), People::Streams(&streams))
                .households
                .len() as f64
                <= most
        );
        assert_eq!(households_at_most(4.0), 0.0);
        assert_eq!(households_at_most(0.0), 0.0);
        // (Step 3's households: the same seed the same, from 10 to 30 offered; another seed others.)
        let a = populate(c, p, t, &world, None, People::Streams(&streams));
        assert_eq!(
            populate(c, p, t, &world, None, People::Streams(&streams)).households,
            a.households
        );
        let mut o = streams.offer();
        let offer = offered(&a, &mut || o.next(), None);
        assert!((10..=30).contains(&offer.len()));
        assert!(a.households.len() > 30);
        let other = people_streams(77.0);
        assert_ne!(
            populate(c, p, t, &world, None, People::Streams(&other)).households,
            a.households
        );
    }

    #[test]
    fn move_in_fills_every_home_but_the_few_kept_for_sale_the_same_people_twice() {
        let (c, t, p) = (content(), templates(), palettes());
        let hamlet = draft("hamlet");
        let streams = people_streams(2026.0);
        let town = populate(c, p, t, &hamlet, None, People::Streams(&streams));
        let homes = homes_of(c, t, &hamlet).len() as f64;
        let me = player();
        let fill = |town: &NeighbourhoodDraft, slot: usize, flat: Option<f64>, seed: f64| {
            fill_town(
                c,
                p,
                t,
                town,
                slot,
                &people_streams(seed),
                &FillOptions {
                    avoid: vec![me.name.clone()],
                    flat,
                    ..Default::default()
                },
            )
        };
        // Into a house's lot.
        let house = for_sale(&town, None)
            .into_iter()
            .find(|h| h.flat.is_none())
            .unwrap()
            .slot;
        let filled = fill(&town, house, None, 2026.0);
        assert_eq!(
            for_sale(&filled, Some(key(house as f64, None))).len() as f64,
            keep_for_sale(homes)
        );
        assert_eq!(
            filled.households[..town.households.len()],
            town.households[..]
        );
        assert!(
            filled.households[town.households.len()..]
                .iter()
                .all(|h| h.household.name != me.name)
        );
        assert_eq!(
            fill(&town, house, None, 2026.0).households,
            filled.households
        );
        assert_ne!(
            fill(&town, house, None, 2027.0).households,
            filled.households
        );
        // Into a flat: nobody else moves into it, and it is no shell.
        let flat = for_sale(&town, None)
            .into_iter()
            .find(|h| h.flat.is_some())
            .unwrap();
        let mine = key(flat.slot as f64, flat.flat);
        let filled = fill(&town, flat.slot, flat.flat, 2026.0);
        assert!(
            !filled
                .households
                .iter()
                .any(|h| key(h.slot, h.flat) == mine)
        );
        assert_eq!(
            for_sale(&filled, Some(mine)).len() as f64,
            keep_for_sale(homes)
        );
        assert!(
            !filled
                .shells
                .iter()
                .flatten()
                .any(|s| key(s.slot, s.flat) == mine)
        );
        // One of the town's households moving: its old home filled with the rest, no newcomer taking its name.
        let own = town.households.iter().find(|h| h.flat.is_none()).unwrap();
        let moved = NeighbourhoodDraft {
            households: town
                .households
                .iter()
                .filter(|h| key(h.slot, h.flat) != key(own.slot, None))
                .cloned()
                .collect(),
            ..town.clone()
        };
        let filled = fill_town(
            c,
            p,
            t,
            &moved,
            house,
            &streams,
            &FillOptions {
                avoid: vec![own.household.name.clone()],
                ..Default::default()
            },
        );
        assert!(
            !filled
                .households
                .iter()
                .any(|h| h.household == own.household)
        );
        assert!(
            filled
                .households
                .iter()
                .all(|h| h.household.name != own.household.name)
        );
        // A household taking over its own home: the town filled round it too.
        let stayed = fill_town(
            c,
            p,
            t,
            &town,
            own.slot as usize,
            &streams,
            &FillOptions {
                avoid: vec![own.household.name.clone()],
                ..Default::default()
            },
        );
        assert_eq!(for_sale(&stayed, None).len() as f64, keep_for_sale(homes));
    }

    #[test]
    fn a_big_town_is_filled_up_to_the_cap_and_no_further_every_home_but_the_kept_lived_in() {
        let (c, t, p) = (content(), templates(), palettes());
        let big = grid_town(480, 10);
        let streams = people_streams(2026.0);
        let town = populate(c, p, t, &big, None, People::Streams(&streams));
        let home = for_sale(&town, None)
            .into_iter()
            .find(|h| big.slots[h.slot].area.unwrap_or(0.0) == 0.0)
            .unwrap()
            .slot;
        let me = player();
        let opts = |tier| FillOptions {
            tier,
            avoid: vec![me.name.clone()],
            ..Default::default()
        };
        let filled = fill_town(c, p, t, &town, home, &streams, &opts(FillTier::Full));
        let total = residents(&filled, None);
        assert!(total <= FILL_CAP && total > FILL_CAP - 4.0);
        assert_eq!(
            for_sale(&filled, Some(key(home as f64, None))).len() as f64,
            keep_for_sale(homes_of(c, t, &big).len() as f64)
        );
        let names: HashSet<&String> = filled
            .households
            .iter()
            .map(|h| &h.household.name)
            .collect();
        assert_eq!(names.len(), filled.households.len());
        assert!(
            filled
                .households
                .iter()
                .any(|h| filled.slots[h.slot as usize].area == Some(1.0))
        );
        assert!(
            fill_town(c, p, t, &town, home, &streams, &opts(FillTier::Near))
                .households
                .len()
                < filled.households.len()
        );
    }

    #[test]
    fn the_houses_furnished_ahead_in_step_4_are_for_the_households_move_in_moves_into_them() {
        let (c, t, p) = (content(), templates(), palettes());
        let streams = people_streams(2026.0);
        let town = populate(
            c,
            p,
            t,
            &grid_town(180, 10),
            None,
            People::Streams(&streams),
        );
        let me = player();
        let opts = FillOptions {
            avoid: vec![me.name.clone()],
            ..Default::default()
        };
        let ahead: HashMap<Key, HouseholdDraft> = town
            .households
            .iter()
            .cloned()
            .chain(fill_plan(c, p, t, &town, None, &streams, &opts))
            .map(|h| (key(h.slot, h.flat), h.household))
            .collect();
        let home = for_sale(&town, None)
            .into_iter()
            .find(|h| town.slots[h.slot].area.unwrap_or(0.0) == 0.0)
            .unwrap()
            .slot;
        let filled = fill_town(c, p, t, &town, home, &streams, &opts);
        let same = filled
            .households
            .iter()
            .filter(|h| {
                ahead
                    .get(&key(h.slot, h.flat))
                    .is_some_and(|a| residents_of(c, a) == residents_of(c, &h.household))
            })
            .count();
        assert!(same as f64 > filled.households.len() as f64 * 0.95);
    }

    #[test]
    fn the_game_starts_with_the_household_at_home_in_its_flat() {
        let (c, t, p) = (content(), templates(), palettes());
        let hamlet = draft("hamlet");
        let streams = people_streams(2026.0);
        let town = populate(c, p, t, &hamlet, None, People::Streams(&streams));
        let me = player();
        let check = |file: &Value, name: &str, of: usize, members: usize| {
            let households = file["households"].as_array().unwrap();
            let mine = households.iter().position(|h| h["player"] == true).unwrap();
            assert_eq!(households[mine]["name"], name.trim());
            let plot = &file["plots"][households[mine]["plot"].as_f64().unwrap() as usize];
            assert_eq!(
                (plot["kind"].as_str(), plot["of"].as_f64()),
                (Some("flat"), Some(of as f64))
            );
            let sims: Vec<&Value> = file["sims"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|s| s["household"].as_f64() == Some(mine as f64))
                .collect();
            assert_eq!(sims.len(), members);
            let lift = plot["storey"].as_f64().unwrap_or(0.0) * file["depth"].as_f64().unwrap();
            let v = |k: &str| plot[k].as_f64().unwrap();
            for s in sims {
                let (x, z) = (s["x"].as_f64().unwrap(), s["z"].as_f64().unwrap() - lift);
                assert!(x >= v("x") && x <= v("x") + v("w") && z >= v("z") && z <= v("z") + v("d"));
            }
        };
        let flat = for_sale(&town, None)
            .into_iter()
            .find(|h| h.flat.is_some())
            .unwrap();
        let filled = fill_town(
            c,
            p,
            t,
            &town,
            flat.slot,
            &streams,
            &FillOptions {
                avoid: vec![me.name.clone()],
                flat: flat.flat,
                ..Default::default()
            },
        );
        let mut r = mulberry32(3.0);
        let opts = AssembleOptions {
            flat: flat.flat,
            ..Default::default()
        };
        let file: Value = serde_json::from_str(
            &assemble_town(c, t, &filled, &me, flat.slot, &opts, &mut || r.next()).unwrap(),
        )
        .unwrap();
        check(&file, &me.name, flat.slot, me.members.len());
        // One of the town's households taking over its flat.
        let own = town.households.iter().find(|h| h.flat.is_some()).unwrap();
        let filled = fill_town(
            c,
            p,
            t,
            &town,
            own.slot as usize,
            &streams,
            &FillOptions {
                avoid: vec![own.household.name.clone()],
                flat: own.flat,
                ..Default::default()
            },
        );
        let mut r = mulberry32(3.0);
        let opts = AssembleOptions {
            existing: true,
            flat: own.flat,
            ..Default::default()
        };
        let file: Value = serde_json::from_str(
            &assemble_town(
                c,
                t,
                &filled,
                &own.household,
                own.slot as usize,
                &opts,
                &mut || r.next(),
            )
            .unwrap(),
        )
        .unwrap();
        check(
            &file,
            &own.household.name,
            own.slot as usize,
            own.household.members.len(),
        );
    }

    #[test]
    fn the_homes_are_the_houses_and_every_flat_each_on_its_storey_at_its_price() {
        let (c, t) = (content(), templates());
        let hamlet = draft("hamlet");
        let all = homes_of(c, t, &hamlet);
        let flats: Vec<&Home> = all.iter().filter(|h| h.flat.is_some()).collect();
        assert!(!flats.is_empty());
        assert!(
            all.iter()
                .filter(|h| h.flat.is_none())
                .all(|h| hamlet.slots[h.slot].kind == SlotKind::House)
        );
        assert_eq!(
            all.iter()
                .map(|h| key(h.slot as f64, h.flat))
                .collect::<HashSet<_>>()
                .len(),
            all.len()
        );
        for f in &flats {
            let lot = &hamlet.slots[f.slot];
            let k = f.flat.unwrap() as usize;
            let b = flats_template(t, flats_id_of(lot), &[]).unwrap();
            assert!(lot.kind == SlotKind::Flats || lot.kind == SlotKind::Shop);
            assert_eq!(
                crate::flats::flat_name(&lot.name, k),
                format!("Flat {}, {}", k + 1, lot.name)
            );
            assert!(b.units[k].storey >= 0.0);
            if lot.kind == SlotKind::Shop {
                assert!(b.units[k].storey >= 1.0);
            }
            assert_eq!(f.bedrooms, b.units[k].bedrooms);
            assert_eq!(f.price, flat_price(c, t, flats_id_of(lot), k));
            assert!(f.price > 0.0);
        }
        // A flat lived in is not for sale, its building's others are.
        let streams = people_streams(2026.0);
        let town = populate(c, palettes(), t, &hamlet, None, People::Streams(&streams));
        assert_eq!(
            for_sale(&town, None).len() + town.households.len(),
            all.len()
        );
    }

    // not ported: seededPeople "the worker's town file is the page's" and "the furnish job furnishes ..." run
    // `townJobs.ts` `runTownJob` (the town job worker, A-04/G-09); the town files they compare are held to the TS here.
}
