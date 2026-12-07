//! Wire types: commands, land shaping, routines, goals, plans: a port of web/src/core/protocol.ts:1-272 (W0-007).

use crate::household_types::SimSpawn;
use crate::js::Record;
use crate::protocol_build::{Axis, EdgeEdit, FacePaint, FloorPaint};
use crate::protocol_town::{LandFile, Rle, WorldMeta, WorldZone};
use crate::protocol_ui::{GoalIn, Lifespan, RoutineIn};
use crate::protocol_world::PorchPieceKind;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// What a `useItem` command does with a serving of food: eat it, or clear it away to the sink.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ItemAction {
    Eat,
    Clear,
}

/// A bond of a `moveIn` command (`a` and `b` index into its `sims`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MoveInBond {
    pub a: f64,
    pub b: f64,
    pub preset: String,
}

/// A `shapeLand` command, as `SimBridge.shapeLand` sends it (answered, unlike `send`'s commands).
/// The first one of a world without `meta.land` carries the land's whole header (`cols` and `rows`
/// at least); a tile it doesn't send is empty (flat at 0 and dry). A tile index past the land's, a
/// cost over the household's funds (Living), and new water on a lot, on a road (its width with the
/// sidewalks), on a resident or where something stands are refused whole, with the reason.
///
/// The land shaped (Build mode's Land tab): `cost` charged to the household (Living; free in
/// Creative; negative: a refund, an undone stroke). `meta.land` merges into the world's
/// `meta.land` tile by tile (`h` and `wl` by tile index, the rest replaced); `meta.zones`, when
/// given, replaces the world's. `water`: the world's whole water mask (1 m tiles, `Rle`), when
/// the stroke changed the water. Not a home edit: the land's own undo sends the reverse.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShapeLandCommand {
    pub household: f64,
    pub cost: f64,
    pub meta: ShapeLandMeta,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub water: Option<Rle>,
}

