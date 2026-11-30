//! Debug reports (`web/src/debug/report.ts`, `session.ts` `debugReport`): F8 (or the crash screen) keeps a picture of
//! the view, the whole game state (a regular save) and what is needed to reproduce a problem, in a new
//! `debug-reports/<time>-<note>/` of the checkout (the dev server's POST `/__debug/report`: `report.json`, `save.txt`,
//! `screenshot.jpg`). Without a dev server the report fails and says so: the TS's download fallback needs the page
//! (an `<a download>`), which the client in its worker does not have.

use js_sys::Promise;
use serde_json::{Value, json};
use std::future::Future;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;

/// Longest a part (the save, the picture) is waited for (`REPORT_PART_MS`): the report goes without it then.
pub const PART_MS: f64 = 8000.0;

/// What the game knows as the report is asked for (the TS's `DebugReport` but its log and times, added here).
pub struct Parts {
    pub note: String,
    pub url: String,
    /// The canvas: CSS width, height and the pixel ratio.
    pub screen: (f64, f64, f64),
    pub gpu: Value,
    pub renderer: Value,
    pub threads: Value,
    pub settings: Value,
    pub camera: Value,
    pub ui: Value,
    /// The save's record without its data and picture (`SaveMeta`).
    pub save_meta: Value,
}

/// The report's JSON (`DebugReport`): `parts` with the version, the time, the browser and the log.
pub fn report_json(p: Parts, created_at: &str, user_agent: &str) -> Value {
    json!({
        "note": p.note, "version": env!("CARGO_PKG_VERSION"), "commit": Value::Null, "createdAt": created_at,
        "url": p.url, "userAgent": user_agent, "client": "rs",
        "screen": { "width": p.screen.0, "height": p.screen.1, "pixelRatio": p.screen.2 },
        "gpu": p.gpu, "renderer": p.renderer, "threads": p.threads, "settings": p.settings, "camera": p.camera,
        "ui": p.ui, "log": super::log::recent(), "saveMeta": p.save_meta,
    })
}

/// `f`, or None when it takes longer than `ms`.
async fn within<T>(f: impl Future<Output = T>, ms: f64) -> Option<T> {
    let mut f = std::pin::pin!(f);
    let mut timer = std::pin::pin!(sleep(ms));
    std::future::poll_fn(|cx| {
        if let std::task::Poll::Ready(v) = f.as_mut().poll(cx) {
            return std::task::Poll::Ready(Some(v));
        }
        timer.as_mut().poll(cx).map(|_| None)
    })
    .await
}

fn sleep(ms: f64) -> JsFuture {
    let global = js_sys::global();
    JsFuture::from(Promise::new(&mut |resolve, _| {
        if let Ok(set) = client_web::worker::get(&global, "setTimeout").dyn_into::<js_sys::Function>() {
            let _ = set.call2(&global, &resolve, &ms.into());
        }
    }))
}

/// Builds the report and has the dev server keep it: `save` the simulation's state (None: the game stopped),
/// `picture` a promise of the view's JPEG data URL (or of null). Where it went (`debug-reports/<name>`), or why not.
pub async fn deliver(
    parts: Parts,
    save: Option<impl Future<Output = Result<String, String>>>,
    picture: Option<Promise>,
) -> Result<String, String> {
    let save = match save {
        Some(s) => within(s, PART_MS).await.and_then(Result::ok),
        None => None,
    };
    let screenshot = match picture {
        Some(p) => within(JsFuture::from(p), PART_MS).await.and_then(Result::ok).and_then(|v| v.as_string()),
        None => None,
    };
    let created = String::from(js_sys::Date::new_0().to_iso_string());
    let report = report_json(parts, &created, &super::navigator().0);
    let body = json!({ "report": report, "save": save, "screenshot": screenshot }).to_string();
    let sent = super::post("/__debug/report", &body, false).ok_or("no fetch here")?;
    let response: web_sys::Response =
        JsFuture::from(sent).await.map_err(|e| format!("the dev server did not answer ({e:?})"))?.unchecked_into();
    if !response.ok() {
        return Err(format!("dev server answered {}", response.status()));
    }
    let answer = JsFuture::from(response.json().map_err(|e| format!("{e:?}"))?).await.map_err(|e| format!("{e:?}"))?;
    client_web::worker::get(&answer, "path").as_string().ok_or_else(|| "the dev server said no path".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_report_has_the_tss_fields() {
        let parts = Parts {
            note: "sofa".into(),
            url: "http://localhost/rs/".into(),
            screen: (1280.0, 800.0, 2.0),
            gpu: Value::Null,
            renderer: json!({ "fps": 60 }),
            threads: Value::Null,
            settings: json!({}),
            camera: Value::Null,
            ui: json!({ "mode": "live" }),
            save_meta: json!({ "id": "debug" }),
        };
        let r = report_json(parts, "2026-11-30T10:00:00.000Z", "UA");
        for key in ["note", "version", "commit", "createdAt", "url", "userAgent", "screen", "gpu", "renderer", "threads",
            "settings", "camera", "ui", "log", "saveMeta"]
        {
            assert!(r.get(key).is_some(), "{key}");
        }
        assert_eq!(r["screen"]["pixelRatio"], 2.0);
        assert_eq!(r["ui"]["mode"], "live");
    }
}
