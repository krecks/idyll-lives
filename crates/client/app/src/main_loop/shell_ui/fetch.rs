//! What the shell fetches: the game data of a New game, the browser's own functions and a save's check.

use super::*;

/// What New games' towns are made with and the town worker they are made in, once loaded: kept for the page (a
/// dropped `Jobs` leaves its idle timer to fire into a dropped closure).
pub(super) type NewData = Rc<RefCell<Option<Rc<(GameData, TownJobs)>>>>;

/// How long the stream pill stays once the plan is in (ms).
pub(super) const STREAM_HIDE_MS: f64 = 4000.0;

/// Every game's files, as the lot downloads them (a model's compressed
/// copy, a map's GPU-ready one: `lot_view::Fetched`), streamed in the background.
pub(super) async fn stream_game_data(
    stream: &Stream,
    url: &str,
    assets: &str,
) -> Result<(), String> {
    let content = client_base::content_index::Content::new(&lot_view::content(url).await?)
        .map_err(|e| e.to_string())?;
    let (registry, _) = bundle::load_registry(&format!("{assets}/manifest.json"), &[]).await?;
    let fetched = lot_view::Fetched::load(url).await?;
    let build = bundle::build();
    let none = client_base::assets_registry::Optimized::default();
    let files = client_logic::stream_plan::Files {
        build: &build,
        optimized: &none,
    };
    let urls: Vec<String> = client_logic::stream_plan::game_data_urls(files, &content, &registry)
        .iter()
        .map(|u| fetched.file(&build.without_build(u)).to_string())
        .collect();
    stream.stream_game_data(&urls);
    Ok(())
}

/// `new_game_data`, loaded once into `kept`.
pub(super) async fn kept_data(
    kept: &NewData,
    url: &str,
    files: &Object,
    assets: &str,
) -> Result<Rc<(GameData, TownJobs)>, String> {
    if let Some(d) = kept.borrow().clone() {
        return Ok(d);
    }
    let made = Rc::new(new_game_data(url, files, assets).await?);
    Ok(kept.borrow_mut().get_or_insert(made).clone())
}

/// What a New game's town is made with, and the town worker it is made in.
async fn new_game_data(
    url: &str,
    files: &Object,
    assets: &str,
) -> Result<(GameData, TownJobs), String> {
    let json = lot_view::content(url).await?;
    let content = client_base::content_index::Content::new(&json).map_err(|e| e.to_string())?;
    let houses = lot_view::text(&lot_view::at(url, "../content/houses.json")?).await?;
    let housegen = lot_view::text(&lot_view::at(url, "../content/housegen.json")?).await?;
    let templates = client_game::jobs::templates_of(&content, &houses, &housegen)?;
    let manifest = lot_view::text(&format!("{assets}/manifest.json")).await?;
    let manifest: serde_json::Value = serde_json::from_str(&manifest).map_err(|e| e.to_string())?;
    let script = worker::get(files, "job-worker.js")
        .as_string()
        .ok_or("no town worker")?;
    let jobs = client_web::jobs::Jobs::web(&script, Some(&json), client_web::jobs::IDLE_MS);
    let data = GameData {
        content,
        palettes: host::palettes_of(&manifest),
        templates,
    };
    Ok((data, TownJobs::new(jobs, &houses, &housegen)))
}

/// The global's `name` as a function.
fn global_fn(name: &str) -> Result<Function, JsValue> {
    Reflect::get(&js_sys::global(), &name.into())?.dyn_into()
}

/// `bytes` decoded by the browser (`createImageBitmap`).
pub(super) async fn decode(blob: JsValue) -> Result<JsValue, JsValue> {
    let made: Promise = global_fn("createImageBitmap")?
        .call1(&JsValue::NULL, &blob)?
        .dyn_into()?;
    JsFuture::from(made).await
}

pub(super) fn blob(bytes: &[u8]) -> Result<JsValue, JsValue> {
    let parts = Array::of1(&js_sys::Uint8Array::from(bytes));
    Reflect::construct(&global_fn("Blob")?, &Array::of1(&parts))
}

/// A data URL's picture (a save's thumbnail).
pub(super) async fn decode_url(url: &str) -> Result<JsValue, JsValue> {
    let got: Promise = global_fn("fetch")?
        .call1(&JsValue::NULL, &url.into())?
        .dyn_into()?;
    let response = JsFuture::from(got).await?;
    let read: Function = Reflect::get(&response, &"blob".into())?.dyn_into()?;
    let blob = JsFuture::from(read.call0(&response)?.dyn_into::<Promise>()?).await?;
    decode(blob).await
}

/// A day as the page's locale writes it.
pub(super) fn locale_date(at: f64) -> String {
    js_sys::Date::new(&at.into())
        .to_locale_date_string("default", &JsValue::UNDEFINED)
        .into()
}

/// Whether `content` opens `save`, asked of a sim worker of its own (the page's one
/// may be playing): the problem it finds, or None.
pub(super) async fn check_save(
    files: &Object,
    content: &str,
    save: &str,
) -> Result<Option<SaveProblem>, String> {
    let file = |name: &str| {
        worker::get(files, name)
            .as_string()
            .ok_or(format!("no file {name}"))
    };
    let module = JsFuture::from(worker::compile(&file("sim.wasm")?))
        .await
        .map_err(|e| format!("{e:?}"))?;
    let channel = web_sys::MessageChannel::new().map_err(|e| format!("{e:?}"))?;
    let start = Object::new();
    worker::set(&start, "module", &module);
    worker::set(&start, "client", &channel.port1());
    let sim = worker::spawn(
        &file("sim-worker.js")?,
        &start,
        &Array::of1(&channel.port1()),
    )
    .map_err(|e| format!("{e:?}"))?;
    let port = channel.port2();
    let answer = Promise::new(&mut |resolve, _| {
        let on = Closure::once_into_js(move |event: web_sys::MessageEvent| {
            let _ = resolve.call1(&JsValue::NULL, &event.data());
        });
        port.set_onmessage(Some(on.unchecked_ref()));
    });
    let message = client_base::protocol_worker::ToWorker::<serde_json::Value>::Check;
    let parts = [
        client_web::sab::bytes(content.as_bytes()).into(),
        client_web::sab::bytes(save.as_bytes()).into(),
    ];
    client_web::sab::post(
        &port,
        client_base::js::stringify(&message).as_bytes(),
        &parts,
    )
    .map_err(|e| format!("{e:?}"))?;
    let data = JsFuture::from(answer).await.map_err(|e| format!("{e:?}"));
    sim.terminate();
    let (json, _) = client_web::sab::open(&data?).ok_or("an answer of another kind")?;
    match serde_json::from_slice::<FromWorker>(&json).map_err(|e| e.to_string())? {
        FromWorker::Checked { problem, .. } => Ok(problem),
        FromWorker::Error { message, .. } => Err(message),
        _ => Err("an answer of another kind".into()),
    }
}
