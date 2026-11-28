//! Painting (RUST-PLAN.md 2.1 pass 14, 4.2, U-01): the interface as one list of quads drawn by one instanced draw
//! in the present pass, over the kept picture composed onto the canvas.
//!
//! - `List`: the quads (80 bytes each): rounded rectangles with an inside border, glyphs, glass with its shadow,
//!   soft shadows.
//! - `Atlas`: the glyphs rasterised so far in one 2048² `r8unorm` texture, by (glyph, size in device pixels,
//!   weight, quarter-pixel place); new ones are uploaded before the pass.
//! - `draw`: a laid-out `layout::Tree` into a list, at the device's pixels (boxes and baselines snapped to them).
//! - `Painter`: the GPU side. `backdrop` (scene frames) draws the stand-in picture and blurs its quarter-size
//!   copy; `present` (every drawn frame) is pass 14: the kept picture composed and scaled to the canvas, then the
//!   quads. An interface-only frame is `present` alone.
//!
//! The kept picture is a stand-in drawn here until the renderer keeps a real one (R-05, R-10): the glass copy and
//! pass 14 read it the way they will read the real one.

use crate::layout::{Look, Tree};
use crate::text::Text;
use client_render::device::{Gpu, wgpu};
use client_render::frame::{Frame, Kind};
use cosmic_text::CacheKey;
use std::collections::HashMap;

/// A CSS colour: red, green, blue and alpha in 0..1, alpha straight.
pub type Color = [f32; 4];

/// A colour from 0xRRGGBB and an alpha.
pub const fn rgb(hex: u32, alpha: f32) -> Color {
    [
        ((hex >> 16) & 255) as f32 / 255.0,
        ((hex >> 8) & 255) as f32 / 255.0,
        (hex & 255) as f32 / 255.0,
        alpha,
    ]
}

/// The theme's glass: `rgba(255,255,255,.72)` over the picture blurred by 20 px, a 1 px border, a soft shadow.
pub const GLASS_TINT: Color = [1.0, 1.0, 1.0, 0.72];
pub const GLASS_BORDER: Color = [1.0, 1.0, 1.0, 0.55];
pub const GLASS_BLUR: f32 = 20.0;
/// A glass panel's shadow (its colour, #141e32, is the shader's).
const SHADOW_ALPHA: f32 = 0.22;
const SHADOW_BLUR: f32 = 24.0;
const SHADOW_DROP: f32 = 8.0;

/// A quad's bytes: rectangle, atlas box, colour, border colour, (radius, border width, kind, blur).
const QUAD: usize = 80;
/// The atlas' side in texels.
pub const ATLAS: u32 = 2048;

/// The interface's quads in paint order, as the instance buffer holds them.
#[derive(Default)]
pub struct List {
    data: Vec<u8>,
    /// Counts every rebuild: the painter uploads a list once.
    serial: u64,
}

impl List {
    pub fn clear(&mut self) {
        self.data.clear();
        self.serial += 1;
    }

    /// Quads in the list.
    pub fn len(&self) -> u32 {
        (self.data.len() / QUAD) as u32
    }

    pub fn is_empty(&self) -> bool {
        self.data.is_empty()
    }

    fn push(
        &mut self,
        rect: [f32; 4],
        uv: [f32; 4],
        color: Color,
        border: Color,
        params: [f32; 4],
    ) {
        // (One append a quad: a busy screen has thousands of them.)
        let mut quad = [0; QUAD];
        let floats = [rect, uv, color, border, params];
        for (bytes, v) in quad
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(floats.as_flattened())
        {
            *bytes = v.to_le_bytes();
        }
        self.data.extend_from_slice(&quad);
    }

    /// A rounded rectangle (canvas pixels) with an inside border (`border` 0: none).
    pub fn fill(
        &mut self,
        rect: [f32; 4],
        radius: f32,
        color: Color,
        border: f32,
        border_color: Color,
    ) {
        self.push(
            rect,
            [0.0; 4],
            color,
            border_color,
            [radius, border, 0.0, 0.0],
        );
    }

    /// A glass panel: the blurred picture under `tint` with a border of `border` pixels, and round it (in the
    /// same quad, so nothing is blended under the panel) its shadow: blurred by `blur` pixels, `drop` pixels down,
    /// at `shade` alpha.
    #[allow(clippy::too_many_arguments)]
    pub fn glass(
        &mut self,
        rect: [f32; 4],
        radius: f32,
        tint: Color,
        border: f32,
        border_color: Color,
        blur: f32,
        drop: f32,
        shade: f32,
    ) {
        let [x, y, w, h] = rect;
        let reach = blur + drop;
        let grown = [x - reach, y - reach, w + 2.0 * reach, h + 2.0 * reach];
        self.push(
            grown,
            [reach, drop, shade, 0.0],
            tint,
            border_color,
            [radius, border, 2.0, blur],
        );
    }

