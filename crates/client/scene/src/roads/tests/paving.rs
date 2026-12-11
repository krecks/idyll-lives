//! The street's and the garden's hard ground toned by vertex (`paving.rs`) and the
//! town's paving (`town_paving.rs`). (The path looks are `floorings.rs`'s own.)

use crate::geometry::Geo;
use crate::roads::paving::*;
use crate::roads::road_meshes::{Parts, RoadMeshes, road_meshes};
use crate::roads::town_paving::*;
use client_base::protocol_town::{
    CarPark, ParkingBay, PathRect, PavedKind, PavedPiece, PlotInfo, RoadPlan, WorldMeta,
};
use client_worldgen::junctions::carriageway as kerb_to_kerb;
use client_worldgen::parking::{BAY_DEEP, BAY_LINES, BAY_WIDE};
use serde_json::json;

fn rect(x: f64, z: f64, w: f64, d: f64, look: Option<&str>) -> PathRect {
    PathRect {
        x,
        z,
        w,
        d,
        look: look.map(str::to_string),
    }
}

/// The red of the vertex nearest `(x, z)` in `g` (0..1, sRGB).
fn red_at(g: &Geo, x: f64, z: f64) -> f64 {
    let (mut best, mut at) = (f64::INFINITY, 0);
    for i in 0..g.pos().len() / 3 {
        let d = (g.pos()[i * 3] - x).hypot(g.pos()[i * 3 + 2] - z);
        if d < best {
            (best, at) = (d, i);
        }
    }
    f64::from(g.col()[at * 4]) / 255.0
}

fn paved(rects: &[PathRect], all: &[PathRect], ground: Option<&dyn PathGround>) -> Geo {
    let mut g = Geo::new();
    paved_rects(&mut g, rects, all, 0.014, ground);
    g
}

#[test]
fn a_path_is_darker_and_greener_at_its_sides_clean_down_its_middle_and_at_its_ends() {
    let path = rect(4.0, 2.0, 1.0, 6.0, None);
    let g = paved(
        std::slice::from_ref(&path),
        std::slice::from_ref(&path),
        None,
    );
    let (side, middle) = (red_at(&g, 4.0, 5.0), red_at(&g, 4.5, 5.0));
    assert!(side < middle * 0.75);
    assert!(middle > 0.88);
    // Greener at the side: its red under its green there.
    let i = (0..g.pos().len() / 3)
        .find(|i| g.pos()[i * 3] == 4.0 && g.pos()[i * 3 + 2] == 5.0)
        .unwrap();
    assert!(g.col()[i * 4] < g.col()[i * 4 + 1]);
    // The end, at a door or the pavement, is as its middle is.
    assert!(red_at(&g, 4.5, 2.0) > 0.88);
}

#[test]
fn a_side_another_path_goes_on_from_is_not_an_edge() {
    let (a, b) = (
        rect(0.0, 0.0, 3.0, 3.0, None),
        rect(3.0, 0.0, 3.0, 3.0, None),
    );
    let g = paved(std::slice::from_ref(&a), &[a.clone(), b], None);
    assert!(red_at(&g, 3.0, 1.5) > red_at(&g, 0.0, 1.5) * 1.2);
}

#[test]
fn a_drive_is_darker_where_wheels_run() {
    let drive = rect(0.0, 0.0, 3.0, 6.0, None);
    let g = paved(
        std::slice::from_ref(&drive),
        std::slice::from_ref(&drive),
        None,
    );
    // (Compared a metre apart along one line across it: the patches differ little there.)
    assert!(red_at(&g, 0.75, 3.0) < red_at(&g, 1.5, 3.0));
    assert!(red_at(&g, 2.25, 3.0) < red_at(&g, 1.5, 3.0));
}

struct Crease {
    lot: [f64; 4],
}

impl Crease {
    fn h(i: f64, j: f64) -> f64 {
        ((i * 7.0 + j * 13.0) % 5.0) * 0.11
    }
}

