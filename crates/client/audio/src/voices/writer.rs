//! Residents' lines written by the language model (`web/src/talk/writer.ts`): the moment in words (`context`), a
//! prompt (`client_media::talk_prompt`), a reply in time, and the reply made into a line (`talk_clean`). A line that
//! comes too late, or does not pass, is not said: the hand-written lines only show the model the tone (their first
//! words are barred, so it does not copy them).
//!
//! No futures: `write` gives the `Ask` and a `Finish` that turns the reply into the line once it comes.

use super::context::Moment;
use super::{Ask, Reply};
use client_base::js;
use client_base::voices::hash_unit;
use client_media::llm_chat::MODEL;
use client_media::talk_clean::{CleanOptions, clean_line};
use client_media::talk_prompt::{LineEvent, TalkText, build_messages};
use client_media::voice_lines::{Line, LineKind, LineRequest, Lines, Phase, fill};

/// Time the model has to write a line, ms (speech is made after); cut short, it keeps the sentences finished.
pub const WRITE_MS: f64 = 3500.0;
/// Time an answer in walk mode's chat has (the player waits for it, so longer than a passing line), ms.
pub const ANSWER_MS: f64 = 20_000.0;
/// Tokens a line may take: five short sentences.
pub const LINE_TOKENS: f64 = 160.0;
/// Where a line ends: its closing quote, which is not said.
pub const LINE_STOPS: [&str; 3] = ["\"", "\u{201c}", "\u{201d}"];
/// How often a line is asked to have 1, 2, 3, 4 or 5 sentences.
const LENGTHS: [f64; 5] = [0.2, 0.25, 0.25, 0.15, 0.15];
/// A persona read ahead may wait this long for the model.
pub const PRIME_MS: f64 = 30_000.0;
/// Hand-written lines shown as examples.
const EXAMPLES: usize = 2;

/// How many sentences a line is asked for, by its seed (1 to 5).
pub fn line_sentences(seed: f64) -> usize {
    let mut u = hash_unit(seed, 13.0);
    for (i, share) in LENGTHS.iter().enumerate() {
        if u < *share {
            return i + 1;
        }
        u -= share;
    }
    LENGTHS.len()
}

/// Up to `n` different lines by hash.
fn pick(lines: &[String], seed: f64, n: usize) -> Vec<String> {
    if lines.is_empty() {
        return vec![];
    }
    let first = (hash_unit(seed, 11.0) * lines.len() as f64).floor() as usize;
    (0..n.min(lines.len()))
        .map(|i| lines[(first + i) % lines.len()].clone())
        .collect()
}

/// A tone when no hand-written lines give one.
fn tone_of(req: &LineRequest) -> Option<String> {
    match req.kind {
        LineKind::Emotion => req
            .emotion
            .clone()
            .filter(|e| ["happy", "sad", "angry", "flirty"].contains(&e.as_str())),
        LineKind::Social if req.phase == Some(Phase::Good) => Some("happy".into()),
        _ => None,
    }
}

/// `(seed * 2654435761) >>> 0`.
fn sample_seed(seed: f64) -> f64 {
    f64::from(js::to_uint32(seed * 2_654_435_761.0))
}

/// Turns the model's reply into what is said (or nothing).
#[derive(Clone, Debug)]
pub struct Finish {
    me: String,
    names: Vec<String>,
    blocklist: Vec<String>,
    /// The hand-written lines' tone and key (`llm:<key>`), for a line.
    tone: Option<String>,
    key: String,
}

impl Finish {
    /// The cleaned text, if the reply passed.
    pub fn text(&self, reply: Option<&Reply>) -> Option<String> {
        let r = reply.filter(|r| !r.non_finite)?;
        clean_line(
            &r.text,
            &CleanOptions {
                me: self.me.clone(),
                names: self.names.clone(),
                blocklist: self.blocklist.clone(),
                max_length: None,
                cut: r.cut,
            },
        )
    }

    pub fn line(&self, reply: Option<&Reply>) -> Option<Line> {
        self.text(reply).map(|text| Line {
            text,
            tone: self.tone.clone(),
            key: format!("llm:{}", self.key),
        })
    }
}

fn kind_name(k: LineKind) -> &'static str {
    match k {
        LineKind::Social => "social",
        LineKind::Use => "use",
        LineKind::Emotion => "emotion",
        LineKind::Thought => "thought",
        LineKind::Call => "call",
    }
}

/// The writer for a language (`content/talk/<lang>.json`).
pub struct LlmWriter {
    pub text: TalkText,
}

impl LlmWriter {
    pub fn new(text: TalkText) -> LlmWriter {
        LlmWriter { text }
    }

    /// Reads a resident's persona ahead (when they are picked), so their first line only reads the moment: on one
    /// thread the persona and worked examples take seconds, more than a line has.
    pub fn prime(&self, moment: &Moment) -> Option<Ask> {
        let calm = LineEvent::Emotion {
            emotion: "calm".into(),
        };
        let built = build_messages(
            &self.text,
            &moment.persona,
            &moment.situation,
            &calm,
            &[],
            None,
        )?;
        let mut params = MODEL.defaults.clone();
        params.max_tokens = 1.0;
        Some(Ask {
            messages: built.messages,
            params,
            reply: built.reply,
            lead: built.lead,
            budget_ms: PRIME_MS,
        })
    }

