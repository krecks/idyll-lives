//! Token sampling and sentence rules: a port of web/src/llm/generate.ts:168-212,275-294,429-516 (W0-101).

use std::collections::{BTreeMap, HashSet};

use crate::llm_chat::{GenParams, LlmTokenizer};

/// JavaScript's `\s` for one character.
fn is_js_space(c: char) -> bool {
    (c.is_whitespace() && c != '\u{85}') || c == '\u{feff}'
}

fn is_end_mark(c: char) -> bool {
    matches!(c, '.' | '!' | '?' | '…')
}

/// A closing quote or bracket after a sentence end.
fn is_closer(c: char) -> bool {
    matches!(c, '"' | '\'' | '”' | '’' | ')' | ']')
}

/// How many sentences `text` has finished: a run of `.!?…`, closing quotes or brackets, then a space or the end.
/// (`/[.!?…]+["'”’)\]]*(?=\s|$)/g`, counted by hand: the regex-lite crate has no lookahead.)
pub fn sentences_in(text: &str) -> usize {
    let chars: Vec<char> = text.chars().collect();
    let mut count = 0;
    let mut i = 0;
    while i < chars.len() {
        if !is_end_mark(chars[i]) {
            i += 1;
            continue;
        }
        while i < chars.len() && is_end_mark(chars[i]) {
            i += 1;
        }
        while i < chars.len() && is_closer(chars[i]) {
            i += 1;
        }
        // Backing off inside the run never finds a space after it, so a failed run is skipped whole.
        if i == chars.len() || is_js_space(chars[i]) {
            count += 1;
        }
    }
    count
}

/// Plain speech: Latin letters (with accents), digits, spaces and plain punctuation (as `talk/clean.ts` keeps).
fn is_plain(t: &str) -> bool {
    !t.is_empty()
        && t.chars().all(|c| {
            c.is_ascii_alphanumeric()
                || matches!(c, '\u{C0}'..='\u{D6}' | '\u{D8}'..='\u{F6}' | '\u{F8}'..='\u{FF}')
                || matches!(
                    c,
                    ' ' | '.' | ',' | '!' | '?' | '\'' | '’' | '-' | '—' | '…' | ':' | ';'
                )
        })
}

/// A sentence's end with a closing quote or bracket in one token (`."`, `!”`): the punctuation alone
/// stands in for it. `/^(\s?[.!?…]+)["'”’」』)\]]+\s*$/`, group 1.
fn end_and_quote(t: &str) -> Option<String> {
    let chars: Vec<char> = t.chars().collect();
    let mut i = 0;
    if chars.first().is_some_and(|&c| is_js_space(c)) {
        i = 1;
    }
    let run = i;
    while i < chars.len() && is_end_mark(chars[i]) {
        i += 1;
    }
    if i == run {
        return None;
    }
    let end = i;
    while i < chars.len() && (is_closer(chars[i]) || matches!(chars[i], '」' | '』')) {
        i += 1;
    }
    if i == end {
        return None;
    }
    if !chars[i..].iter().all(|&c| is_js_space(c)) {
        return None;
    }
    Some(chars[..end].iter().collect())
}

/// For writing plain speech only: the tokens that aren't plain (special tokens, quotes, line breaks,
/// emoji, other scripts), and those that end a sentence with a quote, each with the plain
/// punctuation token written instead.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PlainOnly {
    pub barred: Vec<u32>,
    /// Token id to its plain stand-in (ids are added in ascending order, as the TS map was filled).
    pub ends: BTreeMap<u32, u32>,
}

/// One pass over the vocabulary (the TS caches it per engine in a `WeakMap`; the caller keeps the result here).
pub fn plain_tokens(
    tokenizer: &dyn LlmTokenizer,
    stop_ids: &HashSet<u32>,
    vocab: u32,
) -> PlainOnly {
    let mut p = PlainOnly::default();
    for id in 0..vocab {
        if stop_ids.contains(&id) {
            p.barred.push(id);
            continue;
        }
        let t = tokenizer.decode(&[id], true);
        if is_plain(&t) {
            continue;
        }
        let plain = match end_and_quote(&t) {
            Some(end) => tokenizer.encode(&end, false),
            None => Vec::new(),
        };
        if plain.len() == 1 {
            p.ends.insert(id, plain[0]);
        } else {
            p.barred.push(id);
        }
    }
    p
}

