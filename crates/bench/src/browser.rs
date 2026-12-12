//! What the benches share: the command line, `cargo serve` (or `--url`), the compressed assets served beside it as
//! `?opt=`, Chromium launched on the real GPU and driven over CDP, and the page calls every bench makes.

use chromiumoxide::browser::{Browser, BrowserConfig};
use chromiumoxide::cdp::browser_protocol::browser::BrowserContextId;
use chromiumoxide::cdp::browser_protocol::page::EventFileChooserOpened;
use chromiumoxide::cdp::browser_protocol::target::{
    CreateBrowserContextParams, CreateTargetParams,
};
use chromiumoxide::cdp::js_protocol::runtime::{
    EvaluateParams, EventConsoleApiCalled, EventExceptionThrown,
};
use chromiumoxide::handler::viewport::Viewport;
use chromiumoxide::layout::Point;
use chromiumoxide::page::{Page, ScreenshotParams};
use chromiumoxide::types::{Command, Method, MethodId};
use futures::StreamExt;
use serde::Serialize;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::process::{Child, Command as Process};

pub type Res<T> = Result<T, String>;

/// A command line read as the scripts before it read theirs: `--name value`, `--name` alone.
#[derive(Clone)]
pub struct Args(pub Vec<String>);

impl Args {
    pub fn opt(&self, name: &str) -> Option<String> {
        let i = self.0.iter().position(|a| a == &format!("--{name}"))?;
        self.0.get(i + 1).filter(|v| !v.starts_with("--")).cloned()
    }
    pub fn flag(&self, name: &str, fallback: &str) -> String {
        self.opt(name).unwrap_or_else(|| fallback.to_string())
    }
    pub fn has(&self, name: &str) -> bool {
        self.0.iter().any(|a| a == &format!("--{name}"))
    }
    pub fn num(&self, name: &str, fallback: f64) -> f64 {
        self.opt(name)
            .and_then(|v| v.parse().ok())
            .unwrap_or(fallback)
    }
    pub fn list(&self, name: &str, fallback: &str) -> Vec<String> {
        split(&self.flag(name, fallback))
    }
    /// The two values after `--name` (`--compare <a> <b>`).
    pub fn pair(&self, name: &str) -> Option<(String, String)> {
        let i = self.0.iter().position(|a| a == &format!("--{name}"))?;
        Some((self.0.get(i + 1)?.clone(), self.0.get(i + 2)?.clone()))
    }
}

pub fn split(s: &str) -> Vec<String> {
    s.split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .collect()
}

/// The checkout this binary was built in.
pub fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("the checkout")
}

/// Now in UTC as `2026-12-09-10-11-12`: the result folders' names.
pub fn stamp() -> String {
    let s = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64;
    let (days, rem) = (s.div_euclid(86_400), s.rem_euclid(86_400));
    // (Days to a civil date: Howard Hinnant's algorithm.)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02}-{:02}-{:02}-{:02}",
        rem / 3600,
        rem / 60 % 60,
        rem % 60
    )
}

/// The output folder: `--out`, else `bench-results/<prefix><time>`, made.
pub fn out_dir(args: &Args, prefix: &str) -> PathBuf {
    let out = args.opt("out").map(PathBuf::from).unwrap_or_else(|| {
        root()
            .join("bench-results")
            .join(format!("{prefix}{}", stamp()))
    });
    std::fs::create_dir_all(&out).expect("the output folder");
    out
}

pub fn write(path: &Path, text: impl AsRef<[u8]>) {
    std::fs::write(path, text).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
}

pub fn pretty(v: &Value) -> String {
    serde_json::to_string_pretty(v).expect("json")
}

/// The median of the finite numbers (the mean of the middle two for an even count).
pub fn median(xs: &[f64]) -> Option<f64> {
    let mut s: Vec<f64> = xs.iter().copied().filter(|x| x.is_finite()).collect();
    s.sort_by(f64::total_cmp);
    let n = s.len();
    (n > 0).then(|| {
        if n % 2 == 1 {
            s[n / 2]
        } else {
            (s[n / 2 - 1] + s[n / 2]) / 2.0
        }
    })
}

/// A time in ms as the rate it allows (a second over it); zero-safe.
pub fn hz(ms: f64) -> f64 {
    1000.0 / ms.max(1e-9)
}

