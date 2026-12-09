//! `cargo webbench check <play|places|sheet> --port <n> [options]`: the pictures an object task needs, in the game
//! on the real GPU at 1 % volume, the director's delay 0 and free will off (`--free-will` keeps it). Every option is
//! in tools/bench/README.md ("Checking things in the browser").
//!
//! - `play`: opens `?state=<state>&debug`, buys each object (and its helpers), sends each use, waits until the resident
//!   is using it, takes pictures framing it, sells it; one JSON line per use in `play-<run>.jsonl`.
//! - `places`: the named places' lots, closed from outside, looked inside, upstairs, from far.
//! - `sheet`: contact sheets of an evidence folder (`--dir`), drawn in the browser, no server.
//!
//! Before any page the asset manifest must answer 200 through the server; every HTTP error, failed request, page
//! error and console error goes into the job it happened in (`<what>-<run>.json`).

use crate::browser::{self, Args, Chrome, Launch, Res, eval, round, sleep, wait};
use chromiumoxide::cdp::browser_protocol::network::{
    EventLoadingFailed, EventRequestWillBeSent, EventResponseReceived,
};
use chromiumoxide::cdp::js_protocol::runtime::{
    ConsoleApiCalledType, EventConsoleApiCalled, EventExceptionThrown,
};
use chromiumoxide::page::Page;
use futures::StreamExt;
use regex::Regex;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::f64::consts::PI;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

/// In every page before its own scripts, its loop on every animation frame (short clips last a few frames: polling
/// from here would miss them): `__check.loading()` (the loading screen's text, or null), `toasts(since)`,
/// `watch(...)` (logs the clips playing on an object and what a resident does, and slows the game as the resident
/// comes near), `watched()`, `stop()` (the log), `bounds(id)`, `fit(id, view)`, `content(...)`.
const HELPERS: &str = r#"(() => {
  const LOADING = ['Moving in', 'Drawing portraits', 'Building the world', 'Warming up'];
  const loading = () => {
    const screen = document.querySelector('.loading[role=progressbar]');
    if (screen) return screen.getAttribute('aria-valuetext') || 'loading';
    const text = document.body?.innerText ?? '';
    return LOADING.find((l) => text.includes(l)) ?? null;
  };
  const toasts = [];
  new MutationObserver(() => {
    for (const el of document.querySelectorAll('.toast:not([data-check-seen])')) {
      el.setAttribute('data-check-seen', '');
      if (toasts.length < 500) toasts.push({ t: performance.now(), text: el.textContent.trim() });
    }
  }).observe(document, { childList: true, subtree: true });
  const MAX_EVENTS = 200;
  let w = null;
  async function sample() {
    const t = Math.round(performance.now() - w.t0);
    w.frames++;
    const clips = new Map((await window.__renderer?.objectClips?.(w.id)) ?? []);
    for (const [name, c] of clips) {
      const clip = (w.clips[name] ??= { kind: c.kind, duration: +c.duration.toFixed(2), first: t, max: 0, state: 'rest', events: [] });
      clip.max = Math.max(clip.max, +c.time.toFixed(2));
      const state = c.time <= 1e-3 ? 'rest' : c.time >= c.duration - 1e-3 ? 'open' : 'moving';
      if (state !== clip.state && clip.events.length < MAX_EVENTS) clip.events.push([t, state]);
      clip.state = state;
    }
    for (const [name, clip] of Object.entries(w.clips)) {
      if (clips.has(name) || clip.state === 'rest') continue;
      clip.state = 'rest';
      if (clip.events.length < MAX_EVENTS) clip.events.push([t, 'rest']);
    }
    const s = (await window.__sims?.()).find((x) => x.id === w.sim);
    if (!s) return;
    const using = s.using && s.object === w.id;
    const now = { pose: s.pose, using, action: s.action, interaction: s.object === w.id ? s.interaction : null, doing: s.doing };
    const key = JSON.stringify(now);
    if (key !== w.last && w.resident.length < MAX_EVENTS) w.resident.push({ t, ...now });
    w.last = key;
    if (using && w.usingAt === null) w.usingAt = t;
    if (s.doing || s.queue.length || using) w.busyAt = t;
    // Fast while walking there, the use's own speed from a few tiles off (fast skips short uses).
    if (w.slowedAt === null && (using || (s.object === w.id && Math.hypot(s.x - w.near.x, s.z - w.near.z) < w.near.r))) {
      await window.__send({ type: 'setSpeed', speed: w.near.speed });
      w.slowedAt = t;
    }
  }
  // An object's vertices in the world (null where the renderer keeps none: then `objectBox` stands in).
  const points = async (id) => (await Promise.resolve(window.__renderer?.objectPoints?.(id, 50_000)).catch(() => null)) ?? null;
  async function bounds(id) {
    const p = await points(id);
    if (!p) return null;
    const lo = [Infinity, Infinity, Infinity];
    const hi = [-Infinity, -Infinity, -Infinity];
    for (let i = 0; i < p.length; i++) {
      lo[i % 3] = Math.min(lo[i % 3], p[i]);
      hi[i % 3] = Math.max(hi[i % 3], p[i]);
    }
    return { lo, hi };
  }
  // How far off the camera at alpha, beta looking at target stands for all of the object to be inside the share
  // `keep` of the picture (the HUD covers top and bottom); 0 when it isn't drawn.
  async function fit(id, { target, alpha, beta, keep = [0.9, 0.75] }) {
    const p = await points(id);
    const cam = await window.__renderer?.cameraInfo?.();
    if (!p || !cam) return 0;
    const [sa, ca, sb, cb] = [Math.sin(alpha), Math.cos(alpha), Math.sin(beta), Math.cos(beta)];
    const tanUp = Math.tan(cam.fov / 2) * keep[1];
    const tanAcross = Math.tan(cam.fov / 2) * (innerWidth / innerHeight) * keep[0];
    let r = 0;
    for (let i = 0; i < p.length; i += 3) {
      const [x, y, z] = [p[i] - target[0], p[i + 1] - target[1], p[i + 2] - target[2]];
      const toward = x * ca * sb + y * cb + z * sa * sb;
      const up = -x * ca * cb + y * sb - z * sa * cb;
      const across = -x * sa + z * ca;
      r = Math.max(r, toward + Math.abs(up) / tanUp, toward + Math.abs(across) / tanAcross);
    }
    return r;
  }
  const frame = async () => {
    if (w) {
      try { await sample(); } catch (err) { if (w.errors.length < 5) w.errors.push(String(err)); }
    }
    requestAnimationFrame(frame);
  };
  requestAnimationFrame(frame);
  window.__check = {
    content: async (...a) => window.__content(...a),
    loading,
    bounds,
    fit,
    now: () => performance.now(),
    toasts: (since = 0) => toasts.filter((x) => x.t >= since).map((x) => x.text),
    watch(o) {
      w = { ...o, t0: performance.now(), frames: 0, clips: {}, resident: [], last: '', usingAt: null, slowedAt: null, busyAt: 0, errors: [] };
    },
    watched: () => w && { t: performance.now() - w.t0, usingAt: w.usingAt, busyAt: w.busyAt, slowedAt: w.slowedAt },
    async stop() {
      if (w) await sample();
      const r = w && { ...w, last: undefined, fps: +((w.frames * 1000) / Math.max(1, performance.now() - w.t0)).toFixed(1) };
      w = null;
      return r;
    },
  };
})()"#;

static UNSAFE: LazyLock<Regex> = LazyLock::new(|| Regex::new("[^A-Za-z0-9_.-]+").expect("regex"));

/// A file name part from a model key or content id.
fn slug(s: &str) -> String {
    UNSAFE
        .replace_all(s.strip_prefix("model.").unwrap_or(s), "_")
        .into_owned()
}

/// `(async (a) => { body })(arg)` in the page: `a` is `arg` as JSON.
async fn call(page: &Page, body: &str, a: &Value) -> Res<Value> {
    eval(page, &format!("(async (a) => {{ {body} }})({a})")).await
}

/// `call` until truthy, polled every `poll` ms, at most `ms`.
async fn until(page: &Page, body: &str, a: &Value, ms: u64, poll: u64) -> Res<Value> {
    wait(page, &format!("(async (a) => {{ {body} }})({a})"), ms, poll).await
}

fn merge(a: &mut Value, b: Value) {
    if let (Some(a), Value::Object(b)) = (a.as_object_mut(), b) {
        a.extend(b);
    }
}

fn f(v: &Value) -> f64 {
    v.as_f64().unwrap_or(0.0)
}

fn first_line(s: &str) -> &str {
    s.lines().next().unwrap_or("")
}

/// The run's log (`<what>-<run>.json`); what goes wrong lands in its last job's errors (before any: setup's).
type Log = Arc<Mutex<Value>>;

fn note(log: &Log, text: String) {
    let mut l = log.lock().expect("log");
    let n = l["jobs"].as_array().map_or(0, Vec::len);
    let job = if n > 0 {
        format!("[{}] ", l["jobs"][n - 1]["name"].as_str().unwrap_or(""))
    } else {
        String::new()
    };
    eprintln!("{job}{text}");
    let errors = if n > 0 {
        &mut l["jobs"][n - 1]["errors"]
    } else {
        &mut l["setup"]["errors"]
    };
    if !errors.is_array() {
        *errors = json!([]);
    }
    errors.as_array_mut().expect("array").push(json!(text));
}

/// The page's errors, HTTP errors and failed requests, noted as they come.
async fn listen(page: &Page, log: &Log) -> Res<()> {
    let e = |e: chromiumoxide::error::CdpError| e.to_string();
    let mut thrown = page
        .event_listener::<EventExceptionThrown>()
        .await
        .map_err(e)?;
    let mut console = page
        .event_listener::<EventConsoleApiCalled>()
        .await
        .map_err(e)?;
    let mut answered = page
        .event_listener::<EventResponseReceived>()
        .await
        .map_err(e)?;
    let mut sent = page
        .event_listener::<EventRequestWillBeSent>()
        .await
        .map_err(e)?;
    let mut failed = page
        .event_listener::<EventLoadingFailed>()
        .await
        .map_err(e)?;
    let log = log.clone();
    tokio::spawn(async move {
        let mut urls = HashMap::new();
        loop {
            tokio::select! {
                Some(ev) = thrown.next() => {
                    let d = &ev.exception_details;
                    let text = d.exception.as_ref().and_then(|x| x.description.clone()).unwrap_or_else(|| d.text.clone());
                    note(&log, format!("page error: {}", first_line(&text)));
                }
                Some(ev) = console.next() => {
                    let text = ev.args.iter().map(|a| a.value.as_ref().map(|v| v.as_str().map_or_else(|| v.to_string(), String::from)).or_else(|| a.description.clone()).unwrap_or_default()).collect::<Vec<_>>().join(" ");
                    let low = text.to_lowercase();
                    match ev.r#type {
                        ConsoleApiCalledType::Error => note(&log, format!("console error: {text}")),
                        ConsoleApiCalledType::Warning if ["lights only", "unavailable", "failed"].iter().any(|w| low.contains(w)) => note(&log, format!("console warning: {text}")),
                        _ => {}
                    }
                }
                Some(ev) = answered.next() => if ev.response.status >= 400 {
                    note(&log, format!("HTTP {} {}", ev.response.status, ev.response.url));
                },
                Some(ev) = sent.next() => {
                    urls.insert(ev.request_id.inner().clone(), ev.request.url.clone());
                }
                Some(ev) = failed.next() => if !ev.error_text.contains("ERR_ABORTED") {
                    let url = urls.get(ev.request_id.inner()).cloned().unwrap_or_default();
                    note(&log, format!("request failed: {url} ({})", ev.error_text));
                },
                else => break,
            }
        }
    });
    Ok(())
}

/// The status a plain HTTP GET of `url` gets.
fn http_status(url: &str) -> Res<u16> {
    let rest = url.strip_prefix("http://").ok_or("an http:// server")?;
    let (host, path) = rest
        .split_once('/')
        .map_or((rest, "/".to_string()), |(h, p)| (h, format!("/{p}")));
    let addr = if host.contains(':') {
        host.to_string()
    } else {
        format!("{host}:80")
    };
    let mut s = std::net::TcpStream::connect(&addr).map_err(|e| e.to_string())?;
    s.set_read_timeout(Some(Duration::from_secs(30)))
        .map_err(|e| e.to_string())?;
    write!(
        s,
        "GET {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n"
    )
    .map_err(|e| e.to_string())?;
    let mut line = String::new();
    BufReader::new(s)
        .read_line(&mut line)
        .map_err(|e| e.to_string())?;
    line.split(' ')
        .nth(1)
        .and_then(|c| c.parse().ok())
        .ok_or(format!("no HTTP answer: {line}"))
}

