//! The menus' town's camera (`cam=town`, `debug/bench.ts` `showTown`): the overview's rig (`OverviewCamera`) framing
//! the main town's lots as the main menu frames it, its land kept in bounds with the landscape round it.

use client_base::render_types::{TownShot, ViewRect};
use client_game::bridge::{SimBridge, Source, World};
use client_scene::overview_camera::{
    OverviewBounds, OverviewCamera, OverviewCameraTarget, Xy, Xyz,
};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

/// `bench.ts` `TOWN`: the main menu's angle and zoom.
const TOWN: (f64, f64, f64) = (0.55, 1.32, 1.55);

/// The box round the main town's lots (`showTown`'s `focus`: those whose middle is in its first area; all without one).
pub fn focus(world: &World) -> ViewRect {
    let main = world
        .meta
        .as_ref()
        .and_then(|m| m.areas.as_ref()?.first().cloned());
    let mut b = [
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    ];
    for p in world.plots.iter() {
        let (cx, cz) = (p.x + p.w / 2.0, p.z + p.d / 2.0);
        if main
            .as_ref()
            .is_none_or(|a| cx >= a.x && cx <= a.x + a.w && cz >= a.z && cz <= a.z + a.d)
        {
            b = [
                b[0].min(p.x),
                b[1].min(p.z),
                b[2].max(p.x + p.w),
                b[3].max(p.z + p.d),
            ];
        }
    }
    ViewRect {
        x: b[0],
        z: b[1],
        w: b[2] - b[0],
        d: b[3] - b[1],
    }
}

/// The land (x0, z0, x1, z1) with the landscape round it (`landscapeRing`: 260 m round a world with a look, else 150).
pub fn reach(world: &World) -> [f64; 4] {
    let ring = if world.meta.as_ref().is_some_and(|m| m.world.is_some()) {
        260.0
    } else {
        150.0
    };
    let depth = world.storey_depth.unwrap_or(world.depth);
    [-ring, -ring, world.width + ring, depth + ring]
}

/// The menus' town on screen: its rig, whether this frame is framed by it, the haze as last shown (radius, eye x, z).
pub struct Menus {
    pub rig: OverviewCamera,
    pub on: bool,
    pub haze: [f64; 3],
}

/// The rig as `showTown` and `setTownShot` leave it: bounded to the land and its landscape, the bench's shot cut to.
pub fn rig(world: &World, fov: f64) -> Menus {
    let (alpha, beta, zoom) = TOWN;
    let shot = TownShot {
        focus: focus(world),
        frame: None,
        alpha: Some(alpha),
        beta: Some(beta),
        zoom: Some(zoom),
        drift: Some(0.0),
        sway: Some(0.0),
        duration: Some(0.0),
        minute: None,
    };
    rig_on(world, fov, shot)
}

/// The rig bounded to the land and its landscape, `shot` cut to (the main menu's picture's: `client_game::menu`).
pub fn rig_on(world: &World, fov: f64, shot: TownShot) -> Menus {
    let mut rig = OverviewCamera::new(OverviewCameraTarget {
        alpha: 0.0,
        beta: 0.9,
        radius: 60.0,
        target: Xyz::default(),
        target_screen_offset: Xy::default(),
        fov,
    });
    let [x0, z0, x1, z1] = reach(world);
    let depth = world.storey_depth.unwrap_or(world.depth);
    rig.set_bounds(
        Some(OverviewBounds {
            x0: 0.0,
            z0: 0.0,
            x1: world.width,
            z1: depth,
        }),
        Some(OverviewBounds { x0, z0, x1, z1 }),
    );
    rig.set_shot(shot, true);
    Menus {
        rig,
        on: false,
        haze: [f64::NAN; 3],
    }
}

/// New game's town stage (U-07B, `setup/stage.rs`): what it reads of the town on screen and its camera.
impl super::LotView {
    /// The menus' rig, once the town has been framed by it (its first frame with a world).
    pub fn stage_rig(&mut self) -> Option<&mut OverviewCamera> {
        self.menus.as_mut().map(|m| &mut m.rig)
    }

    /// How far the menus' rig's camera is from what it looks at (m).
    pub fn stage_radius(&self) -> Option<f64> {
        self.menus.as_ref().map(|m| m.rig.pose().radius)
    }

