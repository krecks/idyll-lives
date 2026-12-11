//! The WGSL of the cutaway, the wall hole, the dig, the underground and windowless rooms and the rooms'
//! light (`wgsl/{cutaway,under,rooms}.wgsl`) run on the machine's GPU, case by case, against the goldens for the
//! same uniforms and masks.
//!
//! The libraries are assembled as `build.rs` does (each include once) with test entry points after them; the frame
//! block, the room mask and the rooms' rows are the renderer's own (`rooms.rs`).

use client_base::protocol_build::{DiagDir, DiagonalWall, OpeningKind};
use client_base::render_types::WallMode;
use client_base::storeys::walls_up;
use client_render::device::{Gpu, Hooks, wgpu};
use client_render::rooms::{
    self, DarkTiles, RoomMaskMap, RoomsBlock, WALL_STUB, dark, mark_rooms, room_rows,
};
use client_render::units::FrameBlock;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use wgpu::util::DeviceExt;

/// `file` with its includes resolved, each once, every define off (the libraries tested hold only `#if A` …
/// [`#else` …] `#endif`, not nested: `lit.wgsl`'s `OWN_LIGHT`).
fn assemble(root: &Path, file: &str, seen: &mut HashSet<String>, out: &mut String) {
    if !seen.insert(file.into()) {
        return;
    }
    let text = std::fs::read_to_string(root.join(file)).unwrap();
    let mut skip = false;
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with("#if") {
            assert!(!t.contains('!') && !t.contains("||"), "{file}: {t}");
            skip = true;
        } else if t == "#else" || t == "#endif" {
            skip = t == "#else" && !skip;
        } else if skip {
        } else if let Some(path) = t.strip_prefix("#include ") {
            assemble(root, path.trim_matches('"'), seen, out);
        } else {
            out.push_str(line);
            out.push('\n');
        }
    }
}

const ENTRIES: &str = r#"
@group(3) @binding(0) var<storage, read> input: array<vec4f>;
@group(3) @binding(1) var<storage, read_write> output: array<vec4f>;

@compute @workgroup_size(1)
fn cut(@builtin(global_invocation_id) id: vec3u) {
    let i = input[id.x];
    let b = bitcast<u32>(i.w);
    let c = vec4u(b & 255u, (b >> 8u) & 255u, (b >> 16u) & 255u, b >> 24u);
    output[id.x] = vec4f(cut_vertex(i.xyz, c, 0u), 0.0);
}

// Two inputs a case: the point and its cut stream, the instance's flags.
@compute @workgroup_size(1)
fn storey_cut(@builtin(global_invocation_id) id: vec3u) {
    let i = input[id.x * 2u];
    let b = bitcast<u32>(i.w);
    let c = vec4u(b & 255u, (b >> 8u) & 255u, (b >> 16u) & 255u, b >> 24u);
    output[id.x] = vec4f(cut_vertex(i.xyz, c, bitcast<u32>(input[id.x * 2u + 1u].x)), 0.0);
}

@compute @workgroup_size(1)
fn hole(@builtin(global_invocation_id) id: vec3u) {
    output[id.x] = vec4f(f32(in_wall_hole(input[id.x].xyz)));
}

@compute @workgroup_size(1)
fn dig(@builtin(global_invocation_id) id: vec3u) {
    let i = input[id.x];
    output[id.x] = vec4f(f32(dug(i.xyz, bitcast<u32>(i.w))));
}

@compute @workgroup_size(1)
fn under(@builtin(global_invocation_id) id: vec3u) {
    let u = under_at(input[id.x].xyz);
    output[id.x] = vec4f(u.share, f32(u.grey));
}

// Two inputs a case: the point, the normal.
@compute @workgroup_size(1)
fn room(@builtin(global_invocation_id) id: vec3u) {
    let p = input[id.x * 2u].xyz;
    let n = input[id.x * 2u + 1u].xyz;
    let here = room_here(p, n);
    let light = room_light(room_lit_at(p, n, here));
    output[id.x] = vec4f(f32(room_of(p)), f32(here), f32(room_lit_at(p, n, here)), light.y);
}

