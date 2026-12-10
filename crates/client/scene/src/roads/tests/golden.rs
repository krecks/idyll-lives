//! The roads against their golden (`golden.json`, recorded once): meshes' counts and weighted sums compared, and the small
//! answers.

use crate::geometry::Geo;
use crate::roads::markings::{junction_stretches, lane_layout, road_markings};
use crate::roads::motorway::*;
use crate::roads::road_meshes::*;
use client_base::protocol_town::RoadPlan;
use client_worldgen::junctions::{JunctionPlan, carriageway};
use client_worldgen::junctions_derive::plans_of;
use serde_json::{Value, json};

fn bless_keys(prefix: &str, items: impl IntoIterator<Item = (String, Value)>) {
    client_base::testing::check_golden(
        "crates/client/scene/src/roads/tests/golden.json",
        items.into_iter().map(|(k, v)| (format!("{prefix}/{k}"), v)),
    );
}

static GOLDEN: &str = include_str!("golden.json");

pub fn golden() -> Value {
    serde_json::from_str(GOLDEN).unwrap()
}

pub fn de<T: serde::de::DeserializeOwned>(v: &Value) -> T {
    serde_json::from_value(v.clone()).expect("a golden value")
}

/// A mesh's stat as the golden keeps it: counts, and each array's sum weighted by `(i % 7) + 1`.
pub fn stat(g: &Geo) -> Value {
    fn sum<T: Copy + Into<f64>>(a: &[T]) -> f64 {
        a.iter()
            .enumerate()
            .map(|(i, v)| (*v).into() * ((i % 7) + 1) as f64)
            .sum()
    }
    let idx: Vec<f64> = g.idx().iter().map(|v| *v as f64).collect();
    json!({ "v": g.vertex_count(), "t": g.idx().len() / 3, "pos": sum(g.pos()), "nor": sum(g.nor()), "uv": sum(g.uv()), "col": sum(g.col()), "cut": sum(g.cut()), "idx": sum(&idx) })
}

/// Whether `a` (ours) is `b` (the golden's): numbers within a millionth (relative), all else equal.
pub fn same(a: &Value, b: &Value, at: &str, wrong: &mut Vec<String>) {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => {
            let (x, y) = (x.as_f64().unwrap(), y.as_f64().unwrap());
            if (x - y).abs() > 1e-6 * 1f64.max(y.abs()) {
                wrong.push(format!("{at}: {x} not {y}"));
            }
        }
        (Value::Array(x), Value::Array(y)) => {
            if x.len() != y.len() {
                wrong.push(format!("{at}: {} items, not {}", x.len(), y.len()));
                return;
            }
            for (i, (p, q)) in x.iter().zip(y).enumerate() {
                same(p, q, &format!("{at}[{i}]"), wrong);
            }
        }
        (Value::Object(x), Value::Object(y)) => {
            for (k, q) in y {
                match x.get(k) {
                    Some(p) => same(p, q, &format!("{at}.{k}"), wrong),
                    None => wrong.push(format!("{at}.{k} missing")),
                }
            }
        }
        _ if a == b => {}
        _ => wrong.push(format!("{at}: {a} not {b}")),
    }
}

pub fn check(ours: Value, theirs: &Value) {
    let mut wrong = Vec::new();
    same(&ours, theirs, "", &mut wrong);
    assert!(
        wrong.is_empty(),
        "{} differences, the first: {:?}",
        wrong.len(),
        &wrong[..wrong.len().min(8)]
    );
}

fn meshes(
    roads: &[RoadPlan],
    clip: Option<Box>,
    margin: f64,
    into: RoadMeshes,
    junctions: &[JunctionPlan],
    worn: Option<&dyn Fn(usize) -> f64>,
    levels: Option<&dyn RoadLevels>,
) -> RoadMeshes {
    road_meshes(
        roads,
        clip,
        margin,
        into,
        Parts::Both,
        junctions,
        worn,
        levels,
    )
}

