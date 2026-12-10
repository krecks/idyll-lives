use super::fixtures::*;
use super::*;
use crate::household::random_household;
use crate::people::{People, fill_town, homes_of, offered, people_streams, populate};
use serde_json::Value;

fn n(v: &Value) -> f64 {
    v.as_f64().unwrap()
}

/// The hash of a town file: its canonical JSON.
fn file_hash(c: &mut Check, label: &str, file: &str, want: &Value) {
    c.text(label, file_canon(file), want);
}

fn homes_json(content: &Content, t: &Templates, town: &NeighbourhoodDraft) -> Value {
    Value::Array(
        homes_of(content, t, town)
            .iter()
            .map(|h| {
                let mut o = json!({ "slot": h.slot, "bedrooms": h.bedrooms, "price": h.price });
                if let Some(f) = h.flat {
                    o["flat"] = json!(f);
                }
                o
            })
            .collect(),
    )
}

// ---- the generated worlds' people and town files (seededPeople's, moveIn's and homes' worlds) ----

#[test]
fn the_worlds_people_and_town_files_match_the_goldens() {
    let (c, t, p) = (content(), templates(), palettes());
    let mut check = Check::new();
    for w in goldens()["worlds"].as_array().unwrap() {
        let label = w["label"].as_str().unwrap();
        let town = draft(if label.starts_with("hamlet") {
            "hamlet"
        } else {
            "village"
        });
        let streams = people_streams(n(&w["seed"]));
        let first = populate(c, p, t, &town, None, People::Streams(&streams));
        check.text(
            &format!("{label} first"),
            households_text(&first.households, usize::MAX),
            &w["first"],
        );
        let mut o = streams.offer();
        check.same(
            &format!("{label} offer"),
            offered(&first, &mut || o.next(), None),
            &w["offer"],
        );
        let home = vacant_slots(&first)[0].index as usize;
        check.same(&format!("{label} home"), home, &w["home"]);
        let filled = fill_town(c, p, t, &first, home, &streams, &Default::default());
        check.text(
            &format!("{label} filled"),
            households_text(&filled.households, first.households.len()),
            &w["filled"],
        );
        check.canon(
            &format!("{label} shells"),
            &filled.shells.clone().unwrap_or_default(),
            &w["shells"],
        );
        check.canon(
            &format!("{label} homes"),
            &homes_json(c, t, &town),
            &w["homes"],
        );
        let player = random_household(c, p, Some(2), &[], false, &mut {
            let mut r = mulberry32(1.0);
            move || r.next()
        });
        let bonds = |seed: f64| {
            let mut r = mulberry32(seed);
            move || r.next()
        };
        let living = AssembleOptions::default();
        let file = assemble_town(
            c,
            t,
            &filled,
            &player,
            home,
            &living,
            &mut bonds(f64::from(streams.bonds)),
        )
        .unwrap();
        file_hash(&mut check, &format!("{label} file"), &file, &w["file"]);
        let file = assemble_town(
            c,
            t,
            &first,
            &player,
            home,
            &living,
            &mut bonds(f64::from(streams.bonds)),
        )
        .unwrap();
        file_hash(
            &mut check,
            &format!("{label} first file"),
            &file,
            &w["firstFile"],
        );
        if let Some(own) = first.households.iter().find(|h| h.flat.is_none()) {
            let opts = AssembleOptions {
                existing: true,
                ..Default::default()
            };
            let file = assemble_town(
                c,
                t,
                &first,
                &own.household,
                own.slot as usize,
                &opts,
                &mut bonds(3.0),
            )
            .unwrap();
            file_hash(
                &mut check,
                &format!("{label} own file"),
                &file,
                &w["ownFile"],
            );
        }
        if let Some(own) = first.households.iter().find(|h| h.flat.is_some()) {
            let opts = AssembleOptions {
                existing: true,
                flat: own.flat,
                ..Default::default()
            };
            let file = assemble_town(
                c,
                t,
                &first,
                &own.household,
                own.slot as usize,
                &opts,
                &mut bonds(3.0),
            )
            .unwrap();
            file_hash(
                &mut check,
                &format!("{label} flat own file"),
                &file,
                &w["flatOwn"]["file"],
            );
        }
        if !w["flatHome"].is_null() {
            let (slot, flat) = (
                n(&w["flatHome"]["slot"]) as usize,
                n(&w["flatHome"]["flat"]),
            );
            let opts = crate::people::FillOptions {
                avoid: vec![player.name.clone()],
                flat: Some(flat),
                ..Default::default()
            };
            let in_flat = fill_town(c, p, t, &first, slot, &streams, &opts);
            check.text(
                &format!("{label} in flat filled"),
                households_text(&in_flat.households, first.households.len()),
                &w["flatHome"]["filled"],
            );
            let opts = AssembleOptions {
                flat: Some(flat),
                ..Default::default()
            };
            let file =
                assemble_town(c, t, &in_flat, &player, slot, &opts, &mut bonds(3.0)).unwrap();
            file_hash(
                &mut check,
                &format!("{label} in flat file"),
                &file,
                &w["flatHome"]["file"],
            );
        }
        let empty = with_lot(&filled, home, EMPTY_LOT);
        let file = assemble_town(c, t, &empty, &player, home, &living, &mut bonds(4.0)).unwrap();
        file_hash(
            &mut check,
            &format!("{label} empty file"),
            &file,
            &w["emptyFile"],
        );
    }
    check.done();
}

