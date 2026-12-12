//! `cargo webbench gameplay`: the end-to-end gameplay baseline. A new browser per run, from its launch through the
//! menus into the village bench save, played at 1x for `--secs` while everything measurable without root is
//! measured, then shut down. Stages, on the wall clock from the launch: `startup` (the main menu up, the loading
//! screen gone), `entry` (the save imported through Load game, Continue → `.hud-root` up) and `steady` (`--secs` of
//! play sampled every second; the collected reads at `--reads` pause the game and are left out of it). Writes
//! `raw.jsonl` and `summary.json` per run and `report.md` + `summary.json` to `bench-results/gameplay-<time>/`.

use crate::browser::{self, Args, Launch, Res, cdp, eval, raw, round};
use chromiumoxide::Browser;
use chromiumoxide::cdp::browser_protocol::network::{
    EventLoadingFailed, EventLoadingFinished, EventRequestWillBeSent, EventResponseReceived,
};
use chromiumoxide::cdp::browser_protocol::tracing::EventTracingComplete;
use chromiumoxide::page::Page;
use futures::StreamExt;
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const HELP: &str = "usage: cargo webbench gameplay [options]

  --runs 2                 full runs (each in a new browser), compared at the end
  --secs 150               seconds of play after the save is entered
  --seed 7                 the page's Math.random seed
  --reads 30,70,110,140    collected reads (paused, collected, then measured), seconds into the play; none: no reads
  --soak                   a 30-minute memory soak: --secs 1800 --runs 1 --reads 60,600,1200,1740 unless given
  --preset medium          graphics preset (low, medium, high)
  --hud 1                  the interface shown (0 hides it)
  --warm                   prime the browser's cache with a first load (default: cold)
  --headed                 in a window (default headless: the real GPU either way)
  --port 5222 | --url <u>  cargo serve started on the port, or a server already running
  --prod [dir]             a site built with the bench hooks (default web/.site: cargo site --bench), served from dir
  --startup-timeout 120    seconds for startup, --entry-timeout 180 for the entry
  --steady-grace 30        seconds the play may overrun --secs before the run fails
  --out <dir>              default bench-results/gameplay-<time>/
  --heapprofile            V8's sampling heap profile (entry: allocated; steady: kept)
  --no-dumps               no memory-infra dumps at the stage boundaries
  --voices                 the residents' voices on (the setting; off by default)

Needs a bench build (cargo client-loader --dev --bench, or --prod): it reads window.__gameStats, __osw and __memCensus.";

const STAGES: [&str; 3] = ["startup", "entry", "steady"];
const GAME_STATS: &str = "(async () => (await window.__gameStats?.()) ?? null)()";
const CENSUS: &str = "(async () => (await window.__memCensus?.()) ?? null)()";
const MINUTE: &str = "(async () => (await window.__osw?.snapshotMinute?.()) ?? null)()";
const SPEED: &str = "[...document.querySelectorAll('.speeds button')].findIndex((b) => b.getAttribute('aria-pressed') === 'true')";
const COUNTS: &str = "(async () => { const osw = window.__osw; const home = (await osw?.home?.()) ?? null; \
    const sims = (await osw?.sims?.()) ?? null; const world = (await window.__world?.()) ?? null; \
    return { plots: world?.plots?.length ?? null, households: world?.households?.length ?? null, residents: sims?.length ?? null, \
    atHome: sims && home ? sims.filter((s) => s.plot === home.id).length : null, \
    objects: (await osw?.objects?.())?.length ?? null, minute: (await osw?.snapshotMinute?.()) ?? null }; })()";
/// Every drawn frame's time and the gap before it (ms, the page's clock), from before the game's first script; the
/// resource timing buffer widened past its 250 (the dev server serves far more).
const FRAME_RECORDER: &str = "(() => { performance.setResourceTimingBufferSize?.(20000); window.__frames = []; \
    let last = 0; const tick = (t) => { if (last) window.__frames.push([Math.round(t), Math.round((t - last) * 1000) / 1000]); \
    last = t; requestAnimationFrame(tick); }; requestAnimationFrame(tick); })()";
const DRAIN: &str =
    "(() => { const f = window.__frames ?? []; window.__frames = []; return f; })()";
/// Every `<canvas>` of the page at its own size (RGBA, 4 bytes a pixel: outside the JS heap and the client's GPU count).
const CANVASES: &str = "(() => { const c = [...document.querySelectorAll('canvas')].map((c) => ({ w: c.width, h: c.height, \
    mb: +((c.width * c.height * 4) / 1048576).toFixed(1), cls: c.className || c.id || '' })); return { canvases: c.length, \
    canvasMB: +c.reduce((a, x) => a + x.mb, 0).toFixed(1), largest: c.sort((a, b) => b.mb - a.mb).slice(0, 6) }; })()";
const RESOURCES: &str = "performance.getEntriesByType('resource').map((e) => ({ name: e.name, start: e.startTime, \
    transfer: e.transferSize, decoded: e.decodedBodySize }))";

/// The report's metrics per stage: the first two from the page's own frames, the rest from the 1 Hz samples.
const METRICS: &[(&str, &str)] = &[
    ("frameGapFps", "frames/s at the frame gap"),
    ("fps", "frames/s (counted)"),
    ("rendererFps", "renderer fps"),
    ("rendererFrameFps", "renderer frames/s at its frame time"),
    ("rendererCpuFps", "main-thread frames/s at its frame work"),
    ("gpuFps", "GPU frames/s at its frame time"),
    ("drawCalls", "draw calls"),
    ("taskBusyPct", "main-thread busy (%)"),
    ("scriptPct", "script (%)"),
    ("layoutPct", "layout (%)"),
    ("treeCpuPct", "browser tree CPU (%)"),
    ("gpuCpuPct", "GPU process CPU (%)"),
    ("rssRendererMB", "renderer RSS (MB)"),
    ("rssRenderersMB", "renderers RSS, every renderer (MB)"),
    ("rssTreeMB", "tree RSS, sum of processes (MB)"),
    ("rssGpuMB", "GPU process RSS (MB)"),
    ("rssBrowserMB", "browser process RSS (MB)"),
    ("heapMB", "JS heap (MB)"),
    ("backingMB", "JS external, ArrayBuffers (MB)"),
    ("heapTotalMB", "V8 heap total (MB)"),
    ("workersHeapMB", "workers' JS heaps (MB)"),
    ("workersBackingMB", "workers' JS external (MB)"),
    ("vramMB", "GPU memory (MB)"),
    ("vramTexMB", "GPU memory: textures (MB)"),
    ("vramGeomMB", "GPU memory: geometry (MB)"),
    ("simMemoryMB", "sim WASM memory (MB)"),
    ("frameAllocs", "allocations a drawn frame"),
    ("frameAllocsMost", "most allocations in one frame so far"),
    ("domNodes", "DOM nodes"),
];
/// The steady samples' memory keys kept as a series: its name for each, the sample's key.
const SERIES: [(&str, &str); 14] = [
    ("rendererMB", "rssRendererMB"),
    ("renderersMB", "rssRenderersMB"),
    ("treeMB", "rssTreeMB"),
    ("gpuMB", "rssGpuMB"),
    ("heapMB", "heapMB"),
    ("backingMB", "backingMB"),
    ("heapTotalMB", "heapTotalMB"),
    ("workersHeapMB", "workersHeapMB"),
    ("workersBackingMB", "workersBackingMB"),
    ("vramMB", "vramMB"),
    ("vramTexMB", "vramTexMB"),
    ("vramGeomMB", "vramGeomMB"),
    ("simMemoryMB", "simMemoryMB"),
    ("domNodes", "domNodes"),
];

struct Opts {
    runs: usize,
    secs: f64,
    seed: i64,
    reads: Vec<f64>,
    reads_flag: String,
    preset: String,
    hud: String,
    warm: bool,
    headed: bool,
    heapprofile: bool,
    dumps: bool,
    voices: bool,
    prod: bool,
    startup_ms: u64,
    entry_ms: u64,
    grace: f64,
}

pub async fn main(args: Args) -> Res<()> {
    if args.has("help") || args.0.iter().any(|a| a == "-h") {
        println!("{HELP}");
        return Ok(());
    }
    let started = Instant::now();
    let (runs, secs, reads) = if args.has("soak") {
        ("1", "1800", "60,600,1200,1740")
    } else {
        ("2", "150", "30,70,110,140")
    };
    let num = |name: &str, fallback: &str| -> Res<f64> {
        let v = args.flag(name, fallback);
        v.parse::<f64>()
            .ok()
            .filter(|x| x.is_finite())
            .ok_or(format!("--{name} must be a number, not {v:?}"))
    };
    let reads_flag = args.flag("reads", reads);
    let o = Opts {
        runs: num("runs", runs)? as usize,
        secs: num("secs", secs)?,
        seed: num("seed", "7")? as i64,
        reads: if reads_flag == "none" {
            vec![]
        } else {
            let parse = |s: &String| {
                s.parse::<f64>()
                    .map_err(|_| format!("--reads: {s:?} is no number"))
            };
            browser::split(&reads_flag)
                .iter()
                .map(parse)
                .collect::<Res<_>>()?
        },
        reads_flag,
        preset: args.flag("preset", "medium"),
        hud: args.flag("hud", "1"),
        warm: args.has("warm"),
        headed: args.has("headed"),
        heapprofile: args.has("heapprofile"),
        dumps: !args.has("no-dumps"),
        voices: args.has("voices"),
        prod: args.has("prod"),
        startup_ms: (num("startup-timeout", "120")? * 1000.0) as u64,
        entry_ms: (num("entry-timeout", "180")? * 1000.0) as u64,
        grace: num("steady-grace", "30")?,
    };
    if o.runs < 1 || o.secs <= 0.0 || o.startup_ms == 0 || o.entry_ms == 0 || o.grace < 0.0 {
        return Err(
            "--runs and --secs must be positive, the timeouts too (run with --help)".into(),
        );
    }
    if !["low", "medium", "high"].contains(&o.preset.as_str())
        || !["0", "1"].contains(&o.hud.as_str())
    {
        return Err("--preset must be low, medium or high and --hud 0 or 1".into());
    }
    if o.reads.iter().any(|&t| t < 0.0 || t >= o.secs) {
        return Err(format!(
            "--reads: every read must be in the play's {} s",
            o.secs
        ));
    }

    let out = browser::out_dir(&args, "gameplay-");
    let site = o.prod.then(|| {
        args.opt("prod")
            .map(PathBuf::from)
            .unwrap_or_else(|| browser::root().join("web/.site"))
    });
    if let Some(dir) = &site
        && !dir.join("index.html").exists()
    {
        return Err(format!(
            "--prod: no {}/index.html (build it with cargo site --bench)",
            dir.display()
        ));
    }
    let url_given = args.opt("url").filter(|_| site.is_none());
    let server_mode = if site.is_some() {
        "prod"
    } else if url_given.is_some() {
        "url"
    } else {
        "started"
    };
    let server = browser::server(url_given, num("port", "5222")? as u16, site.as_deref()).await?;
    let server_ready_ms = browser::ms_since(started);
    let assets = browser::asset_server();
    // (`quality` and `hud` as the client's URL takes them, so `--preset` and `--hud` are what is drawn.)
    let mut url = format!(
        "{}/?{}&gpustats&quality={}",
        server.url,
        browser::opt_query(&assets),
        o.preset
    );
    if o.hud == "0" {
        url += "&hud=0";
    }
    let save = browser::village_save(&out);
    let env = environment(&o, server_mode, server_ready_ms);

    let mut summaries = Vec::new();
    for n in 1..=o.runs {
        println!(
            "run {n}/{}: {}, {}, {} s of play …",
            o.runs,
            if o.warm { "warm" } else { "cold" },
            o.preset,
            o.secs
        );
        let s = run_once(&o, n, &out, &url, &save, started)
            .await
            .map_err(|e| format!("run {n}: {e}"))?;
        let (g, st) = (|p| at(&s, p), |p| at(&s["stages"]["steady"], p));
        println!(
            "  startup {} ms · entry {} ms",
            g("/timeline/startupMs"),
            g("/timeline/entryMs")
        );
        let gaps = [
            st("/frameGapFps/median"),
            st("/frameGapFps/p95"),
            st("/frameGapFps/p99"),
        ];
        println!(
            "  frames/s at frame gap p50/p95/p99 {} · GPU {} frames/s",
            gaps.join("/"),
            st("/gpuFps/mean")
        );
        let fp = at(&s["memory"]["collected"]["renderer footprint"], "/median");
        println!(
            "  {} samples · collected renderer footprint {fp} MB",
            g("/samples")
        );
        summaries.push(s);
    }
    drop(server);
    browser::write(&out.join("report.md"), report(&o, &env, &summaries, &out));
    browser::write(
        &out.join("summary.json"),
        browser::pretty(&json!({ "environment": env, "runs": summaries })),
    );
    println!("\nwritten to {}", out.display());
    Ok(())
}

