//! H-01's M0 check: a stand-in lot (ground, a house with two walls cut away, a plank floor, placed boxes and balls)
//! drawn on this machine's GPU through the real pipeline table with the lit core, the frame block and the compose,
//! lit as the look has 8 hours. The real lot's draw is R-05's; this is what the shaders can be judged by before it.
//!
//! The pictures land in `target/tmp/lit-*.png` (Soft, Classic, base colour, normals, linear) to judge by eye; the
//! asserts hold what must not drift: the base colour and the normal come out exactly, the lit colour of a sunlit
//! patch of ground equals the model worked out here on the CPU, the sun map shades what stands behind a thing and
//! nothing else, and Soft differs from Classic.

use client_base::render_types::Shading;
use client_render::device::{Gpu, Hooks, wgpu};
use client_render::pipelines::{self, DEPTH, How, Key, Layouts, Pass, Set};
use client_render::units::{self, FrameBlock, Mat4, Output, PostBlock};
use client_scene::environment::{Lighting, lighting_at};
use client_scene::look::LOOK;
use wgpu::util::DeviceExt;

const W: u32 = 1024;
const H: u32 = 576;
const SUN_TEXELS: u32 = 2048;
const SUN_HALF: f32 = 30.0;
/// The sky file's harmonics (`web/public/assets/env/belfast_open_field.pcenv`, its header's `sh`).
const SKY_SH: [f32; 27] = [
    0.652261, 0.6652939, 0.6840204, -0.0002548, 0.00024, -0.0068002, 0.5658714, 0.6226198,
    0.7432353, -0.1016733, -0.1066037, -0.1130404, 0.0417731, 0.0410094, 0.0479896, -0.0790211,
    -0.0749315, -0.0720723, 0.0290797, 0.0206776, 0.0115093, -0.0270804, -0.0291205, -0.0356221,
    -0.0578669, -0.0628883, -0.0764026,
];

type V3 = [f32; 3];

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

/// a · b (column-major).
fn mul(a: &Mat4, b: &Mat4) -> Mat4 {
    let mut m = [[0.0; 4]; 4];
    for (c, col) in m.iter_mut().enumerate() {
        for (r, x) in col.iter_mut().enumerate() {
            *x = (0..4).map(|k| a[k][r] * b[c][k]).sum();
        }
    }
    m
}

/// The game's left-handed view: x right, y up, z forward.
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

/// Reversed-Z: 1 at `near`, 0 at `far`.
fn perspective(fov: f32, aspect: f32, near: f32, far: f32) -> Mat4 {
    let f = 1.0 / (fov * 0.5).tan();
    [
        [f / aspect, 0.0, 0.0, 0.0],
        [0.0, f, 0.0, 0.0],
        [0.0, 0.0, -near / (far - near), 1.0],
        [0.0, 0.0, near * far / (far - near), 0.0],
    ]
}

