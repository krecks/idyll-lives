//! A house's far versions stand for the house the game draws on its lot (roof kind, the colours its
//! textures show far off, the player's paint, nothing on its roof the house has not).

use super::*;
use client_base::content_types_b::{WallCoveringDef, WallFinish};

fn planner() -> HousePlanner {
    let mut p = HousePlanner::new();
    p.set_looks(HouseLooks {
        coverings: vec![
            WallCoveringDef {
                id: "paint.blue".into(),
                label: "Blue".into(),
                finish: WallFinish::Plaster,
                color: "#3050A0".into(),
                price: Some(0.0),
            },
            WallCoveringDef {
                id: "brick.red".into(),
                label: "Red brick".into(),
                finish: WallFinish::Brick,
                color: "#C06040".into(),
                price: Some(0.0),
            },
        ],
        ..Default::default()
    });
    p
}

fn lot_with(look: impl Fn(&Scheme) -> bool) -> f64 {
    (0..4000)
        .map(|x| x as f64)
        .find(|x| look(&house_scheme(*x, 10.0)))
        .expect("such a lot")
}

fn plot_at(x: f64) -> FarPlot {
    FarPlot {
        x,
        z: 10.0,
        house: [x + 3.0, 14.0, x + 12.0, 20.0],
        ..Default::default()
    }
}

struct Tri {
    p: [[f64; 3]; 3],
    ny: f64,
    colour: [u8; 3],
}

/// A geometry's triangles: corners, normal's y (the winding `Geo` writes: (c − a) × (b − a)) and first corner's colour.
fn triangles(g: &Geo) -> Vec<Tri> {
    let col = g.col();
    g.idx()
        .chunks(3)
        .map(|t| {
            let p = [at(g, t[0]), at(g, t[1]), at(g, t[2])];
            let u = [p[1][0] - p[0][0], p[1][1] - p[0][1], p[1][2] - p[0][2]];
            let v = [p[2][0] - p[0][0], p[2][1] - p[0][1], p[2][2] - p[0][2]];
            let n = [
                v[1] * u[2] - v[2] * u[1],
                v[2] * u[0] - v[0] * u[2],
                v[0] * u[1] - v[1] * u[0],
            ];
            let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
            let i = t[0] as usize * 4;
            Tri {
                p,
                ny: n[1] / if l == 0.0 { 1.0 } else { l },
                colour: [col[i], col[i + 1], col[i + 2]],
            }
        })
        .collect()
}

fn bytes(hex: &str) -> [u8; 3] {
    let v = rgb(hex);
    [v[0] as u8, v[1] as u8, v[2] as u8]
}

#[test]
fn a_hip_roof_is_hipped_far_off_too() {
    let (hip, gable) = (lot_with(|s| s.hip), lot_with(|s| !s.hip));
    let (mut far, mut other) = (Geo::new(), Geo::new());
    planner().far_house(&mut far, &plot_at(hip));
    planner().far_house(&mut other, &plot_at(gable));
    let upright = |g: &Geo| {
        triangles(g)
            .into_iter()
            .filter(|t| t.ny.abs() < 0.01 && t.p.iter().any(|p| p[1] > WALL_HEIGHT + 0.01))
            .count()
    };
    assert_eq!(upright(&far), 0);
    assert_eq!(upright(&other), 2);
    assert_eq!(far.idx().len() / 3, 14);
    assert_eq!(other.idx().len() / 3, 14);
    let top = planner().roof_top(&plot_at(hip));
    let slopes: Vec<Tri> = triangles(&far)
        .into_iter()
        .filter(|t| t.ny > 0.2 && t.ny < 0.99)
        .collect();
    assert_eq!(slopes.len(), 6);
    let high = slopes
        .iter()
        .flat_map(|t| t.p.iter().map(|p| p[1]))
        .fold(f64::NEG_INFINITY, f64::max);
    assert!(close(high, top, 6));
}

