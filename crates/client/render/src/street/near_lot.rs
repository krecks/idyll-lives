//! The viewed lot's share of the street: the far LOD, its fences and swinging gates.

use super::*;

impl Street {
    /// The far LOD: the houses of the chunks not drawn in full, one mesh a group, made again where that changed.
    pub(super) fn far_lod(&mut self, lot: &mut Lot, gpu: &Gpu) {
        let Some(layout) = &mut self.layout else {
            return;
        };
        let mut wanted: Vec<i64> = self.wanted.iter().flatten().copied().collect();
        wanted.sort_unstable();
        let made_for = Some((wanted, self.focus, Rc::as_ptr(&layout.now) as usize));
        if made_for == self.far_for && lot.has_side() {
            return;
        }
        self.far_for = made_for;
        // The far chunks' keys by group first; a group's mesh made again only where they changed.
        let mut keys: HashMap<i64, Vec<(i64, String)>> = HashMap::new();
        if let Some(wanted) = &self.wanted {
            let mut all: Vec<i64> = layout
                .town
                .chunk_ids()
                .into_iter()
                .map(|i| i as i64)
                .collect();
            all.sort_unstable();
            for id in all.into_iter().filter(|id| !wanted.contains(id)) {
                if let Some((key, _)) = layout.town.far_chunk(id as f64, self.focus) {
                    keys.entry(group_of(id as f64) as i64)
                        .or_default()
                        .push((id, key));
                }
            }
        }
        let joined = |list: &[(i64, String)]| {
            list.iter()
                .map(|(_, k)| k.as_str())
                .collect::<Vec<_>>()
                .join("|")
        };
        let old: Vec<i64> = self.far.keys().copied().collect();
        for g in old {
            let same = keys.get(&g).is_some_and(|l| joined(l) == self.far[&g].key);
            if !same && let Some(f) = self.far.remove(&g) {
                lot.side_remove(f.region, f.added);
                self.spare_regions.push(f.region);
            }
        }
        let plain = self.slot_keys.get(PLAIN).copied().unwrap_or(0);
        for (g, list) in keys {
            if self.far.contains_key(&g) {
                continue;
            }
            let Some(layout) = &mut self.layout else {
                return;
            };
            let parts: Vec<Part> = list
                .iter()
                .filter_map(|(id, _)| {
                    part_of(
                        layout.town.far_chunk(*id as f64, self.focus)?.1,
                        Kind::Opaque,
                        plain,
                        true,
                        1.0,
                    )
                })
                .collect();
            let Some(part) = merge(&parts.iter().collect::<Vec<_>>()) else {
                continue;
            };
            let (cx, cz) = chunk_coords(g as f64);
            let centre = [(cx + 0.5) * SUPERCHUNK, (cz + 0.5) * SUPERCHUNK];
            let region = self.region(lot, gpu, centre);
            let m = self.lifted();
            if let Some(added) =
                lot.side_add(gpu, region, &[part], &m, flags::SHOWN | flags::NO_LAMPS)
            {
                let key = joined(&list);
                self.far.insert(
                    g,
                    FarGroup {
                        key,
                        region,
                        added,
                        centre,
                        shown: true,
                    },
                );
            }
        }
        // (Chosen by distance at the next `frame`.)
        self.framed = None;
    }

