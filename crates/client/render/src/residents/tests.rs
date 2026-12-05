//! The residents on the GPU: `residentProps.test.ts`'s counterpart, the skin pass against the same sums on the CPU,
//! residents drawn through a lot, and the measure of the skin pass against skinning in the vertex stage.

use super::*;
use crate::frame::{Diag, Frame, Renderer};
use crate::gpu::cull::{View as CullView, view};
use crate::gpu::draws::{Recorder, Target};
use crate::gpu::measure::tests::{picture, renderer};
use crate::gpu::{Config, Core};
use crate::lot::{Camera, Light, Scene, Surface, look_at, mul, perspective};
use crate::pipelines::{How, Key, Layouts};
use client_base::assets_registry::AssetRegistry;
use client_base::content_index::Content;
use client_base::protocol_build::{ObjectPlacement, SimInfo};
use client_base::render_types::{Shading, WallMode};
use client_base::snapshot_layout::{HeaderLayout, SimField, SnapshotLayout, sim_fields};
use client_base::url::Url;
use client_scene::characters::residents::{CharacterFiles, Keep, ResidentFrame, World};
use std::rc::Rc;
use std::task::{Context, Poll, Waker};

// ---------------------------------------------------------------------------------------------------------------
// The shipped set and content, as `client-scene`'s residents' tests take them.

fn block_on<F: Future>(f: F) -> F::Output {
    let mut f = std::pin::pin!(f);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v;
        }
    }
}

/// Files under web/public by URL path.
struct Public;
impl CharacterFiles for Public {
    async fn fetch(&mut self, url: &str) -> Option<Vec<u8>> {
        let page = Url::parse("http://localhost/", None);
        let path =
            Url::parse(url, page.as_ref()).map_or(url.to_string(), |u| u.pathname().to_string());
        let file = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../../web/public")
            .join(path.trim_start_matches('/'));
        std::fs::read(file).ok()
    }
}

fn assets() -> Rc<AssetRegistry> {
    use client_base::assets_build::BuildQuery;
    use client_base::assets_types::Manifest;
    fn stack(url: Url, out: &mut Vec<(Url, Manifest)>) {
        let path = url.pathname().trim_start_matches('/').to_string();
        let m: Manifest = serde_json::from_str(&client_base::testing::public_file(&path)).unwrap();
        let packs = m.packs.clone().unwrap_or_default();
        out.push((url.clone(), m));
        for pack in packs {
            stack(Url::parse(&pack, Some(&url)).unwrap(), out);
        }
    }
    let mut manifests = Vec::new();
    stack(
        Url::parse("http://localhost/assets/manifest.json", None).unwrap(),
        &mut manifests,
    );
    Rc::new(AssetRegistry::from_manifests(
        &BuildQuery::new(None, Url::parse("http://localhost/", None).unwrap()),
        &manifests,
    ))
}

fn sim(id: usize, gender: &str, look: serde_json::Value) -> SimInfo {
    let mut a = serde_json::json!({ "body": "#5F86C9", "skin": "#C08A64", "hair": "#2B2320", "hairStyle": "short", "height": 1, "build": 1, "top": "top.tee", "bottom": "bottom.trousers", "shoes": "shoes.sneakers" });
    a.as_object_mut()
        .unwrap()
        .extend(look.as_object().unwrap().clone());
    serde_json::from_value(serde_json::json!({ "id": id, "name": format!("sim{id}"), "household": 0, "gender": gender, "attractedTo": [], "appearance": a, "traits": [], "perks": [] })).unwrap()
}

const FIELDS: [SimField; 17] = [
    SimField::Id,
    SimField::X,
    SimField::Z,
    SimField::Yaw,
    SimField::Pose,
    SimField::Moving,
    SimField::Social,
    SimField::Outcome,
    SimField::Partner,
    SimField::Anim,
    SimField::Emotion,
    SimField::Role,
    SimField::Away,
    SimField::Object,
    SimField::Action,
    SimField::Mood,
    SimField::Held,
];

fn layout(content: &Content) -> SnapshotLayout {
    SnapshotLayout {
        capacity: 6.0 + FIELDS.len() as f64 * MAX_CHARACTERS as f64,
        header_len: 6.0,
        sim_stride: FIELDS.len() as f64,
        max_sims: MAX_CHARACTERS as f64,
        ticks_per_second: 60.0,
        ticks_per_minute: 75.0,
        drive_scale: 4.0,
        header: HeaderLayout {
            tick: 0.0,
            day: 1.0,
            minute: 2.0,
            speed: 3.0,
            sim_count: 4.0,
            structure_version: 5.0,
            ..HeaderLayout::default()
        },
        sim: sim_fields(&FIELDS),
        actions: content.animations.clone(),
        items: Some(content.items.iter().map(|it| it.id.clone()).collect()),
        ..SnapshotLayout::default()
    }
}

/// `n` residents in rows of 20, 1.5 m apart, the rows 3 m apart; every third walks 2 m up and down its row's way.
struct Town {
    chars: Characters<View>,
    layout: SnapshotLayout,
    n: usize,
    prev: Vec<f32>,
    curr: Vec<f32>,
    shadows: Vec<f32>,
    tick: u32,
    /// The game's speed in the snapshots (0: paused).
    speed: f32,
    /// The last resident lies asleep here (x, z, yaw), in the bed that is the world's object 0 (`Town::in_bed`).
    bed: Option<(f64, f64, f64)>,
    /// The `sleep` action's index in the snapshot's actions.
    sleep: f64,
}

impl Town {
    fn new(n: usize) -> Town {
        Town::with_bed(n, None)
    }

    /// `n` residents, the last asleep in a single bed at (x, z) (a quilt over it).
    fn in_bed(n: usize, x: f64, z: f64) -> Town {
        Town::with_bed(n, Some((x, z)))
    }

