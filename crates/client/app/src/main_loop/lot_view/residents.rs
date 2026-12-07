//! The lot view's residents (R-06): `client_scene`'s `Characters` on the renderer's view (`client_render::residents`),
//! their set and the world's residents loaded off the frame, then posed from the snapshots each frame and brought to
//! the lot's GPU side. Who is drawn is today's `simInView`: on the viewed lot and just round it; elsewhere outdoors
//! within the preset's `residentRadius` of the camera's target and in the view. `?diag=nosims`: nobody.
//!
//! Not here yet: the vendors and shopkeepers (`staff`), a world built again (the lot view builds its first world
//! only), what residents hold (no prop builder: the lot's material table is fixed when it is made), cars, the land's
//! height, chairs pulled up to tables, closed flats.

use super::CharacterFetch as Fetch;
use super::{Assets, bytes};
use client_base::assets_build::BuildQuery;
use client_base::assets_registry::AssetRegistry;
use client_base::assets_types::Manifest;
use client_base::content_index::Content;
use client_base::protocol_build::ObjectPlacement;
use client_base::snapshot_layout::SnapshotLayout;
use client_base::url::Url;
use client_game::bridge::{FrameState, World};
use client_render::device::Gpu;
use client_render::lot::{Camera, Lot, look_at, mul, perspective};
use client_render::residents::{self, View};
use client_scene::characters::residents::{self as scene, Characters, Keep, ResidentFrame};
use client_scene::characters::rig::MAX_CHARACTERS;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// Metres round the viewed lot its residents are drawn in (`PlayCanvasRenderer.ts` `SIM_VIEW_MARGIN`).
const VIEW_MARGIN: f64 = 2.0;
/// No contact shadow further than this from the camera's target, off the lot (`FAR_SHADOW`).
const FAR_SHADOW: f64 = 40.0;

/// The characters' asset registry (of the manifests fetched) and their renderer view, whose beds' bedding colours are
/// read off the model files (the build's copy where there is one). None: no manifest.
pub(super) fn registry_and_view(assets: &Assets) -> Option<(Rc<AssetRegistry>, View)> {
    let manifests: Vec<(Url, Manifest)> = assets
        .manifests
        .iter()
        .filter_map(|(url, m)| {
            Some((
                Url::parse(url, None)?,
                serde_json::from_value(m.clone()).ok()?,
            ))
        })
        .collect();
    let (page, _) = manifests.first()?;
    let registry = Rc::new(AssetRegistry::from_manifests(
        &BuildQuery::new(None, page.clone()),
        &manifests,
    ));
    let files: std::collections::HashMap<String, String> = assets
        .entries
        .iter()
        .filter_map(|(key, e)| {
            let url = e.get("url")?.as_str()?;
            Some((
                key.clone(),
                assets
                    .copies
                    .get(url)
                    .cloned()
                    .unwrap_or_else(|| url.to_string()),
            ))
        })
        .collect();
    let view = View::with_colours(Box::new(move |key: &str, name: &str| {
        let (url, name) = (files.get(key).cloned(), name.to_string());
        Box::pin(
            async move { client_render::residents::file_colour(&bytes(&url?).await.ok()?, &name) },
        )
    }));
    Some((registry, view))
}

/// An object's seat's move from rest, and how far round its loop is.
type Moving = (Option<[f32; 16]>, Option<f64>);

/// The lot's residents between frames.
pub struct Life {
    /// The residents once their set is loaded and the world's are built (the task gives them here).
    built: Rc<RefCell<Option<Characters<View>>>>,
    /// Their set did not load: there are none, and nothing to wait for.
    failed: Rc<Cell<bool>>,
    chars: Option<Characters<View>>,
    world: Rc<World>,
    shadows: Vec<f32>,
    /// Residents drawn at the last frame.
    pub drawn: usize,
    /// `?stress=<n>` (a bench build): this many more, walking and talking round the lot's middle
    /// (`Characters::stress`), to measure what residents cost; where, and whether they are there yet.
    stress: usize,
    stress_at: [f64; 2],
    stressed: bool,
    /// The thread's time posing them and bringing them to the lot a frame, smoothed (ms).
    ms: f64,
    /// The full-detail area (x0, z0, x1, z1), and whether the residents have it.
    detail: Option<[f64; 4]>,
    detail_set: bool,
    /// By object id, its seat's move from rest and its loop's phase this frame (`set_ride`, `set_loop`: a swing, the
    /// rowing machine's carriage).
    moving: Rc<RefCell<std::collections::HashMap<i64, Moving>>>,
    /// Those pushing the grass aside (R-14; `PlayCanvasRenderer.pushGrass`), and the clock they were last eased at.
    push: client_scene::nature::grass::GrassPush,
    pushed: f64,
    /// The hands out to a door's or a gate's handle, per resident row (`doorHand`: the last frame's swing).
    pub door_hand: Vec<f32>,
}