impl PathGround for Crease {
    fn pad(&self, x: f64, z: f64) -> Option<f64> {
        let l = self.lot;
        (x >= l[0] && x <= l[0] + l[2] && z >= l[1] && z <= l[1] + l[3]).then_some(1.25)
    }
    fn terrain(&self, x: f64, z: f64) -> f64 {
        let (i, j) = ((x / 2.0).floor(), (z / 2.0).floor());
        let (u, v) = (x / 2.0 - i, z / 2.0 - j);
        let h = Crease::h;
        if u + v <= 1.0 {
            return h(i, j) + (h(i + 1.0, j) - h(i, j)) * u + (h(i, j + 1.0) - h(i, j)) * v;
        }
        h(i + 1.0, j + 1.0)
            + (h(i, j + 1.0) - h(i + 1.0, j + 1.0)) * (1.0 - u)
            + (h(i + 1.0, j) - h(i + 1.0, j + 1.0)) * (1.0 - v)
    }
}

#[test]
fn off_a_lot_a_path_lies_on_the_terrain_as_drawn_each_piece_within_one_of_its_triangles_on_a_lot_on_its_pad()
 {
    // A land that creases: heights at the 2 m samples, the terrain's triangles split from (x + 2, z) to (x, z + 2).
    let ground = Crease {
        lot: [0.0, 6.0, 8.0, 8.0],
    };
    let (on_lot, verge) = (
        rect(2.5, 6.0, 3.0, 5.0, None),
        rect(2.5, 0.7, 3.0, 5.3, None),
    );
    let g = paved(
        &[on_lot.clone(), verge.clone()],
        &[on_lot, verge],
        Some(&ground),
    );
    let (pos, idx) = (g.pos(), g.idx());
    let (mut laid, mut flat) = (0, 0);
    for t in (0..idx.len()).step_by(3) {
        let c: Vec<usize> = (0..3).map(|k| idx[t + k] as usize * 3).collect();
        let m: Vec<f64> = (0..3)
            .map(|a| c.iter().map(|i| pos[i + a]).sum::<f64>() / 3.0)
            .collect();
        if m[2] > ground.lot[1] + 0.01 {
            assert!((m[1] - 1.264).abs() < 5e-6);
            flat += 1;
        } else {
            // (Its middle where the terrain is: a triangle across a crease would stand off it there.)
            assert!((m[1] - (ground.terrain(m[0], m[2]) + 0.014)).abs() < 5e-6);
            laid += 1;
        }
    }
    assert!(laid > 0 && flat > 0);
}

#[test]
fn a_concrete_path_has_joints_across_it_its_slabs_alike_a_drive_longer_slabs() {
    let path = rect(0.0, 0.0, 1.0, 6.0, Some("concrete"));
    let g = paved(
        std::slice::from_ref(&path),
        std::slice::from_ref(&path),
        None,
    );
    // Five slabs of 1.2 m: dark at 1.2 m along it, not between (0.45 of its light, 0.7 of its vertex colour).
    assert!(red_at(&g, 0.5, 1.2) < red_at(&g, 0.5, 1.8) * 0.8);
    assert!(red_at(&g, 0.5, 2.4) < red_at(&g, 0.5, 1.8) * 0.8);
    let drive = rect(0.0, 0.0, 6.0, 3.0, Some("concrete"));
    let d = paved(
        std::slice::from_ref(&drive),
        std::slice::from_ref(&drive),
        None,
    );
    assert!(red_at(&d, 3.0, 1.5) < red_at(&d, 2.0, 1.5) * 0.8);
    // The hexagonal pavers have none.
    let plain = paved(
        &[rect(0.0, 0.0, 1.0, 6.0, None)],
        std::slice::from_ref(&path),
        None,
    );
    assert!(red_at(&plain, 0.5, 1.2) > red_at(&plain, 0.5, 1.8) * 0.85);
}

