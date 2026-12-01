//! The editor's panel in words, and what its presses do (U-07D; the scripts of today's `TownEditor.svelte`,
//! `SelectCard.svelte`, `StreetCard.svelte`, `LotCard.svelte`, `VillageCard.svelte`, `ZoneCard.svelte`): `panel` says what
//! `client_ui::screens::editor` draws, `act` does what it asked on the editor. What a card keeps of its own (the reset
//! asked, "Clear what's in the way" for a road made wider, a road's build-up mode and note, the civic place pressed) is
//! `Cards`.

use client_base::protocol_town::RoadKind;
use client_base::render_types::UseKind;
use client_base::road_kinds::{is_separated, oneway_of, road_kind};
use client_ui::screens::editor::{
    Chips, EditAsk, Editor, LotCard, LotPicked, Picked as Card, Problem, Removal, RoadPicked,
    StreetCard, Tool, ToolCard, VillageCard, VillagePicked, ZoneCard,
};
use client_worldgen::edit::Edited;
use client_worldgen::edit::buildup::{
    BuildMode, BuildUpOp, area_of_road, build_up, buildings_on, clear_buildings, not_built,
    road_key,
};
use client_worldgen::edit::ground::entries_of;
use client_worldgen::edit::lots::{
    another_house, civic_swaps, lot_key, public_choices, remove_lots_edit, set_garden, swap_civic,
    swap_place,
};
use client_worldgen::edit::streets::{
    CHANGE_KINDS, Named, change_kind, motorway_name, remove_road, rename, street_width, what_goes,
};
use client_worldgen::edit::villages::{remove_village, village_goes};
use client_worldgen::flats::storeys_of_id;
use client_worldgen::housegen_types::GardenSize;
use client_worldgen::place_lots::place_of_template;
use client_worldgen::roads_basics::lengths;
use client_worldgen::roads_index::road_index;
use client_worldgen::town::{generated_id, homes_on};
use client_worldgen::town_types::{LotSize, SlotKind, slot_dims};

use super::lot_choice::{civic_chosen, civic_lacking, outdoor_choices};
use super::pick::Picked;
use super::problems::Issue;
use super::state::{EditorHost, TownEditorState};
use super::street_live::drawn_stretches;
use super::tools::{
    Along, EditStep, HomeKind, LotGroup, StreetKindChoice, ToolId, TownEditor, ZONE_SIZES,
    along_for,
};
use super::village_tool::{apply_village, move_with_tool};
use super::words::{
    count, flats_line, listed, lot_kind, made_streets_line, sentence, what_goes_line,
};

/// What the cards keep of their own.
#[derive(Clone, Debug, Default)]
pub struct Cards {
    /// "Reset the layout" pressed: asked first.
    pub resetting: bool,
    /// What is in the way of a road made wider is cleared (else it is refused).
    pub clear_way: bool,
    /// The build-up asked for a road (its key), and what the last one left out where the ground is too steep.
    pub build_chosen: Option<(String, BuildMode)>,
    pub built_note: Option<(String, String)>,
    /// The civic place last pressed on a civic lot's card.
    pub civic_pick: Option<usize>,
}

/// What a press asks of the app beyond the editor: the town's name changed, the camera to where a problem is.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    TownName(String),
}

const USE_KINDS: [UseKind; 5] = [
    UseKind::Homes,
    UseKind::Rows,
    UseKind::Shops,
    UseKind::Green,
    UseKind::Public,
];
const STREET_KINDS: [Option<RoadKind>; 6] = [
    None,
    Some(RoadKind::Street),
    Some(RoadKind::Lane),
    Some(RoadKind::Avenue),
    Some(RoadKind::Country),
    Some(RoadKind::Trail),
];
const ALONG: [Along; 4] = [Along::Homes, Along::Buildings, Along::Both, Along::None];
const BUILD: [BuildMode; 3] = [BuildMode::Homes, BuildMode::Buildings, BuildMode::Both];
const GROUPS: [LotGroup; 5] = [
    LotGroup::Home,
    LotGroup::Farm,
    LotGroup::Public,
    LotGroup::Outdoor,
    LotGroup::Civic,
];
const SIZES: [LotSize; 3] = [LotSize::Small, LotSize::Medium, LotSize::Large];
const GARDENS: [GardenSize; 4] = [
    GardenSize::Tight,
    GardenSize::Snug,
    GardenSize::Roomy,
    GardenSize::Big,
];

