//! The layout's height field: setting it, the edits settled into it and the cover measured on it.

use super::*;

impl<'w> LandscapeLayout<'w> {
    /// Draws the land from `land` from now on (the brushes change it in place, then `land_changed`); None: from the
    /// world's own (`meta.land`) if it has one, else from the landscape.
    pub fn set_land(&mut self, land: Option<Land>) {
        self.field_own = None;
        self.surface = None;
        self.stale = None;
        self.wet_sd = None;
        self.edge_wet = None;
        self.edge_rims = None;
        self.cover_seen = None;
        self.field_zones = None;
        if land.is_some()
            || self
                .laid_out
                .meta
                .as_ref()
                .is_some_and(|m| m.land.is_some())
        {
            self.adopt_land(land);
        }
        self.land_version += 1;
    }

    /// The samples in `rect` of the height field changed (a stroke done): its water's edge, its highest point and the
    /// zones of the cover kinds that changed made again; on a land its town follows, the surface solved again, the
    /// land it grades drawn from it again (the samples it changed join `rect`'s).
    pub fn land_changed(&mut self, rect: LandRect, solved: bool) -> LandRect {
        if self.height_field().is_none() {
            return rect;
        }
        let mut out = rect;
        if !solved {
            let plots = self.laid_out.plots.len();
            let settled = self.settled.take();
            if let Some(surface) = self.surface.as_mut() {
                let change = settled.unwrap_or_else(|| surface.update(&rect));
                self.built_moved = !change.roads.is_empty() || !change.plots.is_empty();
                self.stale = None;
                self.terrain_field = Some(lots_filled(surface, plots));
                if let Some(m) = change.rect {
                    out = LandRect {
                        i0: rect.i0.min(m.i0),
                        j0: rect.j0.min(m.j0),
                        i1: rect.i1.max(m.i1),
                        j1: rect.j1.max(m.j1),
                    };
                }
            }
        }
        self.measure_land(Some(rect));
        self.land_version += 1;
        out
    }

    /// An earth stroke done over the samples in `rect`, on a land its town follows: the land settled under what is
    /// built, its surface solved for it (kept for the `land_changed` that follows). Says the samples it changed besides
    /// `rect`'s (None: none, or no town on the land).
    pub fn settle_land(&mut self, rect: LandRect, before: Option<&[i16]>) -> Option<LandRect> {
        let surface = self.surface.as_mut()?;
        let (more, change) = surface.settle_cuts(&rect, SETTLE_PASSES, before);
        self.settled = Some(change);
        more
    }

    /// `settle_land` done elsewhere on the same world (the game's editor settles on a surface of its own, `surface`, solved
    /// for the land as settled; `change`: what it moved): taken on with this landscape's own land, kept for the
    /// `land_changed` that follows, so the stroke's surface is solved once.
    pub fn take_settled(&mut self, mut surface: BuiltSurface<'w>, change: SurfaceChange) {
        let Some(own) = self.surface.as_mut() else {
            return;
        };
        std::mem::swap(&mut surface.land, &mut own.land);
        *own = surface;
        self.settled = Some(change);
    }

    /// The samples in `rect` changed under a stroke still going (a brush's stamp): drawn from the field as it is there
    /// until the stroke is done and the surface is solved again.
    pub fn land_stamped(&mut self, rect: LandRect) {
        if self.surface.is_none() {
            return;
        }
        self.stale = Some(match self.stale {
            Some(s) => LandRect {
                i0: s.i0.min(rect.i0),
                j0: s.j0.min(rect.j0),
                i1: s.i1.max(rect.i1),
                j1: s.j1.max(rect.j1),
            },
            None => rect,
        });
    }

    /// A height field taken on (None: the world's own, `meta.land`): its water, top and zones, and on a land its town
    /// follows the surface its town stands on.
    pub(super) fn adopt_land(&mut self, land: Option<Land>) {
        let world = self.laid_out;
        match land {
            Some(l) if l.seeded == "follow" => {
                self.surface = surface_of(world, Some(l));
                self.field_own = None;
            }
            Some(l) => {
                self.surface = None;
                self.field_own = Some(l);
            }
            None => {
                self.surface = surface_of(world, None);
                self.field_own = match (
                    &self.surface,
                    world.meta.as_ref().and_then(|m| m.land.as_ref()),
                ) {
                    (None, Some(file)) => Some(decode_land(file)),
                    _ => None,
                };
            }
        }
        self.stale = None;
        self.terrain_field = self
            .surface
            .as_ref()
            .map(|s| lots_filled(s, world.plots.len()));
        self.cover_seen = None;
        // (The land `relayout` measured before, the same: its measures again, as `measure_land` would make them.)
        match self.measured.take() {
            Some((f, built, m))
                if built == self.built.is_some() && self.height_field() == Some(&f) =>
            {
                (self.wet_sd, self.edge_wet, self.edge_rims) = (m.wet_sd, m.edge_wet, m.edge_rims);
                (self.exits, self.round) = (m.exits, m.round);
                (self.field_water, self.field_top) = (m.field_water, m.field_top);
                (self.cover_seen, self.field_zones) = (m.cover_seen, m.field_zones);
            }
            _ => self.measure_land(None),
        }
    }

