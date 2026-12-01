//! The house's state the shaders read (RUST-PLAN.md 3, H-03; `wgsl/{cutaway,under,rooms}.wgsl`): the frame block's
//! `Rooms` part (`RoomsBlock`: the wall mode's cut, Build mode's wall hole, the dig, the underground and windowless
//! shares, the room mask's place, the rooms' shares of the sky's light by day), the room mask (`RoomMask`, one
//! `rg16uint` texture: the rooms' rows, then the windowless rooms'), and the per-room light rows (`RoomRow`, the
//! scene layout's `rooms` storage). Today's `materials.ts` `WallCutState`, `DigState`, `RoomLightState`, the cutaway's
//! look bits (`PlayCanvasRenderer.updateCutaway`) and the room mask's ids (`lamps.ts` `markRooms`).

use crate::device::{Gpu, wgpu};
use bytemuck::{Pod, Zeroable};
use client_base::lens::WALL_HEIGHT;
use client_base::protocol_build::{DiagonalAxis, DiagonalWall};
use client_base::render_types::WallMode;
use client_scene::environment::{Lighting, RGB, lighting_at};
use client_scene::look::LOOK;
use client_scene::math::{linear_hex, to_linear};
use client_scene::room_light::{ROOM, room_day};
use std::collections::HashMap;

/// The cut walls' stub height (m; `shared/house.ts` `WALL_STUB`).
pub const WALL_STUB: f32 = 0.35;
/// The instance flags of the dig (bits 8 and up are the shading packages'; `cutaway.wgsl`).
pub mod flags {
    /// A landscape draw dug away over the basement (above the dig's height).
    pub const DIG: u32 = 1 << 8;
    /// Dug away at any height (the water's sheet).
    pub const DIG_WHOLE: u32 = 1 << 9;
}
/// A split tile's half 1 in `RoomMask::halves`, and split by a 'dn' wall (`materials.ts` `ROOM_SPLIT`).
pub const ROOM_SPLIT: u16 = 0x8000;
pub const ROOM_SPLIT_DN: u16 = 0x4000;
/// The mask's side in tiles (a storey of a lot is at most 256 tiles each way) and its rooms' rows (four storeys).
pub const MASK_SIZE: u32 = 256;
pub const DARK_ROW: u32 = MASK_SIZE * 4;
/// Rooms with a light row of their own (`roomLights.ts` `ROOM_LIGHT_ROOMS`).
pub const ROOM_LIGHTS: usize = 256;
/// A windowless tile's bits (`materials.ts` `WINDOWLESS_BITS`).
pub mod dark {
    pub const TILE: u8 = 1;
    pub const HALF0: u8 = 2;
    pub const HALF1: u8 = 4;
    pub const DN: u8 = 8;
}

/// `wgsl/frame.wgsl`'s `Rooms` (its comments say what each field is).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub struct RoomsBlock {
    pub cut: [f32; 4],
    pub hole: [f32; 4],
    pub hole_span: [f32; 4],
    pub dig: [f32; 4],
    pub dig_span: [f32; 4],
    pub under: [f32; 4],
    pub dark_band: [f32; 4],
    pub dark_area: [f32; 4],
    pub room_area: [f32; 4],
    pub room_band: [f32; 4],
    pub room_bounce: [f32; 4],
    pub room_day_ambient: [f32; 4],
    pub room_day_fill: [f32; 4],
}

impl Default for RoomsBlock {
    /// Walls up, no hole, nothing dug or dark, no mask, the garden's light in every room (`materials.ts`'s defaults).
    fn default() -> Self {
        RoomsBlock {
            cut: [0.0, WALL_STUB, 0.0, 0.0],
            dig_span: [0.0, -0.5, 0.0, 0.0],
            under: [0.0, 0.1, 0.1, 0.0],
            room_band: [0.0, 0.0, WALL_HEIGHT as f32, 0.0],
            room_day_ambient: [1.0, 1.0, 1.0, 0.0],
            room_day_fill: [1.0, 1.0, 1.0, 0.0],
            ..Zeroable::zeroed()
        }
    }
}

