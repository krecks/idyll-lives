use super::*;
use crate::gpu::measure::tests::{ball, renderer};
use crate::pipelines::How;

/// A quad 1 m a side facing -z (the camera), its four corners' colours `c` (left bottom, right bottom, right top,
/// left top), uv 0..1.
fn quad(slot: u16, c: [[u8; 4]; 4]) -> (Vec<Vertex>, Vec<u32>) {
    let at = [[-0.5, -0.5], [0.5, -0.5], [0.5, 0.5], [-0.5, 0.5]];
    let v = (0..4)
        .map(|i| Vertex {
            position: [at[i][0], at[i][1], 0.0],
            normal: [0, 0, -32767],
            slot,
            colour: c[i],
            uv: [at[i][0] + 0.5, 0.5 - at[i][1]],
        })
        .collect();
    (v, vec![0, 1, 2, 0, 2, 3])
}

fn at(x: f64, y: f64, z: f64) -> [f64; 16] {
    let mut m = [0.0; 16];
    (m[0], m[5], m[10], m[15], m[12], m[13], m[14]) = (1.0, 1.0, 1.0, 1.0, x, y, z);
    m
}

/// The surface features drawn side by side on this machine's GPU (Medium: MSAA 4, alpha to coverage) and read back
/// from the canvas: each against the same thing without it.
#[test]
fn the_surface_features_draw() {
    let (w, h) = (960, 540);
    let Some(mut renderer) = renderer(w, h) else {
        return;
    };
    let layouts = Layouts::new(&renderer.gpu.device);
    let key = Key::new(&renderer.gpu, &renderer.quality.settings);
    let (set, fill) = Set::start(&renderer.gpu, &layouts, key, How::default());
    pollster::block_on(fill);
    let mut scene = Scene::default();
    let surface = |scene: &mut Scene, f: &dyn Fn(&mut Surface)| {
        let mut s = Surface::plain(0.8, 0.0);
        f(&mut s);
        scene.surface(s)
    };
    let lawn = surface(&mut scene, &|_| {});
    let ground = scene.ground([0.0; 3], [30.0; 2], lawn, [90, 140, 60, 255]);
    scene.place(ground, &at(0.0, 0.0, 0.0), flags::SHOWN);
    // (A thing: its template from `make(slot)`, the surface `f`, placed at (x, y) on the row facing the camera.)
    let mut spots: Vec<(f64, f64)> = Vec::new();
    let mut thing = |scene: &mut Scene,
                     kind: Kind,
                     f: &dyn Fn(&mut Surface),
                     make: &dyn Fn(u16) -> (Vec<Vertex>, Vec<u32>),
                     (x, y): (f64, f64),
                     (flag, colour, extra): (u32, u32, u32)| {
        let slot = surface(scene, f);
        let (v, i) = make(slot);
        let t = scene.single(kind, v, i);
        scene.place_tinted(t, &at(x, y, 0.0), flags::SHOWN | flag, colour, extra);
        spots.push((x, y));
        spots.len() - 1
    };
    let ball_of = |colour: [u8; 4]| {
        move |slot: u16| {
            let (mut v, i) = ball(16, 1.0, colour);
            v.iter_mut().for_each(|v| v.slot = slot);
            (v, i)
        }
    };
    let plain_quad = |colour: [u8; 4]| move |slot: u16| quad(slot, [colour; 4]);
    let none = (0, u32::MAX, 0);
    let blue = u32::from_le_bytes([0, 0, 255, 255]);
    let row = |i: usize, top: bool| ((i as f64 - 4.0) * 1.4, if top { 2.6 } else { 1.0 });
    // Top row: tint-white on white and on red; stripes and without; whitewash and without; plain metal and not.
    let tint_white = thing(
        &mut scene,
        Kind::Opaque,
        &|_| {},
        &ball_of([255; 4]),
        row(0, true),
        (flags::TINT_WHITE, blue, 0),
    );
    let tint_red = thing(
        &mut scene,
        Kind::Opaque,
        &|_| {},
        &ball_of([200, 40, 40, 255]),
        row(1, true),
        (flags::TINT_WHITE, blue, 0),
    );
    let grey = [128, 128, 128, 255];
    let striped = thing(
        &mut scene,
        Kind::Opaque,
        &|s| s.flags = mat::STRIPES,
        &plain_quad(grey),
        row(2, true),
        none,
    );
    let unstriped = thing(
        &mut scene,
        Kind::Opaque,
        &|_| {},
        &plain_quad(grey),
        row(3, true),
        none,
    );
    let washed = thing(
        &mut scene,
        Kind::Opaque,
        &|s| s.flags = mat::WHITEWASH,
        &plain_quad(grey),
        row(4, true),
        none,
    );
    let chrome = |flag: u32| {
        move |s: &mut Surface| {
            (s.roughness, s.metal, s.flags) = (0.1, 1.0, flag);
        }
    };
    let plain_metal = thing(
        &mut scene,
        Kind::Opaque,
        &chrome(mat::PLAIN),
        &ball_of([255; 4]),
        row(5, true),
        none,
    );
    let file_metal = thing(
        &mut scene,
        Kind::Opaque,
        &chrome(0),
        &ball_of([255; 4]),
        row(6, true),
        none,
    );
    let in_alpha = {
        let a = (client_scene::geometry::encode_finish(0.1, 1.0) * 255.0).round() as u8;
        thing(
            &mut scene,
            Kind::Opaque,
            &|s| s.flags = mat::PLAIN | mat::FINISH_IN_ALPHA,
            &ball_of([255, 255, 255, a]),
            row(7, true),
            none,
        )
    };
    // Bottom row: sheen and without; a clear coat; a cut-out; glass over red; two glows; a film.
    let dark = [60, 50, 70, 255];
    let sheen = thing(
        &mut scene,
        Kind::Opaque,
        &|s| s.sheen = [0.3, 0.3, 0.3, 0.5],
        &ball_of(dark),
        row(0, false),
        none,
    );
    let unsheened = thing(
        &mut scene,
        Kind::Opaque,
        &|_| {},
        &ball_of(dark),
        row(1, false),
        none,
    );
    let coat = thing(
        &mut scene,
        Kind::Opaque,
        &|s| s.coat = [1.0, 0.1],
        &ball_of(dark),
        row(2, false),
        none,
    );
    let cut = thing(
        &mut scene,
        Kind::Cutout,
        &|s| s.cutout = 0.5,
        &|slot| {
            quad(
                slot,
                [
                    [200, 200, 200, 0],
                    [200, 200, 200, 255],
                    [200, 200, 200, 255],
                    [200, 200, 200, 0],
                ],
            )
        },
        row(3, false),
        none,
    );
    let red = thing(
        &mut scene,
        Kind::Opaque,
        &|_| {},
        &plain_quad([220, 30, 30, 255]),
        row(4, false),
        none,
    );
    let glass = thing(
        &mut scene,
        Kind::Glass,
        &|s| (s.roughness, s.colour) = (0.05, [0.72, 0.79, 0.81]),
        &plain_quad([255, 255, 255, 71]),
        (row(4, false).0, 1.0),
        none,
    );
    // (The glass a little in front of the red, half as wide: the red's sides bare.)
    let rows = &mut scene.placed.last_mut().expect("placed").rows;
    (rows[2][3], rows[0][0]) = (-0.3, 0.5);
    let glow = |strength: f32| (0, u32::MAX, glow_extra(0, strength));
    let glow_one = thing(
        &mut scene,
        Kind::Glow,
        &|_| {},
        &ball_of([255, 200, 100, 255]),
        row(5, false),
        glow(1.0),
    );
    let glow_more = thing(
        &mut scene,
        Kind::Glow,
        &|_| {},
        &ball_of([255, 200, 100, 255]),
        row(6, false),
        glow(1.5),
    );
    let film = thing(
        &mut scene,
        Kind::Film,
        &|_| {},
        &plain_quad([40, 220, 40, 128]),
        row(7, false),
        none,
    );
    // A decal on the ground, in its plane, in front of the rows.
    let paint = surface(&mut scene, &|_| {});
    let (mut v, i) = quad(paint, [[250; 4]; 4]);
    for v in &mut v {
        v.position = [v.position[0] * 2.0, 0.0, v.position[1] * 2.0];
        v.normal = [0, 32767, 0];
    }
    let decal = scene.single(Kind::Decal, v, i);
    scene.place(decal, &at(0.0, 0.0, -3.0), flags::SHOWN);

    let sun = test_sun(&mut renderer, [0.0, 1.5, 0.0], 9.0);
    let mut lot = Lot::new(
        &renderer.gpu,
        &layouts,
        &set,
        &scene,
        &[],
        [0.0, 1.5, 0.0],
        9.0,
        sun,
    )
    .expect("made");
    // (The shipped sky's reflections: a metal shows them.)
    lot.set_sky(&renderer.gpu, &crate::assets::sky::committed());
    let camera = Camera {
        eye: [0.0, 2.2, -12.0],
        target: [0.0, 1.7, 0.0],
        fov: 0.7,
        near: 0.3,
        far: 400.0,
    };
    let light = Light {
        minute: 12.0 * 60.0,
        shading: Shading::Classic,
        diag: Diag::default(),
        fog: None,
        walls: WallMode::Cutaway,
        page: false,
    };
    let shoot = |renderer: &mut crate::frame::Renderer, lot: &mut Lot, now: f64| {
        renderer.gate.scene_changed();
        renderer.frame(now, 0.0, |frame| lot.draw(frame, &camera, &light, (w, h)));
        let gpu = &renderer.gpu;
        let texture = gpu.stand_in().expect("no canvas: the stand-in");
        let read = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: u64::from(w * h * 4),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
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
        gpu.queue.submit([encoder.finish()]);
        read.slice(..)
            .map_async(wgpu::MapMode::Read, |r| r.unwrap());
        gpu.device
            .poll(wgpu::PollType::wait_indefinitely())
            .unwrap();
        read.slice(..).get_mapped_range().unwrap().to_vec()
    };
    let px = shoot(&mut renderer, &mut lot, 16.0);
    // Again with the finish-in-alpha ball's row turned into the same finish by the row's scalars.
    let in_alpha_slot = scene
        .surfaces
        .iter()
        .position(|s| s.flags & mat::FINISH_IN_ALPHA != 0)
        .expect("slot");
    let mut scalar = Surface::plain(0.1, 1.0);
    scalar.flags = mat::PLAIN;
    renderer.gpu.queue.write_buffer(
        &lot.own[0],
        (in_alpha_slot * size_of::<MaterialRow>()) as u64,
        bytemuck::bytes_of(&MaterialRow::of(&scalar, 0, 0, 0)),
    );
    let px_scalar = shoot(&mut renderer, &mut lot, 33.0);
    let gpu = &renderer.gpu;
    // (The canvas' format: bgra or rgba.)
    let bgra = matches!(
        gpu.format,
        wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb
    );
    // The picture, to judge by eye: target/tmp/surface-features.png.
    {
        let rgba: Vec<u8> = px
            .chunks(4)
            .flat_map(|c| {
                if bgra {
                    [c[2], c[1], c[0], 255]
                } else {
                    [c[0], c[1], c[2], 255]
                }
            })
            .collect();
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../target/tmp");
        std::fs::create_dir_all(&path).unwrap();
        let file = std::fs::File::create(path.join("surface-features.png")).unwrap();
        let mut png = png::Encoder::new(std::io::BufWriter::new(file), w, h);
        png.set_color(png::ColorType::Rgba);
        png.write_header().unwrap().write_image_data(&rgba).unwrap();
    }
    let vp = lot.block.view_proj;
    let screen = |p: [f64; 3]| {
        let c: Vec<f32> = (0..4)
            .map(|r| {
                vp[0][r] * p[0] as f32 + vp[1][r] * p[1] as f32 + vp[2][r] * p[2] as f32 + vp[3][r]
            })
            .collect();
        (
            ((c[0] / c[3]) * 0.5 + 0.5) * w as f32,
            (0.5 - (c[1] / c[3]) * 0.5) * h as f32,
        )
    };
    // The mean colour over a square `half` m either side of (x, y) + `d` on the thing's plane.
    let mean_in = |px: &[u8], (x, y): (f64, f64), d: (f64, f64), half: f64| {
        let (a, b) = (
            screen([x + d.0 - half, y + d.1 + half, -0.5]),
            screen([x + d.0 + half, y + d.1 - half, -0.5]),
        );
        let mut sum = [0.0f64; 3];
        let mut n = 0.0;
        for py in a.1 as u32..=b.1 as u32 {
            for pxl in a.0 as u32..=b.0 as u32 {
                let o = ((py * w + pxl) * 4) as usize;
                let c = [px[o], px[o + 1], px[o + 2]];
                let c = if bgra { [c[2], c[1], c[0]] } else { c };
                (0..3).for_each(|k| sum[k] += f64::from(c[k]));
                n += 1.0;
            }
        }
        sum.map(|s| s / n)
    };
    let mean = |at: (f64, f64), d: (f64, f64), half: f64| mean_in(&px, at, d, half);
    let lum = |c: [f64; 3]| 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
    let s = |i: usize| spots[i];
    // Tint-white: the white ball takes the blue, the red one keeps its own.
    let (tw, tr) = (
        mean(s(tint_white), (0.0, 0.0), 0.15),
        mean(s(tint_red), (0.0, 0.0), 0.15),
    );
    assert!(tw[2] > tw[0] + 40.0, "tint on white: {tw:?}");
    assert!(tr[0] > tr[2] + 40.0, "no tint on red: {tr:?}");
    // Stripes vary along a row of pixels and darken a little; whitewash lightens.
    let spread = |i: usize| {
        let row: Vec<f64> = (0..20)
            .map(|k| lum(mean(s(i), (-0.4 + k as f64 * 0.04, 0.0), 0.005)))
            .collect();
        let m = row.iter().sum::<f64>() / 20.0;
        (
            m,
            (row.iter().map(|x| (x - m).powi(2)).sum::<f64>() / 20.0).sqrt(),
        )
    };
    let ((sm, sd), (um, ud)) = (spread(striped), spread(unstriped));
    assert!(
        sd > ud + 2.0 && sm < um && sm > um * 0.85,
        "stripes {sm} ± {sd} against {um} ± {ud}"
    );
    assert!(
        lum(mean(s(washed), (0.0, 0.0), 0.3)) > um + 20.0,
        "whitewash"
    );
    // A plain metal's lower half reflects the sky, not the ground: brighter than a file's metal.
    let lower = |i: usize| lum(mean(s(i), (0.0, -0.3), 0.1));
    assert!(
        lower(plain_metal) > lower(file_metal) + 2.0,
        "plain metal {} against {}",
        lower(plain_metal),
        lower(file_metal)
    );
    // The plain finish from the vertex alpha is the same as from the row's scalars (8 bits: roughness 0.098).
    let fa = mean_in(&px, s(in_alpha), (0.0, 0.0), 0.35);
    let fb = mean_in(&px_scalar, s(in_alpha), (0.0, 0.0), 0.35);
    assert!(
        (0..3).all(|k| (fa[k] - fb[k]).abs() < 2.5),
        "finish in alpha {fa:?} against {fb:?}"
    );
    // Sheen brightens cloth towards its rim; a clear coat adds a highlight.
    let rim = |i: usize| lum(mean(s(i), (0.4, 0.0), 0.04));
    assert!(
        rim(sheen) > rim(unsheened) + 3.0,
        "sheen {} against {}",
        rim(sheen),
        rim(unsheened)
    );
    assert!(
        lum(mean(s(coat), (0.0, 0.0), 0.4)) > lum(mean(s(unsheened), (0.0, 0.0), 0.4)) + 1.0,
        "coat"
    );
    // The cut-out is gone where its alpha is under its cut, whole where over.
    // (Beside it: the lawn behind.)
    let sky = mean(s(cut), (-0.7, 0.0), 0.05);
    let (gone, kept) = (
        mean(s(cut), (-0.35, 0.0), 0.08),
        mean(s(cut), (0.35, 0.0), 0.08),
    );
    assert!(
        (0..3).all(|k| (gone[k] - sky[k]).abs() < 6.0),
        "cut away {gone:?} against what is behind {sky:?}"
    );
    assert!(
        (0..3).any(|k| (kept[k] - sky[k]).abs() > 30.0),
        "kept {kept:?}"
    );
    // Glass: the red through it, changed.
    let (through, bare) = (
        mean(s(glass), (0.0, 0.0), 0.2),
        mean(s(red), (0.4, 0.0), 0.04),
    );
    assert!(
        through[0] > through[1] + 20.0 && (through[1] - bare[1]).abs() > 10.0,
        "glass {through:?} over {bare:?}"
    );
    // Glows add, the stronger more; the film blends its green.
    let (g1, g2) = (
        lum(mean(s(glow_one), (0.0, 0.0), 0.2)),
        lum(mean(s(glow_more), (0.0, 0.0), 0.2)),
    );
    assert!(g2 > g1 + 5.0, "glow 1.5 {g2} against 1 {g1}");
    let behind = mean(s(film), (0.7, 0.0), 0.05);
    let filmed = mean(s(film), (0.0, 0.0), 0.2);
    assert!(
        filmed[1] > filmed[0] + 30.0 && filmed[1] > behind[1] - 40.0,
        "film {filmed:?} over {behind:?}"
    );
    // The decal in the ground's own plane wins over it.
    let (paint_px, lawn_px) = (screen([0.0, 0.0, -3.0]), screen([2.5, 0.0, -3.0]));
    let at_px = |(x, y): (f32, f32)| {
        let o = ((y as u32 * w + x as u32) * 4) as usize;
        lum([f64::from(px[o]), f64::from(px[o + 1]), f64::from(px[o + 2])])
    };
    assert!(
        at_px(paint_px) > at_px(lawn_px) + 60.0,
        "decal {} against the lawn {}",
        at_px(paint_px),
        at_px(lawn_px)
    );
    assert_eq!(pipelines::made_in_play(), 0);
}