/// The raw logits of a step: float32, or float16 as its 16 bits.
#[derive(Clone, Copy, Debug)]
pub enum Logits<'a> {
    F32(&'a [f32]),
    Half(&'a [u16]),
}

/// The last `vocab` logits as float32 (copied: the tensor is freed). The variant of `data` says whether it is half.
pub fn last_row(data: Logits, vocab: usize) -> Vec<f32> {
    match data {
        Logits::F32(d) => d[d.len() - vocab..].to_vec(),
        Logits::Half(d) => d[d.len() - vocab..]
            .iter()
            .map(|&h| half_to_float(h) as f32)
            .collect(),
    }
}

/// A float16 (its bits) as a number.
pub fn half_to_float(h: u16) -> f64 {
    let s = if h & 0x8000 != 0 { -1.0 } else { 1.0 };
    let e = ((h >> 10) & 0x1f) as i32;
    let f = (h & 0x3ff) as f64;
    if e == 0 {
        return s * libm::pow(2.0, -14.0) * (f / 1024.0);
    }
    if e == 31 {
        return if f != 0.0 {
            f64::NAN
        } else {
            s * f64::INFINITY
        };
    }
    s * libm::pow(2.0, (e - 15) as f64) * (1.0 + f / 1024.0)
}

/// The position rule of `generate`: a prompt that fills the model's positions is refused, and the
/// reply stops where they end. Gives the most tokens the reply may have.
pub fn reply_room(
    prompt_tokens: usize,
    positions: usize,
    max_tokens: usize,
) -> Result<usize, String> {
    if prompt_tokens >= positions {
        return Err(format!(
            "prompt of {prompt_tokens} tokens: the model reads {positions}"
        ));
    }
    Ok(max_tokens.min(positions - prompt_tokens))
}

/// Token count of some text (prompt budgets).
pub fn count_tokens(tokenizer: &dyn LlmTokenizer, text: &str) -> usize {
    tokenizer.encode(text, false).len()
}

/// Where the first of `stops` is in `text` (a UTF-16 index, as `indexOf` gives), or -1.
pub fn first_of(text: &str, stops: Option<&[String]>) -> i64 {
    let mut first = -1i64;
    for s in stops.unwrap_or(&[]) {
        let at = if s.is_empty() {
            -1
        } else {
            text.find(s.as_str())
                .map_or(-1, |b| text[..b].encode_utf16().count() as i64)
        };
        if at >= 0 && (first < 0 || at < first) {
            first = at;
        }
    }
    first
}

/// `sample`'s `seen`: set when the draw skipped a NaN or +Infinity (-Infinity is a barred token).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Seen {
    pub non_finite: bool,
}

/// The next token: repetition penalty on tokens already written, then the likeliest (temperature
/// 0) or a draw among the top-k, top-p tokens at the temperature. `seen.non_finite`: set when the
/// draw skipped a NaN or +Infinity (-Infinity is a barred token).
pub fn sample(
    logits: &mut [f32],
    p: &GenParams,
    written: &[u32],
    rand: &mut dyn FnMut() -> f64,
    mut seen: Option<&mut Seen>,
) -> usize {
    let scores = logits;
    if p.repetition_penalty != 1.0 {
        let mut done = HashSet::new();
        for &id in written {
            if !done.insert(id) {
                continue;
            }
            if let Some(slot) = scores.get_mut(id as usize) {
                let s = *slot as f64;
                *slot = (if s > 0.0 {
                    s / p.repetition_penalty
                } else {
                    s * p.repetition_penalty
                }) as f32;
            }
        }
    }
    if p.temperature <= 0.0 {
        return argmax(scores);
    }
    // The top k in a min-heap (its root is the weakest kept token), then best first.
    let k = p.top_k.min(scores.len() as f64).max(1.0);
    let mut top: Vec<usize> = Vec::new();
    for i in 0..scores.len() {
        let s = scores[i];
        if !s.is_finite() {
            if s != f32::NEG_INFINITY
                && let Some(seen) = seen.as_deref_mut()
            {
                seen.non_finite = true;
            }
            continue;
        }
        if top.len() as f64 == k {
            if s <= scores[top[0]] {
                continue;
            }
            top[0] = i;
            // Sift the new token down to where it belongs.
            let mut at = 0;
            loop {
                let left = at * 2 + 1;
                let right = left + 1;
                let mut small = at;
                if (left as f64) < k && scores[top[left]] < scores[top[small]] {
                    small = left;
                }
                if (right as f64) < k && scores[top[right]] < scores[top[small]] {
                    small = right;
                }
                if small == at {
                    break;
                }
                top.swap(at, small);
                at = small;
            }
        } else {
            top.push(i);
            // Sift it up.
            let mut at = top.len() - 1;
            while at > 0 {
                let parent = (at - 1) >> 1;
                if scores[top[parent]] <= scores[top[at]] {
                    break;
                }
                top.swap(at, parent);
                at = parent;
            }
        }
    }
    if top.is_empty() {
        return argmax(scores);
    }
    // Ties in token order, so a seed draws the same token as the sorted list did.
    top.sort_by(|&a, &b| {
        let d = scores[b] as f64 - scores[a] as f64;
        if d > 0.0 {
            std::cmp::Ordering::Greater
        } else if d < 0.0 {
            std::cmp::Ordering::Less
        } else {
            a.cmp(&b)
        }
    });
    let max = scores[top[0]] as f64;
    let weights: Vec<f64> = top
        .iter()
        .map(|&i| libm::exp((scores[i] as f64 - max) / p.temperature))
        .collect();
    let total: f64 = weights.iter().fold(0.0, |a, b| a + b);
    // Of those, the fewest that together are at least `top_p` likely.
    let mut keep = 0;
    let mut acc = 0.0;
    while keep < top.len() && acc < p.top_p * total {
        acc += weights[keep];
        keep += 1;
    }
    keep = keep.max(1);
    let kept: f64 = weights[..keep].iter().fold(0.0, |a, b| a + b);
    let mut r = rand() * kept;
    for j in 0..keep {
        r -= weights[j];
        if r <= 0.0 {
            return top[j];
        }
    }
    top[keep - 1]
}

