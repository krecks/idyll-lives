//! The frame's outdoors: the ground, its water and haze, and the plants, by the camera.

use super::{LotView, TOWN_FADE};
use client_render::frame::Renderer;
use client_render::lot::Camera;
use client_render::pipelines::{Layouts, Set};
use client_render::water::WATER_HZ;
impl LotView {
    /// The ground's levels by the camera's target, the town's map by the town view's blend, its water and haze.
    pub(super) fn ground_frame(
        &mut self,
        renderer: &mut Renderer,
        pipelines: Option<&(Layouts, Set)>,
        camera: &Camera,
        (w, h): (u32, u32),
    ) {
        let lot = self.lot.as_mut().expect("made");
        if let Some(ground) = &mut self.ground {
            let (blend, radius) = self.town;
            // (None in the menus' town: its street draws the roads.)
            let menus = self.menus.as_ref().is_some_and(|m| m.on);
            let map = if renderer.diag.has("notownground") || menus {
                0.0
            } else {
                (blend / TOWN_FADE).min(1.0)
            };
            let target = (f64::from(camera.target[0]), f64::from(camera.target[2]));
            let town = if renderer.diag.has("notownwoods") {
                0.0
            } else {
                blend
            };
            if ground.frame(lot, &renderer.gpu, target, (town, radius), map) {
                renderer.gate.scene_changed();
            }
            // Its water: what changed written; flowing in view, a held view goes on at `WATER_HZ`.
            if let Some(water) = &mut self.water {
                if water.sync(lot, &renderer.gpu) {
                    renderer.gate.scene_changed();
                }
                let flows = lot.outdoor_draws.flowing && water.in_view(&lot.main_view());
                renderer.gate.flow(flows.then_some(WATER_HZ));
            }
            // The haze at the landscape's edge, only from an eye past it looking back at its cut edge.
            let l = &ground.layout;
            let (lw, ld) = client_render::ground::tiles::world_size(l);
            let reach = client_scene::land_veil::VeilBox {
                x0: -l.ring,
                z0: -l.ring,
                x1: lw + l.ring,
                z1: ld + l.ring,
            };
            let datum = ground.looks.datum;
            let [ex, ey, ez] = camera.eye.map(f64::from);
            let [tx, ty, tz] = camera.target.map(f64::from);
            let r = ((ex - tx).powi(2) + (ey - ty).powi(2) + (ez - tz).powi(2))
                .sqrt()
                .max(1e-6);
            let orbit = (
                (ez - tz).atan2(ex - tx),
                ((ey - ty) / r).clamp(-1.0, 1.0).acos(),
            );
            let lens = (f64::from(camera.fov), f64::from(w) / f64::from(h.max(1)));
            // (The menus' town: the veil by the camera's distance and the curtain always.)
            let menus = self.menus.as_mut().filter(|m| m.on);
            let told = match menus {
                Some(m) => {
                    let now = [r, ex, ez];
                    let was = std::mem::replace(&mut m.haze, now) != now;
                    if was {
                        self.haze.set(reach, &|x, z| l.height_at(x, z), "world");
                        self.haze.show(Some(r), ex, ez, lot.outdoor_block());
                    }
                    was
                }
                None => self.haze.world(
                    reach,
                    &|x, z| l.height_at(x, z),
                    "world",
                    [ex, ey + datum, ez],
                    orbit,
                    lens,
                    lot.outdoor_block(),
                ),
            };
            if told {
                renderer.gate.scene_changed();
            }
            if let Some((_, set)) = pipelines {
                self.haze.upload(lot, &renderer.gpu, set, datum);
            }
        }
    }

    /// The plants' squares by the camera's target, all the woods in the town view, their cards baked a step a frame.
    pub(super) fn plants_frame(
        &mut self,
        renderer: &mut Renderer,
        camera: &Camera,
        cards_slice: f64,
    ) {
        let lot = self.lot.as_mut().expect("made");
        if let Some(plants) = &mut self.plants {
            // (The cards' bake, a step a frame until every one is in.)
            if plants.baking() > 0 {
                let clock = renderer.gpu.hooks.now;
                let (until, settling) = (clock() + cards_slice, cards_slice > 0.0);
                if let Some((all, most)) =
                    plants.bake(&renderer.gpu, lot, &mut || settling && clock() < until)
                {
                    web_sys::console::log_1(
                        &format!("[client] the trees' cards baked: {all:.0} ms in all, {most:.1} ms the longest step")
                            .into(),
                    );
                }
                renderer.gate.scene_changed();
            }
            let target = (f64::from(camera.target[0]), f64::from(camera.target[2]));
            plants.whole = self.menus.as_ref().is_some_and(|m| m.on);
            if plants.frame(lot, target, camera.eye.map(f64::from), self.town.0 > 0.0) {
                renderer.gate.scene_changed();
            }
        }
    }
}
