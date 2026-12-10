//! The town file's open-world fields: its areas, driveways, cars and typed exits.

use super::*;

/// The town file's open-world fields (`openWorldFields`): its areas, the driveways and cars, the typed exits, the
/// rest of the file (`file`) and of its `meta`.
pub(super) struct OpenFields {
    pub(super) areas: Vec<TownArea>,
    pub(super) exits: Option<Value>,
    pub(super) file: Vec<(String, Value)>,
    pub(super) meta: Option<serde_json::Map<String, Value>>,
}

pub(super) fn open_world_fields(
    t: &Templates,
    town: &NeighbourhoodDraft,
    drives: &[LaidDrive],
    cars: &[LaidCar],
    built: &[Option<Rect>],
) -> OpenFields {
    let areas: Vec<TownArea> = match &town.open {
        Some(o) => o.areas.clone(),
        None => vec![value_of(
            json!({ "name": town.name, "kind": "hamlet", "x": 0, "z": 0, "w": town.width, "d": town.depth }),
        )],
    };
    let roads = RoadIndex::new(&town.roads);
    let r2 = |v: f64| js::round(v * 100.0) / 100.0;
    let r3 = |v: f64| js::round(v * 1000.0) / 1000.0;
    let at_s = |road: usize, s: f64| {
        point_at(
            &town.roads[road].points,
            s,
            &lengths(&town.roads[road].points),
        )
        .p
    };
    // Where each driveway meets the road it leads to (not a trail), the way it runs to it, and the way out along it.
    let mut streets: HashMap<usize, f64> = HashMap::new();
    let filed: Vec<Value> = drives
        .iter()
        .map(|d| {
            let fc = d.facing as u8;
            let across = if fc == 1 { -1.0 } else if fc == 3 { 1.0 } else { 0.0 };
            let road = d.meets.map(|m| (m.road, m.s)).or_else(|| nearest_road(&town.roads, &roads, d.street));
            let at = road.map_or(d.street, |(r, s)| at_s(r, s));
            let mut o = json!({ "plot": d.plot, "x": r2(d.inner[0]), "z": r2(d.inner[1]), "front": if fc == 0 { -1.0 } else if fc == 2 { 1.0 } else { 0.0 } });
            if across != 0.0 {
                o["frontX"] = json!(across);
            }
            o["street"] = json!(r2(at[1]));
            if let Some((r, s)) = road {
                o["road"] = json!(r);
                o["s"] = json!(r2(s));
            }
            streets.entry(d.plot).or_insert(r2(at[1]));
            o
        })
        .collect();
    let parked: Vec<Value> = cars
        .iter()
        .map(|c| {
            let p = &c.car;
            json!({
                "plot": c.plot, "x": r3(p.x), "z": r3(p.z), "yaw": r3(p.yaw), "street": streets.get(&c.plot).copied().unwrap_or(r3(p.z)),
                "len": p.len, "wid": p.wid, "body": p.body, "paint": p.paint,
            })
        })
        .collect();
    let Some(open) = &town.open else {
        return OpenFields {
            areas,
            exits: None,
            file: vec![
                ("drives".into(), Value::Array(filed)),
                ("cars".into(), Value::Array(parked)),
            ],
            meta: None,
        };
    };
    let ways: Vec<RoadPlan> = town
        .roads
        .iter()
        .filter(|r| r.kind != Some(RoadKind::Trail))
        .cloned()
        .collect();
    let exits: Vec<Value> = road_exits(&ways, town.width, town.depth)
        .iter()
        .map(|[x, z]| json!({ "x": x, "z": z, "kind": "road" }))
        .collect();
    let paving = lot_paving(t, town, built);
    // The bays as the draft lays them, but any by a driveway as laid now: sim-core `by_a_mouth`, `parking::Drives`.
    let lines = crate::parking::Drives::new(
        drives
            .iter()
            .filter_map(|d| {
                d.meets.map(|m| DriveLine {
                    inner: d.inner,
                    mouth: at_s(m.road, m.s),
                })
            })
            .collect(),
    );
    let kept: Vec<_> = open
        .parking
        .iter()
        .filter(|b| clear_of(std::slice::from_ref(*b), &lines))
        .collect();
    let mut used: Vec<f64> = kept.iter().filter_map(|b| b.park).collect();
    used.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    used.dedup();
    let parking: Vec<Value> = kept
        .iter()
        .map(|b| {
            let mut b = (*b).clone();
            b.park = b
                .park
                .map(|p| used.iter().position(|u| *u == p).unwrap() as f64);
            value(&b)
        })
        .collect();
    let car_parks: Vec<Value> = used
        .iter()
        .map(|&k| {
            value(
                &open
                    .car_parks
                    .as_ref()
                    .expect("bays in a car park have its car parks")[k as usize],
            )
        })
        .collect();
    // (The motorway's ground where it lies on the land, and its ramps': nobody on foot there.)
    let blocked = walker_blocked(&town.roads, town.width as usize, town.depth as usize);
    let mut terrain = json!({ "water": open.water });
    if let Some(b) = blocked {
        terrain["blocked"] = value(&rle(&b));
    }
    let mut file = vec![("terrain".to_string(), terrain)];
    if !parking.is_empty() {
        file.push(("parking".into(), Value::Array(parking)));
    }
    if !car_parks.is_empty() {
        file.push(("carParks".into(), Value::Array(car_parks)));
    }
    file.push(("drives".into(), Value::Array(filed)));
    file.push(("cars".into(), Value::Array(parked)));
    let mut meta = serde_json::Map::new();
    meta.insert("zones".into(), value(&open.zones));
    meta.insert("pads".into(), value(&open.pads));
    meta.insert("areas".into(), value(&areas));
    if let Some(p) = &open.places {
        meta.insert("places".into(), value(p));
    }
    if let Some(c) = &open.centre {
        meta.insert("centre".into(), value(c));
    }
    if !paving.is_empty() {
        meta.insert("paving".into(), value(&paving));
    }
    if let Some(r) = &open.relief {
        meta.insert("relief".into(), value(r));
    }
    if let Some(land) = open
        .land
        .as_ref()
        .filter(|l| l.edited || l.seeded == "follow")
    {
        meta.insert("land".into(), value(&encode_land(land, None)));
    }
    OpenFields {
        areas,
        exits: Some(Value::Array(exits)),
        file,
        meta: Some(meta),
    }
}