/// `raw.jsonl`: every sample, frame, read and request.
#[derive(Clone)]
struct Jsonl(Arc<Mutex<std::fs::File>>);

impl Jsonl {
    fn put(&self, v: &Value) {
        let _ = writeln!(self.0.lock().expect("raw.jsonl"), "{v}");
    }
}

/// The page's requests by id, each event's fields merged in as it comes (four listeners: their order isn't kept).
#[derive(Default)]
struct Net {
    stage: &'static str,
    requests: HashMap<String, Map<String, Value>>,
}

#[derive(Default)]
struct State {
    timeline: Value,
    frames: Vec<(f64, f64, &'static str)>,
    samples: Vec<Value>,
    reads: Vec<Value>,
    boundaries: Vec<Value>,
    entry: Vec<Value>,
    heap_sites: Value,
    entry_heap_sites: Value,
    perf: Value,
    resources: Value,
}

/// The last steady sample: when, its CDP metrics, the tree's and the GPU process's CPU seconds, its frame allocations.
struct Prev {
    at: Instant,
    metrics: HashMap<String, f64>,
    cpu_s: f64,
    gpu_cpu_s: Option<f64>,
    frame_allocs: Value,
}

/// What a run's page calls share.
struct Ctx<'a> {
    o: &'a Opts,
    page: Page,
    browser: &'a Browser,
    pid: u32,
    log: Jsonl,
    dir: &'a Path,
    t0: Instant,
    errors: Arc<Mutex<Vec<String>>>,
    workers: Option<Arc<browser::Workers>>,
}

impl Ctx<'_> {
    async fn worker_heaps(&self) -> Vec<Value> {
        match &self.workers {
            Some(w) => w.heaps().await,
            None => vec![],
        }
    }

    fn at(&self) -> u64 {
        browser::ms_since(self.t0)
    }

    /// Uncaught page errors fail the run (console errors are kept in the summary).
    fn check(&self, stage: &str) -> Res<()> {
        let log = self.errors.lock().expect("log");
        let e: Vec<&str> = log
            .iter()
            .filter(|l| l.starts_with("pageerror"))
            .map(String::as_str)
            .collect();
        if e.is_empty() {
            Ok(())
        } else {
            Err(format!("page error during {stage}: {}", e.join("; ")))
        }
    }

    async fn drain(&self, s: &mut State, stage: &'static str) -> Vec<(f64, f64)> {
        let batch: Vec<(f64, f64)> = eval(&self.page, DRAIN)
            .await
            .ok()
            .and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or_default();
        s.frames.extend(batch.iter().map(|&(t, g)| (t, g, stage)));
        batch
    }

    /// Memory and CPU time at a stage's edge, with a memory-infra dump unless `--no-dumps`.
    async fn boundary(&self, s: &mut State, name: &str) {
        let m = metrics(&self.page).await.unwrap_or_default();
        let tree = procs(self.pid);
        let r = roles(&tree);
        let usage = heap_usage(&self.page).await;
        let game = eval(&self.page, GAME_STATS).await.unwrap_or(Value::Null);
        let census = eval(&self.page, CENSUS).await.unwrap_or(Value::Null);
        let canvases = eval(&self.page, CANVASES).await.unwrap_or(Value::Null);
        let wh = self.worker_heaps().await;
        let dump = if self.o.dumps {
            match memory_dump(self.browser, false).await {
                Ok(d) => {
                    json!({ "renderer": pick(&d, r.renderer), "gpu": pick(&d, r.gpu), "browser": pick(&d, r.browser) })
                }
                Err(e) => json!({ "error": e }),
            }
        } else {
            Value::Null
        };
        let b = json!({
            "type": "boundary", "stage": name, "at": self.at(),
            "treeRssMB": sum_mb(&tree.iter().collect::<Vec<_>>()), "rendererRssMB": rss(r.renderer),
            "renderersRssMB": sum_mb(&r.renderers), "rendererProcs": r.renderers.len(),
            "gpuRssMB": rss(r.gpu), "browserRssMB": rss(r.browser),
            "heapMB": mb(m.get("JSHeapUsedSize").copied()), "backingMB": mb(usage["backingStorageSize"].as_f64()),
            "heapTotalMB": mb(usage["totalSize"].as_f64()), "vramMB": mb(game["vram"]["total"].as_f64()),
            "vramTexMB": mb(game["vram"]["tex"].as_f64()), "simMemoryMB": mb(game["simMemoryBytes"].as_f64()),
            "canvases": canvases["canvases"], "canvasMB": canvases["canvasMB"], "canvasLargest": canvases["largest"],
            "workers": wh, "workersHeapMB": browser::workers_sum(&wh, "usedMB"),
            "workersBackingMB": browser::workers_sum(&wh, "backingMB"),
            "domNodes": m.get("Nodes"), "procs": tree.len(),
            "treeCpuS": round(tree.iter().map(|p| p.cpu_s).sum(), 2), "census": census, "dump": dump,
        });
        self.log.put(&b);
        s.boundaries.push(b);
    }

    /// A collected read: the game paused, what the page counts read, every heap collected and the allocators asked
    /// to give back what they can, then the footprints and allocators measured, and the game set going again at the
    /// speed it had. Each step has a time limit: a step that misses costs the read that number, not the run.
    async fn read(&self, t: f64) -> Value {
        let (began, p) = (Instant::now(), &self.page);
        let mut missed = Vec::new();
        // (The top bar's speed buttons are speeds 0 to 4 in turn, as their keys.)
        let speed = within(&mut missed, "speed", 15_000, eval(p, SPEED))
            .await
            .and_then(|v| v.as_i64())
            .unwrap_or(-1);
        let _ = browser::key(p, "0").await;
        browser::sleep(1000).await;
        let uncollected = footprint(roles(&procs(self.pid)).renderer.map(|r| r.pid)).await;
        // (Read before the collection, so what reading them makes is collected too.)
        let counts = within(&mut missed, "counts", 15_000, eval(p, COUNTS))
            .await
            .unwrap_or(Value::Null);
        let game = within(&mut missed, "game stats", 15_000, eval(p, GAME_STATS))
            .await
            .unwrap_or(Value::Null);
        let census = within(&mut missed, "census", 15_000, eval(p, CENSUS))
            .await
            .unwrap_or(Value::Null);
        for pressure in [false, false, true] {
            if pressure {
                // (Chrome's answer to a machine short of memory: caches dropped, free pages given back, V8 collects.)
                let note = cdp(
                    p,
                    "Memory.simulatePressureNotification",
                    json!({ "level": "critical" }),
                );
                within(&mut missed, "memory pressure", 15_000, note).await;
                browser::sleep(2000).await;
            }
            let gc = cdp(p, "HeapProfiler.collectGarbage", json!({}));
            within(&mut missed, "collect garbage", 15_000, gc).await;
            if let Some(w) = &self.workers {
                let gc = async {
                    w.collect().await;
                    Ok::<_, String>(())
                };
                within(&mut missed, "collect the workers' garbage", 15_000, gc).await;
            }
        }
        browser::sleep(500).await;
        let tree = procs(self.pid);
        let r = roles(&tree);
        let renderer_fp = footprint(r.renderer.map(|x| x.pid)).await;
        let gpu_fp = footprint(r.gpu.map(|x| x.pid)).await;
        let dump = match within(
            &mut missed,
            "memory dump",
            60_000,
            memory_dump(self.browser, true),
        )
        .await
        {
            Some(d) => json!({ "renderer": pick(&d, r.renderer), "gpu": pick(&d, r.gpu) }),
            None => json!({ "error": missed.last().map_or(Value::Null, |m| m["why"].clone()) }),
        };
        let usage = cdp(p, "Runtime.getHeapUsage", json!({}));
        let usage = within(&mut missed, "heap usage", 15_000, usage)
            .await
            .unwrap_or(Value::Null);
        let wh = match &self.workers {
            Some(w) => {
                let heaps = async { Ok::<_, String>(w.heaps().await) };
                within(&mut missed, "workers' heaps", 15_000, heaps).await
            }
            None => None,
        };
        let paused = within(&mut missed, "paused minute", 15_000, eval(p, MINUTE))
            .await
            .unwrap_or(Value::Null);
        let _ = browser::key(p, &(if speed > 0 { speed } else { 1 }).to_string()).await;
        let storage: Vec<&Value> = census["storage"]
            .as_object()
            .map(|m| m.values().collect())
            .unwrap_or_default();
        let total = |k: &str| mb(Some(storage.iter().filter_map(|s| s[k].as_f64()).sum()));
        let census = if census.is_null() {
            Value::Null
        } else {
            json!({
                "cpuMB": total("bytes"), "gpuMB": total("gpuBytes"), "textureLevelsMB": mb(census["textureLevels"].as_f64()),
                "modelPiecesMB": mb(census["modelFiles"]["pieceBytes"].as_f64()),
                "modelClipsMB": mb(census["modelFiles"]["clipBytes"].as_f64()),
            })
        };
        let read = json!({
            "type": "read", "t": t, "at": self.at(), "ms": browser::ms_since(began),
            // (The sim's clock unmoved over the read: the pause held.)
            "held": (!counts["minute"].is_null() && !paused.is_null()).then(|| counts["minute"] == paused),
            "speedKey": speed, "rendererFootprintMB": renderer_fp, "rendererUncollectedMB": uncollected,
            "gpuFootprintMB": gpu_fp, "rendererRssMB": rss(r.renderer), "gpuRssMB": rss(r.gpu),
            "renderer": dump["renderer"], "gpu": dump["gpu"], "dumpError": dump["error"],
            "heapMB": mb(usage["usedSize"].as_f64()), "backingMB": mb(usage["backingStorageSize"].as_f64()),
            "workersHeapMB": wh.as_deref().map(|w| browser::workers_sum(w, "usedMB")),
            "workersBackingMB": wh.as_deref().map(|w| browser::workers_sum(w, "backingMB")), "workers": wh,
            "simWasmMB": mb(game["simMemoryBytes"].as_f64()), "vramMB": mb(game["vram"]["total"].as_f64()),
            "census": census, "counts": counts, "missed": missed,
        });
        self.log.put(&read);
        read
    }
}

