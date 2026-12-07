//! The pointer on the picture (`session.ts`: `simAt`, `openMenu`, `openItemMenu`, `openSocialMenu`, the
//! `PointerInput` handlers): who or what a click means, and the menus it opens. Splitting clicks from camera drags
//! is the input pump's (G-12); its handlers are `click`, `hover`, `leave`, `press`, `release`, `cancel`, `abort`.

use super::parts::Picked;
use super::{Effect, Seen, Session};
use crate::bridge::World;
use crate::state::{
    Chosen, ChosenKind, GameControls, GameMode, MenuGround, MenuItem, MenuState, Placing,
    SocialMenuState,
};
use client_base::content_types_a::{InteractionDef, ObjectDef, When};
use client_base::pmath;
use client_base::protocol_build::{ItemState, ObjectPlacement};
use client_base::protocol_town::PlotInfo;
use client_base::protocol_ui::SocialOption;
use client_base::settings::DirectControl;
use client_logic::place::{Lots, PlaceHousehold, flats_in, lot_title};

/// Click radius (CSS px) around a Sim's projected centre.
pub const SIM_PICK_RADIUS: f64 = 32.0;

/// Whether someone serves at the object with stable id `object` (a post with a server; `staff.ts`).
pub fn staffed(world: &World, object: f64) -> bool {
    world
        .staff
        .as_ref()
        .is_some_and(|staff| staff.iter().any(|s| s.posts.contains(&object)))
}

/// Whether a post of kind `def` is open at `minute` of the day (its `staff.hours`, past midnight when `from` is
/// later).
pub fn open_at(def: &ObjectDef, minute: f64) -> bool {
    let Some((from, to)) = def.staff.as_ref().map(|s| s.hours) else {
        return true;
    };
    let h = minute / 60.0;
    if from <= to {
        h >= from && h < to
    } else {
        h >= from || h < to
    }
}

/// An hour of the day as the clock shows it: `10:00`.
pub fn clock_time(hour: f64) -> String {
    let m = client_base::js::round(hour * 60.0).rem_euclid(1440.0) as i64;
    format!("{}:{:02}", m / 60, m % 60)
}

fn on_plot(p: &PlotInfo, o: &ObjectPlacement) -> bool {
    o.x >= p.x && o.z >= p.z && o.x < p.x + p.w && o.z < p.z + p.d
}

impl Session {
    fn in_lot(&self, g: [f64; 2]) -> bool {
        self.world
            .as_ref()
            .is_some_and(|w| g[0] >= 0.0 && g[1] >= 0.0 && g[0] < w.width && g[1] < w.depth)
    }

    /// Nearest Sim whose projected body centre is within the pick radius.
    pub fn sim_at(&self, px: f64, py: f64, seen: &dyn Seen) -> Option<f64> {
        let (snap, layout) = seen.snapshot()?;
        let count = *snap.get(layout.header.sim_count as usize)? as usize;
        let mut best = None;
        let mut best_dist = SIM_PICK_RADIUS;
        for i in 0..count {
            let o = layout.header_len as usize + i * layout.sim_stride as usize;
            // Where the body is drawn (on its storey; residents not drawn can't be clicked).
            let Some(at) = seen
                .sim_head(i)
                .and_then(|h| seen.project(h[0], h[1] - 0.8, h[2]))
            else {
                continue;
            };
            let dist = pmath::hypot(at[0] - px, at[1] - py);
            if dist < best_dist {
                best_dist = dist;
                best = snap
                    .get(o + layout.sim.id as usize)
                    .map(|id| f64::from(*id));
            }
        }
        best
    }

