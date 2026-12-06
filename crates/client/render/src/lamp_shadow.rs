//! The lamps' shadows on the GPU (RUST-PLAN.md 2.1 pass 6, 3 "Lamp shadows", 6.6 row 10, R-09;
//! `render/pc/lampShadows.ts`).
//!
//! **Layers.** A `depth32float` 2D array of 1024² layers, one a lamp that casts (the preset's 0 / 2 / 4: Low makes a
//! one-texel stand-in and draws nothing). A lamp keeps its layer while it casts; each layer is its own pass, cleared.
//!
//! **A layer's view.** The lamp's light seen from where it stands, along its shade's way or straight down for a
//! lamp without a shade (which still lights all round), over a cone of `FOV`°; near at a thousandth of its reach,
//! far at its reach (PlayCanvas's spot shadow camera). Past the cone (its last `EDGE`°) the lamp shines unshadowed:
//! `wgsl/lamps.wgsl` `lamp_shadow`, the matrix in the lamp's record (`LampRow::shadow`).
//!
//! **What casts.** Instances with `flags::CASTS_LAMP`: the lot's things but the lamps that can cast (they would
//! shadow their own light), and residents; not the house (a lamp lights only its own room). A layer's LOD is
//! measured from the lamp.
//!
//! **When.** `policy::lamp_shadows::LampShadows` (S-11) chooses the lamps, fades them and says when a layer is
//! drawn (once on taking it, then when something that casts changed or a resident moved in its room, at
//! `lampShadowRate`); the budgeter's heavy job `lamp layers` says in which frame (not one with the sun's picture).
//! Otherwise a layer is kept: no draws, only the read where the lamp lights.

use crate::budget::{Budget, JobId};
use crate::device::Gpu;
use crate::frame::Frame;
use crate::gpu::cull::{View, view};
use crate::gpu::draws::Issued;
use crate::gpu::instances::flags;
use crate::lamps::LampRow;
use crate::lot::{look_at, mul, perspective};
use crate::pipelines::DEPTH;
use crate::policy::lamp_shadows::{LAYERS, LampShadows, ShadowLamp, ShadowView};
use crate::units::{FrameBlock, Mat4};
use client_base::quality::QualitySettings;

/// A layer's side (texels): an atlas's quarter, as today's.
pub const TEXELS: u32 = 1024;
/// The cone a layer covers (degrees across) and its last degrees, over which the shadows fade out
/// (`LAMP_SHADOWS.fov`, `edge`; `wgsl/lamps.wgsl` has their cosines, `cone()`).
pub const FOV: f64 = 156.0;
pub const EDGE: f64 = 5.0;

/// The cosines of the cone's edge and of where the fade starts (`game_lampShadowCone`).
pub fn cone() -> [f32; 2] {
    let cos = |d: f64| d.to_radians().cos() as f32;
    [cos(FOV / 2.0 - 1.0), cos(FOV / 2.0 - 1.0 - EDGE)]
}

/// The world to a layer's clip space (reversed-Z) for the lamp of record `lamp`: from its place along its way (its
/// shade's, else straight down), `FOV`° across, a thousandth of its reach to its reach.
pub fn lamp_view(lamp: &LampRow) -> Mat4 {
    let at = [lamp.pos[0], lamp.pos[1], lamp.pos[2]];
    let d = [lamp.dir[0], lamp.dir[1], lamp.dir[2]];
    let way = if d == [0.0; 3] { [0.0, -1.0, 0.0] } else { d };
    let reach = lamp.pos[3].max(0.01);
    mul(
        &perspective(FOV.to_radians() as f32, 1.0, reach / 1000.0, reach),
        &look_at(at, [at[0] + way[0], at[1] + way[1], at[2] + way[2]]),
    )
}

fn flat(m: &Mat4) -> [f32; 16] {
    std::array::from_fn(|i| m[i / 4][i % 4])
}

/// A layer: the interior light that holds it, the record it was last drawn from, whether a redraw is asked for and
/// whether it is drawn in this frame.
#[derive(Clone, Copy, Default)]
struct Layer {
    light: Option<usize>,
    drawn_from: Option<LampRow>,
    due: bool,
    now: bool,
}