#[test]
fn the_hierarchy_roads_match_the_golden() {
    let g = golden();
    let h = &g["hierarchy"];
    let roads: Vec<RoadPlan> = de(&h["roads"]);
    let plans = plans_of(&roads);
    let worn = |ri: usize| {
        if matches!(
            roads[ri].kind,
            Some(
                client_base::protocol_town::RoadKind::Motorway
                    | client_base::protocol_town::RoadKind::Ramp
            )
        ) {
            carriageway(&roads[ri]) / 2.0
        } else {
            roads[ri].width / 2.0 - 1.35
        }
    };
    let lv = deck_levels(&roads).unwrap();
    let lvd: &dyn RoadLevels = &lv;
    let m = meshes(
        &roads,
        None,
        0.0,
        RoadMeshes {
            marks: Some(Geo::new()),
            median: Some(Geo::new()),
            ..RoadMeshes::new()
        },
        &plans,
        Some(&worn),
        Some(lvd),
    );
    let c = meshes(
        &roads,
        Some(Box {
            x: 100.0,
            z: 50.0,
            w: 80.0,
            d: 80.0,
        }),
        5.0,
        RoadMeshes {
            marks: Some(Geo::new()),
            ..RoadMeshes::new()
        },
        &plans,
        Some(&worn),
        Some(lvd),
    );
    let p = meshes(&roads, None, 0.0, RoadMeshes::new(), &[], None, None);
    let mut low = Geo::new();
    low_decks(
        &mut low,
        &roads,
        Some(lvd),
        true,
        &client_worldgen::roads_index::bridge_spans,
    );
    let ours = json!({
        "worn": { "surface": stat(&m.surface), "walk": stat(&m.walk), "shadows": stat(&m.shadows), "marks": stat(m.marks.as_ref().unwrap()), "median": stat(m.median.as_ref().unwrap()) },
        "clip": { "surface": stat(&c.surface), "walk": stat(&c.walk), "shadows": stat(&c.shadows), "marks": stat(c.marks.as_ref().unwrap()) },
        "plain": { "surface": stat(&p.surface), "walk": stat(&p.walk), "shadows": stat(&p.shadows) },
        "low": stat(&low),
    });
    if std::env::var_os("BLESS").is_some() {
        bless_keys(
            "/hierarchy",
            ["worn", "clip", "plain", "low"].map(|k| (k.to_string(), ours[k].clone())),
        );
        return;
    }
    let mut wrong = Vec::new();
    for k in ["worn", "clip", "plain", "low"] {
        same(&ours[k], &h[k], k, &mut wrong);
    }
    assert!(
        wrong.is_empty(),
        "{} differences, the first: {:?}",
        wrong.len(),
        &wrong[..wrong.len().min(8)]
    );
}

