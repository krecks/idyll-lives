//! `webbench render`: the rendering benchmark (`crates/client/app/src/bench`) over a matrix. Opens `/?bench=<scene>`
//! in Chromium on the real GPU at 1920×1080, device pixel ratio 1, once per preset × scenario × CPU slow-down ×
//! diagnostic, and writes `results.json` and `results.md` (medians when `--runs` > 1) to `bench-results/<time>/`.
//!
//!   --port 5221 | --url <u>   --prod [dir] (a `cargo site --bench` build, default web/.site)   --scene village
//!   --presets low,medium,high  --scenarios orbit-day,orbit-night,dusk,build,wide (`SCENARIOS`)  --throttle 1,3
//!   --diags none,noshadows ('+' joins several)  --res 1  --secs 20 --warmup 5 --runs 1  --throughput  --hud 0|1
//!   --world <place> --options k=v,…  --extra 'k=v&k=v'  --out <dir>  --table <results.json>  --headless/--headed
//!   --left 2600 (where a window goes)  --fresh (nothing kept between pages)
//! Pictures:
//!   --shots <dir> [--poses orbit-day-0,…|play|day|close|ref|sky|water|town] [--census] [--reload-per-pose]
//!   --shots <dir> --pages [gallery-objects,…]   the dev pages (`PAGES`), held still
//!   --looks <dir> [--pages …] [--poses …]       each once per look (soft, classic), the pairs tiled (`cargo shots sheet`)
//!   --compare <dirA> <dirB> [--out <diffs>]     `cargo shots compare`
//!   --mirror-scene                              web/public/bench/mirror.json.gz: the village with a standing mirror
//!   --jobs <file.json>                          a JSON list of command lines, one server and browser per kind

use crate::browser::{self, Args, Chrome, Res, Server, eval, median, sleep, wait};
use chromiumoxide::page::Page;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Instant;

const SCENARIOS: &[(&str, &str)] = &[
    ("orbit-day", "cam=orbit&hour=13"),
    ("orbit-night", "cam=orbit&hour=21"),
    ("dusk", "cam=dusk"),
    ("build", "cam=build&hour=13"),
    ("wide", "cam=wide&hour=13"),
    // A loop over the town at 12 m/s: the street streaming and the focus lot changing as it goes.
    ("roam", "cam=roam&hour=13"),
    // The home lot's mirror on screen all the time, the walls up.
    ("mirror-day", "cam=mirror&hour=13"),
    ("mirror-night", "cam=mirror&hour=21"),
    ("mirror-still", "cam=mirror-still&hour=13"),
    // From the home out to 900 m and back in, once in 60 s, in a Big world (`own`).
    ("town-zoom", "cam=zoom&hour=13"),
    // The menus' town held from the main menu's angle.
    ("town-day", "cam=town&hour=16.5"),
];

/// A scenario's own scene and seconds, unless the command line gives them.
fn own(scenario: &str) -> Option<(&'static str, f64)> {
    (scenario == "town-zoom").then_some(("bigworld", 60.0))
}

/// Screenshot poses: along the paths (seconds), by day and by night. The town set's are made in `poses()`.
const POSES: &[(&str, &str)] = &[
    ("orbit-day-0", "cam=orbit&hour=13&at=0"),
    ("orbit-day-10", "cam=orbit&hour=13&at=10"),
    ("orbit-day-20", "cam=orbit&hour=13&at=20"),
    ("orbit-day-30", "cam=orbit&hour=13&at=30"),
    ("orbit-night-0", "cam=orbit&hour=21&at=0"),
    ("orbit-night-20", "cam=orbit&hour=21&at=20"),
    ("wide-day-0", "cam=wide&hour=13&at=0"),
    ("wide-night-45", "cam=wide&hour=21&at=45"),
    ("build-day-0", "cam=build&hour=13&at=0"),
    // The home lot's mirror in the middle of the view, the walls up: the swing's middle and its far end.
    ("mirror-day-0", "cam=mirror&hour=13&at=0"),
    ("mirror-day-15", "cam=mirror&hour=13&at=15"),
    ("mirror-night-0", "cam=mirror&hour=21&at=0"),
    // The play set: the home lot as a game opens on it (24 m, beta 0.86), the sun behind the camera and ahead of
    // it, at dusk and by night; the walls up; from across its street; the menus' town.
    ("play-day", "cam=orbit&hour=13&at=0&beta=0.86"),
    ("play-day-b", "cam=orbit&hour=13&at=20&beta=0.86"),
    ("play-dusk", "cam=orbit&hour=19&at=0&beta=0.86"),
    ("play-night", "cam=orbit&hour=21&at=0&beta=0.86"),
    ("up-day", "cam=orbit&hour=13&at=0&beta=0.86&walls=up"),
    ("up-dusk", "cam=orbit&hour=19&at=0&beta=0.86&walls=up"),
    ("up-night", "cam=orbit&hour=21&at=0&beta=0.86&walls=up"),
    ("down-day", "cam=orbit&hour=13&at=0&beta=0.86&walls=down"),
    ("street-day", "cam=street&hour=13&walls=up"),
    ("street-night", "cam=street&hour=21&walls=up"),
    ("town-day", "cam=town&hour=16.5"),
    // The day set: three homes in the morning, at midday and in the late afternoon (`east` a fuller house with
    // shrubs, a hedge and trees; `north` a fenced lot with its drive and a neighbour's house whole).
    ("day-home-9", "cam=orbit&hour=9.5&at=0&beta=0.86"),
    ("day-home-13", "cam=orbit&hour=13&at=0&beta=0.86"),
    ("day-home-16", "cam=orbit&hour=16.5&at=0&beta=0.86"),
    ("day-back-13", "cam=orbit&hour=13&at=20&beta=0.86"),
    // A blackbird on the hedge of the lot south-west of the home: the garden birds.
    (
        "birds-day",
        "cam=orbit&hour=13&at=10&beta=0.86&radius=12&tx=-16&tz=24",
    ),
    // The village's lit junctions south of the home: the traffic lights and the pedestrians' heads near.
    (
        "signals-day",
        "cam=orbit&hour=13&at=0&beta=0.86&radius=30&tx=-40&tz=195",
    ),
    (
        "signals-night",
        "cam=orbit&hour=21&at=0&beta=0.86&radius=30&tx=-40&tz=195",
    ),
    (
        "signals-night-b",
        "cam=orbit&hour=21&at=20&beta=0.86&radius=30&tx=-40&tz=195",
    ),
    ("day-east-9", "cam=orbit&hour=9.5&at=0&beta=0.86&tx=34"),
    ("day-east-13", "cam=orbit&hour=13&at=0&beta=0.86&tx=34"),
    ("day-east-16", "cam=orbit&hour=16.5&at=0&beta=0.86&tx=34"),
    ("day-north-13", "cam=orbit&hour=13&at=0&beta=0.86&tz=-34"),
    ("day-north-16", "cam=orbit&hour=16.5&at=0&beta=0.86&tz=-34"),
    // The close set: zoomed all the way in (6 m, a pixel 4 mm: a finish's texture, a bevel, a cushion's shape).
    (
        "close-day",
        "cam=orbit&hour=13&at=0&beta=0.86&radius=6&tx=4&tz=2",
    ),
    (
        "close-day-b",
        "cam=orbit&hour=13&at=20&beta=0.86&radius=6&tx=4&tz=2",
    ),
    (
        "close-dusk",
        "cam=orbit&hour=19&at=0&beta=0.86&radius=6&tx=4&tz=2",
    ),
    (
        "close-night",
        "cam=orbit&hour=21&at=0&beta=0.86&radius=6&tx=4&tz=2",
    ),
    (
        "close-east-day",
        "cam=orbit&hour=13&at=0&beta=0.86&radius=6&tx=34",
    ),
    (
        "close-east-night",
        "cam=orbit&hour=21&at=0&beta=0.86&radius=6&tx=34",
    ),
    (
        "garden-night",
        "cam=orbit&hour=21&at=0&beta=0.86&radius=14&tz=5",
    ),
    // The reference set: the home lot at 8 hours, what the lit core is matched to.
    ("ref-8", "cam=orbit&hour=8&at=0&beta=0.86"),
    ("ref-8-b", "cam=orbit&hour=8&at=20&beta=0.86"),
    ("ref-8-up", "cam=orbit&hour=8&at=0&beta=0.86&walls=up"),
    // The sky set: the play camera at its lowest (beta 1.35, the game's limit), the sky over the street.
    ("sky-day", "cam=orbit&hour=13&at=0&beta=1.35"),
    ("sky-dusk", "cam=orbit&hour=19&at=0&beta=1.35"),
    ("sky-dusk-b", "cam=orbit&hour=19&at=20&beta=1.35"),
    ("sky-night", "cam=orbit&hour=21&at=0&beta=1.35"),
    // The water set: the village's lake 230 m from the home, over its near shore and low over it.
    (
        "water-day",
        "cam=orbit&hour=13&at=0&beta=1.0&radius=70&tx=125&tz=170",
    ),
    (
        "water-dusk",
        "cam=orbit&hour=19&at=0&beta=1.0&radius=70&tx=125&tz=170",
    ),
    (
        "water-low",
        "cam=orbit&hour=13&at=20&beta=1.25&radius=30&tx=125&tz=180",
    ),
    ("water-sky", "cam=orbit&hour=13&at=0&beta=1.35&radius=24"),
];

