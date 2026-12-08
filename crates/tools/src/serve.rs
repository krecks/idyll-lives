//! `cargo serve [--port <n>] [--dir <site>]`: the dev server without Vite (T-02). Every answer carries the
//! cross-origin isolation headers (COOP `same-origin`, COEP `require-corp`), so the page is isolated without the
//! service worker. Listens on localhost (127.0.0.1 and ::1), from port 5173 or the first free one after it.
//!
//! Files:
//! - without `--dir`, as the Vite dev server does: the Rust client from `web/.rs/` (`cargo client-loader --dev`):
//!   `/` its page (`/rs/` is sent there), `/rs/<page>.html` the model bench pages, `/assets/<name>.{js,wasm}` its
//!   hashed files; `/assets/optimized.json` and `/assets/opt/…` from `cargo assets`' output (`web/.assets/out/`), the index
//!   with its GPU-ready maps only (the client has no decoder for the source images; models stay the sources, so a
//!   rebuilt model shows at once); everything else from `web/public/` (sources, no `bundle.json`);
//! - with `--dir`, a built site (`cargo site`), as Pages serves it.
//!
//! `no-cache` with an `ETag` (length and modification time), so a reload revalidates and an unchanged file is a 304.
//!
//! The debug endpoints (what `debugReports` and `modelWatch` in web/vite.config.ts do; any page on the machine can
//! reach them, so a name that could leave its folder is refused):
//! - POST `/__debug/devlog` `{ id, lines }`: the lines appended to `dev-logs/<id>.jsonl`, `latest.txt` names it;
//! - POST `/__debug/report` `{ report, save, screenshot, newGame? }`: a new `debug-reports/<time>-<note>/` with
//!   `report.json`, `save.txt`, `screenshot.jpg`, `newgame.json`; answers `{ path }`;
//! - GET `/__debug/reports/<name>/<file>`: one of those files back;
//! - GET `/__debug/states/<name>`: `debug-states/<name>.json` (`DUMP_STATES=1 cargo test`);
//! - POST `/__debug/bench`: a benchmark's result into `bench-results/<time>-<scene>-<label>.json`; answers `{ path }`;
//! - GET `/__debug/gate?key=model.<id>`: `cargo check-glb <key>`'s `{ code, text }`;
//! - GET `/__debug/events`: an event stream; `inspect:changed` with `{ files }` (paths as the page fetches them,
//!   `/assets/…`) once a model file or a manifest under the served `assets/` has changed and the writing has stopped
//!   for 300 ms (OD-18: `cargo art` rebuilds a model, an open inspector page reloads it).

use regex::Regex;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

/// Where the server reads and writes.
#[derive(Clone, Debug)]
pub struct Config {
    /// The checkout: `web/.rs`, `web/public`, the debug folders, where `cargo check-glb` runs.
    pub repo: PathBuf,
    /// A built site to serve instead of `web/.rs` + `web/public`.
    pub site: Option<PathBuf>,
}

/// A request body's limit (a report's screenshot is a few MB).
const BODY_MAX: usize = 256 << 20;
/// How long a kept-alive connection waits for its next request.
const IDLE: Duration = Duration::from_secs(60);
/// The model watch's poll, and how long the writing must have stopped.
const SETTLE: Duration = Duration::from_millis(300);

pub fn main_with(args: &[String]) -> i32 {
    let mut port: u16 = 5173;
    let mut site = None;
    let mut i = 0;
    while i < args.len() {
        match (args[i].as_str(), args.get(i + 1)) {
            ("--port", Some(p)) if p.parse::<u16>().is_ok() => port = p.parse().expect("checked"),
            ("--dir", Some(d)) => site = Some(PathBuf::from(d)),
            _ => {
                eprintln!("usage: cargo serve [--port <n>] [--dir <built site>]");
                return 2;
            }
        }
        i += 2;
    }
    let config = Arc::new(Config {
        repo: crate::repo_root(),
        site,
    });
    let Some((listener, port)) = (port..port.saturating_add(20))
        .find_map(|p| TcpListener::bind(("127.0.0.1", p)).ok().map(|l| (l, p)))
    else {
        eprintln!("serve: no free port from {port}");
        return 1;
    };
    // (Also on ::1, which `localhost` may resolve to first; none there is no matter.)
    if let Ok(v6) = TcpListener::bind(("::1", port)) {
        let config = config.clone();
        std::thread::spawn(move || accept(v6, config));
    }
    let what = config.site.as_ref().map_or(
        "web/.rs + web/public + web/.assets/out's maps".to_string(),
        |d| d.display().to_string(),
    );
    println!("serve: http://localhost:{port}/ ({what})");
    if config.site.is_none() && !config.repo.join("web/.assets/out/optimized.json").is_file() {
        println!(
            "serve: no web/.assets/out/optimized.json: the Rust client draws its maps white until `cargo assets`"
        );
    }
    accept(listener, config);
    0
}

/// Serves `listener`'s connections, one thread each.
pub fn accept(listener: TcpListener, config: Arc<Config>) {
    for stream in listener.incoming().flatten() {
        let config = config.clone();
        std::thread::spawn(move || {
            let _ = connection(stream, &config);
        });
    }
}