    /// New game's town editor's ghosts drawn over the stage's town (U-07D: `menuScene.ghosts`), no thinner on screen than
    /// their least widths at `metres_per_px`; None: none.
    pub fn set_stage_ghosts(
        &mut self,
        ghosts: Option<&client_base::render_types::TownGhosts>,
        metres_per_px: f64,
    ) {
        use client_render::interact::town_ghosts::{Drape, stepped, town_ghosts};
        let lower = self.drawn_lower();
        let mesh = ghosts.map(|g| {
            let mut m = client_render::interact::mesh::Mesh::default();
            let plots = self.world.as_ref().map(|w| w.plots.clone());
            let house = |x: f64, z: f64| {
                let p = plots
                    .as_ref()?
                    .iter()
                    .find(|p| x >= p.x && x < p.x + p.w && z >= p.z && z < p.z + p.d)?;
                Some((p.house?, p.storeys.unwrap_or(1.0)))
            };
            let height = |x: f64, z: f64| self.land_height(x, z) - lower;
            let drape = Drape {
                height: &height,
                house: &house,
                scale: stepped(metres_per_px),
            };
            town_ghosts(&mut m, g, &drape);
            m
        });
        self.build.stage_ghosts = mesh;
        self.build.interact.changed = true;
    }

    /// New game's stage's lots lit (R-18, `menuScene.highlight`): each plot's states (`lot_lit::states`, by the
    /// world's plot index, eased: U-07R) on its pad; `far`, the share into the wash (`lot_lit::reach`). The lots lit
    /// steadily (None: as they were) are written into a list of their own only when they change, those fading each
    /// frame. Empty: none.
    pub fn set_stage_lit(
        &mut self,
        steady: Option<&[(usize, [f64; 5])]>,
        moving: &[(usize, [f64; 5])],
        far: f64,
    ) {
        use client_render::interact::lot_lit::{LitLot, lot_lit};
        let lower = self.drawn_lower();
        let mesh = |states: &[(usize, [f64; 5])]| {
            self.world.as_ref().filter(|_| !states.is_empty()).map(|w| {
                let lots: Vec<LitLot> = states
                    .iter()
                    .filter_map(|&(i, states)| {
                        let p = w.plots.get(i)?;
                        Some(LitLot {
                            rect: [p.x, p.z, p.w, p.d],
                            y: self.land_height(p.x + p.w / 2.0, p.z + p.d / 2.0) - lower,
                            public: p.public,
                            states,
                        })
                    })
                    .collect();
                let mut m = client_render::interact::mesh::Mesh::default();
                let first = w.plots.first().map_or([1.0, 1.0], |p| [p.w, p.d]);
                lot_lit(&mut m, &lots, far, first);
                m
            })
        };
        let (steady, mesh) = (steady.map(mesh), mesh(moving));
        if let Some(steady) = steady {
            self.build.set_stage_lit_steady(steady);
        }
        if mesh != self.build.stage_lit {
            self.build.stage_lit = mesh;
            self.build.interact.changed = true;
        }
    }

    /// New game's stage: an edited town's game started in this view's place (`menuScene.show`'s overview built again
    /// in place, U-07H): its simulation on the content this one started with; the town on screen stays drawn, with its
    /// camera, street, sky and manifests, till the new world's lot takes its place, and the street plans again only
    /// the chunks the edit changed. False (nothing done) while a lot is being built, or before the content came.
    pub fn stage_restart(&mut self, port: &web_sys::MessagePort, lot: &str, seed: f64) -> bool {
        if self.builds.busy() || self.next.is_some() {
            return false;
        }
        let mut l = self.loading.borrow_mut();
        if l.scene.is_some() || l.made.is_some() {
            return false;
        }
        let Some(content) = l.content_text.clone() else {
            return false;
        };
        // (The game before lets the simulation go without ending it: the new one's `init` replaces it.)
        if let Some(b) = l.bridge.take() {
            b.let_go();
        }
        // (The lot in view asked for with the start: an edited town keeps it, most often.)
        let view = self.viewing.map(|[x, z, w, d]| [x, z, x + w, z + d]);
        self.started_viewing = view;
        l.bridge = Some(SimBridge::start_in_view(
            port.clone(),
            &content,
            Source::Lot { lot, seed },
            Some(0.0),
            view,
            self.wake.clone(),
        ));
        drop(l);
        // (Its first world is taken on in place where it can be: `relay_town`.)
        self.relay = true;
        (self.viewed, self.game, self.sims_due, self.sims_running) = (false, None, None, false);
        self.early.clear();
        self.story = super::Story::default();
        (self.town_lots, self.cars_of, self.signals_of) = (None, None, None);
        true
    }

