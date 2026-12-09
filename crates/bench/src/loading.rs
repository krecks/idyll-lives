//! `webbench loading`: the waits a player has before playing, in a new browser context per run (a first visit).
//! By default a visit Continues the village bench save (imported through Load game first): `boot` (the page to its
//! main menu drawn) and `entry` (Continue to the game up). `--newgame` goes through New game's five steps instead:
//! `world` (step 1's land made), `layout` (step 2's streets), `town` (step 3's town), `inView`/`portraits` (step 4's
//! portraits in view, and all), `home` (a household's Play to step 5's way on), `entry` (Move in to the game up). The
//! page's `Math.random` is seeded (`--seed`, New game's dice by `?random=`): the same world every run and build.
//!
//!   --runs 3  --again (a second visit in the same context)  --back (then back to the menu and in again: `back`,
//!   `continue`, `again`, the long tasks after each, the heap)  --seed 7  --world <place> --options k=v,…
//!   --code <world code>  --household 0  --newgame  --thread main  --shots  --headed
//!   --port 5222 | --url <u>  --out <dir> (default bench-results/loading-<time>/)

use crate::browser::{self, Args, Res, cdp, eval, median, sleep, wait, within};
use chromiumoxide::page::Page;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// The most a visit (or `--back`'s way out and in) may take, its own waits' limits and the pauses between them
/// included: past it the run fails (and is tried again) instead of hanging.
const VISIT_SECS: u64 = 900;

const MENU: &str = "!!document.querySelector('.menu') && !!document.querySelector('.backdrop') && !document.querySelector('#boot') && !document.querySelector('.loading')";
const IN_GAME: &str =
    "!!document.querySelector('.hud-root') && !document.querySelector('.loading')";
/// The page's long tasks (start, ms), from its first script on.
const LONG_TASKS: &str = "window.__longTasks = []; new PerformanceObserver((l) => l.getEntries().forEach((e) => window.__longTasks.push({ start: e.startTime, ms: e.duration }))).observe({ type: 'longtask', buffered: true });";

struct Run<'a> {
    args: &'a Args,
    base: String,
    opt: String,
    save: &'a Path,
    out: &'a Path,
    shot: String,
}

/// A task stopped when this is dropped (a visit that fails stops polling its page too).
struct Abort(tokio::task::JoinHandle<()>);

impl Drop for Abort {
    fn drop(&mut self) {
        self.0.abort();
    }
}

async fn now(page: &Page) -> Res<f64> {
    Ok(eval(page, "performance.now()")
        .await?
        .as_f64()
        .unwrap_or(0.0))
}

/// Until a button named `name` (a pattern) is there and enabled: its step's world made.
async fn enabled(page: &Page, name: &str) -> Res<()> {
    wait(
        page,
        &format!("!!({})", browser::find("button", Some(name))),
        120_000,
        100,
    )
    .await
    .map(|_| ())
}

