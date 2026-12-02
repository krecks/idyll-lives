//! The open world round a town as its draft holds it: a port of the shapes in web/src/game/macro.ts, centre.ts, landFollow.ts and uses.ts (W0-120).

use crate::land::Land;
use crate::roads_basics::Pt;
use crate::world_code::WorldKind;
use client_base::protocol_town::{
    CarPark, LandSize, ParkingBay, Relief, Rle, TownArea, TownPlace, WorldZone,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// A main town's centre: its outline (`WorldMeta.centre`), its square, its high street (`road` from `s0` to `s1` m along it).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Centre {
    pub area: f64,
    pub poly: Vec<Pt>,
    pub square: Option<Vec<Pt>>,
    pub road: f64,
    pub s0: f64,
    pub s1: f64,
    /// How far the outline reaches either side of the street (m), and the square along it (`outline`).
    pub band: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<CentreAt>,
}

/// `Centre.at`: where along the street the centre sits (`side` is 1 or -1).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CentreAt {
    pub s: f64,
    pub w: f64,
    pub d: f64,
    pub side: i8,
    pub front: f64,
}

/// A town's or a village's gentle ground as `gentleUnder` fitted it: the area's box as the draft has it
/// (`open.areas`: what it is matched by), the box the plane covers (the area's, grown by its own
/// streets and the lots by it), and the plane, `a + bx (x - cx) + bz (z - cz)` m. Kept with a laid
/// town (`open.gentle`; not in its town file nor its code), so step 2's edits ease the land to the
/// planes it was laid with: a lot removed refits nothing, and the land moves only round it.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct GentlePlane {
    pub area: GentleArea,
    /// (The TS's `box`, a word Rust keeps.)
    #[serde(rename = "box")]
    pub bbox: GentleBox,
    pub a: f64,
    pub bx: f64,
    pub bz: f64,
    pub cx: f64,
    pub cz: f64,
}

/// `GentlePlane.area`: the area's box (x, z, width, depth).
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct GentleArea {
    pub x: f64,
    pub z: f64,
    pub w: f64,
    pub d: f64,
}

/// `GentlePlane.box` (named `bbox` here: `box` is a keyword).
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct GentleBox {
    pub x0: f64,
    pub z0: f64,
    pub x1: f64,
    pub z1: f64,
}

/// The uses over a world: `cols` x `rows` cells of `USE_CELL` m, row-major, run-length `[count, code, ...]`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UseLayer {
    pub v: u8,
    pub cols: f64,
    pub rows: f64,
    pub cells: Vec<f64>,
}

/// The side of the land a place's water is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LandSide {
    Zmin,
    Zmax,
}

/// `LandPlan.river`: where it runs: its middle `c`, how it tilts, how far its meanders swing, their noise's offset `k`, and the calm reach by the site.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlanRiver {
    pub c: f64,
    pub tilt: f64,
    pub amp: f64,
    pub k: f64,
    pub reach: [f64; 2],
}

/// `LandPlan.lake`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlanLake {
    pub x: f64,
    pub z: f64,
    pub rx: f64,
    pub rz: f64,
}

/// One of `LandPlan.ponds`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlanPond {
    pub x: f64,
    pub z: f64,
    pub r: f64,
}

/// A place's land before any town is laid on it, as its own seed plans it (`planLand`): its size,
/// the side its water is on (the main town's, as it faces it), the main town's site (the middle of
/// its box: on flat dry ground, by the shore), the level the towns are built at (the land's height
/// there, m: the land field's 0), the mountains' height, and its water: a river across it, a lake,
/// an island's coast, ponds. A town laid on a land whose water is as planned uses these, so its
/// bridges and causeways are as a generated world's.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LandPlan {
    /// Always 1.
    pub v: u8,
    pub kind: WorldKind,
    pub seed: f64,
    pub size: LandSize,
    pub side: LandSide,
    pub site: Pt,
    pub level: f64,
    pub massif: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub river: Option<PlanRiver>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lake: Option<PlanLake>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coast: Option<Vec<Pt>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ponds: Option<Vec<PlanPond>>,
}

/// One of `OpenWorldDraft.centre`: a centre's area, outline and square.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CentreOutline {
    pub area: f64,
    pub poly: Vec<Pt>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub square: Option<Vec<Pt>>,
}

/// `OpenWorldDraft.heights`: the land's height (m) per 8 m cell, row-major from the world's corner.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct DraftHeights {
    pub cell: f64,
    pub cols: f64,
    pub rows: f64,
    pub h: Vec<f32>,
}