struct Request {
    method: String,
    /// Percent-decoded, without the query.
    path: String,
    query: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Request {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    }
}

/// One connection's requests, kept alive until the client closes it, says `close`, or is idle for `IDLE`.
fn connection(stream: TcpStream, config: &Config) -> std::io::Result<()> {
    stream.set_read_timeout(Some(IDLE))?;
    stream.set_nodelay(true)?;
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut out = stream;
    loop {
        let (request, keep) = match read_request(&mut reader, &mut out)? {
            Some(r) => r,
            None => return Ok(()),
        };
        let request = match request {
            Ok(r) => r,
            Err((status, text)) => {
                reply(
                    &mut out,
                    status,
                    "text/plain",
                    &[],
                    text.as_bytes(),
                    false,
                    false,
                )?;
                return Ok(());
            }
        };
        if request.path == "/__debug/events" {
            return events(&mut out, &assets_dir(config));
        }
        route(&mut out, config, &request, keep)?;
        if !keep {
            return Ok(());
        }
    }
}

type Parsed = (Result<Request, (u16, String)>, bool);

/// The next request (None: the connection ended), and whether to keep the connection after it.
fn read_request(
    reader: &mut BufReader<TcpStream>,
    out: &mut TcpStream,
) -> std::io::Result<Option<Parsed>> {
    let mut line = String::new();
    if reader.read_line(&mut line)? == 0 {
        return Ok(None);
    }
    let mut parts = line.split_whitespace();
    let (Some(method), Some(target), Some(version)) = (parts.next(), parts.next(), parts.next())
    else {
        return Ok(Some((Err((400, "bad request line".into())), false)));
    };
    let (method, target, version) = (method.to_string(), target.to_string(), version.to_string());
    let mut headers = Vec::new();
    let mut size = line.len();
    loop {
        let mut h = String::new();
        let n = reader.read_line(&mut h)?;
        size += n;
        if n == 0 || size > 64 << 10 {
            return Ok(Some((Err((431, "headers too large".into())), false)));
        }
        let h = h.trim_end();
        if h.is_empty() {
            break;
        }
        if let Some((name, value)) = h.split_once(':') {
            headers.push((name.trim().to_ascii_lowercase(), value.trim().to_string()));
        }
    }
    let get = |name: &str| {
        headers
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    };
    let keep = version == "HTTP/1.1"
        && !get("connection").is_some_and(|c| c.eq_ignore_ascii_case("close"));
    if get("transfer-encoding").is_some() {
        return Ok(Some((
            Err((411, "a body needs a Content-Length".into())),
            false,
        )));
    }
    let length: usize = get("content-length")
        .and_then(|l| l.parse().ok())
        .unwrap_or(0);
    if length > BODY_MAX {
        return Ok(Some((Err((413, "body too large".into())), false)));
    }
    if length > 0 && get("expect").is_some_and(|e| e.eq_ignore_ascii_case("100-continue")) {
        out.write_all(b"HTTP/1.1 100 Continue\r\n\r\n")?;
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body)?;
    let (path, query) = target.split_once('?').unwrap_or((&target, ""));
    let Some(path) = percent_decode(path) else {
        return Ok(Some((Err((400, "bad path".into())), false)));
    };
    let request = Request {
        method,
        path,
        query: query.to_string(),
        headers,
        body,
    };
    Ok(Some((Ok(request), keep)))
}

/// Writes one answer, the isolation headers on it.
fn reply(
    out: &mut impl Write,
    status: u16,
    content_type: &str,
    extra: &[(&str, &str)],
    body: &[u8],
    head: bool,
    keep: bool,
) -> std::io::Result<()> {
    out.write_all(head_of(status, content_type, extra, body.len() as u64, keep).as_bytes())?;
    if !head {
        out.write_all(body)?;
    }
    out.flush()
}

