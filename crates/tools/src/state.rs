//! `cargo state`: makes a game state without a browser (was `tools/bench/state.mjs` and `lib/stateMake.mjs`): the new
//! game a world's code (or the bench scene's recipe) starts, or a save, run to an exact tick by the simulation itself
//! (`sim-core`, the same code the sim worker runs), and saved paused. What `?state=<name>` (`debug-states/`) and
//! `?bench=<name>` (`web/public/bench/<name>.json.gz`) open.
//!
//! ```text
//! cargo state --code country-lrstm-7 --home house --hour 13 --name day13
//! cargo state --scene --world country --options town=village --seed 7 --home town --hour 13 --name town-day --bench
//! cargo state --from town-day --ticks 600 --name town-day-10s
//! ```
//!
//! Where the game comes from (one of):
//! - `--code <world code>` (default `country-lrstm-7`): the five steps of New game as the screens run them: the land,
//!   the layout proposed, the town built at the build's first seed, its households from the code's people seed, then
//!   Play on a household offered on the first page whose home is `--home house|flat|any` (the `--household`-th of them,
//!   from 0) and Move in, the homes still for sale filled at `--tier` (full: every preset's).
//! - `--scene`: the bench scene's recipe (`--world`, `--options`, `--seed`, `--home first|town|flat`): the world
//!   generated at once, its neighbours and a household of four from the seed, moving into a home for sale.
//! - `--from <file or name>`: a save as it is (a `.json`, a `.json.gz`, or the name of one in `debug-states/` or
//!   `web/public/bench/`).
//!
//! To when: `--hour 13` (5 minutes before it on day 1), `--at 2:07:30` (day 2, 07:30), `--tick <n>` or `--ticks <n>`
//! past where it starts. `--watch 320` the square simulated in full detail round the player's lot, `--watch all` the
//! whole town. The state is cached in `bench-results/.states/` by what makes it; `--fresh` makes it again. Prints one
//! line a script reads: `state: <path> tick <n> day <d> minute <m> made|cached <ms>`.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use client_base::noise::mulberry32;
use client_base::protocol_ui::Lifespan;
use client_base::protocol_world::GameKind;
use client_game::jobs::{LayAsk, TownJob, TownResult, run_town_job};
use client_logic::homes::{HomeOffer, HomeRef, home_key, homes_for_sale};
use client_logic::new_game::{
    LayoutLike, MoveIn, first_code, layout_plan, move_in_request, offer_page, options_of,
    people_seed_of, town_on_move_in,
};
use client_worldgen::household::random_household;
use client_worldgen::macro_::generate_world;
use client_worldgen::people::{FillTier, People, people_streams, populate};
use client_worldgen::shipped::{content, palettes, templates};
use client_worldgen::town::AssembleOptions;
use client_worldgen::town_types::NeighbourhoodDraft;
use client_worldgen::world_code::write_code;
use client_worldgen::world_options::{PartialWorldOptions, parse_options};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sim_core::{Command, Content as SimContent, World, snapshot};

pub const USAGE: &str = "usage: cargo state [--code <world code> | --scene --world <place> --seed <n> | --from <save>] [--home house|flat|any|first|town] [--household n] [--tier full|half|near] [--options town=city,..] [--hour h | --at d:h:m | --tick n | --ticks n] [--watch n|all] [--sim-seed n] [--name n] [--bench] [--fresh]";

fn sha(text: &[u8]) -> String {
    Sha256::digest(text)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

struct Args(Vec<String>);

impl Args {
    fn has(&self, name: &str) -> bool {
        self.0.iter().any(|a| *a == format!("--{name}"))
    }
    /// The value after `--name`, if there is one (not another flag).
    fn flag(&self, name: &str) -> Option<&str> {
        let i = self.0.iter().position(|a| *a == format!("--{name}"))?;
        self.0
            .get(i + 1)
            .map(String::as_str)
            .filter(|v| !v.starts_with("--"))
    }
}

fn stop<T>(why: impl Into<String>) -> Result<T, String> {
    Err(format!("state: {}", why.into()))
}

/// The repository's root (this crate's `../..`).
fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Hashes every source under `dirs` (`.rs` and `.json`), by path: what a kept town file was made by.
fn hash_tree(h: &mut Sha256, dir: &Path, root: &Path) {
    let Ok(read) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = read.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let path = e.path();
        if path.is_dir() {
            hash_tree(h, &path, root);
        } else if matches!(
            path.extension().and_then(|x| x.to_str()),
            Some("rs" | "json" | "toml")
        ) {
            h.update(
                path.strip_prefix(root)
                    .unwrap_or(&path)
                    .to_string_lossy()
                    .as_bytes(),
            );
            h.update(std::fs::read(&path).unwrap_or_default());
        }
    }
}