impl Run<'_> {
    fn url(&self, newgame: bool) -> String {
        let a = self.args;
        let mut q = vec![browser::opt_query(&self.opt)];
        if newgame {
            let (world, options) = browser::world(a);
            q.extend([
                "profile".to_string(),
                format!("random={}", a.flag("seed", "7")),
            ]);
            q.extend(world.map(|w| format!("world={w}")));
            q.extend((!options.is_empty()).then(|| format!("options={options}")));
            q.extend(a.opt("code").map(|c| format!("code={c}")));
            q.extend((a.flag("thread", "worker") == "main").then(|| "thread=main".to_string()));
        }
        format!("{}/?{}", self.base, q.join("&"))
    }

    /// One visit by Continue: boot to the menu, the save imported, Continue to the game.
    async fn by_continue(&self, page: &Page) -> Res<Map<String, Value>> {
        browser::goto(page, &self.url(false)).await?;
        wait(page, MENU, 180_000, 100).await?;
        let boot = now(page).await?;
        sleep(1500).await;
        if !browser::truthy(&eval(page, "!!document.querySelector('button.continue')").await?) {
            browser::import_save(page, self.save, 60_000).await?;
        }
        let pressed = now(page).await?;
        browser::click(page, "document.querySelector('button.continue')", 60_000).await?;
        wait(page, IN_GAME, 180_000, 100).await?;
        let entered = now(page).await?;
        self.picture(page, "game").await?;
        let marks = json!({ "boot": boot, "pressed": pressed, "entered": entered });
        let mut v = Map::new();
        v.insert("boot".into(), json!(boot));
        v.insert("entry".into(), json!(entered - pressed));
        v.insert("report".into(), json!({ "entries": [], "marks": marks }));
        v.insert("marks".into(), marks);
        Ok(v)
    }

    /// One visit through New game's five steps, the page's spans kept as they come (it keeps its last 500).
    async fn new_game(&self, page: &Page) -> Res<Map<String, Value>> {
        let spans: Arc<Mutex<BTreeMap<String, Value>>> = Arc::default();
        let (p, s) = (page.clone(), spans.clone());
        let keep = Abort(tokio::spawn(async move {
            loop {
                if let Ok(r) = eval(
                    &p,
                    "(async () => (await window.__perfReport?.())?.entries ?? [])()",
                )
                .await
                {
                    for e in r.as_array().into_iter().flatten() {
                        s.lock()
                            .expect("spans")
                            .insert(format!("{}@{}", e["name"], e["start"]), e.clone());
                    }
                }
                sleep(1000).await;
            }
        }));
        browser::goto(page, &self.url(true)).await?;
        wait(page, MENU, 180_000, 100).await?;
        let boot = now(page).await?;
        sleep(1500).await;
        let mut m = BTreeMap::new();
        m.insert("newGame", now(page).await?);
        browser::click(
            page,
            &browser::find("button,[role=button]", Some("^New game$")),
            60_000,
        )
        .await?;
        for (from, to, name) in [
            ("made", "proposePressed", "Lay out the streets"),
            ("proposed", "layPressed", "Build the town"),
            ("laid", "opened", "Choose a household"),
        ] {
            enabled(page, name).await?;
            m.insert(from, now(page).await?);
            sleep(500).await;
            m.insert(to, now(page).await?);
            browser::click(page, &browser::find("button", Some(name)), 60_000).await?;
        }
        // (The faces in view first: the cards that show without scrolling.)
        wait(page, "(() => { const list = document.querySelector('.offer .cards'); const faces = [...document.querySelectorAll('.offer .face')]; if (!list || !faces.length) return false; const b = list.getBoundingClientRect(); const seen = faces.filter((f) => { const r = f.getBoundingClientRect(); return r.bottom > b.top && r.top < b.bottom; }); return seen.length > 0 && seen.every((f) => f.querySelector('img')); })()", 120_000, 50).await?;
        m.insert("inView", now(page).await?);
        wait(page, "(() => { const f = document.querySelectorAll('.offer .face'); return f.length > 0 && [...f].every((x) => x.querySelector('img')); })()", 120_000, 50).await?;
        m.insert("shown", now(page).await?);
        let faces = eval(page, "document.querySelectorAll('.offer .face').length").await?;
        sleep(500).await;
        let to_home = now(page).await?;
        let pick = self.args.num("household", 0.0) as usize;
        browser::click(page, &format!("(() => {{ const p = document.querySelectorAll('.offer .card[data-home] .go'); return p[Math.min({pick}, p.length - 1)]; }})()"), 60_000).await?;
        // (Step 5's way on: "Move in", or "Play the …s" for a household of the town's staying in its home.)
        wait(
            page,
            "!!document.querySelector('.btn.move-in:not(:disabled)')",
            120_000,
            100,
        )
        .await?;
        let home = now(page).await? - to_home;
        sleep(500).await;
        self.picture(page, "step5").await?;
        m.insert("pressed", now(page).await?);
        browser::click(page, "document.querySelector('.btn.move-in')", 60_000).await?;
        // (Fewer beds than sleepers: step 5 asks first, and is answered.)
        let asked = browser::find("button", Some("^Move in anyway$"));
        wait(page, &format!("!!({asked}) || ({IN_GAME})"), 180_000, 100).await?;
        if browser::truthy(&eval(page, &format!("!!({asked})")).await?) {
            browser::click(page, &asked, 10_000).await?;
        }
        wait(page, IN_GAME, 180_000, 100).await?;
        m.insert("entered", now(page).await?);
        // (Where the camera opens the game, before it starts watching on its own 2.5 s on.)
        let camera = eval(page, "(async () => (await window.__camera?.()) ?? null)()")
            .await
            .unwrap_or(Value::Null);
        self.picture(page, "game").await?;
        let people = eval(page, "(async () => { const s = (await window.__osw?.sims?.()) ?? []; return { residents: s.length, homes: new Set(s.map((x) => x.plot)).size }; })()").await?;
        drop(keep);
        let d = |a: &str, b: &str| m[b] - m[a];
        let mut v = Map::new();
        for (k, x) in [
            ("boot", boot),
            ("world", d("newGame", "made")),
            ("layout", d("proposePressed", "proposed")),
            ("town", d("layPressed", "laid")),
            ("inView", d("opened", "inView")),
            ("portraits", d("opened", "shown")),
            ("home", home),
            ("entry", d("pressed", "entered")),
        ] {
            v.insert(k.into(), json!(x));
        }
        v.insert("faces".into(), faces);
        v.insert("camera".into(), camera);
        v.extend(people.as_object().cloned().unwrap_or_default());
        let mut entries: Vec<Value> = spans.lock().expect("spans").values().cloned().collect();
        entries.sort_by(|a, b| {
            a["start"]
                .as_f64()
                .unwrap_or(0.0)
                .total_cmp(&b["start"].as_f64().unwrap_or(0.0))
        });
        v.insert("report".into(), json!({ "entries": entries, "marks": m }));
        v.insert("marks".into(), json!(m));
        Ok(v)
    }

    async fn picture(&self, page: &Page, what: &str) -> Res<()> {
        if self.args.has("shots") {
            sleep(if what == "game" { 3000 } else { 0 }).await;
            browser::screenshot(page, &self.out.join(format!("{what}-{}.png", self.shot))).await?;
        }
        Ok(())
    }

    /// `--back`: from the game to the menu and in again, ms each, and the long tasks after each.
    async fn back_and_in(&self, page: &Page, v: &mut Map<String, Value>) -> Res<()> {
        let long = |from: f64, to: f64| {
            format!(
                "window.__longTasks.filter((t) => t.start >= {from} && t.start < {to}).map((t) => Math.round(t.ms))"
            )
        };
        let leave = async |choice: &str| -> Res<(f64, Value)> {
            // (The pause menu slides in: its buttons' boxes move until the slide ends.)
            browser::key(page, "Escape").await?;
            sleep(400).await;
            browser::click(
                page,
                &browser::find("button,[role=button]", Some("^Quit to main menu$")),
                60_000,
            )
            .await?;
            sleep(400).await;
            browser::click(
                page,
                &browser::find("button,[role=button]", Some(&format!("^{choice}$"))),
                60_000,
            )
            .await?;
            wait(
                page,
                "!!document.querySelector('.menu') && !document.querySelector('.pause')",
                60_000,
                20,
            )
            .await?;
            let menu = now(page).await?;
            wait(
                page,
                "!!document.querySelector('.menu .backdrop, .backdrop')",
                60_000,
                20,
            )
            .await?;
            let live = now(page).await?;
            Ok((live - menu, eval(page, &long(menu, live + 500.0)).await?))
        };
        let entered = v["marks"]["entered"].as_f64().unwrap_or(0.0);
        sleep(5000).await;
        v.insert(
            "entryLong".into(),
            eval(page, &long(entered, entered + 5000.0)).await?,
        );
        let (back, back_long) = leave("Save and quit").await?;
        // (The latest save prepared behind the menu meanwhile: Continue as a player finds it.)
        sleep(15_000).await;
        let pressed = now(page).await?;
        browser::click(page, "document.querySelector('button.continue')", 60_000).await?;
        wait(page, IN_GAME, 180_000, 100).await?;
        let continued = now(page).await?;
        sleep(5000).await;
        v.insert(
            "continueLong".into(),
            eval(page, &long(continued, continued + 5000.0)).await?,
        );
        for _ in 0..3 {
            cdp(page, "HeapProfiler.collectGarbage", json!({})).await?;
        }
        let heap = cdp(page, "Runtime.getHeapUsage", json!({})).await?;
        let (again, again_long) = leave("Quit without saving").await?;
        for (k, x) in [
            ("back", json!(back)),
            ("backLong", back_long),
            ("continue", json!(continued - pressed)),
            (
                "heapMB",
                json!(heap["usedSize"].as_f64().unwrap_or(0.0) / 1048576.0),
            ),
            (
                "buffersMB",
                json!(heap["backingStorageSize"].as_f64().unwrap_or(0.0) / 1048576.0),
            ),
            ("again", json!(again)),
            ("againLong", again_long),
        ] {
            v.insert(k.into(), x);
        }
        Ok(())
    }
}