/// One full run: launch, menus, the save entered, `--secs` of play, shutdown. A failed stage fails the run.
async fn run_once(
    o: &Opts,
    n: usize,
    out: &Path,
    url: &str,
    save: &Path,
    t0: Instant,
) -> Res<Value> {
    let dir = out.join(format!("run{n}"));
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let raw_path = dir.join("raw.jsonl");
    let log = Jsonl(Arc::new(Mutex::new(
        std::fs::File::create(&raw_path).map_err(|e| e.to_string())?,
    )));
    let launch_at = Instant::now();
    let launch = Launch {
        headless: !o.headed,
        throughput: false,
        profile: None,
        size: (1280, 720),
    };
    let mut chrome = browser::launch(launch).await?;
    let mut s = State::default();
    s.timeline["launchMs"] = json!(browser::ms_since(launch_at));
    let version = chrome
        .browser
        .version()
        .await
        .map(|v| v.product)
        .unwrap_or_default();
    let net = Arc::new(Mutex::new(Net {
        stage: "startup",
        ..Net::default()
    }));
    let mut errors = Arc::default();
    let seen: Arc<Mutex<Vec<Value>>> = Arc::default();
    let done = async {
        let pid = chrome.pid().ok_or("no browser process id")?;
        let page = chrome.page(None).await?;
        errors = browser::page_log(&page, false).await?;
        // Each worker as it starts (its name, the stage, ms from the bench's start), and its heap from then on.
        let on_start = {
            let (seen, net, log) = (seen.clone(), net.clone(), log.clone());
            move |name: &str| {
                let stage = net.lock().expect("net").stage;
                let w = json!({ "worker": name, "stage": stage, "at": browser::ms_since(t0) });
                log.put(
                    &json!({ "type": "worker", "worker": name, "stage": stage, "at": w["at"] }),
                );
                seen.lock().expect("seen").push(w);
            }
        };
        let workers = match browser::Workers::watch(&chrome, &page, on_start).await {
            Ok(w) => Some(Arc::new(w)),
            Err(e) => {
                eprintln!("  (the workers' heaps not measured: {e})");
                None
            }
        };
        let c = Ctx {
            o,
            page,
            browser: &chrome.browser,
            pid,
            log: log.clone(),
            dir: &dir,
            t0,
            errors: errors.clone(),
            workers,
        };
        stages(&c, &mut s, url, save, &net, launch_at).await
    }
    .await;
    chrome.close().await;
    done?;

    let samples = &s.samples;
    let mut per_stage = Map::new();
    for stage in STAGES {
        let own: Vec<&Value> = samples.iter().filter(|x| x["stage"] == stage).collect();
        let times: Vec<(f64, f64)> = s
            .frames
            .iter()
            .filter(|f| f.2 == stage)
            .map(|f| (f.0, f.1))
            .collect();
        let mut st = json!({
            "frames": times.len(),
            "frameGapFps": rate_stats(stats(times.iter().map(|f| Some(f.1)))),
            "fps": stats(per_second_fps(&times.iter().map(|f| f.0).collect::<Vec<_>>()).into_iter().map(Some)),
        });
        for (key, _) in &METRICS[2..] {
            // (`rendererFps` is sampled as a rate already: no `rendererMs` to turn into one.)
            st[*key] = match key.strip_suffix("Fps").filter(|_| *key != "rendererFps") {
                // (Sampled as a time in ms, reported as the rate it allows.)
                Some(t) => rate_stats(stats(
                    own.iter().map(|x| x["metrics"][format!("{t}Ms")].as_f64()),
                )),
                None => stats(own.iter().map(|x| x["metrics"][*key].as_f64())),
            };
        }
        per_stage.insert(stage.into(), st);
    }
    let series: Vec<Value> = samples
        .iter()
        .map(|x| {
            let mut e = json!({ "t": x["t"] });
            SERIES
                .iter()
                .for_each(|(k, from)| e[*k] = x["metrics"][*from].clone());
            e
        })
        .collect();
    // Each series' first and last sample's value, its peak and growth, flat: `rendererStartMB`, `domNodesEnd`.
    let mut memory = Map::new();
    let (first, last_one) = (series.first(), series.last());
    for (k, _) in SERIES {
        let peak = series.iter().filter_map(|e| e[k].as_f64()).reduce(f64::max);
        let (a, b) = (
            first.map_or(&Value::Null, |e| &e[k]),
            last_one.map_or(&Value::Null, |e| &e[k]),
        );
        let growth = a.as_f64().zip(b.as_f64()).map(|(a, b)| round(b - a, 1));
        let name = |what: &str| match k.strip_suffix("MB") {
            Some(base) => format!("{base}{what}MB"),
            None => format!("{k}{what}"),
        };
        memory.insert(name("Start"), a.clone());
        memory.insert(name("End"), b.clone());
        memory.insert(name("Peak"), json!(peak));
        memory.insert(name("Growth"), json!(growth));
    }
    let entry_peak: Map<String, Value> = [
        "rendererMB",
        "renderersMB",
        "gpuMB",
        "heapMB",
        "backingMB",
        "workersHeapMB",
        "workersBackingMB",
    ]
    .iter()
    .map(|k| {
        (
            k.to_string(),
            json!(
                s.entry
                    .iter()
                    .filter_map(|e| e[*k].as_f64())
                    .reduce(f64::max)
            ),
        )
    })
    .collect();

    // The decoded bytes from the page's resource timings, by the stage their start falls in (the page's clock).
    let marks = (
        s.timeline["pageMarks"]["menu"].as_f64(),
        s.timeline["pageMarks"]["entered"].as_f64(),
    );
    let resource_stage = |start: f64| match marks {
        (Some(m), _) if start < m => "startup",
        (_, Some(e)) if start < e => "entry",
        (_, Some(_)) => "steady",
        _ => "startup",
    };
    let resources: Vec<&Value> = s
        .resources
        .as_array()
        .map(|a| a.iter().collect())
        .unwrap_or_default();
    let net: Vec<Value> = std::mem::take(&mut net.lock().expect("net").requests)
        .into_values()
        .map(Value::Object)
        .filter(|r| {
            r["url"].is_string() && (r.get("encodedBytes").is_some() || r.get("failed").is_some())
        })
        .collect();
    net.iter()
        .for_each(|r| log.put(&json!({ "type": "net", "request": r })));
    let bytes = |r: &Value| r["encodedBytes"].as_f64().unwrap_or(0.0);
    let mut per_stage_net = Map::new();
    for stage in STAGES {
        let mut own: Vec<&Value> = net.iter().filter(|r| r["stage"] == stage).collect();
        let mut by_type = Map::new();
        for r in &own {
            let t = r["type"].as_str().unwrap_or("other").to_string();
            let n = by_type.get(&t).and_then(Value::as_u64).unwrap_or(0) + 1;
            by_type.insert(t, json!(n));
        }
        own.sort_by(|a, b| bytes(b).total_cmp(&bytes(a)));
        let decoded: f64 = resources
            .iter()
            .filter(|e| {
                e["start"]
                    .as_f64()
                    .is_some_and(|t| resource_stage(t) == stage)
            })
            .filter_map(|e| e["decoded"].as_f64())
            .sum();
        let biggest: Vec<Value> = own
            .iter()
            .take(8)
            .map(|r| json!({ "url": short_url(r["url"].as_str().unwrap_or("")), "bytes": bytes(r), "type": r["type"] }))
            .collect();
        per_stage_net.insert(stage.into(), json!({
            "requests": own.len(), "encodedKB": round(own.iter().map(|r| bytes(r)).sum::<f64>() / 1024.0, 0),
            "decodedKB": round(decoded / 1024.0, 0),
            "fromCache": own.iter().filter(|r| r["fromCache"] == true).count(), "byType": by_type,
            "external": own.iter().filter(|r| external(&r["url"])).count(), "biggest": biggest,
        }));
    }
    let external: Vec<&Value> = net
        .iter()
        .map(|r| &r["url"])
        .filter(|u| external(u))
        .collect();
    let last = samples.last().map_or(&Value::Null, |x| &x["metrics"]);
    let page_log = errors.lock().expect("log").clone();
    for (k, v) in [
        ("series", json!(series)),
        ("entrySamples", json!(s.entry.len())),
        ("entryPeak", json!(entry_peak)),
        ("collected", collected_stats(&s.reads)),
        ("reads", json!(s.reads)),
        ("boundaries", json!(s.boundaries)),
    ] {
        memory.insert(k.into(), v);
    }
    let summary = json!({
        "run": n, "runType": if o.warm { "warm" } else { "cold" }, "browserVersion": version, "url": url,
        "seed": o.seed, "played": { "home": "village", "household": "Novak" }, "preset": o.preset, "hud": o.hud,
        "viewport": "1280x720@1", "timeline": s.timeline, "backend": last["backend"], "presetDrawn": last["preset"],
        "renderSize": last["renderWidth"].as_f64().map(|w| format!("{w}x{}", f(&last["renderHeight"]))),
        "pageLog": page_log, "stages": per_stage,
        "memory": memory,
        "heapSites": s.heap_sites, "entryHeapSites": s.entry_heap_sites, "workersSeen": *seen.lock().expect("seen"),
        "net": { "perStage": per_stage_net, "total": net.len(), "external": external.len(), "externalUrls": external,
            "disk": { "available": false, "reason": "macOS: per-process disk I/O needs root (fs_usage); not faked" } },
        "perf": s.perf, "raw": raw_path, "samples": samples.len(),
    });
    browser::write(&dir.join("summary.json"), browser::pretty(&summary));
    Ok(summary)
}