fn head_of(
    status: u16,
    content_type: &str,
    extra: &[(&str, &str)],
    length: u64,
    keep: bool,
) -> String {
    let reason = match status {
        200 => "OK",
        204 => "No Content",
        302 => "Found",
        304 => "Not Modified",
        400 => "Bad Request",
        404 => "Not Found",
        405 => "Method Not Allowed",
        411 => "Length Required",
        413 => "Payload Too Large",
        431 => "Request Header Fields Too Large",
        503 => "Service Unavailable",
        _ => "Error",
    };
    let mut head = format!(
        "HTTP/1.1 {status} {reason}\r\nCross-Origin-Opener-Policy: same-origin\r\nCross-Origin-Embedder-Policy: require-corp\r\nCache-Control: no-cache\r\nConnection: {}\r\n",
        if keep { "keep-alive" } else { "close" }
    );
    if status != 204 && status != 304 {
        head.push_str(&format!(
            "Content-Type: {content_type}\r\nContent-Length: {length}\r\n"
        ));
    }
    for (name, value) in extra {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    head.push_str("\r\n");
    head
}

fn route(out: &mut TcpStream, config: &Config, req: &Request, keep: bool) -> std::io::Result<()> {
    let head = req.method == "HEAD";
    let path = req.path.as_str();
    if let Some(rest) = path.strip_prefix("/__debug/") {
        let (status, content_type, body) = debug(config, req, rest);
        return reply(out, status, content_type, &[], &body, head, keep);
    }
    if req.method != "GET" && !head {
        return reply(out, 405, "text/plain", &[], b"", false, keep);
    }
    match resolve(config, path) {
        Found::Redirect(to) => reply(
            out,
            302,
            "text/plain",
            &[("Location", &to)],
            b"",
            head,
            keep,
        ),
        Found::NotBuilt => reply(
            out,
            503,
            "text/plain",
            &[],
            b"The Rust client is not built: cargo client-loader --dev.",
            head,
            keep,
        ),
        Found::None => reply(out, 404, "text/plain", &[], b"not found", head, keep),
        Found::Made(body, kind) => reply(out, 200, kind, &[], &body, head, keep),
        Found::File(file) => {
            let Ok(meta) = std::fs::metadata(&file) else {
                return reply(out, 404, "text/plain", &[], b"not found", head, keep);
            };
            let modified = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_nanos());
            let etag = format!("W/\"{:x}-{modified:x}\"", meta.len());
            if req.header("if-none-match") == Some(etag.as_str()) {
                return reply(out, 304, "", &[("ETag", &etag)], b"", true, keep);
            }
            let Ok(mut f) = std::fs::File::open(&file) else {
                return reply(out, 404, "text/plain", &[], b"not found", head, keep);
            };
            let kind = content_type(&file);
            out.write_all(head_of(200, kind, &[("ETag", &etag)], meta.len(), keep).as_bytes())?;
            if !head {
                std::io::copy(&mut f, out)?;
            }
            out.flush()
        }
    }
}

enum Found {
    File(PathBuf),
    Redirect(String),
    /// A body made here (the dev server's maps index).
    Made(Vec<u8>, &'static str),
    NotBuilt,
    None,
}

/// The file a GET for `path` answers with.
fn resolve(config: &Config, path: &str) -> Found {
    // (A segment that would leave the folder, or a separator of another kind, is never a file of the site.)
    let segments: Vec<&str> = path.split('/').skip(1).collect();
    if segments
        .iter()
        .any(|s| *s == ".." || *s == "." || s.contains(['\\', '\0']))
    {
        return Found::None;
    }
    let rel = segments.join("/");
    let in_dir = |dir: &Path| {
        let file = dir.join(&rel);
        if file.is_dir() {
            if !path.ends_with('/') {
                return Found::Redirect(format!("{path}/"));
            }
            let index = file.join("index.html");
            return if index.is_file() {
                Found::File(index)
            } else {
                Found::None
            };
        }
        if file.is_file() {
            Found::File(file)
        } else {
            Found::None
        }
    };
    if let Some(site) = &config.site {
        return in_dir(site);
    }
    let rs = config.repo.join("web/.rs");
    match path {
        "/" => {
            let page = rs.join("index.html");
            return if page.is_file() {
                Found::File(page)
            } else {
                Found::NotBuilt
            };
        }
        // (The client had the `/rs/` of the TS client it was built beside; that path is a redirect now.)
        "/rs" | "/rs/" | "/rs/index.html" => return Found::Redirect("/".into()),
        _ => {}
    }
    let built = segments.len() == 2
        && ((segments[0] == "rs" && segments[1].ends_with(".html"))
            || (segments[0] == "assets"
                && (segments[1].ends_with(".js") || segments[1].ends_with(".wasm"))));
    if built && rs.join(&rel).is_file() {
        return Found::File(rs.join(&rel));
    }
    let out = config.repo.join("web/.assets/out");
    match segments.as_slice() {
        ["assets", "optimized.json"] => return maps_index(&out),
        ["assets", "opt", ..] => {
            let file = out.join(&rel["assets/".len()..]);
            return if file.is_file() {
                Found::File(file)
            } else {
                Found::None
            };
        }
        _ => {}
    }
    in_dir(&config.repo.join("web/public"))
}

/// `cargo assets`' index in `out` with only its GPU-ready maps (`gpu`); none where it has not run.
fn maps_index(out: &Path) -> Found {
    let Some(mut index) = std::fs::read(out.join("optimized.json"))
        .ok()
        .and_then(|t| serde_json::from_slice::<Value>(&t).ok())
    else {
        return Found::None;
    };
    if let Some(index) = index.as_object_mut() {
        index.retain(|k, _| k == "gpu" || k == "version");
    }
    Found::Made(index.to_string().into_bytes(), "application/json")
}

/// The served `assets/` folder: the model watch's.
fn assets_dir(config: &Config) -> PathBuf {
    config
        .site
        .clone()
        .unwrap_or_else(|| config.repo.join("web/public"))
        .join("assets")
}

fn content_type(file: &Path) -> &'static str {
    match file.extension().and_then(|e| e.to_str()).unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript",
        "wasm" => "application/wasm",
        "json" => "application/json",
        "css" => "text/css",
        "txt" | "md" => "text/plain; charset=utf-8",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "ktx2" => "image/ktx2",
        "glb" => "model/gltf-binary",
        "ttf" => "font/ttf",
        "woff2" => "font/woff2",
        "wav" => "audio/wav",
        "ogg" => "audio/ogg",
        "mp3" => "audio/mpeg",
        _ => "application/octet-stream",
    }
}

