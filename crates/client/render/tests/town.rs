//! The town's buildings (`wgsl/town.wgsl`) drawn on this machine's GPU through the real pipeline table, pixel by pixel
//! against the golden WGSL (the fragment chunk in `town/ts-chunks.json`) run on the same GPU with the varyings its
//! vertex chunk gives each pixel; and the ground's colour maps (`wgsl/lib/ground_maps.wgsl`) against the golden's
//! `townGround` and `fieldGround` chunks the same way.
//!
//! Also: a picture of a small town by day and by night to judge by eye (`target/tmp/town-{day,night}.png`), and the
//! GPU time of a town view's draw (printed; `--nocapture`).

use client_base::render_types::Shading;
use client_render::device::{Gpu, Hooks, wgpu};
use client_render::pipelines::{self, DEPTH, How, Key, Layouts, Pass, Set};
use client_render::units::{self, FrameBlock, Mat4, Output, PostBlock};
use client_scene::environment::{Lighting, lighting_at};
use client_scene::look::LOOK;
use wgpu::util::DeviceExt;

type V3 = [f32; 3];

/// The sky file's harmonics (`tests/lit.rs`'s).
const SKY_SH: [f32; 27] = [
    0.652261, 0.6652939, 0.6840204, -0.0002548, 0.00024, -0.0068002, 0.5658714, 0.6226198,
    0.7432353, -0.1016733, -0.1066037, -0.1130404, 0.0417731, 0.0410094, 0.0479896, -0.0790211,
    -0.0749315, -0.0720723, 0.0290797, 0.0206776, 0.0115093, -0.0270804, -0.0291205, -0.0356221,
    -0.0578669, -0.0628883, -0.0764026,
];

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
/// Reversed-Z, `hx` × `hy` m either side of the middle.
fn ortho(hx: f32, hy: f32, near: f32, far: f32) -> Mat4 {
    [
        [1.0 / hx, 0.0, 0.0, 0.0],
        [0.0, 1.0 / hy, 0.0, 0.0],
        [0.0, 0.0, -1.0 / (far - near), 0.0],
        [0.0, 0.0, far / (far - near), 1.0],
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

fn srgb_decode(c: V3) -> V3 {
    c.map(|x| x.max(0.0).powf(2.2))
}

// ---- the unit meshes (walls and a gable) ----------------------------------------------------------------------------

/// `encodeFinish(0.8, 0)` (`FINISH` 0.4) in a byte.
const FINISH: u8 = 102;

#[derive(Default)]
struct Mesh {
    vertices: Vec<u8>,
    indices: Vec<u32>,
}

impl Mesh {
    fn count(&self) -> u32 {
        (self.vertices.len() / 32) as u32
    }
    fn vertex(&mut self, p: V3, n: V3, colour: [u8; 4]) {
        self.vertices.extend(bytemuck::bytes_of(&p));
        let snorm = |x: f32| (x * 32767.0).round() as i16;
        self.vertices.extend(bytemuck::bytes_of(&[
            snorm(n[0]),
            snorm(n[1]),
            snorm(n[2]),
            0i16,
        ]));
        self.vertices.extend(colour);
        self.vertices.extend(bytemuck::bytes_of(&[0.0f32, 0.0]));
    }
    /// A flat face (3 or 4 corners) facing `n`.
    fn poly(&mut self, p: &[V3], n: V3, colour: [u8; 4]) {
        let base = self.count();
        let n = unit(n);
        for &q in p {
            self.vertex(q, n, colour);
        }
        for k in 1..p.len() as u32 - 1 {
            let (a, b, c) = (base, base + k, base + k + 1);
            let t = [p[0], p[k as usize], p[k as usize + 1]];
            // In this left-handed view a front's edges cross against its normal.
            if dot(cross(sub(t[1], t[0]), sub(t[2], t[0])), n) < 0.0 {
                self.indices.extend([a, b, c]);
            } else {
                self.indices.extend([a, c, b]);
            }
        }
    }
}

/// The walls (a box, no top or bottom: `'ny py'`) and a gable roof, as `town_view`'s `unit_meshes` has them.
fn unit_meshes() -> (Mesh, std::ops::Range<u32>, std::ops::Range<u32>) {
    let wall = [255, 255, 0, FINISH];
    let mut m = Mesh::default();
    for (n, q) in [
        (
            [1.0, 0.0, 0.0],
            [
                [0.5, 0.0, -0.5],
                [0.5, 0.0, 0.5],
                [0.5, 1.0, 0.5],
                [0.5, 1.0, -0.5],
            ],
        ),
        (
            [-1.0, 0.0, 0.0],
            [
                [-0.5, 0.0, -0.5],
                [-0.5, 0.0, 0.5],
                [-0.5, 1.0, 0.5],
                [-0.5, 1.0, -0.5],
            ],
        ),
        (
            [0.0, 0.0, 1.0],
            [
                [-0.5, 0.0, 0.5],
                [0.5, 0.0, 0.5],
                [0.5, 1.0, 0.5],
                [-0.5, 1.0, 0.5],
            ],
        ),
        (
            [0.0, 0.0, -1.0],
            [
                [-0.5, 0.0, -0.5],
                [0.5, 0.0, -0.5],
                [0.5, 1.0, -0.5],
                [-0.5, 1.0, -0.5],
            ],
        ),
    ] {
        m.poly(&q, n, wall);
    }
    let walls = 0..m.indices.len() as u32;
    let e = 0.5 + 0.035;
    for s in [-1.0f32, 1.0] {
        let q = [
            [-e, 0.0, s * e],
            [e, 0.0, s * e],
            [e, 1.0, 0.0],
            [-e, 1.0, 0.0],
        ];
        // (`facing`: the face's normal on the side of the hint.)
        let n = unit(cross(sub(q[1], q[0]), sub(q[2], q[0])));
        let n = if dot(n, [0.0, 1.0, s]) < 0.0 {
            n.map(|x| -x)
        } else {
            n
        };
        m.poly(&q, n, [0, 255, 0, FINISH]);
    }
    for s in [-1.0f32, 1.0] {
        m.poly(
            &[
                [s * 0.5, 0.0, -0.5],
                [s * 0.5, 0.0, 0.5],
                [s * 0.5, 1.0, 0.0],
            ],
            [s, 0.0, 0.0],
            [255, 247, 0, FINISH],
        );
    }
    let roof = walls.end..m.indices.len() as u32;
    (m, walls, roof)
}

// ---- the copies -----------------------------------------------------------------------------------------------------

/// A building as the town view streams it.
#[derive(Clone, Copy)]
struct Building {
    /// Its middle (x, z), along its ridge (unit, x z), its footprint (w along, d across).
    cx: f32,
    cz: f32,
    ux: f32,
    uz: f32,
    w: f32,
    d: f32,
    /// Its walls' foot, its floor and its eaves (m), its roof's rise.
    base: f32,
    floor: f32,
    top: f32,
    rise: f32,
    wall: V3,
    roof: V3,
    style: f32,
    seed: f32,
    accent: f32,
    lit: f32,
}

impl Building {
    /// The copy's rows (`upload`'s matrix: x along the rectangle, up to the eaves, z across) for the walls or the roof.
    fn rows(&self, roof: bool) -> [[f32; 4]; 3] {
        let (sy, ty) = if roof {
            (self.rise, self.top)
        } else {
            (self.top - self.base, self.base)
        };
        [
            [self.ux * self.w, 0.0, -self.uz * self.d, self.cx],
            [0.0, sy, 0.0, ty],
            [self.uz * self.w, 0.0, self.ux * self.d, self.cz],
        ]
    }
    /// Its look in the arena: three streams.
    fn look(&self) -> [[f32; 4]; 3] {
        [
            [
                self.wall[0],
                self.wall[1],
                self.wall[2],
                self.floor - self.base,
            ],
            [self.roof[0], self.roof[1], self.roof[2], self.style],
            [self.seed, self.top - self.floor, self.accent, self.lit],
        ]
    }
}

fn instance(rows: [[f32; 4]; 3], extra: u32) -> [u8; 64] {
    let mut out = [0u8; 64];
    out[..48].copy_from_slice(bytemuck::bytes_of(&rows));
    out[48..52].copy_from_slice(&u32::MAX.to_le_bytes());
    out[52..56].copy_from_slice(&extra.to_le_bytes());
    out
}

/// The town's material row: the lit windows' glow and the fade (`town.wgsl`'s header).
fn material(glow: V3, fade: f32) -> [u8; 112] {
    let mut out = [0u8; 112];
    out[16..32].copy_from_slice(bytemuck::bytes_of(&[1.0f32, 1.0, 0.0, 0.0]));
    out[32..48].copy_from_slice(bytemuck::bytes_of(&[1.0f32, 0.0, 1.0, 0.0]));
    out[48..64].copy_from_slice(bytemuck::bytes_of(&[glow[0], glow[1], glow[2], fade]));
    out[64..80].copy_from_slice(bytemuck::bytes_of(&[1.0f32; 4]));
    out
}

// ---- the rig --------------------------------------------------------------------------------------------------------

fn target(gpu: &Gpu, format: wgpu::TextureFormat, w: u32, h: u32, samples: u32) -> wgpu::Texture {
    gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d {
            width: w,
            height: h,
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
                | wgpu::BufferUsages::INDEX
                | wgpu::BufferUsages::COPY_DST
                | wgpu::BufferUsages::COPY_SRC,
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

fn read_back(gpu: &Gpu, buffer: &wgpu::Buffer) -> Vec<u8> {
    buffer
        .slice(..)
        .map_async(wgpu::MapMode::Read, |r| r.unwrap());
    gpu.device
        .poll(wgpu::PollType::wait_indefinitely())
        .unwrap();
    let out = buffer.slice(..).get_mapped_range().unwrap().to_vec();
    buffer.unmap();
    out
}

fn f16_to_f32(h: u16) -> f32 {
    let (s, e, m) = ((h >> 15) as u32, ((h >> 10) & 31) as u32, (h & 1023) as u32);
    let v = if e == 0 {
        m as f32 * 2f32.powi(-24)
    } else if e == 31 {
        f32::INFINITY
    } else {
        (1.0 + m as f32 / 1024.0) * 2f32.powi(e as i32 - 15)
    };
    if s == 1 { -v } else { v }
}

struct Rig {
    gpu: Gpu,
    layouts: Layouts,
    set: Set,
    key: Key,
}

fn rig(samples: u32) -> Option<Rig> {
    let hooks = Hooks {
        lost: |_| {},
        error: |e| panic!("{e}"),
        now: || 0.0,
    };
    let Ok(gpu) = pollster::block_on(Gpu::new(None, 64, 64, hooks)) else {
        eprintln!("no GPU here: skipped");
        return None;
    };
    let layouts = Layouts::new(&gpu.device);
    let key = Key {
        samples,
        scene: wgpu::TextureFormat::Rgba16Float,
        canvas: gpu.format,
        prepass: samples > 1,
        lamp_shadows: true,
        anisotropy: 8,
    };
    let (set, fill) = Set::start(&gpu, &layouts, key, How::default());
    pollster::block_on(fill);
    Some(Rig {
        gpu,
        layouts,
        set,
        key,
    })
}

/// A town on the GPU: its copies, look rows, material and the scene's groups.
struct Town {
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    frame: wgpu::Buffer,
    materials: wgpu::Buffer,
    frame_group: wgpu::BindGroup,
    data_group: wgpu::BindGroup,
    maps_group: wgpu::BindGroup,
    walls: std::ops::Range<u32>,
    roof: std::ops::Range<u32>,
    /// The walls' copies first, then the roofs'.
    count: u32,
}

impl Town {
    fn new(r: &Rig, buildings: &[Building]) -> Town {
        let gpu = &r.gpu;
        let (mesh, walls, roof) = unit_meshes();
        let mut instances = Vec::new();
        let mut arena = Vec::new();
        for (i, b) in buildings.iter().enumerate() {
            instances.extend(instance(b.rows(false), (i as u32 * 3) << 1));
            arena.extend(b.look());
        }
        for (i, b) in buildings.iter().enumerate() {
            instances.extend(instance(b.rows(true), ((i as u32 * 3) << 1) | 1));
        }
        let count = buildings.len() as u32;
        let visible: Vec<u32> = (0..count * 2).collect();
        let frame = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: size_of::<FrameBlock>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let materials = storage(gpu, &material([0.0; 3], 1.0));
        let data = [
            storage(gpu, &instances),
            storage(gpu, bytemuck::cast_slice(&visible)),
            materials.clone(),
            storage(gpu, &[0; 160]),
            storage(gpu, &[0; 128]),
            storage(gpu, bytemuck::cast_slice(&arena)),
        ];
        let data: Vec<_> = data.iter().map(|b| b.as_entire_binding()).collect();
        let maps = dot_texture(gpu, wgpu::TextureFormat::Rgba8Unorm, true);
        let sun = dot_texture(gpu, DEPTH, false);
        let lamp = dot_texture(gpu, DEPTH, true);
        let mask = dot_texture(gpu, wgpu::TextureFormat::R16Uint, false);
        let ao = dot_texture(gpu, wgpu::TextureFormat::R8Unorm, false);
        let smp = gpu.device.create_sampler(&Default::default());
        let cmp = gpu.device.create_sampler(&wgpu::SamplerDescriptor {
            compare: Some(wgpu::CompareFunction::GreaterEqual),
            ..Default::default()
        });
        let maps_group = group(
            gpu,
            &r.layouts.scene[2],
            &[
                wgpu::BindingResource::TextureView(&maps),
                wgpu::BindingResource::TextureView(&maps),
                wgpu::BindingResource::Sampler(&smp),
                wgpu::BindingResource::TextureView(&sun),
                wgpu::BindingResource::TextureView(&lamp),
                wgpu::BindingResource::Sampler(&cmp),
                wgpu::BindingResource::TextureView(&mask),
                wgpu::BindingResource::TextureView(&ao),
                // (The sky atlas: any float map will do here.)
                wgpu::BindingResource::TextureView(&ao),
                // (No clouds' shadows: the frame block's strength is 0.)
                wgpu::BindingResource::TextureView(&ao),
                // (The trees' cards' pictures and their sampler: nothing here reads them.)
                wgpu::BindingResource::TextureView(&maps),
                wgpu::BindingResource::Sampler(&smp),
            ],
        );
        Town {
            vertices: storage(gpu, &mesh.vertices),
            indices: storage(gpu, bytemuck::cast_slice(&mesh.indices)),
            frame_group: group(gpu, &r.layouts.scene[0], &[frame.as_entire_binding()]),
            data_group: group(gpu, &r.layouts.scene[1], &data),
            frame,
            materials,
            maps_group,
            walls,
            roof,
            count,
        }
    }

    /// Records the town's two draws (walls, roofs) into `pass` with `pipeline`.
    fn draw(&self, pass: &mut wgpu::RenderPass, pipeline: &wgpu::RenderPipeline) {
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &self.frame_group, &[]);
        pass.set_bind_group(1, &self.data_group, &[]);
        pass.set_bind_group(2, &self.maps_group, &[]);
        pass.set_index_buffer(self.indices.slice(..), wgpu::IndexFormat::Uint32);
        pass.set_vertex_buffer(0, self.vertices.slice(..));
        pass.draw_indexed(self.walls.clone(), 0, 0..self.count);
        pass.draw_indexed(self.roof.clone(), 0, self.count..self.count * 2);
    }
}

/// The main pass of `town` into a `w` × `h` float picture with nothing else (cleared to -1), read back as rgba.
fn draw_float(
    r: &Rig,
    town: &Town,
    frame: &FrameBlock,
    glow: V3,
    fade: f32,
    w: u32,
    h: u32,
) -> Vec<[f32; 4]> {
    let gpu = &r.gpu;
    gpu.queue
        .write_buffer(&town.frame, 0, bytemuck::bytes_of(frame));
    gpu.queue
        .write_buffer(&town.materials, 0, &material(glow, fade));
    let colour = target(gpu, r.key.scene, w, h, 1);
    let depth = target(gpu, DEPTH, w, h, 1);
    let row = (w * 8).next_multiple_of(256);
    let read = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: (row * h) as u64,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let pipeline = r
        .set
        .render(pipelines::find("town_building", Pass::Main).unwrap());
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &colour.create_view(&Default::default()),
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color {
                        r: -1.0,
                        g: -1.0,
                        b: -1.0,
                        a: 1.0,
                    }),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &depth.create_view(&Default::default()),
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(0.0),
                    store: wgpu::StoreOp::Discard,
                }),
                stencil_ops: None,
            }),
            ..Default::default()
        });
        town.draw(&mut pass, &pipeline);
    }
    encoder.copy_texture_to_buffer(
        colour.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &read,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(row),
                rows_per_image: None,
            },
        },
        wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
    );
    gpu.queue.submit([encoder.finish()]);
    let bytes = read_back(gpu, &read);
    let mut out = Vec::with_capacity((w * h) as usize);
    for y in 0..h {
        for x in 0..w {
            let i = (y * row + x * 8) as usize;
            let c: [u16; 4] = bytemuck::pod_read_unaligned(&bytes[i..i + 8]);
            out.push(c.map(f16_to_f32));
        }
    }
    out
}

