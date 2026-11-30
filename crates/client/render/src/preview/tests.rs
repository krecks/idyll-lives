//! The previews on the machine's GPU with the shipped character set: portraits drawn into the atlas through the
//! studio, inside the renderer's frames as the budgeter gives them, and the measure of 118 of them.

use super::portraits::{Look, Priority, look_key};
use super::studio::Studio;
use super::*;
use crate::device::{Gpu, Hooks};
use crate::frame::{Diag, Renderer};
use crate::pipelines::{How, Key, Layouts, Set};
use crate::residents::View;
use crate::sun_shadow::SunShadow;
use client_base::assets_registry::AssetRegistry;
use client_base::content_index::Content;
use client_base::quality::{GraphicsPreset, RenderQuality, quality};
use client_base::render_types::Shading;
use client_base::url::Url;
use client_scene::characters::residents::{CharacterFiles, Characters};
use std::rc::Rc;
use std::sync::OnceLock;
use std::task::{Context, Poll, Waker};
use std::time::{Duration, Instant};

pub(crate) fn block_on<F: Future>(f: F) -> F::Output {
    let mut f = std::pin::pin!(f);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v;
        }
    }
}

/// Files under web/public by URL path.
pub(crate) struct Public;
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

pub(crate) fn assets() -> Rc<AssetRegistry> {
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

fn since_start() -> f64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs_f64() * 1000.0
}

/// A renderer on the machine's GPU (Medium) whose clock is the real one, or None without an adapter.
pub(crate) fn renderer(w: u32, h: u32) -> Option<Renderer> {
    const HOOKS: Hooks = Hooks {
        lost: |why| panic!("{why}"),
        error: |error| panic!("{error}"),
        now: since_start,
    };
    let gpu = match pollster::block_on(Gpu::new(None, w, h, HOOKS)) {
        Ok(gpu) => gpu,
        Err(why) => {
            eprintln!("skipped: {why}");
            return None;
        }
    };
    let quality = RenderQuality {
        settings: quality(GraphicsPreset::Medium),
        preset: GraphicsPreset::Medium,
    };
    Some(Renderer::new(gpu, quality, 1080.0, 0.0, Diag::default()))
}

/// Look `i` of a varied town: genders, hair, garments and skins in turn.
pub(crate) fn look(i: usize) -> Look {
    const HAIR: [&str; 8] = [
        "short", "long", "bob", "afro", "crop", "ponytail", "tousled", "braid",
    ];
    const TOPS: [&str; 6] = [
        "top.tee",
        "top.jacket",
        "top.polo",
        "top.shirt",
        "top.blouse",
        "top.vneck",
    ];
    const BOTTOMS: [&str; 3] = ["bottom.trousers", "bottom.skirt", "bottom.shorts"];
    const SHOES: [&str; 3] = ["shoes.sneakers", "shoes.boots", "shoes.trainers"];
    const SKINS: [&str; 6] = [
        "#F1C6A8", "#E0AC8A", "#C08A64", "#9C6B4A", "#7A4E33", "#5A3825",
    ];
    const HAIRS: [&str; 5] = ["#2B2320", "#6B4A2E", "#B08850", "#D8C090", "#8A2E1E"];
    let a = serde_json::json!({
        "body": format!("#{:06X}", (i * 0x2F4A7B) & 0xFFFFFF),
        "skin": SKINS[i % SKINS.len()],
        "hair": HAIRS[(i / 2) % HAIRS.len()],
        "hairStyle": HAIR[(i / 3) % HAIR.len()],
        "height": 0.92 + (i % 5) as f64 * 0.04,
        "top": TOPS[i % TOPS.len()],
        "bottom": BOTTOMS[(i / 6) % BOTTOMS.len()],
        "shoes": SHOES[(i / 2) % SHOES.len()],
        "face": { "jaw": ((i % 7) as f64 - 3.0) / 3.0 },
    });
    Look {
        gender: if i.is_multiple_of(2) {
            "female"
        } else {
            "male"
        }
        .into(),
        appearance: serde_json::from_value(a).expect("a look"),
        id: Some(i as f64),
    }
}

