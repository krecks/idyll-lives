//! The goldens (`goldens/*.json`) as the tests read them, and their re-recording: with `BLESS=1` a value a test holds
//! to a part of a golden is noted instead, and the test's [`done`] writes what it noted into the files
//! (`client_base::testing::check_golden`), so `BLESS=1 cargo nextest run -p client-worldgen` re-records them all.

use client_base::testing::check_golden;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

struct File {
    name: &'static str,
    root: &'static Value,
    /// Each part's JSON pointer by its address, made when the first part is noted.
    at: OnceLock<HashMap<usize, String>>,
}

static FILES: Mutex<Vec<&'static File>> = Mutex::new(Vec::new());
static NOTED: Mutex<Vec<(&'static str, String, Value)>> = Mutex::new(Vec::new());

/// A golden, parsed once: `file("town.json", include_str!("../goldens/town.json"))`.
pub(crate) fn file(name: &'static str, text: &'static str) -> &'static Value {
    let mut files = FILES.lock().unwrap();
    if let Some(f) = files.iter().find(|f| f.name == name) {
        return f.root;
    }
    let root: &'static Value = Box::leak(Box::new(
        serde_json::from_str(text).unwrap_or_else(|e| panic!("{name}: {e}")),
    ));
    files.push(Box::leak(Box::new(File {
        name,
        root,
        at: OnceLock::new(),
    })));
    root
}

/// With `BLESS=1`, notes `got` for `want` when `want` is a part of a golden read by [`file`], and says whether it did
/// (the caller then compares nothing).
pub(crate) fn note(want: &Value, got: &Value) -> bool {
    if std::env::var_os("BLESS").is_none() {
        return false;
    }
    let files = FILES.lock().unwrap().clone();
    for f in files {
        let at = f.at.get_or_init(|| {
            let mut at = HashMap::new();
            walk(f.root, String::new(), &mut at);
            at
        });
        if let Some(pointer) = at.get(&(want as *const Value as usize)) {
            NOTED
                .lock()
                .unwrap()
                .push((f.name, pointer.clone(), got.clone()));
            return true;
        }
    }
    false
}

fn walk(v: &Value, pointer: String, at: &mut HashMap<usize, String>) {
    match v {
        Value::Array(a) => {
            for (i, x) in a.iter().enumerate() {
                walk(x, format!("{pointer}/{i}"), at);
            }
        }
        Value::Object(o) => {
            for (k, x) in o {
                let k = k.replace('~', "~0").replace('/', "~1");
                walk(x, format!("{pointer}/{k}"), at);
            }
        }
        _ => {}
    }
    at.insert(v as *const Value as usize, pointer);
}

/// Holds `got` to the golden part `want` exactly, or notes it with `BLESS=1`.
pub(crate) fn check(what: &str, got: Value, want: &Value) {
    if let Err(got) = held(got, want) {
        assert_eq!(&got, want, "{what}");
    }
}

/// Whether `got` is the golden part `want` exactly (or was noted, with `BLESS=1`); the value as compared if not.
pub(crate) fn held(mut got: Value, want: &Value) -> Result<(), Value> {
    unset(&mut got, want);
    if note(want, &got) {
        return Ok(());
    }
    // The golden's numbers as `JSON.stringify` wrote them: whole floats are integers there.
    normalise(&mut got);
    if &got == want { Ok(()) } else { Err(got) }
}

/// Drops the `null` members the golden does not have: the client before left them unset (`undefined`), where the
/// Rust types write a `None` as `null`.
fn unset(got: &mut Value, want: &Value) {
    match (got, want) {
        (Value::Object(g), Value::Object(w)) => {
            g.retain(|k, v| !v.is_null() || w.contains_key(k));
            for (k, v) in g.iter_mut() {
                if let Some(w) = w.get(k) {
                    unset(v, w);
                }
            }
        }
        (Value::Array(g), Value::Array(w)) => {
            for (g, w) in g.iter_mut().zip(w) {
                unset(g, w);
            }
        }
        _ => {}
    }
}

fn normalise(v: &mut Value) {
    match v {
        Value::Number(n) => {
            if let Some(x) = n
                .as_f64()
                .filter(|x| n.is_f64() && x.fract() == 0.0 && x.abs() < 9.0e15)
            {
                *n = (x as i64).into();
            }
        }
        Value::Array(a) => a.iter_mut().for_each(normalise),
        Value::Object(o) => o.values_mut().for_each(normalise),
        _ => {}
    }
}

/// Writes what the test noted into its goldens (only with `BLESS=1`: nothing is noted otherwise). Every test that
/// compares through [`note`] ends with it.
pub(crate) fn done() {
    let noted = std::mem::take(&mut *NOTED.lock().unwrap());
    let mut by_file: Vec<(&str, Vec<(String, Value)>)> = vec![];
    for (name, pointer, got) in noted {
        match by_file.iter_mut().find(|(n, _)| *n == name) {
            Some((_, parts)) => parts.push((pointer, got)),
            None => by_file.push((name, vec![(pointer, got)])),
        }
    }
    for (name, parts) in by_file {
        check_golden(&format!("crates/client/worldgen/goldens/{name}"), parts);
    }
}
