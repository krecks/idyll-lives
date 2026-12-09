//! The residents on the GPU: the props drawn, the skin pass against the same sums on the CPU,
//! residents drawn through a lot, and the measure of the skin pass against skinning in the vertex stage.

use super::*;
use crate::frame::{Diag, Renderer};
use crate::gpu::measure::tests::{picture, renderer};
use crate::gpu::{Config, Core};
use crate::lot::{Camera, Light, Scene, Surface};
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

/// Through `PropDraw::show` (the view's `show_prop`).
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

// ---------------------------------------------------------------------------------------------------------------
// The measure: the skin pass against skinning in the vertex stage of every pass.

/// A bed's quilt takes its bedding's colour off the file (`file_colour`: `bedSingle`'s sage, not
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