/// What every check shares: its options, the browser and page, the log, where pictures go.
struct Check {
    args: Args,
    out: PathBuf,
    log: Log,
    started: Instant,
    chrome: Chrome,
    page: Page,
    kept: bool,
    served: bool,
    base: String,
    query: String,
    overwrote: AtomicBool,
}

impl Check {
    /// A page at 1 % volume, the camera never taking over on its own, free will off unless `--free-will`, the
    /// helpers in; a kept profile's site storage cleared, so it starts as a new player's would.
    async fn new_page(chrome: &Chrome, args: &Args, log: &Log, clear: Option<&str>) -> Res<Page> {
        let page = chrome.page(None).await?;
        if let Some(base) = clear {
            browser::clear_storage(&page, base).await?;
        }
        browser::init(
            &page,
            &browser::settings_script(&format!(
                "directorDelay: 0, autonomy: {}",
                args.has("free-will")
            )),
        )
        .await?;
        browser::init(&page, HELPERS).await?;
        listen(&page, log).await?;
        Ok(page)
    }
    async fn renew(&mut self) -> Res<()> {
        let clear = (self.kept && self.served).then_some(self.base.as_str());
        self.page = Self::new_page(&self.chrome, &self.args, &self.log, clear).await?;
        Ok(())
    }
    /// The game's page with the run's flags and `params` (none: left out).
    fn url(&self, params: &[(&str, Option<&str>)]) -> String {
        let more: String = params
            .iter()
            .filter_map(|(k, v)| v.map(|v| format!("&{k}={v}")))
            .collect();
        format!("{}/?{}{more}", self.base, self.query)
    }
    fn note(&self, text: String) {
        note(&self.log, text);
    }
    /// Starts a job (a picture, an object's use): what goes wrong in the page is logged with it. Its index.
    fn job(&self, name: &str, extra: Value) -> usize {
        let mut j = json!({ "name": name, "at": round(self.started.elapsed().as_secs_f64(), 1), "errors": [] });
        merge(&mut j, extra);
        let mut l = self.log.lock().expect("log");
        let jobs = l["jobs"].as_array_mut().expect("jobs");
        jobs.push(j);
        jobs.len() - 1
    }
    fn job_errors(&self, i: usize) -> Vec<Value> {
        self.log.lock().expect("log")["jobs"][i]["errors"]
            .as_array()
            .cloned()
            .unwrap_or_default()
    }
    fn set(&self, key: &str, v: Value) {
        self.log.lock().expect("log")[key] = v;
    }
    async fn shot(&self, name: &str, extra: Value) -> Res<String> {
        let file = self.out.join(format!("{name}.png"));
        let name = file.display().to_string();
        let seen = self.log.lock().expect("log")["shots"]
            .as_array()
            .is_some_and(|s| s.iter().any(|s| s["file"] == name));
        if file.exists() && !seen && !self.overwrote.swap(true, Ordering::Relaxed) {
            eprintln!(
                "check: {name} was there from an earlier run and is written over (--name <run> keeps both)"
            );
        }
        browser::screenshot(&self.page, &file).await?;
        let mut info = json!({ "file": name });
        merge(&mut info, extra);
        self.log.lock().expect("log")["shots"]
            .as_array_mut()
            .expect("shots")
            .push(info);
        println!("{name}");
        Ok(name)
    }
    async fn loaded(&self, ms: u64) -> Res<()> {
        wait(&self.page, "!window.__check.loading()", ms, 250)
            .await
            .map(|_| ())
    }
    async fn call(&self, body: &str, a: Value) -> Res<Value> {
        call(&self.page, body, &a).await
    }
}

pub async fn main(args: Args) -> Res<()> {
    let what = args.0.first().cloned().unwrap_or_default();
    if !["play", "places", "sheet"].contains(&what.as_str()) {
        return Err("say what to check: play, places or sheet (tools/bench/README.md)".into());
    }
    let served = what != "sheet";
    let url = args.opt("url");
    let port: u16 = args.opt("port").and_then(|p| p.parse().ok()).unwrap_or(0);
    if served && url.is_none() && port == 0 {
        return Err("give your own port (--port <n>, a free one) or --url of a server you started from this checkout".into());
    }
    if port == 5199 {
        return Err("5199 is the main checkout's server: pick a port of your own".into());
    }
    let stamp = browser::stamp();
    let dir = if served {
        None
    } else {
        Some(
            std::fs::canonicalize(args.opt("dir").ok_or("--dir is needed for 'sheet'")?)
                .map_err(|e| format!("--dir: {e}"))?,
        )
    };
    let out = match (args.opt("out"), &dir) {
        (Some(o), _) => PathBuf::from(o),
        (None, Some(d)) => d.join("sheets"),
        (None, None) => browser::root()
            .join("bench-results")
            .join(format!("check-{stamp}")),
    };
    std::fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    let run = args.opt("name").map_or_else(
        || format!("{stamp}-{}", std::process::id()),
        |n| UNSAFE.replace_all(&n, "_").into_owned(),
    );
    let size = args.flag("size", "1280x800");
    let (w, h) = size
        .split_once('x')
        .and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))
        .ok_or(format!("--size {size} isn't <w>x<h>"))?;
    let cfg = if what == "play" {
        Some(Cfg::parse(&args, &run, &out)?)
    } else {
        None
    };

    let log: Log = Arc::new(Mutex::new(
        json!({ "what": what, "run": run, "args": args.0[1..], "setup": {}, "jobs": [], "shots": [] }),
    ));
    let server = if served {
        if url.is_none() && std::net::TcpStream::connect(("localhost", port)).is_ok() {
            return Err(format!(
                "port {port} is in use (someone else's server?): pick a free one"
            ));
        }
        Some(browser::server(url, port, None).await?)
    } else {
        None
    };
    let base = server.as_ref().map_or(String::new(), |s| {
        s.url
            .trim_end_matches('/')
            .trim_end_matches("/rs")
            .to_string()
    });
    let mut query: Vec<String> = args
        .flag("extra", "")
        .split('&')
        .filter(|s| !s.is_empty())
        .map(String::from)
        .collect();
    if let Some(q) = args.opt("quality") {
        query.push(format!("quality={q}"));
    }
    if served {
        query.extend([
            "lot=1".to_string(),
            browser::opt_query(&browser::asset_server()),
        ]);
        // A manifest that is missing leaves pictures of an empty scene: fail before any page.
        let manifest = format!("{base}/assets/manifest.json");
        let answer = http_status(&manifest);
        log.lock().expect("log")["setup"]["manifest"] =
            answer.as_ref().map_or_else(|e| json!(e), |s| json!(s));
        if answer != Ok(200) {
            return Err(format!(
                "{manifest} answered {answer:?}, not 200 (see tools/bench/README.md)"
            ));
        }
    }
    // A kept profile (one per kind and port): its HTTP cache and compiled shaders carry over between runs.
    let kept = !args.has("fresh");
    let window = if args.has("headed") {
        "window"
    } else {
        "headless"
    };
    let profile = kept.then(|| {
        browser::root().join("bench-results/.browser").join(format!(
            "check-{window}-{}",
            if port > 0 {
                port.to_string()
            } else {
                "sheet".into()
            }
        ))
    });
    let size = if served { (w, h) } else { (1600, 1000) };
    let chrome = browser::launch(Launch {
        headless: !args.has("headed"),
        throughput: false,
        profile,
        size,
    })
    .await?;
    let page = match Check::new_page(
        &chrome,
        &args,
        &log,
        (kept && served).then_some(base.as_str()),
    )
    .await
    {
        Ok(p) => p,
        Err(e) => {
            chrome.close().await;
            return Err(e);
        }
    };
    let mut c = Check {
        args,
        out,
        log,
        started: Instant::now(),
        chrome,
        page,
        kept,
        served,
        base,
        query: query.join("&"),
        overwrote: AtomicBool::new(false),
    };
    let done = match (cfg, dir) {
        (Some(k), _) => {
            Play {
                c: &mut c,
                k,
                parks: Vec::new(),
            }
            .run()
            .await
        }
        (None, Some(dir)) => sheet(&c, &dir).await,
        _ => places(&c).await,
    };
    if let Err(e) = &done {
        c.note(format!("stopped: {e}"));
    }
    let file = c.out.join(format!("{what}-{run}.json"));
    browser::write(&file, browser::pretty(&c.log.lock().expect("log")));
    println!("check: {}", file.display());
    c.chrome.close().await;
    drop(server);
    done
}

#[derive(Clone, Debug, PartialEq)]
struct Helper {
    def: String,
    at: Option<[i64; 3]>,
}

#[derive(Clone, Debug, PartialEq)]
struct Thing {
    def: String,
    at: Option<[i64; 3]>,
    existing: bool,
    helpers: Vec<Helper>,
}

/// `a,b@23,14,0,c` (split on spaces too, for a line's helpers): the numbers after an `@` belong to it.
fn items(text: &str, spaces: bool) -> Vec<String> {
    let mut all: Vec<String> = Vec::new();
    for part in text
        .split(|c: char| c == ',' || (spaces && c.is_whitespace()))
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let digits = part.strip_prefix('-').unwrap_or(part);
        let number = !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit() || c == '.');
        match all.last_mut() {
            Some(last) if number && last.contains('@') => *last = format!("{last},{part}"),
            _ => all.push(part.to_string()),
        }
    }
    all
}

/// `x,z,rot` as numbers (none: none given); anything else stops the run.
fn place(text: Option<&str>, line: &str) -> Res<Option<[i64; 3]>> {
    let Some(text) = text.filter(|t| !t.is_empty()) else {
        return Ok(None);
    };
    let bad = || format!("'{text}' in '{line}' isn't a place: x,z,rot");
    let at: Vec<i64> = text
        .split(',')
        .map(|n| n.trim().parse())
        .collect::<Result<_, _>>()
        .map_err(|_| bad())?;
    <[i64; 3]>::try_from(at).map(Some).map_err(|_| bad())
}

fn helper(item: &str, line: &str) -> Res<Helper> {
    let (def, at) = item
        .split_once('@')
        .map_or((item, None), |(d, a)| (d, Some(a)));
    Ok(Helper {
        def: def.to_string(),
        at: place(at, line)?,
    })
}

/// One thing to use: `def[@x,z,rot | @existing] [with helper[@x,z,rot] helper…]`, `--with`'s helpers first.
fn parse_thing(line: &str, with_all: &[Helper], at_flag: Option<&str>) -> Res<Thing> {
    static WITH: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s+with\s+").expect("regex"));
    let mut parts = WITH.split(line);
    let main = parts.next().unwrap_or("");
    let (def, at) = main
        .split_once('@')
        .map_or((main.trim(), None), |(d, a)| (d.trim(), Some(a.trim())));
    let mut helpers = with_all.to_vec();
    for more in parts {
        for h in items(more, true) {
            helpers.push(helper(&h, line)?);
        }
    }
    let existing = at == Some("existing");
    let at = if existing {
        None
    } else {
        place(at, line)?.or(place(at_flag, "--at")?)
    };
    Ok(Thing {
        def: def.to_string(),
        at,
        existing,
        helpers,
    })
}

/// `--<name> k=v,k=v`: each pair as `{ key: k, value: v }`, `v` a number.
fn pairs(args: &Args, name: &str, key: &str, value: &str) -> Res<Vec<Value>> {
    items(&args.flag(name, ""), false)
        .iter()
        .map(
            |p| match p.split_once('=').map(|(k, v)| (k, v.trim().parse::<f64>())) {
                Some((k, Ok(v))) if !k.is_empty() && v.is_finite() => {
                    Ok(json!({ key: k, value: v }))
                }
                _ => Err(format!("'{p}' in --{name} isn't <{key}>=<{value}>")),
            },
        )
        .collect()
}

