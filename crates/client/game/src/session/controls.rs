//! `GameControls` (`session.ts:620`): what the interface asks of the game.

use super::{Effect, Session};
use crate::state::{BuildTab, BuildTool, BuyFilter, GameControls, GameMode, Placing, PorchMode};
use client_base::household_types::HouseholdDraft;
use client_base::protocol_build::{EdgeEdit, FacePaint, ObjectPlacement, PartColors};
use client_base::protocol_command::{Command, ItemAction};
use client_base::protocol_town::lot_of;
use client_base::protocol_ui::{GoalIn, Lifespan, RoutineIn, SocialEvent};
use client_base::render_types::{GameShot, GameShotTarget, WallMode};
use client_base::settings::DirectControl;
use client_logic::buy_catalog::color_values;
use client_logic::flat_build::flat_refuses;
use client_logic::place::{Lots, PlaceHousehold, lot_in_sentence, plot_info};
use client_logic::speed::{SUPER_SPEED, SpeedHold};

/// Shift+R turns things that turn freely by this many degrees.
const FINE_TURN: f64 = 15.0;

/// A placed thing's own size before turning (centimetres across and deep; `surfaces.ts` `ownSize`).
fn own_size(content: &client_base::content_index::Content, o: &ObjectPlacement) -> [f64; 2] {
    if let Some(size) = o.size {
        return size;
    }
    let turned = o.rot % 2.0 != 0.0;
    let [w, d] = if o.w != 0.0 && o.d != 0.0 {
        [o.w, o.d]
    } else {
        let (w, d) = content
            .object(&o.def)
            .and_then(|d| d.footprint)
            .unwrap_or((1.0, 1.0));
        if turned { [d, w] } else { [w, d] }
    };
    let [w, d] = if turned { [d, w] } else { [w, d] };
    [w * 100.0, d * 100.0]
}

impl Session {
    /// A speed for the game: the player's (with a blip for pausing, going again or a speed changed) or the game's
    /// own (`on_story`, silent).
    pub(crate) fn choose_speed(&mut self, to: f64, by_player: bool) {
        // Time stands still in Build and Create.
        if self.game.live.mode != GameMode::Live {
            return;
        }
        self.slowed_from = None;
        // (Walking: no faster than real time.)
        let most = if self.game.people.walking.is_some() {
            1.0
        } else {
            SUPER_SPEED
        };
        let to = to.clamp(0.0, most);
        // (The player's speed, also under a hold.)
        let was = self.speed.chosen;
        self.speed.choose(to, self.now);
        self.flush_speed();
        if by_player && to != was {
            self.play(if to == 0.0 {
                "pause"
            } else if was == 0.0 {
                "resume"
            } else {
                "speed"
            });
        }
    }

    /// Any input: the camera is the player's again at once.
    pub(crate) fn take_back(&mut self) {
        self.last_input = self.now;
        self.watch_at = 0.0;
        if self.game.live.watching {
            self.stop_watching();
        }
    }

    pub(crate) fn start_watching(&mut self) {
        let Some(world) = self.world.clone() else {
            return;
        };
        self.player_walls = Some(self.game.place.wall_mode);
        self.director
            .set_world(&world, self.game.people.home_plot());
        self.director.start(self.now);
        self.game.live.watching = true;
    }

    pub(crate) fn stop_watching(&mut self) {
        self.director.stop();
        self.push(Effect::Shot(None));
        self.game.live.watching = false;
        if let Some(walls) = self.player_walls.take()
            && self.game.place.wall_mode != walls
        {
            self.set_wall_mode(walls);
        }
    }

    /// The catalog's pictures are drawn ahead of time in Build and Create, not in Live's frames (`holdAhead`). A
    /// house nobody lives in opens on the catalog: they're drawn behind its loading screen.
    pub(crate) fn catalog_hold(&mut self) {
        let held = if self.revealed {
            self.game.live.mode == GameMode::Live
        } else {
            self.game.people.occupied()
        };
        self.push(Effect::CatalogHold(held));
    }

    fn households(&self) -> Vec<PlaceHousehold> {
        self.game
            .people
            .households
            .iter()
            .map(|h| PlaceHousehold {
                name: h.name.clone(),
                plot: h.plot,
            })
            .collect()
    }

    /// The blueprint `Effect::BuildBlueprint` asked for, as stored (`buildBlueprint`).
    pub fn blueprint(&mut self, data: &str) {
        match serde_json::from_str(data) {
            Ok(blueprint) => self.send(Command::BuildBlueprint {
                household: self.game.people.home,
                blueprint,
            }),
            Err(why) => self.toast(&why.to_string()),
        }
    }

