//! The side core: parts added, moved, hidden and tinted beside the lot's own, and what it census.

use super::*;

impl Lot {
    /// A template's `parts` added in play at `m` with `flags` (Build mode's previews built for real, the thing in
    /// hand): their meshes and instances, made with the lot's material slots (`slot` in the vertices). None when
    /// there is no room left.
    pub fn add(&mut self, gpu: &Gpu, parts: &[Part], m: &[f32; 16], flags: u32) -> Option<Added> {
        let added = add_parts(&mut self.core, gpu, self.region, parts, m, flags);
        self.drawn = None;
        added
    }

    /// What `add` added, gone.
    pub fn remove(&mut self, added: Added) {
        remove_parts(&mut self.core, self.region, added);
        self.drawn = None;
    }

    /// The side core: what outlives a lot (the street's draw groups), in regions of its own, drawn in the
    /// lot's passes with the lot's material slots and handed to the next lot with the picture (`into_parts`). Made
    /// on first use.
    pub fn side(&mut self, gpu: &Gpu) -> &mut Core {
        self.side_with(gpu, [1 << 20, 3 << 20, 4096])
    }

    /// `side`, made (if it is not yet) with room for `[vertices, indices, instances]`: what its owner will put in it,
    /// so its buffers seldom grow (a buffer grown makes every bundle of the side core recorded again).
    pub fn side_with(&mut self, gpu: &Gpu, [vertices, indices, instances]: [u32; 3]) -> &mut Core {
        self.drawn = None;
        let steps = &self.cull_steps;
        self.side.get_or_insert_with(|| {
            let mut side = Core::with(
                gpu,
                &Config {
                    views: VIEWS as u32,
                    // (Drawn in every phase of the lot's passes, as the core: with fewer, a later phase indexed the next view's bundles,
                    // past the end at the last mirror.)
                    phases: PHASES as u32,
                    cluster_tris: CLUSTER_TRIS,
                    vertices,
                    indices,
                    instances,
                    first_instance: None,
                },
                cull::Cull::with(&gpu.device, VIEWS as u32, steps.clone()),
            );
            side.draws.share(PRE, MAIN);
            side
        })
    }

    /// The side core's generation (bumped when a buffer of it grows: every bundle of it is recorded again) and its
    /// GPU bytes (geometry, the rest), for the bench.
    pub fn side_stats(&self) -> Option<(u32, (u64, u64))> {
        self.side.as_ref().map(|s| (s.generation(), s.bytes()))
    }

    /// The bench's census of the draw commands: every view's commands as its bundles were last recorded, each as
    /// (core: 0 the lot's, 1 the side's; view; phase; pipeline key; region; its row of that core's indirect
    /// arguments; why it is in its bundle: `Draws::census`), and a copy of each core's indirect arguments on its way back (`Readback::take`: five words a
    /// row, the second the instances the cull left the command). A view not drawn in the last frame (the sun's
    /// picture, a lamp's layer, a mirror between its turns) has the counts of its last cull.
    pub fn census(&self, gpu: &Gpu) -> (Vec<crate::gpu::Readback>, Vec<[u32; 7]>) {
        let cores: Vec<&Core> = std::iter::once(&self.core).chain(&self.side).collect();
        let mut commands = Vec::new();
        for (c, core) in cores.iter().enumerate() {
            for v in 0..VIEWS {
                commands.extend(core.census(v).into_iter().map(
                    |[phase, pipeline, region, row, why]| {
                        [c as u32, v as u32, phase, pipeline, region, row, why]
                    },
                ));
            }
        }
        (cores.iter().map(|c| c.read(gpu, false)).collect(), commands)
    }

    /// A view's name in the census, and a pipeline key's (its kind).
    pub fn census_names(view: u32, pipeline: u32) -> (String, String) {
        let v = view as usize;
        let view = match v {
            MAIN => "main".to_string(),
            PRE => "pre".to_string(),
            _ if v >= MIRROR => format!("mirror {}", v - MIRROR),
            _ if v >= LAMP => format!("lamp {}", v - LAMP),
            _ if v == SUN => "sun still".to_string(),
            _ => "sun movers".to_string(),
        };
        let kind = match KINDS.get(pipeline as usize) {
            Some(k) => format!("{k:?}"),
            None => format!("resident {}", pipeline.saturating_sub(residents::KEY)),
        };
        (view, kind)
    }