type Answer = (u16, &'static str, Vec<u8>);

fn text(status: u16, body: impl Into<String>) -> Answer {
    (status, "text/plain", body.into().into_bytes())
}

fn json(body: String) -> Answer {
    (200, "application/json", body.into_bytes())
}

/// `/__debug/<rest>`.
fn debug(config: &Config, req: &Request, rest: &str) -> Answer {
    let repo = &config.repo;
    let post = req.method == "POST";
    let result = match rest {
        "devlog" | "report" | "bench" if !post => return text(405, ""),
        "devlog" => devlog(&repo.join("dev-logs"), &req.body),
        "report" => report(&repo.join("debug-reports"), &req.body),
        "bench" => bench(&repo.join("bench-results"), &req.body),
        "gate" => return gate(repo, &req.query),
        _ => {
            if let Some(name) = rest.strip_prefix("states/") {
                return state(&repo.join("debug-states"), name);
            }
            if let Some(rest) = rest.strip_prefix("reports/") {
                return report_file(&repo.join("debug-reports"), rest);
            }
            return text(404, "");
        }
    };
    result.unwrap_or_else(|err| text(500, err))
}

fn devlog(dir: &Path, body: &[u8]) -> Result<Answer, String> {
    #[derive(serde::Deserialize)]
    struct Lines {
        id: String,
        lines: Vec<String>,
    }
    let Ok(Lines { id, lines }) = serde_json::from_slice(body) else {
        return Ok(text(400, ""));
    };
    if !word(&id) {
        return Ok(text(400, ""));
    }
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join(format!("{id}.jsonl")))
        .map_err(|e| e.to_string())?;
    let all: String = lines.iter().map(|l| format!("{l}\n")).collect();
    file.write_all(all.as_bytes()).map_err(|e| e.to_string())?;
    std::fs::write(dir.join("latest.txt"), format!("{id}\n")).map_err(|e| e.to_string())?;
    Ok((204, "text/plain", Vec::new()))
}

fn report(dir: &Path, body: &[u8]) -> Result<Answer, String> {
    let raw = std::str::from_utf8(body).map_err(|e| e.to_string())?;
    let min = crate::site::minify(raw)?;
    let v: Value = serde_json::from_str(&min).map_err(|e| e.to_string())?;
    let created = v["report"]["createdAt"]
        .as_str()
        .ok_or("report.createdAt is not a string")?;
    let note = v["report"]["note"]
        .as_str()
        .ok_or("report.note is not a string")?;
    let name = report_name(created, note);
    if !word(&name) {
        return Ok(text(400, ""));
    }
    let report = members(&min)
        .into_iter()
        .find(|(k, _)| k == "report")
        .map(|(_, raw)| raw)
        .ok_or("no report")?;
    let dir_name = dir.join(&name);
    std::fs::create_dir_all(&dir_name).map_err(|e| e.to_string())?;
    let write = |file: &str, bytes: &[u8]| {
        std::fs::write(dir_name.join(file), bytes).map_err(|e| e.to_string())
    };
    write("report.json", pretty(report).as_bytes())?;
    // (No save when the game had stopped, or none ran: the report alone.)
    match &v["save"] {
        Value::Null => {}
        Value::String(save) => write("save.txt", save.as_bytes())?,
        _ => return Err("save is neither a string nor null".into()),
    }
    if let Some(shot) = v["screenshot"].as_str().filter(|s| !s.is_empty()) {
        let data = shot.find(',').map_or(shot, |i| &shot[i + 1..]);
        write("screenshot.jpg", &base64(data))?;
    }
    if let Some(new_game) = v["newGame"].as_str() {
        write("newgame.json", new_game.as_bytes())?;
    }
    println!("[debug] report saved to debug-reports/{name}");
    Ok(json(format!(
        "{{\"path\":{}}}",
        json_str(&format!("debug-reports/{name}"))
    )))
}

fn bench(dir: &Path, body: &[u8]) -> Result<Answer, String> {
    let raw = std::str::from_utf8(body).map_err(|e| e.to_string())?;
    let min = crate::site::minify(raw)?;
    let v: Value = serde_json::from_str(&min).map_err(|e| e.to_string())?;
    let started = v["startedAt"].as_str().ok_or("startedAt is not a string")?;
    let label = match v.get("label") {
        None | Some(Value::Null) => String::new(),
        Some(l) => js_string(Some(l)),
    };
    let stem = bench_stem(started, &js_string(v.get("scene")), &label);
    if !word(&stem) {
        return Ok(text(400, ""));
    }
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    std::fs::write(dir.join(format!("{stem}.json")), pretty(&min)).map_err(|e| e.to_string())?;
    Ok(json(format!(
        "{{\"path\":{}}}",
        json_str(&format!("bench-results/{stem}.json"))
    )))
}

fn state(dir: &Path, name: &str) -> Answer {
    if name.is_empty()
        || name.contains("..")
        || !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_.-".contains(c))
    {
        return text(404, "");
    }
    match std::fs::read(dir.join(format!(
        "{}.json",
        name.strip_suffix(".json").unwrap_or(name)
    ))) {
        Ok(bytes) => (200, "application/json", bytes),
        Err(_) => text(404, ""),
    }
}

