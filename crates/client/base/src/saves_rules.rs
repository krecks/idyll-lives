//! Save slots: the rules without the database: a port of web/src/persistence/saves.ts:9-52,98-100,169-296 (W0-023).

use crate::js;
use crate::protocol_ui::SaveProblem;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

/// The slot's details (no game data).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveMeta {
    pub id: String,
    /// Player-facing slot name.
    pub name: String,
    pub household: String,
    pub members: Vec<String>,
    pub day: f64,
    pub minute: f64,
    pub saved_at: f64,
    /// Small JPEG data URL, if one could be captured.
    pub thumbnail: Option<String>,
    pub autosave: bool,
    /// The game the save belongs to: made at New game and carried through loading and saving
    /// (its autosaves rotate together). Saves from before there were games are each their own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game: Option<String>,
    /// This version of the game (`__APP_VERSION__`) found the save to be from a newer one: kept, not offered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub too_new_for: Option<String>,
    /// This version of the game failed while loading the save: kept (it can be exported), not offered to Continue; Load game can try it again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed_in: Option<String>,
}

/// A whole slot: its details, then the simulation's own save format in `data`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SaveRecord {
    #[serde(flatten)]
    pub meta: SaveMeta,
    pub data: String,
}

/// A save the game can't open: `message` says so in plain words (and whether it was kept).
#[derive(Clone, Debug, PartialEq)]
pub struct UnloadableSave {
    pub save_id: String,
    pub problem: SaveProblem,
    pub message: String,
}

impl UnloadableSave {
    pub fn new(save_id: &str, problem: SaveProblem, message: &str) -> Self {
        UnloadableSave {
            save_id: save_id.to_string(),
            problem,
            message: message.to_string(),
        }
    }
}

impl std::fmt::Display for UnloadableSave {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for UnloadableSave {}

/// Legacy key from the project's old name; kept so saves survive.
pub const DB_NAME: &str = "open-sims-wasm";
/// 1: whole records in `saves`; 2: their details also in `meta`.
pub const DB_VERSION: u32 = 2;
pub const STORE: &str = "saves";
pub const META: &str = "meta";

/// A record's details (its `data` dropped).
pub fn meta_of(record: &SaveRecord) -> SaveMeta {
    record.meta.clone()
}

/// Whether Continue may offer the save (it isn't known to be unloadable).
pub fn playable(save: &SaveMeta, refused: &HashSet<String>, app_version: &str) -> bool {
    !refused.contains(&save.id)
        && save.too_new_for.as_deref() != Some(app_version)
        && save.failed_in.as_deref() != Some(app_version)
}

/// The newest save Continue can open (`saves` newest first, as `listSaves` gives them).
pub fn latest_save<'a>(
    saves: &'a [SaveMeta],
    refused: &HashSet<String>,
    app_version: &str,
) -> Option<&'a SaveMeta> {
    saves.iter().find(|s| playable(s, refused, app_version))
}

/// Each game keeps its two newest autosaves: the slot to write next (among `saves`) is the empty or the older one.
pub fn next_autosave_id(game: &str, saves: &[SaveMeta]) -> String {
    let slots: Vec<String> = (0..2).map(|i| format!("autosave:{game}:{i}")).collect();
    let saved_at: HashMap<&str, f64> = saves.iter().map(|s| (s.id.as_str(), s.saved_at)).collect();
    let at = |id: &String| saved_at.get(id.as_str()).copied().unwrap_or(0.0);
    let mut best = &slots[0];
    for b in &slots[1..] {
        if at(b) < at(best) {
            best = b;
        }
    }
    best.clone()
}

/// The game a loaded save goes on as: its own, unless another of `saves` in that game is newer (an
/// older save loaded, or the older autosave); then a new one, so its autosaves don't overwrite those.
pub fn game_on_loading(
    save: &SaveMeta,
    saves: &[SaveMeta],
    new_id: &mut dyn FnMut() -> String,
) -> String {
    let game = |s: &SaveMeta| s.game.clone().unwrap_or_else(|| s.id.clone());
    if saves
        .iter()
        .any(|s| game(s) == game(save) && s.saved_at > save.saved_at)
    {
        new_id()
    } else {
        game(save)
    }
}