// Three inputs a case: (to the lamp xyz, range), (spot xyz, inner), (from the lamp xyz, outer).
@compute @workgroup_size(1)
fn lamp(@builtin(global_invocation_id) id: vec3u) {
    let a = input[id.x * 3u];
    let b = input[id.x * 3u + 1u];
    let c = input[id.x * 3u + 2u];
    output[id.x] = vec4f(lamp_falloff(a.w, a.xyz), lamp_spot(b.xyz, b.w, c.w, c.xyz),
        lamp_shadow_cone(0.25, b.xyz, c.xyz, vec2f(0.2, 0.3)), f32(room_skips(u32(a.x), u32(a.y))));
}

// A surface at the point (normal up, grey, matte): its fill, ambient, reflection and direct light, three outputs.
@compute @workgroup_size(1)
fn light(@builtin(global_invocation_id) id: vec3u) {
    var s = surface_at(input[id.x].xyz, vec3f(0.0, 1.0, 0.0));
    s.v = vec3f(0.0, 1.0, 0.0);
    let l = light_room(s, room_here(s.world, s.n));
    output[id.x * 4u] = vec4f(l.fill, 0.0);
    output[id.x * 4u + 1u] = vec4f(l.ambient, 0.0);
    output[id.x * 4u + 2u] = vec4f(l.reflection, 0.0);
    output[id.x * 4u + 3u] = vec4f(l.direct, 0.0);
}
"#;

struct Rig {
    gpu: Gpu,
    module: wgpu::ShaderModule,
    frame: wgpu::Buffer,
    rooms: wgpu::Buffer,
    mask: RoomMaskMap,
    sun: wgpu::TextureView,
    cmp: wgpu::Sampler,
    /// The sky atlas: black here, read by the reflection.
    sky: wgpu::TextureView,
    /// The clouds' shadows' map and its sampler (`light_sun` reads it; the block's strength is 0: none).
    clouds: wgpu::TextureView,
    smp: wgpu::Sampler,
}