    /// `Effect::SaveBlueprint` done: `kept` false when this browser has no room left.
    pub fn blueprint_saved(&mut self, name: &str, kept: Result<bool, String>) {
        match kept {
            Ok(true) => self.toast(&format!("Saved “{name}” as a blueprint")),
            Ok(false) => {
                self.toast("There is no room left in this browser for another blueprint");
            }
            Err(why) => self.toast(&why),
        }
    }

    /// What `Effect::Answer` came to (None: nothing to say).
    pub fn answered(&mut self, reply: Option<String>) {
        self.game.live.talk_reply = (self.talks, Some(reply));
    }

    /// What `Effect::Report` or `Effect::StateText` came to.
    pub fn reported(&mut self, answer: Result<String, String>) {
        self.game.debug.debug_saving = false;
        self.game.debug.answer = Some(answer);
    }
}

impl GameControls for Session {
    fn set_speed(&mut self, speed: f64) {
        self.choose_speed(speed, true);
    }

    fn toggle_pause(&mut self) {
        let to = if self.game.clock.speed == 0.0 {
            self.speed.last
        } else {
            0.0
        };
        self.set_speed(to);
    }

    fn select_sim(&mut self, id: f64) {
        if !self.game.people.player_sims().contains(&id) {
            return;
        }
        // (Walking stays with the one walked: commands go to the selected, so another selected lets go first.)
        if Some(id) != self.game.people.walking {
            self.exit_walk();
        }
        self.game.people.selected = id;
        self.game.live.social_menu = None;
        if self.settings.direct_control == DirectControl::Always {
            self.inspect(Some(id));
        }
    }

    fn inspect(&mut self, id: Option<f64>) {
        self.game.people.inspected = id;
        self.game.live.social_menu = None;
        // Their details and relationships come with UI updates while the panel is open.
        self.push(Effect::Inspect(id));
        if let Some(id) = id
            && self.game.people.player_sims().contains(&id)
        {
            // (As in `select_sim`: never another one selected under walk mode.)
            if Some(id) != self.game.people.walking {
                self.exit_walk();
            }
            self.game.people.selected = id;
        }
        self.push(Effect::Selected(id));
        self.game.people.settle_shown();
        if id.is_none() && self.game.people.follow.is_some() {
            self.follow(None);
        }
    }

    fn follow(&mut self, id: Option<f64>) {
        self.game.people.follow = id;
        self.push(Effect::Follow(id));
        if let Some(id) = id {
            self.take_back();
            let plot = self.game.people.sim(id).and_then(|s| s.plot);
            if let (Some(plot), Some(lots)) = (plot, self.lots())
                && Some(lot_of(&lots, plot)) != self.game.place.view_plot
            {
                self.show_plot(plot, true);
            }
        }
        // Letting go leaves the camera where it is: the lot under it becomes the focus as the camera roams
        // (`focus_lot`), rather than a jump home before a "look here" flies off.
    }

    fn enter_walk(&mut self, id: f64) {
        if self.game.live.mode != GameMode::Live || !self.game.people.player_sims().contains(&id) {
            return;
        }
        self.exit_walk();
        self.open_talk(None);
        if self.game.people.follow.is_some() {
            self.follow(None);
        }
        self.take_back();
        if !self.walk.enter(id, &mut self.effects) {
            let name = self.game.people.roster.iter().find(|s| s.id == id);
            let name = name.map_or("They", |s| s.name.as_str()).to_string();
            return self.toast(&format!("{name} isn't here to walk."));
        }
        self.game.people.selected = id;
        self.game.people.walking = Some(id);
        self.game.live.menu = None;
        self.game.live.social_menu = None;
        let place = &self.game.place;
        self.walk_saved = Some((place.wall_mode, place.storey, self.game.clock.speed));
        // Seen from inside: walls up, the roof on, every storey, and no faster than real time.
        self.set_wall_mode(WallMode::Up);
        let top = self.game.place.storeys - 1.0;
        self.set_storey_now(top);
        if self.game.clock.speed > 1.0 {
            self.set_speed(1.0);
        }
    }

    fn exit_walk(&mut self) {
        if self.game.people.walking.is_none() {
            return;
        }
        self.open_talk(None);
        self.walk.exit(&mut self.effects);
        self.game.people.walking = None;
        if let Some((walls, storey, speed)) = self.walk_saved.take() {
            self.set_wall_mode(walls);
            self.set_storey_now(storey);
            if speed > 1.0 && self.game.clock.speed == 1.0 {
                self.set_speed(speed);
            }
        }
    }

