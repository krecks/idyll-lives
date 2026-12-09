//! `webbench persist`: what the game keeps in the browser, end to end on the game (`/`, a bench build), in each
//! thread mode (`--threads worker,main`: the client in its worker, and `?thread=main`):
//!
//! - a round trip: the village save imported, two settings and a tag filter stored with a key of each a later build
//!   would add; Continue, the game plays, saved into a new slot (`__osw.save`) and the game's autosave
//!   (`__osw.autosave`), the home kept as a blueprint (Build mode's Blueprints, "Save this house"), two settings changed
//!   in Settings and a tag filter in the town view, the save exported from Load game (the file downloaded); the later
//!   build's keys kept, and a reloaded page reads the changes back;
//! - two tabs: an older version's tab holding the saves blocks them (the game's words in Load game); another tab asking
//!   for a newer version is let through (the game's connection lets go) and the game's next call (an export) fails,
//!   alike in each thread mode.
//!
//! A line a check; non-zero exit when one fails.
//!
//!   --threads worker,main  --headed  --port 5461 | --url <u>  --out <dir> (default bench-results/persist-<time>/)

use crate::browser::{self, Args, Chrome, Res, click, eval, find, sleep, wait};
use crate::e2e::{Checks, IN_GAME, hook, menu};
use chromiumoxide::page::Page;
use serde_json::{Value, json};

const SETTINGS: &str = "open-sims-wasm.settings";
const TAGS: &str = "idyll.townTags";
const BLUEPRINTS: &str = "littlelives.blueprints";
/// `client_web::idb::BLOCKED`.
const BLOCKED: &str =
    "Your saves are open in another tab of Idyll Lives. Close it to see them here.";
/// A page of the site that is not the game, for the raw database.
const PLAIN: &str = "/menu/still.jpg";
/// The save slots' details as stored (`meta`), the database let go of at once.
const SLOTS: &str = "new Promise((done) => { const r = indexedDB.open('open-sims-wasm'); r.onerror = () => done(null); r.onsuccess = () => { const db = r.result; try { const all = db.transaction('meta').objectStore('meta').getAll(); all.onsuccess = () => { db.close(); done(all.result.map((m) => ({ id: m.id, name: m.name, autosave: m.autosave }))); }; all.onerror = () => { db.close(); done(null); }; } catch (e) { db.close(); done(String(e)); } }; })";

pub async fn main(args: Args) -> Res<()> {
    let out = browser::out_dir(&args, "persist-");
    let server = browser::server(args.opt("url"), args.num("port", 5461.0) as u16, None).await?;
    let chrome = browser::launch(browser::Launch {
        headless: !args.has("headed"),
        throughput: false,
        profile: None,
        size: (1600, 900),
    })
    .await?;
    let mut c = Checks::new(&out);
    let done = async {
        let threads = args.list("threads", "worker,main");
        for t in &threads {
            round_trip(&chrome, &server.url, t, &mut c).await?;
        }
        let mut after = Vec::new();
        for t in &threads {
            after.push(tabs(&chrome, &server.url, t, &mut c).await?);
        }
        c.check(
            "after the newer version: the next call fails, alike in each thread mode",
            after.iter().all(|e| !e.is_empty() && *e == after[0]),
            json!(after),
        );
        Res::Ok(())
    }
    .await;
    chrome.close().await;
    done?;
    c.end()
}

fn url(base: &str, thread: &str) -> String {
    format!(
        "{base}/{}",
        if thread == "main" { "?thread=main" } else { "" }
    )
}

async fn stored(page: &Page, key: &str) -> Value {
    eval(
        page,
        &format!("JSON.parse(localStorage.getItem({key:?}) ?? 'null')"),
    )
    .await
    .unwrap_or_default()
}

/// The switches named in Settings' `tab` (in a game or the main menu: Escape there first), their states after
/// `press`ing them (each clicked once).
async fn switches(page: &Page, tab: &str, names: &[&str], press: bool) -> Res<Vec<Value>> {
    click(page, &find("button", Some("^Settings$")), 10_000).await?;
    click(page, &find("[role=tab]", Some(&format!("^{tab}$"))), 10_000).await?;
    let mut states = Vec::new();
    for name in names {
        let switch = find("[role=switch]", Some(&format!("^{name}$")));
        wait(page, &format!("!!({switch})"), 10_000, 100).await?;
        if press {
            click(page, &switch, 10_000).await?;
            sleep(300).await;
        }
        states.push(
            eval(
                page,
                &format!("({switch}).getAttribute('aria-checked') === 'true'"),
            )
            .await?,
        );
    }
    browser::key(page, "Escape").await?;
    sleep(300).await;
    Ok(states)
}