fn sources_hash(dirs: &[&str], files: &[&str]) -> String {
    let root = root();
    let mut h = Sha256::new();
    for d in dirs {
        hash_tree(&mut h, &root.join(d), &root);
    }
    for f in files {
        h.update(f.as_bytes());
        h.update(std::fs::read(root.join(f)).unwrap_or_default());
    }
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// What the town file is made from: the generator and what it reads, the content and the models' manifest.
fn town_sources() -> String {
    sources_hash(
        &[
            "crates/client/base/src",
            "crates/client/worldgen/src",
            "crates/client/logic/src",
            "crates/client/game/src",
            "web/public/content",
        ],
        &[
            "web/public/assets/manifest.json",
            "crates/tools/src/state.rs",
        ],
    )
}

/// What the run of the simulation is made from: its code, and this tool's.
fn sim_sources() -> String {
    sources_hash(&["crates/sim-core/src"], &["crates/tools/src/state.rs"])
}

fn read_save(what: &str) -> Result<String, String> {
    let root = root();
    let tries = [
        PathBuf::from(what),
        root.join("debug-states").join(format!("{what}.json")),
        root.join("web/public/bench")
            .join(format!("{what}.json.gz")),
    ];
    let Some(file) = tries.iter().find(|f| f.is_file()) else {
        return stop(format!(
            "no save {what} (tried {})",
            tries
                .iter()
                .map(|t| t.display().to_string())
                .collect::<Vec<_>>()
                .join(", ")
        ));
    };
    let bytes = std::fs::read(file).map_err(|e| format!("{}: {e}", file.display()))?;
    if file.extension().is_some_and(|x| x == "gz") {
        let mut text = String::new();
        flate2::read::GzDecoder::new(&bytes[..])
            .read_to_string(&mut text)
            .map_err(|e| e.to_string())?;
        Ok(text)
    } else {
        String::from_utf8(bytes).map_err(|e| e.to_string())
    }
}

fn tier_of(name: &str) -> Result<FillTier, String> {
    match name {
        "full" => Ok(FillTier::Full),
        "half" => Ok(FillTier::Half),
        "near" => Ok(FillTier::Near),
        other => stop(format!("--tier {other}: full, half or near")),
    }
}

/// The home of `kind` that `scene` has the household move into (`sceneHome`): the first house for sale, the one halfway
/// out among the houses for sale in the main town, or the flat for sale nearest the main town's middle, upstairs if one is.
fn scene_home(town: &NeighbourhoodDraft, kind: &str) -> Result<HomeOffer, String> {
    let vacant = homes_for_sale(content(), templates(), town);
    let houses: Vec<&HomeOffer> = vacant.iter().filter(|h| h.home.flat.is_none()).collect();
    let mut home = houses
        .first()
        .copied()
        .or(vacant.first())
        .ok_or("state: no home for sale")?;
    let main = town.open.as_ref().and_then(|o| o.areas.first());
    let (cx, cz) = main.map_or((town.width / 2.0, town.depth / 2.0), |m| {
        (m.x + m.w / 2.0, m.z + m.d / 2.0)
    });
    let far = |h: &HomeOffer| (h.lot.x - cx).hypot(h.lot.z - cz);
    if kind == "town" {
        let mut in_main: Vec<&HomeOffer> = houses
            .iter()
            .copied()
            .filter(|h| h.lot.area.unwrap_or(0.0) == 0.0)
            .collect();
        in_main.sort_by(|a, b| {
            far(a)
                .total_cmp(&far(b))
                .then(a.home.slot.cmp(&b.home.slot))
        });
        if !in_main.is_empty() {
            home = in_main[in_main.len() / 2];
        }
    } else if kind == "flat" {
        let mut flats: Vec<&HomeOffer> = vacant.iter().filter(|h| h.home.flat.is_some()).collect();
        flats.sort_by(|a, b| {
            (b.storey.unwrap_or(0.0) > 0.0)
                .cmp(&(a.storey.unwrap_or(0.0) > 0.0))
                .then(far(a).total_cmp(&far(b)))
                .then(a.key.cmp(&b.key))
        });
        home = flats
            .first()
            .copied()
            .ok_or("state: no flat for sale in this world")?;
    }
    Ok(home.clone())
}

/// The town file and the sim's dice of a new game, made as the page makes them.
fn new_game(args: &Args) -> Result<(String, u32, Value), String> {
    let (c, t, pal) = (content(), templates(), palettes());
    let home_kind = args
        .flag("home")
        .unwrap_or(if args.has("scene") { "first" } else { "house" })
        .to_string();
    let tier = tier_of(args.flag("tier").unwrap_or("full"))?;
    let (request, mut sim_seed, made);
    if args.has("scene") {
        // The bench scene's recipe: the world at once, its neighbours and a household of four from the seed.
        let world = args.flag("world").unwrap_or("country");
        let mut bad = vec![];
        let options = parse_options(
            args.flag("options"),
            Some(&mut |e: &str| bad.push(e.to_string())),
        );
        if let Some(e) = bad.first() {
            return stop(format!("--options: {e} is no option"));
        }
        let Some(seed) = args.flag("seed").and_then(|s| s.parse::<f64>().ok()) else {
            return stop("--scene needs --seed (the same town every time)");
        };
        let empty = generate_world(c, t, world, seed, None, &mut |_| {}, &options, None)?;
        // (`Math.random` drawn from the seed while they are made: the neighbours', then the household's own.)
        let dice = |s: f64| mulberry32(f64::from((s as i64 as i32) ^ (0x9e37_79b9_u32 as i32)));
        let mut near = dice(seed);
        let mut rand = || near.next();
        let town = populate(c, pal, t, &empty, None, People::Rand(&mut rand));
        let mut own = dice(seed + 1.0);
        let avoid: Vec<String> = town
            .households
            .iter()
            .map(|h| h.household.name.clone())
            .collect();
        let household = random_household(c, pal, Some(4), &avoid, false, &mut || own.next());
        let home = scene_home(&town, &home_kind)?;
        request = move_in_request(&MoveIn {
            town: Arc::new(town),
            home: home.home,
            household,
            from: None,
            empty_lot: false,
            mode: GameKind::Living,
            lifespan: Lifespan::Normal,
            people_seed: Some(seed as u32),
        });
        sim_seed = seed as u32;
        made = json!({"recipe": "scene", "world": world, "seed": if seed.fract() == 0.0 { json!(seed as i64) } else { json!(seed) }, "home": home_kind, "homeName": home.name});
    } else {
        // The five steps, as the screens run their jobs.
        let code = first_code(
            Some(args.flag("code").unwrap_or("country-lrstm-7")),
            None,
            0.0,
        );
        let options = PartialWorldOptions::from(&options_of(&code));
        let job = |job: TownJob| {
            run_town_job(c, t, &job, &mut |_| true).map_err(|e| format!("state: {e:?}"))
        };
        let TownResult::Land { draft: land, .. } = job(TownJob::Land {
            world: code.kind.as_str().into(),
            seed: code.seed,
            options,
        })?
        else {
            return stop("the land job gave no land");
        };
        let ask = LayAsk {
            land,
            seed: code.town_seed.unwrap_or(code.seed),
            name: None,
            options,
            site: None,
            water_kept: true,
        };
        let TownResult::Layout {
            proposal,
            town: laid,
        } = job(TownJob::Layout(ask))?
        else {
            return stop("the layout job gave no layout");
        };
        let plan = laid.plan.clone().unwrap_or_else(|| proposal.plan.clone());
        let layout = LayoutLike {
            key: "",
            proposal_plan: &proposal.plan,
            plan: Some(&plan),
            history_draft: None,
        };
        let TownResult::Build(built) = job(TownJob::Build {
            plan: layout_plan(&layout).clone(),
            proposal: proposal.clone(),
            seed: 0.0,
        })?
        else {
            return stop("the build job gave no town");
        };
        let people_seed = people_seed_of(&code.code());
        let streams = people_streams(f64::from(people_seed));
        let town = populate(c, pal, t, &built.draft, None, People::Streams(&streams));
        // Step 4's first page of cards, in their order; Play on the `--household`-th whose home is of the kind asked for.
        let by_home: HashMap<String, &client_worldgen::town_types::DraftHousehold> = town
            .households
            .iter()
            .map(|h| {
                (
                    home_key(HomeRef {
                        slot: h.slot as usize,
                        flat: h.flat.map(|f| f as usize),
                    }),
                    h,
                )
            })
            .collect();
        let cards: Vec<_> = offer_page(&town, &streams, 0)
            .into_iter()
            .filter_map(|h| by_home.get(&home_key(h)).copied())
            .collect();
        let fitting: Vec<_> = cards
            .iter()
            .filter(|h| home_kind == "any" || (home_kind == "flat") == h.flat.is_some())
            .collect();
        if fitting.is_empty() {
            return stop(format!(
                "no household offered lives in a {home_kind} (of {})",
                cards.len()
            ));
        }
        let nth: usize = args
            .flag("household")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        let chosen = fitting[nth.min(fitting.len() - 1)];
        let at = HomeRef {
            slot: chosen.slot as usize,
            flat: chosen.flat.map(|f| f as usize),
        };
        request = move_in_request(&MoveIn {
            town: Arc::new(town.clone()),
            home: at,
            household: chosen.household.clone(),
            from: Some(at),
            empty_lot: false,
            mode: GameKind::Living,
            lifespan: Lifespan::Normal,
            people_seed: Some(people_seed),
        });
        sim_seed = people_streams(f64::from(people_seed)).sim;
        made = json!({"recipe": "code", "code": write_code(&code.code()), "home": home_kind, "household": chosen.household.name, "at": home_key(at)});
    }
    if let Some(s) = args.flag("sim-seed").and_then(|s| s.parse::<f64>().ok()) {
        sim_seed = s as u32;
    }
    // Move in's way into the game: the homes for sale filled, the town file put together.
    let people = people_streams(f64::from(request.people_seed.unwrap_or(0)));
    let mut loose = mulberry32(1.0);
    let town = town_on_move_in(c, pal, t, &request, &mut || loose.next(), tier);
    let assemble = TownJob::Assemble {
        town: (*town).clone(),
        player: request.household.clone(),
        slot: request.home.slot,
        options: AssembleOptions {
            existing: request.existing,
            flat: request.home.flat.map(|f| f as f64),
            mode: "living".into(),
            lifespan: "normal".into(),
        },
        random: f64::from(people.bonds),
    };
    let TownResult::Assemble { lot } =
        run_town_job(c, t, &assemble, &mut |_| true).map_err(|e| format!("state: {e:?}"))?
    else {
        return stop("the assemble job gave no town file");
    };
    let mut made = made;
    made["tier"] = json!(args.flag("tier").unwrap_or("full"));
    made["households"] = json!(town.households.len() + 1);
    Ok((lot, sim_seed, made))
}

/// The header of the snapshot: the day (from 1) and the minute of the day.
fn clock_of(world: &World) -> (f64, f64) {
    let mut buf = vec![0f32; snapshot::CAPACITY];
    let mut hidden = vec![];
    snapshot::write_with(world, &mut buf, &mut hidden);
    (f64::from(buf[1]), f64::from(buf[2]))
}

pub fn main_with(args: &[String]) -> i32 {
    match run(Args(args.to_vec())) {
        Ok(()) => 0,
        Err(why) => {
            eprintln!("{why}\n{USAGE}");
            1
        }
    }
}

fn run(args: Args) -> Result<(), String> {
    let root = root();
    let dir = root.join("bench-results/.states");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let started = Instant::now();
    let fresh = args.has("fresh");
    // The save to start from, or the town file of a new game (kept by what makes it).
    let from = args.flag("from");
    let (save_text, lot_text, sim_seed, made): (Option<String>, Option<String>, u32, Value) =
        match from {
            Some(f) => (Some(read_save(f)?), None, 0, Value::Null),
            None => {
                let asked: Vec<Value> = [
                    "code",
                    "scene",
                    "world",
                    "options",
                    "seed",
                    "home",
                    "household",
                    "tier",
                    "sim-seed",
                ]
                .iter()
                .map(|k| {
                    json!([
                        k,
                        args.flag(k)
                            .map_or(json!(args.has(k).then_some(true)), |v| json!(v))
                    ])
                })
                .collect();
                let key = sha(json!([asked, town_sources()]).to_string().as_bytes());
                let file = dir.join(format!("town-{}.json", &key[..16]));
                let kept = (!fresh)
                    .then(|| {
                        std::fs::read_to_string(&file)
                            .ok()
                            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
                    })
                    .flatten();
                let source = match kept {
                    Some(s) => s,
                    None => {
                        let (lot, seed, made) = new_game(&args)?;
                        let s = json!({"lot": lot, "simSeed": seed, "made": made});
                        std::fs::write(&file, s.to_string()).map_err(|e| e.to_string())?;
                        s
                    }
                };
                (
                    None,
                    source["lot"].as_str().map(String::from),
                    source["simSeed"].as_u64().unwrap_or(0) as u32,
                    source["made"].clone(),
                )
            }
        };
    let made_in = started.elapsed().as_secs_f64() * 1000.0;

    // When it is asked for: a tick, ticks on, or a moment of the game's clock.
    let when = if let Some(t) = args.flag("tick") {
        json!({"tick": t.parse::<u64>().map_err(|_| format!("--tick {t}"))?})
    } else if let Some(t) = args.flag("ticks") {
        json!({"ticks": t.parse::<u64>().map_err(|_| format!("--ticks {t}"))?})
    } else if let Some(a) = args.flag("at") {
        json!({"at": a})
    } else {
        json!({"at": format!("{}:{}:-5", args.flag("day").unwrap_or("1"), args.flag("hour").unwrap_or("13"))})
    };
    let watch_side = args.flag("watch").unwrap_or("320").to_string();
    let content_json = client_base::testing::merged_content();
    let key = sha(json!([
        sha(save_text
            .as_deref()
            .or(lot_text.as_deref())
            .unwrap_or("")
            .as_bytes()),
        sim_seed,
        sim_sources(),
        watch_side,
        when
    ])
    .to_string()
    .as_bytes());
    let key = &key[..16];
    let file = dir.join(format!("{key}.json"));
    let meta_file = dir.join(format!("{key}.meta.json"));
    let cached = file.is_file() && meta_file.is_file() && !fresh;
    let meta: Value;
    let mut save: Option<String> = None;
    if !cached {
        let mut world = match (&save_text, &lot_text) {
            (Some(s), _) => World::from_save_json(content_json, s)
                .map_err(|e| format!("state: the save does not open: {}", e.message))?,
            (None, Some(lot)) => World::from_json(content_json, lot, sim_seed)
                .map_err(|e| format!("state: {}", e.message))?,
            _ => return stop("nothing to start from"),
        };
        let _ = SimContent::from_json(content_json);
        let apply = |world: &mut World, json: &str| -> Result<(), String> {
            world
                .apply(Command::from_json(json).map_err(|e| e.message)?)
                .map_err(|e| e.message)
        };
        // Held paused, as the worker starts a game; the tick it opens at.
        apply(&mut world, r#"{"type":"setSpeed","speed":0}"#)?;
        let save0: Value = serde_json::from_str(&world.save_json()).map_err(|e| e.to_string())?;
        let mut tick = save0["tick"].as_u64().unwrap_or(0);
        let (day0, minute0) = clock_of(&world);
        let target = if let Some(t) = when["tick"].as_u64() {
            t
        } else if let Some(n) = when["ticks"].as_u64() {
            tick + n
        } else {
            let parts: Vec<f64> = when["at"]
                .as_str()
                .unwrap_or("")
                .split(':')
                .map(|p| p.parse().unwrap_or(0.0))
                .collect();
            let per_minute = f64::from(sim_core::TICKS_PER_MINUTE as u32);
            (tick as f64
                + ((parts[0] - day0) * 1440.0 + parts[1] * 60.0 + parts[2] - minute0) * per_minute)
                .round() as u64
        };
        if target < tick {
            return stop(format!(
                "the moment asked for ({when}, tick {target}) is before the game starts (tick {tick}, day {day0} minute {minute0})"
            ));
        }
        // The view: the player's lot; the watch round it.
        let player = save0["households"]
            .as_array()
            .and_then(|h| h.iter().position(|h| h["player"] == true));
        let plot = player
            .and_then(|p| save0["households"][p]["plot"].as_u64())
            .and_then(|p| save0["plots"].get(p as usize))
            .filter(|p| p.is_object());
        if let Some(p) = plot {
            let n = |k: &str| p[k].as_f64().unwrap_or(0.0);
            let region = Some([
                n("x") as i32,
                n("z") as i32,
                (n("x") + n("w")) as i32,
                (n("z") + n("d")) as i32,
            ]);
            world.set_view(region);
            if watch_side != "all" {
                let side: f64 = watch_side
                    .parse()
                    .map_err(|_| format!("--watch {watch_side}"))?;
                let (cx, cz) = (
                    (n("x") + n("w") / 2.0).trunc(),
                    (n("z") + n("d") / 2.0).trunc(),
                );
                let (width, depth) = (
                    save0["lot"]["width"].as_f64().unwrap_or(0.0),
                    save0["lot"]["depth"].as_f64().unwrap_or(0.0),
                );
                let x0 = (cx - (side / 2.0).trunc())
                    .max(0.0)
                    .min((width - side).max(0.0));
                let z0 = (cz - (side / 2.0).trunc())
                    .max(0.0)
                    .min((depth - side).max(0.0));
                let watch = Some([
                    x0 as i32,
                    z0 as i32,
                    width.min(x0 + side) as i32,
                    depth.min(z0 + side) as i32,
                ]);
                world.set_view(watch.or(region));
                world.set_watch(watch);
            }
        }
        if watch_side == "all" {
            world.set_view(None);
            world.set_watch(None);
        }
        // Ten ticks a step while ten are left (speed 3), then one (speed 1): the same ticks, fewer calls.
        let t0 = Instant::now();
        let mut speed = -1i32;
        while tick < target {
            let want = if target - tick >= 10 { 3 } else { 1 };
            if want != speed {
                speed = want;
                apply(
                    &mut world,
                    &format!(r#"{{"type":"setSpeed","speed":{speed}}}"#),
                )?;
            }
            tick += u64::from(world.start_step());
        }
        apply(&mut world, r#"{"type":"setSpeed","speed":0}"#)?;
        let text = world.save_json();
        let at = serde_json::from_str::<Value>(&text).map_err(|e| e.to_string())?["tick"]
            .as_u64()
            .unwrap_or(0);
        if at != target {
            return stop(format!("ran to tick {at}, not {target}"));
        }
        let (day, minute) = clock_of(&world);
        std::fs::write(&file, &text).map_err(|e| e.to_string())?;
        save = Some(text);
        meta = json!({"key": key, "tick": target, "day": day, "minute": minute, "from": from, "made": made, "simSeed": sim_seed, "watch": watch_side, "ticksRun": target - save0["tick"].as_u64().unwrap_or(0), "ms": (t0.elapsed().as_secs_f64() * 1000.0).round(), "makeMs": made_in.round()});
        std::fs::write(
            &meta_file,
            serde_json::to_string_pretty(&meta).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
    } else {
        meta =
            serde_json::from_str(&std::fs::read_to_string(&meta_file).map_err(|e| e.to_string())?)
                .map_err(|e| e.to_string())?;
    }
    let name = args.flag("name");
    if let Some(name) = name {
        if name.is_empty()
            || !name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.' || c == '-')
        {
            return stop("--name: letters, digits, dots and dashes only");
        }
        let text = match save {
            Some(s) => s,
            None => std::fs::read_to_string(&file).map_err(|e| e.to_string())?,
        };
        std::fs::create_dir_all(root.join("debug-states")).map_err(|e| e.to_string())?;
        std::fs::write(
            root.join("debug-states").join(format!("{name}.json")),
            &text,
        )
        .map_err(|e| e.to_string())?;
        if args.has("bench") {
            let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
            gz.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
            std::fs::write(
                root.join("web/public/bench")
                    .join(format!("{name}.json.gz")),
                gz.finish().map_err(|e| e.to_string())?,
            )
            .map_err(|e| e.to_string())?;
        }
    }
    if !meta["made"].is_null() {
        eprintln!("state: {}", meta["made"]);
    }
    println!(
        "state: {} tick {} day {} minute {} {} {}{}",
        file.display(),
        meta["tick"],
        meta["day"].as_f64().unwrap_or(0.0),
        meta["minute"].as_f64().unwrap_or(0.0).round(),
        if cached { "cached" } else { "made" },
        started.elapsed().as_secs_f64().mul_add(1000.0, 0.0).round(),
        name.map_or(String::new(), |n| format!(" name {n}"))
    );
    Ok(())
}