#[test]
fn paths_are_drawn_by_their_looks_material_one_without_a_look_or_an_unknown_one_as_the_pavers() {
    let layers = path_layers(
        &[
            rect(0.0, 0.0, 1.0, 3.0, None),
            rect(2.0, 0.0, 1.0, 3.0, Some("brick")),
            rect(4.0, 0.0, 3.0, 6.0, Some("asphalt")),
            rect(8.0, 0.0, 1.0, 3.0, Some("marble")),
        ],
        "",
    );
    let got: Vec<(String, usize, &str)> = layers
        .iter()
        .map(|(n, r, m, _)| (n.clone(), r.len(), *m))
        .collect();
    assert_eq!(
        got,
        vec![
            ("paths".to_string(), 2, "material.path"),
            ("paths.brick".to_string(), 1, "material.path.brick"),
            ("paths.asphalt".to_string(), 1, "material.road")
        ]
    );
    // The town view's, named after its prefix as its fields are.
    let town = path_layers(
        &[
            rect(0.0, 0.0, 1.0, 3.0, Some("constructor")),
            rect(2.0, 0.0, 1.0, 3.0, Some("brick")),
        ],
        "town",
    );
    assert_eq!(
        town.iter().map(|l| l.0.as_str()).collect::<Vec<_>>(),
        ["townPaths", "townPaths.brick"]
    );
    assert!(town.iter().all(|l| is_paths(&l.0, "town")));
    assert!(!is_paths("townFields", "town"));
    assert!(is_paths("paths.brick", ""));
}

#[test]
fn where_two_paths_cross_the_first_laid_keeps_the_crossing_and_the_later_is_cut_around_it() {
    // (Debug report 2026-11-26: a lot's brick way across the verge over its neighbour's concrete one, both drawn there.)
    let concrete = rect(581.0, 531.0, 11.0, 1.0, Some("concrete"));
    let brick = rect(583.0, 529.0, 1.0, 10.0, Some("brick"));
    let layers = path_layers(&[concrete.clone(), brick.clone()], "");
    assert_eq!(
        layers.iter().find(|l| l.0 == "paths.concrete").unwrap().1,
        vec![concrete.clone()]
    );
    assert_eq!(
        layers.iter().find(|l| l.0 == "paths.brick").unwrap().1,
        vec![
            PathRect {
                d: 2.0,
                ..brick.clone()
            },
            PathRect {
                z: 532.0,
                d: 7.0,
                ..brick.clone()
            }
        ]
    );
    // A path laid wholly over one before it is gone; side by side, both as they are.
    let names: Vec<String> = path_layers(
        &[
            concrete.clone(),
            PathRect {
                look: Some("brick".to_string()),
                ..concrete
            },
        ],
        "",
    )
    .iter()
    .map(|l| l.0.clone())
    .collect();
    assert_eq!(names, ["paths.concrete"]);
    let beside = PathRect {
        x: 584.0,
        ..brick.clone()
    };
    assert_eq!(
        path_layers(&[brick.clone(), beside.clone()], "")[0].1,
        vec![brick, beside]
    );
}

#[test]
fn a_carriageway_is_pale_where_wheels_run_and_darkest_along_its_kerbs_the_same_on_both_sides() {
    let l = &*STREET_LOOK;
    for half in [1.65, 3.0, 4.0] {
        let c = carriageway(half);
        assert!((c.at[0] + half).abs() < 5e-3);
        assert!((c.at[c.at.len() - 1] - half).abs() < 5e-3);
        for o in &c.at {
            assert!((c.tone(*o) - c.tone(-o)).abs() < 5e-3);
        }
        assert_eq!(c.tone(half), l.gutter);
        let wheel = if half >= 2.6 { half / 2.0 + 0.8 } else { 0.8 };
        assert_eq!(c.tone(wheel), l.wheel);
        let mut o = -half;
        while o <= half {
            assert!(c.tone(o) >= l.gutter - 1e-9);
            o += 0.1;
        }
    }
}

#[test]
fn a_road_has_the_same_repairs_every_time_in_as_many_stretches_as_the_look_says_none_now() {
    let l = &*STREET_LOOK;
    let mut n = 0;
    for k in 0..2000 {
        let fix = repair(3.0, f64::from(k));
        assert_eq!(repair(3.0, f64::from(k)), fix);
        let Some(fix) = fix else { continue };
        n += 1;
        assert!(fix.across.abs() + fix.wide <= 0.92 + 1e-9);
    }
    assert!(f64::from(n) / 2000.0 >= l.patches * 0.7);
    assert!(f64::from(n) / 2000.0 <= l.patches * 1.3);
}