/// `--bond 0:1:friendship=60/romance=40/chemistry=0.5/partners`, several with commas: `setBond` commands.
fn bonds(args: &Args) -> Res<Vec<Value>> {
    let mut all = Vec::new();
    for p in items(&args.flag("bond", ""), false) {
        let mut it = p.splitn(3, ':');
        let (Some(a), Some(b)) = (
            it.next().and_then(|v| v.parse::<i64>().ok()),
            it.next().and_then(|v| v.parse::<i64>().ok()),
        ) else {
            return Err(format!("'{p}' in --bond doesn't start <a>:<b>:"));
        };
        let mut bond = json!({ "type": "setBond", "a": a, "b": b });
        for part in it.next().unwrap_or("").split('/').filter(|s| !s.is_empty()) {
            match part
                .split_once('=')
                .map_or((part, None), |(k, v)| (k, Some(v)))
            {
                ("partners", v) => bond["partners"] = json!(v != Some("false")),
                (k @ ("friendship" | "romance" | "chemistry"), Some(v))
                    if v.parse::<f64>().is_ok_and(f64::is_finite) =>
                {
                    bond[k] = json!(v.parse::<f64>().unwrap_or(0.0))
                }
                _ => {
                    return Err(format!(
                        "'{part}' in --bond isn't friendship=, romance=, chemistry= or partners"
                    ));
                }
            }
        }
        all.push(bond);
    }
    Ok(all)
}

/// `play`'s options, read before anything starts.
struct Cfg {
    state: String,
    batch: bool,
    things: Vec<Thing>,
    talks: Vec<(String, String)>,
    sims: Vec<i64>,
    skills: Vec<Value>,
    needs: Vec<Value>,
    bonds: Vec<Value>,
    which: String,
    shots: usize,
    walk_shots: usize,
    every: u64,
    cap: u64,
    speed: f64,
    walk: f64,
    follow: bool,
    colors: Option<Value>,
    hour: Option<String>,
    prefix: String,
    records: PathBuf,
}

impl Cfg {
    fn parse(a: &Args, run: &str, out: &Path) -> Res<Cfg> {
        let state = a.flag("state", "bathroom-check");
        let batch = ["objects", "objects-file", "use-existing"]
            .iter()
            .any(|n| a.opt(n).is_some());
        let with_all = items(&a.flag("with", ""), false)
            .iter()
            .map(|h| helper(h, "--with"))
            .collect::<Res<Vec<_>>>()?;
        let talks: Vec<(String, String)> = ["social", "phone"]
            .iter()
            .flat_map(|k| a.list(k, "").into_iter().map(|id| (k.to_string(), id)))
            .collect();
        let things = if batch {
            let lines: Vec<String> = match a.opt("objects-file") {
                Some(f) => std::fs::read_to_string(&f)
                    .map_err(|e| format!("{f}: {e}"))?
                    .lines()
                    .map(String::from)
                    .collect(),
                None => items(&a.flag("objects", ""), false),
            };
            let lines = lines
                .iter()
                .map(|l| l.split('#').next().unwrap_or("").trim().to_string())
                .filter(|l| !l.is_empty());
            let existing = items(&a.flag("use-existing", ""), false)
                .into_iter()
                .map(|d| format!("{d}@existing"));
            existing
                .chain(lines)
                .map(|l| parse_thing(&l, &with_all, a.opt("at").as_deref()))
                .collect::<Res<_>>()?
        } else if talks.is_empty() {
            let def = a.opt("object").ok_or("--object, --objects, --objects-file, --use-existing, --social or --phone is needed for 'play'")?;
            vec![Thing {
                def,
                at: place(Some(&a.flag("at", "23,14,0")), "--at")?,
                existing: false,
                helpers: with_all,
            }]
        } else {
            Vec::new()
        };
        let sims: Vec<i64> = match a.opt("sims") {
            Some(s) => browser::split(&s)
                .iter()
                .map(|x| x.parse().ok().filter(|n| *n >= 0))
                .collect::<Option<_>>()
                .filter(|v: &Vec<i64>| !v.is_empty())
                .ok_or(format!("--sims takes resident ids: '{s}'"))?,
            None => vec![a.num("sim", 0.0) as i64],
        };
        if talks.iter().any(|t| t.0 == "social") && sims.len() < 2 {
            return Err("--social needs two residents: --sims <who>,<with whom>".into());
        }
        let mut needs = pairs(a, "needs", "need", "0..1")?;
        needs.sort_by_key(|n| n["need"] != "all");
        let speed = a.num("speed", 1.0);
        // A night state's light is its clock's (a fixed noon would light the night up).
        let hour = a
            .opt("hour")
            .or_else(|| (batch && !state.ends_with("-night")).then(|| "12".into()))
            .filter(|h| h != "state");
        let colors = a.opt("colors").map(|c| {
            c.split(',')
                .filter_map(|p| p.split_once(':'))
                .map(|(k, v)| (k.to_string(), json!(v.parse::<f64>().unwrap_or(0.0))))
                .collect::<serde_json::Map<_, _>>()
                .into()
        });
        let records = out.join(format!("play-{run}.jsonl"));
        browser::write(&records, "");
        Ok(Cfg {
            batch,
            things,
            talks,
            sims,
            skills: pairs(a, "skills", "skill", "level")?,
            needs,
            bonds: bonds(a)?,
            which: a.flag("use", if batch { "all" } else { "0" }),
            shots: a.num("shots", if batch { 3.0 } else { 6.0 }) as usize,
            walk_shots: a.num("walk-shots", 0.0) as usize,
            every: a.num("every", if batch { 1000.0 } else { 500.0 }) as u64,
            cap: (a.num("wait", 60.0) * 1000.0) as u64,
            speed,
            // Never above 10× (speed 3): at 30× short uses are over between two frames.
            walk: a.num("walk", if batch { 3.0 } else { speed }).min(3.0),
            // The old single object: the camera follows the resident.
            follow: !batch || a.has("follow"),
            colors,
            hour,
            prefix: if a.opt("name").is_some() {
                format!("{run}-")
            } else {
                String::new()
            },
            records,
            state,
        })
    }
}

/// An object to use, bought or the state's own: its id and where it stands (`placed`), its helpers.
struct Bought {
    id: Value,
    at: Value,
    with: Vec<String>,
}

impl Bought {
    fn pos(&self) -> Value {
        json!([self.at["x"], self.at["z"], self.at["rot"]])
    }
}

/// How an object went: the uses that failed (none: not bought).
struct Outcome {
    failed: Option<Vec<Value>>,
    bought: bool,
    unknown: bool,
}

/// Models up to this tall (m) are looked at from the usual height; taller ones at their middle.
const TALL: f64 = 1.6;

struct Play<'a> {
    c: &'a mut Check,
    k: Cfg,
    /// Where each resident stood as the state opened: they go back there after each object.
    parks: Vec<Value>,
}

