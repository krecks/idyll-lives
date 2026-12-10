//! Groups put on the GPU and taken off it: their shown meshes, the town's parts and the streaming budget.

use super::*;

impl Street {
    /// Group `g`'s parts (its chunks' merged by draw name), panes and copies into a region of the side core
    /// (`hidden`: shown by `show`). None when a member's parts went (planned again since: the next `plan` makes the
    /// group again).
    fn upload(&mut self, lot: &mut Lot, gpu: &Gpu, g: i64, hidden: bool) -> Option<(OnGpu, usize)> {
        let plan = self.groups.get(&g)?;
        let mut members = Vec::with_capacity(plan.members.len());
        for (id, key) in &plan.members {
            let p = self.planned.get(id)?.iter().find(|p| &p.key == key)?;
            members.push(p.parts.as_deref()?);
        }
        // One mesh a kind and set of flags, the draw names' parts one after another in their order: a surface is a
        // slot a vertex, so the names need no draw each.
        let mut lists: Vec<((u32, u32), Vec<&Part>)> = Vec::new();
        for n in &plan.names {
            let f = name_flags(n);
            let named = members
                .iter()
                .flat_map(|m| m.iter().filter(|(k, _)| k == n).map(|(_, x)| x));
            for p in named {
                let key = (p.kind as u32, f);
                match lists.iter_mut().find(|l| l.0 == key) {
                    Some(l) => l.1.push(p),
                    None => lists.push((key, vec![p])),
                }
            }
        }
        let parts: Vec<(Part, u32)> = lists
            .iter()
            .filter_map(|((_, f), list)| Some((merge(list)?, *f)))
            .collect();
        let centre = plan.centre;
        let m = self.lifted();
        let lift = m[13];
        let region = self.region(lot, gpu, centre);
        let mut bytes = parts.iter().map(|(p, _)| part_bytes(p)).sum::<usize>();
        let Up {
            mut added,
            glows,
            pools,
            mut cut,
            mut kept,
        } = add_parts(lot, gpu, region, parts, true, hidden, &m)?;
        cut.choose(self.join_view.as_ref(), 1.0);
        let plan = &self.groups[&g];
        let mut on = OnGpu {
            region,
            key: plan.key.clone(),
            added: Added::default(),
            glows,
            pools,
            panes: None,
            models: Vec::new(),
            grouped: Vec::new(),
            at: Vec::new(),
            small: Vec::new(),
            twins: Vec::new(),
            small_twins: Vec::new(),
            far_now: false,
            shown: !hidden,
            cut,
            kept: Vec::new(),
        };
        if !plan.sets.is_empty() {
            let panes = Part {
                kind: Kind::House,
                vertices: plan
                    .sets
                    .iter()
                    .flat_map(|s| s.vertices.iter().copied())
                    .collect(),
                indices: plan.pane_indices.clone(),
                cuts: vec![[0; 4]; plan.sets.iter().map(|s| s.vertices.len()).sum()],
            };
            bytes += part_bytes(&panes);
            let hide = if hidden { flags::HIDDEN } else { 0 };
            if let Some(a) = lot.side_add(
                gpu,
                region,
                &[panes],
                &m,
                hide | flags::SHOWN | flags::NO_LAMPS,
            ) {
                on.panes = a.meshes.first().copied();
                kept.push(Kept {
                    kind: Kind::House,
                    flags: flags::SHOWN | flags::NO_LAMPS,
                    mesh: a.meshes[0],
                    instances: a.instances.clone(),
                });
                added.meshes.extend(a.meshes);
                added.instances.extend(a.instances);
            }
        }
        on.added = added;
        on.kept = kept;
        let models: Vec<(String, Vec<[f32; 16]>, bool)> = plan.models.clone();
        let town = *self
            .town_models
            .get_or_insert_with(|| lot.side(gpu).draws.add_region([0.0, 0.0, 0.0, 1e6]));
        for (key, copies, cast) in &models {
            on.grouped.push(self.grouped.contains(key));
            let Some((near, far)) = self.model_meshes(lot, gpu, key) else {
                on.models.push((Vec::new(), Vec::new()));
                on.twins.push((Vec::new(), Vec::new()));
                on.at.push(Vec::new());
                continue;
            };
            let copies: Vec<[f32; 16]> = copies
                .iter()
                .map(|c| {
                    let mut c = *c;
                    c[13] += lift;
                    c
                })
                .collect();
            let f = flags::HIDDEN
                | flags::SHOWN
                | flags::NO_LAMPS
                | if *cast { flags::CASTS_SUN } else { 0 };
            // (Low's far version stands in for the near one already: `set_model`. Full detail: both, one hidden by
            // the group's distance.)
            let n = lot.side_place(gpu, region, &near, &copies, f);
            let fv = if far.is_empty() {
                Vec::new()
            } else {
                lot.side_place(gpu, region, &far, &copies, f)
            };
            let twins = (
                lot.side_place(gpu, town, &near, &copies, f),
                lot.side_place(gpu, town, &far, &copies, f),
            );
            bytes += copies.len() * 128 * (near.len() + far.len());
            if self.small_model(key) {
                on.small.extend(n.iter().chain(&fv));
                on.small_twins.extend(twins.0.iter().chain(&twins.1));
            }
            on.models.push((n, fv));
            on.twins.push(twins);
            on.at
                .push(copies.iter().map(|c| [c[12], c[13], c[14]]).collect());
        }
        if !hidden {
            Self::show(lot, &mut on, true, self.small_hidden, self.eye);
        }
        Some((on, bytes))
    }

