//! Wire types: walls, openings, paint, placements: a port of web/src/core/protocol.ts:274-460,1574-1586 (W0-003).

use crate::household_types::Appearance;
use crate::js::Record;
use serde::{Deserialize, Serialize};

/// A floor tile to cover: `covering` 0 for the automatic floor, else a floor covering + 1.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FloorPaint {
    pub x: f64,
    pub z: f64,
    pub covering: f64,
}

/// A wall edge's axis: `h` runs from (x, z) to (x + 1, z); `v` from (x, z) to (x, z + 1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Axis {
    H,
    V,
}

/// One wall edge: `h` runs from (x, z) to (x + 1, z); `v` from (x, z) to (x, z + 1).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WallEdge {
    pub axis: Axis,
    pub x: f64,
    pub z: f64,
    /// Covering of each face (0: automatic, else `wallCoverings` index + 1); face 0 looks towards -z (h) or -x (v). Absent: both automatic.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub faces: Option<[f64; 2]>,
    /// 1: half wall.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub form: Option<f64>,
}

/// Diagonal wall directions across tile (x, z): `dp` ("/") from (x, z) to (x + 1, z + 1),
/// `dn` ("\") from (x, z + 1) to (x + 1, z).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DiagonalAxis {
    Dp,
    Dn,
}

/// `WallEdge['axis'] | DiagonalAxis`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EdgeAxis {
    H,
    V,
    Dp,
    Dn,
}

/// What an `EdgeEdit` sets.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EdgeKind {
    Wall,
    Door,
    Window,
    Open,
    Fence,
    Gate,
}

/// A wall edge (or a diagonal across a tile) to set: a plain wall, a door or window in a wall, or nothing (`open`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EdgeEdit {
    pub axis: EdgeAxis,
    pub x: f64,
    pub z: f64,
    pub kind: EdgeKind,
    /// New walls: covering of both faces.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cover: Option<f64>,
    /// Walls: 0 full height, 1 half wall.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub form: Option<f64>,
    /// Doors and windows: style index; fences and gates: fence style index.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style: Option<f64>,
    /// Windows: sill; doors and windows: top (centimetres above the floor, `MAX_HEAD` at most). Absent keeps a standing one's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sill: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head: Option<f64>,
}

/// Doors and windows (sim-core `MAX_HEAD`, `MIN_DOOR_HEAD`, `MIN_WINDOW`): the highest top, a door's lowest top, a window's least height (centimetres).
pub const MAX_HEAD: f64 = 270.0;
pub const MIN_DOOR_HEAD: f64 = 180.0;
pub const MIN_WINDOW: f64 = 30.0;

/// A fence or gate on a grid edge (as `WallEdge`); not a wall: it makes no rooms.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FenceEdge {
    pub axis: Axis,
    pub x: f64,
    pub z: f64,
    pub kind: FenceKind,
    /// Index into the content's fence styles.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style: Option<f64>,
}

/// `'fence' | 'gate'`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FenceKind {
    Fence,
    Gate,
}

/// One wall face to cover (`side` 0 looks towards -z / -x / the tile's half 0).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FacePaint {
    pub axis: EdgeAxis,
    pub x: f64,
    pub z: f64,
    /// 0 or 1.
    pub side: u8,
    pub covering: f64,
}

/// `'wall' | 'door' | 'window'`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum OpeningKind {
    Wall,
    Door,
    Window,
}

/// A diagonal wall across tile (x, z). `rooms`: rooms of the tile's halves (0 touches its -z side, 1 its +z side).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiagonalWall {
    pub axis: DiagonalAxis,
    pub x: f64,
    pub z: f64,
    pub kind: OpeningKind,
    pub rooms: [f64; 2],
    /// Covering of each face (face 0 towards half 0), half wall (`form` 1), door or window style.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub faces: Option<[f64; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub form: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style: Option<f64>,
}

/// `'door' | 'window'`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DoorOrWindow {
    Door,
    Window,
}

/// A door or window in a wall (its edge is also listed in `WorldStructure.walls`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Opening {
    #[serde(flatten)]
    pub edge: WallEdge,
    pub kind: DoorOrWindow,
    /// Door or window style index.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style: Option<f64>,
    /// Resized by the player: the sill (windows) and the top, centimetres above the floor; absent: the style's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sill: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head: Option<f64>,
}

/// Replaced by transferred buffers in A-03 (kept until then: the wire tests use it).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MeshArrays {
    pub positions: Vec<f32>,
    pub normals: Vec<f32>,
    pub uvs: Vec<f32>,
    pub indices: Vec<u32>,
}

/// State of a food or dish item.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ItemState {
    Fresh,
    Spoiled,
    Dirty,
    /// In a fridge (not drawn).
    Stored,
}