fn report_file(dir: &Path, rest: &str) -> Answer {
    let mut parts = rest.split('/');
    let (Some(name), Some(file)) = (parts.next(), parts.next()) else {
        return text(404, "");
    };
    let files = ["report.json", "save.txt", "screenshot.jpg", "newgame.json"];
    if name.is_empty() || name.contains("..") || !files.contains(&file) {
        return text(404, "");
    }
    match std::fs::read(dir.join(name).join(file)) {
        Ok(bytes) => (200, content_type(Path::new(file)), bytes),
        Err(_) => text(404, ""),
    }
}

fn gate(repo: &Path, query: &str) -> Answer {
    let key = query
        .split('&')
        .find_map(|p| p.strip_prefix("key="))
        .and_then(|k| percent_decode(&k.replace('+', " ")))
        .unwrap_or_default();
    let ok = Regex::new(r"^(model|item|tool)\.[\w.-]+$").expect("a pattern");
    if !key.is_ascii() || !ok.is_match(&key) {
        return text(400, "say ?key=model.<id>");
    }
    let (code, text) = match std::process::Command::new("cargo")
        .args(["check-glb", &key])
        .current_dir(repo)
        .output()
    {
        Ok(o) => (
            o.status
                .code()
                .map_or("null".to_string(), |c| c.to_string()),
            format!(
                "{}{}",
                String::from_utf8_lossy(&o.stdout),
                String::from_utf8_lossy(&o.stderr)
            ),
        ),
        Err(e) => ("null".into(), e.to_string()),
    };
    json(format!("{{\"code\":{code},\"text\":{}}}", json_str(&text)))
}

/// The model watch's event stream; returns when the page has gone.
fn events(out: &mut TcpStream, assets: &Path) -> std::io::Result<()> {
    out.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nCross-Origin-Opener-Policy: same-origin\r\nCross-Origin-Embedder-Policy: require-corp\r\nConnection: close\r\n\r\n:\n\n")?;
    out.flush()?;
    let mut seen = watched(assets);
    let mut changed = BTreeSet::new();
    let mut ping = Instant::now();
    loop {
        std::thread::sleep(SETTLE);
        let now = watched(assets);
        let fresh: Vec<&PathBuf> = now
            .iter()
            .filter(|(p, m)| seen.get(*p) != Some(m))
            .map(|(p, _)| p)
            .collect();
        if fresh.is_empty() && !changed.is_empty() {
            let files: Vec<String> = std::mem::take(&mut changed).into_iter().collect();
            let list: Vec<String> = files.iter().map(|f| json_str(f)).collect();
            out.write_all(
                format!(
                    "event: inspect:changed\ndata: {{\"files\":[{}]}}\n\n",
                    list.join(",")
                )
                .as_bytes(),
            )?;
            out.flush()?;
            ping = Instant::now();
        }
        for path in fresh {
            let rel = path.strip_prefix(assets).expect("below assets");
            let rel: Vec<_> = rel
                .components()
                .map(|c| c.as_os_str().to_string_lossy())
                .collect();
            changed.insert(format!("/assets/{}", rel.join("/")));
        }
        seen = now;
        // (A comment now and then: a write is how a page that has gone is noticed.)
        if ping.elapsed() > Duration::from_secs(10) {
            out.write_all(b":\n\n")?;
            out.flush()?;
            ping = Instant::now();
        }
    }
}

/// The model files and manifests below `dir`, with their length and modification time.
fn watched(dir: &Path) -> BTreeMap<PathBuf, (u64, Option<SystemTime>)> {
    let mut out = BTreeMap::new();
    let mut todo = vec![dir.to_path_buf()];
    while let Some(d) = todo.pop() {
        let Ok(read) = std::fs::read_dir(&d) else {
            continue;
        };
        for entry in read.flatten() {
            let path = entry.path();
            let Ok(meta) = entry.metadata() else { continue };
            if meta.is_dir() {
                todo.push(path);
            } else if path.extension().is_some_and(|e| e == "glb")
                || entry.file_name() == "manifest.json"
            {
                out.insert(path, (meta.len(), meta.modified().ok()));
            }
        }
    }
    out
}