#[test]
fn the_hierarchy_answers_match_the_golden() {
    let g = golden();
    let h = &g["hierarchy"];
    let roads: Vec<RoadPlan> = de(&h["roads"]);
    let plans = plans_of(&roads);
    let pairs: Vec<Value> = motorway_pairs(&roads)
        .iter()
        .map(|(k, p)| json!([k, p.other, p.side, p.verge]))
        .collect();
    let bars: Vec<Value> = all_barriers(&roads).iter().map(|b| json!({ "a": b.a, "b": b.b, "runs": b.runs.iter().map(Vec::len).collect::<Vec<_>>() })).collect();
    let lv = deck_levels(&roads).unwrap();
    let signs: Vec<Value> = sign_spots(&roads, Some(&lv))
        .iter()
        .map(|s| json!({ "x": s.x, "z": s.z, "yaw": s.yaw, "y": s.y }))
        .collect();
    let layouts: Vec<Value> = (0..roads.len())
        .map(|i| match lane_layout(&roads, i) {
            None => Value::Null,
            Some(l) => json!({ "lanes": l.lanes.iter().map(|x| json!({ "off": x.off, "way": x.way })).collect::<Vec<_>>(), "dividers": l.dividers, "edges": l.edges, "dash": if l.dash == crate::roads::markings::Dash::Town { "town" } else { "motorway" } }),
        })
        .collect();
    let stretches: Vec<Value> = roads
        .iter()
        .map(|r| json!(junction_stretches(r, &plans, None)))
        .collect();
    let heights: Vec<Value> = roads
        .iter()
        .map(|r| json!([0.0, 10.0, 50.0, 120.0, 300.0, 470.0].map(|s| lv.road(r, s))))
        .collect();
    let lifted: Vec<Value> = roads
        .iter()
        .map(|r| json!(lifted_stretches(r, &lv)))
        .collect();
    let tiles: u64 = road_tiles(&roads, 480, 320)
        .iter()
        .map(|v| u64::from(*v))
        .sum();
    let stops: Vec<usize> = roads.iter().take(4).map(|r| level_stops(r).len()).collect();
    let ours = json!({ "pairs": pairs, "bars": bars, "signs": signs, "layouts": layouts, "stretches": stretches, "heights": heights, "lifted": lifted, "tiles": tiles, "levelStops": stops });
    if std::env::var_os("BLESS").is_some() {
        bless_keys(
            "/hierarchy",
            [
                "pairs",
                "bars",
                "signs",
                "layouts",
                "stretches",
                "heights",
                "lifted",
                "tiles",
                "levelStops",
            ]
            .map(|k| (k.to_string(), ours[k].clone())),
        );
        return;
    }
    let mut wrong = Vec::new();
    for k in [
        "pairs",
        "bars",
        "signs",
        "layouts",
        "stretches",
        "heights",
        "lifted",
        "tiles",
        "levelStops",
    ] {
        same(&ours[k], &h[k], k, &mut wrong);
    }
    assert!(
        wrong.is_empty(),
        "{} differences, the first: {:?}",
        wrong.len(),
        &wrong[..wrong.len().min(8)]
    );
    // The markings alone, on the roads in the golden's order.
    let mut marks = Geo::new();
    road_markings(&roads, &mut marks, &plans, Some(&lv), None);
    assert!(!marks.empty());
}

#[test]
fn the_junction_scenes_match_the_golden() {
    use client_worldgen::junctions::JunctionCuts;
    use client_worldgen::roads_index::RoadIndex;
    let g = golden();
    for (name, s) in g["scenes"].as_object().unwrap() {
        let roads: Vec<RoadPlan> = de(&s["roads"]);
        let plans = plans_of(&roads);
        let worn = |ri: usize| carriageway(&roads[ri]) / 2.0;
        let m = meshes(
            &roads,
            None,
            0.0,
            RoadMeshes {
                marks: Some(Geo::new()),
                median: Some(Geo::new()),
                ..RoadMeshes::new()
            },
            &plans,
            Some(&worn),
            None,
        );
        let index = RoadIndex::new(&roads);
        let cuts = JunctionCuts::of(&plans);
        let k = Kerb::new(&roads[0], 0, 1, &index, &cuts);
        let ours = json!({
            "roads": s["roads"], "walkStops": walk_stops(&roads).len(),
            "surface": stat(&m.surface), "walk": stat(&m.walk), "shadows": stat(&m.shadows), "marks": stat(m.marks.as_ref().unwrap()), "median": stat(m.median.as_ref().unwrap()),
            "kerb": { "length": k.length, "at": ([0.0, 10.0, 33.3, 90.0].map(|x| k.at(x, 0.5))), "yaw": ([0.0, 33.0].map(|x| k.yaw(x))), "open": ([0.0, 10.0, 49.0, 51.0, 60.0, 99.0].map(|x| k.open(x))), "along": k.along(30.0, 55.0) },
        });
        if std::env::var_os("BLESS").is_some() {
            bless_keys(
                &format!("/scenes/{name}"),
                ours.as_object()
                    .unwrap()
                    .iter()
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect::<Vec<_>>(),
            );
            continue;
        }
        let mut wrong = Vec::new();
        same(&ours, s, name, &mut wrong);
        assert!(
            wrong.is_empty(),
            "{name}: {} differences, the first: {:?}",
            wrong.len(),
            &wrong[..wrong.len().min(8)]
        );
    }
}

