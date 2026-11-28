//! JavaScript's rules the ports need: rounding, 32-bit integer operations, numbers as text and back, `JSON.stringify`,
//! objects that keep their keys' order, and a field that is missing, `null` or set.

use std::fmt;
use std::io;
use std::marker::PhantomData;

use serde::de::{Deserialize, Deserializer, MapAccess, Visitor};
use serde::ser::{Serialize, SerializeMap, Serializer};

/// `Math.round`: the nearest whole number, a half going up (`-2.5` gives `-2`; Rust's `round` gives `-3`).
pub fn round(x: f64) -> f64 {
    let floor = x.floor();
    if x - floor >= 0.5 { floor + 1.0 } else { floor }
}

/// `x >>> 0`: a number as an unsigned 32-bit integer (wrapping; NaN and the infinities give 0).
pub fn to_uint32(x: f64) -> u32 {
    if !x.is_finite() {
        return 0;
    }
    x.trunc().rem_euclid(4_294_967_296.0) as u32
}

/// `x | 0`: a number as a signed 32-bit integer (wrapping; NaN and the infinities give 0).
pub fn to_int32(x: f64) -> i32 {
    to_uint32(x) as i32
}

/// `Math.imul`: the low 32 bits of a product.
pub fn imul(a: i32, b: i32) -> i32 {
    a.wrapping_mul(b)
}

/// `Math.fround`: the nearest 32-bit float, as a 64-bit one.
pub fn fround(x: f64) -> f64 {
    x as f32 as f64
}

/// A number as JavaScript writes it (`String(x)`, `JSON.stringify`): `1`, not `1.0`; an exponent from `1e+21` up and
/// below `1e-6`.
pub fn number_to_string(x: f64) -> String {
    if x.is_nan() {
        return "NaN".into();
    }
    if x.is_infinite() {
        return if x > 0.0 {
            "Infinity".into()
        } else {
            "-Infinity".into()
        };
    }
    if x == 0.0 {
        return "0".into();
    }
    let size = x.abs();
    if (1e-6..1e21).contains(&size) {
        return format!("{x}");
    }
    // Rust writes `1e21` and `1.5e-7`; JavaScript puts a plus on a positive exponent.
    let text = format!("{x:e}");
    match text.split_once('e') {
        Some((digits, exponent)) if !exponent.starts_with('-') => format!("{digits}e+{exponent}"),
        _ => text,
    }
}

/// The digits of `x.abs()` with `digits` decimals, a tie going up as JavaScript's `toFixed` and `Intl` take it
/// (Rust's `{:.n}` takes a tie to the even digit: `0.03125` at 4 decimals is `0.0312` there, `0.0313` in JavaScript).
fn fixed(x: f64, digits: u32) -> String {
    assert!(digits <= 20, "to_fixed: at most 20 decimals");
    let x = x.abs();
    // A binary number is a decimal tie at `digits` only when `x * 2^(digits + 1)` is an odd whole number.
    let doubled = x * 2f64.powi(digits as i32 + 1);
    if doubled < 9_007_199_254_740_992.0 && doubled.fract() == 0.0 && doubled % 2.0 == 1.0 {
        let scaled = (doubled as u128 * 5u128.pow(digits)).div_ceil(2);
        let text = format!("{scaled:0width$}", width = digits as usize + 1);
        let (whole, part) = text.split_at(text.len() - digits as usize);
        return if digits == 0 {
            whole.to_string()
        } else {
            format!("{whole}.{part}")
        };
    }
    format!("{x:.prec$}", prec = digits as usize)
}

/// `x.toFixed(digits)`, `digits` up to 20: `(0.03125).toFixed(4)` is `0.0313`, `(-2.5).toFixed(0)` is `-3`.
pub fn to_fixed(x: f64, digits: u32) -> String {
    if !x.is_finite() || x.abs() >= 1e21 {
        return number_to_string(x);
    }
    let sign = if x < 0.0 { "-" } else { "" };
    format!("{sign}{}", fixed(x, digits))
}