    /// A soft shadow of the box `rect`, blurred by `blur` pixels.
    pub fn shadow(&mut self, rect: [f32; 4], radius: f32, blur: f32, color: Color) {
        let [x, y, w, h] = rect;
        let grown = [x - blur, y - blur, w + 2.0 * blur, h + 2.0 * blur];
        self.push(grown, [0.0; 4], color, [0.0; 4], [radius, 0.0, 3.0, blur]);
    }

    /// A glyph whose pen is at (`x`, `y`) canvas pixels.
    pub fn glyph(&mut self, x: i32, y: i32, slot: Slot, color: Color) {
        let (w, h) = (f32::from(slot.w), f32::from(slot.h));
        let (u, v) = (f32::from(slot.x), f32::from(slot.y));
        let rect = [
            (x + i32::from(slot.left)) as f32,
            (y - i32::from(slot.top)) as f32,
            w,
            h,
        ];
        self.push(
            rect,
            [u, v, u + w, v + h],
            color,
            [0.0; 4],
            [0.0, 0.0, 1.0, 0.0],
        );
    }
}

/// A glyph's place in the atlas and its box from the pen (`top` upwards).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slot {
    x: u16,
    y: u16,
    w: u16,
    h: u16,
    left: i16,
    top: i16,
}

/// The glyph atlas: shelves filled from the left, a texel between glyphs. Full: emptied, and `epoch` says so (a
/// list built across it is built again).
#[derive(Default)]
pub struct Atlas {
    slots: HashMap<CacheKey, Option<Slot>>,
    /// The open shelf's top and height, and the pen along it.
    shelf: (u32, u32),
    pen: u32,
    /// Rasterised, not uploaded yet.
    pending: Vec<(Slot, Vec<u8>)>,
    pub epoch: u32,
    /// Glyphs rasterised so far, for the frame's numbers.
    pub rasterised: u64,
}

impl Atlas {
    /// The glyph's slot, rasterised on first use (None: no ink).
    pub fn slot(&mut self, text: &mut Text, key: CacheKey) -> Option<Slot> {
        if let Some(kept) = self.slots.get(&key) {
            return *kept;
        }
        let slot = text.raster(key).and_then(|mask| {
            self.rasterised += 1;
            let (w, h) = (mask.width, mask.height);
            if w + 1 > ATLAS || h + 1 > ATLAS {
                return None;
            }
            if self.pen + w + 1 > ATLAS {
                self.shelf = (self.shelf.0 + self.shelf.1 + 1, 0);
                self.pen = 0;
            }
            if self.shelf.0 + h + 1 > ATLAS {
                *self = Atlas {
                    epoch: self.epoch + 1,
                    rasterised: self.rasterised,
                    ..Atlas::default()
                };
            }
            let slot = Slot {
                x: self.pen as u16,
                y: self.shelf.0 as u16,
                w: w as u16,
                h: h as u16,
                left: mask.left as i16,
                top: mask.top as i16,
            };
            self.pen += w + 1;
            self.shelf.1 = self.shelf.1.max(h);
            self.pending.push((slot, mask.data));
            Some(slot)
        });
        self.slots.insert(key, slot);
        slot
    }
}

/// The laid-out `tree` as quads in `list`, at `scale` device pixels a CSS pixel.
pub fn draw(list: &mut List, tree: &Tree, text: &mut Text, atlas: &mut Atlas, scale: f32) {
    let epoch = atlas.epoch;
    build(list, tree, text, atlas, scale);
    if atlas.epoch != epoch {
        // The atlas was emptied on the way: the quads before that point at glyphs that went.
        build(list, tree, text, atlas, scale);
    }
}

