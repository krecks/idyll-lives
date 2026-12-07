//! The house: a port of web/src/render/shared/house.ts, slanted.ts and windowless.ts (S-01).
//!
//! Dresses the viewed lot's structure like a family home (siding or brick outside, wallpaper inside, posts, plinth,
//! trims, windows, doors, per-room floors, contact shadows, gable or hip roofs), the street's neighbours as dressed
//! boxes (`silhouettes`) and every house's far versions (`far_house`, `far_look`). Engine-neutral: `HousePlanner`
//! writes each mesh's geometry (`Geo`) with what it is drawn with (`HousePart`), and the renderer uploads it.
//!
//! Split by what the TS file holds: this file the types, the looks and the small rules; `boards` the trim boards and
//! eased tops; `roof` the roofs and gutters; `planner` `build` (the viewed lot's house, its doors and windows);
//! `street` the far versions and the neighbours' silhouettes.

mod boards;
mod planner;
mod roof;
pub mod slanted;
mod street;
pub mod windowless;

#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::hash::Hash;
use std::sync::LazyLock;

use client_base::content_types_a::LightAim;
use client_base::content_types_b::{
    DoorStyleDef, FLOOR_FINISHES, FloorCoveringDef, Panes, RoofColorDef, RoofShape, RoofStyleDef,
    Shutters, WallCoveringDef, WallFinish, WindowStyleDef,
};
use client_base::js;
use client_base::lens::{WALL_HALF, WALL_HEIGHT};
use client_base::noise::hash;
use client_base::protocol_build::Axis;
use client_base::protocol_world::{PorchInfo, PorchPieceInfo, WorldStructure};
use client_base::render_types::ViewRect;
use client_base::storeys::{StoreyLayout, object_centre, storey_of_row, storey_row};
use serde_json::json;

use crate::geometry::{Geo, LOOK, V3};
use crate::tune::tuned;

pub use planner::HousePlanner;
pub use roof::{Gutters, add_roof};
pub use slanted::P2;

/// A pattern over a surface's texture (the material libraries' `SurfacePattern`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SurfacePattern {
    Stripes,
    Whitewash,
}

/// What a house mesh is drawn with: a surface (manifest key, vertex-coloured), a room's clear glass (0: outdoors;
/// `GLASS_OUT`: looked out through), the contact shadows, or a neighbour's panes (lit or dark).
#[derive(Clone, Debug, PartialEq)]
pub enum HouseSurface {
    Surface {
        key: String,
        pattern: Option<SurfacePattern>,
    },
    Glass {
        room: f64,
    },
    ContactShadow,
    NeighbourGlass {
        lit: bool,
    },
}

impl HouseSurface {
    fn of(key: &str, pattern: Option<SurfacePattern>) -> HouseSurface {
        HouseSurface::Surface {
            key: key.to_string(),
            pattern,
        }
    }
    /// A surface's manifest key (none for glass and shadows).
    pub fn key(&self) -> Option<&str> {
        match self {
            HouseSurface::Surface { key, .. } => Some(key),
            _ => None,
        }
    }
}

/// One mesh of a house: its geometry and name, what it's drawn with, and how. Empty ones are listed too.
#[derive(Clone)]
pub struct HousePart {
    pub geo: Geo,
    pub name: String,
    pub surface: HouseSurface,
    /// It follows the cutaway.
    pub cut: bool,
    /// It casts the sun's shadows.
    pub cast: bool,
    /// A roof or a gable: drawn only with walls up.
    pub roof: bool,
    /// Only the sun's shadow map sees it.
    pub shadow_only: bool,
    /// See-through glass: drawn after the other blended surfaces.
    pub glass: bool,
}

pub const WALL_STUB: f64 = 0.35;
/// Half wall thickness (sim-core WALL_THICKNESS / 2).
const T: f64 = WALL_HALF;
/// How far a post's face against a wall sits inside it (m).
const INSIDE: f64 = 0.002;
const DOOR_HEIGHT: f64 = 2.1;
const PLINTH: f64 = 0.32;
/// Window opening (sim-core `WINDOW_SILL` / `WINDOW_HEAD`).
const SILL: f64 = 0.9;
const HEAD: f64 = 2.1;
const WIN_INSET: f64 = 0.12;
/// Height of a half wall (`form` 1).
pub const HALF_WALL_HEIGHT: f64 = 1.05;
const OVERHANG: f64 = 0.4;
const ROOF_THICKNESS: f64 = 0.14;
/// `Math.tan(deg * Math.PI / 180)`, as the TS writes a pitch; by `libm`, so the same on every platform and in the wasm.
/// `Math.tan(deg * Math.PI / 180)`, as the TS writes a pitch.
fn tan_deg(deg: f64) -> f64 {
    libm::tan(deg * std::f64::consts::PI / 180.0)
}
/// The pitch of a roof without a style of its own: 34°.
static PITCH: LazyLock<f64> = LazyLock::new(|| tan_deg(34.0));
fn pitch() -> f64 {
    *PITCH
}

