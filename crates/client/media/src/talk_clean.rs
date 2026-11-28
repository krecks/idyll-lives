//! Cleaning a written line: a port of web/src/talk/clean.ts (W0-102).

use regex_lite::Regex;
use std::sync::LazyLock;

/// What a line is cleaned with.
#[derive(Debug, Clone, Default)]
pub struct CleanOptions {
    /// The speaker's first name (lines may start with it as a label).
    pub me: String,
    /// Other names that may appear (who they talk to): "Tom smiles…" is narration.
    pub names: Vec<String>,
    /// Words and phrases that reject a line (whole words, any case).
    pub blocklist: Vec<String>,
    /// Longest line kept, in characters (default 420).
    pub max_length: Option<usize>,
    /// The reply was cut short (its token limit or deadline): an unfinished last sentence goes (nothing finished, no line).
    pub cut: bool,
}

/// Sentences a line keeps at most.
pub const MAX_SENTENCES: usize = 5;

/// JavaScript's `\s` (as a class body): regex-lite's is ASCII only.
const WS: &str = "\t\n\u{0B}\u{0C}\r \u{A0}\u{1680}\u{2000}-\u{200A}\u{2028}\u{2029}\u{202F}\u{205F}\u{3000}\u{FEFF}";

fn is_js_space(c: char) -> bool {
    matches!(
        c,
        '\t' | '\n' | '\u{0B}' | '\u{0C}' | '\r' | ' ' | '\u{A0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200A}'
                | '\u{2028}'
                | '\u{2029}'
                | '\u{202F}'
                | '\u{205F}'
                | '\u{3000}'
                | '\u{FEFF}'
    )
}

/// JavaScript's `String.prototype.trim`.
fn trim(s: &str) -> &str {
    s.trim_matches(is_js_space)
}

fn re(p: &str) -> Regex {
    Regex::new(p).expect("valid pattern")
}

/// Characters a line may keep: Latin letters (with accents), digits, spaces and plain punctuation.
static ALLOWED: LazyLock<Regex> = LazyLock::new(|| {
    re("[^A-Za-z\u{C0}-\u{D6}\u{D8}-\u{F6}\u{F8}-\u{FF}0-9 .,!?'\u{2019}\\-\u{2014}\u{2026}:;]")
});
/// Verbs of narration after a name or pronoun ("Mia smiles", "She says").
const NARRATION_VERBS: &str = "says|said|smiles|smiled|laughs|laughed|nods|nodded|sighs|sighed|replies|replied|asks|asked|grins|grinned|looks|looked|whispers|whispered|shouts|shouted|thinks|thought|feels|felt|giggles|giggled|is|was|walks|turns|voice";

static TOKEN: LazyLock<Regex> = LazyLock::new(|| re(r"<\|[^|]*\|>"));
static STAR: LazyLock<Regex> = LazyLock::new(|| re(r"\*[^*]*\*"));
static PAREN: LazyLock<Regex> = LazyLock::new(|| re(r"\([^)]*\)"));
static BRACKET: LazyLock<Regex> = LazyLock::new(|| re(r"\[[^\]]*\]"));
const QUOTES: &str = "\"\u{201C}\u{201D}\u{AB}\u{BB}";
// `{2,}` counts UTF-16 units in JavaScript: a single astral character is two.
static QUOTED: LazyLock<Regex> = LazyLock::new(|| {
    re(&format!(
        "[{QUOTES}](?:([^{QUOTES}]{{2,}})|([\u{10000}-\u{10FFFF}]))[{QUOTES}]"
    ))
});
static QUOTE_CHARS: LazyLock<Regex> = LazyLock::new(|| re(&format!("[{QUOTES}]")));
static PRONOUN: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)^(?:he|she|they)\b"));
static MANY_SPACES: LazyLock<Regex> = LazyLock::new(|| re(r"\s+"));
static SENTENCES: LazyLock<Regex> =
    LazyLock::new(|| re("[^.!?\u{2026}]+[.!?\u{2026}]+|[^.!?\u{2026}]+$"));
static END_MARK: LazyLock<Regex> = LazyLock::new(|| re("[.!?\u{2026}]$"));
static LEAD_PUNCT: LazyLock<Regex> = LazyLock::new(|| re(&format!("^[,;:\\-\u{2014}{WS}]+")));
static NON_LETTER: LazyLock<Regex> =
    LazyLock::new(|| re("[^A-Za-z\u{C0}-\u{D6}\u{D8}-\u{F6}\u{F8}-\u{FF}]"));

