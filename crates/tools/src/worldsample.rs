//! `cargo world-sample`: sample worlds of every place, made with the shipped content the way a new game makes them:
//! its land (step 1's `land` job), its town laid on that and its land settled under
//! it (step 2's), its neighbours, a player household moving into an empty house. Writes their town files for the
//! simulation to check (`cargo test -p sim-core --test sim generated_worlds:: -- --ignored`, reading WORLDS), and
//! checks each world's layout (`town_problems`), the neighbours' savings against their homes' prices, the file's
//! size and the time a big world takes, and the land's slopes on the surface the renderer works out. Problems are
//! listed (and the exit code is 1).
//!
//! The same arguments make the same files, byte for byte (the player's household is drawn from `mulberry32(seed)`). `--seed-base n` (or `WORLDS_SEED_BASE`) draws other worlds.
//!
//! `cargo world-sample worlds.json [worlds per kind] [--kinds farm,forest] [--options town=city,...] [--no-extremes]
//! [--seed-base n] [--no-timing] [--tier full|half|near]`

use std::collections::BTreeMap;
use std::time::Instant;

use client_base::noise::mulberry32;
use client_base::protocol_town::{
    CarPark, ParkingBay, RoadKind, RoadPlan, TownArea, TownPlace, WorldZone,
};
use client_base::protocol_town::{PlotInfo, WorldMeta};
use client_base::protocol_world::JunctionInfo;
use client_worldgen::centre::DENSEST;
use client_worldgen::flats::flats_template;
use client_worldgen::housegen_types::Furnishing;
use client_worldgen::household::{random_household, residents_of};
use client_worldgen::land::decode_land;
use client_worldgen::land_follow::{FollowWorld, Slopes, measure_land, settle_land};
use client_worldgen::macro_::{LayOptions, land_draft, lay_on};
use client_worldgen::open_draft::CentreOutline;
use client_worldgen::people::{
    FillOptions, FillTier, People, fill_plan, fill_town, people_streams, populate,
};
use client_worldgen::price::{flat_price, home_price};
use client_worldgen::roads_basics::inside;
use client_worldgen::shipped::{content, palettes, templates};
use client_worldgen::town::{
    AssembleOptions, assemble_town, flats_id_of, house_template, vacant_slots,
};
use client_worldgen::town_check::{
    Box4, CheckedArea, CheckedMeta, CheckedPlot, CheckedTown, centre_built, fill_of, town_problems,
};
use client_worldgen::town_preview::preview_world;
use client_worldgen::town_types::SlotKind;
use client_worldgen::wealth::{Member, savings_of};
use client_worldgen::world::{WORLD_KINDS, WorldKind, expectations};
use client_worldgen::world_options::{PartialWorldOptions, parse_options};
use serde_json::Value;

pub const USAGE: &str = "usage: cargo world-sample [worlds.json] [worlds per kind] [--kinds a,b] [--options town=city,...] [--no-extremes] [--seed-base n] [--no-timing] [--tier full|half|near]";

/// Budgets (a second's worth: worlds a second): a place's land with no town on it, a big world's layout, assembling
/// its file (a problem at half).
const LAND_JOB_BUDGET: f64 = 2.5;
const LAYOUT_BUDGET: f64 = 1.0 / 3.0;
const ASSEMBLE_BUDGET: f64 = 0.4;
const MAX_FILE: usize = 6_000_000;
/// A place's land seeded and its town graded into it (worlds a second).
const LAND_BUDGET: f64 = 1.0 / 1.3;
const SEED_STEP: f64 = 7919.0;
const SETTLED_AGE: f64 = 35.0;
/// Grade F, Senior.
const SENIOR: f64 = 5.0;
const OPTION_KEYS: [&str; 5] = ["town", "villages", "hills", "woods", "size"];

/// The options at their furthest, one world of each.
const EXTREMES: [(&str, &str); 11] = [
    ("country", "town=city,villages=many"),
    ("country", "town=hamlet,villages=none,hills=flat,woods=open"),
    ("forest", "town=hamlet,villages=none,woods=wooded"),
    ("mountain", "town=city,villages=many,woods=wooded"),
    ("island", "town=city,villages=many"),
    ("river", "town=village,villages=none"),
    ("river", "town=city,villages=many"),
    ("heath", "town=hamlet,villages=few,hills=hilly,woods=open"),
    ("seaside", "town=town,villages=many,hills=mountains"),
    ("farm", "town=city,villages=few,hills=flat,woods=open"),
    (
        "lakeside",
        "town=hamlet,villages=many,hills=hilly,woods=wooded",
    ),
];

/// The buildings each place's first world had before every building was a lot (seed base 0), for the density table.
fn baseline(kind: &str) -> f64 {
    match kind {
        "country" => 435.0,
        "farm" => 208.0,
        "seaside" => 252.0,
        "lakeside" => 286.0,
        "river" => 359.0,
        "mountain" => 109.0,
        "forest" => 170.0,
        "heath" => 128.0,
        "island" => 242.0,
        _ => f64::NAN,
    }
}

/// What `measure_land` reads of a town file (the whole file is no `WorldStructure`: its extras are the simulation's).
#[derive(serde::Deserialize)]
struct FileWorld {
    width: f64,
    depth: f64,
    plots: Vec<PlotInfo>,
    meta: Option<WorldMeta>,
    #[serde(default)]
    junctions: Vec<JunctionInfo>,
}

impl FollowWorld for FileWorld {
    fn width(&self) -> f64 {
        self.width
    }
    fn depth(&self) -> f64 {
        self.depth
    }
    fn plots(&self) -> &[PlotInfo] {
        &self.plots
    }
    fn meta(&self) -> Option<&WorldMeta> {
        self.meta.as_ref()
    }
    fn junctions(&self) -> &[JunctionInfo] {
        &self.junctions
    }
}