    /// New game's stage's lots laid otherwise than its simulation has them (U-07R: step 5's empty lot, a garden of
    /// another size), all of them (none: the simulation's town): taken on in place at the next frame as an edited town
    /// is (`relay_town`: the lots' ground, the street's chunks there and the lawn drawn again, the camera kept).
    pub fn stage_lots(&mut self, lots: Vec<StageLot>) {
        let same = lots.len() == self.stage_lots.len()
            && lots
                .iter()
                .zip(&self.stage_lots)
                .all(|(a, b)| a.0 == b.0 && Rc::ptr_eq(&a.1, &b.1));
        if !same {
            self.stage_lots = lots;
            self.relot = true;
            self.stand_due = true;
        }
    }

    /// The stage's lots' own cars, standing where each lot laid alone parks them (a house for the player: theirs, U-07S),
    /// and the simulation's rows of `cars` (the town's list) on those lots, not drawn: the simulation's rows stay its own.
    pub(super) fn stage_cars(
        &self,
        cars: &[client_base::protocol_world::CarInfo],
    ) -> (Vec<client_render::movers::CarInfo>, Vec<usize>) {
        let on = |plot: f64| {
            self.stage_lots
                .iter()
                .any(|(slot, _)| plot as usize == *slot)
        };
        let still = self
            .stage_lots
            .iter()
            .flat_map(|(_, p)| p.cars.iter().flatten())
            .map(|c| client_render::movers::CarInfo {
                body: c.body,
                paint: c.paint,
                age: c.age,
                x: c.x,
                z: c.z,
                yaw: c.yaw,
            })
            .collect();
        let off = (0..cars.len()).filter(|&i| on(cars[i].plot)).collect();
        (still, off)
    }

    /// The stage's towns taken on in place whose street is drawn again too (its changed chunks planned and uploaded),
    /// and when the last was (ms on the worker's clock: `performance.timeOrigin` + now).
    #[cfg(feature = "bench")]
    pub fn stage_drawn(&self) -> (u32, f64) {
        (self.drawn_again.1, self.drawn_again.2)
    }

    /// The towns put on screen so far (a lot made, or the stage's edited town taken on in place).
    pub fn remade(&self) -> u32 {
        self.remade
    }

    /// The lot in view is drawn by the street, its own drawing hidden (it changed in a town taken on in place).
    #[cfg(feature = "bench")]
    pub fn lot_handed(&self) -> bool {
        self.lot_handed
    }

    /// The town on screen, as the simulation sent it.
    pub fn stage_world(&self) -> Option<&std::rc::Rc<World>> {
        self.world.as_ref()
    }

    /// The land's height (m) at ground point (`x`, `z`): 0 off a land of its own.
    pub fn land_height(&self, x: f64, z: f64) -> f64 {
        self.ground
            .as_ref()
            .map_or(0.0, |g| g.layout.height_at(x, z))
    }

    /// How much lower than the town's own heights the street, the land and the camera are drawn (the focus lot's pad).
    pub(super) fn drawn_lower(&self) -> f64 {
        self.street
            .as_ref()
            .and_then(|s| s.borrow().pad())
            .unwrap_or(0.0)
    }

    /// Where the town point `p` shows on a canvas `w` × `h` CSS px as last framed: None behind the camera.
    pub fn stage_project(&self, p: [f64; 3], w: f64, h: f64) -> Option<[f64; 2]> {
        self.now.as_ref()?;
        self.play
            .camera
            .project(p[0], p[1] - self.drawn_lower(), p[2], w, h)
    }

    /// The land under canvas point (`sx`, `sy`) of a canvas `w` × `h` CSS px: the ray marched against the land's
    /// heights, the crossing narrowed down; None over the sky or past `REACH` m.
    pub fn stage_pick(&self, sx: f64, sy: f64, w: f64, h: f64) -> Option<[f64; 3]> {
        const REACH: f64 = 8000.0;
        self.now.as_ref()?;
        let lower = self.drawn_lower();
        let (o, d) = self.play.camera.ray(sx, sy, w, h);
        let at = |t: f64| [o[0] + d[0] * t, o[1] + d[1] * t + lower, o[2] + d[2] * t];
        let under = |t: f64| {
            let p = at(t);
            p[1] <= self.land_height(p[0], p[2])
        };
        let (mut a, mut t) = (0.0, 0.5);
        while t < REACH && !under(t) {
            a = t;
            t += (t * 0.01).max(0.5);
        }
        if t >= REACH {
            return None;
        }
        for _ in 0..24 {
            let m = (a + t) / 2.0;
            if under(m) { t = m } else { a = m }
        }
        let p = at(t);
        Some([p[0], self.land_height(p[0], p[2]), p[2]])
    }
}