/// `x.toLocaleString('en-US')` and `new Intl.NumberFormat('en-US').format(x)`: thousands in groups, at most three
/// decimals (`1234567.891` is `1,234,567.891`, `1234.5678` is `1,234.568`).
pub fn group_en_us(x: f64) -> String {
    if x.is_nan() {
        return "NaN".into();
    }
    let sign = if x.is_sign_negative() { "-" } else { "" };
    if x.is_infinite() {
        return format!("{sign}∞");
    }
    let text = fixed(x, 3);
    let (whole, part) = text.split_once('.').unwrap_or((&text, ""));
    let part = part.trim_end_matches('0');
    let mut out = String::from(sign);
    for (i, digit) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(digit);
    }
    if !part.is_empty() {
        out.push('.');
        out.push_str(part);
    }
    out
}

/// `parseInt(text, radix)` with a radix from 2 to 36: leading spaces and a sign are taken, then the digits up to the
/// first character that is none (`12px` is 12); `0x` is skipped at radix 16. NaN with no digit.
pub fn parse_int(text: &str, radix: u32) -> f64 {
    assert!((2..=36).contains(&radix), "parse_int: radix 2 to 36");
    let text = text.trim_start_matches(|c: char| c.is_whitespace() || c == '\u{feff}');
    let (sign, text) = match text.strip_prefix('-') {
        Some(rest) => (-1.0, rest),
        None => (1.0, text.strip_prefix('+').unwrap_or(text)),
    };
    let text = match radix {
        16 => text
            .strip_prefix("0x")
            .or_else(|| text.strip_prefix("0X"))
            .unwrap_or(text),
        _ => text,
    };
    let mut value = f64::NAN;
    for digit in text.chars().map_while(|c| c.to_digit(radix)) {
        let so_far = if value.is_nan() { 0.0 } else { value };
        value = so_far * radix as f64 + digit as f64;
    }
    sign * value
}

/// `Number(text)`: the whole text as a number, spaces round it dropped. Empty is 0; `0x`, `0o` and `0b` are read;
/// anything else that is not a decimal number (`12px`, `inf`, `1_0`) is NaN.
pub fn to_number(text: &str) -> f64 {
    let text = text.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}');
    if text.is_empty() {
        return 0.0;
    }
    for (prefix, radix) in [
        ("0x", 16),
        ("0X", 16),
        ("0o", 8),
        ("0O", 8),
        ("0b", 2),
        ("0B", 2),
    ] {
        if let Some(digits) = text.strip_prefix(prefix) {
            let whole = !digits.is_empty() && digits.chars().all(|c| c.is_digit(radix));
            return if whole {
                parse_int(digits, radix)
            } else {
                f64::NAN
            };
        }
    }
    let unsigned = text.strip_prefix(['+', '-']).unwrap_or(text);
    if unsigned == "Infinity" {
        return if text.starts_with('-') {
            f64::NEG_INFINITY
        } else {
            f64::INFINITY
        };
    }
    // Rust's parser also takes `inf`, `nan` and `infinity`: only digits, one point and an exponent go to it.
    let (mantissa, exponent) = match unsigned.split_once(['e', 'E']) {
        Some((mantissa, exponent)) => (
            mantissa,
            Some(exponent.strip_prefix(['+', '-']).unwrap_or(exponent)),
        ),
        None => (unsigned, None),
    };
    let digits = |part: &str| part.chars().all(|c| c.is_ascii_digit());
    let (whole, part) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let decimal = digits(whole) && digits(part) && !(whole.is_empty() && part.is_empty());
    if !decimal || exponent.is_some_and(|e| e.is_empty() || !digits(e)) {
        return f64::NAN;
    }
    text.parse().unwrap_or(f64::NAN)
}