// ---- the golden fragment chunk on the GPU ---------------------------------------------------------------------------

const CHUNKS: &str = include_str!("town/ts-chunks.json");

/// A chunk's text from the goldens, its preprocessor lines dropped.
fn chunk(feature: &str, slot: &str) -> String {
    let json: serde_json::Value = serde_json::from_str(CHUNKS).unwrap();
    json[feature][slot]
        .as_str()
        .unwrap()
        .lines()
        .filter(|l| !l.trim_start().starts_with('#'))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The golden town fragment chunk as a function of its varyings and its two derivatives (`fw`: `fwidth(tU)`,
/// `fwidth(tw.y) / 3`); the dither's lines out (checked apart). Returns (dAlbedo, gameTownLit).
fn golden_town_function() -> String {
    let decl: String = chunk("town", "psDecl")
        .lines()
        .filter(|l| {
            let t = l.trim_start();
            !t.starts_with("varying") && !t.starts_with("uniform")
        })
        .collect::<Vec<_>>()
        .join("\n");
    let body = chunk("town", "albedo");
    let mut kept = Vec::new();
    for l in body.lines() {
        if l.contains("pcPosition") || l.contains("discard") {
            continue;
        }
        kept.push(
            l.replace("fwidth(tU)", "golden_fw.x")
                .replace("fwidth(tw.y) / 3.0", "golden_fw.y")
                .replace("vTownWin", "golden_win")
                .replace("vTownCol", "golden_col")
                .replace("vTownSeed", "golden_seed"),
        );
    }
    let body = kept.join("\n");
    assert!(
        !body.contains("fwidth") && !body.contains("uniform."),
        "{body}"
    );
    format!(
        "{decl}\nfn golden_town(golden_col: vec4f, golden_win: vec4f, golden_seed: vec3f, \
         golden_fw: vec2f) -> vec4f {{\n\
         var dAlbedo = vec3f(0.0);\n{body}\nreturn vec4f(dAlbedo, gameTownLit);\n}}\n"
    )
}

/// The varyings of a case (`col`, `win`, `seed` as vec4s, `fw` in a fourth) run through the golden chunk on the GPU.
fn run_golden(
    r: &Rig,
    entry_src: &str,
    entry: &str,
    input: &[[f32; 4]],
    per: usize,
) -> Vec<[f32; 4]> {
    let gpu = &r.gpu;
    let module = gpu
        .device
        .create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("golden chunks"),
            source: wgpu::ShaderSource::Wgsl(entry_src.into()),
        });
    let pipeline = gpu
        .device
        .create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: None,
            layout: None,
            module: &module,
            entry_point: Some(entry),
            compilation_options: Default::default(),
            cache: None,
        });
    let cases = input.len() / per;
    let inp = storage(gpu, bytemuck::cast_slice(input));
    let out = storage(gpu, &vec![0u8; cases * 16]);
    let read = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: (cases * 16) as u64,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let bind = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: inp.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: out.as_entire_binding(),
            },
        ],
    });
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_compute_pass(&Default::default());
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &bind, &[]);
        let groups = cases.div_ceil(64) as u32;
        pass.dispatch_workgroups(groups.min(65535), groups.div_ceil(65535), 1);
    }
    encoder.copy_buffer_to_buffer(&out, 0, &read, 0, (cases * 16) as u64);
    gpu.queue.submit([encoder.finish()]);
    bytemuck::cast_slice(&read_back(gpu, &read)).to_vec()
}