    /// A group's instances shown (or hidden): its near or far copies by `far_now`, and copy by copy by `FAR_EYE` from
    /// `eye`; the pools as the night has them.
    pub(super) fn show(
        lot: &mut Lot,
        on: &mut OnGpu,
        shown: bool,
        small_hidden: bool,
        eye: Option<[f64; 3]>,
    ) {
        on.shown = shown;
        let skip: HashSet<u32> = on
            .models
            .iter()
            .chain(&on.twins)
            .flat_map(|(n, f)| n.iter().chain(f))
            .chain(&on.pools)
            .chain(on.cut.all())
            .copied()
            .collect();
        let base: Vec<u32> = on
            .added
            .instances
            .iter()
            .copied()
            .filter(|i| !skip.contains(i))
            .collect();
        lot.side_hidden(&base, !shown);
        let (hidden, drawn, runs) = on.cut.split();
        lot.side_hidden(&hidden, true);
        lot.side_hidden(&drawn, !shown);
        lot.side_flags(runs, flags::IN_RUN);
        Self::show_models(lot, on, eye, small_hidden);
        if !shown {
            lot.side_hidden(&on.pools, true);
        }
        if shown && small_hidden {
            lot.side_hidden(&on.small, true);
            lot.side_hidden(&on.small_twins, true);
        }
    }

    /// A group's model copies as it is shown: near or far (`show`); from the town's region in the full town view
    /// (`town`), else from the group's.
    pub(super) fn show_models(lot: &mut Lot, on: &OnGpu, eye: Option<[f64; 3]>, town: bool) {
        let shown = on.shown;
        let models = on.models.iter().zip(&on.twins).zip(&on.grouped).zip(&on.at);
        for ((((near, far), (near_t, far_t)), grouped), at) in models {
            // (Copies `r` of `ids` hidden or not, their twins hidden; or the other way round in the town view.)
            let set = |lot: &mut Lot,
                       ids: &[u32],
                       twins: &[u32],
                       r: std::ops::Range<usize>,
                       hidden: bool| {
                let (ids, twins) = (&ids[r.clone()], twins.get(r).unwrap_or_default());
                let (drawn, other) = if town { (twins, ids) } else { (ids, twins) };
                lot.side_hidden(other, true);
                lot.side_hidden(drawn, hidden);
            };
            let has_far = *grouped && !far.is_empty();
            let by_copy = eye.filter(|_| shown && has_far && !on.far_now && !at.is_empty());
            let Some(eye) = by_copy else {
                let far_now = on.far_now && has_far;
                set(lot, near, near_t, 0..near.len(), !shown || far_now);
                set(lot, far, far_t, 0..far.len(), !shown || !far_now);
                continue;
            };
            let (n, f) = (near.len() / at.len(), far.len() / at.len());
            for (i, p) in at.iter().enumerate() {
                let d2: f64 = (0..3).map(|k| (f64::from(p[k]) - eye[k]).powi(2)).sum();
                let far_now = d2 > FAR_EYE * FAR_EYE;
                set(lot, near, near_t, i * n..(i + 1) * n, far_now);
                set(lot, far, far_t, i * f..(i + 1) * f, !far_now);
            }
        }
    }