fn road(points: Vec<[f64; 2]>, width: f64, kind: Option<&str>) -> RoadPlan {
    let mut v = json!({ "points": points, "width": width, "ends": ["out", "out"] });
    if let Some(k) = kind {
        v["kind"] = json!(k);
    }
    serde_json::from_value(v).unwrap()
}

fn extent(g: &Geo, k: usize) -> (f64, f64) {
    let v = g.pos().iter().skip(k).step_by(3);
    (
        v.clone().copied().fold(f64::INFINITY, f64::min),
        v.copied().fold(f64::NEG_INFINITY, f64::max),
    )
}

#[test]
fn a_worn_road_covers_what_the_plain_one_does_toned_between_its_kerbs() {
    let r = road(vec![[0.0, 10.0], [40.0, 10.0]], 9.0, None);
    let roads = [r];
    let plain = road_meshes(
        &roads,
        None,
        0.0,
        RoadMeshes::new(),
        Parts::Surface,
        &[],
        None,
        None,
    )
    .surface;
    let worn = road_meshes(
        &roads,
        None,
        0.0,
        RoadMeshes::new(),
        Parts::Surface,
        &[],
        Some(&|_| 9.0 / 2.0 - 1.35),
        None,
    )
    .surface;
    assert_eq!(extent(&worn, 0), extent(&plain, 0));
    assert_eq!(extent(&worn, 2), extent(&plain, 2));
    assert!(plain.col().iter().all(|c| *c == 255));
    assert!(worn.col().iter().any(|c| f64::from(*c) < 0.9 * 255.0));
    assert!(worn.idx().len() > plain.idx().len());
}

#[test]
fn a_motorways_carriageway_and_a_ramp_are_worn_from_edge_to_edge_as_a_country_road_is_no_kerbs_no_repairs()
 {
    for (kind, width) in [("motorway", 9.0), ("ramp", 5.0)] {
        let r = road(vec![[0.0, 10.0], [80.0, 10.0]], width, Some(kind));
        let half = kerb_to_kerb(&r) / 2.0;
        assert_eq!(half, width / 2.0);
        let roads = [r];
        let worn = road_meshes(
            &roads,
            None,
            0.0,
            RoadMeshes::new(),
            Parts::Surface,
            &[],
            Some(&|_| half),
            None,
        )
        .surface;
        // (Its edges the gutter's tone, kerb or none; nothing a hair over the road, where a repair would be.)
        assert!((extent(&worn, 2).0 - (10.0 - half)).abs() < 5e-7);
        assert!((extent(&worn, 1).1 - 0.012).abs() < 5e-7);
    }
    // (A street's half carriageway as the street wears it, kerb to kerb: what it always was.)
    assert!((kerb_to_kerb(&road(vec![], 7.0, None)) / 2.0 - (7.0 / 2.0 - 1.35)).abs() < 5e-10);
}

// ---- the town's paving ---------------------------------------------------------------------------------------------

const W: usize = 40;
const STOREY: usize = 40;

/// The real town's fixture: its lot, meta, bays and car park, from `golden.json`.
struct Town {
    plots: Vec<PlotInfo>,
    meta: WorldMeta,
    parking: Vec<ParkingBay>,
    car_parks: Vec<CarPark>,
}

fn real_town() -> Town {
    let g = super::golden::golden();
    let w = &g["paving"]["world"];
    Town {
        plots: super::golden::de(&w["plots"]),
        meta: super::golden::de(&w["meta"]),
        parking: super::golden::de(&w["parking"]),
        car_parks: super::golden::de(&w["carParks"]),
    }
}

impl Town {
    fn paving(&self) -> TownPaving {
        town_paving(&PavingWorld {
            plots: &self.plots,
            meta: Some(&self.meta),
            parking: Some(&self.parking),
            car_parks: Some(&self.car_parks),
        })
    }
}