/// The look bits of a camera looking along `(dx, dz)` (unit, game space): 1 +x, 2 -x, 4 +z, 8 -z past 0.3 of it
/// (`PlayCanvasRenderer.updateCutaway`).
pub fn look_bits(dx: f32, dz: f32) -> u32 {
    let mut bits = 0;
    if dx > 0.3 {
        bits |= 1;
    }
    if dx < -0.3 {
        bits |= 2;
    }
    if dz > 0.3 {
        bits |= 4;
    }
    if dz < -0.3 {
        bits |= 8;
    }
    bits
}

/// The look bits of the wall mode in view for a camera from `eye` to `target`: the walls that drop, cut away (0 with
/// walls up or down). The things on those walls go with them (`LotObjects::cut_wall_items`).
pub fn cut_bits(mode: WallMode, eye: [f32; 3], target: [f32; 3]) -> u32 {
    let (dx, dz) = (target[0] - eye[0], target[2] - eye[2]);
    let len = (dx * dx + dz * dz).sqrt();
    if mode == WallMode::Cutaway && len > 0.0 {
        look_bits(dx / len, dz / len)
    } else {
        0
    }
}

impl RoomsBlock {
    /// The wall mode in view, for a camera from `eye` to `target`: up (nothing cut), cut away (the walls the camera
    /// looks across, by the look bits), down (every wall at the stub).
    pub fn set_walls(&mut self, mode: WallMode, eye: [f32; 3], target: [f32; 3]) {
        let bits = cut_bits(mode, eye, target);
        self.cut = [
            f32::from(mode == WallMode::Down),
            WALL_STUB,
            bits as f32,
            0.0,
        ];
    }

    /// Build mode's preview standing in for the wall within `width` m of the segment `(x0, z0, x1, z1)`, between
    /// heights `y0` and `y1`; None: no hole.
    pub fn set_hole(&mut self, hole: Option<([f32; 4], f32, f32, f32)>) {
        let (seg, w, y0, y1) = hole.unwrap_or(([0.0; 4], 0.0, 0.0, 0.0));
        self.hole = seg;
        self.hole_span = [w, y0, y1, 0.0];
    }

    /// The ground dug away over `rect` (x0, z0, x1, z1) above `below` m while `on`; `under`: the basement is in view
    /// (inside `rect` is underground, at the shares of `set_under_light`).
    pub fn set_dig(&mut self, rect: [f32; 4], on: bool, below: f32, under: bool) {
        self.dig = rect;
        self.dig_span = [f32::from(on), below, 0.0, 0.0];
        self.under[3] = f32::from(under);
    }

    /// The shares of the sun, the sky's fill and the environment underground and in windowless rooms.
    pub fn set_under_light(&mut self, [sun, fill, env]: [f32; 3]) {
        self.under = [sun, fill, env, self.under[3]];
    }

    /// A room's shares of the sky's light by day at the time of day's lamp level (`lamps.ts` `applyLighting`).
    pub fn set_room_day(&mut self, lamps: f64) {
        let day = room_day(lamps, &ROOM);
        let tint = linear_hex(&ROOM.day_tint);
        let toned = |c: f64| 1.0 + (c - 1.0) * day.tint;
        let [r, g, b] = [tint.r, tint.g, tint.b].map(toned);
        self.room_day_ambient =
            [day.ambient * r, day.ambient * g, day.ambient * b, 0.0].map(|v| v as f32);
        self.room_day_fill = [day.fill * r, day.fill * g, day.fill * b, 0.0].map(|v| v as f32);
    }

    /// The lamps' light off a room's walls and floor at a room's full level (linear, the lamps' units: R-07's).
    pub fn set_room_bounce(&mut self, rgb: [f32; 3]) {
        self.room_bounce = [rgb[0], rgb[1], rgb[2], 0.0];
    }
}

/// The ground over a basement in view is dug away above this height (m; `DigState.below`).
pub const DIG_BELOW: f32 = -0.5;
/// Daylight doesn't reach under the ground or into a room without windows: no sun, only this much of the sky fill and
/// the environment as seen (intensity times exposure: the same by day and by night). The basement in view gets more, a
/// soft fill to see it by; by night as bright as by day, the night sky's colour lifted to noon's brightness
/// (`sky_luma`) up to `BASEMENT_NIGHT_GAIN` times (`PlayCanvasRenderer.ts`' constants).
const WINDOWLESS_SKY: f64 = 0.12;
const WINDOWLESS_ENV: f64 = 0.12;
const BASEMENT_SKY: f64 = 0.35;
const BASEMENT_ENV: f64 = 0.35;
const BASEMENT_NIGHT_GAIN: f64 = 12.0;