async fn round_trip(chrome: &Chrome, base: &str, thread: &str, c: &mut Checks) -> Res<()> {
    let who = format!("{thread:<6}");
    let context = chrome.context().await?;
    let downloads = c.out.join(format!("downloads-{thread}"));
    std::fs::create_dir_all(&downloads).map_err(|e| e.to_string())?;
    chrome
        .browser
        .execute(browser::raw("Browser.setDownloadBehavior", json!({ "behavior": "allow", "browserContextId": context.inner(), "downloadPath": downloads.display().to_string() })))
        .await
        .map_err(|e| e.to_string())?;
    let page = chrome.page(Some(context.clone())).await?;
    let log = browser::page_log(&page, false).await?;
    let done = async {
        browser::goto(&page, &url(base, thread)).await?;
        menu(&page).await?;
        let save = browser::village_save(&c.out);
        browser::import_save(&page, &save, 60_000).await?;
        // Two settings and a tag filter as the game stores them, and a key of each a later build would add.
        eval(&page, &format!("(() => {{ const s = JSON.parse(localStorage.getItem({SETTINGS:?}) ?? '{{}}'); localStorage.setItem({SETTINGS:?}, JSON.stringify({{ ...s, showFps: true, autosaveMinutes: 10, fromLater: {{ a: 1 }} }})); const t = JSON.parse(localStorage.getItem({TAGS:?}) ?? '{{}}'); localStorage.setItem({TAGS:?}, JSON.stringify({{ ...t, sale: false, farms: false, fromLater: false }})); }})()")).await?;
        browser::goto(&page, &url(base, thread)).await?;
        menu(&page).await?;

        click(&page, "document.querySelector('button.continue')", 60_000).await?;
        wait(&page, IN_GAME, 180_000, 100).await?;
        let minute = || async { hook(&page, "__osw.session()").await["minute"].as_f64().unwrap_or(-1.0) };
        let m0 = minute().await;
        sleep(3000).await;
        let m1 = minute().await;
        c.check(&format!("{who} Continue: the village plays (minute {m0} → {m1})"), m1 > m0 && m0 >= 0.0, json!([m0, m1]));

        hook(&page, "__osw.save('Round trip')").await;
        hook(&page, "__osw.autosave()").await;
        let slots = eval(&page, SLOTS).await?;
        let list = slots.as_array().cloned().unwrap_or_default();
        c.check(
            &format!("{who} saved into a new slot and the game's autosave"),
            list.iter().any(|s| s["id"] == "Round trip" && s["autosave"] == false)
                && list.iter().any(|s| s["autosave"] == true),
            &slots,
        );

        // The home kept as a blueprint, as Build mode's Blueprints tool does it.
        for call in ["setMode('build')", "setBuildTab('build')", "setBuildTool('blueprint')"] {
            hook(&page, &format!("__controls.{call}")).await;
        }
        click(&page, &find("button", Some("^Save this house$")), 20_000).await?;
        let kept = wait(&page, &format!("(() => {{ const b = JSON.parse(localStorage.getItem({BLUEPRINTS:?}) ?? '[]'); return b.length ? b : null; }})()"), 10_000, 200).await.unwrap_or_default();
        let b = &kept[0];
        c.check(
            &format!("{who} the home kept as a blueprint"),
            kept.as_array().is_some_and(|k| k.len() == 1)
                && b["walls"].as_f64().unwrap_or(0.0) > 0.0
                && b["id"].as_str().is_some_and(|id| id.starts_with("bp-")),
            json!({ "id": b["id"], "walls": b["walls"], "things": b["things"] }),
        );
        hook(&page, "__controls.setMode('live')").await;

        // Two settings changed in Settings, a tag filter in the town view.
        browser::key(&page, "Escape").await?;
        let was = stored(&page, SETTINGS).await;
        let now = switches(&page, "Interface", &["24-hour clock", "Reduce motion"], true).await?;
        click(&page, &find("button", Some("^Resume$")), 10_000).await?;
        hook(&page, "__camera({ radius: 500 })").await;
        click(&page, &find(".filters button", Some("^Names$")), 30_000).await?;
        sleep(500).await;
        c.shot(&page, &format!("{thread}-town-tags")).await?;
        let s = stored(&page, SETTINGS).await;
        c.check(
            &format!("{who} settings: the two changed, the stored ones and the later build's key kept"),
            s["clock24h"] == now[0]
                && s["clock24h"] != was["clock24h"]
                && s["reducedMotion"] == now[1]
                && s["showFps"] == true
                && s["autosaveMinutes"] == 10
                && s["fromLater"]["a"] == 1,
            &s,
        );
        let t = stored(&page, TAGS).await;
        c.check(
            &format!("{who} tag filter: names hidden, the filter before and the later kind kept"),
            t["names"] == false && t["sale"] == false && t["farms"] == false && t["fromLater"] == false,
            &t,
        );

        // Exported from Load game: the file downloads.
        browser::key(&page, "Escape").await?;
        click(&page, &find("button", Some("^Load game$")), 10_000).await?;
        click(&page, &find("[data-save='Round trip'] button", Some("^Export")), 20_000).await?;
        let file = downloads.join("Round trip.json");
        let mut text = String::new();
        for _ in 0..100 {
            if let Ok(t) = std::fs::read_to_string(&file) {
                text = t;
                break;
            }
            sleep(200).await;
        }
        let kind = serde_json::from_str::<Value>(&text).unwrap_or_default()["kind"].clone();
        c.check(&format!("{who} the export downloads as a file ({})", file.display()), kind == "idyll-lives-save", &kind);

        // Reloaded: the game reads back what it wrote.
        browser::goto(&page, &url(base, thread)).await?;
        menu(&page).await?;
        let back = switches(&page, "Interface", &["24-hour clock", "Reduce motion"], false).await?;
        c.check(&format!("{who} reloaded: Settings show the changed settings"), back == now, json!([back, now]));
        Res::Ok(())
    }
    .await;
    let errors = browser::errors_since(&log, 0);
    if done.is_err() {
        let _ = c.shot(&page, &format!("{thread}-failed")).await;
        let buttons = eval(&page, "[...document.querySelectorAll('button,[role=dialog]')].map((b) => (b.getAttribute('aria-label') || b.textContent).trim().slice(0, 40))").await;
        println!("     on the page: {}", buttons.unwrap_or_default());
    }
    chrome.close_context(context).await;
    if let Some(e) = errors.filter(|_| done.is_err()) {
        println!("     the page said: {e}");
    }
    done
}

