//! roofShapes.test.ts: a roof over a plan with inner corners (`add_roof_area`) is held to the pitch times the way in
//! from the nearest eave, square to the walls; caps along ridges and hips, flashings down valleys.

use super::*;
use client_base::content_types_b::{RoofColorDef, RoofShape as Shape, RoofStyleDef};
use std::collections::HashMap;

const W: f64 = 16.0;
const DEPTH: f64 = 16.0;
const AT: f64 = 3.0;
const OVER: f64 = 0.4;
const CH: f64 = 0.004;
const THICK: f64 = 0.14;
const FLAT: (f64, f64) = (0.03, 0.12);

const PLANS: [(&str, &[&str]); 7] = [
    (
        "L",
        &["######", "######", "######", "###...", "###...", "###..."],
    ),
    (
        "U",
        &["###..###", "###..###", "###..###", "########", "########"],
    ),
    (
        "T",
        &["#######", "#######", "..###..", "..###..", "..###.."],
    ),
    (
        "plus",
        &["..##..", "..##..", "######", "######", "..##..", "..##.."],
    ),
    (
        "steps",
        &["####....", "####....", "######..", "######..", "########"],
    ),
    (
        "courtyard",
        &[
            "#######", "#######", "##...##", "##...##", "#######", "#######",
        ],
    ),
    ("well", &["###", "#.#", "###"]),
];

fn rows(name: &str) -> &'static [&'static str] {
    PLANS.iter().find(|p| p.0 == name).expect("a plan").1
}

fn roofs() -> Vec<RoofStyleDef> {
    vec![
        RoofStyleDef {
            id: "steep".into(),
            label: "Steep".into(),
            shape: Shape::Gable,
            pitch: Some(46.0),
        },
        RoofStyleDef {
            id: "low".into(),
            label: "Low".into(),
            shape: Shape::Hip,
            pitch: Some(20.0),
        },
        RoofStyleDef {
            id: "flat".into(),
            label: "Flat".into(),
            shape: Shape::Flat,
            pitch: None,
        },
    ]
}

fn plan_of(name: &str) -> impl Fn(f64, f64) -> bool {
    let rows = rows(name);
    move |x, z| {
        let (r, c) = (z - AT, x - AT);
        r >= 0.0
            && c >= 0.0
            && rows
                .get(r as usize)
                .and_then(|l| l.as_bytes().get(c as usize))
                == Some(&b'#')
    }
}

type V = [f64; 3];

/// The plan as a one-storey house; `style`: the roof the player chose, else the lot's own look.
fn roof_of(plan: &dyn Fn(f64, f64) -> bool, style: Option<usize>) -> Geo {
    let mut walls = Vec::new();
    let mut rooms = vec![0u16; (W * DEPTH) as usize];
    for z in 0..DEPTH as i64 {
        for x in 0..W as i64 {
            let (x, z) = (x as f64, z as f64);
            if plan(x, z) {
                rooms[(z * W + x) as usize] = 1;
            }
            if plan(x, z) != plan(x, z - 1.0) {
                walls.push(wall(Axis::H, x, z));
            }
            if plan(x, z) != plan(x - 1.0, z) {
                walls.push(wall(Axis::V, x, z));
            }
        }
    }
    let mut plot = json!({ "id": 0, "name": "Home", "x": 0, "z": 0, "w": W, "d": DEPTH, "public": false, "entry": null, "house": [AT, AT, W - AT, DEPTH - AT] });
    if let Some(s) = style {
        plot["roof"] = json!([s, 0]);
    }
    let w = world(
        json!({ "width": W, "depth": DEPTH, "walls": walls, "diagonals": [], "rooms": rooms, "plots": [plot] }),
    );
    let mut planner = HousePlanner::new();
    planner.set_looks(HouseLooks {
        roofs: Some(roofs()),
        roof_colors: Some(vec![RoofColorDef {
            id: "slate".into(),
            label: "Slate".into(),
            color: "#5C626A".into(),
        }]),
        ..Default::default()
    });
    let mut built = planner
        .build(&w, Some(&view(0.0, 0.0, W, DEPTH)), &StoreyBuild::default())
        .expect("a house");
    assert_eq!(built.part("gables").map_or(0, |p| p.geo.idx().len()), 0);
    let i = built
        .parts
        .iter()
        .position(|p| p.name == "roof")
        .expect("a roof");
    built.parts.swap_remove(i).geo
}

