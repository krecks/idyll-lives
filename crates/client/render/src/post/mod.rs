//! The post chain (passes 9 to 14): the depth pre-pass's target and contact shading (one compute pass,
//! `wgsl/post/ao.wgsl`), bloom at night (`post/bloom.wgsl`), and the picture onto the canvas: on Medium and High
//! `present` composes straight from the kept HDR resolve; on Low `compose` writes the scene-size 8-bit picture and FXAA
//! (`post/fxaa.wgsl`) draws it onto the canvas with the night grade at its end. The scene pass itself (MSAA colour and
//! depth discarded through a resolve target) is the caller's (`lot.rs`).
//!
//! What is on: `?diag=linear|albedo|normals` show the colour itself (no image processing, no MSAA, no grade, no bloom,
//! no contact shading); `noaa` no MSAA and no FXAA; `nonight` no grade; `nobloom`, `noao` what they say. Live values
//! (exposure, the night, the look) are uniforms: nothing compiles.

use crate::device::Gpu;
use crate::frame::{Diag, Frame};
use crate::pipelines::{self, Key, Layouts, Pass, Set};
use crate::units::PostBlock;
use bytemuck::{Pod, Zeroable};
use client_base::quality::QualitySettings;
use client_scene::environment::Lighting;
use client_scene::look::Look;

/// Bloom on the lights: what is brighter once exposed than `WHITE` glows; `INTENSITY` of the blurred bright part is
/// added at full night; at most `LEVELS` halvings.
pub const BLOOM_WHITE: f64 = 1.6;
pub const BLOOM_INTENSITY: f64 = 0.3;
pub const BLOOM_LEVELS: u32 = 16;

/// Contact shading: reach (m), strength, power, samples, least horizon angle (degrees).
pub const CONTACT_RADIUS: f64 = 0.22;
pub const CONTACT_INTENSITY: f64 = 0.65;
pub const CONTACT_POWER: f64 = 1.0;
pub const CONTACT_SAMPLES: u32 = 16;
pub const CONTACT_MIN_ANGLE: f64 = 32.0;

/// The colour itself is shown: no image processing.
fn plain(diag: Diag) -> bool {
    ["linear", "albedo", "normals"].iter().any(|d| diag.has(d))
}

/// The session's pipeline key for `q` and the bench's `diag`: no MSAA without anti-aliasing or image processing, the
/// depth pre-pass only with contact shading on and shown.
pub fn key(gpu: &Gpu, q: &QualitySettings, diag: Diag) -> Key {
    let mut key = Key::new(gpu, q);
    let shown = !plain(diag);
    if diag.has("noaa") || !shown {
        key.samples = 1;
    }
    key.prepass = key.prepass && shown && !diag.has("noao");
    key
}

/// What is drawn past the key's samples and pre-pass.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct On {
    pub fxaa: bool,
    pub bloom: bool,
    pub night: bool,
}

impl On {
    pub fn new(key: &Key, diag: Diag) -> On {
        let plain = plain(diag);
        On {
            // shortcut: Low's diag views go without FXAA: the key does not say the preset's samples once `?diag=` took
            // them away. Upgrade if a Low diag shot is compared at its edges.
            fxaa: key.samples == 1 && !diag.has("noaa") && !plain,
            bloom: !plain && !diag.has("nobloom"),
            night: !plain && !diag.has("nonight"),
        }
    }
}

/// The occlusion pass's uniform (`ao.wgsl` `Ao`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct AoBlock {
    pub a: [f32; 4],
    pub b: [f32; 4],
    pub c: [f32; 4],
    pub d: [f32; 4],
    pub e: [f32; 4],
}

impl AoBlock {
    /// The contact shading's block for a map `w` × `h`, and a camera's `near` and `far` planes.
    pub fn new(w: u32, h: u32, near: f32, far: f32) -> AoBlock {
        let samples = f64::from(CONTACT_SAMPLES);
        let min_sin = CONTACT_MIN_ANGLE.to_radians().sin();
        let turns = 10.0;
        // π as 3.141, as the goldens have it.
        let pi = 3141.0 / 1000.0;
        let step = 1.0 / (samples - 0.5) * turns * 2.0 * pi;
        let radius = CONTACT_RADIUS;
        let peak = 0.1 * radius;
        let intensity = 2.0 * (peak * 2.0 * pi) * CONTACT_INTENSITY / samples;
        let projection = 0.5 * f64::from(h);
        let f = |v: f64| v as f32;
        AoBlock {
            a: [
                1.0 / w as f32,
                1.0 / h as f32,
                w as f32 / h as f32,
                f(turns),
            ],
            b: [f(samples), f(1.0 / samples), f(step.cos()), f(step.sin())],
            c: [
                f(1.0 / (radius * radius)),
                f(min_sin * min_sin),
                1e-3,
                f(peak * peak),
            ],
            d: [f(intensity), f(CONTACT_POWER), f(projection * radius), 0.0],
            e: [near, far, 0.0, 0.0],
        }
    }
}

/// How many halvings the bloom takes below its half-size copy `w` × `h` (down to 1 pixel, at least 1, at most
/// `BLOOM_LEVELS`).
pub fn bloom_levels(w: u32, h: u32) -> u32 {
    w.min(h).max(1).ilog2().clamp(1, BLOOM_LEVELS)
}

/// The bloom's threshold and strength: `exposure` the image processing's, `glow` the night's share.
pub fn bloom(exposure: f64, glow: f64) -> [f32; 4] {
    let threshold = BLOOM_WHITE / exposure.max(1e-4);
    [
        (BLOOM_INTENSITY * glow.clamp(0.0, 1.0)) as f32,
        threshold as f32,
        (threshold * 0.5) as f32,
        0.0,
    ]
}

fn texture(
    gpu: &Gpu,
    label: &str,
    size: (u32, u32),
    format: wgpu::TextureFormat,
    usage: wgpu::TextureUsages,
) -> wgpu::TextureView {
    made(gpu, label, size, format, usage).create_view(&Default::default())
}

