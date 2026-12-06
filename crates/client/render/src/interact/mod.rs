//! Interaction (RUST-PLAN.md 6.4 rows 2.4 and 2.5, 6.9 rows 1 to 8; R-11): picking, the thing in hand, the resize
//! handles and the hover tile, the selection marker, the build effects, Build mode's previews and overlays, the wall
//! hole, the land cursor.
//!
//! `Interact` holds what the game set (today's setters on the renderer: `setPlacementGhost`, `setHandles`,
//! `setHoverTile`, `setEdgePreview`, `setPaintPreview`, `setFloorPreview`, `setGaragePreview`, `setPorchPreview`,
//! `setRoomOverlay`, `setBuildGrid`, `setLandBrush`, `buildEffect`, the selected resident) and writes the overlays'
//! three lists each frame something of it changed or moves (`meshes`). `Overlay` draws them into the lot's main pass
//! (`Lot::draw_with`) after its blended things: `marker` (opaque), `veil` (in the world, depth tested), `over` (over
//! everything). What is drawn for real (the wall tools' walls, the coverings laid, the thing in hand where it fits)
//! is added to the lot (`Lot::add`, the caller's: it holds the house's planner and the materials); the thing picked
//! up is hidden by the instances' bit (`Lot::set_hidden`), pops move the instances (`Lot::set_matrix`).

pub mod fx;
pub mod ghost;
pub mod handles;
pub mod lot_lit;
pub mod marker;
pub mod mesh;
pub mod pick;
pub mod previews;
pub mod town_ghosts;

use crate::device::{Gpu, wgpu};
use crate::lot::Part;
use crate::pipelines::{self, Layouts, Pass, Set};
use client_base::render_types::{
    EdgePreview, GaragePreview, LandCursor, PaintPreviewFace, PlacementGhost, PorchPreview,
    ResizeHandle, RoomOverlayTile, ViewRect,
};
use client_scene::environment::Lighting;
use mesh::Mesh;

/// What Build and Buy mode show, as the game set it.
#[derive(Default)]
pub struct Interact {
    pub picker: pick::Picker,
    pub ghost: ghost::Ghost,
    /// The model in hand's template (the red copy is made of it).
    pub ghost_parts: Vec<Part>,
    pub handles: Vec<ResizeHandle>,
    pub hot: Option<String>,
    pub hover: Option<[f64; 2]>,
    pub grid: Option<ViewRect>,
    /// The wall tools' edges, whether they can go, and whether they are built for real (in the lot).
    pub edges: Vec<EdgePreview>,
    pub edges_valid: bool,
    pub edges_built: bool,
    /// The Paint and Floor tools' stand-in films (and their colour: the covering's, white for the automatic look).
    pub paint: Option<(Vec<PaintPreviewFace>, String)>,
    pub floor: Option<(Vec<[f64; 2]>, String)>,
    pub garage: Option<GaragePreview>,
    pub porch: Option<PorchPreview>,
    pub rooms: Vec<RoomOverlayTile>,
    pub cursor: Option<LandCursor>,
    /// The selected resident's head top and mood slot, and the star's template.
    pub marker: Option<([f64; 3], usize)>,
    pub star: Vec<Part>,
    pub fx: fx::Effects,
    pub reduced_motion: bool,
    /// The storey in view's first lot row (the lists are in lot rows; the world draws its rows over the ground's),
    /// and its floor's height (`storeyLayer`: the previews, the grid, the hover tile and the thing in hand ride on it).
    pub shift: f64,
    pub lift: f64,
    /// Something changed since the last `meshes`.
    pub changed: bool,
}

