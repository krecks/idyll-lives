//! Text generation, `web/src/llm/generate.ts`'s `generate` on our runtime: the prompt's parts tokenized, the state
//! after every part but the last kept (`GpuLlm::cached` / `read_prompt`, keyed by the text up to there), then tokens
//! written `chain` at a time on the GPU with the sampler keeping the rules that steer each token (barred starts,
//! plain speech until the sentences asked for, the closing quote's plain stand-in); the rules that only end the
//! reply (stop tokens, the line break, `stopAt`, the last sentence, the length, `aborted`) run here on each chain's
//! ids, as the TS runs them on each token. Up to `chain - 1` tokens past the end are written and thrown away.

use super::gpu::{Chain, GpuLlm, Keep, MAX_BARS, Sample};
use super::tokenizer::Tokenizer;
use client_base::js;
use client_media::llm_chat::{GenParams, LlmTokenizer};
use client_media::llm_sample::{first_of, plain_tokens, reply_room, sentences_in};
use std::collections::HashSet;

/// How a reply ended (`GenResult.stop`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    Eos,
    Newline,
    Text,
    Length,
    Aborted,
    /// The caller's deadline passed (`aborted` was asked for it): the worker says which (ML-04).
    Deadline,
}

impl Stop {
    pub fn parse(s: &str) -> Option<Stop> {
        [
            Stop::Eos,
            Stop::Newline,
            Stop::Text,
            Stop::Length,
            Stop::Aborted,
            Stop::Deadline,
        ]
        .into_iter()
        .find(|x| x.as_str() == s)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Stop::Eos => "eos",
            Stop::Newline => "newline",
            Stop::Text => "text",
            Stop::Length => "length",
            Stop::Aborted => "aborted",
            Stop::Deadline => "deadline",
        }
    }
}

/// `GenResult`, and what chaining adds.
#[derive(Clone, Debug)]
pub struct GenResult {
    /// The reply, special tokens left out.
    pub text: String,
    pub ids: Vec<u32>,
    pub prompt_tokens: usize,
    /// Prompt tokens whose state came from the cache.
    pub cached_tokens: usize,
    /// To the first chain's ids (the prompt and the first chain), and the rest, ms.
    pub prefill_ms: f64,
    pub decode_ms: f64,
    pub stop: Stop,
    pub non_finite: bool,
    /// `steps`: the GPU's time apart from the waits (`run`), the waits on readbacks after the first (`read`), the
    /// rules on the ids here (`pick`), ms.
    pub run_ms: f64,
    pub read_ms: f64,
    pub pick_ms: f64,
    /// Tokens the GPU wrote after the first chain (those thrown away too), and the submits.
    pub decode_tokens: usize,
    pub submits: usize,
    /// Tokens written past the end.
    pub wasted: usize,
}

const PLAIN: u32 = u32::MAX;
const BARRED: u32 = u32::MAX - 1;

fn js_space(c: char) -> bool {
    (c.is_whitespace() && c != '\u{85}') || c == '\u{feff}'
}

/// `sentencesIn`'s automaton over one token's text from each start state (0: outside a run, 1: in `.!?…`, 2: in the
/// closing quotes or brackets after them): a byte each, sentences finished << 2 | the state after.
fn transitions(text: &str) -> u32 {
    let mut out = 0;
    for start in 0..3u32 {
        let (mut state, mut done) = (start, 0u32);
        for c in text.chars() {
            state = match c {
                '.' | '!' | '?' | '…' => 1,
                '"' | '\'' | '”' | '’' | ')' | ']' => {
                    if state == 0 {
                        0
                    } else {
                        2
                    }
                }
                c => {
                    if js_space(c) && state != 0 {
                        done += 1;
                    }
                    0
                }
            };
        }
        out |= ((done.min(63) << 2) | state) << (start * 8);
    }
    out
}

/// The sampler's tables for a tokenizer and vocabulary (`set_rules`).
pub fn rule_tables(
    tokenizer: &Tokenizer,
    stop_ids: &HashSet<u32>,
    vocab: usize,
) -> (Vec<u32>, Vec<u32>) {
    let rules = (0..vocab as u32)
        .map(|id| transitions(&tokenizer.decode(&[id], true)))
        .collect();
    let plain = plain_tokens(tokenizer, stop_ids, vocab as u32);
    let mut subs = vec![PLAIN; vocab];
    for id in plain.barred {
        subs[id as usize] = BARRED;
    }
    for (id, to) in plain.ends {
        subs[id as usize] = to;
    }
    (rules, subs)
}

