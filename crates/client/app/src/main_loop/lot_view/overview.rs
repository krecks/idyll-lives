//! The menus' town's camera (`cam=town`, `debug/bench.ts` `showTown`): the overview's rig (`OverviewCamera`) framing
//! the main town's lots as the main menu frames it, its land kept in bounds with the landscape round it.

use client_base::render_types::{TownShot, ViewRect};
use client_game::bridge::{SimBridge, Source, World};
use client_scene::overview_camera::{
    OverviewBounds, OverviewCamera, OverviewCameraTarget, Xy, Xyz,
};
use std::cell::RefCell;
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
    /// world's plot index) on its pad; `far`, the share into the wash (`lot_lit::reach`). Empty: none.
    pub fn set_stage_lit(&mut self, states: &[(usize, [f64; 5])], far: f64) {
        use client_render::interact::lot_lit::{LitLot, lot_lit};
        let lower = self.drawn_lower();
        let mesh = self.world.as_ref().filter(|_| !states.is_empty()).map(|w| {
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
            lot_lit(&mut m, &lots, far);
            m
        });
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
        l.bridge = Some(SimBridge::start(
            port.clone(),
            &content,
            Source::Lot { lot, seed },
            Some(0.0),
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

    /// The towns put on screen so far (a lot made, or the stage's edited town taken on in place).
    pub fn remade(&self) -> u32 {
        self.remade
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
    /// The lot in view's pad: the lawn's patches were lowered by it when made (`lawn_parts`).
    datum: f32,
    /// Where the ground changed (m).
    changed: Option<[f64; 4]>,
    street_done: bool,
}

/// `Relaying`'s first part, the ground: None (nothing done) where the town cannot be taken on in place: the lot in
/// view changed (its house, things or size), no ground or street to take it on, another land, or the street is not
/// streamed; then the lot is built as any world is.
#[allow(clippy::type_complexity)]
pub(super) fn relay_town(
    world: &Rc<World>,
    view: Option<&ViewRect>,
    was: Option<&World>,
    (builds, stream): (&client_render::world::ladder::Builds<Rc<World>>, bool),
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
    if !stream || builds.view() != Some(v) || !same_lot(was, world, plot) {
        return None;
    }
    let land = super::land_structure(world);
    if !ground.layout.can_relay(&land) {
        return None;
    }
    let [x, z, w, d] = plot;
    let datum = ground
        .layout
        .pad_at(x + w / 2.0, z + d / 2.0)
        .unwrap_or(0.0) as f32;
    // shortcut: the land's world is leaked, as `land_ground` leaks one a build (the layout borrows it).
    let land: &'static client_base::protocol_world::WorldStructure = Box::leak(Box::new(land));
    let changed = ground.relay(lot, gpu, land);
    Some(Relaying {
        world: world.clone(),
        plot,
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
                    Some(self.plot),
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
