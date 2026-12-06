//! What the game keeps in the browser (RUST-PLAN.md 1.6, 6.3 §1-4), under the TS client's names, so both clients
//! read and write the same until the switch:
//!
//! - `Prefs`, the `localStorage` keys: the settings (`open-sims-wasm.settings`, settings.svelte.ts), the saved houses
//!   (`littlelives.blueprints`, blueprints.svelte.ts) and the town view's tag filters (`idyll.townTags`,
//!   townHud.svelte.ts). What this build does not know of a stored value is written back as it was (the TS
//!   client's `renderer`, a filter kind, a blueprint's field), so neither client loses the other's.
//! - `Saves`, the save slots in IndexedDB (saves.ts and session.ts's load and store): Continue's choice, a game's
//!   autosave slot, opening a save (the game it goes on as), setting aside one that cannot open, export and import.
//! - The menu's still (menuStill.ts), in Cache Storage.

use client_base::js;
use client_base::protocol_ui::SaveProblem;
use client_base::saves_rules::{self, SaveMeta, SaveRecord, SetAside};
use client_base::settings::{self, SETTINGS_VERSION, STORAGE_KEY, Settings};
use client_web::storage::{Heard, Local};
use client_web::worker::{Link, ToClient, ToShell};
use client_web::{cache, idb};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;

/// `__APP_VERSION__`: the marks a save gets carry it.
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

// ---- Settings ----

/// The settings as stored: the stored object with every setting this build has over it, and the version
/// (`JSON.stringify({ ...settings, settingsVersion })`, keeping what only another client knows).
pub fn settings_text(stored: Option<&str>, settings: &Settings) -> String {
    let mut out = match stored.and_then(|t| serde_json::from_str(t).ok()) {
        Some(Value::Object(m)) => m,
        _ => Map::new(),
    };
    if let Ok(Value::Object(known)) = serde_json::to_value(settings) {
        out.extend(known);
    }
    out.insert("settingsVersion".into(), SETTINGS_VERSION.into());
    js::stringify(&out)
}

// ---- Blueprints ----

pub const BLUEPRINTS_KEY: &str = "littlelives.blueprints";

/// A saved house (`SavedBlueprint`): `data` is the simulation's blueprint as it wrote it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedBlueprint {
    pub id: String,
    pub name: String,
    /// When it was saved (ISO).
    pub date: String,
    /// Size of the lot it was taken from (m), and what's in it.
    pub w: f64,
    pub d: f64,
    pub walls: f64,
    pub things: f64,
    /// Small JPEG data URL of the house, or null.
    pub thumbnail: Option<String>,
    pub data: String,
    /// Fields this build does not know, kept.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// The stored list as it is (`read()`: not a list, or not JSON, is none).
fn blueprint_values(stored: Option<&str>) -> Vec<Value> {
    match stored.map(serde_json::from_str::<Value>) {
        Some(Ok(Value::Array(list))) => list,
        _ => Vec::new(),
    }
}

/// The saved houses, newest first (an entry this build cannot read is not shown, and kept).
pub fn blueprints_of(stored: Option<&str>) -> Vec<SavedBlueprint> {
    blueprint_values(stored)
        .into_iter()
        .filter_map(|v| serde_json::from_value(v).ok())
        .collect()
}

/// The entry for the simulation's blueprint `data` (`addBlueprint`), its counts from sim-core's own type.
pub fn blueprint_entry(
    id: String,
    name: &str,
    date: String,
    data: &str,
    thumbnail: Option<String>,
) -> Result<SavedBlueprint, String> {
    use sim_core::command::EdgeKind;
    let bp: sim_core::blueprint::Blueprint =
        serde_json::from_str(data).map_err(|e| e.to_string())?;
    let walls = bp
        .edges
        .iter()
        .filter(|e| matches!(e.kind, EdgeKind::Wall | EdgeKind::Door | EdgeKind::Window))
        .count();
    Ok(SavedBlueprint {
        id,
        name: name.to_string(),
        date,
        w: bp.w.into(),
        d: bp.d.into(),
        walls: walls as f64,
        things: bp.objects.len() as f64,
        thumbnail,
        data: data.to_string(),
        extra: Map::new(),
    })
}

