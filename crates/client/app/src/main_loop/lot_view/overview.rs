//! The menus' town's camera (`cam=town`, `debug/bench.ts` `showTown`): the overview's rig (`OverviewCamera`) framing
//! the main town's lots as the main menu frames it, its land kept in bounds with the landscape round it.

use client_base::render_types::{TownShot, ViewRect};
use client_game::bridge::World;
use client_scene::overview_camera::{
    OverviewBounds, OverviewCamera, OverviewCameraTarget, Xy, Xyz,
};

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

    /// Another stage's game took the simulation over (U-07D): this one, still drawn, is let go without ending it.
    pub fn stage_let_go(&self) {
        if let Some(b) = self.loading.borrow().bridge.as_ref() {
            b.let_go();
        }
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