// ---- the lots a town puts down ----

#[test]
fn the_lots_a_town_puts_down_match_the_goldens() {
    let (c, t) = (content(), templates());
    let mut check = Check::new();
    for g in goldens()["lots"].as_array().unwrap() {
        let label = g["label"].as_str().unwrap();
        let town = draft(if label.contains("village") {
            "village"
        } else {
            "hamlet"
        });
        let spec = crate::world::spec_of(
            crate::world::place_of(g["kind"].as_str().unwrap()),
            &crate::world_options::PartialWorldOptions {
                town: Some(client_base::protocol_town::TownSize::Village),
                ..Default::default()
            },
        );
        let mut rng = mulberry32(n(&g["seed"]));
        let rand = &mut || rng.next();
        let wanted = wanted_lots(c, t, &spec, &spec.town, rand, true, &[]);
        check.canon(&format!("{label} wanted"), &wanted, &g["wanted"]);
        let centre = [town.width / 2.0, town.depth / 2.0];
        let ground = Ground::new(
            town.width as usize,
            town.depth as usize,
            &town.roads,
            &town.greens,
        );
        let mut placer = LotPlacer::new(c, t, ground, &town.roads, spec.gaps, true);
        let front = frontage_of(&town.roads, None, centre, rand);
        check.canon(
            &format!("{label} frontage"),
            &front[..front.len().min(400)].to_vec(),
            &g["frontage"],
        );
        check.same(
            &format!("{label} frontage count"),
            front.len(),
            &g["frontageCount"],
        );
        let left = placer.place(&wanted, &front, &town.greens, centre, Some(0.0), true, rand);
        let units = crate::dense::terrace_units(t, 3, 0, rand);
        let row = placer.place_row(&units, &front, Some(0.0));
        let names: Vec<Option<String>> = (0..town.roads.len())
            .map(|i| (i % 2 == 1).then(|| format!("Road {i}")))
            .collect();
        placer.number(&names);
        check.canon(&format!("{label} slots"), &placer.slots, &g["slots"]);
        let placed: Vec<(f64, &Frontage)> =
            placer.placed.iter().map(|(i, f)| (*i as f64, f)).collect();
        check.canon(&format!("{label} placed"), &placed, &g["placed"]);
        check.canon(&format!("{label} left"), &left, &g["left"]);
        check.same(&format!("{label} row"), &row, &g["row"]);
        check.canon(&format!("{label} dropped"), &placer.dropped, &g["dropped"]);
        check.text(
            &format!("{label} ground"),
            mask_text(&placer.ground.mask()),
            &g["ground"],
        );
    }
    check.done();
}

/// A mask as the goldens hash it: its runs (`rle`) joined by commas.
pub(crate) fn mask_text(mask: &[u8]) -> String {
    rle(mask)
        .iter()
        .map(|v| js::number_to_string(*v))
        .collect::<Vec<_>>()
        .join(",")
}

// ---- driveways, on the goldens' drafts ----

/// sim-core `cars::OBLIQUE`: the least cosine of a driveway's line to its road's side.
const OBLIQUE: f64 = 0.5;

fn way_at(pts: &[Pt], s: f64) -> Pt {
    let (mut i, mut at) = (1, 0.0);
    while i < pts.len() - 1 {
        let l = pmath::hypot(pts[i][0] - pts[i - 1][0], pts[i][1] - pts[i - 1][1]);
        if at + l > s {
            break;
        }
        at += l;
        i += 1;
    }
    let (a, b) = (pts[i - 1], pts[i]);
    let h = pmath::hypot(b[0] - a[0], b[1] - a[1]);
    let l = if h == 0.0 { 1.0 } else { h };
    [(b[0] - a[0]) / l, (b[1] - a[1]) / l]
}