impl super::LotView {
    /// Where the ray through canvas point (`sx`, `sy`) meets the level `level` m (x, z), no further than `reach` m
    /// along it; None if it rises (`rayToLevel`).
    pub fn stage_level(
        &self,
        sx: f64,
        sy: f64,
        w: f64,
        h: f64,
        level: f64,
        reach: f64,
    ) -> Option<[f64; 2]> {
        self.now.as_ref()?;
        let (o, d) = self.play.camera.ray(sx, sy, w, h);
        if d[1] > -1e-3 {
            return None;
        }
        let t = reach.min((level - self.drawn_lower() - o[1]) / d[1]);
        (t > 0.0).then(|| [o[0] + d[0] * t, o[2] + d[2] * t])
    }
}

/// New game's stage's edited town taken on in place of the one on screen (U-07H; `TownOverview.build`'s partial
/// rebuild and the landscape's `refreshLawn` in the TS), a part a frame so no frame is long (U-07J; the TS's
/// `showTown` is sliced too): the ground's roads and pads drawn again where lots came, went or moved (`relay_town`),
/// then the street laid out again, its chunks the edit changed planned again (the frames' streaming uploads them),
/// then the lawn's town mask made again where it could differ (`relaid_changes`) and its patches settled on the pads
/// there (`Relaying::step`). The lot in view, the woods, the water and the sky stay (the TS keeps its nature too).
pub(super) struct Relaying {
    pub world: Rc<World>,
    plot: [f64; 4],
    /// The lot in view drawn by the street as every other lot (its house, things and garden on the lot out of sight):
    /// it changed (U-08B), or did before. The TS's stage has no lot in view: every lot is its street's.
    pub handed: bool,
    /// The lot in view's pad: the lawn's patches were lowered by it when made (`lawn_parts`).
    datum: f32,
    /// Where the ground changed (m).
    changed: Option<[f64; 4]>,
    street_done: bool,
}

/// `Relaying`'s first part, the ground: None (nothing done) where the town cannot be taken on in place: no ground or
/// street to take it on, another land, or the street is not streamed; then the lot is built as any world is. The lot in
/// view changed (its house, things or size; or `handed` before) is handed to the street (`Relaying::handed`).
#[allow(clippy::type_complexity)]
pub(super) fn relay_town(
    world: &Rc<World>,
    view: Option<&ViewRect>,
    was: Option<&World>,
    (builds, stream, handed): (&client_render::world::ladder::Builds<Rc<World>>, bool, bool),
    (lot, ground, street): (
        &mut Option<client_render::lot::Lot>,
        &mut Option<client_render::ground::Ground<'static>>,
        &Option<Rc<RefCell<client_render::street::Street>>>,
    ),
    ready: bool,
    gpu: &client_render::device::Gpu,
) -> Option<Relaying> {
    let (Some(lot), Some(ground), Some(_), true) = (lot.as_mut(), ground.as_mut(), street, ready)
    else {
        return None;
    };
    let (was, v) = (was?, view?);
    let plot = [v.x, v.z, v.w, v.d];
    if !stream || builds.view() != Some(v) {
        return None;
    }
    let handed = handed || !same_lot(was, world, plot);
    let land = super::land_structure(world);
    if !ground.layout.can_relay(&land) {
        return None;
    }
    // (The pad the ground was made round: the lot in view's then, kept when it moves or goes.)
    let datum = ground.looks.datum as f32;
    // shortcut: the land's world is leaked, as `land_ground` leaks one a build (the layout borrows it).
    let land: &'static client_base::protocol_world::WorldStructure = Box::leak(Box::new(land));
    let changed = ground.relay(lot, gpu, land);
    Some(Relaying {
        world: world.clone(),
        plot,
        handed,
        datum,
        changed,
        street_done: false,
    })
}

