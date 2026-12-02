//! The new game's five steps (Land, Streets & zones, Build, Household, Home) as the app keeps them (`ui/newGame.ts`): the
//! world's code as the player has chosen it so far, the keys that tell a later step whether what it made still stands, and
//! step 1's figures for the land. Pure, so the flow's rules can be tested without a page.
//!
//! A step's draft carries the key of what it was made from. Step 1's land is keyed by its place, size, hills, woods and
//! seed, and by a fingerprint of the land as the player shaped it. Step 2's layout (`town_key`) adds the town, the
//! villages, the town's seed and where the player moved it. Step 3's built town (`build_key`) adds the layout as the
//! player left it and the build's own seed; step 4's people add the people's seed (`people_key`). A step whose key no
//! longer matches is made again from the step before it.

use std::collections::BTreeSet;
use std::sync::Arc;

use client_base::content_index::Content;
use client_base::household_types::HouseholdDraft;
use client_base::js;
use client_base::noise::hash;
use client_base::protocol_town::{
    Hills, LandSize, Rle, RoadPlan, TownSize, Villages, Woods, WorldOptions,
};
use client_base::protocol_ui::Lifespan;
use client_base::protocol_world::GameKind;
use client_worldgen::household::Palettes;
use client_worldgen::land::{COVER, Land, NONE, land_hash};
use client_worldgen::people::{
    FillOptions, FillTier, PeopleStreams, fill_plan, fill_town, offered, people_streams,
};
use client_worldgen::roads::Pt;
use client_worldgen::town::{EMPTY_LOT, with_lot};
use client_worldgen::town_types::{DraftHousehold, NeighbourhoodDraft, Templates};
use client_worldgen::uses::layout_hash;
use client_worldgen::world::{defaults_of, land_size, legacy_kind, place_of, size_for, town_fits};
use client_worldgen::world_code::{ReadCode, WorldCode, WorldKind, read_code};
use client_worldgen::world_options::PartialWorldOptions;

use crate::homes::{HomeRef, home_key, same_home};

/// A step's id, name and its button on to the next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Step {
    pub id: &'static str,
    pub label: &'static str,
    pub next: Option<&'static str>,
}

/// The new game's five steps, in order, as the screens name them: each one's screen, its name, and its button on to the
/// next (the household and home steps word theirs as the choice made has it).
pub const STEPS: [Step; 5] = [
    Step {
        id: "land",
        label: "Land",
        next: Some("Lay out the streets →"),
    },
    Step {
        id: "streets",
        label: "Streets & zones",
        next: Some("Build the town →"),
    },
    Step {
        id: "town",
        label: "Build",
        next: Some("Choose a household →"),
    },
    Step {
        id: "household",
        label: "Household",
        next: None,
    },
    Step {
        id: "home",
        label: "Home",
        next: None,
    },
];

/// Step `n`'s eyebrow (from 1): "Step 2 of 5 · Streets & zones".
pub fn step_label(n: usize) -> String {
    format!(
        "Step {n} of {} · {}",
        STEPS.len(),
        n.checked_sub(1)
            .and_then(|i| STEPS.get(i))
            .map_or("", |s| s.label)
    )
}

/// A world's code with every choice made: the town and the villages too (the place's own until step 2 changes them).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Chosen {
    pub kind: WorldKind,
    pub size: LandSize,
    pub hills: Hills,
    pub woods: Woods,
    /// The land's seed.
    pub seed: f64,
    pub town: TownSize,
    pub villages: Villages,
    /// The town's own seed, if not the land's.
    pub town_seed: Option<f64>,
    /// The people's own seed, if not drawn from the town's.
    pub people_seed: Option<f64>,
}

impl Chosen {
    /// The code this is.
    pub fn code(&self) -> WorldCode {
        WorldCode {
            kind: self.kind,
            size: self.size,
            hills: self.hills,
            woods: self.woods,
            seed: self.seed,
            town: Some(self.town),
            villages: Some(self.villages),
            town_seed: self.town_seed,
            people_seed: self.people_seed,
        }
    }
}