    /// Whether the side core is made (handed on by the last lot, or used already).
    pub fn has_side(&self) -> bool {
        self.side.is_some()
    }

    /// `parts` into region `region` of the side core (`side`) at `m` with `flags`: their meshes and instances. A
    /// still caster tells the sun's map. None when there is no room (the buffers grow: never, in practice).
    pub fn side_add(
        &mut self,
        gpu: &Gpu,
        region: u32,
        parts: &[Part],
        m: &[f32; 16],
        flags: u32,
    ) -> Option<Added> {
        let added = add_parts(self.side(gpu), gpu, region, parts, m, flags);
        if flags & flags::CASTS_SUN != 0 {
            self.sun.moved(false);
        }
        added
    }

    /// Runs of the triangles of side instance `whole`'s mesh (`runs`: index ranges of `part`, which `side_add` made
    /// it of) as meshes of their own in `region`, each an instance like it: culled by its own sphere, none with
    /// vertices or indices of its own (`Meshes::add_run`). To be taken away with the mesh, or before.
    pub fn side_runs(
        &mut self,
        gpu: &Gpu,
        region: u32,
        whole: u32,
        part: &Part,
        runs: &[std::ops::Range<u32>],
    ) -> Added {
        let side = self.side(gpu);
        let like = *side.instances.get(whole);
        let mut added = Added::default();
        for run in runs {
            let corners = part.indices[run.start as usize..run.end as usize]
                .iter()
                .map(|i| part.vertices[*i as usize].position);
            let sphere = crate::gpu::meshes::sphere(corners);
            let mesh = side
                .meshes
                .add_run(like.mesh, run.start, run.end - run.start, sphere);
            let id = side.instances.add(InstanceRow { mesh, ..like });
            side.draws.place(region, part.kind as u32, id);
            added.meshes.push(mesh);
            added.instances.push(id);
        }
        if like.flags & flags::CASTS_SUN != 0 && !runs.is_empty() {
            self.sun.moved(false);
        }
        added
    }

    /// Side instances `hide` hidden and `show` shown, where both draw the same triangles (a street group's mesh
    /// whole or square by square): the sun's map is not told, its picture stands.
    pub fn side_swap(&mut self, hide: &[u32], show: &[u32]) {
        let Some(side) = &mut self.side else {
            return;
        };
        for (ids, hidden) in [(hide, true), (show, false)] {
            for &id in ids {
                if (side.instances.get(id).flags & flags::HIDDEN != 0) != hidden {
                    side.instances.set_hidden(id, hidden);
                }
            }
        }
        self.drawn = None;
    }

    /// What `side_add` added to `region`, gone.
    pub fn side_remove(&mut self, region: u32, added: Added) {
        let Some(side) = &mut self.side else {
            return;
        };
        if remove_parts(side, region, added) {
            self.sun.moved(false);
        }
        self.drawn = None;
    }

    /// Copies of the side core's meshes `meshes` (a model's, each drawn by its kind) in `region` at `copies`
    /// (column-major), with `flags`: their instances, copy by copy. A still caster tells the sun's map.
    pub fn side_place(
        &mut self,
        gpu: &Gpu,
        region: u32,
        meshes: &[(u32, Kind)],
        copies: &[[f32; 16]],
        flags: u32,
    ) -> Vec<u32> {
        let side = self.side(gpu);
        let mut ids = Vec::with_capacity(copies.len() * meshes.len());
        for m in copies {
            ids.extend(place(
                side,
                region,
                meshes,
                InstanceRow::rows_of(m),
                flags,
                (u32::MAX, 0),
            ));
        }
        if flags & flags::CASTS_SUN != 0 && !copies.is_empty() {
            self.sun.moved(false);
        }
        ids
    }