    /// An object's pie menu: its uses, greyed out where the resident's age isn't for them, funds run short (the
    /// menu's), or nobody serves; a lamp's switch, curtains. Whether it opened (nothing to do with it: not).
    pub fn open_menu(&mut self, object_id: f64, x: f64, y: f64) -> bool {
        let Some(world) = self.world.clone() else {
            return false;
        };
        let content = self.content.clone();
        let Some(placement) = world.objects.iter().find(|o| o.id == object_id) else {
            return false;
        };
        let Some(def) = content.object(&placement.def) else {
            return false;
        };
        // Uses the resident's age isn't for are greyed out (the kids' things for a grown-up, wine for a child).
        let stage = self
            .game
            .people
            .selected_sim()
            .and_then(|s| s.stage.clone().flatten());
        let minute = self.game.clock.minute;
        // Dining at a table only at a chair pulled up to one; folding down only what's folded up.
        let at_table = def
            .interactions
            .iter()
            .any(|it| it.needs_table == Some(true))
            && self.build.at_table(object_id);
        let state = if placement.open == Some(true) {
            When::Open
        } else {
            When::Closed
        };
        // A crop is harvested only ripe (growth stage 2).
        let offered = |when: Option<When>| match when {
            None => true,
            Some(When::Ripe) => placement.growth.is_none_or(|g| g == 2.0),
            Some(when) => when == state,
        };
        // A coffee needs a working coffee machine on the same lot (content `requires` / `provides`).
        let plot = world.plots.iter().find(|p| on_plot(p, placement));
        let working = |o: &&std::rc::Rc<ObjectPlacement>| {
            plot.is_some_and(|p| on_plot(p, o)) && o.wear.unwrap_or(0.0) < 1.0
        };
        let provides = |def: &str, thing: &String| {
            content
                .object(def)
                .and_then(|d| d.provides.as_ref())
                .is_some_and(|p| p.contains(thing))
        };
        let supplied = |requires: &Option<Vec<String>>| {
            requires.iter().flatten().all(|r| {
                world
                    .objects
                    .iter()
                    .filter(working)
                    .any(|o| provides(&o.def, r))
            })
        };
        // Sold by a vendor or shopkeeper where someone serves: greyed out while they're off (the post's hours, or
        // the café's machine a table's coffee is fetched from); helped to elsewhere.
        let post = staffed(&world, object_id);
        let closed_at = |it: &InteractionDef| -> Option<f64> {
            if it.self_serve.is_some() && post {
                return (!open_at(def, minute))
                    .then(|| def.staff.as_ref().map(|s| s.hours.0))
                    .flatten();
            }
            let fetch = it.fetch.as_ref()?;
            plot?;
            let fetched = |d: &ObjectDef| d.interactions.iter().find(|i| &i.id == fetch).cloned();
            let sources: Vec<(&ObjectPlacement, &ObjectDef)> = world
                .objects
                .iter()
                .filter(|o| o.id != object_id)
                .filter(working)
                .filter(|o| it.requires.iter().flatten().all(|r| provides(&o.def, r)))
                .filter_map(|o| Some((&**o, content.object(&o.def)?)))
                .filter(|(_, d)| fetched(d).is_some())
                .collect();
            // (As `staff::closed`: only a sold use at a post someone serves at is ever shut.)
            let shut: Vec<&ObjectDef> = sources
                .iter()
                .filter(|(o, d)| {
                    fetched(d).is_some_and(|i| i.self_serve.is_some())
                        && staffed(&world, o.id)
                        && !open_at(d, minute)
                })
                .map(|(_, d)| *d)
                .collect();
            if sources.is_empty() || shut.len() != sources.len() {
                return None;
            }
            shut[0].staff.as_ref().map(|s| s.hours.0)
        };
        let mut items = Vec::new();
        for (index, it) in def.interactions.iter().enumerate() {
            // (Trying for a baby is asked of a partner, not offered by the bed.)
            if (it.needs_table == Some(true) && !at_table)
                || !supplied(&it.requires)
                || !offered(it.when)
                || it.conceive == Some(true)
            {
                continue;
            }
            let opens = closed_at(it);
            let label = match &it.self_serve {
                Some(own) if !post => &own.label,
                _ => &it.label,
            };
            // Paid interactions show their price; the pie menu greys them out when funds run short.
            let cost = if plot.is_some_and(|p| p.public) {
                it.public_cost.or(it.cost)
            } else {
                it.cost
            };
            items.push(MenuItem {
                label: match opens {
                    None => label.clone(),
                    Some(hour) => format!("{label} (opens at {})", clock_time(hour)),
                },
                index: index as f64,
                disabled: !(content.may_use(def, it, stage.as_deref()) && opens.is_none()),
                cost: cost.filter(|c| *c != 0.0),
            });
        }
        let plain = |label: &str, index: f64| MenuItem {
            label: label.to_string(),
            index,
            disabled: false,
            cost: None,
        };
        // A lamp: its switch; a fire is lit and put out.
        if let Some(light) = def.light.as_ref().filter(|l| l.switch != Some(false)) {
            let off = self.lamps_off.contains(&(object_id as i64));
            let label = match (light.fire == Some(true), off) {
                (true, true) => "Light the fire",
                (true, false) => "Put out the fire",
                (false, true) => "Turn on",
                (false, false) => "Turn off",
            };
            items.insert(0, plain(label, -1.0));
        }
        // Curtains (content `overWindow`): drawn or opened (`PieMenu`'s -2).
        if def.over_window == Some(true) {
            let shut = self.curtains_shut.contains(&(object_id as i64));
            let label = if shut {
                "Open the curtains"
            } else {
                "Draw the curtains"
            };
            items.insert(0, plain(label, -2.0));
        }
        // Upgrades are bought in the catalog, not from here.
        if items.is_empty() {
            return false;
        }
        let title = if placement.quality > 0.0 {
            format!("{} {}", def.name, "★".repeat(placement.quality as usize))
        } else {
            def.name.clone()
        };
        self.game.live.menu = Some(MenuState {
            object_id,
            item_id: None,
            ground: None,
            title,
            x,
            y,
            items,
        });
        self.play("menu");
        true
    }