/// Asset keys of the surfaces used; all are swappable through the manifest.
pub mod materials {
    pub const SIDING: &str = "material.wall.siding";
    pub const BRICK: &str = "material.wall.brick";
    pub const INTERIOR: &str = "material.wall.interior";
    pub const STONE: &str = "material.wall.stone";
    pub const TRIM: &str = "material.trim";
    pub const ROOF: &str = "material.roof";
    pub const GLASS: &str = "material.window";
    pub const GLASS_INNER: &str = "material.window.inner";
    /// See-through glazing of the viewed house.
    pub const CLEAR_GLASS: &str = "material.window.clear";
    pub const FLOOR_WOOD: &str = "material.floor.wood";
    pub const FLOOR_TILE: &str = "material.floor.tile";
    pub const FLOOR_CARPET: &str = "material.floor.carpet";
    pub const PLASTER: &str = "material.wall";
    pub const PANELLING: &str = "material.finish.wood";
}
use materials as m;

/// The wall-covering finishes in `FINISH_MATERIALS`' order (the TS object's keys).
const FINISHES: [WallFinish; 7] = [
    WallFinish::Plaster,
    WallFinish::Wallpaper,
    WallFinish::Siding,
    WallFinish::Brick,
    WallFinish::Wood,
    WallFinish::Stone,
    WallFinish::Tile,
];

fn finish_index(f: WallFinish) -> usize {
    FINISHES
        .iter()
        .position(|x| *x == f)
        .expect("every finish is listed")
}

/// The name a wall finish has in content (`walls-<finish>`).
fn finish_name(f: WallFinish) -> &'static str {
    match f {
        WallFinish::Plaster => "plaster",
        WallFinish::Wallpaper => "wallpaper",
        WallFinish::Siding => "siding",
        WallFinish::Brick => "brick",
        WallFinish::Wood => "wood",
        WallFinish::Stone => "stone",
        WallFinish::Tile => "tile",
    }
}

/// The surface of each wall-covering finish.
pub fn finish_material(f: WallFinish) -> &'static str {
    match f {
        WallFinish::Plaster => m::PLASTER,
        WallFinish::Wallpaper => m::INTERIOR,
        WallFinish::Siding => m::SIDING,
        WallFinish::Brick => m::BRICK,
        WallFinish::Wood => m::PANELLING,
        WallFinish::Stone => m::STONE,
        WallFinish::Tile => m::FLOOR_TILE,
    }
}

/// The surface of each floor-covering finish: the first five the house's own surfaces, the rest a texture set each.
pub fn floor_material(finish: &str) -> Option<String> {
    Some(match finish {
        "wood" | "whitewash" => m::FLOOR_WOOD.to_string(),
        "tile" => m::FLOOR_TILE.to_string(),
        "carpet" => m::FLOOR_CARPET.to_string(),
        "stone" => m::STONE.to_string(),
        f if FLOOR_FINISHES.contains(&f) => format!("material.floor.{f}"),
        _ => return None,
    })
}

/// The names of the floor meshes of the first finishes (the rest: `floors-<finish>`).
fn floor_part(finish: &str) -> String {
    match finish {
        "wood" => "floors".into(),
        "whitewash" => "floorsWhitewashed".into(),
        "tile" => "floorsTiled".into(),
        "carpet" => "floorsCarpet".into(),
        "stone" => "floorsStone".into(),
        f => format!("floors-{f}"),
    }
}

/// The finishes drawn with a pattern over their surface (wall and floor finishes alike).
fn finish_pattern(finish: &str) -> Option<SurfacePattern> {
    match finish {
        "wallpaper" => Some(SurfacePattern::Stripes),
        "whitewash" => Some(SurfacePattern::Whitewash),
        _ => None,
    }
}

/// The surface (and its pattern) a wall or floor covering of `finish` is drawn with; None for a finish there isn't.
pub fn covering_surface(wall: bool, finish: &str) -> Option<(String, Option<SurfacePattern>)> {
    let key = if wall {
        FINISHES
            .iter()
            .find(|f| finish_name(**f) == finish)
            .map(|f| finish_material(*f).to_string())
    } else {
        floor_material(finish)
    }?;
    Some((key, finish_pattern(finish)))
}

/// What each textured surface makes of a vertex colour from far off (linear light, a channel each).
fn surface_tone(key: &str) -> Option<V3> {
    Some(match key {
        m::SIDING => [0.6805, 0.6805, 0.6805],
        m::BRICK => [0.1525, 0.0969, 0.0793],
        m::ROOF => [0.6002, 0.6002, 0.6002],
        m::STONE => [0.2523, 0.1815, 0.1097],
        m::PLASTER => [0.7245, 0.6978, 0.6462],
        m::INTERIOR => [0.7495, 0.7495, 0.7495],
        m::PANELLING => [0.8002, 0.8002, 0.8002],
        m::FLOOR_TILE => [0.692, 0.6303, 0.5662],
        "material.sidewalk" => [0.5711, 0.5488, 0.5055],
        _ => return None,
    })
}

fn to_linear(v: f64) -> f64 {
    if v <= 0.04045 {
        v / 12.92
    } else {
        client_base::pmath::pow((v + 0.055) / 1.055, 2.4)
    }
}
fn to_srgb(v: f64) -> f64 {
    if v <= 0.0031308 {
        v * 12.92
    } else {
        1.055 * client_base::pmath::pow(v, 1.0 / 2.4) - 0.055
    }
}

/// A `#rrggbb` colour's three bytes (`parseInt(hex.slice(1), 16)`).
fn rgb(hex: &str) -> [f64; 3] {
    let v = js::to_int32(js::parse_int(hex.get(1..).unwrap_or(""), 16));
    [
        ((v >> 16) & 255) as f64,
        ((v >> 8) & 255) as f64,
        (v & 255) as f64,
    ]
}

fn hex_of(c: [f64; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0] as u8, c[1] as u8, c[2] as u8)
}