const SETS: &[(&str, &[&str])] = &[
    (
        "play",
        &[
            "play-day",
            "play-day-b",
            "play-dusk",
            "play-night",
            "up-day",
            "up-dusk",
            "up-night",
            "wide-day-0",
            "wide-night-45",
            "street-day",
            "street-night",
            "town-day",
        ],
    ),
    (
        "day",
        &[
            "day-home-9",
            "day-home-13",
            "day-home-16",
            "day-back-13",
            "day-east-9",
            "day-east-13",
            "day-east-16",
            "day-north-13",
            "day-north-16",
            "up-day",
        ],
    ),
    (
        "close",
        &[
            "close-day",
            "close-day-b",
            "close-dusk",
            "close-night",
            "close-east-day",
            "close-east-night",
            "garden-night",
        ],
    ),
    ("ref", &["ref-8", "ref-8-b", "ref-8-up"]),
    ("sky", &["sky-day", "sky-dusk", "sky-dusk-b", "sky-night"]),
    ("water", &["water-day", "water-dusk", "water-low"]),
];

/// The town set's hours: each pose in the game's `town-<day|dusk|night>` scene, interface and all.
const TOWN_HOURS: &[(&str, f64)] = &[("day", 13.0), ("dusk", 19.5), ("night", 23.0)];

/// Every pose by name: `POSES` and the town view over the centre and the home from 150, 400 and 900 m (783 m over the
/// centre too, not in the town set).
fn poses() -> Vec<(String, String)> {
    let mut all: Vec<(String, String)> = POSES
        .iter()
        .map(|(n, q)| (n.to_string(), q.to_string()))
        .collect();
    for (over, radius) in [
        ("centre", 150),
        ("centre", 400),
        ("centre", 900),
        ("home", 150),
        ("home", 400),
        ("home", 900),
        ("centre", 783),
    ] {
        for (name, hour) in TOWN_HOURS {
            all.push((
                format!("town-{over}-{radius}-{name}"),
                format!("cam=over&over={over}&radius={radius}&hour={hour}"),
            ));
        }
    }
    all
}

fn town_set(name: &str) -> bool {
    name.starts_with("town-") && name != "town-day" && !name.contains("-783-")
}