    /// Food or a dish: eat a serving, or clear it away (to the sink). Whether it opened.
    pub fn open_item_menu(&mut self, item_id: f64, x: f64, y: f64) -> bool {
        let Some(it) = self.items.iter().find(|i| i.id == item_id) else {
            return false;
        };
        let Some(def) = self.content.item(&it.def) else {
            return false;
        };
        let edible = it.state == ItemState::Fresh && it.servings > 0.0;
        let note = if it.state == ItemState::Spoiled {
            " (gone off)".to_string()
        } else if it.servings > 1.0 {
            format!(" ({} servings)", it.servings)
        } else {
            String::new()
        };
        let item = |label: &str, index: f64, disabled| MenuItem {
            label: label.to_string(),
            index,
            disabled,
            cost: None,
        };
        self.game.live.menu = Some(MenuState {
            object_id: -1.0,
            item_id: Some(item_id),
            ground: None,
            title: format!("{}{note}", def.label),
            x,
            y,
            items: vec![item("Eat", 0.0, !edible), item("Clear away", 1.0, false)],
        });
        self.play("menu");
        true
    }

    pub fn open_social_menu(&mut self, actor: f64, target: f64, x: f64, y: f64) {
        self.game.live.social_menu = Some(SocialMenuState {
            actor,
            target,
            x,
            y,
            options: None,
        });
        self.play("menu");
        self.push(Effect::SocialOptions { actor, target });
    }

    /// What `Effect::SocialOptions` came to, for the menu still open on `target`.
    pub fn social_options(&mut self, target: f64, options: Result<Vec<SocialOption>, String>) {
        if self.game.live.social_menu.as_ref().map(|m| m.target) != Some(target) {
            return;
        }
        match options {
            Ok(options) => {
                if let Some(menu) = &mut self.game.live.social_menu {
                    menu.options = Some(options);
                }
            }
            Err(_) => self.game.live.social_menu = None,
        }
    }

    /// What a click on the building of lot `plot` chooses (`chosen.ts` `chosenOf`): its lot's place, else a
    /// building of flats, else the lot's house.
    fn chosen_of(&self, plot: f64) -> Option<Chosen> {
        let place = &self.game.place;
        let p = place.plots.get(plot as usize).filter(|_| plot >= 0.0)?;
        let chosen = |kind, title: String| Chosen {
            kind,
            title,
            detail: String::new(),
        };
        // The town's places (`townPlaces`): the town file's own, else one for every public lot.
        let listed = self.world.as_ref().and_then(|w| w.meta.as_ref());
        let listed = listed
            .and_then(|m| m.places.as_ref())
            .filter(|l| !l.is_empty());
        let at = match listed {
            Some(places) => places
                .iter()
                .position(|pl| pl.plot == plot)
                .map(|i| (i, places[i].name.clone())),
            None => place
                .plots
                .iter()
                .filter(|q| q.public)
                .position(|q| q.id == plot)
                .map(|i| (i, p.name.clone())),
        };
        if let Some((i, name)) = at {
            let kind = ChosenKind::Place {
                place: i as f64,
                plot: Some(plot),
            };
            return Some(chosen(kind, name));
        }
        let lots = Lots {
            plots: &place.plots,
            flats: Some(&place.flats),
        };
        if p.kind == Some(client_base::protocol_town::PlotKind::Flats)
            || !flats_in(&lots, p.id).is_empty()
        {
            return Some(chosen(ChosenKind::Flats { plot }, p.name.clone()));
        }
        let households: Vec<PlaceHousehold> = self
            .game
            .people
            .households
            .iter()
            .map(|h| PlaceHousehold {
                name: h.name.clone(),
                plot: h.plot,
            })
            .collect();
        let title = lot_title(p, &households, Some("Empty house"));
        Some(chosen(ChosenKind::Home { plot }, title))
    }