/// The roof's faces looking up: its slopes (the colour most of the roof's area has), or (`caps`) the rest.
fn faces(roof: &Geo, caps: bool) -> Vec<[V; 3]> {
    let (nor, idx, col) = (roof.nor(), roof.idx(), roof.col());
    let tone =
        |v: usize| (col[v * 4] as u32) << 16 | (col[v * 4 + 1] as u32) << 8 | col[v * 4 + 2] as u32;
    let mut areas: Vec<(u32, f64)> = Vec::new();
    let mut up: Vec<([V; 3], u32)> = Vec::new();
    for t in idx.chunks(3) {
        if nor[t[0] as usize * 3 + 1] <= 0.5 {
            continue;
        }
        let (p, q, r) = (at(roof, t[0]), at(roof, t[1]), at(roof, t[2]));
        let k = tone(t[0] as usize);
        up.push(([p, q, r], k));
        let a = ((q[0] - p[0]) * (r[2] - p[2]) - (r[0] - p[0]) * (q[2] - p[2])).abs() / 2.0;
        match areas.iter_mut().find(|e| e.0 == k) {
            Some(e) => e.1 += a,
            None => areas.push((k, a)),
        }
    }
    let mut sorted = areas.clone();
    sorted.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap());
    let own = sorted.first().map(|e| e.0);
    up.into_iter()
        .filter(|f| (Some(f.1) == own) != caps)
        .map(|f| f.0)
        .collect()
}

fn tops(tris: &[[V; 3]], x: f64, z: f64) -> Vec<f64> {
    tris.iter()
        .filter_map(|[p, q, r]| height_over(*p, *q, *r, x, z))
        .collect()
}

/// How far (x, z) is from the nearest tile `of` says yes to, square to the walls.
fn square(of: &dyn Fn(f64, f64) -> bool, x: f64, z: f64) -> f64 {
    let mut least = f64::INFINITY;
    for tz in -1..=DEPTH as i64 {
        for tx in -1..=W as i64 {
            let (tx, tz) = (tx as f64, tz as f64);
            if of(tx, tz) {
                least = least.min(
                    (tx - x)
                        .max(x - tx - 1.0)
                        .max(tz - z)
                        .max(z - tz - 1.0)
                        .max(0.0),
                );
            }
        }
    }
    least
}

/// How far in from the eave line (x, z) is: the eaves stand `out` from the plan's edge. Under nought: past them.
fn in_from(plan: &dyn Fn(f64, f64) -> bool, out: f64, x: f64, z: f64) -> f64 {
    if plan(x.floor(), z.floor()) {
        out + square(&|tx, tz| !plan(tx, tz), x, z)
    } else {
        out - square(plan, x, z)
    }
}

const SPOTS: [[f64; 2]; 6] = [
    [0.13, 0.31],
    [0.71, 0.58],
    [0.37, 0.86],
    [0.92, 0.17],
    [0.44, 0.07],
    [0.08, 0.66],
];

/// Each plan under the lot's own pitch, and one plan under each roof a player can choose.
fn cases() -> Vec<(&'static str, Option<usize>, f64, f64)> {
    let mut out: Vec<_> = PLANS
        .iter()
        .map(|p| (p.0, None, tan_deg(34.0), OVER))
        .collect();
    out.push(("U", Some(0), tan_deg(46.0), OVER));
    out.push(("courtyard", Some(1), tan_deg(20.0), OVER));
    out.push(("L", Some(2), FLAT.0, FLAT.1));
    out
}

fn key(p: V) -> String {
    p.iter()
        .map(|c| format!("{}", client_base::js::round(c * 1e4) + 0.0))
        .collect::<Vec<_>>()
        .join(",")
}