/// The dev pages for `--pages`, each held still: `/?gallery=1&…` or `/?dev=<page>&…`.
const PAGES: &[(&str, &str, &str)] = &[
    (
        "gallery-objects",
        "gallery",
        "keys=model.sofa,model.armchair,model.bedDouble,model.fridge,model.bathtub,model.bookcaseTall,model.wardrobe,model.toilet,model.mirror,model.tableLamp&scale=adult&still",
    ),
    ("gallery-nature", "gallery", "still"),
    (
        "gallery-furniture",
        "gallery",
        "keys=model.sofa,model.armchair,model.fridge,model.bedDouble,model.bathtub,model.bookcaseTall&cols=3&labels=0&still",
    ),
    (
        "gallery-trees",
        "gallery",
        "keys=model.tree,model.tree.maple,model.tree.birch,model.pine,model.bush,model.hedge&cols=3&labels=0&still",
    ),
    (
        "gallery-broadleaves",
        "gallery",
        "keys=model.tree,model.tree.maple,model.tree.birch,model.tree.blossom,model.tree.fruit,model.tree.japaneseMaple,model.tree.magnolia,model.tree.willow,model.garden.lemonTree&cols=3&labels=0&still",
    ),
    (
        "gallery-soft",
        "gallery",
        "keys=model.sofa,model.sofaThree,model.armchairWingback,model.armchairLeather,model.bedDouble,model.bedKing&cols=3&labels=0&still",
    ),
    (
        "gallery-drape",
        "gallery",
        "keys=model.curtains,model.towelRail,model.towelStack,model.beanBag,model.floorCushion,model.bedCanopy&cols=3&labels=0&still",
    ),
    (
        "gallery-wood",
        "gallery",
        "keys=model.diningTable,model.chairWindsor,model.bookcaseTall,model.dresser,model.deskWriting,model.chinaCabinet&cols=3&labels=0&still",
    ),
    (
        "gallery-plain",
        "gallery",
        "keys=model.fridge,model.laundryWasher,model.wallOven,model.wardrobe,model.bathtub,model.toilet&cols=3&labels=0&still",
    ),
    (
        "gallery-shrubs",
        "gallery",
        "keys=model.bush,model.bush.flowering,model.bush.small,model.hedge,model.garden.hedge,model.garden.topiaryCone&cols=3&labels=0&still",
    ),
    (
        "gallery-conifers",
        "gallery",
        "keys=model.pine,model.spruce,model.cypress&cols=3&labels=0&still",
    ),
    (
        "clips",
        "clips",
        "keys=model.fridge,model.sofa,model.wardrobe,model.shower&t=0.6",
    ),
    ("characters", "characters", "manual"),
    ("characters-side", "characters", "manual&view=side&labels=0"),
    (
        "characters-heads",
        "characters",
        "manual&closeup=1&labels=0",
    ),
    (
        "characters-close",
        "characters",
        "manual&builds=all&closeup=1&labels=0&radius=1.3",
    ),
    (
        "characters-hands",
        "characters",
        "manual&builds=all&family=male&closeup=1&gap=0.9&radius=0.75&y=0.84&labels=0",
    ),
    (
        "characters-feet",
        "characters",
        "manual&builds=all&family=female&closeup=1&gap=0.9&radius=0.8&y=0.1&beta=1.15&alpha=1.0&labels=0",
    ),
    (
        "characters-skins",
        "characters",
        "manual&skins=all&closeup=1&labels=0",
    ),
    ("characters-hair", "characters", "manual&hair=all&labels=0"),
    ("characters-tops", "characters", "manual&tops=all&labels=0"),
    (
        "characters-builds",
        "characters",
        "manual&builds=all&labels=0",
    ),
    (
        "characters-game",
        "characters",
        "manual&camera=game&labels=0",
    ),
    (
        "characters-near",
        "characters",
        "manual&camera=near&labels=0",
    ),
    // One resident as the household creator's face view frames them, bald (`--extra hd=1`: the close-up body).
    (
        "characters-creator",
        "characters",
        "manual&family=male&stage=youngAdult&closeup=1&labels=0&fov=0.46&radius=1.07&skin=%23F3D6C2&hairStyle=none&t=0",
    ),
    (
        "characters-creator-female",
        "characters",
        "manual&family=female&stage=youngAdult&closeup=1&labels=0&fov=0.46&radius=1.07&skin=%23F3D6C2&hairStyle=none&t=0",
    ),
    (
        "characters-faces",
        "characters",
        "manual&face=moods&family=female&cols=6&closeup=1&labels=0",
    ),
    // The identity channels: the shared face, each channel at -1 and +1, random faces, the sliders' corners.
    (
        "characters-identity",
        "characters",
        "manual&faces=all&family=male&closeup=1&t=0",
    ),
    (
        "characters-identity-female",
        "characters",
        "manual&faces=all&family=female&closeup=1&t=0",
    ),
    (
        "characters-identity-random",
        "characters",
        "manual&faces=random&closeup=1&t=0&cols=4",
    ),
    (
        "characters-identity-ends",
        "characters",
        "manual&faces=ends&closeup=1&t=0&cols=5",
    ),
    ("poses", "poses", "manual&labels=0"),
    ("previews", "previews", ""),
    // The catalog's pictures of a fixed set of things, as Buy mode shows them.
    (
        "previews-catalogue",
        "previews",
        "ids=sofa,armchairWingback,armchairLeather,bedDouble,towelRail,curtains,diningTable,chairWindsor,bookcaseTall,dresser,fridge,laundryWasher,wardrobe,bathtub,tableLamp,rugLarge,bush,garden.hedge,garden.topiary,pine",
    ),
    // The household creator's stage at its face view (`--extra hd=0`: with the body).
    ("previews-stage", "previews", "stage=male&zoom=1&bald"),
    (
        "previews-stage-female",
        "previews",
        "stage=female&zoom=1&bald",
    ),
    (
        "poses-close",
        "poses",
        "manual&only=sofa,sleep,cook,bath,piano,hug&cols=3&labels=0",
    ),
];

/// The looks' sheets cover the residents and the gallery unless `--pages` says otherwise.
const LOOK_PAGES: &str = "characters,characters-side,characters-heads,characters-close,characters-hands,characters-feet,characters-skins,characters-hair,characters-tops,characters-builds,characters-game,characters-near,characters-faces,poses,poses-close,previews,gallery-objects,gallery-furniture,gallery-trees,gallery-nature";

/// What the jobs of one invocation share: a server per kind (dev, a built site) and a browser per kind (headless, a
/// window, without vsync, fresh), each started on first use and kept to the end.
#[derive(Default)]
struct Shared {
    servers: HashMap<String, Server>,
    browsers: HashMap<String, Chrome>,
    opt: Option<String>,
    /// The port the browsers' profiles are named by: the first job's.
    port: Option<u16>,
    failed: usize,
}

struct Job {
    a: Args,
    shots: bool,
    headed: bool,
    out: PathBuf,
}

impl Job {
    fn new(a: Args) -> Self {
        let shots = a.has("shots") || a.has("looks");
        let headed = a.has("headed") || (!shots && !a.has("headless"));
        let out = a
            .opt("out")
            .or_else(|| a.opt("shots"))
            .or_else(|| a.opt("looks"))
            .map_or_else(
                || browser::root().join("bench-results").join(browser::stamp()),
                PathBuf::from,
            );
        Job {
            a,
            shots,
            headed,
            out,
        }
    }
    fn warmup(&self) -> f64 {
        // (At least 5 s: the wasm's tier-up and the first builds are over before a measure.)
        self.a
            .num("warmup", if self.shots { 6.0 } else { 5.0 })
            .max(5.0)
    }
    fn query(&self, preset: &str, more: &str, scene: &str) -> String {
        let (world, options) = browser::world(&self.a);
        let mut q = vec![
            format!("bench={scene}"),
            format!("quality={preset}"),
            format!("res={}", self.a.flag("res", "1")),
        ];
        q.extend(world.map(|w| format!("big={w}")));
        q.extend((!options.is_empty()).then(|| format!("options={options}")));
        q.push(more.to_string());
        q.extend(self.a.opt("extra"));
        q.retain(|s| !s.is_empty());
        q.join("&")
    }
}