fn in_poly(poly: &[[f64; 2]], x: f64, z: f64) -> bool {
    let mut inside = false;
    let mut j = poly.len() - 1;
    for i in 0..poly.len() {
        let ([xi, zi], [xj, zj]) = (poly[i], poly[j]);
        if (zi > z) != (zj > z) && x < ((xj - xi) * (z - zi)) / (zj - zi) + xi {
            inside = !inside;
        }
        j = i;
    }
    inside
}

fn in_rect(r: &Rect, x: f64, z: f64) -> bool {
    x >= r.x && x < r.x + r.w && z >= r.z && z < r.z + r.d
}

/// What each piece paves, worked out tile by tile (its middle in it, not in a hole or a cut), less the tiles wholly under a
/// carriageway.
fn union(t: &Town, p: &TownPaving) -> Vec<u8> {
    let mut out = vec![0u8; W * STOREY];
    let road = &t.meta.roads.as_ref().unwrap()[0];
    let kerb = kerb_to_kerb(road) / 2.0;
    for z in 0..STOREY {
        for x in 0..W {
            let (cx, cz) = (x as f64 + 0.5, z as f64 + 0.5);
            // (The fixture's street runs along z = 34.5.)
            let under = (cz - road.points[0][1]).abs() < kerb - std::f64::consts::FRAC_1_SQRT_2;
            for piece in &p.pieces {
                if !in_poly(&piece.poly, cx, cz)
                    || piece.holes.iter().any(|r| in_rect(r, cx, cz))
                    || piece.cuts.iter().flatten().any(|c| in_poly(c, cx, cz))
                {
                    continue;
                }
                if piece.edge == Edge::Tiles && under {
                    continue;
                }
                out[z * W + x] = 1;
            }
        }
    }
    out
}

#[test]
fn the_mask_is_the_union_of_the_pieces_the_centre_less_its_lots_the_court_on_its_lot_the_car_park()
{
    let t = real_town();
    let p = t.paving();
    let mut kinds: Vec<String> = p
        .pieces
        .iter()
        .map(|q| format!("{:?}", q.kind).to_lowercase())
        .collect();
    kinds.sort();
    assert_eq!(kinds, ["carpark", "centre", "court", "square"]);
    assert_eq!(*p.mask(W, STOREY, false), union(&t, &p));
    let at = |x: usize, z: usize| p.mask(W, STOREY, false)[z * W + x];
    // The centre round the building's lot; the court in front of the building, on its lot; the lot behind the court is not paved.
    assert_eq!(at(30, 20), 1);
    assert_eq!(at(10, 20), 1);
    assert_eq!(at(10, 10), 0);
    // The street's middle is the road's, its edge under the pavement paved.
    assert_eq!(at(10, 34), 0);
    assert_eq!(at(10, 31), 1);
}

#[test]
fn a_green_in_the_centre_is_not_paved_what_the_town_lays_replaces_the_centre_worked_out_from_its_outline()
 {
    let mut t = real_town();
    t.meta.greens = Some(vec![vec![
        [28.0, 20.0],
        [28.0, 23.0],
        [31.0, 23.0],
        [31.0, 20.0],
    ]]);
    let p = t.paving();
    assert_eq!(p.mask(W, STOREY, false)[21 * W + 29], 0);
    assert_eq!(*p.mask(W, STOREY, false), union(&t, &p));
    let mut laid = real_town();
    laid.meta.paving.as_mut().unwrap().push(PavedPiece {
        kind: PavedKind::Centre,
        poly: vec![[26.0, 18.0], [26.0, 24.0], [38.0, 24.0], [38.0, 18.0]],
        plot: None,
    });
    let q = laid.paving();
    assert_eq!(
        q.pieces
            .iter()
            .filter(|r| r.kind == PieceKind::Centre)
            .count(),
        1
    );
    assert_eq!(q.mask(W, STOREY, false)[20 * W + 2], 0);
    assert_eq!(q.mask(W, STOREY, false)[20 * W + 30], 1);
}

