//! Debug reports: F8 (or the crash screen) keeps a picture of
//! the view, the whole game state (a regular save) and what is needed to reproduce a problem, in a new
//! `debug-reports/<time>-<note>/` of the checkout (the dev server's POST `/__debug/report`: `report.json`, `save.txt`,
//! `screenshot.jpg`). Without a dev server (the published site) the shell downloads it as one file for the player to
//! attach to an issue (`ISSUES`); pasted into Settings' Game state, it opens that game.
//!
//! Off the game (the main menu, New game's steps) the report has no save; on a New game step it
//! carries the steps' state as `newGame` (`client_logic::new_game_report`), which the dev server writes as
//! `newgame.json`, and `?debugReport=<name>` opens New game again at that step (else the report's game: `fetch`).

use js_sys::Promise;
use serde_json::{Value, json};
use std::future::Future;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;

/// Longest a part (the save, the picture) is waited for (`REPORT_PART_MS`): the report goes without it then.
pub const PART_MS: f64 = 8000.0;

/// What the game knows as the report is asked for (the report's JSON but its log and times, added here).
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
        if let Ok(set) =
            client_web::worker::get(&global, "setTimeout").dyn_into::<js_sys::Function>()
        {
            let _ = set.call2(&global, &resolve, &ms.into());
        }
    }))
}

/// Builds the report and has the dev server keep it, else downloads it through the shell (`link`): `save` the
/// simulation's state (None: the game stopped), `picture` a promise of the view's JPEG data URL (or of null). Where it
/// went (`debug-reports/<name>`, or the file), or why not.
pub async fn deliver(
    link: client_web::worker::Link,
    parts: Parts,
    save: Option<impl Future<Output = Result<String, String>>>,
    picture: Option<Promise>,
    new_game: Option<String>,
) -> Result<String, String> {
    let save = match save {
        Some(s) => within(s, PART_MS).await.and_then(Result::ok),
        None => None,
    };
    let screenshot = match picture {
        Some(p) => within(JsFuture::from(p), PART_MS)
            .await
            .and_then(Result::ok)
            .and_then(|v| v.as_string()),
        None => None,
    };
    let created = String::from(js_sys::Date::new_0().to_iso_string());
    let report = report_json(parts, &created, &super::navigator().0);
    let mut body = json!({ "report": report, "save": save, "screenshot": screenshot });
    if let Some(n) = new_game {
        body["newGame"] = n.into();
    }
    let body = body.to_string();
    // Without the dev server (the published site answers the POST 404 or 405) the player keeps it: a download, the
    // same body, which Settings' Game state opens again, to attach to an issue.
    let kept = match super::post("/__debug/report", &body, false) {
        Some(sent) => JsFuture::from(sent)
            .await
            .ok()
            .map(|r| r.unchecked_into::<web_sys::Response>()),
        None => None,
    };
    let response = match kept {
        Some(r) if !matches!(r.status(), 404 | 405 | 501) => r,
        _ => {
            let name = format!("idyll-lives-report-{}.json", file_time(&created));
            link.to_shell(&client_web::worker::ToShell::Download {
                name: name.clone(),
                text: body,
            });
            return Ok(format!(
                "{name} in your downloads; attach it to an issue at {ISSUES}"
            ));
        }
    };
    if !response.ok() {
        return Err(format!("dev server answered {}", response.status()));
    }
    let answer = JsFuture::from(response.json().map_err(|e| format!("{e:?}"))?)
        .await
        .map_err(|e| format!("{e:?}"))?;
    client_web::worker::get(&answer, "path")
        .as_string()
        .ok_or_else(|| "the dev server said no path".into())
}

/// Where players report problems.
pub const ISSUES: &str = "github.com/krecks/idyll-lives/issues";

/// An ISO time (`2026-12-11T10:04:05.123Z`) as a file name's part: `2026-12-11-10-04-05`.
fn file_time(iso: &str) -> String {
    iso.get(..19).unwrap_or(iso).replace(['T', ':'], "-")
}