impl Rig {
    fn new() -> Option<Rig> {
        let hooks = Hooks {
            lost: |_| {},
            error: |e| panic!("{e}"),
            now: || 0.0,
        };
        let Ok(gpu) = pollster::block_on(Gpu::new(None, 64, 64, hooks)) else {
            eprintln!("no GPU here: skipped");
            return None;
        };
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/wgsl");
        let mut source = String::new();
        let mut seen = HashSet::new();
        for f in ["rooms.wgsl", "cutaway.wgsl"] {
            assemble(&root, f, &mut seen, &mut source);
        }
        source.push_str(ENTRIES);
        let module = gpu
            .device
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("rooms test"),
                source: wgpu::ShaderSource::Wgsl(source.into()),
            });
        let frame = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: size_of::<FrameBlock>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let rooms = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: (size_of::<rooms::RoomRow>() * rooms::ROOM_LIGHTS) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let sun = gpu
            .device
            .create_texture(&wgpu::TextureDescriptor {
                texture_binding_view_dimension: None,
                label: None,
                size: wgpu::Extent3d {
                    width: 1,
                    height: 1,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Depth32Float,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
            .create_view(&Default::default());
        let cmp = gpu.device.create_sampler(&wgpu::SamplerDescriptor {
            compare: Some(wgpu::CompareFunction::GreaterEqual),
            ..Default::default()
        });
        let mask = RoomMaskMap::new(&gpu);
        let tex = |format| {
            gpu.device
                .create_texture(&wgpu::TextureDescriptor {
                    texture_binding_view_dimension: None,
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
                    usage: wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
                .create_view(&Default::default())
        };
        let sky = tex(wgpu::TextureFormat::Rgba8Unorm);
        let clouds = tex(wgpu::TextureFormat::R8Unorm);
        let smp = gpu.device.create_sampler(&Default::default());
        Some(Rig {
            sky,
            gpu,
            module,
            frame,
            rooms,
            mask,
            sun,
            cmp,
            clouds,
            smp,
        })
    }

    /// Runs `entry` over `cases` invocations with `input`, returning `outputs` vec4s.
    fn run(
        &self,
        entry: &str,
        block: &FrameBlock,
        rows: &[rooms::RoomRow],
        input: &[[f32; 4]],
        cases: u32,
        outputs: usize,
    ) -> Vec<[f32; 4]> {
        let g = &self.gpu;
        g.queue
            .write_buffer(&self.frame, 0, bytemuck::bytes_of(block));
        g.queue
            .write_buffer(&self.rooms, 0, bytemuck::cast_slice(rows));
        let pipeline = g
            .device
            .create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(entry),
                layout: None,
                module: &self.module,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            });
        let input = g
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: None,
                contents: bytemuck::cast_slice(input),
                usage: wgpu::BufferUsages::STORAGE,
            });
        let size = (outputs * 16) as u64;
        let output = g.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        // The groups the entry uses (an auto layout has only those bindings).
        let wants: [&[(u32, wgpu::BindingResource)]; 4] = [
            &[(0, self.frame.as_entire_binding())],
            &[(3, self.rooms.as_entire_binding())],
            &[
                (2, wgpu::BindingResource::Sampler(&self.smp)),
                (3, wgpu::BindingResource::TextureView(&self.sun)),
                (5, wgpu::BindingResource::Sampler(&self.cmp)),
                (6, wgpu::BindingResource::TextureView(&self.mask.view)),
                (8, wgpu::BindingResource::TextureView(&self.sky)),
                (9, wgpu::BindingResource::TextureView(&self.clouds)),
            ],
            &[
                (0, input.as_entire_binding()),
                (1, output.as_entire_binding()),
            ],
        ];
        let uses: HashMap<&str, [&[u32]; 4]> = HashMap::from([
            ("cut", [&[0][..], &[], &[], &[0, 1]]),
            ("storey_cut", [&[0][..], &[], &[], &[0, 1]]),
            ("hole", [&[0][..], &[], &[], &[0, 1]]),
            ("dig", [&[0][..], &[], &[], &[0, 1]]),
            ("under", [&[0][..], &[], &[6], &[0, 1]]),
            ("room", [&[0][..], &[3], &[6], &[0, 1]]),
            ("lamp", [&[][..], &[], &[], &[0, 1]]),
            ("light", [&[0][..], &[3], &[2, 3, 5, 6, 8, 9], &[0, 1]]),
        ]);
        let mut encoder = g.device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(&pipeline);
            for (i, used) in uses[entry].iter().enumerate() {
                if used.is_empty() {
                    continue;
                }
                let entries: Vec<wgpu::BindGroupEntry> = wants[i]
                    .iter()
                    .filter(|(b, _)| used.contains(b))
                    .map(|(binding, resource)| wgpu::BindGroupEntry {
                        binding: *binding,
                        resource: resource.clone(),
                    })
                    .collect();
                let group = g.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: None,
                    layout: &pipeline.get_bind_group_layout(i as u32),
                    entries: &entries,
                });
                pass.set_bind_group(i as u32, &group, &[]);
            }
            pass.dispatch_workgroups(cases, 1, 1);
        }
        g.queue.submit([encoder.finish()]);
        bytemuck::pod_collect_to_vec(&g.read_buffer(&output, 0, size))
    }
}

/// A cut case: the stream, the wall mode, the camera's way (x, z), where the vertex goes.
type Case = ([u8; 4], WallMode, [f32; 2], [f32; 3]);
/// A lamp case: to the lamp, range, spot, inner, from the lamp, outer.
type LampCase = ([f32; 3], f32, [f32; 3], f32, [f32; 3], f32);

fn close(a: [f32; 4], b: [f32; 4], eps: f32) -> bool {
    (0..4).all(|k| (a[k] - b[k]).abs() <= eps)
}

/// A cut stream's four bytes as the f32 whose bits they are (the test's input lane).
fn packed(c: [u8; 4]) -> f32 {
    f32::from_bits(u32::from_le_bytes(c))
}

#[test]
fn a_hidden_vertex_goes_to_one_point_on_every_storey() {
    // (To one point, not only lowered: upstairs that was the room below.)
    let Some(rig) = Rig::new() else { return };
    let mut block = FrameBlock::default();
    block
        .rooms
        .set_walls(WallMode::Down, [0.0; 3], [0.0, 0.0, 1.0]);
    let hide = packed([15, 2, 15, 0]);
    let input: Vec<[f32; 4]> = [
        [1.0, 0.1, 2.0],
        [7.5, 2.7, -3.0],
        [3.0, 5.6, 4.0],
        [-2.0, 8.3, 9.0],
    ]
    .iter()
    .map(|p| [p[0], p[1], p[2], hide])
    .collect();
    let out = rig.run("cut", &block, &room_rows(&HashMap::new()), &input, 4, 4);
    for o in out {
        assert_eq!(o, [0.0, -2.0, 0.0, 0.0]);
    }
}

