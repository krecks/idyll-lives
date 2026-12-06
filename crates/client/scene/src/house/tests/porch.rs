//! porch.test.ts: porches over the simulation's doors, the viewed lot's going with its wall in the cutaway, porch
//! pieces in the house's colours, and every storey in the lot's look. Not here: the two cases through the street
//! (`planStreet`, S-06's) and the town's `frontPorch` (`game/town.ts`, not ported yet): see notes/S-01.md.

use super::*;
use crate::geometry::{Cut, LOOK};
use client_base::content_types_b::{RoofColorDef, RoofShape as Shape, RoofStyleDef};
use client_base::protocol_world::{PorchInfo, PorchPieceInfo, PorchPieceKind};
use std::collections::BTreeSet;

fn porch(x: f64, z: f64, out: f64, axis: Axis) -> PorchInfo {
    PorchInfo {
        plot: 0.0,
        axis,
        x,
        z,
        out,
    }
}

/// A house box 3..14 × 5..14 whose front is its z1 side, the path meeting it at x 8.5, a porch over its front door.
fn spec<'a>() -> SilhouetteSpec<'a> {
    SilhouetteSpec {
        x0: 3.0,
        z0: 5.0,
        x1: 14.0,
        z1: 14.0,
        lot: [0.0, 0.0],
        front: [0.0, 1.0],
        door: Some(8.5),
        porches: Some(vec![porch(8.0, 14.0, 1.0, Axis::H)]),
        ..Default::default()
    }
}

fn door(x: f64) -> Opening {
    opening(Axis::H, x, 14.0, DoorOrWindow::Door)
}

fn pd(axis: Axis, plane: f64, n: [f64; 3], mid: f64) -> PorchDoor {
    PorchDoor {
        axis,
        plane,
        n,
        mid,
    }
}

#[test]
fn a_porch_stands_over_the_door_the_simulation_has_it_over() {
    assert_eq!(
        porch_doors(&spec()),
        vec![pd(Axis::H, 14.07, [0.0, 0.0, 1.0], 8.5)]
    );
    assert_eq!(
        porch_doors(&SilhouetteSpec {
            porches: Some(vec![porch(5.0, 5.0, -1.0, Axis::H)]),
            ..spec()
        }),
        vec![pd(Axis::H, 4.93, [0.0, 0.0, -1.0], 5.5)]
    );
    assert_eq!(
        porch_doors(&SilhouetteSpec {
            porches: Some(vec![]),
            ..spec()
        }),
        vec![]
    );
    assert_eq!(
        porch_doors(&SilhouetteSpec {
            porches: None,
            ..spec()
        }),
        vec![]
    );
    assert_eq!(
        porch_doors(&SilhouetteSpec {
            porches: Some(vec![porch(8.0, 12.0, 1.0, Axis::H)]),
            ..spec()
        }),
        vec![]
    );
    assert_eq!(
        porch_doors(&SilhouetteSpec {
            porches: Some(vec![porch(8.0, 12.0, 1.0, Axis::H)]),
            dressing_only: true,
            ..spec()
        })
        .len(),
        1
    );
    let west = SilhouetteSpec {
        front: [-1.0, 0.0],
        door: Some(9.5),
        porches: Some(vec![porch(3.0, 9.0, -1.0, Axis::V)]),
        ..spec()
    };
    assert_eq!(
        porch_doors(&west),
        vec![pd(Axis::V, 2.93, [-1.0, 0.0, 0.0], 9.5)]
    );
}

/// Vertex positions, rounded to the millimetre, sorted.
fn mm(g: &Geo) -> Vec<String> {
    let mut out: Vec<String> = points(g)
        .iter()
        .map(|p| {
            p.iter()
                .map(|v| format!("{:.3}", client_base::js::round(v * 1000.0) / 1000.0 + 0.0))
                .collect::<Vec<_>>()
                .join(",")
        })
        .collect();
    out.sort();
    out
}