const GOLDEN_ENTRY: &str = "
@group(0) @binding(0) var<storage, read> golden_in: array<vec4f>;
@group(0) @binding(1) var<storage, read_write> golden_out: array<vec4f>;
@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3u) {
    let i = id.x + id.y * 65535u * 64u;
    if (i >= arrayLength(&golden_out)) { return; }
    gameTownLit = 0.0;
    let a = golden_in[i * 4u];
    let b = golden_in[i * 4u + 1u];
    let c = golden_in[i * 4u + 2u];
    let d = golden_in[i * 4u + 3u];
    golden_out[i] = golden_town(a, b, c.xyz, d.xy);
}
";

// ---- the cases ------------------------------------------------------------------------------------------------------

const W: u32 = 1024;
const H: u32 = 512;

fn building(cx: f32, w: f32, eaves: f32, style: f32, seed: f32, accent: f32, lit: f32) -> Building {
    Building {
        cx,
        cz: 0.0,
        ux: 1.0,
        uz: 0.0,
        w,
        d: 8.0,
        base: -0.6,
        floor: 0.0,
        top: eaves,
        rise: 3.0,
        wall: [0.86, 0.78, 0.62],
        roof: [0.62, 0.27, 0.18],
        style,
        seed,
        accent,
        lit,
    }
}