/// How bright the sky fill's colours are (`skyLuma`).
fn sky_luma(l: &Lighting) -> f64 {
    let luma =
        |c: &RGB| 0.2126 * to_linear(c.r) + 0.7152 * to_linear(c.g) + 0.0722 * to_linear(c.b);
    ((luma(&l.sky_color) + luma(&l.ground_color)) / 2.0).max(1e-3)
}

/// The shares of the sun, the sky's fill and the environment that reach under the ground (`under`: the basement in
/// view) or into a windowless room, in `l` (`applyUnderLight`): `RoomsBlock::set_under_light`'s.
pub fn under_light(l: &Lighting, under: bool) -> [f32; 3] {
    let (sky, env, most) = if under {
        let noon = sky_luma(lighting_at(13.0 * 60.0, &LOOK, &mut Lighting::default()));
        (
            BASEMENT_SKY * (noon / sky_luma(l)),
            BASEMENT_ENV,
            BASEMENT_NIGHT_GAIN,
        )
    } else {
        (WINDOWLESS_SKY, WINDOWLESS_ENV, 1.0)
    };
    let seen = l.exposure.max(1e-3);
    let share = |v: f64, intensity: f64| most.min(v / (intensity * seen).max(1e-3)) as f32;
    [
        0.0,
        share(sky, l.sky_intensity),
        share(env, l.env_intensity),
    ]
}

/// A room's light row (`Room` in `lib/bind.wgsl`): `bounce.x` its lamps' bounce (0..1), `bounce.w` the sky's share;
/// `lamps` R-07's.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub struct RoomRow {
    pub bounce: [f32; 4],
    pub lamps: [u32; crate::lamps::LIST],
}

/// The rows of `ROOM_LIGHTS` rooms: each one `levels` names (room id → bounce, sky share, both clamped to 0..1),
/// the others the open sky's with no bounce (`RoomLightState.setLight`).
pub fn room_rows(levels: &HashMap<u16, (f32, f32)>) -> Vec<RoomRow> {
    (0..ROOM_LIGHTS)
        .map(|id| {
            let (bounce, sky) = levels.get(&(id as u16)).copied().unwrap_or((0.0, 1.0));
            RoomRow {
                bounce: [bounce.clamp(0.0, 1.0), 0.0, 0.0, sky.clamp(0.0, 1.0)],
                lamps: [0; crate::lamps::LIST],
            }
        })
        .collect()
}

/// The rooms of the lot in view, a value a tile (`materials.ts` `RoomMask`): 0 unknown, 1 outdoors, 2 and up a room
/// (below `ROOM_SPLIT_DN`); a split tile has its half 0's in `tiles` and its half 1's in `halves` with `ROOM_SPLIT`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RoomMask {
    /// The lot's corner (m) and size (tiles).
    pub x0: f32,
    pub z0: f32,
    pub w: u32,
    pub d: u32,
    /// The lowest storey given, and how many, each `d` rows of `tiles` from the lowest up.
    pub storey: i32,
    pub storeys: u32,
    pub tiles: Vec<u16>,
    pub halves: Vec<u16>,
}