struct Run {
    kind: WorldKind,
    seed: f64,
    /// The option pairs as given (their order is the tag's).
    pairs: Option<String>,
}

#[derive(Default)]
struct Owners {
    homes: f64,
    age: f64,
    level: f64,
    settled: f64,
    price: f64,
    savings: f64,
}

struct LandRow {
    tag: String,
    slopes: Slopes,
    ms: f64,
    kb: f64,
    given: [f64; 3],
}

/// A time in ms as the rate it allows (a second over it).
pub fn per_s(ms: f64) -> f64 {
    1000.0 / ms.max(1e-9)
}

pub fn ms_since(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

/// `toFixed`: JavaScript rounds the exact value of the number and takes the larger on an exact tie (Rust's format
/// takes the even one).
pub fn fixed(v: f64, digits: usize) -> String {
    let exact = format!("{:.60}", v.abs());
    let (whole, frac) = exact.split_once('.').unwrap_or((&exact, ""));
    let tie = frac.len() > digits
        && frac.as_bytes()[digits] == b'5'
        && frac[digits + 1..].bytes().all(|b| b == b'0');
    if !tie {
        return format!("{v:.digits$}");
    }
    // An exact tie: round the magnitude up by hand.
    let mut kept: Vec<u8> = whole.bytes().chain(frac.bytes().take(digits)).collect();
    let mut i = kept.len();
    loop {
        if i == 0 {
            kept.insert(0, b'1');
            break;
        }
        i -= 1;
        if kept[i] == b'9' {
            kept[i] = b'0';
        } else {
            kept[i] += 1;
            break;
        }
    }
    let cut = kept.len() - digits;
    let text = String::from_utf8_lossy(&kept[..cut]).to_string()
        + if digits > 0 { "." } else { "" }
        + &String::from_utf8_lossy(&kept[cut..]);
    if v < 0.0 { format!("-{text}") } else { text }
}

fn pad_start(s: &str, n: usize) -> String {
    format!("{s:>n$}")
}

fn pad_end(s: &str, n: usize) -> String {
    format!("{s:<n$}")
}

/// A town file as the checks read it (`CheckedTown`, which `town_problems` takes).
fn checked_of_file(f: &Value) -> CheckedTown<'static> {
    let of = |v: &Value| -> Option<Vec<f64>> {
        v.as_array()
            .map(|a| a.iter().filter_map(Value::as_f64).collect())
    };
    let de = |v: &Value| v.clone();
    let rect = |r: &Value| Box4 {
        x: r["x"].as_f64().unwrap_or(0.0),
        z: r["z"].as_f64().unwrap_or(0.0),
        w: r["w"].as_f64().unwrap_or(0.0),
        d: r["d"].as_f64().unwrap_or(0.0),
    };
    CheckedTown {
        width: f["width"].as_f64().unwrap_or(0.0),
        depth: f["depth"].as_f64().unwrap_or(0.0),
        plots: f["plots"].as_array().map_or(vec![], |a| {
            a.iter()
                .map(|p| CheckedPlot {
                    x: p["x"].as_f64().unwrap_or(0.0),
                    z: p["z"].as_f64().unwrap_or(0.0),
                    w: p["w"].as_f64().unwrap_or(0.0),
                    d: p["d"].as_f64().unwrap_or(0.0),
                    public: p["public"].as_bool().unwrap_or(false),
                    area: p["area"].as_f64(),
                    kind: p["kind"].as_str().map(String::from),
                })
                .collect()
        }),
        walls: f["walls"].as_array().map_or(vec![], |a| {
            a.iter()
                .map(|w| [0, 1, 2, 3].map(|i| w[i].as_f64().unwrap_or(0.0)))
                .collect()
        }),
        exits: f["exits"].as_array().map_or(vec![], |a| {
            a.iter()
                .map(|e| {
                    if e.is_array() {
                        [e[0].as_f64().unwrap_or(0.0), e[1].as_f64().unwrap_or(0.0)]
                    } else {
                        [
                            e["x"].as_f64().unwrap_or(0.0),
                            e["z"].as_f64().unwrap_or(0.0),
                        ]
                    }
                })
                .collect()
        }),
        sims: f["sims"].as_array().map_or(vec![], |a| {
            a.iter()
                .map(|s| s["household"].as_f64().unwrap_or(0.0))
                .collect()
        }),
        households: f["households"].as_array().map_or(vec![], |a| {
            a.iter()
                .map(|h| h["player"].as_bool().unwrap_or(false))
                .collect()
        }),
        roads: serde_json::from_value::<Option<Vec<RoadPlan>>>(de(&f["roads"])).unwrap_or(None),
        areas: serde_json::from_value::<Option<Vec<TownArea>>>(de(&f["areas"]))
            .unwrap_or(None)
            .map(|a| {
                a.into_iter()
                    .map(|a| CheckedArea {
                        name: a.name,
                        x: a.x,
                        z: a.z,
                        w: a.w,
                        d: a.d,
                    })
                    .collect()
            }),
        water: of(&f["terrain"]["water"]),
        land_wet: None,
        meta: CheckedMeta {
            roads: serde_json::from_value(de(&f["meta"]["roads"])).unwrap_or(None),
            paths: f["meta"]["paths"]
                .as_array()
                .map(|a| a.iter().map(&rect).collect()),
            facing: of(&f["meta"]["facing"]),
            zones: serde_json::from_value::<Option<Vec<WorldZone>>>(de(&f["meta"]["zones"]))
                .unwrap_or(None)
                .map(|z| z.into_iter().map(|z| (z.kind, z.poly)).collect()),
            greens: serde_json::from_value(de(&f["meta"]["greens"])).unwrap_or(None),
            places: serde_json::from_value::<Option<Vec<TownPlace>>>(de(&f["meta"]["places"]))
                .unwrap_or(None),
            centre: serde_json::from_value::<Option<Vec<CentreOutline>>>(de(&f["meta"]["centre"]))
                .unwrap_or(None),
            lot_looks: f["meta"]["lotLooks"]
                .as_object()
                .map(|m| m.keys().filter_map(|k| k.parse().ok()).collect()),
        },
        parking: serde_json::from_value::<Option<Vec<ParkingBay>>>(de(&f["parking"]))
            .unwrap_or(None),
        car_parks: serde_json::from_value::<Option<Vec<CarPark>>>(de(&f["carParks"]))
            .unwrap_or(None),
    }
}