/// Step 1's Size choices, smallest first, each with how wide its land is.
pub fn size_choices() -> [(LandSize, &'static str, f64); 3] {
    [
        (LandSize::Small, "Small", land_size(LandSize::Small)),
        (LandSize::Medium, "Medium", land_size(LandSize::Medium)),
        (LandSize::Large, "Large", land_size(LandSize::Large)),
    ]
}

/// The town sizes and the villages' counts, smallest first.
const TOWNS: [TownSize; 4] = [
    TownSize::Hamlet,
    TownSize::Village,
    TownSize::Town,
    TownSize::City,
];
const VILLAGES: [Villages; 3] = [Villages::None, Villages::Few, Villages::Many];

fn at<T: PartialEq + Copy>(list: &[T], v: T) -> usize {
    list.iter().position(|x| *x == v).expect("in the list")
}

/// A new world's code: place `kind` from `seed`, with the place's own options where `options` doesn't give one, and the
/// land as big as its town and villages want unless it says.
pub fn start_code(kind: WorldKind, seed: f64, options: &PartialWorldOptions) -> Chosen {
    let d = defaults_of(kind);
    let town = options.town.unwrap_or(d.town);
    let villages = options.villages.unwrap_or(d.villages);
    fitted(Chosen {
        kind,
        size: options
            .size
            .or(d.size)
            .unwrap_or_else(|| size_for(town, villages)),
        hills: options.hills.unwrap_or(d.hills),
        woods: options.woods.unwrap_or(d.woods),
        seed,
        town,
        villages,
        town_seed: None,
        people_seed: None,
    })
}

/// `code` with a town and villages that fit its land (`town_fits`): as they are if they fit, else fewer villages first,
/// then a smaller town, so the nearest choice to the player's is kept.
pub fn fitted(code: Chosen) -> Chosen {
    if town_fits(code.size, code.town, code.villages) {
        return code;
    }
    let town_at = at(&TOWNS, code.town) as i64;
    let mut t = town_at;
    while t >= 0 {
        let mut v = if t == town_at {
            at(&VILLAGES, code.villages) as i64
        } else {
            VILLAGES.len() as i64 - 1
        };
        while v >= 0 {
            if town_fits(code.size, TOWNS[t as usize], VILLAGES[v as usize]) {
                return Chosen {
                    town: TOWNS[t as usize],
                    villages: VILLAGES[v as usize],
                    ..code
                };
            }
            v -= 1;
        }
        t -= 1;
    }
    Chosen {
        town: TownSize::Hamlet,
        villages: Villages::None,
        ..code
    }
}

/// `code` on another land seed: the town's and the people's own seeds, made for the old land, go with it.
pub fn with_seed(code: Chosen, seed: f64) -> Chosen {
    Chosen {
        seed,
        town_seed: None,
        people_seed: None,
        ..code
    }
}

/// The code a player typed or pasted (`read_code`), over the one they have: a whole code is taken as it is (the place's own
/// town and villages where it names none); a bare number is a new land seed for the place and options as they are. None:
/// not a code.
pub fn code_from(text: &str, current: Chosen) -> Option<Chosen> {
    match read_code(text)? {
        ReadCode::Seed(seed) => Some(with_seed(current, seed)),
        ReadCode::Code(c) => {
            let place = defaults_of(c.kind);
            Some(fitted(Chosen {
                kind: c.kind,
                size: c.size,
                hills: c.hills,
                woods: c.woods,
                seed: c.seed,
                town: c.town.unwrap_or(place.town),
                villages: c.villages.unwrap_or(place.villages),
                town_seed: c.town_seed,
                people_seed: c.people_seed,
            }))
        }
    }
}

/// The code step 1 opens with: `?code=` if the page's URL has one (a bare number: the seed), over `?world=` and
/// `?options=` (the timing tools' worlds; a kind from before places is its place at its size), else the countryside's own
/// from `seed`.
pub fn first_code(
    code_text: Option<&str>,
    world: Option<(&str, PartialWorldOptions)>,
    seed: f64,
) -> Chosen {
    let legacy = world
        .as_ref()
        .and_then(|(k, _)| legacy_kind(k))
        .and_then(|(_, t)| t);
    let kind = place_of(world.as_ref().map_or("country", |(k, _)| k));
    let mut options = world.map(|(_, o)| o).unwrap_or_default();
    if options.town.is_none() {
        options.town = legacy;
    }
    let asked = start_code(kind, seed, &options);
    code_text.and_then(|t| code_from(t, asked)).unwrap_or(asked)
}

/// The options the land and town jobs are given for `code`.
pub fn options_of(code: &Chosen) -> WorldOptions {
    WorldOptions {
        size: Some(code.size),
        hills: code.hills,
        woods: code.woods,
        town: code.town,
        villages: code.villages,
    }
}

/// A name as the TS writes an enum's value.
fn word<T: serde::Serialize>(v: T) -> String {
    serde_json::to_value(v)
        .ok()
        .and_then(|v| v.as_str().map(String::from))
        .unwrap_or_default()
}

/// Step 1's land's key: its place, size, hills, woods and seed, and the land as shaped (none: as generated).
pub fn land_key(code: &WorldCode, shaped: Option<&Land>) -> String {
    format!(
        "{}:{}:{}:{}:{}:{}",
        word(code.kind),
        word(code.size),
        word(code.hills),
        word(code.woods),
        js::to_uint32(code.seed),
        match shaped {
            Some(l) if l.edited => land_hash(Some(l)),
            _ => String::new(),
        }
    )
}

/// Step 2's layout's key (what its proposal is made from): the land's (`land_key`), its town and villages, its own seed,
/// and where the player moved it (none: where the land has it).
pub fn town_key(land: &str, code: &Chosen, site: Option<Pt>) -> String {
    format!(
        "{land}|{}:{}:{}:{}",
        word(code.town),
        word(code.villages),
        code.town_seed.map(js::number_to_string).unwrap_or_default(),
        site.map(|[x, z]| format!(
            "{},{}",
            js::number_to_string(js::round(x)),
            js::number_to_string(js::round(z))
        ))
        .unwrap_or_default()
    )
}

/// The built town's key: the layout's (`layout_key`, what its proposal was made from: the town's key), the layout as the
/// player left it (`layout_hash` of its plan) and the build's own seed ("Build again" rolls another).
pub fn build_key(layout_key: &str, layout_hash: &str, build_seed: f64) -> String {
    format!("{layout_key}|{layout_hash}:{}", js::to_uint32(build_seed))
}

/// What the app keeps of step 2's layout that the rules below read.
pub struct LayoutLike<'a> {
    pub key: &'a str,
    /// The proposal's plan.
    pub proposal_plan: &'a NeighbourhoodDraft,
    pub plan: Option<&'a NeighbourhoodDraft>,
    /// The edit history's draft as it stands.
    pub history_draft: Option<&'a NeighbourhoodDraft>,
}