    fn open_talk(&mut self, id: Option<f64>) {
        let people = &self.game.people;
        let (was, walking) = (people.talk_with, people.walking);
        if let Some(was) = was
            && Some(was) != walking
        {
            self.send(Command::Hold {
                sim: was,
                on: false,
            });
        }
        let actor = self.game.live.social_menu.as_ref().map(|m| m.actor);
        let from = actor.or(walking).unwrap_or(self.game.people.selected);
        self.game.people.talk_from = id.map(|_| from);
        self.game.people.talk_with = id;
        self.game.live.social_menu = None;
        // (Nothing new of their own while the chat is open: what they're at already goes on.)
        if let Some(id) = id
            && Some(id) != walking
        {
            self.send(Command::Hold { sim: id, on: true });
        }
    }

    fn answer(&mut self, words: &str, before: &str) {
        let Some(with) = self.game.people.talk_with else {
            return;
        };
        let from = self.game.people.talk_from;
        self.talks += 1;
        self.game.live.talk_reply = (self.talks, None);
        self.push(Effect::Answer {
            with,
            from: from.unwrap_or(self.game.people.selected),
            words: words.to_string(),
            before: before.to_string(),
        });
    }

    fn frame_house(&mut self) {
        self.take_back();
        if self.game.people.follow.is_some() {
            self.follow(None);
        }
        // (A flat's: its whole building, on the flat's storey.)
        let (Some(home), Some(lot)) = (self.game.people.home_plot(), self.home_lot()) else {
            return;
        };
        let plot = self.world.as_ref().and_then(|w| w.plots.get(lot as usize));
        let Some(plot) = plot else { return };
        let [x0, z0, x1, z1] =
            plot.house
                .unwrap_or([plot.x, plot.z, plot.x + plot.w, plot.z + plot.d]);
        // (Drawn at once, not when the camera settles there.)
        self.show_plot(home, false);
        let still = self.settings.reduced_motion;
        self.push(Effect::Shot(Some(GameShot {
            target: Some(GameShotTarget {
                x: (x0 + x1) / 2.0,
                z: (z0 + z1) / 2.0,
            }),
            follow: None,
            alpha: None,
            beta: Some(0.72),
            radius: Some(((x1 - x0).max(z1 - z0) * 1.25 + 8.0).min(60.0)),
            drift: None,
            duration: Some(if still { 0.0 } else { 1.6 }),
        })));
        // The shot lands, then the camera is the player's again.
        self.shot_until = Some(self.now + if still { 0.0 } else { 1700.0 });
    }

    fn toggle_journal(&mut self) {
        let open = !self.game.live.journal_open;
        self.game.live.journal_open = open;
        if open {
            self.game.live.town_open = false;
            self.push(Effect::Events);
        }
    }

    fn set_lifespan(&mut self, lifespan: Lifespan) {
        self.send(Command::SetLifespan { lifespan });
    }

    fn adopt(&mut self, child: bool) {
        self.send(Command::Adopt {
            household: self.game.people.home,
            child,
        });
    }

    fn set_player_moves(&mut self, enabled: bool) {
        self.send(Command::SetPlayerMoves { enabled });
    }

    fn show_event(&mut self, event: &SocialEvent) {
        if self.game.live.mode != GameMode::Live {
            return;
        }
        if !self.director.active() {
            self.player_walls = Some(self.game.place.wall_mode);
            self.game.live.watching = true;
        }
        if !self.director.show(event, self.now, &mut self.effects) {
            if !self.director.active() {
                self.stop_watching();
            }
            self.toast("They aren't at home right now.");
        }
    }

    fn open_planner(&mut self, who: Option<Option<f64>>) {
        if !self.game.people.occupied() {
            return;
        }
        self.take_back();
        let mine = self.game.people.player_sims();
        let looked = self.game.people.inspected.filter(|i| mine.contains(i));
        self.game.live.planner_for = who.unwrap_or(looked.or(mine.first().copied()));
        self.game.live.planner_open = true;
        self.game.live.menu = None;
        self.game.live.social_menu = None;
    }

    fn set_routines(&mut self, sim: Option<f64>, routines: Vec<RoutineIn>) {
        match sim {
            Some(sim) => self.send(Command::SetRoutines { sim, routines }),
            None => {
                if let Some(anyone) = self.game.people.player_sims().first() {
                    self.send(Command::SetHouseholdRoutines {
                        sim: *anyone,
                        routines,
                    });
                }
            }
        }
    }

