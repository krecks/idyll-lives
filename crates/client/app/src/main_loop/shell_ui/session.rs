//! The game in play from the shell: its saves, the page leaving, the game prepared, opened and quit.

use super::*;

impl ShellUi {
    /// The save of the game in play, as `name` (an autosave into the game's slot when `auto`).
    /// The game saved: into a new slot under `name`, or (`auto`) into its autosave slot. `picture`: the game's view as
    /// the save is written (`LotView::request_picture`); without one it keeps the picture it had.
    pub(super) fn save(
        &mut self,
        lot: &LotView,
        picture: Option<Promise>,
        name: String,
        quit: bool,
        auto: bool,
    ) {
        let (Some(playing), Some(asked)) = (&self.playing, lot.request_save()) else {
            return;
        };
        if auto {
            self.autosaved_at = js_sys::Date::now();
        }
        let story = &lot.story;
        let opened = &playing.opened;
        let (id, name) = match (&playing.slot, auto) {
            (Some((id, slot)), true) => (id.clone(), slot.clone()),
            _ => (persist::uuid(), name),
        };
        let household = if story.household.is_empty() {
            opened.record.meta.household.clone()
        } else {
            story.household.clone()
        };
        let meta = SaveMeta {
            id,
            name,
            household,
            members: story.members(),
            day: story.day,
            minute: story.minute,
            saved_at: 0.0,
            thumbnail: opened.record.meta.thumbnail.clone(),
            autosave: auto,
            game: Some(opened.game.clone()),
            too_new_for: None,
            failed_in: None,
        };
        let saves = self.saves.clone();
        self.errand(async move {
            let taken = match picture {
                Some(p) => JsFuture::from(p).await.ok().and_then(|url| url.as_string()),
                None => None,
            };
            let ok = match asked.await {
                Ok(data) => {
                    let mut record = SaveRecord { meta, data };
                    if taken.is_some() {
                        record.meta.thumbnail = taken;
                    }
                    record.meta.saved_at = js_sys::Date::now();
                    saves.write(&record).await
                }
                Err(e) => Err(e),
            };
            Done::Saved { ok, quit, auto }
        });
    }

    /// The page went hidden: the game autosaves, at most once a minute (`LEAVE_AUTOSAVE_MS`), with the
    /// picture it had (a hidden page draws no frame).
    pub fn left(&mut self, lot: &LotView) {
        let due = js_sys::Date::now() - self.autosaved_at >= 60_000.0;
        if self.shell.screen == Screen::Game
            && self.shell.settings.autosave_minutes > 0.0
            && due
            && self.playing.as_ref().is_some_and(|p| p.slot.is_some())
        {
            self.save(lot, None, String::new(), false, true);
        }
    }

    /// The crash save's details told to the shell: the game's autosave slot, as of now.
    pub(super) fn tell_playing(&self, lot: Option<&LotView>) {
        let meta = match (&self.playing, lot) {
            (
                Some(Playing {
                    opened,
                    slot: Some((id, name)),
                }),
                Some(lot),
            ) => {
                let story = &lot.story;
                let meta = SaveMeta {
                    id: id.clone(),
                    name: name.clone(),
                    household: if story.household.is_empty() {
                        opened.record.meta.household.clone()
                    } else {
                        story.household.clone()
                    },
                    members: story.members(),
                    day: story.day,
                    minute: story.minute,
                    saved_at: 0.0,
                    thumbnail: opened.record.meta.thumbnail.clone(),
                    autosave: true,
                    game: Some(opened.game.clone()),
                    too_new_for: None,
                    failed_in: None,
                };
                serde_json::to_string(&meta).unwrap_or_default()
            }
            _ => String::new(),
        };
        self.link.to_shell(&ToShell::Playing(meta));
    }

    /// The lot view of a save opened: its game started (paused until the session shows it).
    pub(super) fn lot_of(&mut self, opened: &Opened, sim: &web_sys::MessagePort) -> LotView {
        // (The screens autosave on their own timer, below: the session's is off here.)
        let settings = client_base::settings::Settings {
            autosave_minutes: 0.0,
            ..self.shell.settings.clone()
        };
        let from = super::lot_view::Opened {
            meta: opened.record.meta.clone(),
            game: opened.game.clone(),
        };
        self.lot_sized = false;
        LotView::start_with(
            &self.url,
            sim,
            self.wake.clone(),
            (settings, self.saves.clone()),
            &self.link,
            Some((Begin::Save(opened.record.data.clone()), Some(from))),
        )
    }

    /// The bench's `load(state)`: `state` started as Continue starts a save (the loading screen, then the game), not
    /// one of the player's.
    #[cfg(feature = "bench")]
    pub fn start_state(
        &mut self,
        now: f64,
        lot: &mut Option<LotView>,
        sim: &web_sys::MessagePort,
        state: String,
    ) {
        self.host.release();
        self.prepared = None;
        self.playing = None;
        self.tell_playing(None);
        self.shell.start_loading(now);
        let settings = client_base::settings::Settings {
            autosave_minutes: 0.0,
            ..self.shell.settings.clone()
        };
        self.lot_sized = false;
        self.toast_seen = 0;
        *lot = Some(LotView::start_with(
            &self.url,
            sim,
            self.wake.clone(),
            (settings, self.saves.clone()),
            &self.link,
            Some((client_game::host::Begin::Save(state), None)),
        ));
    }