impl Shared {
    async fn server(&mut self, job: &Job) -> Res<String> {
        let port = job.a.num("port", 5221.0) as u16;
        self.port.get_or_insert(port);
        if let Some(url) = job.a.opt("url") {
            return Ok(url.trim_end_matches('/').to_string());
        }
        let site = job.a.has("prod").then(|| {
            job.a
                .opt("prod")
                .map_or_else(|| browser::root().join("web/.site"), PathBuf::from)
        });
        let kind = if site.is_some() { "prod" } else { "dev" };
        if !self.servers.contains_key(kind) {
            if let Some(dir) = &site
                && !dir.join("index.html").exists()
            {
                return Err(format!("{}: no site (cargo site --bench)", dir.display()));
            }
            let s =
                browser::server(None, port + self.servers.len() as u16, site.as_deref()).await?;
            self.servers.insert(kind.into(), s);
        }
        Ok(self.servers[kind].url.clone())
    }

    /// The browser for a job's kind, launched once with its profile kept in `bench-results/.browser/<kind>-<port>/`
    /// (the HTTP cache and compiled shaders carry over; the site's storage is cleared before every page).
    async fn browser(&mut self, job: &Job) -> Res<&Chrome> {
        let (fast, fresh) = (job.a.has("throughput"), job.a.has("fresh"));
        let kind = format!(
            "{}{}{}",
            if job.headed { "window" } else { "headless" },
            if fast { "-fast" } else { "" },
            if fresh { "-fresh" } else { "" }
        );
        if !self.browsers.contains_key(&kind) {
            let profile = (!fresh).then(|| {
                browser::root()
                    .join("bench-results/.browser")
                    .join(format!("{kind}-{}", self.port.unwrap_or(5221)))
            });
            let c = browser::launch(browser::Launch {
                headless: !job.headed,
                throughput: fast,
                profile,
                size: (1920, 1080),
            })
            .await?;
            self.browsers.insert(kind.clone(), c);
        }
        Ok(&self.browsers[&kind])
    }

    /// A bench page (`/?<query>`) in a window of its own, the site's storage cleared, slowed down `throttle` times,
    /// waited for until `window[key]`.
    async fn open(
        &mut self,
        job: &Job,
        query: &str,
        throttle: f64,
        key: &str,
        ms: u64,
    ) -> Res<Page> {
        let base = self.server(job).await?;
        let page = self.browser(job).await?.page(None).await?;
        let opened = async {
            if job.headed {
                place(&page, job.a.num("left", 2600.0)).await;
            }
            if throttle > 1.0 {
                browser::cdp(
                    &page,
                    "Emulation.setCPUThrottlingRate",
                    json!({ "rate": throttle }),
                )
                .await?;
            }
            browser::clear_storage(&page, &base).await?;
            browser::init(&page, &browser::settings_script("")).await?;
            let log = browser::page_log(&page, false).await?;
            browser::goto(&page, &format!("{base}/?{query}")).await?;
            let ready = wait(&page, &format!("!!window[{key:?}]"), ms, 250).await;
            if let Some(e) = browser::errors_since(&log, 0) {
                eprintln!("  page: {}", e.chars().take(300).collect::<String>());
            }
            ready
        };
        match opened.await {
            Ok(_) => Ok(page),
            Err(e) => {
                let _ = page.close().await;
                Err(e)
            }
        }
    }
}

/// Moves a page's window far off to the right (some window managers refuse; it runs anyway).
async fn place(page: &Page, left: f64) {
    if let Ok(w) = browser::cdp(page, "Browser.getWindowForTarget", json!({})).await {
        let _ = browser::cdp(
            page,
            "Browser.setWindowBounds",
            json!({ "windowId": w["windowId"], "bounds": { "left": left as i64, "top": 0 } }),
        )
        .await;
    }
}

pub async fn main(args: Args) -> Res<()> {
    let jobs: Vec<Args> = match args.opt("jobs") {
        Some(file) => {
            let list: Vec<Vec<String>> = serde_json::from_str(
                &std::fs::read_to_string(&file).map_err(|e| format!("{file}: {e}"))?,
            )
            .map_err(|e| format!("{file}: {e}"))?;
            list.into_iter().map(Args).collect()
        }
        None => vec![args],
    };
    let mut shared = Shared::default();
    let n = jobs.len();
    for (i, a) in jobs.into_iter().enumerate() {
        let started = Instant::now();
        if n > 1 {
            println!("\n=== job {}/{n}: {}", i + 1, a.0.join(" "));
        }
        if let Err(e) = run(&mut shared, Job::new(a)).await {
            shared.failed += 1;
            println!("job failed: {e}");
        }
        if n > 1 {
            println!("=== job {} took {} s", i + 1, started.elapsed().as_secs());
        }
    }
    for (_, c) in shared.browsers.drain() {
        c.close().await;
    }
    if shared.failed > 0 {
        Err(format!("{} failed", shared.failed))
    } else {
        Ok(())
    }
}

async fn run(shared: &mut Shared, job: Job) -> Res<()> {
    let a = &job.a;
    if let Some(file) = a.opt("table") {
        let results: Vec<Value> =
            serde_json::from_str(&std::fs::read_to_string(&file).map_err(|e| e.to_string())?)
                .map_err(|e| e.to_string())?;
        println!("{}", table(a, &results));
        return Ok(());
    }
    if let Some((x, y)) = a.pair("compare") {
        let mut c = vec!["compare", x.as_str(), y.as_str()];
        let out = a.opt("out");
        if let Some(o) = &out {
            c.extend(["--out", o.as_str()]);
        }
        return browser::shots(&c).map(|_| ());
    }
    if a.has("mirror-scene") {
        return mirror_scene();
    }
    std::fs::create_dir_all(&job.out).map_err(|e| e.to_string())?;
    if a.has("looks") {
        return looks(shared, job).await;
    }
    match (a.has("shots"), a.has("pages")) {
        (true, true) => page_shots(shared, &job).await,
        (true, false) => shots(shared, &job).await,
        _ => matrix(shared, &job).await,
    }
}

