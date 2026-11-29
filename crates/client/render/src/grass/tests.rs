//! The grass's tests: the cull on the GPU against the CPU's rule, the draws' indices, the vertex work against a
//! patch at a time, and `web/tests/grassUpload.test.ts` (R-14's row of render-plan/tests.md), its cases and values:
//! the engine's part (PlayCanvas's texture, its lazy first upload, WebGL2's `texSubImage2D`) as the Rust lawn has it
//! (`Maps::refresh` says what it sent; the textures are read back from the GPU).

use super::*;
use crate::gpu::measure::tests::renderer;
use crate::ground::tests::fixtures::big_world;
use crate::lot::{look_at, mul, perspective};
use client_base::quality::{GraphicsPreset, quality};
use client_scene::environment::RGB;
use client_scene::nature::grass::{GrassLand, grass_field};
use client_scene::nature::{BareTiles, lawn_changes, lawn_mask};
use serde_json::json;

/// Land of one green, all lawn, the town everywhere (the TS test's `flat`), `rise` m up a metre along x and rolling
/// along z.
struct Land {
    rise: f64,
}

impl GrassLand for Land {
    fn height_at(&self, x: f64, z: f64) -> f64 {
        self.rise * (x + 6.0 * (z * 0.11).sin())
    }
    fn terrain_colour(&self, _: f64, _: f64, _: f64, out: &mut RGB) -> f64 {
        *out = RGB {
            r: 0.5,
            g: 0.7,
            b: 0.3,
        };
        1.0
    }
    fn distance_to_town(&self, _: f64, _: f64) -> f64 {
        0.0
    }
}

const FLAT: Land = Land { rise: 0.0 };

/// The TS test's first world: `bigWorld({ seed: 3 }, [], side)` with one wall.
fn town(side: f64) -> WorldStructure {
    let mut world = big_world(json!({ "seed": 3 }), json!([]), side);
    world.walls = serde_json::from_value(json!([{ "axis": "h", "x": 8, "z": 8 }])).expect("a wall");
    world
}

fn with_things(world: &WorldStructure, things: &[(u32, &str, f64, f64)]) -> WorldStructure {
    let list: Vec<_> = things
        .iter()
        .map(|(id, def, x, z)| json!({ "id": id, "def": def, "x": x, "z": z, "rot": 0, "w": 1, "d": 1, "quality": 0 }))
        .collect();
    WorldStructure {
        objects: serde_json::from_value(json!(list)).expect("things"),
        ..world.clone()
    }
}

/// The view from `eye` to `target`.
fn view(eye: [f32; 3], target: [f32; 3]) -> View {
    let m = mul(
        &perspective(0.9, 16.0 / 9.0, 0.1, 2000.0),
        &look_at(eye, target),
    );
    View::new(&std::array::from_fn(|i| m[i / 4][i % 4]), eye, 0, 0, 0)
}

/// `buffer` read back as words.
fn words(gpu: &Gpu, buffer: &wgpu::Buffer) -> Vec<u32> {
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

/// The first level of `texture` (`bpp` bytes a texel) read back, row after row.
fn texels(gpu: &Gpu, texture: &wgpu::Texture, bpp: u32) -> Vec<u8> {
    let (w, h) = (texture.width(), texture.height());
    let stride = (w * bpp).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let staging = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::from(stride * h),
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
                bytes_per_row: Some(stride),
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
    staging.slice(..).map_async(wgpu::MapMode::Read, |_| {});
    let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
    let bytes = staging.slice(..).get_mapped_range().expect("mapped");
    bytes
        .chunks(stride as usize)
        .flat_map(|row| row[..(w * bpp) as usize].to_vec())
        .collect()
}

/// The cull's pipelines made here and now from its file (it includes nothing).
fn steps(gpu: &Gpu) -> [wgpu::ComputePipeline; 3] {
    let module = gpu
        .device
        .create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("grass cull"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../wgsl/grass_cull.wgsl").into()),
        });
    STEPS.map(|(_, entry, _)| {
        gpu.device
            .create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(entry),
                layout: None,
                module: &module,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            })
    })
}

