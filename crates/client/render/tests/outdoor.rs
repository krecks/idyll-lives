//! The sky's dome, the clouds' band and the water drawn on this machine's GPU through the real pipeline
//! table (`sky`, `clouds`, `water`), lit as the look has 18 hours (the sun low, its glow in the sky), from a camera a
//! little over a lake that runs fast on its right (the flow map's rapids, with foam) and lies still on its left.
//!
//! The pictures land in `target/tmp/outdoor-*.png` (the linear colour, only encoded for the screen: no image
//! processing) to judge by eye; the asserts hold what must not drift: the dome's colour per pixel is the CPU's
//! `dome_colour` below, the clouds' band changes the sky only where its picture has clouds, the rapids are lighter
//! (foam) and more broken up than the still water, and under a whole veil the water takes the dome's colour behind it.

use client_render::device::{Gpu, Hooks, wgpu};
use client_render::pipelines::{self, DEPTH, How, Key, Layouts, Pass, Set};
use client_render::units::{CLOUD_VERTICES, FrameBlock, Mat4, SKY_VERTICES};
use client_render::water::{RIPPLE_SIZE, ripple_texels};
use client_scene::environment::{Lighting, lighting_at};
use client_scene::look::LOOK;
use wgpu::util::DeviceExt;

const W: u32 = 512;
const H: u32 = 288;
/// The flow map's samples a side (1 m apart), the still border round them.
const SIDE: u32 = 120;

type V3 = [f32; 3];

/// What the dome's colour is made of: the horizon's and the zenith's (linear), the way to the sun, and its glow's colour.
struct DomeSky {
    low: [f64; 3],
    high: [f64; 3],
    sun: [f64; 3],
    glow: [f64; 3],
}

/// The dome's colour for a unit direction, as `fog.wgsl` works it out: the horizon's colour to the zenith's over the
/// band 0.02..0.75 of its height, and the glow round the sun, linearised twice (the look's colours as it was tuned).
fn dome_colour(sky: &DomeSky, dx: f64, dy: f64, dz: f64, out: &mut [f64; 3]) {
    let t = client_base::noise::smoothstep(0.02, 0.75, dy);
    let d = (dx * sky.sun[0] + dy * sky.sun[1] + dz * sky.sun[2]).max(0.0);
    let g = if dy > -0.05 {
        d.powf(6.0) * 0.55 + d.powf(48.0) * 0.6
    } else {
        0.0
    };
    for c in 0..3 {
        out[c] = (sky.low[c] + (sky.high[c] - sky.low[c]) * t + sky.glow[c] * g)
            .powf(2.2)
            .powf(2.2);
    }
}

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn unit(a: V3) -> V3 {
    let l = dot(a, a).sqrt();
    [a[0] / l, a[1] / l, a[2] / l]
}

fn mul(a: &Mat4, b: &Mat4) -> Mat4 {
    let mut m = [[0.0; 4]; 4];
    for (c, col) in m.iter_mut().enumerate() {
        for (r, x) in col.iter_mut().enumerate() {
            *x = (0..4).map(|k| a[k][r] * b[c][k]).sum();
        }
    }
    m
}

fn look_at(eye: V3, target: V3) -> Mat4 {
    let f = unit(sub(target, eye));
    let r = unit(cross([0.0, 1.0, 0.0], f));
    let u = cross(f, r);
    [
        [r[0], u[0], f[0], 0.0],
        [r[1], u[1], f[1], 0.0],
        [r[2], u[2], f[2], 0.0],
        [-dot(r, eye), -dot(u, eye), -dot(f, eye), 1.0],
    ]
}

fn perspective(fov: f32, aspect: f32, near: f32, far: f32) -> Mat4 {
    let f = 1.0 / (fov * 0.5).tan();
    [
        [f / aspect, 0.0, 0.0, 0.0],
        [0.0, f, 0.0, 0.0],
        [0.0, 0.0, -near / (far - near), 1.0],
        [0.0, 0.0, near * far / (far - near), 0.0],
    ]
}

