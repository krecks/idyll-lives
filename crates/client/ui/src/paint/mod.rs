//! Painting: the interface as one list of quads drawn in the present
//! pass, over the kept picture composed onto the canvas.
//!
//! - `List`: the quads (80 bytes each) in paint order, in runs that share a clip window and an image: rounded
//!   rectangles with an inside border and their shadow in the same quad, glass, gradients, glyphs and drawings'
//!   masks from the atlas, parts of images, arcs.
//! - `Atlas`: the glyphs and masks rasterised so far in one 2048² `r8unorm` texture; new ones are uploaded before
//!   the pass, at most `budget` new ones a frame (the rest the frame after: no hitch on a panel's first show).
//! - `draw`: a placed `layout::Tree` into a list, at the device's pixels (boxes and baselines snapped to them).
//! - `Painter`: the GPU side. `backdrop` (scene frames) draws the stand-in picture and blurs its quarter-size
//!   copy; `present` (every drawn frame) is pass 14: the kept picture composed and scaled to the canvas, then the
//!   quads. An interface-only frame is `present` alone. `upload` and `quads` are `present`'s two halves, for a
//!   pass somebody else opened.
//!
//! The kept picture is a stand-in drawn here until the renderer's own present pass takes the quads
//! (`Post::finish`): the glass copy and pass 14 read it the way they will read the real one.

use crate::kit::path::Drawings;
use crate::layout::{Flow, Look, Paint, Placed, Tree, clipped, sense};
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

/// `color` at `opacity` of its alpha.
pub fn faded(color: Color, opacity: f32) -> Color {
    [color[0], color[1], color[2], color[3] * opacity]
}

/// The glass' blur in CSS pixels (the theme's `--glass-blur`) and its border's width.
pub const GLASS_BLUR: f32 = 20.0;

/// A quad's bytes: rectangle, atlas box, colour, border colour, (radius, border width, kind, blur).
const QUAD: usize = 80;
/// The atlas' side in texels.
pub const ATLAS: u32 = 2048;
/// What a drawing's mask takes of a frame's glyph budget.
const MASK_COST: u32 = 8;
/// A scroll bar's width and its distance from the box's edge, in interface pixels.
pub const BAR: f32 = 6.0;
const BAR_EDGE: f32 = 3.0;
const BAR_COLOR: Color = rgb(0x1d2230, 0.28);
/// A scroll bar shows this long after its area last scrolled, the last `BAR_FADE` of it fading (ms); at rest
/// a subtle thumb (`BAR_REST`) stays visible whenever content overflows.
pub const BAR_SHOWN: f64 = 1000.0;
const BAR_FADE: f64 = 200.0;
const BAR_REST: f32 = 0.35;

/// Quads that share a clip window (left, top, width, height in canvas pixels; None: the canvas) and an image
/// (0: none).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Run {
    pub clip: Option<[u32; 4]>,
    pub image: u32,
    pub start: u32,
    pub end: u32,
}

/// The interface's quads in paint order, as the instance buffer holds them.
#[derive(Default)]
pub struct List {
    data: Vec<u8>,
    runs: Vec<Run>,
    /// What the next quad is clipped to, and the image it reads.
    clip: Option<[u32; 4]>,
    image: u32,
    /// Counts every rebuild: the painter uploads a list once.
    serial: u64,
    /// A quad reads the glass' blurred picture.
    pub glass: bool,
}

impl List {
    pub fn clear(&mut self) {
        self.data.clear();
        self.runs.clear();
        self.clip = None;
        self.image = 0;
        self.serial += 1;
        self.glass = false;
    }

    /// Quads in the list.
    pub fn len(&self) -> u32 {
        (self.data.len() / QUAD) as u32
    }

    pub fn is_empty(&self) -> bool {
        self.data.is_empty()
    }

    pub fn runs(&self) -> &[Run] {
        &self.runs
    }

