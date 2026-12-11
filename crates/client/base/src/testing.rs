//! What the tests share: the game's files as they ship, a world from a few fields, hand-made lands (`lands`) and the
//! goldens' check. Built for this crate's own tests and, for the other client crates' tests, with the `test-support`
//! feature (their dev-dependency turns it on).

pub mod lands;

use std::path::PathBuf;
use std::sync::OnceLock;

/// A file under `web/public`, as text: `public_file("content/housegen.json")`.
pub fn public_file(path: &str) -> String {
    String::from_utf8(public_bytes(path)).unwrap_or_else(|e| panic!("{path}: {e}"))
}

/// A file under `web/public`, as bytes: `public_bytes("bench/village.json.gz")`.
pub fn public_bytes(path: &str) -> Vec<u8> {
    let file = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../web/public")
        .join(path);
    std::fs::read(&file).unwrap_or_else(|e| panic!("{}: {e}", file.display()))
}

/// A world from the fields a test gives, the rest empty (version 0, nothing on it, no meshes).
pub fn world(fields: serde_json::Value) -> crate::protocol_world::WorldStructure {
    let m = serde_json::json!({ "positions": [], "normals": [], "uvs": [], "indices": [] });
    let mut base = serde_json::json!({
        "version": 0, "lotVersion": 0, "mode": "living", "width": 0, "depth": 0, "objects": [], "sims": [],
        "households": [], "plots": [], "exits": [], "rooms": [], "walls": [], "openings": [], "meta": null,
        "meshes": { "walls": m, "wallsLow": m, "floors": m }
    });
    for (k, v) in fields.as_object().expect("an object") {
        base[k] = v.clone();
    }
    serde_json::from_value(base).expect("a world structure")
}

/// The shipped content, `content/base.json` merged with the files it includes: the JSON text the content index is
/// made from. Merged by the simulation's own merge, which sorts every
/// object's keys: a test that depends on the order of the keys of a content object cannot use it.
pub fn merged_content() -> &'static str {
    static MERGED: OnceLock<String> = OnceLock::new();
    MERGED.get_or_init(|| {
        let base = public_file("content/base.json");
        let includes: Vec<String> = serde_json::from_str::<serde_json::Value>(&base)
            .ok()
            .and_then(|file| file.get("include").cloned())
            .and_then(|list| serde_json::from_value(list).ok())
            .unwrap_or_default();
        let parts: Vec<String> = includes
            .iter()
            .map(|name| public_file(&format!("content/{name}")))
            .collect();
        let parts: Vec<&str> = parts.iter().map(String::as_str).collect();
        content_pack::merge_content(&base, &parts).expect("the shipped content merges")
    })
}

/// Holds parts of a golden JSON file to what the code makes now, and with `BLESS=1` writes them into the file instead
/// (then review its diff). `path` is from the repo root (`crates/client/worldgen/goldens/town.json`); each part is a
/// JSON pointer into the file (`""` for all of it) and the value the code made, compared to the bit. Numbers are
/// written as `JSON.stringify` writes them (`30`, not `30.0`; no `-0`), so an unchanged value stays the same. Blessing
/// keeps the file's layout (one line or indented) but writes its keys sorted, so it only rewrites a file that differs.
pub fn check_golden<P: AsRef<str>>(
    path: &str,
    parts: impl IntoIterator<Item = (P, serde_json::Value)>,
) {
    use std::io::{Read, Seek, Write};
    let file = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../..")
        .join(path);
    let bless = std::env::var_os("BLESS").is_some();
    let mut f = std::fs::OpenOptions::new()
        .read(true)
        .write(bless)
        .open(&file)
        .unwrap_or_else(|e| panic!("{path}: {e}"));
    // nextest runs each test in its own process: the lock keeps two tests blessing one file from losing a part.
    if bless {
        f.lock().unwrap();
    }
    let mut text = String::new();
    f.read_to_string(&mut text).unwrap();
    let mut golden: serde_json::Value =
        serde_json::from_str(&text).unwrap_or_else(|e| panic!("{path}: {e}"));
    let mut changed = false;
    for (pointer, mut got) in parts {
        let pointer = pointer.as_ref();
        js_numbers(&mut got);
        let want = golden.pointer_mut(pointer);
        if want.as_deref() == Some(&got) {
            continue;
        }
        if !bless {
            let at = want.map_or_else(
                || "(missing)".to_string(),
                |want| first_difference(want, &got, pointer),
            );
            panic!(
                "{path}{pointer} differs from the code's output at {at}; after an intended change, re-record it with BLESS=1 and review the diff"
            );
        }
        match want {
            Some(want) => *want = got,
            None => panic!("{path}: no {pointer} to bless (add it to the file first)"),
        }
        changed = true;
    }
    if changed {
        let mut out = if text.contains("\n  ") {
            serde_json::to_string_pretty(&golden).unwrap()
        } else {
            serde_json::to_string(&golden).unwrap()
        };
        if text.ends_with('\n') {
            out.push('\n');
        }
        f.set_len(0).unwrap();
        f.rewind().unwrap();
        f.write_all(out.as_bytes()).unwrap();
    }
}