/// The colour (sRGB hex) that shows on surface `on` (none: the plain finish) as `hex` shows on surface `key`.
pub fn as_drawn(hex: &str, key: &str, on: Option<&str>) -> String {
    let from = surface_tone(key).unwrap_or([1.0; 3]);
    let to = on.and_then(surface_tone).unwrap_or([1.0; 3]);
    let v = rgb(hex);
    let c: Vec<f64> = (0..3)
        .map(|i| js::round(1f64.min(to_srgb((to_linear(v[i] / 255.0) * from[i]) / to[i])) * 255.0))
        .collect();
    hex_of([c[0], c[1], c[2]])
}

/// A hex colour scaled in brightness (sRGB), for panel details.
fn shade(hex: &str, k: f64) -> String {
    let v = rgb(hex);
    hex_of(v.map(|x| 0f64.max(255f64.min(js::round(x * k)))))
}

/// How far a covering preview lies off the surface it covers (m).
const PROUD: f64 = 0.004;

/// Build-mode looks from content: wall coverings, floors, door, window and roof styles (indices as in the structure).
#[derive(Clone, Debug, Default)]
pub struct HouseLooks {
    pub coverings: Vec<WallCoveringDef>,
    pub floors: Vec<FloorCoveringDef>,
    pub doors: Vec<DoorStyleDef>,
    pub windows: Vec<WindowStyleDef>,
    pub roofs: Option<Vec<RoofStyleDef>>,
    pub roof_colors: Option<Vec<RoofColorDef>>,
}

/// Pitch of a flat roof (just enough to draw it as a very low hip over diagonal outlines).
const FLAT_PITCH: f64 = 0.03;

/// A window's opening and dressing. `shutters` None: as the house's style has them.
#[derive(Clone, Debug)]
struct WindowSpec {
    panes: Panes,
    sill: f64,
    head: f64,
    inset: f64,
    shutters: Option<bool>,
}

impl WindowSpec {
    fn classic() -> WindowSpec {
        WindowSpec {
            panes: Panes::Cross,
            sill: SILL,
            head: HEAD,
            inset: WIN_INSET,
            shutters: None,
        }
    }
    fn of(def: &WindowStyleDef) -> WindowSpec {
        WindowSpec {
            panes: def.panes,
            sill: def.sill,
            head: def.head,
            inset: def.inset,
            shutters: match &def.shutters {
                Shutters::Flag(b) => Some(*b),
                Shutters::House(_) => None,
            },
        }
    }
    fn shuttered(&self, scheme: &Scheme) -> bool {
        self.shutters.unwrap_or(scheme.shutters)
    }
}

/// Natural oak, for an oak leaf without a colour of its own.
const OAK: &str = "#D4B48A";
/// A door leaf's thickness (m).
const LEAF_T: f64 = 0.045;
/// A single door's leaf is as wide as its opening (m).
const FILL: f64 = 1.0 - 2.0 * T - 0.03;
/// A leaf that would open less than this much of its quarter turn slides into the wall instead.
const SLIDE_BELOW: f64 = 2.0 / 3.0;
/// How much of a leaf slid into the wall still shows at the jamb (m).
const POCKET_SHOW: f64 = 0.02;

// Colour schemes (sRGB) chosen per house from its position.
const SIDING: [&str; 8] = [
    "#ECE6D8", "#C9D8C4", "#BCD0E0", "#EADBA8", "#D9C6B2", "#F4F2EC", "#A9BBA8", "#E6C9B8",
];
const BRICK: [&str; 3] = ["#FFFFFF", "#E8D8CC", "#D6C2B4"];
const ACCENT: [&str; 6] = [
    "#3E5A4A", "#2F4058", "#7A3B34", "#4A4A4A", "#5B6E86", "#6E5A3E",
];
/// The front door (and shutters) of about one house in twelve.
const LOUD: [&str; 6] = [
    "#E8457A", "#F2B51D", "#3FA7D6", "#7BC950", "#9B5DE5", "#FF7A3D",
];
const ROOF: [&str; 6] = [
    "#5C626A", "#6B4A3A", "#8C4E3C", "#4F5A4C", "#3E4148", "#7A6A5A",
];
const TRIM: &str = "#F7F5F0";

/// How the house is toned (`?tune=house.…` on the dev server).
pub struct HouseLook {
    pub cap: String,
    pub floor_wall: f64,
    pub floor_reach: f64,
    pub floor_mid: f64,
    pub floor_wear: f64,
    pub floor_wear_reach: f64,
    pub floor_vary: f64,
    pub floor_warm: f64,
    pub wall_foot: f64,
    pub wall_foot_reach: f64,
    pub wall_corner: f64,
    pub wall_corner_reach: f64,
    pub wall_vary: f64,
    pub roof_cap: f64,
    pub roof_valley: f64,
}

