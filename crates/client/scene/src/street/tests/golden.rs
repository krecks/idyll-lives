//! The street against its golden: the town view's buildings, the buildings dressed, fences, the
//! pedestrians' head, decks, and the street planned chunk by chunk for a dozen worlds, compared to a millionth, and each
//! chunk as text (`drawn`) hashed exactly.

use super::{check, de, golden, stat, world, wsum};
use crate::geometry::Geo;
use crate::house::{FarPart, HousePlanner};
use crate::model_entry::StandIn;
use crate::street::building_dress::{dress_building, front_side};
use crate::street::decks::{DeckHeights, OverpassOptions, bridge, overpass, pier_stations};
use crate::street::fences::{
    FenceOut, GateLeaf, hedge_at, plan_fences, swung_gate, wall_corners, write_fences,
};
use crate::street::painter::Painter;
use crate::street::plan::{Mode, StreetBase, TownStreet};
use crate::street::shown_fences::shown_fences;
use crate::street::signals::pedestrian_head;
use crate::street::town_buildings::{
    LitPart, RoofKind, TownBuilding, TownLotHouse, far_building, home_lights, lit_at, lot_building,
    lot_look_building, unit_meshes,
};
use crate::street::{ChunkPlan, Inst, ObjectLook, StreetSource};
use client_base::chunks::FNV_OFFSET;
use client_base::content_types_b::FenceStyleDef;
use client_base::js;
use client_base::protocol_build::{Axis, FenceEdge};
use client_base::protocol_town::{BuildingUse, Hours, LotLook};
use serde_json::{Value, json};

fn roof_name(r: RoofKind) -> &'static str {
    match r {
        RoofKind::Gable => "gable",
        RoofKind::Hip => "hip",
        RoofKind::Flat => "flat",
        RoofKind::Mansard => "mansard",
        RoofKind::Spire => "spire",
    }
}

fn roof_of(s: &str) -> RoofKind {
    match s {
        "gable" => RoofKind::Gable,
        "hip" => RoofKind::Hip,
        "flat" => RoofKind::Flat,
        "mansard" => RoofKind::Mansard,
        _ => RoofKind::Spire,
    }
}

/// A building as the golden has it (keys it leaves out are not compared: `same` checks the golden's keys).
pub fn building_json(t: &TownBuilding) -> Value {
    let mut v = json!({ "roof": roof_name(t.roof), "cx": t.cx, "cz": t.cz, "ux": t.ux, "uz": t.uz, "w": t.w, "d": t.d, "base": t.base, "top": t.top, "rise": t.rise, "wall": t.wall, "roofColor": t.roof_color, "floor": t.floor, "style": t.style, "lit": t.lit, "home": t.home, "seed": t.seed, "accent": t.accent, "church": t.church, "flats": t.flats });
    if let Some((w, r)) = t.paint {
        v["paint"] = json!({ "wall": w, "roof": r });
    }
    if let Some(h) = &t.hours {
        v["hours"] = json!(h);
    }
    if let Some(c) = t.chunk {
        v["chunk"] = json!(c);
    }
    v
}

fn flat(_: f64, _: f64) -> f64 {
    0.0
}
fn slope(x: f64, z: f64) -> f64 {
    x * 0.5 + z * 0.1
}