/// Where `p` lands in the picture (pixels).
fn pixel(view_proj: &Mat4, p: V3) -> (u32, u32) {
    let c: Vec<f32> = (0..4)
        .map(|r| {
            view_proj[0][r] * p[0]
                + view_proj[1][r] * p[1]
                + view_proj[2][r] * p[2]
                + view_proj[3][r]
        })
        .collect();
    (
        ((c[0] / c[3] * 0.5 + 0.5) * W as f32) as u32,
        ((0.5 - c[1] / c[3] * 0.5) * H as f32) as u32,
    )
}

fn f16(bits: u16) -> f32 {
    let (sign, exp, frac) = (bits >> 15, (bits >> 10) & 31, f32::from(bits & 1023));
    let v = match exp {
        0 => frac * 2f32.powi(-24),
        31 => f32::INFINITY,
        e => (1.0 + frac / 1024.0) * 2f32.powi(i32::from(e) - 15),
    };
    if sign == 1 { -v } else { v }
}

/// An RGBA8 texture with its mips (averaged), `rows` of `side` texels.
fn texture(gpu: &Gpu, width: u32, height: u32, texels: &[u8], mips: bool) -> wgpu::TextureView {
    let levels = if mips {
        width.max(height).ilog2() + 1
    } else {
        1
    };
    let t = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: levels,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let (mut data, mut w, mut h) = (texels.to_vec(), width, height);
    for level in 0..levels {
        gpu.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &t,
                mip_level: level,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &data,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(w * 4),
                rows_per_image: None,
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        let (hw, hh) = ((w / 2).max(1), (h / 2).max(1));
        let mut half = vec![0u8; (hw * hh * 4) as usize];
        for y in 0..hh {
            for x in 0..hw {
                for k in 0..4 {
                    let mut s = 0u32;
                    for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                        let (sx, sy) = ((x * 2 + dx).min(w - 1), (y * 2 + dy).min(h - 1));
                        s += u32::from(data[((sy * w + sx) * 4 + k) as usize]);
                    }
                    half[((y * hw + x) * 4 + k) as usize] = ((s + 2) / 4) as u8;
                }
            }
        }
        (data, w, h) = (half, hw, hh);
    }
    t.create_view(&Default::default())
}

/// One texel of `format` (a depth one is zeroed: depth takes no written data).
fn one(gpu: &Gpu, format: wgpu::TextureFormat, array: bool, texel: &[u8]) -> wgpu::TextureView {
    let desc = wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d {
            width: 1,
            height: 1,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    };
    let t = if format == DEPTH {
        gpu.device.create_texture(&desc)
    } else {
        gpu.device
            .create_texture_with_data(&gpu.queue, &desc, Default::default(), texel)
    };
    t.create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(if array {
            wgpu::TextureViewDimension::D2Array
        } else {
            wgpu::TextureViewDimension::D2
        }),
        ..Default::default()
    })
}

fn group(
    gpu: &Gpu,
    layout: &wgpu::BindGroupLayout,
    resources: &[wgpu::BindingResource],
) -> wgpu::BindGroup {
    let entries: Vec<_> = resources
        .iter()
        .enumerate()
        .map(|(i, r)| wgpu::BindGroupEntry {
            binding: i as u32,
            resource: r.clone(),
        })
        .collect();
    gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout,
        entries: &entries,
    })
}

fn buffer(gpu: &Gpu, bytes: &[u8], usage: wgpu::BufferUsages) -> wgpu::Buffer {
    gpu.device
        .create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents: bytes,
            usage,
        })
}

/// The linear picture (RGB a pixel) as an 8-bit PNG, encoded for the screen.
fn save(name: &str, rgb: &[[f32; 3]]) {
    let path = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let mut encoder = png::Encoder::new(
        std::io::BufWriter::new(std::fs::File::create(&path).unwrap()),
        W,
        H,
    );
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let bytes: Vec<u8> = rgb
        .iter()
        .flat_map(|c| c.map(|x| (x.clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0).round() as u8))
        .collect();
    encoder
        .write_header()
        .unwrap()
        .write_image_data(&bytes)
        .unwrap();
    println!("{}", path.display());
}