/// What `refuse_save` has the database do with the save.
#[derive(Clone, Debug, PartialEq)]
pub enum SetAside {
    /// Put these details (with the mark) in the `meta` store.
    Mark(SaveMeta),
    /// Delete the save.
    Delete(String),
}

/// Sets aside a save the game couldn't open: one from a newer version, or one the simulation failed
/// to load, is kept (and no longer offered by this version); a too old or damaged one is removed.
/// Adds the id to `refused`; returns what to write and the notice for players.
pub fn refuse_save(
    refused: &mut HashSet<String>,
    save: &SaveMeta,
    problem: SaveProblem,
    app_version: &str,
) -> (SetAside, String) {
    refused.insert(save.id.clone());
    let action = match kept_as(problem) {
        Some(mark) => {
            let mut meta = save.clone();
            match mark {
                Mark::TooNewFor => meta.too_new_for = Some(app_version.to_string()),
                Mark::FailedIn => meta.failed_in = Some(app_version.to_string()),
            }
            SetAside::Mark(meta)
        }
        None => SetAside::Delete(save.id.clone()),
    };
    (action, problem_notice(problem, &save.name))
}

/// A save that opened (one set aside earlier tried again from Load game): the details to write back
/// without their marks; None when the stored details are missing or had no mark (nothing to write).
pub fn opened_meta(stored: Option<&SaveMeta>) -> Option<SaveMeta> {
    let stored = stored?;
    if stored.too_new_for.is_none() && stored.failed_in.is_none() {
        return None;
    }
    let mut meta = stored.clone();
    meta.too_new_for = None;
    meta.failed_in = None;
    Some(meta)
}

/// The mark an unloadable save gets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    TooNewFor,
    FailedIn,
}

/// How an unloadable save is kept (the mark it gets); None: it's removed (too old, or damaged).
pub fn kept_as(problem: SaveProblem) -> Option<Mark> {
    match problem {
        SaveProblem::TooNew => Some(Mark::TooNewFor),
        SaveProblem::Failed => Some(Mark::FailedIn),
        _ => None,
    }
}

/// What's wrong with an unloadable save, and whether it was kept or removed.
pub fn problem_notice(problem: SaveProblem, name: &str) -> String {
    let fate = if problem == SaveProblem::Failed {
        "It's been kept: you can try it again or export it from Load game."
    } else if kept_as(problem).is_some() {
        "It's been kept."
    } else {
        "It was removed."
    };
    format!("{} {}", import_problem_text(problem, Some(name)), fate)
}

/// What's wrong with a save file someone tried to import (or the save `name`; empty counts as none, as in JS).
pub fn import_problem_text(problem: SaveProblem, name: Option<&str>) -> String {
    let name = name.filter(|n| !n.is_empty());
    let save = match name {
        Some(n) => format!("\u{201c}{n}\u{201d}"),
        None => "this save".to_string(),
    };
    let cap = match name {
        Some(_) => save.clone(),
        None => "This save".to_string(),
    };
    match problem {
        SaveProblem::TooNew => {
            format!("{cap} is from a newer version of Idyll Lives, so this version can't open it.")
        }
        SaveProblem::TooOld => format!("{cap} is from a version of Idyll Lives too old to open."),
        SaveProblem::Failed => format!("This version of Idyll Lives couldn't open {save}."),
        SaveProblem::Corrupt => format!("{cap} is damaged and can't be opened."),
    }
}

/// Marks an exported save file (and its format).
pub const FILE_KIND: &str = "idyll-lives-save";

#[derive(Serialize)]
struct SaveFile<'a> {
    kind: &'static str,
    format: u32,
    #[serde(flatten)]
    record: &'a SaveRecord,
}