    /// Puts what the eyedropper picked up in hand: a build tool with its look, or another object.
    fn use_picked(&mut self, picked: Option<Picked>) {
        self.game.build.eyedropper = false;
        self.game.build.pick_hint = None;
        let Some(picked) = picked else {
            self.play("error");
            return self.toast(
                "Nothing to pick up there. Point at a wall, a floor or something you can buy.",
            );
        };
        self.play("pick");
        match picked {
            Picked::Tool(tool) => self.set_build_tool(tool),
            Picked::Thing(p) => {
                self.start_placing(&p.def);
                if let Some(held) = self.game.build.placing.clone() {
                    self.game.build.placing = Some(Placing {
                        def: held.def,
                        object_id: held.object_id,
                        ..p
                    });
                }
            }
        }
    }

    /// A click on the picture (not a camera drag).
    pub fn click(&mut self, x: f64, y: f64, seen: &dyn Seen) {
        // (Walk mode: F uses things, a drag looks round.)
        if self.game.live.pause_menu || self.game.people.walking.is_some() {
            return;
        }
        let live = &self.game.live;
        if live.menu.is_some() || live.social_menu.is_some() || live.town_open {
            let live = &mut *self.game.live;
            live.menu = None;
            live.social_menu = None;
            live.town_open = false;
        }
        // (The Land tab's brush takes the press itself: `press`.)
        if self.game.live.mode == GameMode::Create || self.land_tab() {
            return;
        }
        if self.game.live.mode == GameMode::Build {
            let hit = seen.pick(x, y);
            let ground = hit.ground.filter(|g| self.in_lot(*g));
            self.build.pointer(seen, [x, y]);
            if self.build.picking(&self.game) {
                let picked = self.build.pick(ground, hit.object_id, &mut self.game);
                return self.use_picked(picked);
            }
            let held = self.game.build.placing.is_some();
            let refused = self.game.build.place_refused;
            self.build
                .click(hit.ground, hit.object_id, &mut self.game, &mut self.effects);
            if !held && self.game.build.placing.is_some() {
                self.play("pick");
            }
            if self.game.build.place_refused != refused {
                self.play("error");
            }
            // (Stairs picked on another storey take the view there: `showStorey`.)
            if let Some(k) = self.build.take_storey() {
                self.storey_chosen_at = self.now;
                self.set_storey_now(k);
            }
            return;
        }
        // Watching first: a click looks at someone; orders come from their panel (or, with the classic setting,
        // straight away).
        let direct = self.settings.direct_control == DirectControl::Always;
        let people = &self.game.people;
        let actor = if direct {
            Some(people.selected)
        } else {
            people
                .inspected
                .filter(|id| people.player_sims().contains(id))
        };
        let sim = self.sim_at(x, y, seen);
        if let (Some(sim), Some(actor)) = (sim, actor)
            && sim != actor
        {
            return self.open_social_menu(actor, sim, x, y);
        }
        if let Some(sim) = sim {
            if !direct {
                let same = Some(sim) == self.game.people.inspected;
                self.inspect((!same).then_some(sim));
            }
            return;
        }
        let hit = seen.pick(x, y);
        if let Some(item) = hit.item_id {
            self.open_item_menu(item, x, y);
            return;
        }
        if let Some(object) = hit.object_id {
            self.open_menu(object, x, y);
            return;
        }
        // A house or a building past the lot in view: its card (what it is, who is inside) and its pin.
        let building = self.world.as_ref().and_then(|_| seen.building_at(x, y));
        if let Some(chosen) = building.and_then(|plot| self.chosen_of(plot)) {
            self.town_hud.chosen = Some(chosen);
            return;
        }
        // The floor (or the ground): a menu with "Walk here", as an object's has its uses.
        match (actor, hit.ground.filter(|g| self.in_lot(*g))) {
            (Some(sim), Some([gx, gz])) => {
                self.game.live.menu = Some(MenuState {
                    object_id: -1.0,
                    item_id: None,
                    ground: Some(MenuGround { x: gx, z: gz, sim }),
                    title: "Here".to_string(),
                    x,
                    y,
                    items: vec![MenuItem {
                        label: "Walk here".to_string(),
                        index: 0.0,
                        disabled: false,
                        cost: None,
                    }],
                });
                self.play("menu");
            }
            _ if !direct => self.inspect(None),
            _ => {}
        }
    }