// pin:HOUSE_LOOK begin
pub static HOUSE_LOOK: LazyLock<HouseLook> = LazyLock::new(|| {
    let base = json!({
        "cap": "#8D877E", "floorWall": 0.34, "floorReach": 1.6, "floorMid": 0.95, "floorWear": 1, "floorWearReach": 1.7,
        "floorVary": 0.07, "floorWarm": 0.2, "wallFoot": 0.24, "wallFootReach": 1.3, "wallCorner": 0.28,
        "wallCornerReach": 0.9, "wallVary": 0.06, "roofCap": 0.95, "roofValley": 0.8
    });
    let v = tuned("house", &base);
    let n = |k: &str| v[k].as_f64().unwrap_or(f64::NAN);
    HouseLook {
        cap: v["cap"].as_str().unwrap_or("#8D877E").to_string(),
        floor_wall: n("floorWall"),
        floor_reach: n("floorReach"),
        floor_mid: n("floorMid"),
        floor_wear: n("floorWear"),
        floor_wear_reach: n("floorWearReach"),
        floor_vary: n("floorVary"),
        floor_warm: n("floorWarm"),
        wall_foot: n("wallFoot"),
        wall_foot_reach: n("wallFootReach"),
        wall_corner: n("wallCorner"),
        wall_corner_reach: n("wallCornerReach"),
        wall_vary: n("wallVary"),
        roof_cap: n("roofCap"),
        roof_valley: n("roofValley"),
    }
});
// pin:HOUSE_LOOK end

/// `boards`: the boards of a room nobody has laid a floor in (`?tune=floor.boards:…`).
static FLOOR_BOARDS: LazyLock<String> = LazyLock::new(|| {
    let base = json!({ "boards": "#C5D2EA" });
    tuned("floor", &base)["boards"]
        .as_str()
        .unwrap_or("#C5D2EA")
        .to_string()
});

/// A tone (a share of the light reflected, linear) as the vertex colour's multiplier (sRGB).
fn tone_tint(lin: f64, warm: f64) -> V3 {
    let l = 1f64.min(0f64.max(lin));
    let v = |k: f64| client_base::pmath::pow(l, k / 2.2);
    [v(1.0 - warm), v(1.0), v(1.0 + warm * 1.3)]
}

/// The distance from `(px, pz)` to the segment `a`..`b`.
fn segment_distance(px: f64, pz: f64, ax: f64, az: f64, bx: f64, bz: f64) -> f64 {
    let (dx, dz) = (bx - ax, bz - az);
    let len2 = dx * dx + dz * dz;
    let t = 1f64
        .min(0f64.max(((px - ax) * dx + (pz - az) * dz) / if len2 == 0.0 { 1.0 } else { len2 }));
    client_base::pmath::hypot(px - ax - dx * t, pz - az - dz * t)
}

/// What a room is for (its automatic floor and wall look).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RoomKind {
    Living,
    Bedroom,
    Bath,
    Kitchen,
}

fn room_walls(kind: RoomKind) -> &'static [&'static str] {
    match kind {
        RoomKind::Living => &["#EFE3D3", "#E6DECF", "#EAE2D8", "#DCE3E6"],
        RoomKind::Bedroom => &["#D8E2D0", "#DCD6E6", "#E6D4C8", "#D2DDE8"],
        RoomKind::Bath => &["#DCE8EC", "#E6EEF0", "#E8E4F0"],
        RoomKind::Kitchen => &["#F2E6CF", "#EFE8D6", "#E8EDDE"],
    }
}
const CARPET: [&str; 5] = ["#B8AE9C", "#9FAAB8", "#B49C8C", "#A8B29A", "#C4B4A8"];
/// Curtain colours seen through neighbours' windows.
const CURTAINS: [&str; 6] = [
    "#F2EDE0", "#E8D9B8", "#C9D6E2", "#E2C4BE", "#F4F1EA", "#E6E0C8",
];
/// Wall height of a garage (lower than the house).
pub const GARAGE_HEIGHT: f64 = 2.5;
/// How high a porch's posts reach, its canopy's eaves.
const PORCH_TOP: f64 = 2.34;

const BATH: [&str; 3] = ["toilet", "shower", "bathtub"];
const KITCHEN: [&str; 5] = ["fridge", "sink", "stove", "counter", "diningTable"];
const BEDROOM: [&str; 1] = ["bed"];
const LIVING: [&str; 6] = [
    "sofa",
    "tv",
    "armchair",
    "bookshelf",
    "computerDesk",
    "piano",
];

/// The furniture that says what a room is for, by kind (`bath`, `kitchen`, `bedroom`, `living`).
pub const ROOM_FURNITURE: [(&str, &[&str]); 4] = [
    ("bath", &BATH),
    ("kitchen", &KITCHEN),
    ("bedroom", &BEDROOM),
    ("living", &LIVING),
];

fn room_kind_def(def: &str) -> bool {
    BATH.contains(&def) || KITCHEN.contains(&def) || BEDROOM.contains(&def) || LIVING.contains(&def)
}

/// A light of the viewed house (`place_lights`).
#[derive(Clone, Debug, PartialEq)]
pub struct RoomLight {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    /// The room it lights (0 outdoors).
    pub room: f64,
    /// Indoor area in tiles of the room it lights.
    pub area: f64,
    /// A lamp the household bought (true), or the dim fill of a room without one.
    pub lamp_kind: bool,
    pub range: Option<f64>,
    pub power: Option<f64>,
    /// A lamp with a switch (or a fire, or one that follows a use): its object id.
    pub lamp: Option<f64>,
    /// Lit as bright by day as at night.
    pub always: bool,
    /// Where its shade sends the light: a unit direction (none: all round).
    pub dir: Option<V3>,
    /// It can cast shadows (`lamp_casts`).
    pub casts: bool,
}

/// The "room" of the pane a room looks out at the garden through: it never glows.
pub const GLASS_OUT: f64 = -1.0;