/// A ball on the ground, a wall that only casts and a low wall that is only shown, drawn twice through the
/// renderer: both views draw, the sun map's casters are what cast, an equal frame is known as equal, and nothing
/// is made in play or reported by the device (the test renderer panics on an error).
/// A map goes into the biggest array it fills (a larger file from its level of that size), or into none.
#[test]
fn a_map_takes_the_array_of_its_size() {
    let file = |format, width: u32, height: u32, chain: u32| Ktx2 {
        format,
        width,
        height,
        levels: vec![Vec::new(); chain as usize],
    };
    let bc7 = wgpu::TextureFormat::Bc7RgbaUnorm;
    assert_eq!(MAP_SIZES, [1024, 512]);
    assert_eq!(size_class(&file(bc7, 1024, 1024, 11)), Some(0));
    assert_eq!(size_class(&file(bc7, 2048, 2048, 12)), Some(0));
    assert_eq!(size_class(&file(bc7, 512, 512, 10)), Some(1));
    assert_eq!(size_class(&file(bc7, 256, 256, 9)), None);
    assert_eq!(size_class(&file(bc7, 1024, 512, 11)), None);
    assert_eq!(size_class(&file(bc7, 1024, 1024, 4)), None);
    let etc = wgpu::TextureFormat::Etc2Rgba8Unorm;
    assert_eq!(size_class(&file(etc, 1024, 1024, 11)), None);
}

