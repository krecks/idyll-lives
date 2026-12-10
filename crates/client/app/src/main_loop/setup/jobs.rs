//! The town worker's jobs of the steps: asked, and their answers taken.

use super::*;

impl NewGame {
    /// A job for the town worker, the one before it dropped: `title` and `steps` on the making panel meanwhile.
    pub(super) fn ask(
        &mut self,
        job: TownJob,
        title: &str,
        steps: &[(&'static str, &'static str)],
    ) {
        let Some(data) = self.data.clone() else {
            return;
        };
        let serial = self.newest.get() + 1;
        self.newest.set(serial);
        if let Some(w) = self.running.borrow_mut().take() {
            w.wake();
        }
        self.remake_at = None;
        self.ui.waiting = false;
        self.ui.ready = false;
        self.ui.making = Some(Making {
            title: title.into(),
            steps: steps.to_vec(),
            done: Vec::new(),
        });
        (self.making_from, self.made_all) = (None, false);
        let (made, wake, newest, running) = (
            self.made.clone(),
            self.wake.clone(),
            self.newest.clone(),
            self.running.clone(),
        );
        let title = title.to_string();
        wasm_bindgen_futures::spawn_local(async move {
            let began = client_web::worker::now();
            let (noted, woken) = (made.clone(), wake.clone());
            let on_step = Box::new(move |s: WorldStep| {
                noted.borrow_mut().push(Made::Step(serial, s));
                woken();
            });
            let answer =
                unless_stale(data.1.ask(&job, Some(on_step)), serial, newest, running).await;
            if let Some(answer) = answer {
                // (The step's world made, from the ask to the answer: the town worker's job and its wait.)
                crate::debug::span("new game: make", began, || Some(title));
                made.borrow_mut().push(Made::Job(
                    serial,
                    Box::new(answer.map_err(|e| e.to_string())),
                ));
                wake();
            }
        });
    }

    /// Step 1's land for the code as it is now.
    pub(super) fn make_land(&mut self) {
        let title = if self.land.is_some() {
            "Another land"
        } else {
            "A new land"
        };
        let job = TownJob::Land {
            world: word(self.code.kind),
            seed: self.code.seed,
            options: PartialWorldOptions::from(&options_of(&self.code)),
        };
        self.land = None;
        self.land_stage.drop_editor();
        self.ask(job, title, &LAND_STEPS);
    }

    /// Step 2's layout proposed on the land for the code as it is now.
    pub(super) fn propose(&mut self) {
        let Some((land, land_key, water_kept)) = self.taken() else {
            return;
        };
        let site = self.site_on(&land_key);
        let job = TownJob::Layout(LayAsk {
            land,
            seed: self.code.town_seed.unwrap_or(self.code.seed),
            name: self.town_name.clone(),
            options: PartialWorldOptions::from(&options_of(&self.code)),
            site,
            water_kept,
        });
        let key = town_key(&land_key, &self.code, site);
        let title = if self.layout.is_some() {
            "Another layout"
        } else {
            "Laying out the streets"
        };
        self.layout = None;
        self.world = None;
        self.ask(job, title, &TOWN_STEPS);
        self.ui.name = self.town_name.clone().unwrap_or_default();
        // (The land's and the code's key as asked: kept with the answer.)
        self.pending_key = key;
    }

    /// Step 3's town built from the layout with the build seed.
    pub(super) fn build(&mut self) {
        let Some(layout) = &self.layout else { return };
        let job = TownJob::Build {
            plan: layout_plan(&layout.like()).clone(),
            proposal: layout.proposal.clone(),
            seed: self.build_seed,
        };
        self.pending_key = world_key_of(&layout.like(), self.build_seed);
        let title = if self.world.is_some() {
            "Building it again"
        } else {
            "Building the town"
        };
        self.world = None;
        self.ask(job, title, &BUILD_STEPS);
    }