/// A big world's areas, land and parking, as the town file carries them (`assembleTown`).
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct OpenWorldDraft {
    /// Area 0 is the main town.
    pub areas: Vec<TownArea>,
    pub zones: Vec<WorldZone>,
    /// The water's tiles (1 m, row-major over the world), run-length (`Rle`).
    pub water: Rle,
    /// The height (m) each outdoor plot is levelled to, by plot index.
    pub pads: BTreeMap<u32, f64>,
    /// The public parking's bays (`parking.ts`): where a car parked in each stands and faces, by area.
    pub parking: Vec<ParkingBay>,
    /// The car parks the bays make up (`parking.ts` `carParkAt`).
    pub car_parks: Option<Vec<CarPark>>,
    /// The places the tags name, and the main town's centre (its outline and its square).
    pub places: Option<Vec<TownPlace>>,
    pub centre: Option<Vec<CentreOutline>>,
    /// Each centre's high street, to narrow its outline again once lots are given up; not in the town file.
    pub high_streets: Option<Vec<Centre>>,
    /// The centres' squares (kept clear of lots: `withGarden`); not in the town file.
    pub squares: Option<Vec<Vec<Pt>>>,
    /// How high the land stands over the level the towns are built at (`reliefOf`); none in a classic world.
    pub relief: Option<Relief>,
    /// The land's height (m) per 8 m cell (`heightsOf`); none in a classic world or one laid again on a shaped land, and not in the town file.
    pub heights: Option<DraftHeights>,
    /// The land as a height field, once the player has shaped it or the town was laid again on it.
    pub land: Option<Land>,
    /// How the place's land was planned (`LandPlan`).
    pub plan: Option<LandPlan>,
    /// Where the main town was laid (the middle of its box, m).
    pub site: Option<Pt>,
    /// The gentle ground the town was laid with, an area's plane each; not in the town file nor the world's code.
    pub gentle: Option<Vec<GentlePlane>>,
    /// What the player painted the land to be used for in step 2 (`uses.ts`), while the new game is set up.
    pub uses: Option<UseLayer>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan() -> LandPlan {
        LandPlan {
            v: 1,
            kind: WorldKind::River,
            seed: 7.0,
            size: LandSize::Small,
            side: LandSide::Zmin,
            site: [10.0, 20.0],
            level: 1.5,
            massif: 0.0,
            river: Some(PlanRiver {
                c: 1.0,
                tilt: 0.1,
                amp: 2.0,
                k: 3.0,
                reach: [4.0, 5.0],
            }),
            lake: None,
            coast: None,
            ponds: Some(vec![PlanPond {
                x: 1.0,
                z: 2.0,
                r: 3.0,
            }]),
        }
    }

    #[test]
    fn plan_round_trips() {
        let p = plan();
        let text = serde_json::to_string(&p).unwrap();
        assert!(!text.contains("lake"));
        let back: LandPlan = serde_json::from_str(&text).unwrap();
        assert_eq!(back, p);
    }

    #[test]
    fn centre_and_uses_round_trip() {
        let c = Centre {
            area: 0.0,
            poly: vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0]],
            square: None,
            road: 2.0,
            s0: 0.0,
            s1: 9.0,
            band: 12.0,
            at: Some(CentreAt {
                s: 1.0,
                w: 2.0,
                d: 3.0,
                side: -1,
                front: 4.0,
            }),
        };
        let back: Centre = serde_json::from_str(&serde_json::to_string(&c).unwrap()).unwrap();
        assert_eq!(back, c);
        let u = UseLayer {
            v: 1,
            cols: 2.0,
            rows: 1.0,
            cells: vec![2.0, 0.0],
        };
        let back: UseLayer = serde_json::from_str(&serde_json::to_string(&u).unwrap()).unwrap();
        assert_eq!(back, u);
    }

    #[test]
    fn draft_clones_and_compares() {
        let mut pads = BTreeMap::new();
        pads.insert(3, 0.5);
        let d = OpenWorldDraft {
            areas: vec![],
            zones: vec![],
            water: vec![10.0, 0.0],
            pads,
            parking: vec![],
            car_parks: None,
            places: None,
            centre: Some(vec![CentreOutline {
                area: 0.0,
                poly: vec![[0.0, 0.0]],
                square: None,
            }]),
            high_streets: None,
            squares: None,
            relief: None,
            heights: Some(DraftHeights {
                cell: 8.0,
                cols: 1.0,
                rows: 1.0,
                h: vec![0.25],
            }),
            land: None,
            plan: Some(plan()),
            site: Some([1.0, 2.0]),
            gentle: Some(vec![GentlePlane {
                area: GentleArea {
                    x: 0.0,
                    z: 0.0,
                    w: 10.0,
                    d: 10.0,
                },
                bbox: GentleBox {
                    x0: 0.0,
                    z0: 0.0,
                    x1: 10.0,
                    z1: 10.0,
                },
                a: 1.0,
                bx: 0.0,
                bz: 0.0,
                cx: 5.0,
                cz: 5.0,
            }]),
            uses: None,
        };
        let mut e = d.clone();
        assert_eq!(e, d);
        e.pads.insert(4, 1.0);
        assert_ne!(e, d);
    }
}