impl Life {
    /// Starts loading the set and building `world`'s residents. `casts`: they cast shadows (the preset's).
    pub fn start(
        assets: &Assets,
        content: Rc<Content>,
        world: Rc<World>,
        casts: bool,
        (stress, at): (usize, [f64; 2]),
        wake: Rc<dyn Fn()>,
    ) -> Life {
        let made = registry_and_view(assets);
        let built = Rc::new(RefCell::new(None));
        let failed = Rc::new(Cell::new(made.is_none()));
        let moving: Rc<RefCell<std::collections::HashMap<i64, Moving>>> = Rc::default();
        if let Some((registry, view)) = made {
            let (into, of, none) = (built.clone(), world.clone(), failed.clone());
            let (ride, phase) = (moving.clone(), moving.clone());
            wasm_bindgen_futures::spawn_local(async move {
                let mut chars = Characters::new(view, registry, Some(content), false, casts);
                chars.set_ride(Some(Box::new(move |id| {
                    ride.borrow().get(&(id as i64)).and_then(|m| m.0)
                })));
                chars.set_loop(Some(Box::new(move |id| {
                    phase.borrow().get(&(id as i64)).and_then(|m| m.1)
                })));
                if chars.init(&mut Fetch).await {
                    let objects: Vec<ObjectPlacement> =
                        of.objects.iter().map(|o| (**o).clone()).collect();
                    let world = scene::World {
                        sims: &of.sims,
                        objects: &objects,
                        storeys: of.storeys,
                        storey_depth: of.storey_depth,
                        basement: of.basement,
                        ..scene::World::default()
                    };
                    chars.restart_clock();
                    chars.build(&mut Fetch, world, Keep::None).await;
                    chars.build_props().await;
                    *into.borrow_mut() = Some(chars);
                } else {
                    none.set(true);
                    web_sys::console::warn_1(&"[client] the residents' set did not load".into());
                }
                wake();
            });
        }
        Life {
            built,
            failed,
            chars: None,
            world,
            shadows: vec![0.0; MAX_CHARACTERS * 16],
            drawn: 0,
            stress,
            stress_at: at,
            stressed: false,
            ms: 0.0,
            detail: None,
            detail_set: false,
            moving,
            push: Default::default(),
            pushed: 0.0,
            door_hand: Vec::new(),
        }
    }