/// Takes `--name value` out of the arguments.
fn flag(args: &mut Vec<String>, name: &str) -> Option<String> {
    let i = args.iter().position(|a| a == name)?;
    let value = args.get(i + 1).cloned();
    args.drain(i..(i + 2).min(args.len()));
    value
}

fn switch(args: &mut Vec<String>, name: &str) -> bool {
    let found = args.iter().position(|a| a == name);
    if let Some(i) = found {
        args.remove(i);
    }
    found.is_some()
}

/// The options named in `text` (`town=city,villages=many`), refusing a pair that is not one.
fn options_of(text: &str) -> Result<PartialWorldOptions, String> {
    let mut bad = vec![];
    let o = parse_options(Some(text), Some(&mut |p: &str| bad.push(p.to_string())));
    for pair in text.split(',').filter(|p| !p.is_empty()) {
        if !OPTION_KEYS.contains(&pair.split('=').next().unwrap_or(""))
            && !bad.iter().any(|b| b == pair)
        {
            bad.push(pair.to_string());
        }
    }
    match bad.first() {
        Some(p) => Err(format!("no option {p}")),
        None => Ok(o),
    }
}

fn kind_of(name: &str) -> Result<WorldKind, String> {
    WORLD_KINDS
        .iter()
        .find(|k| k.as_str() == name)
        .copied()
        .ok_or(format!("no kind {name}"))
}

fn number(v: &Value) -> f64 {
    v.as_f64().unwrap_or(0.0)
}

/// Whether lot `plot` of a town file stands in one of its centres (the middle of its rectangle).
fn in_a_centre(file: &Value, plot: usize) -> bool {
    let Some(p) = file["plots"].get(plot) else {
        return false;
    };
    let (x, z) = (
        number(&p["x"]) + number(&p["w"]) / 2.0,
        number(&p["z"]) + number(&p["d"]) / 2.0,
    );
    serde_json::from_value::<Option<Vec<CentreOutline>>>(file["meta"]["centre"].clone())
        .ok()
        .flatten()
        .is_some_and(|c| c.iter().any(|c| inside(&c.poly, x, z)))
}

pub fn main_with(args: &[String]) -> i32 {
    match run(args.to_vec()) {
        Ok(code) => code,
        Err(why) => {
            eprintln!("{why}\n{USAGE}");
            2
        }
    }
}