fn kinds(g: &Geo, masks: bool) -> BTreeSet<String> {
    g.cut()
        .chunks(4)
        .map(|c| {
            if masks {
                format!("{}:{}:{}", c[1], c[0], c[2])
            } else {
                format!("{}:{}", c[1], c[0])
            }
        })
        .collect()
}

fn lamp(v: [f64; 5], look: Option<u32>) -> Lamp {
    (v, look)
}

#[test]
fn the_viewed_lots_porch_is_the_neighbours() {
    let planner = HousePlanner::new();
    let neighbour = planner.silhouettes(&[spec()], &[door(8.0)], None);
    let viewed = planner.silhouettes(
        &[SilhouetteSpec {
            dressing_only: true,
            ..spec()
        }],
        &[door(8.0)],
        None,
    );
    assert!(viewed.part("silhouettePlinth").empty());
    let roof = mm(viewed.part("silhouetteRoofs"));
    assert!(!roof.is_empty());
    let all: std::collections::HashSet<String> =
        mm(neighbour.part("silhouetteRoofs")).into_iter().collect();
    assert_eq!(
        roof.iter()
            .filter(|p| !all.contains(*p))
            .collect::<Vec<_>>(),
        Vec::<&String>::new()
    );
    assert_eq!(
        neighbour.lamps,
        vec![lamp([9.22, 1.75, 14.15, 0.0, 1.0], None)]
    );
    assert_eq!(
        viewed.lamps,
        vec![lamp([9.22, 1.75, 14.15, 0.0, 1.0], Some(LOOK::NegZ))]
    );
    let set = |l: &[(u32, u32)]| {
        l.iter()
            .map(|(k, m)| format!("{k}:{m}:{m}"))
            .collect::<BTreeSet<_>>()
    };
    assert_eq!(
        kinds(viewed.part("silhouetteTrim"), true),
        set(&[
            (Cut::Keep, LOOK::All),
            (Cut::Clamp, LOOK::NegZ),
            (Cut::Hide, LOOK::NegZ)
        ])
    );
    assert_eq!(
        kinds(viewed.part("silhouetteRoofs"), true),
        set(&[(Cut::Hide, LOOK::NegZ)])
    );
    for name in [
        "silhouetteTrim",
        "silhouetteRoofs",
        "silhouetteWalls",
        "silhouetteBrick",
    ] {
        assert!(kinds(neighbour.part(name), true).len() <= 1, "{name}");
    }
    for name in [
        "silhouetteRoofs",
        "silhouetteTrim",
        "silhouetteWalls",
        "silhouetteBrick",
    ] {
        for p in points(viewed.part(name)) {
            assert!(p[2] > 14.0 - 0.07, "{name}: {p:?}");
        }
    }
    let none = planner.silhouettes(
        &[SilhouetteSpec {
            dressing_only: true,
            porches: Some(vec![]),
            ..spec()
        }],
        &[door(8.0)],
        None,
    );
    assert_eq!(none.lamps, vec![]);
    assert!(none.parts.iter().all(|p| p.geo.empty()));
}

#[test]
fn the_players_house_in_the_menus_town_has_its_porch() {
    let home = HousePlanner::new().silhouettes(
        &[SilhouetteSpec {
            home: true,
            ..spec()
        }],
        &[door(8.0)],
        None,
    );
    assert_eq!(home.lamps, vec![lamp([9.22, 1.75, 14.15, 0.0, 1.0], None)]);
}

fn piece(kind: PorchPieceKind, x: f64, z: f64, w: f64, d: f64, rot: f64) -> PorchPieceInfo {
    PorchPieceInfo {
        plot: 0.0,
        kind,
        x,
        z,
        w,
        d,
        rot,
    }
}

/// The sRGB colour (`#RRGGBB`) of a geometry's first vertex.
fn colour(g: &Geo) -> String {
    hex(g.col(), 0)
}