/// The layout as the player left it (what Build makes the town from): the edits' plan, else the proposal's.
pub fn layout_plan<'a>(layout: &LayoutLike<'a>) -> &'a NeighbourhoodDraft {
    layout
        .history_draft
        .or(layout.plan)
        .unwrap_or(layout.proposal_plan)
}

/// Step 3's key for `layout` built with `build_seed` (`build_key`).
pub fn world_key_of(layout: &LayoutLike, build_seed: f64) -> String {
    build_key(layout.key, &layout_hash(layout_plan(layout)), build_seed)
}

/// What a change asks of the steps after it, as the flow has it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    Land,
    Propose,
    Layout,
    Build,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step3 {
    Layout,
    Town,
    People,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    Layout,
    Town,
}

/// What `what_goes` finds: the steps to make again, and what to ask about first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Goes {
    pub remake: Vec<Step3>,
    pub ask: Vec<Ask>,
}

/// What a change asks of the steps after it: a change to the land, the town, the villages, the town's seed or its site
/// proposes the layout again; a change to the layout or the build's seed builds the town again; a change to the built town
/// makes its households again. Each asks first when it throws away the player's own work.
pub fn what_goes(change: Change, layout_edited: bool, town_tweaked: bool) -> Goes {
    let remake = if matches!(change, Change::Land | Change::Propose) {
        vec![Step3::Layout, Step3::Town, Step3::People]
    } else {
        vec![Step3::Town, Step3::People]
    };
    let mut ask = Vec::new();
    if remake.contains(&Step3::Layout) && layout_edited {
        ask.push(Ask::Layout);
    }
    if town_tweaked {
        ask.push(Ask::Town);
    }
    Goes { remake, ask }
}

/// What `what_goes` asks about, in words for the question: "your streets and zones, and your changes to the built town".
pub fn goes_words(ask: &[Ask]) -> String {
    ask.iter()
        .map(|a| match a {
            Ask::Layout => "your streets and zones",
            Ask::Town => "your changes to the built town",
        })
        .collect::<Vec<_>>()
        .join(", and ")
}