/// A hilly field with a house's worth of rooms in it (patches with no grass).
fn hills() -> GrassField {
    let mut world = town(24.0);
    for z in 4..12 {
        for x in 10..18 {
            world.rooms[z * 24 + x] = 1;
        }
    }
    grass_field(&world, &Land { rise: 0.08 }, GRASS.margin)
}

#[test]
fn the_cull_on_the_gpu_is_the_cpus_rule_and_its_bunches_come_in_the_cells_order() {
    let Some(renderer) = renderer(64, 64) else {
        return;
    };
    let gpu = &renderer.gpu;
    let field = hills();
    assert!(field.patches.contains(&0) && field.patches.contains(&1));
    let views = [
        // The play camera over the lot; from the lawn's edge along it; from high up, straight down.
        view([12.0, 26.0, -8.0], [12.0, 0.0, 12.0]),
        view([-30.0, 1.7, -30.0], [20.0, 0.0, 20.0]),
        view([14.0, 40.0, 10.0], [14.0, 0.0, 10.0]),
    ];
    for preset in [
        GraphicsPreset::Low,
        GraphicsPreset::Medium,
        GraphicsPreset::High,
    ] {
        let q = quality(preset).grass;
        let mut blades = Blades::new(gpu, steps(gpu), q);
        let side = blades.side();
        for (v, view) in views.iter().enumerate() {
            let corner = blades.frame(
                |buffer, offset, data| gpu.queue.write_buffer(buffer, offset, data),
                &field,
                view,
                false,
            );
            let mut encoder = gpu.device.create_command_encoder(&Default::default());
            blades.dispatch(&mut encoder.begin_compute_pass(&Default::default()));
            gpu.queue.submit([encoder.finish()]);
            let (cells, bunches, args) = (
                words(gpu, &blades.cells),
                words(gpu, &blades.bunches),
                words(gpu, &blades.args),
            );
            // Each cell as the CPU's rule has it (or as it has it a rounding away).
            let mut window = Vec::new();
            super::window(&field, blades.at.expect("framed"), side, &mut window);
            let mut drawn = 0;
            for (k, cell) in window.iter().enumerate() {
                let at = [
                    corner[0] + (k as u32 % side) as f32 * 2.0,
                    corner[1] + (k as u32 / side) as f32 * 2.0,
                ];
                let near = [-1e-4, 0.0, 1e-4].map(|n| chosen_near(*cell, at, view, &q, n));
                assert!(
                    near.contains(&(cells[k] & 127)),
                    "{preset:?} view {v} cell {k}: {} against {near:?}",
                    cells[k] & 127
                );
                drawn += u32::from(cells[k] & 127 == near[1] && near[1] >> 2 > 0);
            }
            assert!(drawn > 20, "{preset:?} view {v}: {drawn} patches drawn");
            // The bunches: each class's list one after another, the cells in their order, a cell's bunches in theirs.
            let mut lists: [Vec<u32>; 3] = Default::default();
            for (k, cell) in cells.iter().enumerate() {
                for m in 0..(cell >> 2) & 31 {
                    lists[(cell & 3) as usize].push(k as u32 | m << 16);
                }
            }
            let mut first = HEADS as usize;
            for (class, list) in lists.iter().enumerate() {
                assert_eq!(
                    bunches[class] as usize, first,
                    "{preset:?} view {v} class {class}"
                );
                assert_eq!(&bunches[first..first + list.len()], &list[..]);
                assert_eq!(args[class * 5 + 1] as usize, list.len());
                first += list.len();
            }
            // (The draws' other arguments are as made.)
            let (_, ranges) = bunch_indices();
            for (class, (at, count)) in ranges.iter().enumerate() {
                assert_eq!(args[class * 5], *count);
                assert_eq!(args[class * 5 + 2..class * 5 + 5], [*at, 0, 0]);
            }
            // The census is the same sum.
            let c = census(&field, view, &q);
            for (class, list) in lists.iter().enumerate() {
                let off = (list.len() as i64 - i64::from(c.bunches[class])).abs();
                assert!(
                    off <= 64,
                    "{preset:?} view {v} class {class}: {off} bunches off the census"
                );
            }
            if preset == GraphicsPreset::Low {
                assert!(lists[0].is_empty(), "Low draws no 3-segment blades");
            }
        }
    }
}

