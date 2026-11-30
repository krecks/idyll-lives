//! The session's share of a frame (`session.ts`' `renderer.run` callback and its timers) and of the page's life:
//! the reveal, input that only counts as being here, a hidden tab.
//!
//! The frame's order (interface.md 4) is the app's to keep: the bridge synced and its delivery handed in
//! (`Session::deliver`), the snapshots' frame, the renderer's update, then `Session::frame`, then the picture, then
//! what is placed over it (bubbles and room tags, G-12).

use super::{Effect, Seen, Session};
use crate::state::{BuildTab, GameControls, GameMode};
use client_base::protocol_town::lot_of;
use client_logic::place::{Lots, plot_info};
use client_logic::speed::{SUPER_SPEED, SpeedHold};

/// After the player picks a storey, the view stays on it this long before following residents again (ms).
pub const STOREY_STAY_MS: f64 = 8000.0;
/// The storey in view follows residents only while the camera's target is within this many metres of the lot.
pub const STOREY_NEAR: f64 = 40.0;
/// The storey is checked against the resident looked at this often (ms).
const STOREY_CHECK_MS: f64 = 250.0;
/// Live: the camera starts watching this long after a game is revealed (ms).
pub const START_WATCH_MS: f64 = 2500.0;
/// At super speed the sim's full-detail area is only the chunks round the camera's.
pub const TIGHT_SPEED: f64 = SUPER_SPEED;
/// How long the interface stays after the mouse moves while it watches quietly (ms).
pub const HUD_AWAKE_MS: f64 = 3000.0;
/// After this long with the stream quiet, the catalog's pictures are drawn in idle moments (ms).
pub const PREFETCH_PICTURES_MS: f64 = 4000.0;

impl Session {
    /// The game is shown: time runs from here, input counts, the rest of the town streams in.
    pub fn reveal(&mut self, bench_speed: Option<f64>) {
        if self.revealed {
            return;
        }
        self.revealed = true;
        // Prepared, then the simulation stopped before the game was shown.
        if let Some(why) = self.stopped_with.clone() {
            self.crashed(&why);
        }
        // Nothing to lose yet: leaving the page in the first minute doesn't autosave.
        self.autosave.saved_at = self.now;
        self.last_input = self.now;
        // The camera starts watching once it has flown in (unless watching on its own is off).
        if self.settings.director_delay > 0.0 {
            self.watch_at = self.last_input + START_WATCH_MS;
        }
        // (A benchmark runs at its own speed.)
        if let Some(speed) = bench_speed {
            self.speed.choose(speed, self.now);
            self.flush_speed();
        }
        // Nobody lives here yet, or there's no house (an empty lot): the game starts with building (time stands
        // still until Live).
        let home = self.game.people.home_plot();
        let place = &self.game.place;
        let lots = Lots {
            plots: &place.plots,
            flats: Some(&place.flats),
        };
        let no_house =
            home.is_some_and(|h| plot_info(&lots, Some(h)).is_none_or(|p| p.house.is_none()));
        if !self.game.people.occupied() || no_house {
            // No house yet: the Build tab; a house nobody lives in: the catalog to furnish it.
            if no_house {
                self.set_build_tool(self.game.build.build_tool);
            } else {
                self.set_build_tab(BuildTab::Furnish);
            }
        }
        // Time runs from here (at the speed chosen), unless something else holds it (a menu, Build).
        self.speed.hold(SpeedHold::Loading, false, self.now);
        self.flush_speed();
        // The house is cached by now: stream the rest of the town while the player is in it.
        self.counts.town_streams += 1;
        self.push(Effect::StreamTown);
    }

    /// The town's stream fell quiet (`whenStreamSettled`): the catalog's pictures are built only now, in idle
    /// moments, a while on.
    pub fn stream_settled(&mut self) {
        if self.pictures_at.is_none() {
            self.counts.catalog_waits += 1;
            self.pictures_at = Some(self.now + PREFETCH_PICTURES_MS);
        }
    }

    /// The player pressed a button, turned the wheel or pressed a key: the camera is theirs again at once.
    pub fn input(&mut self) {
        self.take_back();
    }

    /// The mouse moved: it doesn't take the camera, but it does count as being here (and wakes a quiet interface
    /// for a moment).
    pub fn moved(&mut self) {
        if !self.game.live.watching {
            self.last_input = self.now;
        }
        if !self.game.live.hud_awake {
            self.game.live.hud_awake = true;
            self.counts.hud_wakes += 1;
        }
        self.hud_until = self.now + HUD_AWAKE_MS;
    }

    /// The page is shown again, or hidden. Back from a hidden tab (throttled, maybe suspended): the HUD starts over
    /// from everything.
    pub fn visible(&mut self, on: bool) {
        if on {
            self.counts.ui_resyncs += 1;
            self.push(Effect::ResyncUi);
        } else {
            self.leave_page();
        }
    }

    /// Seconds after the player's last input before the camera watches on its own (Off: never).
    fn auto_watch_delay(&self) -> f64 {
        if self.settings.director_delay > 0.0 {
            self.settings.director_delay
        } else {
            f64::INFINITY
        }
    }

    fn can_watch(&self, seen: &dyn Seen) -> bool {
        let live = &self.game.live;
        let people = &self.game.people;
        let view = self.game.place.view_plot;
        self.revealed
            && live.mode == GameMode::Live
            && people.follow.is_none()
            && people.walking.is_none()
            && !live.pause_menu
            && live.menu.is_none()
            && live.social_menu.is_none()
            && !live.town_open
            && !live.job_board_open
            && !live.planner_open
            && view.is_some()
            && view == self.home_lot()
            // (Not from the town view: the player zoomed out to look at the town.)
            && seen.town_blend() == 0.0
            // (Nor in fixed-step playback: the benchmark holds the camera.)
            && !self.stepping
    }