    /// Instances `ids` of `side_place` gone from `region`.
    pub fn side_unplace(&mut self, region: u32, ids: &[u32]) {
        let Some(side) = &mut self.side else {
            return;
        };
        let mut casts = false;
        for &id in ids {
            casts |= side.instances.get(id).flags & flags::CASTS_SUN != 0;
            side.draws.unplace(region, id);
            side.instances.remove(id);
        }
        if casts {
            self.sun.moved(false);
        }
        self.drawn = None;
    }

    /// Instances `ids` of the core (`side`: of the side core) raised by `dy` m, the sun's map told: what the world
    /// draws, when the datum it is drawn lower by moves (`applyDatum`).
    pub fn lift(&mut self, side: bool, ids: &[u32], dy: f32) {
        let core = match (side, &mut self.side) {
            (false, _) => &mut self.core,
            (true, Some(s)) => s,
            (true, None) => return,
        };
        for &id in ids {
            let mut rows = core.instances.get(id).rows;
            rows[1][3] += dy;
            self.sun.set_transform(core, id, rows, false);
        }
        self.drawn = None;
    }

    /// Side instances `ids` moved to `rows` (the cars): the sun's map told as `set_placement` does. True when
    /// one moved.
    pub fn side_move(&mut self, ids: &[u32], rows: [[f32; 4]; 3]) -> bool {
        let Some(side) = &mut self.side else {
            return false;
        };
        let mut moved = false;
        for &id in ids {
            if side.instances.get(id).rows != rows {
                self.sun.set_transform(side, id, rows, false);
                moved = true;
            }
        }
        if moved {
            self.drawn = None;
        }
        moved
    }

    /// How many side instances were hidden or shown since the side core's last upload (a caller's "did it change").
    pub fn side_flips(&self) -> usize {
        self.side.as_ref().map_or(0, |s| s.instances.flips.len())
    }

    /// Side instances `ids` hidden or shown. A still caster tells the sun's map.
    pub fn side_hidden(&mut self, ids: &[u32], hidden: bool) {
        let Some(side) = &mut self.side else {
            return;
        };
        let mut casts = false;
        for &id in ids {
            let row = side.instances.get(id);
            if (row.flags & flags::HIDDEN != 0) != hidden {
                casts |= row.flags & flags::CASTS_SUN != 0;
                side.instances.set_hidden(id, hidden);
            }
        }
        if casts {
            self.sun.moved(false);
        }
        self.drawn = None;
    }

    /// Flag `bit` of side instance `id` set as each says (`flags::IN_RUN`, `IN_TOWN`: left out by the cameras, kept
    /// by the sun's map, which is not told: it draws what it drew).
    pub fn side_flags(&mut self, ids: impl IntoIterator<Item = (u32, bool)>, bit: u32) {
        let Some(side) = &mut self.side else {
            return;
        };
        for (id, on) in ids {
            if side.instances.set_flag(id, bit, on) {
                side.draws.flags_changed(id);
            }
        }
        self.drawn = None;
    }

    /// Side instances `ids` at their brightness (`colour`, sRGB RGBA8) and strength past it (`extra`,
    /// `glow_extra`): the street's lamp glass and pools by the hour.
    pub fn side_tint(&mut self, ids: &[u32], colour: u32, extra: u32) {
        let Some(side) = &mut self.side else {
            return;
        };
        for &id in ids {
            side.instances.set_colour(id, colour);
            side.instances.set_extra(id, extra);
        }
        self.drawn = None;
    }

    /// Vertices `first..` of side mesh `mesh` written again (as many as given; the same count, the same indices): a
    /// set of window panes taken into the lit glass or out of it, a bit a set, no batch or bundle made again.
    pub fn side_rewrite(&mut self, gpu: &Gpu, mesh: u32, first: u32, vertices: &[Vertex]) {
        let Some(side) = &mut self.side else {
            return;
        };
        let row = side.meshes.row(mesh);
        debug_assert!(first + vertices.len() as u32 <= row.vertex_count);
        let at = row.base_vertex + first;
        side.meshes.write_vertices(&gpu.queue, at, vertices);
        self.drawn = None;
    }
}