/// `n.toString(radix)` of a whole number that is not negative, radix 2 to 36, in lower case (`(35).toString(36)` is `z`).
pub fn to_radix(mut n: u64, radix: u32) -> String {
    assert!((2..=36).contains(&radix), "to_radix: radix 2 to 36");
    let mut digits = Vec::new();
    loop {
        digits.push(
            char::from_digit((n % radix as u64) as u32, radix).expect("a digit below the radix"),
        );
        n /= radix as u64;
        if n == 0 {
            break;
        }
    }
    digits.iter().rev().collect()
}

/// Writes floats as JavaScript does (`1`, not `1.0`).
struct JsNumbers;

impl serde_json::ser::Formatter for JsNumbers {
    fn write_f32<W: ?Sized + io::Write>(&mut self, writer: &mut W, value: f32) -> io::Result<()> {
        writer.write_all(number_to_string(value as f64).as_bytes())
    }

    fn write_f64<W: ?Sized + io::Write>(&mut self, writer: &mut W, value: f64) -> io::Result<()> {
        writer.write_all(number_to_string(value).as_bytes())
    }
}

/// `JSON.stringify(value)`: no spaces, numbers as JavaScript writes them, `None` fields marked `skip_serializing_if`
/// left out as `undefined` is. A struct's fields come in their declared order, so a type that is hashed through this
/// declares them in the order the TypeScript builds the object; a `Record` keeps its own order.
pub fn stringify<T: Serialize + ?Sized>(value: &T) -> String {
    let mut out = Vec::new();
    value
        .serialize(&mut serde_json::Serializer::with_formatter(
            &mut out, JsNumbers,
        ))
        .expect("the client's own types are JSON");
    String::from_utf8(out).expect("JSON is UTF-8")
}

/// A field of a change-only update (`field?: T | null`): missing is `None` (unchanged), `null` is `Some(None)`
/// (cleared), a value is `Some(Some(value))`. A plain `Option<T>` reads missing and `null` as the same thing.
/// On the field: `#[serde(default, deserialize_with = "client_base::js::patch", skip_serializing_if = "Option::is_none")]`.
pub fn patch<'de, T: Deserialize<'de>, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Option<T>>, D::Error> {
    Option::<T>::deserialize(deserializer).map(Some)
}

/// A JavaScript object used as a map (`Record<string, T>`) whose entries are walked (`Object.entries`, `Object.keys`,
/// `for in`): the keys keep the order they were written in, in the file and in the code. (A `HashMap` has no order, a
/// `BTreeMap` sorts; either changes a seeded draw over the entries.) Read it from the JSON text, not through
/// `serde_json::Value`, which sorts.
/// shortcut: keys that are whole numbers are not moved to the front as JavaScript moves them, use a `BTreeMap<u32, T>` for a `Record<number, T>`.
#[derive(Clone, Debug, PartialEq)]
pub struct Record<T>(Vec<(String, T)>);

impl<T> Record<T> {
    pub fn new() -> Self {
        Record(Vec::new())
    }

    pub fn get(&self, key: &str) -> Option<&T> {
        self.0.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    /// `record[key] = value`: a key already there keeps its place.
    pub fn set(&mut self, key: &str, value: T) {
        match self.0.iter_mut().find(|(k, _)| k == key) {
            Some(entry) => entry.1 = value,
            None => self.0.push((key.to_string(), value)),
        }
    }

    /// `delete record[key]`.
    pub fn remove(&mut self, key: &str) -> Option<T> {
        let at = self.0.iter().position(|(k, _)| k == key)?;
        Some(self.0.remove(at).1)
    }

    /// `Object.entries(record)`.
    pub fn entries(&self) -> impl Iterator<Item = (&str, &T)> {
        self.0.iter().map(|(k, v)| (k.as_str(), v))
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl<T> Default for Record<T> {
    fn default() -> Self {
        Record::new()
    }
}

impl<T> FromIterator<(String, T)> for Record<T> {
    /// `Object.fromEntries`.
    fn from_iter<I: IntoIterator<Item = (String, T)>>(entries: I) -> Self {
        let mut record = Record::new();
        for (key, value) in entries {
            record.set(&key, value);
        }
        record
    }
}

impl<T: Serialize> Serialize for Record<T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(self.0.len()))?;
        for (key, value) in &self.0 {
            map.serialize_entry(key, value)?;
        }
        map.end()
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Record<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Entries<T>(PhantomData<T>);

        impl<'de, T: Deserialize<'de>> Visitor<'de> for Entries<T> {
            type Value = Record<T>;

            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("an object")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Record<T>, A::Error> {
                let mut record = Record::new();
                while let Some((key, value)) = map.next_entry::<String, T>()? {
                    record.set(&key, value);
                }
                Ok(record)
            }
        }