    fn with_bed(n: usize, bed: Option<(f64, f64)>) -> Town {
        let content = Rc::new(Content::new(client_base::testing::merged_content()).unwrap());
        let layout = layout(&content);
        let mut chars = Characters::new(
            View::default(),
            assets(),
            Some(content.clone()),
            false,
            true,
        );
        assert!(block_on(chars.init(&mut Public)), "the shipped set");
        let looks = [
            serde_json::json!({}),
            serde_json::json!({ "hairStyle": "long", "top": "top.jacket" }),
            serde_json::json!({ "hairStyle": "bob", "shoes": "shoes.boots" }),
            serde_json::json!({ "hairStyle": "afro", "top": "top.suit" }),
        ];
        let sims: Vec<SimInfo> = (0..n)
            .map(|i| {
                sim(
                    i,
                    if i % 2 == 1 { "female" } else { "male" },
                    looks[i % looks.len()].clone(),
                )
            })
            .collect();
        let objects: Vec<ObjectPlacement> = bed
            .iter()
            .map(|&(x, z)| {
                serde_json::from_value(serde_json::json!({ "id": 0, "def": "bed", "x": x, "z": z, "rot": 0, "w": 1, "d": 2, "quality": 0, "sellValue": null })).unwrap()
            })
            .collect();
        let lying = objects
            .first()
            .map(|o| client_scene::object_motion::slot_place(o, content.object("bed"), 0));
        let world = World {
            sims: &sims,
            objects: &objects,
            ..World::default()
        };
        block_on(chars.build(&mut Public, world, Keep::None));
        let cap = layout.capacity as usize;
        let sleep = layout
            .actions
            .iter()
            .position(|a| a == "sleep")
            .map_or(-1.0, |k| k as f64);
        let mut town = Town {
            chars,
            layout,
            n,
            prev: vec![0.0; cap],
            curr: vec![0.0; cap],
            shadows: vec![0.0; MAX_CHARACTERS * 16],
            tick: 0,
            speed: 1.0,
            bed: lying,
            sleep,
        };
        town.write(0.0);
        town.prev.copy_from_slice(&town.curr);
        town
    }

    fn write(&mut self, t: f64) {
        let (l, k) = (&self.layout, &self.layout.sim);
        self.curr[l.header.speed as usize] = self.speed;
        self.curr[l.header.sim_count as usize] = self.n as f32;
        for i in 0..self.n {
            let o = l.header_len + i as f64 * l.sim_stride;
            let walker = i % 3 == 0;
            let u = (t * 0.2 + i as f64) % 2.0;
            let (x, z) = ((i % 20) as f64 * 1.5, (i / 20) as f64 * 3.0);
            let along = if walker {
                2.0 * if u > 1.0 { 2.0 - u } else { u }
            } else {
                0.0
            };
            let yaw = if walker && u > 1.0 {
                std::f64::consts::PI
            } else {
                0.0
            };
            let asleep = self.bed.filter(|_| i + 1 == self.n);
            let (x, z, along, yaw) =
                asleep.map_or((x, z, along, yaw), |(bx, bz, by)| (bx, bz, 0.0, by));
            for (f, v) in [
                (k.id, i as f64),
                (k.x, x),
                (k.z, z + along),
                (k.yaw, yaw),
                (k.pose, if asleep.is_some() { 2.0 } else { 0.0 }),
                (k.moving, f64::from(u8::from(walker && asleep.is_none()))),
                (k.partner, -1.0),
                (k.emotion, 1.0),
                (k.object, if asleep.is_some() { 0.0 } else { -1.0 }),
                (k.action, if asleep.is_some() { self.sleep } else { -1.0 }),
                (k.mood.unwrap(), 0.5),
                (k.away, 0.0),
            ] {
                self.curr[(o + f) as usize] = v as f32;
            }
        }
    }

    /// The residents posed for the frame at `t` seconds, seen from `camera` (eye, render height, field of view).
    fn step(&mut self, t: f64, camera: [f32; 5]) {
        let tps = self.layout.ticks_per_second;
        if self.speed == 0.0 {
            // (Paused, the simulation takes no step: the newest snapshot stays, its speed 0.)
            self.curr[self.layout.header.speed as usize] = 0.0;
            self.prev.copy_from_slice(&self.curr);
        }
        while self.speed != 0.0 && f64::from(self.tick + 1) / tps <= t {
            self.tick += 1;
            self.prev.copy_from_slice(&self.curr);
            self.write(f64::from(self.tick) / tps);
        }
        self.chars.view_mut().camera = Some(camera);
        self.chars.set_clock_ms(t * 1000.0);
        let frame = ResidentFrame {
            prev: &self.prev,
            curr: &self.curr,
            alpha: if self.speed == 0.0 {
                1.0
            } else {
                (t * tps - f64::from(self.tick)).min(1.0)
            },
            steps: 1.0,
            layout: &self.layout,
            now: t * 1000.0,
        };
        self.chars.update(
            &frame,
            &|_, _, _| true,
            &mut self.shadows,
            f64::INFINITY,
            None,
        );
    }

    /// The GPU side brought up to the residents (no lot: no props).
    fn apply(&mut self, gpu: &Gpu, core: &mut Core, r: &mut Residents) -> bool {
        let mut view = std::mem::take(self.chars.view_mut());
        let changed = r.apply(gpu, core, &mut view, &self.chars, &self.shadows, self.n);
        *self.chars.view_mut() = view;
        changed
    }
}

/// The skin pass's pipeline from the table's module, made here.
fn skin_pipeline(gpu: &Gpu) -> wgpu::ComputePipeline {
    let row = &pipelines::COMPUTE[pipelines::find_compute("skin").expect("the row")];
    let module = gpu
        .device
        .create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("skin"),
            source: wgpu::ShaderSource::Wgsl(pipelines::MODULES[row.module].source.into()),
        });
    gpu.device
        .create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("skin"),
            layout: None,
            module: &module,
            entry_point: Some(row.entry),
            compilation_options: Default::default(),
            cache: None,
        })
}

fn core(gpu: &Gpu, views: u32) -> Core {
    Core::new(
        gpu,
        &Config {
            views,
            phases: 1,
            cluster_tris: 128,
            vertices: 4096,
            indices: 1 << 20,
            instances: 4096,
            first_instance: None,
        },
    )
}

/// `buffer` read back as floats.
fn floats(gpu: &Gpu, buffer: &wgpu::Buffer) -> Vec<f32> {
    let staging = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: buffer.size(),
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    encoder.copy_buffer_to_buffer(buffer, 0, &staging, 0, buffer.size());
    gpu.queue.submit([encoder.finish()]);
    staging.slice(..).map_async(wgpu::MapMode::Read, |_| {});
    let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
    bytemuck::pod_collect_to_vec(&staging.slice(..).get_mapped_range().expect("mapped"))
}

