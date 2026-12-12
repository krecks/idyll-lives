//! The storey in view: what is shown, hidden and lidded as it changes.

use super::*;

impl LotView {
    /// The storey the lot is drawn with: the session's, of those `world` has (the basement's in a world with them).
    pub(super) fn storey(&self, world: &World) -> f64 {
        let top = world.storeys.unwrap_or(1.0) - 1.0;
        let asked = self.game.as_ref().filter(|_| !self.build.staged());
        let lowest = client_base::storeys::lowest_storey(world.basement);
        asked.map_or(0.0, |g| g.storey).clamp(lowest, top.max(0.0))
    }

    /// Storey `storey` in view: the house's storeys not shown and their
    /// things out of sight (with the basement in view, all but the basement and its pit: the ground storey, its
    /// garden's share of the street), the rooms and the lights those of the storeys shown, the items, the picks and
    /// Build mode's previews on it; the ground dug away over the pit, or from the ground up over the stairs down (the
    /// plants, cars and rides left out standing on it out of sight with it), and the light underground. Nothing is
    /// built: the lot has every storey.
    pub(super) fn show_storey(&mut self, storey: f64, renderer: &mut Renderer) {
        let (true, Some(view)) = (self.lot.is_some(), self.view.as_mut()) else {
            return;
        };
        view.storey = storey;
        self.storey_shown = Some(storey);
        self.veil_storeys();
        let (Some(lot), Some(view)) = (self.lot.as_mut(), self.view.as_mut()) else {
            return;
        };
        if let Some(street) = &self.street {
            street.borrow_mut().show_lot(lot, storey >= 0.0);
        }
        if let (Some(c), Some(items), Some(content)) =
            (&mut self.contents, &self.items, &self.content)
        {
            c.set_items(lot, items, content, view);
        }
        // (Of the world the lot was made of.)
        if let Some(world) = self.build.world() {
            let dug = dig_rect(&world, view.plot, storey, self.content.as_deref());
            lot.set_dig(dug, storey < 0.0);
            if let Some(plants) = &mut self.plants {
                plants.dig(lot, dug);
            }
            // (The cars and the rides left out standing on it go with it too, as the garden's things do.)
            self.cars.poses.hidden = dug.map(|r| r.map(f64::from));
            if let Some(c) = &mut self.contents {
                c.dig(lot, dug);
            }
            let dark = house::dark(&world, view.plot, storey).1;
            lot.set_rooms(
                &renderer.gpu,
                Some(&lot_rooms(&world, view.plot, storey)),
                dark,
            );
            if let (Some(state), Some(content)) = (&mut self.lamps, &self.content) {
                state.placed = lot_lamps(&world, view.plot, storey, content, &view.closed);
                state.levels.set_dimmed(state.placed.dimmed.clone());
                state.order.clear();
                // (The glows again: a storey down to the basement or up from it lights them by day or not.)
                state.night = None;
                state.dirty = true;
            }
        }
        self.build.set_view(view.clone());
        if self.lot_handed {
            self.hide_lot(renderer);
        }
        renderer.gate.scene_changed();
    }

    /// The lot in view's own drawing out of sight (`lot_handed`: the street draws that lot as any other): its house and
    /// garden, its things, its share of the street, its rooms and lights.
    fn hide_lot(&mut self, renderer: &mut Renderer) {
        let Some(lot) = self.lot.as_mut() else { return };
        for &(placement, _) in &self.storeys {
            lot.set_veiled(placement, true);
        }
        if let Some(street) = &self.street {
            street.borrow_mut().show_lot(lot, false);
        }
        if let Some(c) = &self.contents {
            c.set_storey(lot, f64::NEG_INFINITY);
        }
        lot.set_rooms(&renderer.gpu, None, None);
        if let Some(state) = &mut self.lamps {
            state.placed = LotLamps::none();
            state.levels.set_dimmed(HashSet::new());
            state.order.clear();
            state.night = None;
            state.dirty = true;
        }
        renderer.gate.scene_changed();
    }

