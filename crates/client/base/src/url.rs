//! `new URL(input, base)` for the game's own addresses, without a browser: the page, the files beside it and what a
//! manifest names. Used where the TypeScript resolved one address against another or read its parts.
//! shortcut: `http:`, `https:` and whole `data:`/`blob:` addresses only, taken as written (nothing is percent-encoded,
//! a default port stays, a `blob:`'s origin is `null`); use the `url` crate if a pack may ever name a file with a space.

/// An address in its parts. `href` puts them together again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Url {
    /// With its colon: `https:`.
    scheme: String,
    /// `example.org:8080`; empty for `data:` and `blob:`.
    host: String,
    path: String,
    /// With its `?`, or empty.
    search: String,
    /// With its `#`, or empty.
    hash: String,
}

impl Url {
    /// `new URL(input, base)`. None where JavaScript throws: a relative `input` without a `base`.
    pub fn parse(input: &str, base: Option<&Url>) -> Option<Url> {
        let input = input.trim();
        let (rest, hash) = match input.find('#') {
            Some(at) => (&input[..at], &input[at..]),
            None => (input, ""),
        };
        let (rest, search) = match rest.find('?') {
            Some(at) => (&rest[..at], &rest[at..]),
            None => (rest, ""),
        };
        let url = |scheme: &str, host: &str, path: String, search: &str| Url {
            scheme: scheme.to_string(),
            host: host.to_string(),
            path,
            search: search.to_string(),
            hash: hash.to_string(),
        };
        if let Some(colon) = scheme_end(rest) {
            let scheme = rest[..=colon].to_ascii_lowercase();
            let after = &rest[colon + 1..];
            if scheme != "http:" && scheme != "https:" {
                return Some(url(&scheme, "", after.to_string(), search));
            }
            let after = after.strip_prefix("//")?;
            let (host, path) = after.split_at(after.find('/').unwrap_or(after.len()));
            return Some(url(
                &scheme,
                &host.to_ascii_lowercase(),
                without_dots(path),
                search,
            ));
        }
        let base = base.filter(|b| !b.host.is_empty())?;
        if let Some(after) = rest.strip_prefix("//") {
            let (host, path) = after.split_at(after.find('/').unwrap_or(after.len()));
            return Some(url(
                &base.scheme,
                &host.to_ascii_lowercase(),
                without_dots(path),
                search,
            ));
        }
        if rest.starts_with('/') {
            return Some(url(&base.scheme, &base.host, without_dots(rest), search));
        }
        if rest.is_empty() {
            let search = if input.starts_with('?') {
                search
            } else {
                &base.search
            };
            return Some(url(&base.scheme, &base.host, base.path.clone(), search));
        }
        let folder = &base.path[..=base.path.rfind('/').unwrap_or(0)];
        Some(url(
            &base.scheme,
            &base.host,
            without_dots(&format!("{folder}{rest}")),
            search,
        ))
    }

    pub fn href(&self) -> String {
        let slashes = if self.host.is_empty() { "" } else { "//" };
        format!(
            "{}{slashes}{}{}{}{}",
            self.scheme, self.host, self.path, self.search, self.hash
        )
    }

    /// `https://example.org`; `null` for `data:` and `blob:`.
    pub fn origin(&self) -> String {
        if self.host.is_empty() {
            return "null".to_string();
        }
        format!("{}//{}", self.scheme, self.host)
    }

    pub fn pathname(&self) -> &str {
        &self.path
    }

    /// With its `?`; empty with no query.
    pub fn search(&self) -> &str {
        if self.search == "?" { "" } else { &self.search }
    }

    /// With its `#`; empty with no fragment.
    pub fn hash(&self) -> &str {
        if self.hash == "#" { "" } else { &self.hash }
    }
}

/// Where the colon of a leading scheme (`https:`, `data:`) is.
fn scheme_end(text: &str) -> Option<usize> {
    let colon = text.find(':')?;
    let name = &text[..colon];
    let letters = name.starts_with(|c: char| c.is_ascii_alphabetic());
    (letters
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c)))
    .then_some(colon)
}

