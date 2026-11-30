//! A preview's alpha and its shades on the floor, after the studio's post chain drew its picture.
//!
//! The scene's colour target has no alpha (`Rg11b10Ufloat`), so a studio clears to black (the colour comes out
//! premultiplied by the resolve, as today's over a transparent clear) and its depth tells the coverage: the share of
//! the main pass' depth samples something was drawn at, written into the picture's alpha alone (anti-aliased at the
//! scene's samples as the colour is).
//!
//! Today's decals under a model (an item's soft round shade, a resident's blob, the creator stage's frosted disc and
//! its key-light shade: Canvas2D radial gradients) are drawn here as `Shade` quads on the floor, each composited under
//! what is there (`dst + src × (1 − dst.a)`): the model in front of them covers them, as the floor's depth did.

use crate::device::Gpu;
use bytemuck::{Pod, Zeroable};
use wgpu::util::DeviceExt;

const SHADER: &str = r"
@vertex
fn vs_cover(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    let uv = vec2f(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4f(uv * 2.0 - 1.0, 0.0, 1.0);
}

#ifdef MULTI
@group(0) @binding(0) var depth: texture_depth_multisampled_2d;
#else
@group(0) @binding(0) var depth: texture_depth_2d;
#endif

@fragment
fn fs_cover(@builtin(position) p: vec4f) -> @location(0) vec4f {
    let at = vec2i(p.xy);
    var n = 0.0;
    let samples = SAMPLES;
    for (var s = 0; s < samples; s++) {
#ifdef MULTI
        let d = textureLoad(depth, at, s);
#else
        let d = textureLoad(depth, at, 0);
#endif
        // (Reversed-Z, cleared to 0: anything drawn is nearer.)
        n += select(0.0, 1.0, d > 0.0);
    }
    return vec4f(0.0, 0.0, 0.0, n / f32(samples));
}

struct Shade {
    clip: mat4x4f,
    // The colour (display space) and nothing.
    colour: vec4f,
    // The gradient: its opacity at the middle, at `stops.w` of the way out, and at its end.
    stops: vec4f,
    // Where it ends (of the half-side), the rim's width there and the rim's opacity.
    rim: vec4f,
}
@group(1) @binding(0) var<uniform> shade: Shade;

struct ShadeOut {
    @builtin(position) position: vec4f,
    @location(0) at: vec2f,
}

@vertex
fn vs_shade(@builtin(vertex_index) i: u32) -> ShadeOut {
    let corner = vec2f(f32(i & 1u), f32((i >> 1u) & 1u)) - 0.5;
    var out: ShadeOut;
    out.position = shade.clip * vec4f(corner.x, 0.0, corner.y, 1.0);
    out.at = corner * 2.0;
    return out;
}

@fragment
fn fs_shade(in: ShadeOut) -> @location(0) vec4f {
    let r = length(in.at);
    let end = shade.rim.x;
    if (r > end) {
        discard;
    }
    let t = r / end;
    let mid = shade.stops.w;
    var a = select(
        mix(shade.stops.y, shade.stops.z, (t - mid) / max(1.0 - mid, 1e-4)),
        mix(shade.stops.x, shade.stops.y, t / max(mid, 1e-4)),
        t < mid,
    );
    if (shade.rim.y > 0.0 && r > end - shade.rim.y) {
        a = shade.rim.z;
    }
    return vec4f(shade.colour.rgb * a, a);
}
";

/// A shade on the floor: a square of model space (x and z −0.5..0.5) seen through `clip` (the camera's view and
/// projection times the square's place), a radial gradient over it in `colour`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct Shade {
    /// Column-major.
    pub clip: [f32; 16],
    pub colour: [f32; 4],
    /// The opacity at the middle, at `stops[3]` of the way out, at the end.
    pub stops: [f32; 4],
    /// Where it ends (1: the square's half-side), the rim's width, the rim's opacity, nothing.
    pub rim: [f32; 4],
}

impl Shade {
    /// A soft shade of `stops` (black), ending at the square's half-side.
    pub fn soft(clip: [f32; 16], stops: [f32; 4]) -> Shade {
        Shade {
            clip,
            colour: [0.0; 4],
            stops,
            rim: [1.0, 0.0, 0.0, 0.0],
        }
    }
}

/// The shader for `samples` (1 or more).
pub fn source(samples: u32) -> String {
    let multi = samples > 1;
    let mut out = String::new();
    let mut keep = true;
    for line in SHADER.lines() {
        match line.trim() {
            "#ifdef MULTI" => keep = multi,
            "#else" => keep = !multi,
            "#endif" => keep = true,
            _ if keep => {
                out.push_str(&line.replace("SAMPLES", &samples.to_string()));
                out.push('\n');
            }
            _ => {}
        }
    }
    out
}