#[test]
fn a_lot_draws_its_views() {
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
    let (v, i) = ball(12, 1.0, [255; 4]);
    scene.templates.push(vec![Part {
        kind: Kind::Opaque,
        vertices: v,
        indices: i,
        cuts: Vec::new(),
    }]);
    let at = |x: f64, y: f64| {
        let mut m = [0.0; 16];
        (m[0], m[5], m[10], m[15], m[12], m[13]) = (1.0, 1.0, 1.0, 1.0, x, y);
        m
    };
    scene.place(lawn, &at(0.0, 0.0), flags::SHOWN);
    scene.place(1, &at(0.0, 0.5), flags::SHOWN | flags::CASTS_SUN);
    scene.place(1, &at(3.0, 0.5), flags::CASTS_SUN);
    scene.place(1, &at(-3.0, 0.5), flags::SHOWN);
    assert_eq!(scene.maps(), Vec::<String>::new());
    let gpu = &renderer.gpu;
    let mut sun = SunShadow::new(
        gpu,
        &mut renderer.budget,
        &renderer.quality.settings,
        Diag::default(),
    );
    sun.set_square(sun_shadow::Square {
        centre: [0.0; 3],
        radius: 10.0,
        relief: 0.0,
    });
    let mut lot = Lot::new(gpu, &layouts, &set, &scene, &[], [0.0; 3], 10.0, sun).expect("made");
    let camera = Camera {
        eye: [-8.0, 6.0, -8.0],
        target: [0.0; 3],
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
    // Main view: the ground and two balls' batches, and the sky; the sun map: the casting ones, drawn once.
    for (now, draws) in [(16.0, (3, 1)), (33.0, (3, 0))] {
        lot.plan(&mut renderer.budget, &light);
        renderer.gate.scene_changed();
        renderer.frame(now, 0.0, |frame| {
            lot.draw(frame, &camera, &light, (320, 180))
        });
        assert_eq!(
            lot.draws, draws,
            "one batch a (pipeline, mesh) in each view"
        );
    }
    assert!(lot.same(&camera, &light, (320, 180)));
    assert_eq!(pipelines::made_in_play(), 0);
}
/// The wind in `wgsl/lib/plants.wgsl` is `client_scene::nature`'s (`WIND`, `wind_kind`): the CPU's sway (things on
/// branches) and the shader's must not drift apart.
#[test]
fn the_shaders_wind_is_the_scenes() {
    use client_scene::nature::{WIND, wind_kind};
    let source = pipelines::FILES
        .iter()
        .find(|(f, _)| *f == "wind.wgsl")
        .unwrap()
        .1;
    let v = |x: &[f64]| {
        x.iter()
            .map(|x| format!("{x:?}"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let g = WIND.gust;
    let [a, b] = WIND.sway;
    for line in [
        format!("const WIND_DIR: vec2f = vec2f({});", v(&WIND.dir)),
        format!("const WIND_PHASE: vec2f = vec2f({});", v(&WIND.phase)),
        format!(
            "const WIND_GUST: vec4f = vec4f({});",
            v(&[g.base, g.amp, g.rate, g.phase])
        ),
        format!(
            "const WIND_SWAY_A: vec3f = vec3f({});",
            v(&[a.weight, a.rate, a.phase])
        ),
        format!(
            "const WIND_SWAY_B: vec3f = vec3f({});",
            v(&[b.weight, b.rate, b.phase])
        ),
        format!(
            "const WIND_BARK: vec4f = vec4f({});",
            v(&wind_kind("material.finish.bark").unwrap())
        ),
        format!(
            "const WIND_LEAVES: vec4f = vec4f({});",
            v(&wind_kind("material.finish.foliage").unwrap())
        ),
    ] {
        assert!(source.contains(&line), "wind.wgsl lacks `{line}`");
    }
    assert_eq!(
        wind_kind("material.finish.foliage"),
        wind_kind("material.finish.leafcards")
    );
}

/// The plants' kinds (`wgsl/wind.wgsl`) are drawn in the main view and cast in the sun's map, as an opaque thing.
#[test]
fn plants_draw_and_cast() {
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
    for kind in [Kind::Opaque, Kind::Trunk, Kind::Foliage] {
        let (v, i) = ball(12, 1.0, [255; 4]);
        scene.templates.push(vec![Part {
            kind,
            vertices: v,
            indices: i,
            cuts: Vec::new(),
        }]);
    }
    let at = |x: f64| {
        let mut m = [0.0; 16];
        (m[0], m[5], m[10], m[15], m[12], m[13]) = (1.0, 1.0, 1.0, 1.0, x, 0.5);
        m
    };
    scene.place(lawn, &at(0.0), flags::SHOWN);
    for (t, x) in [(1, -3.0), (2, 0.0), (3, 3.0)] {
        scene.place(t, &at(x), flags::SHOWN | flags::CASTS_SUN);
    }
    let mut sun = SunShadow::new(
        &renderer.gpu,
        &mut renderer.budget,
        &renderer.quality.settings,
        Diag::default(),
    );
    sun.set_square(sun_shadow::Square {
        centre: [0.0; 3],
        radius: 10.0,
        relief: 0.0,
    });
    let mut lot = Lot::new(
        &renderer.gpu,
        &layouts,
        &set,
        &scene,
        &[],
        [0.0; 3],
        10.0,
        sun,
    )
    .expect("made");
    let camera = Camera {
        eye: [-8.0, 6.0, -8.0],
        target: [0.0; 3],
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
    lot.plan(&mut renderer.budget, &light);
    renderer.gate.scene_changed();
    renderer.frame(16.0, 0.0, |frame| {
        lot.draw(frame, &camera, &light, (320, 180))
    });
    assert_eq!(
        lot.draws,
        (5, 3),
        "the ground, three balls and the sky; three cast"
    );
}

#[test]
fn the_camera_module_multiplies_and_keeps_the_kind_rows_in_step() {
    let id = [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ];
    let moved = look_at([1.0, 2.0, 3.0], [0.0, 0.0, 0.0]);
    assert_eq!(mul(&id, &moved), moved);
    assert_eq!(kinds::KINDS.len(), kinds::ROWS.len());
}
