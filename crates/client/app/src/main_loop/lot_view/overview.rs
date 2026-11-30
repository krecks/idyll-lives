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