/// Six buildings in a row facing +z (the eye's way), one of them turned to show its end: a house, a shop, flats, a
/// barn (no windows), a shop end on (no shopfront: 0.6 of a long face), a shop in another colour.
fn street() -> Vec<Building> {
    let mut end = building(56.0, 14.0, 6.5, 2.0, 0.731, 0.9, 0.95);
    // (Turned a quarter: its ridge along z, its +x end towards the eye.)
    (end.ux, end.uz, end.d) = (0.0, 1.0, 9.0);
    vec![
        building(-48.0, 12.0, 6.2, 1.0, 0.123, 0.1, 0.45),
        building(-30.0, 16.0, 9.0, 2.0, 0.456, 0.6, 0.95),
        building(-6.0, 22.0, 15.0, 3.0, 0.789, 0.3, 0.5),
        building(17.0, 10.0, 5.0, 0.0, 0.314, 0.2, 0.4),
        building(36.0, 18.0, 8.0, 2.0, 0.271, 0.4, 0.95),
        end,
    ]
}

/// The face of `b` the eye sees at world `p` (x, y on its front plane): the varyings the golden vertex chunk gives it
/// (`col`, `win`, `seed` and the two derivatives at `per_px` m a pixel), or None off it or within a pixel of its edge.
fn varyings(b: &Building, p: [f32; 2], per_px: [f32; 2]) -> Option<[[f32; 4]; 4]> {
    let turned = b.uz != 0.0;
    let half = if turned { b.d * 0.5 } else { b.w * 0.5 };
    let (dx, y) = (p[0] - b.cx, p[1] - b.base);
    let edge = 1.5 * per_px[0].max(per_px[1]);
    if dx.abs() > half - edge || y < edge || y > b.top - b.base - edge {
        return None;
    }
    // Along the face: the unit mesh's x times its scale on a long face; on an end (normal x) its z times its scale,
    // which the quarter turn lays along -x.
    let along = if turned { -dx } else { dx };
    let windows = if turned { 0.6 } else { 1.0 };
    let col = srgb_decode(b.wall);
    let bay = if b.style > 2.5 { 2.3 } else { 2.7 };
    Some([
        [col[0], col[1], col[2], windows],
        [along, y - (b.floor - b.base), b.top - b.floor, b.style],
        [b.seed, b.lit, b.accent, 0.0],
        [per_px[0] / bay, per_px[1] / 3.0, 0.0, 0.0],
    ])
}