/// The room mask of the view `[x, z, w, d]` (tiles) of a world `width` × `depth` with `rooms` a tile and its
/// `diagonals`, on the storeys from `storey` whose first world rows are `rows` (`lamps.ts` `markRooms`); and the
/// mask's id of each world room (0 outdoors → 1, the others from 2 in the order met).
pub fn mark_rooms(
    (width, depth): (u32, u32),
    rooms: &[u16],
    diagonals: &[DiagonalWall],
    [vx, vz, vw, vd]: [u32; 4],
    storey: i32,
    rows: &[u32],
) -> (RoomMask, HashMap<u16, u16>) {
    let n = rows.len() as u32;
    let mut tiles = vec![0u16; (vw * vd * n) as usize];
    let mut halves = vec![0u16; (vw * vd * n) as usize];
    let mut ids: HashMap<u16, u16> = HashMap::new();
    // (Past `ROOM_SPLIT_DN` rooms in view, the rest are unknown: lit by every lamp.)
    let mut id_of = |r: u16| {
        let next = ids.len() as u16 + 2;
        let id = *ids.entry(r).or_insert(if r == 0 { 1 } else { next });
        if id < ROOM_SPLIT_DN { id } else { 0 }
    };
    let diag: HashMap<u32, &DiagonalWall> = diagonals
        .iter()
        .map(|d| (d.z as u32 * width + d.x as u32, d))
        .collect();
    for (k, &row) in rows.iter().enumerate() {
        for z in 0..vd {
            for x in 0..vw {
                let wz = z + vz + row;
                if wz >= depth {
                    continue;
                }
                let i = wz * width + x + vx;
                let at = ((k as u32 * vd + z) * vw + x) as usize;
                match diag.get(&i) {
                    None => tiles[at] = id_of(rooms.get(i as usize).copied().unwrap_or(0)),
                    Some(d) => {
                        let (a, b) = (id_of(d.rooms[0] as u16), id_of(d.rooms[1] as u16));
                        if a == 0 || b == 0 {
                            continue;
                        }
                        tiles[at] = a;
                        halves[at] = b
                            | ROOM_SPLIT
                            | if d.axis == DiagonalAxis::Dn {
                                ROOM_SPLIT_DN
                            } else {
                                0
                            };
                    }
                }
            }
        }
    }
    let mask = RoomMask {
        x0: vx as f32,
        z0: vz as f32,
        w: vw,
        d: vd,
        storey,
        storeys: n,
        tiles,
        halves,
    };
    (mask, ids)
}

/// Tiles kept out of daylight (`materials.ts` `DarkTiles`): `w` by `d` from (x0, z0), heights y0 to y1, a byte a
/// tile (`dark`), row by row.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DarkTiles {
    pub x0: f32,
    pub z0: f32,
    pub w: u32,
    pub d: u32,
    pub y0: f32,
    pub y1: f32,
    pub tiles: Vec<u8>,
}

impl From<client_scene::house::windowless::DarkTiles> for DarkTiles {
    fn from(t: client_scene::house::windowless::DarkTiles) -> DarkTiles {
        DarkTiles {
            x0: t.x0 as f32,
            z0: t.z0 as f32,
            w: t.w as u32,
            d: t.d as u32,
            y0: t.y0 as f32,
            y1: t.y1 as f32,
            tiles: t.tiles,
        }
    }
}

/// The room mask texture's texels (two u16 a texel: the tile's room, a split tile's half 1) for `rooms` and `dark`,
/// and what the block says of them (`RoomLightState.show`, `DigState.darken`).
pub fn mask_texels(
    rooms: Option<&RoomMask>,
    dark: Option<&DarkTiles>,
    block: &mut RoomsBlock,
) -> Vec<[u16; 2]> {
    let mut texels = vec![[0u16; 2]; (MASK_SIZE * (DARK_ROW + MASK_SIZE)) as usize];
    match rooms {
        None => block.room_band[3] = 0.0,
        Some(m) => {
            let w = m.w.min(MASK_SIZE);
            let rows = (m.d * m.storeys).min(DARK_ROW);
            for z in 0..rows {
                for x in 0..w {
                    let i = (z * m.w + x) as usize;
                    texels[(z * MASK_SIZE + x) as usize] = [m.tiles[i], m.halves[i]];
                }
            }
            block.room_area = [m.x0, m.z0, w as f32, m.d as f32];
            let storeys = m.storeys.min(DARK_ROW / m.d.max(1));
            block.room_band = [m.storey as f32, storeys as f32, WALL_HEIGHT as f32, 1.0];
        }
    }
    match dark {
        None => block.dark_band = [0.0; 4],
        Some(t) => {
            for z in 0..t.d.min(MASK_SIZE) {
                for x in 0..t.w.min(MASK_SIZE) {
                    texels[((DARK_ROW + z) * MASK_SIZE + x) as usize][0] =
                        u16::from(t.tiles[(z * t.w + x) as usize]);
                }
            }
            block.dark_band = [t.y0, t.y1, 0.0, 0.0];
            block.dark_area = [t.x0, t.z0, t.w as f32, t.d as f32];
        }
    }
    texels
}