#[test]
fn the_barrier_matches_the_golden() {
    let g = golden();
    let roads: Vec<RoadPlan> = de(&g["hierarchy"]["roads"]);
    let run = &all_barriers(&roads)[0].runs[0];
    let (mut full, mut plain) = (Geo::new(), Geo::new());
    barrier(&mut full, run, &|_| 1.5, false);
    barrier(&mut plain, run, &|_| 0.0, true);
    check(
        json!({ "full": stat(&full), "plain": stat(&plain) }),
        &g["barrier"],
    );
}

#[test]
fn a_land_the_town_follows_matches_the_golden() {
    use crate::roads::land_surface::Levels;
    use crate::roads::pads::{pad_geometry, pad_mask, pads_of};
    use crate::roads::street_ground::lots_filled;
    use client_base::protocol_town::PathRect;
    use client_worldgen::built_surface::{SurfaceWorld, built_surface_of};
    use client_worldgen::land::blank_land;
    let g = golden();
    let l = &g["land"];
    let (w, d) = (l["W"].as_f64().unwrap(), l["D"].as_f64().unwrap());
    let roads: Vec<RoadPlan> = de(&l["roads"]);
    let paths: Vec<PathRect> = l["paths"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| PathRect {
            x: p["x"].as_f64().unwrap(),
            z: p["z"].as_f64().unwrap(),
            w: p["w"].as_f64().unwrap(),
            d: p["d"].as_f64().unwrap(),
            look: None,
        })
        .collect();
    let facing: Vec<f64> = de(&l["facing"]);
    let plots: Vec<[f64; 4]> = l["plots"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| ["x", "z", "w", "d"].map(|k| p[k].as_f64().unwrap()))
        .collect();
    let mut land = blank_land(w, d, "follow");
    let h: Vec<i16> = l["h"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_f64().unwrap() as i16)
        .collect();
    land.h = h;
    let sw = SurfaceWorld {
        plots: plots.clone(),
        roads: &roads,
        paths: &paths,
        facing: Some(&facing),
        slope: Some(0.5),
        junctions: &[],
    };
    let surface = built_surface_of(&sw, land);
    let levels = Levels::new(surface, &roads);
    let junctions: Vec<JunctionPlan> = Vec::new();
    let m = meshes(
        &roads,
        None,
        0.0,
        RoadMeshes::new(),
        &junctions,
        None,
        Some(&levels),
    );
    let wornf = |ri: usize| carriageway(&roads[ri]) / 2.0;
    let w2 = meshes(
        &roads,
        None,
        0.0,
        RoadMeshes {
            marks: Some(Geo::new()),
            ..RoadMeshes::new()
        },
        &junctions,
        Some(&wornf),
        Some(&levels),
    );
    let pads = pads_of(&levels.surface, plots.len());
    let mask = pad_mask(&pads, w, d);
    let wsum: f64 = mask
        .iter()
        .enumerate()
        .map(|(i, v)| f64::from(*v) * ((i % 7) + 1) as f64)
        .sum();
    let gs = pad_geometry(
        &|x, z| 0.05 * x - 0.02 * z,
        &pads,
        &|x, _| (x / 64.0).floor(),
        &|x, z, _, o| {
            o[0] = x / 200.0;
            o[1] = z / 120.0;
            o[2] = 0.5;
            0.5 + x / 400.0
        },
        &|x, z| [x / 8.0, z / 8.0],
    );
    let groups: Vec<Value> = gs
        .list
        .iter()
        .map(|(k, p)| json!({ "k": k, "slabs": stat(&p.slabs), "edges": stat(&p.edges) }))
        .collect();
    let filled = lots_filled(&levels.surface, plots.len());
    let fsum: f64 = filled
        .iter()
        .enumerate()
        .map(|(i, v)| f64::from(*v) * ((i % 7) + 1) as f64)
        .sum();
    let ours = json!({
        "m": { "surface": stat(&m.surface), "walk": stat(&m.walk), "shadows": stat(&m.shadows) },
        "w2": { "surface": stat(&w2.surface), "walk": stat(&w2.walk), "shadows": stat(&w2.shadows), "marks": stat(w2.marks.as_ref().unwrap()) },
        "junction": levels.junction(100.0, 40.0), "junctionHeights": levels.surface.junction_heights().len(),
        "road": ([0.0, 25.0, 100.0, 150.0, 199.0].map(|s| levels.road(&roads[0], s))),
        "padCount": pads.len(), "maskSum": wsum, "groups": groups, "filled": fsum,
        "at": ([[10.0, 10.0], [100.0, 40.0], [120.0, 70.0], [50.0, 100.0]].map(|[x, z]| levels.at(x, z))),
        "groundUnder": ([[10.0, 10.0], [100.0, 40.0]].map(|[x, z]| levels.ground_under(x, z))),
    });
    if std::env::var_os("BLESS").is_some() {
        bless_keys(
            "/land",
            ours.as_object()
                .unwrap()
                .iter()
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect::<Vec<_>>(),
        );
        return;
    }
    let mut wrong = Vec::new();
    for k in ours.as_object().unwrap().keys() {
        same(&ours[k], &l[k], k, &mut wrong);
    }
    assert!(
        wrong.is_empty(),
        "{} differences, the first: {:?}",
        wrong.len(),
        &wrong[..wrong.len().min(8)]
    );
}