    fn push(
        &mut self,
        rect: [f32; 4],
        uv: [f32; 4],
        color: Color,
        border: Color,
        params: [f32; 4],
    ) {
        let at = self.len();
        match self.runs.last_mut() {
            Some(run) if (run.clip, run.image) == (self.clip, self.image) => run.end = at + 1,
            _ => self.runs.push(Run {
                clip: self.clip,
                image: self.image,
                start: at,
                end: at + 1,
            }),
        }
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

    /// A box (canvas pixels) as `look` says, at `opacity`, `scale` canvas pixels an interface pixel: a rounded
    /// rectangle with an inside border and, round it in the same quad (so nothing is blended under the box), its
    /// shadow. `kind` 0 fills it with the look's colour, 2 with the blurred picture under that colour.
    fn boxed(&mut self, rect: [f32; 4], look: &Look, kind: f32, opacity: f32, scale: f32) {
        let [x, y, w, h] = rect;
        let shadow = look.shadow;
        let (blur, drop) = (shadow.blur * scale, shadow.drop * scale);
        let radius = rounding(look.radius * scale, rect);
        let reach = if shadow.blur > 0.0 { blur + drop } else { 0.0 };
        self.push(
            [x - reach, y - reach, w + 2.0 * reach, h + 2.0 * reach],
            [reach, drop, shadow.alpha * opacity, opacity],
            look.color,
            look.border_color,
            // (A border is at least a device pixel wide.)
            [
                radius,
                if look.border > 0.0 {
                    (look.border * scale).round().max(1.0)
                } else {
                    0.0
                },
                kind,
                blur,
            ],
        );
    }

    /// A glyph or a mask whose pen is at (`x`, `y`) canvas pixels.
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

/// A glyph's or a mask's place in the atlas and its box from the pen (`top` upwards).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slot {
    x: u16,
    y: u16,
    w: u16,
    h: u16,
    left: i16,
    top: i16,
}

/// The atlas: shelves filled from the left, a texel between entries. Full: emptied, and `epoch` says so (a list
/// built across it is built again).
pub struct Atlas {
    slots: HashMap<CacheKey, Option<Slot>>,
    /// Drawings' masks by (drawing, width, height in device pixels).
    masks: HashMap<(u32, u16, u16), Option<Slot>>,
    /// The open shelf's top and height, and the pen along it.
    shelf: (u32, u32),
    pen: u32,
    /// Rasterised, not uploaded yet.
    pending: Vec<(Slot, Vec<u8>)>,
    pub epoch: u32,
    /// Glyphs and masks rasterised so far, for the frame's numbers.
    pub rasterised: u64,
    /// New glyphs a build may still rasterise (`start` gives a frame's worth).
    budget: u32,
    /// The last build left glyphs out for want of budget: it is built again next frame.
    pub starved: bool,
}

impl Default for Atlas {
    fn default() -> Atlas {
        Atlas {
            slots: HashMap::new(),
            masks: HashMap::new(),
            shelf: (0, 0),
            pen: 0,
            pending: Vec::new(),
            epoch: 0,
            rasterised: 0,
            budget: u32::MAX,
            starved: false,
        }
    }
}

impl Atlas {
    /// A build begins: it may rasterise `budget` new glyphs (the rest are left out and `starved` says so).
    pub fn start(&mut self, budget: u32) {
        self.budget = budget;
        self.starved = false;
    }