    /// Step 4's town lived in from the people's seed (`count` households, else as many as the first wave takes).
    pub(super) fn populate(&mut self, count: Option<f64>) {
        let (Some(data), Some((world, key))) = (&self.data, &self.world) else {
            return;
        };
        let seed = people_seed_of(&self.code.code());
        let streams = people_streams(f64::from(seed));
        let mut bare = world.clone();
        bare.households.clear();
        if let Some(name) = &self.town_name {
            bare.name.clone_from(name);
        }
        let d = &data.0;
        let town = populate(
            &d.content,
            &d.palettes,
            &d.templates,
            &bare,
            count,
            People::Streams(&streams),
        );
        self.offer_page = 0;
        self.offer = offer_page(&town, &streams, 0);
        self.ui.focus = None;
        self.lived = Some((Arc::new(town), people_key(key, seed)));
    }

    /// Step 3's town on the stage: its game's town file asked for (the same town keeps the stage it has). Step 4's
    /// neighbours come in now, as the town file plays a household: the first offered, staying in its home, no homes
    /// filled (only the houses are seen).
    pub(super) fn stage_town(&mut self) {
        let Some(key) = self.stage_key() else { return };
        if self.stage.is(&key) {
            return;
        }
        let seed = people_seed_of(&self.code.code());
        if self.lived.as_ref().map(|l| &l.1) != Some(&people_key(&key, seed)) {
            self.populate(None);
        }
        let Some(mut request) = self
            .offer
            .first()
            .copied()
            .and_then(|h| self.request_for(h))
        else {
            return;
        };
        request.fill = false;
        self.te.kept.stage_home = self.offer.first().and_then(|h| self.home_rect(*h));
        self.te.kept.stage_household = Some(request.household.clone());
        self.stage.making(&key);
        self.stage_ask = Some((key, request));
        self.stage_due = true;
        self.made_all = false;
        if let Some(m) = &mut self.ui.making {
            m.done.retain(|k| *k != "town");
        }
    }

    /// The stage's town file could not be made: no town on the stage (the steps go on without it).
    pub fn stage_failed(&mut self, key: &str, why: &str) {
        if self.stage.is(key) {
            web_sys::console::error_1(&format!("[setup] the stage's town: {why}").into());
            self.stage.clear();
        }
    }

    /// The newest job's answer, kept as its step's world.
    pub(super) fn answered(&mut self, answer: Result<TownResult, String>) {
        self.made_all = true;
        if let Some(m) = &mut self.ui.making {
            // (The land's own parts tick off once it is on the stage.)
            m.done = m
                .steps
                .iter()
                .map(|(k, _)| *k)
                .filter(|k| !DRAWN_STEPS.contains(k))
                .collect();
        }
        let key = std::mem::take(&mut self.pending_key);
        match answer {
            Ok(TownResult::Land { draft, preview }) => {
                // (Another land: surveyed again for the brushes; the panel stays until it is on the stage.)
                self.land_stage.drop_editor();
                self.land_preview = Some(preview);
                (self.land_due, self.made_all) = (true, false);
                let k = land_key(
                    &self.code.code(),
                    draft
                        .open
                        .as_ref()
                        .and_then(|o| o.land.as_ref())
                        .filter(|l| l.edited),
                );
                self.land = Some((draft, k));
            }
            Ok(TownResult::Layout { proposal, town }) => {
                if self.town_name.is_none() {
                    self.ui.name.clone_from(&town.draft.name);
                }
                self.layout = Some(Layout {
                    draft: town.draft,
                    proposal,
                    key,
                    plan: town.plan,
                    preview: Some(town.preview),
                    shown: 0,
                    summary: Default::default(),
                });
                (self.land_due, self.made_all) = (true, false);
                self.build_seed = 0.0;
            }
            Ok(TownResult::Build(town)) => {
                (self.te.kept.built, self.te.kept.shown) =
                    (Some((key.clone(), town.plan, town.marks)), 0);
                self.world = Some((town.draft, key));
                self.stage_town();
            }
            Ok(_) => {
                web_sys::console::warn_1(&"[setup] the town worker made something else".into())
            }
            Err(why) => {
                web_sys::console::error_1(
                    &format!("[setup] making the world failed: {why}").into(),
                );
                // (Said where the world was being made: until another is asked for.)
                self.made_all = false;
                let words = if self.ui.step == Step::Land {
                    "That land could not be made. Try another."
                } else {
                    "The town could not be made. Try another layout."
                };
                self.ui.making = Some(Making {
                    title: words.into(),
                    ..Making::default()
                });
            }
        }
    }
}