#[test]
fn the_town_views_buildings_match_the_golden() {
    let g = &golden()["townBuildings"];
    for c in g["looks"].as_array().unwrap() {
        let look: LotLook = de(&c["look"]);
        let hours: Option<Hours> = de(&c["hours"]);
        let ground: &dyn Fn(f64, f64) -> f64 = if c["slope"].as_bool().unwrap() {
            &slope
        } else {
            &flat
        };
        let t = lot_look_building(
            de(&c["box"]),
            &look,
            c["storeys"].as_f64().unwrap(),
            c["pad"].as_f64().unwrap(),
            ground,
            hours.as_ref(),
            c["flats"].as_bool().unwrap(),
        );
        let mut far = Geo::new();
        far_building(&mut far, &t);
        let lit: Vec<Value> = [0.0, 300.0, 600.0, 1000.0, 1200.0, 1430.0]
            .iter()
            .map(|&m| {
                let w = (look.look - 1.0) / 5.0 % 7.0;
                json!([
                    lit_at(&t, m, w, None),
                    lit_at(&t, m, w, Some(LitPart::Place)),
                    lit_at(&t, m, w, Some(LitPart::Flats))
                ])
            })
            .collect();
        check(
            json!({ "t": building_json(&t), "far": stat(&far), "lit": lit }),
            &json!({ "t": c["t"], "far": c["far"], "lit": c["lit"] }),
        );
    }
    for c in g["lots"].as_array().unwrap() {
        let h = &c["h"];
        let house = TownLotHouse {
            id: h["id"].as_f64().unwrap(),
            chunk: h["chunk"].as_f64().unwrap(),
            r#box: de(&h["box"]),
            storeys: h["storeys"].as_f64().unwrap(),
            wall: de(&h["wall"]),
            roof: de(&h["roof"]),
            shape: roof_of(h["shape"].as_str().unwrap()),
            parts: h["parts"]
                .as_array()
                .unwrap()
                .iter()
                .map(|p| FarPart {
                    r#box: de(&p["box"]),
                    from: de(&p["from"]),
                    to: de(&p["to"]),
                    rise: de(&p["rise"]),
                    wall: de(&p["wall"]),
                })
                .collect(),
            pad: de(&h["pad"]),
            look: de(&h["look"]),
            hours: de(&h["hours"]),
            flats: false,
            tower_end: None,
        };
        let up: Vec<Value> = lot_building(&house, &slope, true)
            .iter()
            .map(building_json)
            .collect();
        let down: Vec<Value> = lot_building(&house, &slope, false)
            .iter()
            .map(building_json)
            .collect();
        check(
            json!({ "up": up, "down": down }),
            &json!({ "up": c["up"], "down": c["down"] }),
        );
    }
    let u = unit_meshes();
    let units = json!({ "walls": stat(&u.walls), "gable": stat(&u.gable), "hip": stat(&u.hip), "flat": stat(&u.flat), "mansard": stat(&u.mansard), "spire": stat(&u.spire) });
    check(units, &g["units"]);
    let home: Vec<f64> = (0..49)
        .map(|i| home_lights(i as f64 * 30.0 - 30.0))
        .collect();
    check(json!(home), &g["home"]);
}

fn use_of(s: &str) -> BuildingUse {
    de(&json!(s))
}

#[test]
fn buildings_dressed_match_the_golden() {
    for c in golden()["dress"].as_array().unwrap() {
        let look: LotLook = de(&c["look"]);
        let t = lot_look_building(
            de(&c["box"]),
            &look,
            c["storeys"].as_f64().unwrap(),
            c["pad"].as_f64().unwrap(),
            &flat,
            None,
            c["flats"].as_bool().unwrap(),
        );
        let to: Option<[f64; 2]> = de(&c["to"]);
        let d = dress_building(
            &t,
            use_of(c["look"]["use"].as_str().unwrap()),
            to,
            de(&c["door"]),
            de(&c["flatsDoor"]),
        );
        let parts: Vec<Value> = d
            .parts
            .iter()
            .map(|p| json!([p.name, p.surface.key().unwrap(), p.cast, stat(&p.geo)]))
            .collect();
        let panes: Vec<Value> = d.panes.iter().map(stat).collect();
        check(
            json!({ "t": building_json(&t), "front": front_side(&t, to), "parts": parts, "panes": panes }),
            &json!({ "t": c["t"], "front": c["front"], "parts": c["parts"], "panes": c["panes"] }),
        );
    }
}

fn inst_json(i: &Inst) -> Value {
    json!(i.values())
}

fn gate_json(g: &GateLeaf) -> Value {
    let f = |v: &[f32]| wsum(&v.iter().map(|x| *x as f64).collect::<Vec<_>>());
    json!({ "axis": if g.axis == Axis::H { "h" } else { "v" }, "centre": g.centre, "hinge": g.hinge, "along": g.along, "first": g.first, "rest": f(&g.rest), "restNormals": f(&g.rest_normals), "y": g.y, "posts": g.posts.iter().map(|p| json!({ "x": p.x, "z": p.z, "y": p.y, "first": p.first, "count": p.count })).collect::<Vec<_>>(), "swung": f(&swung_gate(g, 0.6, -1.0).0) })
}