impl Play<'_> {
    fn record(&self, r: &Value) {
        let line = format!("{r}\n");
        let _ = std::fs::OpenOptions::new()
            .append(true)
            .open(&self.k.records)
            .and_then(|mut f| f.write_all(line.as_bytes()));
    }

    /// Opens the state (again): in play, nothing loading, free will as asked, money in, skills, needs, bonds. Its ms.
    async fn open_state(&mut self) -> Res<u64> {
        let t0 = Instant::now();
        let url = self.c.url(&[
            ("state", Some(&self.k.state)),
            ("debug", Some("")),
            ("hour", self.k.hour.as_deref()),
        ]);
        browser::goto(&self.c.page, &url).await?;
        until(&self.c.page, "return typeof window.__sims === 'function' && (await window.__world?.()) && (await window.__sims()).length > 0", &Value::Null, 90_000, 100).await?;
        self.c.loaded(90_000).await?;
        sleep(1500).await;
        let a = json!({ "freeWill": self.c.args.has("free-will"), "sims": self.k.sims, "skills": self.k.skills, "needs": self.k.needs, "bonds": self.k.bonds });
        let r = self
            .c
            .call(
                r#"const sent = window.__check.now();
                await window.__send({ type: 'setAutonomy', enabled: a.freeWill, household: 0 });
                await window.__addFunds(1_000_000);
                const c = await window.__check.content();
                const known = c.skills.map((s) => s.id);
                const needIds = [...c.needs.map((n) => n.id), 'all'];
                for (const sim of a.sims) {
                  for (const s of a.skills) if (known.includes(s.skill)) await window.__send({ type: 'setSkill', sim, skill: s.skill, level: s.level });
                  for (const n of a.needs) if (needIds.includes(n.need)) await window.__send({ type: 'setNeed', sim, need: n.need, value: n.value });
                }
                for (const b of a.bonds) await window.__send(b);
                return [sent, [...a.skills.map((s) => s.skill).filter((s) => !known.includes(s)), ...a.needs.map((n) => n.need).filter((n) => !needIds.includes(n))]];"#,
                a,
            )
            .await?;
        if r[1].as_array().is_some_and(|u| !u.is_empty()) {
            return Err(format!("no skill or need {} in the content", r[1]));
        }
        // A bond the game won't have (a child, family in love) says so in a toast.
        if !self.k.bonds.is_empty() {
            sleep(300).await;
            let said = self.toasts(&r[0]).await;
            if said.as_array().is_some_and(|s| !s.is_empty()) {
                return Err(format!("--bond refused in {}: {said}", self.k.state));
            }
        }
        self.parks.clear();
        for &who in &self.k.sims {
            let s = self.resident(who).await?;
            if s.is_null() {
                return Err(format!("no resident {who} in {}", self.k.state));
            }
            self.parks.push(json!([who, [s["x"], s["z"]]]));
        }
        Ok(t0.elapsed().as_millis() as u64)
    }

    async fn go_park(&self) -> Res<()> {
        self.c.call("await window.__send({ type: 'setSpeed', speed: a.walk }); for (const [sim, [x, z]] of a.parks) await window.__send({ type: 'moveTo', sim, x, z });", json!({ "parks": self.parks, "walk": self.k.walk })).await?;
        let back = "const all = await window.__sims(); return a.every(([sim, park]) => { const s = all.find((x) => x.id === sim); return s && !s.moving && Math.hypot(s.x - park[0], s.z - park[1]) < 1; });";
        if until(&self.c.page, back, &json!(self.parks), 15_000, 200)
            .await
            .is_err()
        {
            self.c
                .note("not all back where they started after 15 s".into());
        }
        self.c
            .call(
                "await window.__send({ type: 'setSpeed', speed: 1 })",
                Value::Null,
            )
            .await
            .map(|_| ())
    }

    /// Where `def` goes by default on the `review-*` states (`check_states.rs`), by its layer and footprint.
    async fn stage_spot(&self, def: &str) -> Res<Option<[i64; 3]>> {
        let v = self
            .c
            .call(
                r#"const d = await window.__check.content('object', a);
                if (!d) return null;
                const [w, dd] = d.footprint ?? [1, 1];
                const x = 10 - Math.floor(w / 2);
                if (d.layer === 'surface') return null;
                if (d.outdoors) return [x, 22, 0];
                if (d.layer === 'wall') return d.overWindow ? [4, 14, 1] : [x, 18 - dd, 2];
                return d.fillsWall || d.againstWall ? [x, 18 - dd, 2] : [x, 12 - Math.floor(dd / 2), 0];"#,
                json!(def),
            )
            .await?;
        Ok(serde_json::from_value(v).ok())
    }

    /// The object's footprint middle, facing, layer, and for the camera its bounds as drawn (null: gone).
    async fn placed(&self, id: &Value) -> Res<Value> {
        self.c
            .call(
                r#"const o = (await window.__world()).objects.find((x) => x.id === a);
                if (!o) return null;
                const d = await window.__check.content('object', o.def);
                const [fw, fd] = d?.footprint ?? [1, 1];
                const [w, dd] = o.rot % 2 ? [fd, fw] : [fw, fd];
                const box = (await window.__renderer?.objectBox?.(a)) ?? null;
                return { x: o.x, z: o.z, rot: o.rot, open: Boolean(o.open), growth: o.growth ?? null, mid: [o.x + w / 2, o.z + dd / 2], size: [w, dd], layer: d?.layer ?? 'floor', box, bounds: await window.__check.bounds(a), fov: (await window.__renderer?.cameraInfo?.())?.fov ?? 0.7 };"#,
                id.clone(),
            )
            .await
    }

    /// Frames the object (not the resident): its footprint's middle, from in front and a little to the side, as far
    /// off as its size and drawn bounds need, a tall one looked at halfway up. The view taken.
    async fn aim(&self, id: &Value, pose: Option<&str>) -> Res<Option<Value>> {
        if self.k.follow {
            return Ok(None);
        }
        let p = self.placed(id).await?;
        if p.is_null() {
            return Ok(None);
        }
        let (a, layer, top) = (
            &self.c.args,
            p["layer"].as_str().unwrap_or("floor"),
            self.c.args.has("top"),
        );
        let size = f(&p["size"][0]).max(f(&p["size"][1]));
        // Facing (rot 0: +z), the camera 0.7 rad round to the side: the resident at it hides less of it.
        let facing =
            [PI / 2.0, 0.0, -PI / 2.0, PI][p["rot"].as_i64().unwrap_or(0).rem_euclid(4) as usize];
        let alpha = a.num("alpha", facing + 0.7);
        let beta = if top {
            1.35
        } else {
            a.num("beta", if layer == "ceiling" { 1.3 } else { 0.95 })
        };
        let (bounds, bx) = (&p["bounds"], &p["box"]);
        let (bottom, height, from) = if bounds.is_object() {
            (f(&bounds["lo"][1]), f(&bounds["hi"][1]), "bounds")
        } else if bx.is_object() {
            (f(&bx["bottom"]), f(&bx["height"]), "box")
        } else {
            (
                0.0,
                if layer == "floor" {
                    1.0 + 0.5 * size
                } else {
                    0.8
                },
                "guess",
            )
        };
        let tall = layer != "ceiling" && height - bottom > TALL;
        let usual = match layer {
            "wall" => 1.3,
            "ceiling" => 1.9,
            _ if pose == Some("lie") => 0.5,
            _ => 0.7,
        };
        let target = [
            f(&p["mid"][0]),
            if top {
                0.2
            } else {
                a.num("y", if tall { (bottom + height) / 2.0 } else { usual })
            },
            f(&p["mid"][1]),
        ];
        // At least as far as the footprint needs (room for the resident at it), further as the drawn model needs.
        let near = (1.2 * size + 2.4).max(3.2);
        let across = 0.5 * ((height - bottom) * beta.sin() + size * beta.cos().abs());
        let fit = if bounds.is_object() {
            f(&self
                .c
                .call(
                    "return window.__check.fit(a.id, a)",
                    json!({ "id": id, "target": target, "alpha": alpha, "beta": beta }),
                )
                .await?)
        } else if tall {
            1.4 * across / (f(&p["fov"]) / 2.0).tan()
        } else {
            0.0
        };
        let view = json!({ "alpha": alpha, "beta": beta, "radius": a.num("radius", near.max(fit)), "target": target });
        // The pose the camera takes (its radius within its limits, as from its next frame).
        let took = self.c.call("await window.__controls.follow(null); const pose = await window.__camera(a); const [lo, hi] = (await window.__renderer?.cameraInfo?.())?.radius ?? [0, 1e9]; return { ...pose, radius: Math.min(Math.max(pose.radius, lo), hi) };", view).await?;
        let r2 = |v: &Value| {
            json!(
                v.as_array()
                    .map(|v| v.iter().map(|x| round(f(x), 2)).collect::<Vec<_>>())
            )
        };
        let mut v = json!({ "alpha": round(f(&took["alpha"]), 3), "beta": round(f(&took["beta"]), 3), "radius": round(f(&took["radius"]), 2), "target": r2(&took["target"]), "height": round(height, 2), "bottom": round(bottom, 2), "from": from });
        if bounds.is_object() {
            v["bounds"] = json!({ "lo": r2(&bounds["lo"]), "hi": r2(&bounds["hi"]) });
        }
        Ok(Some(v))
    }

    /// Aims twice, settling after each (the first moves the camera, the second frames it once it is drawn).
    async fn aim_still(&self, id: &Value) -> Res<Option<Value>> {
        self.aim(id, None).await?;
        sleep(300).await;
        let v = self.aim(id, None).await?;
        sleep(300).await;
        Ok(v)
    }

    async fn resident(&self, who: i64) -> Res<Value> {
        self.c.call("const s = (await window.__sims()).find((x) => x.id === a); return s ? { id: s.id, pose: s.pose, using: s.using, object: s.object, interaction: s.interaction, action: s.action, partner: s.partner, doing: s.doing, queue: s.queue, x: +s.x.toFixed(2), z: +s.z.toFixed(2), needs: s.needs } : null;", json!(who)).await
    }

    async fn screen_text(&self) -> Value {
        self.c
            .call(
                r"return document.body.innerText.replace(/\s+/g, ' ').slice(-300)",
                Value::Null,
            )
            .await
            .unwrap_or_default()
    }

    async fn toasts(&self, since: &Value) -> Value {
        self.c
            .call("return window.__check.toasts(a)", since.clone())
            .await
            .unwrap_or(json!([]))
    }

    /// Buys `def` (at `at`, or where the game finds room): it, or why not (the game's toast).
    async fn buy(&self, def: &str, at: Option<[i64; 3]>) -> Res<Result<Bought, String>> {
        self.c.loaded(90_000).await?;
        let r = self
            .c
            .call(
                "return [(await window.__world()).objects.map((o) => o.id), window.__check.now()]",
                Value::Null,
            )
            .await?;
        let mut cmd = json!({ "type": "buy", "household": 0, "object": def });
        let turn = self.c.args.num("turn", 0.0);
        for (key, v) in [
            ("at", at.map(|a| json!(a))),
            ("colors", self.k.colors.clone()),
            ("turn", (turn != 0.0).then(|| json!(turn))),
        ] {
            if let Some(v) = v {
                cmd[key] = v;
            }
        }
        self.c.call("await window.__send(a)", cmd).await?;
        let found = "return (await window.__world()).objects.find((o) => o.def === a.def && !a.before.includes(o.id))?.id";
        let Ok(id) = until(
            &self.c.page,
            found,
            &json!({ "def": def, "before": r[0] }),
            10_000,
            100,
        )
        .await
        else {
            let said = self.toasts(&r[1]).await;
            let why = if said.as_array().is_some_and(|s| !s.is_empty()) {
                format!("the game: {said}")
            } else {
                format!("is the spot free? on screen: {}", self.screen_text().await)
            };
            return Ok(Err(format!(
                "not bought: {def}{} ({why})",
                at.map_or(String::new(), |a| format!(" at {a:?}"))
            )));
        };
        let placed = self.placed(&id).await?;
        // A late or misplaced buy puts the wrong thing in a plausible picture: say so.
        if let Some(at) = at
            && json!(at) != json!([placed["x"], placed["z"], placed["rot"]])
        {
            self.c.note(format!(
                "{def} stands at {},{},{}, not {at:?}",
                placed["x"], placed["z"], placed["rot"]
            ));
        }
        Ok(Ok(Bought {
            id,
            at: placed,
            with: Vec::new(),
        }))
    }

    async fn sell(&self, id: &Value) -> bool {
        self.c
            .call(
                "await window.__send({ type: 'sell', household: 0, object: a })",
                id.clone(),
            )
            .await
            .is_ok()
            && until(
                &self.c.page,
                "return !(await window.__world()).objects.some((o) => o.id === a)",
                id,
                10_000,
                100,
            )
            .await
            .is_ok()
    }

    /// Stops what the residents do until they're free, then waits for the object's use clips to rest (but `held`).
    async fn stop(&self, id: &Value, held: &[Value]) -> Res<()> {
        let free = "const all = await window.__sims(); return a.every((sim) => { const s = all.find((x) => x.id === sim); return s && !s.doing && !s.queue.length && !s.using; });";
        for _ in 0..3 {
            self.c.call("await window.__send({ type: 'setSpeed', speed: 1 }); for (const sim of a) await window.__send({ type: 'cancel', sim, index: 0 });", json!(self.k.sims)).await?;
            if until(&self.c.page, free, &json!(self.k.sims), 8_000, 200)
                .await
                .is_ok()
            {
                break;
            }
        }
        // A use's clips close as it ends (a door swinging shut): a few seconds at most.
        let rest = "return ![...((await window.__renderer?.objectClips?.(a.id)) ?? [])].some(([name, c]) => ['use', 'loop', 'repeat'].includes(c.kind) && c.time > 1e-3 && !a.held.includes(name))";
        let _ = until(
            &self.c.page,
            rest,
            &json!({ "id": id, "held": held }),
            5_000,
            20,
        )
        .await;
        Ok(())
    }

    /// A picture's name part: the id, the place if it's bought twice, its helpers.
    fn base_name(&self, thing: &Thing, b: &Bought) -> String {
        let twice = if self.k.things.iter().filter(|t| t.def == thing.def).count() > 1 {
            format!("-{}-{}-{}", b.at["x"], b.at["z"], b.at["rot"])
        } else {
            String::new()
        };
        let helps: String = b
            .with
            .iter()
            .map(|h| format!("-with-{}", slug(h.split('@').next().unwrap_or(h))))
            .collect();
        format!("{}{}{twice}{helps}", self.k.prefix, slug(&thing.def))
    }

    /// How a record says its object was set up: the state's own, its helpers, the skills given.
    fn about(&self, thing: &Thing, b: &Bought) -> Value {
        let mut v = json!({});
        if thing.existing {
            v["existing"] = json!(true);
        }
        if !b.with.is_empty() {
            v["with"] = json!(b.with);
        }
        if !self.k.skills.is_empty() {
            v["skills"] = self
                .k
                .skills
                .iter()
                .map(|s| {
                    (
                        s["skill"].as_str().unwrap_or("").to_string(),
                        s["level"].clone(),
                    )
                })
                .collect::<serde_json::Map<_, _>>()
                .into();
        }
        v
    }

    /// One use: watched from the frame it's sent, up to `--wait` until the resident is using it, then `--shots`
    /// pictures framing the object, then stopped. One record.
    async fn run_use(
        &self,
        thing: &Thing,
        b: &Bought,
        u: &Value,
        attempt: u32,
        helper: Option<&str>,
    ) -> Res<Value> {
        let (k, page, sim) = (&self.k, &self.c.page, self.k.sims[0]);
        let name = format!(
            "{}-{}",
            self.base_name(thing, b),
            slug(u["id"].as_str().unwrap_or(""))
        );
        let mut rec = json!({ "object": thing.def, "id": b.id, "at": b.pos(), "use": u["id"], "index": u["index"], "label": u["label"], "pose": u["pose"], "anim": u["anim"], "attempt": attempt, "outcome": null, "walk": [], "shots": [], "errors": [] });
        if let Some(h) = helper {
            rec["helper"] = json!(h);
        }
        merge(&mut rec, self.about(thing, b));
        let job = self.c.job(
            &format!("{}/{}", thing.def, u["id"].as_str().unwrap_or("")),
            json!({ "attempt": attempt }),
        );
        let t0 = Instant::now();
        self.c.loaded(90_000).await?;
        // The clips that always run, or run without a use (ambient, growth, night, clock hands): not "a clip played".
        let bg = self.c.call("const m = await window.__renderer?.objectMotions?.(a); return { names: m ? [m.idle, m.growth, m.night, m.clock?.hour, m.clock?.minute].filter(Boolean) : [], open: m?.open ?? null, any: Boolean(m) };", b.id.clone()).await?;
        // A crop's stage as the use begins (2 ripe): what a `when: ripe` use needs.
        rec["growth"] = self.placed(&b.id).await?["growth"].clone();
        rec["before"] = self.resident(sim).await?;
        let near = json!({ "x": b.at["mid"][0], "z": b.at["mid"][1], "r": 3.0 + f(&b.at["size"][0]).max(f(&b.at["size"][1])) / 2.0, "speed": k.speed });
        let sent = self
            .c
            .call("return window.__check.now()", Value::Null)
            .await?;
        // The camera following the resident (the old single object): `--radius` (else 7), `--beta`, `--alpha`, `--y`.
        let mut view = json!({ "radius": self.c.args.num("radius", 7.0) });
        for key in ["beta", "alpha", "y"] {
            if let Some(x) = self.c.args.opt(key).and_then(|x| x.parse::<f64>().ok()) {
                view[key] = json!(x);
            }
        }
        let go = json!({ "id": b.id, "sim": sim, "interaction": u["index"], "walk": k.walk, "near": near, "follow": k.follow, "view": view });
        self.c.call("window.__check.watch({ id: a.id, sim: a.sim, near: a.near }); await window.__send({ type: 'setSpeed', speed: a.walk }); await window.__send({ type: 'use', sim: a.sim, object: a.id, interaction: a.interaction }); if (a.follow) await window.__controls.follow(a.sim, a.view);", go).await?;
        // The others (`--sims`): the same use, each a moment after the one before (two at once would ask for one slot).
        for &other in &k.sims[1..] {
            sleep(300).await;
            self.c.call("await window.__send({ type: 'use', sim: a.sim, object: a.id, interaction: a.interaction })", json!({ "id": b.id, "sim": other, "interaction": u["index"] })).await?;
        }
        // On the way: the walk itself and a door's swing, which is over by the time they're using anything.
        for i in 0..k.walk_shots {
            if self
                .c
                .call(
                    "return window.__check.watched()?.usingAt !== null",
                    Value::Null,
                )
                .await?
                == json!(true)
            {
                break;
            }
            self.c.loaded(90_000).await?;
            let info = self.c.call("const o = (await window.__sims()).find((x) => x.id === a.sim); const w = window.__check.watched(); return { t: Math.round(w?.t ?? 0), sim: o && { id: o.id, x: +o.x.toFixed(2), z: +o.z.toFixed(2), moving: o.moving, pose: o.pose, using: o.using && o.object === a.id } };", json!({ "sim": sim, "id": b.id })).await?;
            let mut w =
                json!({ "file": self.c.shot(&format!("{name}-walk-{i:02}"), info.clone()).await? });
            merge(&mut w, info);
            rec["walk"].as_array_mut().expect("walk").push(w);
            sleep(k.every).await;
        }
        // Using it (seen in a frame), not taken (nothing to do for 4 s), or out of time.
        let outcome = "const w = window.__check.watched(); if (w.usingAt !== null) return 'using'; if (w.t > 4000 && w.t - w.busyAt > 4000) return 'not taken'; return w.t > a ? 'timeout' : false;";
        rec["outcome"] = until(page, outcome, &json!(k.cap), k.cap + 30_000, 16)
            .await
            .unwrap_or_else(|e| json!(format!("error: {}", first_line(&e))));
        let using = rec["outcome"] == "using";
        rec["usingAfter"] = self
            .c
            .call(
                "return window.__check.watched()?.usingAt ?? null",
                Value::Null,
            )
            .await?;
        if k.sims.len() > 1 && using {
            let all = "const all = await window.__sims(); return a.sims.every((sim) => all.some((x) => x.id === sim && x.using && x.object === a.id));";
            let together = until(
                page,
                all,
                &json!({ "sims": k.sims, "id": b.id }),
                k.cap,
                200,
            )
            .await
            .is_ok();
            rec["together"] = json!(together);
            if !together {
                self.c.note(format!(
                    "not all of {:?} at {} / {}",
                    k.sims, thing.def, u["id"]
                ));
            }
        }
        if !using {
            rec["screen"] = self.screen_text().await;
        }
        // What the game said meanwhile (a use refused: "needs a table", "isn't ripe yet").
        rec["toasts"] = self.toasts(&sent).await;
        if using && helper.is_none() {
            let (x, z, fw, fd) = (
                f(&b.at["x"]),
                f(&b.at["z"]),
                f(&b.at["size"][0]),
                f(&b.at["size"][1]),
            );
            // How far from the object's nearest face a resident stands (a use from the back or the side says so).
            let face = |s: &mut Value| {
                if s.is_object() {
                    let (px, pz) = (f(&s["x"]), f(&s["z"]));
                    s["distance"] = json!(round(
                        (x - px)
                            .max(0.0)
                            .max(px - (x + fw))
                            .hypot((z - pz).max(0.0).max(pz - (z + fd))),
                        2
                    ));
                }
            };
            let views = (self.c.args.num("views", 1.0) as usize).clamp(1, 4);
            for i in 0..k.shots {
                self.c.loaded(90_000).await?;
                let aimed = self.aim(&b.id, u["pose"].as_str()).await?;
                if let Some(v) = &aimed {
                    rec["view"] = v.clone();
                }
                // The other angles of `--views`: round the back, above (a seat, a top), low (a door's foot).
                let poses: Vec<Option<Value>> = match aimed.as_ref().filter(|_| views > 1) {
                    None => vec![None],
                    Some(v) => {
                        let (al, be, r, t) =
                            (f(&v["alpha"]), f(&v["beta"]), f(&v["radius"]), &v["target"]);
                        let all = [
                            (al, be, r),
                            (al + PI, be, r),
                            (al, 1.35, r * 1.15),
                            (al - 0.5, 0.35, r * 0.9),
                        ];
                        all.iter()
                            .take(views)
                            .map(|(al, be, r)| {
                                Some(json!({ "alpha": al, "beta": be, "radius": r, "target": t }))
                            })
                            .collect()
                    }
                };
                for (angle, pose) in poses.into_iter().enumerate() {
                    if let Some(p) = &pose {
                        self.c.call("await window.__camera(a)", p.clone()).await?;
                    }
                    sleep(if pose.is_some() { 60 } else { 120 }).await;
                    let mut info = self
                        .c
                        .call(
                            r#"const all = await window.__sims();
                            const clips = new Map((await window.__renderer?.objectClips?.(a.id)) ?? []);
                            const at = (who) => { const o = all.find((x) => x.id === who); return o && { id: who, pose: o.pose, using: o.using && o.object === a.id, interaction: o.interaction, action: o.action, x: +o.x.toFixed(2), z: +o.z.toFixed(2) }; };
                            const o = (await window.__world()).objects.find((x) => x.id === a.id);
                            const playing = clips.size ? Object.fromEntries([...clips].map(([name, c]) => [name, { time: +c.time.toFixed(2), duration: +c.duration.toFixed(2), kind: c.kind }])) : null;
                            return { t: Math.round(window.__check.watched()?.t ?? 0), object: o ? { x: o.x, z: o.z, rot: o.rot, open: Boolean(o.open) } : null, sim: at(a.sim), ...(a.others.length ? { others: a.others.map(at) } : {}), clips: playing };"#,
                            json!({ "sim": sim, "id": b.id, "others": k.sims[1..] }),
                        )
                        .await?;
                    face(&mut info["sim"]);
                    if let Some(others) = info.get_mut("others").and_then(Value::as_array_mut) {
                        others.iter_mut().for_each(face);
                    }
                    if angle > 0 {
                        info["angle"] = json!(angle);
                    }
                    let shot = if k.batch {
                        format!("{name}-{i:02}")
                    } else {
                        format!(
                            "{}play-{}-{}-{}-{}-{i:02}",
                            k.prefix, thing.def, b.at["x"], b.at["z"], b.at["rot"]
                        )
                    };
                    let v = if angle > 0 {
                        format!("-v{}", angle + 1)
                    } else {
                        String::new()
                    };
                    let mut s =
                        json!({ "file": self.c.shot(&format!("{shot}{v}"), info.clone()).await? });
                    merge(&mut s, info);
                    rec["shots"].as_array_mut().expect("shots").push(s);
                }
                if i + 1 < k.shots {
                    sleep(k.every).await;
                }
            }
        }
        // Held open whatever the use: the night clip; the open one while the object stays open.
        let names = bg["names"].as_array().cloned().unwrap_or_default();
        let mut held = names.clone();
        held.extend(bg["open"].as_str().map(|o| json!(o)));
        self.stop(&b.id, &held).await?;
        let watched = self
            .c
            .call("return window.__check.stop()", Value::Null)
            .await?;
        rec["after"] = self.resident(sim).await?;
        if k.sims.len() > 1 {
            let mut others = Vec::new();
            for &who in &k.sims[1..] {
                others.push(self.resident(who).await?);
            }
            rec["others"] = json!(others);
        }
        let clips = watched["clips"].as_object().cloned().unwrap_or_default();
        // Played: a clip of a use (not the ambient, growth, night or clock ones) that moved.
        let played: Vec<&String> = clips
            .iter()
            .filter(|(n, c)| {
                !names.contains(&json!(n))
                    && !["idle", "growth", "clock"].contains(&c["kind"].as_str().unwrap_or(""))
                    && f(&c["max"]) > 0.0
            })
            .map(|(n, _)| n)
            .collect();
        rec["played"] = json!(played);
        rec["clips"] = json!(clips);
        rec["motions"] = bg["any"].clone();
        rec["resident"] = if watched["resident"].is_array() {
            watched["resident"].clone()
        } else {
            json!([])
        };
        rec["timings"] = json!({ "total": t0.elapsed().as_millis() as u64, "usingAt": watched["usingAt"], "slowedAt": watched["slowedAt"], "fps": watched["fps"] });
        let mut errors = self.c.job_errors(job);
        errors.extend(watched["errors"].as_array().cloned().unwrap_or_default());
        rec["errors"] = json!(errors);
        rec["open"] = json!(self.placed(&b.id).await?["open"] == json!(true));
        self.record(&rec);
        let after = rec["usingAfter"]
            .as_f64()
            .map_or(String::new(), |t| format!(" after {:.1} s", t / 1000.0));
        let played = played
            .iter()
            .map(|s| s.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        let helper = helper.map_or(String::new(), |h| format!(" ({h})"));
        println!(
            "{} / {}{helper}: {}{after}, {:.1} s, played {}",
            thing.def,
            u["id"].as_str().unwrap_or(""),
            rec["outcome"].as_str().unwrap_or(""),
            t0.elapsed().as_secs_f64(),
            if played.is_empty() {
                "nothing"
            } else {
                &played
            }
        );
        Ok(rec)
    }

    /// Puts an object open or closed as a use needs it (a wall bed down to sleep in), with one of its own uses.
    async fn ready(
        &self,
        thing: &Thing,
        b: &Bought,
        uses: &[Value],
        want: Option<bool>,
        attempt: u32,
    ) -> Res<()> {
        let open = self.placed(&b.id).await?["open"] == json!(true);
        let Some(want) = want.filter(|w| *w != open) else {
            return Ok(());
        };
        let to = if want { "open" } else { "closed" };
        if let Some(by) = uses.iter().find(|u| u["leaves"] == to && u["when"] != to) {
            self.run_use(
                thing,
                b,
                by,
                attempt,
                Some(if want { "open" } else { "close" }),
            )
            .await?;
        }
        Ok(())
    }

    async fn sell_all(&self, bought: &[(String, Value)]) {
        for (def, id) in bought.iter().rev() {
            if !self.sell(id).await {
                self.c.note(format!("not sold: {def} ({id})"));
            }
        }
    }

    /// Buys `thing`'s helpers, then it (or takes the state's own), runs its uses (`only`: those indices, else the
    /// ones `--use` picks), sells what it bought.
    async fn run_object(&self, thing: &Thing, only: Option<&[i64]>, attempt: u32) -> Res<Outcome> {
        let k = &self.k;
        let not_bought = Outcome {
            failed: None,
            bought: false,
            unknown: false,
        };
        self.c.job(
            &format!("{} (buy)", thing.def),
            json!({ "attempt": attempt }),
        );
        let defs: Vec<&str> = std::iter::once(thing.def.as_str())
            .chain(thing.helpers.iter().map(|h| h.def.as_str()))
            .collect();
        let missing = self.c.call("return (await Promise.all(a.map((d) => window.__check.content('object', d)))).flatMap((o, i) => (o ? [] : [a[i]]))", json!(defs)).await?;
        if missing.as_array().is_some_and(|m| !m.is_empty()) {
            self.c.note(format!("no object {missing} in the content"));
            self.record(&json!({ "object": thing.def, "use": null, "attempt": attempt, "outcome": "unknown object", "unknown": missing }));
            return Ok(Outcome {
                failed: Some(Vec::new()),
                bought: false,
                unknown: true,
            });
        }
        let not = |outcome: &str, e: String, extra: Value| {
            self.c.note(e.clone());
            let mut r = json!({ "object": thing.def, "use": null, "attempt": attempt, "outcome": outcome, "errors": [e] });
            merge(&mut r, extra);
            self.record(&r);
        };
        // The helpers first (a desk, a table), where asked or wherever the game finds room.
        let (mut bought, mut with) = (Vec::new(), Vec::new());
        for h in &thing.helpers {
            match self.buy(&h.def, h.at).await? {
                Err(e) => {
                    not(
                        "helper not bought",
                        e,
                        json!({ "helper": h.def, "at": h.at }),
                    );
                    self.sell_all(&bought).await;
                    return Ok(not_bought);
                }
                Ok(got) => {
                    with.push(format!(
                        "{}@{},{},{}",
                        h.def, got.at["x"], got.at["z"], got.at["rot"]
                    ));
                    bought.push((h.def.clone(), got.id));
                }
            }
        }
        let at = match (thing.existing, thing.at) {
            (true, _) => None,
            (false, Some(at)) => Some(at),
            (false, None) if k.state.starts_with("review-") => self.stage_spot(&thing.def).await?,
            _ => None,
        };
        let got = if thing.existing {
            self.c.loaded(90_000).await?;
            let id = self
                .c
                .call(
                    "return (await window.__world()).objects.find((o) => o.def === a)?.id ?? null",
                    json!(thing.def),
                )
                .await?;
            if id.is_null() {
                Err(format!(
                    "no {} in {} (--use-existing takes what the state has)",
                    thing.def, k.state
                ))
            } else {
                Ok(Bought {
                    at: self.placed(&id).await?,
                    id,
                    with: Vec::new(),
                })
            }
        } else {
            self.buy(&thing.def, at).await?
        };
        let mut b = match got {
            Ok(b) => b,
            Err(e) => {
                not(
                    if thing.existing {
                        "not there"
                    } else {
                        "not bought"
                    },
                    e,
                    json!({ "at": at }),
                );
                self.sell_all(&bought).await;
                return Ok(not_bought);
            }
        };
        b.with = with;
        let uses = self.c.call("return ((await window.__check.content('object', a))?.interactions ?? []).map((i, index) => ({ id: i.id, index, label: i.label, pose: i.pose, anim: i.anim, when: i.when, leaves: i.leaves }))", json!(thing.def)).await?;
        let uses = uses.as_array().cloned().unwrap_or_default();
        let which = &k.which;
        let chosen: Vec<&Value> = uses
            .iter()
            .filter(|u| match only {
                Some(only) => only.contains(&u["index"].as_i64().unwrap_or(-1)),
                None => {
                    which == "all"
                        || (which == "ripe" && u["when"] == "ripe")
                        || which
                            .parse::<i64>()
                            .map_or(u["id"] == which.as_str(), |n| u["index"] == n)
                }
            })
            .collect();
        if self.c.args.has("shot-idle") && !chosen.is_empty() {
            // As bought: before any use moves it (a wall bed folded down, a table's chairs pulled out).
            let view = self.aim_still(&b.id).await?;
            self.c.shot(&format!("{}-idle", self.base_name(thing, &b)), json!({ "object": thing.def, "id": b.id, "at": b.pos(), "idle": true, "view": view })).await?;
        }
        if chosen.is_empty() {
            // Decor (no uses), or no such use: bought, one picture, sold.
            let offered: Vec<&Value> = uses.iter().map(|u| &u["id"]).collect();
            let view = self.aim_still(&b.id).await?;
            let file = self
                .c
                .shot(
                    &format!(
                        "{}{}-{}",
                        k.prefix,
                        slug(&thing.def),
                        if uses.is_empty() {
                            "no-uses"
                        } else {
                            "no-such-use"
                        }
                    ),
                    json!({}),
                )
                .await?;
            let mut r = json!({ "object": thing.def, "id": b.id, "at": b.pos(), "use": which, "attempt": attempt, "outcome": if uses.is_empty() { "no uses" } else { "no such use" }, "offers": offered, "view": view, "shots": [{ "file": file }] });
            merge(&mut r, self.about(thing, &b));
            self.record(&r);
            if uses.is_empty() {
                eprintln!("{} has no uses: one picture", thing.def);
            } else {
                eprintln!(
                    "{} has no interaction '{which}' (it offers: {})",
                    thing.def,
                    json!(offered)
                );
            }
        }
        let mut failed = Vec::new();
        for u in chosen {
            // A crop bought new is just planted: its "when ripe" uses aren't offered (`--use-existing` on
            // `review-garden`, or `--use ripe`, which runs them anyway and the game says why not).
            if u["when"] == "ripe"
                && which != "ripe"
                && self.placed(&b.id).await?["growth"] != json!(2)
            {
                let reason = if thing.existing {
                    "only when ripe (not ripe now)"
                } else {
                    "only when ripe (bought new, a crop is just planted: --use-existing it on review-garden)"
                };
                let mut r = json!({ "object": thing.def, "use": u["id"], "index": u["index"], "attempt": attempt, "outcome": "skipped", "reason": reason });
                merge(&mut r, self.about(thing, &b));
                self.record(&r);
                continue;
            }
            let want = match u["when"].as_str() {
                Some("open") => Some(true),
                Some("closed") => Some(false),
                _ => None,
            };
            self.ready(thing, &b, &uses, want, attempt).await?;
            let rec = self.run_use(thing, &b, u, attempt, None).await?;
            if rec["outcome"] != "using" {
                let mut u = u.clone();
                u["outcome"] = rec["outcome"].clone();
                failed.push(u);
            }
        }
        // Shut what a use left open, then sell it (not the state's own) and its helpers.
        self.ready(thing, &b, &uses, Some(false), attempt).await?;
        if !thing.existing {
            bought.push((thing.def.clone(), b.id.clone()));
        }
        self.sell_all(&bought).await;
        self.go_park().await?;
        Ok(Outcome {
            failed: Some(failed),
            bought: true,
            unknown: false,
        })
    }

    /// One social or phone action: the first of `--sims` starts it (with the second), the camera following them;
    /// until it's under way or out of time, then `--shots` pictures, then stopped. One record; its outcome.
    async fn run_talk(&self, kind: &str, id: &str) -> Res<String> {
        let (k, sim) = (&self.k, self.k.sims[0]);
        let job = self.c.job(&format!("{kind}/{id}"), json!({}));
        let with = k.sims.get(1).copied();
        let index = self.c.call("const c = await window.__check.content(); return (a.kind === 'social' ? c.socials : c.phoneActions).findIndex((x) => x.id === a.id)", json!({ "kind": kind, "id": id })).await?;
        let mut rec = json!({ kind: id, "sim": sim, "with": with, "outcome": null, "shots": [], "errors": [] });
        if f(&index) < 0.0 {
            let outcome = format!("no {kind} '{id}' in the content");
            self.c.note(outcome.clone());
            rec["outcome"] = json!(outcome);
            self.record(&rec);
            return Ok(outcome);
        }
        rec["before"] = self.resident(sim).await?;
        // The camera on them first: a kiss is over in seconds, before a glide from across the lot would arrive.
        self.c
            .call(
                "await window.__controls.follow(a.sim, a.view)",
                json!({ "sim": sim, "view": { "radius": self.c.args.num("radius", 5.0) } }),
            )
            .await?;
        sleep(1500).await;
        let sent = self
            .c
            .call("return window.__check.now()", Value::Null)
            .await?;
        let a = json!({ "kind": kind, "id": id, "index": index, "sim": sim, "with": with, "sent": sent });
        self.c.call("await window.__send({ type: 'setSpeed', speed: 1 }); if (a.kind === 'social') await window.__send({ type: 'social', sim: a.sim, target: a.with, social: a.index }); else await window.__send({ type: 'phone', sim: a.sim, action: a.index, ...(a.with !== null && a.id !== 'browse' ? { contact: a.with } : {}) });", a.clone()).await?;
        let t0 = Instant::now();
        let going = "const s = (await window.__sims()).find((x) => x.id === a.sim); if (!s) return false; const going = a.kind === 'social' ? s.partner === a.with && 'talking' : (s.action === 'phone' || s.action === 'phoneScreen') && 'on the phone'; if (going) return going; const said = window.__check.toasts(a.sent); return said.length ? `refused: ${said.join('; ')}` : false;";
        let outcome = until(&self.c.page, going, &a, k.cap, 200)
            .await
            .ok()
            .and_then(|v| v.as_str().map(String::from))
            .unwrap_or_else(|| "timeout".into());
        rec["outcome"] = json!(outcome);
        rec["startedAfter"] = json!(t0.elapsed().as_secs_f64());
        rec["toasts"] = self.toasts(&sent).await;
        if outcome.starts_with("refused") {
            self.c.note(format!("{kind} {id}: {outcome}"));
        } else if outcome != "timeout" {
            for i in 0..k.shots {
                sleep(120).await;
                let info = self.c.call("const all = await window.__sims(); return a.map((w) => { const s = all.find((x) => x.id === w); return s && { id: w, pose: s.pose, partner: s.partner, action: s.action, x: +s.x.toFixed(2), z: +s.z.toFixed(2) }; });", json!(k.sims)).await?;
                let file = self
                    .c
                    .shot(
                        &format!("{}{kind}-{}-{i:02}", k.prefix, slug(id)),
                        json!({ "sims": info }),
                    )
                    .await?;
                rec["shots"]
                    .as_array_mut()
                    .expect("shots")
                    .push(json!({ "file": file, "sims": info }));
                if i + 1 < k.shots {
                    sleep(k.every).await;
                }
            }
        } else {
            rec["screen"] = self.screen_text().await;
        }
        self.stop(&json!(-1), &[]).await?;
        let mut others = Vec::new();
        for &who in &k.sims[1..] {
            others.push(self.resident(who).await?);
        }
        rec["others"] = json!(others);
        rec["errors"] = json!(self.c.job_errors(job));
        self.record(&rec);
        let after = if outcome == "talking" || outcome == "on the phone" {
            format!(" after {:.1} s", f(&rec["startedAfter"]))
        } else {
            String::new()
        };
        println!(
            "{kind} {id}{}: {outcome}{after}",
            with.map_or(String::new(), |w| format!(" with {w}"))
        );
        Ok(outcome)
    }

    /// After a step failed: its error noted and recorded, and a new page when this one broke.
    async fn failed(&mut self, what: (&str, &str), who: String, e: &str) -> Res<()> {
        let e = first_line(e);
        self.c.note(format!("{who}: {e}"));
        let mut r = json!({ what.0: what.1, "outcome": format!("error: {e}") });
        if what.0 == "object" {
            r["use"] = Value::Null;
        }
        self.record(&r);
        if eval(&self.c.page, "1").await.is_err() {
            self.c.renew().await?;
        }
        Ok(())
    }

    async fn run(mut self) -> Res<()> {
        let open = self.open_state().await?;
        self.c.log.lock().expect("log")["setup"]["open"] = json!(open);
        let mut timings = Vec::new();
        for thing in self.k.things.clone() {
            let t0 = Instant::now();
            let mut result: Option<Outcome> = None;
            for attempt in 0..2 {
                // A long run wears the resident down, and a retry after anything but uses not taken (a baby's, one
                // needing something near) starts afresh; no resident to ask means the page broke.
                let now = self.resident(self.k.sims[0]).await.unwrap_or_default();
                let lowest = if now.is_null() {
                    0.0
                } else {
                    now["needs"]
                        .as_object()
                        .map_or(1.0, |n| n.values().map(f).fold(1.0, f64::min))
                };
                let afresh = attempt > 0
                    && result.as_ref().is_none_or(|r| {
                        !r.bought
                            || r.failed
                                .iter()
                                .flatten()
                                .any(|u| u["outcome"] != "not taken")
                    });
                let only: Option<Vec<i64>> = result
                    .as_ref()
                    .filter(|_| attempt > 0)
                    .and_then(|r| r.failed.as_ref())
                    .map(|f| f.iter().filter_map(|u| u["index"].as_i64()).collect());
                let tried = async {
                    if afresh || lowest < 0.25 {
                        let ms = self.open_state().await?;
                        self.c.log.lock().expect("log")["setup"]
                            [format!("reopened-{}-{attempt}", thing.def)] = json!(ms);
                    }
                    self.run_object(&thing, only.as_deref(), attempt).await
                }
                .await;
                match tried {
                    Ok(r)
                        if r.unknown
                            || (r.bought && r.failed.as_ref().is_some_and(Vec::is_empty)) =>
                    {
                        break;
                    }
                    Ok(r) => {
                        let why = if r.bought {
                            format!(
                                "{} failed",
                                r.failed
                                    .iter()
                                    .flatten()
                                    .filter_map(|u| u["id"].as_str())
                                    .collect::<Vec<_>>()
                                    .join(", ")
                            )
                        } else {
                            "not bought".into()
                        };
                        eprintln!(
                            "{}: {why}{}",
                            thing.def,
                            if attempt == 0 { ", once more" } else { "" }
                        );
                        result = Some(r);
                    }
                    Err(e) => {
                        self.failed(("object", &thing.def), thing.def.clone(), &e)
                            .await?;
                        result = None;
                    }
                }
            }
            timings.push(
                json!({ "object": thing.def, "seconds": round(t0.elapsed().as_secs_f64(), 1) }),
            );
        }
        for (kind, id) in self.k.talks.clone() {
            let t0 = Instant::now();
            let tried = async {
                let ms = self.open_state().await?;
                self.c.log.lock().expect("log")["setup"][format!("opened-{kind}-{id}")] = json!(ms);
                self.run_talk(&kind, &id).await
            }
            .await;
            match tried {
                Ok(outcome) => timings.push(json!({ kind.as_str(): id, "seconds": round(t0.elapsed().as_secs_f64(), 1), "outcome": outcome })),
                Err(e) => self.failed((&kind, &id), format!("{kind} {id}"), &e).await?,
            }
        }
        self.c.set("timings", json!(timings));
        Ok(())
    }
}