fn run(mut args: Vec<String>) -> Result<i32, String> {
    let seed_base: f64 = flag(&mut args, "--seed-base")
        .or_else(|| std::env::var("WORLDS_SEED_BASE").ok())
        .map_or(Ok(0.0), |v| {
            v.parse().map_err(|_| format!("no seed base {v}"))
        })?;
    if seed_base.fract() != 0.0 || seed_base < 0.0 {
        return Err(format!("no seed base {seed_base}"));
    }
    let timing = !switch(&mut args, "--no-timing");
    let tier = match flag(&mut args, "--tier").as_deref().unwrap_or("full") {
        "full" => FillTier::Full,
        "half" => FillTier::Half,
        "near" => FillTier::Near,
        other => return Err(format!("no tier {other}")),
    };
    let kinds: Vec<WorldKind> = match flag(&mut args, "--kinds") {
        Some(list) => list.split(',').map(kind_of).collect::<Result<_, _>>()?,
        None => WORLD_KINDS.to_vec(),
    };
    let forced = flag(&mut args, "--options")
        .map(|t| options_of(&t).map(|o| (t, o)))
        .transpose()?;
    let no_extremes = switch(&mut args, "--no-extremes");
    let extremes = !no_extremes && forced.is_none();
    if let Some(a) = args.iter().find(|a| a.starts_with("--")) {
        return Err(format!("no flag {a}"));
    }
    let out = args
        .first()
        .cloned()
        .unwrap_or_else(|| "worlds.json".into());
    let per_kind: usize = args
        .get(1)
        .map_or(Ok(3), |v| v.parse().map_err(|_| format!("no count {v}")))?;

    let (c, t, pal) = (content(), templates(), palettes());
    let mut problems: Vec<String> = vec![];
    let mut runs: Vec<Run> = vec![];
    for kind in WORLD_KINDS.iter().filter(|k| kinds.contains(k)) {
        for i in 0..per_kind {
            runs.push(Run {
                kind: *kind,
                seed: (i + 1) as f64 * 104729.0
                    + kind.as_str().len() as f64
                    + seed_base * SEED_STEP,
                pairs: forced.as_ref().map(|f| f.0.clone()),
            });
        }
    }
    if extremes {
        for (k, (kind, text)) in EXTREMES.iter().enumerate() {
            let kind = kind_of(kind)?;
            if kinds.contains(&kind) {
                runs.push(Run {
                    kind,
                    seed: (100 + k) as f64 * 104729.0
                        + kind.as_str().len() as f64
                        + seed_base * SEED_STEP,
                    pairs: Some((*text).into()),
                });
            }
        }
    }

    let classes: Vec<String> = t.r#gen.as_ref().map_or(vec![], |g| {
        g.classes.entries().map(|(_, c)| c.label.clone()).collect()
    });
    let mut worlds: Vec<String> = vec![];
    // The slowest world (its time in ms, shown as a rate): the layout (houses included), the houses, the file, the land.
    let mut slowest = [0f64; 4];
    let mut owned: BTreeMap<String, Owners> = BTreeMap::new();
    let mut owned_order: Vec<String> = vec![];
    let mut for_sale: BTreeMap<String, f64> = BTreeMap::new();
    let mut most_servers = (0usize, String::new());
    let mut courts_of = (0f64, 0f64, 0f64);
    let mut land_table: Vec<LandRow> = vec![];
    let mut density: Vec<(String, f64, f64, f64)> = vec![];
    let mut room: Vec<(String, usize, f64, f64)> = vec![];

    for run in &runs {
        let kind = run.kind;
        let options = run.pairs.as_deref().map(options_of).transpose()?;
        let opts = options.unwrap_or_default();
        let seed = run.seed;
        let values = run.pairs.as_deref().map(|p| {
            p.split(',')
                .filter_map(|e| e.split('=').nth(1))
                .collect::<Vec<_>>()
                .join(", ")
        });
        let tag = format!(
            "{} {}{}",
            kind.as_str(),
            seed,
            values.map_or(String::new(), |v| format!(" ({v})"))
        );
        let mut expect = expectations(kind, &opts);
        // (The households of the player drawn from the world's seed: the same seeds make the same files.)
        let mut dice = mulberry32(seed);

        let t0 = Instant::now();
        let bare = land_draft(c, kind.as_str(), &opts, seed);
        preview_world(c, t, &bare, None);
        let land_job = ms_since(t0);
        let t0 = Instant::now();
        let laid = match lay_on(
            c,
            t,
            &bare,
            &PartialWorldOptions::default(),
            &LayOptions {
                water_kept: true,
                ..Default::default()
            },
            None,
            &mut |_| {},
        ) {
            Ok(l) => l,
            Err(why) => {
                problems.push(format!("{tag}: {why}"));
                continue;
            }
        };
        // (The houses are made inside the layout here: no separate time.)
        let houses_ms = 0.0;
        let layout = ms_since(t0);
        let mut seeded = None;
        let t0 = Instant::now();
        let world = settle_land(
            &laid,
            |d| preview_world(c, t, d, None),
            Some(&mut |l| seeded = Some(l)),
            &c.career_categories,
            false,
        )
        .draft;
        let land_ms = ms_since(t0);
        let left = world.diagnostics.as_ref().and_then(|d| d.villages.as_ref());
        let given = world.diagnostics.as_ref().and_then(|d| d.slopes);
        if left.is_some() || given.is_some() {
            expect.quarters = (expect.quarters - left.map_or(0.0, |l| l.left)).max(0.0);
            expect.homes =
                expect.homes - left.map_or(0.0, |l| l.homes) - given.map_or(0.0, |g| g.lots);
        }
        let people = people_streams(seed);
        let first = populate(c, pal, t, &world, None, People::Streams(&people));
        let Some(home) = vacant_slots(&first).first().map(|s| s.index as usize) else {
            return Err(format!("{tag}: no empty house"));
        };
        // Their houses furnished ahead first, as step 4 has the town worker do it.
        let t0 = Instant::now();
        let ahead = fill_plan(
            c,
            pal,
            t,
            &first,
            None,
            &people,
            &FillOptions {
                tier,
                ..Default::default()
            },
        );
        let mut furnished = 0;
        for h in first.households.iter().chain(ahead.iter()) {
            let residents = Furnishing::Residents(residents_of(c, &h.household));
            let Some(s) = first.slots.get(h.slot as usize) else {
                continue;
            };
            if let Some(f) = h.flat {
                let _ = f;
                if flats_template(t, flats_id_of(s), &[Some(residents)]).is_some() {
                    furnished += 1;
                }
            } else if s.kind == SlotKind::House
                && house_template(t, &s.template, Some(&residents)).is_some()
            {
                furnished += 1;
            }
        }
        let furnished_ms = ms_since(t0);
        let town = fill_town(
            c,
            pal,
            t,
            &first,
            home,
            &people,
            &FillOptions {
                tier,
                ..Default::default()
            },
        );
        let player = random_household(c, pal, Some(2), &[], false, &mut || dice.next());
        let t0 = Instant::now();
        let mut bonds = mulberry32(people.bonds as f64);
        let text = match assemble_town(
            c,
            t,
            &town,
            &player,
            home,
            &AssembleOptions::default(),
            &mut || bonds.next(),
        ) {
            Ok(text) => text,
            Err(why) => {
                problems.push(format!("{tag}: {why}"));
                continue;
            }
        };
        let assemble = ms_since(t0);
        let file: Value = serde_json::from_str(&text).map_err(|e| format!("{tag}: {e}"))?;
        slowest = [
            slowest[0].max(layout),
            slowest[1].max(houses_ms),
            slowest[2].max(assemble),
            slowest[3].max(land_job),
        ];
        let checked = checked_of_file(&file);
        let careers: Vec<String> = c.career_categories.iter().map(|k| k.id.clone()).collect();
        let found = town_problems(
            &checked,
            Some(&expect),
            kind == WorldKind::River,
            &careers,
            true,
        );
        for p in found.hard.iter().chain(found.soft.iter()).chain(
            world
                .diagnostics
                .as_ref()
                .and_then(|d| d.roads.as_ref())
                .into_iter()
                .flatten(),
        ) {
            problems.push(format!("{tag}: {p}"));
        }
        // (A terrace lot's house is a generated terraced house, its lot cut to it.)
        for s in &town.slots {
            if s.lot == Some(client_worldgen::town_types::LotSize::Terrace)
                && house_template(t, &s.template, None)
                    .and_then(|h| h.class.clone())
                    .as_deref()
                    != Some("terraced house")
            {
                problems.push(format!(
                    "{tag}: terrace lot {} has a {}",
                    s.index, s.template
                ));
            }
        }
        if text.len() > MAX_FILE {
            problems.push(format!(
                "{tag}: the town file is {} MB",
                fixed(text.len() as f64 / 1e6, 1)
            ));
        }
        if timing && per_s(land_job) < LAND_JOB_BUDGET / 2.0 {
            problems.push(format!(
                "{tag}: its land made at {} a second (budget {LAND_JOB_BUDGET})",
                fixed(per_s(land_job), 2)
            ));
        }
        if timing && per_s(layout) < LAYOUT_BUDGET / 2.0 {
            problems.push(format!(
                "{tag}: laid out at {} a second (budget {LAYOUT_BUDGET})",
                fixed(per_s(layout), 2)
            ));
        }
        if timing && per_s(assemble) < ASSEMBLE_BUDGET / 2.0 {
            problems.push(format!(
                "{tag}: assembled at {} a second (budget {ASSEMBLE_BUDGET})",
                fixed(per_s(assemble), 2)
            ));
        }
        if timing && seeded.is_some() && per_s(land_ms) < LAND_BUDGET / 2.0 {
            problems.push(format!(
                "{tag}: its land graded at {} a second (budget {LAND_BUDGET})",
                fixed(per_s(land_ms), 2)
            ));
        }
        if file["meta"]["land"].is_null() {
            problems.push(format!("{tag}: it carries no land"));
        }
        if let (Some(seeded), false) = (seeded.as_ref(), file["meta"]["land"].is_null()) {
            let measure = {
                // (The simulation gives each lot its id, its place in the list, when it loads the file.)
                let mut w = file.clone();
                for (i, p) in w["plots"].as_array_mut().into_iter().flatten().enumerate() {
                    p["id"] = i.into();
                    // (A flat is a plot of the file; the surface reads only its rectangle.)
                    if p["kind"] == "flat" {
                        p["kind"] = Value::Null;
                    }
                }
                serde_json::from_value::<FileWorld>(w)
            }
            .map_err(|e| format!("{tag}: the file is no world: {e}"))
            .and_then(|w| {
                let land = serde_json::from_value(file["meta"]["land"].clone())
                    .map_err(|e| format!("{tag}: {e}"))?;
                Ok(measure_land(&w, &decode_land(&land), seeded, 0.0, true))
            })?;
            for p in &measure.problems {
                problems.push(format!("{tag}: {p}"));
            }
            land_table.push(LandRow {
                tag: tag.clone(),
                slopes: measure.slopes,
                ms: land_ms,
                kb: file["meta"]["land"].to_string().len() as f64 / 1000.0,
                given: given.map_or([0.0; 3], |g| [g.lots, g.roads, g.courts]),
            });
        }
        for h in &town.households {
            let s = &town.slots[h.slot as usize];
            let price = match h.flat {
                None => home_price(c, t, s, false),
                Some(f) => flat_price(c, t, flats_id_of(s), f as usize),
            };
            let members: Vec<Member> = h
                .household
                .members
                .iter()
                .map(|m| Member {
                    age: m.age,
                    job: m.job.as_ref(),
                })
                .collect();
            let savings = savings_of(c, &members);
            if savings < price {
                problems.push(format!(
                    "{tag}: the {}s saved ${savings} for {}, which costs ${price}",
                    h.household.name, s.name
                ));
            }
            let house = house_template(t, &s.template, None);
            let cls = house
                .as_ref()
                .map(|h| h.class.clone().unwrap_or(h.name.clone()))
                .unwrap_or(s.template.clone());
            let adults: Vec<_> = h
                .household
                .members
                .iter()
                .filter(|m| c.is_adult(m.age))
                .collect();
            if !owned.contains_key(&cls) {
                owned_order.push(cls.clone());
            }
            let owners = owned.entry(cls).or_default();
            let eldest = adults.iter().map(|m| m.age).fold(0.0, f64::max);
            let level = adults
                .iter()
                .map(|m| m.job.as_ref().map_or(-1.0, |j| j.level))
                .fold(-1.0, f64::max);
            owners.homes += 1.0;
            owners.age += eldest;
            owners.level += level;
            if eldest >= SETTLED_AGE || level >= SENIOR {
                owners.settled += 1.0;
            }
            owners.price += price;
            owners.savings += savings;
        }
        for s in vacant_slots(&town) {
            let house = house_template(t, &s.template, None);
            let cls = house
                .as_ref()
                .map(|h| h.class.clone().unwrap_or(h.name.clone()))
                .unwrap_or(s.template.clone());
            *for_sale.entry(cls).or_default() += 1.0;
        }
        let entry = format!(
            "{{\"kind\":{},\"seed\":{}{},\"name\":{},\"town\":{}}}",
            Value::from(kind.as_str()),
            seed,
            options.as_ref().map_or(String::new(), |_| format!(
                ",\"options\":{}",
                options_json(run.pairs.as_deref().unwrap_or(""))
            )),
            Value::from(town.name.clone()),
            text
        );
        worlds.push(entry);

        let centre_d = centre_built(&checked);
        let slots = &town.slots;
        let house_slots = slots.iter().filter(|s| s.kind == SlotKind::House).count();
        let flats = file["plots"]
            .as_array()
            .map_or(0, |a| a.iter().filter(|p| p["kind"] == "flat").count());
        let buildings_of_flats = slots.iter().filter(|s| s.kind == SlotKind::Flats).count();
        let centre_flats = slots
            .iter()
            .filter(|s| s.kind == SlotKind::Flats && in_a_centre(&file, s.index as usize))
            .count();
        let places = slots
            .iter()
            .filter(|s| s.kind == SlotKind::Shop && s.dress.is_some())
            .count();
        let bays = file["parking"].as_array().map_or(0, Vec::len);
        let parks = file["carParks"].as_array().map_or(0, Vec::len);
        let shells = town.shells.as_ref().map_or(0, Vec::len);
        let buildings = slots
            .iter()
            .filter(|s| {
                s.kind == SlotKind::House
                    || s.kind == SlotKind::Flats
                    || (s.kind == SlotKind::Shop && s.dress.is_some())
            })
            .count()
            + slots
                .iter()
                .filter(|s| s.farm.as_ref().is_some_and(|f| f.barn.is_some()))
                .count();
        let centre = centre_d.map_or("none".to_string(), |(cen, rest)| {
            format!(
                "{}% built, the rest {}% ({}×)",
                fixed(cen * 100.0, 0),
                fixed(rest * 100.0, 0),
                fixed(cen / rest.max(1e-6), 2)
            )
        });
        if seed_base == 0.0 && options.is_none() && seed == 104729.0 + kind.as_str().len() as f64 {
            density.push((
                tag.clone(),
                buildings as f64,
                baseline(kind.as_str()),
                centre_d.map_or(0.0, |(cen, rest)| cen / rest.max(1e-6)),
            ));
        }
        let farms = slots
            .iter()
            .filter(|s| s.lot == Some(client_worldgen::town_types::LotSize::Farm))
            .count();
        let basements = slots
            .iter()
            .filter(|s| {
                s.kind == SlotKind::House
                    && house_template(t, &s.template, None).is_some_and(|h| h.basement.is_some())
            })
            .count();
        let spots = slots.iter().filter(|s| s.kind == SlotKind::Outdoor).count();
        let dropped = world.diagnostics.as_ref().map_or(0, |d| d.dropped.len());
        let places_out = world.diagnostics.as_ref().map_or(0, |d| {
            d.dropped.iter().filter(|d| d.place.is_some()).count()
        });
        let public: Vec<&Value> = file["plots"].as_array().map_or(vec![], |a| {
            a.iter().filter(|p| p["public"] == true).collect()
        });
        let servers = file["objects"].as_array().map_or(0, |a| {
            a.iter()
                .filter(|o| {
                    o["def"]
                        .as_str()
                        .and_then(|d| c.object(d))
                        .is_some_and(|d| d.staff.is_some())
                        && public.iter().any(|p| {
                            number(&o["x"]) >= number(&p["x"])
                                && number(&o["z"]) >= number(&p["z"])
                                && number(&o["x"]) < number(&p["x"]) + number(&p["w"])
                                && number(&o["z"]) < number(&p["z"]) + number(&p["d"])
                        })
                })
                .count()
        });
        if servers > most_servers.0 {
            most_servers = (servers, tag.clone());
        }
        let courts: f64 = town
            .roads
            .iter()
            .filter(|r| r.kind != Some(RoadKind::Trail))
            .map(|r| {
                r.ends
                    .iter()
                    .filter(|e| **e == client_base::protocol_town::RoadEnd::Dead)
                    .count() as f64
            })
            .sum();
        courts_of = (
            courts_of.0 + 1.0,
            courts_of.1 + courts,
            courts_of.2.max(courts),
        );
        let fill = fill_of(&checked, expect.meadow);
        let open_line = match &town.open {
            Some(o) => format!(
                "{} areas, {spots} outdoor places, {}% built and farmed, {}% squares empty, ",
                o.areas.len(),
                fixed(fill.0 * 100.0, 0),
                fixed(fill.1 * 100.0, 0)
            ),
            None => String::new(),
        };
        let terraced = slots
            .iter()
            .filter(|s| s.lot == Some(client_worldgen::town_types::LotSize::Terrace))
            .count();
        let main_places = slots
            .iter()
            .filter(|s| {
                s.kind == SlotKind::Shop && s.dress.is_some() && s.area.is_none_or(|a| a == 0.0)
            })
            .count();
        let n_places = town
            .open
            .as_ref()
            .and_then(|o| o.places.as_ref())
            .map_or(0, Vec::len);
        let sims = file["sims"].as_array().map_or(0, Vec::len);
        println!(
            "{tag}: {} ({}) {}×{}, {} road(s) ({} courts), {open_line}{} houses{} ({terraced} terraced){}, {basements} with a basement, {} households, {house_slots} homes, {flats} flats ({buildings_of_flats} buildings, {centre_flats} in the centre), {places} place lots ({main_places} in the main town), {n_places} places, {bays} bays in {parks} car parks, {shells} shells, {buildings} buildings, centre {centre}, {servers} servers, {sims} residents, residentsMost {}, {} relationships, {} things, {} MB; land {} ms, town {} ms ({} layout + {} houses + {} settled), {furnished} furnished ahead in {} ms, file {} ms",
            town.name,
            town.world.as_ref().map_or("", |w| w.tagline.as_str()),
            town.width,
            town.depth,
            town.roads.len(),
            courts,
            house_slots,
            if farms > 0 {
                format!(" ({farms} farms)")
            } else {
                String::new()
            },
            if dropped > 0 {
                format!(
                    ", {dropped} lots left out{}",
                    if places_out > 0 {
                        format!(" ({places_out} named places')")
                    } else {
                        String::new()
                    }
                )
            } else {
                String::new()
            },
            town.households.len(),
            file["residentsMost"]
                .as_f64()
                .map_or("undefined".into(), |v| v.to_string()),
            file["relationships"].as_array().map_or(0, Vec::len),
            file["objects"].as_array().map_or(0, Vec::len),
            fixed(text.len() as f64 / 1e6, 2),
            fixed(land_job, 0),
            fixed(layout + houses_ms + land_ms, 0),
            fixed(layout, 0),
            fixed(houses_ms, 0),
            fixed(land_ms, 0),
            fixed(furnished_ms, 0),
            fixed(assemble, 0),
        );
        // What a full town would hold: every home but the few kept for sale, each household as `household_for` sizes it.
        let homes: Vec<&client_worldgen::town_types::PlotSlot> =
            slots.iter().filter(|s| s.kind == SlotKind::House).collect();
        let bedrooms_of = |s: &client_worldgen::town_types::PlotSlot| {
            house_template(t, &s.template, None).map_or(1.0, |h| h.bedrooms)
        };
        let sized = |b: f64| (b + 0.5).min(4.0);
        let bedrooms: f64 = homes.iter().map(|s| bedrooms_of(s)).sum();
        let lived_in = town.households.len();
        let residents = sims as f64 - player.members.len() as f64;
        let rule: f64 = town
            .households
            .iter()
            .map(|h| sized(bedrooms_of(&slots[h.slot as usize])))
            .sum();
        let kept = 2f64.max((homes.len() as f64 * 0.05).ceil());
        let mut sorted: Vec<f64> = homes.iter().map(|s| bedrooms_of(s)).collect();
        sorted.sort_by(|a, b| b.total_cmp(a));
        let full_rule: f64 = sorted
            .iter()
            .take((homes.len() as f64 - kept).max(0.0) as usize)
            .map(|b| sized(*b))
            .sum();
        let full = (full_rule * residents / rule.max(1.0)).round();
        let cars = file["cars"].as_array().map_or(0, Vec::len) as f64;
        let full_cars =
            ((homes.len() as f64 - kept) * cars / (lived_in as f64 + 1.0).max(1.0)).round();
        room.push((tag.clone(), homes.len(), full, full_cars));
        println!(
            "  homes {} ({bedrooms} bedrooms, {} a home), {lived_in} lived in by {residents} neighbours ({} a home, {} of the size rule's), {cars} cars; all but {kept} homes lived in: about {full} neighbours, {full_cars} cars",
            homes.len(),
            fixed(bedrooms / (homes.len() as f64).max(1.0), 2),
            fixed(residents / (lived_in as f64).max(1.0), 2),
            fixed(residents / rule.max(1.0), 2),
        );
    }

    if let (Some(most), Some(homes)) = (
        room.iter()
            .fold(None, |a: Option<&(String, usize, f64, f64)>, r| {
                if a.is_none_or(|a| r.2 > a.2) {
                    Some(r)
                } else {
                    a
                }
            }),
        room.iter()
            .fold(None, |a: Option<&(String, usize, f64, f64)>, r| {
                if a.is_none_or(|a| r.1 > a.1) {
                    Some(r)
                } else {
                    a
                }
            }),
    ) {
        println!(
            "Room: most homes {} ({}); most neighbours when full about {}, with {} cars ({})",
            homes.1, homes.0, most.2, most.3, most.0
        );
    }
    println!(
        "Owners per kind of house (the eldest grown-up, the highest job grade, A = 0; settled: {SETTLED_AGE}+ or grade F up):"
    );
    let mut order: Vec<String> = classes.clone();
    order.extend(owned_order.iter().filter(|k| !classes.contains(k)).cloned());
    for cls in &order {
        let o = owned.get(cls);
        let sale = for_sale.get(cls).copied().unwrap_or(0.0);
        if o.is_none() && sale == 0.0 {
            continue;
        }
        let n = o.map_or(0.0, |o| o.homes);
        let mean = |v: f64| if n > 0.0 { fixed(v / n, 1) } else { "-".into() };
        let dollars = |v: f64| {
            if n > 0.0 {
                format!("${}k", js_round(v / n / 1000.0))
            } else {
                "-".into()
            }
        };
        println!(
            "  {} {} lived in, {} for sale: age {}, grade {}, {}% settled, price {}, saved {}",
            pad_end(cls, 13),
            pad_start(&n.to_string(), 3),
            pad_start(&sale.to_string(), 3),
            mean(o.map_or(0.0, |o| o.age)),
            mean(o.map_or(0.0, |o| o.level)),
            if n > 0.0 {
                js_round(100.0 * o.map_or(0.0, |o| o.settled) / n).to_string()
            } else {
                "-".into()
            },
            dollars(o.map_or(0.0, |o| o.price)),
            dollars(o.map_or(0.0, |o| o.savings)),
        );
    }
    if !land_table.is_empty() {
        let kind_grade = |s: &Slopes, k: RoadKind| s.grade.iter().find(|g| g.0 == k).map(|g| g.1);
        let pc =
            |v: Option<f64>| v.map_or("    -".to_string(), |v| pad_start(&fixed(v * 100.0, 1), 5));
        let m = |v: f64| pad_start(&fixed(v, 2), 5);
        println!(
            "Land (grades %: street, lane, country, trail (a measure only); lot edges m: over the land, another pad, a road; cuts m: roads, lots; bridge clearance m; drift m; given up: lots, roads out, courts cut back; makes/s; KB):"
        );
        for r in &land_table {
            let s = &r.slopes;
            println!(
                "  {} {} {} {} {} | {} {} {} | {} {} | {} | {} | {} | {} {}",
                pad_end(&r.tag, 58),
                pc(kind_grade(s, RoadKind::Street)),
                pc(kind_grade(s, RoadKind::Lane)),
                pc(kind_grade(s, RoadKind::Country)),
                pc(kind_grade(s, RoadKind::Trail)),
                m(s.retain_land),
                m(s.retain_lot),
                m(s.retain_road),
                m(s.cut_road),
                m(s.cut_lot),
                if s.clear.is_finite() {
                    m(s.clear)
                } else {
                    "    -".into()
                },
                m(s.drift),
                r.given
                    .iter()
                    .map(|v| pad_start(&v.to_string(), 2))
                    .collect::<Vec<_>>()
                    .join(" "),
                pad_start(&fixed(per_s(r.ms), 2), 5),
                pad_start(&fixed(r.kb, 0), 4),
            );
        }
        println!(
            "Slowest land: {} a second (budget {LAND_BUDGET})",
            fixed(
                per_s(land_table.iter().map(|l| l.ms).fold(0.0, f64::max)),
                2
            )
        );
    }
    if !density.is_empty() {
        println!(
            "Density (buildings: now, before the real town, share; the centre against the rest of the main town):"
        );
        for (tag, b, was, ratio) in &density {
            println!(
                "  {} {} {} {}%  centre {}×",
                pad_end(tag, 24),
                pad_start(&b.to_string(), 4),
                pad_start(&was.to_string(), 4),
                pad_start(&fixed(100.0 * b / was, 0), 4),
                fixed(*ratio, 2)
            );
        }
        let mean = density.iter().map(|d| d.1 / d.2).sum::<f64>() / density.len() as f64;
        let least = density.iter().fold(
            &density[0],
            |a, d| if d.1 / d.2 < a.1 / a.2 { d } else { a },
        );
        println!(
            "  mean {}%, least {}% ({})",
            fixed(100.0 * mean, 0),
            fixed(100.0 * least.1 / least.2, 0),
            least.0
        );
        if mean < 0.9 {
            problems.push(format!(
                "the worlds have {}% of their buildings on average (90% or more)",
                fixed(100.0 * mean, 0)
            ));
        }
        for d in &density {
            if d.1 / d.2 < 0.8 {
                problems.push(format!(
                    "{}: {}% of its buildings (80% or more)",
                    d.0,
                    fixed(100.0 * d.1 / d.2, 0)
                ));
            }
        }
        for d in &density {
            if d.3 < DENSEST {
                problems.push(format!("{}: its centre is built over {} times as densely as the rest ({DENSEST} or more)", d.0, fixed(d.3, 2)));
            }
        }
    }
    println!("Most servers: {} ({})", most_servers.0, most_servers.1);
    println!(
        "Courts: {} in {} worlds ({} a world, {} at most)",
        courts_of.1,
        courts_of.0,
        fixed(courts_of.1 / courts_of.0, 1),
        courts_of.2
    );
    println!(
        "Slowest, worlds a second: land {}, layout {}, houses {}, file {}",
        fixed(per_s(slowest[3]), 2),
        fixed(per_s(slowest[0]), 2),
        fixed(per_s(slowest[1]), 2),
        fixed(per_s(slowest[2]), 2)
    );
    std::fs::write(&out, format!("[{}]", worlds.join(","))).map_err(|e| format!("{out}: {e}"))?;
    println!("{} worlds → {out}", worlds.len());
    if !problems.is_empty() {
        println!("{} problems:", problems.len());
        for p in problems.iter().take(60) {
            println!("  {p}");
        }
        return Ok(1);
    }
    Ok(0)
}