    fn skip_household_routine(&mut self, sim: f64, routine: f64, skip: bool) {
        self.send(Command::SkipHouseholdRoutine { sim, routine, skip });
    }

    fn add_goal(&mut self, sim: f64, goal: GoalIn) {
        self.send(Command::AddGoal { sim, goal });
    }

    fn remove_goal(&mut self, sim: f64, index: f64) {
        self.send(Command::RemoveGoal { sim, index });
    }

    fn move_goal(&mut self, sim: f64, index: f64, to: f64) {
        self.send(Command::MoveGoal { sim, index, to });
    }

    fn accept_suggestion(&mut self, sim: f64, index: f64) {
        self.send(Command::AcceptSuggestion { sim, index });
    }

    fn dismiss_suggestion(&mut self, sim: f64, index: f64) {
        self.send(Command::DismissSuggestion { sim, index });
    }

    fn accept_purchase(&mut self, sim: f64) {
        self.send(Command::AcceptPurchase { sim });
    }

    fn decline_purchase(&mut self, sim: f64) {
        self.send(Command::DeclinePurchase { sim });
    }

    fn open_catalog(&mut self, filter: BuyFilter) {
        self.game.live.planner_open = false;
        self.set_build_tab(BuildTab::Furnish);
        self.game.build.buy_selection = None;
        self.game.build.placing = None;
        self.game.live.buy_filter = Some(filter);
    }

    fn join_career(&mut self, career: f64, level: f64) {
        self.send(Command::JoinCareer {
            sim: self.game.people.selected,
            career,
            level,
        });
    }

    fn quit_career(&mut self) {
        self.send(Command::QuitCareer {
            sim: self.game.people.selected,
        });
    }

    fn visit(&mut self, plot: f64) {
        let selected = self.game.people.selected;
        let who = self.game.people.selected_sim().map(|s| s.name.clone());
        self.send(Command::Visit {
            sim: selected,
            plot,
        });
        self.game.live.town_open = false;
        // The view goes along with them (Esc lets go).
        if self.game.live.mode == GameMode::Live
            && let Some(name) = who
        {
            self.follow(Some(selected));
            let place = &self.game.place;
            let lots = Lots {
                plots: &place.plots,
                flats: Some(&place.flats),
            };
            let to = plot_info(&lots, Some(plot)).map_or("visit".to_string(), |p| {
                lot_in_sentence(&p, &self.households())
            });
            self.toast(&format!("{name} is on the way to {to}."));
        }
    }

    fn go_home(&mut self) {
        self.send(Command::GoHome {
            sim: self.game.people.selected,
        });
        self.game.live.town_open = false;
    }

    fn look_at(&mut self, x: f64, z: f64) {
        // A flight across the world; the lot it settles on becomes the focus (`focus_lot`).
        if self.game.people.follow.is_some() {
            self.follow(None);
        }
        self.push(Effect::FlyTo { x, z });
    }

    fn look_inside(&mut self, plot: Option<f64>) {
        let Some(plot) = plot else {
            if self.game.place.look_inside.is_some() {
                self.game.place.look_inside = None;
                self.close_up();
            }
            return;
        };
        let Some(lots) = self.lots() else { return };
        let known = plot_info(
            &Lots {
                plots: lots.plots,
                flats: lots.flats,
            },
            Some(plot),
        )
        .is_some();
        let lot = lot_of(&lots, plot);
        if self.game.live.mode != GameMode::Live || !known {
            return;
        }
        self.take_back();
        if self.game.people.follow.is_some() {
            self.follow(None);
        }
        // (A flat: its building, on the flat's storey.)
        self.game.place.look_inside = Some(plot);
        let aim = Some(lot) != self.game.place.view_plot;
        self.show_plot(plot, aim);
    }

    fn socialize(&mut self, target: f64, social: f64) {
        if self.game.live.mode != GameMode::Live {
            return;
        }
        let sim = self.game.people.selected;
        self.send(Command::Social {
            sim,
            target,
            social,
        });
        self.push(Effect::Conversation { a: sim, b: target });
        self.game.live.social_menu = None;
        self.play("choose");
    }

    fn phone(&mut self, action: f64, contact: Option<f64>) {
        if self.game.live.mode != GameMode::Live {
            return;
        }
        self.send(Command::Phone {
            sim: self.game.people.selected,
            action,
            contact,
        });
    }

