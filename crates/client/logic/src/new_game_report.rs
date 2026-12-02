//! The new game's state in a debug report (`debug/newGameReport.ts`; F8 on a New game step): the world's code, step 1's land
//! and step 2's layout, so `?debugReport=<name>` opens New game again at that step with that land and layout.
//!
//! The TS packs a graph of JS objects (typed arrays, objects shared between drafts, `Map`s) into JSON by hand (`pack`:
//! `{ root, blobs }`). Rust values have no such sharing: written here, the graph is a tree, its height fields as the town
//! file codes them (`encode_land`), each block once however often it recurs (`Blobs`); read here, the TS's sharing,
//! typed arrays, `Map`s and `Set`s are taken back to plain JSON (`unpack_graph`). Either client opens the other's file
//! (U-08E). A step's draft (`Part`: the TS's `MadeLand` or `Layout` but its key) is packed by the app that owns it.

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

/// The TS's `pack({ land, shown, layout })`: each part its object with its key in it.
#[derive(Serialize, Deserialize)]
struct State {
    root: Value,
    blobs: Blobs,
}

/// A part as the TS's graph has it: its object with `key` in it.
fn keyed(part: Option<Part>) -> Value {
    match part {
        Some(Part {
            key,
            value: Value::Object(mut o),
        }) => {
            o.insert("key".into(), Value::String(key));
            Value::Object(o)
        }
        Some(Part { key, value }) => json!({ "key": key, "value": value }),
        None => Value::Null,
    }
}

/// `keyed` undone.
fn part(v: &mut Value, name: &str) -> Option<Part> {
    let mut o = match v.get_mut(name).map(Value::take)? {
        Value::Object(o) => o,
        _ => return None,
    };
    let key = o.remove("key")?.as_str()?.to_string();
    let value = match o.remove("value") {
        Some(inner) if o.is_empty() => inner,
        Some(inner) => {
            o.insert("value".into(), inner);
            Value::Object(o)
        }
        None => Value::Object(o),
    };
    Some(Part { key, value })
}

