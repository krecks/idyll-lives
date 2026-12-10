//! The frame's light: the hour's minute, the lamps' levels and their shadows.

use super::{LotGlows, LotView, Storeys, light_storey};
use client_base::lens::WALL_HEIGHT;
use client_base::protocol_build::ObjectPlacement;
use client_base::storeys::{StoreyLayout, object_centre, storey_of_row, storey_row, storey_shown};
use client_base::weather::{WeatherState, weather_at};
use client_render::contents::PlotView;
use client_render::frame::Renderer;
use client_render::lamps;
use client_render::lot::{Camera, Light};
use client_render::policy::lamp_shadows::ShadowLamp;
use client_scene::environment::{Lighting, lighting_at};
use client_scene::look::LOOK;
use client_scene::world_fx::{WorldEmitter, WorldEmitterKind};
use std::rc::Rc;

const MAX_WORLD_EMITTERS: usize = 32;

/// Local lot coordinates `[x, base_y, z]` for `o` if it stands on the viewed lot and a shown storey.
fn lot_object_pos(view: &PlotView, o: &ObjectPlacement) -> Option<[f64; 3]> {
    let [px, pz, pw, pd] = view.plot;
    let s = storey_of_row(&view.layout, o.z);
    if !storey_shown(s, view.storey) {
        return None;
    }
    let (ox, oz) = object_centre(o.x, o.z, o.w, o.d, o.offset);
    let local_z = oz - storey_row(&view.layout, s);
    (ox >= px && ox <= px + pw && local_z >= pz && local_z <= pz + pd).then_some([
        ox,
        s * WALL_HEIGHT + o.lift.unwrap_or(0.0),
        local_z,
    ])
}

/// Active item particle config `(kind, radius, rate, floor_height)` for a resident action name.
fn action_item_fx(act: &str) -> Option<(WorldEmitterKind, f64, f64, f64)> {
    if act.contains("cook") || act.contains("grill") || act.contains("bake") || act.contains("fry")
    {
        Some((WorldEmitterKind::Steam, 0.35, 5.5, 0.95))
    } else if act.contains("shower") || act.contains("bath") {
        Some((WorldEmitterKind::Steam, 0.45, 6.5, 1.15))
    } else if act.contains("wash") || act.contains("dishes") || act.contains("rinse") {
        Some((WorldEmitterKind::Splash, 0.28, 5.0, 0.85))
    } else {
        None
    }
}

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

    /// Feed active living-world particle emitters (fires, fountains, resident cooking/bath/wash, dusk/day motes) and return the active weather state.
    pub(super) fn world_fx_frame(&mut self, camera: &Camera, light: &Light) -> WeatherState {
        let weather = if self.still || self.stage.is_some() || self.gallery.is_some() || self.whole
        {
            WeatherState::default()
        } else {
            let day = self.game.as_ref().map_or(0.0, |game| {
                let rows = game.snap.rows.borrow();
                rows.get(game.snap.layout.header.day as usize)
                    .copied()
                    .map_or(0.0, f64::from)
            });
            weather_at(day, light.minute)
        };
        let fx = &mut self.build.interact.fx;
        fx.emitters.clear();
        fx.world_focus = None;
        fx.world_rain = if self.reduced_motion {
            0.0
        } else {
            weather.rain
        };
        if self.still
            || self.stage.is_some()
            || self.gallery.is_some()
            || self.whole
            || self.reduced_motion
        {
            fx.world.clear();
            return weather;
        }
        let mut lit = Lighting::default();
        lighting_at(light.minute, &LOOK, &mut lit);
        fx.world_night = lit.night;
        if self.view.as_ref().is_none_or(|v| v.storey >= 0.0) {
            fx.world_focus = Some([
                f64::from(camera.target[0]),
                f64::from(camera.target[1]).max(0.0),
                f64::from(camera.target[2]),
            ]);
        }

        if let Some(state) = &self.lamps {
            for l in &state.order {
                if fx.emitters.len() >= MAX_WORLD_EMITTERS {
                    break;
                }
                if l.flicker <= 0.0 || l.lamp.is_none() {
                    continue;
                }
                let on = state.levels.lamp_on(l.lamp);
                if on <= 0.05 {
                    continue;
                }
                fx.emitters.push(WorldEmitter::new(
                    WorldEmitterKind::Embers,
                    l.x,
                    l.y,
                    l.z,
                    0.28,
                    7.0 * on,
                ));
                if l.room == 0 && fx.emitters.len() < MAX_WORLD_EMITTERS {
                    fx.emitters.push(WorldEmitter::new(
                        WorldEmitterKind::Smoke,
                        l.x,
                        l.y + 0.18,
                        l.z,
                        0.34,
                        3.5 * on,
                    ));
                }
            }
        }

        if let (Some(world), Some(view)) = (&self.world, &self.view) {
            for o in world.objects.iter() {
                if fx.emitters.len() >= MAX_WORLD_EMITTERS {
                    break;
                }
                if !o.def.contains("fountain") {
                    continue;
                }
                if let Some([ox, oy, local_z]) = lot_object_pos(view, o) {
                    fx.emitters.push(WorldEmitter::new(
                        WorldEmitterKind::Splash,
                        ox,
                        oy + 0.85,
                        local_z,
                        0.45,
                        7.0,
                    ));
                }
            }

            if let Some(game) = &self.game {
                let rows = game.snap.rows.borrow();
                let layout = &game.snap.layout;
                let count = rows
                    .get(layout.header.sim_count as usize)
                    .copied()
                    .unwrap_or(0.0)
                    .max(0.0) as usize;
                let stride = layout.sim_stride.max(1.0) as usize;
                let header = layout.header_len.max(0.0) as usize;
                let max_rows = rows.len().saturating_sub(header) / stride;
                let mut active_objects: Vec<i64> = Vec::new();
                for i in 0..count.min(max_rows) {
                    if fx.emitters.len() >= MAX_WORLD_EMITTERS {
                        break;
                    }
                    let base = header + i * stride;
                    let away = rows
                        .get(base + layout.sim.away as usize)
                        .copied()
                        .unwrap_or(0.0);
                    let moving = rows
                        .get(base + layout.sim.moving as usize)
                        .copied()
                        .unwrap_or(0.0);
                    if away > 0.5 || moving > 0.5 {
                        continue;
                    }
                    let act_raw = rows
                        .get(base + layout.sim.action as usize)
                        .copied()
                        .unwrap_or(-1.0);
                    let obj_id = rows
                        .get(base + layout.sim.object as usize)
                        .copied()
                        .unwrap_or(-1.0);
                    if act_raw < 0.0 || obj_id < 0.0 {
                        continue;
                    }
                    let Some(act) = layout.actions.get(act_raw as usize) else {
                        continue;
                    };
                    let Some((kind, radius, rate, floor_y)) = action_item_fx(act) else {
                        continue;
                    };
                    let Some(o) = world
                        .objects
                        .iter()
                        .find(|o| (o.id - f64::from(obj_id)).abs() < 0.5)
                    else {
                        continue;
                    };
                    if o.def.contains("fridge") {
                        continue;
                    }
                    let key = o.id.round() as i64;
                    if active_objects.contains(&key) {
                        continue;
                    }
                    if let Some([ox, oy, local_z]) = lot_object_pos(view, o) {
                        active_objects.push(key);
                        let height = if o.lift.is_some() { 0.25 } else { floor_y };
                        fx.emitters.push(WorldEmitter::new(
                            kind,
                            ox,
                            oy + height,
                            local_z,
                            radius,
                            rate,
                        ));
                    }
                }
            }
        }
        weather
    }
}