fn ortho(half: f32, near: f32, far: f32) -> Mat4 {
    [
        [1.0 / half, 0.0, 0.0, 0.0],
        [0.0, 1.0 / half, 0.0, 0.0],
        [0.0, 0.0, -1.0 / (far - near), 0.0],
        [0.0, 0.0, far / (far - near), 1.0],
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
    let (x, y) = (c[0] / c[3], c[1] / c[3]);
    (
        ((x * 0.5 + 0.5) * W as f32) as u32,
        ((0.5 - y * 0.5) * H as f32) as u32,
    )
}

/// Static-format vertices (32 B) and their indices; fronts wind counter-clockwise on screen.
#[derive(Default)]
struct Mesh {
    vertices: Vec<u8>,
    indices: Vec<u32>,
}

impl Mesh {
    fn count(&self) -> u32 {
        (self.vertices.len() / 32) as u32
    }

    fn vertex(&mut self, p: V3, n: V3, colour: [u8; 4], uv: [f32; 2], slot: u16) {
        self.vertices.extend(bytemuck::bytes_of(&p));
        let snorm = |x: f32| (x * 32767.0).round() as i16;
        self.vertices.extend(bytemuck::bytes_of(&[
            snorm(n[0]),
            snorm(n[1]),
            snorm(n[2]),
            slot as i16,
        ]));
        self.vertices.extend(colour);
        self.vertices.extend(bytemuck::bytes_of(&uv));
    }

    fn triangle(&mut self, a: u32, b: u32, c: u32, p: [V3; 3], n: V3) {
        // In this left-handed view a front's edges cross against its normal.
        if dot(cross(sub(p[1], p[0]), sub(p[2], p[0])), n) < 0.0 {
            self.indices.extend([a, b, c]);
        } else {
            self.indices.extend([a, c, b]);
        }
    }

    /// A flat four-corner face, its uv the metres along its two edges.
    fn quad(&mut self, p: [V3; 4], n: V3, colour: [u8; 4], slot: u16) {
        let base = self.count();
        let (du, dv) = (unit(sub(p[1], p[0])), unit(sub(p[3], p[0])));
        for q in p {
            self.vertex(q, n, colour, [dot(q, du), dot(q, dv)], slot);
        }
        self.triangle(base, base + 1, base + 2, [p[0], p[1], p[2]], n);
        self.triangle(base, base + 2, base + 3, [p[0], p[2], p[3]], n);
    }

    fn cuboid(&mut self, min: V3, max: V3, colour: [u8; 4], slot: u16) {
        for axis in 0..3 {
            let (a, b) = ((axis + 1) % 3, (axis + 2) % 3);
            for (side, at) in [(-1.0, min[axis]), (1.0, max[axis])] {
                let corner = |u: f32, v: f32| {
                    let mut p = [0.0; 3];
                    p[axis] = at;
                    p[a] = u;
                    p[b] = v;
                    p
                };
                let mut n = [0.0; 3];
                n[axis] = side;
                self.quad(
                    [
                        corner(min[a], min[b]),
                        corner(max[a], min[b]),
                        corner(max[a], max[b]),
                        corner(min[a], max[b]),
                    ],
                    n,
                    colour,
                    slot,
                );
            }
        }
    }

    fn ball(&mut self, colour: [u8; 4]) {
        let (rows, cols) = (24u32, 48u32);
        let base = self.count();
        let at = |r: u32, c: u32| {
            let (t, p) = (
                r as f32 / rows as f32 * std::f32::consts::PI,
                c as f32 / cols as f32 * std::f32::consts::TAU,
            );
            [
                t.sin() * p.cos() * 0.5,
                t.cos() * 0.5,
                t.sin() * p.sin() * 0.5,
            ]
        };
        for r in 0..=rows {
            for c in 0..=cols {
                let p = at(r, c);
                self.vertex(
                    p,
                    unit(p),
                    colour,
                    [c as f32 / cols as f32, r as f32 / rows as f32],
                    0,
                );
            }
        }
        for r in 0..rows {
            for c in 0..cols {
                let i = |r: u32, c: u32| base + r * (cols + 1) + c;
                let (p, q) = (at(r, c), at(r + 1, c + 1));
                let mid = [p[0] + q[0], p[1] + q[1], p[2] + q[2]];
                self.triangle(
                    i(r, c),
                    i(r + 1, c),
                    i(r + 1, c + 1),
                    [at(r, c), at(r + 1, c), at(r + 1, c + 1)],
                    mid,
                );
                self.triangle(
                    i(r, c),
                    i(r + 1, c + 1),
                    i(r, c + 1),
                    [at(r, c), at(r + 1, c + 1), at(r, c + 1)],
                    mid,
                );
            }
        }
    }
}

/// A placed thing: a unit mesh scaled to `size` at `at`, tinted, with material `slot`.
fn instance(at: V3, size: V3, colour: [u8; 4], slot: u32) -> [u8; 64] {
    let rows: [[f32; 4]; 3] = [
        [size[0], 0.0, 0.0, at[0]],
        [0.0, size[1], 0.0, at[1]],
        [0.0, 0.0, size[2], at[2]],
    ];
    let mut out = [0u8; 64];
    out[..48].copy_from_slice(bytemuck::bytes_of(&rows));
    out[48..52].copy_from_slice(&colour);
    out[52..56].copy_from_slice(&slot.to_le_bytes());
    out
}

/// A material row: albedo and normal layers, roughness, metal (white, no ARM map, no layers: H-04's row).
fn material(albedo: u32, normal: u32, rough: f32, metal: f32) -> [u8; 112] {
    let mut out = [0u8; 112];
    // (The albedos are the big array's layers, the normals the small one's: `lot::SMALL`.)
    out[..16].copy_from_slice(bytemuck::bytes_of(&[
        albedo,
        normal | client_render::lot::SMALL,
        0,
        0,
    ]));
    out[16..32].copy_from_slice(bytemuck::bytes_of(&[1.0f32, 1.0, 0.0, 0.0]));
    out[32..48].copy_from_slice(bytemuck::bytes_of(&[rough, metal, 1.0f32, 0.0]));
    out[64..80].copy_from_slice(bytemuck::bytes_of(&[1.0f32; 4]));
    out
}

/// A `size`² two-layer array with its mips (averaged in gamma space, as the game's maps are): `texel(layer, u, v)`.
fn maps(gpu: &Gpu, size: u32, texel: impl Fn(u32, f32, f32) -> [u8; 4]) -> wgpu::TextureView {
    let levels = size.ilog2() + 1;
    let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d {
            width: size,
            height: size,
            depth_or_array_layers: 2,
        },
        mip_level_count: levels,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    for layer in 0..2 {
        let mut data: Vec<[u8; 4]> = (0..size * size)
            .map(|i| {
                texel(
                    layer,
                    (i % size) as f32 / size as f32,
                    (i / size) as f32 / size as f32,
                )
            })
            .collect();
        let mut side = size;
        for level in 0..levels {
            gpu.queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &texture,
                    mip_level: level,
                    origin: wgpu::Origin3d {
                        x: 0,
                        y: 0,
                        z: layer,
                    },
                    aspect: wgpu::TextureAspect::All,
                },
                bytemuck::cast_slice(&data),
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(side * 4),
                    rows_per_image: None,
                },
                wgpu::Extent3d {
                    width: side,
                    height: side,
                    depth_or_array_layers: 1,
                },
            );
            let half = (side / 2).max(1);
            data = (0..half * half)
                .map(|i| {
                    let (x, y) = (i % half * 2, i / half * 2);
                    let mut sum = [0u32; 4];
                    for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                        let t =
                            data[((y + dy).min(side - 1) * side + (x + dx).min(side - 1)) as usize];
                        for k in 0..4 {
                            sum[k] += t[k] as u32;
                        }
                    }
                    sum.map(|s| ((s + 2) / 4) as u8)
                })
                .collect();
            side = half;
        }
    }
    texture.create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(wgpu::TextureViewDimension::D2Array),
        ..Default::default()
    })
}

