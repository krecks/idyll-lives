//! A street made and given a world: its pad, level, chunks and what moved.

use super::*;

impl Street {
    pub fn new(options: Options) -> Street {
        Street {
            options,
            layout: None,
            focus: NO_FOCUS,
            pad: None,
            wanted: None,
            planned: HashMap::new(),
            drawn: HashMap::new(),
            clock: 0,
            todo: Vec::new(),
            surfaces: Vec::new(),
            slot_keys: HashMap::new(),
            groups: HashMap::new(),
            dirty: HashSet::new(),
            on: HashMap::new(),
            far: HashMap::new(),
            lot_share: None,
            town_models: None,
            town_parts: None,
            fetch: None,
            town_dirty: false,
            model_parts: HashMap::new(),
            model_triangles: HashMap::new(),
            grouped: HashSet::new(),
            model_meshes: HashMap::new(),
            share_key: None,
            swap: Vec::new(),
            spare_regions: Vec::new(),
            near_movers: HashSet::new(),
            lamps: -1.0,
            lights_key: i64::MIN,
            windows_due: false,
            windows_drawn: f64::NEG_INFINITY,
            up: HashMap::new(),
            cut: (0, false, true),
            lot_hidden: false,
            framed: None,
            eye: None,
            join_view: None,
            stats: Stats::default(),
            now: || 0.0,
            far_for: None,
            town_view: false,
            small_hidden: false,
            town_houses: None,
        }
    }

    /// The thread's clock (ms) the stats' times are taken with.
    pub fn set_clock(&mut self, clock: fn() -> f64) {
        self.now = clock;
    }

    pub fn options(&self) -> Options {
        self.options
    }

    /// The town for `world` with lot `focus` in view (`NO_FOCUS`: none): laid out again only when its layout key
    /// changed (with `source()`), else it takes the world. The chunks are looked at again by `plan`.
    pub fn set_world(
        &mut self,
        world: Rc<WorldStructure>,
        focus: f64,
        source: impl FnOnce() -> Source,
    ) {
        self.set_world_keeping(world, focus, source, false, None);
    }

    /// `set_world`; with `keep`, another layout of the same land (New game's stage's edited town) keeps the
    /// chunks planned and drawn: their keys are their contents', so only the chunks the edit changed are planned and
    /// uploaded again. `surface`: the landscape's, solved for this town already, to stand on if laid out again.
    pub fn set_world_keeping(
        &mut self,
        world: Rc<WorldStructure>,
        focus: f64,
        source: impl FnOnce() -> Source,
        keep: bool,
        surface: Option<client_worldgen::built_surface::BuiltSurface<'static>>,
    ) {
        let key = TownStreet::layout_key(&world, Mode::Game);
        match &mut self.layout {
            Some(l) if l.key == key => l.set_world(world),
            _ => {
                // (Another layout: every plan was of the old one, unless kept.)
                if !keep {
                    self.planned.clear();
                    self.drawn.clear();
                    self.dirty.extend(self.groups.keys().copied());
                }
                let previous = if keep { self.layout.take() } else { None };
                self.layout = Some(Layout::new(world, source(), previous, surface));
            }
        }
        self.focus = focus;
        // (Another town kept in place: the focus lot's share made again, the town's gates with it, `lot_share`.)
        if keep {
            self.share_key = None;
        }
        // (The focus lot's pad on the land the town follows: `BuiltSurface::pad_y`, the datum.)
        let world = &self.layout.as_ref().expect("laid out").now;
        let index = world.plots.iter().position(|p| p.id == focus);
        let l = self.layout.as_mut().expect("laid out");
        self.pad = index.and_then(|i| Some(l.town.surface_mut()?.pad_y(i)));
        self.queue();
    }