#[test]
fn porch_pieces_are_the_porchs_parts_in_the_houses_colours() {
    let planner = HousePlanner::new();
    let scheme = house_scheme(0.0, 0.0);
    let pieces = vec![
        piece(PorchPieceKind::Post, 16.0, 16.0, 1.0, 1.0, 0.0),
        piece(PorchPieceKind::Canopy, 15.0, 15.0, 2.0, 3.0, 0.0),
        piece(PorchPieceKind::Step, 15.0, 15.0, 2.0, 3.0, 1.0),
    ];
    let plan = planner.silhouettes(
        &[SilhouetteSpec {
            dressing_only: true,
            porches: Some(vec![]),
            pieces: Some(pieces.clone()),
            ..spec()
        }],
        &[],
        None,
    );
    let roof = plan.part("silhouetteRoofs");
    assert_eq!(colour(roof), scheme.roof.to_uppercase());
    let gables = plan.part(if scheme.brick {
        "silhouetteBrick"
    } else {
        "silhouetteWalls"
    });
    assert_eq!(colour(gables), scheme.wall.to_uppercase());
    for (k, a, b) in [(0, 15.0, 17.0), (2, 15.0, 18.0)] {
        let vals: Vec<f64> = points(roof).iter().map(|p| p[k]).collect();
        let (lo, hi) = (
            vals.iter().copied().fold(f64::INFINITY, f64::min),
            vals.iter().copied().fold(f64::NEG_INFINITY, f64::max),
        );
        assert!(
            lo > a - 0.07 && lo < a && hi < b + 0.07 && hi > b,
            "{k}: {lo} {hi}"
        );
    }
    let top = points(roof)
        .iter()
        .map(|p| p[1])
        .fold(f64::NEG_INFINITY, f64::max);
    let ridge: Vec<f64> = points(roof)
        .iter()
        .filter(|p| p[1] > top - 0.001)
        .map(|p| p[0])
        .collect();
    assert!(!ridge.is_empty());
    assert!(ridge.iter().all(|x| (x - 16.0).abs() < 0.12));
    let trim = plan.part("silhouetteTrim");
    let tall = points(trim)
        .iter()
        .filter(|p| p[0] > 16.4 && p[0] < 16.6 && p[2] > 16.4 && p[2] < 16.6)
        .map(|p| p[1])
        .fold(0f64, f64::max);
    assert!(close(tall, 2.34, 2));
    for g in [trim, roof] {
        assert!(g.cut().chunks(4).all(|c| c[1] as u32 == Cut::Keep));
    }
    assert_eq!(plan.lamps.len(), 1);
    let ([lx, ly, lz, nx, nz], look) = plan.lamps[0];
    assert_eq!([lx, lz, nx, nz], [16.0, 17.65, 0.0, 0.0]);
    assert_eq!(look, None);
    assert!(ly > 1.75);
    assert!(ly + 0.12 < 2.34);
    let bare = planner.silhouettes(
        &[SilhouetteSpec {
            dressing_only: true,
            porches: Some(vec![]),
            pieces: Some(
                pieces
                    .into_iter()
                    .filter(|p| p.kind != PorchPieceKind::Canopy)
                    .collect(),
            ),
            ..spec()
        }],
        &[],
        None,
    );
    assert_eq!(bare.lamps, vec![]);
}

