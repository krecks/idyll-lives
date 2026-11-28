//! Dev overrides of constants: a port of web/src/render/tune.ts (W0-056).

use std::borrow::Cow;
use std::sync::OnceLock;

use client_base::js;
use serde_json::Value;

/// `a.b:1;c.d:x` as path → value, both as written (insertion ordered; a repeated path keeps its first place).
pub fn parse_tune(text: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for part in text.split(';') {
        if let Some(i) = part.find(':')
            && i > 0
        {
            let key = part[..i].trim().to_string();
            let val = part[i + 1..].trim().to_string();
            match out.iter_mut().find(|(k, _)| *k == key) {
                Some(slot) => slot.1 = val,
                None => out.push((key, val)),
            }
        }
    }
    out
}

/// `value[key]` as JavaScript reads it on parsed JSON (an object's field or an array's index); `None` is `undefined`.
fn child<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    match value {
        Value::Object(m) => m.get(key),
        Value::Array(a) => index(key).and_then(|i| a.get(i)),
        _ => None,
    }
}

fn child_mut<'a>(value: &'a mut Value, key: &str) -> Option<&'a mut Value> {
    match value {
        Value::Object(m) => m.get_mut(key),
        Value::Array(a) => index(key).and_then(|i| a.get_mut(i)),
        _ => None,
    }
}

/// An array index written canonically (`3`, not `03`).
fn index(key: &str) -> Option<usize> {
    let i: usize = key.parse().ok()?;
    (i.to_string() == key).then_some(i)
}

/// `Number(text)` as a JSON number (NaN, which JSON cannot hold, becomes null);
/// a whole number is held as an integer, as `JSON.parse` would give it.
fn number(text: &str) -> Value {
    let n = js::to_number(text);
    if n.fract() == 0.0 && n.abs() < 9007199254740992.0 && !(n == 0.0 && n.is_sign_negative()) {
        return Value::from(n as i64);
    }
    serde_json::Number::from_f64(n).map_or(Value::Null, Value::Number)
}

/// `apply_tune` with the console's warnings handed to `warn`.
fn apply_tune_with<'a>(
    group: &str,
    base: &'a Value,
    tune: &[(String, String)],
    warn: &mut dyn FnMut(&str),
) -> Cow<'a, Value> {
    let mut out: Option<Value> = None;
    let prefix = format!("{group}.");
    for (key, raw) in tune {
        if !key.starts_with(&prefix) {
            continue;
        }
        let path: Vec<&str> = key[prefix.len()..].split('.').collect();
        let (last, parents) = path.split_last().expect("split gives one part");
        let root = out.get_or_insert_with(|| base.clone());
        let mut at = Some(&*root);
        for k in parents {
            at = at.and_then(|a| child(a, k));
        }
        let new = match at.and_then(|a| child(a, last)) {
            None | Some(Value::Object(_)) | Some(Value::Null) => {
                warn(&format!("[tune] nothing to set at {key}"));
                continue;
            }
            Some(Value::Array(_)) => Value::Array(raw.split(',').map(number).collect()),
            Some(Value::Number(_)) => number(raw),
            Some(Value::String(s)) if s.starts_with('#') => {
                Value::String(format!("#{}", raw.strip_prefix('#').unwrap_or(raw)))
            }
            Some(_) => Value::String(raw.clone()),
        };
        let mut at = &mut *root;
        for k in parents {
            at = child_mut(at, k).expect("walked above");
        }
        *child_mut(at, last).expect("walked above") = new;
    }
    match out {
        Some(v) => Cow::Owned(v),
        None => Cow::Borrowed(base),
    }
}

/// `base` with `tune`'s entries under `group.` applied: a copy, or `base` itself when none apply. A value takes
/// the type of what it replaces: a number, a list of numbers (`0.85,0.95`), a colour (`8FB4EE` for `#8FB4EE`) or
/// text. An entry that names nothing is said on the console and left out.
pub fn apply_tune<'a>(group: &str, base: &'a Value, tune: &[(String, String)]) -> Cow<'a, Value> {
    apply_tune_with(group, base, tune, &mut |m| eprintln!("{m}"))
}

static ASKED: OnceLock<Vec<(String, String)>> = OnceLock::new();

/// Sets the table `tuned` reads, once, from the query's `tune` text (the caller decides whether there is one).
pub fn set_tune(text: &str) {
    let _ = ASKED.set(parse_tune(text));
}

/// `base` as `?tune=` asks for it on the dev server (or the benchmark's build); `base` itself otherwise.
pub fn tuned<'a>(group: &str, base: &'a Value) -> Cow<'a, Value> {
    match ASKED.get() {
        Some(t) if !t.is_empty() => apply_tune(group, base, t),
        _ => Cow::Borrowed(base),
    }
}

fn apply_entry_tune_with<'a>(
    key: &str,
    entry: &'a Value,
    tune: &[(String, String)],
    warn: &mut dyn FnMut(&str),
) -> Cow<'a, Value> {
    let prefix = format!("{key}.");
    let own: Vec<(String, String)> = tune
        .iter()
        .filter(|(path, _)| {
            path.strip_prefix(&prefix)
                .is_some_and(|f| child(entry, f).is_some())
        })
        .cloned()
        .collect();
    if own.is_empty() {
        Cow::Borrowed(entry)
    } else {
        apply_tune_with(key, entry, &own, warn)
    }
}