pub async fn main(args: Args) -> Res<()> {
    let runs = args.num("runs", 3.0) as usize;
    let seed = args.num("seed", 7.0) as i64;
    let (newgame, again, back) = (args.has("newgame"), args.has("again"), args.has("back"));
    let out = browser::out_dir(&args, "loading-");
    let server = browser::server(args.opt("url"), args.num("port", 5222.0) as u16, None).await?;
    let save = browser::village_save(&out);
    // (The world's flags as the page's URL has them; `random=`, `opt=` and `thread=` aside.)
    let (world, options) = browser::world(&args);
    let query = std::iter::once("profile".to_string())
        .chain(world.map(|w| format!("world={w}")))
        .chain((!options.is_empty()).then(|| format!("options={options}")))
        .chain(args.opt("code").map(|c| format!("code={c}")))
        .collect::<Vec<_>>()
        .join("&");
    let mut run = Run {
        args: &args,
        base: server.url.clone(),
        opt: browser::asset_server(),
        save: &save,
        out: &out,
        shot: String::new(),
    };
    let chrome = browser::launch(browser::Launch {
        headless: !args.has("headed"),
        throughput: false,
        profile: None,
        size: (1920, 1080),
    })
    .await?;
    let mut results: Vec<(String, Map<String, Value>)> = Vec::new();
    let (mut r, mut retried) = (0, 0);
    while r < runs {
        let opened = within(120, "a new browser context and page", async {
            let context = chrome.context().await?;
            let page = chrome.page(Some(context.clone())).await?;
            for js in [
                browser::settings_script(""),
                browser::seeded(seed),
                LONG_TASKS.to_string(),
            ] {
                browser::init(&page, &js).await?;
            }
            Ok((
                context,
                page.clone(),
                browser::page_log(&page, false).await?,
            ))
        })
        .await;
        let (context, page, log) = match opened {
            Ok(p) => p,
            Err(e) => {
                chrome.close().await;
                return Err(format!("run {}: {e}", r + 1));
            }
        };
        let mut visits = Vec::new();
        let mut failed = None;
        for (i, label) in ["first", "again"]
            .into_iter()
            .enumerate()
            .take(if again { 2 } else { 1 })
        {
            run.shot = format!("webgpu-{}{}", r + 1, if i == 1 { "-again" } else { "" });
            let what = format!("run {}'s {label} visit", r + 1);
            let visit = async {
                if newgame {
                    run.new_game(&page).await
                } else {
                    run.by_continue(&page).await
                }
            };
            let mut v = match within(VISIT_SECS, &what, visit).await {
                Ok(v) => v,
                Err(e) => {
                    failed = Some(e);
                    break;
                }
            };
            let what = format!("run {}'s way back and in", r + 1);
            if back && let Err(e) = within(VISIT_SECS, &what, run.back_and_in(&page, &mut v)).await
            {
                failed = Some(e);
                break;
            }
            visits.push((label.to_string(), v));
        }
        if let Some(e) = browser::errors_since(&log, 0) {
            eprintln!("  page: {e}");
        }
        // (A context that won't close is left to the browser's own close.)
        if tokio::time::timeout(Duration::from_secs(30), chrome.close_context(context))
            .await
            .is_err()
        {
            eprintln!("  run {}: its browser context did not close in 30 s", r + 1);
        }
        if let Some(e) = failed {
            // (Headless Chromium's page sometimes crashes on a load with others running: that run again, twice at most.)
            if retried >= 2 {
                chrome.close().await;
                return Err(e);
            }
            retried += 1;
            eprintln!("  run {} failed ({e}): again", r + 1);
            continue;
        }
        for (label, v) in visits {
            let n = |k: &str| v[k].as_f64().unwrap_or(f64::NAN);
            let total = v["marks"]["entered"].as_f64().unwrap_or(f64::NAN);
            if newgame {
                println!(
                    "run {} ({label}): total {total:.0} ms · boot {:.0} ms · land {:.0} ms · layout {:.0} ms · town {:.0} ms · step-4 portraits in view {:.0} ms, all {:.0} ms ({}) · step 5 {:.0} ms · entry {:.0} ms · {} residents in {} homes",
                    r + 1,
                    n("boot"),
                    n("world"),
                    n("layout"),
                    n("town"),
                    n("inView"),
                    n("portraits"),
                    v["faces"],
                    n("home"),
                    n("entry"),
                    v["residents"],
                    v["homes"]
                );
            } else {
                println!(
                    "run {} ({label}): total {total:.0} ms · boot {:.0} ms · Continue to the game {:.0} ms",
                    r + 1,
                    n("boot"),
                    n("entry")
                );
            }
            if back {
                let tasks = |k: &str| {
                    let xs: Vec<f64> = v[k]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_f64)
                        .collect();
                    if xs.is_empty() {
                        "no long tasks".to_string()
                    } else {
                        format!(
                            "{} long (max {} ms)",
                            xs.len(),
                            xs.iter().copied().fold(0.0, f64::max)
                        )
                    }
                };
                println!(
                    "  after entry {} · back {:.0} ms, {} · continue {:.0} ms, then {} · heap {:.0} MB, buffers {:.0} MB · again {:.0} ms, {}",
                    tasks("entryLong"),
                    n("back"),
                    tasks("backLong"),
                    n("continue"),
                    tasks("continueLong"),
                    n("heapMB"),
                    n("buffersMB"),
                    n("again"),
                    tasks("againLong")
                );
            }
            let mut file = v.clone();
            file.insert("seed".into(), json!(seed));
            file.insert("query".into(), json!(query));
            browser::write(
                &out.join(format!("run{}-{label}.json", r + 1)),
                browser::pretty(&Value::Object(file)),
            );
            results.push((label, v));
        }
        r += 1;
    }
    chrome.close().await;
    let md = report(&results, runs, seed, back);
    browser::write(&out.join("report.md"), &md);
    println!("\n{md}\nwritten to {}", out.display());
    Ok(())
}