/// `lib/skinned.wgsl`'s `unoct`.
fn unoct(f: f32) -> [f32; 3] {
    let y = (f / 4096.0).floor();
    let p = [
        (f - y * 4096.0) / 4095.0 * 2.0 - 1.0,
        y / 4095.0 * 2.0 - 1.0,
    ];
    let z = 1.0 - p[0].abs() - p[1].abs();
    let t = (-z).max(0.0);
    let n = [p[0] - t.copysign(p[0]), p[1] - t.copysign(p[1]), z];
    let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
    n.map(|x| x / len)
}

/// The pending skin pass run outside a frame.
fn run_skin(gpu: &Gpu, r: &mut Residents) {
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_compute_pass(&Default::default());
        r.dispatch(&mut pass);
    }
    gpu.queue.submit([encoder.finish()]);
    r.dispatched();
}

// ---------------------------------------------------------------------------------------------------------------

/// residentProps.test.ts "a prop draws one copy per holder, none for the rows that hold nothing": the same rows and
/// counts through `PropDraw::show` (the view's `show_prop`).
#[test]
fn a_prop_draws_one_copy_per_holder_none_for_the_rows_that_hold_nothing() {
    let rows = 8;
    let mut matrices = vec![0f32; rows * 16];
    // Rows 1 and 6 hold it, placed 1 and 6 m along x.
    for i in [1usize, 6] {
        let m = [
            1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, i as f32, 0.0, 0.0, 1.0,
        ];
        matrices[i * 16..i * 16 + 16].copy_from_slice(&m);
    }
    let mut draw = PropDraw::default();
    let xs = |d: &PropDraw| -> Vec<f32> { (0..d.count).map(|j| d.packed[j * 16 + 12]).collect() };

    draw.show(&matrices, rows);
    assert_eq!(
        (draw.enabled, draw.count, xs(&draw)),
        (true, 2, vec![1.0, 6.0])
    );
    // (Row 6 past the rows counted: one copy.)
    draw.show(&matrices, 4);
    assert_eq!((draw.enabled, draw.count), (true, 1));
    // Nobody holds it: not drawn, nothing uploaded.
    matrices.fill(0.0);
    let uploads = draw.uploads;
    draw.show(&matrices, rows);
    assert_eq!((draw.enabled, draw.uploads), (false, uploads));
}

/// On the machine's GPU: every vertex the skin pass writes is where the same sums put it on the CPU. The eyes go
/// through the bones alone (no morphs, ease or lag): the weighted matrices of the pose row times the vertex at rest,
/// over the weights' sum. The body is the same within its cloth's ease and its face's morphs, the shadow-only body
/// within its inset. A frame in which nobody's row changed skins nothing.
#[test]
fn the_skin_pass_puts_each_vertex_where_the_bones_do() {
    let Some(renderer) = renderer(64, 64) else {
        return;
    };
    let gpu = &renderer.gpu;
    let mut core = core(gpu, 1);
    let mut r = Residents::with(gpu, skin_pipeline(gpu), Vec::new(), &mut core, 0);
    let mut town = Town::new(6);
    let camera = [4.0, 1.6, -3.0, 1080.0, 0.8];
    for f in 0..30 {
        town.step(f as f64 / 60.0, camera);
        town.apply(gpu, &mut core, &mut r);
        run_skin(gpu, &mut r);
    }
    town.step(0.5, camera);
    assert!(town.apply(gpu, &mut core, &mut r));
    assert!(r.stats.jobs > 0 && r.stats.drawn > 0);
    run_skin(gpu, &mut r);
    let arena = floats(gpu, r.arena().expect("made"));
    let data = town.chars.data();
    let (width, units0) = (r.block.width as usize, r.block.units0 as usize);
    // Where the bones alone put vertex `v` of part `p` for resident `row`, and how they turn its normal.
    let by_bones = |p: &PartRec, v: usize, row: usize| -> ([f32; 3], [f32; 3]) {
        let s = &p.source[v];
        let (mut m, mut sum) = ([[0f32; 4]; 3], 0.0);
        for k in 0..4 {
            let j = (s.joints >> (8 * k) & 255) as usize;
            let w = (s.weights >> (8 * k) & 255) as f32 / 255.0;
            let o = (row * width + j * BONE_TEXELS) * 4;
            for (r, m) in m.iter_mut().enumerate() {
                for (c, x) in m.iter_mut().enumerate() {
                    *x += data[o + r * 4 + c] * w;
                }
            }
            sum += w;
        }
        let n = m.map(|r| r[0] * s.normal[0] + r[1] * s.normal[1] + r[2] * s.normal[2]);
        let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        (
            m.map(|r| (r[0] * s.pos[0] + r[1] * s.pos[1] + r[2] * s.pos[2] + r[3]) / sum),
            n.map(|x| x / len),
        )
    };
    let view = town.chars.view();
    // Every vertex of every part lies inside its resident's bounds (the sphere each view's cull tests).
    for (p, g) in view.parts.iter().zip(&r.parts) {
        for &row in &g.drawn {
            let (slot, b) = (g.slots[row as usize] as usize, r.bounds[row as usize]);
            for v in 0..p.source.len() {
                let at = (units0 + slot + v) * 4;
                let d = (0..3)
                    .map(|k| (arena[at + k] - b[k]).powi(2))
                    .sum::<f32>()
                    .sqrt();
                assert!(
                    d < b[3],
                    "{} row {row}: {d} m from the bounds' middle",
                    p.name
                );
            }
        }
    }
    let (mut eyes, mut bodies, mut casters) = (0, 0, 0);
    for (p, g) in view.parts.iter().zip(&r.parts) {
        let part = p.name.split(':').nth(1).unwrap();
        // How far from the bones' place a vertex of the part may be drawn (m), and must at least somewhere.
        let (slack, moved) = match (part, p.flags & job::CASTER != 0) {
            ("eyes", false) => (2e-5, 0.0),
            ("body" | "lod.body", false) => (0.04, 1e-3),
            ("lod.body", true) => (0.0125, 0.011),
            _ => continue,
        };
        for &row in &g.drawn {
            let slot = g.slots[row as usize] as usize;
            let mut worst = 0f32;
            for v in 0..p.source.len() {
                let at = (units0 + slot + v) * 4;
                let pos = &arena[at..at + 3];
                let (want, turned) = by_bones(p, v, row as usize);
                let d = (0..3)
                    .map(|k| (pos[k] - want[k]).powi(2))
                    .sum::<f32>()
                    .sqrt();
                worst = worst.max(d);
                // The normal as `lib/skinned.wgsl` unpacks it: the bones' turn of the one at rest (the eyes').
                let normal = unoct(arena[at + 3]);
                let cos: f32 = (0..3).map(|k| normal[k] * turned[k]).sum();
                assert!(
                    part != "eyes" || cos > 0.999_99,
                    "{}: the normal {cos} off",
                    p.name
                );
            }
            assert!(
                worst <= slack && worst >= moved,
                "{}{} row {row}: {worst} m from the bones' place",
                p.name,
                if p.flags & job::CASTER != 0 {
                    " (shadow)"
                } else {
                    ""
                }
            );
            match part {
                "eyes" => eyes += 1,
                _ if p.flags & job::CASTER != 0 => casters += 1,
                _ => bodies += 1,
            }
        }
    }
    assert!(
        eyes >= 6 && bodies >= 6 && casters >= 6,
        "{eyes} eyes, {bodies} bodies, {casters} casters"
    );

    // Paused, nobody's row changes: nothing skinned.
    town.speed = 0.0;
    for f in 0..4 {
        town.step(0.6 + f as f64 / 60.0, camera);
        town.apply(gpu, &mut core, &mut r);
        run_skin(gpu, &mut r);
    }
    town.step(0.7, camera);
    town.apply(gpu, &mut core, &mut r);
    assert!(r.pending.is_none(), "paused: {} jobs", r.job_rows.len());
}