/// `entry` (the asset manifest's, under `key`) with `tune`'s entries that name `key` and then one of the entry's own
/// fields: a copy, or `entry` itself when none do. (`material.floor.wood.color` is `material.floor.wood`'s colour, and
/// nothing of `material.floor`'s, which has no `wood`: said of neither.)
pub fn apply_entry_tune<'a>(
    key: &str,
    entry: &'a Value,
    tune: &[(String, String)],
) -> Cow<'a, Value> {
    apply_entry_tune_with(key, entry, tune, &mut |m| eprintln!("{m}"))
}

/// A manifest entry as `?tune=` asks for it on the dev server (or the benchmark's build); `entry` itself otherwise.
pub fn tuned_entry<'a>(key: &str, entry: &'a Value) -> Cow<'a, Value> {
    match ASKED.get() {
        Some(t) if !t.is_empty() => apply_entry_tune(key, entry, t),
        _ => Cow::Borrowed(entry),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn t(text: &str) -> Vec<(String, String)> {
        parse_tune(text)
    }

    fn pair(a: &str, b: &str) -> (String, String) {
        (a.to_string(), b.to_string())
    }

    #[test]
    fn reads_paths_and_values_as_written() {
        assert_eq!(
            t("lawn.tip:1.12; look.vignette:0.8;key.7.5.sky:0.2;;odd"),
            vec![
                pair("lawn.tip", "1.12"),
                pair("look.vignette", "0.8"),
                pair("key.7.5.sky", "0.2")
            ]
        );
    }

    #[test]
    fn a_value_takes_the_type_of_what_it_replaces() {
        let base = json!({ "tip": 1.35, "sky": [0.3, 0.75], "colour": "#A9C4E4", "name": "lawn", "deep": { "x": 1 } });
        let mut said = 0;
        let out = apply_tune_with(
            "lawn",
            &base,
            &t("lawn.tip:1.12;lawn.sky:0.85,0.95;lawn.colour:8FB4EE;lawn.name:calm;lawn.deep.x:2"),
            &mut |_| said += 1,
        );
        assert_eq!(
            *out,
            json!({ "tip": 1.12, "sky": [0.85, 0.95], "colour": "#8FB4EE", "name": "calm", "deep": { "x": 2 } })
        );
        assert_eq!(said, 0);
        // (A copy: the constants stay as written.)
        assert_eq!(base["tip"], json!(1.35));
        assert_eq!(base["deep"]["x"], json!(1));
    }

    #[test]
    fn another_groups_entries_and_names_of_nothing_change_nothing() {
        let base = json!({ "tip": 1.35 });
        assert!(matches!(
            apply_tune("lawn", &base, &t("look.tip:2")),
            Cow::Borrowed(_)
        ));
        let mut said = 0;
        let out = apply_tune_with("lawn", &base, &t("lawn.top:2"), &mut |_| said += 1);
        assert_eq!(*out, base);
        assert_eq!(said, 1);
    }

    #[test]
    fn a_keyframe_is_named_by_its_hour_dots_and_all() {
        let key = json!({ "hour": 7.5, "sky": 0.12 });
        let mut said = 0;
        assert_eq!(
            apply_tune_with("key.7.5", &key, &t("key.7.5.sky:0.2"), &mut |_| said += 1)["sky"],
            json!(0.2)
        );
        // (An hour 7's would take it for its own `5.sky`, which it hasn't.)
        let seven = json!({ "hour": 7, "sky": 0.12 });
        let out = apply_tune_with("key.7", &seven, &t("key.7.5.sky:0.2"), &mut |_| said += 1);
        assert_eq!(out["sky"], json!(0.12));
        assert_eq!(said, 1);
    }

    #[test]
    fn a_manifest_entry_is_tuned_by_its_key_and_one_of_its_own_fields() {
        let wood = json!({ "type": "material", "color": "#FFFFFF", "texture": "textures/floor_wood/albedo.jpg", "uvScale": 0.53 });
        let tune = t(
            "material.floor.wood.color:D9C8B4;material.floor.wood.uvScale:0.36;material.floor.wood.texture:../floor_wood.calm/albedo.jpg;material.floor.wood.sheen:1",
        );
        // (A field the entry hasn't is nobody's, and said of nobody: a longer key's entry reads so from a shorter key.)
        let mut said = 0;
        let out = apply_entry_tune_with("material.floor.wood", &wood, &tune, &mut |_| said += 1);
        assert_eq!(
            *out,
            json!({ "type": "material", "color": "#D9C8B4", "texture": "../floor_wood.calm/albedo.jpg", "uvScale": 0.36 })
        );
        assert_eq!(said, 0);
        assert_eq!(wood["color"], json!("#FFFFFF"));
        let floor = json!({ "type": "material", "color": "#FFFFFF" });
        let out = apply_entry_tune_with("material.floor", &floor, &tune, &mut |_| said += 1);
        assert!(matches!(out, Cow::Borrowed(_)));
        assert_eq!(said, 0);
    }

    #[test]
    fn nothing_is_tuned_outside_the_dev_server() {
        let base = json!({ "tip": 1.35 });
        assert!(matches!(tuned("lawn", &base), Cow::Borrowed(_)));
        assert!(matches!(
            tuned_entry("material.floor.wood", &base),
            Cow::Borrowed(_)
        ));
    }
}