fn off(pts: &[Pt], [x, z]: Pt) -> f64 {
    let mut best = f64::INFINITY;
    for i in 1..pts.len() {
        let ([ax, az], [bx, bz]) = (pts[i - 1], pts[i]);
        let (dx, dz) = (bx - ax, bz - az);
        let l2 = dx * dx + dz * dz;
        let f =
            (((x - ax) * dx + (z - az) * dz) / if l2 == 0.0 { 1.0 } else { l2 }).clamp(0.0, 1.0);
        best = best.min(pmath::hypot(x - ax - f * dx, z - az - f * dz));
    }
    best
}

fn points(r: &Value) -> Vec<Pt> {
    serde_json::from_value(r["points"].clone()).unwrap()
}

/// What's wrong with the way out of each car's driveway in a town file (none: an empty list).
fn way_out_problems(file: &Value) -> Vec<String> {
    let roads = file["roads"].as_array().unwrap();
    let rects = file["meta"]["paths"].as_array().unwrap();
    let paved = |q: Pt| {
        rects.iter().any(|r| {
            q[0] >= n(&r["x"]) - 0.05
                && q[0] <= n(&r["x"]) + n(&r["w"]) + 0.05
                && q[1] >= n(&r["z"]) - 0.05
                && q[1] <= n(&r["z"]) + n(&r["d"]) + 0.05
        }) || roads
            .iter()
            .any(|r| r["kind"] != "trail" && off(&points(r), q) <= n(&r["width"]) / 2.0)
    };
    let mut problems = Vec::new();
    for car in file["cars"].as_array().unwrap() {
        let plot = &car["plot"];
        let Some(drive) = file["drives"]
            .as_array()
            .unwrap()
            .iter()
            .find(|d| d["plot"] == *plot)
        else {
            continue;
        };
        if drive["road"].is_null() || drive["s"].is_null() {
            problems.push(format!("plot {plot}: its driveway meets no road"));
            continue;
        }
        let road = &roads[n(&drive["road"]) as usize];
        let way: Pt = if drive["frontX"].as_f64().is_some_and(|v| v != 0.0) {
            [n(&drive["frontX"]), 0.0]
        } else {
            [0.0, n(&drive["front"])]
        };
        let tt = way_at(&points(road), n(&drive["s"]));
        let square = (tt[0] * way[1] - tt[1] * way[0]).abs();
        if square < OBLIQUE {
            problems.push(format!(
                "plot {plot}: its driveway comes alongside road {} ({square:.2} of square)",
                drive["road"]
            ));
        }
        let mut k = 0.0;
        loop {
            let q = [n(&car["x"]) + way[0] * k, n(&car["z"]) + way[1] * k];
            if off(&points(road), q) <= n(&road["width"]) / 2.0 {
                break;
            }
            if k > 40.0 {
                problems.push(format!(
                    "plot {plot}: its driveway's line doesn't get to its road"
                ));
                break;
            }
            if !paved(q) {
                problems.push(format!(
                    "plot {plot}: grass at {:.1},{:.1} on its way to its road",
                    q[0], q[1]
                ));
                break;
            }
            k += 0.25;
        }
    }
    problems
}

/// A sample world's town file: its households and the player from `Math.random` seeded
/// by its seed (past the draws the generator took), the player in the first empty house.
fn sample_file(c: &mut Check, g: &Value) -> Value {
    let (cn, t, p) = (content(), templates(), palettes());
    let (kind, seed) = (g["kind"].as_str().unwrap(), n(&g["seed"]));
    let label = format!("driveways {kind} {seed}");
    let draft = draft(&format!("{kind} {seed}"));
    let mut rng = mulberry32(seed);
    for _ in 0..n(&g["draws"]) as usize {
        rng.next();
    }
    let rand = &mut || rng.next();
    let town = populate(cn, p, t, &draft, None, People::Rand(rand));
    c.text(
        &format!("{label} households"),
        households_text(&town.households, usize::MAX),
        &g["households"],
    );
    let home = vacant_slots(&town)[0].index as usize;
    c.same(&format!("{label} home"), home, &g["home"]);
    let player = random_household(cn, p, Some(2), &[], false, rand);
    let file = assemble_town(
        cn,
        t,
        &town,
        &player,
        home,
        &AssembleOptions::default(),
        rand,
    )
    .unwrap();
    file_hash(c, &format!("{label} file"), &file, &g["file"]);
    serde_json::from_str(&file).unwrap()
}