/// On the machine's GPU, through a lot: residents stand on the lawn in its picture, the sun map draws their
/// shadow-only copies, a frame with nobody posed draws nothing again, and no pipeline is made in play.
#[test]
fn residents_draw_in_a_lot() {
    let Some(mut renderer) = renderer(320, 180) else {
        return;
    };
    let layouts = Layouts::new(&renderer.gpu.device);
    let key = Key::new(&renderer.gpu, &renderer.quality.settings);
    let (set, fill) = Set::start(&renderer.gpu, &layouts, key, How::default());
    pollster::block_on(fill);
    let mut scene = Scene::default();
    let plain = scene.surface(Surface::plain(0.8, 0.0));
    let lawn = scene.ground([0.0; 3], [20.0; 2], plain, [90, 140, 60, 255]);
    let mut m = [0.0; 16];
    (m[0], m[5], m[10], m[15]) = (1.0, 1.0, 1.0, 1.0);
    scene.place(lawn, &m, flags::SHOWN);
    let sun = crate::lot::test_sun(&mut renderer, [0.0; 3], 12.0);
    let mut lot = Lot::new(
        &renderer.gpu,
        &layouts,
        &set,
        &scene,
        &[],
        [0.0; 3],
        12.0,
        sun,
    )
    .expect("made");
    let camera = Camera {
        eye: [2.0, 1.4, -5.0],
        target: [2.0, 0.9, 0.0],
        fov: 0.7,
        near: 0.3,
        far: 400.0,
    };
    let light = Light {
        minute: 10.0 * 60.0,
        shading: Shading::Soft,
        diag: Diag::default(),
        fog: None,
        walls: WallMode::Cutaway,
        page: false,
    };
    let shot = |renderer: &mut Renderer, lot: &mut Lot, now: f64| {
        lot.plan(&mut renderer.budget, &light);
        renderer.gate.scene_changed();
        renderer.frame(now, 0.0, |frame| {
            lot.draw(frame, &camera, &light, (320, 180))
        });
        picture(renderer)
    };
    let empty = shot(&mut renderer, &mut lot, 16.0);
    let lawn_draws = lot.draws;

    lot.residents = Some(Residents::new(&renderer.gpu, &set, &mut lot.core, plain));
    let mut town = Town::new(4);
    let eye = [
        camera.eye[0],
        camera.eye[1],
        camera.eye[2],
        180.0,
        camera.fov,
    ];
    let mut with = Vec::new();
    for f in 0..8 {
        town.step(f as f64 / 60.0, eye);
        sync(&mut lot, &renderer.gpu, &mut town.chars, &town.shadows, 4);
        with = shot(&mut renderer, &mut lot, 33.0 + f as f64 * 16.0);
    }
    if let Ok(dir) = std::env::var("RESIDENTS_SHOT") {
        let file = std::fs::File::create(format!("{dir}/residents-in-a-lot.png")).unwrap();
        let mut png = png::Encoder::new(file, 320, 180);
        png.set_color(png::ColorType::Rgba);
        png.write_header().unwrap().write_image_data(&with).unwrap();
    }
    let r = lot.residents.as_ref().expect("there");
    assert!(r.stats.drawn >= 4 * 6, "{:?}", r.stats);
    assert!(
        lot.draws.0 > lawn_draws.0,
        "the parts' batches in the main view: {:?}",
        lot.draws
    );
    // Who stands where: a column of the picture a resident (x 0, 1.5, 3, 4.5 m; the camera looks at x 2).
    let changed = |x0: usize, x1: usize| {
        (40..150)
            .flat_map(|y| (x0..x1).map(move |x| (y * 320 + x) * 4))
            .filter(|&o| (0..3).any(|k| empty[o + k].abs_diff(with[o + k]) > 24))
            .count()
    };
    assert!(
        changed(0, 320) > 2500,
        "residents in the picture: {} pixels",
        changed(0, 320)
    );
    for (k, cols) in [(40, 120), (120, 200), (200, 280)].into_iter().enumerate() {
        assert!(
            changed(cols.0, cols.1) > 300,
            "someone in column {k}: {}",
            changed(cols.0, cols.1)
        );
    }
    assert!(
        lot.sun.policy.draws.moving > 0,
        "their shadow-only copies drawn into the sun's map"
    );
    // Paused: nobody posed, nothing changed, the lot's picture holds.
    town.speed = 0.0;
    for f in 0..4 {
        town.step(0.2 + f as f64 / 60.0, eye);
        sync(&mut lot, &renderer.gpu, &mut town.chars, &town.shadows, 4);
        shot(&mut renderer, &mut lot, 400.0 + f as f64 * 16.0);
    }
    town.step(0.3, eye);
    assert!(!sync(
        &mut lot,
        &renderer.gpu,
        &mut town.chars,
        &town.shadows,
        4
    ));
    assert!(lot.same(&camera, &light, (320, 180)));
    assert_eq!(pipelines::made_in_play(), 0);
}