#[test]
fn a_bunch_is_sixteen_blades_each_as_the_patch_mesh_had_them() {
    let (list, ranges) = bunch_indices();
    assert_eq!(ranges, [(0, 240), (240, 144), (384, 48)]);
    // (`pc/grass.ts` `patchMesh`: a quad a segment, the last a triangle to the tip.)
    assert_eq!(list[..15], [0, 1, 3, 0, 3, 2, 2, 3, 5, 2, 5, 4, 4, 5, 6]);
    assert_eq!(list[15..18], [7, 8, 10]);
    assert_eq!(
        list[240..249],
        [256, 257, 259, 256, 259, 258, 258, 259, 260]
    );
    assert_eq!(list[384..390], [512, 513, 514, 515, 516, 517]);
    for (class, (first, count)) in ranges.iter().enumerate() {
        let of = &list[*first as usize..(first + count) as usize];
        let per = 2 * (3 - class as u16) + 1;
        assert!(
            of.iter()
                .all(|i| i >> 8 == class as u16 && (i & 255) < BUNCH as u16 * per)
        );
    }
}

#[test]
fn fewer_vertices_are_shaded_than_a_patch_at_a_time() {
    let field = hills();
    for preset in [
        GraphicsPreset::Low,
        GraphicsPreset::Medium,
        GraphicsPreset::High,
    ] {
        let q = quality(preset).grass;
        for eye in [[12.0, 26.0, -8.0], [-30.0, 1.7, -30.0], [40.0, 12.0, 40.0]] {
            let c = census(&field, &view(eye, [12.0, 0.0, 12.0]), &q);
            assert!(c.patches > 50, "{preset:?} {eye:?}: {c:?}");
            // Fewer than the meshes' vertices (the TS's draws), far fewer than their runs without indices.
            assert!(c.vertices < c.before[1], "{preset:?} {eye:?}: {c:?}");
            assert!(c.indices <= c.before[0], "{preset:?} {eye:?}: {c:?}");
        }
    }
}

/// The town's texels (mask and shade) as grown afresh for `world`.
fn fresh(world: &WorldStructure) -> (GrassField, Vec<u8>) {
    let f = grass_field(world, &FLAT, GRASS.margin);
    let bytes = town_bytes(&f, [0, 0, f.town_w as u32, f.town_d as u32]);
    (f, bytes)
}

/// A lawn's maps for `world` and what the landscape's `refreshLawn` keeps beside them.
struct Kept {
    maps: Maps,
    field: GrassField,
    world: WorldStructure,
    mask: Option<LawnMask>,
    bare: BareTiles,
}

impl Kept {
    fn new(gpu: &Gpu, world: WorldStructure) -> Kept {
        let field = grass_field(&world, &FLAT, GRASS.margin);
        let q = quality(GraphicsPreset::Medium).grass;
        let maps = Maps::new(gpu, Some(&field), &q, 0, None);
        let mask = lawn_mask(&world, None, None);
        let mut bare = BareTiles::new();
        bare.keep(&world, &mask, None);
        Kept {
            maps,
            field,
            world,
            mask: Some(mask),
            bare,
        }
    }

    /// `next` as the landscape's `refreshLawn` gives it.
    fn refresh(&mut self, gpu: &Gpu, next: WorldStructure) -> Sent {
        let rects = lawn_changes(&self.world, &next);
        let change = rects.as_deref().map(|rects| LawnChange {
            was: &self.world,
            rects,
        });
        let mask = lawn_mask(&next, self.mask.take(), rects.as_deref());
        let bare = self.bare.keep(&next, &mask, change.as_ref());
        let sent = self.maps.refresh(
            gpu,
            &mut self.field,
            &next,
            Some(&mask),
            Some(&bare),
            change.as_ref(),
        );
        self.mask = Some(mask);
        self.world = next;
        sent
    }
}

