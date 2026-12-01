//! Wire types: world structure, junctions, garages, porches, cars: a port of web/src/core/protocol.ts:872-1094 (W0-005).

use crate::protocol_build::{
    Axis, DiagonalWall, FenceEdge, FormerResident, MeshArrays, ObjectPlacement, Opening, SimInfo,
    WallEdge,
};
use crate::protocol_town::{CarPark, FlatInfo, HouseholdInfo, ParkingBay, PlotInfo, WorldMeta};
use serde::{Deserialize, Deserializer, Serialize};

/// `Option<Option<T>>` for a field that may be missing, `null` or a value.
fn nullable<'de, T: Deserialize<'de>, D: Deserializer<'de>>(
    d: D,
) -> Result<Option<Option<T>>, D::Error> {
    Option::<T>::deserialize(d).map(Some)
}

/// `living` or `creative`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GameKind {
    Living,
    Creative,
}

/// A `world` message's structure (sim-core `view::StructureSync`): what changed since the last
/// message, the first time everything. The parts it has replace the last ones, those `unset` names
/// are gone (the last garage sold). The things: `objectSplice` (`[start, deleted, things]`, as
/// `Array.splice`) the ones bought, sold or set up, then `objectChanges` the others that changed, by
/// their index in the list after the splice (a door opened, a crop grown). The lot's walls,
/// openings, diagonals, fences and floors come only when the lot changed, and only those that did;
/// its rooms (when they changed) and meshes come beside it (typed arrays, transferred).
///
/// TS: `Partial<Omit<WorldStructure, 'rooms' | 'meshes' | 'staffSims'>> & { version; lotVersion; ... }`: every
/// field but `version` and `lotVersion` is optional (`meta`: missing, `null` or a value).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorldUpdate {
    pub version: f64,
    /// Changes whenever the lot (walls, floors, fences, coverings) does; not with furniture.
    pub lot_version: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<GameKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<f64>,
    /// Rows of the lot, every storey included (see `storeyDepth`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub depth: Option<f64>,
    /// Storeys (sim-core `storeys.rs`): storey `k` is rows `k * storeyDepth ..` of the lot, laid out
    /// like the ground (`storeys`: the ground and those above it). Absent in older structures: one
    /// storey. Use `storeyOfRow` and `storeyRow` rather than multiplying: the basement has rows too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub storeys: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub storey_depth: Option<f64>,
    /// The block of `storeyDepth` rows holding the basement (storey -1); blocks after it hold the
    /// storeys above `basement - 1` (one up each). Absent: no basement.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub basement: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub objects: Option<Vec<ObjectPlacement>>,
    /// Every slot, gone residents included (ids index this list); `roster` in the UI leaves them out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sims: Option<Vec<SimInfo>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub former: Option<Vec<FormerResident>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub households: Option<Vec<HouseholdInfo>>,
    /// The ground lots, in slot order (ids index this list; `meta.facing`, `pads` and `lotLooks` too). Flats are in `flats`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plots: Option<Vec<PlotInfo>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exits: Option<Vec<[f64; 2]>>,
    /// Every edge with a wall on it (plain, or with a door or window), in grid order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub walls: Option<Vec<WallEdge>>,
    /// Doors and windows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub openings: Option<Vec<Opening>>,
    /// Diagonal walls (absent from older structures).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diagonals: Option<Vec<DiagonalWall>>,
    /// Fences and gates (absent from older structures).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fences: Option<Vec<FenceEdge>>,
    /// Floor coverings: `[x, z, covering]` per tile that has one (absent: automatic floors).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub floors: Option<Vec<[f64; 3]>>,
    /// Presentation data carried by the simulation unchanged (see `game/town.ts`).
    #[serde(
        default,
        deserialize_with = "nullable",
        skip_serializing_if = "Option::is_none"
    )]
    pub meta: Option<Option<WorldMeta>>,
    /// The town's vendors and shopkeepers (sim-core `staff.rs`), in their snapshot rows' order (after the
    /// residents'): what each looks like (`seed`) and the posts they serve at (stable object ids). Absent: none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub staff: Option<Vec<StaffInfo>>,
    /// Households' cars (sim-core `cars.rs`), in their snapshot rows' order (`SnapshotLayout.car`): where each
    /// parks. Absent: a game from before cars (the street draws some by the neighbours' driveways, parked).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cars: Option<Vec<CarInfo>>,
    /// Garages at the inner ends of driveways (sim-core `cars::Garage`: wall centre lines, by plot). Absent: a game from before them (the street places neighbours' own).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub garages: Option<Vec<GarageInfo>>,
    /// Porches over doors (sim-core `porches::Porch`): the town's over its front doors, and the ones the player built. Absent: none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub porches: Option<Vec<PorchInfo>>,
    /// Porch pieces standing on their own (sim-core `porches::PorchPiece`): posts, canopies and step platforms the player built. Absent: none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub porch_pieces: Option<Vec<PorchPieceInfo>>,
    /// The lanes where the kerbside furniture keeps back, for cars to pull over onto the pavement to
    /// pass: every lane too narrow for two cars to pass in their lanes (a 6 m lane: sim-core
    /// `cars::pull_over_streets`). Absent: none (the furniture stands where it always did).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pull_over_streets: Option<Vec<PullOverStreetInfo>>,
    /// Where the traffic lights' poles stand on the pavement and which way their heads face (x, z, yaw: sim-core `traffic::SignalArm`, in the snapshot's signal
    /// head rows' order, an arm cars only leave by left out: no head stands there): the kerbside furniture keeps clear of them. Absent: none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub light_poles: Option<Vec<[f64; 3]>>,
    /// Where work taxis park beside the road for a house, up on the pavement on its side (x, z and half the bay's length along the
    /// road, m: sim-core `taxi::taxi_bays`): the kerbside furniture keeps clear of them. Absent: none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub taxi_bays: Option<Vec<[f64; 3]>>,
    /// Every junction where three or more roads for cars meet (sim-core `traffic::Signal`), for its
    /// pad and markings: the lit ones first, in the snapshot's signal head rows' order, then those
    /// giving way (no heads). Absent: none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub junctions: Option<Vec<JunctionInfo>>,
    /// Public parking (sim-core `travel::Parking`): every marked bay, where a car parked in it stands
    /// and faces (the simulation parks at exactly this pose), in the town file's order. Absent: none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parking: Option<Vec<ParkingBay>>,
    /// The car parks the bays are grouped into (`ParkingBay.park`), as the town file has them. Absent: none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub car_parks: Option<Vec<CarPark>>,
    /// The flats (each a plot of its own, ids after the last of `plots`), in id order. Absent: none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flats: Option<Vec<FlatInfo>>,
    /// `[start, deleted, things]`, as `Array.splice`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub object_splice: Option<(f64, f64, Vec<ObjectPlacement>)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub object_changes: Option<Vec<(f64, ObjectPlacement)>>,
    /// Names of `WorldStructure` fields that are gone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unset: Option<Vec<String>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorldStructure {
    pub version: f64,
    /// Changes whenever the lot (walls, floors, fences, coverings) does; not with furniture.
    pub lot_version: f64,
    pub mode: GameKind,
    pub width: f64,
    /// Rows of the lot, every storey included (see `storeyDepth`).
    pub depth: f64,
    /// Storeys (sim-core `storeys.rs`): storey `k` is rows `k * storeyDepth ..` of the lot, laid out
    /// like the ground (`storeys`: the ground and those above it). Absent in older structures: one
    /// storey. Use `storeyOfRow` and `storeyRow` rather than multiplying: the basement has rows too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub storeys: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub storey_depth: Option<f64>,
    /// The block of `storeyDepth` rows holding the basement (storey -1); blocks after it hold the
    /// storeys above `basement - 1` (one up each). Absent: no basement.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub basement: Option<f64>,
    pub objects: Vec<ObjectPlacement>,
    /// Every slot, gone residents included (ids index this list); `roster` in the UI leaves them out.
    pub sims: Vec<SimInfo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub former: Option<Vec<FormerResident>>,
    pub households: Vec<HouseholdInfo>,
    /// The ground lots, in slot order (ids index this list; `meta.facing`, `pads` and `lotLooks` too). Flats are in `flats`.
    pub plots: Vec<PlotInfo>,
    pub exits: Vec<[f64; 2]>,
    /// The room of each tile, row by row (`width x depth`; 0 outdoors): a `Uint16Array` from the simulation.
    pub rooms: Vec<u16>,
    /// Every edge with a wall on it (plain, or with a door or window), in grid order.
    pub walls: Vec<WallEdge>,
    /// Doors and windows.
    pub openings: Vec<Opening>,
    /// Diagonal walls (absent from older structures).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diagonals: Option<Vec<DiagonalWall>>,
    /// Fences and gates (absent from older structures).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fences: Option<Vec<FenceEdge>>,
    /// Floor coverings: `[x, z, covering]` per tile that has one (absent: automatic floors).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub floors: Option<Vec<[f64; 3]>>,
    /// Presentation data carried by the simulation unchanged (see `game/town.ts`).
    pub meta: Option<WorldMeta>,
    pub meshes: WorldMeshes,
    /// The town's vendors and shopkeepers (sim-core `staff.rs`), in their snapshot rows' order (after the
    /// residents'): what each looks like (`seed`) and the posts they serve at (stable object ids). Absent: none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub staff: Option<Vec<StaffInfo>>,
    /// The servers as residents for the renderer (rows `sims.length + k`), given their looks by the session (`game/staff.ts`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub staff_sims: Option<Vec<SimInfo>>,
    /// Households' cars (sim-core `cars.rs`), in their snapshot rows' order (`SnapshotLayout.car`): where each
    /// parks. Absent: a game from before cars (the street draws some by the neighbours' driveways, parked).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cars: Option<Vec<CarInfo>>,
    /// Garages at the inner ends of driveways (sim-core `cars::Garage`: wall centre lines, by plot). Absent: a game from before them (the street places neighbours' own).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub garages: Option<Vec<GarageInfo>>,
    /// Porches over doors (sim-core `porches::Porch`): the town's over its front doors, and the ones the player built. Absent: none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub porches: Option<Vec<PorchInfo>>,
    /// Porch pieces standing on their own (sim-core `porches::PorchPiece`): posts, canopies and step platforms the player built. Absent: none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub porch_pieces: Option<Vec<PorchPieceInfo>>,
    /// The lanes where the kerbside furniture keeps back, for cars to pull over onto the pavement to
    /// pass: every lane too narrow for two cars to pass in their lanes (a 6 m lane: sim-core
    /// `cars::pull_over_streets`). Absent: none (the furniture stands where it always did).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pull_over_streets: Option<Vec<PullOverStreetInfo>>,
    /// Where the traffic lights' poles stand on the pavement and which way their heads face (x, z, yaw: sim-core `traffic::SignalArm`, in the snapshot's signal
    /// head rows' order, an arm cars only leave by left out: no head stands there): the kerbside furniture keeps clear of them. Absent: none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub light_poles: Option<Vec<[f64; 3]>>,
    /// Where work taxis park beside the road for a house, up on the pavement on its side (x, z and half the bay's length along the
    /// road, m: sim-core `taxi::taxi_bays`): the kerbside furniture keeps clear of them. Absent: none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub taxi_bays: Option<Vec<[f64; 3]>>,
    /// Every junction where three or more roads for cars meet (sim-core `traffic::Signal`), for its
    /// pad and markings: the lit ones first, in the snapshot's signal head rows' order, then those
    /// giving way (no heads). Absent: none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub junctions: Option<Vec<JunctionInfo>>,
    /// Public parking (sim-core `travel::Parking`): every marked bay, where a car parked in it stands
    /// and faces (the simulation parks at exactly this pose), in the town file's order. Absent: none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parking: Option<Vec<ParkingBay>>,
    /// The car parks the bays are grouped into (`ParkingBay.park`), as the town file has them. Absent: none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub car_parks: Option<Vec<CarPark>>,
    /// The flats (each a plot of its own, ids after the last of `plots`), in id order. Absent: none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flats: Option<Vec<FlatInfo>>,
}