/// `^[\w-]+$` (ASCII, as JavaScript's).
fn word(s: &str) -> bool {
    !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// `s.toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-|-$/g, '').slice(0, max)`.
fn slug(s: &str, max: usize) -> String {
    let mut out = String::new();
    for c in s.to_lowercase().chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            out.push(c);
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    let out = out.strip_prefix('-').unwrap_or(&out);
    let out = out.strip_suffix('-').unwrap_or(out);
    out.chars().take(max).collect()
}

/// `time.replace(/\.\d+Z$/, '').replace(/[:T]/g, '-')`.
fn time_stem(time: &str) -> String {
    let cut = time
        .strip_suffix('Z')
        .and_then(|t| t.rsplit_once('.'))
        .filter(|(_, ds)| !ds.is_empty() && ds.bytes().all(|b| b.is_ascii_digit()))
        .map_or(time, |(head, _)| head);
    cut.replace([':', 'T'], "-")
}

fn report_name(created: &str, note: &str) -> String {
    let slug = slug(note, 40);
    let stem = time_stem(created);
    if slug.is_empty() {
        stem
    } else {
        format!("{stem}-{slug}")
    }
}

fn bench_stem(started: &str, scene: &str, label: &str) -> String {
    format!(
        "{}-{}",
        time_stem(started),
        slug(&format!("{scene}-{label}"), 60)
    )
}

/// A value as a JavaScript template string spells it (`${v}`): a string as it is, a missing one `undefined`.
fn js_string(v: Option<&Value>) -> String {
    match v {
        None => "undefined".into(),
        Some(Value::String(s)) => s.clone(),
        Some(other) => other.to_string(),
    }
}

/// The members of a minified JSON object: each key with its value's text.
fn members(min: &str) -> Vec<(String, &str)> {
    let mut out = Vec::new();
    let body = min
        .strip_prefix('{')
        .and_then(|b| b.strip_suffix('}'))
        .unwrap_or("");
    let (mut depth, mut in_string, mut escaped) = (0usize, false, false);
    let (mut start, mut key) = (0, None);
    for (i, c) in body.char_indices().chain([(body.len(), ',')]) {
        if in_string {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                in_string = false;
            }
            continue;
        }
        match c {
            '"' => in_string = true,
            '{' | '[' => depth += 1,
            '}' | ']' => depth -= 1,
            ':' if depth == 0 && key.is_none() => {
                key = serde_json::from_str::<String>(&body[start..i]).ok();
                start = i + 1;
            }
            ',' if depth == 0 => {
                if let Some(k) = key.take() {
                    out.push((k, &body[start..i]));
                }
                start = i + 1;
            }
            _ => {}
        }
    }
    out
}

/// Minified JSON as `JSON.stringify(value, null, 2)` writes it.
fn pretty(min: &str) -> String {
    let mut out = String::with_capacity(min.len() * 2);
    let (mut depth, mut in_string, mut escaped) = (0usize, false, false);
    let newline = |out: &mut String, depth: usize| {
        out.push('\n');
        out.extend(std::iter::repeat_n(' ', depth * 2));
    };
    let mut chars = min.chars().peekable();
    while let Some(c) = chars.next() {
        if in_string {
            out.push(c);
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                in_string = false;
            }
            continue;
        }
        match c {
            '"' => {
                in_string = true;
                out.push(c);
            }
            '{' | '[' => {
                out.push(c);
                if matches!(chars.peek(), Some('}' | ']')) {
                    out.push(chars.next().expect("peeked"));
                } else {
                    depth += 1;
                    newline(&mut out, depth);
                }
            }
            '}' | ']' => {
                depth = depth.saturating_sub(1);
                newline(&mut out, depth);
                out.push(c);
            }
            ',' => {
                out.push(c);
                newline(&mut out, depth);
            }
            ':' => out.push_str(": "),
            _ => out.push(c),
        }
    }
    out
}

/// Base64 as Node's `Buffer.from(s, 'base64')` reads it: URL-safe letters too, anything else skipped, `=` ends it.
fn base64(s: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0);
    for b in s.bytes() {
        let v = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' => break,
            _ => continue,
        };
        acc = (acc << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    out
}