/// A blueprint of the simulation's `data` to keep (`addBlueprint`'s entry): a new id, saved now.
pub fn new_blueprint(
    name: &str,
    data: &str,
    thumbnail: Option<String>,
) -> Result<SavedBlueprint, String> {
    let now = js_sys::Date::now();
    // `bp-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 6)}`
    let four = (js_sys::Math::random() * 36f64.powi(4)) as u64 + 36u64.pow(4);
    let id = format!(
        "bp-{}-{}",
        js::to_radix(now as u64, 36),
        &js::to_radix(four, 36)[1..]
    );
    let date = js_sys::Date::new_0()
        .to_iso_string()
        .as_string()
        .unwrap_or_default();
    blueprint_entry(id, name, date, data, thumbnail)
}

/// The list with `entry` first, and the same without its picture (what is written if that does not fit). Onto the
/// list as stored, not as read earlier: one saved in another tab since is kept.
pub fn blueprints_with(stored: Option<&str>, entry: &SavedBlueprint) -> (String, String) {
    let list = blueprint_values(stored);
    let with = |e: &SavedBlueprint| {
        let mut all = vec![serde_json::to_value(e).expect("plain JSON")];
        all.extend(list.iter().cloned());
        js::stringify(&all)
    };
    let bare = SavedBlueprint {
        thumbnail: None,
        ..entry.clone()
    };
    (with(entry), with(&bare))
}

/// The list without the entry `id`.
pub fn blueprints_without(stored: Option<&str>, id: &str) -> String {
    let list: Vec<Value> = blueprint_values(stored)
        .into_iter()
        .filter(|v| v.get("id").and_then(Value::as_str) != Some(id))
        .collect();
    js::stringify(&list)
}

// ---- The town view's tag filters ----

pub const TAGS_KEY: &str = "idyll.townTags";
/// The tag kinds (`TagKind`), every one shown unless the player hid it.
pub const TAG_KINDS: [&str; 5] = ["household", "people", "places", "sale", "names"];

/// `{ ...ALL, ...saved }`: every kind on, then what was stored (kinds this build does not know kept).
pub fn tags_of(stored: Option<&str>) -> Map<String, Value> {
    let mut filters: Map<String, Value> = TAG_KINDS
        .iter()
        .map(|k| (k.to_string(), Value::Bool(true)))
        .collect();
    if let Some(Ok(Value::Object(saved))) = stored.map(serde_json::from_str::<Value>) {
        filters.extend(saved);
    }
    filters
}

/// A value as JavaScript's `if` reads it.
fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0 && !f.is_nan()),
        Value::String(s) => !s.is_empty(),
        _ => true,
    }
}

// ---- Prefs ----

/// The game's `localStorage` keys, read from the client's copy and written through the shell.
pub struct Prefs {
    pub local: Local,
    pub settings: Settings,
    /// Settings changes are kept (not a bench page's alone: `unsavedSettings`).
    keep_settings: bool,
    tags: Map<String, Value>,
}

impl Prefs {
    pub fn new(local: Local) -> Prefs {
        let settings = settings::load(local.get(STORAGE_KEY));
        let tags = tags_of(local.get(TAGS_KEY));
        Prefs {
            local,
            settings,
            keep_settings: true,
            tags,
        }
    }

    /// From now on settings changes apply to this page only (a bench page's).
    pub fn page_only(&mut self) {
        self.keep_settings = false;
    }

    /// New settings (the Settings screens'): kept, with what another client stored beside them.
    pub fn set_settings(&mut self, s: Settings) {
        if s == self.settings {
            return;
        }
        if self.keep_settings {
            let text = settings_text(self.local.get(STORAGE_KEY), &s);
            self.local.set(STORAGE_KEY, text);
        }
        self.settings = s;
    }

    /// A storage message from the shell. Another tab's settings are taken here too, or this tab's next write would
    /// undo them; a refused write is told (the settings and filters hold for this session all the same).
    pub fn heard(&mut self, message: &ToClient) -> Option<Heard> {
        let heard = self.local.heard(message)?;
        if let Heard::Changed(key) = &heard
            && self.keep_settings
            && key.as_deref().is_none_or(|k| k == STORAGE_KEY)
        {
            self.settings = settings::load(self.local.get(STORAGE_KEY));
        }
        Some(heard)
    }

