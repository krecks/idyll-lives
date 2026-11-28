//! The viewed house's interior lights (RUST-PLAN.md 2.1 pass 4, 3 "Room lights", "Lamps by room"; R-07): where they
//! stand (`place_lights`, today's `shared/house.ts` `placeLights`), which of them light (`assign`: 32 on Medium and
//! High, the four the biggest rooms get first on Low), their light records (`LampRow`: place, range, colour in the
//! shading's units, way and cones, room), and per room the list of the lamps that may light it (`RoomRow`), with its
//! lamps' bounce and the sky's share (`roomLight`). Today's `pc/lamps.ts` `assign`, `shape`, `applyRoomLights` and
//! `applyRoomLight`; the fades are `policy::lamps`' (S-11).
//!
//! A lamp lights only its room. The fragment knows its room from the room mask (`wgsl/lamps.wgsl`) and loops only its
//! room's list: no cluster grid, no pass, nothing per frame on the CPU but a write when a lamp or its fade changed.
//! Rooms are the mask's numbers: 0 unknown (off the lot in view), 1 outdoors, 2 and up a room. A lamp is of the room
//! the mask has at its light (today's shader test, `gameRoomSkip`), so the lists are built from that: a room's list
//! holds its own lamps and those of no known room (lit everywhere, as today); row 0 (a fragment of no known room)
//! every lamp. A lamp whose light stands in no known room, or in another than its tile's, crosses rooms:
//! `Lit::crossing` counts them, and they are listed where they light.

use crate::policy::lamps::{LampUse, Lamps as Levels};
use crate::units::SUN_UNITS;
use bytemuck::{Pod, Zeroable};
use client_base::content_types_a::{Light as LampLight, LightAim};
use client_base::lens::WALL_HEIGHT;
use client_base::protocol_build::{DiagonalAxis, DiagonalWall, ObjectPlacement};
use client_base::storeys::object_centre;
use client_scene::look::LOOK;
use client_scene::math::linear_hex;
use client_scene::room_light::{ROOM, room_light};
use std::collections::HashMap;
use std::f64::consts::PI;

/// Interior lights with clustered lamps (the preset's `clusteredLamps`: every lamp, up to this), and without.
pub const MANY: usize = 32;
pub const FEW: usize = 4;
/// Brightness of a lamp at night (times its content `intensity`), in the look's units.
pub const LAMP_POWER: f64 = 7.5;
/// A room without a lamp gets this share of the light it had before lamps gave light.
pub const FILL_POWER: f64 = 0.35;
/// The look's lamp strengths in the shading's units: a lamp of 1 lights a white surface a metre off to 1 / π.
pub const LAMP_UNITS: f64 = SUN_UNITS;
/// Furthest reach (m) of a light, the largest bought lamp's range.
pub const LAMP_MAX_RANGE: f64 = 7.0;
/// Range over reach with clustered lamps: the range window cuts the tuned 1 / d² only past twice the reach.
pub const REACH: f64 = 2.0;
/// A shade's cone (degrees from its way): full along it, about a quarter at 45°, next to none side-on.
pub const SHADE_CONE: f64 = 90.0;
/// Below the ceiling (m) where an uplighter's light comes off it, and how much further it reaches from there.
const BOUNCE_DROP: f64 = 0.3;
const BOUNCE_REACH: f64 = 1.5;
/// A wall light aimed `out`: away from its wall and down.
const OUT_FORWARD: f64 = 0.85;
const OUT_DOWN: f64 = -0.53;
/// A lamp's light over what it stands on without `height` (m), and a room fill's height.
const LAMP_HEIGHT: f64 = 1.55;
const FILL_HEIGHT: f64 = 2.45;
/// Rooms with a row of their own (`roomLights.ts` `ROOM_LIGHT_ROOMS`); past them a fragment takes row 0 and tests.
pub const ROOMS: usize = 256;
/// A room row's list: a count, then up to `MANY` lamp indices (`lib/bind.wgsl` `Room.lamps`; 3 words of padding).
pub const LIST: usize = 36;
/// The inner cosine of a lamp lighting all round (anything under -0.5: `roomLights.ts` `ALL_ROUND_COS`).
const ALL_ROUND: f32 = -1.0;

/// One interior light (`shared/house.ts` `RoomLight`): where it shines from (game space, the storey's own rows),
/// the world room it lights (0 outdoors) and that room's indoor area in tiles.
#[derive(Clone, Debug, PartialEq)]
pub struct RoomLight {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub room: u16,
    pub area: f64,
    /// The dim fill of a room without a lamp (else a lamp the household bought).
    pub fill: bool,
    pub range: Option<f64>,
    pub power: Option<f64>,
    /// A lamp with a switch (or a fire, or one that follows a use): its object id.
    pub lamp: Option<u32>,
    /// Lit as bright by day as at night: it follows a use.
    pub always: bool,
    /// Where its shade sends the light (unit, game space); None: all round.
    pub dir: Option<[f64; 3]>,
    /// It can cast shadows (`lampCasts`; R-09's).
    pub casts: bool,
}

/// Per world room, in the order met: its indoor tiles in view (half for each half of a split tile) and the sums of
/// their centres.
pub type RoomTiles = Vec<(u16, RoomArea)>;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RoomArea {
    pub n: f64,
    pub sx: f64,
    pub sz: f64,
}

/// The centre (tile-local) of half `h` of a tile split by a diagonal (`slanted.ts` `halfCentroid`).
fn half_centroid(axis: DiagonalAxis, h: usize) -> (f64, f64) {
    match (axis, h) {
        (DiagonalAxis::Dp, 0) => (2.0 / 3.0, 1.0 / 3.0),
        (DiagonalAxis::Dp, _) => (1.0 / 3.0, 2.0 / 3.0),
        (DiagonalAxis::Dn, 0) => (1.0 / 3.0, 1.0 / 3.0),
        (DiagonalAxis::Dn, _) => (2.0 / 3.0, 2.0 / 3.0),
    }
}

