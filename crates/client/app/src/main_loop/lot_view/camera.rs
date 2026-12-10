//! The camera of the frame: the bench's held pose or the player's, and the slice the street cuts at.

use super::*;

impl LotView {
    /// The camera after `dt` ms: the bench's held pose (its path at `at` seconds), else
    /// the player's; with the haze it gives the frame (density, where it begins).
    pub(super) fn camera(
        &mut self,
        held: Option<&Value>,
        dt: f64,
        (w, h): (u32, u32),
    ) -> (Camera, [f32; 2]) {
        if let Some((alpha, beta, radius, target, fov, near)) = self.pose {
            // The pages' camera: a 0.8 rad lens from 0.1 m (a dev page's own lens).
            let eye = [
                target[0] + radius * alpha.cos() * beta.sin(),
                target[1] + radius * beta.cos(),
                target[2] + radius * alpha.sin() * beta.sin(),
            ];
            let camera = Camera {
                eye: eye.map(|x| x as f32),
                target: target.map(|x| x as f32),
                fov,
                near,
                far: 2000.0,
            };
            return (camera, [0.0, 0.0]);
        }
        // (The residents as the camera follows them, and the land's heights.)
        let lower = self.drawn_lower();
        let land = self.ground.as_ref().map(|g| (&g.layout, lower));
        let play = &mut self.play;
        let folk = play::Folk::of(self.life.as_ref(), self.world.as_deref(), land);
        play.update(dt / 1000.0, &folk);
        self.glided |= play.frame(dt, &folk);
        let spot = self.lot.as_ref().and_then(|l| l.mirrors.spot());
        if let (Some(v), Some((g, n))) = (
            held,
            spot.filter(|_| {
                held.is_some_and(|v| v["cam"].as_str().is_some_and(|c| c.starts_with("mirror")))
            }),
        ) {
            // The bench's mirror camera: in front of the glass (α along its normal), swinging round it (`mirror`) or
            // held in the swing's middle (`mirror-still`), aiming past it.
            let (distance, radius, beta, turn, swing, period) = MIRROR_PATH;
            let t = v["at"].as_f64().unwrap_or(0.0);
            let swung = if v["cam"] == "mirror" {
                swing * (2.0 * PI * t / period).sin()
            } else {
                0.0
            };
            let alpha = n[2].atan2(n[0]) + turn + swung;
            let (k, s) = (distance - radius, beta.sin());
            play.set_pose(&CameraPose {
                alpha,
                beta,
                radius,
                target: [
                    g[0] + k * alpha.cos() * s,
                    g[1] + k * beta.cos(),
                    g[2] + k * alpha.sin() * s,
                ],
            });
        } else if let (Some(v), Some(world)) = (held.filter(|v| v["cam"] == "roam"), &self.world) {
            // The bench's roaming camera: the camera's target along a loop over the town at 12 m/s, from the home lot's
            // side, looking the way it goes; it stops 2 s every 8 s, so the lot under it becomes the focus.
            let (speed, radius, beta, inset, every, hold) = ROAM;
            let t = v["at"].as_f64().unwrap_or(0.0);
            let moving = (t / every).floor() * (every - hold) + (t % every).min(every - hold);
            let (cx, cz) = (world.width / 2.0, world.depth / 2.0);
            let a = (world.width / 2.0 - inset).max(20.0);
            let c = (world.depth / 2.0 - inset).max(20.0);
            let from = self.centre;
            let start = ((from[2] - cz) / c).atan2((from[0] - cx) / a);
            let th = start + (speed * moving) / ((a + c) / 2.0);
            let (hx, hz) = (-a * th.sin(), c * th.cos());
            play.set_pose(&CameraPose {
                alpha: (-hz).atan2(-hx),
                beta,
                radius,
                target: [cx + a * th.cos(), 0.0, cz + c * th.sin()],
            });
        } else if let Some(v) = held {
            let t = v["at"].as_f64().unwrap_or(0.0);
            let o = &v["orbit"];
            let c = self.centre;
            // The bench's camera: across the street from the home's entry; the town view held over the home or the
            // main town's centre (`zoom`: out and back in once a period, by the same share each second); else the
            // orbit's path round the home.
            let (alpha, beta, radius, target) = match (v["cam"].as_str(), self.street_eye) {
                (Some("street"), Some((alpha, target))) => (alpha, STREET.1, STREET.0, target),
                (Some(cam @ ("over" | "zoom")), _) => {
                    let out = 1.0 - (1.0 - 2.0 * (t % ZOOM_PERIOD) / ZOOM_PERIOD).abs();
                    let (near, home) =
                        (DEFAULT_ORBIT.radius, cam == "zoom" || v["over"] != "centre");
                    (
                        START_ALPHA,
                        DEFAULT_ORBIT.beta,
                        if cam == "zoom" {
                            near * (TOWN_MAX / near).powf(out)
                        } else {
                            TOWN_FULL
                        },
                        if home { c } else { self.town_centre },
                    )
                }
                (cam, _) => {
                    let (r, b, period) = if cam == Some("wide") {
                        WIDE_PATH
                    } else {
                        ORBIT_PATH
                    };
                    let (tx, tz) = (
                        o["tx"].as_f64().unwrap_or(0.0),
                        o["tz"].as_f64().unwrap_or(0.0),
                    );
                    // (`townCentre=1`: round the main town's centre, the town view's.)
                    let c = if o["town"] == true {
                        self.town_centre
                    } else {
                        c
                    };
                    (
                        START_ALPHA + 2.0 * PI * t / period,
                        b,
                        r,
                        [c[0] + tx, c[1], c[2] + tz],
                    )
                }
            };
            play.set_pose(&CameraPose {
                alpha: v["alpha"].as_f64().unwrap_or(alpha),
                beta: o["beta"].as_f64().unwrap_or(beta),
                radius: o["radius"].as_f64().unwrap_or(radius),
                target,
            });
        }
        let (fw, fh) = (f64::from(w), f64::from(h.max(1)));
        // `cam=town`: the menus' town, framed by the overview's rig (`showTown`).
        let town = held.is_some_and(|v| v["cam"] == "town") || self.still || self.stage.is_some();
        let f = match (town, &self.world) {
            (true, Some(world)) => {
                let menus = self.menus.get_or_insert_with(|| {
                    if self.still {
                        let look = client_game::menu::TownLook::of_world(world);
                        let shot = client_game::menu::base_shot(
                            &client_game::menu::Shot::Menu,
                            &look,
                            (fw, fh),
                            0.0,
                        );
                        overview::rig_on(world, LENS.fov, shot)
                    } else {
                        overview::rig(world, LENS.fov)
                    }
                });
                menus.on = true;
                let rig = &mut menus.rig;
                rig.set_viewport(fw, fh);
                // (Over the land's own heights, as `showTown` gives the rig its landscape's heights: a close shot's
                // target on the land under it, the camera clear of the hills.)
                let land = self.ground.as_ref().map(|g| &g.layout);
                let height = |x: f64, z: f64| land.map_or(0.0, |l| l.height_at(x, z));
                let ground: Option<&dyn Fn(f64, f64) -> f64> = land.map(|_| &height as _);
                rig.frame_on((dt / 1000.0).min(0.1), fw / fh, ground);
                // (The menus' town is at datum 0; the street and the land here are drawn the focus lot's pad lower: the
                // camera with them.)
                let pad = self.street.as_ref().and_then(|s| s.borrow().pad());
                let mut pose = rig.camera.clone();
                pose.target.y -= pad.unwrap_or(0.0);
                play.apply_menus(&pose, overview::reach(world), fw, fh, &NoWorld)
            }
            _ => {
                if let Some(m) = &mut self.menus {
                    m.on = false;
                }
                play.apply(fw, fh, &folk)
            }
        };
        let cam = &play.camera;
        let (eye, target) = cam.drawn();
        let radius = (0..3)
            .map(|k| (eye[k] - target[k]).powi(2))
            .sum::<f64>()
            .sqrt();
        self.town = (f.blend, radius);
        let camera = Camera {
            eye: eye.map(|x| x as f32),
            target: target.map(|x| x as f32),
            fov: cam.lens().fov as f32,
            near: cam.near() as f32,
            far: cam.far() as f32,
        };
        (camera, [f.fog as f32, f.fog_from as f32])
    }

    /// A frame's slice (ms) for work spread over frames: `normal`, or the covered one while the stage's town is made
    /// behind its panel (`settling`: no frame of it is seen, only the panel's).
    pub(super) fn slice(&self, normal: f64) -> f64 {
        if self.settling {
            client_render::world::jobs::COVERED_SLICE_MS
        } else {
            normal
        }
    }
}