pub(crate) struct Bench {
    pub renderer: Renderer,
    pub studio: Studio,
    pub work: PortraitWork,
}

/// The studio with the shipped set on a renderer of `w` × `h`.
pub(crate) fn bench(w: u32, h: u32) -> Option<Bench> {
    let mut renderer = renderer(w, h)?;
    let layouts = Layouts::new(&renderer.gpu.device);
    let key = Key::new(&renderer.gpu, &renderer.quality.settings);
    let (set, fill) = Set::start(&renderer.gpu, &layouts, key, How::default());
    pollster::block_on(fill);
    let content = Rc::new(Content::new(client_base::testing::merged_content()).unwrap());
    let mut chars = Characters::new(
        View::default(),
        assets(),
        Some(content.clone()),
        false,
        false,
    );
    assert!(block_on(chars.init(&mut Public)), "the shipped set");
    let sun = SunShadow::new(
        &renderer.gpu,
        &mut renderer.budget,
        &renderer.quality.settings,
        Diag::from_names(["noshadows"]),
    );
    let studio = Studio::new(&renderer.gpu, &layouts, &set, sun, chars, &content).expect("made");
    let work = PortraitWork::new(&renderer.gpu, &mut renderer.budget);
    Some(Bench {
        renderer,
        studio,
        work,
    })
}

impl Bench {
    /// One refresh at `now` (ms): a build the studio wants is run first (its files are on disk here), then the
    /// renderer's frame with the portraits' job. How many portraits it drew.
    pub fn refresh(&mut self, now: f64) -> usize {
        if let Some(b) = self.studio.want_build() {
            self.studio.built(block_on(b.run(&mut Public)));
        }
        self.work.plan(&mut self.renderer.budget);
        let mut n = 0;
        let (work, studio) = (&mut self.work, &mut self.studio);
        self.renderer
            .frame(now, now, |frame| n = work.frame(frame, studio));
        n
    }

    /// The atlas' pixels.
    pub fn atlas(&self) -> Vec<u8> {
        let a = &self.work.atlas;
        read(&self.renderer.gpu, &a.texture, a.px * a.cols, a.px * a.rows)
    }
}

/// `texture`'s pixels (RGBA, w × h).
pub(crate) fn read(gpu: &Gpu, texture: &wgpu::Texture, w: u32, h: u32) -> Vec<u8> {
    let row = (w * 4).div_ceil(256) * 256;
    let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::from(row * h),
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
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
    buffer.slice(..).map_async(wgpu::MapMode::Read, |_| {});
    let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
    let mapped = buffer
        .slice(..)
        .get_mapped_range()
        .expect("mapped")
        .to_vec();
    let mut px: Vec<u8> = mapped
        .chunks_exact(row as usize)
        .flat_map(|r| r[..(w * 4) as usize].to_vec())
        .collect();
    if matches!(
        texture.format(),
        wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb
    ) {
        px.as_chunks_mut::<4>()
            .0
            .iter_mut()
            .for_each(|p| p.swap(0, 2));
    }
    px
}

/// `pixels` (w × h RGBA) as a PNG in `$PREVIEW_SHOT/<name>.png`, when asked for.
pub(crate) fn save(name: &str, w: u32, h: u32, pixels: &[u8]) {
    let Ok(dir) = std::env::var("PREVIEW_SHOT") else {
        return;
    };
    let file = std::fs::File::create(format!("{dir}/{name}.png")).unwrap();
    let mut png = png::Encoder::new(file, w, h);
    png.set_color(png::ColorType::Rgba);
    png.write_header()
        .unwrap()
        .write_image_data(pixels)
        .unwrap();
}