/// A save as a file to keep elsewhere: the whole record, as JSON. Returns (file name, text).
/// The name keeps letters, digits, space and `._-`; `char::is_alphanumeric` is a little wider than `\p{L}\p{N}`.
pub fn export_save(record: &SaveRecord) -> (String, String) {
    let mut cleaned = String::new();
    let mut in_run = false;
    for c in record.meta.name.chars() {
        if c.is_alphanumeric() || matches!(c, ' ' | '.' | '_' | '-') {
            cleaned.push(c);
            in_run = false;
        } else if !in_run {
            cleaned.push(' ');
            in_run = true;
        }
    }
    let trimmed = cleaned.trim();
    let name = format!("{}.json", if trimmed.is_empty() { "save" } else { trimmed });
    let text = js::stringify(&SaveFile {
        kind: FILE_KIND,
        format: 1,
        record,
    });
    (name, text)
}

/// Reads an exported save file into a new record (a new slot, so nothing is overwritten); None if
/// the file isn't one. It starts a game of its own (its `game` isn't kept): its autosaves never
/// overwrite those of the game it came from, here or in this browser. Whether the game can open
/// it is for the simulation to say. (A number JSON.parse reads as Infinity, like 1e999, makes the
/// whole file None here instead of falling back.)
pub fn parse_save_file(
    text: &str,
    new_id: &mut dyn FnMut() -> String,
    now_ms: f64,
) -> Option<SaveRecord> {
    let file: serde_json::Value = serde_json::from_str(text).ok()?;
    let obj = file.as_object()?;
    if obj.get("kind").and_then(|v| v.as_str()) != Some(FILE_KIND) {
        return None;
    }
    let data = obj.get("data")?.as_str()?.to_string();
    let str_of = |k: &str, fallback: &str| match obj.get(k) {
        Some(serde_json::Value::String(s)) => s.clone(),
        _ => fallback.to_string(),
    };
    let num = |k: &str, fallback: f64| match obj.get(k) {
        Some(serde_json::Value::Number(n)) => {
            n.as_f64().filter(|f| f.is_finite()).unwrap_or(fallback)
        }
        _ => fallback,
    };
    // slice(0, 80) counts UTF-16 units.
    let units: Vec<u16> = str_of("name", "Imported save")
        .encode_utf16()
        .take(80)
        .collect();
    let members = match obj.get("members") {
        Some(serde_json::Value::Array(a)) => a
            .iter()
            .filter_map(|m| m.as_str().map(str::to_string))
            .collect(),
        _ => Vec::new(),
    };
    // Only a picture carried in the file itself.
    let thumbnail = match obj.get("thumbnail") {
        Some(serde_json::Value::String(s)) if s.starts_with("data:image/") => Some(s.clone()),
        _ => None,
    };
    Some(SaveRecord {
        meta: SaveMeta {
            id: new_id(),
            name: String::from_utf16_lossy(&units),
            household: str_of("household", ""),
            members,
            day: num("day", 1.0),
            minute: num("minute", 0.0),
            saved_at: num("savedAt", now_ms),
            thumbnail,
            autosave: false,
            game: None,
            too_new_for: None,
            failed_in: None,
        },
        data,
    })
}