/// What a lamp object gives (content `light`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LampLight {
    pub range: Option<f64>,
    pub intensity: Option<f64>,
    pub height: Option<f64>,
    pub at: Option<[f64; 2]>,
    /// False: no switch, lit every night.
    pub switch: Option<bool>,
    pub fire: bool,
    /// Lit only while someone does one of these animations at it (present: it follows a use).
    pub while_: Option<Vec<String>>,
    pub aim: Option<LightAim>,
}

/// Whether a lamp can cast shadows: one that lights the room below or round it (not a fire, a light that follows a
/// use, nor a lamp aimed up).
pub fn lamp_casts(light: &LampLight) -> bool {
    light.while_.is_none() && !light.fire && light.aim != Some(LightAim::Up)
}

/// Below the ceiling (m) where an uplighter's light comes off it, and how much further it reaches from there.
const BOUNCE_DROP: f64 = 0.3;
const BOUNCE_REACH: f64 = 1.5;
/// A wall light aimed `out`: away from its wall and down.
const OUT_FORWARD: f64 = 0.85;
const OUT_DOWN: f64 = -0.53;

/// Per room: indoor area in tiles and the sums of tile centres (x, z) weighted by area, in the order rooms were met.
pub type RoomTiles = Vec<(f64, RoomTile)>;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RoomTile {
    pub n: f64,
    pub sx: f64,
    pub sz: f64,
}

fn by(a: f64, b: f64) -> std::cmp::Ordering {
    a.partial_cmp(&b).unwrap_or(std::cmp::Ordering::Equal)
}

/// The lights of the viewed house: every lamp, and a dim fill from the ceiling of each room without one; each room's
/// first light before any room's second (the biggest rooms' first). `in_view`: whether a lot tile is the viewed house's.
pub fn place_lights(
    world: &WorldStructure,
    in_view: &dyn Fn(f64, f64) -> bool,
    rooms: &RoomTiles,
    light_of: &dyn Fn(&str) -> Option<LampLight>,
) -> Vec<RoomLight> {
    let w = world.width;
    let room_at = |x: f64, z: f64| -> f64 {
        if x >= 0.0 && z >= 0.0 && x < w && z < world.depth {
            world.rooms.get((z * w + x) as usize).copied().unwrap_or(0) as f64
        } else {
            0.0
        }
    };
    struct Lamp {
        x: f64,
        z: f64,
        lift: f64,
        room: f64,
        light: LampLight,
        id: f64,
        facing: [f64; 2],
    }
    let mut lamps: Vec<Lamp> = Vec::new();
    for o in &world.objects {
        let light = if in_view(o.x, o.z) {
            light_of(&o.def)
        } else {
            None
        };
        let Some(light) = light else { continue };
        let (x, z) = object_centre(o.x, o.z, o.w, o.d, o.offset);
        let [ax, az] = light.at.unwrap_or([0.0, 0.0]);
        let yaw = (o.rot * std::f64::consts::PI) / 2.0
            + (o.turn.unwrap_or(0.0) * std::f64::consts::PI) / 180.0;
        let (c, s) = (client_base::pmath::cos(yaw), client_base::pmath::sin(yaw));
        lamps.push(Lamp {
            x: x + ax * c + az * s,
            z: z - ax * s + az * c,
            lift: o.lift.unwrap_or(0.0),
            room: room_at(o.x, o.z),
            light,
            id: o.id,
            facing: [s, c],
        });
    }
    let area_of = |r: f64| {
        rooms
            .iter()
            .find(|(k, _)| *k == r)
            .map_or(0.0, |(_, t)| t.n)
    };
    let mut lights: Vec<RoomLight> = Vec::new();
    for l in &lamps {
        let y = l.lift + l.light.height.unwrap_or(1.55);
        let (y, dir, range) = match l.light.aim {
            Some(LightAim::Down) => (y, Some([0.0, -1.0, 0.0]), l.light.range),
            Some(LightAim::Up) => (y, Some([0.0, 1.0, 0.0]), l.light.range),
            Some(LightAim::Out) => (
                y,
                Some([
                    l.facing[0] * OUT_FORWARD,
                    OUT_DOWN,
                    l.facing[1] * OUT_FORWARD,
                ]),
                l.light.range,
            ),
            Some(LightAim::Ceiling) => (
                y.max(WALL_HEIGHT - BOUNCE_DROP),
                None,
                Some(l.light.range.unwrap_or(4.5) + BOUNCE_REACH),
            ),
            None => (y, None, l.light.range),
        };
        let follows = l.light.while_.is_some();
        lights.push(RoomLight {
            x: l.x,
            y,
            z: l.z,
            room: l.room,
            area: area_of(l.room),
            lamp_kind: true,
            range,
            power: l.light.intensity,
            lamp: if l.light.switch == Some(false) && !follows {
                None
            } else {
                Some(l.id)
            },
            always: follows,
            dir,
            casts: lamp_casts(&l.light),
        });
    }
    for (r, t) in rooms {
        if lamps
            .iter()
            .any(|l| l.room == *r && l.light.while_.is_none())
        {
            continue;
        }
        lights.push(RoomLight {
            x: t.sx / t.n,
            y: 2.45,
            z: t.sz / t.n,
            room: *r,
            area: t.n,
            lamp_kind: false,
            range: None,
            power: None,
            lamp: None,
            always: false,
            dir: None,
            casts: false,
        });
    }
    let mut counts: HashMap<i64, f64> = HashMap::new();
    let mut keyed: Vec<(f64, RoomLight)> = lights
        .into_iter()
        .map(|l| {
            let c = counts.entry(l.room as i64).or_insert(0.0);
            let k = *c;
            *c += 1.0;
            (k, l)
        })
        .collect();
    keyed.sort_by(|a, b| by(a.0, b.0).then(by(b.1.area, a.1.area)));
    keyed.into_iter().map(|(_, l)| l).collect()
}