        deserializer.deserialize_map(Entries(PhantomData))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounds_a_half_up() {
        // Expected values are V8's `Math.round`.
        for (x, want) in [
            (2.5, 3.0),
            (-2.5, -2.0),
            (-0.5, 0.0),
            (0.5, 1.0),
            (1.4, 1.0),
            (-1.6, -2.0),
            (0.49999999999999994, 0.0),
            (4503599627370497.0, 4503599627370497.0),
        ] {
            assert_eq!(round(x), want, "{x}");
        }
        assert!(round(f64::NAN).is_nan());
    }

    #[test]
    fn wraps_to_32_bits() {
        assert_eq!(to_uint32(-1.0), 4_294_967_295);
        assert_eq!(to_uint32(4_294_967_296.0 + 5.9), 5);
        assert_eq!(to_int32(2_147_483_648.0), -2_147_483_648);
        assert_eq!(to_int32(-1.9), -1);
        assert_eq!(to_int32(f64::NAN), 0);
        assert_eq!(to_int32(f64::INFINITY), 0);
        assert_eq!(imul(0x7fff_ffff, 2), -2);
        assert_eq!(fround(0.1), 0.10000000149011612);
    }

    #[test]
    fn writes_numbers_as_javascript_does() {
        // Expected text is V8's `String(x)`.
        for (x, want) in [
            (1.0, "1"),
            (-0.0, "0"),
            (0.1, "0.1"),
            (-12.5, "-12.5"),
            (1e21, "1e+21"),
            (1.5e22, "1.5e+22"),
            (123456789012345680000.0, "123456789012345680000"),
            (0.000001, "0.000001"),
            (1e-7, "1e-7"),
            (1.5e-7, "1.5e-7"),
            (f64::NAN, "NaN"),
            (f64::NEG_INFINITY, "-Infinity"),
        ] {
            assert_eq!(number_to_string(x), want);
        }
    }

    #[test]
    fn fixes_decimals_as_javascript_does() {
        // Expected text is JavaScript's `x.toFixed(n)`.
        for (x, digits, want) in [
            (0.03125, 4, "0.0313"),
            (2.5, 0, "3"),
            (-2.5, 0, "-3"),
            (0.5, 0, "1"),
            (1.005, 2, "1.00"),
            (1.45, 1, "1.4"),
            (8.345, 2, "8.35"),
            (123.456, 1, "123.5"),
            (0.000001, 7, "0.0000010"),
            (-0.0001, 2, "-0.00"),
            (-0.0, 2, "0.00"),
            (1e21, 2, "1e+21"),
        ] {
            assert_eq!(to_fixed(x, digits), want, "{x} at {digits}");
        }
    }

    #[test]
    fn groups_thousands_as_en_us() {
        // Expected text is JavaScript's `x.toLocaleString('en-US')`.
        for (x, want) in [
            (1234567.891, "1,234,567.891"),
            (1234.5678, "1,234.568"),
            (999.0, "999"),
            (1000.0, "1,000"),
            (-1234567.0, "-1,234,567"),
            (0.0005, "0.001"),
            (1e21, "1,000,000,000,000,000,000,000"),
            (0.0, "0"),
        ] {
            assert_eq!(group_en_us(x), want, "{x}");
        }
    }