#[test]
fn the_rectangle_round_the_change_is_sent_and_the_lawn_map_only_when_it_changed() {
    let Some(renderer) = renderer(64, 64) else {
        return;
    };
    let gpu = &renderer.gpu;
    let world = town(24.0);
    let mut kept = Kept::new(gpu, world.clone());
    let n = GRASS.town_texels as u32;
    assert_eq!(kept.maps.textures[1].width(), 24 * n);
    // A bench on the lawn: the town's mask, its shade and the lawn's worn earth under it.
    let bench = with_things(&world, &[(1, "parkBench", 12.0, 12.0)]);
    let sent = kept.refresh(gpu, bench.clone());
    // (The rectangles are the TS test's `writeTexture` calls: origin and size.)
    assert_eq!(
        sent,
        Sent {
            town: Some([36, 36, 28, 28]),
            lawn: true,
            remade: false
        }
    );
    let (grown, bytes) = fresh(&bench);
    assert_eq!(kept.field.town, grown.town);
    assert_eq!(kept.field.shade, grown.shade);
    assert_ne!(bytes, fresh(&world).1);
    assert_eq!(texels(gpu, &kept.maps.textures[1], 2), bytes);
    assert_eq!(kept.maps.lawn_sent, kept.field.lawn);
    assert_eq!(texels(gpu, &kept.maps.textures[2], 4), grown.lawn);
    // A stool (shade, no worn earth): the mask's rectangle sent, the lawn's map not.
    let stool = with_things(
        &world,
        &[(1, "parkBench", 12.0, 12.0), (2, "stool", 4.0, 16.0)],
    );
    let sent = kept.refresh(gpu, stool.clone());
    assert_eq!(
        sent,
        Sent {
            town: Some([4, 52, 28, 28]),
            lawn: false,
            remade: false
        }
    );
    assert_eq!(texels(gpu, &kept.maps.textures[1], 2), fresh(&stool).1);
    // Nothing changed: nothing sent.
    let again = WorldStructure {
        version: 2.0,
        ..stool.clone()
    };
    assert_eq!(kept.refresh(gpu, again), Sent::default());
    // The bench moved: both places sent, the copy on the GPU as the world is.
    let moved = with_things(
        &world,
        &[(1, "parkBench", 16.0, 4.0), (2, "stool", 4.0, 16.0)],
    );
    let sent = kept.refresh(gpu, moved.clone());
    assert!(sent.town.is_some() && !sent.remade);
    assert_eq!(texels(gpu, &kept.maps.textures[1], 2), fresh(&moved).1);
    assert_eq!(texels(gpu, &kept.maps.textures[2], 4), kept.field.lawn);
}

#[test]
fn a_town_of_another_size_gets_textures_of_its_own_sized_to_it() {
    let Some(renderer) = renderer(64, 64) else {
        return;
    };
    let gpu = &renderer.gpu;
    let mut kept = Kept::new(gpu, town(24.0));
    let bigger = town(32.0);
    let sent = kept.refresh(gpu, bigger.clone());
    assert_eq!(
        sent,
        Sent {
            town: None,
            lawn: false,
            remade: true
        }
    );
    let n = GRASS.town_texels as usize;
    assert_eq!(kept.field.town_w, 32 * n);
    let [_, town, lawn] = &kept.maps.textures;
    assert_eq!(
        (town.width() as usize, town.height() as usize),
        (kept.field.town_w, kept.field.town_d)
    );
    assert_eq!((lawn.width(), lawn.height()), (32, 32));
    assert_eq!(texels(gpu, town, 2), fresh(&bigger).1);
    assert_eq!(kept.maps.lawn_sent, kept.field.lawn);
    assert_eq!(texels(gpu, lawn, 4), kept.field.lawn);
    assert_eq!(kept.maps.block.town[..2], [32.0, 32.0]);
}
