//! The town view's drawing (RUST-PLAN.md 6.5 row 17, R-18; today's `pc/townView.ts`): what the camera shows of the
//! town once it zooms out past `TOWN_FROM` (`town_blend > 0`), and nothing before.
//!
//! - **Buildings**: every far lot's house (the street's far LOD, `Street::town_houses`, the lots of the chunks not
//!   streamed in) as copies of five unit meshes and the spire (`unit_meshes`), drawn by H-08's `town_building`
//!   (`wgsl/town.wgsl`): a draw per mesh for the whole world. A copy's `extra` is its part (walls 0, a roof 1) and its
//!   look's place in this drawer's arena (three `vec4f`: today's three instance streams); the town's material row
//!   carries the lit windows' glow and the fade.
//! - **Movers**: the cars, taxis, bikes and residents the near drawing leaves out, as tiny shapes in their own colours
//!   (`object`, the plain finish tinted by the instance colour), larger the further out (`MOVER_GROW`).
//!
//! The drawer keeps its own buffers and data group (instances, an identity visible list, its two material rows, its
//! arena) and is drawn into the lot's main pass after the opaque things with the lot's frame and maps groups
//! (`Lot::town`). Nothing of it is culled: the copies are few (at most 6 batches for the world's buildings, as
//! today's 5 draws, and 3 for the movers). It casts nothing (the game's town view: `castShadows` off) and is kept out
//! of the depth pre-pass and the lamps (`withoutContact`, `excludeFromLights`).

use crate::device::Gpu;
use crate::gpu::instances::{InstanceRow, flags};
use crate::gpu::meshes::Vertex;
use crate::lot::{MaterialRow, Surface, mat};
use crate::pipelines::{self, Layouts, Pass, Set};
use client_scene::geometry::Geo;
use client_scene::street::town_buildings::{
    FINISH, ROOFS, RoofKind, TownBuilding, lit_at, unit_meshes,
};

/// How bright a lit window glows at night (times the street's window glow).
const GLOW: f64 = 1.4;
/// How much larger the movers are drawn at the full town view (1 + this × the blend).
pub const MOVER_GROW: f64 = 1.4;
/// The town view's buildings fade in over this much of its blend (a dither: nothing pops in past `TOWN_FROM`).
pub const TOWN_FADE: f64 = 0.03;

/// The meshes: the walls, the roofs in `ROOFS`' order, then the movers' (car, bike, person).
const WALLS: usize = 0;
const CAR: usize = 1 + ROOFS.len();
const MESHES: usize = CAR + 3;

/// What moves, as the town view draws it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MoverKind {
    Car,
    Taxi,
    Bike,
    Person,
}

/// One mover this frame: where it is (its ground height too), which way it faces (rad about +y, 0 along +z), its
/// colour (sRGB 0..1).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mover {
    pub kind: MoverKind,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub yaw: f64,
    pub colour: [f64; 3],
}

/// A mover's shape (m, as made; along +z, as the cars face: yaw 0 along +z): `townView.ts` `moverMesh`.
fn mover_mesh(kind: usize) -> Geo {
    let mut g = Geo::new();
    g.color("#FFFFFF", FINISH);
    match kind {
        0 => {
            // A body and a cabin.
            g.r#box(-0.85, 0.25, -2.1, 0.85, 1.0, 2.1, "ny", false);
            g.color("#C8CCD0", FINISH)
                .r#box(-0.75, 1.0, -1.1, 0.75, 1.5, 0.9, "ny", false);
        }
        1 => {
            g.color("#3A3A3A", FINISH)
                .r#box(-0.08, 0.25, -0.85, 0.08, 0.95, 0.85, "ny", false);
        }
        _ => {
            // A resident: legs, a body in their colour, a head.
            g.color("#5A5450", FINISH)
                .r#box(-0.17, 0.0, -0.12, 0.17, 0.85, 0.12, "ny", false);
            g.color("#FFFFFF", FINISH)
                .r#box(-0.24, 0.85, -0.15, 0.24, 1.45, 0.15, "ny", false);
            g.color("#E0B8A0", FINISH)
                .r#box(-0.12, 1.45, -0.12, 0.12, 1.75, 0.12, "ny", false);
        }
    }
    g
}