#[test]
fn walls_drop_by_the_look_bits_in_both_masks_and_all_with_the_walls_down() {
    let Some(rig) = Rig::new() else { return };
    // Cases: (the vertex, its stream, the wall mode, the camera's way) → where it goes: cut when the look bits hit
    // mask A and mask B, or every wall is down; clamp to the stub less the sink.
    let p = [2.0, 2.4, 3.0];
    let stub = WALL_STUB;
    let cases: [Case; 10] = [
        // Looking +x (bit 1): a wall cut along +x clamps; one cut along -z only stays.
        (
            [1, 1, 15, 0],
            WallMode::Cutaway,
            [1.0, 0.0],
            [2.0, stub, 3.0],
        ),
        ([8, 1, 15, 0], WallMode::Cutaway, [1.0, 0.0], p),
        // A post: both masks must hit (+x and -z: looking +x alone keeps it; looking +x and -z cuts it).
        ([1, 1, 8, 0], WallMode::Cutaway, [1.0, 0.0], p),
        (
            [1, 1, 8, 0],
            WallMode::Cutaway,
            [
                std::f32::consts::FRAC_1_SQRT_2,
                -std::f32::consts::FRAC_1_SQRT_2,
            ],
            [2.0, stub, 3.0],
        ),
        // The sink: 40 mm under the stub; a vertex already under it stays.
        (
            [15, 1, 15, 40],
            WallMode::Down,
            [1.0, 0.0],
            [2.0, stub - 0.04, 3.0],
        ),
        ([15, 1, 15, 0], WallMode::Down, [1.0, 0.0], [2.0, 0.1, 3.0]),
        // Kept with every wall down; nothing cut with the walls up.
        ([15, 0, 15, 0], WallMode::Down, [1.0, 0.0], p),
        ([15, 1, 15, 0], WallMode::Up, [1.0, 0.0], p),
        ([15, 2, 15, 0], WallMode::Up, [1.0, 0.0], p),
        // Under a third of the way along an axis the camera's look has no bit there (0.2 along +x, the rest -z).
        ([1, 1, 15, 0], WallMode::Cutaway, [0.2, -0.98], p),
    ];
    for (i, (cut, mode, look, want)) in cases.into_iter().enumerate() {
        let mut block = FrameBlock::default();
        block
            .rooms
            .set_walls(mode, [0.0; 3], [look[0], 0.0, look[1]]);
        let at = if i == 5 { [2.0, 0.1, 3.0] } else { p };
        let out = rig.run(
            "cut",
            &block,
            &room_rows(&HashMap::new()),
            &[[at[0], at[1], at[2], packed(cut)]],
            1,
            1,
        );
        assert!(
            close(out[0], [want[0], want[1], want[2], 0.0], 1e-6),
            "case {i}: {:?} for {want:?}",
            out[0]
        );
    }
}

#[test]
fn viewing_storey_one_cut_away_the_ground_storeys_walls_stand_whole_and_its_own_are_cut() {
    let Some(rig) = Rig::new() else { return };
    // Cut away looking +x: a wall top 2.4 m up (in its storey's own space) on a wall that drops that way, on the
    // ground storey and on storey 1, with storey 1 in view; flagged as the lot flags each storey's draws.
    let mut block = FrameBlock::default();
    block
        .rooms
        .set_walls(WallMode::Cutaway, [0.0; 3], [1.0, 0.0, 0.0]);
    let top = [2.0, 2.4, 3.0];
    let input: Vec<[f32; 4]> = [0.0, 1.0]
        .iter()
        .flat_map(|&k| {
            let up = if walls_up(k, 1.0) {
                rooms::flags::WALLS_UP
            } else {
                0
            };
            [
                [top[0], top[1], top[2], packed([1, 1, 15, 0])],
                [f32::from_bits(up), 0.0, 0.0, 0.0],
            ]
        })
        .collect();
    let out = rig.run(
        "storey_cut",
        &block,
        &room_rows(&HashMap::new()),
        &input,
        2,
        2,
    );
    assert_eq!(
        out[0],
        [2.0, 2.4, 3.0, 0.0],
        "the ground storey's wall at full height"
    );
    assert_eq!(
        out[1],
        [2.0, WALL_STUB, 3.0, 0.0],
        "storey 1's wall cut to the stub"
    );
}