/// What the language model wrote, made into a line a resident can say, or rejected (`None`).
///
/// Small models add labels ("Mia's line:"), quotes, stage directions and narration, or ramble;
/// lines are spoken and shown in speech bubbles, so only short, plain, harmless text gets
/// through. Nothing is ever spoken or shown that didn't pass here.
pub fn clean_line(raw: &str, o: &CleanOptions) -> Option<String> {
    let max = o.max_length.unwrap_or(420);
    let mut s = trim(&TOKEN.replace_all(raw, " ")).to_string();
    // The first line only (a reply should be one).
    s = trim(s.split('\n').next().unwrap_or("")).to_string();
    // Labels: "Line:", "Mia:", "Mia's line:", "Mia says,".
    let me = any_case(&escape_reg_exp(&o.me));
    let mut who = vec![
        "he".to_string(),
        "she".to_string(),
        "they".to_string(),
        me.clone(),
    ];
    who.extend(o.names.iter().map(|n| any_case(&escape_reg_exp(n))));
    let who = who.join("|");
    let narration = re(&format!(
        "(?i)^(?:{who})(?:'s)?[{WS}]+(?:{NARRATION_VERBS})\\b"
    ));
    let label1 = re(&format!(
        "(?i)^(?:(?:{me}(?:'s)?|her|his|their|my)[{WS}]+)?(?:line|reply|answer)[{WS}]*[:\\-][{WS}]*"
    ));
    s = label1.replace(&s, "").into_owned();
    let label2 = re(&format!(
        "(?i)^{me}[{WS}]*(?:(?:says|said|replies|replied|answers|asks|whispers|shouts)[{WS}]*)?[:,\\-][{WS}]*"
    ));
    s = label2.replace(&s, "").into_owned();
    // Stage directions and asides.
    s = STAR.replace_all(&s, " ").into_owned();
    s = PAREN.replace_all(&s, " ").into_owned();
    s = BRACKET.replace_all(&s, " ").into_owned();
    // Quoted speech: the words inside the first quote, if there's text around it (narration).
    if let Some(c) = QUOTED.captures(&s) {
        let whole = c.get(0).unwrap().as_str().to_string();
        let inner = c.get(1).or(c.get(2)).unwrap().as_str().to_string();
        if !trim(&s.replacen(&whole, "", 1)).is_empty() {
            // A line that is mostly narration around a short quote isn't speech.
            let t = trim(&s);
            if narration.is_match(t) || PRONOUN.is_match(t) {
                return None;
            }
            s = inner;
        }
    }
    s = QUOTE_CHARS.replace_all(&s, "").into_owned();
    if narration.is_match(trim(&s)) {
        return None;
    }
    s = ALLOWED.replace_all(&s, " ").into_owned();
    s = trim(&MANY_SPACES.replace_all(&s, " ")).to_string();
    // At most five sentences, within the length; cut short, only the finished ones.
    let mut sentences: Vec<&str> = SENTENCES.find_iter(&s).map(|m| m.as_str()).collect();
    if o.cut && !sentences.is_empty() && !END_MARK.is_match(trim(sentences[sentences.len() - 1])) {
        sentences.pop();
    }
    let mut out = String::new();
    for sentence in sentences.iter().take(MAX_SENTENCES) {
        let next = trim(&format!("{out} {}", trim(sentence))).to_string();
        if next.chars().count() > max {
            break;
        }
        out = next;
    }
    if out.is_empty() {
        return None;
    }
    out = trim(&LEAD_PUNCT.replace(&out, "")).to_string();
    // Talking to themselves by name ("Mia, stop it!"): the name goes.
    out = re(&format!("(?i)^{me}[{WS}]*[,!][{WS}]*"))
        .replace(&out, "")
        .into_owned();
    let mut chars = out.chars();
    if let Some(first) = chars.next() {
        out = first.to_uppercase().chain(chars).collect();
    }
    if !END_MARK.is_match(&out) {
        out.push('.');
    }
    // Enough to say: two letters or more; not the speaker's own name alone.
    let letters = NON_LETTER.replace_all(&out, "");
    if letters.chars().count() < 2 || letters.to_lowercase() == o.me.to_lowercase() {
        return None;
    }
    if blocked(&out, &o.blocklist) {
        return None;
    }
    Some(out)
}

fn blocked(line: &str, list: &[String]) -> bool {
    let lower = line.to_lowercase();
    list.iter().any(|w| {
        re(&format!(
            "(?:^|[^a-z]){}(?:$|[^a-z])",
            escape_reg_exp(&w.to_lowercase())
        ))
        .is_match(&lower)
    })
}