    fn use_object(&mut self, object_id: f64, interaction: f64) {
        if self.game.live.mode != GameMode::Live {
            return;
        }
        self.send(Command::Use {
            sim: self.game.people.selected,
            object: object_id,
            interaction,
        });
        self.game.live.menu = None;
        self.play("choose");
    }

    fn use_item(&mut self, item_id: f64, action: ItemAction) {
        if self.game.live.mode != GameMode::Live {
            return;
        }
        self.send(Command::UseItem {
            sim: self.game.people.selected,
            item: item_id,
            action,
        });
        self.game.live.menu = None;
        self.play("choose");
    }

    fn walk_to(&mut self, sim: f64, x: f64, z: f64) {
        if self.game.live.mode != GameMode::Live {
            return;
        }
        self.send(Command::MoveTo { sim, x, z });
        self.game.live.menu = None;
        self.play("choose");
    }

    fn switch_lamp(&mut self, object_id: f64) {
        if self.game.live.mode != GameMode::Live {
            return;
        }
        self.send(Command::SwitchLamp {
            object: object_id,
            on: self.lamps_off.contains(&(object_id as i64)),
        });
        self.game.live.menu = None;
        self.play("choose");
    }

    fn draw_curtains(&mut self, object_id: f64) {
        if self.game.live.mode != GameMode::Live {
            return;
        }
        self.send(Command::DrawCurtains {
            object: object_id,
            shut: !self.curtains_shut.contains(&(object_id as i64)),
        });
        self.game.live.menu = None;
        self.play("choose");
    }

    fn cancel_action(&mut self, index: f64) {
        self.send(Command::Cancel {
            sim: self.game.people.selected,
            index,
        });
    }

    fn set_wall_mode(&mut self, mode: WallMode) {
        self.game.place.wall_mode = mode;
        self.push(Effect::Walls(mode));
    }

    fn close_menu(&mut self) {
        self.game.live.menu = None;
        self.game.live.social_menu = None;
    }

    fn open_pause_menu(&mut self) {
        // Nothing stays open under it, for its Escape to close behind it.
        let live = &mut *self.game.live;
        live.menu = None;
        live.social_menu = None;
        live.town_open = false;
        live.journal_open = false;
        live.pause_menu = true;
    }

    fn set_mode(&mut self, mode: GameMode) {
        // Creation is the new game's: in a game, only a family moving into an empty home.
        if self.game.live.mode == mode || (mode == GameMode::Create && self.game.people.occupied())
        {
            return;
        }
        self.take_back();
        self.game.build.customising = None;
        // (Build and Create happen at home: see below.)
        if mode != GameMode::Live && self.game.people.follow.is_some() {
            self.follow(None);
        }
        if mode != GameMode::Live {
            self.exit_walk();
            // (A chat opened from a social menu, not walking: closed too, its resident let go.)
            self.open_talk(None);
        }
        let from_live = self.game.live.mode == GameMode::Live;
        self.build.cancel(&mut self.game, &mut self.effects);
        if mode != GameMode::Build {
            self.land.put_away(&mut self.game, &mut self.effects);
        }
        self.game.build.eyedropper = false;
        self.game.build.pick_hint = None;
        self.game.live.mode = mode;
        self.catalog_hold();
        self.play(if mode == GameMode::Live {
            "close"
        } else if from_live {
            "open"
        } else {
            "tab"
        });
        self.game.live.menu = None;
        self.game.live.social_menu = None;
        // Build and Create pause the game (and close Live's panels); back in Live the speed returns.
        self.speed
            .hold(SpeedHold::Build, mode != GameMode::Live, self.now);
        self.flush_speed();
        if mode != GameMode::Live {
            let live = &mut *self.game.live;
            live.town_open = false;
            live.job_board_open = false;
            live.planner_open = false;
        }
        // Building happens at home (a flat's on its own storey), with the walls down so the floor plan is visible.
        if let Some(home) = self.game.people.home_plot() {
            if mode != GameMode::Live {
                let aim = self.home_lot() != self.game.place.view_plot;
                self.show_plot(home, aim);
            }
            if mode == GameMode::Build {
                self.set_wall_mode(WallMode::Down);
            }
        }
        self.build.mode_changed(&mut self.game, &mut self.effects);
    }