async fn places(c: &Check) -> Res<()> {
    let a = &c.args;
    let state = a.flag("state", "visitable");
    let tag = a.flag(
        "tag",
        if state.ends_with("-night") {
            "night"
        } else {
            "day"
        },
    );
    let (named, views) = (
        a.list("places", ""),
        a.list("views", "closed,inside,upstairs"),
    );
    let (beta, turn) = (a.num("beta", 0.8), a.num("turn", 0.5));
    c.job(&format!("open {state}"), json!({}));
    browser::goto(
        &c.page,
        &c.url(&[("state", Some(&state)), ("debug", Some(""))]),
    )
    .await?;
    until(&c.page, "return typeof window.__places === 'function' && (await window.__world?.()) && (await window.__sims?.()).length > 0", &Value::Null, 120_000, 250).await?;
    c.loaded(120_000).await?;
    // Paused: the clock (and so the light and who is where) stays the state's.
    c.call(
        "await window.__send({ type: 'setSpeed', speed: 0 })",
        Value::Null,
    )
    .await?;
    sleep(2000).await;
    let all = c
        .call("return window.__places()", Value::Null)
        .await?
        .as_array()
        .cloned()
        .unwrap_or_default();
    c.set("places", json!(all));
    if all.is_empty() {
        c.note(format!("no place in {state} has a lot of its own"));
    }
    let missing: Vec<&String> = named
        .iter()
        .filter(|n| !all.iter().any(|p| p["name"] == n.as_str()))
        .collect();
    if !missing.is_empty() {
        c.note(format!("no place named {missing:?}"));
    }
    let chosen: Vec<Value> = if !named.is_empty() {
        all.iter()
            .filter(|p| named.iter().any(|n| p["name"] == n.as_str()))
            .cloned()
            .collect()
    } else if a.has("all") {
        all.clone()
    } else {
        // One place per layout (the last of each), in layout order.
        let mut by: Vec<(String, Value)> = Vec::new();
        for p in all.iter().filter(|p| p["template"].is_string()) {
            let t = p["template"].as_str().unwrap_or("").to_string();
            match by.iter_mut().find(|(k, _)| *k == t) {
                Some(slot) => slot.1 = p.clone(),
                None => by.push((t, p.clone())),
            }
        }
        by.sort_by(|x, y| x.0.cmp(&y.0));
        by.into_iter().map(|(_, p)| p).collect()
    };
    let list: Vec<String> = chosen
        .iter()
        .map(|p| {
            format!(
                "{} ({})",
                p["template"].as_str().unwrap_or("?"),
                p["name"].as_str().unwrap_or("")
            )
        })
        .collect();
    println!(
        "{} places with a lot in {state}; {} to shoot: {}",
        all.len(),
        chosen.len(),
        list.join(", ")
    );
    // The camera on the lot's walls' box (else the lot), from its entry side `turn` round, as far off as the box needs.
    let frame = async |p: &Value, storey: f64, low: f64, far: f64| {
        c.call(
            r#"const l = (await window.__world()).plots[a.plot];
            const [x0, z0, x1, z1] = l.house ?? [l.x, l.z, l.x + l.w, l.z + l.d];
            const [cx, cz] = [(x0 + x1) / 2, (z0 + z1) / 2];
            const [ex, ez] = l.entry ?? [l.x + l.w / 2, l.z + l.d];
            const alpha = Math.atan2(ez - cz, ex - cx) + a.turn;
            const y = (await window.__camera()).target[1];
            const radius = Math.max(12, Math.hypot(x1 - x0, z1 - z0) * 1.05 * a.far);
            await window.__camera({ alpha, beta: a.beta, radius, target: [cx, y + a.storey * 3, cz] });
            return { alpha, beta: a.beta, radius, target: [cx, y, cz] };"#,
            json!({ "plot": p["plot"], "storey": storey, "beta": beta - low, "turn": turn, "far": far }),
        )
        .await
    };
    let ready = async || {
        sleep(1500).await;
        // (The bench's `settle` waits for the street and the builds.)
        let _ = c.call("await window.__bench.settle()", Value::Null).await;
        let _ = c.loaded(60_000).await;
        sleep(1000).await;
    };
    let on = |v: &str| views.iter().any(|x| x == v);
    for p in &chosen {
        let name = p["name"].as_str().unwrap_or("");
        let id = slug(p["template"].as_str().unwrap_or(name));
        let extra = json!({ "kind": "place", "place": name, "template": p["template"], "plot": p["plot"], "tag": tag });
        let job = |view: &str| c.job(&format!("{id}-{view}-{tag}"), extra.clone());
        let shot = async |view: &str, camera: Value| {
            let mut e = extra.clone();
            merge(&mut e, json!({ "view": view, "camera": camera }));
            c.shot(&format!("{id}-{view}-{tag}"), e).await.map(|_| ())
        };
        let shots = async {
            if on("closed") {
                job("closed");
                c.call("await window.__controls.lookInside(null); await window.__controls.setStorey(0); await window.__showPlot(a);", p["plot"].clone()).await?;
                ready().await;
                let camera = frame(p, 0.0, -0.3, 1.6).await?;
                ready().await;
                shot("closed", camera).await?;
            }
            if on("inside") {
                job("inside");
                if c.call("return window.__lookInside(a, 0)", json!(name))
                    .await?
                    .is_null()
                {
                    return Err(format!("no lot for {name}"));
                }
                ready().await;
                let camera = frame(p, 0.0, 0.0, 1.0).await?;
                ready().await;
                shot("inside", camera).await?;
            }
            if on("far") {
                job("far");
                c.call("return window.__lookInside(a, 0)", json!(name))
                    .await?;
                ready().await;
                frame(p, 0.0, -0.1, 1.0).await?;
                let camera = c
                    .call("return window.__camera({ radius: 150 })", Value::Null)
                    .await?;
                ready().await;
                shot("far", camera).await?;
            }
            if on("upstairs") && f(&p["storeys"]) > 1.0 {
                job("upstairs");
                c.call("return window.__lookInside(a, 1)", json!(name))
                    .await?;
                ready().await;
                let camera = frame(p, 1.0, 0.0, 1.0).await?;
                ready().await;
                shot("upstairs", camera).await?;
                c.call("await window.__controls.setStorey(0)", Value::Null)
                    .await?;
            }
            Ok::<(), String>(())
        };
        if let Err(e) = shots.await {
            c.note(format!("no picture of {name}: {}", first_line(&e)));
        }
    }
    let _ = c
        .call("await window.__controls.lookInside(null)", Value::Null)
        .await;
    Ok(())
}