/// A name's letters beyond ASCII as classes of their cases: JavaScript's `i` folds them (`/é/i` matches `É`), regex-lite's
/// `(?i)` only ASCII.
fn any_case(s: &str) -> String {
    // A case that is one character (JavaScript keeps `ß` as it is: its upper case is two).
    let one = |t: String| -> Option<char> {
        let mut it = t.chars();
        let c = it.next()?;
        it.next().is_none().then_some(c)
    };
    s.chars()
        .map(|c| {
            if c.is_ascii() {
                return c.to_string();
            }
            let mut set = vec![c];
            for d in [
                one(c.to_uppercase().collect()),
                one(c.to_lowercase().collect()),
            ]
            .into_iter()
            .flatten()
            {
                if !d.is_ascii() && !set.contains(&d) {
                    set.push(d);
                }
            }
            if set.len() == 1 {
                c.to_string()
            } else {
                format!("[{}]", set.into_iter().collect::<String>())
            }
        })
        .collect()
}

fn escape_reg_exp(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if ".*+?^${}()|[]\\".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use client_base::testing::public_file;

    fn blocklist() -> Vec<String> {
        let v: serde_json::Value =
            serde_json::from_str(&public_file("content/talk/en.json")).unwrap();
        v["blocklist"]
            .as_array()
            .unwrap()
            .iter()
            .map(|x| x.as_str().unwrap().to_string())
            .collect()
    }

    fn opts(cut: bool) -> CleanOptions {
        CleanOptions {
            me: "Mia".into(),
            names: vec!["Tom".into()],
            blocklist: blocklist(),
            max_length: None,
            cut,
        }
    }

    #[test]
    fn clean_line_cases() {
        let cases: [(&str, Option<&str>); 16] = [
            (
                "Time to cook something nice.",
                Some("Time to cook something nice."),
            ),
            (
                "Mia says: \"How was your day, Tom?\"",
                Some("How was your day, Tom?"),
            ),
            (
                "Mia's line: \"Pasta, fresh pasta!\"",
                Some("Pasta, fresh pasta!"),
            ),
            ("\"Hey Tom!\" Mia waves.", Some("Hey Tom!")),
            ("Mia smiles as she drifts off to sleep.", None),
            ("Tom laughs and says \"good one\"", None),
            ("*stretches* Time for bed", Some("Time for bed.")),
            ("Mia, stop it!", Some("Stop it!")),
            ("I love this 😀 so much!!", Some("I love this so much!!")),
            ("What the hell is this crap?", None),
            ("Mia", None),
            ("One. Two. Three. Four.", Some("One. Two. Three. Four.")),
            (
                "One. Two. Three. Four. Five. Six.",
                Some("One. Two. Three. Four. Five."),
            ),
            ("Look at [read](/ɹˈɛd/) this", Some("Look at this.")),
            ("<|im_end|>", None),
            ("Sure, as an AI I can help.", None),
        ];
        for (raw, want) in cases {
            assert_eq!(clean_line(raw, &opts(false)).as_deref(), want, "{raw:?}");
        }
    }

    #[test]
    fn cut_short() {
        let cases: [(&str, Option<&str>); 3] = [
            ("What a day. I think I will", Some("What a day.")),
            (
                "What a day. I think I will!",
                Some("What a day. I think I will!"),
            ),
            ("What a day and", None),
        ];
        for (raw, want) in cases {
            assert_eq!(clean_line(raw, &opts(true)).as_deref(), want, "{raw:?}");
        }
    }

    #[test]
    fn names_beyond_ascii_in_any_case() {
        // bun -e: the TS cleanLine on these.
        let o = |me: &str, names: &[&str]| CleanOptions {
            me: me.into(),
            names: names.iter().map(|n| n.to_string()).collect(),
            ..Default::default()
        };
        assert_eq!(
            clean_line("émile: Bonjour là.", &o("Émile", &[])).as_deref(),
            Some("Bonjour là.")
        );
        assert_eq!(
            clean_line("ÉMILE sourit doucement", &o("émile", &["Zoë"])).as_deref(),
            Some("ÉMILE sourit doucement.")
        );
        assert_eq!(clean_line("ZOË says hi", &o("Mia", &["Zoë"])), None);
    }
    // not ported: talkClean.test.ts "fetchCached ..." needs ml/assets (not this unit)
}