    /// The land (m) inside the world as its terrain draws it: `terrain_field`, or the field's where a stroke still
    /// going changed it, or the field's.
    pub(super) fn field_at(&self, x: f64, z: f64) -> f64 {
        let field = self.height_field().expect("a height field");
        if let Some(t) = &self.terrain_field {
            let fresh = match self.stale {
                None => true,
                Some(r) => {
                    x < (r.i0 - 1.0) * LAND_CELL
                        || z < (r.j0 - 1.0) * LAND_CELL
                        || x > r.i1 * LAND_CELL
                        || z > r.j1 * LAND_CELL
                }
            };
            if fresh {
                return between(t, field.cols, field.rows, x, z);
            }
        }
        land_height(field, x, z)
    }

    /// The height field's water, top and (a big world's) zones from its cover: the cover kinds changed in `rect`, or all.
    fn measure_land(&mut self, rect: Option<LandRect>) {
        let land = self.height_field().expect("a height field");
        let wet_sd = wet_distance(land);
        let edge_wet = edge_water(land, END_REACH);
        let edge_rims = sea_rims(land, wet_sd.as_deref());
        let mut exits = land_exits(land, EXIT_MOST);
        exits.extend(sea_ways(land));
        let field_water = land_water(land);
        let field_top = land_top(land);
        let cover = land.cover.clone();
        let cols = land.cols;
        // (The zones made again only when the cover changed: a mask a kind.)
        let mut masks: Option<Vec<(ZoneKind, Vec<u8>)>> = None;
        if self.built.is_some() {
            let seen = self.cover_seen.as_ref();
            let mut changed: HashSet<u8> = HashSet::new();
            let mut skip = false;
            if let (Some(seen), Some(rect)) = (seen, rect) {
                if seen.len() == cover.len() {
                    let cw = ((cols * LAND_CELL) / COVER_CELL).ceil();
                    let cd = cover.len() as f64 / cw;
                    let ci0 = 0f64.max(((rect.i0 * LAND_CELL) / COVER_CELL).floor() - 1.0);
                    let cj0 = 0f64.max(((rect.j0 * LAND_CELL) / COVER_CELL).floor() - 1.0);
                    let ci1 = cw.min(((rect.i1 * LAND_CELL) / COVER_CELL).ceil() + 1.0);
                    let cj1 = cd.min(((rect.j1 * LAND_CELL) / COVER_CELL).ceil() + 1.0);
                    let mut j = cj0;
                    while j < cj1 {
                        let mut i = ci0;
                        while i < ci1 {
                            let k = (j * cw + i) as usize;
                            if seen[k] != cover[k] {
                                changed.insert(seen[k]);
                                changed.insert(cover[k]);
                            }
                            i += 1.0;
                        }
                        j += 1.0;
                    }
                    skip = changed.is_empty();
                }
            }
            if !skip {
                let partial = seen.is_some_and(|s| s.len() == cover.len()) && rect.is_some();
                let gw = 1f64.max((self.w / ZONE_CELL).ceil());
                let gd = 1f64.max((self.d / ZONE_CELL).ceil());
                let mut list = Vec::new();
                for (kind, value) in COVER_ZONES {
                    if partial && !changed.contains(&value) && self.field_zones.is_some() {
                        continue;
                    }
                    let mut mask = vec![0u8; (gw * gd) as usize];
                    for j in 0..gd as usize {
                        for i in 0..gw as usize {
                            if cover_at(
                                land,
                                (i as f64 + 0.5) * ZONE_CELL,
                                (j as f64 + 0.5) * ZONE_CELL,
                            ) == value
                            {
                                mask[j * gw as usize + i] = 1;
                            }
                        }
                    }
                    list.push((kind, mask));
                }
                masks = Some(list);
            }
        }
        self.wet_sd = wet_sd;
        self.edge_wet = edge_wet;
        self.edge_rims = edge_rims;
        self.exits = exits;
        self.round = OnceCell::new();
        self.field_water = field_water;
        self.field_top = field_top;
        if let Some(masks) = masks {
            self.cover_seen = Some(cover);
            match self.field_zones.as_mut() {
                Some(z) => {
                    for (kind, mask) in &masks {
                        z.set_mask(*kind, mask);
                    }
                }
                None => {
                    let refs: Vec<(ZoneKind, &[u8])> =
                        masks.iter().map(|(k, m)| (*k, m.as_slice())).collect();
                    self.field_zones =
                        Some(ZoneField::new(self.zone_list, self.w, self.d, Some(&refs)));
                }
            }
        }
    }

    /// What covers the ground at (x, z) (`COVER`): the height field's cover, else the zones' (fields, then woods, then
    /// meadows).
    pub fn cover_at(&self, x: f64, z: f64) -> u8 {
        if let Some(f) = self.height_field() {
            return cover_at(f, x, z);
        }
        let Some(zones) = &self.zones_today else {
            return COVER.open;
        };
        if zones.edge(ZoneKind::Fields, x, z) > 0.0 {
            COVER.fields
        } else if zones.edge(ZoneKind::Woods, x, z) > 0.0 {
            COVER.woods
        } else if zones.edge(ZoneKind::Meadow, x, z) > 0.0 {
            COVER.meadow
        } else {
            COVER.open
        }
    }

    /// The height the rock, the snow and the treeline go by.
    pub(super) fn peaks(&self) -> f64 {
        let top = self.land.mountains.unwrap_or(0.0);
        if self.height_field().is_some() && self.field_top > LAND_PEAKS {
            top.max(self.field_top)
        } else {
            top
        }
    }
}