/// A picture in the evidence folder: where (`rel`, its folders), its name, when, and what its name says.
#[derive(Clone, Default)]
struct Png {
    rel: String,
    name: String,
    dirs: Vec<String>,
    time: f64,
    /// The clip, or the use, it shows.
    what: String,
    t: f64,
    shot: String,
    stage: String,
}

/// Life stages as pictures name them, in the order a sheet shows them (`default`: grown-ups).
const STAGES: [&str; 7] = [
    "baby",
    "child",
    "teen",
    "youngAdult",
    "adult",
    "default",
    "elder",
];
/// Most pictures a sheet: 2 × 2, or 3 × 2.
const TILES: usize = 6;

fn stage_in<'a>(tokens: impl Iterator<Item = &'a str> + Clone) -> Option<&'static str> {
    STAGES.into_iter().find(|s| tokens.clone().any(|t| t == *s))
}

/// The newest picture of each file name (a use taken again in a later chunk), in name order.
fn newest(files: &[Png]) -> Vec<Png> {
    let mut by: HashMap<&str, &Png> = HashMap::new();
    for p in files {
        if by.get(p.name.as_str()).is_none_or(|q| q.time < p.time) {
            by.insert(&p.name, p);
        }
    }
    let mut v: Vec<Png> = by.into_values().cloned().collect();
    v.sort_by(|a, b| a.name.cmp(&b.name));
    v
}