#[test]
fn every_car_can_turn_out_of_its_driveway_onto_its_road() {
    let mut check = Check::new();
    for g in goldens()["driveways"].as_array().unwrap() {
        let file = sample_file(&mut check, g);
        assert!(!file["cars"].as_array().unwrap().is_empty());
        assert_eq!(
            way_out_problems(&file),
            Vec::<String>::new(),
            "{} {}",
            g["kind"],
            g["seed"]
        );
    }
    check.done();
}

#[test]
fn a_driveway_across_a_trail_is_paved_all_the_way_to_its_road() {
    let mut check = Check::new();
    let g = goldens()["driveways"]
        .as_array()
        .unwrap()
        .iter()
        .find(|g| g["kind"] == "forest" && g["seed"] == 320330)
        .unwrap();
    let file = sample_file(&mut check, g);
    let roads = file["roads"].as_array().unwrap();
    let crossing = file["cars"].as_array().unwrap().iter().any(|car| {
        let Some(drive) = file["drives"]
            .as_array()
            .unwrap()
            .iter()
            .find(|d| d["plot"] == car["plot"])
        else {
            return false;
        };
        if drive["road"].is_null() {
            return false;
        }
        let road = &roads[n(&drive["road"]) as usize];
        let way: Pt = if drive["frontX"].as_f64().is_some_and(|v| v != 0.0) {
            [n(&drive["frontX"]), 0.0]
        } else {
            [0.0, n(&drive["front"])]
        };
        let mut k = 0.0;
        while k < 40.0 {
            let q = [n(&car["x"]) + way[0] * k, n(&car["z"]) + way[1] * k];
            if off(&points(road), q) <= n(&road["width"]) / 2.0 {
                return false;
            }
            if roads
                .iter()
                .any(|r| r["kind"] == "trail" && off(&points(r), q) <= n(&r["width"]) / 2.0)
            {
                return true;
            }
            k += 0.25;
        }
        false
    });
    assert!(
        crossing,
        "no driveway across a trail in forest 320330: find another world that has one"
    );
    assert_eq!(way_out_problems(&file), Vec::<String>::new());
    check.done();
}

#[test]
fn the_driveways_lines_match_the_goldens() {
    let (c, t) = (content(), templates());
    let mut check = Check::new();
    for (k, name) in ["hamlet", "village"].into_iter().enumerate() {
        let town = draft(name);
        let lines: Vec<Value> =
            crate::parking::drive_lines(t, &town.slots, &town.roads, &footprint_in(c))
                .iter()
                .map(|l| json!({ "inner": l.inner, "mouth": l.mouth }))
                .collect();
        assert!(!lines.is_empty());
        check.canon(
            &format!("drive lines {k}"),
            &lines,
            &goldens()["driveLines"][k],
        );
    }
    check.done();
}

// ---- small rules ----

#[test]
fn a_lot_faces_its_road_and_fronts_it() {
    assert_eq!(facing_from([0.0, 1.0]), Facing::North);
    assert_eq!(facing_from([0.0, -1.0]), Facing::South);
    assert_eq!(facing_from([1.0, 0.5]), Facing::West);
    assert_eq!(facing_from([-1.0, 0.5]), Facing::East);
    let r = fronting(Facing::South, 50.0, 20.0, 10.0, 12.0);
    assert_eq!((r.x, r.z, r.w, r.d), (15.0, 38.0, 10.0, 12.0));
    assert_eq!(
        generated_id(LotSize::Small, -1.0, Some(GardenSize::Tight)),
        "gen:small:4294967295:tight"
    );
    assert_eq!(generated_id(LotSize::Medium, 7.0, None), "gen:medium:7");
}

#[test]
fn homes_on_a_lot_are_read_from_its_ids() {
    let t = templates();
    let town = draft("hamlet");
    for s in &town.slots {
        let made = match s.kind {
            SlotKind::House => f64::from(s.lot != Some(LotSize::Farm)),
            _ if flats_id_of(s).is_empty() => 0.0,
            _ => flats_template(t, flats_id_of(s), &[]).map_or(0.0, |b| b.units.len() as f64),
        };
        assert_eq!(homes_on(s, false), made, "{}", s.name);
    }
    assert!(town.slots.iter().any(|s| s.kind == SlotKind::Flats));
}

#[test]
fn a_polyline_segment_runs_the_way_its_points_do() {
    let pts = [[0.0, 0.0], [10.0, 0.0], [10.0, 10.0]];
    assert_eq!(drives::segment_way(&pts, 2.0), [1.0, 0.0]);
    assert_eq!(drives::segment_way(&pts, 12.0), [0.0, 1.0]);
}