fn build(list: &mut List, tree: &Tree, text: &mut Text, atlas: &mut Atlas, scale: f32) {
    list.clear();
    for (node, [x, y, w, h], element) in tree.placed() {
        // Boxes end on device pixels.
        let (left, top) = ((x * scale).round(), (y * scale).round());
        let rect = [
            left,
            top,
            ((x + w) * scale).round() - left,
            ((y + h) * scale).round() - top,
        ];
        match element.look {
            Look::None => {}
            Look::Fill {
                color,
                radius,
                border,
                border_color,
            } => {
                list.fill(rect, radius * scale, color, border * scale, border_color);
            }
            Look::Glass { radius } => list.glass(
                rect,
                radius * scale,
                GLASS_TINT,
                scale.round().max(1.0),
                GLASS_BORDER,
                SHADOW_BLUR * scale,
                SHADOW_DROP * scale,
                SHADOW_ALPHA,
            ),
        }
        let Some(label) = element.label.as_ref().filter(|l| !l.hidden) else {
            continue;
        };
        let (inner, width) = tree.content(node);
        let shaped = text.shape(&label.text, label.style, label.wrap.then_some(width));
        let pen_x = (x + inner[0]) * scale;
        for (glyph, baseline) in &shaped.glyphs {
            // The baseline sits on a device pixel, the pen at a quarter of one along the line.
            let pen_y = ((y + inner[1] + baseline) * scale).round();
            let placed = glyph.physical((pen_x, pen_y), scale);
            if let Some(slot) = atlas.slot(text, placed.cache_key) {
                list.glyph(placed.x, placed.y, slot, label.color);
            }
        }
    }
}

/// The uniform block of both shaders: the target's size, a step, a sigma (32 bytes).
fn uniform(size: (u32, u32), dir: [f32; 2], sigma: f32) -> [u8; 32] {
    let mut bytes = [0; 32];
    let floats = [size.0 as f32, size.1 as f32, dir[0], dir[1], sigma];
    for (slot, v) in bytes.as_chunks_mut::<4>().0.iter_mut().zip(floats) {
        *slot = v.to_le_bytes();
    }
    bytes
}

fn texture(
    device: &wgpu::Device,
    label: &str,
    (width, height): (u32, u32),
    format: wgpu::TextureFormat,
    usage: wgpu::TextureUsages,
) -> (wgpu::Texture, wgpu::TextureView) {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
    });
    let view = texture.create_view(&Default::default());
    (texture, view)
}

/// What depends on the canvas' and the picture's sizes.
struct Sized {
    canvas: (u32, u32),
    render: (u32, u32),
    sigma: f32,
    kept: wgpu::TextureView,
    /// The quarter-size pair: the glass copy ends in the first.
    quarter: [wgpu::TextureView; 2],
    scene: wgpu::BindGroup,
    down: wgpu::BindGroup,
    blur: [wgpu::BindGroup; 2],
    compose: wgpu::BindGroup,
    ui: wgpu::BindGroup,
    /// Bytes of the kept picture and the quarter pair.
    bytes: f64,
}

/// The interface's GPU side: five pipelines, the atlas' texture, the instance buffer, and the sized targets.
pub struct Painter {
    scene: wgpu::RenderPipeline,
    down: wgpu::RenderPipeline,
    blur: wgpu::RenderPipeline,
    compose: wgpu::RenderPipeline,
    ui: wgpu::RenderPipeline,
    sampler: wgpu::Sampler,
    atlas: wgpu::Texture,
    atlas_view: wgpu::TextureView,
    /// One uniform block a use: the canvas, the picture, the downsample, the blur's two axes.
    blocks: [wgpu::Buffer; 5],
    instances: wgpu::Buffer,
    capacity: u64,
    uploaded: u64,
    sized: Option<Sized>,
    /// Glyph uploads in the last frame, for its numbers.
    pub uploads: u32,
}

const HDR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const COPY: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