#[test]
fn the_hole_and_the_dig_drop_what_they_cover() {
    let Some(rig) = Rig::new() else { return };
    let mut block = FrameBlock::default();
    // A hole 0.3 m either side of the wall from (2, 5) to (4, 5), from 0.1 m to 2.2 m up.
    block
        .rooms
        .set_hole(Some(([2.0, 5.0, 4.0, 5.0], 0.3, 0.1, 2.2)));
    let points = [
        ([3.0, 1.0, 5.1], 1.0),
        ([3.0, 1.0, 5.35], 0.0),
        ([1.9, 1.0, 5.0], 0.0),
        ([4.0, 1.0, 5.0], 1.0),
        ([3.0, 2.3, 5.0], 0.0),
        ([3.0, 0.05, 5.0], 0.0),
    ];
    let input: Vec<[f32; 4]> = points
        .iter()
        .map(|(p, _)| [p[0], p[1], p[2], 0.0])
        .collect();
    let out = rig.run(
        "hole",
        &block,
        &room_rows(&HashMap::new()),
        &input,
        points.len() as u32,
        points.len(),
    );
    for ((p, want), o) in points.iter().zip(&out) {
        assert_eq!(o[0], *want, "{p:?}");
    }
    block.rooms.set_hole(None);
    let out = rig.run(
        "hole",
        &block,
        &room_rows(&HashMap::new()),
        &input[..1],
        1,
        1,
    );
    assert_eq!(out[0][0], 0.0, "a zero width hides nothing");

    // Dug over (10, 10)..(20, 16) above -0.5 m: the landscape's draws (flag DIG) there, the water's (DIG_WHOLE) at any
    // height, nothing else and nothing while off.
    block
        .rooms
        .set_dig([10.0, 10.0, 20.0, 16.0], true, -0.5, false);
    let dig = f32::from_bits(rooms::flags::DIG);
    let whole = f32::from_bits(rooms::flags::DIG_WHOLE);
    let points = [
        ([12.0, 0.0, 12.0, dig], 1.0),
        ([12.0, -0.8, 12.0, dig], 0.0),
        ([12.0, -0.8, 12.0, whole], 1.0),
        ([12.0, 0.0, 12.0, 0.0], 0.0),
        ([21.0, 0.0, 12.0, dig], 0.0),
        ([12.0, 0.0, 9.0, whole], 0.0),
    ];
    let input: Vec<[f32; 4]> = points.iter().map(|(p, _)| *p).collect();
    let out = rig.run(
        "dig",
        &block,
        &room_rows(&HashMap::new()),
        &input,
        points.len() as u32,
        points.len(),
    );
    for ((p, want), o) in points.iter().zip(&out) {
        assert_eq!(o[0], *want, "{p:?}");
    }
    block
        .rooms
        .set_dig([10.0, 10.0, 20.0, 16.0], false, -0.5, false);
    let out = rig.run(
        "dig",
        &block,
        &room_rows(&HashMap::new()),
        &input[..1],
        1,
        1,
    );
    assert_eq!(out[0][0], 0.0, "not dug while off");
}

fn diagonal(axis: DiagDir, x: f64, z: f64, rooms: [f64; 2]) -> DiagonalWall {
    DiagonalWall {
        axis,
        x,
        z,
        kind: OpeningKind::Door,
        rooms,
        faces: None,
        form: None,
        style: None,
    }
}