#[test]
fn fences_match_the_golden() {
    let g = &golden()["fences"];
    let styles: Vec<FenceStyleDef> = de(&g["styles"]);
    for (s, run) in g["runs"].as_array().unwrap().iter().enumerate() {
        let fences: Vec<FenceEdge> = de(&run["fences"]);
        let walls = wall_corners([(Axis::V, s as f64 * 10.0 + 4.0, 5.0)]);
        let wall_at = |x: f64, z: f64| crate::street::fences::has_corner(&walls, x, z);
        let ground = |x: f64, z: f64| x * 0.05 + z * 0.02;
        let plan = plan_fences(&fences, &styles, s == 5, Some(&wall_at), Some(&ground)).unwrap();
        let mut p = Painter::new(Geo::new());
        let post_here = |x: f64, _z: f64| x % 2.0 == 0.0;
        let mut hedges = Vec::new();
        write_fences(
            &mut p,
            &fences[1..],
            &styles,
            FenceOut {
                gates: None,
                hedges: Some(&mut hedges),
                posts_from: Some(&fences),
                post_here: Some(&post_here),
                ..Default::default()
            },
        );
        let ours = json!({ "geo": stat(&plan.geo), "gates": plan.gates.iter().map(gate_json).collect::<Vec<_>>(), "hedges": plan.hedges.iter().map(inst_json).collect::<Vec<_>>(), "part": stat(&p.geo) });
        check(
            ours,
            &json!({ "geo": run["geo"], "gates": run["gates"], "hedges": run["hedges"], "part": run["part"] }),
        );
    }
    let at: Vec<Value> = [
        (1.5, 2.0, Axis::H),
        (3.0, 4.5, Axis::V),
        (10.5, 20.0, Axis::H),
    ]
    .iter()
    .map(|&(x, z, a)| inst_json(&hedge_at(x, z, a)))
    .collect();
    check(json!(at), &g["hedgeAt"]);
}

#[test]
fn the_pedestrians_head_matches_the_golden() {
    let h = pedestrian_head();
    check(
        json!({ "housing": stat(&h.housing), "walk": stat(&h.walk), "dontWalk": stat(&h.dont_walk) }),
        &golden()["signals"],
    );
}

fn line(x0: f64, z0: f64, x1: f64, z1: f64, n: usize) -> Vec<[f64; 2]> {
    (0..=n)
        .map(|i| {
            [
                x0 + ((x1 - x0) * i as f64) / n as f64,
                z0 + ((z1 - z0) * i as f64) / n as f64,
            ]
        })
        .collect()
}

#[test]
fn decks_match_the_golden() {
    let g = &golden()["decks"];
    let mut bent = line(0.0, 0.0, 30.0, 0.0, 30);
    bent.extend(line(30.0, 0.0, 50.0, 20.0, 28).into_iter().skip(1));
    let one = |f: &dyn Fn(&mut Painter)| {
        let mut p = Painter::new(Geo::new());
        f(&mut p);
        stat(&p.geo)
    };
    let deck = |u: f64| 1.0 + u * 0.05;
    let ground = |x: f64, z: f64| -2.0 - x * 0.01 + z * 0.02;
    let stops = vec![7.5, 21.0, 33.0];
    let high = DeckHeights {
        deck: &deck,
        ground: &ground,
        stops: stops.clone(),
    };
    let d6 = |u: f64| 6.0 + u * 0.01;
    let over_high = DeckHeights {
        deck: &d6,
        ground: &ground,
        stops,
    };
    let six = |_: f64| 6.0;
    let zero = |_: f64, _: f64| 0.0;
    let level = DeckHeights {
        deck: &six,
        ground: &zero,
        stops: Vec::new(),
    };
    let ramp = |u: f64| u * 0.1;
    let ramp_h = DeckHeights {
        deck: &ramp,
        ground: &zero,
        stops: Vec::new(),
    };
    let ours = json!({
        "bridgeFlat": one(&|p| bridge(&line(0.0, 0.0, 37.0, 0.0, 37), 7.0, p, None)),
        "bridgeBent": one(&|p| bridge(&bent, 9.0, p, None)),
        "bridgeHigh": one(&|p| bridge(&bent, 9.0, p, Some(&high))),
        "overFlat": one(&|p| overpass(&line(0.0, 0.0, 70.0, 0.0, 70), 7.0, p, None, &OverpassOptions::default())),
        "overHigh": one(&|p| overpass(&line(0.0, 0.0, 70.0, 10.0, 70), 9.0, p, Some(&over_high), &OverpassOptions { clear: vec![[30.0, 40.0]], ..Default::default() })),
        "overInner": one(&|p| overpass(&bent, 11.0, p, Some(&level), &OverpassOptions { inner: Some(1.0), inner_apron: Some(1.5), ..Default::default() })),
        "overSolid": one(&|p| overpass(&line(0.0, 0.0, 40.0, 0.0, 40), 7.0, p, Some(&ramp_h), &OverpassOptions { solid: true, inner: Some(-1.0), ..Default::default() })),
        "piers": [pier_stations(100.0, 5.0, &[]), pier_stations(100.0, 5.0, &[[18.0, 24.0]]), pier_stations(60.0, 3.0, &[[0.0, 4.0], [28.0, 33.0]]), pier_stations(20.0, 1.0, &[])],
    });
    check(ours, g);
}