/// The camera's axes (right, up, forward) in game space, as `lot::look_at` makes them.
pub fn axes(eye: [f32; 3], target: [f32; 3]) -> marker::Axes {
    let f = [0, 1, 2].map(|k| f64::from(target[k] - eye[k]));
    let unit = |a: [f64; 3]| {
        let l = (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt().max(1e-9);
        a.map(|x| x / l)
    };
    let cross = |a: [f64; 3], b: [f64; 3]| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let f = unit(f);
    let up = if f[1].abs() > 0.999 {
        [0.0, 0.0, 1.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    let r = unit(cross(up, f));
    [r, cross(f, r), f]
}

impl Interact {
    /// Whether frames must keep coming (today's `placing.animating`): a thing in hand, an effect playing, the marker.
    pub fn animating(&self) -> bool {
        self.ghost.shown || self.fx.playing() || self.marker.is_some()
    }

    /// The thing in hand (`setPlacementGhost`); true when it is a new model (the caller fetches its template into
    /// `ghost_parts` and adds it to the lot).
    pub fn set_ghost(&mut self, g: Option<&PlacementGhost>) -> bool {
        self.ghost.reduced_motion = self.reduced_motion;
        self.ghost.storey = [self.lift, self.shift];
        self.changed = true;
        self.ghost.set(g)
    }

    /// One frame on (`dt_ms`): the thing in hand and the effects move.
    pub fn frame(&mut self, dt_ms: f64) {
        self.ghost.frame(dt_ms);
        self.fx.core.reduced_motion = self.reduced_motion;
        self.fx.frame(dt_ms);
    }

    /// The overlays' lists this frame from `eye` towards `target`, lit by `l` (the red copy), at `now_ms` (the
    /// shown clock: the marker's bob). `height`: the ground's (the land cursor).
    pub fn meshes(
        &mut self,
        eye: [f32; 3],
        target: [f32; 3],
        l: &Lighting,
        now_ms: f64,
        height: &dyn Fn(f64, f64) -> f64,
    ) -> [Mesh; 3] {
        self.changed = false;
        let (mut solid, mut veil, mut over) = (Mesh::default(), Mesh::default(), Mesh::default());
        let ax = axes(eye, target);
        let e = eye.map(f64::from);
        let shift = self.shift;
        self.fx.write(&mut veil, &ax);
        // (The storey layer's own from here to the land cursor, but the garage's and the porch's films, which stand
        // on the ground: lifted to the storey in view.)
        let lift = |veil: &mut Mesh, from: usize| {
            for v in &mut veil.vertices[from..] {
                v.position[1] += self.lift as f32;
            }
            veil.vertices.len()
        };
        let layer = veil.vertices.len();
        previews::edge_films(
            &mut veil,
            &self.edges,
            self.edges_valid,
            self.edges_built,
            shift,
        );
        if let Some((faces, c)) = &self.paint {
            previews::paint_films(&mut veil, faces, c, shift);
        }
        lift(&mut veil, layer);
        if let Some(g) = &self.garage {
            previews::garage_films(&mut veil, g);
        }
        if let Some(p) = &self.porch {
            previews::porch_films(&mut veil, p);
        }
        let layer = veil.vertices.len();
        // (The room overlay under the Floor tool's film, the grid over both.)
        previews::room_overlay(&mut veil, &self.rooms, shift);
        if let Some((tiles, c)) = &self.floor {
            previews::floor_films(&mut veil, tiles, c, shift);
        }
        if let Some(r) = &self.grid {
            previews::grid(&mut veil, r, shift);
        }
        if let Some(t) = self.hover {
            previews::hover_tile(&mut veil, t, shift);
        }
        lift(&mut veil, layer);
        if let Some(c) = &self.cursor {
            handles::land_cursor(&mut veil, c, height);
        }
        if let Some((head, slot)) = self.marker {
            marker::marker(
                &mut solid,
                &mut veil,
                &self.star,
                head,
                slot,
                e,
                &ax,
                now_ms,
                self.reduced_motion,
            );
        }
        self.ghost.red_copy(&mut over, &self.ghost_parts, l);
        self.ghost.arrow(&mut over);
        let at: Vec<[f64; 3]> = self
            .handles
            .iter()
            .map(|h| [h.x, h.y + self.lift, h.z - shift])
            .collect();
        handles::arrows(&mut over, &self.handles, &at, self.hot.as_deref(), e);
        [solid, veil, over]
    }
}

/// The overlays on the GPU: one vertex and one index buffer (grown as needed), the three pipelines, the frame
/// block's group.
pub struct Overlay {
    pipes: [wgpu::RenderPipeline; 3],
    group: wgpu::BindGroup,
    vertices: Option<wgpu::Buffer>,
    indices: Option<wgpu::Buffer>,
    /// Each list's indices: first and count.
    ranges: [(u32, u32); 3],
    /// A `veil` list of its own, written only when it changes (`upload_still`): New game's stage's lots lit that are
    /// not fading (U-07R), so a fade writes only its few lots each frame. Its vertices, indices and count.
    still: Option<(wgpu::Buffer, wgpu::Buffer, u32)>,
}

impl Overlay {
    /// The overlays drawn with `set`'s pipelines (`wgsl/unlit.wgsl`) over the frame block `frame`
    /// (`Lot::frame_buffer`); None without the rows.
    pub fn new(gpu: &Gpu, layouts: &Layouts, set: &Set, frame: &wgpu::Buffer) -> Option<Overlay> {
        let pipe = |name: &str| pipelines::find(name, Pass::Main).map(|r| set.render(r));
        let pipes = [pipe("marker")?, pipe("veil")?, pipe("over")?];
        let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("overlay frame"),
            layout: &layouts.lines,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: frame.as_entire_binding(),
            }],
        });
        Some(Overlay {
            pipes,
            group,
            vertices: None,
            indices: None,
            ranges: [(0, 0); 3],
            still: None,
        })
    }

    /// The lists drawn from now on.
    pub fn upload(&mut self, gpu: &Gpu, lists: &[Mesh; 3]) {
        let (mut vertices, mut indices) = (Vec::new(), Vec::new());
        for (k, m) in lists.iter().enumerate() {
            let base = vertices.len() as u32;
            self.ranges[k] = (indices.len() as u32, m.indices.len() as u32);
            vertices.extend_from_slice(&m.vertices);
            indices.extend(m.indices.iter().map(|i| i + base));
        }
        let fit = |b: &mut Option<wgpu::Buffer>, bytes: &[u8], usage, label| {
            if bytes.is_empty() {
                return;
            }
            if b.as_ref().is_none_or(|b| b.size() < bytes.len() as u64) {
                *b = Some(gpu.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some(label),
                    size: (bytes.len() as u64).next_power_of_two().max(4096),
                    usage: usage | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                }));
            }
            gpu.queue.write_buffer(b.as_ref().expect("made"), 0, bytes);
        };
        fit(
            &mut self.vertices,
            bytemuck::cast_slice(&vertices),
            wgpu::BufferUsages::VERTEX,
            "overlay vertices",
        );
        fit(
            &mut self.indices,
            bytemuck::cast_slice(&indices),
            wgpu::BufferUsages::INDEX,
            "overlay indices",
        );
    }

    /// The `veil` list of its own drawn from now on (None or empty: none).
    pub fn upload_still(&mut self, gpu: &Gpu, mesh: Option<&Mesh>) {
        use wgpu::util::DeviceExt;
        self.still = mesh.filter(|m| !m.is_empty()).map(|m| {
            let buffer = |bytes: &[u8], usage, label| {
                gpu.device
                    .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some(label),
                        contents: bytes,
                        usage,
                    })
            };
            (
                buffer(
                    bytemuck::cast_slice(&m.vertices),
                    wgpu::BufferUsages::VERTEX,
                    "overlay still vertices",
                ),
                buffer(
                    bytemuck::cast_slice(&m.indices),
                    wgpu::BufferUsages::INDEX,
                    "overlay still indices",
                ),
                m.indices.len() as u32,
            )
        });
    }

    /// Draws the lists into `pass` (the lot's main pass), the still list last; how many draws.
    pub fn draw(&self, pass: &mut wgpu::RenderPass) -> u32 {
        let mut draws = 0;
        let main = self.vertices.is_some()
            && self.indices.is_some()
            && self.ranges.iter().any(|r| r.1 > 0);
        if !main && self.still.is_none() {
            return 0;
        }
        pass.set_bind_group(0, &self.group, &[]);
        if let (Some(v), Some(i), true) = (&self.vertices, &self.indices, main) {
            pass.set_vertex_buffer(0, v.slice(..));
            pass.set_index_buffer(i.slice(..), wgpu::IndexFormat::Uint32);
            for (pipe, &(first, count)) in self.pipes.iter().zip(&self.ranges) {
                if count == 0 {
                    continue;
                }
                pass.set_pipeline(pipe);
                pass.draw_indexed(first..first + count, 0, 0..1);
                draws += 1;
            }
        }
        if let Some((v, i, n)) = &self.still {
            pass.set_vertex_buffer(0, v.slice(..));
            pass.set_index_buffer(i.slice(..), wgpu::IndexFormat::Uint32);
            pass.set_pipeline(&self.pipes[1]);
            pass.draw_indexed(0..*n, 0, 0..1);
            draws += 1;
        }
        draws
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::Diag;
    use crate::gpu::instances::flags;
    use crate::gpu::measure::tests::{ball, renderer};
    use crate::lot::{Camera, Kind, Light, Lot, Scene, Surface};
    use crate::pipelines::{How, Key};
    use client_base::render_types::{EdgeAxis, EdgePreviewKind, Shading, WallMode};
    use client_scene::environment::lighting_at;
    use client_scene::look::LOOK;

    /// The overlays drawn into a lot's main pass on this machine's GPU and read back: the hover tile tints the lawn
    /// blue, the handle is drawn over the ball in front of it, a part added in play draws and goes, nothing is made
    /// in play. The picture: target/tmp/interact.png.
    #[test]
    fn the_overlays_draw_into_the_lots_pass() {
        let (w, h) = (320, 180);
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
        scene.place(lawn, &handles::IDENTITY, flags::SHOWN);
        let sun = crate::lot::test_sun(&mut renderer, [0.0; 3], 10.0);
        let gpu = &renderer.gpu;
        let mut lot =
            Lot::new(gpu, &layouts, &set, &scene, &[], [0.0; 3], 10.0, sun).expect("made");
        let mut overlay = Overlay::new(gpu, &layouts, &set, lot.frame_buffer()).expect("the rows");
        let camera = Camera {
            eye: [0.0, 8.0, -8.0],
            target: [0.0; 3],
            fov: 0.8,
            near: 0.3,
            far: 400.0,
        };
        let light = Light {
            minute: 12.0 * 60.0,
            shading: Shading::Soft,
            diag: Diag::default(),
            fog: None,
            walls: WallMode::Cutaway,
            page: false,
        };
        let mut lit = Lighting::default();
        lighting_at(light.minute, &LOOK, &mut lit);
        let mut i = Interact {
            hover: Some([-2.0, -1.0]),
            grid: Some(ViewRect {
                x: -4.0,
                z: -4.0,
                w: 8.0,
                d: 8.0,
            }),
            handles: vec![ResizeHandle {
                id: "e".into(),
                x: 2.0,
                y: 0.5,
                z: 0.0,
                dir: [1.0, 0.0, 0.0],
                wall: None,
            }],
            edges: vec![EdgePreview {
                axis: EdgeAxis::H,
                x: 0.0,
                z: 2.0,
                kind: EdgePreviewKind::Open,
                form: None,
                style: None,
                cover: None,
                sill: None,
                head: None,
            }],
            ..Default::default()
        };
        let (v, ix) = ball(12, 0.5, [255; 4]);
        let ball = [Part {
            kind: Kind::Opaque,
            vertices: v,
            indices: ix,
            cuts: Vec::new(),
        }];
        let mut m = [0.0f32; 16];
        (m[0], m[5], m[10], m[15], m[12], m[13], m[14]) = (1.0, 1.0, 1.0, 1.0, 2.0, 0.5, -1.5);
        let added = lot.add(gpu, &ball, &m, flags::SHOWN).expect("room");
        let shoot = |renderer: &mut crate::frame::Renderer,
                     lot: &mut Lot,
                     overlay: &mut Overlay,
                     now: f64,
                     lists: &[Mesh; 3]| {
            overlay.upload(&renderer.gpu, lists);
            renderer.gate.scene_changed();
            lot.touch();
            renderer.frame(now, 0.0, |frame| {
                lot.draw_with(frame, &camera, &light, (w, h), |pass| overlay.draw(pass))
            });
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
            let bgra = matches!(
                gpu.format,
                wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb
            );
            let px: Vec<u8> = read
                .slice(..)
                .get_mapped_range()
                .unwrap()
                .chunks(4)
                .flat_map(|c| {
                    if bgra {
                        [c[2], c[1], c[0], 255]
                    } else {
                        [c[0], c[1], c[2], 255]
                    }
                })
                .collect();
            px
        };
        let lists = i.meshes(camera.eye, camera.target, &lit, 0.0, &|_, _| 0.0);
        let px = shoot(&mut renderer, &mut lot, &mut overlay, 16.0, &lists);
        // Overlays: veil and over; the lot's lawn and the ball; the sky.
        assert_eq!(lot.draws.0, 2 + 2 + 1);
        let none = shoot(
            &mut renderer,
            &mut lot,
            &mut overlay,
            33.0,
            &Default::default(),
        );
        {
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../target/tmp");
            std::fs::create_dir_all(&path).unwrap();
            let file = std::fs::File::create(path.join("interact.png")).unwrap();
            let mut png = png::Encoder::new(std::io::BufWriter::new(file), w, h);
            png.set_color(png::ColorType::Rgba);
            png.write_header().unwrap().write_image_data(&px).unwrap();
        }
        let vp = crate::lot::mul(
            &crate::lot::perspective(camera.fov, w as f32 / h as f32, camera.near, camera.far),
            &crate::lot::look_at(camera.eye, camera.target),
        );
        let at = |px: &[u8], p: [f32; 3]| {
            let c: Vec<f32> = (0..4)
                .map(|r| vp[0][r] * p[0] + vp[1][r] * p[1] + vp[2][r] * p[2] + vp[3][r])
                .collect();
            let (x, y) = (
                ((c[0] / c[3]) * 0.5 + 0.5) * w as f32,
                (0.5 - (c[1] / c[3]) * 0.5) * h as f32,
            );
            let o = ((y as u32 * w + x as u32) * 4) as usize;
            [px[o], px[o + 1], px[o + 2]].map(i32::from)
        };
        // The hover tile: bluer than the lawn without it.
        let (tile, lawn) = (at(&px, [-1.5, 0.0, -0.5]), at(&none, [-1.5, 0.0, -0.5]));
        assert!(tile[2] > lawn[2] + 20, "hover {tile:?} lawn {lawn:?}");
        // The handle's middle over the added ball (in front of it on screen, drawn over): the handle's blue.
        let handle = at(&px, [2.0, 0.5, 0.0]);
        assert!(handle[2] > handle[0] + 60, "handle {handle:?}");
        lot.remove(added);
        let _ = shoot(
            &mut renderer,
            &mut lot,
            &mut overlay,
            50.0,
            &Default::default(),
        );
        // (The lot without the added ball, and the sky.)
        assert_eq!(lot.draws.0, 2);
        assert_eq!(pipelines::made_in_play(), 0);
    }
}