/// The residents' surfaces up close (H-02), for the eye: `RESIDENTS_SHOT=<dir> cargo test -p client-render --lib
/// residents::tests::portraits -- --ignored` writes the four residents whole, two heads and a pair of shoes (960 × 540,
/// Soft and Classic) on a lawn at 10 hours. Checks only that each picture has the residents in it and no pipeline was
/// made in play.
#[test]
#[ignore]
fn portraits() {
    let (w, h) = (960, 540);
    let Some(mut renderer) = renderer(w, h) else {
        return;
    };
    let layouts = Layouts::new(&renderer.gpu.device);
    let key = Key::new(&renderer.gpu, &renderer.quality.settings);
    let (set, fill) = Set::start(&renderer.gpu, &layouts, key, How::default());
    pollster::block_on(fill);
    let mut scene = Scene::default();
    let plain = scene.surface(Surface::plain(0.8, 0.0));
    let lawn = scene.ground([0.0; 3], [20.0; 2], plain, [90, 140, 60, 255]);
    let mut m = [0.0; 16];
    (m[0], m[5], m[10], m[15]) = (1.0, 1.0, 1.0, 1.0);
    scene.place(lawn, &m, flags::SHOWN);
    let sun = crate::lot::test_sun(&mut renderer, [2.0, 0.0, 0.0], 8.0);
    let mut lot = Lot::new(
        &renderer.gpu,
        &layouts,
        &set,
        &scene,
        &[],
        [0.0; 3],
        12.0,
        sun,
    )
    .expect("made");
    lot.residents = Some(Residents::new(&renderer.gpu, &set, &mut lot.core, plain));
    let mut town = Town::in_bed(5, 6.0, 1.0);
    // (Five seconds for the sleeper to lie down and pull the quilt up, then nobody moves: the pictures hold.)
    for f in 0..150 {
        town.step(f as f64 / 30.0, [2.0, 1.5, 4.0, h as f32, 0.6]);
    }
    town.speed = 0.0;
    let views: [(&str, [f32; 3], [f32; 3], f32); 5] = [
        ("whole", [2.25, 1.3, 4.2], [2.25, 0.85, 0.0], 0.62),
        ("head-long", [1.5, 1.62, 0.75], [1.5, 1.55, 0.0], 0.42),
        ("head-bob", [3.0, 1.6, 0.75], [3.0, 1.53, 0.0], 0.42),
        ("shoes", [3.0, 0.35, 1.1], [3.0, 0.08, 0.0], 0.5),
        ("quilt", [8.2, 2.0, 0.6], [6.5, 0.4, 2.0], 0.8),
    ];
    let dir = std::env::var("RESIDENTS_SHOT").ok();
    for (name, eye, target, fov) in views {
        let camera = Camera {
            eye,
            target,
            fov,
            near: 0.05,
            far: 200.0,
        };
        for (look, shading) in [("soft", Shading::Soft), ("classic", Shading::Classic)] {
            let light = Light {
                minute: 10.0 * 60.0,
                shading,
                diag: Diag::default(),
                fog: None,
                walls: WallMode::Cutaway,
                page: false,
            };
            let mut shot = Vec::new();
            for f in 0..4 {
                town.step(
                    5.0 + f as f64 / 60.0,
                    [eye[0], eye[1], eye[2], h as f32, fov],
                );
                sync(&mut lot, &renderer.gpu, &mut town.chars, &town.shadows, 5);
                lot.plan(&mut renderer.budget, &light);
                renderer.gate.scene_changed();
                renderer.frame(33.0 + f as f64 * 16.0, 0.0, |frame| {
                    lot.draw(frame, &camera, &light, (w, h))
                });
                shot = picture(&renderer);
            }
            if let Some(dir) = &dir {
                let file =
                    std::fs::File::create(format!("{dir}/resident-{name}-{look}.png")).unwrap();
                let mut png = png::Encoder::new(file, w, h);
                png.set_color(png::ColorType::Rgba);
                png.write_header().unwrap().write_image_data(&shot).unwrap();
            }
            let lawn_like = shot
                .chunks(4)
                .filter(|p| {
                    i32::from(p[1]) > i32::from(p[0]) + 20 && i32::from(p[1]) > i32::from(p[2]) + 20
                })
                .count();
            assert!(
                lawn_like < (w * h) as usize * 9 / 10,
                "{name}: residents in the picture"
            );
        }
    }
    assert_eq!(pipelines::made_in_play(), 0);
}

// ---------------------------------------------------------------------------------------------------------------
// The measure: the skin pass against skinning in the vertex stage of every pass.

/// The measure's surfaces. `ARENA` reads the skinned slot; `DIRECT` skins in the vertex stage with `skin.wgsl`'s
/// own code (its text above the pass's entry, the arena read-only): the instance's `extra` is then the part's first
/// source vertex less its first unit, its `colour` the row and, from bit 16, the job flags.
const SHARED: &str = "
struct ViewBlock { view_proj: mat4x4f, sun: vec4f }
struct Instance { r0: vec4f, r1: vec4f, r2: vec4f, colour: u32, extra: u32, mesh: u32, flags: u32 }
@group(1) @binding(0) var<uniform> view: ViewBlock;
@group(1) @binding(1) var<storage, read> instances: array<Instance>;
@group(1) @binding(2) var<storage, read> visible: array<u32>;
struct VsOut { @builtin(position) clip: vec4f, @location(0) normal: vec3f, @location(1) fields: vec4f }
@fragment fn fs(in: VsOut) -> @location(0) vec4f {
    let light = 0.35 + 0.65 * max(dot(normalize(in.normal), view.sun.xyz), 0.0);
    return vec4f(light * (0.4 + 0.6 * fract(abs(in.fields.xyz))), 1.0);
}
";
const ARENA: &str = "
@group(0) @binding(4) var<storage, read> arena: array<vec4f>;
@vertex fn vs(@builtin(vertex_index) vertex: u32, @builtin(instance_index) instance: u32) -> VsOut {
    let i = instances[visible[instance]];
    let units0 = u32(arena[0].w);
    let skinned = arena[units0 + i.extra + vertex];
    var o: VsOut;
    o.clip = view.view_proj * vec4f(skinned.xyz, 1.0);
    // (`lib/skinned.wgsl`'s `unoct`.)
    let y = floor(skinned.w / 4096.0);
    let p = vec2f(skinned.w - y * 4096.0, y) / 4095.0 * 2.0 - 1.0;
    let z = 1.0 - abs(p.x) - abs(p.y);
    let t = max(-z, 0.0);
    o.normal = normalize(vec3f(p - select(vec2f(-t), vec2f(t), p >= vec2f(0.0)), z));
    o.fields = arena[units0 + vertex * 2u];
    return o;
}
";
const DIRECT: &str = "
@vertex fn vs(@builtin(vertex_index) vertex: u32, @builtin(instance_index) instance: u32) -> VsOut {
    let i = instances[visible[instance]];
    let v = skin_vertex(i.extra + vertex, vertex, i.colour & 0xffffu, i.colour >> 16u);
    var o: VsOut;
    o.clip = view.view_proj * vec4f(v.pos, 1.0);
    o.normal = v.normal;
    o.fields = arena[params.units0 + vertex * 2u];
    return o;
}
";