    /// The viewed lot's own share (its garage, porch and their lamps), drawn again when its plan changed.
    pub(super) fn lot_share(&mut self, lot: &mut Lot, gpu: &Gpu) {
        let chunk = self
            .layout
            .as_ref()
            .and_then(|l| l.town.focus_chunk(self.focus));
        let key = chunk
            .and_then(|c| self.drawn.get(&(c as i64)))
            .map(|k| format!("{}|{k}", self.focus));
        if key == self.share_key && (self.lot_share.is_some() || key.is_none()) {
            return;
        }
        self.share_key = key;
        if let Some(l) = self.lot_share.take() {
            lot.side_remove(l.region, l.added);
            self.spare_regions.push(l.region);
            if let Some((region, added, ..)) = l.gates {
                lot.side_remove(region, added);
                self.spare_regions.push(region);
            }
        }
        let Some(chunk) = chunk else {
            return;
        };
        let id = chunk as i64;
        let Some(share) = self
            .drawn
            .get(&id)
            .and_then(|key| self.planned.get(&id)?.iter().find(|p| &p.key == key))
            .and_then(|p| p.lot.as_ref())
        else {
            return;
        };
        // (Each with its flags: the casting kinds cast where the street does.)
        let cast = name_flags(if self.options.shadows { "|cast" } else { "" });
        let flagged = |parts: Vec<Part>| -> Vec<(Part, u32)> {
            parts
                .into_iter()
                .map(|p| {
                    let f = if p.kind.casts() { cast } else { name_flags("") };
                    (p, f)
                })
                .collect()
        };
        let (mut parts, porches): (Vec<Part>, Vec<(u32, Vec<Part>)>) = (
            share.parts.clone(),
            share.porches.iter().map(|(l, p)| (*l, p.clone())).collect(),
        );
        let ground: Vec<(Part, u32)> = share.ground.clone();
        let (fences, hedges) = self.lot_fences();
        // (The lot's fences last of its parts: their mesh is the last made.)
        let mut ours = fences
            .as_ref()
            .map_or_else(Vec::new, |(part, leaves)| Swing::of(leaves.clone(), part));
        parts.extend(fences.map(|(part, _)| part));
        // The other lots' gates (the chunks leave every gate to the game), shut, on their
        // lots' pads in the street's frame; a `CULL_CELL` square at a time from near (`cut`: the squares are runs of
        // the whole mesh's triangles, so a leaf's vertices written swing both).
        let mut swings = Vec::new();
        let gates = self.town_gates().and_then(|(part, leaves)| {
            let theirs = Swing::of(leaves, &part);
            let region = lot.side(gpu).draws.add_region([0.0, 0.0, 0.0, 1e6]);
            let m = self.lifted();
            let up = add_parts(lot, gpu, region, flagged(vec![part]), true, false, &m)?;
            let mesh = *up.added.meshes.first()?;
            swings.extend(theirs.into_iter().map(|s| Swing { mesh, ..s }));
            let mut cut = up.cut;
            cut.choose(self.join_view.as_ref(), JOIN_GATES);
            cut.set(lot);
            Some((region, up.added, cut))
        });
        let (cx, cz) = chunk_coords(chunk);
        let region = self.region(lot, gpu, [(cx + 0.5) * CHUNK, (cz + 0.5) * CHUNK]);
        // (Planned at the lot's own 0: not lowered.)
        let Some(Up {
            mut added,
            mut glows,
            mut pools,
            ..
        }) = add_parts(lot, gpu, region, flagged(parts), false, false, &IDENTITY)
        else {
            return;
        };
        if let Some(&mesh) = added.meshes.last() {
            swings.extend(ours.drain(..).map(|s| Swing { mesh, ..s }));
        }
        // (The lot's hedges: the hedge model's copies, as the groups place theirs, but in full on Low too: the garden's
        // decor, `LOT_HEDGE`.)
        if !hedges.is_empty()
            && let Some((near, _)) = (self.model_meshes(lot, gpu, LOT_HEDGE))
                .or_else(|| self.model_meshes(lot, gpu, FOLIAGE[HEDGE]))
        {
            // (They cast as the garden's decor does, on every preset: not the street's shadows.)
            let f = flags::SHOWN | flags::NO_LAMPS | flags::CASTS_SUN;
            added
                .instances
                .extend(lot.side_place(gpu, region, &near, &hedges, f));
        }
        // (Its ground in the street's frame, lowered as the chunks' ground is.)
        if let Some(up) = add_parts(lot, gpu, region, ground, false, false, &self.lifted()) {
            added.meshes.extend(up.added.meshes);
            added.instances.extend(up.added.instances);
        }
        let mut lamps = Vec::new();
        for (look, p) in porches {
            if let Some(up) = add_parts(lot, gpu, region, flagged(p), false, false, &IDENTITY) {
                lamps.push((look, up.added.instances.clone()));
                glows.extend(up.glows);
                pools.extend(up.pools);
                added.meshes.extend(up.added.meshes);
                added.instances.extend(up.added.instances);
            }
        }
        self.lot_share = Some(LotOnGpu {
            region,
            added,
            gates,
            glows,
            pools,
            porches: lamps,
            swings,
        });
        let (bits, down, whole) = self.cut;
        self.cut_lot(lot, bits, down, whole);
        if self.lot_hidden {
            self.show_lot(lot, false);
        }
    }