    /// The ask for request `req`'s line, and how its reply becomes the line.
    pub fn write(
        &self,
        moment: Moment,
        lines: Option<&Lines>,
        req: &LineRequest,
    ) -> Option<(Ask, Finish)> {
        let scripted = lines.and_then(|l| l.candidates(req));
        let other = moment.names.first().cloned().unwrap_or_default();
        let examples: Vec<String> = pick(
            scripted.as_ref().map_or(&[][..], |s| &s.lines),
            req.seed,
            EXAMPLES,
        )
        .iter()
        .map(|l| fill(l, &moment.me, &other))
        .collect();
        let sentences = line_sentences(req.seed);
        let built = build_messages(
            &self.text,
            &moment.persona,
            &moment.situation,
            &moment.event,
            &examples,
            Some(sentences as f64),
        )?;
        let mut params = MODEL.defaults.clone();
        params.seed = sample_seed(req.seed);
        params.max_tokens = LINE_TOKENS;
        params.stop_at = Some(stops(&built.reply));
        params.avoid_start = Some(examples);
        params.sentences = Some(sentences as f64);
        let finish = Finish {
            me: moment.me,
            names: moment.names,
            blocklist: self.text.blocklist.clone(),
            tone: scripted
                .as_ref()
                .and_then(|s| s.tone.clone())
                .or_else(|| tone_of(req)),
            key: scripted.map_or_else(|| kind_name(req.kind).into(), |s| s.key),
        };
        Some((
            Ask {
                messages: built.messages,
                params,
                reply: built.reply,
                lead: built.lead,
                budget_ms: WRITE_MS,
            },
            finish,
        ))
    }

    /// Walk mode's chat: what the speaker answers to what `other` said to them (`words`, after `before`); `seed`
    /// varies the sampling (the TS takes the clock's).
    pub fn answer(
        &self,
        moment: Moment,
        other: &str,
        words: &str,
        before: &str,
        seed: f64,
    ) -> Option<(Ask, Finish)> {
        let sentences = 2.0;
        let heard = LineEvent::Heard {
            other: other.into(),
            words: words.into(),
            before: before.into(),
        };
        let built = build_messages(
            &self.text,
            &moment.persona,
            &moment.situation,
            &heard,
            &[],
            Some(sentences),
        )?;
        let mut params = MODEL.defaults.clone();
        params.seed = sample_seed(seed);
        params.max_tokens = LINE_TOKENS;
        params.stop_at = Some(stops(&built.reply));
        params.sentences = Some(sentences);
        let mut names = vec![other.to_string()];
        names.extend(moment.names);
        let finish = Finish {
            me: moment.me,
            names,
            blocklist: self.text.blocklist.clone(),
            tone: None,
            key: "chat".into(),
        };
        Some((
            Ask {
                messages: built.messages,
                params,
                reply: built.reply,
                lead: built.lead,
                budget_ms: ANSWER_MS,
            },
            finish,
        ))
    }
}

/// The reply's closing quote and the usual ones.
fn stops(reply: &str) -> Vec<String> {
    let quote: String = reply
        .trim()
        .chars()
        .last()
        .map(String::from)
        .unwrap_or_default();
    std::iter::once(quote)
        .chain(LINE_STOPS.map(String::from))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sentences_by_seed_as_the_ts() {
        // `lineSentences` of talk/writer.ts for seeds 0..40 (bun -e).
        let want =
            "1,5,3,5,5,2,3,4,1,4,5,3,4,1,4,2,1,2,2,3,5,3,5,2,1,3,2,2,2,5,1,3,3,2,3,5,5,1,3,3";
        let got: Vec<String> = (0..40)
            .map(|s| line_sentences(f64::from(s)).to_string())
            .collect();
        assert_eq!(got.join(","), want);
    }

    #[test]
    fn examples_are_picked_by_hash_and_wrap() {
        let lines: Vec<String> = ["a", "b", "c"].iter().map(|s| s.to_string()).collect();
        // `pick(['a','b','c'], seed, 2)` for seeds 7, 8, 9 (its body run in bun -e: it is not exported).
        assert_eq!(pick(&lines, 7.0, 2), ["c", "a"]);
        assert_eq!(pick(&lines, 8.0, 2), ["c", "a"]);
        assert_eq!(pick(&lines, 9.0, 2), ["b", "c"]);
        assert!(pick(&[], 1.0, 2).is_empty());
    }

    #[test]
    fn sampling_seeds_wrap_as_uint32() {
        // `(seed * 2654435761) >>> 0` (bun -e).
        assert_eq!(sample_seed(79_191.0), 3_132_948_519.0);
        assert_eq!(sample_seed(1.0), 2_654_435_761.0);
    }

    #[test]
    fn a_reply_becomes_a_line_only_if_it_passes() {
        let f = Finish {
            me: "Mia".into(),
            names: vec!["Tom".into()],
            blocklist: vec!["damn".into()],
            tone: Some("happy".into()),
            key: "emotion:happy".into(),
        };
        let r = |text: &str, cut: bool| Reply {
            text: text.into(),
            non_finite: false,
            cut,
        };
        let line = f.line(Some(&r("What a lovely day it is.", false))).unwrap();
        assert_eq!(line.key, "llm:emotion:happy");
        assert_eq!(line.tone.as_deref(), Some("happy"));
        assert_eq!(f.line(Some(&r("Oh damn it.", false))), None);
        assert_eq!(f.line(None), None);
        let mut bad = r("Fine.", false);
        bad.non_finite = true;
        assert_eq!(f.line(Some(&bad)), None);
    }
}