    /// The pointer moved over the picture (at most once a frame).
    pub fn hover(&mut self, x: f64, y: f64, seen: &dyn Seen) {
        if self.land_tab() {
            self.hover_tile(None);
            return self.land.hover(x, y, &mut self.game, &mut self.effects);
        }
        let hit = seen.pick(x, y);
        let ground = hit.ground.filter(|g| self.in_lot(*g));
        let tile = ground
            .filter(|_| !self.game.live.pause_menu)
            .map(|g| [g[0].floor(), g[1].floor()]);
        self.hover_tile(tile);
        if self.game.live.mode == GameMode::Build {
            self.build.pointer(seen, [x, y]);
            self.build.hover(
                ground,
                hit.object_id,
                [x, y],
                &mut self.game,
                &mut self.effects,
            );
        }
    }

    fn hover_tile(&mut self, tile: Option<[f64; 2]>) {
        if self.hover != tile {
            self.hover = tile;
            self.push(Effect::HoverTile(tile));
        }
    }

    /// The pointer left the picture.
    pub fn leave(&mut self) {
        self.hover_tile(None);
        self.build.clear_previews(&mut self.game, &mut self.effects);
        self.land.leave(&mut self.game, &mut self.effects);
    }

    /// The left button went down: true takes the gesture (Wall and Remove tools: press, drag, release).
    pub fn press(&mut self, x: f64, y: f64, seen: &dyn Seen) -> bool {
        // The eyedropper picks with a plain click.
        if self.game.live.pause_menu || self.game.live.mode != GameMode::Build {
            return false;
        }
        if self.land_tab() {
            return self.land.press(x, y, &mut self.game, &mut self.effects);
        }
        if self.build.picking(&self.game) {
            return false;
        }
        let ground = seen.pick(x, y).ground.filter(|g| self.in_lot(*g));
        self.build.pointer(seen, [x, y]);
        self.build
            .press(ground, [x, y], &mut self.game, &mut self.effects)
    }

    /// A taken gesture ended; `moved`: the pointer travelled past the click threshold.
    pub fn release(&mut self, x: f64, y: f64, moved: bool, seen: &dyn Seen) {
        if self.land_tab() {
            return self.land.release(&mut self.game, &mut self.effects);
        }
        let ground = seen.pick(x, y).ground.filter(|g| self.in_lot(*g));
        self.build.pointer(seen, [x, y]);
        self.build
            .release(ground, moved, &mut self.game, &mut self.effects);
    }

    /// Alt and Shift as the newest key or pointer event had them (Build mode's eyedropper and free snap).
    pub fn modifiers(&mut self, alt: bool, shift: bool) {
        self.build
            .modifiers(alt, shift, &mut self.game, &mut self.effects);
    }

    /// A right-click: whether it cancelled something.
    pub fn cancel(&mut self) -> bool {
        if self.land_tab() {
            self.land.cancel(&mut self.game, &mut self.effects)
        } else {
            self.build.cancel_drawing(&mut self.game, &mut self.effects)
        }
    }

    /// A taken gesture ended without its release: undone.
    pub fn abort(&mut self) {
        if self.land_tab() {
            self.land.cancel(&mut self.game, &mut self.effects);
        } else {
            self.build.abort_press(&mut self.game, &mut self.effects);
        }
    }
}
