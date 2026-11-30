//! LFM2.5's tokenizer: byte-level BPE over the binary rank table `cargo ml-pack tokenizer` writes (`tokenizer.lltk`,
//! format in `ll_tools::mlpack::tokenizer`), as `tokenizer.json` describes it: added tokens split out first
//! (leftmost, longest), then the pre-tokenizer's split (the regex below, by hand), each piece's bytes as byte-level
//! ids merged lowest rank first (leftmost of equals), and decoding as the pieces' bytes read as UTF-8 with
//! replacement characters. The `tokenizers` crate is the oracle in the tests (`llm::tests`).
//!
//! The split, `tokenizer.json`'s pre-tokenizer:
//! `(?i:'s|'t|'re|'ve|'m|'ll|'d)|[^\r\n\p{L}\p{N}]?\p{L}+|\p{N}{1,3}| ?[^\s\p{L}\p{N}]+[\r\n]*|\s*[\r\n]+|\s+(?!\S)|\s+`

use client_media::llm_chat::LlmTokenizer;
use std::collections::HashMap;

pub struct Tokenizer {
    /// The byte-level id of each byte.
    byte_ids: [u32; 256],
    /// (left, right) → (rank, merged).
    merges: HashMap<(u32, u32), (u32, u32)>,
    /// Every id's bytes.
    bytes: Vec<Vec<u8>>,
    /// Added tokens (text, id); and which ids are special (left out by `decode(_, true)`).
    added: Vec<(String, u32)>,
    special: Vec<bool>,
    letters: Vec<(u32, u32)>,
    numbers: Vec<(u32, u32)>,
}

struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn take(&mut self, n: usize) -> Result<&[u8], String> {
        if self.0.len() < n {
            return Err("tokenizer table: cut short".into());
        }
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        Ok(a)
    }
    fn u32(&mut self) -> Result<u32, String> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn u16(&mut self) -> Result<u32, String> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap()) as u32)
    }
    fn ranges(&mut self) -> Result<Vec<(u32, u32)>, String> {
        (0..self.u32()?)
            .map(|_| Ok((self.u32()?, self.u32()?)))
            .collect()
    }
}

fn within(ranges: &[(u32, u32)], c: char) -> bool {
    let c = c as u32;
    // Sorted, apart: the last range starting at or before `c`.
    let i = ranges.partition_point(|r| r.0 <= c);
    i > 0 && c <= ranges[i - 1].1
}

/// `\s`: the White_Space property, as the oracle's regex engine has it.
fn space(c: char) -> bool {
    c.is_whitespace()
}

fn newline(c: char) -> bool {
    c == '\r' || c == '\n'
}

impl Tokenizer {
    pub fn from_table(table: &[u8]) -> Result<Tokenizer, String> {
        let mut r = Reader(table);
        if r.take(4)? != b"LLTK" || r.u32()? != 1 {
            return Err("tokenizer table: not an LLTK file of version 1".into());
        }
        let n = r.u32()? as usize;
        let id = |v: u32| -> Result<u32, String> {
            if (v as usize) < n {
                Ok(v)
            } else {
                Err(format!("tokenizer table: id {v} past {n}"))
            }
        };
        let mut bytes = vec![vec![]; n];
        let mut byte_ids = [0u32; 256];
        for (b, slot) in byte_ids.iter_mut().enumerate() {
            *slot = id(r.u16()?)?;
            bytes[*slot as usize] = vec![b as u8];
        }
        let count = r.u32()? as usize;
        let mut merges = HashMap::with_capacity(count);
        for rank in 0..count as u32 {
            let (a, b, m) = (id(r.u16()?)?, id(r.u16()?)?, id(r.u16()?)?);
            if bytes[m as usize].is_empty() {
                bytes[m as usize] = [&bytes[a as usize][..], &bytes[b as usize][..]].concat();
            }
            merges.entry((a, b)).or_insert((rank, m));
        }
        for _ in 0..r.u32()? {
            let i = id(r.u32()?)? as usize;
            let len = r.u32()? as usize;
            bytes[i] = r.take(len)?.to_vec();
        }
        let mut special = vec![false; n];
        let mut added = vec![];
        for _ in 0..r.u32()? {
            let i = id(r.u32()?)?;
            let s = r.take(1)?[0] != 0;
            let len = r.u32()? as usize;
            let text = String::from_utf8(r.take(len)?.to_vec()).map_err(|e| e.to_string())?;
            special[i as usize] = s;
            bytes[i as usize] = text.as_bytes().to_vec();
            added.push((text, i));
        }
        Ok(Tokenizer {
            byte_ids,
            merges,
            bytes,
            added,
            special,
            letters: r.ranges()?,
            numbers: r.ranges()?,
        })
    }

    /// Ids the table knows (`decode` reads them).
    pub fn ids(&self) -> usize {
        self.bytes.len()
    }

    /// An added token's id by its text.
    pub fn token_id(&self, text: &str) -> Option<u32> {
        self.added.iter().find(|a| a.0 == text).map(|a| a.1)
    }

    /// A token's bytes (special ones as their text).
    pub fn token_bytes(&self, id: u32) -> &[u8] {
        self.bytes.get(id as usize).map_or(&[], |b| b)
    }

    fn letter(&self, c: char) -> bool {
        within(&self.letters, c)
    }

    fn number(&self, c: char) -> bool {
        within(&self.numbers, c)
    }