    pub fn blueprints(&self) -> Vec<SavedBlueprint> {
        blueprints_of(self.local.get(BLUEPRINTS_KEY))
    }

    /// Keeps a blueprint (newest first), without its picture if that is what does not fit. A refusal of both comes
    /// back as `Heard::Refused(BLUEPRINTS_KEY)`.
    pub fn add_blueprint(&mut self, entry: &SavedBlueprint) {
        let (with, bare) = blueprints_with(self.local.get(BLUEPRINTS_KEY), entry);
        self.local.set_or(BLUEPRINTS_KEY, with, bare);
    }

    pub fn remove_blueprint(&mut self, id: &str) {
        let list = blueprints_without(self.local.get(BLUEPRINTS_KEY), id);
        self.local.set(BLUEPRINTS_KEY, list);
    }

    /// Whether the town view shows the tags of `kind`.
    pub fn tag_shown(&self, kind: &str) -> bool {
        self.tags.get(kind).is_none_or(truthy)
    }

    /// Shows or hides a kind of tags (kept; storage full or off: the filter holds for this session).
    pub fn toggle_tag(&mut self, kind: &str) {
        let shown = self.tag_shown(kind);
        self.tags.insert(kind.to_string(), Value::Bool(!shown));
        self.local.set(TAGS_KEY, js::stringify(&self.tags));
    }
}

// ---- Saves ----

/// A save opened to play (session.ts's load): the record and the game it goes on as.
pub struct Opened {
    pub record: SaveRecord,
    pub game: String,
}

/// `crypto.randomUUID()`.
pub fn uuid() -> String {
    let crypto = js_sys::Reflect::get(&js_sys::global(), &"crypto".into()).unwrap_or_default();
    js_sys::Reflect::get(&crypto, &"randomUUID".into())
        .ok()
        .and_then(|f| f.dyn_into::<js_sys::Function>().ok())
        .and_then(|f| f.call0(&crypto).ok())
        .and_then(|id| id.as_string())
        .unwrap_or_else(|| format!("{:016x}", (js_sys::Math::random() * 2f64.powi(53)) as u64))
}
use wasm_bindgen::JsCast;

/// The save slots: shared by whoever keeps a copy (the menus, the session).
#[derive(Clone, Default)]
pub struct Saves {
    link: Option<Link>,
    /// Saves found this session to be unloadable: not offered to Continue again.
    refused: Rc<RefCell<HashSet<String>>>,
    /// Bumped whenever saves were written, removed or set aside (`onSavesChanged`): the menus list again.
    pub changed: Rc<Cell<u32>>,
    asked_to_keep: Rc<Cell<bool>>,
}

impl Saves {
    pub fn new(link: Option<Link>) -> Saves {
        Saves {
            link,
            ..Saves::default()
        }
    }

    fn changed(&self) {
        self.changed.set(self.changed.get() + 1);
    }

    /// Newest first, without the game data.
    pub async fn list(&self) -> Result<Vec<SaveMeta>, String> {
        idb::list().await
    }

    pub async fn read(&self, id: &str) -> Result<Option<SaveRecord>, String> {
        idb::read(id).await
    }

    pub async fn write(&self, record: &SaveRecord) -> Result<(), String> {
        // Ask the browser once to keep the saves when it runs short of space.
        if let Some(link) = &self.link
            && !self.asked_to_keep.replace(true)
        {
            link.to_shell(&ToShell::Persist);
        }
        idb::write(record).await?;
        self.refused.borrow_mut().remove(&record.meta.id);
        self.changed();
        Ok(())
    }

    pub async fn delete(&self, id: &str) -> Result<(), String> {
        idb::delete(id).await?;
        self.changed();
        Ok(())
    }

    /// Whether Continue may offer the save.
    pub fn playable(&self, save: &SaveMeta) -> bool {
        saves_rules::playable(save, &self.refused.borrow(), APP_VERSION)
    }

    /// The newest save Continue can open (none when the saves cannot be read).
    pub async fn latest(&self) -> Option<SaveMeta> {
        let saves = self.list().await.ok()?;
        saves_rules::latest_save(&saves, &self.refused.borrow(), APP_VERSION).cloned()
    }