    /// The storey in view follows the resident looked at as they go up or down the stairs.
    fn follow_storey(&mut self, seen: &dyn Seen) {
        let now = self.now;
        let place = &self.game.place;
        let people = &self.game.people;
        if now < self.storey_check_at
            || place.storeys - place.lowest_storey < 2.0
            || self.game.live.mode != GameMode::Live
            || people.walking.is_some()
            || now - self.storey_chosen_at < STOREY_STAY_MS
        {
            return;
        }
        self.storey_check_at = now + STOREY_CHECK_MS;
        let Some(id) = people
            .inspected
            .or(Some(people.selected))
            .filter(|id| *id >= 0.0)
        else {
            return;
        };
        let Some((snap, layout)) = seen.snapshot() else {
            return;
        };
        let read = |i: f64| snap.get(i as usize).map_or(0.0, |v| f64::from(*v));
        let Some(height) = layout.sim.height else {
            return;
        };
        if id >= read(layout.header.sim_count) {
            return;
        }
        let o = layout.header_len + id * layout.sim_stride;
        let on = people.sim(id).and_then(|s| s.plot);
        let (Some(on), Some(lots)) = (on, self.lots()) else {
            return;
        };
        if read(o + layout.sim.away) > 0.0 || Some(lot_of(&lots, on)) != place.view_plot {
            return;
        }
        // (Not while the camera is away from the lot, roaming a big world: a storey changed is a build of the
        // lot's objects and residents, 20-60 ms of frames, for a cutaway nobody sees.)
        let storey = (read(o + height) + 0.01).floor();
        let lot = place.view_plot.and_then(|v| lots.plots.get(v as usize));
        let at = seen.camera_target();
        if let Some(lot) = lot {
            let away = (lot.x - at[0])
                .max(at[0] - lot.x - lot.w)
                .max(lot.z - at[2])
                .max(at[2] - lot.z - lot.d);
            if away > STOREY_NEAR {
                if storey != place.storey {
                    self.counts.storey_unseen += 1;
                }
                return;
            }
        }
        if storey != place.storey {
            self.counts.storey_follows += 1;
            self.set_storey_now(storey);
        }
    }

    /// The session's share of a frame, after the renderer's update and before the picture. Whether it needs
    /// another frame without waiting for a message (a timer is running).
    pub fn frame(&mut self, now: f64, seen: &dyn Seen) -> bool {
        self.now = now;
        // (Every frame names the thing in hand; the renderer hears of it only when it changed.)
        let held = self.game.build.placing.as_ref().and_then(|p| p.object_id);
        self.counts.held_frames += 1;
        if self.held != Some(held) {
            self.held = Some(held);
            self.counts.held_changes += 1;
            self.push(Effect::Held(held));
        }
        self.build.sync_handles(&mut self.game, &mut self.effects);
        // Toasts, money and the quiet interface's moment go by themselves.
        if self.game.toasts.list.iter().any(|t| t.until <= now) {
            self.game.toasts.list.retain(|t| t.until > now);
        }
        if self.game.live.hud_awake && now >= self.hud_until {
            self.game.live.hud_awake = false;
        }
        if !self.revealed {
            return self.timers();
        }
        self.follow_storey(seen);
        if self.game.live.watching {
            // Menus and other modes end watching (opening them is input, but not all of it is ours).
            if !self.can_watch(seen) && !self.director.active() {
                self.stop_watching();
            } else if let Some(walls) = self.director.update(now, seen, &mut self.effects)
                && walls != self.game.place.wall_mode
            {
                self.set_wall_mode(walls);
            }
        } else if self.can_watch(seen)
            && ((self.watch_at > 0.0 && now >= self.watch_at)
                || now - self.last_input > self.auto_watch_delay() * 1000.0)
        {
            self.watch_at = 0.0;
            self.start_watching();
        }
        // After a big moment, back to the speed the player had (unless they picked another; under a menu or in
        // Build, once that lets go).
        if let Some(from) = self.slowed_from
            && now > self.slow_until
        {
            self.speed.choose(from, now);
            self.flush_speed();
            self.slowed_from = None;
        }
        // The framed house's shot lands, then the camera is the player's again.
        if self.shot_until.is_some_and(|until| now >= until) {
            self.shot_until = None;
            if !self.director.active() {
                self.push(Effect::Shot(None));
            }
        }
        // The catalog's pictures, once the stream has been quiet a while (in Live they wait for Build).
        if self
            .pictures_at
            .is_some_and(|at| at.is_finite() && now >= at)
        {
            self.pictures_at = Some(f64::INFINITY);
            self.counts.catalog_aheads += 1;
            self.catalog_hold();
            self.push(Effect::CatalogAhead);
        }
        if self.autosave.due(now) && !self.game.live.pause_menu {
            self.autosave_now();
        }
        self.timers()
    }

    /// Whether a timer of the session's is running (the frames must not stop for it). (The feed's entries are let
    /// go by the news after them, and shown by the interface for their twelve seconds: no timer here.)
    pub(crate) fn timers(&self) -> bool {
        // (A toast that asks stays until it is answered: no timer. The camera's own watching after a while without
        // input is checked in the frames a running game brings; paused and still, nothing wakes for it.)
        self.game.toasts.list.iter().any(|t| t.until.is_finite())
            || self.game.live.hud_awake
            || self.shot_until.is_some()
            || self.slowed_from.is_some()
            || self.pictures_at.is_some_and(f64::is_finite)
            || self.watch_at > self.now
    }
}