/// A lot 6 × 4 tiles from (10, 20): outdoors on row 0, room 5 on columns 0..3 and room 8 on 3..6 below it; a 'dp'
/// diagonal at (1, 2) (half 0 room 5, half 1 room 8) and a 'dn' one at (4, 3) (half 0 room 8, half 1 room 5); two
/// storeys (the second's rows 4..8 all room 9).
fn lot_mask() -> client_render::rooms::RoomMask {
    let (w, d) = (16u32, 28u32);
    let mut world = vec![0u16; (w * d) as usize];
    for z in 0..d {
        for x in 0..w {
            let (lx, lz) = (x as i32 - 10, z as i32 - 20);
            world[(z * w + x) as usize] = if !(0..6).contains(&lx) || !(1..4).contains(&lz) {
                0
            } else if lx < 3 {
                5
            } else {
                8
            };
        }
    }
    for z in 24..28 {
        for x in 10..16 {
            world[(z * w + x) as usize] = 9;
        }
    }
    let diags = [
        diagonal(DiagDir::Dp, 11.0, 22.0, [5.0, 8.0]),
        diagonal(DiagDir::Dn, 14.0, 23.0, [8.0, 5.0]),
    ];
    // (The second storey's rows are 4 on in this world, drawn over the first: the mask's storeys.)
    let (m, ids) = mark_rooms((w, d), &world, &diags, [10, 20, 6, 4], 0, &[0, 4]);
    assert_eq!(ids, HashMap::from([(0, 1), (5, 3), (8, 4), (9, 5)]));
    m
}

#[test]
fn a_fragment_knows_its_room_by_the_mask_and_a_walls_edge_takes_the_rooms_light() {
    let Some(mut rig) = Rig::new() else { return };
    let mut block = FrameBlock::default();
    let mask = lot_mask();
    rig.mask.show(&rig.gpu, Some(&mask), None, &mut block.rooms);
    // Room 4 (world 8) lamplit by night: a fifth of the sky left.
    let rows = room_rows(&HashMap::from([(4, (0.6, 0.2))]));
    let up = [0.0, 1.0, 0.0];
    let cases: [([f32; 3], [f32; 3], [f32; 4]); 12] = [
        // (point, normal) → (room_of the point, its room out along the normal, the room whose light it has, its sky)
        ([10.5, 1.0, 21.5], up, [3.0, 3.0, 3.0, 1.0]),
        ([14.5, 1.0, 21.5], up, [4.0, 4.0, 4.0, 0.2]),
        // Outdoors on row 0; off the lot unknown; under the lowest storey and above the second unknown.
        ([12.5, 1.0, 20.5], up, [1.0, 1.0, 1.0, 1.0]),
        ([9.5, 1.0, 21.5], up, [0.0, 0.0, 0.0, 1.0]),
        ([12.5, -0.5, 21.5], up, [0.0, 0.0, 0.0, 1.0]),
        // The second storey (2.8 m up): room 5 there.
        ([12.5, 3.5, 21.5], up, [5.0, 5.0, 5.0, 1.0]),
        ([12.5, 6.0, 21.5], [0.0, 0.0, 0.0], [0.0, 0.0, 0.0, 1.0]),
        // The 'dp' tile (11, 22): half 1 is v > u (room 4), half 0 v < u (room 3).
        ([11.2, 1.0, 22.8], [0.0, 0.0, 0.0], [4.0, 4.0, 4.0, 0.2]),
        ([11.8, 1.0, 22.2], [0.0, 0.0, 0.0], [3.0, 3.0, 3.0, 1.0]),
        // The 'dn' tile (14, 23): half 1 is u + v > 1 (room 3), half 0 room 4.
        ([14.8, 1.0, 23.8], [0.0, 0.0, 0.0], [3.0, 3.0, 3.0, 1.0]),
        ([14.2, 1.0, 23.2], [0.0, 0.0, 0.0], [4.0, 4.0, 4.0, 0.2]),
        // The outside face of the front wall (z = 21, facing -z): outdoors by the mask, but inside the wall over room
        // 4's tile it has room 4's light.
        ([14.5, 1.0, 21.07], [0.0, 0.0, -1.0], [4.0, 1.0, 4.0, 0.2]),
    ];
    let mut input = Vec::new();
    for (p, n, _) in &cases {
        input.push([p[0], p[1], p[2], 0.0]);
        input.push([n[0], n[1], n[2], 0.0]);
    }
    let out = rig.run(
        "room",
        &block,
        &rows,
        &input,
        cases.len() as u32,
        cases.len(),
    );
    for ((p, n, want), o) in cases.iter().zip(&out) {
        assert!(close(*o, *want, 1e-6), "{p:?} {n:?}: {o:?} for {want:?}");
    }
    // Masking off: unknown everywhere.
    rig.mask.show(&rig.gpu, None, None, &mut block.rooms);
    let out = rig.run("room", &block, &rows, &input[..2], 1, 1);
    assert_eq!(out[0], [0.0, 0.0, 0.0, 1.0]);
}