/// The run's three stages on the page, filling `s`.
async fn stages(
    c: &Ctx<'_>,
    s: &mut State,
    url: &str,
    save: &Path,
    net: &Arc<Mutex<Net>>,
    launch_at: Instant,
) -> Res<()> {
    let (o, page) = (c.o, &c.page);
    let begin = json!({ "type": "stage", "stage": "startup", "event": "begin", "at": c.at(), "launchMs": s.timeline["launchMs"] });
    c.log.put(&begin);
    browser::init(
        page,
        &browser::settings_script(if o.voices { "voices: true" } else { "" }),
    )
    .await?;
    browser::init(page, &browser::seeded(o.seed)).await?;
    browser::init(page, FRAME_RECORDER).await?;
    cdp(page, "Performance.enable", json!({})).await?;
    watch_net(page, net.clone(), c.t0).await?;
    // (No response bodies kept for DevTools: kept, they are the renderer's memory, which a player's tab hasn't.)
    cdp(
        page,
        "Network.enable",
        json!({ "maxTotalBufferSize": 0, "maxResourceBufferSize": 0 }),
    )
    .await?;

    let menu =
        "!!document.querySelector('.main-menu, .menu') && !document.querySelector('.loading')";
    if o.warm {
        // (The browser's cache primed by a first load before the measured one.)
        browser::goto(page, url).await?;
        browser::wait(page, menu, o.startup_ms, 100).await?;
        browser::sleep(2000).await;
        browser::goto(page, "about:blank").await?;
    }
    browser::goto(page, url).await?;
    browser::wait(page, menu, o.startup_ms, 100).await?;
    s.timeline["startupMs"] = json!(browser::ms_since(launch_at));
    s.timeline["pageMarks"]["menu"] = eval(page, "performance.now()").await?;
    let n = c.drain(s, "startup").await.len();
    let end = json!({ "type": "stage", "stage": "startup", "event": "end", "at": c.at(), "ms": s.timeline["startupMs"], "frames": n });
    c.log.put(&end);
    c.boundary(s, "startup").await;
    c.check("startup")?;

    // ---- entry: timed from Load game; `entryMs` from Continue pressed to the game up.
    net.lock().expect("net").stage = "entry";
    let entry_from = Instant::now();
    c.log
        .put(&json!({ "type": "stage", "stage": "entry", "event": "begin", "at": c.at() }));
    if o.heapprofile {
        // (Collected objects included: what the entry allocated, not what it kept.)
        heap_start(c, "entry", true).await;
    }
    // The entry's peaks: the renderer's RSS and the page's heap twice a second until the game is up.
    let stop = Arc::new(AtomicBool::new(false));
    let sampler = tokio::spawn({
        let (page, stop, log, pid, workers) = (
            page.clone(),
            stop.clone(),
            c.log.clone(),
            c.pid,
            c.workers.clone(),
        );
        async move {
            let mut out = Vec::new();
            while !stop.load(Ordering::Relaxed) {
                let t = Instant::now();
                let tree = procs(pid);
                let r = roles(&tree);
                let u = heap_usage(&page).await;
                let wh = match &workers {
                    Some(w) => w.heaps().await,
                    None => vec![],
                };
                let e = json!({ "type": "entrySample", "t": round((t - entry_from).as_secs_f64(), 2),
                    "rendererMB": rss(r.renderer), "renderersMB": sum_mb(&r.renderers), "gpuMB": rss(r.gpu),
                    "heapMB": mb(u["usedSize"].as_f64()), "backingMB": mb(u["backingStorageSize"].as_f64()),
                    "workersHeapMB": browser::workers_sum(&wh, "usedMB"),
                    "workersBackingMB": browser::workers_sum(&wh, "backingMB") });
                log.put(&e);
                out.push(e);
                browser::sleep(500u64.saturating_sub(browser::ms_since(t))).await;
            }
            out
        }
    });
    let entered = async {
        browser::import_save(page, save, o.entry_ms).await?;
        let pressed = Instant::now();
        browser::click(
            page,
            "document.querySelector('button.continue')",
            o.entry_ms,
        )
        .await?;
        let up = "!!document.querySelector('.hud-root') && !document.querySelector('.loading')";
        browser::wait(page, up, o.entry_ms, 100).await?;
        Ok::<_, String>(pressed)
    }
    .await;
    stop.store(true, Ordering::Relaxed);
    s.entry = sampler.await.unwrap_or_default();
    let pressed = entered?;
    s.timeline["entryMs"] = json!(browser::ms_since(pressed));
    s.timeline["entryStageMs"] = json!(browser::ms_since(entry_from));
    if o.heapprofile {
        s.entry_heap_sites = heap_stop(c, "entry", "heapprofile-entry.json").await;
    }
    s.timeline["pageMarks"]["entered"] = eval(page, "performance.now()").await?;
    let n = c.drain(s, "entry").await.len();
    let end = json!({ "type": "stage", "stage": "entry", "event": "end", "at": c.at(), "ms": s.timeline["entryMs"], "frames": n });
    c.log.put(&end);
    c.boundary(s, "entry").await;
    c.check("entry")?;

    // ---- steady: `--secs` of play, sampled every second; from after the entry's dump, which pauses the processes.
    net.lock().expect("net").stage = "steady";
    let steady_from = Instant::now();
    c.log
        .put(&json!({ "type": "stage", "stage": "steady", "event": "begin", "at": c.at() }));
    if o.heapprofile {
        heap_start(c, "steady", false).await;
    }
    let mut pending = o.reads.clone();
    pending.sort_by(f64::total_cmp);
    let mut read_ms = 0u64;
    let played = |read_ms: u64| browser::ms_since(steady_from).saturating_sub(read_ms) as f64;
    let mut prev: Option<Prev> = None;
    let mut i = 0u64;
    while played(read_ms) < o.secs * 1000.0 {
        if let Some(&t) = pending.first()
            && played(read_ms) >= t * 1000.0
        {
            pending.remove(0);
            c.drain(s, "steady").await;
            let from = Instant::now();
            let r = c.read(t).await;
            c.drain(s, "read").await;
            read_ms += browser::ms_since(from);
            // (The next sample's deltas would span the read.)
            prev = None;
            let held = if r["held"] == false {
                ", the pause did not hold"
            } else {
                ""
            };
            let took = r["ms"].as_f64().unwrap_or(0.0) / 1000.0;
            let (rf, gf) = (f(&r["rendererFootprintMB"]), f(&r["gpuFootprintMB"]));
            println!("  read at {t} s: renderer {rf} MB, GPU process {gf} MB ({took:.1} s{held})");
            s.reads.push(r);
        }
        let target = steady_from + Duration::from_millis(read_ms + (i + 1) * 1000);
        let at = Instant::now();
        let secs_in = played(read_ms) / 1000.0;
        let m = metrics(page)
            .await
            .map_err(|e| format!("Performance.getMetrics failed at {secs_in:.0} s: {e}"))?;
        let game = eval(page, GAME_STATS)
            .await
            .map_err(|e| format!("page gone at {secs_in:.0} s: {e}"))?;
        if game.is_null() {
            return Err(
                "window.__gameStats() is missing: not a bench build, or the game is not up".into(),
            );
        }
        let tree = procs(c.pid);
        let r = roles(&tree);
        let usage = heap_usage(page).await;
        let wh = c.worker_heaps().await;
        let cpu_s: f64 = tree.iter().map(|p| p.cpu_s).sum();
        let dt = prev
            .as_ref()
            .map(|p| (at - p.at).as_secs_f64())
            .filter(|&d| d > 0.0);
        // (CDP's durations and `ps`'s CPU times are cumulative seconds: the interval's share is a delta.)
        let pct = |now: Option<f64>, before: Option<f64>, places| {
            Some(round((now? - before?) / dt? * 100.0, places))
        };
        let busy = |k: &str| {
            pct(
                m.get(k).copied(),
                prev.as_ref().and_then(|p| p.metrics.get(k).copied()),
                2,
            )
        };
        let g = |k: &str, places| game[k].as_f64().map(|x| round(x, places));
        let sample = json!({ "type": "sample", "stage": "steady", "t": round(secs_in, 3), "at": c.at(), "metrics": {
            "taskBusyPct": busy("TaskDuration"), "scriptPct": busy("ScriptDuration"), "layoutPct": busy("LayoutDuration"),
            "heapMB": mb(m.get("JSHeapUsedSize").copied()), "backingMB": mb(usage["backingStorageSize"].as_f64()),
            "heapTotalMB": mb(usage["totalSize"].as_f64()), "workersHeapMB": browser::workers_sum(&wh, "usedMB"),
            "workersBackingMB": browser::workers_sum(&wh, "backingMB"), "domNodes": m.get("Nodes"), "documents": m.get("Documents"),
            // (The sum counts shared pages once per process: the renderer's own RSS is the number to read.)
            "rssTreeMB": sum_mb(&tree.iter().collect::<Vec<_>>()), "rssRendererMB": rss(r.renderer),
            "rssRenderersMB": sum_mb(&r.renderers), "rendererProcs": r.renderers.len(), "rssGpuMB": rss(r.gpu),
            "rssBrowserMB": rss(r.browser), "procs": tree.len(),
            "treeCpuPct": pct(Some(cpu_s), prev.as_ref().map(|p| p.cpu_s), 1),
            "gpuCpuPct": pct(r.gpu.map(|p| p.cpu_s), prev.as_ref().and_then(|p| p.gpu_cpu_s), 1),
            "gpuMs": game["gpuMs"], "rendererFps": g("fps", 2), "rendererFrameMs": g("frameMs", 2),
            "rendererCpuMs": g("cpuMs", 2), "drawCalls": game["drawCalls"], "renderWidth": game["renderWidth"],
            "renderHeight": game["renderHeight"], "renderScale": g("renderScale", 3), "backend": game["backend"],
            "preset": game["preset"], "vramMB": mb(game["vram"]["total"].as_f64()),
            "vramTexMB": mb(game["vram"]["tex"].as_f64()), "vramGeomMB": mb(game["vram"]["geom"].as_f64()),
            "simMemoryMB": mb(game["simMemoryBytes"].as_f64()),
            // (The client's counting allocator: a drawn frame's allocations over this second, and the most so far.)
            "frameAllocs": frame_allocs_since(prev.as_ref().map(|p| &p.frame_allocs), &game["frameAllocs"]),
            "frameAllocsMost": game["frameAllocs"]["most"],
        }});
        c.log.put(&sample);
        s.samples.push(sample);
        if i == 0 {
            let list: Vec<Value> = tree
                .iter()
                .map(|p| json!({ "pid": p.pid, "role": role_of(p), "mb": rss(Some(p)), "command": p.command.chars().take(140).collect::<String>() }))
                .collect();
            c.log
                .put(&json!({ "type": "procs", "stage": "steady", "tree": list }));
        }
        let (gpu_cpu_s, frame_allocs) = (r.gpu.map(|p| p.cpu_s), game["frameAllocs"].clone());
        prev = Some(Prev {
            at,
            metrics: m,
            cpu_s,
            gpu_cpu_s,
            frame_allocs,
        });
        for (t, gap) in c.drain(s, "steady").await {
            c.log
                .put(&json!({ "type": "frame", "stage": "steady", "t": t, "gap": gap }));
        }
        c.check("steady state")?;
        tokio::time::sleep_until(target.into()).await;
        i += 1;
    }
    let steady_ms = played(read_ms);
    s.timeline["steadyMs"] = json!(steady_ms);
    s.timeline["readsMs"] = json!(read_ms);
    s.timeline["steadySamples"] = json!(s.samples.len());
    if o.heapprofile {
        s.heap_sites = heap_stop(c, "steady", "heapprofile.json").await;
    }
    c.drain(s, "steady").await;

    // ---- the window is fully covered, or this is not a measurement.
    let steady: Vec<f64> = s
        .frames
        .iter()
        .filter(|f| f.2 == "steady")
        .map(|f| f.0)
        .collect();
    let span = steady
        .last()
        .zip(steady.first())
        .map_or(0.0, |(b, a)| b - a);
    let (secs, played_s, n) = (o.secs, steady_ms / 1000.0, s.samples.len());
    let fails = [
        (
            played_s < secs,
            format!("the play lasted {played_s:.1} s, less than {secs} s"),
        ),
        (
            played_s > secs + o.grace,
            format!("the play overran: {played_s:.1} s > {secs} + {} s", o.grace),
        ),
        (
            (n as f64) < secs,
            format!("only {n} samples in {played_s:.0} s (need {secs})"),
        ),
        (
            span < secs * 950.0,
            format!(
                "frames cover only {:.1} s of the {secs} s of play",
                span / 1000.0
            ),
        ),
    ];
    if let Some((_, why)) = fails.into_iter().find(|f| f.0) {
        return Err(why);
    }
    s.timeline["steadyFrameSpanMs"] = json!(span.round());
    s.perf = eval(
        page,
        "(async () => (await window.__perfReport?.()) ?? null)()",
    )
    .await
    .unwrap_or(Value::Null);
    s.resources = eval(page, RESOURCES).await.unwrap_or(json!([]));
    c.boundary(s, "steadyEnd").await;
    c.log.put(&json!({ "type": "stage", "stage": "steady", "event": "end", "at": c.at(), "ms": steady_ms }));
    c.log.put(&json!({ "type": "perf", "report": s.perf }));
    c.log
        .put(&json!({ "type": "resources", "entries": s.resources }));
    Ok(())
}