/// Medians over the runs, per visit: each moment, then the page's spans (`--newgame`).
fn report(results: &[(String, Map<String, Value>)], runs: usize, seed: i64, back: bool) -> String {
    let mut md = vec![
        format!("# Loading: {runs} runs, webgpu, seed {seed}"),
        String::new(),
    ];
    let fmt = |xs: &[f64]| {
        xs.iter()
            .map(|x| format!("{x:.0}"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    for label in ["first", "again"] {
        let list: Vec<&Map<String, Value>> = results
            .iter()
            .filter(|r| r.0 == label)
            .map(|r| &r.1)
            .collect();
        if list.is_empty() {
            continue;
        }
        md.extend([
            format!(
                "## {} visit",
                if label == "first" { "First" } else { "Second" }
            ),
            String::new(),
            "| moment | median ms | runs |".into(),
            "|---|---|---|".into(),
        ]);
        let total: Vec<f64> = list
            .iter()
            .map(|v| v["marks"]["entered"].as_f64().unwrap_or(f64::NAN))
            .collect();
        md.push(format!(
            "| total (page load → game up) | {:.0} | {} |",
            median(&total).unwrap_or(f64::NAN),
            fmt(&total)
        ));
        let mut keys = vec![
            "boot",
            "world",
            "layout",
            "town",
            "inView",
            "portraits",
            "home",
            "entry",
            "residents",
            "homes",
        ];
        if back {
            keys.extend(["back", "continue", "heapMB", "buffersMB", "again"]);
        }
        for k in keys {
            let xs: Vec<f64> = list
                .iter()
                .filter_map(|v| v.get(k).and_then(Value::as_f64))
                .collect();
            if xs.len() == list.len() {
                md.push(format!(
                    "| {k} | {:.0} | {} |",
                    median(&xs).unwrap_or(f64::NAN),
                    fmt(&xs)
                ));
            }
        }
        if back {
            for k in ["entryLong", "backLong", "continueLong", "againLong"] {
                let xs: Vec<f64> = list
                    .iter()
                    .map(|v| {
                        v[k].as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(Value::as_f64)
                            .fold(0.0, f64::max)
                    })
                    .collect();
                md.push(format!(
                    "| {k} (longest) | {:.0} | {} |",
                    median(&xs).unwrap_or(0.0),
                    fmt(&xs)
                ));
            }
        }
        // The page's spans by name (the warm-up's lots as one), each run's summed, the median over the runs.
        let named = |n: &str| {
            if n.starts_with("warm: lot ") {
                "warm: lots".to_string()
            } else {
                n.to_string()
            }
        };
        let mut names: Vec<String> = Vec::new();
        for v in &list {
            for e in v
                .get("report")
                .and_then(|r| r.get("entries"))
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                let n = named(e["name"].as_str().unwrap_or(""));
                if !names.contains(&n) {
                    names.push(n);
                }
            }
        }
        md.extend([
            String::new(),
            "| span | median ms (summed) | count |".into(),
            "|---|---|---|".into(),
        ]);
        let shown = [
            "boot",
            "session",
            "host",
            "warm",
            "portraits",
            "preview",
            "studio",
            "menu: showTown",
            "menu: still",
            "render: nature",
        ];
        for name in names
            .iter()
            .filter(|n| shown.iter().any(|s| n.starts_with(s)))
        {
            let per: Vec<Vec<f64>> = list
                .iter()
                .map(|v| {
                    v.get("report")
                        .and_then(|r| r.get("entries"))
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                        .filter(|e| named(e["name"].as_str().unwrap_or("")) == *name)
                        .map(|e| e["ms"].as_f64().unwrap_or(0.0))
                        .collect()
                })
                .collect();
            let ms =
                median(&per.iter().map(|es| es.iter().sum()).collect::<Vec<f64>>()).unwrap_or(0.0);
            if ms >= 5.0 {
                md.push(format!(
                    "| {name} | {ms:.0} | {} |",
                    median(&per.iter().map(|es| es.len() as f64).collect::<Vec<_>>())
                        .unwrap_or(0.0)
                ));
            }
        }
        md.push(String::new());
    }
    md.join("\n")
}