/// A cell's covered share (alpha over half).
fn coverage(atlas: &[u8], a: &atlas::Atlas, cell: atlas::Cell) -> f64 {
    let w = (a.px * a.cols) as usize;
    let (c, r) = (
        usize::from(cell.index) % a.cols as usize,
        usize::from(cell.index) / a.cols as usize,
    );
    let px = a.px as usize;
    let mut n = 0;
    for y in 0..px {
        for x in 0..px {
            n += usize::from(atlas[((r * px + y) * w + c * px + x) * 4 + 3] > 128);
        }
    }
    n as f64 / (px * px) as f64
}

/// Portraits come into the atlas: each face covers its cell's middle over a transparent rim, a look asked again
/// is the same cell, and no pipeline is made while drawing.
#[test]
fn portraits_draw_into_the_atlas() {
    let Some(mut b) = bench(64, 64) else {
        return;
    };
    let looks: Vec<Look> = (0..3).map(look).collect();
    let keys: Vec<String> = looks.iter().map(|l| look_key(l, Shading::Soft)).collect();
    for (l, k) in looks.iter().zip(&keys) {
        b.work.queue.request(k, l, Priority::Now, None);
    }
    let mut cells = Vec::new();
    for f in 0..60 {
        b.refresh(f as f64 * 16.7);
        cells.extend(b.work.queue.answers());
        if cells.len() == 3 {
            break;
        }
    }
    assert_eq!(cells.len(), 3, "answered: {cells:?}");
    assert_eq!(crate::pipelines::made_in_play(), 0, "no pipeline made");
    let pixels = b.atlas();
    let a = &b.work.atlas;
    save("portraits-3", a.px * a.cols, a.px * a.rows, &pixels);
    for (_, cell) in &cells {
        let cell = cell.expect("drawn");
        let cover = coverage(&pixels, a, cell);
        assert!((0.25..0.9).contains(&cover), "covered {cover}");
    }
    assert_eq!(b.work.atlas.get(&keys[1]), cells[1].1);
}

/// RUST-PLAN.md 8.3 R-20: 118 portraits in 2.6 s at most (today's, after the portraits' work of commit dc4883c41),
/// frames paced at 60 Hz, each waited for on the GPU. `cargo test --release -p client-render --lib
/// preview::tests::measure -- --ignored --nocapture`.
#[test]
#[ignore]
fn measure() {
    let Some(mut b) = bench(1920, 1080) else {
        return;
    };
    let looks: Vec<Look> = (0..118).map(look).collect();
    let t0 = since_start();
    for l in &looks {
        b.work
            .queue
            .request(&look_key(l, Shading::Soft), l, Priority::Now, None);
    }
    let (mut answered, mut frames, mut worst, mut builds) = (0, 0, 0.0f64, 0.0);
    let mut drawn_frames = Vec::new();
    while answered < looks.len() && since_start() - t0 < 20_000.0 {
        let start = since_start();
        if let Some(bu) = b.studio.want_build() {
            let t = since_start();
            b.studio.built(block_on(bu.run(&mut Public)));
            builds += since_start() - t;
        }
        let f0 = since_start();
        let n = b.refresh(start);
        let _ = b
            .renderer
            .gpu
            .device
            .poll(wgpu::PollType::wait_indefinitely());
        let ms = since_start() - f0;
        if n > 0 {
            worst = worst.max(ms);
            drawn_frames.push((n, ms));
        }
        answered += b.work.queue.answers().len();
        frames += 1;
        let left = 1000.0 / 60.0 - (since_start() - start);
        if left > 0.0 {
            std::thread::sleep(Duration::from_secs_f64(left / 1000.0));
        }
    }
    let total = since_start() - t0;
    let pixels = b.atlas();
    let a = &b.work.atlas;
    save("portraits-118", a.px * a.cols, a.px * a.rows, &pixels);
    let per: f64 = drawn_frames.iter().map(|d| d.1).sum::<f64>() / f64::from(b.work.drawn.max(1));
    println!(
        "118 portraits: {total:.0} ms, {frames} frames ({} drawing), builds {builds:.0} ms, a portrait {per:.2} ms \
         (thread and GPU), the worst drawing frame {worst:.1} ms, drawing {:.0} ms on the thread, the atlas {:.1} MB",
        drawn_frames.len(),
        b.work.ms,
        b.work.atlas.bytes() as f64 / 1e6,
    );
    let shown: Vec<String> = drawn_frames
        .iter()
        .map(|(n, ms)| format!("{n}:{ms:.1}"))
        .collect();
    println!("frames drawing (portraits:ms): {}", shown.join(" "));
    println!(
        "the job on the thread at most {:.1} ms a frame, its posing at most {:.1} ms",
        b.work.worst, b.work.worst_pose
    );
    assert_eq!(answered, looks.len());
    assert!(total <= 2600.0, "{total} ms");
}