const COLOUR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
const SUN_SIZE: u32 = 2048;
/// The measure's views: the main view, the sun's map (what moves), the depth pre-pass.
const V_MAIN: usize = 0;
const V_SUN: usize = 1;
const V_PRE: usize = 2;

struct Bench {
    /// Colour (4 samples) and depth-only pipelines.
    pipelines: [wgpu::RenderPipeline; 2],
    skin_layout: wgpu::BindGroupLayout,
    skin_group: Option<(wgpu::BindGroup, [u64; 4])>,
    view_layout: wgpu::BindGroupLayout,
    view_groups: Vec<wgpu::BindGroup>,
    blocks: [wgpu::Buffer; 2],
    colour: wgpu::TextureView,
    resolved: wgpu::TextureView,
    resolved_texture: wgpu::Texture,
    depth: [wgpu::TextureView; 3],
}

impl Recorder for Bench {
    fn target(&self, view: usize) -> Target {
        Target {
            colour: (view == V_MAIN).then_some(COLOUR),
            depth: Some(DEPTH_FORMAT),
            samples: if view == V_MAIN { 4 } else { 1 },
        }
    }
    fn pipeline(
        &self,
        view: usize,
        _phase: usize,
        pipeline: u32,
        _path: Path,
    ) -> Option<&wgpu::RenderPipeline> {
        // (The residents' parts only; the shadow-only copies are in the sun's view alone by their flags.)
        (KEY..KEY + BLANKET)
            .contains(&pipeline)
            .then(|| &self.pipelines[usize::from(view != V_MAIN)])
    }
    fn bind<'a>(
        &'a self,
        view: usize,
        _phase: usize,
        _path: Path,
        bundle: &mut dyn crate::gpu::draws::Encoder<'a>,
    ) {
        bundle.set_bind_group(0, &self.skin_group.as_ref().expect("made").0, &[]);
        bundle.set_bind_group(1, &self.view_groups[view], &[]);
    }
}

impl Bench {
    fn new(gpu: &Gpu, direct: bool, size: (u32, u32)) -> Bench {
        use wgpu::{BindingType as B, ShaderStages as S};
        let entry = |binding, uniform| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: S::VERTEX | S::FRAGMENT,
            ty: B::Buffer {
                ty: if uniform {
                    wgpu::BufferBindingType::Uniform
                } else {
                    wgpu::BufferBindingType::Storage { read_only: true }
                },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let layout = |entries: &[wgpu::BindGroupLayoutEntry]| {
            gpu.device
                .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                    label: None,
                    entries,
                })
        };
        // (The skin pass's own bindings: its block, the jobs, the vertices at rest, the morphs, the arena.)
        let skin_layout = layout(&[
            entry(0, true),
            entry(1, false),
            entry(2, false),
            entry(3, false),
            entry(4, false),
        ]);
        let view_layout = layout(&[entry(0, true), entry(1, false), entry(2, false)]);
        let source = if direct {
            let row = &pipelines::COMPUTE[pipelines::find_compute("skin").unwrap()];
            let skin = pipelines::MODULES[row.module].source;
            let core = skin.split("// --- the pass").next().unwrap();
            assert!(core.contains("read_write> arena") && core.len() < skin.len());
            format!(
                "{}{SHARED}{DIRECT}",
                core.replace("read_write> arena", "read> arena")
            )
        } else {
            format!("{SHARED}{ARENA}")
        };
        let module = gpu
            .device
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("residents measure"),
                source: wgpu::ShaderSource::Wgsl(source.into()),
            });
        let pipeline_layout = gpu
            .device
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: None,
                bind_group_layouts: &[Some(&skin_layout), Some(&view_layout)],
                immediate_size: 0,
            });
        let targets = [Some(wgpu::ColorTargetState {
            format: COLOUR,
            blend: None,
            write_mask: wgpu::ColorWrites::ALL,
        })];
        let pipelines = [true, false].map(|colour| {
            gpu.device
                .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some("residents measure"),
                    layout: Some(&pipeline_layout),
                    vertex: wgpu::VertexState {
                        module: &module,
                        entry_point: Some("vs"),
                        compilation_options: Default::default(),
                        buffers: &[],
                    },
                    primitive: wgpu::PrimitiveState::default(),
                    depth_stencil: Some(wgpu::DepthStencilState {
                        format: DEPTH_FORMAT,
                        depth_write_enabled: Some(true),
                        depth_compare: Some(wgpu::CompareFunction::Greater),
                        stencil: Default::default(),
                        bias: Default::default(),
                    }),
                    multisample: wgpu::MultisampleState {
                        count: if colour { 4 } else { 1 },
                        ..Default::default()
                    },
                    fragment: colour.then(|| wgpu::FragmentState {
                        module: &module,
                        entry_point: Some("fs"),
                        compilation_options: Default::default(),
                        targets: &targets,
                    }),
                    multiview_mask: None,
                    cache: None,
                })
        });
        let target = |format, (width, height): (u32, u32), samples| {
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
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            })
        };
        let resolved = target(COLOUR, size, 1);
        let target =
            |format, size, samples| target(format, size, samples).create_view(&Default::default());
        let blocks = [(); 2].map(|()| {
            buffer(
                gpu,
                "view",
                80,
                wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            )
        });
        Bench {
            pipelines,
            skin_layout,
            skin_group: None,
            view_layout,
            view_groups: Vec::new(),
            blocks,
            colour: target(COLOUR, size, 4),
            resolved: resolved.create_view(&Default::default()),
            resolved_texture: resolved,
            depth: [
                target(DEPTH_FORMAT, size, 4),
                target(DEPTH_FORMAT, (SUN_SIZE, SUN_SIZE), 1),
                target(DEPTH_FORMAT, size, 1),
            ],
        }
    }

    /// The bind groups for the buffers as they are now (made again when one was replaced).
    fn groups(&mut self, gpu: &Gpu, core: &mut Core, r: &Residents) {
        let arena = r.arena().expect("made");
        let buffers = [&r.params, &r.jobs, &r.source, &r.morphs, arena];
        let sizes = [
            r.jobs.size(),
            r.source.size(),
            r.morphs.size(),
            arena.size(),
        ];
        let group = |layout, buffers: &[&wgpu::Buffer]| {
            let entries: Vec<_> = buffers
                .iter()
                .enumerate()
                .map(|(i, b)| wgpu::BindGroupEntry {
                    binding: i as u32,
                    resource: b.as_entire_binding(),
                })
                .collect();
            gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout,
                entries: &entries,
            })
        };
        if self.skin_group.as_ref().map(|g| g.1) != Some(sizes) {
            self.skin_group = Some((group(&self.skin_layout, &buffers), sizes));
            self.view_groups.clear();
            core.stale();
        }
        if self.view_groups.is_empty() {
            let visible = core.cull.visible.as_ref().expect("made by the upload");
            let instances = &core.instances.table.buffer;
            self.view_groups = [0, 1, 0]
                .map(|b| group(&self.view_layout, &[&self.blocks[b], instances, visible]))
                .into();
        }
    }
}