    /// Non-diegetic soundtrack mood for the current screen/mode.
    pub fn soundtrack_mood(&self) -> client_audio::soundtrack::Mood {
        match self.shell.screen {
            Screen::Menu => {
                if self.setup.is_some() {
                    client_audio::soundtrack::Mood::Neighbourhood
                } else {
                    client_audio::soundtrack::Mood::Menu
                }
            }
            Screen::Loading => self.menu_mood,
            Screen::Game if self.build_seen.0 => self.build_mood,
            Screen::Game => client_audio::soundtrack::Mood::Silent,
        }
    }

    /// The game is on screen (its loading screen gone).
    #[cfg(feature = "bench")]
    pub fn in_game(&self) -> bool {
        self.shell.screen == Screen::Game
    }

    /// The screen and the dialog over it (the dev play log's `screen` lines).
    #[cfg(feature = "dev")]
    pub fn screen(&self) -> (Screen, Option<screens::Overlay>) {
        (self.shell.screen, self.shell.overlay)
    }

    /// A menu holds the game (the pause menu, a dialog): its frames' gaps are not stalls.
    #[cfg(feature = "dev")]
    pub fn holds(&self) -> bool {
        self.shell.holds_game()
    }

    /// The game of `opened` is the one played: its autosave slot asked for.
    pub(super) fn playing_from(&mut self, opened: Opened) {
        let (saves, game, household) = (
            self.saves.clone(),
            opened.game.clone(),
            opened.record.meta.household.clone(),
        );
        self.errand(async move {
            match saves.autosave_slot(&game, &household).await {
                Ok((id, name)) => Done::Slot(id, name),
                Err(e) => Done::Failed(e),
            }
        });
        self.shell.game.household = opened.record.meta.household.clone();
        self.playing = Some(Playing { opened, slot: None });
        self.opened = true;
        self.toast_seen = 0;
    }

    /// The game prepared behind the menus let go (its save changed, went, or the settings did).
    pub(super) fn unprepare(&mut self, lot: &mut Option<LotView>) {
        self.prepared = None;
        if self.host.prepared().is_some()
            && self.host.release()
            && lot.as_ref().is_some_and(|l| l.hidden)
        {
            *lot = None;
        }
    }

    /// The save prepared behind the menus (its id and time), if one is.
    pub(super) fn prepared_save(&self) -> Option<(String, f64)> {
        match self.host.prepared()? {
            StartRequest::Load { save_id, saved_at } => Some((save_id.clone(), *saved_at)),
            StartRequest::New(_) => None,
        }
    }

    /// On the menu: the latest save's game prepared behind it once the menu has stood a moment, and let go when the
    /// latest save is another or newer. Continue then only shows it.
    pub(super) fn prepare(&mut self, now: f64, lot: &mut Option<LotView>) {
        if self.shell.screen != Screen::Menu || self.setup.is_some() {
            self.menu_since = f64::INFINITY;
            return;
        }
        if self.menu_since == f64::INFINITY {
            self.menu_since = now;
        }
        let latest = self
            .shell
            .latest
            .as_ref()
            .map(|m| (m.id.clone(), m.saved_at));
        if let Some(prepared) = self.prepared_save()
            && latest.as_ref() != Some(&prepared)
        {
            self.unprepare(lot);
        }
        // A prepared game that failed to start is let go: Continue opens it afresh and says why.
        if lot.as_ref().is_some_and(|l| {
            l.hidden && matches!(l.status(), Some(Status::Refused { .. } | Status::Gone(_)))
        }) {
            self.prepare_failed = self.prepared_save();
            self.host.release();
            self.prepared = None;
            *lot = None;
        }
        let Some(latest) = latest else { return };
        if self.host.prepared().is_some()
            || lot.is_some()
            || now - self.menu_since < PREPARE_AFTER_MS
            || self.prepare_failed.as_ref() == Some(&latest)
        {
            return;
        }
        let id = latest.0.clone();
        self.host.prepare(
            &StartRequest::Load {
                save_id: latest.0,
                saved_at: latest.1,
            },
            true,
        );
        let saves = self.saves.clone();
        self.errand(async move { Done::Prepared(saves.open(&id).await.map(Box::new)) });
    }

    /// Leaves the game for the menu.
    pub(super) fn quit(&mut self, lot: &mut Option<LotView>) {
        *lot = None;
        self.playing = None;
        self.host.release();
        self.prepared = None;
        self.still_wanted = None;
        self.still_taking = false;
        self.held = false;
        self.since_shown = 0;
        self.shown_at = None;
        self.autosave_at = f64::INFINITY;
        self.shell.to_menu();
        self.tell_playing(None);
        self.list();
    }
}
