//! `webbench site`: a built site (`cargo site --bench`) as Pages serves it: only what `web/.site` holds, under
//! `/idyll-lives/`, by a plain static server of its own that notes what it could not answer (the dev server serves the
//! sources too, and at the root, so it cannot show such a miss). `/idyll-lives/?lot=1` plays the village save; fails when the client asks for a file the site lacks, when no
//! residents' body (`characters/*.bin`, compressed on a site) came, when the console says "did not load" or a panic,
//! and when no resident is drawn (a bench site's title says). A line a check; non-zero exit when one fails.
//!
//!   --site web/.site  --secs 40  --headed  --out <dir> (default bench-results/site-<time>/)

use crate::browser::{self, Args, Res, eval, sleep};
use crate::e2e::Checks;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// What the server was asked for: answered, and not there.
#[derive(Default)]
struct Asked {
    served: Vec<String>,
    missing: Vec<String>,
}

/// Where Pages serves the site: under the repository's name, not at the origin's root.
const SUBPATH: &str = "/idyll-lives/";

/// `dir` served on a port of its own under `SUBPATH` (Pages' way: no isolation headers, nothing but the files); its
/// origin.
fn serve(dir: PathBuf, asked: Arc<Mutex<Asked>>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
    let port = listener.local_addr().expect("bound").port();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let (dir, asked) = (dir.clone(), asked.clone());
            std::thread::spawn(move || {
                let mut reader = BufReader::new(&stream);
                let mut line = String::new();
                if reader.read_line(&mut line).is_err() {
                    return;
                }
                let mut h = String::new();
                while reader.read_line(&mut h).is_ok_and(|n| n > 2) {
                    h.clear();
                }
                let path = line
                    .split(' ')
                    .nth(1)
                    .unwrap_or("/")
                    .split(['?', '#'])
                    .next()
                    .unwrap_or("/")
                    .to_string();
                let name = if path.ends_with('/') {
                    format!("{path}index.html")
                } else {
                    path.clone()
                };
                // (Pages serves the site under the repo's name: a file asked for outside it is missing.)
                let body = name
                    .strip_prefix(SUBPATH)
                    .filter(|_| !path.contains(".."))
                    .and_then(|inner| std::fs::read(dir.join(inner)).ok());
                let kind = match name.rsplit('.').next() {
                    Some("html") => "text/html",
                    Some("js") => "text/javascript",
                    Some("wasm") => "application/wasm",
                    Some("json") => "application/json",
                    _ => "application/octet-stream",
                };
                let mut a = asked.lock().expect("asked");
                let (status, body) = match body {
                    Some(b) => {
                        a.served.push(path);
                        ("200 OK", b)
                    }
                    None => {
                        a.missing.push(path);
                        ("404 Not Found", b"not found".to_vec())
                    }
                };
                drop(a);
                let head = format!(
                    "HTTP/1.1 {status}\r\ncontent-type: {kind}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream
                    .write_all(head.as_bytes())
                    .and_then(|()| stream.write_all(&body));
            });
        }
    });
    format!("http://localhost:{port}")
}

pub async fn main(args: Args) -> Res<()> {
    let site = browser::root().join(args.flag("site", "web/.site"));
    if !site.join("bundle.json").exists() {
        return Err(format!(
            "{}: not a built site (cargo site --bench)",
            site.display()
        ));
    }
    let out = browser::out_dir(&args, "site-");
    let asked = Arc::new(Mutex::new(Asked::default()));
    let base = serve(site, asked.clone());
    let chrome = browser::launch(browser::Launch {
        headless: !args.has("headed"),
        throughput: false,
        profile: None,
        size: (1600, 900),
    })
    .await?;
    let page = chrome.page(None).await?;
    let log = browser::page_log(&page, true).await?;
    let mut c = Checks::new(&out);
    let run = async {
        // (The site's isolation service worker must start on its own: the CDP client's auto-attach holds new workers
        // at their first line, and lets go of a service worker without letting it run.)
        browser::cdp(&page, "Target.setAutoAttach", serde_json::json!({ "autoAttach": true, "waitForDebuggerOnStart": false, "flatten": true })).await?;
        browser::goto(&page, &format!("{base}{SUBPATH}?lot=1")).await?;
        // (A bench site says what the lot drew in the title.)
        let drawn = "(() => { try { return JSON.parse(document.title).residents?.drawn ?? null; } catch { return null; } })()";
        let end = Instant::now() + Duration::from_secs(args.num("secs", 40.0) as u64);
        let mut residents = serde_json::Value::Null;
        while Instant::now() < end && residents.as_f64().unwrap_or(0.0) <= 0.0 {
            sleep(1000).await;
            residents = eval(&page, drawn).await.unwrap_or_default();
        }
        // (The HUD's faces come after the residents.)
        sleep(5000).await;
        c.shot(&page, "lot").await?;
        Res::Ok(residents)
    }
    .await;
    chrome.close().await;
    let residents = run?;
    let a = asked.lock().expect("asked");
    let mut missing = a.missing.clone();
    missing.sort();
    missing.dedup();
    c.check(
        "nothing asked for that the site lacks",
        missing.is_empty(),
        missing.join(", "),
    );
    c.check(
        "the residents' bodies were fetched",
        a.served
            .iter()
            .any(|p| p.contains("/characters/") && p.contains(".bin")),
        "no characters/*.bin*",
    );
    if residents.as_f64().unwrap_or(0.0) <= 0.0 {
        println!(
            "     the page said: {}",
            log.lock().expect("log").join(" | ")
        );
        println!("     served: {}", a.served.join(", "));
    }
    let said: Vec<String> = log
        .lock()
        .expect("log")
        .iter()
        .filter(|l| l.contains("did not load") || l.contains("panicked"))
        .cloned()
        .collect();
    c.check(
        "no \"did not load\" or panic",
        said.is_empty(),
        said.join(" | "),
    );
    c.check(
        &format!("residents drawn ({residents})"),
        residents.as_f64().unwrap_or(0.0) > 0.0,
        &residents,
    );
    c.end()
}