/// What a chunk draws, as text (`drawn`): vertex positions rounded, instances.
pub fn drawn(c: &ChunkPlan) -> String {
    let r = |v: f64| js::to_fixed(js::round(v * 1000.0) / 1000.0 + 0.0, 3);
    let geo = |pos: &[f64]| pos.iter().map(|v| r(*v)).collect::<Vec<_>>().join(",");
    let five: Vec<String> = [&c.walk, &c.props, &c.glow, &c.pools, &c.shadows]
        .iter()
        .map(|g| geo(g.pos()))
        .collect();
    let v = json!([
        c.silhouettes
            .parts
            .iter()
            .map(|p| json!([p.name, geo(p.geo.pos())]))
            .collect::<Vec<_>>(),
        c.silhouettes
            .homes
            .iter()
            .map(|(_, g)| geo(g.pos()))
            .collect::<Vec<_>>(),
        five,
        c.lot.as_ref().map(|l| geo(l.props.pos())),
        c.batches
            .iter()
            .map(|(k, l)| json!([
                k,
                l.iter()
                    .map(|i| i
                        .values()
                        .iter()
                        .map(|v| r(*v))
                        .collect::<Vec<_>>()
                        .join(" "))
                    .collect::<Vec<_>>()
            ]))
            .collect::<Vec<_>>(),
        c.ground
            .iter()
            .map(|g| json!([g.name, geo(g.geo.pos())]))
            .collect::<Vec<_>>(),
    ]);
    serde_json::to_string(&v).unwrap()
}

/// FNV-1a over a string's UTF-16 units, as `drawn` is hashed.
pub fn fnv(s: &str) -> u32 {
    client_base::chunks::hash_string(s, FNV_OFFSET)
}

fn chunk_stat(c: &ChunkPlan) -> Value {
    let parts = |p: &[crate::house::HousePart]| {
        p.iter()
            .map(|p| json!([p.name, stat(&p.geo)]))
            .collect::<Vec<_>>()
    };
    let lamps: Vec<Value> = c
        .silhouettes
        .lamps
        .iter()
        .map(|(l, look)| {
            let mut v: Vec<f64> = l.to_vec();
            if let Some(k) = look {
                v.push(*k as f64);
            }
            json!(v)
        })
        .collect();
    let garage = |g: &Option<crate::house::GarageSpec>| {
        g.map(|g| {
            let mut v = json!({ "x0": g.x0, "z0": g.z0, "x1": g.x1, "z1": g.z1 });
            if let Some(d) = g.door {
                v["door"] = json!(d);
            }
            v
        })
    };
    json!({
        "drawn": fnv(&drawn(c)),
        "parts": parts(&c.silhouettes.parts),
        "homes": c.silhouettes.homes.iter().map(|(_, g)| stat(g)).collect::<Vec<_>>(),
        "lamps": lamps,
        "walk": stat(&c.walk),
        "props": stat(&c.props),
        "glow": stat(&c.glow),
        "pools": stat(&c.pools),
        "shadows": stat(&c.shadows),
        "lot": c.lot.as_ref().map(|l| json!({ "parts": parts(&l.silhouettes.parts), "props": stat(&l.props), "glow": stat(&l.glow), "pools": stat(&l.pools), "porches": l.porches.iter().map(|p| json!([p.look, stat(&p.props), stat(&p.glow), stat(&p.pools)])).collect::<Vec<_>>() })),
        "batches": c.batches.iter().map(|(k, l)| json!([k, l.len(), wsum(&crate::street::flat(l))])).collect::<Vec<_>>(),
        "ground": c.ground.iter().map(|g| json!([g.name, g.material, g.paint, g.toned, stat(&g.geo)])).collect::<Vec<_>>(),
        "specs": c.specs.iter().map(|s| json!([s.x0, s.z0, s.x1, s.z1, s.front, s.door, garage(&s.garage), s.dressing_only, s.home, s.cover])).collect::<Vec<_>>(),
        "buildings": c.buildings.iter().map(|(t, panes)| json!([t.cx, t.cz, t.top, panes.iter().map(stat).collect::<Vec<_>>()])).collect::<Vec<_>>(),
    })
}