/// Every request's URL, type, stage, status, cache and bytes, from CDP's Network events.
async fn watch_net(page: &Page, net: Arc<Mutex<Net>>, t0: Instant) -> Res<()> {
    enum E {
        Sent(Arc<EventRequestWillBeSent>),
        Got(Arc<EventResponseReceived>),
        Done(Arc<EventLoadingFinished>),
        Failed(Arc<EventLoadingFailed>),
    }
    let err = |e: chromiumoxide::error::CdpError| e.to_string();
    let mut all = futures::stream::select_all([
        page.event_listener::<EventRequestWillBeSent>()
            .await
            .map_err(err)?
            .map(E::Sent)
            .boxed(),
        page.event_listener::<EventResponseReceived>()
            .await
            .map_err(err)?
            .map(E::Got)
            .boxed(),
        page.event_listener::<EventLoadingFinished>()
            .await
            .map_err(err)?
            .map(E::Done)
            .boxed(),
        page.event_listener::<EventLoadingFailed>()
            .await
            .map_err(err)?
            .map(E::Failed)
            .boxed(),
    ]);
    tokio::spawn(async move {
        while let Some(e) = all.next().await {
            let mut n = net.lock().expect("net");
            let (stage, at) = (n.stage, browser::ms_since(t0));
            let (id, fields) = match &e {
                E::Sent(e) => {
                    let kind = e
                        .r#type
                        .as_ref()
                        .map(|t| AsRef::<str>::as_ref(t).to_string());
                    let r = &e.request;
                    (
                        &e.request_id,
                        json!({ "url": r.url, "method": r.method, "type": kind, "stage": stage, "wallAt": at }),
                    )
                }
                E::Got(e) => {
                    let r = &e.response;
                    let cached =
                        r.from_disk_cache == Some(true) || r.from_service_worker == Some(true);
                    let fields = json!({ "status": r.status, "mime": r.mime_type, "fromCache": cached, "protocol": r.protocol });
                    (&e.request_id, fields)
                }
                E::Done(e) => (
                    &e.request_id,
                    json!({ "encodedBytes": e.encoded_data_length, "finishedAt": at }),
                ),
                E::Failed(e) => (&e.request_id, json!({ "failed": e.error_text })),
            };
            if let Value::Object(fields) = fields {
                n.requests
                    .entry(id.inner().clone())
                    .or_default()
                    .extend(fields);
            }
        }
    });
    Ok(())
}

/// A request off the machine (http(s), not localhost): the game should make none at runtime.
fn external(url: &Value) -> bool {
    let u = url.as_str().unwrap_or("");
    let host = u
        .split("://")
        .nth(1)
        .and_then(|r| r.split(['/', '?']).next())
        .unwrap_or("");
    let port = |(h, p): &(&str, &str)| {
        !h.is_empty() && !p.is_empty() && p.chars().all(|c| c.is_ascii_digit())
    };
    let host = host.rsplit_once(':').filter(port).map_or(host, |(h, _)| h);
    (u.starts_with("http://") || u.starts_with("https://"))
        && !["localhost", "127.0.0.1", "[::1]"].contains(&host)
}

fn short_url(u: &str) -> String {
    let path = u
        .split("://")
        .nth(1)
        .and_then(|r| r.find('/').map(|i| &r[i..]))
        .unwrap_or(u);
    path.chars().take(120).collect()
}

async fn metrics(page: &Page) -> Res<HashMap<String, f64>> {
    let r = cdp(page, "Performance.getMetrics", json!({})).await?;
    let pairs = r["metrics"].as_array().into_iter().flatten();
    Ok(pairs
        .filter_map(|m| Some((m["name"].as_str()?.to_string(), m["value"].as_f64()?)))
        .collect())
}

/// V8's own accounting: the only CDP call that sees the ArrayBuffers behind typed arrays. Null when the page is gone.
async fn heap_usage(page: &Page) -> Value {
    cdp(page, "Runtime.getHeapUsage", json!({}))
        .await
        .unwrap_or(Value::Null)
}

async fn heap_start(c: &Ctx<'_>, stage: &str, collected: bool) {
    let p = json!({ "samplingInterval": 32768, "includeObjectsCollectedByMajorGC": collected, "includeObjectsCollectedByMinorGC": collected });
    let started = async {
        cdp(&c.page, "HeapProfiler.enable", json!({})).await?;
        cdp(&c.page, "HeapProfiler.startSampling", p).await
    };
    if let Err(e) = started.await {
        c.log
            .put(&json!({ "type": "heapprofile", "stage": stage, "error": e }));
    }
}

/// The profile written to `file` in the run's folder; its top sites.
async fn heap_stop(c: &Ctx<'_>, stage: &str, file: &str) -> Value {
    match cdp(&c.page, "HeapProfiler.stopSampling", json!({})).await {
        Ok(r) => {
            browser::write(&c.dir.join(file), r["profile"].to_string());
            let rows = top_allocations(&r["profile"]);
            c.log
                .put(&json!({ "type": "heapprofile", "stage": stage, "rows": rows }));
            rows
        }
        Err(e) => {
            c.log
                .put(&json!({ "type": "heapprofile", "stage": stage, "error": e }));
            Value::Null
        }
    }
}

/// The heap profile's self sizes by call site, top 20 (a stack, not recursion: a profile nests thousands deep).
fn top_allocations(profile: &Value) -> Value {
    let mut by_site: HashMap<String, f64> = HashMap::new();
    let mut stack: Vec<&Value> = profile.get("head").into_iter().collect();
    while let Some(node) = stack.pop() {
        let cf = &node["callFrame"];
        let name = cf["functionName"]
            .as_str()
            .filter(|s| !s.is_empty())
            .unwrap_or("(anonymous)");
        let line = cf["lineNumber"].as_i64().unwrap_or(-1) + 1;
        let site = format!(
            "{name} {}:{line}",
            short_url(cf["url"].as_str().unwrap_or(""))
        );
        *by_site.entry(site).or_default() += node["selfSize"].as_f64().unwrap_or(0.0);
        stack.extend(node["children"].as_array().into_iter().flatten());
    }
    let mut rows: Vec<(String, f64)> = by_site.into_iter().collect();
    rows.sort_by(|a, b| b.1.total_cmp(&a.1));
    rows.into_iter()
        .take(20)
        .map(|(site, b)| json!({ "site": site, "mb": mb(Some(b)) }))
        .collect()
}

/// Chrome's memory-infra dump of every process (tracing on for the dump alone), keyed by pid. `deterministic`: each
/// process collects its garbage first. It pauses each process for a moment.
async fn memory_dump(b: &Browser, deterministic: bool) -> Res<Map<String, Value>> {
    let call = |m: &'static str, p: Value| async move {
        b.execute(raw(m, p))
            .await
            .map(|r| r.result)
            .map_err(|e| format!("{m}: {e}"))
    };
    let mut complete = b
        .event_listener::<EventTracingComplete>()
        .await
        .map_err(|e| e.to_string())?;
    let config = json!({ "includedCategories": ["disabled-by-default-memory-infra"], "excludedCategories": ["*"],
        "memoryDumpConfig": { "triggers": [] } });
    call(
        "Tracing.start",
        json!({ "traceConfig": config, "transferMode": "ReturnAsStream", "streamFormat": "json" }),
    )
    .await?;
    let dumped = call(
        "Tracing.requestMemoryDump",
        json!({ "deterministic": deterministic, "levelOfDetail": "detailed" }),
    )
    .await;
    call("Tracing.end", json!({})).await?;
    dumped?;
    let done = tokio::time::timeout(Duration::from_secs(60), complete.next())
        .await
        .ok()
        .flatten();
    let stream = json!(
        done.ok_or("no Tracing.tracingComplete")?
            .stream
            .as_ref()
            .ok_or("the trace has no stream")?
    );
    let mut text = String::new();
    loop {
        let c = call("IO.read", json!({ "handle": stream, "size": 4 << 20 })).await?;
        if c["base64Encoded"] == true {
            return Err("the trace came base64-encoded".into());
        }
        text += c["data"].as_str().unwrap_or("");
        if c["eof"] == true {
            break;
        }
    }
    let _ = call("IO.close", json!({ "handle": stream })).await;
    Ok(parse_dump(
        &serde_json::from_str(&text).map_err(|e| format!("the trace: {e}"))?,
    ))
}

/// Each process's allocators (MB: every top level, and two levels down where 1 MB or more) and its totals.
fn parse_dump(trace: &Value) -> Map<String, Value> {
    let hex = |v: &Value| {
        v.as_str()
            .and_then(|s| u64::from_str_radix(s, 16).ok())
            .or(v.as_u64())
            .map(|x| x as f64)
    };
    let events = trace
        .as_array()
        .or(trace["traceEvents"].as_array())
        .cloned()
        .unwrap_or_default();
    let mut out = Map::new();
    for e in events
        .iter()
        .filter(|e| e["ph"] == "v" && e["args"]["dumps"].is_object())
    {
        // (A process's totals and its allocators come in events of their own.)
        let d = &e["args"]["dumps"];
        let blank = || json!({ "residentMB": null, "privateFootprintMB": null, "allocators": {} });
        let p = out.entry(e["pid"].to_string()).or_insert_with(blank);
        for (name, a) in d["allocators"].as_object().into_iter().flatten() {
            let size = hex(&a["attrs"]["size"]["value"]).unwrap_or(0.0);
            let depth = name.split('/').count();
            if depth == 1 || (depth <= 3 && size >= 1048576.0) {
                p["allocators"][name.as_str()] = mb(Some(size));
            }
        }
        if let Some(x) = hex(&d["process_totals"]["resident_set_bytes"]) {
            p["residentMB"] = mb(Some(x));
        }
        if let Some(x) = hex(&d["process_totals"]["private_footprint_bytes"]) {
            p["privateFootprintMB"] = mb(Some(x));
        }
    }
    out
}