/// The player's changes to a town, in words for a question: "your change", "your 3 changes" ("your changes" when not
/// counted).
pub fn changes_word(n: usize) -> String {
    match n {
        1 => "your change".into(),
        n if n > 1 => format!("your {n} changes"),
        _ => "your changes".into(),
    }
}

/// A road as `added_streets` tells roads apart: its kind, width and line (its name and area left out, which Build gives
/// again).
fn road_sig(r: &RoadPlan) -> String {
    format!(
        "{}|{}|{}",
        r.kind.map_or("street".to_string(), word),
        js::number_to_string(r.width),
        r.points
            .iter()
            .map(|[x, z]| format!("{},{}", js::to_fixed(*x, 1), js::to_fixed(*z, 1)))
            .collect::<Vec<_>>()
            .join(";")
    )
}

/// Step 3's streets put into the layout too, so they don't make the town be built again: the roads `after` (the built
/// town's plan after an edit) has that `before` hadn't, added to `layout`'s roads (each once), and those `before` had that
/// `after` hasn't (a road split or bent by the new one's junction, a street undone or removed) taken out where the layout
/// has them. A road renamed is renamed where the layout has it (else a street drawn later could take its old name, which
/// the layout still gave it: "Two roads called …" in step 2, U-07G). The layout itself when that changes none of its roads.
pub fn added_streets(
    layout: &NeighbourhoodDraft,
    before: &NeighbourhoodDraft,
    after: &NeighbourhoodDraft,
) -> NeighbourhoodDraft {
    if before.roads == after.roads {
        return layout.clone();
    }
    let was: BTreeSet<String> = before.roads.iter().map(road_sig).collect();
    let now: BTreeSet<String> = after.roads.iter().map(road_sig).collect();
    let fresh: Vec<&RoadPlan> = after
        .roads
        .iter()
        .filter(|r| !was.contains(&road_sig(r)))
        .collect();
    let gone: Vec<&RoadPlan> = before
        .roads
        .iter()
        .filter(|r| !now.contains(&road_sig(r)))
        .collect();
    let had: BTreeSet<String> = layout.roads.iter().map(road_sig).collect();
    // (A piece of a road split by the new one's junction goes in only where the layout had that road, in its place.)
    let in_layout: Vec<&RoadPlan> = gone
        .iter()
        .copied()
        .filter(|g| had.contains(&road_sig(g)))
        .collect();
    let named: std::collections::BTreeMap<String, &Option<String>> = before
        .roads
        .iter()
        .map(|r| (road_sig(r), &r.name))
        .collect();
    let renamed: std::collections::BTreeMap<String, Option<String>> = after
        .roads
        .iter()
        .map(|r| (road_sig(r), r))
        .filter(|(sig, r)| named.get(sig).is_some_and(|n| **n != r.name))
        .map(|(sig, r)| (sig, r.name.clone()))
        .collect();
    // (Nothing the layout has went or was renamed, and nothing drawn: the layout as it was.)
    if fresh.is_empty()
        && in_layout.is_empty()
        && !layout
            .roads
            .iter()
            .any(|r| renamed.contains_key(&road_sig(r)))
    {
        return layout.clone();
    }
    let piece_of = |r: &RoadPlan| {
        gone.iter()
            .find(|g| r.points.iter().all(|p| on_line(*p, &g.points)))
            .copied()
    };
    let added: Vec<RoadPlan> = fresh
        .iter()
        .filter(|r| {
            let whole = piece_of(r);
            !had.contains(&road_sig(r))
                && whole.is_none_or(|w| in_layout.iter().any(|x| std::ptr::eq(*x, w)))
        })
        .map(|r| (*r).clone())
        .collect();
    let out: BTreeSet<String> = in_layout.iter().map(|r| road_sig(r)).collect();
    let mut roads: Vec<RoadPlan> = layout
        .roads
        .iter()
        .filter(|r| !out.contains(&road_sig(r)))
        .map(|r| match renamed.get(&road_sig(r)) {
            Some(name) => RoadPlan {
                name: name.clone(),
                ..r.clone()
            },
            None => r.clone(),
        })
        .collect();
    roads.extend(added);
    NeighbourhoodDraft {
        roads,
        ..layout.clone()
    }
}