pub fn round(x: f64, places: i32) -> f64 {
    let k = 10f64.powi(places);
    (x * k).round() / k
}

pub async fn sleep(ms: u64) {
    tokio::time::sleep(Duration::from_millis(ms)).await;
}

/// A server the pages come from: `--url` as it is, else `cargo serve` started from this checkout on `port` (the
/// first free one from there: the one it prints), with `--dir` a built site. Stopped when dropped.
pub struct Server {
    pub url: String,
    _child: Option<Child>,
}

impl Drop for Server {
    fn drop(&mut self) {
        if let Some(pid) = self._child.as_ref().and_then(Child::id) {
            forget(pid);
        }
    }
}

/// What a signal must not leave behind: the browsers' and servers' process ids, with a browser's fresh profile.
static LIVE: Mutex<Vec<(u32, Option<PathBuf>)>> = Mutex::new(Vec::new());

fn keep(pid: u32, dir: Option<PathBuf>) {
    LIVE.lock().expect("live").push((pid, dir));
}

fn forget(pid: u32) {
    LIVE.lock().expect("live").retain(|l| l.0 != pid);
}

/// Every browser and server still running stopped (asked, then killed after 3 s) and the fresh profiles removed:
/// what Ctrl-C or SIGTERM leaves to do, whatever the bench was waiting for.
pub fn stop_all() {
    let live = std::mem::take(&mut *LIVE.lock().expect("live"));
    for (pid, _) in &live {
        // SAFETY: a signal to a process this one started.
        unsafe { libc::kill(*pid as i32, libc::SIGTERM) };
    }
    let end = Instant::now() + Duration::from_secs(3);
    for (pid, dir) in &live {
        // (Reaped when it has gone; still there after the 3 s: killed.)
        // SAFETY: as above; `waitpid` on a child of this process, not blocking.
        while unsafe { libc::waitpid(*pid as i32, std::ptr::null_mut(), libc::WNOHANG) } == 0
            && Instant::now() < end
        {
            std::thread::sleep(Duration::from_millis(50));
        }
        unsafe { libc::kill(*pid as i32, libc::SIGKILL) };
        if let Some(d) = dir {
            let _ = std::fs::remove_dir_all(d);
        }
    }
}

pub async fn server(url: Option<String>, port: u16, site: Option<&Path>) -> Res<Server> {
    if let Some(url) = url {
        return Ok(Server {
            url: url.trim_end_matches('/').to_string(),
            _child: None,
        });
    }
    let mut cmd = Process::new("cargo");
    cmd.current_dir(root())
        .args(["serve", "--port", &port.to_string()])
        .kill_on_drop(true);
    if let Some(dir) = site {
        cmd.arg("--dir").arg(dir);
    }
    let mut child = cmd
        .stdout(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| format!("cargo serve: {e}"))?;
    let stdout = child.stdout.take().expect("piped");
    if let Some(pid) = child.id() {
        keep(pid, None);
    }
    // (The first run builds the server.)
    let found = tokio::time::timeout(Duration::from_secs(600), async move {
        let mut lines = tokio::io::BufReader::new(stdout);
        let mut line = String::new();
        loop {
            line.clear();
            if tokio::io::AsyncBufReadExt::read_line(&mut lines, &mut line)
                .await
                .ok()?
                == 0
            {
                return None;
            }
            if let Some(rest) = line.split("serve: http://localhost:").nth(1) {
                let port = rest.split('/').next()?.to_string();
                // (Its later lines would fill the pipe: read them on.)
                tokio::spawn(async move {
                    while tokio::io::AsyncBufReadExt::read_line(&mut lines, &mut String::new())
                        .await
                        .is_ok_and(|n| n > 0)
                    {}
                });
                return Some(port);
            }
        }
    })
    .await;
    match found {
        Ok(Some(p)) => Ok(Server {
            url: format!("http://127.0.0.1:{p}"),
            _child: Some(child),
        }),
        _ => Err("cargo serve did not say where it listens".into()),
    }
}