/// The item studio on a renderer: its sun's map made once, its atlas and job.
pub(crate) struct Items {
    pub renderer: Renderer,
    pub layouts: Layouts,
    pub set: Set,
    pub studio: items::ItemStudio,
    pub work: items::ItemWork,
}

pub(crate) fn items_bench() -> Option<Items> {
    let mut renderer = renderer(64, 64)?;
    let layouts = Layouts::new(&renderer.gpu.device);
    let key = Key::new(&renderer.gpu, &renderer.quality.settings);
    let (set, fill) = Set::start(&renderer.gpu, &layouts, key, How::default());
    pollster::block_on(fill);
    let sun = SunShadow::new(
        &renderer.gpu,
        &mut renderer.budget,
        &renderer.quality.settings,
        Diag::from_names(["noshadows"]),
    );
    let studio = items::ItemStudio::new(&renderer.gpu, &set, sun);
    let work = items::ItemWork::new(&renderer.gpu, &mut renderer.budget);
    Some(Items {
        renderer,
        layouts,
        set,
        studio,
        work,
    })
}

/// `model`'s scene and template as the app builds them (its file from web/public; no maps). None: no file.
pub(crate) fn model_scene(
    registry: &AssetRegistry,
    model: &str,
) -> (crate::lot::Scene, Option<usize>) {
    use client_base::assets_types::{AssetType, MaterialEntry};
    use client_scene::model_entry::ModelEntryX;
    let mut scene = crate::lot::Scene::default();
    let value = |key: &str, t| serde_json::to_value(registry.get(key, t)?).ok();
    let Some(entry) =
        value(model, AssetType::Model).and_then(|v| serde_json::from_value::<ModelEntryX>(v).ok())
    else {
        return (scene, None);
    };
    let finish = |key: &str| -> Option<MaterialEntry> {
        serde_json::from_value(value(key, AssetType::Material)?).ok()
    };
    let bytes = entry
        .entry
        .url
        .as_deref()
        .and_then(|u| block_on(Public.fetch(u)));
    let file = bytes.and_then(|b| crate::assets::model::read(&b).ok());
    let template = file.map(|f| scene.template(&entry, &f, &finish));
    (scene, template)
}

/// Catalog pictures: a sofa, a fridge and a model with no file (a box) come into the atlas framed whole over a
/// transparent rim, each with its shade under it, one a frame.
#[test]
fn item_pictures_draw_into_the_atlas() {
    let Some(mut b) = items_bench() else {
        return;
    };
    let registry = assets();
    let models = ["model.sofa", "model.fridge", "model.none"];
    for m in models {
        let key = items::thumb_key(m, Shading::Soft);
        b.work
            .queue
            .request(&key, m, [2.0, 1.0], Priority::Now, None);
    }
    let mut cells = Vec::new();
    for f in 0..12 {
        if let Some(w) = b.work.queue.take_next() {
            let (scene, template) = model_scene(&registry, &w.model);
            let ok = b
                .studio
                .load(
                    &b.renderer.gpu,
                    &b.layouts,
                    &b.set,
                    scene,
                    template,
                    &[],
                    w.footprint,
                )
                .is_ok();
            b.work.loaded(&w.key, ok);
        }
        b.work.plan(&mut b.renderer.budget);
        let (work, studio) = (&mut b.work, &mut b.studio);
        b.renderer.frame(f as f64 * 16.7, 0.0, |frame| {
            work.frame(frame, studio);
        });
        cells.extend(b.work.queue.answers());
    }
    assert_eq!(cells.len(), 3, "{cells:?}");
    let a = &b.work.atlas;
    let pixels = read(&b.renderer.gpu, &a.texture, a.px * a.cols, a.px * a.rows);
    save("items-3", a.px * a.cols, a.px * a.rows, &pixels);
    for (_, cell) in &cells {
        let cover = coverage(&pixels, a, cell.expect("drawn"));
        assert!((0.1..0.9).contains(&cover), "covered {cover}");
    }
    assert_eq!(crate::pipelines::made_in_play(), 0);
}