/// `WorldStructure.meshes`: the lot's wall, low wall and floor meshes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorldMeshes {
    pub walls: MeshArrays,
    pub walls_low: MeshArrays,
    pub floors: MeshArrays,
}

/// A junction (`WorldStructure.junctions`, sim-core `traffic::Signal`): its node's middle (m), and
/// its arms. `roundabout`: a node on a roundabout's ring (the renderer leaves out its pad and
/// markings; its lights work as before, an arm at a time).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JunctionInfo {
    pub x: f64,
    pub z: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roundabout: Option<bool>,
    pub arms: Vec<JunctionArmInfo>,
}

/// A junction's arm (sim-core `traffic::SignalArm`). Distances are m out from the junction's middle
/// along `dir`: the crosswalk from `walkFrom` (the corner, where the kerb's return round from the
/// next arm ends, about `traffic::KERB_RETURN` = 3 m in radius, or the box's edge) to `walkTo`
/// (`traffic::CROSSWALK` = 3 m on), and the stop line at `stop` (`traffic::STOP_GAP` = 0.5 m past
/// it): cars on red stop with their noses there, and at a zebra for those on foot on it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JunctionArmInfo {
    /// The arm's road (`meta.roads` index).
    pub road: f64,
    /// The way out along the arm from the middle (a unit vector: x, z).
    pub dir: [f64; 2],
    /// The road's carriageway, kerb to kerb (m).
    pub width: f64,
    pub walk_from: f64,
    pub walk_to: f64,
    pub stop: f64,
    /// Whether its crosswalk is there, a zebra (sim-core `SignalArm::crosswalk`): at a lit junction
    /// on a street's or a lane's arm, at one giving way on one of a street's two arms through it.
    /// Absent (an older simulation): on any arm with sidewalks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crosswalk: Option<bool>,
    /// Its signal head's row in the snapshot (`SnapshotLayout.light`); null: not lit.
    pub light: Option<f64>,
}

