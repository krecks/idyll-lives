//! `webbench voices`: residents' speech end to end on the game (`/`, a bench build; the voice model under
//! `web/public/voice`: `cargo fetch-voice`). Resident voices and Subtitles switched on in Settings, the village save
//! Continued, the speech loaded in its worker; one of the household walked onto the lawn, the camera on them, says a
//! line (`__voices.say`): the clip on the voices' bus, their mouth through the line's shapes, the line in their speech
//! bubble, the bubble gone when the line ends. A line a check; non-zero exit when one fails.
//!
//!   --thread main  --headed  --port 5560 | --url <u>  --out <dir> (default bench-results/voices-<time>/)

use crate::browser::{self, Args, Res, click, find, sleep, wait};
use crate::e2e::{Checks, IN_GAME, hook, menu, session};
use chromiumoxide::page::Page;
use serde_json::{Value, json};
use std::collections::BTreeSet;

pub async fn main(args: Args) -> Res<()> {
    if !browser::root()
        .join("web/public/voice/supertonic-3")
        .exists()
    {
        return Err("no voice model under web/public/voice (cargo fetch-voice)".into());
    }
    let out = browser::out_dir(&args, "voices-");
    let server = browser::server(args.opt("url"), args.num("port", 5560.0) as u16, None).await?;
    let opt = browser::asset_server();
    let chrome = browser::launch(browser::Launch {
        headless: !args.has("headed"),
        throughput: false,
        profile: None,
        size: (1600, 900),
    })
    .await?;
    let page = chrome.page(None).await?;
    let mut checks = Checks::new(&out);
    let done = run(&args, &page, &server.url, &opt, &mut checks).await;
    chrome.close().await;
    done?;
    checks.end()
}