#[test]
fn the_towns_paving_matches_the_golden() {
    use crate::roads::street_ground::{
        GroundLayer, LayerOptions, PARKING_SIGN, StreetGround, paving_layers,
    };
    use crate::roads::town_paving::{PavingWorld, town_paving};
    use client_base::protocol_town::{CarPark, ParkingBay, PlotInfo, WorldMeta};
    let g = golden();
    let p = &g["paving"];
    let wj = &p["world"];
    let plots: Vec<PlotInfo> = de(&wj["plots"]);
    let meta: WorldMeta = de(&wj["meta"]);
    let parking: Option<Vec<ParkingBay>> = de(&wj["parking"]);
    let car_parks: Option<Vec<CarPark>> = de(&wj["carParks"]);
    let world = PavingWorld {
        plots: &plots,
        meta: Some(&meta),
        parking: parking.as_deref(),
        car_parks: car_parks.as_deref(),
    };
    let paving = town_paving(&world);
    let (w, d) = (
        wj["width"].as_f64().unwrap() as usize,
        wj["storeyDepth"]
            .as_f64()
            .unwrap_or(wj["depth"].as_f64().unwrap()) as usize,
    );
    let wsum = |v: &[u8]| -> f64 {
        v.iter()
            .enumerate()
            .map(|(i, x)| f64::from(*x) * ((i % 7) + 1) as f64)
            .sum()
    };
    let mut parts: Vec<(usize, Vec<Vec<[f64; 2]>>)> = paving
        .laid(w, d)
        .parts
        .iter()
        .map(|(k, v)| (*k, v.clone()))
        .collect();
    parts.sort_by_key(|(k, _)| *k);
    let pieces: Vec<Value> = paving.pieces.iter().map(|q| json!({ "kind": format!("{:?}", q.kind).to_lowercase(), "edge": format!("{:?}", q.edge).to_lowercase(), "surface": format!("{:?}", q.surface).to_lowercase(), "n": q.poly.len(), "holes": q.holes.len(), "cuts": q.cuts.as_ref().map_or(0, Vec::len) })).collect();
    let layers_of = |l: &[GroundLayer]| -> Vec<Value> {
        l.iter()
            .map(|x| json!({ "name": x.name, "geo": stat(&x.geo) }))
            .collect()
    };
    // The world as `streetGround` reads it: the lots, meta, bays and car parks, and its size.
    let ws =
        crate::roads::tests::world_of(&plots, &meta, parking.as_deref(), car_parks.as_deref(), wj);
    let layers = paving_layers(&ws, &paving, None, &LayerOptions::default());
    let sg = StreetGround::new(&paving);
    let ids = sg.chunks(&ws);
    let adds: Vec<Value> = ids
        .iter()
        .map(|&id| {
            let a = sg.plan(&ws, id, None, None, true);
            json!({ "id": id, "key": sg.key(&ws, id, Some(0), true), "sk": sg.key(&ws, id, None, false), "signs": if a.signs.is_empty() { json!([]) } else { json!([a.signs]) }, "ground": layers_of(&a.ground) })
        })
        .collect();
    let ours = json!({
        "pieces": pieces, "bays": paving.bays.iter().map(|b| json!({ "corners": b.corners, "lines": b.lines })).collect::<Vec<_>>(), "signs": paving.signs,
        "tiles": wsum(&paving.tiles(w, d)), "mask": wsum(&paving.mask(w, d, false)), "maskAny": wsum(&paving.mask(w, d, true)),
        "parts": parts.iter().map(|(k, v)| json!([k, v])).collect::<Vec<_>>(), "layers": layers_of(&layers), "ids": ids, "adds": adds,
    });
    let _ = PARKING_SIGN;
    let mut wrong = Vec::new();
    for k in ours.as_object().unwrap().keys() {
        same(&ours[k], &p[k], k, &mut wrong);
    }
    assert!(
        wrong.is_empty(),
        "{} differences, the first: {:?}",
        wrong.len(),
        &wrong[..wrong.len().min(8)]
    );
}