    fn set_build_tab(&mut self, tab: BuildTab) {
        if tab == BuildTab::Build {
            return self.set_build_tool(self.game.build.build_tool);
        }
        let was_building = self.game.live.mode == GameMode::Build;
        self.set_mode(GameMode::Build);
        if self.game.build.build_tab == tab {
            return;
        }
        self.build.cancel(&mut self.game, &mut self.effects);
        if self.game.build.build_tab == BuildTab::Land {
            self.land.put_away(&mut self.game, &mut self.effects);
        }
        self.game.build.build_tab = tab;
        // (The land surveyed the first time the tab comes up.)
        if tab == BuildTab::Land {
            self.land.ready(&mut self.game, &mut self.effects);
        }
        self.game.build.build_start = None;
        self.build.clear_previews(&mut self.game, &mut self.effects);
        if was_building {
            self.play("tab");
        }
    }

    fn start_placing(&mut self, def: &str) {
        // Stairs are built with the Build tab's Stairs tool.
        let content = self.content.clone();
        let kind = content.object(def);
        if kind.is_some_and(|d| d.stairs == Some(true)) {
            return self.set_build_tool(BuildTool::Stairs);
        }
        self.set_build_tab(BuildTab::Furnish);
        self.game.build.buy_selection = None;
        let turns = kind.is_some_and(|d| content.turns(d));
        let held = self.game.build.placing.as_ref();
        self.game.build.placing = Some(Placing {
            def: def.to_string(),
            rot: held.map_or(0.0, |p| p.rot),
            turn: if turns {
                held.map_or(0.0, |p| p.turn)
            } else {
                0.0
            },
            colors: None,
            object_id: None,
            size: None,
            tall: None,
        });
    }

    fn start_moving(&mut self, object_id: f64) {
        let Some(obj) = self.object(object_id) else {
            return;
        };
        let content = self.content.clone();
        if content
            .object(&obj.def)
            .is_some_and(|d| d.stairs == Some(true))
        {
            self.set_build_tool(BuildTool::Stairs);
            self.build.cancel(&mut self.game, &mut self.effects);
        } else {
            self.set_build_tab(BuildTab::Furnish);
            self.game.build.buy_selection = None;
        }
        self.game.build.placing = Some(Placing {
            def: obj.def.clone(),
            rot: obj.rot,
            turn: obj.turn.unwrap_or(0.0),
            colors: None,
            object_id: Some(object_id),
            size: Some(own_size(&content, &obj)),
            tall: Some(obj.tall.unwrap_or(0.0)),
        });
    }

    fn reset_size(&mut self, object_id: f64) {
        let Some(obj) = self.object(object_id) else {
            return;
        };
        let Some(def) = self.content.object(&obj.def) else {
            return;
        };
        // Back to its kind's footprint from the same corner (the simulation refuses it if that doesn't fit).
        let (w, d) = def.footprint.unwrap_or((1.0, 1.0));
        self.send(Command::MoveObject {
            household: self.game.people.home,
            object: obj.id,
            x: obj.x,
            z: obj.z,
            rot: obj.rot,
            turn: None,
            offset: Some([0.0, 0.0]),
            size: Some([w * 100.0, d * 100.0]),
            tall: Some(0.0),
        });
    }

    fn rotate_placing(&mut self, fine: bool) {
        if self.tool(BuildTool::Garage) {
            self.build.rotate_garage(&mut self.game, &mut self.effects);
            return self.play("rotate");
        }
        if self.tool(BuildTool::Porch) {
            self.build.rotate_porch(&mut self.game, &mut self.effects);
            return self.play("rotate");
        }
        if !self.game.furnishing() && !self.tool(BuildTool::Stairs) {
            return;
        }
        // Facing and turn as one angle: a quarter turn, or 15° for things that turn freely.
        let content = self.content.clone();
        let turned = |def: &str, rot: f64, turn: f64| {
            let free = content.object(def).is_some_and(|d| content.turns(d));
            let step = if fine && free { FINE_TURN } else { 90.0 };
            let angle = (rot * 90.0 + turn + step) % 360.0;
            ((angle / 90.0).floor(), angle % 90.0)
        };
        if let Some(p) = self.game.build.placing.clone() {
            let (rot, turn) = turned(&p.def, p.rot, p.turn);
            self.game.build.placing = Some(Placing { rot, turn, ..p });
            self.build.rehover(&mut self.game, &mut self.effects);
            self.play("rotate");
        } else if let Some(obj) = self.game.build.buy_selection.and_then(|id| self.object(id)) {
            let (rot, turn) = turned(&obj.def, obj.rot, obj.turn.unwrap_or(0.0));
            self.send(Command::MoveObject {
                household: self.game.people.home,
                object: obj.id,
                x: obj.x,
                z: obj.z,
                rot,
                turn: Some(turn),
                offset: None,
                size: None,
                tall: None,
            });
        }
    }