/// The one nearest the folder's top (the main run, not a redo in a subfolder), newest first.
fn top(files: &[Png]) -> Option<Png> {
    files
        .iter()
        .min_by(|a, b| {
            a.dirs
                .len()
                .cmp(&b.dirs.len())
                .then(b.time.total_cmp(&a.time))
        })
        .cloned()
}

/// Groups by `key` in first-seen order.
fn groups(files: Vec<Png>, key: impl Fn(&Png) -> String) -> Vec<Vec<Png>> {
    let mut g: Vec<(String, Vec<Png>)> = Vec::new();
    for p in files {
        let k = key(&p);
        match g.iter_mut().find(|(x, _)| *x == k) {
            Some((_, v)) => v.push(p),
            None => g.push((k, vec![p])),
        }
    }
    g.into_iter().map(|(_, v)| v).collect()
}

/// Each use once: its middle picture (`-01` of three).
fn middles(files: Vec<Png>, key: impl Fn(&Png) -> String) -> Vec<Png> {
    groups(files, key)
        .into_iter()
        .map(|s| {
            s.iter()
                .find(|p| p.shot == "01")
                .unwrap_or(&s[s.len() / 2])
                .clone()
        })
        .collect()
}

/// An object's tiles (gallery, game camera, a use, a clip held open, a close-up, at night, then the rest) and its
/// sheets by life stage, found by the names the other tools give pictures.
fn pictures(
    id: &str,
    model: Option<&str>,
    pngs: &[Png],
    stations: &HashMap<String, String>,
) -> (Vec<Png>, Vec<Vec<Png>>) {
    let mut names = vec![slug(id)];
    names.extend(model.map(slug).filter(|m| *m != slug(id)));
    let any = names
        .iter()
        .map(|n| regex::escape(n))
        .collect::<Vec<_>>()
        .join("|");
    let re = |p: String| Regex::new(&p).expect("regex");
    let (gallery, game) = (
        re(format!(r"^gallery-({any})\.png$")),
        re(format!(r"^gallery-game-({any})\.png$")),
    );
    let (clip, used) = (
        re(format!(r"^clips-({any})-(.+)-t([\d.]+)\.png$")),
        re(format!(r"^({any})-(.+?)(?:-(\d+))?\.png$")),
    );
    // A pose shot is of the object when the station its name ends with is ("…-2-sleep-two"), else by an id in it.
    let posed_on = |stem: &str| {
        let words: Vec<&str> = stem.split(['-', '_']).collect();
        (1..words.len())
            .find_map(|k| stations.get(&bare(&words[k..].concat())))
            .map_or_else(
                || stem.split('-').any(|t| names.iter().any(|n| n == t)),
                |def| def == id,
            )
    };
    let (mut gal, mut close, mut games, mut clips) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let (mut uses, mut night, mut staged, mut ages) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for p in pngs {
        let stem = p.name.trim_end_matches(".png");
        if gallery.is_match(&p.name) {
            if p.dirs.iter().any(|d| d == "close") {
                &mut close
            } else {
                &mut gal
            }
            .push(p.clone());
        } else if game.is_match(&p.name) {
            games.push(p.clone());
        } else if let Some(m) = clip.captures(&p.name) {
            clips.push(Png {
                what: m[2].to_string(),
                t: m[3].parse().unwrap_or(0.0),
                ..p.clone()
            });
        } else if stem.starts_with("poses-") && posed_on(stem) {
            ages.push(Png {
                stage: stage_in(stem.split('-')).unwrap_or("default").into(),
                ..p.clone()
            });
        } else if let Some(m) = used.captures(&p.name) {
            // In play: at another life stage (a folder named for it), at night, or as the state has them.
            let stage = stage_in(p.dirs.iter().flat_map(|d| d.split('-')));
            let q = Png {
                what: m[2].to_string(),
                shot: m.get(3).map_or("", |s| s.as_str()).into(),
                stage: stage.unwrap_or("").into(),
                ..p.clone()
            };
            if stage.is_some() {
                staged.push(q);
            } else if p.dirs.iter().any(|d| d.starts_with("night")) {
                night.push(q);
            } else {
                uses.push(q);
            }
        }
    }
    let mut uses = middles(newest(&uses), |p| p.what.clone());
    uses.sort_by_key(|p| p.what == "no-uses");
    ages.extend(middles(staged, |p| {
        format!("{}:{}", p.dirs.join("/"), p.what)
    }));
    // Each clip held open (its latest time), the main run's first, then other framings (`clips/side/`, `clips-tall/`).
    let mut open: Vec<Png> = groups(clips, |p| format!("{}:{}", p.dirs.join("/"), p.what))
        .into_iter()
        .filter_map(|g| g.into_iter().reduce(|a, b| if b.t > a.t { b } else { a }))
        .collect();
    open.sort_by(|a, b| a.dirs.len().cmp(&b.dirs.len()).then(a.rel.cmp(&b.rel)));
    let night = newest(&night);
    let firsts = [
        top(&gal),
        top(&games),
        uses.first().cloned(),
        open.first().cloned(),
        top(&close),
        night.first().cloned(),
    ];
    let mut tiles: Vec<Png> = Vec::new();
    for p in firsts
        .into_iter()
        .flatten()
        .chain(open.into_iter().skip(1))
        .chain(uses.into_iter().skip(1))
        .chain(night.into_iter().skip(1))
    {
        if tiles.len() < TILES && !tiles.iter().any(|t| t.rel == p.rel) {
            tiles.push(p);
        }
    }
    // By life stage: the same picture (its name without the stage) at each stage side by side, a sheet holding as
    // many such sets as fit whole.
    let key = |p: &Png| {
        p.rel
            .split('/')
            .map(|part| {
                part.trim_end_matches(".png")
                    .split('-')
                    .filter(|t| *t != p.stage)
                    .collect::<Vec<_>>()
                    .join("-")
            })
            .collect::<Vec<_>>()
            .join("/")
    };
    let mut sheets: Vec<Vec<Png>> = Vec::new();
    for mut set in groups(newest(&ages), key) {
        set.sort_by_key(|p| STAGES.iter().position(|s| *s == p.stage));
        for part in set.chunks(TILES) {
            match sheets.last_mut() {
                Some(last) if last.len() + part.len() <= TILES => last.extend_from_slice(part),
                _ => sheets.push(part.to_vec()),
            }
        }
    }
    (tiles, sheets)
}

