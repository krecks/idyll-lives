//! `?probe=persist` in a bench build: the saves, the `localStorage` keys and the menu's still checked from a browser
//! (`tools/bench/rs-persist.mjs`, A-06) before the session (G-10) and the screens (U-06) drive them. `&do=` names
//! the steps, in order, comma separated:
//!
//! - `list`: the save slots' details (or the error, such as another tab blocking the database).
//! - `wait`: until another tab writes `ll.persist.go` to `localStorage`.
//! - `roundtrip`: Continue as the session does it: the newest playable save opened (the game it goes on as), played
//!   at speed 1 in the sim worker, then saved into a new slot and into the game's autosave; the household's home kept
//!   as a blueprint; two settings and a tag filter changed.
//! - `export`: the round trip's save downloaded as a file.
//! - `still`: a menu still kept and read back.
//!
//! What each step did goes into the page's title as JSON (`phase` `done` at the end), with `read`: the settings and
//! tag filter the client read as it started.

use super::Loop;
use client_base::protocol_ui::UiUpdate;
use client_base::saves_rules::{SaveMeta, SaveRecord};
use client_game::bridge::{SimBridge, Source, Status};
use client_game::persist::{self, Saves};
use client_web::worker::{self, ToShell};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::rc::Rc;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;

fn param<'a>(url: &'a str, name: &str) -> Option<&'a str> {
    url.split_once('?')?
        .1
        .split(['&', '#'])
        .find_map(|p| p.strip_prefix(name)?.strip_prefix('='))
}

pub fn asked(url: &str) -> bool {
    param(url, "probe") == Some("persist")
}

async fn sleep(ms: i32) {
    let promise = js_sys::Promise::new(&mut |resolve, _| {
        let scope: web_sys::WorkerGlobalScope = js_sys::global().unchecked_into();
        let _ = scope.set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, ms);
    });
    let _ = JsFuture::from(promise).await;
}

fn say(looped: &Loop, report: &Value) {
    looped
        .client
        .borrow()
        .link
        .to_shell(&ToShell::Title(report.to_string()));
}

fn brief(s: &SaveMeta) -> Value {
    json!({ "id": s.id, "name": s.name, "household": s.household, "members": s.members, "day": s.day,
        "minute": s.minute, "savedAt": s.saved_at, "autosave": s.autosave, "game": s.game,
        "tooNewFor": s.too_new_for, "failedIn": s.failed_in, "thumbnail": s.thumbnail.as_ref().map(String::len) })
}

pub async fn run(looped: Rc<Loop>) {
    let (url, saves) = {
        let c = looped.client.borrow();
        (c.url.clone(), c.saves.clone())
    };
    // (What the client read of the settings and the tag filter as it started.)
    let read = {
        let prefs = &looped.client.borrow().prefs;
        let tags: serde_json::Map<String, Value> = ["names", "sale", "farms", "people"]
            .into_iter()
            .map(|k| (k.to_string(), json!(prefs.tag_shown(k))))
            .collect();
        json!({ "settings": prefs.settings, "tags": tags })
    };
    let mut report = json!({ "phase": "running", "read": read });
    say(&looped, &report);
    for step in param(&url, "do").unwrap_or("list").split(',') {
        let got = match step {
            "list" => saves
                .list()
                .await
                .map(|l| json!(l.iter().map(brief).collect::<Vec<_>>())),
            "wait" => {
                while looped
                    .client
                    .borrow()
                    .prefs
                    .local
                    .get("ll.persist.go")
                    .is_none()
                {
                    sleep(20).await;
                }
                Ok(json!(true))
            }
            "roundtrip" => roundtrip(&looped, &url, &saves).await,
            "export" => match report["roundtrip"]["saved"].as_str() {
                Some(id) => saves.export(id).await.map(|()| json!(id)),
                None => Err("no round trip to export".into()),
            },
            "still" => {
                let picture = [0xff, 0xd8, 0xff, 0xe0, 1, 2, 3];
                persist::keep_still(&url, &picture, "image/jpeg", "Ålby-on-Sea · Nord").await;
                let back = persist::load_still(&url).await;
                Ok(json!(back.map(
                    |(bytes, name)| json!({ "bytes": bytes, "name": name })
                )))
            }
            other => Err(format!("no step {other}")),
        };
        // (A step repeated, `list,wait,list`, keeps each answer.)
        let at = match report.get(step) {
            None => step.to_string(),
            Some(_) => format!("{step}{}", report.as_object().map_or(0, |o| o.len())),
        };
        report[at] = got.unwrap_or_else(|e| json!({ "error": e }));
        say(&looped, &report);
    }
    report["phase"] = json!("done");
    say(&looped, &report);
}