/// A pasted game state (`loadState`, Settings > Interface > Game state): the simulation's save, or a debug report
/// carrying it as `save`, as the `debug-state` slot named `Debug: <name>`, at the state's time; or why it isn't one.
pub fn pasted_state(text: &str, name: &str, now_ms: f64) -> Result<SaveRecord, String> {
    let parsed: serde_json::Value = serde_json::from_str(text)
        .map_err(|_| "That isn't a game state (it isn't JSON).".to_string())?;
    let (data, state) = match parsed.get("save").and_then(|s| s.as_str()) {
        Some(save) => (
            save.to_string(),
            serde_json::from_str(save).unwrap_or_default(),
        ),
        None => (text.to_string(), parsed),
    };
    let not = || "That isn't a game state (no tick, households and residents).".to_string();
    let tick = state.get("tick").and_then(|t| t.as_f64()).ok_or_else(not)?;
    let (Some(households), Some(sims)) = (
        state.get("households").and_then(|h| h.as_array()),
        state.get("sims").and_then(|s| s.as_array()),
    ) else {
        return Err(not());
    };
    let player = households
        .iter()
        .position(|h| h.get("player").and_then(|p| p.as_bool()) == Some(true));
    // (As the sim's clock reads it, from 08:00 on day 1: the menu's Continue shows the state's time.)
    let (day, minute) = crate::snapshot_layout::tick_clock(tick);
    let str_of =
        |v: &serde_json::Value, k: &str| v.get(k).and_then(|n| n.as_str()).map(String::from);
    Ok(SaveRecord {
        meta: SaveMeta {
            id: "debug-state".into(),
            name: format!("Debug: {name}"),
            household: player
                .and_then(|p| str_of(&households[p], "name"))
                .unwrap_or_default(),
            members: sims
                .iter()
                .filter(|s| {
                    player.is_some()
                        && s.get("household").and_then(|h| h.as_f64()) == player.map(|p| p as f64)
                })
                .filter_map(|s| str_of(s, "name"))
                .collect(),
            day,
            minute: minute.floor(),
            saved_at: now_ms,
            thumbnail: None,
            autosave: false,
            game: None,
            too_new_for: None,
            failed_in: None,
        },
        data,
    })
}