    /// Room for a mask of `w` × `h` texels (None: larger than the atlas). A full atlas is emptied first.
    fn place(
        &mut self,
        (w, h): (u32, u32),
        (left, top): (i32, i32),
        data: Vec<u8>,
    ) -> Option<Slot> {
        self.rasterised += 1;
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
                budget: self.budget,
                starved: self.starved,
                ..Atlas::default()
            };
        }
        let slot = Slot {
            x: self.pen as u16,
            y: self.shelf.0 as u16,
            w: w as u16,
            h: h as u16,
            left: left as i16,
            top: top as i16,
        };
        self.pen += w + 1;
        self.shelf.1 = self.shelf.1.max(h);
        self.pending.push((slot, data));
        Some(slot)
    }

    /// The glyph's slot, rasterised on first use (None: no ink, or no budget left this frame).
    pub fn slot(&mut self, text: &mut Text, key: CacheKey) -> Option<Slot> {
        if let Some(kept) = self.slots.get(&key) {
            return *kept;
        }
        if self.budget == 0 {
            self.starved = true;
            return None;
        }
        self.budget -= 1;
        let slot = text
            .raster(key)
            .and_then(|m| self.place((m.width, m.height), (m.left, m.top), m.data));
        self.slots.insert(key, slot);
        slot
    }

    /// The slot of drawing `id`'s mask at `w` × `h` device pixels, rasterised on first use.
    pub fn mask(&mut self, drawings: &Drawings, id: u32, w: u32, h: u32) -> Option<Slot> {
        let key = (id, w as u16, h as u16);
        if let Some(kept) = self.masks.get(&key) {
            return *kept;
        }
        // (A drawing takes several glyphs' time.)
        if self.budget < MASK_COST {
            self.starved = true;
            return None;
        }
        self.budget -= MASK_COST;
        let slot = drawings
            .get(id)
            .filter(|_| w > 0 && h > 0)
            .and_then(|d| self.place((w, h), (0, h as i32), d.mask(w, h)));
        self.masks.insert(key, slot);
        slot
    }
}

/// What `draw` reads beside the tree.
pub struct Scene<'a> {
    pub text: &'a mut Text,
    pub atlas: &'a mut Atlas,
    pub drawings: &'a Drawings,
    /// Device pixels an interface pixel (the pixel ratio times the interface's scale).
    pub scale: f32,
    /// The element with the keyboard's focus, shown by a ring in this colour.
    pub ring: Option<(taffy::NodeId, Color)>,
    /// Glass reads the blurred picture (off, the `noglass` switch: its tint alone lies over the picture).
    pub glass: bool,
    /// The scroll areas (element ids) scrolled within `BAR_SHOWN`, and how long ago (ms): only theirs show a bar.
    pub bars: &'a [(u64, f64)],
}

/// The placed `tree` as quads in `list`.
pub fn draw(list: &mut List, tree: &Tree, scene: &mut Scene) {
    let epoch = scene.atlas.epoch;
    build(list, tree, scene);
    if scene.atlas.epoch != epoch {
        // The atlas was emptied on the way: the quads before that point at glyphs that went.
        build(list, tree, scene);
    }
}

/// A corner's radius in a box: at most half the box's shorter side (a pill's 999).
fn rounding(radius: f32, [_, _, w, h]: [f32; 4]) -> f32 {
    radius.min(w.min(h) / 2.0)
}

/// A rectangle in interface pixels on the device's pixels (its edges snapped).
/// A mountain's ghost's lines (`kit::ghost`), `scale` canvas pixels an interface pixel: a quad round each segment
/// (kind 8), its ends in `uv`, the line's width and the shadow's blur in canvas pixels, whether it begins or ends its
/// line (its round cap drawn there; elsewhere the next segment goes on).
fn ghost_lines(list: &mut List, ghost: &crate::kit::ghost::Lines, color: Color, scale: f32) {
    use crate::kit::ghost::{BLUR, SHADOW, WIDTH};
    let px = ghost.css * scale;
    let (width, blur) = (WIDTH * px, BLUR * px);
    let reach = width / 2.0 + 3.0 * blur + 1.0;
    for line in &ghost.lines {
        let n = line.len() - 1;
        for (k, pair) in line.windows(2).enumerate() {
            let [a, b] = [pair[0], pair[1]].map(|p| p.map(|v| v * scale));
            let (x0, y0) = (a[0].min(b[0]) - reach, a[1].min(b[1]) - reach);
            let (x1, y1) = (a[0].max(b[0]) + reach, a[1].max(b[1]) + reach);
            let ends = f32::from(u8::from(k == 0)) + 2.0 * f32::from(u8::from(k == n - 1));
            list.push(
                [x0, y0, x1 - x0, y1 - y0],
                [a[0], a[1], b[0], b[1]],
                color,
                SHADOW,
                [width, ends, 8.0, blur],
            );
        }
    }
}