#[test]
fn a_slanted_outline_is_paved_along_its_line_not_in_steps_of_a_tile_its_edge_tiles_in_part_cut_where_it_runs()
 {
    let mut t = real_town();
    // (A centre whose west side runs slantwise from (26, 8) to (30, 15), clear of the lot, the square, the car park and the road.)
    let poly = vec![
        [26.0, 2.0],
        [39.0, 2.0],
        [39.0, 15.0],
        [30.0, 15.0],
        [26.0, 8.0],
    ];
    t.meta.paving.as_mut().unwrap().push(PavedPiece {
        kind: PavedKind::Centre,
        poly,
        plot: None,
    });
    let p = t.paving();
    let laid = p.laid(W, STOREY);
    let (tiles, parts) = (&laid.codes, &laid.parts);
    let area = |q: &[[f64; 2]]| {
        (0..q.len())
            .map(|k| q[k][0] * q[(k + 1) % q.len()][1] - q[(k + 1) % q.len()][0] * q[k][1])
            .sum::<f64>()
            .abs()
            / 2.0
    };
    // The tiles the line crosses are laid in part, and each part's corners off its tile's are on the line.
    let off = |x: f64, z: f64| ((x - 26.0) * 7.0 - (z - 8.0) * 4.0).abs() / 7.0_f64.hypot(4.0);
    let mut cut = 0;
    for z in 8..15 {
        // Row by row, as much is paved west of x 31 as the outline holds there (to within a few hundredths of a m²).
        let mut paved = 0.0;
        for x in 24..31 {
            let i = z * W + x;
            if tiles[i] == 0 {
                continue;
            }
            let q = parts.get(&i);
            paved += q.map_or(1.0, |q| area(&q[0]));
            let Some(q) = q else { continue };
            cut += 1;
            for [px, pz] in &q[0] {
                let corner = (*px == x as f64 || *px == x as f64 + 1.0)
                    && (*pz == z as f64 || *pz == z as f64 + 1.0);
                if !corner {
                    assert!(off(*px, *pz) < 1e-6);
                }
            }
            // The lawn's mask: a tile paved at all (`any`); without, one whose middle is.
            assert_eq!(p.mask(W, STOREY, true)[i], 1);
            assert_eq!(
                p.mask(W, STOREY, false)[i],
                u8::from((x as f64 + 0.5 - 26.0) * 7.0 - (z as f64 + 0.5 - 8.0) * 4.0 > 0.0)
            );
        }
        let x0 = 26.0 + ((z as f64 + 0.5 - 8.0) * 4.0) / 7.0;
        assert!((paved - (31.0 - x0)).abs() < 0.02);
    }
    assert!(cut >= 7);
}

#[test]
fn a_sharp_spike_crossing_a_tile_with_no_corners_inside_still_paves_its_part() {
    let mut t = real_town();
    let paving = t.meta.paving.as_mut().unwrap();
    // Convex spike crossing (27, 4) and (27, 5) without enclosing any tile corner.
    let spike = vec![[27.2, 4.2], [27.8, 4.2], [27.5, 5.8]];
    // Concave chevron inside (29, 4) with no tile corner inside.
    let chevron = vec![
        [29.15, 4.15],
        [29.85, 4.15],
        [29.75, 4.85],
        [29.5, 4.45],
        [29.25, 4.85],
    ];
    // Spike wholly inside a green cut stays unpaved.
    let cut_spike = vec![[31.2, 4.2], [31.8, 4.2], [31.5, 5.8]];
    t.meta.greens.get_or_insert_with(Vec::new).push(vec![
        [31.0, 4.0],
        [32.0, 4.0],
        [32.0, 6.0],
        [31.0, 6.0],
    ]);
    for poly in [spike, chevron.clone(), cut_spike] {
        paving.push(PavedPiece {
            kind: PavedKind::Centre,
            poly,
            plot: None,
        });
    }
    let p = t.paving();
    let laid = p.laid(W, STOREY);
    let area = |q: &[[f64; 2]]| {
        (0..q.len())
            .map(|k| q[k][0] * q[(k + 1) % q.len()][1] - q[(k + 1) % q.len()][0] * q[k][1])
            .sum::<f64>()
            .abs()
            / 2.0
    };
    assert_eq!(laid.codes[4 * W + 27], Tile::STONE);
    assert_eq!(laid.codes[5 * W + 27], Tile::STONE);
    assert_eq!(p.mask(W, STOREY, true)[5 * W + 27], 1);
    assert_eq!(p.mask(W, STOREY, false)[5 * W + 27], 1);
    let a4: f64 = laid.parts[&(4 * W + 27)].iter().map(|q| area(q)).sum();
    let a5: f64 = laid.parts[&(5 * W + 27)].iter().map(|q| area(q)).sum();
    assert!((a4 + a5 - 0.5 * 0.6 * 1.6).abs() < 1e-9);

    assert_eq!(laid.codes[4 * W + 29], Tile::STONE);
    let chevron_area: f64 = laid.parts[&(4 * W + 29)].iter().map(|q| area(q)).sum();
    assert!((chevron_area - area(&chevron)).abs() < 1e-9);

    assert_eq!(laid.codes[4 * W + 31], 0);
    assert_eq!(laid.codes[5 * W + 31], 0);
}