    /// The residents posed for the frame `f` and brought to `lot`. `camera`: the game's, as last drawn, and the
    /// render height; `plot`: the viewed lot (x, z, w, d) and the storey in view; `radius`: the preset's
    /// `residentRadius`; `nosims`: nobody is drawn. Whether anything drawn changed.
    #[allow(clippy::too_many_arguments)]
    pub fn frame(
        &mut self,
        lot: &mut Lot,
        gpu: &Gpu,
        f: &FrameState,
        layout: &SnapshotLayout,
        (camera, height): (&Camera, u32),
        aspect: f32,
        ((plot, storey), closed): (([f64; 4], f64), &[client_scene::flat_lids::ClosedPart]),
        radius: f64,
        nosims: bool,
    ) -> bool {
        if self.chars.is_none() {
            self.chars = self.built.borrow_mut().take();
        }
        let Some(chars) = &mut self.chars else {
            return false;
        };
        if !std::mem::replace(&mut self.detail_set, true) {
            let m = client_render::world::watch::DETAIL_MARGIN;
            chars.set_detail_area(self.detail.map(|[x0, z0, x1, z1]| -> scene::SpotTest {
                Box::new(move |x, z| x >= x0 - m && z >= z0 - m && x <= x1 + m && z <= z1 + m)
            }));
        }
        let started = (gpu.hooks.now)();
        chars.view_mut().camera = Some([
            camera.eye[0],
            camera.eye[1],
            camera.eye[2],
            height as f32,
            camera.fov,
        ]);
        chars.set_clock_ms(f.now);
        let vp = mul(
            &perspective(camera.fov, aspect, camera.near, camera.far),
            &look_at(camera.eye, camera.target),
        );
        let (world, target) = (&self.world, camera.target.map(f64::from));
        let on_lot = |x: f64, z: f64| {
            x >= plot[0] - VIEW_MARGIN
                && z >= plot[1] - VIEW_MARGIN
                && x <= plot[0] + plot[2] + VIEW_MARGIN
                && z <= plot[1] + plot[3] + VIEW_MARGIN
        };
        let in_view = |x: f64, z: f64, k: f64| -> bool {
            // (Nobody in a part that may not be shown open: `simInView`.)
            if nosims || client_scene::flat_lids::in_closed(closed, x, z, k) {
                return false;
            }
            if on_lot(x, z) {
                return true;
            }
            let (dx, dz) = (x - target[0], z - target[2]);
            if dx * dx + dz * dz > radius * radius {
                return false;
            }
            // (Not indoors on a lot not in view: its house is a silhouette there.)
            let (ix, iz) = (x.floor(), z.floor());
            let depth = world.storey_depth.unwrap_or(world.depth);
            if ix >= 0.0
                && iz >= 0.0
                && ix < world.width
                && iz < depth
                && world
                    .rooms
                    .get((iz * world.width + ix) as usize)
                    .is_some_and(|r| *r != 0)
            {
                return false;
            }
            // In the view: a point a metre up, with some slack round the edges for the body.
            let p = [x as f32, 1.0, z as f32, 1.0];
            let clip = |r: usize| (0..4).map(|c| vp[c][r] * p[c]).sum::<f32>();
            let w = clip(3);
            w > 0.0 && clip(0).abs() <= w * 1.15 && clip(1).abs() <= w * 1.3
        };
        let frame = ResidentFrame {
            prev: f.prev,
            curr: f.curr,
            alpha: f.alpha,
            steps: f.steps,
            layout,
            now: f.now,
        };
        chars.update(
            &frame,
            &in_view,
            &mut self.shadows,
            storey,
            (!self.door_hand.is_empty()).then_some(&self.door_hand[..]),
        );
        let count = f
            .curr
            .get(layout.header.sim_count as usize)
            .map_or(0, |n| *n as usize)
            + layout
                .header
                .staff_count
                .and_then(|s| f.curr.get(s as usize))
                .map_or(0, |n| *n as usize);
        if self.stress > 0 && !std::mem::replace(&mut self.stressed, true) {
            // (After the snapshot's rows: the first frame draws without them.)
            chars.stress_after(
                count.min(MAX_CHARACTERS),
                self.stress,
                self.stress_at[0],
                self.stress_at[1],
            );
        }
        let count = (count + if self.stressed { self.stress } else { 0 }).min(MAX_CHARACTERS);
        // Contact shadows only near the camera: none far off the viewed lot.
        for i in 0..count {
            let s = &mut self.shadows[i * 16..i * 16 + 16];
            let (x, z) = (f64::from(s[12]), f64::from(s[14]));
            if s[15] != 0.0 && (x - target[0]).hypot(z - target[2]) > FAR_SHADOW && !on_lot(x, z) {
                s.fill(0.0);
            }
        }
        self.drawn = chars.visible[..count].iter().filter(|v| **v != 0).count();
        // The residents walking on the ground push the grass aside, the nearest the eye first.
        if let Some(lawn) = &mut lot.lawn {
            self.push.begin();
            for i in (0..count).filter(|i| chars.on_ground(*i)) {
                if let Some(head) = chars.head(i) {
                    let d = (0..3).map(|k| (head[k] - f64::from(camera.eye[k])).powi(2));
                    self.push
                        .add(i as u32, head[0], head[2], d.sum::<f64>().sqrt());
                }
            }
            let dt = (f.now - std::mem::replace(&mut self.pushed, f.now)) / 1000.0;
            lawn.set_pushers(self.push.end(dt.clamp(0.0, 1.0)));
        }
        let changed = residents::sync(lot, gpu, chars, &self.shadows, count);
        self.ms += ((gpu.hooks.now)() - started - self.ms) * 0.1;
        changed
    }