/// [`check_golden`] for a text file, as a whole.
pub fn check_golden_text(path: &str, got: &str) {
    let file = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../..")
        .join(path);
    if std::env::var_os("BLESS").is_some() {
        std::fs::write(&file, got).unwrap_or_else(|e| panic!("{path}: {e}"));
        return;
    }
    let want = std::fs::read_to_string(&file).unwrap_or_else(|e| panic!("{path}: {e}"));
    if want != got {
        let line = want.lines().zip(got.lines()).position(|(a, b)| a != b);
        let line = line.unwrap_or(want.lines().count().min(got.lines().count())) + 1;
        panic!(
            "{path} differs from the code's output at line {line}; after an intended change, re-record it with BLESS=1 and review the diff"
        );
    }
}

/// Whole floats as integers and `-0` as `0`, as `JSON.stringify` writes them.
fn js_numbers(v: &mut serde_json::Value) {
    use serde_json::Value;
    match v {
        Value::Number(n) => {
            if let Some(x) = n
                .as_f64()
                .filter(|x| n.is_f64() && x.fract() == 0.0 && x.abs() < 9.0e15)
            {
                *n = (x as i64).into();
            }
        }
        Value::Array(a) => a.iter_mut().for_each(js_numbers),
        Value::Object(o) => o.values_mut().for_each(js_numbers),
        _ => {}
    }
}

/// The JSON pointer of the first place two values part, with both there (cut short).
fn first_difference(want: &serde_json::Value, got: &serde_json::Value, at: &str) -> String {
    use serde_json::Value;
    match (want, got) {
        (Value::Array(a), Value::Array(b)) if a.len() == b.len() => {
            let i = (0..a.len()).find(|&i| a[i] != b[i]).unwrap();
            return first_difference(&a[i], &b[i], &format!("{at}/{i}"));
        }
        (Value::Object(a), Value::Object(b)) if a.keys().eq(b.keys()) => {
            let (k, x) = a.iter().find(|(k, x)| b[*k] != **x).unwrap();
            return first_difference(x, &b[k], &format!("{at}/{k}"));
        }
        _ => {}
    }
    let cut = |v: &Value| v.to_string().chars().take(200).collect::<String>();
    format!(
        "{at}: the file has {}, the code made {}",
        cut(want),
        cut(got)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shipped_content_merges() {
        let content: serde_json::Value = serde_json::from_str(merged_content()).unwrap();
        assert!(
            content["needs"]
                .as_array()
                .is_some_and(|needs| !needs.is_empty())
        );
        assert!(
            content["objects"]
                .as_array()
                .is_some_and(|objects| objects.len() > 100)
        );
        assert!(content.get("include").is_none());
    }

    #[test]
    fn golden_numbers_and_differences() {
        let mut v = serde_json::json!({ "a": [30.0, -0.0, 0.5, 2], "b": { "c": 1.25 } });
        js_numbers(&mut v);
        assert_eq!(v.to_string(), r#"{"a":[30,0,0.5,2],"b":{"c":1.25}}"#);
        let w = serde_json::json!({ "a": [30, 0, 0.5, 2], "b": { "c": 1.5 } });
        assert_eq!(
            first_difference(&w, &v, ""),
            "/b/c: the file has 1.5, the code made 1.25"
        );
    }
}