/// Whether point `p` is on the line through `pts` (within half a metre).
fn on_line(p: Pt, pts: &[Pt]) -> bool {
    for k in 1..pts.len() {
        let (a, b) = (pts[k - 1], pts[k]);
        let (dx, dz) = (b[0] - a[0], b[1] - a[1]);
        let len2 = dx * dx + dz * dz;
        let u = if len2 != 0.0 {
            (((p[0] - a[0]) * dx + (p[1] - a[1]) * dz) / len2).clamp(0.0, 1.0)
        } else {
            0.0
        };
        if (a[0] + u * dx - p[0]).hypot(a[1] + u * dz - p[1]) <= 0.5 {
            return true;
        }
    }
    false
}

/// What the people's seed is drawn from when the code has none of its own (`people_seed_of`).
const PEOPLE_SALT: f64 = 0x9e0b1e as f64;

/// The seed `code`'s people are drawn from (`people::people_streams`): its own, once "New neighbours" rolled one or a code
/// typed in gave one; else a mix of the town's seed (the land's while the town has none of its own), so a code without one
/// still makes the same people.
pub fn people_seed_of(code: &WorldCode) -> u32 {
    if let Some(s) = code.people_seed {
        return js::to_uint32(s);
    }
    js::to_uint32(
        (hash(
            code.town_seed.unwrap_or(code.seed),
            PEOPLE_SALT,
            0x5eed as f64,
        ) * 4294967296.0)
            .floor(),
    )
}

/// Step 4's key: step 3's built town's (`build_key`) and the people's seed. The town is lived in again only when this
/// changed.
pub fn people_key(town: &str, seed: u32) -> String {
    format!("{town}|{seed}")
}

/// Households left not yet offered, under which "Show others" starts the round again (or all of them, in a smaller town).
const FRESH_LEAST: usize = 10;

/// The households step 3 offers once "Show others" has been pressed `page` times, by their homes: each offer is `offered`
/// from one stream running on, among the households not offered yet, so every press shows others; once fewer than ten are
/// left the round starts again from all of them. Page 0 is `offered(town, streams)` itself, so the same code offers the same
/// households first.
pub fn offer_page(town: &NeighbourhoodDraft, streams: &PeopleStreams, page: usize) -> Vec<HomeRef> {
    let mut m = streams.offer();
    let mut rand = move || m.next();
    // (`offered` names a household by its lot, which the households of a building's flats share: it is asked of the town
    // with a lot of its own for each household, a copy of its home's, and answers by household.)
    let all: Vec<DraftHousehold> = town
        .households
        .iter()
        .enumerate()
        .map(|(i, h)| DraftHousehold {
            slot: i as f64,
            ..h.clone()
        })
        .collect();
    let lots: Vec<_> = town
        .households
        .iter()
        .enumerate()
        .map(|(i, h)| client_worldgen::town_types::PlotSlot {
            index: i as f64,
            ..town.slots[h.slot as usize].clone()
        })
        .collect();
    let mut shown: BTreeSet<usize> = BTreeSet::new();
    let mut offer: Vec<f64> = Vec::new();
    for _ in 0..=page {
        let mut rest: Vec<DraftHousehold> = all
            .iter()
            .filter(|h| !shown.contains(&(h.slot as usize)))
            .cloned()
            .collect();
        if rest.len() < FRESH_LEAST.min(all.len()) {
            shown.clear();
            rest = all.clone();
        }
        let asked = NeighbourhoodDraft {
            slots: lots.clone(),
            households: rest,
            ..town.clone()
        };
        offer = offered(&asked, &mut rand, None);
        shown.extend(offer.iter().map(|i| *i as usize));
    }
    offer
        .iter()
        .map(|&i| {
            let h = &town.households[i as usize];
            HomeRef {
                slot: h.slot as usize,
                flat: h.flat.map(|f| f as usize),
            }
        })
        .collect()
}

/// Step 1's figures: the land's size (m), and the share of it under water and under woods (0..1).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LandStats {
    pub width: f64,
    pub depth: f64,
    pub water: f64,
    pub woods: f64,
}

