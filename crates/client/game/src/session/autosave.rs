//! Saving a game (`session.ts`: `store`, `storeAutosave`, `autosave`, `onLeave`): when the game autosaves, and
//! what a save's record says. Writing it (the simulation's state, the picture, IndexedDB) is the app's, by
//! `Effect::Save` and `Effect::Autosave`; `persist::Saves` has the slots.

use super::{Effect, Session};
use client_base::saves_rules::{SaveMeta, SaveRecord};

/// A save's picture (`THUMBNAIL`).
pub const THUMBNAIL: (u32, u32) = (320, 200);
/// Longest wait for a save's picture (it needs a drawn frame); the save then keeps the last one (ms).
pub const THUMBNAIL_WAIT_MS: f64 = 1000.0;
/// Leaving the page (tab hidden, closed) autosaves at most this often (ms).
pub const LEAVE_AUTOSAVE_MS: f64 = 60_000.0;

pub struct Autosave {
    /// The player's household (its address until a family moves in), and the game this is (its saves carry it).
    pub household: String,
    pub game_id: String,
    /// Minutes between autosaves (0 or less: off; -1: not set yet).
    minutes: f64,
    /// When the next autosave is due (ms).
    due_at: f64,
    /// When the game last autosaved (or was revealed).
    pub(crate) saved_at: f64,
    failed: bool,
    /// The newest picture of the game (a save while nothing is drawn keeps it).
    pub thumbnail: Option<String>,
}

impl Autosave {
    pub fn new(household: &str, game_id: String) -> Autosave {
        Autosave {
            household: household.to_string(),
            game_id,
            minutes: -1.0,
            due_at: f64::INFINITY,
            saved_at: f64::NEG_INFINITY,
            failed: false,
            thumbnail: None,
        }
    }

    /// The setting changed: the timer starts over (`setInterval` again).
    pub(crate) fn set_minutes(&mut self, minutes: f64, now: f64) {
        if minutes == self.minutes {
            return;
        }
        self.minutes = minutes;
        self.due_at = if minutes > 0.0 {
            now + minutes * 60_000.0
        } else {
            f64::INFINITY
        };
    }

    /// Whether the timer rang; it is set again for the next.
    pub(crate) fn due(&mut self, now: f64) -> bool {
        if now < self.due_at {
            return false;
        }
        self.due_at = now + self.minutes * 60_000.0;
        true
    }
}

impl Session {
    /// The player's household (its address until a family moves in).
    pub fn household(&self) -> &str {
        &self.autosave.household
    }

    /// Names of the player's household: a save's members (Load game lists them), not the whole town.
    pub fn household_names(&self) -> Vec<String> {
        let people = &self.game.people;
        let mine = people.player_sims();
        people
            .sims
            .iter()
            .filter(|s| mine.contains(&s.id))
            .map(|s| s.name.clone())
            .collect()
    }

    /// Saves into `slot` (a new slot when None): `GameSession.save`.
    pub fn save(&mut self, name: &str, slot: Option<String>) {
        let id = slot.unwrap_or_else(crate::persist::uuid);
        self.push(Effect::Save {
            name: name.to_string(),
            id,
            autosave: false,
        });
    }

    /// The autosave's name (`${household} · Autosave`).
    pub fn autosave_name(&self) -> String {
        format!("{} · Autosave", self.autosave.household)
    }

    /// Autosaves the game being played; a failure is told once (`saved`). Not once the simulation stopped: there's
    /// nothing to save, and the crash screen says so.
    pub fn autosave_now(&mut self) {
        if !self.revealed || self.stopped_with.is_some() {
            return;
        }
        self.autosave.saved_at = self.now;
        self.push(Effect::Autosave);
    }

    /// The tab is hidden or the page goes away (it may not come back): autosave, at most once a minute.
    pub fn leave_page(&mut self) {
        if self.autosave.minutes > 0.0 && self.now - self.autosave.saved_at >= LEAVE_AUTOSAVE_MS {
            self.autosave_now();
        }
    }

    /// The opened save's picture: kept until a newer one is captured.
    pub fn autosave_thumbnail(&mut self, picture: Option<String>) {
        self.autosave.thumbnail = picture;
    }

    /// A save's details now: `picture` the frame just captured (None: the last one is kept), `saved_at` the wall
    /// clock (ms).
    pub fn save_meta(
        &mut self,
        name: &str,
        id: &str,
        autosave: bool,
        picture: Option<String>,
        saved_at: f64,
    ) -> SaveMeta {
        if picture.is_some() {
            self.autosave.thumbnail = picture;
        }
        SaveMeta {
            id: id.to_string(),
            name: name.to_string(),
            household: self.autosave.household.clone(),
            members: self.household_names(),
            day: self.game.clock.day,
            minute: self.game.clock.minute,
            saved_at,
            thumbnail: self.autosave.thumbnail.clone(),
            autosave,
            game: Some(self.autosave.game_id.clone()),
            too_new_for: None,
            failed_in: None,
        }
    }

    /// The record of a save now: `data` the simulation's state.
    pub fn record(
        &mut self,
        name: &str,
        id: &str,
        autosave: bool,
        data: String,
        picture: Option<String>,
        saved_at: f64,
    ) -> SaveRecord {
        SaveRecord {
            meta: self.save_meta(name, id, autosave, picture, saved_at),
            data,
        }
    }

    /// A save was written, or failed. A failed autosave is told once.
    pub fn saved(&mut self, autosave: bool, result: Result<(), String>) {
        let Err(why) = result else { return };
        if !autosave {
            return self.toast(&why);
        }
        if self.autosave.failed {
            return;
        }
        self.autosave.failed = true;
        let text =
            format!("Autosave failed: {why}. Save from the pause menu to keep your progress.");
        self.game.toasts.say(&text, self.now, 8000.0);
    }
}