    /// Whether `key`'s model is a small thing (size ≤ `SMALL_PROP`, hedges never): its near parts' height and width
    /// and depth, as made.
    fn small_model(&self, key: &str) -> bool {
        if key == FOLIAGE[HEDGE] {
            return false;
        }
        let Some((near, _)) = self.model_parts.get(key) else {
            return false;
        };
        let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
        for v in near.iter().flat_map(|p| &p.vertices) {
            for k in 0..3 {
                lo[k] = lo[k].min(v.position[k]);
                hi[k] = hi[k].max(v.position[k]);
            }
        }
        // (`t.height` is the template's top over its base at 0.)
        let size = hi[1].max(hi[0] - lo[0]).max(hi[2] - lo[2]);
        lo[0] <= hi[0] && f64::from(size) <= SMALL_PROP
    }

    /// The small things (`SMALL_PROP`) hidden (`hidden`: from the full town view) or drawn. True when the picture
    /// changed.
    pub fn set_small_hidden(&mut self, lot: &mut Lot, gpu: &Gpu, hidden: bool) -> bool {
        if hidden == self.small_hidden {
            // (The town's parts come once their indices are back.)
            return self.town_parts(lot, gpu);
        }
        self.small_hidden = hidden;
        // (Every group: its copies go to or from the town's region.)
        for on in self.on.values_mut().filter(|on| on.shown) {
            Self::show(lot, on, true, hidden, self.eye);
        }
        self.town_parts(lot, gpu);
        true
    }

    /// The town's parts (`TownParts`) drawn in the groups' opaque meshes' stead in the full town view (a mesh a kind
    /// and set of flags for the whole town where every group had its own), and not out of it; made once the kept
    /// meshes' indices are back from the GPU (meanwhile the groups draw as before: the same picture), again when the
    /// groups shown changed. Whether what is drawn changed.
    fn town_parts(&mut self, lot: &mut Lot, gpu: &Gpu) -> bool {
        let on = self.small_hidden;
        if std::mem::take(&mut self.town_dirty) {
            self.drop_town_parts(lot);
            self.fetch = None;
        }
        if on && self.town_parts.is_none() {
            if self.fetch.is_none() {
                self.fetch = self.fetch_parts(lot, gpu);
            }
            let ready = |f: &mut Fetch| f.ready.load(std::sync::atomic::Ordering::Acquire);
            if let Some(f) = self.fetch.take_if(ready) {
                self.make_town_parts(lot, gpu, f);
            }
        }
        let Some(t) = &mut self.town_parts else {
            return false;
        };
        if t.drawn == on {
            return false;
        }
        t.drawn = on;
        lot.side_flags(t.covered.iter().map(|id| (*id, on)), flags::IN_TOWN);
        lot.side_hidden(&t.added.instances, !on);
        true
    }

    fn drop_town_parts(&mut self, lot: &mut Lot) {
        let (Some(t), Some(region)) = (self.town_parts.take(), self.town_models) else {
            return;
        };
        if t.drawn {
            lot.side_flags(t.covered.iter().map(|id| (*id, false)), flags::IN_TOWN);
        }
        lot.side_remove(region, t.added);
    }