impl Painter {
    /// The pipelines, made off the thread where the browser can (the carried patch), all at once. `copy`: pass 14
    /// copies the picture instead of composing it (the measure of a kept composed picture, 2.1 pass 13).
    pub async fn new(gpu: &Gpu, copy: bool) -> Painter {
        let device = &gpu.device;
        let module = |label, source: &str| {
            device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(label),
                source: wgpu::ShaderSource::Wgsl(source.into()),
            })
        };
        let back = module("backdrop", include_str!("backdrop.wgsl"));
        let quads = module("ui", include_str!("ui.wgsl"));
        let full = |label, entry, format: wgpu::TextureFormat| {
            device.create_render_pipeline_async(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: None,
                vertex: wgpu::VertexState {
                    module: &back,
                    entry_point: Some("full"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &back,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets: &[Some(format.into())],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let attributes = wgpu::vertex_attr_array![
            0 => Float32x4, 1 => Float32x4, 2 => Float32x4, 3 => Float32x4, 4 => Float32x4
        ];
        let ui = device.create_render_pipeline_async(&wgpu::RenderPipelineDescriptor {
            label: Some("ui"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &quads,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: QUAD as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &attributes,
                })],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleStrip,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &quads,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: gpu.format,
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        // (Every creation is under way before the first is awaited.)
        let (scene, down, blur, compose) = (
            full("ui scene stand-in", "scene", HDR),
            full("glass down", "down", COPY),
            full("glass blur", "blur", COPY),
            full(
                "present compose",
                if copy { "copy" } else { "compose" },
                gpu.format,
            ),
        );
        let (scene, down, blur, compose, ui) =
            (scene.await, down.await, blur.await, compose.await, ui.await);
        let (atlas, atlas_view) = texture(
            device,
            "glyph atlas",
            (ATLAS, ATLAS),
            wgpu::TextureFormat::R8Unorm,
            wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        );
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("ui linear"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let block = |label| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: 32,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let capacity = 1024 * QUAD as u64;
        Painter {
            scene,
            down,
            blur,
            compose,
            ui,
            sampler,
            atlas,
            atlas_view,
            blocks: [
                "ui canvas",
                "ui picture",
                "glass down",
                "glass across",
                "glass along",
            ]
            .map(block),
            instances: Self::instance_buffer(device, capacity),
            capacity,
            uploaded: 0,
            sized: None,
            uploads: 0,
        }
    }

    fn instance_buffer(device: &wgpu::Device, size: u64) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ui quads"),
            size,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    /// Texture and buffer bytes held: the atlas, the instance buffer, the kept picture and the glass pair.
    pub fn bytes(&self) -> f64 {
        f64::from(ATLAS * ATLAS)
            + self.capacity as f64
            + self.sized.as_ref().map_or(0.0, |s| s.bytes)
    }

    /// The targets for a canvas of `gpu.size()`, a picture of `render` pixels and a glass blur of `blur` canvas
    /// pixels, made again when one of them changed.
    fn size(&mut self, gpu: &Gpu, render: (u32, u32), blur: f32) {
        let canvas = gpu.size();
        // The blur in the quarter copy's texels.
        let sigma = (blur * render.1 as f32 / canvas.1 as f32 / 4.0).max(0.5);
        if self
            .sized
            .as_ref()
            .is_some_and(|s| (s.canvas, s.render, s.sigma) == (canvas, render, sigma))
        {
            return;
        }
        let device = &gpu.device;
        let quarter = (render.0.div_ceil(4), render.1.div_ceil(4));
        let target = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING;
        let kept = texture(device, "kept picture (stand-in)", render, HDR, target).1;
        let pair = [
            texture(device, "glass copy", quarter, COPY, target).1,
            texture(device, "glass blur", quarter, COPY, target).1,
        ];
        let (rw, rh) = (render.0 as f32, render.1 as f32);
        let (qw, qh) = (quarter.0 as f32, quarter.1 as f32);
        let blocks = [
            uniform(canvas, [0.0; 2], 0.0),
            uniform(render, [0.0; 2], 0.0),
            uniform(quarter, [1.0 / rw, 1.0 / rh], 0.0),
            uniform(quarter, [1.0 / qw, 0.0], sigma),
            uniform(quarter, [0.0, 1.0 / qh], sigma),
        ];
        for (buffer, bytes) in self.blocks.iter().zip(blocks) {
            gpu.queue.write_buffer(buffer, 0, &bytes);
        }
        let group =
            |label, pipeline: &wgpu::RenderPipeline, entries: &[(u32, wgpu::BindingResource)]| {
                device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some(label),
                    layout: &pipeline.get_bind_group_layout(0),
                    entries: &entries
                        .iter()
                        .map(|(binding, resource)| wgpu::BindGroupEntry {
                            binding: *binding,
                            resource: resource.clone(),
                        })
                        .collect::<Vec<_>>(),
                })
            };
        let block = |i: usize| self.blocks[i].as_entire_binding();
        let view = wgpu::BindingResource::TextureView;
        let sampler = || wgpu::BindingResource::Sampler(&self.sampler);
        self.sized = Some(Sized {
            canvas,
            render,
            sigma,
            scene: group("ui scene", &self.scene, &[(0, block(1))]),
            down: group(
                "glass down",
                &self.down,
                &[(0, block(2)), (1, view(&kept)), (2, sampler())],
            ),
            blur: [
                group(
                    "glass across",
                    &self.blur,
                    &[(0, block(3)), (1, view(&pair[0])), (2, sampler())],
                ),
                group(
                    "glass along",
                    &self.blur,
                    &[(0, block(4)), (1, view(&pair[1])), (2, sampler())],
                ),
            ],
            compose: group(
                "compose",
                &self.compose,
                &[(1, view(&kept)), (2, sampler())],
            ),
            ui: group(
                "ui",
                &self.ui,
                &[
                    (0, block(0)),
                    (1, view(&self.atlas_view)),
                    (2, sampler()),
                    (3, view(&pair[0])),
                ],
            ),
            bytes: f64::from(render.0 * render.1) * 8.0 + f64::from(quarter.0 * quarter.1) * 8.0,
            kept,
            quarter: pair,
        });
    }

    /// A scene frame's part: the stand-in picture of `render` pixels drawn and kept, then its quarter-size copy
    /// composed and blurred by `blur` canvas pixels for the glass (three small passes). Nothing on an
    /// interface-only frame: the picture and its copy are as they were.
    pub fn backdrop(&mut self, frame: &mut Frame, render: (u32, u32), blur: f32) {
        self.size(frame.gpu, render, blur);
        if frame.kind != Kind::Scene {
            return;
        }
        let Some(sized) = &self.sized else {
            return;
        };
        let steps = [
            ("scene", &sized.kept, &self.scene, &sized.scene),
            ("glass-down", &sized.quarter[0], &self.down, &sized.down),
            (
                "glass-across",
                &sized.quarter[1],
                &self.blur,
                &sized.blur[0],
            ),
            ("glass-along", &sized.quarter[0], &self.blur, &sized.blur[1]),
        ];
        for (name, target, pipeline, group) in steps {
            let onto = onto(target);
            let mut pass = frame.pass(name, color_pass(&onto));
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, group, &[]);
            pass.draw(0..3, 0..1);
            drop(pass);
            frame.drew(1);
        }
    }

    /// Pass 14: the kept picture composed and scaled onto the canvas, then `list`'s quads in one draw. New glyphs
    /// of `atlas` and a changed list are uploaded first.
    pub fn present(&mut self, frame: &mut Frame, list: &List, atlas: &mut Atlas) {
        if self.sized.is_none() {
            self.size(frame.gpu, frame.gpu.size(), GLASS_BLUR);
        }
        let Some(sized) = &self.sized else {
            return;
        };
        self.uploads = atlas.pending.len() as u32;
        for (slot, data) in atlas.pending.drain(..) {
            frame.gpu.queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &self.atlas,
                    mip_level: 0,
                    origin: wgpu::Origin3d {
                        x: u32::from(slot.x),
                        y: u32::from(slot.y),
                        z: 0,
                    },
                    aspect: wgpu::TextureAspect::All,
                },
                &data,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(u32::from(slot.w)),
                    rows_per_image: None,
                },
                wgpu::Extent3d {
                    width: u32::from(slot.w),
                    height: u32::from(slot.h),
                    depth_or_array_layers: 1,
                },
            );
        }
        if self.uploaded != list.serial && !list.is_empty() {
            if list.data.len() as u64 > self.capacity {
                self.capacity = (list.data.len() as u64).next_power_of_two();
                self.instances = Self::instance_buffer(&frame.gpu.device, self.capacity);
            }
            frame.write(&self.instances, 0, &list.data);
            self.uploaded = list.serial;
        }
        let quads = list.len();
        let onto = onto(frame.view);
        let mut pass = frame.pass("present", color_pass(&onto));
        pass.set_pipeline(&self.compose);
        pass.set_bind_group(0, &sized.compose, &[]);
        pass.draw(0..3, 0..1);
        if quads > 0 {
            pass.set_pipeline(&self.ui);
            pass.set_bind_group(0, &sized.ui, &[]);
            pass.set_vertex_buffer(0, self.instances.slice(..list.data.len() as u64));
            pass.draw(0..4, 0..quads);
        }
        drop(pass);
        frame.drew(1 + u32::from(quads > 0));
    }
}

/// `view` as a pass' one target (every texel is written: nothing is loaded).
fn onto(view: &wgpu::TextureView) -> [Option<wgpu::RenderPassColorAttachment<'_>>; 1] {
    [Some(wgpu::RenderPassColorAttachment {
        view,
        depth_slice: None,
        resolve_target: None,
        ops: wgpu::Operations {
            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
            store: wgpu::StoreOp::Store,
        },
    })]
}

fn color_pass<'a>(
    onto: &'a [Option<wgpu::RenderPassColorAttachment<'a>>],
) -> wgpu::RenderPassDescriptor<'a> {
    wgpu::RenderPassDescriptor {
        color_attachments: onto,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests;