/// Mirrors `sim-core/src/command.rs`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Command {
    SetSpeed {
        speed: f64,
    },
    /// Free will for a household (default: the player's).
    SetAutonomy {
        enabled: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        household: Option<f64>,
    },
    SetLifespan {
        lifespan: Lifespan,
    },
    SetPlayerMoves {
        enabled: bool,
    },
    /// Tests and `?debug` only (`__addFunds`): money for a household (negative takes it away, down to 0).
    AddFunds {
        household: f64,
        amount: f64,
    },
    /// Tests and `?debug` only (`check.mjs play --skills`): a resident's skill set to a level.
    SetSkill {
        sim: f64,
        skill: String,
        level: f64,
    },
    SetNeed {
        sim: f64,
        need: String,
        value: f64,
    },
    SetBond {
        a: f64,
        b: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        friendship: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        romance: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        chemistry: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        partners: Option<bool>,
    },
    Adopt {
        household: f64,
        child: bool,
    },
    /// Super speed by itself: the game goes to super speed as the player's household all falls asleep or goes out, and back to the speed before it as that ends.
    SetAutoFast {
        enabled: bool,
    },
    Use {
        sim: f64,
        object: f64,
        interaction: f64,
    },
    /// Eat a serving of food (an item), or clear it away to the sink.
    UseItem {
        sim: f64,
        item: f64,
        action: ItemAction,
    },
    /// A lamp switched on or off (sim-core `lights.rs`): at once, nobody walks over.
    SwitchLamp {
        object: f64,
        on: bool,
    },
    /// Curtains drawn shut or opened (sim-core `curtains.rs`): at once, nobody walks over.
    DrawCurtains {
        object: f64,
        shut: bool,
    },
    MoveTo {
        sim: f64,
        x: f64,
        z: f64,
    },
    /// Walk mode: drop everything and walk (`run`: run, Shift held) to (x, z) now (client-game `walk.rs`).
    Steer {
        sim: f64,
        x: f64,
        z: f64,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        run: bool,
    },
    /// Walk mode: while `on`, the resident chooses nothing on their own.
    Hold {
        sim: f64,
        on: bool,
    },
    Social {
        sim: f64,
        target: f64,
        social: f64,
    },
    JoinCareer {
        sim: f64,
        career: f64,
        level: f64,
    },
    QuitCareer {
        sim: f64,
    },
    Visit {
        sim: f64,
        plot: f64,
    },
    GoHome {
        sim: f64,
    },
    /// Use the phone: `action` indexes content `phone.actions`; `contact` for texting, calling, inviting over or asking to come over.
    Phone {
        sim: f64,
        action: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        contact: Option<f64>,
    },
    Cancel {
        sim: f64,
        index: f64,
    },
    /// Build and buy are addressed to a household: its home may have nobody living in it yet.
    ///
    /// `turn`: degrees past the facing, for objects that turn freely (0..89); `offset`: centimetres
    /// (x, z) off the middle of the footprint (up to `MAX_OFFSET` each way; things on a wall only
    /// along it); `size`: its own size (centimetres across and deep before turning, sim-core `MIN_SIZE` to
    /// `MAX_SIZE` tiles; it takes them rounded up to whole tiles); `tall`: centimetres taller
    /// (negative: shorter) than its kind.
    Buy {
        household: f64,
        object: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        at: Option<[f64; 3]>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        colors: Option<Record<f64>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        turn: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        offset: Option<[f64; 2]>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        size: Option<[f64; 2]>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tall: Option<f64>,
    },
    Sell {
        household: f64,
        object: f64,
    },
    /// The paid quick fix for something worn or broken.
    Repair {
        household: f64,
        object: f64,
    },
    MoveObject {
        household: f64,
        object: f64,
        x: f64,
        z: f64,
        rot: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        turn: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        offset: Option<[f64; 2]>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        size: Option<[f64; 2]>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tall: Option<f64>,
    },
    /// `color`: 0xRRGGBB on the parts its model paints; absent: as made.
    Recolor {
        household: f64,
        object: f64,
        colors: Record<f64>,
    },
    Upgrade {
        household: f64,
        object: f64,
    },
    Build {
        household: f64,
        edits: Vec<EdgeEdit>,
    },
    Paint {
        household: f64,
        faces: Vec<FacePaint>,
    },
    PaintFloor {
        household: f64,
        tiles: Vec<FloorPaint>,
    },
    Undo {
        household: f64,
    },
    Redo {
        household: f64,
    },
    /// The roof over the home: a roof style and colour (free).
    SetRoof {
        household: f64,
        style: f64,
        color: f64,
    },
    /// A saved house (`blueprint` as `World::blueprint` wrote it), built on the household's empty lot.
    BuildBlueprint {
        household: f64,
        blueprint: serde_json::Value,
    },
    /// Moves the room around tile (x, z) by (dx, dz) tiles, with what stands in it.
    MoveRoom {
        household: f64,
        x: f64,
        z: f64,
        dx: f64,
        dz: f64,
    },
    /// A garage on the home lot: its walls' centre lines, its door facing `rot` (as a thing's: 0 towards +z, 1 +x, 2 -z, 3 -x); content `build.garage`.
    BuildGarage {
        household: f64,
        x0: f64,
        z0: f64,
        x1: f64,
        z1: f64,
        rot: f64,
    },
    /// Takes down the home lot's garage (sold back for `objectRules.resale` of its price).
    SellGarage {
        household: f64,
    },
    /// A porch over a door of the home (its edge, `h` or `v`, on the ground storey), on the door's outdoor side; content `build.porch`.
    BuildPorch {
        household: f64,
        axis: Axis,
        x: f64,
        z: f64,
    },
    /// Takes down the porch over a door of the home (sold back for `objectRules.resale` of its price).
    RemovePorch {
        household: f64,
        axis: Axis,
        x: f64,
        z: f64,
    },
    /// A porch piece on the home lot: tiles `x .. x + w` × `z .. z + d` (as turned), facing `rot`; content `build.porchPost`, or `porchCanopy` / `porchStep` a tile.
    BuildPorchPiece {
        household: f64,
        kind: PorchPieceKind,
        x: f64,
        z: f64,
        w: f64,
        d: f64,
        rot: f64,
    },
    /// Takes down the porch piece of `kind` on tile (x, z) of the home lot (sold back for `objectRules.resale` of its price).
    RemovePorchPiece {
        household: f64,
        kind: PorchPieceKind,
        x: f64,
        z: f64,
    },
    /// New residents move into the household's home (`bonds` index into `sims`); `name` renames the household.
    MoveIn {
        household: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        sims: Vec<SimSpawn>,
        bonds: Vec<MoveInBond>,
    },
    /// The resident's own routine blocks (the whole list).
    SetRoutines {
        sim: f64,
        routines: Vec<RoutineIn>,
    },
    /// The routine template of the resident's household.
    SetHouseholdRoutines {
        sim: f64,
        routines: Vec<RoutineIn>,
    },
    SkipHouseholdRoutine {
        sim: f64,
        routine: f64,
        skip: bool,
    },
    AddGoal {
        sim: f64,
        goal: GoalIn,
    },
    RemoveGoal {
        sim: f64,
        index: f64,
    },
    /// Higher on the list steers more.
    MoveGoal {
        sim: f64,
        index: f64,
        to: f64,
    },
    AcceptSuggestion {
        sim: f64,
        index: f64,
    },
    DismissSuggestion {
        sim: f64,
        index: f64,
    },
    /// Yes or no to what a resident asked to buy (a yes buys and places it).
    AcceptPurchase {
        sim: f64,
    },
    DeclinePurchase {
        sim: f64,
    },
    /// The land shaped (Build mode's Land tab), see `ShapeLandCommand`.
    ShapeLand(ShapeLandCommand),
}