pub struct Coverage {
    blank: wgpu::BindGroup,
    depth: wgpu::BindGroupLayout,
    shade: wgpu::BindGroupLayout,
    cover: wgpu::RenderPipeline,
    under: wgpu::RenderPipeline,
}

impl Coverage {
    /// For the scene's `samples`, onto targets of the canvas' format.
    pub fn new(gpu: &Gpu, samples: u32) -> Coverage {
        let device = &gpu.device;
        let layout = |label, visibility, ty| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some(label),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility,
                    ty,
                    count: None,
                }],
            })
        };
        let depth = layout(
            "preview coverage",
            wgpu::ShaderStages::FRAGMENT,
            wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Depth,
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: samples > 1,
            },
        );
        let shade = layout(
            "preview shade",
            wgpu::ShaderStages::VERTEX_FRAGMENT,
            wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
        );
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("preview coverage"),
            source: wgpu::ShaderSource::Wgsl(source(samples).into()),
        });
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("preview coverage"),
            bind_group_layouts: &[Some(&depth), Some(&shade)],
            immediate_size: 0,
        });
        let pipeline = |vs, fs, blend, write_mask, topology| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(fs),
                layout: Some(&pl),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some(vs),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some(fs),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: gpu.format,
                        blend,
                        write_mask,
                    })],
                }),
                primitive: wgpu::PrimitiveState {
                    topology,
                    ..Default::default()
                },
                depth_stencil: None,
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        // (Under what is there: the destination's alpha keeps the source out.)
        let under = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::OneMinusDstAlpha,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Add,
        };
        let none = Shade::soft([0.0; 16], [0.0; 4]);
        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("preview shade"),
            contents: bytemuck::bytes_of(&none),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let blank = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("preview shade"),
            layout: &shade,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: buffer.as_entire_binding(),
            }],
        });
        Coverage {
            blank,
            cover: pipeline(
                "vs_cover",
                "fs_cover",
                None,
                wgpu::ColorWrites::ALPHA,
                wgpu::PrimitiveTopology::TriangleList,
            ),
            under: pipeline(
                "vs_shade",
                "fs_shade",
                Some(wgpu::BlendState {
                    color: under,
                    alpha: under,
                }),
                wgpu::ColorWrites::ALL,
                wgpu::PrimitiveTopology::TriangleStrip,
            ),
            depth,
            shade,
        }
    }

    /// `depth`'s coverage into `target`'s alpha (the picture `present` just drew there, at the same size), then
    /// `shades` under it.
    pub fn draw(
        &self,
        gpu: &Gpu,
        encoder: &mut wgpu::CommandEncoder,
        depth: &wgpu::TextureView,
        target: &wgpu::TextureView,
        shades: &[Shade],
    ) {
        let group = |layout: &wgpu::BindGroupLayout, resource: wgpu::BindingResource| {
            gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("preview coverage"),
                layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource,
                }],
            })
        };
        let depth_group = group(&self.depth, wgpu::BindingResource::TextureView(depth));
        let buffers: Vec<wgpu::Buffer> = shades
            .iter()
            .map(|s| {
                gpu.device
                    .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("preview shade"),
                        contents: bytemuck::bytes_of(s),
                        usage: wgpu::BufferUsages::UNIFORM,
                    })
            })
            .collect();
        let shade_groups: Vec<wgpu::BindGroup> = buffers
            .iter()
            .map(|b| group(&self.shade, b.as_entire_binding()))
            .collect();
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("preview coverage"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_pipeline(&self.cover);
        pass.set_bind_group(0, &depth_group, &[]);
        // (The layout's group 1 is the shades': a blank one bound for the cover.)
        pass.set_bind_group(1, &self.blank, &[]);
        pass.draw(0..3, 0..1);
        pass.set_pipeline(&self.under);
        for g in &shade_groups {
            pass.set_bind_group(1, g, &[]);
            pass.draw(0..4, 0..1);
        }
    }
}

#[cfg(test)]
mod tests {
    /// Both variants are valid WGSL (naga, as the table's shaders are checked).
    #[test]
    fn both_variants_parse() {
        for samples in [1, 4] {
            let module = naga::front::wgsl::parse_str(&super::source(samples))
                .unwrap_or_else(|e| panic!("{samples}: {e}"));
            naga::valid::Validator::new(
                naga::valid::ValidationFlags::all(),
                naga::valid::Capabilities::all(),
            )
            .validate(&module)
            .unwrap_or_else(|e| panic!("{samples}: {e:?}"));
        }
    }
}
