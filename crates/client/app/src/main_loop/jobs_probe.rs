//! `?probe=jobs` in a bench build: the job workers (RUST-PLAN.md A-04, `client_web::jobs`) driven through each rule
//! in a browser with the `probe` job (`job_main.rs`), timed; the page's title says what was found, as JSON
//! (`tools/bench/rs-jobs.mjs`). `&idle=<ms>`: the idle stop (2000 here, `IDLE_MS` in the game).

use client_web::jobs::{self, JobError, Jobs};
use client_web::worker::{self, Link, ToShell};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::rc::Rc;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;

pub fn asked(url: &str) -> bool {
    url.contains("probe=jobs")
}

async fn sleep(ms: f64) {
    let promise = js_sys::Promise::new(&mut |resolve, _| {
        let global = js_sys::global();
        let set: js_sys::Function = worker::get(&global, "setTimeout").unchecked_into();
        let _ = set.call2(&global, &resolve, &ms.into());
    });
    let _ = JsFuture::from(promise).await;
}

fn input(v: Value) -> Vec<u8> {
    v.to_string().into_bytes()
}

fn shown(r: &Result<Vec<u8>, JobError>) -> Value {
    match r {
        Ok(out) => serde_json::from_slice(out).unwrap_or(Value::Null),
        Err(e) => json!({ "error": e.to_string() }),
    }
}

/// The newest span of `name` that started after `from` and whose detail starts with `how`.
fn span_after(name: &str, how: &str, from: f64) -> Option<jobs::Span> {
    jobs::spans()
        .into_iter()
        .rev()
        .find(|s| s.name == name && s.detail.starts_with(how) && s.start + s.ms >= from)
}

async fn wait_span(name: &str, how: &str, from: f64) -> Option<jobs::Span> {
    for _ in 0..200 {
        if let Some(s) = span_after(name, how, from) {
            return Some(s);
        }
        sleep(10.0).await;
    }
    None
}

pub async fn run(link: Link, files: js_sys::Object, url: String) {
    let report = probe(&files, &url).await;
    link.to_shell(&ToShell::Title(report.to_string()));
}

async fn probe(files: &js_sys::Object, url: &str) -> Value {
    let Some(script) = worker::get(files, "job-worker.js").as_string() else {
        return json!({ "error": "no job-worker.js" });
    };
    let idle = url
        .split(['?', '&'])
        .find_map(|p| p.strip_prefix("idle=")?.parse().ok())
        .unwrap_or(2000.0);
    let t = worker::now();
    let content = match super::lot_view::content(url).await {
        Ok(c) => c,
        Err(why) => return json!({ "error": format!("content: {why}") }),
    };
    let content_fetch_ms = worker::now() - t;
    let t = worker::now();
    let jobs = Jobs::web(&script, Some(&content), idle);
    let blob_ms = worker::now() - t;
    let mut out = json!({ "contentBytes": content.len(), "contentFetchMs": content_fetch_ms, "blobMs": blob_ms });

    // A cold start: the worker made, the module instantiated, the content read, one job.
    let t = worker::now();
    let first = jobs
        .ask(
            "probe",
            input(json!({ "passes": 1, "content": true })),
            None,
        )
        .await;
    out["cold"] = json!({ "ms": worker::now() - t, "answer": shown(&first), "run": jobs.run() });
    out["worker"] = span_after("job worker", "run 1", 0.0)
        .map_or(Value::Null, |s| json!({ "ms": s.ms, "detail": s.detail }));

    // Warm round trips.
    let mut trips = Vec::new();
    for _ in 0..20 {
        let t = worker::now();
        let _ = jobs.ask("probe", input(json!({ "passes": 1 })), None).await;
        trips.push(worker::now() - t);
    }
    trips.sort_by(f64::total_cmp);
    out["warm"] = json!({ "median": trips[10], "max": trips[19] });

    // A cancel while it runs: passes of 20 ms, cancelled 210 ms in; it should stop within one pass.
    let pass_ms = 20.0;
    let long = jobs.ask(
        "probe",
        input(json!({ "passes": 100, "ms": pass_ms })),
        None,
    );
    sleep(210.0).await;
    let cancel_at = worker::now();
    drop(long);
    let stopped = wait_span("job probe", "cancelled", cancel_at).await;
    out["cancel"] = match stopped {
        Some(s) => json!({
            "passMs": pass_ms, "afterCancelMs": s.start + s.ms - cancel_at, "passes": s.detail, "run": jobs.run(),
        }),
        None => json!({ "error": "no cancelled span" }),
    };

    // Newest wins: a long ask replaced by a short one, answered about a pass later.
    let mut held = Some(jobs.ask(
        "probe",
        input(json!({ "passes": 100, "ms": pass_ms })),
        None,
    ));
    sleep(50.0).await;
    let t = worker::now();
    held.replace(jobs.ask("probe", input(json!({ "passes": 1 })), None));
    let newest = held.take().unwrap().await;
    out["newest"] = json!({ "ms": worker::now() - t, "answer": shown(&newest) });

    // A cancelled ask waiting behind another never starts.
    let ahead = jobs.ask("probe", input(json!({ "passes": 5, "ms": 10 })), None);
    let behind = jobs.ask("probe", input(json!({ "passes": 5, "ms": 10 })), None);
    let from = worker::now();
    drop(behind);
    let ahead = ahead.await;
    let skipped = wait_span("job probe", "cancelled", from).await;
    out["queued"] = json!({ "ahead": shown(&ahead), "behind": skipped.map(|s| s.detail) });

    // Notes, in order, until the answer.
    let notes = Rc::new(RefCell::new(Vec::new()));
    let heard = notes.clone();
    let on_note = Box::new(move |n: &[u8]| heard.borrow_mut().push(n[0]));
    let noted = jobs
        .ask(
            "probe",
            input(json!({ "passes": 5, "ms": 1, "notes": true })),
            Some(on_note),
        )
        .await;
    out["notes"] = json!({ "heard": *notes.borrow(), "answer": shown(&noted) });

    // An unknown job fails alone.
    let unknown = jobs.ask("nope", Vec::new(), None).await;
    out["unknown"] = shown(&unknown);

    // Held, it outlives the idle time; let go, it stops after it.
    let hold = jobs.hold();
    sleep(idle + 500.0).await;
    let held_run = jobs.run();
    drop(hold);
    sleep(idle + 500.0).await;
    out["hold"] = json!({ "held": held_run, "after": jobs.run() });

    // A panic fails its job; the next goes to a fresh worker.
    let crashed = jobs.ask("probe", input(json!({ "panic": true })), None);
    let after = jobs.ask("probe", input(json!({ "passes": 1 })), None);
    let crashed = crashed.await;
    let after = after.await;
    out["panic"] = json!({ "crashed": shown(&crashed), "after": shown(&after), "run": jobs.run() });

    out["spans"] = jobs::spans()
        .iter()
        .map(|s| json!({ "name": s.name, "ms": s.ms, "detail": s.detail }))
        .collect();
    out["done"] = true.into();
    out
}