fn made(
    gpu: &Gpu,
    label: &str,
    (w, h): (u32, u32),
    format: wgpu::TextureFormat,
    usage: wgpu::TextureUsages,
) -> wgpu::Texture {
    gpu.device.create_texture(&wgpu::TextureDescriptor {
        texture_binding_view_dimension: None,
        label: Some(label),
        size: wgpu::Extent3d {
            width: w.max(1),
            height: h.max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
    })
}

/// Contact shading's targets at a size.
struct Contact {
    /// The depth pre-pass (1×, full size).
    depth: wgpu::TextureView,
    #[allow(dead_code)] // (read by the tests)
    depth_texture: wgpu::Texture,
    /// The half-size map the lit core reads.
    map: wgpu::TextureView,
    map_texture: wgpu::Texture,
    groups: [wgpu::BindGroup; 2],
    half: (u32, u32),
}

/// A bloom pass: its target, the group reading its source, its pipeline (0 half, 1 first, 2 down, 3 up).
type BloomPass = (wgpu::TextureView, wgpu::BindGroup, usize);

struct Targets {
    size: (u32, u32),
    contact: Option<Contact>,
    bloom: Vec<BloomPass>,
    /// The bloom's level 0 (copied out by the tests).
    #[allow(dead_code)]
    bloom_level0: wgpu::Texture,
    /// The compose's group (`present`, or `compose` into `ldr` on Low).
    compose: wgpu::BindGroup,
    /// Low: the 8-bit picture and FXAA's group reading it.
    ldr: Option<(wgpu::TextureView, wgpu::BindGroup)>,
}

/// What pass 14 draws over the picture (the interface): `before` the pass opens (uploads, the glass' copy through
/// `Post::compose_into` on a scene frame), then its draws in it on a canvas of `canvas` pixels.
pub trait Top {
    fn before(&mut self, frame: &mut Frame, post: &Post);
    fn draw(&mut self, pass: &mut wgpu::RenderPass<'_>, canvas: (u32, u32)) -> u32;
}

/// The post chain on the GPU.
pub struct Post {
    key: Key,
    layout: wgpu::BindGroupLayout,
    block: PostBlock,
    on: On,
    buffer: wgpu::Buffer,
    ao_buffer: wgpu::Buffer,
    clamp: wgpu::Sampler,
    /// 1 × 1 white: the contact map while contact shading is off.
    white: wgpu::TextureView,
    present: wgpu::RenderPipeline,
    compose: wgpu::RenderPipeline,
    fxaa: wgpu::RenderPipeline,
    /// half, first, down, up.
    bloom: [wgpu::RenderPipeline; 4],
    /// The occlusion and its blur.
    ao: Option<[wgpu::ComputePipeline; 2]>,
    targets: Option<Targets>,
    /// GPU bytes of the targets.
    pub bytes: u64,
    /// How much of the contact shading is drawn (0..1): the town view fades it out.
    pub contact_share: f64,
    /// The share the contact shading was last drawn with: once at 0 (its map all unshaded), then not drawn.
    contact_drawn: f64,
    /// The basement in view: the moonlight grade softened (no moon down there) and the bloom full at any hour (no
    /// daylight either).
    pub underground: bool,
}

/// How much of the moonlight grade is left while the basement is in view (`BASEMENT_NIGHT_GRADE`).
const BASEMENT_NIGHT_GRADE: f64 = 0.3;

const ATTACH: wgpu::TextureUsages =
    wgpu::TextureUsages::RENDER_ATTACHMENT.union(wgpu::TextureUsages::TEXTURE_BINDING);
const STORAGE: wgpu::TextureUsages =
    wgpu::TextureUsages::STORAGE_BINDING.union(wgpu::TextureUsages::TEXTURE_BINDING);

impl Post {
    pub fn new(gpu: &Gpu, layouts: &Layouts, set: &Set, look: &Look) -> Result<Post, String> {
        let key = set.key;
        let row = |name: &str| {
            pipelines::find(name, Pass::Post)
                .map(|r| set.render(r))
                .ok_or(format!("no {name} row"))
        };
        let step = |name: &str| {
            pipelines::find_compute(name)
                .map(|r| set.compute(r))
                .ok_or(format!("no {name} row"))
        };
        let ao = match key.prepass {
            true => Some([step("ao")?, step("ao_blur")?]),
            false => None,
        };
        let uniform = |label: &str, size: usize| {
            gpu.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: size as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let white = gpu.device.create_texture(&wgpu::TextureDescriptor {
            texture_binding_view_dimension: None,
            label: Some("white"),
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        gpu.queue.write_texture(
            white.as_image_copy(),
            &[255; 4],
            wgpu::TexelCopyBufferLayout::default(),
            wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
        );
        Ok(Post {
            contact_share: 1.0,
            contact_drawn: 1.0,
            underground: false,
            key,
            layout: layouts.post.clone(),
            block: PostBlock::new(look, 1, 1),
            on: On::default(),
            buffer: uniform("post block", size_of::<PostBlock>()),
            ao_buffer: uniform("contact block", size_of::<AoBlock>()),
            clamp: gpu.device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("post"),
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
            white: white.create_view(&Default::default()),
            present: row("present")?,
            compose: row("compose")?,
            fxaa: row("fxaa")?,
            bloom: [
                row("bloom_half")?,
                row("bloom_first")?,
                row("bloom_down")?,
                row("bloom_up")?,
            ],
            ao,
            targets: None,
            bytes: 0,
        })
    }

    /// The map the lit core reads for contact shading (`ao_map`): 1 × 1 white while it is off.
    pub fn contact_map(&self) -> &wgpu::TextureView {
        self.targets
            .as_ref()
            .and_then(|t| t.contact.as_ref())
            .map_or(&self.white, |c| &c.map)
    }

    /// The contact map's texture (None: no contact shading this session).
    pub fn contact_texture(&self) -> Option<&wgpu::Texture> {
        self.targets
            .as_ref()?
            .contact
            .as_ref()
            .map(|c| &c.map_texture)
    }

    /// The depth pre-pass's target (None: no contact shading this session).
    pub fn prepass_depth(&self) -> Option<&wgpu::TextureView> {
        self.targets.as_ref()?.contact.as_ref().map(|c| &c.depth)
    }

    /// The targets for the scene's resolved `picture` at `size`. True when they were made again (a new size): the
    /// contact map is a new texture then, and the scene's maps group must be made again with `contact_map`.
    pub fn resize(&mut self, gpu: &Gpu, size: (u32, u32), picture: &wgpu::TextureView) -> bool {
        if self.targets.as_ref().is_some_and(|t| t.size == size) {
            return false;
        }
        let half = ((size.0 / 2).max(1), (size.1 / 2).max(1));
        let px = |(w, h): (u32, u32), b: u64| u64::from(w) * u64::from(h) * b;
        let scene_bytes = if self.key.scene == wgpu::TextureFormat::Rgba16Float {
            8
        } else {
            4
        };
        let mut bytes = 0;
        // (A new contact map is all zero, all shaded: drawn once at least, even once faded out. Found with New game's
        // land stage resized at its whole land's shot: the roads and the water black.)
        self.contact_drawn = 1.0;
        let contact = self.ao.as_ref().map(|[ao, blur]| {
            // (Copied out by the tests.)
            let depth_texture = made(
                gpu,
                "prepass depth",
                size,
                pipelines::DEPTH,
                ATTACH | wgpu::TextureUsages::COPY_SRC,
            );
            let depth = depth_texture.create_view(&Default::default());
            let raw = texture(
                gpu,
                "contact raw",
                half,
                wgpu::TextureFormat::Rgba16Float,
                STORAGE,
            );
            // (Copied out by the tests.)
            let map_texture = made(
                gpu,
                "contact",
                half,
                wgpu::TextureFormat::Rgba8Unorm,
                STORAGE | wgpu::TextureUsages::COPY_SRC,
            );
            let map = map_texture.create_view(&Default::default());
            bytes += px(size, 4) + px(half, 8) + px(half, 4);
            let at = |binding: u32, resource| wgpu::BindGroupEntry { binding, resource };
            let groups = [
                gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("contact"),
                    layout: &ao.get_bind_group_layout(0),
                    entries: &[
                        at(0, self.ao_buffer.as_entire_binding()),
                        at(1, wgpu::BindingResource::TextureView(&depth)),
                        at(2, wgpu::BindingResource::TextureView(&raw)),
                    ],
                }),
                gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("contact blur"),
                    layout: &blur.get_bind_group_layout(0),
                    entries: &[
                        at(3, wgpu::BindingResource::TextureView(&raw)),
                        at(4, wgpu::BindingResource::TextureView(&map)),
                    ],
                }),
            ];
            Contact {
                depth,
                depth_texture,
                map,
                map_texture,
                groups,
                half,
            }
        });
        let pass_group = |source: &wgpu::TextureView, extra: &wgpu::TextureView| {
            let entries = [
                wgpu::BindingResource::TextureView(source),
                wgpu::BindingResource::Sampler(&self.clamp),
                self.buffer.as_entire_binding(),
                wgpu::BindingResource::TextureView(extra),
            ];
            let entries: Vec<_> = entries
                .into_iter()
                .enumerate()
                .map(|(i, resource)| wgpu::BindGroupEntry {
                    binding: i as u32,
                    resource,
                })
                .collect();
            gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("post"),
                layout: &self.layout,
                entries: &entries,
            })
        };
        // The bloom: the resolved scene to half size, halved `n` times, then added back up onto each level.
        let scene_half = texture(gpu, "bloom half", half, self.key.scene, ATTACH);
        bytes += px(half, scene_bytes);
        let n = bloom_levels(half.0, half.1) as usize;
        let mut levels = Vec::with_capacity(n);
        let mut at = half;
        let mut level0 = None;
        for _ in 0..n {
            at = ((at.0 / 2).max(1), (at.1 / 2).max(1));
            let level = made(
                gpu,
                "bloom",
                at,
                self.key.scene,
                ATTACH | wgpu::TextureUsages::COPY_SRC,
            );
            levels.push(level.create_view(&Default::default()));
            level0.get_or_insert(level);
            bytes += px(at, scene_bytes);
        }
        let mut bloom = vec![(scene_half.clone(), pass_group(picture, picture), 0)];
        let mut from = scene_half;
        for (i, level) in levels.iter().enumerate() {
            bloom.push((
                level.clone(),
                pass_group(&from, &from),
                if i == 0 { 1 } else { 2 },
            ));
            from = level.clone();
        }
        for i in (0..n - 1).rev() {
            bloom.push((
                levels[i].clone(),
                pass_group(&levels[i + 1], &levels[i + 1]),
                3,
            ));
        }
        let ldr = (self.key.samples == 1).then(|| {
            let view = texture(gpu, "ldr", size, wgpu::TextureFormat::Rgba8Unorm, ATTACH);
            bytes += px(size, 4);
            let g = pass_group(&view, &view);
            (view, g)
        });
        // (A new contact map starts black, fully shaded: drawn once more even if faded out, so it is cleared.)
        self.contact_drawn = 1.0;
        self.targets = Some(Targets {
            size,
            compose: pass_group(picture, &levels[0]),
            contact,
            bloom,
            bloom_level0: level0.expect("at least one level"),
            ldr,
        });
        self.bytes = bytes;
        true
    }

    /// The blocks for a frame lit by `lit` in `look` with the bench's `diag`, drawn at `size` by a camera with `near`
    /// and `far` planes; `page`: the dev pages' stage's look, with this contrast.
    #[allow(clippy::too_many_arguments)]
    pub fn set(
        &mut self,
        frame: &mut Frame,
        lit: &Lighting,
        look: &Look,
        diag: Diag,
        size: (u32, u32),
        near: f32,
        far: f32,
        page: Option<f64>,
    ) {
        self.on = On::new(&self.key, diag);
        let b = &mut self.block;
        b.set_size(look, size.0, size.1);
        // (The grade is drawn once: by the FXAA where it runs, else by `present`; `compose` leaves it out.)
        let grade = if self.underground {
            BASEMENT_NIGHT_GRADE
        } else {
            1.0
        };
        b.set_light(lit, look, if self.on.night { grade } else { 0.0 });
        b.set_diag(diag);
        if let Some(contrast) = page {
            // The dev pages' stage: exposure and ACES only (no vignette or curves; a preview studio's contrast).
            b.tone = [lit.exposure as f32, contrast as f32, 0.0, b.tone[3]];
            b.vignette2 = [1.0, 1.0, 1.0, 0.0];
            (b.curve_neutral, b.curve_positive, b.curve_negative) = ([1.0; 4], [0.0; 4], [0.0; 4]);
        }
        b.bloom = bloom(
            f64::from(b.tone[0]),
            if page.is_some() || !self.on.bloom {
                0.0
            } else if self.underground {
                1.0
            } else {
                lit.night
            },
        );
        frame.write(&self.buffer, 0, bytemuck::bytes_of(&self.block));
        if let Some(c) = self.targets.as_ref().and_then(|t| t.contact.as_ref()) {
            let mut block = AoBlock::new(c.half.0, c.half.1, near, far);
            block.d[0] *= self.contact_share.clamp(0.0, 1.0) as f32;
            frame.write(&self.ao_buffer, 0, bytemuck::bytes_of(&block));
        }
    }

    /// Whether the depth pre-pass is drawn this frame: not once the town view has faded the contact shading out
    pub fn prepass_due(&self) -> bool {
        self.contact_share > 0.0
    }

    /// Pass 10: contact shading from the pre-pass's depth (after the pre-pass, before the scene); faded out, drawn
    /// once more at 0 (every texel unshaded) and then left.
    pub fn contact(&mut self, frame: &mut Frame) {
        let drawn = std::mem::replace(&mut self.contact_drawn, self.contact_share);
        if self.contact_share <= 0.0 && drawn <= 0.0 {
            return;
        }
        let (Some([ao, blur]), Some(c)) = (
            &self.ao,
            self.targets.as_ref().and_then(|t| t.contact.as_ref()),
        ) else {
            return;
        };
        let mut pass = frame.compute("contact");
        pass.set_pipeline(ao);
        pass.set_bind_group(0, &c.groups[0], &[]);
        pass.dispatch_workgroups(c.half.0.div_ceil(8), c.half.1.div_ceil(8), 1);
        pass.set_pipeline(blur);
        pass.set_bind_group(0, &c.groups[1], &[]);
        pass.dispatch_workgroups(c.half.0.div_ceil(16), c.half.1.div_ceil(16), 1);
    }

    /// Whether the bloom's passes are drawn this frame (none by day).
    pub fn blooming(&self) -> bool {
        self.block.bloom[0] > 0.0
    }

    /// Passes 12 to 14: the bloom when it shows, then the picture onto `canvas` (through FXAA on Low). Returns the
    /// draws.
    pub fn finish(&self, frame: &mut Frame, canvas: &wgpu::TextureView) -> u32 {
        self.finish_with(frame, canvas, None)
    }

    /// The graded picture drawn into `target` (of the canvas' format, any size): the glass' copy of what is under the
    /// interface, made on scene frames.
    pub fn compose_into(&self, frame: &mut Frame, target: &wgpu::TextureView) {
        let t = self.targets.as_ref().expect("resize before compose_into");
        let mut pass = frame.pass(
            "glass picture",
            wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            },
        );
        pass.set_pipeline(&self.present);
        pass.set_bind_group(0, &t.compose, &[]);
        pass.draw(0..3, 0..1);
        drop(pass);
        frame.drew(1);
    }

    /// `finish`, with `top` (the interface) told before the last pass and drawing into it after the picture.
    pub fn finish_with(
        &self,
        frame: &mut Frame,
        canvas: &wgpu::TextureView,
        mut top: Option<&mut dyn Top>,
    ) -> u32 {
        if let Some(top) = top.as_deref_mut() {
            top.before(frame, self);
        }
        let t = self.targets.as_ref().expect("resize before finish");
        fn full<'p>(
            frame: &'p mut Frame,
            name: &'static str,
            target: &wgpu::TextureView,
            load: wgpu::LoadOp<wgpu::Color>,
            pipe: &wgpu::RenderPipeline,
            g: &wgpu::BindGroup,
        ) -> wgpu::RenderPass<'p> {
            let mut pass = frame.pass(
                name,
                wgpu::RenderPassDescriptor {
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: target,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load,
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    ..Default::default()
                },
            );
            pass.set_pipeline(pipe);
            pass.set_bind_group(0, g, &[]);
            pass.draw(0..3, 0..1);
            pass
        }
        let clear = wgpu::LoadOp::Clear(wgpu::Color::BLACK);
        let size = frame.gpu.size();
        let mut draws = 0;
        if self.blooming() {
            for (target, g, pipe) in &t.bloom {
                let load = if *pipe == 3 {
                    wgpu::LoadOp::Load
                } else {
                    clear
                };
                // (Timed apart: the two large passes, then the chain down to one pixel and back up.)
                let name = ["bloom half", "bloom first", "bloom down", "bloom up"][*pipe];
                drop(full(frame, name, target, load, &self.bloom[*pipe], g));
                draws += 1;
            }
        }
        let mut pass = match &t.ldr {
            Some((ldr, g)) if self.on.fxaa => {
                drop(full(
                    frame,
                    "compose",
                    ldr,
                    clear,
                    &self.compose,
                    &t.compose,
                ));
                draws += 2;
                full(frame, "present", canvas, clear, &self.fxaa, g)
            }
            _ => {
                draws += 1;
                full(frame, "present", canvas, clear, &self.present, &t.compose)
            }
        };
        if let Some(top) = top {
            draws += top.draw(&mut pass, size);
        }
        draws
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Goldens of the contact shading's block and the bloom's levels.
    const GOLDEN_COS: f64 = -0.6127105210341951;
    const GOLDEN_SIN: f64 = -0.7903074195615306;
    const GOLDEN_MIN_SIN2: f64 = 0.2808144266053751;
    const GOLDEN_INTENSITY: f64 = 0.011229075;
    const GOLDEN_PROJECTION: f64 = 59.4;

    #[test]
    fn blocks_match_the_goldens() {
        let b = AoBlock::new(960, 540, 0.3, 400.0);
        let close = |a: f32, b: f64| {
            assert!(
                (f64::from(a) - b).abs() < 1e-6 * b.abs().max(1.0),
                "{a} {b}"
            )
        };
        close(b.a[2], 960.0 / 540.0);
        close(b.b[2], GOLDEN_COS);
        close(b.b[3], GOLDEN_SIN);
        close(b.c[1], GOLDEN_MIN_SIN2);
        close(b.d[0], GOLDEN_INTENSITY);
        close(b.d[2], GOLDEN_PROJECTION);
        assert_eq!(bloom_levels(960, 540), 9);
        assert_eq!(bloom_levels(1, 1), 1);
        assert_eq!(bloom_levels(1 << 20, 1 << 20), 16);
        // (0 levels at 1 pixel are clamped to 1.)
        let [i, t, k, _] = bloom(1.25, 0.5);
        close(i, 0.15);
        close(t, 1.28);
        close(k, 0.64);
    }

    use crate::gpu::instances::flags;
    use crate::gpu::measure::tests::{ball, renderer};
    use crate::lot::{Camera, Kind, Light, Lot, Part, Scene, Surface};
    use crate::pipelines::How;
    use client_base::quality::{GraphicsPreset, quality};
    use client_base::render_types::Shading;
    use client_scene::look::LOOK;

    const W: u32 = 512;
    const H: u32 = 288;

    /// A ball sunk 0.1 m into the lawn (a sphere's visible crease is too thin to shade when it only touches), drawn through the renderer at `minute` with `preset`'s key: the lot and its
    /// contact map (half size, one byte a pixel) and the pre-pass's depth when there are.
    #[allow(clippy::type_complexity)]
    fn drawn(preset: GraphicsPreset, minute: f64) -> Option<(Lot, Option<(Vec<u8>, Vec<f32>)>)> {
        let mut renderer = renderer(W, H)?;
        let sun = crate::lot::test_sun(&mut renderer, [0.0; 3], 10.0);
        let gpu = &renderer.gpu;
        let layouts = Layouts::new(&gpu.device);
        let key = key(gpu, &quality(preset), Diag::default());
        let (set, fill) = Set::start(gpu, &layouts, key, How::default());
        pollster::block_on(fill);
        let mut scene = Scene::default();
        let plain = scene.surface(Surface::plain(0.8, 0.0));
        let lawn = scene.ground([0.0; 3], [20.0; 2], plain, [90, 140, 60, 255]);
        let (v, i) = ball(16, 1.0, [255; 4]);
        scene.templates.push(vec![Part {
            kind: Kind::Opaque,
            vertices: v,
            indices: i,
            cuts: Vec::new(),
        }]);
        let mut m = [0.0; 16];
        (m[0], m[5], m[10], m[15], m[13]) = (1.0, 1.0, 1.0, 1.0, 0.4);
        let mut ground = m;
        ground[13] = 0.0;
        scene.place(lawn, &ground, flags::SHOWN);
        scene.place(1, &m, flags::SHOWN | flags::CASTS_SUN);
        let mut lot = Lot::new(gpu, &layouts, &set, &scene, &[], [0.0; 3], 10.0, sun).ok()?;
        let camera = Camera {
            eye: [-3.0, 2.5, -3.0],
            target: [0.0, 0.5, 0.0],
            fov: 0.8,
            near: 0.3,
            far: 400.0,
        };
        let light = Light {
            minute,
            shading: Shading::Soft,
            diag: Diag::default(),
            fog: None,
            walls: client_base::render_types::WallMode::Cutaway,
            page: false,
        };
        renderer.gate.scene_changed();
        renderer.frame(16.0, 0.0, |frame| lot.draw(frame, &camera, &light, (W, H)));
        let map = lot.post.contact_texture().map(|t| {
            let map = read(&renderer.gpu, t, 4)
                .iter()
                .step_by(4)
                .copied()
                .collect();
            let c = lot.post.targets.as_ref().unwrap().contact.as_ref().unwrap();
            let depth = read(&renderer.gpu, &c.depth_texture, 4)
                .chunks(4)
                .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
                .collect();
            (map, depth)
        });
        assert_eq!(pipelines::made_in_play(), 0);
        Some((lot, map))
    }

    /// Medium: the pre-pass draws what the main view does, contact shading darkens where the ball meets the lawn
    /// and leaves the open lawn alone, the bloom is drawn only at night (one half-size copy, its levels down and
    /// up again), and `present` alone puts the picture on the canvas.
    #[test]
    fn medium_draws_its_chain() {
        let Some((day, map)) = drawn(GraphicsPreset::Medium, 13.0 * 60.0) else {
            return;
        };
        assert_eq!(
            day.post_draws,
            // (The sky is not in the pre-pass.)
            (day.draws.0 - 1, 1),
            "the pre-pass's batches; present alone by day"
        );
        let (map, depth) = map.expect("contact shading on Medium");
        // The occlusion and blur worked out on the CPU from the same depth.
        let want = cpu_contact(&depth, W as usize, H as usize, 0.3, 400.0);
        let off = map
            .iter()
            .zip(&want)
            .filter(|(g, w)| (f32::from(**g) - **w * 255.0).abs() > 2.0)
            .count() as f64
            / map.len() as f64;
        assert!(
            off < 0.001,
            "the map is the CPU's within 2 of 255 but for {off} of it"
        );
        let open = map.iter().filter(|&&v| v >= 250).count() as f64 / map.len() as f64;
        let least = *map.iter().min().unwrap();
        assert!(open > 0.5, "open lawn unshaded: {open}");
        assert!(least < 200, "the ball's foot shaded: {least}");
        let Some((night, _)) = drawn(GraphicsPreset::Medium, 23.0 * 60.0) else {
            return;
        };
        let levels = bloom_levels(W / 2, H / 2);
        assert_eq!(
            night.post_draws.1,
            1 + 1 + levels + (levels - 1),
            "half, the levels down and up, present"
        );
    }

    /// The contact shading (the occlusion and two depth-aware blur passes, 8 bits between) on the CPU, from the
    /// reversed-Z `depth` of a `w` × `h` picture.
    fn cpu_contact(depth: &[f32], w: usize, h: usize, near: f32, far: f32) -> Vec<f32> {
        let (hw, hh) = (w / 2, h / 2);
        let b = AoBlock::new(hw as u32, hh as u32, near, far);
        let lin = |u: f32, v: f32| {
            let x = ((u * w as f32) as i64).clamp(0, w as i64 - 1) as usize;
            let y = ((v * h as f32) as i64).clamp(0, h as i64 - 1) as usize;
            let d = depth[y * w + x];
            near * far / (near + d * (far - near))
        };
        let pos = |u: f32, v: f32, d: f32| [(0.5 - u) * b.a[2] * d, (0.5 - v) * d, d];
        let snap = |u: f32, v: f32| {
            (
                ((u * w as f32).floor() + 0.5) / w as f32,
                ((v * h as f32).floor() + 0.5) / h as f32,
            )
        };
        let sub = |a: [f32; 3], c: [f32; 3]| [a[0] - c[0], a[1] - c[1], a[2] - c[2]];
        let dot = |a: [f32; 3], c: [f32; 3]| a[0] * c[0] + a[1] * c[1] + a[2] * c[2];
        let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() / 255.0;
        let mut raw = vec![(0.0f32, 0.0f32); hw * hh];
        for y in 0..hh {
            for x in 0..hw {
                let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                let (u, v) = snap(px * b.a[0], py * b.a[1]);
                let l = lin(u, v);
                let o = pos(u, v, -l);
                let (step_u, step_v) = (1.0 / w as f32, 1.0 / h as f32);
                let (ur, vr) = snap(u + step_u, v);
                let (ul, vl) = snap(u - step_u, v);
                let (ud, vd) = snap(u, v + step_v);
                let (uu, vu) = snap(u, v - step_v);
                let (lr, ll, ld, lu) = (lin(ur, vr), lin(ul, vl), lin(ud, vd), lin(uu, vu));
                let dx = if (lr - l).abs() < (l - ll).abs() {
                    sub(pos(ur, vr, -lr), o)
                } else {
                    sub(o, pos(ul, vl, -ll))
                };
                let dy = if (ld - l).abs() < (l - lu).abs() {
                    sub(pos(ud, vd, -ld), o)
                } else {
                    sub(o, pos(uu, vu, -lu))
                };
                let c = [
                    dx[1] * dy[2] - dx[2] * dy[1],
                    dx[2] * dy[0] - dx[0] * dy[2],
                    dx[0] * dy[1] - dx[1] * dy[0],
                ];
                let len2 = dot(c, c);
                let n = if len2 > 1e-12 {
                    let len = len2.sqrt();
                    c.map(|k| k / len)
                } else {
                    [0.0, 0.0, 1.0]
                };
                #[allow(clippy::excessive_precision)] // (the shader's literals)
                let m = [0.067_110_56f32, 0.005_837_15, 52.982_918_9];
                let noise = (m[2] * (px * m[0] + py * m[1]).fract()).fract();
                let start = 2.0 * 314_159.0 / 100_000.0 * 2.4 * noise; // (the shader's PI)
                let mut tap = [start.cos(), start.sin()];
                let disk = -(b.d[2] / o[2]);
                let mut occlusion = 0.0;
                for i in 0..CONTACT_SAMPLES {
                    let r = (i as f32 + noise + 0.5) * b.b[1];
                    let reach = (r * r * disk).max(1.0);
                    let (su, sv) = snap(u + reach * tap[0] * b.a[0], v + reach * tap[1] * b.a[1]);
                    let vec = sub(pos(su, sv, -lin(su, sv)), o);
                    let (vv, vn) = (dot(vec, vec), dot(vec, n));
                    let mut wt = (1.0 - vv * b.c[0]).max(0.0);
                    wt = wt * wt * if vn * vn >= vv * b.c[1] { 1.0 } else { 0.0 };
                    occlusion += wt * (vn + o[2] * b.c[2]).max(0.0) / (vv + b.c[3]);
                    tap = [
                        b.b[2] * tap[0] - b.b[3] * tap[1],
                        b.b[3] * tap[0] + b.b[2] * tap[1],
                    ];
                }
                raw[y * hw + x] = (byte((1.0 - occlusion * b.d[0]).max(0.0).powf(b.d[1])), l);
            }
        }
        let at = |img: &[(f32, f32)], x: i64, y: i64| {
            img[y.clamp(0, hh as i64 - 1) as usize * hw + x.clamp(0, hw as i64 - 1) as usize]
        };
        let pass = |img: &[(f32, f32)], across: bool| -> Vec<(f32, f32)> {
            let mut out = img.to_vec();
            for y in 0..hh as i64 {
                for x in 0..hw as i64 {
                    let (c, d) = at(img, x, y);
                    let (mut sum, mut total) = (c, 1.0);
                    for i in -4..=4 {
                        let (s, sd) = if across {
                            at(img, x + i, y)
                        } else {
                            at(img, x, y + i)
                        };
                        // (The shader's `EDGE`: a share of the depth.)
                        let off = (sd - d) / (0.015 * d);
                        let wt = (1.0 - off * off).max(0.0);
                        sum += s * wt;
                        total += wt;
                    }
                    out[y as usize * hw + x as usize] = (sum / total, d);
                }
            }
            out
        };
        let across: Vec<_> = pass(&raw, true)
            .into_iter()
            .map(|(a, d)| (byte(a), d))
            .collect();
        pass(&across, false).into_iter().map(|(a, _)| a).collect()
    }

    /// Low: no pre-pass or contact shading, FXAA after `compose`.
    #[test]
    fn low_draws_fxaa() {
        let Some((day, map)) = drawn(GraphicsPreset::Low, 13.0 * 60.0) else {
            return;
        };
        assert!(map.is_none());
        assert_eq!(day.post_draws, (0, 2), "compose, then FXAA onto the canvas");
    }

    /// A texture's bytes (rows of 256 bytes or more).
    fn read(gpu: &Gpu, t: &wgpu::Texture, bytes: u32) -> Vec<u8> {
        let (w, h) = (t.width(), t.height());
        let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: u64::from(w * h * bytes),
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            t.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(w * bytes),
                    rows_per_image: None,
                },
            },
            t.size(),
        );
        gpu.queue.submit([encoder.finish()]);
        buffer.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
        buffer
            .slice(..)
            .get_mapped_range()
            .expect("mapped")
            .to_vec()
    }

    fn f16(bits: u16) -> f32 {
        let (sign, exp, frac) = (bits >> 15, (bits >> 10) & 31, f32::from(bits & 1023));
        let v = match exp {
            0 => frac * 2f32.powi(-24),
            _ => (1.0 + frac / 1024.0) * 2f32.powi(i32::from(exp) - 15),
        };
        if sign == 1 { -v } else { v }
    }

    /// A picture in rgb, `w` wide.
    struct Img {
        w: usize,
        h: usize,
        px: Vec<[f32; 3]>,
    }

    impl Img {
        fn new(w: usize, h: usize) -> Img {
            Img {
                w,
                h,
                px: vec![[0.0; 3]; w * h],
            }
        }
        /// A clamping bilinear read at `u`, `v` (0..1).
        fn at(&self, u: f32, v: f32) -> [f32; 3] {
            let x = u * self.w as f32 - 0.5;
            let y = v * self.h as f32 - 0.5;
            let (x0, y0) = (x.floor(), y.floor());
            let (fx, fy) = (x - x0, y - y0);
            let get = |x: f32, y: f32| {
                let x = (x as i64).clamp(0, self.w as i64 - 1) as usize;
                let y = (y as i64).clamp(0, self.h as i64 - 1) as usize;
                self.px[y * self.w + x]
            };
            let (a, b, c, d) = (
                get(x0, y0),
                get(x0 + 1.0, y0),
                get(x0, y0 + 1.0),
                get(x0 + 1.0, y0 + 1.0),
            );
            [0, 1, 2].map(|k| {
                (a[k] * (1.0 - fx) + b[k] * fx) * (1.0 - fy) + (c[k] * (1.0 - fx) + d[k] * fx) * fy
            })
        }
        /// Each pixel of a `w` × `h` picture from its uv.
        fn from(w: usize, h: usize, f: impl Fn(f32, f32) -> [f32; 3]) -> Img {
            let mut img = Img::new(w, h);
            for y in 0..h {
                for x in 0..w {
                    img.px[y * w + x] = f((x as f32 + 0.5) / w as f32, (y as f32 + 0.5) / h as f32);
                }
            }
            img
        }
    }

    /// The bloom chain on a picture with a bright square, against the chain worked out on the CPU (box and 13-tap
    /// downsamples with the prefilter, 9-tap upsamples, added onto each level): level 0 the same within the half
    /// floats' rounding.
    #[test]
    fn the_bloom_matches_the_cpu_chain() {
        const S: usize = 128;
        let Some(mut renderer) = renderer(S as u32, S as u32) else {
            return;
        };
        let gpu = &renderer.gpu;
        let layouts = Layouts::new(&gpu.device);
        let mut key = key(gpu, &quality(GraphicsPreset::Medium), Diag::default());
        // The bloom's maths against the CPU's, in half floats (the bits below and the read-back).
        key.scene = wgpu::TextureFormat::Rgba16Float;
        let (set, fill) = Set::start(gpu, &layouts, key, How::default());
        pollster::block_on(fill);
        let mut post = Post::new(gpu, &layouts, &set, &LOOK).expect("made");
        // 0.125 everywhere, 8 in a square off the middle (exact in half floats).
        let bright = |x: usize, y: usize| (50..61).contains(&x) && (40..47).contains(&y);
        let mut source = Img::new(S, S);
        let mut bits = Vec::with_capacity(S * S * 8);
        for y in 0..S {
            for x in 0..S {
                let (v, b) = if bright(x, y) {
                    (8.0, 0x4800u16)
                } else {
                    (0.125, 0x3000)
                };
                source.px[y * S + x] = [v; 3];
                for c in [b, b, b, 0x3c00] {
                    bits.extend_from_slice(&c.to_le_bytes());
                }
            }
        }
        let picture = made(
            gpu,
            "picture",
            (S as u32, S as u32),
            key.scene,
            ATTACH | wgpu::TextureUsages::COPY_DST,
        );
        gpu.queue.write_texture(
            picture.as_image_copy(),
            &bits,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(S as u32 * 8),
                rows_per_image: None,
            },
            picture.size(),
        );
        post.resize(
            gpu,
            (S as u32, S as u32),
            &picture.create_view(&Default::default()),
        );
        let mut lit = Lighting::default();
        client_scene::environment::lighting_at(23.0 * 60.0, &LOOK, &mut lit);
        renderer.gate.scene_changed();
        renderer.frame(16.0, 0.0, |frame| {
            post.set(
                frame,
                &lit,
                &LOOK,
                Diag::default(),
                (S as u32, S as u32),
                0.3,
                400.0,
                None,
            );
            let canvas = frame.view;
            post.finish(frame, canvas);
        });
        assert!(post.blooming(), "night: the bloom is drawn");
        let [_, threshold, knee, _] = post.block.bloom;
        let level0 = &post.targets.as_ref().unwrap().bloom_level0;
        let got: Vec<f32> = read(&renderer.gpu, level0, 8)
            .chunks(2)
            .map(|b| f16(u16::from_le_bytes([b[0], b[1]])))
            .collect();

        // The CPU's chain.
        let half = Img::from(S / 2, S / 2, |u, v| source.at(u, v).map(|c| c.max(0.0)));
        let n = bloom_levels(half.w as u32, half.h as u32) as usize;
        let down = |from: &Img, prefilter: bool| {
            let (x, y) = (1.0 / from.w as f32, 1.0 / from.h as f32);
            Img::from((from.w / 2).max(1), (from.h / 2).max(1), |u, v| {
                let t = |dx: f32, dy: f32| from.at(u + dx * x, v + dy * y);
                let mut value = [0.0; 3];
                let taps: [(f32, f32, f32); 13] = [
                    (0.0, 0.0, 0.125),
                    (-2.0, 2.0, 0.03125),
                    (2.0, 2.0, 0.03125),
                    (-2.0, -2.0, 0.03125),
                    (2.0, -2.0, 0.03125),
                    (0.0, 2.0, 0.0625),
                    (-2.0, 0.0, 0.0625),
                    (2.0, 0.0, 0.0625),
                    (0.0, -2.0, 0.0625),
                    (-1.0, 1.0, 0.125),
                    (1.0, 1.0, 0.125),
                    (-1.0, -1.0, 0.125),
                    (1.0, -1.0, 0.125),
                ];
                for (dx, dy, w) in taps {
                    let c = t(dx, dy);
                    (0..3).for_each(|k| value[k] += c[k] * w);
                }
                if prefilter {
                    let l = value[0].max(value[1]).max(value[2]);
                    let mut soft = (l - threshold + knee).clamp(0.0, 2.0 * knee);
                    soft = soft * soft / (4.0 * knee + 1e-4);
                    let f = ((soft.max(l - threshold)) / l.max(1e-4)).clamp(0.0, 1.0);
                    value = value.map(|c| c * f);
                }
                value
            })
        };
        let mut levels = vec![down(&half, true)];
        for _ in 1..n {
            let next = down(levels.last().unwrap(), false);
            levels.push(next);
        }
        for i in (0..n - 1).rev() {
            let (lo, hi) = levels.split_at_mut(i + 1);
            let (to, from) = (&mut lo[i], &hi[0]);
            let (x, y) = (1.0 / from.w as f32, 1.0 / from.h as f32);
            let added = Img::from(to.w, to.h, |u, v| {
                let t = |dx: f32, dy: f32| from.at(u + dx * x, v + dy * y);
                let mut value = [0.0; 3];
                for (dx, dy, w) in [
                    (0.0, 0.0, 0.25),
                    (0.0, 1.0, 0.125),
                    (-1.0, 0.0, 0.125),
                    (1.0, 0.0, 0.125),
                    (0.0, -1.0, 0.125),
                    (-1.0, 1.0, 0.0625),
                    (1.0, 1.0, 0.0625),
                    (-1.0, -1.0, 0.0625),
                    (1.0, -1.0, 0.0625),
                ] {
                    let c = t(dx, dy);
                    (0..3).for_each(|k| value[k] += c[k] * w);
                }
                value
            });
            for (p, a) in to.px.iter_mut().zip(&added.px) {
                (0..3).for_each(|k| p[k] += a[k]);
            }
        }
        let want = &levels[0];
        assert_eq!(
            (want.w, want.h),
            (level0.width() as usize, level0.height() as usize)
        );
        let peak = want.px.iter().map(|p| p[0]).fold(0.0, f32::max);
        assert!(peak > 0.05, "the square blooms: {peak}");
        let mut worst = 0f32;
        for (i, p) in want.px.iter().enumerate() {
            for k in 0..3 {
                worst = worst.max((got[i * 4 + k] - p[k]).abs() / (p[k].abs() + 1e-3));
            }
        }
        assert!(
            worst < 0.01,
            "level 0 within 1 % of the CPU's: worst {worst}"
        );
    }

    #[test]
    fn contact_keeps_a_flat_wall_clean_around_foreground_fixtures() {
        let (w, h, near, far) = (128usize, 128usize, 0.3f32, 400.0f32);
        let rev_z = |lin: f32| near * (far - lin) / (lin * (far - near));
        let mut depth = vec![rev_z(2.4); w * h];
        // A foreground shower bar / pipe 0.45 m in front of a flat back wall (beyond CONTACT_RADIUS = 0.22 m):
        // min-depth-diff normals must stay perpendicular to the wall so no dark edge halo forms around the bar.
        for y in 20..108 {
            for x in 60..66 {
                depth[y * w + x] = rev_z(1.95);
            }
        }
        let shade = cpu_contact(&depth, w, h, near, far);
        let hw = w / 2;
        for y in 12..54 {
            for x in 12..54 {
                if (27..35).contains(&x) {
                    continue;
                }
                let s = shade[y * hw + x];
                assert!(
                    s >= 0.99,
                    "unexpected dark halo {s} on flat wall at ({x}, {y}) next to foreground fixture"
                );
            }
        }
    }
}
