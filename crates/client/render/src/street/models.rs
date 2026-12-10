//! The models the street's props use: registered, held, attached and put into meshes.

use super::*;

impl Street {
    /// Every surface the street draws with (a lot's scene takes them first: `register`).
    pub fn surfaces(&self) -> &[Surface] {
        &self.surfaces
    }

    /// The street's surfaces as `scene`'s first slots (the scene has none yet).
    pub fn register(&self, scene: &mut Scene) {
        assert!(scene.surfaces.is_empty(), "the street's slots come first");
        for (i, s) in self.surfaces.iter().enumerate() {
            let at = scene.surface(s.clone());
            assert_eq!(usize::from(at), i, "the street's slots are all different");
        }
    }

    /// The model keys the planned groups place.
    pub fn models(&self) -> Vec<String> {
        let mut out: Vec<String> = self
            .groups
            .values()
            .flat_map(|g| g.models.iter().map(|m| m.0.clone()))
            .collect();
        // (The viewed lot's hedges: `lot_fences`.)
        out.push(FOLIAGE[HEDGE].to_string());
        out.sort();
        out.dedup();
        out
    }

    /// Every model copy the planned groups place, by key (game space, before the pad's lowering): where the garden
    /// birds may live.
    pub fn model_copies(&self) -> impl Iterator<Item = (&str, &[f32; 16])> {
        self.groups
            .values()
            .flat_map(|g| &g.models)
            .flat_map(|(k, copies, _)| copies.iter().map(move |c| (k.as_str(), c)))
    }

    /// Whether model `key`'s parts are in (`set_model`).
    pub fn has_model(&self, key: &str) -> bool {
        self.model_parts.contains_key(key)
    }

    /// Model `key`'s parts (near, and far where the street draws a far version), made in a lot's scene whose first
    /// slots are the street's (`register`); `adopt` takes the slots its finishes added.
    pub fn set_model(&mut self, key: &str, near: Vec<Part>, far: Option<Vec<Part>>) {
        self.model_triangles
            .insert(key.to_string(), crate::lot::mesh_triangles(&near));
        self.model_parts.insert(key.to_string(), (near, far));
    }

    /// Which models are drawn group by group now (each time the chunks drawn change: a model's copies in more than one
    /// group, and a mesh of it `SPLIT_TRIANGLES` or more over them all): only those draw their far version far off, a
    /// model of few copies its full one everywhere. The groups up are shown again where that changed.
    pub(super) fn regroup(&mut self, lot: &mut Lot) {
        let mut count: HashMap<&str, (usize, usize)> = HashMap::new();
        for m in self.groups.values().flat_map(|g| &g.models) {
            let c = count.entry(&m.0).or_default();
            *c = (c.0 + m.1.len(), c.1 + 1);
        }
        let triangles = &self.model_triangles;
        let grouped: HashSet<String> = count
            .into_iter()
            .filter(|(k, (copies, groups))| {
                *groups > 1
                    && triangles.get(*k).copied().unwrap_or(0) * copies
                        >= crate::plants::SPLIT_TRIANGLES
            })
            .map(|(k, _)| k.to_string())
            .collect();
        if grouped == self.grouped {
            return;
        }
        self.grouped = grouped;
        for (g, on) in &mut self.on {
            let Some(plan) = self
                .groups
                .get(g)
                .filter(|p| p.models.len() == on.models.len())
            else {
                continue;
            };
            let now: Vec<bool> = plan
                .models
                .iter()
                .map(|m| self.grouped.contains(&m.0))
                .collect();
            if now != on.grouped {
                on.grouped = now;
                let shown = on.shown;
                Self::show(lot, on, shown, self.small_hidden, self.eye);
            }
        }
    }

    /// The scene's slots so far are the street's from now on (its models' finishes added after `register`): every
    /// later lot takes them first too.
    pub fn adopt(&mut self, scene: &Scene) {
        if scene.surfaces.len() > self.surfaces.len() {
            self.surfaces = scene.surfaces.clone();
        }
    }