#[test]
fn a_canopy_piece_against_the_viewed_houses_wall_goes_with_it_in_the_cutaway() {
    let planner = HousePlanner::new();
    let front = piece(PorchPieceKind::Canopy, 6.0, 14.0, 2.0, 2.0, 0.0);
    let side = piece(PorchPieceKind::Canopy, 1.0, 7.0, 2.0, 3.0, 3.0);
    let walled = |axis: Axis, x: f64, z: f64| {
        matches!(
            (axis, x as i64, z as i64),
            (Axis::H, 6, 14) | (Axis::H, 7, 14) | (Axis::V, 3, 8)
        )
    };
    let plan = planner.silhouettes(
        &[SilhouetteSpec {
            dressing_only: true,
            porches: Some(vec![]),
            pieces: Some(vec![front.clone(), side]),
            walled: Some(&walled),
            ..spec()
        }],
        &[],
        None,
    );
    assert_eq!(
        plan.lamps.iter().map(|l| l.1).collect::<Vec<_>>(),
        vec![Some(LOOK::NegZ), Some(LOOK::PosX)]
    );
    let want: BTreeSet<String> = [
        format!("{}:{}", Cut::Hide, LOOK::NegZ),
        format!("{}:{}", Cut::Hide, LOOK::PosX),
    ]
    .into_iter()
    .collect();
    assert_eq!(kinds(plan.part("silhouetteRoofs"), false), want);
    let free = planner.silhouettes(
        &[SilhouetteSpec {
            dressing_only: true,
            porches: Some(vec![]),
            pieces: Some(vec![PorchPieceInfo {
                z: 16.0,
                ..front.clone()
            }]),
            walled: Some(&walled),
            ..spec()
        }],
        &[],
        None,
    );
    assert_eq!(
        free.lamps.iter().map(|l| l.1).collect::<Vec<_>>(),
        vec![None]
    );
    let far = planner.silhouettes(
        &[SilhouetteSpec {
            porches: Some(vec![]),
            pieces: Some(vec![front]),
            walled: Some(&walled),
            ..spec()
        }],
        &[],
        None,
    );
    assert_eq!(
        far.lamps.iter().map(|l| l.1).collect::<Vec<_>>(),
        vec![None]
    );
    for g in [free.part("silhouetteRoofs"), far.part("silhouetteRoofs")] {
        assert!(g.cut().chunks(4).all(|c| c[1] as u32 == Cut::Keep));
    }
}

// ---- the look ----

const DEPTH: f64 = 12.0;
const W: f64 = 12.0;

/// A box house 6 × 5 from (ox + 2, 2) on both storeys of a lot at (ox, 0), front door on its z 2 side.
fn two_storeys(ox: f64, roof: Option<[f64; 2]>) -> WorldStructure {
    let mut walls = Vec::new();
    let width = ox + W;
    let mut rooms = vec![0u16; (width * DEPTH * 2.0) as usize];
    for k in 0..2 {
        let z0 = 2.0 + k as f64 * DEPTH;
        for x in 0..6 {
            let x = ox + 2.0 + x as f64;
            walls.push(wall(Axis::H, x, z0));
            walls.push(wall(Axis::H, x, z0 + 5.0));
        }
        for z in 0..5 {
            let z = z0 + z as f64;
            walls.push(wall(Axis::V, ox + 2.0, z));
            walls.push(wall(Axis::V, ox + 8.0, z));
        }
        for z in 0..5 {
            for x in 0..6 {
                rooms[((z0 as usize + z) as f64 * width + ox + 2.0 + x as f64) as usize] = k + 1;
            }
        }
    }
    let openings = vec![opening(Axis::H, ox + 4.0, 2.0, DoorOrWindow::Door)];
    let mut plot = json!({ "id": 0, "name": "0", "x": ox, "z": 0, "w": W, "d": DEPTH, "public": false, "entry": null, "house": [ox + 2.0, 2, ox + 8.0, 7], "storeys": 2 });
    if let Some(r) = roof {
        plot["roof"] = json!(r);
    }
    world(
        json!({ "width": width, "depth": DEPTH * 2.0, "storeyDepth": DEPTH, "storeys": 2, "walls": walls, "openings": openings, "rooms": rooms, "plots": [plot] }),
    )
}