/// The front view: an orthographic eye on the street from +z, `hx` m either side.
fn front(hx: f32) -> FrameBlock {
    let hy = hx * H as f32 / W as f32;
    let eye = [0.0, hy - 2.0, 200.0];
    let mut f = FrameBlock {
        view_proj: mul(
            &ortho(hx, hy, 1.0, 400.0),
            &look_at(eye, [0.0, hy - 2.0, 0.0]),
        ),
        eye: [eye[0], eye[1], eye[2], 0.0],
        ..Default::default()
    };
    f.set_size(W, H);
    f
}

/// A pixel's world point on the front plane in `front(hx)` (the eye's right is world -x).
fn world_at(hx: f32, x: u32, y: u32) -> [f32; 2] {
    let hy = hx * H as f32 / W as f32;
    let nx = (x as f32 + 0.5) / W as f32 * 2.0 - 1.0;
    let ny = 1.0 - (y as f32 + 0.5) / H as f32 * 2.0;
    [-nx * hx, hy - 2.0 + ny * hy]
}

#[test]
fn the_town_buildings_match_the_golden_pixel_for_pixel() {
    let Some(r) = rig(1) else {
        return;
    };
    let buildings = street();
    let town = Town::new(&r, &buildings);
    let golden_src = format!("{}{GOLDEN_ENTRY}", golden_town_function());

    // Near (64 m across: windows 15 pixels wide) and far (600 m: a bay under a pixel, the pattern its average).
    for hx in [64.0f32, 300.0] {
        let per_px = [2.0 * hx / W as f32, 2.0 * hx / W as f32];
        let mut frame = front(hx);
        frame.set_output(Output::Albedo, false);
        let base = draw_float(&r, &town, &frame, [0.0; 3], 1.0, W, H);
        // Lit windows: the same with no light and a glow of 1000.
        frame.set_output(Output::Lit, false);
        frame.set_shading(Shading::Classic);
        frame.sun_colour = [0.0; 4];
        frame.sky = [0.0; 4];
        frame.ground[0..3].copy_from_slice(&[0.0; 3]);
        frame.ground[3] = 0.0;
        let glowing = draw_float(&r, &town, &frame, [1000.0; 3], 1.0, W, H);
        let dark = draw_float(&r, &town, &frame, [0.0; 3], 1.0, W, H);

        let mut pixels = Vec::new();
        let mut input = Vec::new();
        for y in 0..H {
            for x in 0..W {
                let p = world_at(hx, x, y);
                if let Some(v) = buildings.iter().find_map(|b| varyings(b, p, per_px)) {
                    pixels.push((y * W + x) as usize);
                    input.extend(v);
                }
            }
        }
        let want = run_golden(&r, &golden_src, "main", &input, 4);
        let (mut worst, mut worst_lit, mut window_px, mut lit_px) = (0.0f32, 0.0f32, 0, 0);
        for (k, &i) in pixels.iter().enumerate() {
            let w = want[k];
            // (Albedo mode shows the base colour: a dielectric's diffuse share, × 0.96.)
            let got = base[i];
            for c in 0..3 {
                worst = worst.max((got[c] / 0.96 - w[c]).abs());
            }
            let lit = (glowing[i][0] - dark[i][0]) / 1000.0;
            // (Which bay and storey a pixel is in is not asked within a hair of their edges: the GPU interpolates
            // the face's metres to about a millimetre, and which window's hash a pixel takes flips there.)
            let v = &input[k * 4..k * 4 + 4];
            let u = v[1][0] / if v[1][3] > 2.5 { 2.3 } else { 2.7 } + 0.5;
            let s = v[1][1] / 3.0;
            if (u - u.round()).abs() > 0.002 && (s - s.round()).abs() > 0.002 {
                worst_lit = worst_lit.max((lit - w[3]).abs());
            }
            window_px += usize::from(w[0] < 0.2);
            lit_px += usize::from(w[3] > 0.5);
        }
        println!(
            "{hx} m: {} face pixels, {window_px} of glass, {lit_px} lit; worst albedo {worst:.5}, worst lit {worst_lit:.5}",
            pixels.len()
        );
        assert!(
            pixels.len() > if hx < 100.0 { 20_000 } else { 1_000 },
            "{}",
            pixels.len()
        );
        assert!(worst < 0.004, "albedo off by {worst}");
        assert!(worst_lit < 0.01, "lit off by {worst_lit}");
        if hx < 100.0 {
            assert!(window_px > 5_000 && lit_px > 1_000, "{window_px} {lit_px}");
        }
        // The roofs (no windows: the roof's colour) and the barn's wall: plain colours.
        let roof = srgb_decode(buildings[0].roof);
        let (x, y) = (
            ((1.0 - buildings[0].cx / hx) * 0.5 * W as f32) as u32,
            ((1.0
                - (buildings[0].top + 0.8 - (hx * H as f32 / W as f32 - 2.0))
                    / (hx * H as f32 / W as f32))
                * 0.5
                * H as f32) as u32,
        );
        let got = base[(y * W + x) as usize];
        assert!(
            (0..3).all(|c| (got[c] / 0.96 - roof[c]).abs() < 0.004),
            "roof {got:?} not {roof:?}"
        );
    }
}

