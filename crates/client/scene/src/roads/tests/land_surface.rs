//! Ported from web/tests/landSurface.test.ts (the cases that need only the road files): the renderer on a land the town
//! follows, on a small made-up world: a street climbing a slope with a lane in a T off it and lots on both. The roads drawn
//! on their heights (the sidewalks' outer edges a lip below), the junction's pad at its one height; a part merged onto its
//! pad; each lot masked out of the terrain and drawn as a slab at its pad (a lip hanging under its edges) with a retaining
//! edge where the land beside it is higher or lower; and the land drawn round a lot whose edge is on the land's grain.
//!
//! Not ported (they need the landscape, `nature.ts`, S-07, or the engine's `space.ts`): "a world its town doesn't follow has
//! no pads, and its land as ever", "the land's heights", "the game's world on the landscape its preview built", "the datum
//! keeps the viewed lot at the engine's 0". "Made once" (`surfaceOf(w) toBe surface`) is not kept: the caller keeps a surface.
//! The pads' `land` is the terrain as the ground tiles draw it (`Terrain`), what `LandscapeLayout.terrainAt` gives.

use crate::geometry::Geo;
use crate::roads::land_surface::{Levels, follows, surface_of};
use crate::roads::pads::{EDGE_FOOT, SLAB_LIP, STEP_LEAST, pad_geometry, pad_mask, pads_of};
use crate::roads::road_meshes::*;
use crate::roads::street_ground::{Terrain, lots_filled};
use client_base::protocol_town::{PathRect, PlotInfo, RoadPlan, WorldMeta};
use client_base::protocol_world::WorldStructure;
use client_base::{js, pmath};
use client_worldgen::built_surface::{BuiltSurface, SKIRT_MOST, SurfacePlot};
use client_worldgen::junctions::junctions_of;
use client_worldgen::land::{LAND_CELL, blank_land, encode_land};
use serde_json::json;

const W: f64 = 200.0;
const D: f64 = 120.0;

/// A street along x at z = 40 climbing 6 % with the land, a lane south off it at x = 100, lots either side of each.
fn world(seeded: Option<&str>) -> WorldStructure {
    let roads = json!([
        { "points": [[0, 40], [200, 40]], "width": 11, "kind": "street", "ends": ["out", "out"] },
        { "points": [[100, 45.5], [100, 118]], "width": 9, "kind": "lane", "ends": ["join", "dead"] },
    ]);
    let (mut plots, mut paths, mut facing): (Vec<PlotInfo>, Vec<PathRect>, Vec<f64>) =
        (Vec::new(), Vec::new(), Vec::new());
    let plot = |id: usize, x: f64, z: f64, w: f64, d: f64| -> PlotInfo {
        serde_json::from_value(
            json!({ "id": id, "name": "", "x": x, "z": z, "w": w, "d": d, "public": false }),
        )
        .unwrap()
    };
    for i in 0..8 {
        let x = f64::from(i) * 24.0 + 2.0;
        if x + 20.0 > 95.0 && x < 106.0 {
            continue;
        }
        plots.push(plot(plots.len(), x, 12.0, 20.0, 22.0));
        paths.push(PathRect {
            x: x + 9.0,
            z: 34.0,
            w: 2.0,
            d: 0.5,
            look: None,
        });
        facing.push(2.0);
    }
    plots.push(plot(plots.len(), 112.0, 60.0, 20.0, 24.0));
    facing.push(1.0);
    let mut meta: WorldMeta = serde_json::from_value(json!({ "seed": 1, "name": "Slope", "roads": roads, "world": { "kind": "classic", "landscape": { "hills": 0, "rise": 0, "rim": 0, "rimFrom": 0, "forest": 0, "treeline": 0, "conifers": 0.5, "birches": 0.5, "grass": ["#000000", "#000000", "#000000", "#000000"], "slope": 0.5 } } })).unwrap();
    meta.paths = Some(paths);
    meta.facing = Some(facing);
    if let Some(seeded) = seeded {
        let mut land = blank_land(W, D, seeded);
        let cols = land.cols as usize;
        for j in 0..land.rows as usize {
            for i in 0..cols {
                land.h[j * cols + i] = js::round(
                    (0.06 * i as f64 * LAND_CELL + 2.0 * pmath::sin((j as f64 * LAND_CELL) / 9.0))
                        * 100.0,
                ) as i16;
            }
        }
        meta.land = Some(encode_land(&land, None));
    }
    let mut w = super::world_of(
        &plots,
        &meta,
        None,
        None,
        &json!({ "width": W, "depth": D }),
    );
    w.plots = plots;
    w
}