#[test]
fn stands_its_storeys_as_the_house_does() {
    let (w, sd) = (20.0, 12.0);
    let mut rooms = vec![0u16; (w * sd * 2.0) as usize];
    for z in 2..10 {
        for x in 2..12 {
            rooms[z * w as usize + x] = 1;
        }
    }
    for z in 4..8 {
        for x in 4..8 {
            rooms[(z + sd as usize) * w as usize + x] = 2;
        }
    }
    let layout = client_base::storeys::StoreyLayout {
        depth: sd * 2.0,
        storey_depth: Some(sd),
        storeys: Some(2.0),
        basement: None,
    };
    let p = planner();
    let house = [2.0, 2.0, 12.0, 10.0];
    let boxes = p.storey_boxes(&rooms, w, &layout, house, 2.0);
    assert_eq!(
        boxes,
        vec![vec![[2.0, 2.0, 12.0, 10.0]], vec![[4.0, 4.0, 8.0, 8.0]]]
    );
    let plot = FarPlot {
        x: lot_with(|s| !s.hip),
        z: 10.0,
        house,
        storeys: Some(2.0),
        boxes: Some(boxes),
        ..Default::default()
    };
    let parts: Vec<[f64; 2]> = p
        .far_look(&plot)
        .parts
        .iter()
        .map(|q| [q.from, q.to])
        .collect();
    assert_eq!(
        parts,
        vec![[0.0, WALL_HEIGHT], [WALL_HEIGHT, 2.0 * WALL_HEIGHT]]
    );
    assert!(
        p.roof_top(&plot)
            < p.roof_top(&FarPlot {
                boxes: None,
                ..plot.clone()
            })
    );
    let mut far = Geo::new();
    p.far_house(&mut far, &plot);
    assert_eq!(far.idx().len() / 3, 28);
}

#[test]
fn a_storey_with_walls_and_no_closed_room_yet_stays_in_far_versions() {
    let w = 16.0;
    let sd = 16.0;
    let mut rooms = vec![0u16; (w * sd * 2.0) as usize];
    for z in 2..10 {
        for x in 2..12 {
            rooms[z * w as usize + x] = 1;
        }
    }
    let layout = client_base::storeys::StoreyLayout {
        depth: sd * 2.0,
        storey_depth: Some(sd),
        storeys: Some(2.0),
        basement: None,
    };
    let p = planner();
    let house = [2.0, 2.0, 12.0, 10.0];
    let boxes = p.storey_boxes(&rooms, w, &layout, house, 2.0);
    assert_eq!(boxes, vec![vec![[2.0, 2.0, 12.0, 10.0]], vec![]]);
    let plot = FarPlot {
        x: lot_with(|s| !s.hip),
        z: 10.0,
        house,
        storeys: Some(2.0),
        boxes: Some(boxes),
        ..Default::default()
    };
    let parts: Vec<[f64; 2]> = p
        .far_look(&plot)
        .parts
        .iter()
        .map(|q| [q.from, q.to])
        .collect();
    assert_eq!(parts, vec![[0.0, 2.0 * WALL_HEIGHT]]);
    assert!(p.roof_top(&plot) > 2.0 * WALL_HEIGHT);
}

#[test]
fn its_walls_and_roof_are_the_colours_their_textures_show_from_far_off() {
    let x = lot_with(|s| s.brick && !s.hip);
    let s = house_scheme(x, 10.0);
    let mut far = Geo::new();
    planner().far_house(&mut far, &plot_at(x));
    let tris = triangles(&far);
    let walls: Vec<&Tri> = tris.iter().filter(|t| t.ny.abs() < 0.01).collect();
    assert_eq!(walls[0].colour, bytes(&as_drawn(&s.wall, m::BRICK, None)));
    assert!(walls[0].colour[0] < 130);
    assert!(walls[0].colour[0] as i32 - walls[0].colour[2] as i32 > 15);
    let roof = tris.iter().find(|t| t.ny > 0.2).unwrap();
    assert_eq!(roof.colour, bytes(&as_drawn(&s.roof, m::ROOF, None)));
    let look = planner().far_look(&plot_at(x));
    assert_eq!(look.wall, as_drawn(&s.wall, m::BRICK, None));
    assert_eq!(look.roof, as_drawn(&s.roof, m::ROOF, None));
}

#[test]
fn a_colour_through_a_surface_and_back_out_of_it_is_itself() {
    assert_eq!(as_drawn("#806040", m::SIDING, Some(m::SIDING)), "#806040");
    let on_siding = bytes(&as_drawn("#C06040", m::BRICK, Some(m::SIDING)));
    assert!(on_siding[0] < 0xc0);
    assert_eq!(as_drawn("#FFFFFF", "no such surface", None), "#ffffff");
}