fn pick(dump: &Map<String, Value>, p: Option<&Proc>) -> Value {
    p.and_then(|p| dump.get(&p.pid.to_string()))
        .cloned()
        .unwrap_or(Value::Null)
}

/// A read's step within `ms`; a step that fails or doesn't answer goes in the read's `missed` and on the console.
async fn within<T>(
    missed: &mut Vec<Value>,
    step: &str,
    ms: u64,
    f: impl Future<Output = Res<T>>,
) -> Option<T> {
    let why = match tokio::time::timeout(Duration::from_millis(ms), f).await {
        Ok(Ok(v)) => return Some(v),
        Ok(Err(e)) => e.lines().next().unwrap_or("").to_string(),
        Err(_) => format!("no answer in {} s", ms / 1000),
    };
    eprintln!("  read: {step}: {why}");
    missed.push(json!({ "step": step, "why": why }));
    None
}

/// A process's `phys_footprint` in MB (what Activity Monitor shows), from `/usr/bin/footprint`, which suspends it
/// while it reads.
async fn footprint(pid: Option<u32>) -> Option<f64> {
    let cmd = tokio::process::Command::new("/usr/bin/footprint")
        .arg(pid?.to_string())
        .kill_on_drop(true)
        .output();
    let out = tokio::time::timeout(Duration::from_secs(60), cmd)
        .await
        .ok()?
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let m = regex::Regex::new(r"phys_footprint:\s*([\d.]+)\s*(B|KB|MB|GB)")
        .ok()?
        .captures(&text)?;
    let k = match &m[2] {
        "B" => 1.0 / 1048576.0,
        "KB" => 1.0 / 1024.0,
        "MB" => 1.0,
        _ => 1024.0,
    };
    Some(round(m[1].parse::<f64>().ok()? * k, 1))
}

struct Proc {
    pid: u32,
    ppid: u32,
    rss_kb: f64,
    cpu_s: f64,
    command: String,
}

/// The browser's process tree from `ps`: pid, ppid, RSS (KB), CPU time and command line.
fn procs(root: u32) -> Vec<Proc> {
    let rows: Vec<Proc> = sh("ps", &["-axo", "pid=,ppid=,rss=,time=,command="])
        .lines()
        .filter_map(|l| {
            let mut w = l.split_whitespace();
            let (pid, ppid, rss_kb) = (
                w.next()?.parse().ok()?,
                w.next()?.parse().ok()?,
                w.next()?.parse().ok()?,
            );
            let cpu_s = cpu_seconds(w.next()?)?;
            Some(Proc {
                pid,
                ppid,
                rss_kb,
                cpu_s,
                command: w.collect::<Vec<_>>().join(" "),
            })
        })
        .collect();
    let mut keep = vec![root];
    let mut i = 0;
    while i < keep.len() {
        let parent = keep[i];
        keep.extend(
            rows.iter()
                .filter(|r| r.ppid == parent && r.pid != parent)
                .map(|r| r.pid),
        );
        i += 1;
    }
    rows.into_iter().filter(|r| keep.contains(&r.pid)).collect()
}

/// `ps`'s CPU time ("mm:ss.cc", "hh:mm:ss", "d-hh:mm:ss") in seconds.
fn cpu_seconds(text: &str) -> Option<f64> {
    let (days, rest) = match text.split_once('-') {
        Some((d, r)) => (d.parse::<f64>().ok()?, r),
        None => (0.0, text),
    };
    let parts: Vec<f64> = rest
        .split(':')
        .map(|p| p.parse().ok())
        .collect::<Option<_>>()?;
    Some(days * 86_400.0 + parts.iter().fold(0.0, |a, p| a * 60.0 + p))
}

/// The tree's processes by role: every renderer (the largest first: the tab running the game), the GPU process and
/// the browser (no `--type=`).
struct Roles<'a> {
    renderers: Vec<&'a Proc>,
    renderer: Option<&'a Proc>,
    gpu: Option<&'a Proc>,
    browser: Option<&'a Proc>,
}

fn roles(tree: &[Proc]) -> Roles<'_> {
    let mut renderers: Vec<&Proc> = tree.iter().filter(|p| role_of(p) == "renderer").collect();
    renderers.sort_by(|a, b| b.rss_kb.total_cmp(&a.rss_kb));
    let (gpu, browser) = (
        tree.iter().find(|p| role_of(p) == "gpu"),
        tree.iter().find(|p| role_of(p) == "browser"),
    );
    Roles {
        renderer: renderers.first().copied(),
        renderers,
        gpu,
        browser,
    }
}

fn role_of(p: &Proc) -> String {
    let c = &p.command;
    if c.contains("--type=renderer") {
        "renderer".into()
    } else if c.contains("--type=gpu-process") || c.contains("Helper (GPU)") {
        "gpu".into()
    } else {
        c.split("--type=").nth(1).map_or("browser".into(), |t| {
            t.split_whitespace().next().unwrap_or("other").into()
        })
    }
}

fn rss(p: Option<&Proc>) -> Value {
    json!(p.map(|p| round(p.rss_kb / 1024.0, 1)))
}

fn sum_mb(ps: &[&Proc]) -> Value {
    json!((!ps.is_empty()).then(|| round(ps.iter().map(|p| p.rss_kb).sum::<f64>() / 1024.0, 1)))
}

fn mb(bytes: Option<f64>) -> Value {
    json!(bytes.map(|b| round(b / 1048576.0, 1)))
}

fn sh(cmd: &str, args: &[&str]) -> String {
    let out = std::process::Command::new(cmd).args(args).output();
    out.map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default()
}

/// min/mean/median/p95/p99/max of the numbers (nearest rank), or null when there are none.
fn stats(xs: impl Iterator<Item = Option<f64>>) -> Value {
    let mut s: Vec<f64> = xs.flatten().filter(|x| x.is_finite()).collect();
    if s.is_empty() {
        return Value::Null;
    }
    s.sort_by(f64::total_cmp);
    let at = |q: f64| round(s[((q * s.len() as f64) as usize).min(s.len() - 1)], 2);
    json!({ "n": s.len(), "min": round(s[0], 2), "mean": round(s.iter().sum::<f64>() / s.len() as f64, 2),
        "median": at(0.5), "p95": at(0.95), "p99": at(0.99), "max": round(s[s.len() - 1], 2) })
}

/// `stats` of times (ms) as rates (a second over each): the slowest time is the lowest rate, so `min` and `max` swap
/// and `p95`/`p99` are the rates at the 95th and 99th percentile times, the slow side.
fn rate_stats(s: Value) -> Value {
    if s.is_null() {
        return s;
    }
    let hz = |k: &str| round(browser::hz(s[k].as_f64().unwrap_or(f64::NAN)), 2);
    json!({ "n": s["n"], "min": hz("max"), "mean": hz("mean"), "median": hz("median"), "p95": hz("p95"), "p99": hz("p99"), "max": hz("min") })
}

/// Frames per second, second by second, from the frames' page times.
fn per_second_fps(ts: &[f64]) -> Vec<f64> {
    let mut buckets: Vec<f64> = Vec::new();
    for t in ts {
        let i = ((t - ts[0]) / 1000.0) as usize;
        if buckets.len() <= i {
            buckets.resize(i + 1, 0.0);
        }
        buckets[i] += 1.0;
    }
    buckets.into_iter().filter(|&n| n > 0.0).collect()
}

/// A drawn frame's allocations between two `frameAllocs` reads (`{mean, frames}`: their sums over their counts), or
/// null when no frame was drawn between them.
fn frame_allocs_since(before: Option<&Value>, now: &Value) -> Value {
    let sum = |a: Option<&Value>| {
        a.map_or(0.0, |a| {
            a["mean"].as_f64().unwrap_or(0.0) * a["frames"].as_f64().unwrap_or(0.0)
        })
    };
    let Some(n) = now["frames"].as_f64() else {
        return Value::Null;
    };
    let frames = n - before.and_then(|b| b["frames"].as_f64()).unwrap_or(0.0);
    json!((frames > 0.0).then(|| round((sum(Some(now)) - sum(before)) / frames, 1)))
}

/// A collected read as flat keys: the footprints, each process's top allocators and the parts that say most, the
/// sim's WASM, the census and the counts.
fn read_keys(r: &Value) -> Vec<(String, Option<f64>)> {
    let mut out: Vec<(String, Option<f64>)> = [
        ("renderer footprint", &r["rendererFootprintMB"]),
        (
            "renderer footprint before collecting",
            &r["rendererUncollectedMB"],
        ),
        ("gpu process footprint", &r["gpuFootprintMB"]),
        (
            "renderer private footprint (dump)",
            &r["renderer"]["privateFootprintMB"],
        ),
        (
            "gpu process private footprint (dump)",
            &r["gpu"]["privateFootprintMB"],
        ),
        ("page JS heap", &r["heapMB"]),
        ("page JS external", &r["backingMB"]),
        ("workers JS heap", &r["workersHeapMB"]),
        ("workers JS external", &r["workersBackingMB"]),
        ("sim WASM", &r["simWasmMB"]),
        ("VRAM (client)", &r["vramMB"]),
    ]
    .iter()
    .map(|(k, v)| (k.to_string(), v.as_f64()))
    .collect();
    let part = regex::Regex::new(r"^(v8/(main|workers)|partition_alloc/partitions/(array_buffer|buffer|fast_malloc|layout)|gpu/(gl|dawn|shared_images|transfer_cache)|malloc/allocated_objects)$").expect("regex");
    for (who, d) in [("renderer", &r["renderer"]), ("gpu process", &r["gpu"])] {
        let allocators = d["allocators"].as_object().into_iter().flatten();
        out.extend(
            allocators
                .filter(|(n, _)| !n.contains('/') || part.is_match(n))
                .map(|(n, v)| (format!("{who} {n}"), v.as_f64())),
        );
    }
    for (k, v) in r["census"].as_object().into_iter().flatten() {
        out.push((format!("census {}", k.trim_end_matches("MB")), v.as_f64()));
    }
    for (k, v) in r["counts"]
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(k, _)| *k != "minute")
    {
        out.push((format!("count {k}"), v.as_f64()));
    }
    out
}

/// Each key's median, least and most over a run's collected reads (what `memory-ab` compares builds by).
fn collected_stats(reads: &[Value]) -> Value {
    let mut by: std::collections::BTreeMap<String, Vec<f64>> = Default::default();
    for (k, v) in reads.iter().flat_map(read_keys) {
        let xs = by.entry(k).or_default();
        xs.extend(v.filter(|x| x.is_finite()));
    }
    let out = by.into_iter().filter_map(|(k, mut xs)| {
        xs.sort_by(f64::total_cmp);
        let (lo, hi) = (*xs.first()?, *xs.last()?);
        let c = json!({ "n": xs.len(), "median": browser::median(&xs), "min": lo, "max": hi, "spread": round(hi - lo, 1) });
        Some((k, c))
    });
    Value::Object(out.collect())
}