    /// Shows or hides the viewed lot's own share: it stands on the lot's ground, hidden while its basement
    /// is in view; shown again as the cutaway has it.
    pub fn show_lot(&mut self, lot: &mut Lot, on: bool) {
        self.lot_hidden = !on;
        let Some(l) = &self.lot_share else { return };
        if on {
            lot.side_hidden(&l.added.instances, false);
            let (bits, down, whole) = self.cut;
            self.cut_lot(lot, bits, down, whole);
        } else {
            lot.side_hidden(&l.added.instances, true);
        }
    }

    /// The viewed lot's own fences as the lot layer builds them (the fences shown inside the plot, posts left out at
    /// walls, gates shut) and its hedges' copies: the street's chunks leave both to the lot (`fence_key`).
    fn lot_fences(&self) -> (Option<Gated>, Vec<[f32; 16]>) {
        let Some((list, part)) = self.fences_planned(true) else {
            return (None, Vec::new());
        };
        let l = self.layout.as_ref().expect("planned");
        let walls = wall_corners(l.now.walls.iter().map(|w| (w.axis, w.x, w.z)));
        let hedges = fence_hedges(
            &list,
            &l._owned.fence_styles,
            Some(&|x, z| has_corner(&walls, x, z)),
        )
        .iter()
        .map(|h| {
            // (The viewed lot draws a hedge at one scale every way.)
            let mut m = [0.0f32; 16];
            instance_matrix(&Inst { sy: h.s, ..*h }, false, &mut m);
            m
        })
        .collect();
        (part, hedges)
    }

    /// The other lots' gates (the fences shown outside the plot that are gates, on the pads).
    fn town_gates(&self) -> Option<Gated> {
        self.fences_planned(false)?.1
    }

    /// The shown fences inside the focus lot (`ours`), or the gates outside it, and their mesh in the plain finish:
    /// posts left out at walls, gates shut, the gates outside on the street's levels.
    fn fences_planned(&self, ours: bool) -> Option<(Vec<FenceEdge>, Option<Gated>)> {
        let l = self.layout.as_ref()?;
        let (world, styles) = (&*l.now, &l._owned.fence_styles);
        let p = world.plots.iter().find(|p| p.id == self.focus);
        if ours && p.is_none() {
            return None;
        }
        let end = |on: bool| if on { 1.0 } else { 0.0 };
        let on_lot = |f: &FenceEdge| {
            p.is_some_and(|p| {
                f.x >= p.x
                    && f.z >= p.z
                    && f.x + end(f.axis == Axis::H) <= p.x + p.w
                    && f.z + end(f.axis == Axis::V) <= p.z + p.d
            })
        };
        let list: Vec<_> = shown_fences(world, styles)
            .into_iter()
            .filter(|f| {
                if ours {
                    on_lot(f)
                } else {
                    f.kind == FenceKind::Gate && !on_lot(f)
                }
            })
            .collect();
        let walls = wall_corners(world.walls.iter().map(|w| (w.axis, w.x, w.z)));
        let wall_at = |x: f64, z: f64| has_corner(&walls, x, z);
        let level = |x: f64, z: f64| l.town.level_at(x, z).unwrap_or(0.0);
        let ground: Option<&dyn Fn(f64, f64) -> f64> =
            if ours || l.town.level_at(0.0, 0.0).is_none() {
                None
            } else {
                Some(&level)
            };
        let plain = self.slot_keys.get(PLAIN).copied().unwrap_or(0);
        let part = plan_fences(&list, styles, false, Some(&wall_at), ground)
            .and_then(|f| Some((part_of(&f.geo, Kind::Opaque, plain, true, 1.0)?, f.gates)));
        Some((list, part))
    }