fn tool_name(id: ToolId) -> &'static str {
    match id {
        ToolId::Select => "select",
        ToolId::Street => "street",
        ToolId::Lot => "lot",
        ToolId::Village => "village",
        ToolId::Remove => "remove",
        ToolId::Zones => "zones",
    }
}

fn problem(i: &Issue) -> Problem {
    Problem {
        text: i.text.clone(),
        at: i.at.is_some(),
    }
}

impl<W: Clone + 'static, H: EditorHost<W>> TownEditorState<W, H> {
    /// The panel as it stands: `off` while the step's town is being made (or there is none), `town` its name.
    pub fn panel(&self, cards: &Cards, off: bool, town: &str) -> Editor {
        let off = off || !self.ready();
        let tools: Vec<Tool> = self
            .tools()
            .iter()
            .map(|t| Tool {
                id: tool_name(t.id),
                label: t.label,
                icon: t.icon,
                does: t.does,
            })
            .collect();
        let issues = self.issues();
        let mut e = Editor {
            layout: self.step() == EditStep::Layout,
            off,
            settling: self.settling(),
            tool: self
                .tool_id()
                .and_then(|id| self.tools().iter().position(|t| t.id == id)),
            tools,
            can_undo: self.can_undo(),
            can_redo: self.can_redo(),
            edits: self.edits(),
            resetting: cards.resetting,
            hint: self.hint_line().map(String::from),
            note: self
                .note
                .as_ref()
                .filter(|(_, until)| *until > self.now())
                .map(|(n, _)| n.clone()),
            refusal: self.refusal_line(),
            checked: self.checked_now(),
            blocking: issues.blocking.iter().map(problem).collect(),
            warnings: issues.warnings.iter().map(problem).collect(),
            ..Editor::default()
        };
        if off {
            return e;
        }
        e.card = match self.tool_id() {
            Some(ToolId::Street) => ToolCard::Street(self.street_card(town)),
            Some(ToolId::Lot) => ToolCard::Lot(self.lot_card(town)),
            Some(ToolId::Village) => ToolCard::Village(self.village_card()),
            Some(ToolId::Zones) => ToolCard::Zone(self.zone_card()),
            _ => ToolCard::None,
        };
        e.picked = self.picked_card(cards, town);
        e
    }

    fn street_card(&self, town: &str) -> StreetCard {
        let c = &self.choices_ref().street;
        let kind = STREET_KINDS
            .iter()
            .position(|k| match (k, c.kind) {
                (None, StreetKindChoice::Auto) => true,
                (Some(k), StreetKindChoice::Kind(c)) => *k == c,
                _ => false,
            })
            .unwrap_or(0);
        let town = if town.is_empty() { "the town" } else { town };
        let w = |k: RoadKind| street_width(k);
        let kind_hint = match kind {
            5 => "No cars and nothing along it; it does not cross the water.".to_string(),
            2 => format!(
                "A narrow lane, {} m to a street's {}: two cars meeting on it pull over to pass. In {town}, a village or out of them (given to the nearest when the town is built).",
                w(RoadKind::Lane),
                w(RoadKind::Street)
            ),
            1 => format!(
                "A street, {} m wide, in {town}, a village or out of them (given to the nearest when the town is built).",
                w(RoadKind::Street)
            ),
            3 => format!(
                "A main road, {} m wide: two lanes each way and trees down the middle. It keeps well clear of other roads.",
                w(RoadKind::Avenue)
            ),
            4 => format!(
                "A country road, {} m wide, with no sidewalks.",
                w(RoadKind::Country)
            ),
            _ => format!(
                "A street in {town} or a village, a country road outside them{}.",
                if c.shown == RoadKind::Country {
                    " (a country road here)"
                } else {
                    ""
                }
            ),
        };
        let draft = self.draft();
        let stretches = drawn_stretches(&draft.roads, &c.drawn)
            .into_iter()
            .map(|s| (s.name.clone(), s.deck, s.road))
            .collect();
        let along = (self.step() != EditStep::Layout).then(|| {
            let shown = along_for(c.along, c.shown_area);
            let line = match shown {
                Along::None => "Nothing along it; a street card's \"Build up this street\" can add it later.",
                Along::Homes => "Homes from the town's mix of lots.",
                Along::Buildings => {
                    "Shops, offices, terraces and flats as the town has them; none on a country road out of town."
                }
                _ => "Homes, and the town's other buildings in the gaps; none on a country road out of town.",
            };
            let at = ALONG.iter().position(|a| *a == shown).unwrap_or(2);
            (at, c.along != Along::Auto, line.to_string())
        });
        StreetCard {
            stretches,
            picked: match self.selected() {
                Some(Picked::Road(r)) => Some(r),
                _ => None,
            },
            kind,
            kind_hint,
            oneway: c.oneway,
            flip: c.flip,
            clear: c.clear,
            along,
        }
    }

    fn lot_card(&self, town: &str) -> LotCard {
        let c = &self.choices_ref().lot;
        let t = self.t();
        let name_of = |id: &String| {
            t.parks
                .iter()
                .find(|p| &p.id == id)
                .map_or_else(|| id.clone(), |p| p.name.clone())
        };
        let places = public_choices(&t, None);
        let outdoors = outdoor_choices(&t);
        let draft = self.draft();
        let civics = civic_lacking(&draft, c.civic_area);
        let civic_on = civic_chosen(&draft, c, c.civic_area);
        let chosen = |list: &[String], id: &str| {
            if id.is_empty() {
                (!list.is_empty()).then_some(0)
            } else {
                list.iter().position(|p| p == id)
            }
        };
        LotCard {
            group: GROUPS.iter().position(|g| *g == c.group).unwrap_or(0),
            home: usize::from(c.home == HomeKind::Flats),
            size: SIZES.iter().position(|s| *s == c.size).unwrap_or(1),
            garden: match c.garden {
                None => 0,
                Some(g) => GARDENS.iter().position(|x| *x == g).unwrap_or(2).max(1),
            },
            places: Chips {
                on: chosen(&places, &c.place),
                words: places.iter().map(name_of).collect(),
            },
            outdoors: Chips {
                on: chosen(&outdoors, &c.outdoor),
                words: outdoors.iter().map(name_of).collect(),
            },
            civics: Chips {
                on: civics.iter().position(|o| o.civic as i64 == civic_on),
                words: civics.iter().map(|o| o.label.to_string()).collect(),
            },
            civic_where: draft
                .open
                .as_ref()
                .and_then(|o| o.areas.get(c.civic_area.max(0) as usize))
                .filter(|_| c.civic_area > 0)
                .map_or_else(|| town.to_string(), |a| a.name.clone()),
        }
    }

    fn village_card(&self) -> VillageCard {
        let v = &self.choices_ref().village;
        let draft = self.draft();
        VillageCard {
            moving: v
                .moving
                .and_then(|a| draft.open.as_ref()?.areas.get(a).map(|a| a.name.clone())),
            across: v.swap,
        }
    }

    fn zone_card(&self) -> ZoneCard {
        let z = &self.choices_ref().zone;
        ZoneCard {
            kind: z
                .kind
                .and_then(|k| USE_KINDS.iter().position(|u| *u == k))
                .unwrap_or(5),
            size: ZONE_SIZES.iter().position(|s| *s == z.size).unwrap_or(1),
            beside: z.beside,
        }
    }

    /// What is picked, as its card shows it.
    fn picked_card(&self, cards: &Cards, town: &str) -> Card {
        let draft = self.draft();
        let t = self.t();
        match self.selected() {
            Some(Picked::Lot(slot)) => {
                let Some(lot) = draft.slots.get(slot) else {
                    return Card::None;
                };
                let generated = lot.template.starts_with("gen:");
                let home_like = lot.kind == SlotKind::House
                    && !matches!(lot.lot, Some(LotSize::Farm | LotSize::Terrace));
                let garden = (home_like && generated).then(|| {
                    let g = lot
                        .template
                        .split(':')
                        .nth(3)
                        .and_then(super::lot_choice::garden_named)
                        .or(lot.garden)
                        .unwrap_or(GardenSize::Roomy);
                    GARDENS.iter().position(|x| *x == g).unwrap_or(2)
                });
                let n = homes_on(lot, true) as usize;
                let flats = (lot.kind != SlotKind::House && n > 0).then(|| {
                    let id = if lot.kind == SlotKind::Flats {
                        lot.template.clone()
                    } else {
                        lot.upper.clone().unwrap_or_default()
                    };
                    let storeys = storeys_of_id(&id) as usize;
                    if lot.kind == SlotKind::Flats {
                        format!(
                            "{} on {}",
                            count(n, "flat", None),
                            count(storeys, "storey", None)
                        )
                    } else {
                        format!(
                            "{} over it, {} in all",
                            count(n, "flat", None),
                            count(storeys, "storey", None)
                        )
                    }
                });
                let swaps = if matches!(lot.kind, SlotKind::Park | SlotKind::Shop)
                    && place_of_template(&lot.template).is_none()
                {
                    public_choices(&t, Some(slot_dims(&t, lot)))
                } else {
                    Vec::new()
                };
                let name_of = |id: &String| {
                    t.parks
                        .iter()
                        .find(|p| &p.id == id)
                        .map_or_else(|| id.clone(), |p| p.name.clone())
                };
                let civics = civic_swaps(&draft, slot);
                Card::Lot(LotPicked {
                    kind: lot_kind(lot, Some(&draft)),
                    name: lot.name.clone(),
                    flats,
                    garden,
                    swaps: Chips {
                        on: swaps.iter().position(|id| *id == lot.template),
                        words: swaps.iter().map(name_of).collect(),
                    },
                    civics: Chips {
                        on: civics
                            .iter()
                            .position(|c| Some(c.civic) == cards.civic_pick),
                        words: civics.iter().map(|c| c.label.to_string()).collect(),
                    },
                    remove_tip: flats_line(lot)
                        .map(|f| format!("Removes {} and {f}", lot.name))
                        .unwrap_or_default(),
                })
            }
            Some(Picked::Road(r)) => {
                let Some(road) = draft.roads.get(r) else {
                    return Card::None;
                };
                let motorway = is_separated(road.kind);
                let kind = road.kind.unwrap_or(RoadKind::Street);
                let length = lengths(&road.points).last().copied().unwrap_or(0.0).round();
                let eyebrow = format!(
                    "{}{}{} · {length} m",
                    road_kind(kind).label,
                    if road.bridge.is_some() {
                        ", a bridge"
                    } else {
                        ""
                    },
                    if !motorway && road.oneway.is_some_and(|w| w != 0) {
                        ", one-way"
                    } else {
                        ""
                    },
                );
                let goes = what_goes(&draft, &t, r as i64);
                let removal = |button: String, line: String| match &goes {
                    Err(why) => Removal {
                        line: sentence(why),
                        refused: true,
                        button,
                    },
                    Ok(_) => Removal {
                        line,
                        refused: false,
                        button,
                    },
                };
                let name = road.name.clone().unwrap_or_default();
                if motorway {
                    let carriageways: Vec<String> = draft
                        .roads
                        .iter()
                        .filter(|r| r.kind == Some(RoadKind::Motorway))
                        .filter_map(|r| r.name.clone())
                        .collect();
                    let lines = goes.as_ref().ok().map_or_else(Vec::new, |g| {
                        let own = client_worldgen::edit::streets::Goes {
                            roads: g
                                .roads
                                .iter()
                                .copied()
                                .filter(|r| !is_separated(draft.roads[*r].kind))
                                .collect(),
                            ..g.clone()
                        };
                        what_goes_line(&draft, &own, r)
                    });
                    let line = format!(
                        "Both carriageways and the slip roads go{}; the roads it crossed lie on the land.",
                        if lines.is_empty() {
                            String::new()
                        } else {
                            format!(", and with them {}", listed(&lines))
                        }
                    );
                    let m = motorway_name(&draft.roads);
                    return Card::Road(RoadPicked {
                        eyebrow,
                        name_label: "Motorway name",
                        name: if m.is_empty() { name } else { m },
                        motorway: Some(if carriageways.is_empty() {
                            String::new()
                        } else {
                            format!("Its carriageways: {}.", listed(&carriageways))
                        }),
                        removal: removal("Remove motorway".into(), line),
                        ..RoadPicked::default()
                    });
                }
                let line = goes.as_ref().ok().map_or_else(String::new, |g| {
                    let lines = what_goes_line(&draft, g, r);
                    let made = made_streets_line(&draft, g);
                    format!(
                        "{}{}",
                        if lines.is_empty() {
                            "Nothing else goes with it.".to_string()
                        } else {
                            format!("It takes with it {}.", listed(&lines))
                        },
                        made.map(|m| format!(" {m}")).unwrap_or_default()
                    )
                });
                let button = format!("Remove {}", if name.is_empty() { "it" } else { &name });
                let key = road_key(road);
                let mode = match &cards.build_chosen {
                    Some((k, m)) if *k == key => *m,
                    _ if area_of_road(&draft, r) == 0 => BuildMode::Both,
                    _ => BuildMode::Homes,
                };
                let layout = self.step() == EditStep::Layout;
                let (built, along) = if layout {
                    (0, String::new())
                } else {
                    let built = buildings_on(&draft, &t, r).len();
                    let spots = entries_of(&draft, &t);
                    let on: Vec<_> = draft
                        .slots
                        .iter()
                        .enumerate()
                        .filter(|(i, _)| spots.get(*i).is_some_and(|s| s.road == r as i64))
                        .map(|(_, s)| s)
                        .collect();
                    let homes: usize = on.iter().map(|s| homes_on(s, true) as usize).sum();
                    let flats = on.iter().filter(|s| s.kind == SlotKind::Flats).count();
                    let places = on
                        .iter()
                        .filter(|s| {
                            matches!(s.kind, SlotKind::Shop | SlotKind::Park | SlotKind::Outdoor)
                        })
                        .count();
                    let index = road_index(&draft.roads);
                    let parks: std::collections::BTreeSet<String> = draft
                        .open
                        .as_ref()
                        .map(|o| &o.parking)
                        .into_iter()
                        .flatten()
                        .enumerate()
                        .filter(|(_, b)| {
                            index
                                .nearest(b.x, b.z, Some(12.0))
                                .is_some_and(|n| n.road == r)
                        })
                        .map(|(i, b)| {
                            b.park
                                .map_or_else(|| format!("bay {i}"), |p| format!("park {p}"))
                        })
                        .collect();
                    let mut fronting = Vec::new();
                    if homes > 0 {
                        fronting.push(count(homes, "home", None));
                    }
                    if flats > 0 {
                        fronting.push(count(
                            flats,
                            "building of flats",
                            Some("buildings of flats"),
                        ));
                    }
                    if places > 0 {
                        fronting.push(count(places, "place", None));
                    }
                    if !parks.is_empty() {
                        fronting.push(count(parks.len(), "car park", None));
                    }
                    let mut words = if fronting.is_empty() {
                        "Nothing fronts it.".to_string()
                    } else {
                        format!("Along it: {}.", listed(&fronting))
                    };
                    if built > 0 {
                        words += &format!(
                            " {built} of them the town's buildings (terraces, flats, town houses, small shops and workplaces), which Clear takes."
                        );
                    }
                    if let Some((k, note)) = &cards.built_note
                        && *k == key
                    {
                        words += &format!(" {note}");
                    }
                    (built, words)
                };
                Card::Road(RoadPicked {
                    eyebrow,
                    name_label: "Street name",
                    name,
                    motorway: None,
                    kind: (kind != RoadKind::Trail).then(|| {
                        (
                            CHANGE_KINDS.iter().position(|k| *k == kind).unwrap_or(0),
                            road.bridge.is_none(),
                        )
                    }),
                    oneway: oneway_of(road.kind, road.oneway) != 0,
                    clear: cards.clear_way,
                    removal: removal(button, line),
                    layout,
                    build_no: (!layout)
                        .then(|| not_built(&draft, r).map(|w| sentence(&w)))
                        .flatten(),
                    build_mode: BUILD.iter().position(|m| *m == mode).unwrap_or(2),
                    built,
                    along,
                })
            }
            Some(Picked::Village(a)) => {
                let Some(area) = draft.open.as_ref().and_then(|o| o.areas.get(a)) else {
                    return Card::None;
                };
                let homes: usize = draft
                    .slots
                    .iter()
                    .filter(|s| s.area == Some(a as f64))
                    .map(|s| homes_on(s, true) as usize)
                    .sum();
                let removal = match village_goes(&draft, &t, a as i64) {
                    Err(why) => Removal {
                        line: sentence(&why),
                        refused: true,
                        button: format!("Remove {}", area.name),
                    },
                    Ok(g) => {
                        let gone_homes: usize = g
                            .lots
                            .iter()
                            .filter_map(|i| draft.slots.get(*i))
                            .map(|s| homes_on(s, true) as usize)
                            .sum();
                        let others = g
                            .lots
                            .iter()
                            .filter_map(|i| draft.slots.get(*i))
                            .filter(|s| s.kind != SlotKind::House && s.kind != SlotKind::Flats)
                            .count();
                        let mut lines = vec![count(g.roads, "street", None)];
                        if g.others > 0 {
                            lines.push(count(
                                g.others,
                                "road that led to it",
                                Some("roads that led to it"),
                            ));
                        }
                        if gone_homes > 0 {
                            lines.push(count(gone_homes, "home", None));
                        }
                        if others > 0 {
                            lines.push(count(others, "other lot", None));
                        }
                        if g.parking > 0 {
                            lines.push(count(g.parking, "parking space", None));
                        }
                        Removal {
                            line: format!("It takes with it {}.", listed(&lines)),
                            refused: false,
                            button: format!("Remove {}", area.name),
                        }
                    }
                };
                Card::Village(VillagePicked {
                    eyebrow: format!("Village · {}", count(homes, "home", None)),
                    name: area.name.clone(),
                    removal,
                })
            }
            Some(Picked::Town) => Card::Town(town.to_string()),
            None => Card::None,
        }
    }

    /// What the panel asked, done. `town`: the town's name now.
    pub fn act(&mut self, cards: &mut Cards, ask: EditAsk) -> Option<Outcome> {
        if !self.ready() {
            return None;
        }
        let draft = self.draft();
        let t = self.t();
        let content = self.content();
        let apply = |ed: &mut Self, e: Edited| ed.apply(e, false);
        match ask {
            EditAsk::Take(i) => {
                let id = self.tools().get(i).map(|t| t.id);
                self.take(id);
            }
            EditAsk::Undo => self.undo(),
            EditAsk::Redo => self.redo(),
            EditAsk::Reset => cards.resetting = true,
            EditAsk::ResetAnswer(yes) => {
                cards.resetting = false;
                if yes {
                    self.reset();
                }
            }
            EditAsk::Go(blocking, k) => {
                let issues = self.issues();
                let list = if blocking {
                    &issues.blocking
                } else {
                    &issues.warnings
                };
                if let Some(i) = list.get(k).filter(|i| i.at.is_some()).cloned() {
                    self.glide(&i);
                }
            }
            EditAsk::Close => self.select(None),
            EditAsk::StreetKind(i) => {
                self.choices().street.kind = match STREET_KINDS.get(i).copied().flatten() {
                    Some(k) => StreetKindChoice::Kind(k),
                    None => StreetKindChoice::Auto,
                };
            }
            EditAsk::OneWay(on) => self.choices().street.oneway = on,
            EditAsk::Flip => {
                let s = &mut self.choices().street;
                s.flip = !s.flip;
            }
            EditAsk::Clear(on) => self.choices().street.clear = on,
            EditAsk::Along(i) => {
                self.choices().street.along = ALONG.get(i).copied().unwrap_or(Along::Auto)
            }
            EditAsk::AlongAuto => self.choices().street.along = Along::Auto,
            EditAsk::Stretch(road) => self.select(Some(Picked::Road(road))),
            EditAsk::Group(i) => {
                self.choices().lot.group = GROUPS.get(i).copied().unwrap_or(LotGroup::Home)
            }
            EditAsk::HomeKind(i) => {
                self.choices().lot.home = if i == 1 {
                    HomeKind::Flats
                } else {
                    HomeKind::House
                };
            }
            EditAsk::Size(i) => {
                self.choices().lot.size = SIZES.get(i).copied().unwrap_or(LotSize::Medium)
            }
            EditAsk::Garden(i) => {
                self.choices().lot.garden = match i {
                    0 => None,
                    k => GARDENS.get(k).copied(),
                };
            }
            EditAsk::Place(i) => {
                if let Some(id) = public_choices(&t, None).get(i) {
                    self.choices().lot.place = id.clone();
                }
            }
            EditAsk::Outdoor(i) => {
                if let Some(id) = outdoor_choices(&t).get(i) {
                    self.choices().lot.outdoor = id.clone();
                }
            }
            EditAsk::Civic(i) => {
                let area = self.choices_ref().lot.civic_area;
                if let Some(c) = civic_lacking(&draft, area).get(i) {
                    self.choices().lot.civic = c.civic as i64;
                }
            }
            EditAsk::Across(on) => self.choices().village.swap = on,
            EditAsk::StopMoving => self.choices().village.moving = None,
            EditAsk::Use(i) => self.choices().zone.kind = USE_KINDS.get(i).copied(),
            EditAsk::Brush(i) => {
                if let Some(s) = ZONE_SIZES.get(i) {
                    self.choices().zone.size = *s;
                }
            }
            EditAsk::Beside(on) => self.choices().zone.beside = on,
            EditAsk::Rename(name) => match self.selected() {
                Some(Picked::Road(r)) => {
                    apply(self, rename(&draft, Named::Road(r), &name));
                }
                Some(Picked::Village(a)) => {
                    apply(self, rename(&draft, Named::Area(a), &name));
                }
                Some(Picked::Town) => return Some(Outcome::TownName(name)),
                _ => {}
            },
            ask => self.act_on_picked(cards, ask, (&draft, &t, &content)),
        }
        None
    }

    /// What a picked thing's card asked.
    fn act_on_picked(
        &mut self,
        cards: &mut Cards,
        ask: EditAsk,
        (draft, t, content): (
            &client_worldgen::town_types::NeighbourhoodDraft,
            &client_worldgen::town_types::Templates,
            &client_base::content_index::Content,
        ),
    ) {
        match (self.selected(), ask) {
            (Some(Picked::Lot(slot)), EditAsk::Another) => {
                let Some(lot) = draft.slots.get(slot) else {
                    return;
                };
                let parts: Vec<&str> = lot.template.split(':').collect();
                let size = match parts.get(1).copied() {
                    Some("small") => LotSize::Small,
                    Some("large") => LotSize::Large,
                    _ => LotSize::Medium,
                };
                let garden = parts
                    .get(3)
                    .and_then(|g| super::lot_choice::garden_named(g))
                    .or(lot.garden)
                    .unwrap_or(GardenSize::Roomy);
                let mut why = String::new();
                for _ in 0..8 {
                    let seed = self.seed();
                    match another_house(draft, t, slot, &generated_id(size, seed, Some(garden))) {
                        Ok(m) => {
                            self.apply(Ok(m), false);
                            return;
                        }
                        Err(w) => why = w,
                    }
                }
                self.refuse(if why.is_empty() {
                    "no other house fits this lot"
                } else {
                    &why
                });
            }
            (Some(Picked::Lot(slot)), EditAsk::LotGarden(i)) => {
                if let Some(g) = GARDENS.get(i) {
                    self.apply(set_garden(draft, t, slot, *g), false);
                }
            }
            (Some(Picked::Lot(slot)), EditAsk::SwapPlace(i)) => {
                let Some(lot) = draft.slots.get(slot) else {
                    return;
                };
                if let Some(id) = public_choices(t, Some(slot_dims(t, lot))).get(i)
                    && *id != lot.template
                {
                    self.apply(swap_place(draft, t, content, slot, id), false);
                }
            }
            (Some(Picked::Lot(slot)), EditAsk::SwapCivic(i)) => {
                let Some(c) = civic_swaps(draft, slot).get(i).map(|c| c.civic) else {
                    return;
                };
                let Some(key) = draft.slots.get(slot).map(|l| lot_key(l.x, l.z)) else {
                    return;
                };
                cards.civic_pick = Some(c);
                let seed = self.seed();
                let e = swap_civic(draft, t, content, slot, c, seed);
                let after = e.as_ref().ok().map(|m| m.draft.slots.clone());
                if !self.apply(e, false) {
                    return;
                }
                // (One built on a lot of another size is a new lot, picked in its stead.)
                if let Some(slots) = after
                    && slots.get(slot).is_none_or(|s| lot_key(s.x, s.z) != key)
                {
                    self.select(Some(Picked::Lot(slots.len() - 1)));
                }
            }
            (Some(Picked::Lot(slot)), EditAsk::RemoveLot) => {
                self.apply(
                    remove_lots_edit(draft, &std::iter::once(slot).collect()),
                    false,
                );
            }
            (Some(Picked::Road(r)), EditAsk::RoadKind(i)) => {
                if let Some(k) = CHANGE_KINDS.get(i) {
                    self.apply(change_kind(draft, t, r, *k, None, cards.clear_way), false);
                }
            }
            (Some(Picked::Road(r)), EditAsk::Way(one)) => {
                let kind = draft
                    .roads
                    .get(r)
                    .and_then(|x| x.kind)
                    .unwrap_or(RoadKind::Street);
                self.apply(
                    change_kind(draft, t, r, kind, Some(i8::from(one)), cards.clear_way),
                    false,
                );
            }
            (Some(Picked::Road(r)), EditAsk::FlipRoad) => {
                let Some(road) = draft.roads.get(r) else {
                    return;
                };
                let way = if road.oneway == Some(1) { -1 } else { 1 };
                let kind = road.kind.unwrap_or(RoadKind::Street);
                self.apply(
                    change_kind(draft, t, r, kind, Some(way), cards.clear_way),
                    false,
                );
            }
            (Some(Picked::Road(_)), EditAsk::ClearWay(on)) => cards.clear_way = on,
            (Some(Picked::Road(r)), EditAsk::RemoveRoad) => {
                let motorway = draft.roads.get(r).is_some_and(|x| is_separated(x.kind));
                if self.apply(remove_road(draft, t, r as i64), false) && motorway {
                    self.select(None);
                }
            }
            (Some(Picked::Road(r)), EditAsk::BuildMode(i)) => {
                if let (Some(road), Some(m)) = (draft.roads.get(r), BUILD.get(i)) {
                    cards.build_chosen = Some((road_key(road), *m));
                }
            }
            (Some(Picked::Road(r)), EditAsk::BuildUp) => {
                let Some(road) = draft.roads.get(r) else {
                    return;
                };
                let key = road_key(road);
                let mode = match &cards.build_chosen {
                    Some((k, m)) if *k == key => *m,
                    _ if area_of_road(draft, r) == 0 => BuildMode::Both,
                    _ => BuildMode::Homes,
                };
                let seed = self.seed();
                let e = build_up(
                    draft,
                    t,
                    content,
                    BuildUpOp {
                        road: r,
                        mode,
                        seed,
                    },
                );
                let left = e.as_ref().ok().and_then(|m| m.left_out);
                if self.apply(e, false) {
                    cards.built_note = left.filter(|n| *n > 0).map(|n| {
                        let what = count(n, "building was", Some("buildings were"));
                        (
                            key,
                            format!("{what} left out where the ground is too steep."),
                        )
                    });
                }
            }
            (Some(Picked::Road(r)), EditAsk::ClearBuildings) => {
                self.apply(clear_buildings(draft, t, r), false);
            }
            (Some(Picked::Village(a)), EditAsk::MoveVillage) => move_with_tool(self, a),
            (Some(Picked::Village(a)), EditAsk::RemoveVillage)
                if apply_village(self, remove_village(draft, t, a as i64)) =>
            {
                self.select(None);
            }
            _ => {}
        }
    }
}