#[test]
fn the_lamps_fall_off_and_keep_to_their_rooms_as_tuned() {
    let Some(rig) = Rig::new() else { return };
    let block = FrameBlock::default();
    let down = [0.0, -1.0, 0.0];
    // (to the lamp, range, spot, inner, from the lamp, outer, rooms here and there) through the falloff, the spot and
    // the room skip.
    let cases: [LampCase; 5] = [
        ([2.0, 0.0, 0.0], 10.0, down, -0.9, down, -0.95),
        ([0.0, 3.0, 4.0], 6.0, down, 0.5, [0.0, -0.8, 0.6], 0.5),
        ([3.0, 4.0, 0.0], 5.0, down, 0.9, [0.6, -0.8, 0.0], 0.5),
        ([5.0, 0.0, 0.0], 4.0, down, 0.9, [0.0, -1.0, 0.0], 0.5),
        (
            [0.01, 0.0, 0.0],
            4.0,
            down,
            0.7,
            [0.714_143, -0.7, 0.0],
            0.7,
        ),
    ];
    let mut input = Vec::new();
    for (to, range, spot, inner, l, outer) in &cases {
        input.push([to[0], to[1], to[2], *range]);
        input.push([spot[0], spot[1], spot[2], *inner]);
        input.push([l[0], l[1], l[2], *outer]);
    }
    let out = rig.run(
        "lamp",
        &block,
        &room_rows(&HashMap::new()),
        &input,
        cases.len() as u32,
        cases.len(),
    );
    for ((to, range, spot, inner, l, outer), o) in cases.iter().zip(&out) {
        // The falloff window over max(d·d, 1e-4): (saturate(1 - (d²/r²)²))² / d².
        let d2: f32 = to.iter().map(|v| v * v).sum();
        let w = (1.0 - (d2 / (range * range)).powi(2)).clamp(0.0, 1.0);
        let falloff = w * w / d2.max(1e-4);
        let c: f32 = (0..3).map(|k| spot[k] * l[k]).sum();
        let spot_effect = if *inner < -0.5 {
            1.0
        } else if *inner <= outer + 1e-4 {
            // A spherical Gaussian lobe about the axis: a hundredth at the cone's edge.
            (100f32.log2() * (c - 1.0) / (1.0 - outer).max(1e-4)).exp2()
        } else {
            ((c - outer) / (inner - outer)).clamp(0.0, 1.0).powi(2)
        };
        let t = ((c - 0.2) / 0.1).clamp(0.0, 1.0);
        let cone = 1.0 + (0.25 - 1.0) * t * t * (3.0 - 2.0 * t);
        let skips = to[0] as u32 > 0 && to[1] as u32 > 0 && to[0] as u32 != to[1] as u32;
        let want = [falloff, spot_effect, cone, f32::from(skips)];
        assert!(
            close(*o, want, 1e-4 * falloff.max(1.0)),
            "{to:?}: {o:?} for {want:?}"
        );
    }
    // The physical cone: a hundredth of the light at its edge, all of it along it.
    assert!((out[4][1] - 0.01).abs() < 1e-4, "{:?}", out[4]);
}