async fn matrix(shared: &mut Shared, job: &Job) -> Res<()> {
    let a = &job.a;
    let (presets, scenarios, diags) = (
        a.list("presets", "low,medium,high"),
        a.list("scenarios", "orbit-day,orbit-night,dusk,build,wide"),
        a.list("diags", "none"),
    );
    let throttles: Vec<f64> = a
        .list("throttle", "1")
        .iter()
        .filter_map(|t| t.parse().ok())
        .collect();
    let (runs, secs, warmup, hud, fast) = (
        a.num("runs", 1.0) as usize,
        a.num("secs", 20.0),
        job.warmup(),
        a.flag("hud", "0"),
        a.has("throughput"),
    );
    let total = runs * presets.len() * throttles.len() * scenarios.len() * diags.len();
    let mut results: Vec<Value> = Vec::new();
    let mut n = 0;
    for run in 0..runs {
        for preset in &presets {
            for &throttle in &throttles {
                for scenario in &scenarios {
                    for diag in &diags {
                        let label = format!(
                            "{preset}-webgpu-{scenario}-cpu{throttle}-{diag}-{}",
                            if fast { "fast" } else { "vsync" }
                        );
                        let own = own(scenario);
                        let secs = if a.has("secs") {
                            secs
                        } else {
                            own.map_or(secs, |o| o.1)
                        };
                        let scene = if a.has("scene") {
                            a.flag("scene", "village")
                        } else {
                            own.map_or_else(|| a.flag("scene", "village"), |o| o.0.to_string())
                        };
                        let cam = SCENARIOS
                            .iter()
                            .find(|s| s.0 == scenario)
                            .map_or(scenario.as_str(), |s| s.1);
                        let d = if diag == "none" {
                            String::new()
                        } else {
                            format!("&diag={}", diag.replace('+', ","))
                        };
                        let query = job.query(
                            preset,
                            &format!(
                                "{cam}{d}&secs={secs}&warmup={warmup}&hud={hud}&label={label}"
                            ),
                            &scene,
                        );
                        n += 1;
                        print!("[{n}/{total}] {label} … ");
                        let ms = ((warmup + secs) * 1000.0) as u64 + 240_000;
                        let mut result = match shared
                            .open(job, &query, throttle, "__benchResult", ms)
                            .await
                        {
                            Ok(page) => {
                                let r = eval(&page, "window.__benchResult").await;
                                let _ = page.close().await;
                                r.unwrap_or_else(|e| json!({ "ok": false, "error": e }))
                            }
                            Err(e) => json!({ "ok": false, "error": e, "label": label }),
                        };
                        if result["ok"] != json!(true) {
                            shared.failed += 1;
                        }
                        result["client"] = json!("rs");
                        result["schema"] = json!(2);
                        result["cell"] = json!({ "preset": preset, "backend": "webgpu", "scenario": scenario, "throttle": throttle, "diag": diag, "throughput": fast, "run": run });
                        println!("{}", line(&result));
                        results.push(result);
                        browser::write(
                            &job.out.join("results.json"),
                            serde_json::to_string_pretty(&results).expect("json"),
                        );
                    }
                }
            }
        }
    }
    let md = table(a, &results);
    browser::write(&job.out.join("results.md"), &md);
    println!("\n{md}\nwritten to {}", job.out.display());
    Ok(())
}

fn num(v: &Value) -> f64 {
    v.as_f64().unwrap_or(f64::NAN)
}

/// A result's console line.
fn line(r: &Value) -> String {
    if r["ok"] != json!(true) {
        return format!("failed: {}", r["error"].as_str().unwrap_or("?"));
    }
    let cpu = if num(&r["fps"]) >= 1.0 {
        format!("{:.0}", hz(num(&r["cpu"]["frame"]["avg"])))
    } else {
        format!(
            "held (client busy {:.0} ms a second, {:.0} draws a second)",
            num(&r["clientMs"]["perSecond"]),
            num(&r["drawsPerSecond"])
        )
    };
    let gpu = if r["gpu"]["frame"].is_null() {
        "n/a".into()
    } else {
        format!("{:.0}", hz(num(&r["gpu"]["frame"]["avg"])))
    };
    let over = if r["gpu"]["overlapped"] == json!(true) {
        " (overlapped: not GPU time)"
    } else {
        ""
    };
    format!(
        "{:.1} fps, {:.1} fps at frame p50, CPU {cpu} fps, GPU {gpu} fps{over}",
        num(&r["fps"]),
        hz(num(&r["interval"]["p50"]))
    )
}

/// A time in ms as the rate it allows (a second over it).
fn hz(ms: f64) -> f64 {
    1000.0 / ms
}

fn f(x: Option<f64>, d: usize) -> String {
    x.filter(|x| x.is_finite())
        .map_or_else(|| "–".into(), |x| format!("{x:.d$}"))
}

/// Medians over runs, one row per cell; then the GPU time by pass.
fn table(a: &Args, results: &[Value]) -> String {
    let mut cells: Vec<(String, Vec<&Value>)> = Vec::new();
    for r in results {
        let c = &r["cell"];
        let key = format!(
            "{}|{}|{}|{}|{}|{}",
            r["client"].as_str().unwrap_or("ts"),
            c["preset"],
            c["backend"],
            c["scenario"],
            c["throttle"],
            c["diag"]
        );
        match cells.iter_mut().find(|x| x.0 == key) {
            Some(x) => x.1.push(r),
            None => cells.push((key, vec![r])),
        }
    }
    let client = |r: &Value| {
        format!(
            "{}{}",
            r["client"].as_str().unwrap_or("ts"),
            if r["cell"]["backend"] == "webgl" {
                " (webgl)"
            } else {
                ""
            }
        )
    };
    let s = |v: &Value| v.as_str().map_or_else(|| v.to_string(), String::from);
    let mut rows = vec![
        format!("Scene `{}`, 1920×1080 at DPR 1, resolution {}, {}, {} s after {} s warm-up, median of {} run(s).", a.flag("scene", "village"), a.flag("res", "1"), if a.has("throughput") { "no vsync (throughput)" } else { "vsync" }, a.flag("secs", "20"), a.flag("warmup", "5"), a.flag("runs", "1")),
        String::new(),
        "| client | preset | scenario | diag | CPU× | fps | fps at frame p50 / p95 / p99 | CPU fps (update + draw) | GPU fps avg / p95 | draws (shadow / mirror) | triangles M (shadow / mirror) | passes · M px×samples · targets MB | residents /s | lighting /s | reflections /s | sun map /s (whole + moving only) | long tasks | fingerprint |".into(),
        "|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|".into(),
    ];
    for (_, list) in &cells {
        let c = &list[0]["cell"];
        let ok: Vec<&Value> = list
            .iter()
            .copied()
            .filter(|r| r["ok"] == json!(true))
            .collect();
        let head = format!(
            "| {} | {} | {} | {} | {} |",
            client(list[0]),
            s(&c["preset"]),
            s(&c["scenario"]),
            s(&c["diag"]),
            c["throttle"]
        );
        let Some(r) = ok.first() else {
            rows.push(format!(
                "{head} failed: {} |",
                list[0]["error"].as_str().unwrap_or("")
            ));
            continue;
        };
        let m =
            |get: &dyn Fn(&Value) -> f64| median(&ok.iter().map(|x| get(x)).collect::<Vec<_>>());
        let p = |path: &[&str]| m(&|x: &Value| num(path.iter().fold(x, |v, k| &v[*k])));
        let cpu = if num(&r["fps"]) >= 1.0 || r["clientMs"].is_null() {
            format!(
                "{} ({} + {})",
                f(p(&["cpu", "frame", "avg"]).map(hz), 0),
                f(p(&["cpu", "update", "avg"]).map(hz), 0),
                f(p(&["cpu", "render", "avg"]).map(hz), 0)
            )
        } else {
            format!(
                "held: client busy {} ms/s, {} draws/s",
                f(p(&["clientMs", "perSecond"]), 2),
                f(p(&["drawsPerSecond"]), 0)
            )
        };
        let gpu = if r["gpu"]["frame"].is_null() {
            "n/a".into()
        } else {
            format!(
                "{} / {}{}",
                f(p(&["gpu", "frame", "avg"]).map(hz), 0),
                f(p(&["gpu", "frame", "p95"]).map(hz), 0),
                if r["gpu"]["overlapped"] == json!(true) {
                    " (overlapped)"
                } else {
                    ""
                }
            )
        };
        let mega = |k: &str| m(&|x: &Value| num(&x["triangles"][k]) / 1e6);
        let or0 = |path: &[&str]| {
            m(&|x: &Value| path.iter().fold(x, |v, k| &v[*k]).as_f64().unwrap_or(0.0))
        };
        rows.push(format!(
            "{head} {} | {} / {} / {} | {cpu} | {gpu} | {} ({} / {}) | {} ({} / {}) | {} · {} · {} | {} | {} | {} | {} + {} | {} | {} |",
            f(p(&["fps"]), 1),
            f(p(&["interval", "p50"]).map(hz), 1),
            f(p(&["interval", "p95"]).map(hz), 1),
            f(p(&["interval", "p99"]).map(hz), 1),
            f(p(&["drawCalls", "total"]), 0),
            f(p(&["drawCalls", "shadow"]), 0),
            f(p(&["drawCalls", "mirrors"]), 0),
            f(mega("total"), 2),
            f(mega("shadow"), 2),
            f(mega("mirrors"), 2),
            r["passes"].as_array().map_or(0, Vec::len),
            f(Some(num(&r["pixelSamples"]) / 1e6), 1),
            f(m(&|x: &Value| num(&x["targetBytes"]) / 1e6), 0),
            f(p(&["residentsMs"]).map(hz), 0),
            f(p(&["lightingPerSecond"]), 1),
            f(or0(&["reflectionsPerSecond"]), 1),
            f(or0(&["sunShadowsPerSecond", "whole"]), 1),
            f(or0(&["sunShadowsPerSecond", "moving"]), 1),
            f(p(&["longTasks", "count"]), 0),
            s(&r["fingerprint"]),
        ));
    }
    format!("{}\n{}", rows.join("\n"), pass_table(&cells, &client, &s))
}