#[test]
fn the_town_fades_in_by_its_dither() {
    let Some(r) = rig(1) else {
        return;
    };
    let buildings = street();
    let town = Town::new(&r, &buildings);
    let hx = 64.0;
    let mut frame = front(hx);
    frame.set_output(Output::Albedo, false);
    for fade in [0.25f32, 0.5, 0.9] {
        let got = draw_float(&r, &town, &frame, [0.0; 3], fade, W, H);
        let (mut faces, mut wrong, mut kept) = (0, 0, 0);
        for y in 0..H {
            for x in 0..W {
                let p = world_at(hx, x, y);
                if buildings.iter().any(|b| varyings(b, p, [0.2; 2]).is_some()) {
                    faces += 1;
                    let px = [x as f32, y as f32];
                    let ign = (52.982_918_f32 * (px[0] * 0.06711056 + px[1] * 0.00583715).fract())
                        .fract();
                    let shown = got[(y * W + x) as usize][0] >= 0.0;
                    kept += usize::from(shown);
                    wrong += usize::from(shown != (ign < fade));
                }
            }
        }
        let share = kept as f32 / faces as f32;
        println!("fade {fade}: {share:.4} kept, {wrong} of {faces} unlike the noise");
        assert!((share - fade).abs() < 0.02, "{share}");
        // (The noise on the CPU and on the GPU round alike but at a threshold's hair.)
        assert!(wrong * 1000 < faces, "{wrong}");
    }
}

// ---- the ground's maps -----------------------------------------------------------------------------------------------