/// A junction, as the renderer's pads and markings take it (`render/shared/junctions.ts`).
pub type Junction = JunctionInfo;

/// A lane cars pull over on (`WorldStructure.pullOverStreets`): the town's road (`meta.roads`
/// index) and how far in from its edges (m, either side) its kerbside furniture may reach (sim-core
/// `cars::kerbside`, `cars::LANE_KERBSIDE`): a car passing another pulled over comes no nearer.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PullOverStreetInfo {
    pub road: f64,
    pub keep: f64,
}

/// A garage (`WorldStructure.garages`): its walls' centre lines, and for one the player built (Build
/// mode's Garage tool) the way its door faces (`rot`, as a thing's: 0 towards +z, 1 +x, 2 -z, 3 -x).
/// No `rot`: its door faces the street, as the town placed it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GarageInfo {
    pub plot: f64,
    pub x0: f64,
    pub z0: f64,
    pub x1: f64,
    pub z1: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rot: Option<f64>,
}

/// A porch over a door (`WorldStructure.porches`): the door's edge on the ground storey (`h` along x
/// on grid line z, `v` along z on grid line x) and the side it stands on (`out`: 1 towards larger z
/// or x, -1 the other way). Landing, posts, a gabled canopy and a lamp (`HouseBuilder.porch`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PorchInfo {
    pub plot: f64,
    pub axis: Axis,
    pub x: f64,
    pub z: f64,
    pub out: f64,
}

