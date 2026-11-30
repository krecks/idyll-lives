//! The new game's state in a debug report (`debug/newGameReport.ts`; F8 on a New game step): the world's code, step 1's land
//! and step 2's layout, so `?debugReport=<name>` opens New game again at that step with that land and layout.
//!
//! The TS packs a graph of JS objects (typed arrays, objects shared between drafts, `Map`s) into JSON by hand. Rust values
//! have no such sharing, so what stays of it is what the file is for: the land's height field as the town file codes it
//! (`encode_land`), each such block written once however often it recurs (`Blobs`), and the file's own shape (`NewGameFile`).
//! A step's draft (`Part`) is packed by the app that owns it: the report keeps it with its key.

use client_base::protocol_town::LandFile;
use client_worldgen::land::{Land, decode_land, encode_land};
use client_worldgen::roads::Pt;
use client_worldgen::world_code::write_code;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::new_game::Chosen;

/// The screens New game is set up on (a report on any of them carries its state), and the others.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Screen {
    Menu,
    Land,
    Streets,
    Town,
    Household,
    Create,
    Home,
    Game,
}

impl Screen {
    fn is_new_game(self) -> bool {
        !matches!(self, Screen::Menu | Screen::Game)
    }
}

/// A step's draft packed by the app, and the key of what it was made from (`landKey`, `townKey`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Part {
    pub key: String,
    pub value: Value,
}

/// What of the app the report keeps.
#[derive(Clone, Debug, PartialEq)]
pub struct NewGameState {
    pub screen: Screen,
    pub code: Option<Chosen>,
    pub land: Option<Part>,
    pub site: Option<Pt>,
    pub town_name: Option<String>,
    pub build_seed: f64,
    pub layout: Option<Part>,
}

/// What a report gives back: the step New game opens at (later steps open at the streets, made again from their keys), and
/// the app's fields.
#[derive(Clone, Debug, PartialEq)]
pub struct RestoredNewGame {
    pub step: Screen,
    pub code: Option<Chosen>,
    pub land: Option<Part>,
    pub site: Option<Pt>,
    pub town_name: Option<String>,
    pub build_seed: f64,
    pub layout: Option<Part>,
}

/// The blocks a packed graph refers to by index, each written once (`Packed.blobs`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Blobs(pub Vec<Value>);

impl Blobs {
    /// Block `data` once, whichever of the graph's parts it is met in: its index.
    pub fn once(&mut self, data: Value) -> usize {
        match self.0.iter().position(|b| *b == data) {
            Some(at) => at,
            None => {
                self.0.push(data);
                self.0.len() - 1
            }
        }
    }
}

/// A height field packed (`{ $land, edited }`: the land as the town file codes it, `seeded` kept).
pub fn pack_land(land: &Land, blobs: &mut Blobs) -> Value {
    let file = encode_land(land, None);
    let at = blobs.once(serde_json::to_value(file).expect("a land file"));
    json!({ "$land": at, "edited": land.edited })
}

/// A land `pack_land` packed, back as it was.
pub fn unpack_land(packed: &Value, blobs: &Blobs) -> Result<Land, String> {
    let at = packed["$land"].as_u64().ok_or("not a land")? as usize;
    let file: LandFile =
        serde_json::from_value(blobs.0.get(at).ok_or("a land block is missing")?.clone())
            .map_err(|e| e.to_string())?;
    Ok(Land {
        edited: packed["edited"].as_bool().unwrap_or(false),
        ..decode_land(&file)
    })
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct NewGameFile {
    v: u8,
    /// The screen F8 was pressed on.
    step: Screen,
    /// The world's code as the player would copy it (`write_code`), and as the app keeps it.
    code: Option<String>,
    chosen: Option<ChosenFile>,
    site: Option<Pt>,
    town_name: Option<String>,
    build_seed: f64,
    /// `land`: step 1's land as taken on; `shown`: step 1's as on screen, where it differs; `layout`: step 2's.
    state: State,
}

#[derive(Serialize, Deserialize)]
struct State {
    land: Option<Part>,
    shown: Option<Part>,
    layout: Option<Part>,
    blobs: Blobs,
}

/// `Chosen` as the file has it.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ChosenFile {
    kind: String,
    size: String,
    hills: String,
    woods: String,
    seed: f64,
    town: String,
    villages: String,
    town_seed: Option<f64>,
    people_seed: Option<f64>,
}