/// `cargo assets`' output (`web/.assets/out`) served on another origin, as the client takes it by `?opt=<origin>/`
/// (the dev server's own `/assets/` are the sources). Its origin; it serves until the process ends.
pub fn asset_server() -> String {
    let dir = root().join("web/.assets/out");
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
    let port = listener.local_addr().expect("bound").port();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let dir = dir.clone();
            std::thread::spawn(move || {
                let mut line = String::new();
                let mut reader = BufReader::new(&stream);
                if reader.read_line(&mut line).is_err() {
                    return;
                }
                // (The rest of the request's head, unread, would reset the connection.)
                let mut h = String::new();
                while reader.read_line(&mut h).is_ok_and(|n| n > 2) {
                    h.clear();
                }
                let path = line
                    .split(' ')
                    .nth(1)
                    .unwrap_or("/")
                    .split('?')
                    .next()
                    .unwrap_or("/");
                let path = percent_decode(path);
                let body = (!path.contains(".."))
                    .then(|| std::fs::read(dir.join(path.trim_start_matches('/'))).ok())
                    .flatten();
                let (status, body) = match body {
                    Some(b) => ("200 OK", b),
                    None => ("404 Not Found", b"no".to_vec()),
                };
                let head = format!(
                    "HTTP/1.1 {status}\r\naccess-control-allow-origin: *\r\ncross-origin-resource-policy: cross-origin\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream
                    .write_all(head.as_bytes())
                    .and_then(|()| stream.write_all(&body));
            });
        }
    });
    format!("http://localhost:{port}/")
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match (
            b[i],
            b.get(i + 1..i + 3)
                .and_then(|h| u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok()),
        ) {
            (b'%', Some(v)) => {
                out.push(v);
                i += 3;
            }
            (c, _) => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// `?opt=` as a query part, URL-encoded.
pub fn opt_query(origin: &str) -> String {
    format!("opt={}", origin.replace(':', "%3A").replace('/', "%2F"))
}

/// A CDP call by name (`Performance.getMetrics`), its answer as JSON.
#[derive(Serialize, Debug, Clone)]
pub struct Raw {
    #[serde(skip)]
    method: &'static str,
    #[serde(flatten)]
    params: serde_json::Map<String, Value>,
}

impl Method for Raw {
    fn identifier(&self) -> MethodId {
        self.method.into()
    }
}

impl Command for Raw {
    type Response = Value;
}

pub fn raw(method: &'static str, params: Value) -> Raw {
    Raw {
        method,
        params: params.as_object().cloned().unwrap_or_default(),
    }
}

pub async fn cdp(page: &Page, method: &'static str, params: Value) -> Res<Value> {
    page.execute(raw(method, params))
        .await
        .map(|r| r.result)
        .map_err(|e| format!("{method}: {e}"))
}

/// Chromium for the benches, its CDP connection's handler running. `kept`: a profile kept between runs (its HTTP
/// cache and compiled shaders carry over); none: a fresh one, removed at the end.
pub struct Chrome {
    pub browser: Browser,
    fresh: Option<PathBuf>,
}

pub struct Launch {
    pub headless: bool,
    /// No vsync, no frame cap: frames as fast as they can be made.
    pub throughput: bool,
    pub profile: Option<PathBuf>,
    pub size: (u32, u32),
}

/// The Chromium to run: `CHROME`, else Playwright's newest Chrome for Testing, else one installed. Not
/// `chrome-headless-shell`, which draws in software.
fn executable() -> Option<PathBuf> {
    if let Ok(c) = std::env::var("CHROME") {
        return Some(c.into());
    }
    let cache = PathBuf::from(std::env::var("HOME").ok()?).join("Library/Caches/ms-playwright");
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(cache)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with("chromium-"))
        })
        .collect();
    dirs.sort();
    let exe = dirs.last()?.join(
        "chrome-mac-arm64/Google Chrome for Testing.app/Contents/MacOS/Google Chrome for Testing",
    );
    exe.exists().then_some(exe)
}