fn snapped([x, y, w, h]: [f32; 4], scale: f32) -> [f32; 4] {
    let (left, top) = ((x * scale).round(), (y * scale).round());
    [
        left,
        top,
        ((x + w) * scale).round() - left,
        ((y + h) * scale).round() - top,
    ]
}

fn bar_axis(
    origin: f32,
    span: f32,
    cross_end: f32,
    overflow: f32,
    scroll: f32,
    vertical: bool,
) -> Option<[f32; 4]> {
    if overflow <= 0.0 || span <= 2.0 * BAR_EDGE {
        return None;
    }
    let track = span - 2.0 * BAR_EDGE;
    let length = (track * span / (span + overflow)).max(24.0).min(track);
    let at = (track - length) * (scroll / overflow).clamp(0.0, 1.0);
    Some(if vertical {
        [
            cross_end - BAR - BAR_EDGE,
            origin + BAR_EDGE + at,
            BAR,
            length,
        ]
    } else {
        [
            origin + BAR_EDGE + at,
            cross_end - BAR - BAR_EDGE,
            length,
            BAR,
        ]
    })
}

/// Where a scroll area's vertical bar is (interface pixels): the box, how far its content overflows, how far it is
/// scrolled. None when nothing overflows.
pub fn bar(rect: [f32; 4], overflow: f32, scroll: f32) -> Option<[f32; 4]> {
    bar_axis(rect[1], rect[3], rect[0] + rect[2], overflow, scroll, true)
}

/// Where a scroll area's horizontal bar is (interface pixels): None when nothing overflows horizontally.
pub fn bar_x(rect: [f32; 4], overflow: f32, scroll: f32) -> Option<[f32; 4]> {
    bar_axis(rect[0], rect[2], rect[1] + rect[3], overflow, scroll, false)
}