/// What a porch piece is: a post (it blocks its tile), a gabled canopy, a step platform.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PorchPieceKind {
    Post,
    Canopy,
    Step,
}

/// A porch piece (`WorldStructure.porchPieces`): the tiles it covers, `x .. x + w` x `z .. z + d` (as turned), and the way it faces (`rot`, as a thing's: 0 towards +z, 1 +x, 2 -z, 3 -x).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PorchPieceInfo {
    pub plot: f64,
    pub kind: PorchPieceKind,
    pub x: f64,
    pub z: f64,
    pub w: f64,
    pub d: f64,
    pub rot: f64,
}

/// A household's car (`WorldStructure.cars`): where it parks (its middle, which way it faces: 0 towards +z) and its look (`shared/cars.ts`: its size is its body's).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CarInfo {
    pub plot: f64,
    pub x: f64,
    pub z: f64,
    pub yaw: f64,
    pub body: f64,
    pub paint: f64,
    /// How old it is (`shared/cars.ts` `CarAge`: 0 old, 1 used, 2 new; absent: used).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub age: Option<f64>,
}

/// One of the town's servers (`WorldStructure.staff`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StaffInfo {
    pub seed: f64,
    pub posts: Vec<f64>,
}

#[cfg(test)]
mod tests {
    use super::*;