fn luma(c: [f32; 3]) -> f32 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}

#[test]
fn the_sky_and_the_water_are_drawn() {
    let hooks = Hooks {
        lost: |_| {},
        error: |e| panic!("{e}"),
        now: || 0.0,
    };
    let Ok(gpu) = pollster::block_on(Gpu::new(None, 64, 64, hooks)) else {
        eprintln!("no GPU here: skipped");
        return;
    };
    let layouts = Layouts::new(&gpu.device);
    let key = Key {
        samples: 1,
        scene: wgpu::TextureFormat::Rgba16Float,
        canvas: gpu.format,
        prepass: false,
        lamp_shadows: false,
        anisotropy: 8,
    };
    let (set, fill) = Set::start(&gpu, &layouts, key, How::default());
    pollster::block_on(fill);
    let pipeline = |name| set.render(pipelines::find(name, Pass::Main).unwrap());

    // The lake: a sheet 400 m a side at 0 (the static format, as the core draws it), one instance as it is.
    let mut vertices = Vec::new();
    for (x, z) in [
        (-200.0f32, -200.0f32),
        (200.0, -200.0),
        (200.0, 200.0),
        (-200.0, 200.0),
    ] {
        vertices.push(client_render::gpu::meshes::Vertex {
            position: [x, 0.0, z],
            normal: [0, 32767, 0],
            slot: 0,
            colour: [255; 4],
            uv: [x, z],
        });
    }
    let vertices: &[u8] = bytemuck::cast_slice(&vertices);
    // (Fronts wind counter-clockwise seen from above in the game's left-handed space.)
    let indices: [u32; 6] = [0, 1, 2, 0, 2, 3];
    let vertices = buffer(&gpu, vertices, wgpu::BufferUsages::VERTEX);
    let indices = buffer(
        &gpu,
        bytemuck::cast_slice(&indices),
        wgpu::BufferUsages::INDEX,
    );
    let mut row = [0u8; 64];
    row[..48].copy_from_slice(bytemuck::bytes_of(&[
        [1.0f32, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
    ]));
    let storage = wgpu::BufferUsages::STORAGE;
    let data_buffers = [
        buffer(&gpu, &row, storage),
        buffer(&gpu, &[0; 4], storage),
        buffer(&gpu, &[0; 112], storage),
        buffer(&gpu, &[0; 160], storage),
        buffer(&gpu, &[0; 128], storage),
        buffer(&gpu, &[0; 16], storage),
    ];
    let data: Vec<_> = data_buffers.iter().map(|b| b.as_entire_binding()).collect();
    let data_group = group(&gpu, &layouts.scene[1], &data);
    let frame_buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: size_of::<FrameBlock>() as u64,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let frame_group = group(&gpu, &layouts.scene[0], &[frame_buffer.as_entire_binding()]);
    let lines_group = group(&gpu, &layouts.lines, &[frame_buffer.as_entire_binding()]);
    let white = one(&gpu, wgpu::TextureFormat::Rgba8Unorm, true, &[255; 4]);
    let smp = gpu.device.create_sampler(&wgpu::SamplerDescriptor {
        address_mode_u: wgpu::AddressMode::Repeat,
        address_mode_v: wgpu::AddressMode::Repeat,
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        mipmap_filter: wgpu::MipmapFilterMode::Linear,
        ..Default::default()
    });
    let clamp = gpu.device.create_sampler(&wgpu::SamplerDescriptor {
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        ..Default::default()
    });
    let cmp = gpu.device.create_sampler(&wgpu::SamplerDescriptor {
        compare: Some(wgpu::CompareFunction::GreaterEqual),
        ..Default::default()
    });
    let maps_group = group(
        &gpu,
        &layouts.scene[2],
        &[
            wgpu::BindingResource::TextureView(&white),
            wgpu::BindingResource::TextureView(&white),
            wgpu::BindingResource::Sampler(&smp),
            wgpu::BindingResource::TextureView(&one(&gpu, DEPTH, false, &0f32.to_le_bytes())),
            wgpu::BindingResource::TextureView(&one(&gpu, DEPTH, true, &0f32.to_le_bytes())),
            wgpu::BindingResource::Sampler(&cmp),
            wgpu::BindingResource::TextureView(&one(
                &gpu,
                wgpu::TextureFormat::R16Uint,
                false,
                &[0; 2],
            )),
            wgpu::BindingResource::TextureView(&one(
                &gpu,
                wgpu::TextureFormat::R8Unorm,
                false,
                &[255],
            )),
            // (The sky's reflections' atlas: black.)
            wgpu::BindingResource::TextureView(&one(
                &gpu,
                wgpu::TextureFormat::R8Unorm,
                false,
                &[0],
            )),
            // (The clouds' shadows: none, the frame block's strength is 0.)
            wgpu::BindingResource::TextureView(&one(
                &gpu,
                wgpu::TextureFormat::R8Unorm,
                false,
                &[0],
            )),
            // (The trees' cards' pictures and their sampler: nothing here reads them.)
            wgpu::BindingResource::TextureView(&white),
            wgpu::BindingResource::Sampler(&smp),
        ],
    );

    // The flow map: SIDE² samples 1 m apart from the origin and a still texel round them. Past x 60 the water runs
    // to +z at full speed with its most foam; before it, still.
    let span = SIDE + 2;
    let mut flow = vec![0u8; (span * span * 4) as usize];
    for t in 0..span * span {
        let x = (t % span) as i32 - 1;
        let running = x >= 60 && x < SIDE as i32 && (t / span) > 0 && (t / span) <= SIDE;
        let texel: [u8; 4] = if running {
            [128, 255, 255, 255]
        } else {
            [128, 128, 0, 255]
        };
        flow[(t * 4) as usize..][..4].copy_from_slice(&texel);
    }
    let flow = texture(&gpu, span, span, &flow, false);
    let ripples = texture(
        &gpu,
        RIPPLE_SIZE as u32,
        RIPPLE_SIZE as u32,
        &ripple_texels(RIPPLE_SIZE),
        true,
    );
    let clouds_png = png::Decoder::new(std::io::BufReader::new(
        std::fs::File::open(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../web/public/assets/textures/sky/clouds.png"
        ))
        .unwrap(),
    ));
    let mut reader = clouds_png.read_info().unwrap();
    let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut pixels).unwrap();
    let clouds = texture(&gpu, info.width, info.height, &pixels, true);
    let outdoor_group = group(
        &gpu,
        &layouts.outdoor,
        &[
            wgpu::BindingResource::TextureView(&flow),
            wgpu::BindingResource::TextureView(&ripples),
            wgpu::BindingResource::TextureView(&clouds),
            wgpu::BindingResource::Sampler(&clamp),
            wgpu::BindingResource::Sampler(&smp),
        ],
    );

    let colour = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d {
            width: W,
            height: H,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: key.scene,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let colour_view = colour.create_view(&Default::default());
    let depth = gpu
        .device
        .create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: W,
                height: H,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        })
        .create_view(&Default::default());
    let read = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: (W * H * 8) as u64,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });

    // 18 hours: the sun low, its glow in the sky. The camera 3 m over the lake looking along +z (+x on its right) and
    // up, so the dome over the band, the band and the water all show.
    let mut light = Lighting::default();
    lighting_at(18.0 * 60.0, &LOOK, &mut light);
    let mut frame = FrameBlock::default();
    frame.set_light(&light, &LOOK, None);
    frame.outdoor.set_light(&light);
    frame.outdoor.set_clouds(true, 0.3);
    frame.outdoor.set_water(SIDE, SIDE, 1.0, 1, 12.5, 1.0);
    frame.set_size(W, H);
    let (along, side): (V3, V3) = ([0.0, 0.0, 1.0], [1.0, 0.0, 0.0]);
    let eye: V3 = [60.0, 3.0, 20.0];
    let target = [eye[0], eye[1] + 4.0, eye[2] + 10.0];
    frame.view_proj = mul(
        &perspective(1.1, W as f32 / H as f32, 0.5, 2000.0),
        &look_at(eye, target),
    );
    frame.eye = [eye[0], eye[1], eye[2], 0.0];

    let draw = |frame: &FrameBlock| -> Vec<[f32; 3]> {
        gpu.queue
            .write_buffer(&frame_buffer, 0, bytemuck::bytes_of(frame));
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &colour_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(0.0),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            // As the lot's main pass: (the opaque things,) the sky, then the blended things.
            pass.set_pipeline(&pipeline("sky"));
            pass.set_bind_group(0, &lines_group, &[]);
            pass.draw(0..SKY_VERTICES, 0..1);
            pass.set_bind_group(0, &frame_group, &[]);
            pass.set_bind_group(1, &data_group, &[]);
            pass.set_bind_group(2, &maps_group, &[]);
            pass.set_bind_group(3, &outdoor_group, &[]);
            pass.set_pipeline(&pipeline("clouds"));
            pass.draw(0..CLOUD_VERTICES, 0..1);
            pass.set_pipeline(&pipeline("water"));
            pass.set_vertex_buffer(0, vertices.slice(..));
            pass.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..6, 0, 0..1);
        }
        encoder.copy_texture_to_buffer(
            colour.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &read,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(W * 8),
                    rows_per_image: None,
                },
            },
            wgpu::Extent3d {
                width: W,
                height: H,
                depth_or_array_layers: 1,
            },
        );
        gpu.queue.submit([encoder.finish()]);
        read.slice(..)
            .map_async(wgpu::MapMode::Read, |r| r.unwrap());
        gpu.device
            .poll(wgpu::PollType::wait_indefinitely())
            .unwrap();
        let px: Vec<[f32; 3]> =
            bytemuck::cast_slice::<u8, u16>(&read.slice(..).get_mapped_range().unwrap())
                .chunks(4)
                .map(|c| [f16(c[0]), f16(c[1]), f16(c[2])])
                .collect();
        read.unmap();
        px
    };
    let at = |px: &[[f32; 3]], (x, y): (u32, u32)| px[(y * W + x) as usize];

    let picture = draw(&frame);
    save("outdoor-day.png", &picture);

    // The dome per pixel: a direction high over the band (45° up) is the CPU's colour.
    let o = &frame.outdoor;
    let sky = DomeSky {
        low: [o.low[0], o.low[1], o.low[2]].map(f64::from),
        high: [o.high[0], o.high[1], o.high[2]].map(f64::from),
        sun: [o.sun[0], o.sun[1], o.sun[2]].map(f64::from),
        glow: [o.glow[0], o.glow[1], o.glow[2]].map(f64::from),
    };
    let (up, round) = (45f32.to_radians(), 0.35f32);
    let d = unit([
        (along[0] * round.cos() + side[0] * round.sin()) * up.cos(),
        up.sin(),
        (along[2] * round.cos() + side[2] * round.sin()) * up.cos(),
    ]);
    let p = pixel(
        &frame.view_proj,
        [
            eye[0] + d[0] * 300.0,
            eye[1] + d[1] * 300.0,
            eye[2] + d[2] * 300.0,
        ],
    );
    assert!(p.0 < W && p.1 < H, "the direction is in the picture: {p:?}");
    let mut cpu = [0.0; 3];
    dome_colour(
        &sky,
        f64::from(d[0]),
        f64::from(d[1]),
        f64::from(d[2]),
        &mut cpu,
    );
    let gpu_sky = at(&picture, p);
    for k in 0..3 {
        let want = cpu[k].min(1.0) as f32;
        assert!(
            (gpu_sky[k] - want).abs() <= want * 0.02 + 1e-4,
            "dome {gpu_sky:?} cpu {cpu:?}"
        );
    }

    // The clouds' band: drawn again without it, the sky changes in its rows and nowhere over them.
    let mut bare = frame;
    bare.outdoor.set_clouds(false, 0.3);
    let without = draw(&bare);
    let changed = |y0: u32, y1: u32| {
        (y0..y1)
            .flat_map(|y| (0..W).map(move |x| (x, y)))
            .filter(|&q| (0..3).any(|k| (at(&picture, q)[k] - at(&without, q)[k]).abs() > 1e-3))
            .count() as f32
            / ((y1 - y0) * W) as f32
    };
    let horizon = pixel(
        &frame.view_proj,
        [
            eye[0] + along[0] * 1500.0,
            eye[1],
            eye[2] + along[2] * 1500.0,
        ],
    )
    .1;
    // (The band spans 2° to 34.5° from its middle, its picture fading out at its foot and top: 13° to 26° here.)
    let band = changed(horizon.saturating_sub(120), horizon.saturating_sub(60));
    assert!(band > 0.1, "clouds over the horizon: {band}");
    assert_eq!(changed(0, 4), 0.0, "nothing past the band's top");

    // The water, from 6 m up looking down at it: the rapids (x past 60, on the right) lighter with foam and more broken
    // up than the still water (far off its noise's mips even out, and there is no foam).
    let mut down = frame;
    down.eye = [60.0, 6.0, 20.0, 0.0];
    down.view_proj = mul(
        &perspective(1.1, W as f32 / H as f32, 0.5, 2000.0),
        &look_at([60.0, 6.0, 20.0], [60.0, 0.0, 30.0]),
    );
    let water = draw(&down);
    save("outdoor-water.png", &water);
    let patch = |x: f32, z: f32| {
        let (cx, cy) = pixel(&down.view_proj, [x, 0.0, z]);
        let lumas: Vec<f32> = (0..9)
            .flat_map(|dy| (0..9).map(move |dx| (cx + dx - 4, cy + dy - 4)))
            .map(|q| luma(at(&water, q)))
            .collect();
        let mean = lumas.iter().sum::<f32>() / lumas.len() as f32;
        let spread = lumas.iter().map(|l| (l - mean).abs()).sum::<f32>() / lumas.len() as f32;
        (mean, spread)
    };
    let ((run, run_spread), (still, still_spread)) = (patch(64.0, 28.0), patch(56.0, 28.0));
    assert!(run > still * 1.3, "foam {run} still {still}");
    assert!(
        run_spread > still_spread,
        "broken up {run_spread} still {still_spread}"
    );

    // Under a whole veil past 20 m round the eye the far water is the dome's colour behind it.
    let mut veiled = frame;
    veiled
        .outdoor
        .set_veil([eye[0], eye[2]], [10.0, 10.0], 10.0, 1.0, 1.0, 0.0);
    let hazed = draw(&veiled);
    save("outdoor-veil.png", &hazed);
    let far = [eye[0] + along[0] * 150.0, 0.0, eye[2] + along[2] * 150.0];
    let q = pixel(&frame.view_proj, far);
    let d = unit(sub(far, eye));
    dome_colour(
        &sky,
        f64::from(d[0]),
        f64::from(d[1]),
        f64::from(d[2]),
        &mut cpu,
    );
    let got = at(&hazed, q);
    for k in 0..3 {
        let want = cpu[k] as f32;
        assert!(
            (got[k] - want).abs() <= want * 0.05 + 1e-3,
            "veiled {got:?} dome {cpu:?}"
        );
    }
    assert!(
        (0..3).any(|k| (at(&picture, q)[k] - got[k]).abs() > 0.01),
        "the veil changed it"
    );
}