    fn cancel_placing(&mut self) {
        self.build.cancel(&mut self.game, &mut self.effects);
    }

    fn sell(&mut self, object_id: f64) {
        if !self.game.furnishing() && !self.tool(BuildTool::Stairs) {
            return;
        }
        // Selling what's in hand puts it down first.
        if self.game.build.placing.as_ref().and_then(|p| p.object_id) == Some(object_id) {
            self.build.cancel(&mut self.game, &mut self.effects);
        }
        self.send(Command::Sell {
            household: self.game.people.home,
            object: object_id,
        });
        self.game.build.buy_selection = None;
        self.game.live.menu = None;
    }

    fn repair(&mut self, object_id: f64) {
        self.send(Command::Repair {
            household: self.game.people.home,
            object: object_id,
        });
    }

    fn undo(&mut self) {
        // (The Land tab's strokes have an undo of their own.)
        if self.land_tab() {
            return self.land.undo(&mut self.game, &mut self.effects);
        }
        // The step count follows a little later; don't send more undos than there are steps.
        if self.game.live.mode != GameMode::Build || self.game.build.undo_steps <= 0.0 {
            return;
        }
        // (It may move or remove things: something carried goes back first.)
        self.build.drop_owned(&mut self.game, &mut self.effects);
        self.game.build.undo_steps -= 1.0;
        self.game.build.build_start = None;
        self.game.build.buy_selection = None;
        self.build.clear_previews(&mut self.game, &mut self.effects);
        self.send(Command::Undo {
            household: self.game.people.home,
        });
    }

    fn redo(&mut self) {
        if self.land_tab() {
            return self.land.redo(&mut self.game, &mut self.effects);
        }
        if self.game.live.mode != GameMode::Build || self.game.build.redo_steps <= 0.0 {
            return;
        }
        self.build.drop_owned(&mut self.game, &mut self.effects);
        self.game.build.redo_steps -= 1.0;
        self.game.build.build_start = None;
        self.game.build.buy_selection = None;
        self.build.clear_previews(&mut self.game, &mut self.effects);
        self.send(Command::Redo {
            household: self.game.people.home,
        });
    }

    fn land_reset(&mut self) {
        if self.land_tab() {
            self.land.reset(&mut self.game, &mut self.effects);
        }
    }

    fn recolor(&mut self, object_id: f64, colors: Option<&PartColors>) {
        self.send(Command::Recolor {
            household: self.game.people.home,
            object: object_id,
            colors: color_values(colors),
        });
    }

    fn color_placing(&mut self, colors: Option<PartColors>) {
        match &mut self.game.build.placing {
            Some(p) if p.object_id.is_none() => p.colors = colors,
            _ => return,
        }
        self.build.rehover(&mut self.game, &mut self.effects);
    }

    /// The catalog: buy the next quality level (instant).
    fn upgrade(&mut self, object_id: f64) {
        if !self.game.furnishing() {
            return;
        }
        self.send(Command::Upgrade {
            household: self.game.people.home,
            object: object_id,
        });
        self.game.live.menu = None;
    }

    fn toggle_eyedropper(&mut self) {
        if self.game.live.mode != GameMode::Build {
            return;
        }
        let on = !self.game.build.eyedropper;
        self.game.build.eyedropper = on;
        if on {
            self.game.build.placing = None;
            self.game.build.build_start = None;
            self.build.clear_previews(&mut self.game, &mut self.effects);
        } else {
            self.game.build.pick_hint = None;
        }
        self.play("tab");
    }

    fn set_storey(&mut self, storey: f64) {
        self.storey_chosen_at = self.now;
        self.set_storey_now(storey);
    }

    fn build_garage_at_drive(&mut self) {
        self.build
            .build_driveway_garage(&mut self.game, &mut self.effects);
    }

    fn sell_garage(&mut self) {
        self.build.sell_garage(&mut self.game, &mut self.effects);
    }

    fn remove_porch_here(&mut self) {
        self.build
            .remove_porch_here(&mut self.game, &mut self.effects);
    }

    fn set_porch_mode(&mut self, mode: PorchMode, size: Option<[f64; 2]>) {
        self.game.build.porch_mode = mode;
        if let Some(size) = size {
            self.game.build.porch_size = size;
        }
        self.build.porch_changed(&mut self.game, &mut self.effects);
    }

    fn set_roof(&mut self, style: f64, color: f64) {
        self.send(Command::SetRoof {
            household: self.game.people.home,
            style,
            color,
        });
    }