fn build(list: &mut List, tree: &Tree, scene: &mut Scene) {
    list.clear();
    let scale = scene.scale;
    let canvas = tree.size();
    // (Scroll bars lie over what their box holds: each is drawn when the walk leaves the box.)
    // (Each: the walk's place where it is drawn, its clip window, its rectangle, its opacity.)
    type Bar = (u32, Option<[u32; 4]>, [f32; 4], f32);
    let mut bars: Vec<Bar> = Vec::new();
    let mut ring = None;
    let window = |clip: [f32; 4]| -> Option<[u32; 4]> {
        (clip != [0.0, 0.0, canvas[0], canvas[1]])
            .then(|| snapped(clip, scale).map(|v| v.max(0.0) as u32))
    };
    for (i, (placed, element)) in tree.placed().enumerate() {
        while let Some((_, clip, rect, shown)) = bars.pop_if(|(end, ..)| *end <= i as u32) {
            list.clip = clip;
            list.image = 0;
            list.boxed(rect, &Look::fill(BAR_COLOR, BAR), 0.0, shown, scale);
        }
        let Placed {
            rect: at, opacity, ..
        } = *placed;
        let [x, y, ..] = at;
        // (The shadow reaches past the box: what is wholly outside its window with it is left out.)
        let reach = element.look.shadow.blur + element.look.shadow.drop;
        let grown = [
            at[0] - reach,
            at[1] - reach,
            at[2] + 2.0 * reach,
            at[3] + 2.0 * reach,
        ];
        let seen = clipped(grown, placed.clip);
        if opacity <= 0.0 || seen[2] <= 0.0 || seen[3] <= 0.0 {
            continue;
        }
        list.clip = window(placed.clip);
        list.image = 0;
        let rect = snapped(at, scale);
        let look = &element.look;
        let color = faded(look.color, opacity);
        match look.paint {
            Paint::None if look.border > 0.0 => list.boxed(rect, look, 0.0, opacity, scale),
            Paint::None => {}
            Paint::Solid => list.boxed(rect, look, 0.0, opacity, scale),
            Paint::Glass if scene.glass => {
                list.glass = true;
                list.boxed(rect, look, 2.0, opacity, scale);
            }
            Paint::Glass => list.boxed(rect, look, 0.0, opacity, scale),
            Paint::Linear { to, angle } => {
                let (sin, cos) = angle.to_radians().sin_cos();
                list.push(
                    rect,
                    [sin, -cos, 0.0, 0.0],
                    color,
                    faded(to, opacity),
                    [rounding(look.radius * scale, rect), 0.0, 4.0, 0.0],
                );
            }
            Paint::Radial { to } => list.push(
                rect,
                [0.0; 4],
                color,
                faded(to, opacity),
                [rounding(look.radius * scale, rect), 0.0, 5.0, 0.0],
            ),
            Paint::RadialSides { to, mid } => list.push(
                rect,
                [1.0, mid, 0.0, 0.0],
                color,
                faded(to, opacity),
                [rounding(look.radius * scale, rect), 0.0, 5.0, 0.0],
            ),
            Paint::Mask(id) => {
                let slot = scene
                    .atlas
                    .mask(scene.drawings, id, rect[2] as u32, rect[3] as u32);
                if let Some(slot) = slot {
                    list.glyph(rect[0] as i32, (rect[1] + rect[3]) as i32, slot, color);
                }
            }
            Paint::Image { id, uv } => {
                list.image = id;
                list.push(
                    rect,
                    uv,
                    color,
                    [0.0; 4],
                    [rounding(look.radius * scale, rect), 0.0, 6.0, 0.0],
                );
                list.image = 0;
            }
            Paint::Arc {
                start,
                sweep,
                width,
            } => list.push(
                rect,
                [start + placed.turn, sweep, width * scale, 0.0],
                color,
                [0.0; 4],
                [0.0, 0.0, 7.0, 0.0],
            ),
            Paint::Ghost => ghost_lines(list, &scene.drawings.ghost, color, scale),
        }
        if element.clip && element.sense & sense::WHEEL != 0 {
            let shown = scene.bars.iter().find(|(id, _)| *id == element.id);
            let alpha = match shown {
                Some((_, ago)) => ((BAR_SHOWN - ago) / BAR_FADE).clamp(0.0, 1.0) as f32,
                None => BAR_REST,
            };
            let overflow = tree.overflow(placed.node);
            let clip_box = window(clipped(at, placed.clip));
            for b_rect in [
                bar(at, overflow[1], element.scroll[1]),
                bar_x(at, overflow[0], element.scroll[0]),
            ]
            .into_iter()
            .flatten()
            {
                bars.push((placed.end, clip_box, snapped(b_rect, scale), alpha));
            }
        }
        if scene.ring.is_some_and(|(node, _)| node == placed.node) {
            ring = Some((list.clip, rect, look.radius));
        }
        let Some(label) = element.label.as_ref().filter(|l| !l.hidden) else {
            continue;
        };
        let (inner, width) = tree.content(placed.node);
        let shaped = scene.text.shape(
            &label.text,
            label.style,
            // (Its box's two edges were rounded to whole pixels after its words were set in it, each by up to half a
            // pixel: they are set again no narrower than they were, so no word goes to another line or loses letters.)
            (label.flow != Flow::Line).then_some(width + 1.0),
            label.flow,
        );
        let pen_x = (x + inner[0] + (width - shaped.width).max(0.0) * label.align) * scale;
        let ink = faded(label.color, opacity);
        for (glyph, baseline) in &shaped.glyphs {
            // The baseline sits on a device pixel, the pen at a quarter of one along the line.
            let pen_y = ((y + inner[1] + baseline) * scale).round();
            let placed = glyph.physical((pen_x, pen_y), scale);
            if let Some(slot) = scene.atlas.slot(scene.text, placed.cache_key) {
                list.glyph(placed.x, placed.y, slot, ink);
            }
        }
    }
    for (_, clip, rect, shown) in bars.into_iter().rev() {
        list.clip = clip;
        list.boxed(rect, &Look::fill(BAR_COLOR, BAR), 0.0, shown, scale);
    }
    // The focus ring: 2 px of the accent, 2 px off the box, over everything in the box's window.
    if let (Some((clip, [x, y, w, h], radius)), Some((_, color))) = (ring, scene.ring) {
        let off = (4.0 * scale).round();
        list.clip = clip;
        list.image = 0;
        let look = Look {
            radius: radius + 4.0,
            ..Look::NONE.border(2.0, color)
        };
        list.boxed(
            [x - off, y - off, w + 2.0 * off, h + 2.0 * off],
            &look,
            0.0,
            1.0,
            scale,
        );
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
        texture_binding_view_dimension: None,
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
    /// The images quads read (`Paint::Image`), by id; 0 is plain white, bound where a run reads none.
    images: HashMap<u32, wgpu::BindGroup>,
    /// Glyph uploads in the last frame, for its numbers.
    pub uploads: u32,
    /// The picture under the interface is drawn by someone else (the game's, through `glass`): no stand-in kept.
    outside: bool,
    /// The glass' copy is of the picture kept now.
    copied: bool,
}

const HDR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

impl Painter {
    /// The pipelines, all at once. `copy`: pass 14 copies the picture instead of composing it (the measure of a kept
    /// composed picture, 2.1 pass 13).
    pub fn new(gpu: &Gpu, copy: bool) -> Painter {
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
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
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
        let ui = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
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
        let (scene, down, blur, compose) = (
            full("ui scene stand-in", "scene", HDR),
            full("glass down", "down", gpu.format),
            full("glass blur", "blur", gpu.format),
            full(
                "present compose",
                if copy { "copy" } else { "compose" },
                gpu.format,
            ),
        );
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
        let mut painter = Painter {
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
            images: HashMap::new(),
            uploads: 0,
            outside: false,
            copied: false,
        };
        painter.set_pixels(gpu, 0, 1, 1, &[255; 4]);
        painter
    }

    /// Image `id` (never 0) is `view` from now on: a portrait, a thumbnail, a turntable's frame. Its texels hold
    /// colour times alpha.
    pub fn set_image(&mut self, gpu: &Gpu, id: u32, view: &wgpu::TextureView) {
        let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("ui image"),
            layout: &self.ui.get_bind_group_layout(1),
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(view),
            }],
        });
        self.images.insert(id, group);
    }

    /// Image `id` is these RGBA pixels (colour times alpha, a row after another): a drawing's (`Drawing::pixels`).
    pub fn set_pixels(&mut self, gpu: &Gpu, id: u32, width: u32, height: u32, rgba: &[u8]) {
        let (image, view) = texture(
            &gpu.device,
            "ui pixels",
            (width, height),
            wgpu::TextureFormat::Rgba8Unorm,
            wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        );
        gpu.queue.write_texture(
            image.as_image_copy(),
            rgba,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(width * 4),
                rows_per_image: None,
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        self.set_image(gpu, id, &view);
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
        self.copied = false;
        let quarter = (render.0.div_ceil(4), render.1.div_ceil(4));
        let target = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING;
        // (Under the game's picture the stand-in is never drawn: one texel keeps its groups whole.)
        let own = if self.outside { (1, 1) } else { render };
        let kept = texture(device, "kept picture (stand-in)", own, HDR, target).1;
        let pair = [
            texture(device, "glass copy", quarter, gpu.format, target).1,
            texture(device, "glass blur", quarter, gpu.format, target).1,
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
            bytes: f64::from(own.0 * own.1) * 8.0 + f64::from(quarter.0 * quarter.1) * 8.0,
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

    /// The interface over a picture somebody else draws (the game's, or a cleared canvas): the stand-in is never
    /// kept from now on. Sized for a picture of `render` pixels and a glass blur of `blur` canvas pixels.
    pub fn fit(&mut self, gpu: &Gpu, render: (u32, u32), blur: f32) {
        self.outside = true;
        self.size(gpu, render, blur);
    }

    /// The glass' copy when `wanted` (a quad reads it): `fill` draws the picture into the quarter-size copy (a
    /// target of the canvas' format), which is then blurred (two small passes). On a scene frame, and on an
    /// interface-only one when the copy is not of the picture kept (glass came while the scene stood still);
    /// nothing while no quad reads it.
    pub fn glass(
        &mut self,
        frame: &mut Frame,
        render: (u32, u32),
        blur: f32,
        wanted: bool,
        fill: impl FnOnce(&mut Frame, &wgpu::TextureView),
    ) {
        self.fit(frame.gpu, render, blur);
        let scene = frame.kind == Kind::Scene;
        if !wanted {
            // (A new picture: the copy is of the last one.)
            self.copied &= !scene;
            return;
        }
        if !scene && self.copied {
            return;
        }
        self.copied = true;
        let Some(sized) = &self.sized else {
            return;
        };
        fill(frame, &sized.quarter[0]);
        let steps = [
            ("glass-across", &sized.quarter[1], &sized.blur[0]),
            ("glass-along", &sized.quarter[0], &sized.blur[1]),
        ];
        for (name, target, group) in steps {
            let onto = onto(target);
            let mut pass = frame.pass(name, color_pass(&onto));
            pass.set_pipeline(&self.blur);
            pass.set_bind_group(0, group, &[]);
            pass.draw(0..3, 0..1);
            drop(pass);
            frame.drew(1);
        }
    }

    /// New glyphs of `atlas` and a changed `list` uploaded: before the pass that draws them.
    pub fn upload(&mut self, frame: &mut Frame, list: &List, atlas: &mut Atlas) {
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
    }

    /// `list`'s quads into an open pass on a canvas of `canvas` pixels: a draw a run. Returns the draws.
    pub fn quads(&self, pass: &mut wgpu::RenderPass, list: &List, canvas: (u32, u32)) -> u32 {
        let (Some(sized), false) = (&self.sized, list.is_empty()) else {
            return 0;
        };
        pass.set_pipeline(&self.ui);
        pass.set_bind_group(0, &sized.ui, &[]);
        pass.set_vertex_buffer(0, self.instances.slice(..list.data.len() as u64));
        let mut draws = 0;
        for run in &list.runs {
            let [x, y, w, h] = run.clip.unwrap_or([0, 0, canvas.0, canvas.1]);
            // (A window may reach past the canvas while a panel slides in.)
            let (x, y) = (x.min(canvas.0), y.min(canvas.1));
            let (w, h) = (w.min(canvas.0 - x), h.min(canvas.1 - y));
            let Some(image) = self.images.get(&run.image).or(self.images.get(&0)) else {
                continue;
            };
            if w == 0 || h == 0 {
                continue;
            }
            pass.set_scissor_rect(x, y, w, h);
            pass.set_bind_group(1, image, &[]);
            pass.draw(0..4, run.start..run.end);
            draws += 1;
        }
        draws
    }

    /// Pass 14: the kept picture composed and scaled onto the canvas, then `list`'s quads. New glyphs of `atlas`
    /// and a changed list are uploaded first.
    pub fn present(&mut self, frame: &mut Frame, list: &List, atlas: &mut Atlas) {
        if self.sized.is_none() {
            self.size(frame.gpu, frame.gpu.size(), GLASS_BLUR);
        }
        self.upload(frame, list, atlas);
        let Some(sized) = &self.sized else {
            return;
        };
        let canvas = frame.gpu.size();
        let onto = onto(frame.view);
        let mut pass = frame.pass("present", color_pass(&onto));
        pass.set_pipeline(&self.compose);
        pass.set_bind_group(0, &sized.compose, &[]);
        pass.draw(0..3, 0..1);
        let draws = self.quads(&mut pass, list, canvas);
        drop(pass);
        frame.drew(1 + draws);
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