/// The adapter (`gpu`) and the renderer's numbers (`renderer`) as a report has them.
pub fn renderer_json(renderer: &client_render::frame::Renderer) -> (Value, Value) {
    let s = renderer.stats();
    let i = &renderer.gpu.info;
    let gpu = json!({ "vendor": i.vendor.to_string(), "device": i.device.to_string(), "description": i.name,
        "driver": i.driver });
    let stats = json!({ "backend": s.backend, "preset": s.preset, "fps": s.fps, "frameMs": s.frame_ms,
        "cpuMs": s.cpu_ms, "gpuMs": s.gpu_ms, "drawCalls": s.draw_calls, "renderWidth": s.render_width,
        "renderHeight": s.render_height, "renderScale": s.render_scale });
    (gpu, stats)
}

/// The report off the game (the main menu, New game's steps, the loading screen): the log, the
/// settings, the screens' state, a picture when one is drawn (`picture`), New game's part on its steps; no save.
#[allow(clippy::too_many_arguments)]
pub async fn basic(
    link: client_web::worker::Link,
    url: String,
    screen: (f64, f64, f64),
    renderer: (Value, Value),
    settings: Value,
    ui: Value,
    picture: Option<Promise>,
    new_game: Option<String>,
) -> Result<String, String> {
    let parts = Parts {
        note: String::new(),
        url,
        screen,
        gpu: renderer.0,
        renderer: renderer.1,
        threads: Value::Null,
        settings,
        camera: Value::Null,
        ui,
        save_meta: basic_meta(),
    };
    deliver(
        link,
        parts,
        None::<std::future::Ready<Result<String, String>>>,
        picture,
        new_game,
    )
    .await
}

/// What `?debugReport=<name>` opens: New game at the report's step (its `newgame.json`), or the report's game, put in a
/// save slot (`debug-<name>`) with its camera.
pub enum Reopen {
    NewGame(String),
    Save(String, Value),
}

/// Report `name` from the dev server, ready to open.
pub async fn reopen(name: &str, saves: &client_game::persist::Saves) -> Result<Reopen, String> {
    if let Some(text) = fetch(name, "newgame.json").await {
        return Ok(Reopen::NewGame(text));
    }
    let missing = || format!("Debug report \u{201c}{name}\u{201d} not found");
    let (report, data) = (
        fetch(name, "report.json").await.ok_or_else(missing)?,
        fetch(name, "save.txt").await.ok_or_else(missing)?,
    );
    let report: Value = serde_json::from_str(&report).map_err(|e| e.to_string())?;
    let mut meta: client_base::saves_rules::SaveMeta =
        serde_json::from_value(report["saveMeta"].clone())
            .map_err(|e| format!("its saveMeta: {e}"))?;
    (meta.id, meta.name, meta.autosave, meta.thumbnail) = (
        format!("debug-{name}"),
        format!("Debug: {name}"),
        false,
        None,
    );
    let id = meta.id.clone();
    saves
        .write(&client_base::saves_rules::SaveRecord { meta, data })
        .await?;
    Ok(Reopen::Save(id, report["camera"].clone()))
}

thread_local! {
    /// What the crash screen's report takes from the client before it stops (`crash_body`): the page, the canvas, the
    /// adapter, the settings, kept as they change.
    static STANDING: std::cell::RefCell<Value> = std::cell::RefCell::new(json!({}));
}

/// `key` of the crash screen's report as it is now (`url`, `screen`, `gpu`, `settings`).
pub fn standing(key: &str, value: Value) {
    STANDING.with_borrow_mut(|s| s[key] = value);
}

/// The crash screen's report (`basic`'s with the game stopped), made as the client stops (`main_loop::fatal`) and
/// sent to the shell, which keeps it through the dev server when asked (the client can no longer): the request's body.
pub fn crash_body(why: &str) -> String {
    let s = STANDING.with_borrow(Value::clone);
    let screen = &s["screen"];
    let start = why.starts_with("WebGPU is required");
    let kind = if why.contains("graphics device was lost") {
        "graphics"
    } else {
        "render"
    };
    let parts = Parts {
        note: String::new(),
        url: s["url"].as_str().unwrap_or_default().into(),
        screen: (
            screen[0].as_f64().unwrap_or(0.0),
            screen[1].as_f64().unwrap_or(0.0),
            screen[2].as_f64().unwrap_or(1.0),
        ),
        gpu: s["gpu"].clone(),
        renderer: Value::Null,
        threads: Value::Null,
        settings: s["settings"].clone(),
        camera: Value::Null,
        ui: json!({ "screen": Value::Null, "crash": if start { Value::Null } else { json!({ "kind": kind, "detail": why }) },
            "fatal": if start { json!(why) } else { Value::Null } }),
        save_meta: basic_meta(),
    };
    let created = String::from(js_sys::Date::new_0().to_iso_string());
    json!({ "report": report_json(parts, &created, &super::navigator().0), "save": null, "screenshot": null }).to_string()
}