pub async fn launch(l: Launch) -> Res<Chrome> {
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let fresh = l.profile.is_none().then(|| {
        std::env::temp_dir().join(format!(
            "webbench-{}-{}",
            std::process::id(),
            N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ))
    });
    let mut b = BrowserConfig::builder()
        .user_data_dir(l.profile.as_ref().or(fresh.as_ref()).expect("one of them"))
        .viewport(Viewport {
            width: l.size.0,
            height: l.size.1,
            device_scale_factor: Some(1.0),
            ..Viewport::default()
        })
        .window_size(l.size.0, l.size.1)
        .request_timeout(Duration::from_secs(120))
        .launch_timeout(Duration::from_secs(60))
        // WebGPU's full-precision timestamps without `--enable-unsafe-webgpu` (players don't have it); drawing on in
        // windows nobody looks at; none of the field trials Chrome for Testing turns on by itself, one of which (in some
        // fresh profiles) halves the page's frame rate every second or two while the page draws nothing of its own (the
        // game draws in its worker): 120, 60, 30 frames a second in a window, 60, 30, 15 headless. Playwright passes the
        // same switch. (chromiumoxide puts the `--` before each switch itself: given here, it doubled them and Chromium
        // ignored every one.)
        .args([
            "disable-field-trial-config",
            "enable-webgpu-developer-features",
            "disable-backgrounding-occluded-windows",
            "disable-renderer-backgrounding",
            "disable-background-timer-throttling",
        ]);
    if cfg!(target_os = "macos") {
        b = b.arg("use-angle=metal");
    }
    if l.throughput {
        b = b.args(["disable-gpu-vsync", "disable-frame-rate-limit"]);
    }
    b = if l.headless {
        b.new_headless_mode()
    } else {
        b.with_head()
    };
    if let Some(exe) = executable() {
        b = b.chrome_executable(exe);
    }
    let (browser, mut handler) = Browser::launch(b.build()?)
        .await
        .map_err(|e| format!("Chromium: {e}"))?;
    tokio::spawn(async move { while handler.next().await.is_some() {} });
    let mut chrome = Chrome { browser, fresh };
    if let Some(pid) = chrome.pid() {
        keep(pid, chrome.fresh.clone());
    }
    Ok(chrome)
}

impl Chrome {
    /// A page; in `context` (a fresh browser context) when given, else in a window of its own.
    pub async fn page(&self, context: Option<BrowserContextId>) -> Res<Page> {
        let mut p = CreateTargetParams::new("about:blank");
        p.browser_context_id = context;
        p.new_window = Some(true);
        self.browser
            .new_page(p)
            .await
            .map_err(|e| format!("new page: {e}"))
    }
    /// A browser context with nothing kept (a first visit); dispose of it with `close_context`.
    pub async fn context(&self) -> Res<BrowserContextId> {
        self.browser
            .create_browser_context(CreateBrowserContextParams::default())
            .await
            .map_err(|e| e.to_string())
    }
    pub async fn close_context(&self, id: BrowserContextId) {
        let _ = self.browser.dispose_browser_context(id).await;
    }
    /// The browser's own process id (its tree is the bench's to measure).
    pub fn pid(&mut self) -> Option<u32> {
        self.browser.get_mut_child().and_then(|c| c.inner.id())
    }
    pub async fn close(mut self) {
        let pid = self.pid();
        // (A browser that doesn't answer is killed: closing never hangs a bench.)
        if tokio::time::timeout(Duration::from_secs(10), self.browser.close())
            .await
            .is_err()
        {
            let _ = self.browser.kill().await;
        }
        let _ = tokio::time::timeout(Duration::from_secs(10), self.browser.wait()).await;
        if let Some(pid) = pid {
            forget(pid);
        }
        if let Some(dir) = &self.fresh {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

/// Evaluates `js` in the page, a promise awaited, its value as JSON (null for undefined).
pub async fn eval(page: &Page, js: &str) -> Res<Value> {
    let p = EvaluateParams::builder()
        .expression(js)
        .await_promise(true)
        .return_by_value(true)
        .build()
        .map_err(|e| e.to_string())?;
    let r = page
        .evaluate_expression(p)
        .await
        .map_err(|e| format!("{e} in {}", short(js)))?;
    Ok(r.value().cloned().unwrap_or(Value::Null))
}

fn short(js: &str) -> String {
    js.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(120)
        .collect()
}

pub fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|x| x != 0.0),
        Value::String(s) => !s.is_empty(),
        _ => true,
    }
}

/// Until `js` is truthy (an error counts as not yet), polled every `poll` ms; its value. An error after `ms`.
pub async fn wait(page: &Page, js: &str, ms: u64, poll: u64) -> Res<Value> {
    let end = Instant::now() + Duration::from_millis(ms);
    loop {
        // (A page that never answers is a timeout too, not a hang.)
        let left = end.saturating_duration_since(Instant::now());
        if let Ok(Ok(v)) = tokio::time::timeout(left, eval(page, js)).await
            && truthy(&v)
        {
            return Ok(v);
        }
        if Instant::now() > end {
            return Err(format!(
                "timed out after {} s waiting for {}",
                ms / 1000,
                short(js)
            ));
        }
        sleep(poll).await;
    }
}