// not ported: saves.test.ts "openedSave" runs through a fake IndexedDB; its decision is `opened_meta` (tested below).
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pasted_state_or_a_report_carrying_one_becomes_the_debug_slot() {
        let state = r#"{"tick":0,"households":[{"name":"Novak","player":false},{"name":"Park","player":true}],"sims":[{"name":"Ana","household":1},{"name":"Bo","household":0}]}"#;
        let r = pasted_state(state, "Pasted state", 5.0).unwrap();
        assert_eq!(
            (
                r.meta.id.as_str(),
                r.meta.name.as_str(),
                r.meta.household.as_str()
            ),
            ("debug-state", "Debug: Pasted state", "Park")
        );
        assert_eq!(
            (r.meta.members, r.meta.day, r.meta.minute, r.data.as_str()),
            (vec!["Ana".to_string()], 1.0, 480.0, state)
        );
        let report = serde_json::json!({ "note": "", "save": state }).to_string();
        assert_eq!(pasted_state(&report, "x", 0.0).unwrap().data, state);
        assert_eq!(
            pasted_state("nope", "x", 0.0).unwrap_err(),
            "That isn't a game state (it isn't JSON)."
        );
        assert!(
            pasted_state(r#"{"tick":3}"#, "x", 0.0)
                .unwrap_err()
                .contains("no tick")
        );
    }

    fn meta(id: &str, saved_at: f64, game: Option<&str>) -> SaveMeta {
        SaveMeta {
            id: id.into(),
            name: id.into(),
            household: "Park".into(),
            members: vec![],
            day: 1.0,
            minute: 0.0,
            saved_at,
            thumbnail: None,
            autosave: id.starts_with("autosave:"),
            game: game.map(str::to_string),
            too_new_for: None,
            failed_in: None,
        }
    }

    #[test]
    fn unloadable_kept_or_removed() {
        assert_eq!(kept_as(SaveProblem::TooNew), Some(Mark::TooNewFor));
        assert_eq!(kept_as(SaveProblem::Failed), Some(Mark::FailedIn));
        assert_eq!(kept_as(SaveProblem::TooOld), None);
        assert_eq!(kept_as(SaveProblem::Corrupt), None);
        assert!(problem_notice(SaveProblem::TooNew, "A").contains("kept"));
        assert!(problem_notice(SaveProblem::Failed, "A").contains("kept"));
        assert!(problem_notice(SaveProblem::TooOld, "A").contains("removed"));
        assert!(problem_notice(SaveProblem::Corrupt, "A").contains("removed"));
    }

    #[test]
    fn next_autosave() {
        assert_eq!(next_autosave_id("g", &[]), "autosave:g:0");
        assert_eq!(
            next_autosave_id("g", &[meta("autosave:g:0", 10.0, Some("g"))]),
            "autosave:g:1"
        );
        let both = [
            meta("autosave:g:0", 10.0, Some("g")),
            meta("autosave:g:1", 20.0, Some("g")),
        ];
        assert_eq!(next_autosave_id("g", &both), "autosave:g:0");
        let swapped = [
            meta("autosave:g:0", 30.0, Some("g")),
            meta("autosave:g:1", 20.0, Some("g")),
        ];
        assert_eq!(next_autosave_id("g", &swapped), "autosave:g:1");
        assert_eq!(next_autosave_id("h", &both), "autosave:h:0");
    }

    #[test]
    fn game_on_loading_cases() {
        let day5 = meta("manual", 5.0, Some("g"));
        let saves = [
            day5.clone(),
            meta("autosave:g:0", 19.0, Some("g")),
            meta("autosave:g:1", 20.0, Some("g")),
            meta("other", 99.0, Some("h")),
        ];
        let mut fresh = || "new-uuid".to_string();
        assert_eq!(game_on_loading(&saves[2], &saves, &mut fresh), "g");
        let old = meta("old", 1.0, None);
        assert_eq!(
            game_on_loading(&old, std::slice::from_ref(&old), &mut fresh),
            "old"
        );
        assert_ne!(game_on_loading(&day5, &saves, &mut fresh), "g");
        assert_ne!(game_on_loading(&saves[1], &saves, &mut fresh), "g");
    }

    fn file_json() -> serde_json::Value {
        let mut v = serde_json::to_value(meta("x", 7.0, Some("g"))).unwrap();
        v["kind"] = "idyll-lives-save".into();
        v["format"] = 1.into();
        v["data"] = "{\"version\":43}".into();
        v
    }

    #[test]
    fn parse_save_file_makes_a_new_slot() {
        let mut fresh = || "new-uuid".to_string();
        let record = parse_save_file(&file_json().to_string(), &mut fresh, 0.0).unwrap();
        assert_ne!(record.meta.id, "x");
        assert_eq!(record.meta.game, None);
        assert_eq!(record.data, "{\"version\":43}");
        assert_eq!(record.meta.saved_at, 7.0);
    }

    #[test]
    fn parse_save_file_refuses_non_saves() {
        let mut fresh = || "new-uuid".to_string();
        let mut p = |t: &str| parse_save_file(t, &mut fresh, 0.0);
        assert!(p("not json").is_none());
        assert!(p("null").is_none());
        let mut other = file_json();
        other["kind"] = "other".into();
        assert!(p(&other.to_string()).is_none());
        let mut three = file_json();
        three["data"] = 3.into();
        assert!(p(&three.to_string()).is_none());
    }

    #[test]
    fn opened_clears_the_mark() {
        let read = meta("autosave:g:0", 10.0, Some("g"));
        let mut stored = read.clone();
        stored.day = 5.0;
        stored.saved_at = 50.0;
        assert_eq!(opened_meta(Some(&stored)), None);
        assert_eq!(opened_meta(None), None);
        let mut marked = stored.clone();
        marked.failed_in = Some("0.8.3".into());
        assert_eq!(opened_meta(Some(&marked)), Some(stored));
    }

    #[test]
    fn refuse_and_export() {
        let mut refused = HashSet::new();
        let s = meta("a", 1.0, None);
        let (act, _) = refuse_save(&mut refused, &s, SaveProblem::TooNew, "1.0");
        assert!(refused.contains("a"));
        assert!(matches!(act, SetAside::Mark(m) if m.too_new_for.as_deref() == Some("1.0")));
        assert!(!playable(&s, &refused, "1.0"));
        let (act, _) = refuse_save(&mut refused, &s, SaveProblem::Corrupt, "1.0");
        assert_eq!(act, SetAside::Delete("a".into()));
        let mut r = SaveRecord {
            meta: meta("a", 1.0, None),
            data: "d".into(),
        };
        r.meta.name = "a/b?".into();
        let (name, text) = export_save(&r);
        assert_eq!(name, "a b.json");
        assert!(text.starts_with("{\"kind\":\"idyll-lives-save\",\"format\":1,\"id\":\"a\""));
        assert!(text.ends_with("\"data\":\"d\"}"));
    }
}