#[test]
fn every_case_holds_the_roof_rules() {
    let mut wrong: Vec<String> = Vec::new();
    for (name, style, pitch, overhang) in cases() {
        let about = format!(
            "{name}{}",
            style.map_or(String::new(), |s| format!(
                " under a {} roof",
                roofs()[s].id
            ))
        );
        let plan = plan_of(name);
        let out = WALL_HALF + overhang;
        let eave = WALL_HEIGHT - overhang * pitch + THICK;
        let roof = roof_of(&plan, style);
        let eased = |t: &[V; 3]| {
            t.iter()
                .all(|p| in_from(&plan, out, p[0], p[2]) < CH + 1e-6)
        };
        let slopes: Vec<[V; 3]> = faces(&roof, false)
            .into_iter()
            .filter(|t| !eased(t))
            .collect();

        // No part of the roof is under its eaves (but the eased edge, `CHAMFER` under it).
        let low = points(&roof)
            .iter()
            .map(|p| p[1])
            .fold(f64::INFINITY, f64::min);
        if !(low > eave - CH - 1e-4) {
            wrong.push(format!("{about}: low at {low}"));
        }

        // One surface over the plan and its overhang, as high as the pitch times the way in from the nearest eave.
        let tris = faces(&roof, false);
        let (mut over, mut past) = (0, 0);
        let lines = rows(name);
        for tz in (AT as i64 - 1)..=(AT as i64 + lines.len() as i64) {
            for tx in (AT as i64 - 1)..=(AT as i64 + lines[0].len() as i64) {
                for [dx, dz] in SPOTS {
                    let (x, z) = (tx as f64 + dx, tz as f64 + dz);
                    let run = in_from(&plan, out, x, z);
                    if run.abs() < 0.01 {
                        continue;
                    }
                    let h = tops(&tris, x, z);
                    if run < 0.0 {
                        past += 1;
                        if !h.is_empty() {
                            wrong.push(format!("{about}: {x}, {z}: a face past the eaves"));
                        }
                        continue;
                    }
                    over += 1;
                    if h.len() != 1 {
                        wrong.push(format!("{about}: {x}, {z}: {} faces", h.len()));
                    } else if (h[0] - (eave + pitch * run)).abs() > 1e-4 {
                        wrong.push(format!(
                            "{about}: {x}, {z}: at {}, not {}",
                            h[0],
                            eave + pitch * run
                        ));
                    }
                }
            }
        }
        let hashes = lines.join("").split('#').count() as i64;
        if !(over > 6 * hashes - 6) || past == 0 {
            wrong.push(format!("{about}: {over} over, {past} past"));
        }

        // Every slope has the pitch.
        for [p, q, r] in &slopes {
            let (u, v) = (
                [q[0] - p[0], q[1] - p[1], q[2] - p[2]],
                [r[0] - p[0], r[1] - p[1], r[2] - p[2]],
            );
            let n = [
                u[1] * v[2] - u[2] * v[1],
                u[2] * v[0] - u[0] * v[2],
                u[0] * v[1] - u[1] * v[0],
            ];
            let rise = (n[0] * n[0] + n[2] * n[2]).sqrt() / n[1].abs();
            if (rise - pitch).abs() > 1e-3 {
                wrong.push(format!("{about}: slope {rise} at {p:?}"));
            }
        }

        // Closed along its hips, valleys and ridges (every edge of a face is another's too, but along the eave line).
        let mut edges: Vec<(String, usize, V, V)> = Vec::new();
        let mut index: HashMap<String, usize> = HashMap::new();
        for tri in &slopes {
            for k in 0..3 {
                let (a, b) = (tri[k], tri[(k + 1) % 3]);
                let mut ids = [key(a), key(b)];
                ids.sort();
                let id = ids.join(" ");
                match index.get(&id) {
                    Some(&i) => edges[i].1 += 1,
                    None => {
                        index.insert(id.clone(), edges.len());
                        edges.push((id, 1, a, b));
                    }
                }
            }
        }
        let mut rim = 0;
        for (_, count, a, b) in &edges {
            if *count == 2 {
                continue;
            }
            let on_eaves = *count == 1
                && [a, b].iter().all(|p| {
                    (p[1] - eave - pitch * CH).abs() < 1e-4
                        && (in_from(&plan, out, p[0], p[2]) - CH).abs() < 1e-4
                });
            if on_eaves {
                rim += 1;
            } else {
                wrong.push(format!("{about}: {count} faces on {a:?} to {b:?}"));
            }
        }
        if rim == 0 {
            wrong.push(format!("{about}: no rim"));
        }
    }
    assert_eq!(wrong, Vec::<String>::new());
}