    #[test]
    fn reads_and_writes_whole_numbers_in_a_radix() {
        // Expected values are JavaScript's `parseInt(text, radix)` and `n.toString(radix)`.
        assert_eq!(parse_int("zz", 36), 1295.0);
        assert_eq!(parse_int("  -1z!", 36), -71.0);
        assert_eq!(parse_int("0x1f", 16), 31.0);
        assert_eq!(parse_int("12px", 10), 12.0);
        assert_eq!(parse_int("+7", 10), 7.0);
        assert!(parse_int("", 36).is_nan());
        assert!(parse_int("-", 36).is_nan());
        assert_eq!(to_radix(4_294_967_295, 36), "1z141z3");
        assert_eq!(to_radix(35, 36), "z");
        assert_eq!(to_radix(0, 36), "0");
        assert_eq!(to_radix(255, 16), "ff");
    }

    #[test]
    fn reads_a_text_as_a_number() {
        // Expected values are JavaScript's `Number(text)`.
        for (text, want) in [
            ("", 0.0),
            (" 12 ", 12.0),
            ("1e3", 1000.0),
            ("1e+2", 100.0),
            ("0x10", 16.0),
            ("0X1F", 31.0),
            ("0b101", 5.0),
            ("0o17", 15.0),
            (".5", 0.5),
            ("5.", 5.0),
            ("+3", 3.0),
            ("+.5e-2", 0.005),
            ("Infinity", f64::INFINITY),
            ("+Infinity", f64::INFINITY),
            ("-Infinity", f64::NEG_INFINITY),
        ] {
            assert_eq!(to_number(text), want, "{text}");
        }
        for text in [
            "abc", "inf", "infinity", "nan", "NaN", "1_0", "-0x10", "1e", ".", "-", "12px",
        ] {
            assert!(to_number(text).is_nan(), "{text}");
        }
    }

    #[derive(serde::Serialize, serde::Deserialize, Debug, PartialEq)]
    struct Change {
        id: u32,
        size: f64,
        #[serde(
            default,
            deserialize_with = "patch",
            skip_serializing_if = "Option::is_none"
        )]
        job: Option<Option<String>>,
        #[serde(default)]
        weights: Record<f64>,
    }

    #[test]
    fn stringifies_as_javascript_does() {
        // Expected text is JavaScript's `JSON.stringify`.
        let change = Change {
            id: 3,
            size: 12.0,
            job: None,
            weights: [("wood".to_string(), 2.0), ("carpet".to_string(), 0.5)]
                .into_iter()
                .collect(),
        };
        assert_eq!(
            stringify(&change),
            r#"{"id":3,"size":12,"weights":{"wood":2,"carpet":0.5}}"#
        );
        assert_eq!(
            stringify(&(1.5e21, -0.0, f64::NAN, "a\"b\n", 0.1f32)),
            r#"[1.5e+21,0,null,"a\"b\n",0.10000000149011612]"#
        );
    }

    #[test]
    fn tells_a_cleared_field_from_an_unchanged_one() {
        let read = |text: &str| serde_json::from_str::<Change>(text).unwrap().job;
        assert_eq!(read(r#"{"id":1,"size":1}"#), None);
        assert_eq!(read(r#"{"id":1,"size":1,"job":null}"#), Some(None));
        assert_eq!(
            read(r#"{"id":1,"size":1,"job":"cook"}"#),
            Some(Some("cook".to_string()))
        );
    }

    #[test]
    fn a_record_keeps_the_order_of_its_keys() {
        let change: Change = serde_json::from_str(
            r#"{"id":1,"size":1,"weights":{"wood":1,"carpet":2,"tile":3,"wood":4}}"#,
        )
        .unwrap();
        let keys: Vec<&str> = change.weights.entries().map(|(k, _)| k).collect();
        assert_eq!(keys, ["wood", "carpet", "tile"]);
        assert_eq!(change.weights.get("wood"), Some(&4.0));
        let mut weights = change.weights;
        assert_eq!(weights.remove("carpet"), Some(2.0));
        weights.set("carpet", 5.0);
        assert_eq!(stringify(&weights), r#"{"wood":4,"tile":3,"carpet":5}"#);
    }
}