/// How a storey is built (`HousePlanner::build`); the ground storey needs none of it.
#[derive(Default)]
pub struct StoreyBuild<'a> {
    /// Above the ground: no stone base, no garden.
    pub upper: bool,
    /// The basement (with `upper`): faced in stone all the way up.
    pub basement: bool,
    /// Tiles with a room upstairs (no roof over them here).
    pub covered: Option<&'a dyn Fn(f64, f64) -> bool>,
    /// Stairwell tiles (`z * width + x`): open to the storey below, so no floor.
    pub holes: Option<&'a [i64]>,
    /// Landings at the top of the stairs (same keys).
    pub landings: Option<&'a [i64]>,
    /// Build mode's preview: walls, doors and windows only, uncut.
    pub preview: bool,
    /// A preview's walls, openings and diagonal walls already standing: not drawn, but looked up like its own.
    pub standing: Option<Standing<'a>>,
}

/// `Pick<WorldStructure, 'walls' | 'openings' | 'diagonals'>`.
#[derive(Clone, Copy)]
pub struct Standing<'a> {
    pub walls: &'a [client_base::protocol_build::WallEdge],
    pub openings: &'a [client_base::protocol_build::Opening],
    pub diagonals: &'a [client_base::protocol_build::DiagonalWall],
}

pub struct HousePlan {
    /// Its meshes, in the order they're drawn.
    pub parts: Vec<HousePart>,
    /// Indoor rooms of the viewed lot: tiles and their centre sums (for `place_lights`).
    pub rooms: RoomTiles,
    /// Garden dressing: shrubs along the foundation and trees on open lawn (x, z, scale, yaw).
    pub shrubs: Vec<[f64; 4]>,
    pub trees: Vec<[f64; 4]>,
    pub surfaces: HouseSurfaces,
    /// Door leaves, every one of them.
    pub doors: Vec<DoorPlan>,
}

impl HousePlan {
    /// The first part named `name`.
    pub fn part(&self, name: &str) -> Option<&HousePart> {
        self.parts.iter().find(|p| p.name == name)
    }
}

/// A doorway's wall: along x, along z, or a diagonal (its unit direction, x and z).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DoorAxis {
    H,
    V,
    Slant(P2),
}

/// A door leaf that swings as planned: its parts (trim, wood, glass; empty ones too) and the point they turn about.
pub struct DoorPlan {
    pub parts: Vec<HousePart>,
    pub pivot: [f64; 2],
    /// The middle of its doorway.
    pub centre: [f64; 2],
    pub axis: DoorAxis,
    /// Turn about y that shuts it, and how much of it back it swings open.
    pub close: f64,
    pub opens: f64,
    /// A front door (outdoors on one side).
    pub front: bool,
    /// A leaf that slides into the wall instead: how far, open.
    pub slide: Option<[f64; 2]>,
}

/// Where coverings lie in the viewed house, for Build mode's previews: each wall face (`axis:x:z:side`) and each floor
/// tile (`x:z`), a hair proud of the real surface, in the order first met.
#[derive(Default)]
pub struct HouseSurfaces {
    pub faces: Vec<(String, Geo)>,
    pub floors: Vec<(String, Geo)>,
}

/// A neighbouring house drawn as a dressed box (see `HousePlanner::silhouettes`).
#[derive(Clone, Default)]
pub struct SilhouetteSpec<'a> {
    /// Wall bounding box (grid lines).
    pub x0: f64,
    pub z0: f64,
    pub x1: f64,
    pub z1: f64,
    /// Origin of the house's lot: its look is chosen from it.
    pub lot: [f64; 2],
    /// The player's house in the menus' town.
    pub home: bool,
    /// Only what the game doesn't draw of it (the viewed lot's): its garage and its porch.
    pub dressing_only: bool,
    /// The street side: the outward normal (x, z) of the wall that faces the street.
    pub front: [f64; 2],
    /// Centre of the front door along the front wall, if known.
    pub door: Option<f64>,
    /// The porches over its doors (`porch_doors`).
    pub porches: Option<Vec<PorchInfo>>,
    /// The porch pieces on its lot.
    pub pieces: Option<Vec<PorchPieceInfo>>,
    /// The viewed lot's: whether a wall stands on a ground-storey edge.
    pub walled: Option<&'a dyn Fn(Axis, f64, f64) -> bool>,
    /// Garage beside the house (wall centre lines) and, for one the player built, its door's outward normal.
    pub garage: Option<GarageSpec>,
    /// The roof the player chose (`PlotInfo.roof`).
    pub roof: Option<[f64; 2]>,
    /// The wall covering most of its outside wears (0 or absent: its own look).
    pub cover: Option<f64>,
    /// Storeys the house has (absent: one).
    pub storeys: Option<f64>,
    /// Each storey's boxes of walls (`HousePlanner::storey_boxes`).
    pub boxes: Option<Vec<Vec<WallBox>>>,
    /// Someone's home: its window glass is kept apart (`SilhouettePlan.homes`).
    pub lived: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GarageSpec {
    pub x0: f64,
    pub z0: f64,
    pub x1: f64,
    pub z1: f64,
    pub door: Option<[f64; 2]>,
}

/// A porch or garage lamp: x, y, z, the wall's outward normal (nx, nz), and on the viewed lot the look bits that drop
/// its wall.
pub type Lamp = ([f64; 5], Option<u32>);