    /// The slot and the name of the game's next autosave (the older of its two).
    pub async fn autosave_slot(
        &self,
        game: &str,
        household: &str,
    ) -> Result<(String, String), String> {
        let id = saves_rules::next_autosave_id(game, &self.list().await?);
        Ok((id, format!("{household} \u{b7} Autosave")))
    }

    /// The save `id` to play: an older one of its game goes on as a new game, so its autosaves do not overwrite the
    /// newer ones. (The list unread, it goes on as its own game: it opens all the same.)
    pub async fn open(&self, id: &str) -> Result<Opened, String> {
        let record = self.read(id).await?.ok_or("That save no longer exists.")?;
        let game = match self.list().await {
            Ok(saves) => saves_rules::game_on_loading(&record.meta, &saves, &mut uuid),
            Err(_) => record
                .meta
                .game
                .clone()
                .unwrap_or_else(|| record.meta.id.clone()),
        };
        Ok(Opened { record, game })
    }

    /// Sets aside a save the simulation refused: kept and marked (too new, failed) or removed. The notice to show.
    pub async fn refuse(&self, save: &SaveMeta, problem: SaveProblem) -> String {
        let (action, notice) =
            saves_rules::refuse_save(&mut self.refused.borrow_mut(), save, problem, APP_VERSION);
        let done = match action {
            SetAside::Mark(meta) => idb::put_meta(&meta).await,
            SetAside::Delete(id) => idb::delete(&id).await,
        };
        if let Err(err) = done {
            web_sys::console::warn_1(
                &format!("[saves] could not set aside an unloadable save: {err}").into(),
            );
        }
        self.changed();
        notice
    }

    /// A save that opened: offered to Continue again (its marks cleared).
    pub async fn opened(&self, save: &SaveMeta) {
        self.refused.borrow_mut().remove(&save.id);
        if let Err(err) = idb::clear_marks(&save.id).await {
            web_sys::console::warn_1(
                &format!("[saves] could not clear a save's failed mark: {err}").into(),
            );
        }
        self.changed();
    }

    /// The save as a file for the player to keep (the shell downloads it).
    pub async fn export(&self, id: &str) -> Result<(), String> {
        let record = self.read(id).await?.ok_or("That save no longer exists.")?;
        let (name, text) = saves_rules::export_save(&record);
        if let Some(link) = &self.link {
            link.to_shell(&ToShell::Download { name, text });
        }
        Ok(())
    }

    /// A save file read into a new slot; `None` if it is not one. Whether the game can open it is the simulation's
    /// to say before this (`checkSave`).
    pub fn parse_file(&self, text: &str) -> Option<SaveRecord> {
        saves_rules::parse_save_file(text, &mut uuid, js_sys::Date::now())
    }
}

// ---- The menu's still ----

const STILL_PREFIX: &str = "littlelives-menu-still-";
/// Bumped if what is kept stops matching the code that reads it.
const STILL_CACHE: &str = "littlelives-menu-still-v1";
/// The town's name, with the picture.
const STILL_NAME: &str = "X-Town-Name";