    /// The pre-tokenizer's pieces of `s` (see the module's comment).
    pub fn split<'a>(&self, s: &'a str) -> Vec<&'a str> {
        let cs: Vec<(usize, char)> = s.char_indices().collect();
        let at = |i: usize| cs.get(i).map(|c| c.1);
        let byte = |i: usize| cs.get(i).map_or(s.len(), |c| c.0);
        let punct = |c: char| !space(c) && !self.letter(c) && !self.number(c);
        let mut out = vec![];
        let mut i = 0;
        while i < cs.len() {
            let c = cs[i].1;
            let end = 'm: {
                // (?i:'s|'t|'re|'ve|'m|'ll|'d)
                if c == '\'' {
                    let low = |k: usize| {
                        at(i + k).map(|c| {
                            if c == 'ſ' {
                                's'
                            } else {
                                c.to_ascii_lowercase()
                            }
                        })
                    };
                    match (low(1), low(2)) {
                        (Some('s' | 't' | 'm' | 'd'), _) => break 'm i + 2,
                        (Some('r'), Some('e'))
                        | (Some('v'), Some('e'))
                        | (Some('l'), Some('l')) => {
                            break 'm i + 3;
                        }
                        _ => {}
                    }
                }
                // [^\r\n\p{L}\p{N}]?\p{L}+
                let from = if self.letter(c) {
                    Some(i)
                } else if !newline(c)
                    && !self.number(c)
                    && at(i + 1).is_some_and(|n| self.letter(n))
                {
                    Some(i + 1)
                } else {
                    None
                };
                if let Some(mut j) = from {
                    while at(j).is_some_and(|c| self.letter(c)) {
                        j += 1;
                    }
                    break 'm j;
                }
                // \p{N}{1,3}
                if self.number(c) {
                    let mut j = i + 1;
                    while j < i + 3 && at(j).is_some_and(|c| self.number(c)) {
                        j += 1;
                    }
                    break 'm j;
                }
                // ' ?[^\s\p{L}\p{N}]+[\r\n]*'
                let from = if punct(c) {
                    Some(i)
                } else if c == ' ' && at(i + 1).is_some_and(punct) {
                    Some(i + 1)
                } else {
                    None
                };
                if let Some(mut j) = from {
                    while at(j).is_some_and(punct) {
                        j += 1;
                    }
                    while at(j).is_some_and(newline) {
                        j += 1;
                    }
                    break 'm j;
                }
                // Whitespace from here on (every other char matched above).
                let mut run = i;
                while at(run).is_some_and(space) {
                    run += 1;
                }
                // \s*[\r\n]+ : to the run's last line break.
                if let Some(last) = (i..run).rev().find(|&k| newline(cs[k].1)) {
                    break 'm last + 1;
                }
                // \s+(?!\S), else \s+
                if run == cs.len() || run - i < 2 {
                    run
                } else {
                    run - 1
                }
            };
            out.push(&s[byte(i)..byte(end)]);
            i = end;
        }
        out
    }

    /// A piece's ids: its bytes' byte-level ids, merged lowest rank first (the leftmost of equal ranks).
    fn bpe(&self, piece: &str, out: &mut Vec<u32>) {
        let mut w: Vec<u32> = piece.bytes().map(|b| self.byte_ids[b as usize]).collect();
        while w.len() > 1 {
            let best = w
                .windows(2)
                .enumerate()
                .filter_map(|(i, p)| self.merges.get(&(p[0], p[1])).map(|&(r, m)| (r, i, m)))
                .min();
            let Some((_, i, m)) = best else { break };
            w[i] = m;
            w.remove(i + 1);
        }
        out.extend(w);
    }

    /// Ids of `text` with the added tokens split out first; `add_special_tokens`: the start token before (the
    /// template's `<|startoftext|>`).
    pub fn encode_text(&self, text: &str, add_special_tokens: bool) -> Vec<u32> {
        let mut out = vec![];
        if add_special_tokens && let Some(bos) = self.token_id("<|startoftext|>") {
            out.push(bos);
        }
        let mut rest = text;
        while !rest.is_empty() {
            // The leftmost added token, the longest there.
            let hit = self
                .added
                .iter()
                .filter_map(|(t, id)| {
                    rest.find(t.as_str())
                        .map(|at| (at, std::cmp::Reverse(t.len()), *id))
                })
                .min();
            let (plain, next) = match hit {
                Some((at, std::cmp::Reverse(len), id)) => (&rest[..at], Some((id, at + len))),
                None => (rest, None),
            };
            for piece in self.split(plain) {
                self.bpe(piece, &mut out);
            }
            match next {
                Some((id, end)) => {
                    out.push(id);
                    rest = &rest[end..];
                }
                None => break,
            }
        }
        out
    }

    /// The text of `ids`: their bytes as UTF-8, invalid sequences as replacement characters.
    pub fn decode_ids(&self, ids: &[u32], skip_special_tokens: bool) -> String {
        let mut b = vec![];
        for &id in ids {
            if skip_special_tokens && self.special.get(id as usize).copied().unwrap_or(false) {
                continue;
            }
            b.extend_from_slice(self.token_bytes(id));
        }
        String::from_utf8_lossy(&b).into_owned()
    }
}

impl LlmTokenizer for Tokenizer {
    fn encode(&self, text: &str, add_special_tokens: bool) -> Vec<u32> {
        self.encode_text(text, add_special_tokens)
    }
    fn decode(&self, ids: &[u32], skip_special_tokens: bool) -> String {
        self.decode_ids(ids, skip_special_tokens)
    }
}