/// The room mask on the GPU (`room_mask` in `lib/bind.wgsl`).
pub struct RoomMaskMap {
    pub texture: wgpu::Texture,
    pub view: wgpu::TextureView,
    shown: Vec<[u16; 2]>,
}

impl RoomMaskMap {
    pub fn new(gpu: &Gpu) -> RoomMaskMap {
        let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("room mask"),
            size: wgpu::Extent3d {
                width: MASK_SIZE,
                height: DARK_ROW + MASK_SIZE,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rg16Uint,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
        RoomMaskMap {
            texture,
            view,
            shown: Vec::new(),
        }
    }

    /// Shows `rooms` and `dark` (None: none), writing the block's part; uploads only when the texels changed.
    /// Returns whether they did.
    pub fn show(
        &mut self,
        gpu: &Gpu,
        rooms: Option<&RoomMask>,
        dark: Option<&DarkTiles>,
        block: &mut RoomsBlock,
    ) -> bool {
        let texels = mask_texels(rooms, dark, block);
        if texels == self.shown {
            return false;
        }
        gpu.queue.write_texture(
            self.texture.as_image_copy(),
            bytemuck::cast_slice(&texels),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(MASK_SIZE * 4),
                rows_per_image: None,
            },
            self.texture.size(),
        );
        self.shown = texels;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use client_base::protocol_build::OpeningKind;

    #[test]
    fn the_basement_keeps_a_soft_fill_by_day_and_by_night() {
        let at = |hour: f64| {
            let mut l = Lighting::default();
            lighting_at(hour * 60.0, &LOOK, &mut l);
            l
        };
        let (noon, night) = (at(13.0), at(23.0));
        let [sun, fill, env] = under_light(&noon, true);
        let [_, lone, _] = under_light(&noon, false);
        assert_eq!(sun, 0.0, "no sun underground");
        assert!(
            fill > lone && env > 0.0,
            "the basement gets more than a windowless room: {fill} {lone}"
        );
        // (As seen: the share times the sky's intensity and the exposure is the same at noon and at night, up to the gain.)
        let seen = |l: &Lighting, s: f32| f64::from(s) * l.sky_intensity * l.exposure;
        let [_, dark, _] = under_light(&night, true);
        assert!(dark <= 12.0);
        assert!(seen(&night, dark) <= seen(&noon, fill) * 12.0 + 1e-6);
        assert!(
            under_light(&night, false)[1] <= 1.0,
            "a windowless room's share stops at the night's own"
        );
    }

    #[test]
    fn the_look_bits_follow_the_camera_past_a_third() {
        // (`updateCutaway`'s alpha: the camera looks along -(cos a, sin a).)
        let at = |a: f32| look_bits(-a.cos(), -a.sin());
        assert_eq!(at(std::f32::consts::PI), 1);
        assert_eq!(at(0.0), 2);
        assert_eq!(at(-std::f32::consts::FRAC_PI_2), 4);
        assert_eq!(at(std::f32::consts::FRAC_PI_2), 8);
        // The bench's start (-0.62 π): looking +x and +z.
        assert_eq!(at(-std::f32::consts::PI * 0.62), 1 | 4);
        let mut b = RoomsBlock::default();
        b.set_walls(WallMode::Cutaway, [0.0, 10.0, 0.0], [3.0, 0.0, -4.0]);
        assert_eq!(b.cut, [0.0, WALL_STUB, 9.0, 0.0]);
        b.set_walls(WallMode::Down, [0.0, 10.0, 0.0], [3.0, 0.0, -4.0]);
        assert_eq!(b.cut, [1.0, WALL_STUB, 0.0, 0.0]);
        b.set_walls(WallMode::Up, [0.0, 10.0, 0.0], [3.0, 0.0, -4.0]);
        assert_eq!(b.cut, [0.0, WALL_STUB, 0.0, 0.0]);
    }

    #[test]
    fn the_room_day_is_the_tinted_share_by_day_and_the_gardens_at_night() {
        // Goldens: `bun` on `shared/roomLight.ts` `roomDay` with `ROOM.dayTint` through `math.ts` `linearHex`, toned
        // as `lamps.ts` `applyLighting` does (render-plan/notes/H-03.md).
        let close =
            |a: [f32; 4], e: [f64; 3]| (0..3).all(|k| (f64::from(a[k]) - e[k]).abs() < 1e-5);
        let mut b = RoomsBlock::default();
        for (lamps, want) in [
            (0.0, [1.14, 0.9794578694107268, 0.8074594847678768]),
            (
                0.625,
                [1.0699999999999998, 0.9946578597673147, 0.9139393196059772],
            ),
            (1.0, [1.0, 1.0, 1.0]),
        ] {
            b.set_room_day(lamps);
            assert!(
                close(b.room_day_ambient, want),
                "{lamps}: {:?}",
                b.room_day_ambient
            );
            assert!(
                close(b.room_day_fill, want),
                "{lamps}: {:?}",
                b.room_day_fill
            );
        }
    }

    fn diagonal(axis: DiagonalAxis, x: f64, z: f64, rooms: [f64; 2]) -> DiagonalWall {
        DiagonalWall {
            axis,
            x,
            z,
            kind: OpeningKind::Window,
            rooms,
            faces: None,
            form: None,
            style: None,
        }
    }

    #[test]
    fn the_mask_numbers_rooms_from_two_and_splits_diagonal_tiles() {
        // A 4 × 3 world: room 7 on the left, room 9 on the right, outdoors on the top row; a 'dn' diagonal at (1, 2)
        // between 7 and 9. The view is the bottom two rows' middle two tiles.
        let rooms = [0, 0, 0, 0, 7, 7, 9, 9, 7, 7, 9, 9];
        let diag = [diagonal(DiagonalAxis::Dn, 1.0, 2.0, [7.0, 9.0])];
        let (m, ids) = mark_rooms((4, 3), &rooms, &diag, [1, 1, 2, 2], 0, &[0]);
        assert_eq!(ids, HashMap::from([(7, 2), (9, 3)]));
        assert_eq!(m.tiles, vec![2, 3, 2, 3]);
        assert_eq!(m.halves, vec![0, 0, 3 | ROOM_SPLIT | ROOM_SPLIT_DN, 0]);
        let mut b = RoomsBlock::default();
        let texels = mask_texels(Some(&m), None, &mut b);
        assert_eq!(b.room_area, [1.0, 1.0, 2.0, 2.0]);
        assert_eq!(b.room_band, [0.0, 1.0, WALL_HEIGHT as f32, 1.0]);
        assert_eq!(texels[256], [2, 3 | ROOM_SPLIT | ROOM_SPLIT_DN]);
        // Outdoors is 1 (met first, it takes a number: rooms from 3 then, as `markRooms` counts), and the rows past
        // the world are unknown.
        let (m, _) = mark_rooms((4, 3), &rooms, &[], [0, 0, 4, 2], 0, &[0, 2]);
        assert_eq!(
            m.tiles,
            vec![1, 1, 1, 1, 3, 3, 4, 4, 3, 3, 4, 4, 0, 0, 0, 0]
        );
    }

    #[test]
    fn the_dark_tiles_go_under_the_rooms_rows() {
        let dark = DarkTiles {
            x0: 3.0,
            z0: 4.0,
            w: 2,
            d: 1,
            y0: 0.0,
            y1: 2.8,
            tiles: vec![dark::TILE, dark::HALF1 | dark::DN],
        };
        let mut b = RoomsBlock::default();
        let texels = mask_texels(None, Some(&dark), &mut b);
        assert_eq!(texels[(DARK_ROW * MASK_SIZE) as usize], [1, 0]);
        assert_eq!(texels[(DARK_ROW * MASK_SIZE + 1) as usize], [12, 0]);
        assert_eq!(b.dark_band, [0.0, 2.8, 0.0, 0.0]);
        assert_eq!(b.dark_area, [3.0, 4.0, 2.0, 1.0]);
        assert_eq!(b.room_band[3], 0.0);
    }
}