/// `draft`'s land in figures: from `field` (the land as the brushes have it) when there is one, else from the draft's water
/// tiles and woods.
pub fn land_stats(draft: &NeighbourhoodDraft, field: Option<&Land>) -> LandStats {
    let (width, depth) = (draft.width, draft.depth);
    if let Some(f) = field {
        let wet = (0..f.h.len())
            .filter(|&k| f.wl[k] != NONE && f.wl[k] > f.h[k])
            .count();
        let woods = f.cover.iter().filter(|c| **c == COVER.woods).count();
        return LandStats {
            width,
            depth,
            water: wet as f64 / (f.h.len().max(1)) as f64,
            woods: woods as f64 / (f.cover.len().max(1)) as f64,
        };
    }
    let area = (width * depth).max(1.0);
    let woods: f64 = draft
        .open
        .as_ref()
        .map(|o| {
            o.zones
                .iter()
                .filter(|z| z.kind == client_base::protocol_town::ZoneKind::Woods)
                .map(|z| polygon_area(&z.poly))
                .sum()
        })
        .unwrap_or(0.0);
    LandStats {
        width,
        depth,
        water: wet_tiles(draft.open.as_ref().map(|o| &o.water)) / area,
        woods: (woods / area).min(1.0),
    }
}

/// The tiles a run-length mask (`Rle`) sets.
fn wet_tiles(rle: Option<&Rle>) -> f64 {
    let mut n = 0.0;
    if let Some(r) = rle {
        let mut k = 0;
        while k + 1 < r.len() {
            if r[k + 1] != 0.0 {
                n += r[k];
            }
            k += 2;
        }
    }
    n
}

/// A polygon's area (m², either winding).
fn polygon_area(poly: &[Pt]) -> f64 {
    let mut twice = 0.0;
    let mut j = poly.len().wrapping_sub(1);
    for i in 0..poly.len() {
        twice += (poly[j][0] + poly[i][0]) * (poly[j][1] - poly[i][1]);
        j = i;
    }
    twice.abs() / 2.0
}

/// Step 4's choice: the household, the home chosen for it, and the game's choices.
#[derive(Clone, Debug)]
pub struct MoveIn {
    /// Step 3's town with its neighbours (the first wave).
    pub town: Arc<NeighbourhoodDraft>,
    /// The home chosen: a house's lot, or flat `flat` of the building on it.
    pub home: HomeRef,
    pub household: HouseholdDraft,
    /// The home of the town's household chosen in step 3 (None: a household made in Creation).
    pub from: Option<HomeRef>,
    /// Start on an empty lot, the house there cleared away (not for a household staying in its own home, nor in a flat).
    pub empty_lot: bool,
    pub mode: GameKind,
    pub lifespan: Lifespan,
    /// `people_seed_of` the world's code (none: the newcomers are drawn from a seed of their own).
    pub people_seed: Option<u32>,
}

/// What starting a new game asks of the session (`StartRequest`'s `new`).
#[derive(Clone, Debug, PartialEq)]
pub struct NewGameRequest {
    pub town: Arc<NeighbourhoodDraft>,
    pub household: HouseholdDraft,
    pub home: HomeRef,
    /// The household is the town's own, staying in its home.
    pub existing: bool,
    pub mode: GameKind,
    pub lifespan: Lifespan,
    pub fill: bool,
    pub people_seed: Option<u32>,
}

/// The new game Move in starts. A household of the town's that stays in its home is taken over as it is (`existing`). One
/// that moves leaves its old home empty, for sale and for the fill like any other, and moves into the new one as a
/// household made in Creation does. Either way the homes still for sale are filled on the way in (`fill`,
/// `town_on_move_in`). A flat is handed over as its building's lot and its index there (`flat`); a flat is never an empty
/// lot.
pub fn move_in_request(m: &MoveIn) -> NewGameRequest {
    let common = |town: Arc<NeighbourhoodDraft>, existing: bool| NewGameRequest {
        town,
        household: m.household.clone(),
        home: m.home,
        existing,
        mode: m.mode,
        lifespan: m.lifespan,
        fill: true,
        people_seed: m.people_seed,
    };
    if same_home(m.from, Some(m.home)) {
        return common(m.town.clone(), true);
    }
    let from = m.from.map(home_key);
    let mut town = match &from {
        None => m.town.clone(),
        Some(f) => Arc::new(NeighbourhoodDraft {
            households: m
                .town
                .households
                .iter()
                .filter(|h| {
                    home_key(HomeRef {
                        slot: h.slot as usize,
                        flat: h.flat.map(|x| x as usize),
                    }) != *f
                })
                .cloned()
                .collect(),
            ..(*m.town).clone()
        }),
    };
    if m.empty_lot && m.home.flat.is_none() {
        town = Arc::new(with_lot(&town, m.home.slot, EMPTY_LOT));
    }
    common(town, false)
}