fn word<T: Serialize>(v: T) -> String {
    serde_json::to_value(v)
        .ok()
        .and_then(|v| v.as_str().map(String::from))
        .unwrap_or_default()
}

fn from_word<T: serde::de::DeserializeOwned>(s: &str) -> Result<T, String> {
    serde_json::from_value(Value::String(s.into())).map_err(|e| e.to_string())
}

impl ChosenFile {
    fn of(c: &Chosen) -> Self {
        ChosenFile {
            kind: word(c.kind),
            size: word(c.size),
            hills: word(c.hills),
            woods: word(c.woods),
            seed: c.seed,
            town: word(c.town),
            villages: word(c.villages),
            town_seed: c.town_seed,
            people_seed: c.people_seed,
        }
    }
    fn read(&self) -> Result<Chosen, String> {
        Ok(Chosen {
            kind: from_word(&self.kind)?,
            size: from_word(&self.size)?,
            hills: from_word(&self.hills)?,
            woods: from_word(&self.woods)?,
            seed: self.seed,
            town: from_word(&self.town)?,
            villages: from_word(&self.villages)?,
            town_seed: self.town_seed,
            people_seed: self.people_seed,
        })
    }
}

/// The new game's part of a report (JSON), or None off New game's steps (the main menu, the game). `shown`: step 1's land as
/// on screen (shaped since it was taken on, or not yet taken on), while step 1 is open; kept only where it differs from the
/// land taken on.
pub fn new_game_report(s: &NewGameState, blobs: Blobs, shown: Option<Part>) -> Option<String> {
    if !s.screen.is_new_game() {
        return None;
    }
    let shown = shown
        .filter(|_| s.screen == Screen::Land)
        .filter(|sh| s.land.as_ref().is_none_or(|l| l.key != sh.key));
    let file = NewGameFile {
        v: 1,
        step: s.screen,
        code: s.code.as_ref().map(|c| write_code(&c.code())),
        chosen: s.code.as_ref().map(ChosenFile::of),
        site: s.site,
        town_name: s.town_name.clone(),
        build_seed: s.build_seed,
        state: State {
            land: s.land.clone(),
            shown,
            layout: s.layout.clone(),
            blobs,
        },
    };
    serde_json::to_string(&file).ok()
}

/// A report's new game part read back (`new_game_report`): what the app is given to open New game again. The blocks come
/// with it, for the parts to be unpacked from.
pub fn read_new_game_report(text: &str) -> Result<(RestoredNewGame, Blobs), String> {
    let file: NewGameFile = serde_json::from_str(text).map_err(|e| e.to_string())?;
    if file.v != 1 {
        return Err("That isn't a new game's report".into());
    }
    let step = if file.step == Screen::Land {
        Screen::Land
    } else {
        Screen::Streets
    };
    // Step 1's land as on screen is what Next would take on: taken on, the town's site goes with the land it was moved on.
    let on_screen = step == Screen::Land && file.state.shown.is_some();
    let State {
        land,
        shown,
        layout,
        blobs,
    } = file.state;
    Ok((
        RestoredNewGame {
            step,
            code: file.chosen.as_ref().map(ChosenFile::read).transpose()?,
            land: if on_screen { shown } else { land },
            site: if on_screen { None } else { file.site },
            town_name: file.town_name,
            build_seed: file.build_seed,
            layout,
        },
        blobs,
    ))
}