pub struct LampShadow {
    /// Which lamps cast, their fades and when their layers are drawn.
    pub policy: LampShadows,
    /// Draw commands of the last frame, all layers.
    pub draws: u32,
    /// Layers drawn since made, and the draw commands of the last frame that drew one (for the bench).
    pub redraws: u32,
    pub last_draws: u32,
    layers: Vec<Layer>,
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    /// Per layer: its attachment, and its frame block (the frame's with `sun_proj` the layer's view) and group.
    targets: Vec<wgpu::TextureView>,
    blocks: Vec<(wgpu::Buffer, wgpu::BindGroup)>,
    job: JobId,
}

impl LampShadow {
    /// The preset's layers (`lampShadows`, at most `LAYERS`), drawn again at `lampShadowRate`, in frames `budget`'s
    /// heavy job gives; `lights`: how many interior lights there will ever be; `frame_layout`: the scene's group 0.
    pub fn new(
        gpu: &Gpu,
        budget: &mut Budget,
        q: &QualitySettings,
        lights: usize,
        frame_layout: &wgpu::BindGroupLayout,
    ) -> LampShadow {
        let count = (q.lamp_shadows.max(0.0) as usize).min(LAYERS);
        let side = if count > 0 { TEXELS } else { 1 };
        let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("lamp maps"),
            size: wgpu::Extent3d {
                width: side,
                height: side,
                depth_or_array_layers: count.max(1) as u32,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        let targets = (0..count as u32)
            .map(|k| {
                texture.create_view(&wgpu::TextureViewDescriptor {
                    dimension: Some(wgpu::TextureViewDimension::D2),
                    base_array_layer: k,
                    array_layer_count: Some(1),
                    ..Default::default()
                })
            })
            .collect();
        let blocks = (0..count)
            .map(|_| {
                let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("lamp layer frame block"),
                    size: size_of::<FrameBlock>() as u64,
                    usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: None,
                    layout: frame_layout,
                    entries: &[wgpu::BindGroupEntry {
                        binding: 0,
                        resource: buffer.as_entire_binding(),
                    }],
                });
                (buffer, group)
            })
            .collect();
        LampShadow {
            policy: LampShadows::new(lights, count, q.lamp_shadow_rate),
            draws: 0,
            redraws: 0,
            last_draws: 0,
            layers: vec![Layer::default(); count],
            texture,
            view,
            targets,
            blocks,
            // (The policy keeps the rate; the budgeter keeps a layer off a frame with another heavy job.)
            job: budget.add("lamp layers", 0.0, true),
        }
    }

    /// The layers, for the scene's maps group.
    pub fn view(&self) -> &wgpu::TextureView {
        &self.view
    }

    /// How many layers (0 on Low).
    pub fn count(&self) -> usize {
        self.layers.len()
    }

    /// The lamps as the shadows need them (by interior light), placed anew: a lamp that cast still does, and every
    /// layer is drawn again.
    pub fn placed(&mut self, lamps: &[Option<ShadowLamp>], now: f64) {
        self.set_lamps(lamps);
        self.policy.placed(now);
    }

    /// The lamps' state now (which are lit) without placing them anew.
    pub fn set_lamps(&mut self, lamps: &[Option<ShadowLamp>]) {
        for (i, l) in self.policy.lamps.iter_mut().enumerate() {
            *l = lamps.get(i).copied().flatten();
        }
    }

    /// Something that casts changed (`LampShadows::moved`: urgent, a thing placed or sold; else a moving part).
    pub fn moved(&mut self, urgent: bool, now: f64) {
        self.policy.moved(urgent, now);
    }

    /// How many layers a lamp holds now.
    pub fn casting(&self) -> usize {
        self.layers.iter().filter(|l| l.light.is_some()).count()
    }

    /// The strength of layer `k`'s lamp's shadows (-1: no lamp holds it).
    fn level(&self, k: usize) -> f64 {
        self.layers[k]
            .light
            .map_or(-1.0, |i| self.policy.strength(i))
    }

    /// Before the renderer's frame (`dt` s, `now` ms): the choice and the fades for the camera's target (`tx`,
    /// `tz`, game space); each casting lamp keeps or takes a layer; a layer to draw is put to the budgeter. Whether
    /// the records' shadows changed (a fade, a layer taken or given up): the scene is to be drawn again.
    pub fn plan(
        &mut self,
        budget: &mut Budget,
        dt: f64,
        (tx, tz): (f64, f64),
        view: &impl ShadowView,
        now: f64,
    ) -> bool {
        if self.layers.is_empty() {
            return false;
        }
        let mut before = [-1.0; LAYERS];
        for (k, b) in before.iter_mut().enumerate().take(self.layers.len()) {
            *b = self.level(k);
        }
        self.policy.frame(dt, tx, tz, view, now);
        for layer in &mut self.layers {
            if layer.light.is_some_and(|i| !self.policy.casting(i)) {
                *layer = Layer::default();
            }
        }
        for i in 0..self.policy.lamps.len() {
            if !self.policy.casting(i) {
                continue;
            }
            if !self.layers.iter().any(|l| l.light == Some(i))
                && let Some(free) = self.layers.iter_mut().find(|l| l.light.is_none())
            {
                free.light = Some(i);
            }
            if self.policy.take_redraw(i)
                && let Some(l) = self.layers.iter_mut().find(|l| l.light == Some(i))
            {
                l.due = true;
            }
        }
        if self.layers.iter().any(|l| l.due) {
            budget.want(&self.job);
        }
        (0..self.layers.len()).any(|k| before[k] != self.level(k))
    }

    /// The records `rows` (`record_light`: each one's interior light) with the shadows in: a casting lamp's layer + 1
    /// in `colour.w`, its shadows' strength in `cone.w`, its layer's view in `shadow`; 0 for the others.
    pub fn apply(&self, rows: &mut [LampRow], record_light: &[usize]) {
        for (row, &i) in rows.iter_mut().zip(record_light) {
            let k = self.layers.iter().position(|l| l.light == Some(i));
            let strength = k.map_or(0.0, |_| self.policy.strength(i));
            (row.colour[3], row.cone[3]) = match k {
                Some(k) if strength > 0.0 => ((k + 1) as f32, strength as f32),
                _ => (0.0, 0.0),
            };
            row.shadow = lamp_view(row);
        }
    }

    /// In the frame, before the cull: the layers drawn in it, as the cull's `LAYERS` views (`view::OFF` where not),
    /// from the records `rows` (`record_light` as `apply`). A layer whose lamp's record moved (or that was never
    /// drawn) is drawn now too. `block`: the frame's block; each drawn layer's own is it with `sun_proj` its view.
    pub fn begin(
        &mut self,
        frame: &mut Frame,
        rows: &[LampRow],
        record_light: &[usize],
        block: &FrameBlock,
    ) -> [View; LAYERS] {
        self.draws = 0;
        let run = frame.jobs.has(&self.job);
        let mut views = [View::new(&[0.0; 16], [0.0; 3], 0, 0, view::OFF); LAYERS];
        for (k, layer) in self.layers.iter_mut().enumerate() {
            layer.now = false;
            let Some(row) = layer.light.and_then(|i| {
                let at = record_light.iter().position(|&r| r == i)?;
                rows.get(at).copied()
            }) else {
                continue;
            };
            let moved = layer
                .drawn_from
                .is_none_or(|was| was.pos != row.pos || was.dir != row.dir);
            if !(run && layer.due) && !moved {
                continue;
            }
            (layer.now, layer.due, layer.drawn_from) = (true, false, Some(row));
            let proj = lamp_view(&row);
            let mut b = *block;
            b.sun_proj = proj;
            frame.write(&self.blocks[k].0, 0, bytemuck::bytes_of(&b));
            let at = [row.pos[0], row.pos[1], row.pos[2]];
            views[k] = View::new(
                &flat(&proj),
                at,
                flags::CASTS_LAMP,
                flags::HIDDEN | flags::CASTS_ONLY,
                0,
            );
        }
        views
    }

    /// The layers' passes (after the cull): `casters` draws layer `k`'s view of `begin`'s into the pass it is given.
    pub fn draw(
        &mut self,
        frame: &mut Frame,
        mut casters: impl FnMut(&mut wgpu::RenderPass, usize) -> Issued,
    ) {
        for k in 0..self.layers.len() {
            if !self.layers[k].now {
                continue;
            }
            let mut pass = frame.pass(
                "lamp layer",
                wgpu::RenderPassDescriptor {
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &self.targets[k],
                        depth_ops: Some(wgpu::Operations {
                            load: wgpu::LoadOp::Clear(0.0),
                            store: wgpu::StoreOp::Store,
                        }),
                        stencil_ops: None,
                    }),
                    ..Default::default()
                },
            );
            self.draws += casters(&mut pass, k).draws;
            self.redraws += 1;
            self.last_draws = self.draws;
        }
    }

    /// Layer `k`'s frame group (its view in `sun_proj`).
    pub fn frame_group(&self, k: usize) -> Option<&wgpu::BindGroup> {
        self.blocks.get(k).map(|b| &b.1)
    }

    /// GPU bytes held: the layers.
    pub fn bytes(&self) -> u64 {
        let s = self.texture.size();
        u64::from(s.width) * u64::from(s.height) * 4 * u64::from(s.depth_or_array_layers)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::{Diag, Renderer};
    use crate::gpu::measure::tests::{ball, picture, renderer};
    use crate::lamps::{self, LampRooms, Lit, Night, RoomLight};
    use crate::lot::{Camera, Kind, Light, Lot, Part, Scene, Surface};
    use crate::pipelines::{How, Key, Layouts, Set};
    use crate::policy::lamps::Lamps as Levels;
    use client_base::render_types::Shading;

    struct Flat;
    impl ShadowView for Flat {
        fn storey(&self) -> i32 {
            0
        }
        fn storey_of(&self, _: f64) -> i32 {
            0
        }
        fn row_of(&self, _: i32) -> f64 {
            0.0
        }
        fn whole(&self) -> bool {
            false
        }
    }

    fn clip(m: &Mat4, p: [f32; 3]) -> [f32; 3] {
        let c: [f32; 4] =
            std::array::from_fn(|r| (0..3).map(|k| m[k][r] * p[k]).sum::<f32>() + m[3][r]);
        [c[0] / c[3], c[1] / c[3], c[2] / c[3]]
    }

    #[test]
    fn a_layer_looks_along_the_lamps_way_over_its_cone() {
        // (The WGSL's constants are these.)
        let [edge, fade] = cone();
        let wgsl = include_str!("wgsl/lamps.wgsl");
        assert!(
            wgsl.contains(&format!("vec2f({edge:.8}, {fade:.8})")),
            "{edge} {fade}"
        );
        assert!(wgsl.contains(&format!("LAMP_TEXELS: f32 = {TEXELS}.0")));
        // A lamp without a shade looks straight down: the floor under it is the middle, its reach the far end.
        let row = LampRow {
            pos: [2.0, 2.5, 1.0, 6.0],
            ..LampRow::default()
        };
        let m = lamp_view(&row);
        let under = clip(&m, [2.0, 0.0, 1.0]);
        assert!(under[0].abs() < 1e-5 && under[1].abs() < 1e-5 && under[2] > 0.0 && under[2] < 1.0);
        assert!(
            clip(&m, [2.0, -3.5, 1.0])[2].abs() < 1e-5,
            "the reach is the far end"
        );
        // 77° off its way (the cone's half less a degree) lies inside, past the cone's half outside.
        let at = |deg: f32| {
            let (s, c) = deg.to_radians().sin_cos();
            clip(&m, [2.0 + s * 2.0, 2.5 - c * 2.0, 1.0])[0].abs()
        };
        assert!(at(77.0) < 1.0 && at(79.0) > 1.0);
        // A shade's way is its own.
        let side = LampRow {
            dir: [1.0, 0.0, 0.0, 0.0],
            ..row
        };
        let p = clip(&lamp_view(&side), [5.0, 2.5, 1.0]);
        assert!(p[0].abs() < 1e-5 && p[1].abs() < 1e-5);
    }

    struct Stage {
        renderer: Renderer,
        lot: Lot,
        camera: Camera,
        light: Light,
        lit: Lit,
    }

    /// A floor, a ball that casts the lamps' shadows (and one that does not) beside a lamp, at 22 hours, seen from
    /// above; with the lamps' layers or without.
    fn stage(shadows: bool) -> Option<Stage> {
        let mut renderer = renderer(256, 128)?;
        let layouts = Layouts::new(&renderer.gpu.device);
        let key = Key::new(&renderer.gpu, &renderer.quality.settings);
        assert!(key.lamp_shadows, "Medium has two");
        let (set, fill) = Set::start(&renderer.gpu, &layouts, key, How::default());
        pollster::block_on(fill);
        let sun = crate::lot::test_sun(&mut renderer, [4.0, 0.0, 2.0], 6.0);
        let mut scene = Scene::default();
        let plain = scene.surface(Surface::plain(0.9, 0.0));
        let floor = scene.ground([4.0, 0.0, 2.0], [8.0; 2], plain, [200, 200, 200, 255]);
        let (v, i) = ball(12, 1.0, [255; 4]);
        scene.templates.push(vec![Part {
            kind: Kind::Opaque,
            vertices: v,
            indices: i,
            cuts: Vec::new(),
        }]);
        let at = |x: f64, y: f64, z: f64| {
            let mut m = [0.0; 16];
            (m[0], m[5], m[10], m[15]) = (1.0, 1.0, 1.0, 1.0);
            (m[12], m[13], m[14]) = (x, y, z);
            m
        };
        scene.place(floor, &at(0.0, 0.0, 0.0), flags::SHOWN);
        scene.place(1, &at(4.0, 0.6, 2.0), flags::SHOWN | flags::CASTS_LAMP);
        scene.place(1, &at(0.0, 0.6, 2.0), flags::SHOWN);
        let gpu = &renderer.gpu;
        let mut lot =
            Lot::new(gpu, &layouts, &set, &scene, &[], [4.0, 0.0, 2.0], 8.0, sun).expect("made");
        if shadows {
            let shadow = LampShadow::new(
                gpu,
                &mut renderer.budget,
                &renderer.quality.settings,
                lamps::MANY,
                &layouts.scene[0],
            );
            lot.set_lamp_shadow(gpu, shadow);
        }
        let lamp = RoomLight {
            x: 2.0,
            y: 2.0,
            z: 2.0,
            room: 3,
            area: 64.0,
            fill: false,
            range: None,
            power: None,
            lamp: Some(7),
            always: false,
            dir: None,
            casts: true,
        };
        let rooms = vec![3u16; 64];
        let mask = LampRooms::mark((8, 8), &rooms, &[], [0, 0, 8, 8], 0, &[0]);
        let night = Night {
            lamps: 1.0,
            exposure: 1.7,
            basement: false,
            town: false,
            many: true,
            off: false,
        };
        let levels = Levels::new(lamps::night_exposure());
        let lit = lamps::light(
            std::slice::from_ref(&lamp),
            &levels,
            &night,
            |_| false,
            &mask,
        );
        if let Some(s) = &mut lot.lamp {
            let l = ShadowLamp {
                x: lamp.x,
                y: lamp.y,
                z: lamp.z,
                room: 3,
                lamp: lamp.lamp,
                casts: true,
                lit: true,
            };
            s.placed(&[Some(l)], 0.0);
        }
        lot.set_lamps(gpu, &lit);
        let camera = Camera {
            eye: [3.0, 9.0, 2.01],
            target: [3.0, 0.0, 2.0],
            fov: 0.9,
            near: 0.3,
            far: 100.0,
        };
        let light = Light {
            minute: 22.0 * 60.0,
            shading: Shading::Classic,
            diag: Diag::default(),
            fog: None,
            walls: client_base::render_types::WallMode::Cutaway,
            page: false,
        };
        Some(Stage {
            renderer,
            lot,
            camera,
            light,
            lit,
        })
    }

    impl Stage {
        /// A frame at `now` ms (`dt` s after the last), after the lamps' plan; the picture.
        fn shot(&mut self, now: f64, dt: f64) -> Vec<u8> {
            let Stage {
                renderer,
                lot,
                camera,
                light,
                ..
            } = self;
            if let Some(s) = &mut lot.lamp {
                s.plan(&mut renderer.budget, dt, (3.0, 2.0), &Flat, now);
            }
            renderer.gate.scene_changed();
            renderer.frame(now, 0.0, |frame| lot.draw(frame, camera, light, (256, 128)));
            picture(renderer)
        }
    }

    /// The lamp's light (green) at the picture's pixel (`x`, `y`).
    fn at(p: &[u8], x: usize, y: usize) -> u8 {
        p[(y * 256 + x) * 4 + 1]
    }

    /// On the machine's GPU: the casting ball shadows the floor away from the lamp (the light that is left: 1 - 0.8),
    /// the ball that does not cast leaves it lit; the layer is drawn once and kept, and again when a caster moved.
    #[test]
    fn a_lamp_shadows_what_casts_and_keeps_its_layer() {
        let (Some(mut plain), Some(mut shadowed)) = (stage(false), stage(true)) else {
            return;
        };
        let before = plain.shot(16.0, 0.0);
        let one = shadowed.shot(16.0, 0.0);
        let s = shadowed.lot.lamp.as_ref().expect("made");
        assert!(s.policy.casting(0) && (s.policy.strength(0) - 0.8).abs() < 1e-9);
        assert!(s.draws >= 1, "the layer is drawn on taking it");
        assert_eq!(shadowed.lit.lit, 1);
        // The lamp at x 2, the casting ball at 4 (the picture's middle column is x 3, 64 pixels 9 tan 0.45 m): its
        // shadow falls from x 4.5 to 6; the other ball's (at x 0) would fall left of it, on x 1.
        let px = |x: f32| (128.0 + (x - 3.0) * 64.0 / (9.0 * 0.45f32.tan())) as usize;
        let (shade, open) = (px(5.2), px(1.0));
        // The lamp's share there (over the picture without lamps): a fifth of it left, as the picture goes.
        let none = lamps::Lit {
            rooms: vec![lamps::RoomRow::default(); lamps::ROOMS],
            ..Lit::default()
        };
        plain.lot.set_lamps(&plain.renderer.gpu, &none);
        let dark = plain.shot(16.0, 0.0);
        let (a, b, d) = (
            at(&before, shade, 64),
            at(&one, shade, 64),
            at(&dark, shade, 64),
        );
        assert!(a > d + 5, "the lamp lights it: {a} against {d}");
        assert!(
            f32::from(b - d) < 0.5 * f32::from(a - d),
            "shadowed {b} against {a} ({d} without the lamp)"
        );
        assert!(
            at(&before, open, 64).abs_diff(at(&one, open, 64)) <= 2,
            "lit away from the casters"
        );
        // Kept: nothing drawn again, the same picture.
        let kept = shadowed.shot(33.0, 1.0 / 60.0);
        assert_eq!(shadowed.lot.lamp.as_ref().expect("made").draws, 0);
        assert_eq!(kept, one);
        // A caster moved: drawn again, at once.
        shadowed.lot.lamp.as_mut().expect("made").moved(true, 40.0);
        shadowed.shot(50.0, 1.0 / 60.0);
        assert!(shadowed.lot.lamp.as_ref().expect("made").draws >= 1);
        assert_eq!(crate::pipelines::made_in_play(), 0);
    }

    /// The lamps' shadows' cost on the machine's GPU (run by hand: `cargo test -p client-render --lib --release
    /// lamp_shadow::tests::lamp_shadow_cost -- --ignored --nocapture`): a floor filling a 1920 × 1080 picture with 4
    /// lamps over it, each lighting every pixel, and 48 balls that cast; 0, 2 and 4 of the lamps casting. Prints the
    /// main pass' median GPU time with the layers kept, and a layer's when every layer is drawn every frame.
    #[test]
    #[ignore]
    fn lamp_shadow_cost() {
        let (w, h) = (1920, 1080);
        for count in [0usize, 2, 4] {
            let Some(mut renderer) = renderer(w, h) else {
                return;
            };
            renderer.measure_gpu(true);
            renderer.quality.settings.lamp_shadows = count.max(1) as f64;
            let layouts = Layouts::new(&renderer.gpu.device);
            let key = Key::new(&renderer.gpu, &renderer.quality.settings);
            let (set, fill) = Set::start(&renderer.gpu, &layouts, key, How::default());
            pollster::block_on(fill);
            let mut scene = Scene::default();
            let plain = scene.surface(Surface::plain(0.6, 0.0));
            let floor = scene.ground([8.0, 0.0, 8.0], [10.0; 2], plain, [200, 200, 200, 255]);
            let (v, i) = ball(16, 0.6, [255; 4]);
            scene.templates.push(vec![Part {
                kind: Kind::Opaque,
                vertices: v,
                indices: i,
                cuts: Vec::new(),
            }]);
            let mut m = [0.0; 16];
            (m[0], m[5], m[10], m[15]) = (1.0, 1.0, 1.0, 1.0);
            scene.place(floor, &m, flags::SHOWN);
            for k in 0..48 {
                (m[12], m[13], m[14]) =
                    (2.0 + (k % 8) as f64 * 1.7, 0.4, 2.0 + (k / 8) as f64 * 2.3);
                scene.place(1, &m, flags::SHOWN | flags::CASTS_LAMP);
            }
            let sun = crate::lot::test_sun(&mut renderer, [8.0, 0.0, 8.0], 12.0);
            let gpu = &renderer.gpu;
            let mut lot = Lot::new(gpu, &layouts, &set, &scene, &[], [8.0, 0.0, 8.0], 12.0, sun)
                .expect("made");
            if count > 0 {
                let shadow = LampShadow::new(
                    gpu,
                    &mut renderer.budget,
                    &renderer.quality.settings,
                    lamps::MANY,
                    &layouts.scene[0],
                );
                lot.set_lamp_shadow(gpu, shadow);
            }
            let lights: Vec<RoomLight> = (0..4)
                .map(|k| RoomLight {
                    x: 4.0 + (k % 2) as f64 * 8.0,
                    y: 2.5,
                    z: 4.0 + (k / 2) as f64 * 8.0,
                    room: 3,
                    area: 200.0,
                    fill: false,
                    range: Some(7.0),
                    power: None,
                    lamp: Some(k),
                    always: false,
                    dir: None,
                    casts: true,
                })
                .collect();
            let rooms = vec![3u16; 16 * 16];
            let mask = LampRooms::mark((16, 16), &rooms, &[], [0, 0, 16, 16], 0, &[0]);
            let night = Night {
                lamps: 1.0,
                exposure: 1.7,
                basement: false,
                town: false,
                many: true,
                off: false,
            };
            let mut levels = Levels::new(lamps::night_exposure());
            levels.place(lamps::uses(&lights, true));
            let lit = lamps::light(&lights, &levels, &night, |_| false, &mask);
            if let Some(s) = &mut lot.lamp {
                let at: Vec<_> = lights
                    .iter()
                    .map(|l| {
                        Some(ShadowLamp {
                            x: l.x,
                            y: l.y,
                            z: l.z,
                            room: 3,
                            lamp: l.lamp,
                            casts: true,
                            lit: true,
                        })
                    })
                    .collect();
                s.placed(&at, 0.0);
            }
            lot.set_lamps(&renderer.gpu, &lit);
            let camera = Camera {
                eye: [8.0, 12.0, 8.01],
                target: [8.0, 0.0, 8.0],
                fov: 1.0,
                near: 0.3,
                far: 100.0,
            };
            let light = Light {
                minute: 21.0 * 60.0,
                shading: Shading::Soft,
                diag: Diag::default(),
                fog: None,
                walls: client_base::render_types::WallMode::Cutaway,
                page: false,
            };
            let (mut main, mut layer) = (Vec::new(), Vec::new());
            for f in 0..180 {
                let now = f64::from(f) * 16.0;
                // (The second half: every layer drawn again every frame.)
                if let Some(s) = &mut lot.lamp {
                    if f >= 90 {
                        s.moved(true, now);
                    }
                    s.plan(&mut renderer.budget, 0.0, (8.0, 8.0), &Flat, now);
                }
                renderer.gate.scene_changed();
                renderer.frame(now, 0.0, |frame| lot.draw(frame, &camera, &light, (w, h)));
                let _ = renderer
                    .gpu
                    .device
                    .poll(wgpu::PollType::wait_indefinitely());
                renderer.timing.collect();
                let passes = renderer.timing.passes();
                let ms = |name: &str| {
                    passes
                        .iter()
                        .filter(|(p, _)| *p == name)
                        .map(|(_, ms)| *ms)
                        .sum::<f64>()
                };
                if (30..90).contains(&f) {
                    main.push(ms("main"));
                } else if f >= 120 {
                    layer.push(ms("lamp layer") / count.max(1) as f64);
                }
            }
            let median = |v: &mut Vec<f64>| {
                v.sort_by(f64::total_cmp);
                v.get(v.len() / 2).copied().unwrap_or(f64::NAN)
            };
            println!(
                "{count} casting: main pass {:.3} ms (layers kept); a layer drawn {:.3} ms",
                median(&mut main),
                median(&mut layer)
            );
        }
    }
}