async fn run(args: &Args, page: &Page, base: &str, opt: &str, c: &mut Checks) -> Res<()> {
    browser::init(page, &browser::settings_script("")).await?;
    let log = browser::page_log(page, true).await?;
    let thread = if args.flag("thread", "worker") == "main" {
        "&thread=main"
    } else {
        ""
    };
    browser::goto(
        page,
        &format!("{base}/?{}{thread}", browser::opt_query(opt)),
    )
    .await?;
    menu(page).await?;
    let save = browser::village_save(&c.out);
    browser::import_save(page, &save, 180_000).await?;
    click(page, "document.querySelector('button.continue')", 60_000).await?;
    wait(page, IN_GAME, 180_000, 100).await?;

    // Settings over the game, as a player switches the voices on.
    browser::key(page, "Escape").await?;
    click(page, &find("button", Some("^Settings$")), 10_000).await?;
    click(page, &find("[role=tab]", Some("^Voices$")), 10_000).await?;
    for name in ["Resident voices", "Subtitles"] {
        let switch = find("[role=switch]", Some(&format!("^{name}$")));
        wait(page, &format!("!!({switch})"), 10_000, 100).await?;
        if browser::eval(page, &format!("({switch}).getAttribute('aria-checked')")).await?
            != json!("true")
        {
            click(page, &switch, 10_000).await?;
            sleep(300).await;
        }
    }
    let stored = browser::eval(
        page,
        "JSON.parse(localStorage.getItem('open-sims-wasm.settings') ?? '{}')",
    )
    .await?;
    c.check(
        "Resident voices and Subtitles switched on in Settings, stored",
        stored["voices"] == json!(true) && stored["subtitles"] == json!(true),
        &stored,
    );
    c.shot(page, "1-settings").await?;
    browser::key(page, "Escape").await?;
    click(page, &find("button", Some("^Resume$")), 10_000).await?;

    let voices = || async { session(page).await["voices"].clone() };
    let ready = wait(
        page,
        "(async () => (await window.__gameStats()).session?.voices?.services?.voice === 'Ready')()",
        120_000,
        500,
    )
    .await;
    c.check(
        "the speech loads in its worker",
        ready.is_ok(),
        voices().await["services"].clone(),
    );
    if ready.is_err() {
        return Ok(());
    }

    // One of the household out on the lawn (on the ground storey, their face clear of the house), walked there at speed 3.
    hook(page, "__controls.setStorey(0)").await;
    let home = hook(page, "__osw.home()").await;
    let spot = [
        home["x"].as_f64().unwrap_or(0.0) + 3.5,
        home["z"].as_f64().unwrap_or(0.0) + 3.5,
    ];
    let sims = hook(page, "__osw.sims()").await;
    let mine: Vec<Value> = sims
        .as_array()
        .into_iter()
        .flatten()
        .filter(|s| s["plot"] == home["id"] && s["away"].is_null())
        .cloned()
        .collect();
    for s in &mine {
        hook(
            page,
            &format!("__controls.walkTo({}, {}, {})", s["id"], spot[0], spot[1]),
        )
        .await;
    }
    browser::key(page, "3").await?;
    let ids: Vec<String> = mine.iter().map(|s| s["id"].to_string()).collect();
    let near = format!(
        "(async () => (await window.__osw.sims()).find((s) => [{}].includes(s.id) && s.pos && Math.hypot(s.pos[0] - {}, s.pos[1] - {}) < 2.5) ?? null)()",
        ids.join(","),
        spot[0],
        spot[1]
    );
    let who = wait(page, &near, 90_000, 500).await.unwrap_or(Value::Null);
    browser::key(page, "1").await?;
    let name = who["name"].as_str().unwrap_or("nobody").to_string();
    c.check(
        &format!("\"Walk here\": one of the household comes out onto the lawn ({name})"),
        !who.is_null(),
        json!(mine),
    );
    let Some(id) = who["id"].as_f64().or_else(|| mine.first()?["id"].as_f64()) else {
        return Ok(());
    };

    // The camera on them, close (their mouth's shapes move only while the face is drawn big enough).
    hook(page, &format!("__controls.follow({id})")).await;
    sleep(900).await;
    for _ in 0..10 {
        browser::cdp(
            page,
            "Input.dispatchMouseEvent",
            json!({ "type": "mouseWheel", "x": 800, "y": 450, "deltaX": 0, "deltaY": -400 }),
        )
        .await?;
        sleep(40).await;
    }
    sleep(1200).await;
    let spoken = voices().await["spoken"].as_f64().unwrap_or(0.0);
    let first = name.split(' ').next().unwrap_or("");
    let text = format!("Oh look, {first}, the apples by the fence are ripe at last.");
    hook(page, &format!("__voices.say({id}, {})", json!(text))).await;
    let (mut shapes, mut speaking, mut bubble) = (BTreeSet::new(), 0.0f64, false);
    let mut playing = false;
    for _ in 0..60 {
        let v = voices().await;
        for (row, seg) in v["mouths"]
            .as_array()
            .into_iter()
            .flatten()
            .zip(v["segments"].as_array().into_iter().flatten())
        {
            if row.as_f64() == Some(id) {
                playing = true;
                shapes.insert(seg.to_string());
            }
        }
        speaking = speaking.max(
            hook(page, "__osw.mix()").await["speaking"]
                .as_f64()
                .unwrap_or(0.0),
        );
        let o = session(page).await["overlays"].clone();
        let shown = o["bubbleTexts"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|t| t.as_str().is_some_and(|t| text.starts_with(t)));
        if !bubble && shown && o["bubblesOnScreen"].as_f64().unwrap_or(0.0) > 0.0 {
            bubble = true;
            sleep(450).await;
            c.shot(page, "2-subtitle").await?;
        }
        if playing && v["speaking"].as_f64() == Some(0.0) {
            break;
        }
        sleep(100).await;
    }
    let ended = wait(
        page,
        "(async () => (await window.__gameStats()).session?.voices?.speaking === 0)()",
        20_000,
        200,
    )
    .await
    .is_ok();
    sleep(2500).await;
    let after = session(page).await["overlays"].clone();
    let v = voices().await;
    c.check(
        &format!("{name} says a line: the clip on the voices' bus"),
        speaking > 0.0,
        json!({ "speaking": speaking, "voices": v }),
    );
    c.check(
        &format!(
            "lip-sync: their mouth goes through the line's shapes ({})",
            shapes.len()
        ),
        shapes.len() >= 3,
        json!(shapes),
    );
    c.check(
        "the subtitle: the line in their speech bubble while it plays",
        bubble,
        &after,
    );
    c.check(
        "the line ends, the bubble goes",
        ended && after["bubbleTexts"].as_array().is_none_or(Vec::is_empty),
        &after,
    );
    println!(
        "     lines spoken {} → {}; heard: {}",
        spoken, v["spoken"], v["heard"]
    );
    hook(page, "__controls.follow(null)").await;
    let bad: Vec<String> = log
        .lock()
        .expect("log")
        .iter()
        .filter(|l| {
            ["WebGPU:", "panicked", "pageerror"]
                .iter()
                .any(|p| l.contains(p))
        })
        .cloned()
        .collect();
    c.check(
        "no WebGPU message, panic or page error in the console",
        bad.is_empty(),
        bad.join(" | "),
    );
    Ok(())
}