/// A lot whose rows upstairs would have given another look.
fn lot_x() -> f64 {
    (0..200)
        .map(|x| x as f64)
        .find(|x| {
            let (a, b) = (house_scheme(*x, 0.0), house_scheme(*x, DEPTH));
            a.brick != b.brick && a.roof != b.roof
        })
        .expect("such a lot")
}

/// The game's house: each storey's outside walls (finish and colour) and roof, and the roof's colour over the top one.
fn game(planner: &HousePlanner, w: &WorldStructure) -> (Vec<(String, String, bool)>, String) {
    let all = |_: f64, _: f64| true;
    let never = |_: f64, _: f64| false;
    let mut out = Vec::new();
    let mut roof = String::new();
    for k in 0..2 {
        let build = if k == 0 {
            StoreyBuild {
                covered: Some(&all),
                ..Default::default()
            }
        } else {
            StoreyBuild {
                upper: true,
                covered: Some(&never),
                ..Default::default()
            }
        };
        let plan = planner
            .build(w, Some(&view(lot_x(), k as f64 * DEPTH, W, DEPTH)), &build)
            .expect("a house");
        let ext = plan.part("wallsExterior").unwrap();
        let r = &plan.part("roof").unwrap().geo;
        out.push((
            ext.surface.key().unwrap_or("").to_string(),
            colour(&ext.geo),
            r.empty(),
        ));
        if !r.empty() {
            roof = colour(r);
        }
    }
    (out, roof)
}

/// The street's silhouette of it: its walls (finish and colour) and roof.
fn street(planner: &HousePlanner, w: &WorldStructure) -> (String, String, String) {
    let plot = &w.plots[0];
    let [x0, z0, x1, z1] = plot.house.unwrap();
    let layout = layout_of(w);
    let plan = planner.silhouettes(
        &[SilhouetteSpec {
            x0,
            z0,
            x1,
            z1,
            lot: [plot.x, plot.z],
            front: [0.0, -1.0],
            storeys: Some(2.0),
            roof: plot.roof,
            ..Default::default()
        }],
        &w.openings,
        Some(&layout),
    );
    let walls = plan
        .parts
        .iter()
        .find(|p| (p.name == "silhouetteWalls" || p.name == "silhouetteBrick") && !p.geo.empty())
        .unwrap();
    (
        walls.surface.key().unwrap_or("").to_string(),
        colour(&walls.geo),
        colour(plan.part("silhouetteRoofs")),
    )
}

#[test]
fn every_storey_of_the_games_house_has_the_lots_look() {
    let planner = HousePlanner::new();
    let w = two_storeys(lot_x(), None);
    let seen = street(&planner, &w);
    let (own, roof) = game(&planner, &w);
    let scheme = house_scheme(lot_x(), 0.0);
    assert_eq!(seen.1, scheme.wall.to_uppercase());
    for s in &own {
        assert_eq!(s.0, seen.0);
        assert_eq!(s.1, seen.1);
    }
    assert!(own[0].2, "no roof on the ground storey");
    assert_eq!(roof, seen.2);
    assert_eq!(roof, scheme.roof.to_uppercase());
}

#[test]
fn the_roof_the_player_chose_on_the_top_storey_as_on_its_silhouette() {
    let mut planner = HousePlanner::new();
    planner.set_looks(HouseLooks {
        roofs: Some(vec![RoofStyleDef {
            id: "gable".into(),
            label: "Gable".into(),
            shape: Shape::Gable,
            pitch: Some(30.0),
        }]),
        roof_colors: Some(vec![
            RoofColorDef {
                id: "a".into(),
                label: "A".into(),
                color: "#112233".into(),
            },
            RoofColorDef {
                id: "b".into(),
                label: "B".into(),
                color: "#A1B2C3".into(),
            },
        ]),
        ..Default::default()
    });
    let w = two_storeys(lot_x(), Some([0.0, 1.0]));
    assert_eq!(game(&planner, &w).1, "#A1B2C3");
    assert_eq!(street(&planner, &w).2, "#A1B2C3");
}