/// A report without a game (`basic`): no threads, no camera, the save's record a placeholder.
pub fn basic_meta() -> Value {
    json!({ "id": "debug", "name": "Debug report", "household": "", "members": [], "day": 0, "minute": 0,
        "savedAt": js_sys::Date::now(), "thumbnail": null, "autosave": false })
}

/// File `file` of report `name` on the dev server (`/__debug/reports/<name>/<file>`); None: it has none.
pub async fn fetch(name: &str, file: &str) -> Option<String> {
    let name = String::from(js_sys::encode_uri_component(name));
    client_web::fetch::fetch_text(&format!("/__debug/reports/{name}/{file}"))
        .await
        .ok()
}

/// Every land in `v` (an object with a land's fields, as serde writes `Land`) packed as a block (`pack_land`): height
/// fields kept as the town file codes them, each once.
pub fn pack_lands(v: &mut Value, blobs: &mut client_logic::new_game_report::Blobs) {
    let land_like = |o: &serde_json::Map<String, Value>| {
        ["cols", "rows", "h", "wl", "cover", "seeded", "edited"]
            .iter()
            .all(|k| o.contains_key(*k))
            && o["h"].is_array()
    };
    match v {
        Value::Object(o) if land_like(o) => {
            if let Ok(land) = serde_json::from_value::<client_worldgen::land::Land>(v.clone()) {
                *v = client_logic::new_game_report::pack_land(&land, blobs);
            }
        }
        Value::Object(o) => o.values_mut().for_each(|x| pack_lands(x, blobs)),
        Value::Array(a) => a.iter_mut().for_each(|x| pack_lands(x, blobs)),
        _ => {}
    }
}

/// `pack_lands` undone.
pub fn unpack_lands(
    v: &mut Value,
    blobs: &client_logic::new_game_report::Blobs,
) -> Result<(), String> {
    match v {
        Value::Object(o) if o.contains_key("$land") => {
            let land = client_logic::new_game_report::unpack_land(v, blobs)?;
            *v = serde_json::to_value(land).map_err(|e| e.to_string())?;
        }
        Value::Object(o) => o.values_mut().try_for_each(|x| unpack_lands(x, blobs))?,
        Value::Array(a) => a.iter_mut().try_for_each(|x| unpack_lands(x, blobs))?,
        _ => {}
    }
    Ok(())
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
        for key in [
            "note",
            "version",
            "commit",
            "createdAt",
            "url",
            "userAgent",
            "screen",
            "gpu",
            "renderer",
            "threads",
            "settings",
            "camera",
            "ui",
            "log",
            "saveMeta",
        ] {
            assert!(r.get(key).is_some(), "{key}");
        }
        assert_eq!(r["screen"]["pixelRatio"], 2.0);
        assert_eq!(r["ui"]["mode"], "live");
    }

    #[test]
    fn lands_in_a_draft_are_packed_once_and_come_back() {
        let mut land = client_worldgen::land::blank_land(64.0, 48.0, "drawn");
        land.h[5] = 1234;
        land.edited = true;
        let land = serde_json::to_value(&land).unwrap();
        let draft = json!({ "name": "Testbury", "open": { "land": land.clone() }, "plan": [{ "open": { "land": land } }] });
        let mut packed = draft.clone();
        let mut blobs = client_logic::new_game_report::Blobs::default();
        pack_lands(&mut packed, &mut blobs);
        assert_eq!(blobs.0.len(), 1);
        assert!(packed["open"]["land"]["$land"].is_u64());
        let blobs: client_logic::new_game_report::Blobs =
            serde_json::from_str(&serde_json::to_string(&blobs).unwrap()).unwrap();
        unpack_lands(&mut packed, &blobs).unwrap();
        // (`flow` comes back None where none was drawn.)
        assert_eq!(packed, draft);
    }
}