/// The client's GPU time by pass (`gpu.passes`, `crates/client/render/src/timing.rs`): a pass' own time a frame (own
/// times add up to `busy`), then the mean stamp of one pass, `×n` where a frame has several and the share of frames
/// where not every frame has it.
fn pass_table(
    cells: &[(String, Vec<&Value>)],
    client: &dyn Fn(&Value) -> String,
    s: &dyn Fn(&Value) -> String,
) -> String {
    let lists: Vec<Vec<&Value>> = cells
        .iter()
        .map(|(_, l)| {
            l.iter()
                .copied()
                .filter(|r| {
                    r["ok"] == json!(true)
                        && r["gpu"]["passes"]
                            .as_array()
                            .is_some_and(|p| p.iter().any(|p| !p["own"].is_null()))
                })
                .collect::<Vec<_>>()
        })
        .filter(|l| !l.is_empty())
        .collect();
    if lists.is_empty() {
        return String::new();
    }
    let mut names: Vec<String> = Vec::new();
    for r in lists.iter().flatten() {
        for p in r["gpu"]["passes"].as_array().into_iter().flatten() {
            let n = s(&p["name"]);
            if !names.contains(&n) {
                names.push(n);
            }
        }
    }
    let mut rows = vec![
        String::new(),
        "GPU passes a second by pass: own (stamp of one pass, × passes a frame, share of frames)."
            .into(),
        String::new(),
        format!(
            "| client | preset | scenario | diag | frame | busy | {} |",
            names.join(" | ")
        ),
        format!("|---|---|---|---|---|---|{}", "---|".repeat(names.len())),
    ];
    for ok in &lists {
        let c = &ok[0]["cell"];
        let m =
            |get: &dyn Fn(&Value) -> f64| median(&ok.iter().map(|x| get(x)).collect::<Vec<_>>());
        let of = |r: &Value, name: &str| {
            r["gpu"]["passes"]
                .as_array()
                .and_then(|ps| ps.iter().find(|p| s(&p["name"]) == name))
                .cloned()
        };
        let cell = |name: &String| {
            if !ok.iter().any(|r| of(r, name).is_some()) {
                return "–".to_string();
            }
            let get =
                |k: &'static str| m(&|r: &Value| of(r, name).map_or(f64::NAN, |p| num(&p[k])));
            let (count, share) = (get("count").unwrap_or(1.0), get("share").unwrap_or(1.0));
            let own = m(&|r: &Value| of(r, name).map_or(0.0, |p| p["own"].as_f64().unwrap_or(0.0)));
            format!(
                "{} ({}{}{})",
                f(own.map(hz), 0),
                f(get("ms").map(hz), 0),
                if count > 1.005 {
                    format!(" ×{count:.0}")
                } else {
                    String::new()
                },
                if share < 0.995 {
                    format!(", {:.0} %", share * 100.0)
                } else {
                    String::new()
                }
            )
        };
        let busy = m(&|r: &Value| {
            r["gpu"]["passes"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|p| p["own"].as_f64().unwrap_or(0.0))
                .sum()
        });
        rows.push(format!(
            "| {} | {} | {} | {} | {} | {} | {} |",
            client(ok[0]),
            s(&c["preset"]),
            s(&c["scenario"]),
            s(&c["diag"]),
            f(m(&|r: &Value| hz(num(&r["gpu"]["frame"]["avg"]))), 0),
            f(busy.map(hz), 0),
            names.iter().map(cell).collect::<Vec<_>>().join(" | ")
        ));
    }
    rows.join("\n") + "\n"
}

/// The poses `--poses` names (sets expanded), by default every pose not of a named set.
fn chosen(a: &Args) -> Vec<String> {
    let all = poses();
    let named_only =
        regex::Regex::new("^(mirror|play|up|down|street|town|day|close|garden|ref|sky|water)-")
            .expect("pattern");
    let default = all
        .iter()
        .filter(|(n, _)| !named_only.is_match(n))
        .map(|p| p.0.clone())
        .collect::<Vec<_>>()
        .join(",");
    a.list("poses", &default)
        .into_iter()
        .flat_map(|p| match (p.as_str(), SETS.iter().find(|s| s.0 == p)) {
            ("town", _) => all
                .iter()
                .map(|x| x.0.clone())
                .filter(|n| town_set(n))
                .collect(),
            (_, Some(set)) => set.1.iter().map(|s| s.to_string()).collect(),
            _ => vec![p],
        })
        .collect()
}