    /// The residents out of doors whom the near drawing leaves out, for the town view's movers (`updateTownMovers`):
    /// where each stands (x, z), its turn, its body's colour (a hex), whether it rides. Whoever is within 2.6 m of
    /// one of `cars` (the far cars) is in it.
    /// shortcut: the vendors, the shopkeepers and the town's own residents (a look drawn from a seed, `Seeded`: not
    /// ported) are grey; give them their colour once the looks are drawn (P3's session).
    pub fn far_people(
        &self,
        f: &FrameState,
        layout: &SnapshotLayout,
        cars: &[(f64, f64)],
    ) -> Vec<(f64, f64, f64, String, bool)> {
        let Some(chars) = &self.chars else {
            return Vec::new();
        };
        let read = |i: f64| f.curr.get(i as usize).map_or(0.0, |v| f64::from(*v));
        let staff = layout.header.staff_count.map_or(0.0, read);
        let count = ((read(layout.header.sim_count) + staff) as usize).min(MAX_CHARACTERS);
        let world = &self.world;
        let depth = world.storey_depth.unwrap_or(world.depth);
        let mut out = Vec::new();
        for i in 0..count {
            let Some((x, z)) = chars.spot(i).filter(|_| chars.head(i).is_none()) else {
                continue;
            };
            // (Indoors, upstairs or in a car: not drawn.)
            let (ix, iz) = (x.floor(), z.floor());
            let room = ix >= 0.0
                && iz >= 0.0
                && ix < world.width
                && world
                    .rooms
                    .get((iz * world.width + ix) as usize)
                    .is_some_and(|r| *r != 0);
            if iz >= depth
                || room
                || cars
                    .iter()
                    .any(|c| (c.0 - x).abs() < 2.6 && (c.1 - z).abs() < 2.6)
            {
                continue;
            }
            let o = layout.header_len + i as f64 * layout.sim_stride;
            let body = match world.sims.get(i).map(|s| &s.appearance) {
                Some(client_base::protocol_build::SimLook::Look(a)) => a.body.as_str(),
                _ => "#B0B0B0",
            };
            let rides = layout.sim.ride.is_some_and(|r| read(o + r) >= 0.0);
            out.push((x, z, read(o + layout.sim.yaw), body.to_string(), rides));
        }
        out
    }

    /// A world whose residents or things differ from the one built (one came or went, grew up, looks different): built again
    /// on the same set, those who stay carrying on as they were (`Keep::Residents`). They stand still meanwhile.
    /// False: the set is not in yet (ask again).
    pub fn rebuild(&mut self, world: Rc<World>, wake: Rc<dyn Fn()>) -> bool {
        let Some(mut chars) = self.chars.take().or_else(|| self.built.borrow_mut().take()) else {
            return self.failed.get();
        };
        self.world = world.clone();
        let into = self.built.clone();
        wasm_bindgen_futures::spawn_local(async move {
            let objects: Vec<ObjectPlacement> =
                world.objects.iter().map(|o| (**o).clone()).collect();
            let of = scene::World {
                sims: &world.sims,
                objects: &objects,
                storeys: world.storeys,
                storey_depth: world.storey_depth,
                basement: world.basement,
                ..scene::World::default()
            };
            chars.build(&mut Fetch, of, Keep::Residents).await;
            chars.build_props().await;
            *into.borrow_mut() = Some(chars);
            wake();
        });
        true
    }

    /// Another lot is in view, made of `world`: the residents go on there (the new lot's GPU side is filled from
    /// what they are: `client_render::residents`), built again when the world's are others, or its things are (a
    /// seat just bought is sat on as it sits, not as a plain chair).
    pub fn moved(&mut self, world: Rc<World>, wake: &Rc<dyn Fn()>) {
        let same = Rc::ptr_eq(&self.world.sims, &world.sims) && self.world.objects == world.objects;
        if same || !self.rebuild(world.clone(), wake.clone()) {
            self.world = world;
        }
    }

