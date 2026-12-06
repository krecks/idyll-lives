//! A tiny pattern matcher for the checks' lines, standing for the TS's regular expressions in `problems.ts`.
//!
//! A pattern is literal text with `*` (any run, even empty), `#` (one or more digits), `%` (one or more digits or
//! dots) and `~` (one or more word characters: `\w+`); a leading `^` and a trailing `$` anchor it, else it may match
//! anywhere. Every pattern the Problems list uses is one of these.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tok {
    Lit(char),
    Any,
    Digits,
    Num,
    Word,
}

fn tokens(p: &str) -> (bool, Vec<Tok>, bool) {
    let (start, p) = match p.strip_prefix('^') {
        Some(r) => (true, r),
        None => (false, p),
    };
    let (end, p) = match p.strip_suffix('$') {
        Some(r) => (true, r),
        None => (false, p),
    };
    let toks = p
        .chars()
        .map(|c| match c {
            '*' => Tok::Any,
            '#' => Tok::Digits,
            '%' => Tok::Num,
            '~' => Tok::Word,
            c => Tok::Lit(c),
        })
        .collect();
    (start, toks, end)
}

/// Whether `toks` match `text` from its start; `end`: to its very end. Returns where the match ended (the first
/// way found, as a regular expression's greedy runs backtrack).
fn at(toks: &[Tok], text: &[char], end: bool) -> Option<usize> {
    let Some((&first, rest)) = toks.split_first() else {
        return if !end || text.is_empty() {
            Some(0)
        } else {
            None
        };
    };
    let run = |ok: fn(char) -> bool| {
        let n = text.iter().take_while(|&&c| ok(c)).count();
        (1..=n)
            .rev()
            .find_map(|k| at(rest, &text[k..], end).map(|e| e + k))
    };
    match first {
        Tok::Lit(c) => (text.first() == Some(&c))
            .then(|| at(rest, &text[1..], end).map(|e| e + 1))
            .flatten(),
        Tok::Any => (0..=text.len())
            .rev()
            .find_map(|k| at(rest, &text[k..], end).map(|e| e + k)),
        Tok::Digits => run(|c| c.is_ascii_digit()),
        Tok::Num => run(|c| c.is_ascii_digit() || c == '.'),
        Tok::Word => run(|c| c.is_ascii_alphanumeric() || c == '_'),
    }
}

/// Where (char index) the first match of `pattern` in `text` starts and ends.
pub fn find(pattern: &str, text: &str) -> Option<(usize, usize)> {
    let (start, toks, end) = tokens(pattern);
    let chars: Vec<char> = text.chars().collect();
    let last = if start { 0 } else { chars.len() };
    (0..=last).find_map(|s| at(&toks, &chars[s..], end).map(|e| (s, s + e)))
}

/// Whether `pattern` matches `text`.
pub fn test(pattern: &str, text: &str) -> bool {
    find(pattern, text).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_patterns_the_checks_lines_use() {
        assert!(test(
            "^plot # (~) has no way to a road$",
            "plot 4 (house) has no way to a road"
        ));
        assert!(test(
            "^plot # % m from its road$",
            "plot 4 12.5 m from its road"
        ));
        assert!(!test("^plot # on a road$", "plot x on a road"));
        assert!(test(" has no way out$", "Ashby has no way out"));
        assert!(test(
            "'s deck is # m long",
            "Mill Lane's deck is 80 m long and more"
        ));
        assert!(test("^road # * has no name$", "road 3 (lane) has no name"));
        assert_eq!(
            find(
                " ends # m past the last road it meets",
                "Far Lane ends 120 m past the last road it meets"
            ),
            Some((8, 47))
        );
        assert!(!test("^a$", "ab"));
    }
}