#[test]
fn bays_their_lines_one_between_two_side_by_side_the_p_sign_a_lone_bay_its_own_apron() {
    let t = real_town();
    let p = t.paving();
    assert_eq!(p.bays.len(), 4);
    // Five lines along the four bays' sides (three shared), four across their far ends.
    let lines: Vec<[[f64; 2]; 2]> = p.bays.iter().flat_map(|b| b.lines.clone()).collect();
    assert_eq!(lines.len(), 9);
    let mut along: Vec<f64> = lines
        .iter()
        .filter(|[a, b]| (a[0] - b[0]).abs() < 1e-3)
        .map(|[a, _]| (a[0] * 100.0).round() / 100.0)
        .collect();
    along.sort_by(|a, b| a.partial_cmp(b).unwrap());
    assert_eq!(along, [26.1, 29.0, 32.0, 35.0, 37.9]);
    // The far ends away from the street (nose in): at z = 27.5 - 2.75.
    let across: Vec<&[[f64; 2]; 2]> = lines
        .iter()
        .filter(|[a, b]| (a[1] - b[1]).abs() < 1e-3)
        .collect();
    assert_eq!(across.len(), 4);
    for [a, _] in across {
        assert!((a[1] - 24.75).abs() < 5e-3);
    }
    assert_eq!(p.signs, vec![[25.5, 30.5, 0.0]]);
    let mut lone = real_town();
    lone.parking = vec![ParkingBay {
        x: 10.0,
        z: 36.5,
        yaw: 0.0,
        area: 0.0,
        park: None,
    }];
    lone.car_parks = vec![];
    let q = lone.paving();
    assert_eq!(
        q.pieces
            .iter()
            .filter(|r| r.kind == PieceKind::CarPark)
            .count(),
        1
    );
    assert_eq!(q.bays[0].lines.len(), 3);
    assert!(q.signs.is_empty());
    // A lone bay's sides' lines as far apart as the simulation has them, as long, and its far end's line where they end.
    let [l, r, end] = [q.bays[0].lines[0], q.bays[0].lines[1], q.bays[0].lines[2]];
    assert!(((l[0][0] - r[0][0]).abs() - BAY_LINES[0]).abs() < 5e-7);
    assert!(((l[0][1] - l[1][1]).abs() - BAY_LINES[1]).abs() < 5e-7);
    assert!(((end[0][1] - 36.5).abs() - (BAY_LINES[1] / 2.0 - LINE / 2.0)).abs() < 5e-7);
}

#[test]
fn a_bay_is_drawn_as_big_as_the_simulation_parks_in_it() {
    assert_eq!([BAY.w, BAY.d], [BAY_WIDE, BAY_DEEP]);
    assert_eq!(BAY.lines, BAY_LINES);
}