#[test]
fn rooms_take_their_shares_of_the_sky_and_the_basement_and_dark_rooms_greyed_or_dimmed() {
    let Some(mut rig) = Rig::new() else { return };
    // A bluish sky: fill from above and below, ambient harmonics with only the constant term.
    let mut sh = [[0.0; 4]; 9];
    sh[0] = [0.4, 0.5, 0.7, 0.0];
    let mut block = FrameBlock {
        sky: [0.2, 0.3, 0.6, 1.0],
        ground: [0.1, 0.1, 0.1, 1.0],
        hemi: [0.0, 1.0, 0.0, 0.0],
        sh,
        sun_dir: [0.0, 1.0, 0.0, 0.0],
        sun_colour: [1.0, 0.9, 0.8, 0.0],
        eye: [0.0, 50.0, 0.0, 0.0],
        ..Default::default()
    };
    block.rooms.set_room_day(0.0);
    block.rooms.set_room_bounce([0.5, 0.4, 0.3]);
    block
        .rooms
        .set_dig([30.0, 30.0, 40.0, 40.0], true, -0.5, true);
    block.rooms.set_under_light([0.0, 0.25, 0.5]);
    let dark = DarkTiles {
        x0: 50.0,
        z0: 50.0,
        w: 2,
        d: 1,
        y0: 0.0,
        y1: 2.8,
        tiles: vec![dark::TILE, 0],
    };
    let mask = lot_mask();
    rig.mask
        .show(&rig.gpu, Some(&mask), Some(&dark), &mut block.rooms);
    let rows = room_rows(&HashMap::from([(4, (0.6, 0.2))]));
    let points = [
        [0.5, 1.0, 0.5],
        [14.5, 1.0, 21.5],
        [35.0, -2.0, 35.0],
        [50.5, 1.0, 50.5],
        [51.5, 1.0, 50.5],
    ];
    let input: Vec<[f32; 4]> = points.iter().map(|p| [p[0], p[1], p[2], 0.0]).collect();
    let out = rig.run(
        "light",
        &block,
        &rows,
        &input,
        points.len() as u32,
        points.len() * 4,
    );
    let v3 = |v: [f32; 4]| [v[0], v[1], v[2]];
    let lum = |c: [f32; 3]| 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
    let near = |a: [f32; 3], b: [f32; 3]| (0..3).all(|k| (a[k] - b[k]).abs() < 1e-5);
    let fill = [0.2, 0.3, 0.6];
    let ambient = [0.4, 0.5, 0.7].map(|c| c * (1.0 - 0.04));
    let sun = [1.0, 0.9, 0.8];
    let day = block.rooms.room_day_ambient;
    let at = |i: usize| {
        (
            v3(out[i * 4]),
            v3(out[i * 4 + 1]),
            v3(out[i * 4 + 2]),
            v3(out[i * 4 + 3]),
        )
    };
    // Out of doors: the sky's own.
    let (f, a, _, d) = at(0);
    assert!(
        near(f, fill) && near(a, ambient) && near(d, sun),
        "{f:?} {a:?} {d:?}"
    );
    // In room 4 (sky 0.2, bounce 0.6), by day: ambient × sky × day, fill × sky × day + bounce.
    let (f, a, _, d) = at(1);
    let want_f: [f32; 3] =
        std::array::from_fn(|k| fill[k] * 0.2 * day[k] + [0.5, 0.4, 0.3][k] * 0.6);
    let want_a: [f32; 3] = std::array::from_fn(|k| ambient[k] * 0.2 * day[k]);
    assert!(
        near(f, want_f) && near(a, want_a) && near(d, sun.map(|c| c * 0.2)),
        "{f:?} {a:?} {d:?}"
    );
    // The basement: no sun, the fill and the environment greyed and dimmed.
    let (f, a, r, d) = at(2);
    assert!(
        near(f, [lum(fill) * 0.25; 3]) && near(a, [lum(ambient) * 0.5; 3]) && near(d, [0.0; 3]),
        "{f:?} {a:?} {d:?}"
    );
    assert!(r.iter().all(|c| *c >= 0.0));
    // A windowless tile: dimmed, not greyed; the tile beside it is lit.
    let (f, a, _, d) = at(3);
    assert!(
        near(f, fill.map(|c| c * 0.25)) && near(a, ambient.map(|c| c * 0.5)) && near(d, [0.0; 3]),
        "{f:?} {a:?}"
    );
    let (f, _, _, d) = at(4);
    assert!(near(f, fill) && near(d, sun));
}

#[test]
fn the_frame_block_carries_the_rooms_part_where_the_wgsl_reads_it() {
    // (The struct's offsets are `units.rs`' test; this is the defaults the shaders rely on.)
    let b = RoomsBlock::default();
    assert_eq!(b.cut, [0.0, WALL_STUB, 0.0, 0.0]);
    assert_eq!(b.room_band[3], 0.0);
    assert_eq!(b.room_day_ambient[..3], [1.0; 3]);
}