#[test]
fn the_garden_paving_matches_the_golden() {
    use crate::roads::paving::*;
    use crate::roads::town_paving::{clip_by, clip_rect, course_cells, terrain_pieces};
    use client_base::protocol_town::PathRect;
    let g = golden();
    let rects: Vec<PathRect> = [
        (4.0, 2.0, 1.0, 6.0, None),
        (10.0, 4.0, 3.0, 8.0, Some("concrete")),
        (12.0, 8.0, 1.0, 6.0, Some("brick")),
        (20.0, 3.0, 4.0, 2.2, None),
        (2.5, 12.0, 2.0, 3.0, Some("nonsense")),
    ]
    .iter()
    .map(|&(x, z, w, d, look)| PathRect {
        x,
        z,
        w,
        d,
        look: look.map(str::to_string),
    })
    .collect();
    struct Ground;
    impl PathGround for Ground {
        fn pad(&self, x: f64, _z: f64) -> Option<f64> {
            (x < 15.0).then_some(0.7)
        }
        fn terrain(&self, x: f64, z: f64) -> f64 {
            0.1 * x + 0.05 * z
        }
    }
    let (mut g1, mut g2) = (Geo::new(), Geo::new());
    paved_rects(&mut g1, &rects, &rects, 0.014, None);
    paved_rects(&mut g2, &rects, &rects, 0.014, Some(&Ground));
    let layers: Vec<Value> = path_layers(&rects, "town")
        .iter()
        .map(|(n, r, m, y)| json!([n, r.len(), m, y]))
        .collect();
    let tg_layers: Vec<Value> = g["pavedRects"]["layers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| json!([l[0], l[1].as_array().unwrap().len(), l[2], l[3]]))
        .collect();
    check(json!(layers), &json!(tg_layers));
    check(
        json!({ "flat": stat(&g1), "ground": stat(&g2), "unpaved": unpaved(&rects).iter().map(|r| json!({ "x": r.x, "z": r.z, "w": r.w, "d": r.d, "look": r.look })).collect::<Vec<_>>() }),
        &json!({ "flat": g["pavedRects"]["flat"], "ground": g["pavedRects"]["ground"], "unpaved": g["pavedRects"]["unpaved"] }),
    );
    let cw: Vec<Value> = [1.0, 2.0, 2.6, 3.65, 5.0, 7.0]
        .iter()
        .map(|&h| {
            let c = carriageway(h);
            json!({ "at": c.at, "tone": ([-h, -h / 2.0, 0.0, 0.3, h / 3.0, h].map(|o| c.tone(o))) })
        })
        .collect();
    check(json!(cw), &g["carriageway"]);
    check(
        json!(([[0.0, 0.0], [3.3, 7.1], [100.5, -20.2]].map(|[x, z]| asphalt_vary(x, z)))),
        &g["vary"],
    );
    let r = repair(3.0, 4.0);
    assert_eq!(r.is_none(), g["repair"].is_null());
    let tints = json!([
        tint(0.5, [1.0; 3]),
        tint(0.8, [0.9, 1.0, 0.78]),
        tint(2.0, [1.0; 3]),
        tint(-1.0, [1.0; 3])
    ]);
    check(tints, &g["tint"]);
    check(
        json!({
            "by": clip_by(&[[0.0, 0.0], [4.0, 0.0], [4.0, 4.0], [0.0, 4.0]], [1.0, 0.0], [1.0, 4.0]),
            "rect": clip_rect(&[[0.0, 0.0], [4.0, 1.0], [3.0, 5.0]], 1.0, 1.0, 3.0, 3.0),
            "terrain": terrain_pieces(&[[1.0, 1.0], [5.0, 1.5], [4.5, 5.0], [1.5, 4.0]]),
            "cells": course_cells(0.0, 0.0, 12.0, 6.0, 5.0).iter().map(|c| json!({ "cell": c.cell, "joint": c.joint })).collect::<Vec<_>>(),
        }),
        &g["clip"],
    );
}

#[test]
fn the_country_roads_match_the_golden() {
    use crate::roads::country_roads::*;
    let g = golden();
    let c = &g["country"];
    let sum = |a: &[f64]| -> f64 {
        a.iter()
            .enumerate()
            .map(|(i, v)| v * ((i % 7) + 1) as f64)
            .sum()
    };
    let dump = |r: &CountryRoads| -> Value {
        let flat =
            |p: &Vec<[f64; 4]>| -> f64 { sum(&p.iter().flatten().copied().collect::<Vec<_>>()) };
        let mut pairs: Vec<(usize, usize)> = r.pairs.iter().map(|(a, b)| (*a, *b)).collect();
        pairs.sort_unstable();
        let mut decks: Vec<(usize, usize, f64)> = r
            .decks
            .iter()
            .map(|(k, d)| (*k, d.on.iter().filter(|b| **b).count(), sum(&d.bed)))
            .collect();
        decks.sort_by_key(|d| d.0);
        json!({
            "roads": r.roads.iter().map(flat).collect::<Vec<_>>(), "lens": r.roads.iter().map(Vec::len).collect::<Vec<_>>(),
            "motorways": r.motorways.iter().collect::<Vec<_>>(), "barriers": r.barriers.iter().map(flat).collect::<Vec<_>>(),
            "pairs": pairs.iter().map(|p| json!([p.0, p.1])).collect::<Vec<_>>(), "decks": decks.iter().map(|d| json!([d.0, d.1, d.2])).collect::<Vec<_>>(),
            "links": r.links.iter().map(|l| json!({ "x": l.x, "z": l.z, "w": l.w, "d": l.d })).collect::<Vec<_>>(),
        })
    };
    let near = |x: f64, z: f64| {
        f64::max(f64::max(-x, 0.0), f64::max(x - 400.0, 0.0))
            .hypot(f64::max(f64::max(-z, 0.0), f64::max(z - 400.0, 0.0)))
    };
    let wet = |_x: f64, z: f64| f64::min(z - 190.0, 210.0 - z);
    let world_with =
        |roads: Value, w: f64, d: f64| -> client_base::protocol_world::WorldStructure {
            let meta: client_base::protocol_town::WorldMeta =
                serde_json::from_value(json!({ "roads": roads })).unwrap();
            super::world_of(&[], &meta, None, None, &json!({ "width": w, "depth": d }))
        };
    let out = |z: f64| json!({ "points": [[40, z], [0, z]], "width": 7, "ends": ["join", "out"], "kind": "country" });
    let ground_a = |_x: f64, z: f64| (z - 200.0).abs() * 0.4;
    let land = RoadLand {
        seed: 11.0,
        w: 400.0,
        d: 400.0,
        ring: 260.0,
        ground: &ground_a,
        water_edge: &wet,
        distance_to_town: &near,
        follows: false,
        water: None,
        surface: None,
    };
    let a = CountryRoads::new(
        &land,
        &world_with(json!([out(150.0), out(260.0)]), 400.0, 400.0),
        "Test",
    );
    check(dump(&a), &c["a"]);
    // The river swinging across the way of a road out west, seeds 1 to 8.
    let mid = |x: f64| 200.0 - 80.0 * f64::min(1.0, f64::max(0.0, -x / 80.0));
    let (ground_b, wet_b) = (
        move |x: f64, z: f64| (z - mid(x)).abs() * 0.4,
        move |x: f64, z: f64| 10.0 - (z - mid(x)).abs(),
    );
    let wb = world_with(
        json!([{ "points": [[40, 150], [0, 150]], "width": 7, "ends": ["join", "out"], "kind": "country" }]),
        400.0,
        400.0,
    );
    for seed in 1..=8 {
        let land = RoadLand {
            seed: seed as f64,
            w: 400.0,
            d: 400.0,
            ring: 260.0,
            ground: &ground_b,
            water_edge: &wet_b,
            distance_to_town: &near,
            follows: false,
            water: None,
            surface: None,
        };
        check(
            dump(&CountryRoads::new(&land, &wb, "Test")),
            &c["b"][seed as usize - 1],
        );
    }
    // A motorway past the edge.
    let outside = |x: f64, z: f64| {
        f64::max(
            f64::max(0.0, -x),
            f64::max(f64::max(x - 200.0, -z), z - 200.0),
        )
    };
    let (ground_c, wet_c) = (
        |x: f64, _z: f64| if x < 1.0 { -3.0 } else { 0.5 },
        |x: f64, _z: f64| if x < 1.0 { 1.0 - x } else { -100.0 },
    );
    let line = |z: f64, oneway: i32| json!({ "points": (0..21).map(|i| json!([f64::from(i) * 10.0, z])).collect::<Vec<_>>(), "width": 11, "ends": ["out", "out"], "kind": "motorway", "oneway": oneway });
    let wc = world_with(json!([line(100.0, 1), line(109.0, -1)]), 200.0, 200.0);
    let bridge = |_x: f64, _z: f64| 4.0;
    let lc = RoadLand {
        seed: 1.0,
        w: 200.0,
        d: 200.0,
        ring: 300.0,
        ground: &ground_c,
        water_edge: &wet_c,
        distance_to_town: &outside,
        follows: true,
        water: Some(-0.35),
        surface: Some(&bridge),
    };
    let rc = CountryRoads::new(&lc, &wc, "Test");
    let probes = [
        [-100.0, 104.5],
        [260.0, 100.0],
        [10.0, 100.0],
        [-50.0, 109.0],
        [-200.0, 90.0],
    ];
    let mut ours = dump(&rc);
    ours["near"] = json!(probes.map(|[x, z]| {
        rc.near(x, z)
            .map(|n| json!({ "dist": n.dist, "h": n.h, "width": n.width }))
    }));
    check(ours, &c["c"]);
    let le = RoadLand {
        surface: None,
        ..lc
    };
    check(dump(&CountryRoads::new(&le, &wc, "Test")), &c["e"]);
}