/// The model, its tokenizer and the cache's counts (`LlmEngine`).
pub struct Engine {
    pub gpu: GpuLlm,
    pub tokenizer: Tokenizer,
    /// Token ids that end a reply.
    pub stop_ids: HashSet<u32>,
    /// Positions a prompt and its reply may take together (`ModelSpec.positions`, here the cache's less a chain).
    pub positions: usize,
    pub hits: usize,
    pub misses: usize,
}

impl Engine {
    /// `stop`: the stop tokens' texts (`ModelSpec.stop`). Writes the sampler's rule tables.
    pub fn new(gpu: GpuLlm, tokenizer: Tokenizer, stop: &[&str]) -> Engine {
        let stop_ids: HashSet<u32> = stop.iter().filter_map(|t| tokenizer.token_id(t)).collect();
        let (rules, subs) = rule_tables(&tokenizer, &stop_ids, gpu.shape.vocab);
        gpu.set_rules(&rules, &subs);
        Engine {
            positions: gpu.ctx - 16,
            gpu,
            tokenizer,
            stop_ids,
            hits: 0,
            misses: 0,
        }
    }

    /// The reply to a prompt in `parts`. `aborted` is asked after each token; `use_cache: false` reads the whole
    /// prompt in one go and keeps nothing. `now`: a clock in ms.
    pub async fn generate(
        &mut self,
        parts: &[String],
        p: &GenParams,
        aborted: &dyn Fn() -> bool,
        use_cache: bool,
        now: &dyn Fn() -> f64,
    ) -> Result<GenResult, String> {
        let t0 = now();
        let empty = [String::new()];
        let parts = if parts.is_empty() { &empty[..] } else { parts };
        let part_ids: Vec<Vec<u32>> = parts
            .iter()
            .map(|t| self.tokenizer.encode(t, false))
            .collect();
        let prompt: Vec<u32> = part_ids.concat();
        let max_tokens = reply_room(prompt.len(), self.positions, p.max_tokens.max(0.0) as usize)?;
        if part_ids.last().is_none_or(|l| l.is_empty()) {
            return Err("a prompt whose last part reads no tokens".into());
        }
        let mut from = 0;
        let mut keep = vec![];
        if use_cache {
            let keys: Vec<String> = (1..parts.len()).map(|i| parts[..i].concat()).collect();
            let mut first = 0;
            for i in (0..keys.len()).rev() {
                if let Some(len) = self.gpu.cached(&keys[i]) {
                    from = len;
                    first = i + 1;
                    break;
                }
            }
            if first > 0 {
                self.hits += 1;
            }
            if first < keys.len() {
                self.misses += 1;
            }
            let mut end = from;
            let mut parent = (first > 0).then(|| (keys[first - 1].clone(), from));
            for (i, key) in keys.iter().enumerate().skip(first) {
                if part_ids[i].is_empty() {
                    continue;
                }
                end += part_ids[i].len();
                keep.push(Keep {
                    end,
                    key: key.clone(),
                    parent: parent.clone(),
                });
                parent = Some((key.clone(), end));
            }
        }
        let bars: Vec<u32> = p
            .avoid_start
            .iter()
            .flatten()
            .filter_map(|t| self.tokenizer.encode(t.trim(), false).first().copied())
            .collect();
        if bars.len() > MAX_BARS {
            return Err(format!(
                "{} barred starts: the sampler holds {MAX_BARS}",
                bars.len()
            ));
        }
        let sample = Sample {
            temperature: p.temperature as f32,
            top_k: p.top_k.max(1.0).min(self.gpu.shape.vocab as f64) as u32,
            top_p: p.top_p as f32,
            penalty: p.repetition_penalty as f32,
            seed: js::to_uint32(p.seed),
            sentences: p.sentences.unwrap_or(0.0).max(0.0) as u32,
            bars,
        };
        self.gpu.begin(&prompt, from, &sample)?;
        self.gpu.read_prompt(&keep);

        let wanted = sample.sentences as usize;
        let mut ids: Vec<u32> = vec![];
        let mut text = String::new();
        let mut stop = Stop::Length;
        let mut non_finite = false;
        let (mut prefill_ms, mut t1) = (0.0, t0);
        let (mut read_ms, mut pick_ms, mut submits, mut seen) = (0.0, 0.0, 0, 0usize);
        let mut first_chain = 0;
        'write: loop {
            let w0 = now();
            let Chain {
                ids: chain,
                non_finite_at,
            } = self.gpu.chain().await?;
            if submits == 0 {
                prefill_ms = now() - t0;
                t1 = now();
                first_chain = chain.len();
            } else {
                read_ms += now() - w0;
            }
            submits += 1;
            let pick0 = now();
            for &id in &chain {
                let step = seen;
                seen += 1;
                non_finite |= non_finite_at.is_some_and(|at| at <= step);
                if self.stop_ids.contains(&id) {
                    stop = Stop::Eos;
                    break 'write;
                }
                ids.push(id);
                text = self.tokenizer.decode(&ids, true);
                if p.stop_at_newline == Some(true) {
                    let start = text.len() - text.trim_start_matches(js_space).len();
                    if let Some(nl) = text[start..].find('\n') {
                        text.truncate(start + nl);
                        stop = Stop::Newline;
                        break 'write;
                    }
                }
                let at = first_of(&text, p.stop_at.as_deref());
                if at >= 0 {
                    // `first_of` counts UTF-16 units, as `indexOf`.
                    let cut: String = char::decode_utf16(text.encode_utf16().take(at as usize))
                        .map(|c| c.unwrap_or('\u{fffd}'))
                        .collect();
                    text = cut;
                    stop = Stop::Text;
                    break 'write;
                }
                let end = text.trim_end_matches(js_space);
                if wanted > 0 && ends_sentence(end) && sentences_in(end) >= wanted {
                    stop = Stop::Text;
                    break 'write;
                }
                if ids.len() >= max_tokens {
                    break 'write;
                }
                if aborted() {
                    stop = Stop::Aborted;
                    break 'write;
                }
            }
            pick_ms += now() - pick0;
        }
        let decode_ms = now() - t1;
        let written = submits * self.gpu.chain;
        Ok(GenResult {
            text: text.trim_matches(js_space).to_string(),
            prompt_tokens: prompt.len(),
            cached_tokens: from,
            prefill_ms,
            decode_ms,
            stop,
            non_finite,
            run_ms: decode_ms - read_ms - pick_ms,
            read_ms,
            pick_ms,
            decode_tokens: written.saturating_sub(first_chain),
            submits,
            wasted: written - seen,
            ids,
        })
    }
}