/// The main view's picture (half floats, rgba) read back.
fn resolved(gpu: &Gpu, texture: &wgpu::Texture) -> Vec<u16> {
    let (w, h) = (texture.width(), texture.height());
    let staging = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::from(w * h * 8),
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &staging,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(w * 8),
                rows_per_image: None,
            },
        },
        texture.size(),
    );
    gpu.queue.submit([encoder.finish()]);
    staging.slice(..).map_async(wgpu::MapMode::Read, |_| {});
    let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
    bytemuck::pod_collect_to_vec(&staging.slice(..).get_mapped_range().expect("mapped"))
}

/// One measured case: its numbers.
#[derive(Debug, Default)]
struct Measured {
    /// The last frame's picture.
    picture: Vec<u16>,
    gpu_ms: f64,
    /// A frame drawn with the GPU idle before it: from its first command encoded to its work done (ms).
    alone_ms: f64,
    frames_a_second: f64,
    update_ms: f64,
    apply_ms: f64,
    jobs: f64,
    skinned: f64,
    drawn: u32,
    near: usize,
    buffers_mb: f64,
    passes: Vec<(&'static str, f64)>,
}

/// `n` residents drawn for `frames` frames at 60 a second, in three passes a frame (the sun's map for what moves,
/// the depth pre-pass, the main view with 4 samples), `direct`: skinned in the vertex stage of each, else by the skin
/// pass. `paused`: the game stands still (nobody's row changes).
fn measure_case(n: usize, direct: bool, paused: bool, frames: u32) -> Option<Measured> {
    let size = (1920, 1080);
    let mut renderer = renderer(size.0, size.1)?;
    renderer.measure_gpu(true);
    let mut core = core(&renderer.gpu, 3);
    assert!(
        core.first_instance,
        "the measure reads the draws' first instance"
    );
    let skin = skin_pipeline(&renderer.gpu);
    let mut r = Residents::with(&renderer.gpu, skin, Vec::new(), &mut core, 0);
    let mut bench = Bench::new(&renderer.gpu, direct, size);
    let mut town = Town::new(n);
    // The town from over its near edge: the nearest row 21 m from the eye.
    let rows = n.div_ceil(20) as f32;
    let centre = [14.25, 0.9, (rows - 1.0) * 1.5 + 1.0];
    let eye = [14.25, 6.0 + rows * 0.55, -16.0];
    let fov = 0.8f32;
    let proj = perspective(fov, size.0 as f32 / size.1 as f32, 0.3, 400.0);
    let view_proj = mul(&proj, &look_at(eye, centre));
    // The sun from over the town, its square the town's (reversed depth: 1 at the sun's end).
    let reach = 16.0 + rows * 1.6;
    let sun_dir = [0.35f32, 0.8, -0.48];
    let from: [f32; 3] = std::array::from_fn(|k| centre[k] + sun_dir[k] * 80.0);
    let ortho: [[f32; 4]; 4] = [
        [1.0 / reach, 0.0, 0.0, 0.0],
        [0.0, 1.0 / reach, 0.0, 0.0],
        [0.0, 0.0, -1.0 / 200.0, 0.0],
        [0.0, 0.0, 1.0, 1.0],
    ];
    let sun_proj = mul(&ortho, &look_at(from, centre));
    let flat = |m: &[[f32; 4]; 4]| -> [f32; 16] { std::array::from_fn(|i| m[i / 4][i % 4]) };
    for (block, m) in bench.blocks.iter().zip([&view_proj, &sun_proj]) {
        let mut data = [0f32; 20];
        data[..16].copy_from_slice(&flat(m));
        data[16..19].copy_from_slice(&sun_dir);
        renderer
            .gpu
            .queue
            .write_buffer(block, 0, bytemuck::cast_slice(&data));
    }
    let main = CullView::new(&flat(&view_proj), eye, flags::SHOWN, flags::HIDDEN, 0);
    let sun = CullView::new(
        &flat(&sun_proj),
        sun_dir,
        flags::CASTS_SUN | flags::MOVER,
        flags::HIDDEN,
        view::ORTHO,
    );
    let views = [main, sun, main];
    let camera = [eye[0], eye[1], eye[2], size.1 as f32, fov];
    let mut out = Measured::default();
    let warm = 90;
    let mut started = std::time::Instant::now();
    // (After the frames in a row, 120 with the GPU left to finish each: a frame's GPU time on its own.)
    let alone = 120;
    for f in 0..warm + frames + alone {
        if f == warm + frames {
            let _ = renderer
                .gpu
                .device
                .poll(wgpu::PollType::wait_indefinitely());
            out.frames_a_second = f64::from(frames) / started.elapsed().as_secs_f64();
        }
        if f == warm {
            let _ = renderer
                .gpu
                .device
                .poll(wgpu::PollType::wait_indefinitely());
            started = std::time::Instant::now();
            town.speed = if paused { 0.0 } else { 1.0 };
        }
        let t = f64::from(f) / 60.0;
        let at = std::time::Instant::now();
        town.step(t, camera);
        let posed = at.elapsed().as_secs_f64() * 1000.0;
        let at = std::time::Instant::now();
        town.apply(&renderer.gpu, &mut core, &mut r);
        if direct {
            // The vertex stage's instances: the row with the job's flags, the part's vertices at rest.
            for (p, g) in town.chars.view().parts.iter().zip(&r.parts) {
                for (j, &row) in g.drawn.iter().enumerate() {
                    let (id, colour) = (g.pool.ids[j], u32::from(row) | p.flags << 16);
                    if core.instances.get(id).colour != colour {
                        core.instances.set_colour(id, colour);
                        core.instances.set_extra(id, g.src.wrapping_sub(g.rest));
                    }
                }
            }
        }
        let applied = at.elapsed().as_secs_f64() * 1000.0;
        if f >= warm && f < warm + frames {
            out.update_ms += posed / f64::from(frames);
            out.apply_ms += applied / f64::from(frames);
            if r.pending.is_some() {
                out.jobs += f64::from(r.stats.jobs) / f64::from(frames);
                out.skinned += f64::from(r.stats.skinned) / f64::from(frames);
            }
        }
        renderer.gate.scene_changed();
        let at = std::time::Instant::now();
        renderer.frame(t * 1000.0, 0.0, |frame: &mut Frame| {
            let gpu = frame.gpu;
            core.compute(frame, &views, |pass| {
                if !direct {
                    r.dispatch(pass);
                }
            });
            r.dispatched();
            bench.groups(gpu, &mut core, &r);
            let depth = |view, store| wgpu::RenderPassDepthStencilAttachment {
                view,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(0.0),
                    store,
                }),
                stencil_ops: None,
            };
            for (name, v) in [("sun", V_SUN), ("prepass", V_PRE)] {
                let mut pass = frame.pass(
                    name,
                    wgpu::RenderPassDescriptor {
                        depth_stencil_attachment: Some(depth(
                            &bench.depth[v],
                            wgpu::StoreOp::Store,
                        )),
                        ..Default::default()
                    },
                );
                core.draw(&gpu.device, &mut pass, v, 0, &bench);
            }
            let mut pass = frame.pass(
                "main",
                wgpu::RenderPassDescriptor {
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &bench.colour,
                        depth_slice: None,
                        resolve_target: Some(&bench.resolved),
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                            store: wgpu::StoreOp::Discard,
                        },
                    })],
                    depth_stencil_attachment: Some(depth(
                        &bench.depth[V_MAIN],
                        wgpu::StoreOp::Discard,
                    )),
                    ..Default::default()
                },
            );
            let issued = core.draw(&gpu.device, &mut pass, V_MAIN, 0, &bench);
            drop(pass);
            frame.drew(issued.draws);
        });
        let _ = renderer.gpu.device.poll(if f >= warm + frames {
            wgpu::PollType::wait_indefinitely()
        } else {
            wgpu::PollType::Poll
        });
        if f >= warm + frames {
            out.alone_ms += at.elapsed().as_secs_f64() * 1000.0 / f64::from(alone);
        }
    }
    out.gpu_ms = renderer.stats().gpu_ms.unwrap_or(f64::NAN);
    out.passes = renderer.timing.passes().to_vec();
    out.picture = resolved(&renderer.gpu, &bench.resolved_texture);
    out.drawn = r.stats.drawn;
    out.buffers_mb = r.bytes() as f64 / 1e6;
    out.near = town
        .chars
        .view()
        .parts()
        .filter(|(name, shadow, _)| !shadow && name.ends_with(":body"))
        .map(|(_, _, rows)| rows.len())
        .sum();
    Some(out)
}