/// A JS expression for the first element matching `css` whose name (`aria-label`, else its text) matches the
/// regular expression `name` (any with none).
pub fn find(css: &str, name: Option<&str>) -> String {
    format!(
        "[...document.querySelectorAll({css:?})].find((e) => {} && (e.getAttribute('aria-label') || e.textContent || '').trim().match(new RegExp({:?})))",
        "!e.disabled",
        name.unwrap_or("")
    )
}

/// Clicks the middle of the element `finder` (a JS expression) finds, once it is there, has a size and is enabled,
/// with the real mouse (the interface's mirror takes pointer events there).
pub async fn click(page: &Page, finder: &str, ms: u64) -> Res<()> {
    let js = format!(
        "(() => {{ const e = {finder}; if (!e) return null; const r = e.getBoundingClientRect(); return r.width > 0 && r.height > 0 ? [r.x + r.width / 2, r.y + r.height / 2] : null; }})()"
    );
    let at = wait(page, &js, ms, 100).await?;
    let p = Point {
        x: at[0].as_f64().unwrap_or(0.0),
        y: at[1].as_f64().unwrap_or(0.0),
    };
    page.click(p).await.map_err(|e| e.to_string())?;
    Ok(())
}

/// A key pressed and let go (`Escape`, a digit), as the keyboard sends it.
pub async fn key(page: &Page, key: &str) -> Res<()> {
    let (code, vk, text) = match key {
        "Escape" => ("Escape".to_string(), 27, ""),
        d if d.len() == 1 && d.as_bytes()[0].is_ascii_digit() => {
            (format!("Digit{d}"), i64::from(d.as_bytes()[0]), d)
        }
        other => return Err(format!("no key {other}")),
    };
    for kind in ["keyDown", "keyUp"] {
        let mut p = json!({ "type": kind, "key": key, "code": code, "windowsVirtualKeyCode": vk });
        if kind == "keyDown" && !text.is_empty() {
            p["text"] = json!(text);
        }
        cdp(page, "Input.dispatchKeyEvent", p).await?;
    }
    Ok(())
}