/// `/[.!?…]["'”’)\]]*$/`: the text ends a sentence.
fn ends_sentence(text: &str) -> bool {
    let t = text.trim_end_matches(['"', '\'', '”', '’', ')', ']']);
    t.ends_with(['.', '!', '?', '…'])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_automaton_counts_as_sentences_in() {
        // Every chain of these pieces: the automaton, token by token, finds what `sentences_in` finds in the text.
        let pieces = [
            ".", " ", "a", "!", "'", "’", "…", ".'", " Hi", "?!", "3", ".\"", ")", " .", "x. y",
        ];
        let mut seq = vec![0usize];
        let mut checked = 0;
        while seq.len() <= 5 {
            let text: String = seq.iter().map(|&i| pieces[i]).collect();
            let mut ss = 0u32;
            for &i in &seq {
                let tr = (transitions(pieces[i]) >> ((ss & 3) * 8)) & 255;
                ss = (((ss >> 2) + (tr >> 2)) << 2) | (tr & 3);
            }
            let count = (ss >> 2) as usize + (ss & 3 != 0) as usize;
            assert_eq!(count, sentences_in(&text), "{text:?}");
            checked += 1;
            // The next sequence (counting in base `pieces.len()`).
            let mut k = 0;
            loop {
                if k == seq.len() {
                    seq.push(0);
                    break;
                }
                seq[k] += 1;
                if seq[k] < pieces.len() {
                    break;
                }
                seq[k] = 0;
                k += 1;
            }
        }
        assert!(checked > 50_000);
    }

    #[test]
    fn a_sentence_ends_with_its_closing_quotes() {
        assert!(ends_sentence("Hi.\"”"));
        assert!(ends_sentence("Wait…"));
        assert!(!ends_sentence("Hi. There"));
        assert!(!ends_sentence(""));
    }
}