#[test]
fn the_ground_maps_lay_over_as_the_golden() {
    let Some(r) = rig(1) else {
        return;
    };
    // The golden's two chunks as functions of (albedo, world, the map's texel, area, blend); ours beside them.
    let golden = |feature: &str, prefix: &str| {
        chunk(feature, "albedo")
            .replace("gamePos(vPositionW)", "golden_world")
            .replace(
                &format!(
                    "textureSample(game_{prefix}, game_{prefix}Sampler, {}Uv)",
                    if prefix == "townMap" { "tg" } else { "fm" }
                ),
                "golden_m",
            )
            .replace("uniform.game_townMapArea", "golden_area")
            .replace("uniform.game_fieldArea", "golden_area")
            .replace("uniform.game_townGround", "golden_blend")
    };
    let ours = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/src/wgsl/lib/ground_maps.wgsl"
    ))
    .unwrap();
    let src = format!(
        "{ours}
fn golden_town(albedo: vec3f, golden_world: vec3f, golden_m: vec4f, golden_area: vec4f, golden_blend: f32) -> vec3f {{
    var dAlbedo = albedo;
{}
    return dAlbedo;
}}
fn golden_field(albedo: vec3f, golden_world: vec3f, golden_m: vec4f, golden_area: vec4f) -> vec3f {{
    var dAlbedo = albedo;
{}
    return dAlbedo;
}}
@group(0) @binding(0) var<storage, read> golden_in: array<vec4f>;
@group(0) @binding(1) var<storage, read_write> golden_out: array<vec4f>;
@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3u) {{
    let i = id.x;
    if (i * 4u >= arrayLength(&golden_out)) {{ return; }}
    let a = golden_in[i * 4u];
    let w = golden_in[i * 4u + 1u];
    let m = golden_in[i * 4u + 2u];
    let area = golden_in[i * 4u + 3u];
    let uv = ground_map_uv(w.xyz, area);
    golden_out[i * 4u] = vec4f(golden_town(a.xyz, w.xyz, m, area, a.w), 0.0);
    golden_out[i * 4u + 1u] = vec4f(ground_map_over(a.xyz, m, uv, a.w), 0.0);
    golden_out[i * 4u + 2u] = vec4f(golden_field(a.xyz, w.xyz, m, area), 0.0);
    golden_out[i * 4u + 3u] = vec4f(ground_map_over(a.xyz, m, uv, 1.0), 0.0);
}}
",
        golden("townGround", "townMap"),
        golden("fieldGround", "fieldMap")
    );
    assert!(
        !src.contains("textureSample") && !src.contains("uniform."),
        "{src}"
    );
    // Cases: inside and outside the area, on its edges, clear, half and whole coverage, blends 0, 0.4, 1.
    let mut input = Vec::new();
    let area = [-300.0f32, 120.0, 1.0 / 800.0, 1.0 / 600.0];
    let mut n = 0;
    for (wx, wz) in [
        (0.0, 300.0),
        (-300.0, 120.0),
        (500.0, 720.0),
        (-301.0, 300.0),
        (200.0, 721.0),
        (499.0, 119.0),
    ] {
        for m in [
            [0.0f32, 0.0, 0.0, 0.0],
            [0.2, 0.15, 0.1, 0.5],
            [0.4, 0.42, 0.45, 1.0],
            [0.001, 0.002, 0.0, 0.002],
        ] {
            for blend in [0.0f32, 0.4, 1.0] {
                input.push([0.3, 0.5, 0.2, blend]);
                input.push([wx, 7.0, wz, 0.0]);
                input.push(m);
                input.push(area);
                n += 1;
            }
        }
    }
    let out = run_golden(&r, &src, "main", &input, 1);
    let mut worst = 0.0f32;
    for k in 0..n {
        for (a, b) in [(4 * k, 4 * k + 1), (4 * k + 2, 4 * k + 3)] {
            for c in 0..3 {
                worst = worst.max((out[a][c] - out[b][c]).abs());
            }
        }
    }
    println!("{n} cases, worst {worst}");
    assert!(worst < 1e-6, "{worst}");
}

// ---- a picture, and the draw's cost ----------------------------------------------------------------------------------

/// A town of `n` × `n` buildings on 24 m plots, each its own look (`seed` by plot).
fn grid(n: i32) -> Vec<Building> {
    let mut out = Vec::new();
    let hash = |i: i32, k: u32| {
        ((i as u32)
            .wrapping_mul(2654435761)
            .wrapping_add(k.wrapping_mul(40503))
            % 1000) as f32
            / 1000.0
    };
    for i in 0..n * n {
        let (gx, gz) = ((i % n - n / 2) as f32 * 24.0, (i / n - n / 2) as f32 * 24.0);
        let s = hash(i, 1);
        let style = [1.0, 1.0, 2.0, 3.0, 1.0, 0.0][(s * 6.0) as usize];
        let storeys = if style > 2.5 {
            3.0 + (hash(i, 2) * 4.0).floor()
        } else {
            1.0 + (hash(i, 2) * 2.0).floor()
        };
        let turned = hash(i, 3) > 0.5;
        let walls = [
            [0.86, 0.78, 0.62],
            [0.78, 0.52, 0.42],
            [0.92, 0.88, 0.8],
            [0.7, 0.68, 0.64],
        ];
        let roofs = [[0.62, 0.27, 0.18], [0.72, 0.4, 0.22], [0.35, 0.36, 0.4]];
        let (w, d) = (10.0 + hash(i, 4) * 8.0, 7.0 + hash(i, 5) * 3.0);
        out.push(Building {
            cx: gx,
            cz: gz,
            ux: if turned { 0.0 } else { 1.0 },
            uz: if turned { 1.0 } else { 0.0 },
            w,
            d,
            base: -0.4,
            floor: 0.0,
            top: storeys * 3.0 - 0.2,
            rise: d * 0.5 * (34f32).to_radians().tan(),
            wall: walls[(hash(i, 6) * 4.0) as usize],
            roof: roofs[(hash(i, 7) * 3.0) as usize],
            style,
            seed: hash(i, 8),
            accent: hash(i, 9),
            lit: [0.45, 0.45, 0.95, 0.5, 0.45, 0.4][(s * 6.0) as usize],
        });
    }
    out
}