    /// The parts of the building on `plot` the session's rule keeps closed now (`mayOpenNow(plot, false)`: the
    /// home's flat opens, the place under it not unless visited); none without a game.
    pub(super) fn closed_now(
        &self,
        world: &World,
        plot: [f64; 4],
    ) -> Vec<client_scene::flat_lids::ClosedPart> {
        self.game.as_ref().map_or_else(Vec::new, |g| {
            closed_parts(world, plot, &|p| g.session.may_open_now(p, false))
        })
    }

    /// The lids at the walls' height: with the walls cut away or down on the cut walls' stub,
    /// with them up at the top of their storey (those under the storey in view just under their floor, so none shows
    /// through it, whatever the wall mode: their walls stand whole).
    pub(super) fn place_lids(
        lot: &mut Lot,
        (lids, at): (&[(usize, f64)], &mut LidsAt),
        storey: Option<f64>,
        whole: bool,
        low: bool,
    ) {
        let Some(storey) = storey else {
            return;
        };
        let upto = if whole && storey >= 0.0 {
            house::ROOF
        } else {
            storey
        };
        if lids.is_empty() || *at == Some((low, upto)) {
            return;
        }
        *at = Some((low, upto));
        for &(placement, k) in lids {
            let y = if low && !client_base::storeys::walls_up(k, storey) {
                f64::from(client_render::rooms::WALL_STUB) - WALL_HEIGHT
            } else if k == upto {
                0.0
            } else {
                -client_scene::flat_lids::LID_THICK - 0.02
            };
            let mut m = IDENTITY.map(|v| v as f32);
            m[13] = y as f32;
            lot.set_placement(placement, &m);
        }
    }

    /// The house's storeys and their things out of sight but the storey shown and those under it, or with the house
    /// drawn whole (`whole`) every storey from the ground up and its roofs, the things in its rooms out of sight.
    fn veil_storeys(&mut self) {
        let (Some(lot), Some(storey)) = (self.lot.as_mut(), self.storey_shown) else {
            return;
        };
        let upto = if self.whole && storey >= 0.0 {
            house::ROOF
        } else {
            storey
        };
        for &(placement, k) in &self.storeys {
            lot.set_veiled(placement, !storey_shown(k, upto));
            // (The storeys under the one in view stand whole: only that one is cut away or down.)
            let up = client_base::storeys::walls_up(k, storey);
            lot.set_placement_flag(placement, client_render::rooms::flags::WALLS_UP, up);
        }
        if self.roof_up && upto != house::ROOF {
            for &(placement, k) in &self.roofs {
                lot.set_veiled(placement, !storey_shown(k, storey));
            }
        }
        if let Some(c) = &mut self.contents {
            c.whole = self.whole && storey >= 0.0;
            c.set_storey(lot, upto);
        }
    }

    /// The storey in view shown, and the house stood whole or its roofs put up as the camera asks.
    pub(super) fn storey_frame(&mut self, renderer: &mut Renderer) {
        // The storey the session has in view, on a lot just made and when it changes.
        if let Some(storey) = self.world.as_ref().map(|w| self.storey(w))
            && self.storey_shown != Some(storey)
        {
            self.show_storey(storey, renderer);
        }
        // From the town view (past `TOWN_FROM`) the house in view stands whole, its walls up and its roof on, like the
        // houses round it, the things in its rooms out of sight.
        let whole = self.town.1 > TOWN_FROM;
        // (The roofs over the storeys in view with the walls up, the camera past `ROOF_MIN_DISTANCE` or a walker's eyes
        // under it.)
        let roof_up = (self.town.1 > ROOF_MIN_DISTANCE || self.play.walking())
            && self.game.as_ref().is_some_and(|g| g.walls == WallMode::Up);
        if whole != self.whole || roof_up != self.roof_up {
            (self.whole, self.roof_up) = (whole, roof_up);
            self.veil_storeys();
            renderer.gate.scene_changed();
        }
    }
}