/// The indoor rooms of the tiles `[x0, z0, x1, z1)` of a world `width` wide that `in_view` keeps (`HousePlanner`'s
/// `roomTiles`).
pub fn room_tiles(
    width: u32,
    rooms: &[u16],
    diagonals: &[DiagonalWall],
    [x0, z0, x1, z1]: [u32; 4],
    in_view: impl Fn(u32, u32) -> bool,
) -> RoomTiles {
    let mut out: RoomTiles = Vec::new();
    let mut add = |r: u16, n: f64, cx: f64, cz: f64| {
        let at = out.iter().position(|(k, _)| *k == r).unwrap_or_else(|| {
            out.push((r, RoomArea::default()));
            out.len() - 1
        });
        let t = &mut out[at].1;
        t.n += n;
        t.sx += cx * n;
        t.sz += cz * n;
    };
    let diag: HashMap<(u32, u32), &DiagonalWall> = diagonals
        .iter()
        .map(|d| ((d.x as u32, d.z as u32), d))
        .collect();
    for z in z0..z1 {
        for x in x0..x1 {
            let r = rooms.get((z * width + x) as usize).copied().unwrap_or(0);
            if r == 0 || !in_view(x, z) {
                continue;
            }
            let (fx, fz) = (f64::from(x), f64::from(z));
            match diag.get(&(x, z)) {
                Some(d) => {
                    for h in 0..2 {
                        if d.rooms[h] != 0.0 {
                            let (cx, cz) = half_centroid(d.axis, h);
                            add(d.rooms[h] as u16, 0.5, fx + cx, fz + cz);
                        }
                    }
                }
                None => add(r, 1.0, fx + 0.5, fz + 0.5),
            }
        }
    }
    out
}

/// Whether a lamp can cast shadows (`lampCasts`): not a fire, not one that follows a use, not aimed up.
pub fn lamp_casts(light: &LampLight) -> bool {
    light.while_.is_none() && light.fire != Some(true) && light.aim != Some(LightAim::Up)
}

/// The lights of the viewed house (`placeLights`): every lamp `in_view` keeps (`light_of` its content light), and a
/// dim fill from the ceiling of each room of `tiles` without one. Each room's first light before any room's second,
/// the biggest rooms' first. `room_at`: the world room of a tile (0 outdoors).
pub fn place_lights<'a>(
    objects: impl IntoIterator<Item = &'a ObjectPlacement>,
    room_at: impl Fn(f64, f64) -> u16,
    in_view: impl Fn(f64, f64) -> bool,
    tiles: &RoomTiles,
    light_of: impl Fn(&str) -> Option<&'a LampLight>,
) -> Vec<RoomLight> {
    let area_of = |r: u16| tiles.iter().find(|(k, _)| *k == r).map_or(0.0, |t| t.1.n);
    let mut lights = Vec::new();
    // (Rooms with a lamp of their own get no fill. A light that follows a use is not the room's lamp.)
    let mut lamplit = Vec::new();
    for o in objects {
        let Some(light) = in_view(o.x, o.z).then(|| light_of(&o.def)).flatten() else {
            continue;
        };
        // A lamp on a table shines from its own height above the top, and from its shade (`at`, turned with it).
        let (x, z) = object_centre(o.x, o.z, o.w, o.d, o.offset);
        let (ax, az) = light.at.unwrap_or((0.0, 0.0));
        let yaw = o.rot * PI / 2.0 + o.turn.unwrap_or(0.0) * PI / 180.0;
        let (c, s) = (yaw.cos(), yaw.sin());
        let room = room_at(o.x, o.z);
        if light.while_.is_none() {
            lamplit.push(room);
        }
        let mut y = o.lift.unwrap_or(0.0) + light.height.unwrap_or(LAMP_HEIGHT);
        let mut range = light.range;
        let dir = match light.aim {
            Some(LightAim::Down) => Some([0.0, -1.0, 0.0]),
            Some(LightAim::Up) => Some([0.0, 1.0, 0.0]),
            Some(LightAim::Out) => Some([s * OUT_FORWARD, OUT_DOWN, c * OUT_FORWARD]),
            Some(LightAim::Ceiling) => {
                y = y.max(WALL_HEIGHT - BOUNCE_DROP);
                range = Some(range.unwrap_or(4.5) + BOUNCE_REACH);
                None
            }
            None => None,
        };
        lights.push(RoomLight {
            x: x + ax * c + az * s,
            y,
            z: z - ax * s + az * c,
            room,
            area: area_of(room),
            fill: false,
            range,
            power: light.intensity,
            lamp: (light.switch != Some(false) || light.while_.is_some()).then_some(o.id as u32),
            always: light.while_.is_some(),
            dir,
            casts: lamp_casts(light),
        });
    }
    for (r, t) in tiles.iter().filter(|(r, _)| !lamplit.contains(r)) {
        lights.push(RoomLight {
            x: t.sx / t.n,
            y: FILL_HEIGHT,
            z: t.sz / t.n,
            room: *r,
            area: t.n,
            fill: true,
            range: None,
            power: None,
            lamp: None,
            always: false,
            dir: None,
            casts: false,
        });
    }
    // How many lights of its room come before each; then (stable) the biggest rooms first.
    let mut counts: HashMap<u16, usize> = HashMap::new();
    let mut keyed: Vec<(usize, RoomLight)> = lights
        .into_iter()
        .map(|l| {
            let k = counts.entry(l.room).or_default();
            *k += 1;
            (*k - 1, l)
        })
        .collect();
    keyed.sort_by(|(na, a), (nb, b)| na.cmp(nb).then(b.area.total_cmp(&a.area)));
    keyed.into_iter().map(|(_, l)| l).collect()
}

/// The lights in the order the interior lights take them (`assign`): lamps switched off (`off`) last, then by how
/// many storeys from the one in view (`away`); stable. The first `MANY` (or `FEW`) light.
pub fn assign(
    lights: &[RoomLight],
    off: impl Fn(u32) -> bool,
    away: impl Fn(&RoomLight) -> i32,
) -> Vec<RoomLight> {
    let mut sorted = lights.to_vec();
    sorted.sort_by_key(|l| (l.lamp.is_some_and(&off), away(l)));
    sorted
}

/// The rooms of the lot in view as the mask has them (`markRooms`; the shader reads the same, `lamp_room_of`).
///
/// shortcut: a stand-in for H-03's `rooms.rs` `RoomMask`/`mark_rooms`/`RoomMaskMap` and `rooms.wgsl` `room_of` (the
/// same numbering and split), with the mask's place in a header row of its texture rather than a frame-block field;
/// once H-03 merges, the lamps take its mask and `room_here`, and this goes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LampRooms {
    /// The lot's corner (tiles) and size; the lowest storey given and how many, `d` rows each.
    pub x0: u32,
    pub z0: u32,
    pub w: u32,
    pub d: u32,
    pub storey: i32,
    pub storeys: u32,
    /// Per tile: its room (half 0's on a split tile), and a split tile's half 1 with `SPLIT` (and `SPLIT_DN`).
    pub tiles: Vec<u16>,
    pub halves: Vec<u16>,
    /// The mask's number of each world room met (outdoors, 0, is 1).
    pub ids: HashMap<u16, u16>,
}