/// `Math.round`.
fn js_round(v: f64) -> f64 {
    (v + 0.5).floor()
}

/// `{"town":"city","villages":"many"}` for the option pairs, in the order written.
fn options_json(pairs: &str) -> String {
    let body: Vec<String> = pairs
        .split(',')
        .filter(|p| !p.is_empty())
        .filter_map(|p| p.split_once('='))
        .map(|(k, v)| format!("{}:{}", Value::from(k), Value::from(v)))
        .collect();
    format!("{{{}}}", body.join(","))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_are_read_and_a_bad_pair_refused() {
        assert!(options_of("town=city,villages=many").is_ok());
        assert!(options_of("town=metropolis").is_err());
        assert!(options_of("colour=red").is_err());
        assert_eq!(
            options_json("town=city,villages=many"),
            r#"{"town":"city","villages":"many"}"#
        );
    }

    #[test]
    fn to_fixed_rounds_a_tie_away_from_zero() {
        assert_eq!(fixed(45.25, 1), "45.3");
        assert_eq!(fixed(0.5, 0), "1");
        assert_eq!(fixed(2.675, 2), "2.67");
        assert_eq!(fixed(10.35, 1), "10.3");
        assert_eq!(fixed(9.5, 0), "10");
        assert_eq!(fixed(0.25, 1), "0.3");
        assert_eq!(fixed(-1.5, 0), "-2");
    }

    #[test]
    fn the_smallest_world_is_made_and_written() {
        let out = std::env::temp_dir().join("world-sample-test.json");
        let args: Vec<String> = [
            out.to_str().unwrap(),
            "1",
            "--kinds",
            "heath",
            "--options",
            "town=hamlet,villages=none",
            "--no-timing",
        ]
        .map(String::from)
        .to_vec();
        let code = run(args).unwrap();
        let file: Value = serde_json::from_str(&std::fs::read_to_string(&out).unwrap()).unwrap();
        assert_eq!(file.as_array().unwrap().len(), 1);
        assert_eq!(file[0]["kind"], "heath");
        assert!(code == 0 || code == 1);
    }
}