#[derive(Clone)]
pub struct SilhouettePlan<'a> {
    /// The street's houses' meshes (one per material for the whole street).
    pub parts: Vec<HousePart>,
    /// The window glass of each lived-in house (not in `parts`).
    pub homes: Vec<(SilhouetteSpec<'a>, Geo)>,
    pub lamps: Vec<Lamp>,
}

impl SilhouettePlan<'_> {
    /// The part named `name`.
    pub fn part(&self, name: &str) -> &Geo {
        &self
            .parts
            .iter()
            .find(|p| p.name == name)
            .expect("every silhouette part is listed")
            .geo
    }
}

/// A door a porch stands over: its wall's axis, the wall's outer face, its outward normal and the door's middle along it.
#[derive(Clone, Debug, PartialEq)]
pub struct PorchDoor {
    pub axis: Axis,
    pub plane: f64,
    pub n: V3,
    pub mid: f64,
}

/// Where a house's porches stand: on the viewed lot's house (`dressing_only`) every one; on a silhouette only those
/// over a door in the outline of its box.
pub fn porch_doors(b: &SilhouetteSpec) -> Vec<PorchDoor> {
    let mut out = Vec::new();
    for p in b.porches.as_deref().unwrap_or(&[]) {
        let s = if p.out > 0.0 { 1.0 } else { -1.0 };
        let (at, a, a0, a1, line) = if p.axis == Axis::H {
            (p.z, p.x, b.x0, b.x1, if s > 0.0 { b.z1 } else { b.z0 })
        } else {
            (p.x, p.z, b.z0, b.z1, if s > 0.0 { b.x1 } else { b.x0 })
        };
        if !b.dressing_only && (at != line || a < a0 || a >= a1) {
            continue;
        }
        out.push(PorchDoor {
            axis: p.axis,
            plane: at + s * T,
            n: if p.axis == Axis::H {
                [0.0, 0.0, s]
            } else {
                [s, 0.0, 0.0]
            },
            mid: a + 0.5,
        });
    }
    out
}

/// The way a porch piece faces (`rot`: 0 towards +z, 1 +x, 2 -z, 3 -x) as x and z.
fn piece_facing(rot: f64) -> [f64; 2] {
    [[0.0, 1.0], [1.0, 0.0], [0.0, -1.0], [-1.0, 0.0]][(((rot % 4.0) + 4.0) % 4.0) as usize]
}

/// The grid edges along a canopy piece's back (the side away from the way it faces).
pub fn canopy_back(p: &PorchPieceInfo) -> Vec<(Axis, f64, f64)> {
    let [fx, fz] = piece_facing(p.rot);
    let mut out = Vec::new();
    if fz != 0.0 {
        let mut x = p.x;
        while x < p.x + p.w {
            out.push((Axis::H, x, if fz > 0.0 { p.z } else { p.z + p.d }));
            x += 1.0;
        }
    } else {
        let mut z = p.z;
        while z < p.z + p.d {
            out.push((Axis::V, if fx > 0.0 { p.x } else { p.x + p.w }, z));
            z += 1.0;
        }
    }
    out
}

/// The cutaway's look bits that drop a wall facing `n` outwards.
fn look_at(n: V3) -> u32 {
    if n[0] > 0.0 {
        LOOK::NegX
    } else if n[0] < 0.0 {
        LOOK::PosX
    } else if n[2] > 0.0 {
        LOOK::NegZ
    } else {
        LOOK::PosZ
    }
}

/// An insertion-ordered map (a JS `Map`: iteration in the order keys were first set).
pub(crate) struct Ordered<K, V> {
    pub items: Vec<(K, V)>,
    at: HashMap<K, usize>,
}

impl<K: Hash + Eq + Clone, V> Default for Ordered<K, V> {
    fn default() -> Self {
        Ordered {
            items: Vec::new(),
            at: HashMap::new(),
        }
    }
}

impl<K: Hash + Eq + Clone, V> Ordered<K, V> {
    pub fn get(&self, k: &K) -> Option<&V> {
        self.at.get(k).map(|&i| &self.items[i].1)
    }
    pub fn set(&mut self, k: K, v: V) {
        match self.at.get(&k) {
            Some(&i) => self.items[i].1 = v,
            None => {
                self.at.insert(k.clone(), self.items.len());
                self.items.push((k, v));
            }
        }
    }
    pub fn entry(&mut self, k: K, make: impl FnOnce() -> V) -> &mut V {
        let i = match self.at.get(&k) {
            Some(&i) => i,
            None => {
                self.at.insert(k.clone(), self.items.len());
                self.items.push((k, make()));
                self.items.len() - 1
            }
        };
        &mut self.items[i].1
    }
}

fn pick<'a>(list: &[&'a str], x: f64, z: f64, salt: f64) -> &'a str {
    let n = list.len() as f64;
    list[((hash(x, z, salt) * n).floor() % n) as usize]
}

/// The objects `HousePlanner::build` depends on, as a key (room-kind furniture, what stands on the tree spots; off
/// the player's home every object), with the stairs (`stairs`) on any storey of the lot in view.
pub fn house_object_key(
    world: &WorldStructure,
    view: Option<&ViewRect>,
    stairs: &dyn Fn(&str) -> bool,
) -> String {
    let d = world.storey_depth.unwrap_or(world.depth);
    let n = js::number_to_string;
    let flights: Vec<String> = world
        .objects
        .iter()
        .filter(|o| {
            stairs(&o.def)
                && view.is_none_or(|v| {
                    o.x >= v.x && o.z % d >= v.z && o.x < v.x + v.w && o.z % d < v.z + v.d
                })
        })
        .map(|o| format!("{},{},{}", n(o.x), n(o.z), n(o.rot)))
        .collect();
    format!("{}|{}", house_object_key_of(world, view), flights.join(";"))
}

