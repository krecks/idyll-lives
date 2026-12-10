//! Going between the steps: what a choice keeps, the way on and back, Move in's request.

use super::*;

impl NewGame {
    /// An option of the land's (size, hills, woods) or the town's (town, villages): its world made again once the
    /// options have stood a moment.
    pub(super) fn choose(&mut self, key: &str, i: usize, now: f64) {
        let field = |k: &str| {
            OPTION_FIELDS
                .iter()
                .find(|f| f.key.name() == k)
                .map(|f| f.choices)
        };
        let choices = if key == "size" {
            Some(SIZE_FIELD.choices)
        } else {
            field(key)
        };
        let Some(v) = choices.and_then(|c| c.get(i)).map(|c| c.value) else {
            return;
        };
        let c = &mut self.code;
        match key {
            "size" => {
                c.size = value(v).unwrap_or(c.size);
                *c = fitted(*c);
            }
            "hills" => c.hills = value(v).unwrap_or(c.hills),
            "woods" => c.woods = value(v).unwrap_or(c.woods),
            "town" => {
                c.town = value(v).unwrap_or(c.town);
                *c = fitted(*c);
            }
            "villages" => {
                c.villages = value(v).unwrap_or(c.villages);
                *c = fitted(*c);
            }
            _ => return,
        }
        self.remake_at = Some(now + SETTLE_MS);
        self.ui.waiting = true;
    }

    /// The way on: the next step, its world made unless the one made for it is still the one (its key).
    pub(super) fn next(&mut self) {
        self.leave_step();
        match self.ui.step {
            Step::Land => {
                self.land_stage.cancel();
                self.ui.step = Step::Streets;
                let key = self
                    .taken()
                    .map(|(_, k, _)| town_key(&k, &self.code, self.site_on(&k)));
                if self.layout.as_ref().map(|l| &l.key) != key.as_ref() {
                    self.propose();
                }
            }
            Step::Streets => {
                self.ui.step = Step::Town;
                let key = self
                    .layout
                    .as_ref()
                    .map(|l| world_key_of(&l.like(), self.build_seed));
                if self.world.as_ref().map(|w| &w.1) != key.as_ref() {
                    self.build();
                } else {
                    self.stage_town();
                }
            }
            Step::Town => {
                self.ui.step = Step::Household;
                let seed = people_seed_of(&self.code.code());
                let key = self.world.as_ref().map(|(_, k)| people_key(k, seed));
                if self.lived.as_ref().map(|l| &l.1) != key.as_ref() {
                    self.populate(None);
                }
            }
            Step::Household | Step::Home => {}
        }
    }

    /// Step 2's question and "Move the town" let go (another step).
    fn leave_step(&mut self) {
        self.answer(false, 0.0);
        self.put_down();
    }

    pub(super) fn back(&mut self) {
        self.leave_step();
        self.ui.step = match self.ui.step {
            Step::Land | Step::Streets => Step::Land,
            Step::Town => Step::Streets,
            Step::Household => Step::Town,
            Step::Home => Step::Household,
        };
    }

    /// Move in's request: the household played staying in its home (`host::default_request`'s choice, with the
    /// player's game mode and lifespan).
    pub(super) fn request(&self) -> Option<NewGameRequest> {
        let Some(own) = self.play else {
            // (A household made in Creation: into the home chosen for it.)
            let (town, _) = self.lived.as_ref()?;
            return Some(move_in_request(&MoveIn {
                town: town.clone(),
                home: self.chosen?,
                household: self.own.clone()?,
                from: None,
                empty_lot: self.empty_lot,
                mode: self.mode,
                lifespan: self.lifespan,
                people_seed: Some(people_seed_of(&self.code.code())),
            }));
        };
        self.request_to(own, self.chosen.unwrap_or(own))
    }

    /// Creation opened on the household made there before (else a new one of two), named unlike the town's.
    pub(super) fn create(&mut self) {
        let (Some(data), Some((town, _))) = (&self.data, &self.lived) else {
            return;
        };
        let avoid = town
            .households
            .iter()
            .map(|h| h.household.name.clone())
            .collect();
        let (content, palettes) = (&data.0.content, &data.0.palettes);
        let c = Creation::new(
            content,
            palettes,
            self.own.clone(),
            avoid,
            true,
            &mut random,
        );
        self.creation = Some(c);
        self.ui.focus = None;
        self.stage.create = true;
        self.creator = CreatorStage::default();
        self.creator_look.clear();
        self.creator_built = false;
        // (The icons the editor shows: traits, perks, the genders', the stage's and the voice's.)
        self.icons = content
            .traits
            .iter()
            .map(|t| t.icon.clone())
            .chain(content.perks.iter().map(|p| p.icon.clone()))
            .chain(
                content
                    .genders
                    .iter()
                    .map(|g| format!("icon.gender.{}", g.id)),
            )
            .chain(["icon.ui.body", "icon.ui.face", "icon.ui.undo"].map(String::from))
            .collect();
    }
}