/// `encodeURIComponent`.
pub fn encode_uri_component(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// `decodeURIComponent`; `None` where it throws (a broken escape, not UTF-8).
pub fn decode_uri_component(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = std::str::from_utf8(bytes.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// The picture and name an entry holds (`readStill`), or `None`: not a picture, no name, empty (not one of ours).
pub fn read_still(
    content_type: Option<&str>,
    name: Option<&str>,
    picture: Vec<u8>,
) -> Option<(Vec<u8>, String)> {
    let name = name?;
    if !content_type.unwrap_or("").starts_with("image/") || picture.is_empty() {
        return None;
    }
    Some((picture, decode_uri_component(name)?))
}

/// The entry's address: one of its own (Cache Storage needs one; nothing is fetched from it).
fn still_entry(page: &str) -> String {
    let origin = page
        .split_once("://")
        .map(|(scheme, rest)| format!("{scheme}://{}", rest.split('/').next().unwrap_or("")))
        .unwrap_or_else(|| "https://idyll.invalid".into());
    format!("{origin}/menu-still.jpg")
}

/// Keeps `picture` (its type, `image/jpeg` if none) of the town `name` for the menu, this visit's later ones and the
/// next.
pub async fn keep_still(page: &str, picture: &[u8], kind: &str, name: &str) {
    let Some(cache) = cache::open(STILL_PREFIX, STILL_CACHE).await else {
        return;
    };
    let kind = if kind.is_empty() { "image/jpeg" } else { kind };
    let headers = [
        ("Content-Type", kind),
        (STILL_NAME, &encode_uri_component(name)),
    ];
    if let Err(err) = cache::put(&cache, &still_entry(page), picture, &headers).await {
        web_sys::console::warn_1(&format!("[menu] could not keep its picture: {err}").into());
    }
}

/// The still kept from the last world made: its bytes and its town's name; `None` (none yet, or not readable).
pub async fn load_still(page: &str) -> Option<(Vec<u8>, String)> {
    let cache = cache::open(STILL_PREFIX, STILL_CACHE).await?;
    let (headers, bytes) =
        cache::get(&cache, &still_entry(page), &["Content-Type", STILL_NAME]).await?;
    read_still(headers[0].as_deref(), headers[1].as_deref(), bytes)
}

/// What 0.8's menu kept of its showcase town (a 7 MB cache and its seed): gone, once.
pub async fn forget_showcase(local: &mut Local) {
    local.remove("littlelives.showcase");
    cache::delete_all("littlelives-showcase-").await;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `JSON.stringify({ ...DEFAULT_SETTINGS, settingsVersion: SETTINGS_VERSION })` of the TS client
    /// (`cd web && bun -e`), its `renderer` kept as stored.
    const TS_DEFAULTS: &str = include_str!("persist_ts_defaults.json");

    #[test]
    fn settings_keep_what_another_client_stored() {
        let ts: Value = serde_json::from_str(TS_DEFAULTS).unwrap();
        // The defaults written over the TS's own text: the same object, its `renderer` too.
        let written = settings_text(Some(TS_DEFAULTS), &settings::DEFAULT_SETTINGS);
        assert_eq!(serde_json::from_str::<Value>(&written).unwrap(), ts);
        // Over nothing: the same less `renderer`.
        let mut bare = ts.as_object().unwrap().clone();
        bare.remove("renderer");
        let alone: Value =
            serde_json::from_str(&settings_text(None, &settings::DEFAULT_SETTINGS)).unwrap();
        assert_eq!(alone, Value::Object(bare));
        // A changed setting, the TS's WebGL2 switch and a key of a later build survive, and read back.
        let stored = r#"{"renderer":"webgl","later":{"a":1},"clock24h":false,"settingsVersion":3}"#;
        let mut s = settings::load(Some(stored));
        s.clock24h = true;
        s.fps_cap = 0.0;
        let text = settings_text(Some(stored), &s);
        let v: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(v["renderer"], "webgl");
        assert_eq!(v["later"], serde_json::json!({ "a": 1 }));
        assert_eq!(v["settingsVersion"], 3);
        assert_eq!(settings::load(Some(&text)), s);
        // Numbers as JavaScript writes them.
        assert!(
            text.contains(r#""fpsCap":0,"#) && text.contains(r#""resolution":1080,"#),
            "{text}"
        );
    }

    #[test]
    fn prefs_follow_other_tabs_and_bench_pages_keep_nothing() {
        let mut p = Prefs::new(Local::new(vec![], None));
        let mut s = p.settings.clone();
        s.show_fps = true;
        p.set_settings(s.clone());
        assert!(
            p.local
                .get(STORAGE_KEY)
                .unwrap()
                .contains(r#""showFps":true"#)
        );
        let other = settings_text(
            None,
            &Settings {
                ui_scale: 1.5,
                ..s.clone()
            },
        );
        p.heard(&ToClient::Storage {
            key: Some(STORAGE_KEY.into()),
            value: Some(other),
        });
        assert_eq!(p.settings.ui_scale, 1.5);
        let mut bench = Prefs::new(Local::new(vec![], None));
        bench.page_only();
        bench.set_settings(s);
        assert_eq!(bench.local.get(STORAGE_KEY), None);
        assert!(bench.settings.show_fps);
    }

    const BLUEPRINT: &str = r#"{"w":12,"d":10,"edges":[{"axis":"h","x":1,"z":1,"kind":"wall"},{"axis":"h","x":2,"z":1,"kind":"door"},{"axis":"v","x":1,"z":2,"kind":"window"},{"axis":"v","x":1,"z":3,"kind":"fence"}],"floors":[],"objects":[{"def":"bed","x":2,"z":2,"rot":0}]}"#;

    #[test]
    fn blueprints_count_and_keep_other_entries() {
        let e = blueprint_entry(
            "bp-1".into(),
            "Home",
            "2026-11-30T10:00:00.000Z".into(),
            BLUEPRINT,
            Some("data:image/jpeg;base64,AA".into()),
        )
        .unwrap();
        assert_eq!((e.w, e.d, e.walls, e.things), (12.0, 10.0, 3.0, 1.0));
        let other = r#"[{"id":"bp-0","name":"Old","date":"x","w":8,"d":8,"walls":4,"things":0,"thumbnail":null,"data":"{}","fromTs":[1,2]},5]"#;
        let (with, bare) = blueprints_with(Some(other), &e);
        let list: Vec<Value> = serde_json::from_str(&with).unwrap();
        assert_eq!(list.len(), 3);
        assert_eq!(list[0]["walls"], 3);
        assert_eq!(list[1]["fromTs"], serde_json::json!([1, 2]));
        assert_eq!(list[2], 5);
        let bare: Vec<Value> = serde_json::from_str(&bare).unwrap();
        assert_eq!(bare[0]["thumbnail"], Value::Null);
        // The view: entries it can read, the unknown field with them.
        let shown = blueprints_of(Some(&with));
        assert_eq!(shown.len(), 2);
        assert_eq!(shown[1].extra["fromTs"], serde_json::json!([1, 2]));
        let without: Vec<Value> =
            serde_json::from_str(&blueprints_without(Some(&with), "bp-1")).unwrap();
        assert_eq!(without.len(), 2);
        assert_eq!(blueprints_of(Some("not json")), vec![]);
        assert!(blueprint_entry("x".into(), "n", "d".into(), "{", None).is_err());
    }

    #[test]
    fn tag_filters_keep_unknown_kinds() {
        let mut p = Prefs::new(Local::new(
            vec![(TAGS_KEY.into(), r#"{"sale":false,"farms":false}"#.into())],
            None,
        ));
        assert!(p.tag_shown("people") && !p.tag_shown("sale") && !p.tag_shown("farms"));
        p.toggle_tag("names");
        let v: Value = serde_json::from_str(p.local.get(TAGS_KEY).unwrap()).unwrap();
        assert_eq!(
            v,
            serde_json::json!({ "household": true, "people": true, "places": true, "sale": false,
            "names": false, "farms": false })
        );
        assert_eq!(tags_of(Some("null")).len(), 5);
        assert_eq!(tags_of(Some("{")).len(), 5);
    }

    // menuStill.test.ts: the entry's name and picture read back; an entry without a name, not a picture, or empty
    // is none of ours.
    #[test]
    fn the_menus_still_reads_back() {
        let picture = vec![0xff, 0xd8, 0xff, 0xe0, 1, 2, 3];
        let name = "Ålby-on-Sea · Nord";
        let header = encode_uri_component(name);
        assert_eq!(header, "%C3%85lby-on-Sea%20%C2%B7%20Nord");
        let back = read_still(Some("image/jpeg"), Some(&header), picture.clone()).unwrap();
        assert_eq!(back, (picture.clone(), name.to_string()));
        assert_eq!(read_still(Some("image/jpeg"), None, picture.clone()), None);
        assert_eq!(
            read_still(Some("application/json"), Some("Elmview"), b"{}".to_vec()),
            None
        );
        assert_eq!(
            read_still(Some("image/jpeg"), Some("Elmview"), Vec::new()),
            None
        );
        assert_eq!(decode_uri_component("%E0%A4%A"), None);
        assert_eq!(
            still_entry("http://localhost:5391/rs/?probe=persist"),
            "http://localhost:5391/menu-still.jpg"
        );
    }
}