fn roads_of(w: &WorldStructure) -> &[RoadPlan] {
    w.meta.as_ref().unwrap().roads.as_deref().unwrap()
}

fn verts(g: &Geo) -> Vec<[f64; 3]> {
    g.pos().chunks(3).map(|c| [c[0], c[1], c[2]]).collect()
}

#[test]
fn a_world_has_a_surface_only_where_its_town_follows_its_land() {
    let w = world(Some("follow"));
    assert!(follows(Some(&w)));
    assert!(surface_of(&w, None).is_some());
    assert!(surface_of(&world(Some("drawn")), None).is_none());
    assert!(surface_of(&world(None), None).is_none());
    assert!(crate::roads::land_surface::levels_of(&world(None), roads_of(&world(None))).is_none());
}

#[test]
fn the_roads_drawn_on_their_heights_the_sidewalks_outer_edges_a_lip_below_the_junctions_pad_at_its_one_height()
 {
    let w = world(Some("follow"));
    let roads = roads_of(&w);
    let levels = Levels::new(surface_of(&w, None).unwrap(), roads);
    let junctions = junctions_of(&w, roads);
    let m = road_meshes(
        roads,
        None,
        0.0,
        RoadMeshes::new(),
        Parts::Both,
        &junctions,
        None,
        Some(&levels),
    );
    // Every vertex of the street's surface on its height there (`ROAD_Y` over it), a vertex at least every 2 m.
    let street = &roads[0];
    let mut seen = 0;
    for [x, y, z] in verts(&m.surface) {
        if (z - 40.0).abs() > 5.6 || x < 1.0 || x > 199.0 {
            continue;
        }
        seen += 1;
        assert!((y - (levels.road(street, x) + ROAD_Y)).abs() < 0.02);
    }
    assert!(seen > 200);
    // The climb shows: 6 % over 200 m.
    assert!(levels.road(street, 190.0) - levels.road(street, 10.0) > 5.0);
    // The sidewalks' tops at `WALK_Y` over the road; their outer edges reach `WALK_LIP` below it.
    let mut lowest = f64::INFINITY;
    for [x, y, z] in verts(&m.walk) {
        if (z - 40.0).abs() > 5.6 || x < 20.0 || x > 80.0 {
            continue;
        }
        let over = y - levels.road(street, x);
        assert!(over <= WALK_Y + 0.016);
        lowest = lowest.min(over);
    }
    assert!((lowest + WALK_LIP).abs() < 5e-3);
    // The T's junction (the sim's pads none here): one height, the street's there and the lane's where it begins.
    let jy = levels.junction(100.0, 40.0);
    assert_eq!(levels.surface.junction_heights().len(), 1);
    assert!((jy - levels.surface.road_y(0, 100.0)).abs() < 5e-4);
    assert!((jy - levels.surface.road_y(1, 0.0)).abs() < 5e-4);
}

#[test]
fn without_levels_the_roads_are_drawn_as_ever() {
    let w = world(Some("follow"));
    let roads = roads_of(&w);
    let three = |_: usize| 3.0;
    let a = road_meshes(
        roads,
        None,
        0.0,
        RoadMeshes::new(),
        Parts::Both,
        &[],
        Some(&three),
        None,
    );
    let b = road_meshes(
        roads,
        None,
        0.0,
        RoadMeshes::new(),
        Parts::Both,
        &[],
        Some(&three),
        None,
    );
    assert_eq!(b.surface.pos(), a.surface.pos());
    assert_eq!(b.walk.pos(), a.walk.pos());
    // (And at 0: the street's surface at `ROAD_Y`.)
    for y in a.surface.pos().iter().skip(1).step_by(3) {
        assert!(*y == ROAD_Y || *y == ROAD_Y + 0.002);
    }
}

