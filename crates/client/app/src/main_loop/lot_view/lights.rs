//! The frame's light: the hour's minute, the lamps' levels and their shadows.

use super::{LotGlows, LotView, Storeys, light_storey};
use client_base::storeys::{StoreyLayout, storey_row};
use client_render::contents::PlotView;
use client_render::frame::Renderer;
use client_render::lamps;
use client_render::lot::{Camera, Light};
use client_render::policy::lamp_shadows::ShadowLamp;
use client_scene::environment::{Lighting, lighting_at};
use client_scene::look::LOOK;
use std::rc::Rc;
impl LotView {
    /// The minute the frame is lit at: the bench's or the menus' hour at once, else the clock's in steps.
    pub(super) fn light_minute(&mut self, hour: Option<f64>, now: f64, renderer: &Renderer) -> f64 {
        match hour
            .or(self.still.then_some(client_game::menu::MENU_MINUTE / 60.0))
            .or(self.stage.map(|m| m / 60.0))
        {
            Some(hour) => {
                self.light.light(hour * 60.0, now);
                hour * 60.0
            }
            None => self.light.minute(
                self.minute,
                now,
                self.speed,
                renderer.quality.settings.lighting_step,
            ),
        }
    }

    /// The lamps by the hour and who is up: their order, levels, glows and the lights written.
    pub(super) fn lamps_frame(&mut self, renderer: &mut Renderer, light: &Light, now: f64) {
        let lot = self.lot.as_mut().expect("made");
        if let Some(state) = &mut self.lamps {
            let many = renderer.quality.settings.clustered_lamps;
            let mut lit = Lighting::default();
            lighting_at(light.minute, &LOOK, &mut lit);
            let night = (lit.lamps, lit.exposure, many, renderer.diag.has("nolamps"));
            let slots = if many { lamps::MANY } else { lamps::FEW };
            let mut placed = false;
            // (Down in the basement every light is on by day too, as bright as at night.)
            let view = self.view.as_ref().map_or(0.0, |v| v.storey);
            state.levels.storey = view as i32;
            if state.order.is_empty() || (state.dirty && state.placed.lights.len() > slots) {
                // The order the lights take: switched-off lamps last (`assign`, again when they are short).
                let off = self.lamps_off.clone().unwrap_or_default();
                state.order = lamps::assign(
                    &state.placed.lights,
                    |id| off.contains(&id),
                    |l| (light_storey(l) - view).abs() as i32,
                );
                state.levels.place(lamps::uses(&state.order, many));
                placed = true;
            }
            let mut glows = LotGlows(self.contents.as_mut());
            if state.night != Some(night) {
                state.levels.apply_lighting(night.0, night.1, &mut glows);
            }
            let told = state.levels.frame(
                ((now - state.last) / 1000.0).max(0.0),
                &state.dark,
                &state.awake,
                &mut glows,
            );
            if let Some(c) = glows.0
                && c.apply(lot)
            {
                renderer.gate.scene_changed();
            }
            state.last = now;
            if state.dirty || told.lights || state.night != Some(night) {
                let n = lamps::Night {
                    lamps: night.0,
                    exposure: night.1,
                    basement: view < 0.0,
                    town: false,
                    many,
                    off: night.3,
                };
                let lit = lamps::light(
                    &state.order,
                    &state.levels,
                    &n,
                    |room| state.placed.dimmed.contains(&u32::from(room)),
                    &state.placed.rooms,
                );
                // The lamps as their shadows need them: lit ones are those with a record.
                if let Some(shadow) = &mut lot.lamp {
                    let at: Vec<Option<ShadowLamp>> = state
                        .order
                        .iter()
                        .enumerate()
                        .map(|(i, l)| {
                            // (In its storey's lot rows, as the shadows' view reads the storey: `Storeys`.)
                            let row = self
                                .view
                                .as_ref()
                                .map_or(0.0, |v| storey_row(&v.layout, light_storey(l)));
                            Some(ShadowLamp {
                                x: l.x,
                                y: l.y,
                                z: l.z + row,
                                room: u32::from(l.room),
                                lamp: l.lamp,
                                casts: l.casts,
                                lit: lit.light.contains(&i),
                            })
                        })
                        .collect();
                    if placed {
                        shadow.placed(&at, now);
                    } else {
                        shadow.set_lamps(&at);
                    }
                }
                lot.set_lamps(&renderer.gpu, &lit);
                self.lit = (lit.lit, lit.crossing);
                state.night = Some(night);
                state.dirty = false;
                renderer.gate.scene_changed();
            }
        }
    }

    /// The lamps' shadows: which cast, their fades, the layers to draw (nearest what the camera looks at).
    pub(super) fn lamp_shadows_frame(
        &mut self,
        renderer: &mut Renderer,
        camera: &Camera,
        dt: f64,
        now: f64,
    ) {
        let lot = self.lot.as_mut().expect("made");
        if let Some(shadow) = &mut lot.lamp {
            let target = (f64::from(camera.target[0]), f64::from(camera.target[2]));
            let view = self.view.clone().unwrap_or(PlotView {
                layout: StoreyLayout::default(),
                plot: [0.0; 4],
                storey: 0.0,
                closed: Rc::default(),
            });
            if shadow.plan(
                &mut renderer.budget,
                dt / 1000.0,
                target,
                &Storeys(view),
                now,
            ) {
                lot.lamps_changed();
                renderer.gate.scene_changed();
            }
        }
    }
}