    // The TS has no test file for these types: a round trip of a small hand-made world.
    #[test]
    fn small_world_round_trips() {
        let json = serde_json::json!({
            "version": 1, "lotVersion": 2, "mode": "living", "width": 4, "depth": 3,
            "objects": [], "sims": [], "households": [], "plots": [], "exits": [[0, 1]],
            "rooms": [0, 1, 1, 0], "walls": [], "openings": [], "meta": null,
            "meshes": {
                "walls": {"positions": [], "normals": [], "uvs": [], "indices": []},
                "wallsLow": {"positions": [], "normals": [], "uvs": [], "indices": []},
                "floors": {"positions": [], "normals": [], "uvs": [], "indices": []}
            },
            "staff": [{"seed": 7, "posts": [1, 2]}],
            "cars": [{"plot": 0, "x": 10, "z": 10, "yaw": 0, "body": 0, "paint": 0}],
            "garages": [{"plot": 0, "x0": 1, "z0": 2, "x1": 3, "z1": 4, "rot": 2}],
            "porches": [{"plot": 0, "axis": "h", "x": 1, "z": 2, "out": -1}],
            "porchPieces": [{"plot": 0, "kind": "canopy", "x": 1, "z": 2, "w": 2, "d": 1, "rot": 0}],
            "pullOverStreets": [{"road": 1, "keep": 1.5}],
            "lightPoles": [[1, 2, 3]], "taxiBays": [[1, 2, 3]],
            "junctions": [{"x": 1, "z": 2, "roundabout": true, "arms": [
                {"road": 0, "dir": [1, 0], "width": 6, "walkFrom": 3, "walkTo": 6, "stop": 7, "light": null}
            ]}]
        });
        let w: WorldStructure = serde_json::from_value(json.clone()).unwrap();
        assert_eq!(w.mode, GameKind::Living);
        assert_eq!(w.rooms, vec![0, 1, 1, 0]);
        assert!(w.meta.is_none());
        assert_eq!(w.junctions.as_ref().unwrap()[0].arms[0].light, None);
        assert_eq!(w.porches.as_ref().unwrap()[0].axis, Axis::H);
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&crate::js::stringify(&w)).unwrap()["porchPieces"],
            json["porchPieces"]
        );
    }

    #[test]
    fn update_meta_missing_null_or_value() {
        let u: WorldUpdate = serde_json::from_str(r#"{"version":2,"lotVersion":2}"#).unwrap();
        assert_eq!(u.meta, None);
        let u: WorldUpdate = serde_json::from_str(r#"{"version":2,"lotVersion":2,"meta":null,"unset":["garages"],"objectSplice":[0,1,[]]}"#).unwrap();
        assert_eq!(u.meta, Some(None));
        assert_eq!(u.unset, Some(vec!["garages".to_string()]));
        assert_eq!(u.object_splice, Some((0.0, 1.0, vec![])));
    }
}