/// The bridge synced until `test` holds or `ms` pass; the UI updates on the way.
async fn until(
    bridge: &SimBridge,
    ui: &mut Vec<UiUpdate>,
    ms: f64,
    test: impl Fn(&SimBridge) -> bool,
) -> bool {
    let end = worker::now() + ms;
    loop {
        ui.extend(bridge.sync(worker::now()).ui);
        if test(bridge) {
            return true;
        }
        if worker::now() > end {
            return false;
        }
        sleep(16).await;
    }
}

async fn roundtrip(looped: &Rc<Loop>, url: &str, saves: &Saves) -> Result<Value, String> {
    let latest = saves.latest().await.ok_or("no save to continue")?;
    let t0 = worker::now();
    let opened = saves.open(&latest.id).await?;
    let open_ms = worker::now() - t0;
    let content = super::sim_probe::content(url).await?;
    let port = looped.client.borrow().sim.clone();
    let bridge = SimBridge::start(
        port,
        &content,
        Source::Save(&opened.record.data),
        Some(1.0),
        Rc::new(|| {}),
    );
    let mut ui = Vec::new();
    let started = until(&bridge, &mut ui, 60_000.0, |b| {
        b.status() != Status::Starting
    })
    .await;
    if let Status::Refused { problem, message } = bridge.status() {
        let notice = match problem {
            Some(p) => saves.refuse(&latest, p).await,
            None => message,
        };
        return Ok(json!({ "opened": latest.id, "refused": notice }));
    }
    if !started || bridge.status() != Status::Running {
        return Err(format!("the game did not start: {:?}", bridge.status()));
    }
    saves.opened(&latest).await;
    // (The whole town's world, as `?probe=sim` views it.)
    bridge.set_view(None);
    // Played a while: the world and the household's people in, the clock moved on.
    let ready = until(&bridge, &mut ui, 30_000.0, |b| {
        b.world().is_some_and(|w| w.meshes.is_some())
    })
    .await;
    let step0 = bridge.latest_step();
    sleep(2000).await;
    until(&bridge, &mut ui, 0.0, |_| false).await;
    let world = bridge.world().ok_or("no world")?;
    let home = world
        .households
        .iter()
        .find(|h| h.player)
        .ok_or("no household of the player's")?;
    let mut names: BTreeMap<u64, (String, Option<f64>)> = BTreeMap::new();
    for sim in ui.iter().flat_map(|u| u.sims.iter().flatten()) {
        let e = names.entry(sim.id as u64).or_default();
        if let Some(Some(name)) = &sim.name {
            e.0 = name.clone();
        }
        if let Some(household) = sim.household {
            e.1 = household;
        }
    }
    let members: Vec<String> = names
        .into_values()
        .filter(|(_, h)| *h == Some(home.id))
        .map(|(n, _)| n)
        .collect();
    let clock = ui
        .last()
        .map(|u| (u.day, u.minute))
        .unwrap_or((latest.day, latest.minute));
    let data = bridge.request_save().await?;
    let blueprint = bridge.request_blueprint(home.id).await;
    bridge.dispose();

    // The session's `store`: a manual save, then the game's autosave (the picture: the save's own, nothing drawn here).
    let record = |id: String, name: String, autosave: bool| SaveRecord {
        meta: SaveMeta {
            id,
            name,
            household: opened.record.meta.household.clone(),
            members: members.clone(),
            day: clock.0,
            minute: clock.1,
            saved_at: js_sys::Date::now(),
            thumbnail: opened.record.meta.thumbnail.clone(),
            autosave,
            game: Some(opened.game.clone()),
            too_new_for: None,
            failed_in: None,
        },
        data: data.clone(),
    };
    let manual = record(persist::uuid(), "Rust round trip".into(), false);
    let t0 = worker::now();
    saves.write(&manual).await?;
    let write_ms = worker::now() - t0;
    let (slot, name) = saves
        .autosave_slot(&opened.game, &opened.record.meta.household)
        .await?;
    saves.write(&record(slot.clone(), name, true)).await?;

    // The keys: the home as a blueprint, two settings, a tag filter.
    let bp = blueprint
        .and_then(|data| persist::new_blueprint(&home.name, &data, None))
        .map(|e| {
            looped.client.borrow_mut().prefs.add_blueprint(&e);
            json!({ "id": e.id, "w": e.w, "d": e.d, "walls": e.walls, "things": e.things })
        });
    {
        let mut c = looped.client.borrow_mut();
        let mut s = c.prefs.settings.clone();
        s.clock24h = !s.clock24h;
        s.ui_scale = 1.25;
        c.prefs.set_settings(s);
        c.prefs.toggle_tag("names");
    }
    Ok(
        json!({ "opened": latest.id, "game": opened.game, "household": opened.record.meta.household, "ready": ready,
        "steps": [step0, bridge.latest_step()], "members": members, "clock": [clock.0, clock.1], "bytes": [opened.record.data.encode_utf16().count(), data.encode_utf16().count()],
        "saved": manual.meta.id, "ms": { "open": open_ms, "write": write_ms }, "autosave": slot, "blueprint": bp.unwrap_or_else(|e| json!({ "error": e })) }),
    )
}