impl Relaying {
    /// The next part (the street, then the lawn). True once all are done.
    #[allow(clippy::type_complexity)]
    pub(super) fn step(
        &mut self,
        (lot, ground, street): (
            &mut Option<client_render::lot::Lot>,
            &mut Option<client_render::ground::Ground<'static>>,
            &Option<Rc<RefCell<client_render::street::Street>>>,
        ),
        (assets, content, looks): (
            &Option<Rc<super::Assets>>,
            &Option<Rc<client_base::content_index::Content>>,
            &Option<client_scene::house::HouseLooks>,
        ),
        gpu: &client_render::device::Gpu,
    ) -> bool {
        use client_scene::nature::grass::{patch_span, reground_grass, settle_pads};
        let (Some(lot), Some(ground)) = (lot.as_mut(), ground.as_mut()) else {
            return true;
        };
        if !self.street_done {
            self.street_done = true;
            if let (Some(street), Some(assets), Some(content), Some(looks)) =
                (street, assets, content, looks)
            {
                super::street::retake(
                    street,
                    &self.world,
                    (!self.handed).then_some(self.plot),
                    (assets, content, looks),
                );
            }
            return false;
        }
        let Some(lawn) = &mut lot.lawn else {
            return true;
        };
        // (The land first: the patches marked with the town's mask read where its steps are, `settle_pads`.)
        if let Some([x0, z0, x1, z1]) = self.changed {
            let field = &mut lawn.field;
            let lift = |field: &mut client_scene::nature::grass::GrassField, by: f32| {
                for k in (0..field.ground.len()).step_by(3) {
                    field.ground[k] += by;
                }
            };
            lift(field, self.datum);
            let painter = ground.layout.painter();
            reground_grass(field, &painter, x0, z0, x1, z1);
            let [i0, j0, i1, j1] = patch_span(field, x0, z0, x1, z1);
            settle_pads(field, &painter, i0, j0, i1, j1);
            lift(field, -self.datum);
            lawn.land_changed(gpu, false);
        }
        // (Only where the lawn could differ, and where the land changed: the patches read its grassiness.)
        let next = super::lawn_structure(&self.world);
        let was = lawn.field.made_for().cloned();
        let rects = was.as_ref().and_then(|was| {
            let mut rects = client_scene::nature::relaid_changes(was, &next)?;
            rects.extend(self.changed.map(|[x0, z0, x1, z1]| {
                [
                    x0.floor().max(0.0),
                    z0.floor().max(0.0),
                    x1.ceil().min(next.width - 1.0),
                    z1.ceil().min(next.depth - 1.0),
                ]
            }));
            Some(rects)
        });
        let change = (was.as_ref().zip(rects.as_deref()))
            .map(|(was, rects)| client_scene::nature::LawnChange { was, rects });
        if lawn.refresh(gpu, &next, None, None, change.as_ref()).remade {
            ground.regroup(lot, gpu);
        }
        true
    }
}

/// The things of lot `plot` the new game `b` numbers otherwise than `a` (`same_lot`'s, paired in their order): old id
/// to new, for the lot in view taken on in place (U-08E).
pub(super) fn renumbering(a: &World, b: &World, plot: [f64; 4]) -> HashMap<i64, f64> {
    let [x, z, w, d] = plot;
    let things = |t: &World| -> Vec<f64> {
        t.objects
            .iter()
            .filter(|o| o.x >= x && o.x < x + w && o.z >= z && o.z < z + d)
            .map(|o| o.id)
            .collect()
    };
    (things(a).into_iter().zip(things(b)))
        .filter(|(p, q)| p != q)
        .map(|(p, q)| (p as i64, q))
        .collect()
}