fn environment(o: &Opts, server_mode: &str, server_ready_ms: u64) -> Value {
    let displays = sh("system_profiler", &["SPDisplaysDataType"]);
    let field = |k: &str| {
        displays
            .lines()
            .find_map(|l| l.trim().strip_prefix(k))
            .unwrap_or("")
            .trim()
            .to_string()
    };
    let root = browser::root().display().to_string();
    json!({
        "machine": sh("sysctl", &["-n", "hw.model"]), "cpu": sh("sysctl", &["-n", "machdep.cpu.brand_string"]),
        "cores": sh("sysctl", &["-n", "hw.ncpu"]),
        "ramGB": round(sh("sysctl", &["-n", "hw.memsize"]).parse::<f64>().unwrap_or(0.0) / 1073741824.0, 1),
        "os": format!("macOS {} ({})", sh("sw_vers", &["-productVersion"]), sh("sw_vers", &["-buildVersion"])),
        "gpu": field("Chipset Model:"), "display": field("Resolution:"),
        "commit": sh("git", &["-C", &root, "rev-parse", "HEAD"]),
        "dirty": !sh("git", &["-C", &root, "status", "--porcelain"]).is_empty(),
        "serverMode": server_mode, "serverReadyMs": server_ready_ms, "runType": if o.warm { "warm" } else { "cold" },
        "flags": { "runs": o.runs, "secs": o.secs, "seed": o.seed, "reads": o.reads, "preset": o.preset, "hud": o.hud,
            "warm": o.warm, "headed": o.headed, "heapprofile": o.heapprofile, "dumps": o.dumps, "voices": o.voices, "prod": o.prod },
    })
}

/// A value for a table: `—` for none, whole numbers without a point, strings as they are.
fn f(v: &Value) -> String {
    match v {
        Value::Null => "—".into(),
        Value::String(s) => s.clone(),
        Value::Number(n) => match n.as_f64() {
            Some(x) if x.fract() == 0.0 && x.abs() < 1e15 => format!("{}", x as i64),
            _ => n.to_string(),
        },
        other => other.to_string(),
    }
}

/// A value at a JSON pointer for a table (`—` for none).
fn at(v: &Value, pointer: &str) -> String {
    f(v.pointer(pointer).unwrap_or(&Value::Null))
}

