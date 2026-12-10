//! Step 5's homes: the home chosen, the lots on the stage, the request made of it.

use super::*;

impl NewGame {
    /// The household made in Creation, on to step 5: the home chosen last time if it is still for sale, else the one it
    /// can afford nearest the main town's middle.
    pub(super) fn choose_own(&mut self) {
        let (Some(own), Some(data), Some((town, _))) = (&self.own, &self.data, &self.lived) else {
            return;
        };
        let (content, t) = (&data.0.content, &data.0.templates);
        let vacant: Vec<_> = home_offers(content, t, town)
            .into_iter()
            .filter(|o| !client_logic::homes::lived_in(town, o.home))
            .collect();
        let jobs: Vec<client_worldgen::wealth::Member> = own
            .members
            .iter()
            .map(|m| client_worldgen::wealth::Member {
                age: m.age,
                job: m.job.as_ref(),
            })
            .collect();
        let savings = client_worldgen::wealth::savings_of(content, &jobs);
        let creative = self.mode == GameKind::Creative;
        if !self
            .chosen
            .is_some_and(|c| vacant.iter().any(|o| o.home == c))
        {
            let (cx, cz) = match town.open.as_ref().and_then(|o| o.areas.first()) {
                Some(a) => (a.x + a.w / 2.0, a.z + a.d / 2.0),
                None => (town.width / 2.0, town.depth / 2.0),
            };
            let near = |o: &client_logic::homes::HomeOffer| {
                (if o.lot.area.unwrap_or(0.0) == 0.0 {
                    0.0
                } else {
                    1e6
                }) + (o.lot.x - cx).hypot(o.lot.z - cz)
            };
            self.chosen = vacant
                .iter()
                .filter(|o| creative || o.price <= savings)
                .min_by(|p, q| {
                    near(p)
                        .total_cmp(&near(q))
                        .then(p.price.total_cmp(&q.price))
                })
                .map(|o| o.home);
        }
        self.play = None;
        self.ui.focus = None;
        self.open_home();
    }

    /// Step 5 opened (`ChooseHome` mounted): on the whole world, the homes within their savings lit.
    pub(super) fn open_home(&mut self) {
        self.ui.step = Step::Home;
        (self.home_area, self.home_close, self.lit_all) = (None, false, false);
        self.ui.homes_open = None;
    }

    /// Step 5: the chosen house's garden made size `i` (`GARDEN_SIZES`: its lot cut again round the same
    /// house, the lots along the street moved), unless it does not fit.
    pub(super) fn garden(&mut self, i: usize) {
        let (Some(data), Some((town, key)), Some(home)) = (&self.data, &self.lived, self.chosen)
        else {
            return;
        };
        let Some(&size) = client_worldgen::housegen_types::GARDEN_SIZES.get(i) else {
            return;
        };
        let next = client_worldgen::town::with_garden(&data.0.templates, town, home.slot, size);
        if next != **town {
            self.lived = Some((Arc::new(next), key.clone()));
        }
    }

    /// The stage's lots laid otherwise than the town it was made of: in steps 4 and 5 a garden cut to another size,
    /// and in step 5 the chosen house's lot left empty to build on, or laid as the player's (their car in its drive,
    /// lived in or not). Each laid alone (`preview_world` of that lot) once.
    pub(super) fn stage_lots(&mut self) -> Vec<super::super::lot_view::overview::StageLot> {
        use client_worldgen::town::EMPTY_LOT;
        let (Some(data), Some((base, _)), Some((town, key))) =
            (&self.data, &self.world, &self.lived)
        else {
            return Vec::new();
        };
        if !matches!(self.ui.step, Step::Household | Step::Home) {
            return Vec::new();
        }
        if self.laid.0 != *key {
            self.laid = (key.clone(), Default::default());
        }
        let empty = self
            .chosen
            .filter(|h| self.ui.step == Step::Home && self.empty_lot && h.flat.is_none());
        // (Step 5's home, as `ChooseHome` shows its town with the home's slot the player's: the player's car always
        // parked in its drive, an empty house's (which the simulation's town has not) and a lived-in one's alike.)
        let player = match self.ui.step {
            Step::Home => self.chosen.or(self.play).filter(|h| h.flat.is_none()),
            _ => None,
        }
        .map(|h| h.slot);
        let mut out = Vec::new();
        for (i, s) in town.slots.iter().enumerate() {
            let template = match empty {
                Some(h) if h.slot == i => EMPTY_LOT,
                _ => s.template.as_str(),
            };
            let mine = player == Some(i);
            if !mine
                && base
                    .slots
                    .get(i)
                    .is_some_and(|b| b.template == template && b.x == s.x && b.z == s.z)
            {
                continue;
            }
            let lot = self
                .laid
                .1
                .entry((i, template.to_string(), s.x.to_bits(), s.z.to_bits(), mine))
                .or_insert_with(|| {
                    let mut alone = NeighbourhoodDraft {
                        slots: vec![PlotSlot {
                            template: template.to_string(),
                            ..s.clone()
                        }],
                        households: Vec::new(),
                        ..(**town).clone()
                    };
                    alone.households.extend(
                        town.households
                            .iter()
                            .filter(|h| h.slot as usize == i)
                            .cloned(),
                    );
                    let laid = client_worldgen::town_preview::preview_world(
                        &data.0.content,
                        &data.0.templates,
                        &alone,
                        // (The layout keys a slot by its own `index`, kept by the lot laid alone.)
                        mine.then_some(s.index as usize),
                    );
                    (i, Rc::new(laid))
                });
            out.push(lot.clone());
        }
        out
    }