/// The creator's stage: a look on row 0 drawn into the stage's picture, standing on its frosted disc over a
/// transparent rim, then at rest drawing nothing; the colour stage turns a sofa.
#[test]
fn the_stages_draw_when_restless() {
    let Some(mut b) = bench(64, 64) else {
        return;
    };
    use super::portraits::{Row, Stand};
    use super::stage::{CreatorStage, ItemStage};
    let mut stage = CreatorStage::default();
    stage.resize(300.0, 400.0, 1.0);
    b.studio
        .set_rows(vec![(CreatorStage::ROW, Some(Row::standing(look(3), 0.0)))]);
    let mut drawn = 0;
    for f in 0..240 {
        let now = f as f64 * 16.7;
        if let Some(bu) = b.studio.want_build() {
            b.studio.built(block_on(bu.run(&mut Public)));
        }
        let head = b.studio.head_top(CreatorStage::ROW);
        let (yaw, draws) = stage.direct(now, head);
        if let Some(Some(r)) = b.studio.rows.get_mut(CreatorStage::ROW) {
            r.yaw = yaw;
        }
        b.renderer.gate.scene_changed();
        let studio = &mut b.studio;
        b.renderer.frame(now, now, |frame| {
            studio.pose(frame.gpu, now);
            if draws {
                stage.draw(frame, studio);
                drawn += 1;
            }
        });
    }
    assert!((2..60).contains(&drawn), "drawn {drawn} times");
    let p = stage.picture.as_ref().expect("drawn");
    let (w, h) = stage.size;
    let pixels = read(&b.renderer.gpu, &p.texture, w, h);
    save("creator-stage", w, h, &pixels);
    let alpha = |x: u32, y: u32| pixels[((y * w + x) * 4 + 3) as usize];
    assert_eq!(alpha(2, 2), 0, "transparent round it");
    assert!(alpha(w / 2, h / 3) > 200, "the resident's middle");
    assert!(
        (1..200).contains(&alpha(w / 2 - 100, h * 3 / 4)),
        "the disc under it, see-through"
    );

    let Some(mut i) = items_bench() else {
        return;
    };
    let (scene, template) = model_scene(&assets(), "model.sofa");
    i.studio
        .load(
            &i.renderer.gpu,
            &i.layouts,
            &i.set,
            scene,
            template,
            &[],
            [2.0, 1.0],
        )
        .expect("loaded");
    let mut stage = ItemStage::new(false);
    stage.resize(320.0, 240.0, 1.0);
    stage.frame_model(i.studio.corners());
    let mut drawn = 0;
    for f in 0..30 {
        let now = f as f64 * 16.7;
        if f == 5 {
            stage.pointer_down(1, 0.0, 0.0, now);
            stage.pointer_move(1, 60.0, 0.0, now + 8.0);
            stage.pointer_up(1, now + 100.0);
        }
        let draws = stage.step(now);
        let studio = &mut i.studio;
        i.renderer.gate.scene_changed();
        i.renderer.frame(now, now, |frame| {
            if draws {
                stage.draw(frame, studio);
                drawn += 1;
            }
        });
    }
    let p = stage.picture.as_ref().expect("drawn");
    let pixels = read(&i.renderer.gpu, &p.texture, 320, 240);
    save("item-stage", 320, 240, &pixels);
    assert!(drawn > 2 && drawn < 30, "drawn {drawn} times");
}