fn list(v: Option<&Value>) -> &[Value] {
    v.and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

/// A markdown table: `head` its columns (`|`-separated), a row per (its first cells, the value its other cells are
/// read from by the JSON pointers in `cols`, space-separated).
fn grid(head: &str, rows: impl IntoIterator<Item = (String, Value)>, cols: &str) -> Vec<String> {
    let mut out = vec![
        format!("| {head} |"),
        format!("|{}", " --- |".repeat(head.split('|').count())),
    ];
    for (first, v) in rows {
        let cells: String = cols
            .split_whitespace()
            .map(|p| format!(" | {}", at(&v, p)))
            .collect();
        out.push(format!("| {first}{cells} |"));
    }
    out.push(String::new());
    out
}

fn report(o: &Opts, env: &Value, runs: &[Value], out: &Path) -> String {
    // A row per run (`path` empty: the run's summary) or per item of the list at `path` in each run.
    let rows = |path: &str| -> Vec<(String, Value)> {
        let items = |x: &Value| {
            if path.is_empty() {
                vec![x.clone()]
            } else {
                list(x.pointer(path)).to_vec()
            }
        };
        let each = runs.iter().enumerate().map(|(i, x)| (i + 1, items(x)));
        each.flat_map(|(i, items)| items.into_iter().map(move |v| (format!("run {i}"), v)))
            .collect()
    };
    let e = |p: &str| at(env, p);
    let flags = [
        ("--warm", o.warm),
        ("--headed", o.headed),
        ("--heapprofile", o.heapprofile),
        ("--no-dumps", !o.dumps),
        ("--voices", o.voices),
        ("--prod", o.prod),
    ];
    let flags: String = flags
        .iter()
        .filter(|f| f.1)
        .map(|f| format!(" {}", f.0))
        .collect();
    let dirty = if env["dirty"] == true { " (dirty)" } else { "" };
    let (secs, preset, hud) = (o.secs, &o.preset, &o.hud);
    let mut md = vec![
        format!(
            "# Gameplay baseline: {} run(s), {preset}, seed {}, {secs} s of play\n",
            runs.len(),
            o.seed
        ),
        format!(
            "{}, {}, {} cores, {} GB RAM, {}, {}\n",
            e("/machine"),
            e("/cpu"),
            e("/cores"),
            e("/ramGB"),
            e("/gpu"),
            e("/os")
        ),
        format!(
            "commit `{}`{dirty} · {} · server {} (ready {} ms after start) · {} · 1280x720 @1 · quality {preset} · HUD {hud}\n",
            e("/commit"),
            at(&runs[0], "/browserVersion"),
            e("/serverMode"),
            e("/serverReadyMs"),
            e("/runType")
        ),
        format!(
            "## Command\n\n```\ncargo webbench gameplay --runs {} --secs {secs} --seed {} --reads {} --preset {preset} --hud {hud}{flags}\n```\n",
            o.runs, o.seed, o.reads_flag
        ),
        "## Stage timeline\n".into(),
    ];
    md.extend(grid(
        "run | launch (ms) | startup: launch → menu (ms) | entry: Continue → game (ms) | entry stage (ms) | play (ms) | frames | samples",
        rows(""),
        "/timeline/launchMs /timeline/startupMs /timeline/entryMs /timeline/entryStageMs /timeline/steadyMs /stages/steady/frames /samples",
    ));
    md.push(format!(
        "The game is up when `.hud-root` exists and `.loading` is gone. A run fails if its play lasts less than {secs} s, overruns that by more than {} s, has fewer samples than seconds, or its frames span under 95% of it.\n",
        o.grace
    ));

    md.push("## Per-metric summary\n".into());
    let mut per_metric = Vec::new();
    for stage in STAGES {
        for (key, label) in METRICS {
            for (i, x) in runs.iter().enumerate() {
                let s = &x["stages"][stage][*key];
                if !s.is_null() {
                    per_metric.push((format!("{label} | {stage} | run {}", i + 1), s.clone()));
                }
            }
        }
    }
    md.extend(grid(
        "metric | stage | run | min | mean | median | p95 | p99 | max | n",
        per_metric,
        "/min /mean /median /p95 /p99 /max /n",
    ));
    md.push("Frame gap and frames/s (the rows at a time are rates: min and max the slowest and fastest, p95 and p99 the rate at that percentile of the time): the page's own `requestAnimationFrame` times; renderer and GPU frame: `window.__gameStats()`; busy, script, layout: `Performance.getMetrics` deltas; CPU: `ps` CPU-time deltas (may pass 100% across cores). Startup and entry have only frames.\n".into());

    md.push("## Memory\n\nAt each stage boundary (MB):\n".into());
    let memory_cols = "/rendererMB /treeMB /gpuMB /heapMB /workersHeapMB /domNodes";
    md.extend(grid(
        "run | boundary | renderer RSS | tree RSS | GPU proc RSS | JS heap | DOM nodes",
        rows("/memory/boundaries"),
        "/stage /rendererRssMB /treeRssMB /gpuRssMB /heapMB /domNodes",
    ));
    md.push("Through the play, every 30 s (MB):\n".into());
    let every_30 = rows("/memory/series").into_iter().filter(|(_, s)| {
        s["t"]
            .as_f64()
            .is_some_and(|t| (t.round() as u64).is_multiple_of(30))
    });
    md.extend(grid(
        "run | t (s) | renderer RSS | tree RSS | GPU proc RSS | JS heap | workers' heaps | DOM nodes",
        every_30,
        &format!("/t {memory_cols}"),
    ));
    let names = [
        ("renderer", "renderer", "MB"),
        ("renderers", "renderers", "MB"),
        ("tree", "tree", "MB"),
        ("GPU proc", "gpu", "MB"),
        ("JS heap", "heap", "MB"),
        ("workers' heaps", "workersHeap", "MB"),
        ("GPU memory", "vram", "MB"),
        ("GPU textures", "vramTex", "MB"),
        ("sim WASM", "simMemory", "MB"),
        ("DOM nodes", "domNodes", ""),
    ];
    for (i, x) in runs.iter().enumerate() {
        let over = |(base, unit): (&str, &str)| {
            let m = |what: &str| &x["memory"][format!("{base}{what}{unit}")];
            let growth = m("Growth").as_f64().unwrap_or(0.0);
            format!(
                "{} → {} (peak {}, {growth:+})",
                f(m("Start")),
                f(m("End")),
                f(m("Peak"))
            )
        };
        let parts: Vec<String> = names
            .iter()
            .map(|(name, base, unit)| format!("{name} {}", over((base, unit))))
            .collect();
        md.push(format!("run {}: {}.", i + 1, parts.join(", ")));
    }
    md.push("\nThe renderer's RSS (the tab running the game) is the number to read; the tree RSS sums every process's, so shared pages count once per process (a ceiling). The JS heap is read uncollected. Compare builds by the collected reads.\n".into());

    if runs
        .iter()
        .any(|x| !list(x.pointer("/memory/reads")).is_empty())
    {
        md.push("## Collected reads\n\nEach read pauses the game, collects the page's heap twice, sends a critical memory-pressure notification and collects again, then reads `phys_footprint` (`/usr/bin/footprint`, what Activity Monitor shows) of the renderer and the GPU process and takes a memory-infra dump. Its time is left out of the play. MB:\n".into());
        md.extend(grid(
            "run | t (s) | read (ms) | renderer footprint | GPU process footprint | renderer v8 | partition_alloc | malloc | renderer gpu | GPU process gpu | workers' heaps | sim WASM | plots | households | residents | objects",
            rows("/memory/reads"),
            "/t /ms /rendererFootprintMB /gpuFootprintMB /renderer/allocators/v8 /renderer/allocators/partition_alloc /renderer/allocators/malloc /renderer/allocators/gpu /gpu/allocators/gpu /workersHeapMB /simWasmMB /counts/plots /counts/households /counts/residents /counts/objects",
        ));
        md.push("Over the reads (median, least–most):\n".into());
        let keys: std::collections::BTreeSet<&String> = runs
            .iter()
            .filter_map(|x| x["memory"]["collected"].as_object())
            .flat_map(|m| m.keys())
            .collect();
        let cell = |x: &Value, k: &str| match &x["memory"]["collected"][k] {
            Value::Null => "—".to_string(),
            c => format!("{} ({}–{})", f(&c["median"]), f(&c["min"]), f(&c["max"])),
        };
        let rows = keys.iter().map(|k| {
            (
                format!(
                    "{k} | {}",
                    runs.iter()
                        .map(|x| cell(x, k))
                        .collect::<Vec<_>>()
                        .join(" | ")
                ),
                Value::Null,
            )
        });
        let head: String = (1..=runs.len()).map(|i| format!(" | run {i}")).collect();
        md.extend(grid(&format!("key{head}"), rows, ""));
    }

    md.push("## GPU memory and the simulation\n\n`GPU memory`: the client's own count of what the device holds (`textures` its share); `sim WASM`: the sim worker's linear memory as it reports it once a second; `renderers RSS`: every renderer process summed. MB:\n".into());
    md.extend(grid(
        "run | boundary | GPU memory | textures | sim WASM | renderers RSS",
        rows("/memory/boundaries"),
        "/stage /vramMB /vramTexMB /simMemoryMB /renderersRssMB",
    ));
    md.push("## Entry peak\n\nSampled twice a second from Load game to the game up; the highest each reached (MB):\n".into());
    md.extend(grid(
        "run | samples | renderer RSS | renderers RSS | GPU proc RSS | JS heap | JS external | workers' heaps | workers' external | entry (ms)",
        rows(""),
        "/memory/entrySamples /memory/entryPeak/rendererMB /memory/entryPeak/renderersMB /memory/entryPeak/gpuMB /memory/entryPeak/heapMB /memory/entryPeak/backingMB /memory/entryPeak/workersHeapMB /memory/entryPeak/workersBackingMB /timeline/entryMs",
    ));
    md.push("## Workers started\n".into());
    md.extend(grid(
        "run | worker | stage | at (ms from the start)",
        rows("/workersSeen"),
        "/worker /stage /at",
    ));
    md.push("## Workers\n\nEach worker's own V8 heap at each boundary (`Runtime.getHeapUsage` on its session); a wasm worker's linear memory is in its external bytes. MB:\n".into());
    let workers = rows("/memory/boundaries").into_iter().flat_map(|(run, b)| {
        list(b.get("workers"))
            .iter()
            .map(|w| (format!("{run} | {}", f(&b["stage"])), w.clone()))
            .collect::<Vec<_>>()
    });
    md.extend(grid(
        "run | boundary | worker | heap used | heap total | external",
        workers,
        "/worker /usedMB /totalMB /backingMB",
    ));
    md.push("## Canvases\n\nEvery `<canvas>` of the page at its own pixel size (RGBA, 4 bytes a pixel): Chrome keeps these outside the JS heap and the client's GPU count. MB:\n".into());
    let canvases = rows("/memory/boundaries").into_iter().map(|(run, b)| {
        let largest: Vec<String> = list(b.get("canvasLargest"))
            .iter()
            .map(|c| {
                let cls = c["cls"].as_str().filter(|s| !s.is_empty());
                let cls = cls.map(|c| format!(" .{c}")).unwrap_or_default();
                format!("{}×{}{cls} ({})", f(&c["w"]), f(&c["h"]), f(&c["mb"]))
            })
            .collect();
        (
            format!("{run} | {}", f(&b["stage"])),
            json!({ "n": b["canvases"], "mb": b["canvasMB"], "largest": largest.join(", ") }),
        )
    });
    md.extend(grid(
        "run | boundary | canvases | canvas MB | largest",
        canvases,
        "/n /mb /largest",
    ));

    let notable = regex::Regex::new(r"partitions/(array_buffer|buffer|fast_malloc)$|^v8/(main|workers)$|^gpu/(gl|dawn|shared_images)$").expect("regex");
    let mut dumps = Vec::new();
    for (run, b) in rows("/memory/boundaries") {
        for who in ["renderer", "gpu", "browser"] {
            let d = &b["dump"][who];
            let Some(a) = d["allocators"].as_object() else {
                continue;
            };
            let mut top: Vec<(&String, f64)> = a
                .iter()
                .filter_map(|(n, v)| Some((n, v.as_f64()?)))
                .collect();
            top.retain(|(n, v)| (!n.contains('/') && *v >= 5.0) || notable.is_match(n));
            top.sort_by(|a, b| b.1.total_cmp(&a.1));
            let top: Vec<String> = top
                .iter()
                .take(12)
                .map(|(n, v)| format!("{n} {v}"))
                .collect();
            let row = json!({ "pf": d["privateFootprintMB"], "rss": d["residentMB"], "top": top.join(", ") });
            dumps.push((format!("{run} | {} | {who}", f(&b["stage"])), row));
        }
    }
    if !dumps.is_empty() {
        md.push("## Chrome memory-infra dumps\n\nPer process at each boundary (`Tracing.requestMemoryDump`, detailed, no forced GC), MB; a child allocator is part of its parent.\n".into());
        md.extend(grid(
            "run | boundary | process | private footprint | RSS | allocators",
            dumps,
            "/pf /rss /top",
        ));
    }
    let mbf = |v: &Value| f(&mb(v.as_f64()));
    let census: Vec<(String, Value)> = rows("/memory/boundaries")
        .into_iter()
        .filter(|(_, b)| b["census"].is_object())
        .map(|(run, b)| {
            let c = &b["census"];
            let storage = c["storage"].as_object().into_iter().flatten().map(|(k, v)| {
                let (n, gone) = (f(&v["count"]), f(&v["released"]));
                format!("{k}: {n} ({} CPU / {} GPU, {gone} let go)", mbf(&v["bytes"]), mbf(&v["gpuBytes"]))
            });
            let mut owners: Vec<(&String, &Value)> = c["owners"].as_object().into_iter().flatten().collect();
            owners.sort_by(|a, b| b.1["gpuBytes"].as_f64().unwrap_or(0.0).total_cmp(&a.1["gpuBytes"].as_f64().unwrap_or(0.0)));
            let owners = owners.iter().take(8).map(|(k, v)| format!("{k} {}/{}", mbf(&v["gpuBytes"]), mbf(&v["cpuBytes"])));
            let m = &c["modelFiles"];
            let row = json!({
                "storage": storage.collect::<Vec<_>>().join("; "),
                "levels": format!("{} ({})", mbf(&c["textureLevels"]), f(&c["texturesWithLevels"])),
                "models": format!("{} files, {} pieces, {} clips", f(&m["files"]), mbf(&m["pieceBytes"]), mbf(&m["clipBytes"])),
                "owners": owners.collect::<Vec<_>>().join(", "),
            });
            (format!("{run} | {}", f(&b["stage"])), row)
        })
        .collect();
    if !census.is_empty() {
        md.push("## Renderer census\n\n`window.__memCensus()`: the device's buffers and their CPU copies, textures' levels kept on the CPU, the model files kept, the scene's geometry by owner (GPU/CPU MB).\n".into());
        md.extend(grid(
            "run | boundary | buffers | texture levels MB (textures) | model files | geometry by owner",
            census,
            "/storage /levels /models /owners",
        ));
    }
    for (key, title, what) in [
        (
            "/entryHeapSites",
            "Heap profile of the entry",
            "from Load game to the game up, collected objects included: what the entry allocated",
        ),
        (
            "/heapSites",
            "Heap profile of the play",
            "through the play: what it allocated and kept (sampling costs frame time)",
        ),
    ] {
        let sites = rows(key);
        if !sites.is_empty() {
            md.push(format!(
                "## {title}\n\nSampled at 32 kB {what}; self size by call site, top 20.\n"
            ));
            md.extend(grid("run | site | MB", sites, "/site /mb"));
        }
    }

    md.push("## Disk and network\n".into());
    let net = runs.iter().enumerate().flat_map(|(i, x)| {
        STAGES.map(|s| {
            (
                format!("run {} | {s}", i + 1),
                x["net"]["perStage"][s].clone(),
            )
        })
    });
    md.extend(grid(
        "run | stage | requests | encoded (kB) | decoded (kB) | from cache | external",
        net,
        "/requests /encodedKB /decodedKB /fromCache /external",
    ));
    let ext: Vec<String> = runs
        .iter()
        .flat_map(|x| list(x.pointer("/net/externalUrls")).iter().map(f))
        .collect();
    md.push(if ext.is_empty() {
        "External (non-localhost) requests: none.".into()
    } else {
        format!("External (non-localhost) requests: {}", ext.join(", "))
    });
    md.push("Disk bytes per process are not measured (macOS needs root for `fs_usage`); the wire bytes (`encodedDataLength`), decoded bytes (resource timings) and cache hits stand in.\n".into());

    md.push("## Stability: run 1 vs run 2\n".into());
    if runs.len() < 2 {
        md.push("(one run)\n".into());
    } else {
        let stable = METRICS.iter().filter_map(|(key, label)| {
            let (a, b) = (
                &runs[0]["stages"]["steady"][*key],
                &runs[1]["stages"]["steady"][*key],
            );
            let (am, bm) = (
                a["mean"].as_f64().filter(|&x| x != 0.0)?,
                b["mean"].as_f64()?,
            );
            let d = (bm - am) / am * 100.0;
            let p99 = (a["p99"].as_f64().filter(|&x| x != 0.0), b["p99"].as_f64());
            let dp = p99.0.zip(p99.1).map_or(0.0, |(a, b)| (b - a) / a * 100.0);
            let mark = if d.abs() > 10.0 || dp.abs() > 20.0 {
                " **unstable**"
            } else {
                ""
            };
            let (ap, bp) = (f(&a["p99"]), f(&b["p99"]));
            Some((
                format!(
                    "{label} | {} | {} | {d:+.1}% | {ap} | {bp} | {dp:+.1}%{mark}",
                    f(&a["mean"]),
                    f(&b["mean"])
                ),
                Value::Null,
            ))
        });
        md.extend(grid(
            "metric | run 1 mean | run 2 mean | Δ | run 1 p99 | run 2 p99 | Δ p99",
            stable,
            "",
        ));
        md.push(
            "**unstable**: the means differ by more than 10% or the p99s by more than 20%.\n"
                .into(),
        );
    }
    md.push(
        "## Not measured\n
- GPU utilisation: the browser doesn't expose it; the GPU frame time and the GPU process's CPU stand in.
- Disk I/O per process: needs root on macOS.
- The display: its refresh rate still paces frames; headless has no visible window's vsync (`--headed` for one).
- Other load on the machine; the runs are sequential, not isolated. `Math.random` seeding covers the game, not the browser.

## Raw output
"
        .into(),
    );
    for (i, x) in runs.iter().enumerate() {
        md.push(format!(
            "- run {}: `{}`, `{}`",
            i + 1,
            at(x, "/raw"),
            out.join(format!("run{}/summary.json", i + 1)).display()
        ));
    }
    md.join("\n") + "\n"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_ps_cpu_times() {
        assert_eq!(cpu_seconds("1:02.50"), Some(62.5));
        assert_eq!(cpu_seconds("01:00:01"), Some(3601.0));
        assert_eq!(cpu_seconds("2-00:00:10"), Some(172_810.0));
        assert_eq!(cpu_seconds("x"), None);
    }

    #[test]
    fn stats_by_nearest_rank() {
        let s = stats(
            (1..=100)
                .map(|x| Some(f64::from(x)))
                .chain([None, Some(f64::NAN)]),
        );
        let got = (
            s["n"].as_u64(),
            s["median"].as_f64(),
            s["p95"].as_f64(),
            s["max"].as_f64(),
        );
        assert_eq!(got, (Some(100), Some(51.0), Some(96.0), Some(100.0)));
        assert!(stats(std::iter::empty()).is_null());
    }

    #[test]
    fn frame_allocs_over_an_interval() {
        let (a, b) = (
            json!({ "mean": 10.0, "frames": 100.0 }),
            json!({ "mean": 12.0, "frames": 200.0 }),
        );
        assert_eq!(frame_allocs_since(Some(&a), &b), json!(14.0));
        assert!(frame_allocs_since(Some(&b), &b).is_null());
    }

    #[test]
    fn external_requests() {
        assert!(!external(&json!("http://localhost:5222/a.js")));
        assert!(!external(&json!("http://127.0.0.1:9/x")));
        assert!(!external(&json!("http://[::1]:5222/x")));
        assert!(external(&json!("https://example.com/x")));
        assert!(!external(&json!("data:text/plain,x")));
    }
}