/// A gable siding house's walls, their outside faces in covering `cover` on the sides `painted` picks.
fn painted_walls(plot: &FarPlot, cover: f64, painted: &dyn Fn(usize) -> bool) -> Vec<WallEdge> {
    let [x0, z0, x1, z1] = plot.house;
    let face = |side: usize, at: usize| {
        painted(side).then_some(if at == 0 { [cover, 0.0] } else { [0.0, cover] })
    };
    let mut out = Vec::new();
    for u in x0 as i64..x1 as i64 {
        out.push(WallEdge {
            faces: face(0, 0),
            ..wall(Axis::H, u as f64, z0)
        });
        out.push(WallEdge {
            faces: face(1, 1),
            ..wall(Axis::H, u as f64, z1)
        });
    }
    for u in z0 as i64..z1 as i64 {
        out.push(WallEdge {
            faces: face(2, 0),
            ..wall(Axis::V, x0, u as f64)
        });
        out.push(WallEdge {
            faces: face(3, 1),
            ..wall(Axis::V, x1, u as f64)
        });
    }
    out.push(WallEdge {
        faces: Some([1.0, 1.0]),
        ..wall(Axis::V, x0 + 4.0, z0 + 1.0)
    });
    out
}

#[test]
fn a_painted_exterior_is_the_covering_most_of_its_outside_wears() {
    let plot = plot_at(lot_with(|s| !s.brick && !s.hip));
    let p = planner();
    let layout = client_base::storeys::StoreyLayout {
        depth: 60.0,
        ..Default::default()
    };
    let cover = |walls: Vec<WallEdge>| p.exterior_cover(&walls, &layout, plot.house, 1.0);
    assert_eq!(cover(painted_walls(&plot, 2.0, &|_| true)), 2.0);
    assert_eq!(cover(painted_walls(&plot, 1.0, &|s| s != 0)), 1.0);
    assert_eq!(cover(painted_walls(&plot, 2.0, &|s| s == 0)), 0.0);
    assert_eq!(cover(painted_walls(&plot, 0.0, &|_| true)), 0.0);
}

#[test]
fn a_painted_exterior_shows_far_off_and_from_across_the_street() {
    let x = lot_with(|s| !s.brick && !s.hip);
    let plot = plot_at(x);
    let [x0, z0, x1, z1] = plot.house;
    let p = planner();
    let layout = client_base::storeys::StoreyLayout {
        depth: 60.0,
        ..Default::default()
    };
    let walls = painted_walls(&plot, 2.0, &|_| true);
    let cover = p.exterior_cover(&walls, &layout, plot.house, 1.0);
    let mut far = Geo::new();
    p.far_house(
        &mut far,
        &FarPlot {
            cover: Some(cover),
            ..plot.clone()
        },
    );
    let tris = triangles(&far);
    let wall = tris
        .iter()
        .find(|t| t.ny.abs() < 0.01 && t.p.iter().all(|q| q[1] <= WALL_HEIGHT + 0.01))
        .unwrap();
    assert_eq!(wall.colour, bytes(&as_drawn("#C06040", m::BRICK, None)));
    assert_eq!(
        p.far_look(&FarPlot {
            cover: Some(cover),
            ..plot.clone()
        })
        .wall,
        as_drawn("#C06040", m::BRICK, None)
    );
    let spec = SilhouetteSpec {
        x0,
        z0,
        x1,
        z1,
        lot: [x, 10.0],
        front: [0.0, -1.0],
        cover: Some(cover),
        ..Default::default()
    };
    let brick = p.silhouettes(std::slice::from_ref(&spec), &[], None);
    assert!(
        triangles(brick.part("silhouetteBrick"))
            .iter()
            .any(|t| t.colour == bytes("#C06040"))
    );
    assert!(
        triangles(brick.part("silhouetteWalls"))
            .iter()
            .all(|t| t.p.iter().any(|q| q[1] > WALL_HEIGHT + 0.01))
    );
    let blue = p.silhouettes(
        &[SilhouetteSpec {
            cover: Some(1.0),
            ..spec
        }],
        &[],
        None,
    );
    let want = bytes(&as_drawn("#3050A0", m::PLASTER, Some(m::SIDING)));
    assert!(
        triangles(blue.part("silhouetteWalls"))
            .iter()
            .any(|t| t.colour == want)
    );
    assert!(blue.part("silhouetteBrick").empty());
}

#[test]
fn a_neighbours_silhouette_has_nothing_over_its_roof_that_the_house_has_not() {
    let p = planner();
    for x in 0..60 {
        let x = x as f64;
        let plot = plot_at(x);
        let [x0, z0, x1, z1] = plot.house;
        let plan = p.silhouettes(
            &[SilhouetteSpec {
                x0,
                z0,
                x1,
                z1,
                lot: [x, 10.0],
                front: [0.0, -1.0],
                ..Default::default()
            }],
            &[],
            None,
        );
        let top = p.roof_top(&plot);
        for part in &plan.parts {
            for q in points(&part.geo) {
                assert!(q[1] <= top + 1e-6, "lot {x}: {} at {}", part.name, q[1]);
            }
        }
    }
}
