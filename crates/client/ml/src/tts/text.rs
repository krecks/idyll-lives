//! A line's text as Supertonic reads it: today's `prepareText` (`web/src/voice/supertonic.ts`) and the character
//! ids through the model's indexer.

/// Unicode NFKD through the pack's table (`oracle.mjs nfkd`: the browser's own decompositions) and the Hangul
/// formula.
// shortcut: no canonical reordering of combining marks across characters (a letter with two marks typed apart);
// English lines and names never have them; take a normalization crate if a language with stacked marks comes.
pub fn nfkd(text: &str, table: &[u32]) -> String {
    let count = table.first().copied().unwrap_or(0) as usize;
    let es = table[1..1 + count * 3].as_chunks::<3>().0;
    let chars = &table[1 + count * 3..];
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        let c = ch as u32;
        if (0xac00..=0xd7a3).contains(&c) {
            let s = c - 0xac00;
            let push = |out: &mut String, x: u32| out.push(char::from_u32(x).unwrap_or('\u{fffd}'));
            push(&mut out, 0x1100 + s / 588);
            push(&mut out, 0x1161 + (s % 588) / 28);
            if !s.is_multiple_of(28) {
                push(&mut out, 0x11a7 + s % 28);
            }
            continue;
        }
        match es.binary_search_by_key(&c, |e| e[0]).ok() {
            Some(i) => {
                let (at, len) = (es[i][1] as usize, es[i][2] as usize);
                for &d in &chars[at..at + len] {
                    out.push(char::from_u32(d).unwrap_or('\u{fffd}'));
                }
            }
            None => out.push(ch),
        }
    }
    out
}

fn emoji(c: char) -> bool {
    matches!(c as u32, 0x1f300..=0x1faff | 0x2600..=0x27bf | 0x1f1e6..=0x1f1ff)
}

/// JavaScript's `\s`.
fn space(c: char) -> bool {
    c.is_whitespace() || c == '\u{feff}'
}

/// The reference's clean-up of English text (`prepareText`): decomposed, dashes, quotes and stray symbols made
/// plain, spaces before punctuation dropped, a full stop at the end if there is none, and the language tags.
pub fn prepare(text: &str, table: &[u32]) -> String {
    let mut t = String::new();
    for c in nfkd(text, table).chars() {
        match c {
            c if emoji(c) => {}
            '–' | '‑' | '—' => t.push('-'),
            '“' | '”' => t.push('"'),
            '‘' | '’' | '´' | '`' => t.push('\''),
            '_' | '[' | ']' | '|' | '/' | '#' | '→' | '←' => t.push(' '),
            '♥' | '☆' | '♡' | '©' | '\\' => {}
            '@' => t.push_str(" at "),
            c => t.push(c),
        }
    }
    // ` ([,.!?;:'])` → `$1`, left to right without overlaps.
    let cs: Vec<char> = t.chars().collect();
    let mut u = String::with_capacity(t.len());
    let mut i = 0;
    while i < cs.len() {
        if cs[i] == ' '
            && i + 1 < cs.len()
            && matches!(cs[i + 1], ',' | '.' | '!' | '?' | ';' | ':' | '\'')
        {
            u.push(cs[i + 1]);
            i += 2;
            continue;
        }
        u.push(cs[i]);
        i += 1;
    }
    // Runs of `"` and of `'` to one.
    let mut v = String::with_capacity(u.len());
    for c in u.chars() {
        if (c == '"' || c == '\'') && v.ends_with(c) {
            continue;
        }
        v.push(c);
    }
    let mut w = v
        .split(space)
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    if !w.ends_with(['.', '!', '?', ';', ':', ',', '\'', '"', ')', ']', '}', '…']) {
        w.push('.');
    }
    format!("<en>{w}</en>")
}

/// The model's ids of `prepared`'s code points (`unicode_indexer.json`): -1 for one it does not know.
pub fn ids(prepared: &str, indexer: &[i32]) -> Vec<i32> {
    prepared
        .chars()
        .map(|c| indexer.get(c as usize).copied().unwrap_or(-1))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prepares_as_the_reference() {
        // bun -e: supertonic.ts prepareText on each.
        let none: &[u32] = &[0];
        assert_eq!(prepare("Hello there!", none), "<en>Hello there!</en>");
        assert_eq!(prepare("  wait  ,  what  ", none), "<en>wait , what.</en>");
        assert_eq!(
            prepare("a—b “c” ‘d’ x@y #1 ♥", none),
            "<en>a-b \"c\"'d' x at y 1.</en>"
        );
        assert_eq!(
            prepare("so ''quiet'' \"\"now\"\"", none),
            "<en>so'quiet' \"now\"</en>"
        );
    }

    #[test]
    fn hangul_decomposes_by_formula() {
        assert_eq!(nfkd("한", &[0]), "\u{1112}\u{1161}\u{11ab}");
        assert_eq!(nfkd("가", &[0]), "\u{1100}\u{1161}");
    }
}