/// A pose as the bench's URL flags spell it: the hour to light it at (none: as it is) and the pose for
/// `__bench.pose`.
fn pose_of(query: &str) -> (Option<f64>, Value) {
    let q: HashMap<&str, &str> = query
        .split('&')
        .filter_map(|kv| kv.split_once('='))
        .collect();
    let n = |k: &str| q.get(k).and_then(|v| v.parse::<f64>().ok());
    let pose = json!({ "cam": q.get("cam").unwrap_or(&"orbit"), "at": n("at"), "radius": n("radius"), "beta": n("beta"), "alpha": n("alpha"), "tx": n("tx"), "tz": n("tz"), "over": if q.get("over") == Some(&"centre") { "centre" } else { "home" }, "walls": q.get("walls"), "townCentre": q.get("townCentre") == Some(&"1") });
    (n("hour"), pose)
}

/// A pose to shoot: its name, query, scene and whether it is of the town set.
type Shot = (String, String, String, bool);

/// The poses' pictures: one page per scene × preset × diagnostic stepped through its poses and hours
/// (`__bench.hour`, `pose`, `settle`); the menus' town and Build mode on a page each; `--reload-per-pose` a page each.
async fn shots(shared: &mut Shared, job: &Job) -> Res<()> {
    let a = &job.a;
    let all = poses();
    let started = Instant::now();
    let mut taken = 0;
    for preset in a.list("presets", "medium") {
        for diag in a.list("diags", "none") {
            let d = std::iter::once("freeze")
                .chain(if diag == "none" {
                    vec![]
                } else {
                    diag.split('+').collect()
                })
                .collect::<Vec<_>>()
                .join(",");
            // (Per page: its key, then each pose's name, query, scene and whether it is of the town set.)
            let mut groups: Vec<(String, Vec<Shot>)> = Vec::new();
            for name in chosen(a) {
                let Some((_, query)) = all.iter().find(|p| p.0 == name) else {
                    println!("no pose {name}");
                    continue;
                };
                // (The town set is the game in its town's scene at that hour, unless the command line gives a scene.)
                let town = town_set(&name) && !a.has("scene");
                let scene = if town {
                    format!("town-{}", name.rsplit('-').next().unwrap_or("day"))
                } else {
                    a.flag("scene", "village")
                };
                let alone = a.has("reload-per-pose")
                    || query.contains("cam=town")
                    || query.contains("cam=build");
                let key = format!("{scene}|{town}|{}", if alone { name.as_str() } else { "" });
                let item = (name.clone(), query.clone(), scene, town);
                match groups.iter_mut().find(|g| g.0 == key) {
                    Some(g) => g.1.push(item),
                    None => groups.push((key, vec![item])),
                }
            }
            for (_, mut list) in groups {
                // (The town view over the home first: the game opens on the home, so its lot is the focus as on a page
                // opened there; the other way round the lots round the home come back dressed otherwise.)
                list.sort_by_key(|p| !p.1.contains("over=home"));
                let file = |name: &str| {
                    format!(
                        "{preset}-webgpu-{name}{}.png",
                        if diag == "none" {
                            String::new()
                        } else {
                            format!("-{diag}")
                        }
                    )
                };
                let (first, query, scene, town) = &list[0];
                let q = job.query(
                    &preset,
                    &format!(
                        "{query}&diag={d}&hud={}&secs=0&warmup={}",
                        if *town { "game" } else { "0" },
                        job.warmup()
                    ),
                    scene,
                );
                let done = async {
                    let page = shared
                        .open(
                            job,
                            &q,
                            1.0,
                            "__benchReady",
                            (job.warmup() * 1000.0) as u64 + 240_000,
                        )
                        .await?;
                    let mut hour = eval(&page, "new URLSearchParams(location.search).get('hour')")
                        .await?
                        .as_str()
                        .and_then(|h| h.parse::<f64>().ok());
                    let r = async {
                        for (i, (name, query, _, town)) in list.iter().enumerate() {
                            if i > 0 {
                                let (h, pose) = pose_of(query);
                                if h != hour {
                                    eval(
                                        &page,
                                        &format!(
                                            "window.__bench.hour({})",
                                            h.map_or("null".into(), |h| h.to_string())
                                        ),
                                    )
                                    .await?;
                                    hour = h;
                                }
                                eval(&page, &format!("window.__bench.pose({pose})")).await?;
                                eval(&page, "window.__bench.settle({ limitMs: 60000 })").await?;
                            }
                            // (The tags are placed a frame after the camera, and fade in.)
                            if *town {
                                sleep(1200).await;
                            }
                            browser::two_frames(&page).await?;
                            let path = job.out.join(file(name));
                            browser::screenshot(&page, &path).await?;
                            if a.has("census") {
                                browser::write(
                                    &path.with_extension("census.json"),
                                    eval(&page, "window.__bench.draws()").await?.to_string(),
                                );
                                browser::write(
                                    &path.with_extension("mem.json"),
                                    eval(
                                        &page,
                                        "(async () => (await window.__memCensus?.()) ?? null)()",
                                    )
                                    .await?
                                    .to_string(),
                                );
                            }
                            taken += 1;
                            println!("{} ok ({} s)", file(name), started.elapsed().as_secs());
                        }
                        Res::Ok(())
                    }
                    .await;
                    let _ = page.close().await;
                    r
                };
                if let Err(e) = done.await {
                    shared.failed += 1;
                    println!(
                        "{} (from {first}): failed: {e}",
                        list.iter()
                            .map(|p| file(&p.0))
                            .collect::<Vec<_>>()
                            .join(", ")
                    );
                }
            }
        }
    }
    println!(
        "{taken} shots in {} in {:.1} s",
        job.out.display(),
        started.elapsed().as_secs_f64()
    );
    Ok(())
}