/// The land part of a `ShapeLandMeta`: `Partial<Omit<LandFile, 'h' | 'wl' | 'flow'>>` with `h`, `wl` and `flow` as codes by tile index.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShapeLandLand {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub v: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cell: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cols: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rows: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tile: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cover: Option<Vec<f64>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seeded: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub h: Option<BTreeMap<u32, String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wl: Option<BTreeMap<u32, String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flow: Option<BTreeMap<u32, String>>,
}

/// One road's whole list of bridges in a `ShapeLandMeta` (an empty one: none).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShapeLandRoad {
    pub bridges: Vec<[f64; 2]>,
}

/// What a `shapeLand` command changes in the world's `meta`: the land's touched tiles, the zones derived from it, and
/// the bridges its water made (`roads`: by road index, each road's whole list, `RoadPlan.bridges`; an empty one none).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShapeLandMeta {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub land: Option<ShapeLandLand>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zones: Option<Vec<WorldZone>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roads: Option<BTreeMap<u32, ShapeLandRoad>>,
}

/// `meta` with a `shapeLand` stroke's `patch` merged in as the simulation merges it: `land.h`,
/// `land.wl` and `land.flow` (once either has one) tile by tile, the land's other fields and `zones` replaced, a road's `bridges` replaced
/// (none: taken away). A new object (and a new `land`, new `roads` and new road objects where they
/// changed), `meta` left as it is; null with nothing to merge.
pub fn merge_shape_land(meta: Option<&WorldMeta>, patch: &ShapeLandMeta) -> Option<WorldMeta> {
    if patch.land.is_none() && patch.zones.is_none() && patch.roads.is_none() {
        return meta.cloned();
    }
    let mut out: WorldMeta = match meta {
        Some(m) => m.clone(),
        None => serde_json::from_str("{}").expect("an empty WorldMeta"),
    };
    if let Some(p) = &patch.land {
        let old = out.land.take();
        // shortcut: a first stroke without `cols`/`rows` (NaN tiles in JS, an empty list) gets 0 here.
        let mut land = old.clone().unwrap_or(LandFile {
            v: 1.0,
            cell: 2.0,
            cols: 0.0,
            rows: 0.0,
            tile: 64.0,
            h: Vec::new(),
            wl: Vec::new(),
            flow: None,
            cover: Vec::new(),
            seeded: String::new(),
        });
        if let Some(x) = p.v {
            land.v = x;
        }
        if let Some(x) = p.cell {
            land.cell = x;
        }
        if let Some(x) = p.cols {
            land.cols = x;
        }
        if let Some(x) = p.rows {
            land.rows = x;
        }
        if let Some(x) = p.tile {
            land.tile = x;
        }
        if let Some(x) = &p.cover {
            land.cover = x.clone();
        }
        if let Some(x) = &p.seeded {
            land.seeded = x.clone();
        }
        let tiles = ((land.cols / land.tile).ceil() * (land.rows / land.tile).ceil()) as usize;
        let merged = |old: Option<&Vec<String>>, by: Option<&BTreeMap<u32, String>>| {
            let mut codes: Vec<String> = (0..tiles)
                .map(|t| old.and_then(|o| o.get(t)).cloned().unwrap_or_default())
                .collect();
            for (&t, code) in by.into_iter().flatten() {
                let t = t as usize;
                if t >= codes.len() {
                    codes.resize(t + 1, String::new());
                }
                codes[t] = code.clone();
            }
            codes
        };
        let old_ref = old.as_ref();
        land.h = merged(old_ref.map(|l| &l.h), p.h.as_ref());
        land.wl = merged(old_ref.map(|l| &l.wl), p.wl.as_ref());
        if old_ref.is_some_and(|l| l.flow.is_some()) || p.flow.is_some() {
            land.flow = Some(merged(
                old_ref.and_then(|l| l.flow.as_ref()),
                p.flow.as_ref(),
            ));
        }
        out.land = Some(land);
    }
    if let Some(zones) = &patch.zones {
        out.zones = Some(zones.clone());
    }
    if let (Some(by), Some(roads)) = (&patch.roads, out.roads.as_mut()) {
        for (&i, road_patch) in by {
            let Some(road) = roads.get_mut(i as usize) else {
                continue;
            };
            road.bridges = if road_patch.bridges.is_empty() {
                None
            } else {
                Some(road_patch.bridges.clone())
            };
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header(land: ShapeLandLand) -> ShapeLandLand {
        ShapeLandLand {
            v: Some(1.0),
            cell: Some(2.0),
            cols: Some(200.0),
            rows: Some(100.0),
            tile: Some(64.0),
            cover: Some(vec![5000.0, 0.0]),
            seeded: Some("drawn".to_string()),
            ..land
        }
    }

    fn tiles(pairs: &[(u32, &str)]) -> Option<BTreeMap<u32, String>> {
        Some(pairs.iter().map(|&(t, c)| (t, c.to_string())).collect())
    }

    fn codes(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    fn blank_meta() -> WorldMeta {
        serde_json::from_str(r#"{"name":"Elmbury"}"#).unwrap()
    }

    #[test]
    fn the_first_stroke_makes_the_land_a_later_one_merges_its_tiles_and_replaces_the_zones() {
        let meta = blank_meta();
        let first = merge_shape_land(
            Some(&meta),
            &ShapeLandMeta {
                land: Some(header(ShapeLandLand {
                    h: tiles(&[(0, "AAA"), (5, "BBB")]),
                    wl: tiles(&[(5, "WWW")]),
                    ..Default::default()
                })),
                zones: Some(vec![]),
                roads: None,
            },
        )
        .unwrap();
        let fl = first.land.as_ref().unwrap();
        assert_eq!(fl.h, codes(&["AAA", "", "", "", "", "BBB", "", ""]));
        assert_eq!(fl.wl, codes(&["", "", "", "", "", "WWW", "", ""]));
        assert_eq!(first.name.as_deref(), Some("Elmbury"));
        assert!(meta.land.is_none());
        let second = merge_shape_land(
            Some(&first),
            &ShapeLandMeta {
                land: Some(ShapeLandLand {
                    h: tiles(&[(5, "CCC"), (7, "DDD")]),
                    wl: tiles(&[(5, "")]),
                    cover: Some(vec![5000.0, 1.0]),
                    ..Default::default()
                }),
                ..Default::default()
            },
        )
        .unwrap();
        let sl = second.land.as_ref().unwrap();
        assert_eq!(sl.h, codes(&["AAA", "", "", "", "", "CCC", "", "DDD"]));
        assert!(sl.wl.iter().all(|c| c.is_empty()));
        assert_eq!(sl.cover, vec![5000.0, 1.0]);
        assert_eq!(second.zones, Some(vec![]));
        assert_eq!(first.land.as_ref().unwrap().h[5], "BBB");
    }

    #[test]
    fn a_rivers_way_merges_by_tile_once_there_is_one_a_land_without_leaves_none() {
        let first = merge_shape_land(
            None,
            &ShapeLandMeta {
                land: Some(header(ShapeLandLand {
                    h: tiles(&[(0, "AAA")]),
                    wl: tiles(&[]),
                    ..Default::default()
                })),
                ..Default::default()
            },
        )
        .unwrap();
        assert!(first.land.as_ref().unwrap().flow.is_none());
        let patch = |land: ShapeLandLand| ShapeLandMeta {
            land: Some(land),
            ..Default::default()
        };
        let ran = merge_shape_land(
            Some(&first),
            &patch(ShapeLandLand {
                wl: tiles(&[(2, "WWW")]),
                flow: tiles(&[(2, "FFF")]),
                ..Default::default()
            }),
        )
        .unwrap();
        let want = Some(codes(&["", "", "FFF", "", "", "", "", ""]));
        assert_eq!(ran.land.as_ref().unwrap().flow, want);
        let kept = merge_shape_land(
            Some(&ran),
            &patch(ShapeLandLand {
                h: tiles(&[(3, "GGG")]),
                ..Default::default()
            }),
        )
        .unwrap();
        assert_eq!(kept.land.as_ref().unwrap().flow, want);
        let moved = merge_shape_land(
            Some(&kept),
            &patch(ShapeLandLand {
                flow: tiles(&[(2, ""), (6, "HHH")]),
                ..Default::default()
            }),
        )
        .unwrap();
        assert_eq!(
            moved.land.as_ref().unwrap().flow,
            Some(codes(&["", "", "", "", "", "", "HHH", ""]))
        );
        assert_eq!(ran.land.as_ref().unwrap().flow.as_ref().unwrap()[2], "FFF");
    }

    // not ported: shapeLandMeta "tiles coded by encodeTiles decode from the merged land" needs game/land (blankLand, encodeTiles, decodeLand).

    #[test]
    fn a_strokes_bridges_replace_its_roads_lists_the_other_roads_the_same_objects() {
        let meta: WorldMeta = serde_json::from_str(
            r#"{"name":"Elmbury","roads":[
                {"points":[[0,0],[100,0]],"width":7,"ends":["join","join"],"kind":"street"},
                {"points":[[0,50],[100,50]],"width":7,"ends":["join","join"],"kind":"street","bridge":[10,20]}]}"#,
        )
        .unwrap();
        let bridge_patch = |bridges: Vec<[f64; 2]>| ShapeLandMeta {
            roads: Some(BTreeMap::from([(0, ShapeLandRoad { bridges })])),
            ..Default::default()
        };
        let bridged = merge_shape_land(Some(&meta), &bridge_patch(vec![[40.0, 60.0]])).unwrap();
        let roads = bridged.roads.as_ref().unwrap();
        assert_eq!(roads[0].bridges, Some(vec![[40.0, 60.0]]));
        assert_eq!(roads[1], meta.roads.as_ref().unwrap()[1]);
        assert!(meta.roads.as_ref().unwrap()[0].bridges.is_none());
        let gone = merge_shape_land(Some(&bridged), &bridge_patch(vec![])).unwrap();
        assert!(gone.roads.as_ref().unwrap()[0].bridges.is_none());
    }

    #[test]
    fn nothing_to_merge_leaves_meta_as_it_is() {
        let meta = blank_meta();
        assert_eq!(
            merge_shape_land(Some(&meta), &ShapeLandMeta::default()),
            Some(meta)
        );
    }
}
