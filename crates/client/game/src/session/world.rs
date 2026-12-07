//! What the simulation's deliveries do to the game (`session.ts`: `bridge.onUi`, `onWorld`, `onItems`, `onLamps`,
//! `onCurtains`, `onError`, `onFatal`), which lot is in view (`renderer.onFocusLot`), and the town map's live
//! layer.

use super::{Effect, Seen, Session, frame};
use crate::bridge::{Delivery, World};
use crate::state::{Area, Crash, GameControls, GameMode, TownGround};
use client_base::protocol_town::{LotsAndFlats, flat_of, lot_of};
use client_base::protocol_ui::UiUpdate;
use client_base::protocol_world::GameKind;
use client_base::settings::DirectControl;
use client_base::storeys::{StoreyLayout, ground_depth, lowest_storey, storey_row};
use client_logic::place::{Lots, plot_info};
use client_logic::put;
use std::rc::Rc;

/// A dot on the town map: a resident where they are drawn (or simulated), in town tiles.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MapDot {
    pub x: f64,
    pub z: f64,
    /// One of the player's household.
    pub mine: bool,
}

/// A town tag's click (`townView.goTo`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GoTo {
    pub x: f64,
    pub z: f64,
    pub radius: Option<f64>,
    /// The glide lands on this resident, who is then looked at and followed.
    pub select: Option<f64>,
}

fn layout_of(w: &World) -> StoreyLayout {
    StoreyLayout {
        depth: w.depth,
        storey_depth: w.storey_depth,
        storeys: w.storeys,
        basement: w.basement,
    }
}

impl Session {
    /// A frame's delivery, in the TS's order: lamps, curtains, items, the world, the HUD updates, a command's
    /// errors, the simulation's end.
    pub fn deliver(&mut self, d: &Delivery) {
        if let Some(off) = &d.lamps {
            self.lamps_off = off.clone();
        }
        if let Some(shut) = &d.curtains {
            self.curtains_shut = shut.clone();
        }
        if let Some(items) = &d.items {
            self.items = items.clone();
        }
        if let Some(world) = &d.world {
            self.on_world(world);
        }
        for ui in &d.ui {
            self.on_ui(ui);
        }
        for message in &d.errors {
            // (Walking: most likely a steer refused, not sent again until the keys or the way change.)
            if self.game.people.walking.is_some() {
                self.walk.refused();
            }
            self.toast(message);
            if self.game.live.mode == GameMode::Build {
                self.play("error");
            }
        }
        if let Some(message) = &d.fatal {
            self.on_fatal(message);
        }
    }

    /// The simulation stopped for good. In play: the crash screen. Still being prepared: said at the reveal.
    fn on_fatal(&mut self, message: &str) {
        self.stopped_with = Some(message.to_string());
        if self.revealed {
            self.crashed(message);
        }
    }

    pub(crate) fn crashed(&mut self, detail: &str) {
        let crash = Crash {
            kind: "sim",
            detail: detail.to_string(),
        };
        self.app.crashed(crash.clone());
        self.push(Effect::Crash(crash));
    }

    /// A HUD update: changes only; lists are replaced when something in them changed, keeping the objects of
    /// everything that didn't.
    pub fn on_ui(&mut self, ui: &UiUpdate) {
        self.counts.ui_updates += 1;
        let changed = self.mirror.apply(ui);
        put!(self.game.clock, quiet, ui.quiet);
        // Super speed by itself starts and ends on its own: the speed shown, and the one given back after a menu,
        // follow it.
        self.speed.follow(ui.speed, self.now);
        if ui.speed != self.game.clock.speed {
            self.push(Effect::DetailTight(ui.speed >= frame::TIGHT_SPEED));
        }
        put!(self.game.clock, speed, ui.speed);
        let Some(changed) = changed else { return };
        put!(self.game.clock, day, ui.day);
        put!(self.game.clock, minute, ui.minute);
        put!(self.game.clock, lifespan, ui.lifespan);
        put!(self.game.clock, player_moves, ui.player_moves);
        put!(self.game.clock, weekday, ui.weekday);
        let events = ui.events.as_deref().unwrap_or(&[]);
        if changed.sims.is_none()
            && changed.rooms.is_none()
            && changed.relationships.is_none()
            && events.is_empty()
            && ui.households.is_none()
        {
            self.counts.ui_unchanged += 1;
        }
        if let Some(sims) = changed.sims {
            self.game.people.sims = sims;
            self.game.people.settle_shown();
        }
        // The player's household's money (the one household of the world's that is the player's).
        let home = self.game.people.households.iter().find(|h| h.player);
        let mine = home.and_then(|h| self.mirror.households.get(h.id)).cloned();
        let mine = mine.as_deref();
        put!(self.game.people, funds, mine.map_or(0.0, |m| m.funds));
        put!(self.game.people, rent, mine.and_then(|m| m.rent));
        put!(self.game.people, bills, mine.and_then(|m| m.bills));
        put!(
            self.game.people,
            expecting,
            mine.and_then(|m| m.expecting.clone())
        );
        put!(
            self.game.build,
            undo_steps,
            mine.and_then(|m| m.undo).unwrap_or(0.0)
        );
        put!(
            self.game.build,
            redo_steps,
            mine.and_then(|m| m.redo).unwrap_or(0.0)
        );
        if let Some(rooms) = changed.rooms {
            self.game.place.rooms = rooms;
        }
        if let Some(routines) = mine.and_then(|m| m.routines.as_ref())
            && self.routines_seen.as_ref() != Some(routines)
        {
            self.routines_seen = Some(routines.clone());
            put!(self.game.people, household_routines, routines.clone());
        }
        if let Some(relationships) = changed.relationships {
            self.game.people.relationships = relationships;
        }
        // The view stays home; it goes along to other lots only with a resident the player follows.
        if let Some(id) = self.game.people.follow {
            match self.game.people.sim(id).map(|s| s.plot) {
                None => self.follow(None),
                Some(Some(plot)) => {
                    if self
                        .lots()
                        .is_some_and(|l| Some(lot_of(&l, plot)) != self.game.place.view_plot)
                    {
                        self.show_plot(plot, true);
                    }
                }
                Some(None) => {}
            }
        }
        // (Nobody followed: a lot the household has left closes up.)
        self.close_up();
        // New story events: the journal, the director, and the feed (only the first update's story is history; a
        // new game's is empty, and its first event is news).
        let fresh: Vec<_> = events
            .iter()
            .filter(|e| e.id > self.last_event)
            .cloned()
            .collect();
        if self.story_seen && !fresh.is_empty() {
            self.on_story(&fresh);
        }
        self.story_seen = true;
        if let Some(last) = events.last() {
            self.last_event = last.id;
        }
    }