/// The stand-in sky atlas' texel (RGBP): a pale blue, the encoded value times about 1.4, squared.
const SKY_TEXEL: [u8; 4] = [150, 170, 200, 240];

fn target(
    gpu: &Gpu,
    format: wgpu::TextureFormat,
    width: u32,
    height: u32,
    samples: u32,
) -> wgpu::Texture {
    gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: samples,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC
            | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    })
}

/// One texel of `format`, all ones (a white AO map, room 0, a far depth).
fn dot_texture(gpu: &Gpu, format: wgpu::TextureFormat, array: bool) -> wgpu::TextureView {
    target(gpu, format, 1, 1, 1).create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(if array {
            wgpu::TextureViewDimension::D2Array
        } else {
            wgpu::TextureViewDimension::D2
        }),
        ..Default::default()
    })
}

fn storage(gpu: &Gpu, bytes: &[u8]) -> wgpu::Buffer {
    gpu.device
        .create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents: bytes,
            usage: wgpu::BufferUsages::STORAGE
                | wgpu::BufferUsages::VERTEX
                | wgpu::BufferUsages::INDEX,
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

fn save(name: &str, rgba: &[u8]) {
    let path = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let mut encoder = png::Encoder::new(
        std::io::BufWriter::new(std::fs::File::create(&path).unwrap()),
        W,
        H,
    );
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .unwrap()
        .write_image_data(rgba)
        .unwrap();
    println!("{}", path.display());
}

fn at(rgba: &[u8], (x, y): (u32, u32)) -> [f32; 3] {
    // The mean of 5 × 5 pixels: a texture's grain and an edge's sample pattern are not what is asked.
    let mut sum = [0.0; 3];
    for dy in 0..5 {
        for dx in 0..5 {
            let i = (((y + dy - 2) * W + x + dx - 2) * 4) as usize;
            for k in 0..3 {
                sum[k] += rgba[i + k] as f32 / 25.0;
            }
        }
    }
    sum
}

#[test]
fn the_stand_in_lot_is_lit() {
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
        samples: 4,
        scene: wgpu::TextureFormat::Rgba16Float,
        canvas: gpu.format,
        prepass: true,
        lamp_shadows: true,
        anisotropy: 8,
    };
    let (set, fill) = Set::start(&gpu, &layouts, key, How::default());
    pollster::block_on(fill);
    let pipeline = |name, pass| set.render(pipelines::find(name, pass).unwrap());

    // The lot. House first (its vertices have the cut stream): walls 2.8 m high round a plank floor; the two walls
    // towards the camera are cut away in the picture and still cast (the sun pass has no cut stream).
    let cream = [236, 226, 204, 255];
    let mut mesh = Mesh::default();
    let mut cut: Vec<u8> = Vec::new();
    for (min, max, away) in [
        ([4.93, 0.0, -4.0], [5.07, 2.8, 4.0], false),
        ([-5.0, 0.0, -4.07], [5.0, 2.8, -3.93], false),
        ([-5.07, 0.0, -4.0], [-4.93, 2.8, 4.0], true),
        ([-5.0, 0.0, 3.93], [5.0, 2.8, 4.07], true),
    ] {
        mesh.cuboid(min, max, cream, 0);
        // (Away: hidden with every wall down, `cutaway.wgsl`; the others kept.)
        let c: [u8; 4] = if away { [15, 2, 15, 0] } else { [0; 4] };
        while cut.len() < mesh.count() as usize * 4 {
            cut.extend(c);
        }
    }
    mesh.quad(
        [
            [-5.0, 0.02, -4.0],
            [5.0, 0.02, -4.0],
            [5.0, 0.02, 4.0],
            [-5.0, 0.02, 4.0],
        ],
        [0.0, 1.0, 0.0],
        [255; 4],
        1,
    );
    cut.resize(mesh.count() as usize * 4, 0);
    let house = 0..mesh.indices.len() as u32;
    let grass = [104, 142, 74, 255];
    mesh.quad(
        [
            [-40.0, 0.0, -40.0],
            [40.0, 0.0, -40.0],
            [40.0, 0.0, 40.0],
            [-40.0, 0.0, 40.0],
        ],
        [0.0, 1.0, 0.0],
        grass,
        2,
    );
    let ground = house.end..mesh.indices.len() as u32;
    mesh.cuboid([-0.5; 3], [0.5; 3], [255; 4], 0);
    let cube = ground.end..mesh.indices.len() as u32;
    mesh.ball([255; 4]);
    let ball = cube.end..mesh.indices.len() as u32;

    // Instance 0: the house and the ground as they are. Then the placed things: boxes, then balls.
    let pillar: V3 = [-9.0, 1.0, 6.0];
    let instances: Vec<[u8; 64]> = vec![
        instance([0.0; 3], [1.0; 3], [255; 4], 0),
        instance(pillar, [1.0, 2.0, 1.0], [196, 112, 84, 255], 3),
        instance([-1.5, 0.4, 0.5], [1.6, 0.8, 0.9], [150, 104, 66, 255], 5),
        instance([2.5, 0.45, -2.6], [2.2, 0.9, 0.95], [88, 122, 176, 255], 3),
        instance([4.2, 0.9, 2.8], [0.7, 1.8, 0.7], [205, 208, 212, 255], 4),
        instance([-3.2, 0.3, -2.2], [1.6, 0.6, 2.1], [240, 238, 232, 255], 3),
        instance([-7.5, 0.6, 1.5], [1.2; 3], [196, 52, 44, 255], 5),
        instance([-7.0, 0.5, -3.0], [1.0; 3], [212, 214, 218, 255], 4),
        instance([0.6, 0.5, 2.0], [1.0; 3], [244, 242, 236, 255], 3),
    ];
    let boxes = 1..6;
    let balls = 6..9;
    let materials = [
        material(0, 0, 0.9, 0.0),  // 0: plaster
        material(1, 1, 0.55, 0.0), // 1: planks
        material(0, 0, 0.95, 0.0), // 2: the lawn's ground
        material(0, 0, 0.6, 0.0),  // 3: matte paint
        material(0, 0, 0.3, 1.0),  // 4: metal
        material(0, 0, 0.15, 0.0), // 5: lacquer
    ];

    // Layer 0: white and flat. Layer 1: planks 12.5 cm wide along u with their grooves in the normal map.
    let albedo = maps(&gpu, 256, |layer, u, v| {
        if layer == 0 {
            return [255; 4];
        }
        // (Each plank its own tone, and its boards' ends staggered.)
        let plank = (v * 8.0).floor();
        let board = ((u + plank * 0.37) * 2.0).floor();
        let tone = 0.82
            + 0.16
                * ((plank * 12.9898 + board * 78.233).sin() * 43758.547)
                    .fract()
                    .abs();
        let groove = if (v * 8.0).fract() < 0.06 { 0.6 } else { 1.0 };
        [
            (214.0 * tone * groove) as u8,
            (164.0 * tone * groove) as u8,
            (112.0 * tone * groove) as u8,
            255,
        ]
    });
    let normal = maps(&gpu, 256, |layer, _, v| {
        let f = (v * 8.0).fract();
        let slope = if layer == 0 {
            0.0
        } else if f < 0.03 {
            -0.6
        } else if f < 0.06 {
            0.6
        } else {
            0.0
        };
        [128, (128.0 + 127.0 * slope) as u8, 255, 255]
    });

    let vertices = storage(&gpu, &mesh.vertices);
    let indices = storage(&gpu, bytemuck::cast_slice(&mesh.indices));
    let cuts = storage(&gpu, &cut);
    let visible: Vec<u32> = (0..instances.len() as u32).collect();
    let frame_buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: size_of::<FrameBlock>() as u64,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let post_buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: size_of::<PostBlock>() as u64,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let frame_group = group(&gpu, &layouts.scene[0], &[frame_buffer.as_entire_binding()]);
    let data_buffers = [
        storage(&gpu, instances.as_flattened()),
        storage(&gpu, bytemuck::cast_slice(&visible)),
        storage(&gpu, materials.as_flattened()),
        storage(&gpu, &[0; 160]), // one room, no lamps
        storage(&gpu, &[0; 128]), // one lamp, never read
        storage(&gpu, &[0; 16]),  // the arena
    ];
    let data: Vec<_> = data_buffers.iter().map(|b| b.as_entire_binding()).collect();
    let data_group = group(&gpu, &layouts.scene[1], &data);

    let sun_map = target(&gpu, DEPTH, SUN_TEXELS, SUN_TEXELS, 1);
    let sun_view = sun_map.create_view(&Default::default());
    let no_sun = dot_texture(&gpu, DEPTH, false);
    let lamp_maps = dot_texture(&gpu, DEPTH, true);
    let room_mask = dot_texture(&gpu, wgpu::TextureFormat::R16Uint, false);
    let ao = target(&gpu, wgpu::TextureFormat::R8Unorm, 1, 1, 1);
    gpu.queue.write_texture(
        ao.as_image_copy(),
        &[255],
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: None,
            rows_per_image: None,
        },
        wgpu::Extent3d {
            width: 1,
            height: 1,
            depth_or_array_layers: 1,
        },
    );
    let ao = ao.create_view(&Default::default());
    // The sky's reflections (T-04's atlas): one RGBP texel everywhere, `SKY_TEXEL`.
    let sky = target(&gpu, wgpu::TextureFormat::Rgba8Unorm, 1, 1, 1);
    gpu.queue.write_texture(
        sky.as_image_copy(),
        &SKY_TEXEL,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: None,
            rows_per_image: None,
        },
        wgpu::Extent3d {
            width: 1,
            height: 1,
            depth_or_array_layers: 1,
        },
    );
    let sky = sky.create_view(&Default::default());
    let smp = gpu.device.create_sampler(&wgpu::SamplerDescriptor {
        address_mode_u: wgpu::AddressMode::Repeat,
        address_mode_v: wgpu::AddressMode::Repeat,
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        mipmap_filter: wgpu::MipmapFilterMode::Linear,
        anisotropy_clamp: 8,
        ..Default::default()
    });
    let clamp = gpu.device.create_sampler(&wgpu::SamplerDescriptor {
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        ..Default::default()
    });
    // The sun map's compare, as `lit.wgsl` `sun_shadow` says: reversed-Z, lit where the surface is no farther.
    let cmp = gpu.device.create_sampler(&wgpu::SamplerDescriptor {
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        compare: Some(wgpu::CompareFunction::GreaterEqual),
        ..Default::default()
    });
    // The scene's maps; and the same with no sun map, for the pass that draws it.
    let maps_with = |sun: &wgpu::TextureView| {
        group(
            &gpu,
            &layouts.scene[2],
            &[
                wgpu::BindingResource::TextureView(&albedo),
                wgpu::BindingResource::TextureView(&normal),
                wgpu::BindingResource::Sampler(&smp),
                wgpu::BindingResource::TextureView(sun),
                wgpu::BindingResource::TextureView(&lamp_maps),
                wgpu::BindingResource::Sampler(&cmp),
                wgpu::BindingResource::TextureView(&room_mask),
                wgpu::BindingResource::TextureView(&ao),
                wgpu::BindingResource::TextureView(&sky),
                // (No clouds' shadows: the frame block's strength is 0.)
                wgpu::BindingResource::TextureView(&ao),
                // (The trees' cards' pictures and their sampler: nothing here reads them.)
                wgpu::BindingResource::TextureView(&albedo),
                wgpu::BindingResource::Sampler(&smp),
            ],
        )
    };
    let (maps_group, caster_maps) = (maps_with(&sun_view), maps_with(&no_sun));

    let colour = target(&gpu, key.scene, W, H, 4).create_view(&Default::default());
    let depth = target(&gpu, DEPTH, W, H, 4).create_view(&Default::default());
    let resolved = target(&gpu, key.scene, W, H, 1).create_view(&Default::default());
    let shown = target(&gpu, wgpu::TextureFormat::Rgba8Unorm, W, H, 1);
    let shown_view = shown.create_view(&Default::default());
    let post_group = group(
        &gpu,
        &layouts.post,
        &[
            wgpu::BindingResource::TextureView(&resolved),
            wgpu::BindingResource::Sampler(&clamp),
            post_buffer.as_entire_binding(),
            // (The bloom's place: no strength in `PostBlock::new`.)
            wgpu::BindingResource::TextureView(&resolved),
        ],
    );
    let read = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: (W * H * 4) as u64,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });

    // The light at 8 hours, the play camera's lens from the south-west, the sun map over the lot.
    let mut light = Lighting::default();
    lighting_at(8.0 * 60.0, &LOOK, &mut light);
    let eye = [-17.0, 15.0, 19.0];
    let mut frame = FrameBlock {
        view_proj: mul(
            &perspective(0.7, W as f32 / H as f32, 0.5, 1600.0),
            &look_at(eye, [-1.0, 0.6, 0.0]),
        ),
        eye: [eye[0], eye[1], eye[2], 0.0],
        ..Default::default()
    };
    // Every wall down: the two away walls (kind hide) go, the others (kind keep) stand.
    frame.rooms.cut[0] = 1.0;
    frame.set_light(&light, &LOOK, None);
    frame.set_sky(&SKY_SH);
    frame.set_size(W, H);
    let sun: V3 = [frame.sun_dir[0], frame.sun_dir[1], frame.sun_dir[2]];
    let sun_eye = sun.map(|x| x * 60.0);
    frame.set_sun_map(
        mul(&ortho(SUN_HALF, 1.0, 120.0), &look_at(sun_eye, [0.0; 3])),
        SUN_TEXELS,
        SUN_HALF,
        1.0,
    );
    let mut post = PostBlock::new(&LOOK, W, H);
    post.set_light(&light, &LOOK, 1.0);
    let clear = units::clear_colour(&light);

    let draw = |frame: &FrameBlock, post: &PostBlock| -> Vec<u8> {
        gpu.queue
            .write_buffer(&frame_buffer, 0, bytemuck::bytes_of(frame));
        gpu.queue
            .write_buffer(&post_buffer, 0, bytemuck::bytes_of(post));
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        let scene = |pass: &mut wgpu::RenderPass, which: Pass, maps: &wgpu::BindGroup| {
            pass.set_bind_group(0, &frame_group, &[]);
            pass.set_bind_group(1, &data_group, &[]);
            pass.set_bind_group(2, maps, &[]);
            pass.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
            pass.set_vertex_buffer(0, vertices.slice(..));
            pass.set_pipeline(&pipeline("house", which));
            if which == Pass::Main {
                pass.set_vertex_buffer(1, cuts.slice(..));
            }
            pass.draw_indexed(house.clone(), 0, 0..1);
            pass.set_pipeline(&pipeline("object", which));
            pass.draw_indexed(ground.clone(), 0, 0..1);
            pass.draw_indexed(cube.clone(), 0, boxes.clone());
            pass.draw_indexed(ball.clone(), 0, balls.clone());
        };
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &sun_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(0.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            scene(&mut pass, Pass::Sun, &caster_maps);
        }
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &colour,
                    depth_slice: None,
                    resolve_target: Some(&resolved),
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: clear[0],
                            g: clear[1],
                            b: clear[2],
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Discard,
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
            scene(&mut pass, Pass::Main, &maps_group);
        }
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &shown_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&pipeline("compose", Pass::Post));
            pass.set_bind_group(0, &post_group, &[]);
            pass.draw(0..3, 0..1);
        }
        encoder.copy_texture_to_buffer(
            shown.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &read,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(W * 4),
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
        let out = read.slice(..).get_mapped_range().unwrap().to_vec();
        read.unmap();
        out
    };

    let soft = draw(&frame, &post);
    save("lit-soft.png", &soft);
    frame.set_shading(Shading::Classic);
    let classic = draw(&frame, &post);
    save("lit-classic.png", &classic);
    let processed = post;
    // (The colour itself: the scene draws it encoded, the post shows it as it is.)
    post.set_plain(true);
    frame.set_output(Output::Lit, true);
    let linear = draw(&frame, &post);
    save("lit-linear.png", &linear);
    frame.sun_dir[3] = 0.0;
    let unshadowed = draw(&frame, &post);
    frame.sun_dir[3] = 1.0;
    frame.set_output(Output::Albedo, true);
    let base = draw(&frame, &post);
    save("lit-albedo.png", &base);
    frame.set_output(Output::Normals, true);
    let normals = draw(&frame, &post);
    save("lit-normals.png", &normals);
    assert_eq!(pipelines::made_in_play(), 0);

    // An open patch of ground in the sun, and the ground behind the pillar's middle (1 m up) as the sun sees it.
    let open = pixel(&frame.view_proj, [-12.0, 0.0, -8.0]);
    let behind = pixel(
        &frame.view_proj,
        [
            pillar[0] - sun[0] / sun[1],
            0.0,
            pillar[2] - sun[2] / sun[1],
        ],
    );
    let near = |a: [f32; 3], b: [f32; 3], by: f32| (0..3).all(|k| (a[k] - b[k]).abs() <= by);

    // The base colour: the vertex colour decoded, less a dielectric's reflectance, encoded again.
    let k = 0.96f32.powf(1.0 / 2.2);
    let want = [grass[0], grass[1], grass[2]].map(|c| c as f32 * k);
    assert!(
        near(at(&base, open), want, 1.5),
        "base colour {:?}, not {want:?}",
        at(&base, open)
    );
    // The normal: straight up.
    assert!(
        near(at(&normals, open), [127.5, 255.0, 127.5], 1.5),
        "normal {:?}",
        at(&normals, open)
    );

    // The lit colour of that patch in Classic, before any image processing: the model, worked out here.
    let lin = |c: u8| (c as f64 / 255.0).powf(2.2);
    let f = |x: f32| x as f64;
    let n = [0.0, 1.0, 0.0];
    let v = unit(sub(eye, [-12.0, 0.0, -8.0]));
    let nl = f(sun[1]);
    let h = unit([sun[0] + v[0], sun[1] + v[1], sun[2] + v[2]]);
    let power = 2f64.powf((1.0 - 0.95) * 11.0);
    let blinn = f(dot(h, n)).powf(power) * (power + 2.0) / 8.0;
    let schlick = 0.04 + 0.96 * (1.0 - f(dot(v, h))).powi(5);
    let up = f(frame.hemi[1]) * 0.5 + 0.5;
    let slant = (1.0 - f(v[1])).powi(5);
    // (The reflection is the sky atlas' one texel, RGBP-decoded, at the environment's strength; `harmonics` the ambient.)
    let atlas = |ch: usize| {
        let k = -(SKY_TEXEL[3] as f64 / 255.0) * 7.0 + 8.0;
        (SKY_TEXEL[ch] as f64 / 255.0 * k).powi(2) * f(frame.ground[3])
    };
    let harmonics = |d: [f64; 3], ch: usize| {
        let s = |i: usize| f(frame.sh[i][ch]);
        (s(0)
            + s(1) * d[0]
            + s(2) * d[1]
            + s(3) * d[2]
            + s(4) * d[0] * d[2]
            + s(5) * d[2] * d[1]
            + s(6) * d[1] * d[0]
            + s(7) * (3.0 * d[2] * d[2] - 1.0)
            + s(8) * (d[0] * d[0] - d[1] * d[1]))
            .max(0.0)
            * f(frame.ground[3])
    };
    let gone = f(dot(
        sub(eye, [-12.0, 0.0, -8.0]),
        sub(eye, [-12.0, 0.0, -8.0]),
    ))
    .sqrt()
        * f(frame.fog[3]);
    let left = (-2.2 * gone * gone).exp();
    let mut want = [0.0; 3];
    let mut scene = [0.0; 3];
    for ch in 0..3 {
        let diffuse = lin(grass[ch]) * 0.96;
        let sunlight = f(frame.sun_colour[ch]) * nl;
        let fill = f(frame.ground[ch]) + (f(frame.sky[ch]) - f(frame.ground[ch])) * up;
        let ambient = harmonics([0.0, 1.0, 0.0], ch) * 0.96;
        let mirrored = atlas(ch) * (0.04 + (0.05 - 0.04) * slant);
        let lit =
            diffuse * (fill + sunlight + ambient) + sunlight * blinn * schlick * 2.8 + mirrored;
        let hazed = f(frame.fog[ch]) + (lit - f(frame.fog[ch])) * left;
        want[ch] = (hazed.clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0) as f32;
        scene[ch] = hazed;
    }
    assert!(
        near(at(&linear, open), want, 2.0),
        "lit {:?}, the model has {want:?}",
        at(&linear, open)
    );

    // The same colour through the image processing (exposure, vignette, ACES, gamma, contrast, curves), worked out
    // here too: the Classic picture's patch.
    let want = {
        let p = &processed;
        let (u, v) = (
            (open.0 as f32 + 0.5) / W as f32,
            (open.1 as f32 + 0.5) / H as f32,
        );
        let (x, y) = (
            (u * 2.0 - 1.0) * p.vignette1[0] + p.vignette1[2],
            (v * 2.0 - 1.0) * p.vignette1[1] + p.vignette1[3],
        );
        let k = (x * x + y * y + 1.0).powf(p.vignette2[3]);
        let c: [f32; 3] = std::array::from_fn(|ch| {
            scene[ch] as f32 * p.tone[0] * (p.vignette2[ch] + (1.0 - p.vignette2[ch]) * k)
        });
        let rows = |m: [[f32; 3]; 3], c: [f32; 3]| -> [f32; 3] {
            std::array::from_fn(|r| m[r][0] * c[0] + m[r][1] * c[1] + m[r][2] * c[2])
        };
        let fit = rows(
            [
                [0.59719, 0.35458, 0.04823],
                [0.07600, 0.90834, 0.01566],
                [0.02840, 0.13383, 0.83777],
            ],
            c,
        )
        .map(|v| (v * (v + 0.0245786) - 0.000090537) / (v * (0.983729 * v + 0.4329510) + 0.238081));
        let aces = rows(
            [
                [1.60475, -0.53108, -0.07367],
                [-0.10208, 1.10813, -0.00605],
                [-0.00327, -0.07276, 1.07602],
            ],
            fit,
        );
        let contrast = p.tone[1];
        let c = aces.map(|v| {
            let g = v.clamp(0.0, 1.0).powf(1.0 / 2.2);
            let g = if contrast < 1.0 {
                0.5 + (g - 0.5) * contrast
            } else {
                g + (g * g * (3.0 - 2.0 * g) - g) * (contrast - 1.0)
            };
            g.max(0.0)
        });
        let luma = (0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]).clamp(0.0, 1.0);
        let (high, shadow) = (
            ((luma - 0.5) * 3.0).clamp(0.0, 1.0),
            ((0.5 - luma) * 3.0).clamp(0.0, 1.0),
        );
        let curve: [f32; 4] = std::array::from_fn(|i| {
            p.curve_neutral[i] + high * p.curve_positive[i] - shadow * p.curve_negative[i]
        });
        std::array::from_fn::<f32, 3, _>(|ch| {
            ((luma + (c[ch] * curve[ch] - luma) * curve[3]).clamp(0.0, 1.0) * 255.0).floor()
        })
    };
    assert!(
        near(at(&classic, open), want, 2.0),
        "composed {:?}, the model has {want:?}",
        at(&classic, open)
    );

    // The sun map: the patch behind the pillar is lighter without it, the open one the same.
    let lum = |c: [f32; 3]| 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
    let (shaded, lit) = (lum(at(&linear, behind)), lum(at(&unshadowed, behind)));
    assert!(
        lit > shaded + 12.0,
        "no shadow behind the pillar: {shaded} against {lit} without the map"
    );
    assert!(
        near(at(&unshadowed, open), at(&linear, open), 0.5),
        "a shadow on open ground"
    );

    // Soft is not Classic: its light is the ramp's.
    let apart = soft
        .iter()
        .zip(&classic)
        .filter(|(a, b)| a.abs_diff(**b) > 4)
        .count();
    assert!(
        apart > soft.len() / 10,
        "Soft and Classic differ in {apart} of {} values",
        soft.len()
    );
}