    /// Draws the street into `lot` (made in this frame): its side core as the last lot handed it on (or a new one:
    /// everything goes up again), the groups planned since swapped in, the far LOD, the viewed lot's own.
    pub fn attach(&mut self, lot: &mut Lot, gpu: &Gpu) {
        if !lot.has_side() {
            // (Room for every group planned and as much again: what streams in later and the swaps' old and new
            // groups side by side seldom grow the buffers.)
            let (mut v, mut i, mut n) = (0u64, 0u64, 0u64);
            for g in self.groups.values() {
                for (id, key) in &g.members {
                    let parts = self
                        .planned
                        .get(id)
                        .and_then(|l| l.iter().find(|p| &p.key == key)?.parts.as_ref());
                    for (_, p) in parts.into_iter().flatten() {
                        v += p.vertices.len() as u64;
                        i += p.indices.len() as u64;
                        n += 1;
                    }
                }
                v += g.sets.iter().map(|s| s.vertices.len() as u64).sum::<u64>();
                i += g.pane_indices.len() as u64;
                // (Each copy twice: its group's and its twin in the town's region.)
                n += g.models.iter().map(|m| m.1.len() as u64 * 8).sum::<u64>();
            }
            let room = |x: u64, least: u64| (x * 2).max(least).min(u64::from(u32::MAX / 2)) as u32;
            lot.side_with(gpu, [room(v, 1 << 20), room(i, 3 << 20), room(n, 4096)]);
            self.far_for = None;
            self.on.clear();
            self.far.clear();
            self.lot_share = None;
            self.share_key = None;
            self.swap.clear();
            self.spare_regions.clear();
            self.town_models = None;
            self.town_parts = None;
            self.fetch = None;
            self.model_meshes.clear();
        }
        self.stream(lot, gpu, usize::MAX);
        self.far_lod(lot, gpu);
        self.lot_share(lot, gpu);
        self.gather_up();
        self.lamps = -1.0;
        self.lights_key = i64::MIN;
        self.framed = None;
    }

    pub(super) fn note_upload(&mut self, bytes: usize) {
        if bytes > 0 {
            self.stats.upload_last = bytes;
            self.stats.upload_most = self.stats.upload_most.max(bytes);
        }
    }

    /// A region of the side core for what stands round `centre`: a spare one, or a new one.
    pub(super) fn region(&mut self, lot: &mut Lot, gpu: &Gpu, centre: [f64; 2]) -> u32 {
        let sphere = [centre[0] as f32, 0.0, centre[1] as f32, GROUP_REACH];
        let side = lot.side(gpu);
        match self.spare_regions.pop() {
            Some(r) => {
                side.draws.set_sphere(r, sphere);
                r
            }
            None => side.draws.add_region(sphere),
        }
    }

    /// Model `key`'s meshes on the side core (near, far), put up the first time.
    pub fn model_meshes(&mut self, lot: &mut Lot, gpu: &Gpu, key: &str) -> Option<ModelMeshes> {
        if let Some(m) = self.model_meshes.get(key) {
            return Some(m.clone());
        }
        let (near, far) = self.model_parts.get(key)?;
        let side = lot.side(gpu);
        let mut up = |parts: &[Part]| -> Vec<(u32, Kind)> {
            parts
                .iter()
                .filter(|p| !p.indices.is_empty())
                .filter_map(|p| {
                    let mesh = side
                        .meshes
                        .add(gpu, None, &p.vertices, &p.indices, false, true)?;
                    if !p.cuts.is_empty() {
                        side.meshes.set_cuts(gpu, mesh, &p.cuts);
                    }
                    Some((mesh, p.kind))
                })
                .collect()
        };
        let made = (up(near), far.as_deref().map(&mut up).unwrap_or_default());
        self.model_meshes.insert(key.to_string(), made.clone());
        Some(made)
    }
}