/// `decodeURIComponent` of a path: None when an escape is broken or the bytes are not UTF-8.
fn percent_decode(s: &str) -> Option<String> {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = s.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

fn json_str(s: &str) -> String {
    serde_json::to_string(s).expect("a string")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_the_vite_servers() {
        // Goldens: the names the TS client's Vite dev server gave reports.
        assert_eq!(
            report_name("2026-11-30T12:34:56.789Z", "Car stuck — at the bridge!"),
            "2026-11-30-12-34-56-car-stuck-at-the-bridge"
        );
        assert_eq!(
            report_name("2026-11-30T12:34:56.789Z", "   "),
            "2026-11-30-12-34-56"
        );
        assert_eq!(
            report_name(
                "2026-11-30T12:34:56Z",
                "a very long note that goes on and on past forty characters"
            ),
            "2026-11-30-12-34-56Z-a-very-long-note-that-goes-on-and-on-pas"
        );
        assert_eq!(
            bench_stem("2026-11-30T01:02:03.004Z", "Town", "Low WebGPU"),
            "2026-11-30-01-02-03-town-low-webgpu"
        );
        assert_eq!(
            bench_stem("2026-11-30T01:02:03.004Z", "lot", ""),
            "2026-11-30-01-02-03-lot"
        );
        assert!(!word("../x") && word("a_b-1"));
    }

    #[test]
    fn pretty_is_json_stringify_with_two_spaces() {
        // Golden: JSON.stringify(JSON.parse(x), null, 2).
        let min = crate::site::minify(
            r#"{"a":[1,{"b":"x,y:{z}\"","c":[]},{}],"d":{"e":null,"f":-1.5e-9}}"#,
        )
        .unwrap();
        assert_eq!(
            pretty(&min),
            "{\n  \"a\": [\n    1,\n    {\n      \"b\": \"x,y:{z}\\\"\",\n      \"c\": []\n    },\n    {}\n  ],\n  \"d\": {\n    \"e\": null,\n    \"f\": -1.5e-9\n  }\n}"
        );
        let m = members(&min);
        assert_eq!(
            m.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(),
            ["a", "d"]
        );
        assert_eq!(m[1].1, r#"{"e":null,"f":-1.5e-9}"#);
    }

    #[test]
    fn base64_reads_as_node_does() {
        // Golden: [...Buffer.from(s, 'base64')].
        assert_eq!(base64("aGVsbG8="), b"hello");
        assert_eq!(base64("aGVs\nbG8"), b"hello");
        assert_eq!(base64("_-8"), [255, 239]);
        assert_eq!(percent_decode("/a%20b%C3%A9").unwrap(), "/a bé");
        assert!(percent_decode("/a%2").is_none());
    }

    /// A checkout of its own: `web/.rs`, `web/public`, the debug folders.
    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ll-serve-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("web/.rs/rs")).unwrap();
        std::fs::create_dir_all(dir.join("web/.rs/assets")).unwrap();
        std::fs::create_dir_all(dir.join("web/public/assets/models")).unwrap();
        std::fs::create_dir_all(dir.join("debug-states")).unwrap();
        std::fs::write(dir.join("web/.rs/index.html"), "<p>rs</p>").unwrap();
        std::fs::write(dir.join("web/.rs/assets/client-0a1b2c3d.wasm"), b"\0asm").unwrap();
        std::fs::write(dir.join("web/public/assets/manifest.json"), "{}").unwrap();
        std::fs::write(dir.join("debug-states/village.json"), "{\"s\":1}").unwrap();
        dir
    }

    fn start(repo: &Path) -> u16 {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let config = Arc::new(Config {
            repo: repo.to_path_buf(),
            site: None,
        });
        std::thread::spawn(move || accept(listener, config));
        port
    }

    /// One request on a connection of its own (closed after it): the status, the head, the body.
    fn ask(port: u16, method: &str, path: &str, body: &str, extra: &str) -> (u16, String, Vec<u8>) {
        let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        write!(s, "{method} {path} HTTP/1.1\r\nHost: x\r\nConnection: close\r\n{extra}Content-Length: {}\r\n\r\n{body}", body.len()).unwrap();
        let mut all = Vec::new();
        s.read_to_end(&mut all).unwrap();
        let split = all.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
        let head = String::from_utf8(all[..split].to_vec()).unwrap();
        let status = head[9..12].parse().unwrap();
        (status, head, all[split + 4..].to_vec())
    }

    #[test]
    fn serves_the_gpu_maps_of_cargo_assets_beside_the_sources() {
        let repo = scratch("maps");
        let port = start(&repo);
        assert_eq!(ask(port, "GET", "/assets/optimized.json", "", "").0, 404);
        let out = repo.join("web/.assets/out");
        std::fs::create_dir_all(out.join("opt/textures/grass")).unwrap();
        std::fs::write(out.join("opt/textures/grass/albedo.bc7.ktx2"), b"KTX").unwrap();
        std::fs::write(
            out.join("optimized.json"),
            r#"{"files":{"models/a.glb":"opt/models/a.glb"},"gpu":{"textures/grass/albedo.jpg":["opt/textures/grass/albedo.bc7.ktx2",1024,1024]},"version":3}"#,
        )
        .unwrap();
        let (status, _, body) = ask(port, "GET", "/assets/optimized.json", "", "");
        let index: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(status, 200);
        assert!(index.get("files").is_none(), "models stay the sources");
        assert_eq!(
            index["gpu"]["textures/grass/albedo.jpg"][0],
            "opt/textures/grass/albedo.bc7.ktx2"
        );
        assert_eq!(
            ask(
                port,
                "GET",
                "/assets/opt/textures/grass/albedo.bc7.ktx2",
                "",
                ""
            )
            .2,
            b"KTX"
        );
        assert_eq!(
            ask(port, "GET", "/assets/opt/textures/no.ktx2", "", "").0,
            404
        );
    }

    #[test]
    fn serves_the_client_isolated_and_answers_the_debug_endpoints() {
        let repo = scratch("all");
        let port = start(&repo);

        let (status, head, body) = ask(port, "GET", "/", "", "");
        assert_eq!((status, body.as_slice()), (200, b"<p>rs</p>".as_slice()));
        assert!(head.contains("Cross-Origin-Opener-Policy: same-origin"));
        assert!(head.contains("Cross-Origin-Embedder-Policy: require-corp"));
        assert!(head.contains("Content-Type: text/html"));
        for old in ["/rs", "/rs/", "/rs/index.html"] {
            let (status, head, _) = ask(port, "GET", old, "", "");
            assert_eq!(status, 302, "{old}");
            assert!(head.contains("Location: /"), "{old}");
        }
        let (status, head, _) = ask(port, "GET", "/assets/client-0a1b2c3d.wasm", "", "");
        assert_eq!(status, 200);
        assert!(head.contains("application/wasm"));
        let etag = head
            .lines()
            .find_map(|l| l.strip_prefix("ETag: "))
            .unwrap()
            .to_string();
        let (status, _, _) = ask(
            port,
            "GET",
            "/assets/client-0a1b2c3d.wasm",
            "",
            &format!("If-None-Match: {etag}\r\n"),
        );
        assert_eq!(status, 304);
        assert_eq!(
            ask(port, "GET", "/assets/manifest.json?v=1", "", "").2,
            b"{}"
        );
        assert_eq!(
            ask(
                port,
                "GET",
                "/assets/../../debug-states/village.json",
                "",
                ""
            )
            .0,
            404
        );
        assert_eq!(ask(port, "GET", "/assets/%2e%2e/x", "", "").0, 404);

        assert_eq!(
            ask(port, "GET", "/__debug/states/village", "", "").2,
            b"{\"s\":1}"
        );
        assert_eq!(ask(port, "GET", "/__debug/states/..%2Fx", "", "").0, 404);
        assert_eq!(ask(port, "GET", "/__debug/devlog", "", "").0, 405);

        let (status, _, _) = ask(
            port,
            "POST",
            "/__debug/devlog",
            r#"{"id":"run-1","lines":["{\"a\":1}","b"]}"#,
            "",
        );
        assert_eq!(status, 204);
        ask(
            port,
            "POST",
            "/__debug/devlog",
            r#"{"id":"run-1","lines":["c"]}"#,
            "",
        );
        assert_eq!(
            std::fs::read_to_string(repo.join("dev-logs/run-1.jsonl")).unwrap(),
            "{\"a\":1}\nb\nc\n"
        );
        assert_eq!(
            std::fs::read_to_string(repo.join("dev-logs/latest.txt")).unwrap(),
            "run-1\n"
        );
        assert_eq!(
            ask(
                port,
                "POST",
                "/__debug/devlog",
                r#"{"id":"../x","lines":[]}"#,
                ""
            )
            .0,
            400
        );

        let report = r#"{"report":{"createdAt":"2026-11-30T10:00:00.000Z","note":"Sofa!","n":[1]},"save":"SAVE","screenshot":"data:image/jpeg;base64,aGVsbG8=","newGame":"{}"}"#;
        let (status, _, body) = ask(port, "POST", "/__debug/report", report, "");
        assert_eq!(status, 200);
        assert_eq!(
            body,
            br#"{"path":"debug-reports/2026-11-30-10-00-00-sofa"}"#
        );
        let dir = repo.join("debug-reports/2026-11-30-10-00-00-sofa");
        assert_eq!(
            std::fs::read_to_string(dir.join("report.json")).unwrap(),
            "{\n  \"createdAt\": \"2026-11-30T10:00:00.000Z\",\n  \"note\": \"Sofa!\",\n  \"n\": [\n    1\n  ]\n}"
        );
        assert_eq!(std::fs::read(dir.join("screenshot.jpg")).unwrap(), b"hello");
        assert_eq!(
            std::fs::read_to_string(dir.join("save.txt")).unwrap(),
            "SAVE"
        );
        let (status, _, body) = ask(
            port,
            "GET",
            "/__debug/reports/2026-11-30-10-00-00-sofa/save.txt",
            "",
            "",
        );
        assert_eq!((status, body.as_slice()), (200, b"SAVE".as_slice()));
        assert_eq!(
            ask(
                port,
                "GET",
                "/__debug/reports/2026-11-30-10-00-00-sofa/other.txt",
                "",
                ""
            )
            .0,
            404
        );

        let result =
            r#"{"startedAt":"2026-11-30T10:00:00.000Z","scene":"lot","label":"A b","p95":16.7}"#;
        let (status, _, body) = ask(port, "POST", "/__debug/bench", result, "");
        assert_eq!(status, 200);
        assert_eq!(
            body,
            br#"{"path":"bench-results/2026-11-30-10-00-00-lot-a-b.json"}"#
        );
        assert!(
            std::fs::read_to_string(repo.join("bench-results/2026-11-30-10-00-00-lot-a-b.json"))
                .unwrap()
                .contains("\"p95\": 16.7")
        );

        assert_eq!(ask(port, "GET", "/__debug/gate?key=../x", "", "").0, 400);

        // Two requests on one kept-alive connection.
        let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        s.write_all(b"GET /assets/manifest.json HTTP/1.1\r\nHost: x\r\n\r\nGET /assets/manifest.json HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n").unwrap();
        let mut all = String::new();
        s.read_to_string(&mut all).unwrap();
        assert_eq!(all.matches("HTTP/1.1 200 OK").count(), 2);
        std::fs::remove_dir_all(&repo).unwrap();
    }

    #[test]
    fn the_model_watch_tells_of_a_changed_model() {
        let repo = scratch("watch");
        let port = start(&repo);
        let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        s.write_all(b"GET /__debug/events HTTP/1.1\r\nHost: x\r\n\r\n")
            .unwrap();
        std::thread::sleep(Duration::from_millis(400));
        std::fs::write(repo.join("web/public/assets/models/chair.glb"), b"glTF").unwrap();
        std::fs::write(repo.join("web/public/assets/models/chair.png"), b"x").unwrap();
        s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut got = String::new();
        let mut buf = [0u8; 1024];
        while !got.contains("\n\n") || !got.contains("event:") {
            let n = s.read(&mut buf).unwrap();
            assert!(n > 0);
            got.push_str(&String::from_utf8_lossy(&buf[..n]));
        }
        assert!(got.contains("text/event-stream"));
        assert!(got.contains(
            "event: inspect:changed\ndata: {\"files\":[\"/assets/models/chair.glb\"]}\n\n"
        ));
        drop(s);
        std::fs::remove_dir_all(&repo).unwrap();
    }
}