    fn save_blueprint(&mut self, name: &str) {
        self.push(Effect::SaveBlueprint {
            name: name.to_string(),
        });
    }

    fn build_blueprint(&mut self, id: &str) {
        self.push(Effect::BuildBlueprint { id: id.to_string() });
    }

    fn set_build_tool(&mut self, tool: BuildTool) {
        // (In a flat what the simulation refuses isn't taken up: its roof, outside, yard and stairs are the
        // building's.)
        let home = self.game.people.home_plot();
        let refused = self.lots().and_then(|lots| flat_refuses(tool, home, &lots));
        let mut tool = tool;
        if let Some(why) = refused {
            if self.game.build.build_tool != tool {
                return self.toast(why);
            }
            tool = BuildTool::Wall;
        }
        let was_building = self.game.live.mode == GameMode::Build;
        self.set_mode(GameMode::Build);
        // Changing tab or tool, or (re)entering the Stairs tool, drops what's in hand.
        let from_tab = self.game.build.build_tab;
        if from_tab != BuildTab::Build
            || tool != self.game.build.build_tool
            || tool == BuildTool::Stairs
        {
            self.build.cancel(&mut self.game, &mut self.effects);
        }
        if from_tab == BuildTab::Land {
            self.land.put_away(&mut self.game, &mut self.effects);
        }
        self.game.build.build_tab = BuildTab::Build;
        self.game.build.build_tool = tool;
        if from_tab != BuildTab::Build && was_building {
            self.play("tab");
        }
        // Painting needs the walls standing to see them; the roof shows with walls up.
        if tool == BuildTool::Paint && self.game.place.wall_mode == WallMode::Down {
            self.set_wall_mode(WallMode::Cutaway);
        }
        if tool == BuildTool::Roof {
            self.set_wall_mode(WallMode::Up);
        }
        self.game.build.build_start = None;
        self.build.clear_previews(&mut self.game, &mut self.effects);
        // Stairs: one in hand straight away.
        if tool == BuildTool::Stairs
            && let Some(def) = self.stairs_def()
        {
            self.game.build.placing = Some(Placing {
                def,
                rot: 0.0,
                turn: 0.0,
                colors: None,
                object_id: None,
                size: None,
                tall: None,
            });
        }
    }

    fn pick_stair(&mut self, index: f64) {
        self.game.build.build_look.stair = index;
        // A new staircase in hand swaps for the one picked, keeping the way it is turned (one being moved stays
        // what it is).
        let Some(def) = self.stairs_def() else {
            return;
        };
        match &mut self.game.build.placing {
            Some(p) if p.object_id.is_none() => p.def = def,
            _ => return,
        }
        self.build.rehover(&mut self.game, &mut self.effects);
    }

    fn build(&mut self, edits: Vec<EdgeEdit>) {
        self.send(Command::Build {
            household: self.game.people.home,
            edits,
        });
    }

    fn paint(&mut self, faces: Vec<FacePaint>) {
        self.send(Command::Paint {
            household: self.game.people.home,
            faces,
        });
    }

    fn move_in(&mut self, _household: &HouseholdDraft) {
        // shortcut: the family's spawns and bonds are `household.ts`'s `householdSpawns` and `householdBonds`
        // (G-06, not ported yet); until then nobody moves in from Create.
        self.toast("Moving a family in comes with the household's port.");
    }

    fn debug_report(&mut self, note: &str) {
        self.game.debug.debug_saving = true;
        self.push(Effect::Report {
            note: note.to_string(),
        });
    }

    fn current_state(&mut self) {
        self.push(Effect::StateText);
    }
}

impl Session {
    /// Build mode's Build tab with `tool` in hand (`garageTool`, `porchTool`, `stairsTool`).
    pub(crate) fn tool(&self, tool: BuildTool) -> bool {
        self.game.live.mode == GameMode::Build
            && self.game.build.build_tab == BuildTab::Build
            && self.game.build.build_tool == tool
    }

    /// The staircase the Stairs tool builds (`stairsDef`): the one picked, else the shop's first.
    pub(crate) fn stairs_def(&self) -> Option<String> {
        let all = self.content.staircases();
        let picked = all.get(self.game.build.build_look.stair as usize);
        picked.or(all.first()).map(|d| d.id.clone())
    }

    /// The thing with stable id `id` among the world's.
    pub(crate) fn object(&self, id: f64) -> Option<std::rc::Rc<ObjectPlacement>> {
        self.game.place.objects.iter().find(|o| o.id == id).cloned()
    }
}