/// The town a new game starts in (the session, before its town file is put together). With `fill`, the second wave of
/// neighbours (`people::fill_town`): every home still for sale lived in but for the few cheapest kept, up to the
/// neighbours' cap, nearest the player's home first, none of them with the player's family name, at `tier` (the machine's
/// graphics preset; full by default). Drawn from the request's people seed (none: one from `random`).
pub fn town_on_move_in(
    content: &Content,
    palettes: &Palettes,
    t: &Templates,
    request: &NewGameRequest,
    random: &mut dyn FnMut() -> f64,
    tier: FillTier,
) -> Arc<NeighbourhoodDraft> {
    if !request.fill {
        return request.town.clone();
    }
    let seed = request
        .people_seed
        .unwrap_or_else(|| js::to_uint32(random() * 4294967296.0));
    let streams = people_streams(f64::from(seed));
    Arc::new(fill_town(
        content,
        palettes,
        t,
        &request.town,
        request.home.slot,
        &streams,
        &FillOptions {
            tier,
            cap: None,
            avoid: vec![request.household.name.clone()],
            flat: request.home.flat.map(|f| f as f64),
        },
    ))
}

/// The households whose houses step 4 has the town worker furnish ahead (`furnishAhead`), before the player has chosen a
/// home: the town's own (`town`: step 3's) and those Move in would move into the homes still for sale (`people::fill_plan`
/// with no home chosen), drawn as `town_on_move_in` draws them (`household`: the player's, whose family name none takes).
/// Once a home is chosen a few may come out otherwise; Move in furnishes those.
pub fn households_ahead(
    content: &Content,
    palettes: &Palettes,
    t: &Templates,
    town: &NeighbourhoodDraft,
    people_seed: u32,
    household: &HouseholdDraft,
    tier: FillTier,
) -> Vec<DraftHousehold> {
    let mut out = town.households.clone();
    out.extend(fill_plan(
        content,
        palettes,
        t,
        town,
        None,
        &people_streams(f64::from(people_seed)),
        &FillOptions {
            tier,
            cap: None,
            avoid: vec![household.name.clone()],
            flat: None,
        },
    ));
    out
}

#[cfg(test)]
mod tests {
    use super::added_streets;
    use client_worldgen::town_types::NeighbourhoodDraft;
    use serde_json::json;

    fn plan(roads: serde_json::Value) -> NeighbourhoodDraft {
        serde_json::from_value(
            json!({ "name": "Ashby", "width": 400.0, "depth": 400.0, "slots": [], "roads": roads,
            "greens": [], "households": [] }),
        )
        .expect("a plan")
    }

    fn road(x0: f64, z0: f64, x1: f64, z1: f64, name: &str) -> serde_json::Value {
        json!({ "points": [[x0, z0], [x1, z1]], "width": 10.0, "ends": ["out", "out"], "kind": "street", "name": name })
    }

    fn names(d: &NeighbourhoodDraft) -> Vec<&str> {
        d.roads
            .iter()
            .map(|r| r.name.as_deref().unwrap_or(""))
            .collect()
    }

    #[test]
    fn a_road_renamed_in_step_3_is_renamed_in_the_layout() {
        let built = plan(json!([road(0.0, 100.0, 400.0, 100.0, "High Street")]));
        let renamed = plan(json!([road(0.0, 100.0, 400.0, 100.0, "Bench Street")]));
        let layout = added_streets(&built, &built, &renamed);
        assert_eq!(names(&layout), ["Bench Street"]);
        // (A street drawn later takes the old name: one road of that name in the layout.)
        let later = plan(json!([
            road(0.0, 100.0, 400.0, 100.0, "Bench Street"),
            road(200.0, 100.0, 200.0, 300.0, "High Street")
        ]));
        assert_eq!(
            names(&added_streets(&layout, &renamed, &later)),
            ["Bench Street", "High Street"]
        );
        // (A road the layout hasn't got renamed: the layout as it was.)
        let other = plan(json!([road(0.0, 50.0, 400.0, 50.0, "Back Lane")]));
        assert_eq!(added_streets(&other, &built, &renamed), other);
    }
}