/// The TS's packed graph (`unpack`) as plain JSON: a shared object (`$id`, `$ref`) copied where it is met, a typed
/// array (`$ta`, its bytes a block in base64) its numbers, a `Set` an array, a `Map` an object (an array of pairs where a
/// key is not a string or number), `undefined` and a number JSON has not (`$u`, `$n`) null. A height field (`$land`)
/// stays packed, for `unpack_land`.
pub fn unpack_graph(v: &Value, blobs: &Blobs) -> Result<Value, String> {
    use std::collections::HashMap;
    /// Every object the graph shares, by its `$id` (read here in key order, not the TS's: a `$ref` may come first).
    fn shared<'a>(v: &'a Value, out: &mut HashMap<u64, &'a Value>) {
        match v {
            Value::Array(a) => a.iter().for_each(|x| shared(x, out)),
            Value::Object(o) => {
                if let Some(id) = o.get("$id").and_then(Value::as_u64) {
                    out.insert(id, v);
                }
                o.values().for_each(|x| shared(x, out));
            }
            _ => {}
        }
    }
    struct Graph<'a> {
        blobs: &'a Blobs,
        shared: HashMap<u64, &'a Value>,
        /// Each shared object read once; None while it is being read (a cycle).
        read: HashMap<u64, Option<Value>>,
    }
    impl Graph<'_> {
        fn read(&mut self, v: &Value) -> Result<Value, String> {
            let o = match v {
                Value::Array(a) => return a.iter().map(|x| self.read(x)).collect(),
                Value::Object(o) => o,
                _ => return Ok(v.clone()),
            };
            if let Some(r) = o.get("$ref") {
                let id = r.as_u64().ok_or("a bad $ref")?;
                return match self.read.get(&id) {
                    Some(Some(done)) => Ok(done.clone()),
                    Some(None) => Err(format!("$ref {id} inside itself")),
                    None => {
                        let at = *self
                            .shared
                            .get(&id)
                            .ok_or_else(|| format!("no object {id}"))?;
                        self.read(at)
                    }
                };
            }
            if o.contains_key("$u") || o.contains_key("$n") {
                return Ok(Value::Null);
            }
            let id = o.get("$id").and_then(Value::as_u64);
            if let Some(id) = id {
                self.read.insert(id, None);
            }
            let mut all = |a: &Value| -> Result<Vec<Value>, String> {
                a.as_array()
                    .ok_or("not an array")?
                    .iter()
                    .map(|x| self.read(x))
                    .collect()
            };
            let out = if let Some(kind) = o.get("$ta").and_then(Value::as_str) {
                let at = o["$b"].as_u64().ok_or("a bad $b")? as usize;
                let code = (self.blobs.0.get(at).and_then(Value::as_str))
                    .ok_or("a typed array's block is missing")?;
                typed(kind, &client_worldgen::land::atob(code))?
            } else if o.contains_key("$land") {
                let mut o = o.clone();
                o.remove("$id");
                Value::Object(o)
            } else if let Some(a) = o.get("$a").or_else(|| o.get("$set")) {
                Value::Array(all(a)?)
            } else if let Some(a) = o.get("$map") {
                let pairs = all(a)?;
                let key = |p: &Value| match &p[0] {
                    Value::String(s) => Some(s.clone()),
                    Value::Number(n) => Some(n.to_string()),
                    _ => None,
                };
                if pairs.iter().all(|p| key(p).is_some()) {
                    let pairs = pairs
                        .iter()
                        .map(|p| (key(p).unwrap_or_default(), p[1].clone()));
                    Value::Object(pairs.collect())
                } else {
                    Value::Array(pairs)
                }
            } else {
                let mut out = serde_json::Map::new();
                for (k, x) in o.iter().filter(|(k, _)| *k != "$id") {
                    out.insert(k.clone(), self.read(x)?);
                }
                Value::Object(out)
            };
            if let Some(id) = id {
                self.read.insert(id, Some(out.clone()));
            }
            Ok(out)
        }
    }
    /// A typed array's little-endian bytes as its numbers.
    fn typed(kind: &str, bytes: &[u8]) -> Result<Value, String> {
        macro_rules! each {
            ($t:ty) => {
                bytes
                    .chunks_exact(size_of::<$t>())
                    .map(|c| json!(<$t>::from_le_bytes(c.try_into().unwrap_or_default())))
                    .collect()
            };
        }
        Ok(Value::Array(match kind {
            "Int8Array" => each!(i8),
            "Uint8Array" | "Uint8ClampedArray" => each!(u8),
            "Int16Array" => each!(i16),
            "Uint16Array" => each!(u16),
            "Int32Array" => each!(i32),
            "Uint32Array" => each!(u32),
            "Float32Array" => each!(f32),
            "Float64Array" => each!(f64),
            _ => return Err(format!("a {kind} is no typed array")),
        }))
    }
    let mut ids = HashMap::new();
    shared(v, &mut ids);
    Graph {
        blobs,
        shared: ids,
        read: HashMap::new(),
    }
    .read(v)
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
    #[serde(skip_serializing_if = "Option::is_none")]
    town_seed: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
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
            root: json!({ "land": keyed(s.land.clone()), "shown": keyed(shown), "layout": keyed(s.layout.clone()) }),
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
    let State { root, blobs } = file.state;
    let mut root = unpack_graph(&root, &blobs)?;
    let (land, shown, layout) = (
        part(&mut root, "land"),
        part(&mut root, "shown"),
        part(&mut root, "layout"),
    );
    // Step 1's land as on screen is what Next would take on: taken on, the town's site goes with the land it was moved on.
    let on_screen = step == Screen::Land && shown.is_some();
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

#[cfg(test)]
mod tests {
    use super::*;

    /// A TS `newgame.json` (its `pack`'s graph: a shared object, a typed array, a `Set`, a `Map`, `undefined`) opens here;
    /// a `$ref` read before its object (JSON's key order is not the TS's) too.
    #[test]
    fn a_ts_report_reads_back() {
        let text = r#"{"v":1,"step":"streets","code":"river-x","chosen":{"kind":"river","size":"large","hills":"rolling",
            "woods":"some","seed":4,"town":"town","villages":"few"},"site":[400,520],"townName":"Testbury","buildSeed":5,
            "state":{"root":{"layout":{"draft":{"$id":0,"name":"A","h":{"$ta":"Int16Array","$b":0},"tags":{"$set":["a"]},
            "by":{"$map":[["x",1]]},"odd":[{"$u":1},{"$n":"NaN"}]},"key":"T","proposal":{"plan":{"$ref":0}},"edited":true,
            "pending":{"name":"B"}},"land":{"draft":{"$ref":0},"key":"L","waterKept":true}},
            "blobs":["AQD//w=="]}}"#;
        let (r, _) = read_new_game_report(text).unwrap();
        assert_eq!(r.step, Screen::Streets);
        assert_eq!(r.site, Some([400.0, 520.0]));
        let land = r.land.unwrap();
        assert_eq!(land.key, "L");
        let draft = json!({ "name": "A", "h": [1, -1], "tags": ["a"], "by": { "x": 1 }, "odd": [null, null] });
        assert_eq!(land.value, json!({ "draft": draft, "waterKept": true }));
        let layout = r.layout.unwrap();
        assert_eq!((layout.key.as_str(), &layout.value["draft"]), ("T", &draft));
        assert_eq!(layout.value["proposal"]["plan"], draft);
        assert_eq!(layout.value["pending"]["name"], "B");
    }
}