#[test]
fn a_part_merged_onto_its_pad_lifted_its_colours_and_its_shape_as_they_were() {
    let mut part = Geo::new();
    part.color("#336699", 1.0)
        .r#box(0.0, 0.0, 0.0, 1.0, 2.0, 1.0, "", false);
    let (mut flat, mut lifted) = (Geo::new(), Geo::new());
    flat.merge(&part, 0.0);
    lifted.merge(&part, 7.5);
    assert_eq!(lifted.col(), flat.col());
    assert_eq!(lifted.idx(), flat.idx());
    for k in 0..flat.pos().len() {
        assert!(
            (lifted.pos()[k] - (flat.pos()[k] + if k % 3 == 1 { 7.5 } else { 0.0 })).abs() < 5e-7
        );
    }
}

#[test]
fn each_lot_masked_out_of_the_terrain_and_drawn_as_a_slab_at_its_pad_a_retaining_edge_where_the_land_beside_it_differs()
 {
    let w = world(Some("follow"));
    let surface = surface_of(&w, None).unwrap();
    let pads = pads_of(&surface, w.plots.len());
    assert_eq!(pads.len(), w.plots.len());
    let mask = pad_mask(&pads, W, D);
    let cols = W as usize;
    for p in &pads {
        assert_eq!(
            mask[(p.z + 1.0).floor() as usize * cols + (p.x + 1.0).floor() as usize],
            255
        );
        assert_eq!(
            mask[(p.z + p.d - 1.0).floor() as usize * cols + (p.x + p.w - 1.0).floor() as usize],
            255
        );
    }
    // (Not on the street.)
    assert_eq!(mask[40 * cols + 50], 0);
    // (Every metre whose middle is in a lot, and no other.)
    let in_lot = |x: f64, z: f64| {
        pads.iter()
            .any(|p| x > p.x && z > p.z && x < p.x + p.w && z < p.z + p.d)
    };
    for z in 0..D as usize {
        for x in 0..cols {
            assert_eq!(
                mask[z * cols + x] == 255,
                in_lot(x as f64 + 0.5, z as f64 + 0.5)
            );
        }
    }
    let terrain = Terrain::of(&surface, w.plots.len());
    let geos = pad_geometry(
        &|x, z| terrain.at(x, z),
        &pads,
        &|_, _| 0.0,
        &|_, _, _, o| {
            *o = [0.5; 3];
            1.0
        },
        &|x, z| [x, z],
    );
    let g = geos.get(0.0).unwrap();
    // The slabs: every vertex inside its lot at its pad; its lip down from its edges and out under the land beside, no
    // further than `SLAB_LIP` either way.
    let within = |q: &crate::roads::pads::Pad, x: f64, z: f64, by: f64| {
        x >= q.x - by && x <= q.x + q.w + by && z >= q.z - by && z <= q.z + q.d + by
    };
    let mut lips = 0;
    for [x, y, z] in verts(&g.slabs) {
        let p = pads
            .iter()
            .find(|q| within(q, x, z, SLAB_LIP + 1e-6))
            .unwrap();
        if within(p, x, z, -1e-6) {
            assert!((y - p.y).abs() < 5e-6);
        } else {
            assert!(y <= p.y + 1e-5);
            assert!(y >= p.y - SLAB_LIP - 1e-5);
            if y < p.y - 1e-5 {
                lips += 1;
            }
        }
    }
    assert!(lips > 0);
    // No lip where a retaining edge stands: in its plane, the two would fight.
    let (ep, sp) = (g.edges.pos(), g.slabs.pos());
    for k in (0..ep.len()).step_by(12) {
        let (ax, az, bx, bz) = (ep[k], ep[k + 2], ep[k + 3], ep[k + 5]);
        let p = pads
            .iter()
            .find(|q| within(q, (ax + bx) / 2.0, (az + bz) / 2.0, 1e-6))
            .unwrap();
        // (A quad of the slab's, four points: all of them on this piece, some below the pad, is a lip in its plane.)
        let on_piece = |v: usize| {
            let (x, z) = (sp[v], sp[v + 2]);
            let t = ((x - ax) * (bx - ax) + (z - az) * (bz - az))
                / ((bx - ax).powi(2) + (bz - az).powi(2));
            t > -1e-6
                && t < 1.0 + 1e-6
                && (ax + (bx - ax) * t - x).hypot(az + (bz - az) * t - z) < 1e-6
        };
        for v in (0..sp.len()).step_by(12) {
            let quad = [v, v + 3, v + 6, v + 9];
            assert!(
                !(quad.iter().all(|q| on_piece(*q)) && quad.iter().any(|q| sp[q + 1] < p.y - 1e-5))
            );
        }
    }
    // The edges: from the lower of the two (less `EDGE_FOOT`) to the higher; none where the step is less than `STEP_LEAST`.
    assert!(!ep.is_empty());
    for k in (0..ep.len()).step_by(12) {
        let ys: Vec<f64> = [1, 4, 7, 10].iter().map(|o| ep[k + o]).collect();
        let (hi, lo) = (
            ys.iter().copied().fold(f64::NEG_INFINITY, f64::max),
            ys.iter().copied().fold(f64::INFINITY, f64::min),
        );
        assert!(hi - lo >= STEP_LEAST + EDGE_FOOT - 1e-6);
    }
}