/// Lower case letters and digits only: how a pose station's label and a picture's name meet.
fn bare(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect()
}

/// Every picture under `dir` but the sheets.
fn pngs_in(dir: &Path, rel: &str, out: &Path, into: &mut Vec<Png>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let (path, name) = (e.path(), e.file_name().to_string_lossy().into_owned());
        let r = if rel.is_empty() {
            name.clone()
        } else {
            format!("{rel}/{name}")
        };
        if path.is_dir() {
            if name != "sheets" && !path.starts_with(out) {
                pngs_in(&path, &r, out, into);
            }
        } else if name.ends_with(".png") {
            let time = e
                .metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0.0, |d| d.as_secs_f64());
            let dirs = rel
                .split('/')
                .filter(|d| !d.is_empty())
                .map(String::from)
                .collect();
            into.push(Png {
                rel: r,
                name,
                dirs,
                time,
                ..Png::default()
            });
        }
    }
}

/// One sheet: `tiles` in a grid under `title`, each whole and labelled with its file; 1600 wide and as tall as the
/// pictures need (about 1000 for 2 × 2, 700 for 3 × 2).
async fn compose(
    c: &Check,
    dir: &Path,
    html_file: &Path,
    name: &str,
    title: &str,
    tiles: &[Png],
) -> Res<()> {
    let (cols, rows) = (
        if tiles.len() <= 4 { 2.0 } else { 3.0 },
        if tiles.len() <= 2 { 1.0 } else { 2.0 },
    );
    // The tallest picture's shape (a PNG's width and height are at bytes 16 and 20).
    let be = |b: &[u8]| f64::from(u32::from_be_bytes([b[0], b[1], b[2], b[3]]));
    let aspect = tiles
        .iter()
        .filter_map(|p| {
            std::fs::read(dir.join(&p.rel))
                .ok()
                .filter(|b| b.len() >= 24)
        })
        .map(|b| be(&b[20..]) / be(&b[16..]).max(1.0))
        .fold(0.0, f64::max);
    let height =
        (36.0 + rows * ((1592.0 - 4.0 * (cols - 1.0)) / cols * aspect) + 4.0 * (rows - 1.0))
            .round();
    browser::cdp(
        &c.page,
        "Emulation.setDeviceMetricsOverride",
        json!({ "width": 1600, "height": height, "deviceScaleFactor": 1, "mobile": false }),
    )
    .await?;
    let esc = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;");
    let src = |p: &Png| {
        format!("file://{}", dir.join(&p.rel).display())
            .replace('%', "%25")
            .replace(' ', "%20")
            .replace('#', "%23")
            .replace('?', "%3F")
    };
    let figures: String = tiles
        .iter()
        .map(|p| {
            format!(
                "<figure><img src=\"{}\"><figcaption>{}</figcaption></figure>",
                src(p),
                esc(&p.rel)
            )
        })
        .collect();
    let html = format!(
        "<!doctype html><meta charset=utf-8><style>
        body {{ margin: 0; width: 1600px; height: {height}px; display: flex; flex-direction: column; background: #1d1f21; color: #eee; font: 15px system-ui, sans-serif; }}
        h1 {{ margin: 0; padding: 0 12px; height: 32px; line-height: 32px; font-size: 17px; font-weight: 600; }}
        main {{ flex: 1; min-height: 0; display: grid; grid-template-columns: repeat({cols}, 1fr); grid-template-rows: repeat({rows}, 1fr); gap: 4px; padding: 0 4px 4px; }}
        figure {{ margin: 0; position: relative; min-height: 0; background: #000; }}
        img {{ width: 100%; height: 100%; object-fit: contain; display: block; }}
        figcaption {{ position: absolute; left: 0; top: 0; max-width: calc(100% - 16px); padding: 3px 8px; background: #000c; color: #fff; overflow-wrap: anywhere; }}
        </style><h1>{}</h1><main>{figures}</main>",
        esc(title)
    );
    browser::write(html_file, html);
    // A file page loads the pictures beside it straight from the disk: no server, no copies.
    browser::goto(&c.page, &format!("file://{}", html_file.display())).await?;
    wait(
        &c.page,
        "[...document.images].every((i) => i.complete)",
        20_000,
        50,
    )
    .await?;
    c.shot(
        name,
        json!({ "kind": "sheet", "tiles": tiles.iter().map(|p| &p.rel).collect::<Vec<_>>() }),
    )
    .await
    .map(|_| ())
}

async fn sheet(c: &Check, dir: &Path) -> Res<()> {
    let folder = dir
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let read = |p: &Path| std::fs::read_to_string(p).map_err(|e| format!("{}: {e}", p.display()));
    let lines = |text: String| {
        text.lines()
            .map(|l| l.split('#').next().unwrap_or("").trim().to_string())
            .filter(|l| !l.is_empty())
            .collect::<Vec<_>>()
    };
    // The objects: given, else the review's list for this folder, else the ids in backticks opening its index's rows.
    let lists = dir.join("../lists");
    let listed = [format!("{folder}.txt"), format!("{folder}.models.txt")]
        .into_iter()
        .map(|f| lists.join(f))
        .find(|f| f.exists());
    let ids: Vec<String> = if let Some(ids) = c.args.opt("ids") {
        browser::split(&ids)
    } else if let Some(f) = c.args.opt("ids-file").map(PathBuf::from).or(listed) {
        lines(read(&f)?)
    } else {
        let row = Regex::new(r"^\|(?:[^|`]*\|)?\s*`([^`]+)`").expect("regex");
        let mut ids: Vec<String> = Vec::new();
        for m in read(&dir.join("index.md"))?
            .lines()
            .filter_map(|l| row.captures(l))
        {
            if !ids.iter().any(|i| *i == m[1]) {
                ids.push(m[1].to_string());
            }
        }
        ids
    };
    if ids.is_empty() {
        return Err(format!(
            "no objects for {}: give --ids or --ids-file",
            dir.display()
        ));
    }
    // Each object's model: gallery and clip pictures are named by it.
    let content = browser::root().join("web/public/content");
    let base: Value =
        serde_json::from_str(&read(&content.join("base.json"))?).map_err(|e| e.to_string())?;
    let included: Vec<Value> = base["include"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter_map(|f| serde_json::from_str(&std::fs::read_to_string(content.join(f)).ok()?).ok())
        .collect();
    let models: HashMap<&str, &str> = std::iter::once(&base)
        .chain(&included)
        .flat_map(|file| file["objects"].as_array().into_iter().flatten())
        .filter_map(|o| Some((o["id"].as_str()?, o["model"].as_str()?)))
        .collect();
    // The poses page's own stations, whose shots are named by label ("feed baby": the crib's).
    let poses = read(&browser::root().join("crates/client/app/src/dev/poses.rs"))?;
    let station =
        Regex::new(r#"(?m)^\s*\("([^"]+)", "([^"]+)", "[^"]*", "[^"]*"\),"#).expect("regex");
    let stations: HashMap<String, String> = station
        .captures_iter(&poses)
        .map(|m| (bare(&m[1]), m[2].to_string()))
        .collect();
    let mut pngs = Vec::new();
    pngs_in(dir, "", &c.out, &mut pngs);
    let html_file = std::env::temp_dir().join(format!("check-sheet-{}.html", std::process::id()));
    let (mut done, mut without) = (Vec::new(), Vec::new());
    for id in &ids {
        c.job(&slug(id), json!({}));
        let (tiles, ages) = pictures(id, models.get(id.as_str()).copied(), &pngs, &stations);
        let mut sheets = Vec::new();
        let made = async {
            if !tiles.is_empty() {
                compose(
                    c,
                    dir,
                    &html_file,
                    &format!("obj-{}", slug(id)),
                    &format!("{id} · {folder}"),
                    &tiles,
                )
                .await?;
                sheets.push(format!("obj-{}.png", slug(id)));
            }
            for (k, part) in ages.iter().enumerate() {
                let name = format!(
                    "age-{}{}",
                    slug(id),
                    if k > 0 {
                        format!("-{}", k + 1)
                    } else {
                        String::new()
                    }
                );
                let mut stages: Vec<&str> = Vec::new();
                for p in part {
                    if !stages.contains(&p.stage.as_str()) {
                        stages.push(&p.stage);
                    }
                }
                compose(
                    c,
                    dir,
                    &html_file,
                    &name,
                    &format!("{id} · {folder} · by life stage: {}", stages.join(", ")),
                    part,
                )
                .await?;
                sheets.push(format!("{name}.png"));
            }
            Ok::<(), String>(())
        };
        if let Err(e) = made.await {
            c.note(format!("no sheet: {}", first_line(&e)));
        }
        if sheets.is_empty() {
            without.push(id.clone());
        }
        done.push(json!({ "id": id, "sheets": sheets, "tiles": tiles.len(), "ages": ages.iter().map(Vec::len).sum::<usize>() }));
    }
    let _ = std::fs::remove_file(&html_file);
    let count = |prefix: &str| {
        done.iter()
            .flat_map(|s| s["sheets"].as_array().into_iter().flatten())
            .filter(|f| f.as_str().is_some_and(|f| f.starts_with(prefix)))
            .count()
    };
    let none = if without.is_empty() {
        String::new()
    } else {
        format!("; no pictures for {}", without.join(", "))
    };
    println!(
        "{folder}: {} objects, {} object sheets, {} age sheets in {}{none}",
        ids.len(),
        count("obj-"),
        count("age-"),
        c.out.display()
    );
    c.set("sheets", json!(done));
    c.set("without", json!(without));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_objects_line_reads_its_place_and_helpers() {
        let desk = Helper {
            def: "deskSimple".into(),
            at: Some([10, 13, 2]),
        };
        assert_eq!(
            items("toilet,fridge@23,14,0,sink", false),
            ["toilet", "fridge@23,14,0", "sink"]
        );
        let t = parse_thing("officeChair with deskSimple@10,13,2 lamp", &[], None).expect("a line");
        assert_eq!(
            t,
            Thing {
                def: "officeChair".into(),
                at: None,
                existing: false,
                helpers: vec![
                    desk.clone(),
                    Helper {
                        def: "lamp".into(),
                        at: None
                    }
                ]
            }
        );
        let t = parse_thing("crib@existing", std::slice::from_ref(&desk), Some("1,2,3"))
            .expect("a line");
        assert!(t.existing && t.at.is_none() && t.helpers == [desk]);
        assert_eq!(
            parse_thing("sofa", &[], Some("1,2,3")).expect("a line").at,
            Some([1, 2, 3])
        );
        assert!(parse_thing("sofa@1,2", &[], None).is_err());
    }
}