    /// The gates' leaves, the lot's own and the other lots': each opens only for someone going
    /// through it (`going_through`: not for someone walking past), away from them, and swings back once they are
    /// through, `DOOR_SWING` s a swing at speed 1 (quicker with the game's `rate`, up to 10×). `movers`: the
    /// residents on the move (`doors::MOVER` floats each), `dt` the frame's seconds; the hands put out to a leaf
    /// into `hand` (per resident row), a leaf opening or falling shut into `heard`. A leaf
    /// that moved has its vertices written again in its mesh. Whether any moved.
    #[allow(clippy::too_many_arguments)]
    pub fn swing_gates(
        &mut self,
        lot: &mut Lot,
        gpu: &Gpu,
        movers: &[f64],
        rate: f64,
        dt: f64,
        hand: &mut [f32],
        heard: &mut Vec<client_base::render_types::DoorSound>,
    ) -> bool {
        use client_scene::doors::{self, anyone_near, door_cell, door_lead, mover_cells};
        let Some(l) = self.lot_share.as_mut().filter(|l| !l.swings.is_empty()) else {
            return false;
        };
        let lead = door_lead(rate);
        let step = (dt / doors::DOOR_SWING * rate.clamp(1.0, 10.0)).min(1.0);
        let size = door_cell(lead);
        mover_cells(movers, size, &mut self.near_movers);
        let mut swung = false;
        for s in &mut l.swings {
            let [cx, cz] = s.leaf.centre;
            if s.open == 0.0 && !anyone_near(&self.near_movers, size, cx, cz) {
                continue;
            }
            if !s.step(movers, lead, step, hand, heard) {
                continue;
            }
            let (pos, nor) = swung_gate(&s.leaf, smooth(s.open), s.towards);
            let v: Vec<Vertex> = (s.made.iter().enumerate())
                .map(|(i, m)| Vertex {
                    position: [pos[i * 3], pos[i * 3 + 1], pos[i * 3 + 2]],
                    normal: [
                        snorm(f64::from(nor[i * 3])),
                        snorm(f64::from(nor[i * 3 + 1])),
                        snorm(f64::from(nor[i * 3 + 2])),
                    ],
                    ..*m
                })
                .collect();
            lot.side_rewrite(gpu, s.mesh, s.leaf.first as u32, &v);
            swung = true;
        }
        // (A leaf casts the sun's shadow: the still casters' picture again, at the shadow rate.)
        if swung {
            lot.sun.moved(false);
        }
        swung
    }

    /// The cutaway (the look bits it drops walls for, or all walls `down`; none of it `whole`, as under an upper
    /// storey in view): the viewed lot's porch lamps go with their wall, as the porch's canopy does in the shader; its
    /// pools only at night, and none while the lot's share is hidden (`show_lot`: `set_light` shows every pool at
    /// nightfall, the lot's over the basement's pit too).
    pub fn cut_lot(&mut self, lot: &mut Lot, bits: u32, down: bool, whole: bool) {
        self.cut = (bits, down, whole);
        // (Whole: its canopies and garage stand whole in the shader too.)
        if let Some(l) = &self.lot_share {
            let ids = l.added.instances.iter().map(|&id| (id, whole));
            lot.side_flags(ids, crate::rooms::flags::WALLS_UP);
        }
        let night = self.lamps > 0.3;
        if let Some(l) = self.lot_share.as_ref().filter(|_| self.lot_hidden) {
            lot.side_hidden(&l.pools, true);
        }
        if let Some(l) = self.lot_share.as_ref().filter(|_| !self.lot_hidden) {
            lot.side_hidden(&l.pools, !night);
            for (look, ids) in &l.porches {
                let gone = !whole && (down || bits & look != 0);
                let lit: Vec<u32> = ids
                    .iter()
                    .copied()
                    .filter(|i| !l.pools.contains(i))
                    .collect();
                lot.side_hidden(&lit, gone);
                let pools: Vec<u32> = ids
                    .iter()
                    .copied()
                    .filter(|i| l.pools.contains(i))
                    .collect();
                lot.side_hidden(&pools, gone || !night);
            }
        }
    }
}