    /// The shown groups' kept meshes' indices (in the groups' order) copied out of the index buffer and asked back.
    fn fetch_parts(&self, lot: &mut Lot, gpu: &Gpu) -> Option<Fetch> {
        use crate::device::wgpu;
        let mut groups: Vec<i64> = self.on.keys().copied().collect();
        groups.sort_unstable();
        let (mut runs, mut covered, mut from) = (Vec::new(), Vec::new(), Vec::new());
        let side = lot.side(gpu);
        for on in groups.iter().map(|g| &self.on[g]).filter(|on| on.shown) {
            for k in &on.kept {
                let row = side.meshes.row(k.mesh);
                runs.push((
                    k.kind,
                    k.flags,
                    row.base_vertex,
                    row.index_count,
                    row.sphere,
                ));
                from.push(u64::from(row.first_index) * 4);
                covered.extend(&k.instances);
            }
        }
        let total: u64 = runs.iter().map(|r| u64::from(r.3) * 4).sum();
        if total == 0 {
            return None;
        }
        let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("town parts' indices"),
            size: total,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        let mut at = 0;
        for (r, from) in runs.iter().zip(from) {
            let bytes = u64::from(r.3) * 4;
            encoder.copy_buffer_to_buffer(&side.meshes.indices.buffer, from, &buffer, at, bytes);
            at += bytes;
        }
        gpu.queue.submit([encoder.finish()]);
        let ready = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let done = ready.clone();
        buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| {
                done.store(result.is_ok(), std::sync::atomic::Ordering::Release);
            });
        Some(Fetch {
            buffer,
            ready,
            runs,
            covered,
        })
    }

    /// The fetched indices joined by kind and flags: each mesh's moved by its base vertex into one mesh of indices
    /// alone, its sphere round theirs, hidden.
    fn make_town_parts(&mut self, lot: &mut Lot, gpu: &Gpu, f: Fetch) {
        let Some(region) = self.town_models else {
            return;
        };
        let words: Vec<u32> = f
            .buffer
            .slice(..)
            .get_mapped_range()
            .map(|bytes| bytemuck::pod_collect_to_vec(&bytes))
            .unwrap_or_default();
        f.buffer.unmap();
        if words.len() != f.runs.iter().map(|r| r.3 as usize).sum::<usize>() {
            return;
        }
        let m = self.lifted();
        type List = (Vec<u32>, Vec<[f32; 4]>);
        let mut lists: std::collections::BTreeMap<(Kind, u32), List> = Default::default();
        let mut at = 0;
        for &(kind, flags, base, count, sphere) in &f.runs {
            let (indices, spheres) = lists.entry((kind, flags)).or_default();
            indices.extend(words[at..at + count as usize].iter().map(|i| i + base));
            spheres.push(sphere);
            at += count as usize;
        }
        let mut added = Added::default();
        for ((kind, f), (indices, spheres)) in lists {
            let sphere = crate::ground::around(&spheres);
            let Some(mesh) = lot
                .side(gpu)
                .meshes
                .add_pulled(gpu, &indices, 0, sphere, true)
            else {
                continue;
            };
            added.meshes.push(mesh);
            added.instances.extend(lot.side_place(
                gpu,
                region,
                &[(mesh, kind)],
                &[m],
                (f & !flags::CASTS_SUN) | flags::HIDDEN,
            ));
        }
        self.town_parts = Some(TownParts {
            added,
            covered: f.covered,
            drawn: false,
        });
    }

    /// A group's meshes and instances taken away; its region is kept for the next.
    fn drop_group(&mut self, lot: &mut Lot, on: OnGpu) {
        // (The town's parts read its meshes: made again.)
        self.drop_town_parts(lot);
        self.town_dirty = true;
        for (near, far) in &on.models {
            lot.side_unplace(on.region, near);
            lot.side_unplace(on.region, far);
        }
        if let Some(town) = self.town_models {
            for (near, far) in &on.twins {
                lot.side_unplace(town, near);
                lot.side_unplace(town, far);
            }
        }
        lot.side_remove(on.region, on.added);
        self.spare_regions.push(on.region);
    }

    /// Between builds: the groups planned since go up hidden, `budget` bytes a frame (at least one group); once every
    /// one is up they are shown and the old ones go, in one frame (the group swap). Nothing while planning is left.
    /// True when the picture changed.
    pub fn stream(&mut self, lot: &mut Lot, gpu: &Gpu, budget: usize) -> bool {
        if !self.prepare(lot, gpu, budget) {
            return false;
        }
        // (Uploads of a plan the group no longer has go: a build given up planned them.)
        let swap: Vec<(i64, OnGpu)> = std::mem::take(&mut self.swap);
        for (g, mut on) in swap {
            if self.groups.get(&g).is_none_or(|p| p.key != on.key) {
                self.drop_group(lot, on);
                continue;
            }
            if let Some(old) = self.on.remove(&g) {
                self.drop_group(lot, old);
            }
            // (Whole or by square by the view now, not the one it went up in.)
            on.cut.choose(self.join_view.as_ref(), 1.0);
            Self::show(lot, &mut on, true, self.small_hidden, self.eye);
            self.on.insert(g, on);
            self.town_dirty = true;
            self.stats.swaps += 1;
        }
        let gone: Vec<i64> = self
            .on
            .keys()
            .copied()
            .filter(|g| !self.groups.contains_key(g))
            .collect();
        for g in gone {
            if let Some(old) = self.on.remove(&g) {
                self.drop_group(lot, old);
            }
        }
        self.regroup(lot);
        if self.small_hidden {
            self.town_parts(lot, gpu);
        }
        let t0 = (self.now)();
        self.far_lod(lot, gpu);
        let t1 = (self.now)();
        self.lot_share(lot, gpu);
        let t2 = (self.now)();
        self.stats.far_ms = self.stats.far_ms.max(t1 - t0);
        self.stats.share_ms = self.stats.share_ms.max(t2 - t1);
        self.gather_up();
        self.framed = None;
        self.lamps = -1.0;
        self.lights_key = i64::MIN;
        true
    }

    /// The groups planned since up, hidden, within `budget` bytes this frame (at least one group): what a build does
    /// meanwhile, so the lot it makes swaps them in without putting them up in its frame. True when every group is up
    /// and something is to be swapped in or taken away.
    pub fn prepare(&mut self, lot: &mut Lot, gpu: &Gpu, budget: usize) -> bool {
        if !self.is_planned() {
            return false;
        }
        let up = |g: &i64, key: &str, on: &HashMap<i64, OnGpu>, swap: &[(i64, OnGpu)]| {
            on.get(g).is_some_and(|o| o.key == key)
                || swap.iter().any(|(s, o)| s == g && o.key == key)
        };
        let mut waiting: Vec<i64> = self
            .groups
            .iter()
            .filter(|(g, p)| !up(g, &p.key, &self.on, &self.swap))
            .map(|(g, _)| *g)
            .collect();
        waiting.sort_unstable();
        let mut bytes = 0;
        for g in waiting {
            if bytes > 0 && bytes + self.groups[&g].bytes > budget {
                break;
            }
            // (An upload of the group's older plan goes first.)
            if let Some(i) = self.swap.iter().position(|(s, _)| *s == g) {
                let (_, old) = self.swap.remove(i);
                self.drop_group(lot, old);
            }
            let t0 = (self.now)();
            let up = self.upload(lot, gpu, g, true);
            self.stats.upload_ms = self.stats.upload_ms.max((self.now)() - t0);
            if let Some((on, b)) = up {
                bytes += b;
                self.swap.push((g, on));
            }
        }
        self.note_upload(bytes);
        let whole = self
            .groups
            .iter()
            .all(|(g, p)| up(g, &p.key, &self.on, &self.swap));
        let gone = self.on.keys().any(|g| !self.groups.contains_key(g));
        whole && (!self.swap.is_empty() || gone)
    }
}