pub const SPLIT: u16 = 0x8000;
pub const SPLIT_DN: u16 = 0x4000;
/// The stand-in mask texture: a header row, then up to four storeys of up to 256 rows, 256 tiles wide.
pub const MASK_SIDE: u32 = 256;
pub const MASK_ROWS: u32 = 1 + MASK_SIDE * 4;

impl LampRooms {
    /// The rooms of the view `[x, z, w, d]` (tiles) of a world `width` × `depth` with `rooms` a tile and its
    /// `diagonals`, on the storeys from `storey` whose first world rows are `rows`.
    pub fn mark(
        (width, depth): (u32, u32),
        rooms: &[u16],
        diagonals: &[DiagonalWall],
        [vx, vz, vw, vd]: [u32; 4],
        storey: i32,
        rows: &[u32],
    ) -> LampRooms {
        let n = rows.len() as u32;
        let mut m = LampRooms {
            x0: vx,
            z0: vz,
            w: vw,
            d: vd,
            storey,
            storeys: n,
            tiles: vec![0; (vw * vd * n) as usize],
            halves: vec![0; (vw * vd * n) as usize],
            ids: HashMap::new(),
        };
        let ids = &mut m.ids;
        // (Past `SPLIT_DN` rooms in view, the rest are unknown: lit by every lamp.)
        let mut id_of = |r: u16| {
            let next = ids.len() as u16 + 2;
            let id = *ids.entry(r).or_insert(if r == 0 { 1 } else { next });
            if id < SPLIT_DN { id } else { 0 }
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
                        None => m.tiles[at] = id_of(rooms.get(i as usize).copied().unwrap_or(0)),
                        Some(d) => {
                            let (a, b) = (id_of(d.rooms[0] as u16), id_of(d.rooms[1] as u16));
                            if a == 0 || b == 0 {
                                continue;
                            }
                            m.tiles[at] = a;
                            m.halves[at] = b
                                | SPLIT
                                | if d.axis == DiagonalAxis::Dn {
                                    SPLIT_DN
                                } else {
                                    0
                                };
                        }
                    }
                }
            }
        }
        m
    }

    /// The room at `at` (game space; y from the ground storey's floor): 0 unknown, 1 outdoors, 2 and up a room. The
    /// same sums as `wgsl/lamps.wgsl` `lamp_room_of`, in f32.
    pub fn room_of(&self, at: [f32; 3]) -> u16 {
        if self.storeys == 0 {
            return 0;
        }
        let k = (at[1] / WALL_HEIGHT as f32).floor() - self.storey as f32;
        let u = [at[0] - self.x0 as f32, at[2] - self.z0 as f32];
        let t = [u[0].floor(), u[1].floor()];
        if k < 0.0
            || k >= self.storeys as f32
            || t[0] < 0.0
            || t[1] < 0.0
            || t[0] >= self.w as f32
            || t[1] >= self.d as f32
        {
            return 0;
        }
        let i = ((k as u32 * self.d + t[1] as u32) * self.w + t[0] as u32) as usize;
        let half = self.halves[i];
        if half & SPLIT != 0 {
            let f = [u[0] - t[0], u[1] - t[1]];
            let one = if half & SPLIT_DN != 0 {
                f[0] + f[1] > 1.0
            } else {
                f[1] > f[0]
            };
            if one {
                return half & 0x3fff;
            }
        }
        self.tiles[i]
    }

    /// The stand-in mask's texels (`MASK_SIDE` × `MASK_ROWS`, two u16 a texel: the room, a split tile's half 1).
    /// Row 0 is the header: (x0, z0), (w, d), (storey + 32768, storeys); nothing is masked while storeys is 0.
    pub fn texels(&self) -> Vec<[u16; 2]> {
        let side = MASK_SIDE as usize;
        let mut out = vec![[0u16; 2]; side * MASK_ROWS as usize];
        let (w, d) = (self.w.min(MASK_SIDE), self.d.min(MASK_SIDE));
        let storeys = self.storeys.min(4);
        out[0] = [self.x0 as u16, self.z0 as u16];
        out[1] = [w as u16, d as u16];
        out[2] = [(self.storey + 32768) as u16, storeys as u16];
        for k in 0..storeys {
            for z in 0..d {
                for x in 0..w {
                    let i = ((k * self.d + z) * self.w + x) as usize;
                    out[(1 + k * d + z) as usize * side + x as usize] =
                        [self.tiles[i], self.halves[i]];
                }
            }
        }
        out
    }
}

/// A light record (`lib/bind.wgsl` `Lamp`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct LampRow {
    /// xyz; w the range (where the window reaches 0).
    pub pos: [f32; 4],
    /// rgb its light on a surface square on to it a metre off (linear, the shading's units); w the shadow layer + 1
    /// (0 without: R-09's).
    pub colour: [f32; 4],
    /// xyz the way it shines (a spot's), zero for all round.
    pub dir: [f32; 4],
    /// x, y the cosines of the inner and outer cone (inner under -0.5: all round; inner at the outer: a spherical
    /// Gaussian; else the glTF cone squared); z its room in the mask; w free (R-09: the shadow cone).
    pub cone: [f32; 4],
}

/// A room's row (`lib/bind.wgsl` `Room`): x its lamps' bounce (0..1), w the sky's share; then its list.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub struct RoomRow {
    pub bounce: [f32; 4],
    pub lamps: [u32; LIST],
}

impl Default for RoomRow {
    /// The open sky's share, no bounce, no lamps.
    fn default() -> Self {
        RoomRow {
            bounce: [0.0, 0.0, 0.0, 1.0],
            lamps: [0; LIST],
        }
    }
}

/// The look's lamp colour, linear.
fn lamp_colour() -> [f64; 3] {
    let c = linear_hex(&LOOK.lamp_color);
    [c.r, c.g, c.b]
}

/// The night's exposure, the look's brightest: a light on by day is as bright as at night.
pub fn night_exposure() -> f64 {
    LOOK.keys
        .iter()
        .map(|k| k.exposure)
        .fold(f64::MIN, f64::max)
}