#[test]
fn a_town_by_day_and_night_and_its_cost() {
    let Some(r) = rig(4) else {
        return;
    };
    let gpu = &r.gpu;
    let (w, h) = (1920u32, 1080u32);
    let buildings = grid(40);
    let town = Town::new(&r, &buildings);
    let eye = [-260.0, 420.0, 520.0];
    let colour = target(gpu, r.key.scene, w, h, 4).create_view(&Default::default());
    let depth = target(gpu, DEPTH, w, h, 4).create_view(&Default::default());
    let resolved = target(gpu, r.key.scene, w, h, 1).create_view(&Default::default());
    let shown = target(gpu, wgpu::TextureFormat::Rgba8Unorm, w, h, 1);
    let post_buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: size_of::<PostBlock>() as u64,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let clamp = gpu.device.create_sampler(&Default::default());
    let post_group = group(
        gpu,
        &r.layouts.post,
        &[
            wgpu::BindingResource::TextureView(&resolved),
            wgpu::BindingResource::Sampler(&clamp),
            post_buffer.as_entire_binding(),
            wgpu::BindingResource::TextureView(&resolved),
        ],
    );
    let read = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: (w * h * 4) as u64,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let town_pipeline = r
        .set
        .render(pipelines::find("town_building", Pass::Main).unwrap());
    let compose = r
        .set
        .render(pipelines::find("compose", Pass::Post).unwrap());

    // One frame: the main pass (the town in it when `town_on`) and, when `picture`, the compose and its read-back.
    let frame_of = |minute: f64, glow: f32, town_on: bool, picture: Option<&str>| {
        let mut light = Lighting::default();
        lighting_at(minute, &LOOK, &mut light);
        let mut f = FrameBlock {
            view_proj: mul(
                &perspective(0.6, w as f32 / h as f32, 2.0, 4000.0),
                &look_at(eye, [40.0, 0.0, -40.0]),
            ),
            eye: [eye[0], eye[1], eye[2], 0.0],
            ..Default::default()
        };
        f.set_light(&light, &LOOK, None);
        f.set_sky(&SKY_SH);
        // (No haze: the town view's is the land's; here it would hide the buildings.)
        f.fog[3] = 0.0;
        f.set_size(w, h);
        let mut post = PostBlock::new(&LOOK, w, h);
        post.set_light(&light, &LOOK, 1.0);
        gpu.queue
            .write_buffer(&town.frame, 0, bytemuck::bytes_of(&f));
        gpu.queue.write_buffer(
            &town.materials,
            0,
            &material([1.0 * glow, 0.78 * glow, 0.45 * glow], 1.0),
        );
        gpu.queue
            .write_buffer(&post_buffer, 0, bytemuck::bytes_of(&post));
        let clear = units::clear_colour(&light);
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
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
            if town_on {
                town.draw(&mut pass, &town_pipeline);
            }
        }
        if picture.is_some() {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &shown.create_view(&Default::default()),
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&compose);
            pass.set_bind_group(0, &post_group, &[]);
            pass.draw(0..3, 0..1);
        }
        if picture.is_some() {
            encoder.copy_texture_to_buffer(
                shown.as_image_copy(),
                wgpu::TexelCopyBufferInfo {
                    buffer: &read,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(w * 4),
                        rows_per_image: None,
                    },
                },
                wgpu::Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                },
            );
        }
        gpu.queue.submit([encoder.finish()]);
        if let Some(name) = picture {
            let rgba = read_back(gpu, &read);
            let path = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
            let mut e = png::Encoder::new(
                std::io::BufWriter::new(std::fs::File::create(&path).unwrap()),
                w,
                h,
            );
            e.set_color(png::ColorType::Rgba);
            e.set_depth(png::BitDepth::Eight);
            e.write_header().unwrap().write_image_data(&rgba).unwrap();
            println!("{}", path.display());
        }
    };

    frame_of(13.0 * 60.0, 0.0, true, Some("town-day.png"));
    frame_of(22.0 * 60.0, 1.6, true, Some("town-night.png"));
    // The cost: frames back to back (the GPU at its full clock), with and without the town, the difference a frame.
    // (Pass timestamps on this GPU read the time between stages, not a pass' work: PERF-1's note.)
    let run = |town_on: bool| {
        for _ in 0..20 {
            frame_of(13.0 * 60.0, 0.0, town_on, None);
        }
        gpu.device
            .poll(wgpu::PollType::wait_indefinitely())
            .unwrap();
        let t = std::time::Instant::now();
        for _ in 0..200 {
            frame_of(13.0 * 60.0, 0.0, town_on, None);
        }
        gpu.device
            .poll(wgpu::PollType::wait_indefinitely())
            .unwrap();
        t.elapsed().as_secs_f64() * 1000.0 / 200.0
    };
    let mut with = Vec::new();
    let mut without = Vec::new();
    for _ in 0..5 {
        with.push(run(true));
        without.push(run(false));
    }
    with.sort_by(f64::total_cmp);
    without.sort_by(f64::total_cmp);
    println!(
        "a frame with the town {:.3} ms, without {:.3} ms (medians of 5 × 200): the town's draw {:.3} ms",
        with[2],
        without[2],
        with[2] - without[2]
    );
}