fn house_object_key_of(world: &WorldStructure, view: Option<&ViewRect>) -> String {
    let in_view = |x: f64, z: f64| {
        view.is_none_or(|v| x >= v.x && z >= v.z && x < v.x + v.w && z < v.z + v.d)
    };
    let home_id = world
        .households
        .iter()
        .find(|h| h.player)
        .and_then(|h| h.plot);
    let home = home_id.and_then(|id| world.plots.get(id as usize));
    let is_home = matches!((view, home), (Some(v), Some(h)) if h.x == v.x && h.z == v.z);
    let spots: Vec<[f64; 2]> = view.map_or(Vec::new(), |v| {
        vec![
            [v.x + 1.0, v.z + 1.0],
            [v.x + v.w - 2.0, v.z + 1.0],
            [v.x + 1.0, v.z + v.d - 2.0],
            [v.x + v.w - 2.0, v.z + v.d - 2.0],
        ]
    });
    let n = js::number_to_string;
    world
        .objects
        .iter()
        .filter(|o| {
            in_view(o.x, o.z)
                && (!is_home
                    || room_kind_def(&o.def)
                    || spots.iter().any(|[sx, sz]| {
                        *sx >= o.x && *sx < o.x + o.w && *sz >= o.z && *sz < o.z + o.d
                    }))
        })
        .map(|o| format!("{}@{},{},{},{}", o.def, n(o.x), n(o.z), n(o.w), n(o.d)))
        .collect::<Vec<_>>()
        .join(";")
}

/// Look of one house, chosen from its position, with the roof the player chose (`HousePlanner::scheme_with`): colour,
/// shape and pitch.
#[derive(Clone, Debug, PartialEq)]
pub struct Scheme {
    pub brick: bool,
    pub wall: String,
    pub accent: String,
    pub roof: String,
    pub hip: bool,
    pub shutters: bool,
    pub seed_x: f64,
    pub seed_z: f64,
    pub shape: RoofShape,
    pub pitch: f64,
}

/// The look of the house on the lot at (x, z) (its own roof: no player's choice).
pub fn house_scheme(x: f64, z: f64) -> Scheme {
    let brick = hash(x, z, 1.0) < 0.3;
    let hip = hash(x, z, 5.0) < 0.45;
    Scheme {
        brick,
        wall: if brick {
            pick(&BRICK, x, z, 2.0)
        } else {
            pick(&SIDING, x, z, 2.0)
        }
        .to_string(),
        accent: if hash(x, z, 7.0) < 1.0 / 12.0 {
            pick(&LOUD, x, z, 8.0)
        } else {
            pick(&ACCENT, x, z, 3.0)
        }
        .to_string(),
        roof: pick(&ROOF, x, z, 4.0).to_string(),
        hip,
        shutters: hash(x, z, 6.0) < 0.6,
        seed_x: x,
        seed_z: z,
        shape: if hip {
            RoofShape::Hip
        } else {
            RoofShape::Gable
        },
        pitch: pitch(),
    }
}

/// The origin of the lot a storey's view is of: on the ground's rows.
fn lot_origin(world: &StoreyLayout, view: &ViewRect) -> [f64; 2] {
    [
        view.x,
        view.z - storey_row(world, storey_of_row(world, view.z)),
    ]
}

/// A box of wall centre lines (grid lines: x0, z0, x1, z1).
pub type WallBox = [f64; 4];

/// A house as its far versions are asked for: its lot's place, its box of walls, the roof the player chose, storeys,
/// the covering most of its outside wears, each storey's boxes and its garage.
#[derive(Clone, Debug, Default)]
pub struct FarPlot {
    pub x: f64,
    pub z: f64,
    pub house: WallBox,
    pub roof: Option<[f64; 2]>,
    pub storeys: Option<f64>,
    pub cover: Option<f64>,
    pub boxes: Option<Vec<Vec<WallBox>>>,
    pub garage: Option<GarageSpec>,
}

/// A part of a house as the town view stands it: its outer box (m), from and to (m), its roof's rise, its own wall colour.
#[derive(Clone, Debug, PartialEq)]
pub struct FarPart {
    pub r#box: [f64; 4],
    pub from: f64,
    pub to: f64,
    pub rise: f64,
    pub wall: Option<String>,
}

/// How a house far off looks (`HousePlanner::far_look`).
#[derive(Clone, Debug, PartialEq)]
pub struct FarLook {
    pub r#box: [f64; 4],
    pub wall: String,
    pub roof: String,
    pub shape: RoofShape,
    pub parts: Vec<FarPart>,
}

/// The world's structure as the house reads it on the storeys (`StoreyLayout`).
fn layout_of(world: &WorldStructure) -> StoreyLayout {
    StoreyLayout {
        depth: world.depth,
        storey_depth: world.storey_depth,
        storeys: world.storeys,
        basement: world.basement,
    }
}

/// `Math.sign`.
fn sign(v: f64) -> f64 {
    if v > 0.0 {
        1.0
    } else if v < 0.0 {
        -1.0
    } else {
        v
    }
}