/// Whether lot `plot` (x, z, w, d) is the same in both worlds: the world's size, the lot, its walls, its things (but
/// their ids: a lot gone before it in a new game shifts them), its porches and garage. (`ladder::unpatchable` reads the
/// whole town's porches, garages and ids, which another lot's edit changes.)
fn same_lot(a: &World, b: &World, plot: [f64; 4]) -> bool {
    use client_render::world::ladder::same_object;
    let [x, z, w, d] = plot;
    let inside = |px: f64, pz: f64| px >= x && px < x + w && pz >= z && pz < z + d;
    let index = |t: &World| t.plots.iter().position(|p| [p.x, p.z, p.w, p.d] == plot);
    let (Some(ia), Some(ib)) = (index(a), index(b)) else {
        return false;
    };
    let (pa, pb) = (&a.plots[ia], &b.plots[ib]);
    if (a.width, a.depth, a.storeys, a.storey_depth, a.basement)
        != (b.width, b.depth, b.storeys, b.storey_depth, b.basement)
        || (pa.house, pa.roof, pa.storeys, pa.kind) != (pb.house, pb.roof, pb.storeys, pb.kind)
    {
        return false;
    }
    let walls = |t: &World| -> Vec<client_base::protocol_build::WallEdge> {
        t.walls
            .iter()
            .filter(|e| inside(e.x, e.z))
            .cloned()
            .collect()
    };
    if walls(a) != walls(b) {
        return false;
    }
    let things = |t: &World| -> Vec<_> {
        t.objects
            .iter()
            .filter(|o| inside(o.x, o.z))
            .cloned()
            .collect()
    };
    let (ta, tb) = (things(a), things(b));
    let same = |p: &client_base::protocol_build::ObjectPlacement,
                q: &client_base::protocol_build::ObjectPlacement| {
        let mut q = q.clone();
        q.id = p.id;
        same_object(p, &q)
    };
    if ta.len() != tb.len() || ta.iter().zip(&tb).any(|(p, q)| !same(p, q)) {
        return false;
    }
    // (Each by its lot's index, which may differ.)
    let (fa, fb) = (ia as f64, ib as f64);
    let porches = |t: &World, i: f64| -> Vec<_> {
        t.porches
            .iter()
            .flat_map(|l| l.iter())
            .filter(|p| p.plot == i)
            .map(|p| (p.axis, p.x, p.z, p.out))
            .collect()
    };
    let pieces = |t: &World, i: f64| -> Vec<_> {
        t.porch_pieces
            .iter()
            .flat_map(|l| l.iter())
            .filter(|p| p.plot == i)
            .map(|p| (p.kind, p.x, p.z, p.w, p.d, p.rot))
            .collect()
    };
    let garages = |t: &World, i: f64| -> Vec<_> {
        t.garages
            .iter()
            .flat_map(|l| l.iter())
            .filter(|g| g.plot == i)
            .map(|g| (g.x0, g.z0, g.x1, g.z1, g.rot))
            .collect()
    };
    porches(a, fa) == porches(b, fb)
        && pieces(a, fa) == pieces(b, fb)
        && garages(a, fa) == garages(b, fb)
}

/// A lot of New game's stage laid otherwise than its simulation has it (U-07R: step 5's empty lot, a garden of another
/// size; `ChooseHome`'s `homeTown` and `withGarden` shown): its slot, and the town as `preview_world` lays that lot alone.
pub type StageLot = (usize, Rc<client_base::protocol_world::WorldStructure>);

/// `spliced`, but where the simulation's town `base` changed none of the parts a splice touches since `last` (the town
/// spliced last and what it made), those parts are taken from what it made: a delivery that moved only the residents
/// or the households costs no splice, and the lots keep their list (the lit lots key on it).
pub(super) fn spliced_again(
    base: &World,
    lots: &[StageLot],
    last: Option<&(Rc<World>, Rc<World>)>,
) -> World {
    let Some((was, made)) = last else {
        return spliced(base, lots);
    };
    let same = Rc::ptr_eq(&base.walls, &was.walls)
        && Rc::ptr_eq(&base.openings, &was.openings)
        && Rc::ptr_eq(&base.objects, &was.objects)
        && Rc::ptr_eq(&base.rooms, &was.rooms)
        && Rc::ptr_eq(&base.plots, &was.plots)
        && opt_same(&base.diagonals, &was.diagonals)
        && opt_same(&base.fences, &was.fences)
        && opt_same(&base.floors, &was.floors)
        && opt_same(&base.garages, &was.garages)
        && opt_same(&base.porches, &was.porches)
        && opt_same(&base.porch_pieces, &was.porch_pieces)
        && opt_same(&base.meta, &was.meta);
    if !same {
        return spliced(base, lots);
    }
    World {
        walls: made.walls.clone(),
        openings: made.openings.clone(),
        objects: made.objects.clone(),
        rooms: made.rooms.clone(),
        plots: made.plots.clone(),
        diagonals: made.diagonals.clone(),
        fences: made.fences.clone(),
        floors: made.floors.clone(),
        garages: made.garages.clone(),
        porches: made.porches.clone(),
        porch_pieces: made.porch_pieces.clone(),
        meta: made.meta.clone(),
        ..base.clone()
    }
}

fn opt_same<T>(a: &Option<Rc<T>>, b: &Option<Rc<T>>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => Rc::ptr_eq(a, b),
        (None, None) => true,
        _ => false,
    }
}