/// A path with its `.` and `..` steps taken; an empty one is `/`.
fn without_dots(path: &str) -> String {
    let steps: Vec<&str> = path.split('/').skip(1).collect();
    let mut out: Vec<&str> = Vec::new();
    for (i, step) in steps.iter().enumerate() {
        let last = i + 1 == steps.len();
        match *step {
            "." | ".." => {
                if *step == ".." {
                    out.pop();
                }
                if last {
                    out.push("");
                }
            }
            step => out.push(step),
        }
    }
    format!("/{}", out.join("/"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_as_the_browser_does() {
        // Expected parts are JavaScript's `new URL(input, base)`: href, origin, pathname, search, hash.
        for (input, base, want) in [
            (
                "assets/manifest.json",
                "https://example.org/idyll/",
                [
                    "https://example.org/idyll/assets/manifest.json",
                    "https://example.org",
                    "/idyll/assets/manifest.json",
                    "",
                    "",
                ],
            ),
            (
                "../x.png",
                "https://e.org/a/b/c.json",
                ["https://e.org/a/x.png", "https://e.org", "/a/x.png", "", ""],
            ),
            (
                "/x",
                "https://e.org/a/b",
                ["https://e.org/x", "https://e.org", "/x", "", ""],
            ),
            (
                "./t.ktx2?h=abc#f",
                "https://e.org/a/b/m.json",
                [
                    "https://e.org/a/b/t.ktx2?h=abc#f",
                    "https://e.org",
                    "/a/b/t.ktx2",
                    "?h=abc",
                    "#f",
                ],
            ),
            (
                "https://o.org/y",
                "https://e.org/a/",
                ["https://o.org/y", "https://o.org", "/y", "", ""],
            ),
            (
                "//cdn.org/y",
                "https://e.org/a/",
                ["https://cdn.org/y", "https://cdn.org", "/y", "", ""],
            ),
            (
                "?q=1",
                "https://e.org/a/b?x#y",
                ["https://e.org/a/b?q=1", "https://e.org", "/a/b", "?q=1", ""],
            ),
            (
                "#z",
                "https://e.org/a/b?x",
                ["https://e.org/a/b?x#z", "https://e.org", "/a/b", "?x", "#z"],
            ),
            (
                "",
                "https://e.org/a/b?x#y",
                ["https://e.org/a/b?x", "https://e.org", "/a/b", "?x", ""],
            ),
            (
                "../../../x",
                "https://e.org/a/b",
                ["https://e.org/x", "https://e.org", "/x", "", ""],
            ),
            (
                "a/./b/../c",
                "http://localhost:5173/",
                [
                    "http://localhost:5173/a/c",
                    "http://localhost:5173",
                    "/a/c",
                    "",
                    "",
                ],
            ),
            (
                "..",
                "https://e.org/a/b/c",
                ["https://e.org/a/", "https://e.org", "/a/", "", ""],
            ),
            (
                ".",
                "https://e.org/a/b/c",
                ["https://e.org/a/b/", "https://e.org", "/a/b/", "", ""],
            ),
            (
                "data:image/png;base64,AAAA",
                "https://e.org/a/",
                [
                    "data:image/png;base64,AAAA",
                    "null",
                    "image/png;base64,AAAA",
                    "",
                    "",
                ],
            ),
        ] {
            let base = Url::parse(base, None).unwrap();
            let url = Url::parse(input, Some(&base)).unwrap();
            assert_eq!(
                [
                    url.href().as_str(),
                    url.origin().as_str(),
                    url.pathname(),
                    url.search(),
                    url.hash()
                ],
                want,
                "{input}"
            );
        }
    }

    #[test]
    fn reads_a_whole_address() {
        let page = Url::parse("http://localhost:5173/idyll/?client=rs#top", None).unwrap();
        assert_eq!(
            (
                page.origin().as_str(),
                page.pathname(),
                page.search(),
                page.hash()
            ),
            ("http://localhost:5173", "/idyll/", "?client=rs", "#top")
        );
        assert_eq!(
            Url::parse("https://e.org", None).unwrap().href(),
            "https://e.org/"
        );
        assert_eq!(Url::parse("x", None), None);
    }
}