/// The measure (by hand: `cargo test --release -p client-render --lib residents::tests::measure -- --ignored
/// --nocapture`): 60 and 300 residents, posed and paused, by the skin pass and by the vertex stage.
#[test]
#[ignore]
fn measure() {
    for n in [60, 300] {
        for paused in [false, true] {
            let mut pictures = Vec::new();
            for direct in [false, true] {
                let Some(mut m) = measure_case(n, direct, paused, 240) else {
                    return;
                };
                pictures.push(std::mem::take(&mut m.picture));
                eprintln!(
                    "{n} residents ({} near), {}, {}: GPU {:.3} ms a frame by its passes' timestamps, {:.3} ms from its first command to its work done, {:.0} frames a second in a row, {:.0} jobs and {:.0} vertices skinned a frame, {} instances, buffers {:.1} MB, update {:.3} ms, apply {:.3} ms; passes {:?}",
                    m.near,
                    if paused { "paused" } else { "posed" },
                    if direct { "vertex stage" } else { "skin pass" },
                    m.gpu_ms,
                    m.alone_ms,
                    m.frames_a_second,
                    m.jobs,
                    m.skinned,
                    m.drawn,
                    m.buffers_mb,
                    m.update_ms,
                    m.apply_ms,
                    m.passes,
                );
            }
            // Both draw the same picture: the pixels with a resident in them, and those that differ by more than
            // 2 % of white (half floats: 1.0 is 15360, a step near it 1 / 1024).
            let value = |h: u16| half(h);
            let (a, b) = (&pictures[0], &pictures[1]);
            let covered = a
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|p| p[..3].iter().any(|c| *c != 0))
                .count();
            let differ = a
                .as_chunks::<4>()
                .0
                .iter()
                .zip(b.as_chunks::<4>().0)
                .filter(|(p, q)| (0..3).any(|k| (value(p[k]) - value(q[k])).abs() > 0.02))
                .count();
            eprintln!(
                "  the two pictures: {covered} pixels with a resident in them, {differ} differ"
            );
            assert!(
                covered > 20_000 && differ * 200 < covered,
                "the same picture either way"
            );
        }
    }
}

/// A bed's quilt takes its bedding's colour off the file, as the TS's `fileColour` gives it (`bedSingle`'s sage, not
/// the cream every quilt had while the view answered None).
#[test]
fn a_beds_file_gives_its_bedding_colour() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../web/public/assets/models/bedroom/bedSingle.glb"
    );
    let bytes = std::fs::read(path).expect("the bed's file");
    assert_eq!(
        file_colour(&bytes, "bedding_sage").as_deref(),
        Some("#9CAE8B")
    );
    assert_eq!(file_colour(&bytes, "no such material"), None);
}