pub async fn screenshot(page: &Page, path: &Path) -> Res<()> {
    page.save_screenshot(ScreenshotParams::builder().build(), path)
        .await
        .map(|_| ())
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// Two more frames drawn (what was placed a frame after the camera, then the picture).
pub async fn two_frames(page: &Page) -> Res<()> {
    eval(
        page,
        "new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)))",
    )
    .await
    .map(|_| ())
}

pub async fn init(page: &Page, js: &str) -> Res<()> {
    page.evaluate_on_new_document(js)
        .await
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// The game at 1 % volume: the benches' windows open while someone works at the computer. Before the game's own
/// scripts (the settings' key: crates/client/base/src/settings.rs `STORAGE_KEY`); the rest of the settings kept.
pub fn settings_script(more: &str) -> String {
    format!(
        "(() => {{ const key = 'open-sims-wasm.settings'; let s = {{}}; try {{ s = JSON.parse(localStorage.getItem(key) ?? '{{}}'); }} catch {{}} localStorage.setItem(key, JSON.stringify({{ ...s, masterVolume: 0.01, worldVolume: 0.01, {more} }})); }})()"
    )
}

/// The page's `Math.random` seeded (mulberry32), before any of its scripts: the same world every run.
pub fn seeded(n: i64) -> String {
    format!(
        "(() => {{ let a = ({n} ^ 0x9e3779b9) >>> 0; Math.random = () => {{ a = (a + 0x6d2b79f5) >>> 0; let t = Math.imul(a ^ (a >>> 15), 1 | a); t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t; return ((t ^ (t >>> 14)) >>> 0) / 4294967296; }}; }})()"
    )
}

/// What the page says that goes wrong: uncaught errors and console errors (and, with `all`, every console line),
/// gathered as they come.
pub async fn page_log(page: &Page, all: bool) -> Res<Arc<Mutex<Vec<String>>>> {
    let log = Arc::new(Mutex::new(Vec::new()));
    let mut thrown = page
        .event_listener::<EventExceptionThrown>()
        .await
        .map_err(|e| e.to_string())?;
    let mut console = page
        .event_listener::<EventConsoleApiCalled>()
        .await
        .map_err(|e| e.to_string())?;
    let (l1, l2) = (log.clone(), log.clone());
    tokio::spawn(async move {
        while let Some(e) = thrown.next().await {
            let d = &e.exception_details;
            let text = d
                .exception
                .as_ref()
                .and_then(|x| x.description.clone())
                .unwrap_or_else(|| d.text.clone());
            l1.lock()
                .expect("log")
                .push(format!("pageerror: {}", text.lines().next().unwrap_or("")));
        }
    });
    tokio::spawn(async move {
        while let Some(e) = console.next().await {
            let error = format!("{:?}", e.r#type) == "Error";
            if !all && !error {
                continue;
            }
            let text = e
                .args
                .iter()
                .map(|a| {
                    a.value.as_ref().map_or_else(
                        || a.description.clone().unwrap_or_default(),
                        |v| v.as_str().map_or_else(|| v.to_string(), String::from),
                    )
                })
                .collect::<Vec<_>>()
                .join(" ");
            l2.lock().expect("log").push(if error {
                format!("console error: {text}")
            } else {
                text
            });
        }
    });
    Ok(log)
}

/// Clears what the site stores (not the HTTP or shader caches): each page starts as a new player's would.
pub async fn clear_storage(page: &Page, base: &str) -> Res<()> {
    let origin = base.split('/').take(3).collect::<Vec<_>>().join("/");
    cdp(page, "Storage.clearDataForOrigin", json!({ "origin": origin, "storageTypes": "cookies,file_systems,indexeddb,local_storage,service_workers,cache_storage" })).await.map(|_| ())
}

pub async fn goto(page: &Page, url: &str) -> Res<()> {
    page.goto(url)
        .await
        .map(|_| ())
        .map_err(|e| format!("{url}: {e}"))
}

/// The village bench save as a save file the menu's Load game imports (`web/public/bench/village.json.gz`).
pub fn village_save(dir: &Path) -> PathBuf {
    let mut text = String::new();
    let gz = std::fs::File::open(root().join("web/public/bench/village.json.gz"))
        .expect("web/public/bench/village.json.gz");
    flate2::read::GzDecoder::new(gz)
        .read_to_string(&mut text)
        .expect("the village save");
    let file = dir.join("village-save.json");
    write(&file, json!({ "kind": "idyll-lives-save", "format": 1, "name": "Village", "household": "Novak", "members": [], "day": 1, "minute": 600, "data": text }).to_string());
    file
}

/// The main menu's Load game, the village save imported through its file picker, Continue there to press.
pub async fn import_save(page: &Page, save: &Path, ms: u64) -> Res<()> {
    click(page, &find("button", Some("Load game")), ms).await?;
    cdp(
        page,
        "Page.setInterceptFileChooserDialog",
        json!({ "enabled": true }),
    )
    .await?;
    let mut chooser = page
        .event_listener::<EventFileChooserOpened>()
        .await
        .map_err(|e| e.to_string())?;
    click(page, &find("button", Some("Import a save…")), 20_000).await?;
    let opened = tokio::time::timeout(Duration::from_secs(20), chooser.next())
        .await
        .ok()
        .flatten()
        .ok_or("no file chooser opened")?;
    let node = opened
        .backend_node_id
        .as_ref()
        .ok_or("the file chooser has no input")?;
    cdp(
        page,
        "DOM.setFileInputFiles",
        json!({ "files": [save.display().to_string()], "backendNodeId": node.inner() }),
    )
    .await?;
    cdp(
        page,
        "Page.setInterceptFileChooserDialog",
        json!({ "enabled": false }),
    )
    .await?;
    wait(page, "!!document.querySelector('button.continue')", ms, 100).await?;
    key(page, "Escape").await?;
    sleep(500).await;
    Ok(())
}

/// `cargo shots <args>` (crates/tools/src/shots.rs): the picture maths; its output.
pub fn shots(args: &[&str]) -> Res<String> {
    let out = std::process::Command::new("cargo")
        .current_dir(root())
        .arg("shots")
        .args(args)
        .stderr(std::process::Stdio::inherit())
        .output()
        .map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    print!("{text}");
    if out.status.success() {
        Ok(text)
    } else {
        Err(format!(
            "cargo shots {} failed",
            args.first().unwrap_or(&"")
        ))
    }
}

/// The world flags (`--world <place> --options town=city,…`) as the page's URL takes them (`options=town:city,…`).
pub fn world(args: &Args) -> (Option<String>, String) {
    let options = split(&args.flag("options", ""))
        .iter()
        .map(|e| e.replacen('=', ":", 1))
        .collect::<Vec<_>>()
        .join(",");
    (args.opt("world"), options)
}

/// A page's errors since `from` (by count), as one line, or none.
pub fn errors_since(log: &Arc<Mutex<Vec<String>>>, from: usize) -> Option<String> {
    let l = log.lock().expect("log");
    (l.len() > from).then(|| l[from..].join("; "))
}

/// Milliseconds since `t`.
pub fn ms_since(t: Instant) -> u64 {
    t.elapsed().as_millis() as u64
}

/// `fut`, or an error naming `what` once `secs` pass first: a stage that never ends fails the run instead of hanging it.
pub async fn within<T>(secs: u64, what: &str, fut: impl Future<Output = Res<T>>) -> Res<T> {
    tokio::time::timeout(Duration::from_secs(secs), fut)
        .await
        .unwrap_or_else(|_| Err(format!("{what}: no end in {secs} s")))
}

/// A worker of the page: its session on `Workers`' connection, its short name (its script's file, the build's hash
/// left out).
type Seen = Arc<Mutex<Vec<(String, String)>>>;
type Waiting = Arc<Mutex<std::collections::HashMap<u64, tokio::sync::oneshot::Sender<Res<Value>>>>>;

/// The page's workers (the sim's, the voices', the language model's, the asset decoders'), each attached on a
/// second DevTools connection: chromiumoxide sends to no session but a page's, and a worker's own heap is read on the
/// worker's session (flattened: each message names its session). Nested workers are attached too.
pub struct Workers {
    send: tokio::sync::mpsc::UnboundedSender<String>,
    waiting: Waiting,
    seen: Seen,
    next: std::sync::atomic::AtomicU64,
}

/// A worker's short name from its script's URL (`sim-worker.js`, not `sim-worker-1a2b3c4d.js`).
pub fn worker_name(url: &str) -> String {
    let file = url
        .split(['?', '#'])
        .next()
        .unwrap_or(url)
        .rsplit('/')
        .next()
        .unwrap_or(url);
    let hashed = regex::Regex::new(r"-[\w-]{8}\.js$").expect("regex");
    let name = hashed.replace(file, ".js").into_owned();
    if name.is_empty() {
        url.chars().take(60).collect()
    } else {
        name
    }
}

impl Workers {
    /// Attached to `page`'s workers in `chrome`; `on_start` is told each worker's name as it starts.
    pub async fn watch(
        chrome: &Chrome,
        page: &Page,
        on_start: impl Fn(&str) + Send + 'static,
    ) -> Res<Workers> {
        use async_tungstenite::tungstenite::Message;
        let (ws, _) =
            async_tungstenite::tokio::connect_async(chrome.browser.websocket_address().as_str())
                .await
                .map_err(|e| format!("the second DevTools connection: {e}"))?;
        let (mut sink, mut stream) = ws.split();
        let (send, mut out) = tokio::sync::mpsc::unbounded_channel::<String>();
        tokio::spawn(async move {
            while let Some(m) = out.recv().await {
                if sink.send(Message::text(m)).await.is_err() {
                    break;
                }
            }
        });
        let w = Workers {
            send,
            waiting: Arc::default(),
            seen: Arc::default(),
            next: 1.into(),
        };
        let (waiting, seen, again) = (w.waiting.clone(), w.seen.clone(), w.send.clone());
        tokio::spawn(async move {
            while let Some(Ok(m)) = stream.next().await {
                let Message::Text(text) = m else { continue };
                let Ok(msg) = serde_json::from_str::<Value>(text.as_str()) else {
                    continue;
                };
                if let Some(id) = msg["id"].as_u64() {
                    let answer = match &msg["error"] {
                        Value::Null => Ok(msg["result"].clone()),
                        e => Err(e["message"].as_str().unwrap_or("error").to_string()),
                    };
                    if let Some(tx) = waiting.lock().expect("waiting").remove(&id) {
                        let _ = tx.send(answer);
                    }
                    continue;
                }
                let p = &msg["params"];
                match msg["method"].as_str() {
                    Some("Target.attachedToTarget") => {
                        let info = &p["targetInfo"];
                        if !info["type"].as_str().unwrap_or("").contains("worker") {
                            continue;
                        }
                        let session = p["sessionId"].as_str().unwrap_or("").to_string();
                        let name = worker_name(info["url"].as_str().unwrap_or(""));
                        on_start(&name);
                        seen.lock().expect("seen").push((session.clone(), name));
                        // (Its own workers too; the answer isn't waited for.)
                        let _ = again.send(json!({ "id": 0, "sessionId": session, "method": "Target.setAutoAttach",
                            "params": { "autoAttach": true, "waitForDebuggerOnStart": false, "flatten": true } }).to_string());
                    }
                    Some("Target.detachedFromTarget") => {
                        let gone = p["sessionId"].as_str().unwrap_or("");
                        seen.lock().expect("seen").retain(|s| s.0 != gone);
                    }
                    _ => {}
                }
            }
        });
        let target = page.target_id().as_ref().to_string();
        let attached = w
            .call(
                None,
                "Target.attachToTarget",
                json!({ "targetId": target, "flatten": true }),
                10,
            )
            .await?;
        let session = attached["sessionId"]
            .as_str()
            .ok_or("no session for the page")?
            .to_string();
        let auto = json!({ "autoAttach": true, "waitForDebuggerOnStart": false, "flatten": true });
        w.call(Some(&session), "Target.setAutoAttach", auto, 10)
            .await?;
        Ok(w)
    }

    async fn call(
        &self,
        session: Option<&str>,
        method: &str,
        params: Value,
        secs: u64,
    ) -> Res<Value> {
        let id = self.next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.waiting.lock().expect("waiting").insert(id, tx);
        let mut msg = json!({ "id": id, "method": method, "params": params });
        if let Some(s) = session {
            msg["sessionId"] = json!(s);
        }
        self.send
            .send(msg.to_string())
            .map_err(|_| "the second DevTools connection closed")?;
        let answer = tokio::time::timeout(Duration::from_secs(secs), rx).await;
        self.waiting.lock().expect("waiting").remove(&id);
        match answer {
            Ok(Ok(a)) => a.map_err(|e| format!("{method}: {e}")),
            _ => Err(format!("{method}: no answer in {secs} s")),
        }
    }

    /// Every worker's garbage collected (a full GC on each worker's isolate), 5 s at most each.
    pub async fn collect(&self) {
        let sessions: Vec<String> = self
            .seen
            .lock()
            .expect("seen")
            .iter()
            .map(|s| s.0.clone())
            .collect();
        futures::future::join_all(
            sessions
                .iter()
                .map(|s| self.call(Some(s), "HeapProfiler.collectGarbage", json!({}), 5)),
        )
        .await;
    }

    /// Each worker's V8 heap, MB: `{ worker, usedMB, totalMB, backingMB }` (its ArrayBuffers, so a wasm worker's
    /// linear memory, are the backing store); a worker that doesn't answer in 2 s is left out.
    pub async fn heaps(&self) -> Vec<Value> {
        let seen: Vec<(String, String)> = self.seen.lock().expect("seen").clone();
        let mb = |v: &Value| v.as_f64().map(|b| round(b / 1048576.0, 1));
        let mut out = Vec::new();
        for (session, name) in seen {
            if let Ok(u) = self
                .call(Some(&session), "Runtime.getHeapUsage", json!({}), 2)
                .await
            {
                out.push(json!({ "worker": name, "usedMB": mb(&u["usedSize"]), "totalMB": mb(&u["totalSize"]),
                    "backingMB": mb(&u["backingStorageSize"]).unwrap_or(0.0) }));
            }
        }
        out
    }
}

/// The workers' heaps summed (MB), or null with none.
pub fn workers_sum(heaps: &[Value], key: &str) -> Value {
    if heaps.is_empty() {
        return Value::Null;
    }
    json!(round(heaps.iter().filter_map(|w| w[key].as_f64()).sum(), 1))
}

#[cfg(test)]
mod tests {
    use super::worker_name;

    #[test]
    fn worker_names_leave_the_hash_out() {
        assert_eq!(
            worker_name("http://127.0.0.1:5222/.rs/sim-worker-1a2b3c4d.js?v=3"),
            "sim-worker.js"
        );
        assert_eq!(worker_name("http://127.0.0.1:5222/assets.js"), "assets.js");
        assert_eq!(worker_name("blob:http://x/"), "blob:http://x/");
    }
}