/// A lot off any road, x 10..20 (both edges on samples), on land rising along x.
fn sloped(rise: f64) -> BuiltSurface<'static> {
    let mut land = blank_land(40.0, 40.0, "follow");
    let cols = land.cols as usize;
    for j in 0..land.rows as usize {
        for i in 0..cols {
            land.h[j * cols + i] = js::round(rise * i as f64 * LAND_CELL * 100.0) as i16;
        }
    }
    let lot = SurfaceLot {
        x: 10.0,
        z: 10.0,
        w: 10.0,
        d: 10.0,
    }
    .plot();
    BuiltSurface::new(land, &[], vec![lot], Vec::new(), 0.75)
}

struct SurfaceLot {
    x: f64,
    z: f64,
    w: f64,
    d: f64,
}

impl SurfaceLot {
    fn plot(&self) -> SurfacePlot {
        SurfacePlot {
            x: self.x,
            z: self.z,
            w: self.w,
            d: self.d,
            entry: None,
            front: None,
        }
    }
}

fn at(s: &BuiltSurface, x: f64, z: f64) -> usize {
    ((z / LAND_CELL) * s.cols as f64 + x / LAND_CELL) as usize
}

#[test]
fn beside_land_within_skirt_most_of_its_pad_its_edge_keeps_its_pad_the_land_slopes_from_it_no_step()
{
    let s = sloped(0.03);
    let filled = lots_filled(&s, 1);
    assert!((f64::from(s.conformed[at(&s, 22.0, 14.0)]) - s.pad_y(0)).abs() <= SKIRT_MOST);
    assert!((f64::from(filled[at(&s, 20.0, 14.0)]) - s.pad_y(0)).abs() < 5e-6);
    assert!((f64::from(filled[at(&s, 10.0, 14.0)]) - s.pad_y(0)).abs() < 5e-6);
}

#[test]
fn beside_land_further_off_its_edge_keeps_its_pad_and_the_land_is_graded_up_to_it_no_retaining_edge_between()
 {
    let s = sloped(0.2);
    let filled = lots_filled(&s, 1);
    let pad = s.pad_y(0);
    // (Out from its edge the ground falls away no faster than the cones allow a cell (`bank` m per m): a slope, not a wall,
    // however far the land beside it lies below.)
    assert!((f64::from(s.conformed[at(&s, 22.0, 14.0)]) - pad).abs() <= s.bank * LAND_CELL);
    assert!((f64::from(filled[at(&s, 20.0, 14.0)]) - pad).abs() < 5e-6);
}