/// The index of the largest value (the first of equals).
pub fn argmax(xs: &[f32]) -> usize {
    let mut best = 0;
    for i in 1..xs.len() {
        if xs[i] > xs[best] {
            best = i;
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;
    use client_base::noise::mulberry32;

    fn params(max_tokens: f64) -> GenParams {
        GenParams {
            max_tokens,
            temperature: 0.0,
            top_k: 1.0,
            top_p: 1.0,
            repetition_penalty: 1.0,
            seed: 1.0,
            stop_at_newline: None,
            stop_at: None,
            avoid_start: None,
            sentences: None,
        }
    }

    // The three llmPositions cases, through the position rule (the stand-in model writes one token per prompt character).
    #[test]
    fn a_reply_stops_where_the_positions_end() {
        assert_eq!(reply_room(3, 10, 50), Ok(7));
    }

    #[test]
    fn a_shorter_reply_asked_for_is_as_long_as_asked() {
        assert_eq!(reply_room(3, 10, 4), Ok(4));
    }

    #[test]
    fn a_prompt_that_fills_the_positions_is_refused() {
        let e = reply_room(10, 10, 4).unwrap_err();
        assert!(e.contains("the model reads 10"));
    }

    #[test]
    fn sentences() {
        assert_eq!(sentences_in("Hi. There! Ok"), 2);
        assert_eq!(sentences_in("He said \"no.\" Then left."), 2);
        assert_eq!(sentences_in("3.5 apples"), 0);
        assert_eq!(sentences_in("Wait..."), 1);
    }

    #[test]
    fn half_floats() {
        assert_eq!(half_to_float(0x3c00), 1.0);
        assert_eq!(half_to_float(0xc000), -2.0);
        assert!(half_to_float(0x7e00).is_nan());
    }

    #[test]
    fn greedy_and_penalty() {
        let mut l = [1.0f32, 3.0, 2.0];
        let mut r = || 0.5;
        assert_eq!(sample(&mut l, &params(5.0), &[], &mut r, None), 1);
        let mut pen = params(5.0);
        pen.repetition_penalty = 2.0;
        let mut l = [1.0f32, 3.0, 2.0];
        assert_eq!(sample(&mut l, &pen, &[1], &mut r, None), 2);
    }

    #[test]
    fn draws_within_top_k_and_seeds_repeat() {
        let mut p = params(5.0);
        p.temperature = 1.0;
        p.top_k = 2.0;
        let draw = || {
            let mut g = mulberry32(7.0);
            let mut r = move || g.next();
            let mut l = [0.0f32, 5.0, 4.0, f32::NAN, 1.0];
            let mut seen = Seen::default();
            let id = sample(&mut l, &p, &[], &mut r, Some(&mut seen));
            (id, seen.non_finite)
        };
        let (id, nf) = draw();
        assert!(id == 1 || id == 2);
        assert!(nf);
        assert_eq!(draw().0, id);
    }

    #[test]
    fn first_of_stops() {
        let s = vec!["b".to_string(), String::new(), "a".to_string()];
        assert_eq!(first_of("xxab", Some(&s)), 2);
        assert_eq!(first_of("xx", Some(&s)), -1);
        assert_eq!(first_of("xx", None), -1);
    }

    #[test]
    fn golden_from_ts() {
        // bun -e: 12 draws of the TS `sample` at MODEL's defaults, mulberry32(5), and `sentencesIn`.
        let p = crate::llm_chat::MODEL.defaults;
        let mut g = mulberry32(5.0);
        let mut r = move || g.next();
        let got: Vec<usize> = (0..12)
            .map(|s| {
                let mut l: Vec<f32> = (0..64)
                    .map(|i| {
                        (libm::sin(i as f64 * 1.7 + s as f64) * 3.0 + (i % 7) as f64 * 0.2) as f32
                    })
                    .collect();
                sample(&mut l, &p, &[3, 5, 5, 9], &mut r, None)
            })
            .collect();
        assert_eq!(got, [53, 15, 48, 51, 6, 31, 16, 4, 44, 40, 25, 54]);
        assert_eq!(sentences_in("Yes!) no.\u{201d} x?!\u{a0}y \u{2026}"), 4);
    }
}