    /// A world structure from the simulation. (Building it is the renderer's; the residents' looks from their seeds
    /// and the staff's rows wait on the household's port, G-06.)
    pub fn on_world(&mut self, w: &Rc<World>) {
        self.counts.worlds += 1;
        let was = self.world.clone();
        let sims_changed = was
            .as_ref()
            .is_none_or(|old| !Rc::ptr_eq(&old.sims, &w.sims));
        // Build mode: what the simulation just accepted; in Live, something new set up at home.
        let same_view = self.world_view == self.game.place.view_plot;
        let edited = was
            .as_ref()
            .map(|old| self.build.edited(old, w, &self.game, same_view))
            .unwrap_or_default();
        if let Some(sound) = edited.sound {
            self.play(sound);
        }
        if edited.appeared {
            self.play("place");
        }
        // Things just placed: the director looks out for their first use.
        if !edited.built.is_empty() {
            self.director.note_built(&edited.built, self.now);
        }
        self.world = Some(w.clone());
        // The town map: the town's ground and its presentation data, as it changes.
        let same_ground = self.town_map.world.as_ref().is_some_and(|g| {
            g.width == w.width
                && match (&g.meta, &w.meta) {
                    (Some(a), Some(b)) => Rc::ptr_eq(a, b),
                    (None, None) => true,
                    _ => false,
                }
        });
        if !same_ground {
            self.town_map.world = Some(TownGround {
                width: w.width,
                depth: ground_depth(&layout_of(w)),
                meta: w.meta.clone(),
            });
        }
        self.world_view = self.game.place.view_plot;
        put!(self.game.place, storeys, w.storeys.unwrap_or(1.0));
        put!(self.game.place, lowest_storey, lowest_storey(w.basement));
        let place = &self.game.place;
        if place.storey >= place.storeys || place.storey < place.lowest_storey {
            let storey = place.storey;
            self.set_storey_now(storey);
        }
        self.build.set_structure(w);
        let mine = w.households.iter().find(|h| h.player);
        self.director.set_world(w, mine.and_then(|h| h.plot));
        put!(
            self.game.place,
            creative,
            w.mode == Some(GameKind::Creative)
        );
        if let Some(mine) = mine {
            put!(self.game.people, home, mine.id);
            if self.game.people.household != mine.name {
                self.game.people.household = mine.name.clone();
                self.autosave.household = mine.name.clone();
            }
        }
        if !Rc::ptr_eq(&self.game.place.objects, &w.objects) {
            self.game.place.objects = w.objects.clone();
        }
        // Something recoloured while in hand: the ghost takes the new colour.
        if self
            .game
            .build
            .placing
            .as_ref()
            .is_some_and(|p| p.object_id.is_some())
        {
            self.build.rehover(&mut self.game, &mut self.effects);
        }
        if let Some(picked) = self.game.build.buy_selection
            && !w.objects.iter().any(|o| o.id == picked)
        {
            self.game.build.buy_selection = None;
        }
        self.build.objects_changed(&mut self.game);
        if sims_changed {
            self.game.people.roster = w
                .sims
                .iter()
                .filter(|s| s.gone.is_none())
                .cloned()
                .collect();
            self.game.people.everyone = w.sims.clone();
        }
        let former = w.former.clone().unwrap_or_default();
        if !Rc::ptr_eq(&self.game.people.former, &former) {
            self.game.people.former = former;
        }
        if !Rc::ptr_eq(&self.game.people.households, &w.households) {
            self.game.people.households = w.households.clone();
        }
        if !Rc::ptr_eq(&self.game.place.plots, &w.plots) {
            self.game.place.plots = w.plots.clone();
        }
        let flats = w.flats.clone().unwrap_or_default();
        if !Rc::ptr_eq(&self.game.place.flats, &flats)
            && (!flats.is_empty() || !self.game.place.flats.is_empty())
        {
            self.game.place.flats = flats;
        }
        // Where the home's things stand: a house's lot, a flat's rectangle on its storey's rows.
        let lots = LotsAndFlats {
            plots: &w.plots,
            flats: w.flats.as_ref().map(|f| f.as_slice()),
        };
        let home = mine.and_then(|h| h.plot);
        let area = home.and_then(|plot| match flat_of(&lots, plot) {
            Some(f) => Some(Area {
                x: f.x,
                z: f.z + storey_row(&layout_of(w), f.storey),
                w: f.w,
                d: f.d,
            }),
            None => w.plots.get(plot as usize).map(|p| Area {
                x: p.x,
                z: p.z,
                w: p.w,
                d: p.d,
            }),
        });
        put!(self.game.place, home_area, area);
        if !self.focused {
            self.focused = true;
            let first = self.game.people.player_sims().first().copied();
            // Nobody lives at home: nobody to give orders to.
            self.game.people.selected = first.unwrap_or(-1.0);
            if let Some(first) = first
                && self.settings.direct_control == DirectControl::Always
            {
                self.inspect(Some(first));
            }
            // Start on the home lot (a flat's building, on its storey); its geometry arrives in the next world.
            let known = |plot| {
                let lots = Lots {
                    plots: &w.plots,
                    flats: w.flats.as_ref().map(|f| f.as_slice()),
                };
                plot_info(&lots, Some(plot)).is_some()
            };
            if let Some(home) = home.filter(|h| known(*h)) {
                return self.show_plot(home, true);
            }
            // (No home: the whole town's walls and floors, which come once a view is asked for.)
            if w.meshes.is_none() {
                self.push(Effect::View(None));
            }
        } else if !self
            .game
            .people
            .player_sims()
            .contains(&self.game.people.selected)
        {
            // A family just moved in: the first of them is the one to look at.
            if let Some(first) = self.game.people.player_sims().first().copied() {
                self.game.people.selected = first;
                self.inspect(Some(first));
            }
        }
    }