    /// A sample line in the member's own voice at their age (a baby's as the child they'll be): asked of the shell.
    pub(super) fn hear_sample(&mut self) {
        let Some(c) = &self.creation else { return };
        let (Some(data), sim) = (&self.data, c.sim()) else {
            return;
        };
        let stage = client_logic::creator::voice_stage(&data.0.content, sim.age);
        let params = client_base::voices::voice_for(
            0.0,
            Some(&sim.gender),
            stage.as_deref(),
            sim.appearance.voice.as_ref(),
        );
        let name = sim.name.trim();
        let text = if name.is_empty() {
            "Hi! This is how I sound.".to_string()
        } else {
            format!("Hi, I'm {name}! This is how I sound.")
        };
        self.hear = Some((text, params));
    }

    /// Move in's request for the household of `home` staying in it.
    pub(super) fn request_for(&self, home: HomeRef) -> Option<NewGameRequest> {
        self.request_to(home, home)
    }

    /// Step 5's home chosen by its key (`HomeRow::key`; their own: they stay).
    pub(super) fn choose_home(&mut self, key: &str) {
        let (Some(data), Some((town, _))) = (&self.data, &self.lived) else {
            return;
        };
        let own = self.play;
        let homes = home_offers(&data.0.content, &data.0.templates, town);
        if let Some(h) = homes.iter().find(|h| h.key == key)
            && (Some(h.home) == own || !client_logic::homes::lived_in(town, h.home))
        {
            self.chosen = (Some(h.home) != own).then_some(h.home);
        }
    }

    /// Step 5: a click on lot `slot` of the stage chooses a home there (`home_on_lot`: the one chosen, their own, else
    /// the cheapest they can afford, else the cheapest).
    pub(super) fn click_home(&mut self, slot: usize) {
        let (Some(data), Some((town, _))) = (&self.data, &self.lived) else {
            return;
        };
        let (content, t) = (&data.0.content, &data.0.templates);
        let from = self.play;
        let household = match from {
            Some(own) => town
                .households
                .iter()
                .find(|h| h.slot as usize == own.slot && h.flat.map(|f| f as usize) == own.flat)
                .map(|h| &h.household),
            None => self.own.as_ref(),
        };
        let Some(household) = household else { return };
        let jobs: Vec<client_worldgen::wealth::Member> = household
            .members
            .iter()
            .map(|m| client_worldgen::wealth::Member {
                age: m.age,
                job: m.job.as_ref(),
            })
            .collect();
        let savings = client_worldgen::wealth::savings_of(content, &jobs);
        let creative = self.mode == GameKind::Creative;
        let choosable: Vec<_> = home_offers(content, t, town)
            .into_iter()
            .filter(|o| Some(o.home) == from || !client_logic::homes::lived_in(town, o.home))
            .collect();
        let dear = |o: &client_logic::homes::HomeOffer| {
            !creative && Some(o.home) != from && o.price > savings
        };
        let chosen = self.chosen.or(from);
        if let Some(o) = client_logic::homes::home_on_lot(&choosable, slot, chosen, from, &dear) {
            self.chosen = (Some(o.home) != from).then_some(o.home);
        }
    }

    /// Move in's request for the household of `from` moving to `home` (the same: staying in it).
    pub(super) fn request_to(&self, from: HomeRef, home: HomeRef) -> Option<NewGameRequest> {
        let (town, _) = self.lived.as_ref()?;
        let household = town
            .households
            .iter()
            .find(|h| h.slot as usize == from.slot && h.flat.map(|f| f as usize) == from.flat)?;
        Some(move_in_request(&MoveIn {
            town: town.clone(),
            home,
            household: household.household.clone(),
            from: Some(from),
            // (Staying in their own home, as it is; a flat is never an empty lot: `move_in_request`.)
            empty_lot: self.empty_lot && home != from,
            mode: self.mode,
            lifespan: self.lifespan,
            people_seed: Some(people_seed_of(&self.code.code())),
        }))
    }

    /// Step 1's land as Next takes it on (`taken`): as shaped (`apply_land`: in its town file, the water walked round,
    /// the zones) with its key, and whether the water is as generated (else the town laid on it finds its own bridges).
    pub(super) fn taken(&self) -> Option<(NeighbourhoodDraft, String, bool)> {
        let (draft, key) = self.land.as_ref()?;
        let shaping = &self.land_stage;
        let Some(e) = shaping
            .editor
            .as_ref()
            .filter(|e| e.land.edited && shaping.editor_of.as_deref() == Some(key))
        else {
            return Some((draft.clone(), key.clone(), true));
        };
        let chosen = client_worldgen::land_edit::apply_land(draft, e);
        let key = land_key(
            &self.code.code(),
            chosen
                .open
                .as_ref()
                .and_then(|o| o.land.as_ref())
                .filter(|l| l.edited),
        );
        Some((chosen, key, !e.changed().water))
    }
}