/// `base` (the simulation's town) with each of `lots` laid in place of its own: whatever stood on the slot's old lot
/// and on the ground its new one takes (every storey of it: walls, openings, fences, floors, things, rooms, its
/// garage, porch and paths) taken off, and the lot's own put there. (Its cars: `stage_cars`.)
pub(super) fn spliced(base: &World, lots: &[StageLot]) -> World {
    use client_base::protocol_build::Axis;
    let mut w = base.clone();
    let rows = w.storey_depth.unwrap_or(w.depth).max(1.0);
    let width = w.width as usize;
    let mut next = w.objects.iter().fold(0.0, |m: f64, o| m.max(o.id + 1.0));
    for (slot, p) in lots {
        let (Some(old), Some(new)) = (base.plots.get(*slot), p.plots.first()) else {
            continue;
        };
        let (x0, z0) = (old.x.min(new.x), old.z.min(new.z));
        let (x1, z1) = (
            (old.x + old.w).max(new.x + new.w),
            (old.z + old.d).max(new.z + new.d),
        );
        let tile = |x: f64, z: f64| {
            let z = z.rem_euclid(rows);
            x >= x0 && x < x1 && z >= z0 && z < z1
        };
        let edge = |axis: &Axis, x: f64, z: f64| {
            let z = z.rem_euclid(rows);
            match axis {
                Axis::H => x >= x0 && x < x1 && z >= z0 && z <= z1,
                Axis::V => x >= x0 && x <= x1 && z >= z0 && z < z1,
            }
        };
        let walls = Rc::make_mut(&mut w.walls);
        walls.retain(|e| !edge(&e.axis, e.x, e.z));
        walls.extend(p.walls.iter().cloned());
        let openings = Rc::make_mut(&mut w.openings);
        openings.retain(|o| !edge(&o.edge.axis, o.edge.x, o.edge.z));
        openings.extend(p.openings.iter().cloned());
        if let Some(d) = &mut w.diagonals {
            Rc::make_mut(d).retain(|d| !tile(d.x, d.z));
        }
        if let Some(f) = &mut w.fences {
            let fences = Rc::make_mut(f);
            fences.retain(|f| !edge(&f.axis, f.x, f.z));
            fences.extend(p.fences.iter().flatten().cloned());
        }
        if let Some(f) = &mut w.floors {
            Rc::make_mut(f).retain(|f| !tile(f[0], f[1]));
        }
        let objects = Rc::make_mut(&mut w.objects);
        objects.retain(|o| !tile(o.x.floor(), o.z.floor()));
        for o in &p.objects {
            objects.push(Rc::new(client_base::protocol_build::ObjectPlacement {
                id: next,
                ..o.clone()
            }));
            next += 1.0;
        }
        let rooms = Rc::make_mut(&mut w.rooms);
        for z in z0 as usize..z1 as usize {
            for x in x0 as usize..(x1 as usize).min(width) {
                let mut k = z;
                while let Some(r) = rooms.get_mut(k * width + x) {
                    // (The ground storey's from the lot laid alone; the storeys over it emptied.)
                    *r = if k == z {
                        p.rooms.get(z * width + x).copied().unwrap_or(0)
                    } else {
                        0
                    };
                    k += rows as usize;
                }
            }
        }
        let plots = Rc::make_mut(&mut w.plots);
        plots[*slot] = client_base::protocol_town::PlotInfo {
            id: old.id,
            name: old.name.clone(),
            hours: old.hours.clone(),
            ..new.clone()
        };
        let mine = |plot: f64| plot as usize == *slot;
        // (Its cars are not the town's: they keep the simulation's rows, and the lot's stand apart, `stage_cars`.)
        if let Some(g) = &mut w.garages {
            let garages = Rc::make_mut(g);
            garages.retain(|g| !mine(g.plot));
            garages.extend(p.garages.iter().flatten().map(|g| {
                client_base::protocol_world::GarageInfo {
                    plot: *slot as f64,
                    ..g.clone()
                }
            }));
        }
        if let Some(q) = &mut w.porches {
            let porches = Rc::make_mut(q);
            porches.retain(|q| !mine(q.plot));
            porches.extend(p.porches.iter().flatten().map(|q| {
                client_base::protocol_world::PorchInfo {
                    plot: *slot as f64,
                    ..q.clone()
                }
            }));
        }
        if let Some(q) = &mut w.porch_pieces {
            Rc::make_mut(q).retain(|q| !mine(q.plot));
        }
        if let Some(meta) = &mut w.meta
            && let Some(paths) = &mut Rc::make_mut(meta).paths
        {
            // (Its paths and drive: those in or touching the lot, out to the road too.)
            paths.retain(|r| r.x > x1 || r.x + r.w < x0 || r.z > z1 || r.z + r.d < z0);
            paths.extend(
                p.meta
                    .iter()
                    .flat_map(|m| m.paths.iter().flatten())
                    .cloned(),
            );
        }
    }
    w
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn world(plots: &[[f64; 4]], things: &[(u32, f64)], porch_on: f64) -> World {
        let plots = plots
            .iter()
            .enumerate()
            .map(|(i, [x, z, w, d])| {
                serde_json::from_value(json!({ "id": i, "name": "", "x": x, "z": z, "w": w, "d": d,
                    "public": false, "entry": null, "house": null }))
                .expect("a plot")
            })
            .collect();
        let objects = things
            .iter()
            .map(|&(id, x)| {
                Rc::new(
                    serde_json::from_value(
                        json!({ "id": id, "def": "sofa", "x": x, "z": 2, "rot": 0, "w": 1,
                        "d": 1, "quality": 0, "sellValue": 10 }),
                    )
                    .expect("a thing"),
                )
            })
            .collect();
        let porch = json!([{ "plot": porch_on, "axis": "h", "x": 1, "z": 1, "out": 1 }]);
        World {
            width: 100.0,
            depth: 100.0,
            plots: Rc::new(plots),
            objects: Rc::new(objects),
            porches: Some(Rc::new(serde_json::from_value(porch).expect("porches"))),
            ..World::default()
        }
    }

    #[test]
    fn a_lot_laid_again_replaces_only_what_stood_on_it() {
        // Two lots, a wall and a thing on each; the first laid again empty, its plot keeping its id and name.
        let mut base = world(
            &[[0.0, 0.0, 10.0, 10.0], [20.0, 0.0, 10.0, 10.0]],
            &[(1, 3.0), (2, 25.0)],
            0.0,
        );
        base.walls = Rc::new(
            serde_json::from_value(
                json!([{ "axis": "h", "x": 4, "z": 5 }, { "axis": "v", "x": 24, "z": 5 }]),
            )
            .expect("walls"),
        );
        let empty: client_base::protocol_world::WorldStructure = serde_json::from_value(json!({
            "version": 0, "lotVersion": 0, "mode": "living", "width": 100, "depth": 100, "objects": [], "sims": [],
            "households": [], "exits": [], "rooms": [], "walls": [], "openings": [],
            "plots": [{ "id": 0, "name": "", "x": 0, "z": 0, "w": 12, "d": 10, "public": false, "entry": null,
                "house": null }],
            "meshes": { "walls": { "positions": [], "normals": [], "uvs": [], "indices": [] },
                "wallsLow": { "positions": [], "normals": [], "uvs": [], "indices": [] },
                "floors": { "positions": [], "normals": [], "uvs": [], "indices": [] } }
        }))
        .expect("a lot laid alone");
        let w = spliced(&base, &[(0, Rc::new(empty))]);
        assert_eq!(w.walls.len(), 1);
        assert_eq!(w.walls[0].x, 24.0);
        assert_eq!(w.objects.iter().map(|o| o.id).collect::<Vec<_>>(), [2.0]);
        assert_eq!((w.plots[0].w, w.plots[0].house), (12.0, None));
        assert_eq!(w.plots[1], base.plots[1]);
        // The porch of the lot laid again went with it (the town keeps the list it had).
        assert!(w.porches.as_ref().is_some_and(|p| p.is_empty()));
        // None laid again: the town as it was.
        assert_eq!(spliced(&base, &[]).walls.len(), 2);
    }

    #[test]
    fn a_lot_is_the_same_whatever_else_the_town_did() {
        let home = [0.0, 0.0, 10.0, 10.0];
        let a = world(
            &[home, [20.0, 0.0, 10.0, 10.0]],
            &[(1, 3.0), (2, 25.0)],
            0.0,
        );
        // A lot gone after it, its things' ids moved on, another lot's porch: the same lot.
        let b = world(&[home], &[(7, 3.0)], 0.0);
        assert!(same_lot(&a, &b, home));
        // Its thing takes the new game's number; the other lot's are not its.
        assert_eq!(renumbering(&a, &b, home), HashMap::from([(1, 7.0)]));
        assert!(renumbering(&a, &a, home).is_empty());
        // A thing of its own moved, or its porch gone: not.
        assert!(!same_lot(&a, &world(&[home], &[(1, 4.0)], 0.0), home));
        assert!(!same_lot(&a, &world(&[home], &[(1, 3.0)], 5.0), home));
        // The lot itself gone: not.
        assert!(!same_lot(
            &a,
            &world(&[[20.0, 0.0, 10.0, 10.0]], &[], 0.0),
            home
        ));
    }
}