/// Both cases of two tabs in a thread mode; the error the game's next call gives after a newer version came.
async fn tabs(chrome: &Chrome, base: &str, thread: &str, c: &mut Checks) -> Res<String> {
    let who = format!("{thread:<6}");
    // (Load game opened from the menu, a save's Export pressed there if `export`: the words of its notice.)
    let load_game = |page: Page, export: bool| async move {
        menu(&page).await?;
        click(&page, &find("button", Some("^Load game$")), 20_000).await?;
        if export {
            click(&page, &find("[data-save] button", Some("^Export")), 20_000).await?;
        }
        sleep(1500).await;
        let notice = eval(&page, "[...document.querySelectorAll('.notice.bad')].map((n) => n.textContent.trim()).join(' ')").await?;
        browser::key(&page, "Escape").await?;
        Res::Ok(notice.as_str().unwrap_or_default().to_string())
    };

    // Blocked: an older tab holds version 1 and never lets go.
    let context = chrome.context().await?;
    let holder = chrome.page(Some(context.clone())).await?;
    browser::goto(&holder, &format!("{base}{PLAIN}")).await?;
    eval(&holder, "new Promise((done) => { const r = indexedDB.open('open-sims-wasm', 1); r.onupgradeneeded = () => r.result.createObjectStore('saves', { keyPath: 'id' }); r.onsuccess = () => { window.held = r.result; done(); }; })").await?;
    let page = chrome.page(Some(context.clone())).await?;
    browser::goto(&page, &url(base, thread)).await?;
    let blocked = load_game(page, false).await;
    chrome.close_context(context).await;
    let blocked = blocked?;
    c.check(
        &format!("{who} an older tab holding the saves blocks them, with the game's words"),
        blocked.contains(BLOCKED),
        &blocked,
    );

    // A newer version: the game's connection lets it through, and its next call fails.
    let context = chrome.context().await?;
    let page = chrome.page(Some(context.clone())).await?;
    browser::goto(&page, &url(base, thread)).await?;
    menu(&page).await?;
    browser::import_save(&page, &browser::village_save(&c.out), 60_000).await?;
    let listed = load_game(page.clone(), false).await;
    let other = chrome.page(Some(context.clone())).await?;
    browser::goto(&other, &format!("{base}{PLAIN}")).await?;
    let upgrade = eval(&other, "new Promise((done) => { let blocked = false; const r = indexedDB.open('open-sims-wasm', 3); r.onblocked = () => (blocked = true); r.onsuccess = () => { r.result.close(); done({ ok: true, blocked }); }; r.onerror = () => done({ ok: false, blocked }); setTimeout(() => done({ ok: false, blocked, late: true }), 5000); })").await?;
    // (The next call: the save's export reads it.)
    let next = load_game(page, true).await;
    chrome.close_context(context).await;
    c.check(
        &format!("{who} the saves list (the connection held)"),
        listed.as_ref().is_ok_and(String::is_empty),
        format!("{listed:?}"),
    );
    c.check(
        &format!("{who} another tab's newer version is not blocked"),
        upgrade["ok"] == true && upgrade["blocked"] == false,
        &upgrade,
    );
    let next = next?;
    println!("     {who} the next call: {next}");
    Ok(next)
}