/// The lamps' light off a room's walls and floor at a room's full level (linear; H-03's `room_bounce`).
pub fn room_bounce() -> [f32; 3] {
    lamp_colour().map(|c| (c * ROOM.bounce * LAMP_POWER * LAMP_UNITS) as f32)
}

/// What lights the lot now: the records and the rooms' rows, as the GPU takes them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Lit {
    pub lamps: Vec<LampRow>,
    pub rooms: Vec<RoomRow>,
    /// Lights with a strength (one without is in no list, as today a dark light is in no cluster).
    pub lit: u32,
    /// Lit lights whose light stands in no known room, or in another than their tile's: listed where they light (the
    /// first, in every room).
    pub crossing: u32,
}

/// What the lights' strengths are worked out from (`applyRoomLights`).
#[derive(Clone, Copy, Debug)]
pub struct Night {
    /// The time of day's lamp level (0 by day, 1 at night) and exposure.
    pub lamps: f64,
    pub exposure: f64,
    /// The basement is in view; the menus' town is (no interiors: every light dark).
    pub basement: bool,
    pub town: bool,
    /// Every lamp lights (Medium, High), or four.
    pub many: bool,
    /// `?diag=nolamps`: no lamp lights.
    pub off: bool,
}

/// The records and rows of the lights `lights` (`assign`'s order; the first `MANY` or `FEW` light), each at its fade
/// (`levels`, placed with `uses` of the same), in the rooms `rooms` knows. `dimmed`: rooms without windows (lit by
/// day too).
pub fn light(
    lights: &[RoomLight],
    levels: &Levels,
    night: &Night,
    dimmed: impl Fn(u16) -> bool,
    rooms: &LampRooms,
) -> Lit {
    let colour = lamp_colour();
    let mut lit = Lit {
        rooms: vec![RoomRow::default(); ROOMS],
        ..Lit::default()
    };
    // Per world room: its lamps' brightness summed (by night's measure: a lamp of power 1 is 1) and its area.
    let mut flux: Vec<(u16, f64, f64)> = Vec::new();
    let night_exposure = night_exposure();
    let count = if night.many { MANY } else { FEW };
    let cos = |deg: f64| (deg * PI / 180.0).cos() as f32;
    for (i, l) in lights.iter().take(count).enumerate() {
        if night.town || night.off {
            break;
        }
        let on = levels.lights.get(i).map_or(1.0, |(_, on)| *on);
        // Down in the basement and in rooms without windows they are on by day too, as bright as at night; so is a
        // light that follows a use (a hood over a hob).
        let dark = night.basement || dimmed(l.room) || l.always;
        let level = if dark {
            night_exposure / night.exposure.max(1e-3)
        } else {
            night.lamps
        } * on;
        let (intensity, range) = if l.fill {
            (
                level * FILL_POWER * (4.0 + l.area.min(30.0) * 0.35),
                4.0 + l.area.sqrt() * 1.4,
            )
        } else {
            (
                level * LAMP_POWER * l.power.unwrap_or(1.0),
                l.range.unwrap_or(4.5),
            )
        };
        if l.room != 0 {
            let f = level.min(1.0)
                * if l.fill {
                    ROOM.fill
                } else {
                    l.power.unwrap_or(1.0)
                };
            match flux.iter_mut().find(|(r, ..)| *r == l.room) {
                Some(was) => was.1 += f,
                None => flux.push((l.room, f, l.area)),
            }
        }
        if intensity <= 0.0 {
            continue;
        }
        let reach = if night.many {
            range.min(LAMP_MAX_RANGE) * REACH
        } else {
            range
        };
        let pos = [l.x as f32, l.y as f32, l.z as f32];
        let there = rooms.room_of(pos);
        if there == 0 || Some(&there) != rooms.ids.get(&l.room) {
            lit.crossing += 1;
        }
        // A shade's cone: the spherical Gaussian with clustered lamps, the glTF cone (inner 0°) with four.
        // (A spot light's way is a rotation's today: unit, though `out`'s is not quite.)
        let (dir, cone) = match l.dir {
            Some(d) => (
                d.map(|v| (v / (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()) as f32),
                [
                    if night.many { cos(SHADE_CONE) } else { 1.0 },
                    cos(SHADE_CONE),
                ],
            ),
            None => ([0.0; 3], [ALL_ROUND, ALL_ROUND]),
        };
        let k = intensity * LAMP_UNITS;
        let index = lit.lamps.len() as u32;
        lit.lamps.push(LampRow {
            pos: [pos[0], pos[1], pos[2], reach as f32],
            colour: [
                (colour[0] * k) as f32,
                (colour[1] * k) as f32,
                (colour[2] * k) as f32,
                0.0,
            ],
            dir: [dir[0], dir[1], dir[2], 0.0],
            cone: [cone[0], cone[1], f32::from(there), 0.0],
        });
        // Listed where it lights: row 0 always, its room's row, every row while it is of no known room.
        for (r, row) in lit.rooms.iter_mut().enumerate() {
            if r == 0 || there == 0 || r == usize::from(there) {
                let n = row.lamps[0] as usize;
                row.lamps[n + 1] = index;
                row.lamps[0] += 1;
            }
        }
    }
    lit.lit = lit.lamps.len() as u32;
    for (room, f, area) in flux {
        let Some(&id) = rooms.ids.get(&room) else {
            continue;
        };
        if f <= 0.0 || usize::from(id) >= ROOMS {
            continue;
        }
        let r = room_light(f, area, night.lamps, &ROOM);
        lit.rooms[usize::from(id)].bounce = [
            r.bounce.clamp(0.0, 1.0) as f32,
            0.0,
            0.0,
            r.sky.clamp(0.0, 1.0) as f32,
        ];
    }
    lit
}

/// The uses the fades follow (`policy::lamps::Lamps::place`) for the lights `lights` (`assign`'s order) that light.
pub fn uses(lights: &[RoomLight], many: bool) -> Vec<Option<LampUse>> {
    lights
        .iter()
        .take(if many { MANY } else { FEW })
        .map(|l| {
            Some(LampUse {
                room: u32::from(l.room),
                lamp: l.lamp,
                always: l.always,
            })
        })
        .collect()
}

/// A lamp's light on a surface at `world` facing `n` (before the albedo; no highlight), as `wgsl/lamps.wgsl` sums
/// it: for checks.
pub fn lamp_at(lamp: &LampRow, world: [f32; 3], n: [f32; 3]) -> [f32; 3] {
    let to = [0, 1, 2].map(|k| lamp.pos[k] - world[k]);
    let d2 = to.iter().map(|v| v * v).sum::<f32>();
    let w = (1.0 - (d2 / (lamp.pos[3] * lamp.pos[3])).powi(2)).clamp(0.0, 1.0);
    let fall = w * w / d2.max(1e-4);
    let len = d2.sqrt().max(1e-6);
    let l = to.map(|v| v / len);
    let cone = spot(lamp, [-l[0], -l[1], -l[2]]);
    let nl = (n[0] * l[0] + n[1] * l[1] + n[2] * l[2]).max(0.0);
    [0, 1, 2].map(|k| lamp.colour[k] * fall * cone * nl)
}

/// A lamp's cone towards `l` (from the lamp, unit): `wgsl/lamps.wgsl` `lamp_spot`.
fn spot(lamp: &LampRow, l: [f32; 3]) -> f32 {
    let (inner, outer) = (lamp.cone[0], lamp.cone[1]);
    if inner < -0.5 {
        return 1.0;
    }
    let c = lamp.dir[0] * l[0] + lamp.dir[1] * l[1] + lamp.dir[2] * l[2];
    if inner <= outer + 1e-4 {
        return (6.643_856 / (1.0 - outer).max(1e-4) * (c - 1.0)).exp2();
    }
    let cone = ((c - outer) / (inner - outer)).clamp(0.0, 1.0);
    cone * cone
}

#[cfg(test)]
mod tests {
    use super::*;
    use client_base::protocol_build::OpeningKind;

    fn object(id: f64, def: &str, x: f64, z: f64, rot: f64) -> ObjectPlacement {
        serde_json::from_value(serde_json::json!({
            "id": id, "def": def, "x": x, "z": z, "rot": rot, "w": 1, "d": 1, "quality": 0
        }))
        .expect("an object")
    }

    fn light_def(v: serde_json::Value) -> LampLight {
        serde_json::from_value(v).expect("a light")
    }

    /// The goldens' world (render-plan/notes/R-07.md): rooms 3 (x 0..3) and 5 (x 4..7) on rows 0..3, a 'dn' diagonal
    /// at (3, 1) between them, room 7 on (5, 4) and (6, 4), the garden; the view leaves out column 7.
    fn world() -> (Vec<u16>, Vec<DiagonalWall>, Vec<ObjectPlacement>) {
        let mut rooms = vec![0u16; 48];
        for z in 0..4 {
            for x in 0..8 {
                rooms[z * 8 + x] = if x < 4 { 3 } else { 5 };
            }
        }
        rooms[37] = 7;
        rooms[38] = 7;
        let diagonals = vec![DiagonalWall {
            axis: DiagonalAxis::Dn,
            x: 3.0,
            z: 1.0,
            kind: OpeningKind::Window,
            rooms: [3.0, 5.0],
            faces: None,
            form: None,
            style: None,
        }];
        let mut objects = vec![
            object(10.0, "floorLamp", 1.0, 1.0, 0.0),
            object(11.0, "wallLamp", 5.0, 0.0, 2.0),
            object(12.0, "hood", 6.0, 2.0, 1.0),
            object(13.0, "uplight", 2.0, 2.0, 3.0),
            object(14.0, "fire", 2.0, 5.0, 0.0),
            object(15.0, "chair", 0.0, 0.0, 0.0),
            object(16.0, "floorLamp", 7.0, 1.0, 0.0),
        ];
        objects[1].turn = Some(10.0);
        objects[3].lift = Some(0.4);
        objects[4].w = 2.0;
        objects[4].offset = Some([20.0, -10.0]);
        (rooms, diagonals, objects)
    }

    fn defs() -> HashMap<&'static str, LampLight> {
        HashMap::from([
            (
                "floorLamp",
                light_def(serde_json::json!({ "range": 5, "intensity": 1.2, "height": 1.5 })),
            ),
            (
                "wallLamp",
                light_def(serde_json::json!({ "aim": "out", "at": [0.2, 0.1], "switch": false })),
            ),
            (
                "hood",
                light_def(serde_json::json!({ "while": "cook", "aim": "down", "height": 1.8 })),
            ),
            (
                "uplight",
                light_def(serde_json::json!({ "aim": "ceiling" })),
            ),
            (
                "fire",
                light_def(serde_json::json!({ "fire": true, "height": 0.3, "intensity": 0.8 })),
            ),
        ])
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    fn placed() -> (Vec<u16>, Vec<DiagonalWall>, Vec<RoomLight>) {
        let (rooms, diagonals, objects) = world();
        let tiles = room_tiles(8, &rooms, &diagonals, [0, 0, 8, 6], |x, _| x < 7);
        let defs = defs();
        let lights = place_lights(
            &objects,
            |x, z| rooms[(z * 8.0 + x) as usize],
            |x, _| x < 7.0,
            &tiles,
            |d| defs.get(d),
        );
        (rooms, diagonals, lights)
    }

    #[test]
    fn the_rooms_and_lights_are_placed_as_today() {
        // Goldens: `bun` on `shared/house.ts` `placeLights` with the planner's room tiles.
        let (rooms, diagonals, _) = world();
        let tiles = room_tiles(8, &rooms, &diagonals, [0, 0, 8, 6], |x, _| x < 7);
        let want = [
            (3, 15.5, 30.166666666666664, 31.166666666666668),
            (5, 12.5, 67.83333333333333, 24.833333333333332),
            (7, 2.0, 12.0, 9.0),
        ];
        assert_eq!(tiles.len(), 3);
        for ((r, t), (wr, n, sx, sz)) in tiles.iter().zip(want) {
            assert_eq!(*r, wr);
            assert!(
                close(t.n, n) && close(t.sx, sx) && close(t.sz, sz),
                "{r}: {t:?}"
            );
        }
        let (.., lights) = placed();
        let plain = |x, y, z, room, area| RoomLight {
            x,
            y,
            z,
            room,
            area,
            fill: false,
            range: None,
            power: None,
            lamp: None,
            always: false,
            dir: None,
            casts: false,
        };
        let want = [
            RoomLight {
                range: Some(5.0),
                power: Some(1.2),
                lamp: Some(10),
                casts: true,
                ..plain(1.5, 1.5, 1.5, 3, 15.5)
            },
            RoomLight {
                dir: Some([-0.14760095101689052, -0.53, -0.8370865900603769]),
                casts: true,
                ..plain(5.285673631630865, 1.55, 0.43624886023216525, 5, 12.5)
            },
            RoomLight {
                fill: true,
                ..plain(6.0, 2.45, 4.5, 7, 2.0)
            },
            RoomLight {
                power: Some(0.8),
                lamp: Some(14),
                ..plain(3.2, 0.3, 5.4, 0, 0.0)
            },
            RoomLight {
                range: Some(6.0),
                lamp: Some(13),
                casts: true,
                ..plain(2.5, 2.5, 2.5, 3, 15.5)
            },
            RoomLight {
                dir: Some([0.0, -1.0, 0.0]),
                lamp: Some(12),
                always: true,
                ..plain(6.5, 1.8, 2.5, 5, 12.5)
            },
        ];
        assert_eq!(lights.len(), want.len());
        for (l, w) in lights.iter().zip(&want) {
            let same_place = close(l.x, w.x) && close(l.y, w.y) && close(l.z, w.z);
            let same_dir = match (l.dir, w.dir) {
                (Some(a), Some(b)) => (0..3).all(|k| close(a[k], b[k])),
                (a, b) => a == b,
            };
            let rest =
                |l: &RoomLight| (l.room, l.fill, l.range, l.power, l.lamp, l.always, l.casts);
            assert!(
                same_place && same_dir && close(l.area, w.area) && rest(l) == rest(w),
                "{l:?} / {w:?}"
            );
        }
    }

    #[test]
    fn the_constants_are_the_looks() {
        // Goldens: `bun` on `render/look.ts`: the keys' brightest exposure, `linearHex(LOOK.lampColor)`.
        assert_eq!(night_exposure(), 1.7);
        let c = lamp_colour();
        assert!(
            close(c[0], 1.0) && close(c[1], 0.5479935021969718) && close(c[2], 0.19751643144034023)
        );
    }

    /// The goldens' world, its mask, and its lights at night.
    fn lit_world(many: bool, off: &[u32]) -> (Vec<RoomLight>, LampRooms, Lit) {
        let (rooms, diagonals, placed) = placed();
        let lights = assign(&placed, |id| off.contains(&id), |_| 0);
        let mask = LampRooms::mark((8, 6), &rooms, &diagonals, [0, 0, 8, 6], 0, &[0]);
        let mut levels = Levels::new(night_exposure());
        levels.set_lamps_off(off.iter().copied().collect());
        levels.place(uses(&lights, many));
        let night = Night {
            lamps: 1.0,
            exposure: 1.7,
            basement: false,
            town: false,
            many,
            off: false,
        };
        let lit = light(&lights, &levels, &night, |_| false, &mask);
        (lights, mask, lit)
    }

    #[test]
    fn a_lamp_is_listed_in_its_own_room_and_lights_no_other() {
        let (lights, mask, lit) = lit_world(true, &[]);
        assert_eq!(lights.len(), 6);
        // The mask's numbers, rooms met row by row: 3 -> 2, 5 -> 3, outdoors -> 1, 7 -> 5 (outdoors, met before it,
        // took a number too: `markRooms` counts it).
        assert_eq!(mask.ids, HashMap::from([(3, 2), (5, 3), (0, 1), (7, 5)]));
        assert_eq!(lit.lit, 6);
        // The fire stands outdoors (world room 0, the mask's 1): its own; nothing crosses.
        assert_eq!(lit.crossing, 0);
        let list = |r: usize| lit.rooms[r].lamps[1..=lit.rooms[r].lamps[0] as usize].to_vec();
        assert_eq!(list(0), vec![0, 1, 2, 3, 4, 5]);
        assert_eq!(list(1), vec![3]);
        assert_eq!(list(2), vec![0, 4]);
        assert_eq!(list(3), vec![1, 5]);
        assert_eq!(list(4), Vec::<u32>::new());
        assert_eq!(list(5), vec![2]);
        assert!(lit.rooms[6..].iter().all(|r| r.lamps[0] == 0));
        // Every listed lamp is of the room it is listed in.
        for r in 1..6 {
            for i in list(r) {
                assert_eq!(lit.lamps[i as usize].cone[2] as usize, r);
            }
        }
        // The split tile: its two halves are the two rooms; past the lot and above the storey, unknown.
        assert_eq!(mask.room_of([3.2, 1.0, 1.2]), 2);
        assert_eq!(mask.room_of([3.8, 1.0, 1.8]), 3);
        assert_eq!(mask.room_of([7.5, 1.0, 1.0]), 3);
        assert_eq!(mask.room_of([9.0, 1.0, 1.0]), 0);
        assert_eq!(mask.room_of([1.0, 3.0, 1.0]), 0);
        // A floor lamp: 7.5 × 1.2 at night, / π, in the look's colour; range twice its 5 m; all round.
        let l = &lit.lamps[0];
        assert_eq!(l.pos, [1.5, 1.5, 1.5, 10.0]);
        assert!((f64::from(l.colour[0]) - 7.5 * 1.2 / PI).abs() < 1e-5);
        assert_eq!(l.cone[0], ALL_ROUND);
        assert!(lamp_at(l, [2.0, 0.0, 2.0], [0.0, 1.0, 0.0])[0] > 0.1);
        // The wall lamp's shade: the spherical Gaussian (inner at the outer), full along its way, a hundredth side-on.
        let w = &lit.lamps[1];
        assert!(w.cone[0] <= w.cone[1] + 1e-4 && w.cone[0] > -0.5);
        assert!((spot(w, [w.dir[0], w.dir[1], w.dir[2]]) - 1.0).abs() < 1e-6);
        let side = [w.dir[2], 0.0, -w.dir[0]];
        let n = (side[0] * side[0] + side[2] * side[2]).sqrt();
        assert!((spot(w, side.map(|v| v / n)) - 0.01).abs() < 1e-3);
        // Room 7's fill (2 tiles): 0.35 × (4 + 0.7) at night; range 4 + √2 · 1.4, twice.
        let f = &lit.lamps[2];
        assert!((f64::from(f.colour[0]) - 0.35 * 4.7 / PI).abs() < 1e-5);
        assert!((f64::from(f.pos[3]) - (4.0 + 2f64.sqrt() * 1.4) * 2.0).abs() < 1e-5);
        // Rooms' own light: room 3 (mask 2) has 1.2 + 1 of lamps over 15.5 tiles: wholly lamplit, the sky at 0.15.
        assert_eq!(lit.rooms[2].bounce, [1.0, 0.0, 0.0, 0.15]);
        // Room 7's fill counts as 0.3 of a lamp (`ROOM.fill`): bounce 0.3, the sky 1 - 0.85 · 0.3.
        let b = lit.rooms[5].bounce;
        assert!(
            (b[0] - 0.3).abs() < 1e-6 && (b[3] - (1.0 - 0.85 * 0.3)).abs() < 1e-6,
            "{b:?}"
        );
    }

    #[test]
    fn four_lights_and_switched_lamps_go_last() {
        // Lamp 10 switched off goes last; on Low only the first four light.
        let (lights, _, lit) = lit_world(false, &[10]);
        assert_eq!(lights.last().and_then(|l| l.lamp), Some(10));
        assert_eq!(lit.lit, 4);
        // Low's shade cone is the glTF one: inner 0°, outer 90°.
        let w = &lit.lamps[0];
        assert_eq!(w.cone[0], 1.0);
        assert!((spot(w, [w.dir[0], w.dir[1], w.dir[2]]) - 1.0).abs() < 1e-6);
        // On Low a light ends at its range: the fire's 4.5 m.
        assert_eq!(lit.lamps[2].pos[3], 4.5);
    }

    #[test]
    fn a_lamp_off_the_mask_crosses_into_every_room() {
        let (rooms, diagonals, _) = world();
        // The mask over columns 0..4 only: a lamp of room 5 stands where it knows nothing.
        let mask = LampRooms::mark((8, 6), &rooms, &diagonals, [0, 0, 4, 6], 0, &[0]);
        let l = [RoomLight {
            x: 5.5,
            y: 1.5,
            z: 1.5,
            room: 5,
            area: 12.5,
            fill: false,
            range: None,
            power: None,
            lamp: Some(1),
            always: false,
            dir: None,
            casts: false,
        }];
        let mut levels = Levels::new(night_exposure());
        levels.place(uses(&l, true));
        let night = Night {
            lamps: 1.0,
            exposure: 1.7,
            basement: false,
            town: false,
            many: true,
            off: false,
        };
        let lit = light(&l, &levels, &night, |_| false, &mask);
        assert_eq!(lit.crossing, 1);
        assert!(lit.rooms.iter().all(|r| r.lamps[0] == 1));
        // By day nothing lights, nor with `?diag=nolamps`, nor in the menus' town.
        let day = Night {
            lamps: 0.0,
            ..night
        };
        assert_eq!(light(&l, &levels, &day, |_| false, &mask).lit, 0);
        assert_eq!(
            light(&l, &levels, &Night { off: true, ..night }, |_| false, &mask).lit,
            0
        );
        assert_eq!(
            light(
                &l,
                &levels,
                &Night {
                    town: true,
                    ..night
                },
                |_| false,
                &mask
            )
            .lit,
            0
        );
        // A room without windows: lit by day too, as bright to the eye as at night.
        let dimmed = light(
            &l,
            &levels,
            &Night {
                exposure: 1.0,
                ..day
            },
            |r| r == 5,
            &mask,
        );
        assert!((f64::from(dimmed.lamps[0].colour[0]) - 1.7 * 7.5 / PI).abs() < 1e-5);
    }

    #[test]
    fn the_mask_texels_carry_their_place() {
        let (rooms, diagonals, _) = world();
        let mask = LampRooms::mark((8, 6), &rooms, &diagonals, [0, 0, 8, 6], 0, &[0]);
        let t = mask.texels();
        assert_eq!(t[..3], [[0, 0], [8, 6], [32768, 1]]);
        // Row 1 + 1 (z 1), column 3: the split tile.
        assert_eq!(t[2 * MASK_SIDE as usize + 3], [2, 3 | SPLIT | SPLIT_DN]);
    }

    /// On the machine's GPU, through the lot: a floor over two rooms side by side (no wall between them: only the
    /// mask keeps them apart) at 22 hours, a lamp in the left one half a metre from the line. The left room's floor
    /// by the lamp is lit; the right one's, as near, is to the pixel what it is with no lamp at all; with the mask
    /// gone (every fragment of no known room) the lamp lights both.
    #[test]
    fn on_the_gpu_a_lamp_lights_only_its_room() {
        use crate::frame::Diag;
        use crate::gpu::instances::flags;
        use crate::gpu::measure::tests::{picture, renderer};
        use crate::lot::{Camera, Light, Lot, Scene, Surface};
        use crate::pipelines::{How, Key, Layouts, Set};
        use client_base::render_types::Shading;
        let Some(mut renderer) = renderer(256, 128) else {
            return;
        };
        let layouts = Layouts::new(&renderer.gpu.device);
        let key = Key::new(&renderer.gpu, &renderer.quality.settings);
        let (set, fill) = Set::start(&renderer.gpu, &layouts, key, How::default());
        pollster::block_on(fill);
        let mut scene = Scene::default();
        let plain = scene.surface(Surface::plain(0.9, 0.0));
        let floor = scene.ground([4.0, 0.0, 2.0], 4.0, plain, [200, 200, 200, 255]);
        let mut m = [0.0; 16];
        (m[0], m[5], m[10], m[15]) = (1.0, 1.0, 1.0, 1.0);
        scene.place(floor, &m, flags::SHOWN);
        let gpu = &renderer.gpu;
        let mut lot =
            Lot::new(gpu, &layouts, &set, &scene, &[], [4.0, 0.0, 2.0], 6.0, 1024).expect("made");
        // Room 3 on x 0..4, room 5 on x 4..8, rows 0..4.
        let rooms: Vec<u16> = (0..32).map(|i| if i % 8 < 4 { 3 } else { 5 }).collect();
        let mask = LampRooms::mark((8, 4), &rooms, &[], [0, 0, 8, 4], 0, &[0]);
        let lamp = RoomLight {
            x: 3.5,
            y: 1.0,
            z: 2.0,
            room: 3,
            area: 16.0,
            fill: false,
            range: None,
            power: None,
            lamp: None,
            always: false,
            dir: None,
            casts: false,
        };
        let levels = Levels::new(night_exposure());
        let night = Night {
            lamps: 1.0,
            exposure: 1.7,
            basement: false,
            town: false,
            many: true,
            off: false,
        };
        let camera = Camera {
            eye: [4.0, 9.0, 2.01],
            target: [4.0, 0.0, 2.0],
            fov: 0.9,
            near: 0.3,
            far: 100.0,
        };
        let light = Light {
            minute: 22.0 * 60.0,
            shading: Shading::Classic,
            diag: Diag::default(),
        };
        let mut shot = |lot: &mut Lot, lit: &Lit, rooms: &LampRooms| {
            lot.set_rooms(&renderer.gpu, rooms);
            lot.set_lamps(&renderer.gpu, lit);
            renderer.gate.scene_changed();
            renderer.frame(16.0, 0.0, |frame| {
                lot.draw(frame, &camera, &light, (256, 128))
            });
            picture(&renderer)
        };
        let dark = shot(&mut lot, &light_none(), &mask);
        let lit = super::light(
            std::slice::from_ref(&lamp),
            &levels,
            &night,
            |_| false,
            &mask,
        );
        assert_eq!((lit.lit, lit.crossing), (1, 0));
        let one = shot(&mut lot, &lit, &mask);
        let unmasked = shot(&mut lot, &lit, &LampRooms::default());
        // The floor's middle row; the line between the rooms (x = 4) at the picture's middle column.
        let at = |p: &[u8], x: usize| p[(64 * 256 + x) * 4 + 1];
        let (left, right) = (128 - 12, 128 + 12);
        assert!(
            at(&one, left) > at(&dark, left) + 20,
            "{} / {}",
            at(&one, left),
            at(&dark, left)
        );
        assert_eq!(
            at(&one, right),
            at(&dark, right),
            "the lamp lights the next room"
        );
        assert!(at(&unmasked, right) > at(&dark, right) + 20);
        // Every pixel right of the line on the masked rows (z 0..4: the floor past them is of no known room, lit by
        // every lamp as today) is the dark picture's.
        for y in 38..90 {
            for x in 136..256 {
                let i = (y * 256 + x) * 4;
                assert_eq!(one[i..i + 3], dark[i..i + 3], "({x}, {y})");
            }
        }
    }

    /// The lamps' cost on the machine's GPU (run by hand: `cargo test -p client-render --lib --release lamps::tests::
    /// lamp_cost -- --ignored --nocapture`): a floor filling a 1920 × 1080 picture, all one room, at 21 hours, with 0
    /// to 32 lamps in the room (each lights the whole floor: the worst case, every fragment loops every lamp). Prints
    /// the main pass' median GPU time a count.
    #[test]
    #[ignore]
    fn lamp_cost() {
        use crate::frame::Diag;
        use crate::gpu::instances::flags;
        use crate::gpu::measure::tests::renderer;
        use crate::lot::{Camera, Light, Lot, Scene, Surface};
        use crate::pipelines::{How, Key, Layouts, Set};
        use client_base::render_types::Shading;
        let (w, h) = (1920, 1080);
        let Some(mut renderer) = renderer(w, h) else {
            return;
        };
        renderer.measure_gpu(true);
        let layouts = Layouts::new(&renderer.gpu.device);
        let key = Key::new(&renderer.gpu, &renderer.quality.settings);
        let (set, fill) = Set::start(&renderer.gpu, &layouts, key, How::default());
        pollster::block_on(fill);
        let mut scene = Scene::default();
        let plain = scene.surface(Surface::plain(0.6, 0.0));
        let floor = scene.ground([16.0, 0.0, 16.0], 16.0, plain, [200, 200, 200, 255]);
        let mut m = [0.0; 16];
        (m[0], m[5], m[10], m[15]) = (1.0, 1.0, 1.0, 1.0);
        scene.place(floor, &m, flags::SHOWN);
        let gpu = &renderer.gpu;
        let mut lot = Lot::new(
            gpu,
            &layouts,
            &set,
            &scene,
            &[],
            [16.0, 0.0, 16.0],
            24.0,
            2048,
        )
        .expect("made");
        let rooms = vec![3u16; 32 * 32];
        let mask = LampRooms::mark((32, 32), &rooms, &[], [0, 0, 32, 32], 0, &[0]);
        lot.set_rooms(&renderer.gpu, &mask);
        let camera = Camera {
            eye: [16.0, 14.0, 16.01],
            target: [16.0, 0.0, 16.0],
            fov: 1.2,
            near: 0.3,
            far: 100.0,
        };
        let night = Night {
            lamps: 1.0,
            exposure: 1.7,
            basement: false,
            town: false,
            many: true,
            off: false,
        };
        for n in [0usize, 1, 4, 8, 16, 32] {
            let lights: Vec<RoomLight> = (0..n)
                .map(|i| RoomLight {
                    x: 4.0 + (i % 6) as f64 * 4.8,
                    y: 1.5,
                    z: 4.0 + (i / 6) as f64 * 4.8,
                    room: 3,
                    area: 30.0,
                    fill: false,
                    range: Some(7.0),
                    power: None,
                    lamp: None,
                    always: false,
                    dir: None,
                    casts: false,
                })
                .collect();
            let mut levels = Levels::new(night_exposure());
            levels.place(uses(&lights, true));
            let lit = super::light(&lights, &levels, &night, |_| false, &mask);
            assert_eq!(lit.lit as usize, n);
            lot.set_lamps(&renderer.gpu, &lit);
            let mut times = Vec::new();
            for f in 0..90 {
                renderer.gate.scene_changed();
                let light = Light {
                    minute: 21.0 * 60.0 + f64::from(f) * 0.01,
                    shading: Shading::Soft,
                    diag: Diag::default(),
                };
                renderer.frame(f64::from(f) * 16.0, 0.0, |frame| {
                    lot.draw(frame, &camera, &light, (w, h))
                });
                let _ = renderer
                    .gpu
                    .device
                    .poll(wgpu::PollType::wait_indefinitely());
                renderer.timing.collect();
                if f >= 30
                    && let Some((_, ms)) =
                        renderer.timing.passes().iter().find(|(p, _)| *p == "main")
                {
                    times.push(*ms);
                }
            }
            times.sort_by(f64::total_cmp);
            let median = times.get(times.len() / 2).copied().unwrap_or(f64::NAN);
            println!(
                "lamps {n:2}: main pass {median:.3} ms (median of {})",
                times.len()
            );
        }
    }

    /// No lamps (the rows' defaults).
    fn light_none() -> Lit {
        Lit {
            rooms: vec![RoomRow::default(); ROOMS],
            ..Lit::default()
        }
    }
}