    /// The roaming camera settled on a lot (`renderer.onFocusLot`): whether it is shown in full, the camera left
    /// where it is. Another household's lot stays a closed house: only the home, a lot one of the household is on,
    /// or one looked inside opens.
    pub fn focus_lot(&mut self, plot: f64) -> bool {
        let Some(lots) = self.lots() else {
            return false;
        };
        if self.game.live.mode != GameMode::Live
            || self.game.people.follow.is_some()
            || self.director.active()
            || plot < 0.0
            || lots.plots.get(plot as usize).is_none()
        {
            return false;
        }
        // (Settled on another lot: the one looked inside closes up.)
        if let Some(inside) = self.game.place.look_inside
            && plot != lot_of(&lots, inside)
        {
            self.game.place.look_inside = None;
        }
        if !self.may_open_now(plot, true) {
            self.close_up();
            return false;
        }
        if Some(plot) != self.game.place.view_plot {
            self.show_plot(plot, false);
        }
        true
    }

    /// A town tag's click: the camera glides to the place, the player's again on the way (the director lets go, a
    /// follow ends). With `select` the glide lands on that resident (`glided`); in Build mode nobody is.
    pub fn go_to(&mut self, to: GoTo) {
        self.take_back();
        if self.game.people.follow.is_some() {
            self.follow(None);
        }
        let live = self.game.live.mode == GameMode::Live;
        let select = to
            .select
            .filter(|id| live && self.game.people.sim(*id).is_some());
        self.push(Effect::GlideTo {
            x: to.x,
            z: to.z,
            radius: to.radius,
            select,
        });
    }

    /// `Effect::GlideTo`'s glide landed on `who`: they are looked at and followed as from the household strip.
    pub fn glided(&mut self, who: Option<f64>) {
        let Some(who) = who else { return };
        if self.game.live.mode != GameMode::Live {
            return;
        }
        self.inspect(Some(who));
        self.follow(Some(who));
    }

    /// The town map's dots: residents where they are drawn (or simulated).
    pub fn map_dots(&mut self, seen: &dyn Seen) -> Vec<MapDot> {
        self.counts.map_dots += 1;
        let Some(world) = &self.world else {
            return Vec::new();
        };
        let mine = self.game.people.player_sims();
        world
            .sims
            .iter()
            .filter(|s| s.gone.is_none())
            .filter_map(|s| {
                let [x, z] = seen.sim_spot(s.id)?;
                Some(MapDot {
                    x,
                    z,
                    mine: mine.contains(&s.id),
                })
            })
            .collect()
    }
}