/// Where two of the roof's slopes meet: the middle of each shared side with normals apart, a valley or not, the way along it.
fn turns(slopes: &[[V; 3]]) -> Vec<(V, bool, V)> {
    let normal_of = |[p, q, r]: [V; 3]| -> V {
        let (u, v) = (
            [q[0] - p[0], q[1] - p[1], q[2] - p[2]],
            [r[0] - p[0], r[1] - p[1], r[2] - p[2]],
        );
        let n = [
            u[1] * v[2] - u[2] * v[1],
            u[2] * v[0] - u[0] * v[2],
            u[0] * v[1] - u[1] * v[0],
        ];
        let s = if n[1] == 0.0 { 1.0 } else { n[1].signum() };
        let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt() * s;
        [n[0] / l, n[1] / l, n[2] / l]
    };
    type Side = (V, V, Vec<(V, V)>);
    let mut sides: Vec<Side> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    for tri in slopes {
        for k in 0..3 {
            let (a, b) = (tri[k], tri[(k + 1) % 3]);
            let mut ids = [key(a), key(b)];
            ids.sort();
            let id = ids.join(" ");
            let i = *index.entry(id).or_insert_with(|| {
                sides.push((a, b, Vec::new()));
                sides.len() - 1
            });
            sides[i].2.push((normal_of(*tri), tri[(k + 2) % 3]));
        }
    }
    let mut out = Vec::new();
    for (a, b, of) in &sides {
        if of.len() != 2
            || of[0].0[0] * of[1].0[0] + of[0].0[1] * of[1].0[1] + of[0].0[2] * of[1].0[2] > 0.999
        {
            continue;
        }
        let n = of[0].0;
        let t = of[1].1;
        let over = n[0] * (t[0] - a[0]) + n[1] * (t[1] - a[1]) + n[2] * (t[2] - a[2]);
        let l = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2) + (b[2] - a[2]).powi(2)).sqrt();
        out.push((
            [
                (a[0] + b[0]) / 2.0,
                (a[1] + b[1]) / 2.0,
                (a[2] + b[2]) / 2.0,
            ],
            over > 1e-6,
            [(b[0] - a[0]) / l, (b[1] - a[1]) / l, (b[2] - a[2]) / l],
        ));
    }
    out
}

#[test]
fn cap_shingles_lie_along_every_ridge_and_hip_and_a_flashing_down_every_valley() {
    let mut bare: Vec<String> = Vec::new();
    for (name, _) in PLANS {
        let plan = plan_of(name);
        let out = WALL_HALF + OVER;
        let roof = roof_of(&plan, None);
        let slopes: Vec<[V; 3]> = faces(&roof, false)
            .into_iter()
            .filter(|t| {
                !t.iter()
                    .all(|p| in_from(&plan, out, p[0], p[2]) < CH + 1e-6)
            })
            .collect();
        let caps = faces(&roof, true);
        assert!(!caps.is_empty(), "{name}");
        let (mut ridges, mut valleys) = (0, 0);
        for (at, valley, along) in turns(&slopes) {
            if valley {
                valleys += 1;
            } else {
                ridges += 1;
            }
            let (sx, sz) = (-along[2], along[0]);
            let sl = (sx * sx + sz * sz).sqrt();
            for side in [-1.0, 1.0] {
                let (x, z) = (
                    at[0] + (side * 0.05 * sx) / sl,
                    at[2] + (side * 0.05 * sz) / sl,
                );
                let under = tops(&slopes, x, z)[0];
                let over = tops(&caps, x, z);
                if !over.iter().any(|h| *h > under + 0.001 && *h < under + 0.05) {
                    bare.push(format!(
                        "{name}: {} at {at:?}: {over:?} over {under}",
                        if valley { "valley" } else { "ridge or hip" }
                    ));
                }
            }
        }
        assert!(
            ridges > 0 && valleys > 0,
            "{name}: {ridges} ridges, {valleys} valleys"
        );
        for tri in &caps {
            for p in tri {
                if let Some(&under) = tops(&slopes, p[0], p[2]).first()
                    && (p[1] < under + 0.001 || p[1] > under + 0.06)
                {
                    bare.push(format!("{name}: {p:?}: {} over the slope", p[1] - under));
                }
            }
        }
    }
    assert_eq!(bare, Vec::<String>::new());
}