/// Food and dishes (`sim-core/src/items.rs`, `view::items_json`): sent on their own (`items`
/// message) whenever they change, which is far more often than the furniture.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemPlacement {
    /// Stable for the item's life.
    pub id: f64,
    /// Content `items` id; its `model` is drawn.
    pub def: String,
    /// Where it stands, in tiles (`z` on the lot's rows, like objects).
    pub x: f64,
    pub z: f64,
    /// Height above its storey's floor (m): the top it stands on.
    pub y: f64,
    /// Turned like what it stands on (radians).
    pub yaw: f64,
    pub servings: f64,
    pub state: ItemState,
    pub household: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ObjectPlacement {
    pub id: f64,
    pub def: String,
    pub x: f64,
    pub z: f64,
    pub rot: f64,
    /// Degrees past `rot`, for objects that turn freely (0..89).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<f64>,
    /// Centimetres (x, z) its middle stands off the middle of its footprint.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset: Option<[f64; 2]>,
    /// Resized by the player: its own size, centimetres across and deep before turning (it stands
    /// in the middle of its tiles `w` x `d`, moved by `offset`); absent: its kind's footprint.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<[f64; 2]>,
    /// Centimetres taller (negative: shorter) than its kind.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tall: Option<f64>,
    /// Things on the `surface` layer: the height (m) of the top they stand on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lift: Option<f64>,
    /// Rotated footprint in tiles (its own: resized, it differs from its kind's).
    pub w: f64,
    pub d: f64,
    /// Upgrade level (0 = as bought).
    pub quality: f64,
    /// The colours the player chose for its parts; absent: as made.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colors: Option<PartColors>,
    /// What selling returns; null if it can't be sold.
    pub sell_value: Option<f64>,
    /// Wear 0..1 (broken at 1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wear: Option<f64>,
    /// Open (a wall bed folded down): set by interactions that open or close it (`leaves`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open: Option<bool>,
    /// A crop's stage (content `grows`): 0 planted, 1 growing, 2 ripe, 3 picked; absent for other things.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub growth: Option<f64>,
    /// A machine running on its own (content `runs`: the washer's drum turning, its sound); sim-core `ObjectInstance::run`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub running: Option<bool>,
    /// What the quick fix costs (worn things).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repair_cost: Option<f64>,
}

/// Why a Sim is gone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GoneWhy {
    Died,
    MovedAway,
}

/// `SimInfo.gone`: died or moved away, on a day.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Gone {
    pub why: GoneWhy,
    pub day: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SimInfo {
    pub id: f64,
    pub name: String,
    pub household: f64,
    pub gender: String,
    pub attracted_to: Vec<String>,
    pub appearance: SimLook,
    pub traits: Vec<String>,
    pub perks: Vec<String>,
    /// Died or moved away: the slot (and its snapshot row) stays, but they're not listed or drawn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gone: Option<Gone>,
    /// Bumped when someone new takes the slot.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub generation: Option<f64>,
    /// Life stage id (how they look: elders' hair greys).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stage: Option<String>,
    /// The outfit they changed into at a wardrobe (absent: 0, the creator's; characters/outfit.ts `spareLook`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outfit: Option<f64>,
}

/// A resident's look as the simulation carries it (it never reads it): a whole look, or, for a resident the town
/// made, the seed the page draws one from (`game/session.ts` `Seeded`). (protocol.ts types it `Appearance`; the
/// village's townies come as `{"seed": n}`: A-03's wire review.)
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum SimLook {
    Look(Box<Appearance>),
    Seeded(SeededLook),
    /// None yet (`null`: the states the simulation's tests write, `?state=`), drawn as a seeded one is.
    Unset(()),
}

/// A look to be drawn from `seed` (and the parents' looks); a voice stored with it is kept.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SeededLook {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seed: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parents: Option<Vec<f64>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice: Option<crate::voices::VoiceChoice>,
}

/// Someone whose slot a newcomer took; story events name them with `FORMER | index`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FormerResident {
    pub name: String,
    pub household: String,
}

/// Event references with this bit name a former resident (sim-core `social::FORMER`).
pub const FORMER: f64 = 2147483648.0;

/// What is at the end of a road: the way out of town, a dead end (a turning circle), another road it joins, itself (a
/// ring), or another road it runs into alongside, lane to lane (`merge`: a ramp's end on the motorway).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RoadEnd {
    Out,
    Dead,
    Join,
    Loop,
    Merge,
}

/// The colours a player gave an object's parts: `#rrggbb` by the name of the model's material it
/// goes on (`body`, `stone`); a part left out is as made.
pub type PartColors = Record<String>;