    /// The land under the town moved (the game's land shaped): the street stands on `surface` from now
    /// on, the landscape's (one surface for the land and what stands on it), and plans again the chunks whose heights
    /// moved. False when it is not the street's (another town's roads, or a town on flat land). The pad the street is
    /// drawn lower by stays the build's, as the ground's datum does.
    pub fn land_moved(
        &mut self,
        surface: client_worldgen::built_surface::BuiltSurface<'static>,
    ) -> bool {
        let moved = self
            .layout
            .as_mut()
            .is_some_and(|l| l.town.land_moved(Some(surface)));
        if moved {
            self.queue();
        }
        moved
    }

    /// The focus lot's pad taken again from the street's surface (the land moved under it):
    /// what the street draws now moved by the change, all but the lot's own share (planned at its own
    /// 0). The pad before and now when it changed.
    pub fn pad_again(&mut self, lot: &mut Lot) -> Option<(f64, f64)> {
        let l = self.layout.as_mut()?;
        let index = l.now.plots.iter().position(|p| p.id == self.focus)?;
        let now = l.town.surface_mut()?.pad_y(index);
        let was = self.pad.unwrap_or(0.0);
        if Some(now) == self.pad {
            return None;
        }
        self.pad = Some(now);
        let dy = (was - now) as f32;
        let mut ids: HashSet<u32> = HashSet::new();
        for on in self
            .on
            .values_mut()
            .chain(self.swap.iter_mut().map(|(_, on)| on))
        {
            ids.extend(&on.added.instances);
            ids.extend(
                on.models
                    .iter()
                    .chain(&on.twins)
                    .flat_map(|(n, f)| n.iter().chain(f)),
            );
            ids.extend(on.glows.iter().chain(&on.pools));
            ids.extend(on.cut.all());
            for at in on.at.iter_mut().flatten() {
                at[1] += dy;
            }
            for s in &mut on.cut.spheres {
                s[1] += dy;
            }
        }
        for far in self.far.values() {
            ids.extend(&far.added.instances);
        }
        if let Some(t) = &self.town_parts {
            ids.extend(&t.added.instances);
        }
        if let Some((_, added, cut)) = self.lot_share.as_mut().and_then(|s| s.gates.as_mut()) {
            ids.extend(&added.instances);
            ids.extend(cut.all());
            for s in &mut cut.spheres {
                s[1] += dy;
            }
        }
        let ids: Vec<u32> = ids.into_iter().collect();
        lot.lift(true, &ids, dy);
        Some((was, now))
    }

    /// Whether the street stands on `surface` (solved the same, its copy being the street's own).
    pub fn stands_on(&self, surface: &client_worldgen::built_surface::BuiltSurface) -> bool {
        self.layout
            .as_ref()
            .and_then(|l| l.town.surface())
            .is_some_and(|s| s.solved_same(surface))
    }

    /// The height (m) the street stands at at (`x`, `z`), on its surface (None: flat land, or not laid out).
    pub fn level_at(&self, x: f64, z: f64) -> Option<f64> {
        self.layout.as_ref()?.town.level_at(x, z)
    }

    /// How many bridge decks the street draws.
    pub fn bridge_count(&self) -> usize {
        self.layout.as_ref().map_or(0, |l| l.town.bridge_count())
    }

    /// The focus lot's pad (m) on the land the town follows (None: flat, or no focus): the datum the street is drawn
    /// lower by, so the lot stands at 0.
    pub fn pad(&self) -> Option<f64> {
        self.pad
    }

    /// The street's frame: the world that much lower (`pad`).
    pub(super) fn lifted(&self) -> [f32; 16] {
        let mut m = IDENTITY;
        m[13] = -self.pad.unwrap_or(0.0) as f32;
        m
    }

    /// Draws only these chunks (None: all of the town's) from the next `plan` on. True when that changed them.
    pub fn set_chunks(&mut self, ids: Option<&[f64]>) -> bool {
        let ids: Option<HashSet<i64>> = ids.map(|l| l.iter().map(|&i| i as i64).collect());
        if ids == self.wanted {
            return false;
        }
        self.wanted = ids;
        self.queue();
        true
    }

    /// Whether the chunks are streamed (some are not drawn in full).
    pub fn streamed(&self) -> bool {
        self.wanted.is_some()
    }
}