#[test]
fn a_valleys_flashing_is_darker_and_neither_is_on_a_flat_roof() {
    let roof = roof_of(&plan_of("L"), None);
    let (col, idx, nor) = (roof.col(), roof.idx(), roof.nor());
    let mut tones = std::collections::HashSet::new();
    for t in idx.chunks(3) {
        let v = t[0] as usize;
        if nor[v * 3 + 1] > 0.5 {
            tones.insert(col[v * 4] as u32 + col[v * 4 + 1] as u32 + col[v * 4 + 2] as u32);
        }
    }
    assert_eq!(tones.len(), 3);
    assert_eq!(faces(&roof_of(&plan_of("L"), Some(2)), true).len(), 0);
}

#[test]
fn at_an_inner_corner_a_valley_at_an_outer_one_a_hip() {
    let pitch = tan_deg(34.0);
    let tris = faces(&roof_of(&plan_of("L"), None), false);
    let at = |x: f64, z: f64| {
        let h = tops(&tris, x, z);
        assert!(!h.is_empty());
        let (lo, hi) = (
            h.iter().copied().fold(f64::INFINITY, f64::min),
            h.iter().copied().fold(f64::NEG_INFINITY, f64::max),
        );
        assert!(hi - lo < 1e-4);
        h[0]
    };
    let (cx, cz) = (AT + 3.0, AT + 3.0);
    let wall_top = WALL_HEIGHT + WALL_HALF * pitch + THICK;
    assert!(close(at(cx, cz), wall_top, 4));
    for t in [0.4, 0.8, 1.1] {
        assert!(close(at(cx - t, cz - t), wall_top + t * pitch, 4));
        assert!(close(
            at(cx - t - 0.3, cz - t + 0.3),
            wall_top + (t + 0.3) * pitch,
            4
        ));
        assert!(close(
            at(cx - t + 0.3, cz - t - 0.3),
            wall_top + (t + 0.3) * pitch,
            4
        ));
    }
    for t in [0.5, 1.0, 1.4] {
        assert!(close(at(AT + t, AT + t), wall_top + t * pitch, 4));
        assert!(close(
            at(AT + t + 0.3, AT + t - 0.3),
            wall_top + (t - 0.3) * pitch,
            4
        ));
        assert!(close(
            at(AT + t - 0.3, AT + t + 0.3),
            wall_top + (t - 0.3) * pitch,
            4
        ));
    }
}

#[test]
fn a_wings_roof_is_its_own() {
    let pitch = tan_deg(34.0);
    let tris = faces(&roof_of(&plan_of("L"), None), false);
    let ridge = WALL_HEIGHT - OVER * pitch + THICK + (1.5 + WALL_HALF + OVER) * pitch;
    for z in [AT + 3.6, AT + 4.2] {
        let h = tops(&tris, AT + 1.5, z);
        assert!(close(
            h.iter().copied().fold(f64::INFINITY, f64::min),
            ridge,
            4
        ));
        assert!(close(
            h.iter().copied().fold(f64::NEG_INFINITY, f64::max),
            ridge,
            4
        ));
    }
}

#[test]
fn a_courtyards_eaves_drain_into_it() {
    let pitch = tan_deg(34.0);
    let tris = faces(&roof_of(&plan_of("courtyard"), None), false);
    let eave = WALL_HEIGHT - OVER * pitch + THICK;
    let z = AT + 3.3;
    let across: Vec<f64> = [-0.3, 0.4, 1.0, 1.6, 2.3]
        .iter()
        .map(|dx| tops(&tris, AT + dx, z)[0])
        .collect();
    assert!(across[1] > across[0] + 0.3);
    assert!(across[2] > across[1] + 0.3);
    assert!(across[3] < across[2] - 0.3);
    assert!(across[4] < across[3] - 0.3);
    assert!(across[4] > eave);
    assert_eq!(tops(&tris, AT + 3.5, AT + 3.0), Vec::<f64>::new());
}