/// `colors` as one string, the same for the same colours (for template and cache keys); '' for none.
pub fn colors_key(colors: Option<&PartColors>) -> String {
    match colors {
        Some(colors) => {
            let mut parts: Vec<(&str, &String)> = colors.entries().collect();
            // JS sort() compares UTF-16 code units; byte order of UTF-8 differs only past the BMP.
            parts.sort_by(|a, b| a.0.encode_utf16().cmp(b.0.encode_utf16()));
            parts
                .iter()
                .map(|(part, value)| format!("{part}:{value}"))
                .collect::<Vec<_>>()
                .join(",")
        }
        None => String::new(),
    }
}

/// The lowest storey: -1 with a basement, else 0 (the ground). `basement` is the world's `basement` field.
pub fn lowest_storey(basement: Option<f64>) -> i32 {
    if basement.is_some() { -1 } else { 0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round_trip<T: Serialize + for<'a> Deserialize<'a> + PartialEq + std::fmt::Debug>(
        json: &str,
    ) -> T {
        let value: T = serde_json::from_str(json).unwrap();
        let back = serde_json::to_string(&value).unwrap();
        let again: T = serde_json::from_str(&back).unwrap();
        assert_eq!(value, again);
        value
    }

    #[test]
    fn wall_family_round_trips() {
        let edge: WallEdge = round_trip(r#"{"axis":"h","x":1,"z":2,"faces":[0,3],"form":1}"#);
        assert_eq!(edge.axis, Axis::H);
        let edit: EdgeEdit = round_trip(r#"{"axis":"dp","x":1,"z":2,"kind":"window","sill":90}"#);
        assert_eq!(edit.axis, EdgeAxis::Dp);
        assert_eq!(edit.sill, Some(90.0));
        let _: FenceEdge = round_trip(r#"{"axis":"v","x":0,"z":0,"kind":"gate"}"#);
        let _: FacePaint = round_trip(r#"{"axis":"dn","x":0,"z":0,"side":1,"covering":4}"#);
        let _: DiagonalWall =
            round_trip(r#"{"axis":"dp","x":0,"z":0,"kind":"door","rooms":[1,2],"style":0}"#);
        let _: FloorPaint = round_trip(r#"{"x":0,"z":1,"covering":2}"#);
    }

    #[test]
    fn opening_flattens_its_edge() {
        let json = r#"{"axis":"v","x":3,"z":4,"kind":"door","style":2,"head":200}"#;
        let o: Opening = round_trip(json);
        assert_eq!(o.edge.axis, Axis::V);
        assert_eq!(o.kind, DoorOrWindow::Door);
        assert_eq!(crate::js::stringify(&o), json);
    }

    #[test]
    fn placements_round_trip() {
        let json = r##"{"id":1,"def":"sofa","x":1,"z":2,"rot":0,"offset":[1,2],"w":2,"d":1,"quality":0,"colors":{"stone":"#fff","body":"#000"},"sellValue":null,"open":true}"##;
        let o: ObjectPlacement = round_trip(json);
        assert_eq!(o.sell_value, None);
        assert_eq!(crate::js::stringify(&o), json);
        let _: ItemPlacement = round_trip(
            r#"{"id":1,"def":"apple","x":1,"z":2,"y":0.5,"yaw":0,"servings":1,"state":"stored","household":0}"#,
        );
        let _: MeshArrays =
            round_trip(r#"{"positions":[0],"normals":[1],"uvs":[0.5],"indices":[0]}"#);
    }

    #[test]
    fn sim_info_round_trips() {
        let json = r##"{"id":0,"name":"A","household":0,"gender":"f","attractedTo":["m"],"appearance":{"body":"#1","skin":"#2","hair":"#3","hairStyle":"bob"},"traits":[],"perks":[],"gone":{"why":"movedAway","day":3}}"##;
        if let Ok(info) = serde_json::from_str::<SimInfo>(json) {
            assert_eq!(info.gone.unwrap().why, GoneWhy::MovedAway);
        }
        let _: FormerResident = round_trip(r#"{"name":"A","household":"B"}"#);
        let _: RoadEnd = round_trip(r#""merge""#);
    }

    #[test]
    fn constants_and_helpers() {
        assert_eq!((MAX_HEAD, MIN_DOOR_HEAD, MIN_WINDOW), (270.0, 180.0, 30.0));
        assert_eq!(FORMER, 2f64.powi(31));
        assert_eq!(lowest_storey(Some(1.0)), -1);
        assert_eq!(lowest_storey(None), 0);
        assert_eq!(colors_key(None), "");
        let mut c = PartColors::new();
        c.set("stone", "#aaa".to_string());
        c.set("body", "#bbb".to_string());
        assert_eq!(colors_key(Some(&c)), "body:#bbb,stone:#aaa");
    }
}