/// The copies' rows as `TownBuildings.upload` writes them: the walls (x along the rectangle, up to the eaves, z
/// across), then the roof over them, each with its look's arena index; the looks; and how many of each mesh, walls
/// first then `ROOFS`' order (the roofs' copies sorted by kind). `datum`: the world drawn that much lower.
pub fn building_rows(
    lots: &[TownBuilding],
    datum: f64,
) -> (Vec<InstanceRow>, Vec<[f32; 4]>, [u32; 1 + ROOFS.len()]) {
    let mut counts = [0u32; 1 + ROOFS.len()];
    counts[WALLS] = lots.len() as u32;
    let kind = |r: RoofKind| ROOFS.iter().position(|&k| k == r).unwrap_or(0);
    for b in lots {
        counts[1 + kind(b.roof)] += 1;
    }
    let row = |b: &TownBuilding, sy: f64, ty: f64| -> [[f32; 4]; 3] {
        [
            [(b.ux * b.w) as f32, 0.0, (-b.uz * b.d) as f32, b.cx as f32],
            [0.0, sy as f32, 0.0, (ty - datum) as f32],
            [(b.uz * b.w) as f32, 0.0, (b.ux * b.d) as f32, b.cz as f32],
        ]
    };
    let shown = |rows, look: usize, roof: bool| {
        let mut r = InstanceRow::new(rows, 0, flags::SHOWN | flags::NO_LAMPS);
        r.colour = u32::MAX;
        r.extra = ((look as u32 * 3) << 1) | u32::from(roof);
        r
    };
    let mut out = Vec::with_capacity(lots.len() * 2);
    let mut looks = Vec::with_capacity(lots.len() * 3);
    for (i, b) in lots.iter().enumerate() {
        out.push(shown(row(b, b.top - b.base, b.base), i, false));
        looks.push([
            b.wall[0] as f32,
            b.wall[1] as f32,
            b.wall[2] as f32,
            (b.floor - b.base) as f32,
        ]);
        looks.push([
            b.roof_color[0] as f32,
            b.roof_color[1] as f32,
            b.roof_color[2] as f32,
            b.style as f32,
        ]);
        looks.push([
            b.seed as f32,
            (b.top - b.floor) as f32,
            b.accent as f32,
            b.now.unwrap_or(b.lit) as f32,
        ]);
    }
    for r in ROOFS {
        for (i, b) in lots.iter().enumerate().filter(|(_, b)| b.roof == r) {
            out.push(shown(row(b, b.rise, b.top), i, true));
        }
    }
    (out, looks, counts)
}

/// The movers' rows: an instance per mover, cars and taxis first, then bikes, then residents (a turn about +y scaled
/// by `grow`), each tinted by its colour; and how many of each.
pub fn mover_rows(movers: &[Mover], grow: f64, datum: f64) -> (Vec<InstanceRow>, [u32; 3]) {
    let slot = |k: MoverKind| match k {
        MoverKind::Car | MoverKind::Taxi => 0,
        MoverKind::Bike => 1,
        MoverKind::Person => 2,
    };
    let mut counts = [0u32; 3];
    let mut out = Vec::with_capacity(movers.len());
    for (s, count) in counts.iter_mut().enumerate() {
        for m in movers.iter().filter(|m| slot(m.kind) == s) {
            *count += 1;
            let (cs, sn) = (m.yaw.cos() * grow, m.yaw.sin() * grow);
            // (`townView.ts`'s column-major m[0] cs, m[2] -sn, m[8] sn, m[10] cs, as rows.)
            let rows = [
                [cs as f32, 0.0, sn as f32, m.x as f32],
                [0.0, grow as f32, 0.0, (m.y - datum) as f32],
                [-sn as f32, 0.0, cs as f32, m.z as f32],
            ];
            let mut r = InstanceRow::new(rows, 0, flags::SHOWN | flags::NO_LAMPS);
            let q = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
            r.colour =
                q(m.colour[0]) | (q(m.colour[1]) << 8) | (q(m.colour[2]) << 16) | (255 << 24);
            out.push(r);
        }
    }
    (out, counts)
}