/// The dev pages, each the client's own `/?gallery=1` or `/?dev=<page>` held still, drawn until the page's title says
/// its lot has drawn (the previews page: every picture it asked for is in), then the picture.
async fn page_shots(shared: &mut Shared, job: &Job) -> Res<()> {
    let a = &job.a;
    if !browser::root()
        .join("web/.assets/out/optimized.json")
        .exists()
    {
        return Err("web/.assets/out: no optimized.json (cargo assets makes it)".into());
    }
    let opt = shared.opt.get_or_insert_with(browser::asset_server).clone();
    let base = shared.server(job).await?;
    let errors = regex::Regex::new(r"(?i)WebGPU:|panicked|pageerror|\[client\] (the lot|dev page):.*(lacks|no |did not|error)|maps drawn white").expect("pattern");
    for name in a.list(
        "pages",
        &PAGES.iter().map(|p| p.0).collect::<Vec<_>>().join(","),
    ) {
        let Some((_, which, query)) = PAGES.iter().find(|p| p.0 == name) else {
            println!("no page {name}");
            continue;
        };
        for diag in a.list("diags", "none") {
            let file = format!(
                "{name}-webgpu{}.png",
                if diag == "none" {
                    String::new()
                } else {
                    format!("-{diag}")
                }
            );
            print!("{file} … ");
            let head = if *which == "gallery" {
                "gallery=1".to_string()
            } else {
                format!("dev={which}")
            };
            let d = if diag == "none" {
                String::new()
            } else {
                format!("diag={}", diag.replace('+', ","))
            };
            let q = [
                head,
                browser::opt_query(&opt),
                query.to_string(),
                "still".into(),
                d,
                a.flag("extra", ""),
            ]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("&");
            let page = shared.browser(job).await?.page(None).await?;
            let r = async {
                browser::init(&page, &browser::settings_script("")).await?;
                let log = browser::page_log(&page, true).await?;
                browser::goto(&page, &format!("{base}/?{q}")).await?;
                wait(&page, "(() => { const t = JSON.parse(document.title); const p = t.previews; return t.lot.frames > 0 && (!p || (p.asked > 0 && p.answered >= p.asked && p.items[1] >= p.items[0])); })()", 240_000, 100).await?;
                // A moment for late loads (hair, props), then two more frames, then the picture.
                sleep(1500).await;
                browser::two_frames(&page).await?;
                browser::screenshot(&page, &job.out.join(&file)).await?;
                let bad: Vec<String> = log.lock().expect("log").iter().filter(|l| !l.contains("localStorage") && errors.is_match(l)).take(3).cloned().collect();
                if bad.is_empty() { Ok(()) } else { Err(bad.join(" | ").chars().take(400).collect::<String>()) }
            }
            .await;
            let _ = page.close().await;
            match r {
                Ok(()) => println!("ok"),
                Err(e) => {
                    shared.failed += 1;
                    println!("failed: {e}");
                }
            }
        }
    }
    println!("page shots in {}", job.out.display());
    Ok(())
}

/// The same pictures in the soft look and in classic PBR, side by side: `--pages` (and `--poses`) shot once per look
/// (`look=soft|classic`) into `<dir>/soft` and `<dir>/classic`, each pair tiled into `<dir>/pairs`.
async fn looks(shared: &mut Shared, job: Job) -> Res<()> {
    let a = &job.a;
    let looks = ["soft", "classic"];
    for look in looks {
        let dir = job.out.join(look).display().to_string();
        let extra = [a.opt("extra").unwrap_or_default(), format!("look={look}")]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("&");
        let mut runs = vec![vec!["--pages".to_string(), a.flag("pages", LOOK_PAGES)]];
        if let Some(p) = a.opt("poses") {
            runs.push(vec!["--poses".into(), p]);
        }
        for more in runs {
            let mut args = vec![
                "--shots".to_string(),
                dir.clone(),
                "--extra".into(),
                extra.clone(),
            ];
            args.extend(more);
            for keep in ["port", "url", "presets", "diags", "scene"] {
                if let Some(v) = a.opt(keep) {
                    args.extend([format!("--{keep}"), v]);
                }
            }
            args.extend(
                ["headed", "fresh"]
                    .iter()
                    .filter(|k| a.has(k))
                    .map(|k| format!("--{k}")),
            );
            Box::pin(run(shared, Job::new(Args(args)))).await?;
        }
    }
    let (soft, classic, pairs) = (
        job.out.join("soft"),
        job.out.join("classic"),
        job.out.join("pairs"),
    );
    browser::shots(&[
        "sheet",
        "--out",
        &pairs.display().to_string(),
        "--name",
        "soft",
        "--name",
        "classic",
        &soft.display().to_string(),
        &classic.display().to_string(),
    ])?;
    Ok(())
}

/// The mirror bench's scene: the village save with the home's living-room grandfather clock turned into a standing
/// mirror (`mirrorFloor`, the same place and turn; the home's own mirrors are upstairs, which `cam=mirror` doesn't
/// reach), written to web/public/bench/mirror.json.gz (not committed: delete it when done).
fn mirror_scene() -> Res<()> {
    let bench = browser::root().join("web/public/bench");
    let mut text = String::new();
    flate2::read::GzDecoder::new(
        std::fs::File::open(bench.join("village.json.gz")).map_err(|e| e.to_string())?,
    )
    .read_to_string(&mut text)
    .map_err(|e| e.to_string())?;
    let mut save: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    let player = save["households"]
        .as_array()
        .and_then(|h| h.iter().find(|h| h["player"] == json!(true)))
        .map(|h| h["plot"].as_u64().unwrap_or(0) as usize)
        .ok_or("no player household")?;
    let home = save["plots"][player].clone();
    let inside = |o: &Value, k: &str, size: &str| {
        (num(&home[k])..num(&home[k]) + num(&home[size])).contains(&num(&o[k]))
    };
    let clock = save["objects"]
        .as_array_mut()
        .and_then(|os| {
            os.iter_mut().find(|o| {
                o["def"] == "grandfatherClock" && inside(o, "x", "w") && inside(o, "z", "d")
            })
        })
        .ok_or("no clock on the home lot")?;
    clock["def"] = json!("mirrorFloor");
    let said = format!(
        "the clock at ({}, {}) turned {} is a mirror",
        clock["x"], clock["z"], clock["rot"]
    );
    write_gz(&bench.join("mirror.json.gz"), save.to_string().as_bytes())?;
    println!("web/public/bench/mirror.json.gz: {said}");
    Ok(())
}

fn write_gz(path: &Path, bytes: &[u8]) -> Res<()> {
    use std::io::Write;
    let mut gz = flate2::write::GzEncoder::new(
        std::fs::File::create(path).map_err(|e| e.to_string())?,
        flate2::Compression::default(),
    );
    gz.write_all(bytes)
        .and_then(|()| gz.finish().map(|_| ()))
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sets_and_poses() {
        let a = Args(vec!["--poses".into(), "town,play-day".into()]);
        let p = chosen(&a);
        assert_eq!(p.len(), 19);
        assert!(
            p.iter().all(|n| poses().iter().any(|x| &x.0 == n)),
            "every pose of a set is a pose"
        );
        let (hour, pose) = pose_of("cam=over&over=centre&radius=400&hour=13");
        assert_eq!(hour, Some(13.0));
        assert_eq!(pose["over"], "centre");
        assert_eq!(pose["radius"], 400.0);
        for (_, set) in SETS {
            assert!(
                set.iter().all(|n| POSES.iter().any(|p| p.0 == *n)),
                "{set:?}"
            );
        }
    }
}