    /// The moving things' seats and loops this frame (`motion`, updated before the residents are posed).
    pub fn moving<H: client_scene::object_motion::MotionHooks>(
        &self,
        motion: &client_scene::object_motion::ObjectMotion<H>,
    ) {
        let mut m = self.moving.borrow_mut();
        m.clear();
        for id in motion.playing_ids() {
            m.insert(id as i64, (motion.ride(id), motion.loop_phase(id)));
        }
    }

    /// Resident row `i`'s head while drawn, and where they stand while not (`Characters.head`, `.spot`): what the
    /// session's picking and the camera's follow read.
    pub fn head(&self, i: usize) -> Option<[f64; 3]> {
        self.chars.as_ref()?.head(i)
    }

    pub fn spot(&self, i: usize) -> Option<(f64, f64)> {
        self.chars.as_ref()?.spot(i)
    }

    /// Resident row `i`'s stride while drawn walking, jogging or running (`Characters::stride`): the footsteps' sound.
    pub fn stride(&self, i: usize) -> Option<(f64, f64, usize, bool)> {
        self.chars.as_ref()?.stride(i)
    }

    /// Walk mode's walker (None: none): their body not drawn, the camera in their head (`characters.unseen`).
    pub fn set_unseen(&mut self, row: Option<usize>) {
        if let Some(c) = &mut self.chars {
            c.set_unseen(row.map_or(-1, |r| r as i32));
        }
    }

    /// Reduce motion: the selection ring keeps still (`characters.reducedMotion`).
    pub fn set_reduced_motion(&mut self, on: bool) {
        if let Some(c) = &mut self.chars {
            c.reduced_motion = on;
        }
    }

    /// Lip sync on resident row `row` from `start` (s, the frames' clock; ML-05's director); None stops it.
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))] // (The voices' call, which a native build has not.)
    pub fn set_speech(
        &mut self,
        row: usize,
        track: Option<client_media::visemes::VisemeTrack>,
        start: f64,
    ) {
        if let Some(c) = &mut self.chars {
            c.set_speech(row, track, start);
        }
    }

    /// The rows whose mouths follow a line now, and the mouth shape each is at (its segment of the line; it moves
    /// only while the face is drawn big enough for its morphs): `__voices.stats`.
    #[cfg(feature = "bench")]
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))] // (The voices' call, which a native build has not.)
    pub fn speaking(&self) -> Vec<(usize, i32)> {
        let Some(c) = &self.chars else { return vec![] };
        (0..256)
            .filter_map(|i| {
                c.rig(i)
                    .filter(|r| r.speech.is_some())
                    .map(|r| (i, r.speech_seg))
            })
            .collect()
    }

    /// The residents are built (not loading, not being built again).
    /// Fixed-step playback: the residents' clock from 0 (`Characters::restart_clock`).
    #[cfg(feature = "bench")]
    pub fn restart_clock(&mut self) {
        if self.chars.is_none() {
            self.chars = self.built.borrow_mut().take();
        }
        if let Some(chars) = &mut self.chars {
            chars.restart_clock();
        }
    }

    pub fn ready(&self) -> bool {
        self.chars.is_some() || self.built.borrow().is_some() || self.failed.get()
    }

    /// The simulation's full-detail area (`world::watch::Watch`): a resident it reaches from outside is caught up
    /// in a jump, hidden meanwhile.
    pub fn set_detail(&mut self, area: Option<[f64; 4]>) {
        self.detail = area;
        self.detail_set = false;
    }

    /// The things whose prop at rest is in someone's hand now.
    pub fn rest_taken(&self) -> Option<&std::collections::HashSet<i64>> {
        self.chars.as_ref().map(|c| &c.rest_taken)
    }

    /// The things ridden now (a bike, an e-scooter: stable ids), not drawn where they stand.
    pub fn ridden(&self) -> Option<&std::collections::HashSet<i64>> {
        self.chars.as_ref().map(|c| &c.ridden)
    }

    /// The rides left out by a place their riders are visiting (stable id: where, which way).
    pub fn parked(&self) -> Option<&std::collections::HashMap<i64, scene::ParkedAt>> {
        self.chars.as_ref().map(|c| &c.parked)
    }

    /// The thread's time for the residents a frame (ms, smoothed): posed and brought to the lot.
    pub fn update_ms(&self) -> f64 {
        self.ms
    }
}