/// The windows' glow at night: the lamps' level (0..1) and the street's window glow colour (linear).
pub fn night_glow(level: f64, colour: [f64; 3]) -> [f32; 3] {
    let k = ((level - 0.3) / 0.45).clamp(0.0, 1.0) * GLOW;
    colour.map(|c| (c * k) as f32)
}

/// A storage buffer of at least `bytes`.
fn storage(gpu: &Gpu, label: &str, bytes: u64) -> wgpu::Buffer {
    gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: bytes.max(256).next_power_of_two(),
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

/// The town view on the GPU.
pub struct TownView {
    town: Option<wgpu::RenderPipeline>,
    object: Option<wgpu::RenderPipeline>,
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    /// Each mesh's indices.
    ranges: [std::ops::Range<u32>; MESHES],
    instances: wgpu::Buffer,
    visible: wgpu::Buffer,
    materials: wgpu::Buffer,
    arena: wgpu::Buffer,
    rooms: wgpu::Buffer,
    lamps: wgpu::Buffer,
    data: wgpu::BindGroup,
    layout: wgpu::BindGroupLayout,
    /// The buildings given (`set_lots`), whether they are written since, how many copies of each mesh are written.
    lots: Vec<TownBuilding>,
    due: bool,
    written: [u32; CAR],
    counts: [u32; MESHES],
    /// The buildings' copies (the movers' follow them in the instance buffer).
    building_rows: u32,
    /// The fade (0: not drawn) and the lit windows' glow, as last written into the town's material row.
    fade: f32,
    glow: [f32; 3],
    row_due: bool,
    /// The movers drawn this frame.
    pub movers: u32,
    /// Draws and triangles of the last frame (the bench's).
    pub draws: u32,
    pub triangles: u64,
}

impl TownView {
    /// The town view drawn with `set`'s `town_building` and `object` rows.
    pub fn new(gpu: &Gpu, layouts: &Layouts, set: &Set) -> TownView {
        let row = |name: &str| pipelines::find(name, Pass::Main).map(|r| set.render(r));
        let units = unit_meshes();
        let mut vertices: Vec<Vertex> = Vec::new();
        let mut indices: Vec<u32> = Vec::new();
        let geos: Vec<Geo> = std::iter::once(units.walls.clone())
            .chain(ROOFS.iter().map(|&r| units.roof(r).clone()))
            .chain((0..3).map(mover_mesh))
            .collect();
        let ranges = std::array::from_fn(|k| {
            // (The unit meshes in the town's row 0, the movers in the plain finish's row 1.)
            let v = crate::street::vertices(&geos[k], u16::from(k >= CAR), true, 1.0);
            let mut i = geos[k].idx().to_vec();
            crate::lot::wound(&v, &mut i);
            let base = vertices.len() as u32;
            let first = indices.len() as u32;
            indices.extend(i.iter().map(|x| x + base));
            vertices.extend(v);
            first..indices.len() as u32
        });
        use wgpu::util::DeviceExt;
        let init = |label, contents: &[u8], usage| {
            gpu.device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some(label),
                    contents,
                    usage,
                })
        };
        let vb = init(
            "town vertices",
            bytemuck::cast_slice(&vertices),
            wgpu::BufferUsages::VERTEX,
        );
        let ib = init(
            "town indices",
            bytemuck::cast_slice(&indices),
            wgpu::BufferUsages::INDEX,
        );
        let plain = Surface {
            flags: mat::PLAIN | mat::FINISH_IN_ALPHA,
            ..Surface::plain(1.0, 0.0)
        };
        let rows = [MaterialRow::of(&plain, 0, 0, 0); 2];
        let materials = init(
            "town materials",
            bytemuck::cast_slice(&rows),
            wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        );
        // (The rooms' and lamps' tables of a lot with none: the town is out of the lamps.)
        let rooms = storage(gpu, "town rooms", 160);
        let lamps = storage(gpu, "town lamps", 128);
        let instances = storage(gpu, "town copies", 64 * 1024);
        let visible = storage(gpu, "town visible", 4 * 1024);
        let arena = storage(gpu, "town looks", 16 * 1024);
        let layout = layouts.scene[1].clone();
        let data = Self::group(
            gpu,
            &layout,
            [&instances, &visible, &materials, &rooms, &lamps, &arena],
        );
        let mut t = TownView {
            town: row("town_building"),
            object: row("object"),
            vertices: vb,
            indices: ib,
            ranges,
            instances,
            visible,
            materials,
            arena,
            rooms,
            lamps,
            data,
            layout,
            lots: Vec::new(),
            due: false,
            written: [0; CAR],
            counts: [0; MESHES],
            building_rows: 0,
            fade: 0.0,
            glow: [0.0; 3],
            row_due: true,
            movers: 0,
            draws: 0,
            triangles: 0,
        };
        t.write_visible(gpu);
        t
    }

    fn group(gpu: &Gpu, layout: &wgpu::BindGroupLayout, b: [&wgpu::Buffer; 6]) -> wgpu::BindGroup {
        let entries: Vec<_> = b
            .iter()
            .enumerate()
            .map(|(i, b)| wgpu::BindGroupEntry {
                binding: i as u32,
                resource: b.as_entire_binding(),
            })
            .collect();
        gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("town data"),
            layout,
            entries: &entries,
        })
    }

    /// The identity visible list, as long as the copies' buffer holds.
    fn write_visible(&mut self, gpu: &Gpu) {
        let list: Vec<u32> = (0..(self.visible.size() / 4) as u32).collect();
        gpu.queue
            .write_buffer(&self.visible, 0, bytemuck::cast_slice(&list));
    }

    /// The buffers grown to hold `copies` and `looks` (their group made again).
    fn fit(&mut self, gpu: &Gpu, copies: u32, looks: usize) {
        let need_i = u64::from(copies) * 64;
        let need_a = (looks * 16) as u64;
        let mut grown = false;
        if self.instances.size() < need_i {
            self.instances = storage(gpu, "town copies", need_i);
            self.visible = storage(gpu, "town visible", self.instances.size() / 16);
            self.write_visible(gpu);
            grown = true;
        }
        if self.arena.size() < need_a {
            self.arena = storage(gpu, "town looks", need_a);
            grown = true;
        }
        if grown {
            self.data = Self::group(
                gpu,
                &self.layout,
                [
                    &self.instances,
                    &self.visible,
                    &self.materials,
                    &self.rooms,
                    &self.lamps,
                    &self.arena,
                ],
            );
        }
    }

    /// The far lots' houses (as the chunks streamed in change): written when next shown.
    pub fn set_lots(&mut self, lots: Vec<TownBuilding>) {
        self.lots = lots;
        self.due = true;
    }

    /// The buildings to change in place (who is up in a far lot's house: `lot_up`): written again.
    pub fn lots_mut(&mut self) -> &mut [TownBuilding] {
        self.due = true;
        &mut self.lots
    }

    /// How many buildings (walls' copies) there are.
    pub fn count(&self) -> usize {
        self.lots.len()
    }

    /// The hour's lights: the share of lit windows at `minute` on `weekday` of each lot with hours or a home's
    /// (`TownBuildings.setTime`); written again only when a share changed.
    pub fn set_time(&mut self, minute: f64, weekday: f64) {
        for b in &mut self.lots {
            if b.hours.is_none() && !b.home {
                continue;
            }
            let now = lit_at(b, minute, weekday, None);
            if b.now != Some(now) {
                b.now = Some(now);
                self.due = true;
            }
        }
    }

    /// The fade (0..1; 0: the buildings not drawn) and the windows' glow at night (linear, `night_glow`).
    pub fn set_fade(&mut self, fade: f64, glow: [f32; 3]) {
        let fade = fade as f32;
        if fade != self.fade || glow != self.glow {
            (self.fade, self.glow) = (fade, glow);
            self.row_due = true;
        }
    }

    /// Writes what changed: the buildings (when shown and given since), the movers (`movers`, drawn `grow` times as
    /// large; none: hidden) and the material row; `datum`: the world drawn that much lower (the street's pad).
    pub fn frame(&mut self, gpu: &Gpu, movers: &[Mover], grow: f64, datum: f64) {
        if self.row_due {
            self.row_due = false;
            let mut row = MaterialRow::of(&Surface::plain(1.0, 0.0), 0, 0, 0);
            row.layers[3] = mat::PLAIN | mat::FINISH_IN_ALPHA;
            row.emissive = [self.glow[0], self.glow[1], self.glow[2], self.fade];
            gpu.queue
                .write_buffer(&self.materials, 0, bytemuck::bytes_of(&row));
        }
        let shown = self.fade > 0.0 && !self.lots.is_empty();
        if shown && self.due {
            self.due = false;
            let (rows, looks, counts) = building_rows(&self.lots, datum);
            // (Room for the movers after them.)
            self.fit(gpu, rows.len() as u32 + 1024, looks.len());
            gpu.queue
                .write_buffer(&self.instances, 0, bytemuck::cast_slice(&rows));
            gpu.queue
                .write_buffer(&self.arena, 0, bytemuck::cast_slice(&looks));
            self.written = counts;
            self.building_rows = rows.len() as u32;
        }
        if shown {
            self.counts[..CAR].copy_from_slice(&self.written);
        } else {
            self.counts[..CAR].fill(0);
        }
        let (rows, counts) = mover_rows(movers, grow, datum);
        self.counts[CAR..].copy_from_slice(&counts);
        self.movers = rows.len() as u32;
        if !rows.is_empty() {
            self.fit(gpu, self.building_rows + self.movers, 0);
            gpu.queue.write_buffer(
                &self.instances,
                u64::from(self.building_rows) * 64,
                bytemuck::cast_slice(&rows),
            );
        }
    }

    /// Draws the buildings and the movers into `pass` (the main pass) with the lot's frame and maps groups; the
    /// draws made.
    pub fn draw(
        &mut self,
        pass: &mut wgpu::RenderPass,
        frame: &wgpu::BindGroup,
        maps: &wgpu::BindGroup,
    ) -> u32 {
        let (mut draws, mut tris) = (0, 0u64);
        let mut first = 0u32;
        let mut bound = false;
        for k in 0..MESHES {
            if k == CAR {
                first = self.building_rows;
            }
            let n = self.counts[k];
            let pipe = if k < CAR { &self.town } else { &self.object };
            let Some(pipe) = pipe.as_ref().filter(|_| n > 0) else {
                first += n;
                continue;
            };
            if !bound {
                bound = true;
                pass.set_bind_group(0, frame, &[]);
                pass.set_bind_group(1, &self.data, &[]);
                pass.set_bind_group(2, maps, &[]);
                pass.set_vertex_buffer(0, self.vertices.slice(..));
                pass.set_index_buffer(self.indices.slice(..), wgpu::IndexFormat::Uint32);
            }
            pass.set_pipeline(pipe);
            pass.draw_indexed(self.ranges[k].clone(), 0, first..first + n);
            draws += 1;
            tris += u64::from(self.ranges[k].len() as u32 / 3) * u64::from(n);
            first += n;
        }
        (self.draws, self.triangles) = (draws, tris);
        draws
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use client_scene::street::town_buildings::TownStyle;

    fn building(roof: RoofKind, cx: f64) -> TownBuilding {
        TownBuilding {
            roof,
            cx,
            cz: 5.0,
            ux: 0.0,
            uz: 1.0,
            w: 10.0,
            d: 6.0,
            base: 1.0,
            top: 6.0,
            rise: 2.0,
            wall: [0.9, 0.8, 0.7],
            roof_color: [0.6, 0.2, 0.1],
            paint: None,
            church: false,
            floor: 1.5,
            style: TownStyle::HOUSE,
            lit: 0.5,
            now: None,
            home: false,
            hours: None,
            flats: false,
            seed: 0.25,
            accent: 0.75,
            chunk: None,
        }
    }

    #[test]
    fn the_copies_are_todays_streams_walls_then_roofs_by_kind() {
        let lots = [
            building(RoofKind::Hip, 0.0),
            building(RoofKind::Gable, 20.0),
            building(RoofKind::Hip, 40.0),
        ];
        let (rows, looks, counts) = building_rows(&lots, 0.5);
        assert_eq!(counts, [3, 1, 2, 0, 0, 0]);
        assert_eq!(rows.len(), 6);
        // Walls: x along the rectangle (here along z: (0, 0, 1) × w), up to the eaves, z across; lowered by the datum.
        let w = &rows[0].rows;
        assert_eq!([w[0][0], w[1][0], w[2][0]], [0.0, 0.0, 10.0]);
        assert_eq!([w[0][2], w[1][2], w[2][2]], [-6.0, 0.0, 0.0]);
        assert_eq!(w[1][1], 5.0);
        assert_eq!(w[1][3], 0.5);
        assert_eq!(rows[0].extra, 0);
        assert_eq!(rows[1].extra, 3 << 1);
        // The gable's roof first, then the two hips', each over its walls with its own look.
        assert_eq!(rows[3].extra, (3 << 1) | 1);
        assert_eq!(rows[4].extra, 1);
        assert_eq!(rows[5].extra, (6 << 1) | 1);
        assert_eq!(rows[4].rows[1][1], 2.0);
        assert_eq!(rows[4].rows[1][3], 5.5);
        // The looks: (wall, plinth), (roof, style), (seed, floor to eaves, accent, lit).
        assert_eq!(looks.len(), 9);
        assert_eq!(looks[0], [0.9, 0.8, 0.7, 0.5]);
        assert_eq!(looks[1], [0.6, 0.2, 0.1, TownStyle::HOUSE as f32]);
        assert_eq!(looks[2], [0.25, 4.5, 0.75, 0.5]);
    }

    #[test]
    fn movers_are_turned_scaled_and_tinted_by_kind() {
        let m = |kind, yaw| Mover {
            kind,
            x: 3.0,
            y: 1.0,
            z: 4.0,
            yaw,
            colour: [1.0, 0.5, 0.0],
        };
        let list = [
            m(MoverKind::Person, 0.0),
            m(MoverKind::Taxi, std::f64::consts::FRAC_PI_2),
            m(MoverKind::Bike, 0.0),
            m(MoverKind::Car, 0.0),
        ];
        let (rows, counts) = mover_rows(&list, 2.0, 0.0);
        assert_eq!(counts, [2, 1, 1]);
        // A quarter turn: the car's +z (its nose) along +x, twice as large (PlayCanvas's turn about +y).
        let p = rows[0].direction([0.0, 0.0, 1.0]);
        assert!((p[0] - 2.0).abs() < 1e-6 && p[2].abs() < 1e-6, "{p:?}");
        assert_eq!(rows[0].rows[1][3], 1.0);
        assert_eq!(rows[0].colour, 255 | (128 << 8) | (255 << 24));
    }

    #[test]
    fn the_windows_glow_only_as_the_lamps_come_up() {
        assert_eq!(night_glow(0.3, [1.0, 1.0, 1.0]), [0.0; 3]);
        assert_eq!(night_glow(1.0, [1.0, 0.5, 0.25]), [1.4, 0.7, 0.35]);
    }
}