pub fn yes(_: &str) -> bool {
    true
}
pub fn no_vary(_: &str) -> f64 {
    0.0
}
pub fn bench_look(_: &str) -> Option<ObjectLook> {
    Some(ObjectLook {
        model: "model.gardenBench".into(),
        footprint: [2.0, 1.0],
        stand_in: StandIn {
            layer: None,
            radius: 0.0,
        },
    })
}

/// The plan options by name: the game's street, the street tests' plain one, the menus' overview.
pub fn options(name: &str) -> StreetSource<'static> {
    match name {
        "game" => StreetSource {
            has: &yes,
            vary: &no_vary,
            lived: true,
            look: Some(&bench_look),
            ground: true,
            fence_styles: &[],
        },
        "plain" => StreetSource {
            has: &yes,
            vary: &no_vary,
            lived: false,
            look: None,
            ground: false,
            fence_styles: &[],
        },
        _ => StreetSource {
            has: &yes,
            vary: &no_vary,
            lived: true,
            look: Some(&bench_look),
            ground: false,
            fence_styles: &[],
        },
    }
}

#[test]
fn the_shown_fences_match_the_golden() {
    let g = &golden()["street"];
    for (name, w) in g["worlds"].as_object().unwrap() {
        let w = world(w);
        let ours: Vec<Value> = shown_fences(&w, &[])
            .iter()
            .map(|f| serde_json::to_value(f).unwrap())
            .collect();
        check(json!(ours), &g["fences"][name]);
    }
}

#[test]
fn the_street_matches_the_golden() {
    let g = &golden()["street"];
    let planner = HousePlanner::new();
    let mut wrong: Vec<String> = Vec::new();
    let bless = std::env::var_os("BLESS").is_some();
    let mut blessed: Vec<(usize, Value)> = Vec::new();
    for (idx, run) in g["runs"].as_array().unwrap().iter().enumerate() {
        let name = run["world"].as_str().unwrap();
        let w = world(&g["worlds"][name]);
        let base = StreetBase::new(&w);
        let opts = options(run["opts"].as_str().unwrap());
        let mode = if run["mode"] == "game" {
            Mode::Game
        } else {
            Mode::Town
        };
        let focus = run["focus"].as_f64().unwrap();
        let mut street = TownStreet::new(&planner, &w, &base, &opts, mode, None);
        let ids = street.chunk_ids();
        let at = format!("{name}/{}/{mode:?}/{focus}", run["opts"]);
        super::same(&json!(ids), &run["ids"], &format!("{at}.ids"), &mut wrong);
        let far: Vec<Value> = ids
            .iter()
            .map(|&id| street.far_chunk(id, focus).map(|(_, g)| stat(g)).into())
            .collect();
        let chunks: Vec<Value> = ids
            .iter()
            .map(|&id| chunk_stat(&street.chunk(id, focus)))
            .collect();
        let houses: Vec<Value> = street
            .town_houses(focus)
            .iter()
            .map(|h| json!([h.0, h.1.id, h.2]))
            .collect();
        let ours =
            json!({ "chunks": chunks, "far": far, "ranks": street.rank_spots(), "houses": houses });
        if bless {
            blessed.push((idx, ours));
        } else {
            super::same(
                &ours,
                &json!({ "chunks": run["chunks"], "far": run["far"], "ranks": run["ranks"], "houses": run["houses"] }),
                &at,
                &mut wrong,
            );
        }
    }
    if bless {
        assert!(wrong.is_empty(), "id mismatch while blessing: {wrong:?}");
        let file = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("src/street/tests/golden.json");
        let text = std::fs::read_to_string(&file).unwrap();
        let mut root: Value = serde_json::from_str(&text).unwrap();
        let runs = root["street"]["runs"].as_array_mut().unwrap();
        for (idx, ours) in blessed {
            for key in ["chunks", "far", "ranks", "houses"] {
                runs[idx][key] = ours[key].clone();
            }
        }
        std::fs::write(&file, serde_json::to_string_pretty(&root).unwrap()).unwrap();
        return;
    }
    assert!(
        wrong.is_empty(),
        "{} differences, the first: {:#?}",
        wrong.len(),
        &wrong[..wrong.len().min(30)]
    );
}
