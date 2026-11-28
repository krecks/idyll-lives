//! Cache keys on data URLs: a port of web/src/assets/build.ts (W0-017).
//!
//! Keeps one release's files apart from the last one's in the browser's cache: a file the build knows the contents of
//! is asked for by `?h=<hash>`, anything else by `?v=<build>`; `data:` and `blob:` stay as they are.
//! The module's state and the build's globals are one value, `BuildQuery`.

use std::collections::HashMap;

use crate::url::Url;

/// The state of the module and the globals it reads: `__BUILD_ID__`, `location.href` and what `useHashes` sets.
#[derive(Clone, Debug)]
pub struct BuildQuery {
    /// `__BUILD_ID__`; None outside Vite (every method then leaves its text alone).
    pub build_id: Option<String>,
    /// `location.href`, what a relative URL is resolved against.
    pub page: Url,
    /// File path below the site's base -> its content hash (the build's bundle); empty until `use_hashes`.
    pub hashes: HashMap<String, String>,
    /// The site's root; None until `use_hashes`.
    pub site: Option<Url>,
}

/// Where a content hash's query (`[?&]h=[0-9a-f]{12}` not followed by `[0-9a-z]`) starts at `at`, and its length.
fn hash_query_at(bytes: &[u8], at: usize) -> Option<usize> {
    if !matches!(bytes.get(at), Some(b'?' | b'&')) || bytes.get(at + 1..at + 3) != Some(b"h=") {
        return None;
    }
    let digits = bytes.get(at + 3..at + 15)?;
    if !digits
        .iter()
        .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    {
        return None;
    }
    match bytes.get(at + 15) {
        Some(b'0'..=b'9' | b'a'..=b'z') => None,
        _ => Some(15),
    }
}

/// `HASH_QUERY.test(text)`.
fn has_hash_query(text: &str) -> bool {
    let bytes = text.as_bytes();
    (0..bytes.len()).any(|at| hash_query_at(bytes, at).is_some())
}

impl BuildQuery {
    /// A build with no hashes yet, on `page`.
    pub fn new(build_id: Option<String>, page: Url) -> BuildQuery {
        BuildQuery {
            build_id,
            page,
            hashes: HashMap::new(),
            site: None,
        }
    }

    /// `v=<build id>`, or empty outside Vite.
    fn query(&self) -> String {
        match &self.build_id {
            Some(id) => format!("v={id}"),
            None => String::new(),
        }
    }

    /// The build's content hashes (`bundle.ts`, once it has the bundle): paths below `base`, the site's root.
    pub fn use_hashes(&mut self, index: &[(String, String)], base: Url) {
        self.hashes = index.iter().cloned().collect();
        self.site = Some(base);
    }

    /// The content hash the build gave the file at `url`, if it has one (a URL with a query of its own has none).
    fn hash_of(&self, url: &str) -> Option<&String> {
        let site = self.site.as_ref()?;
        let file = Url::parse(url, Some(&self.page))?;
        if !file.search().is_empty()
            || !file.hash().is_empty()
            || file.origin() != site.origin()
            || !file.pathname().starts_with(site.pathname())
        {
            return None;
        }
        // `Url` does not percent-encode, as `new URL` does (a space is `%20` in a pathname).
        let path = file.pathname()[site.pathname().len()..].replace(' ', "%20");
        self.hashes.get(&path)
    }

    /// `url` as this build fetches it (once): by its content hash where the build knows it, else with this
    /// build's query (`data:` and `blob:` URLs stay as they are).
    pub fn with_build(&self, url: &str) -> String {
        let query = self.query();
        if query.is_empty()
            || url.starts_with("data:")
            || url.starts_with("blob:")
            || url.contains(&query)
        {
            return url.to_string();
        }
        if has_hash_query(url) {
            return url.to_string();
        }
        let tail = match self.hash_of(url) {
            Some(hash) => format!("h={hash}"),
            None => query,
        };
        format!("{url}{}{tail}", if url.contains('?') { '&' } else { '?' })
    }

    /// `text` (a URL, or JSON holding URLs) without the queries `with_build` adds: for keys that outlive a build.
    pub fn without_build(&self, text: &str) -> String {
        let query = self.query();
        if query.is_empty() {
            return text.to_string();
        }
        let text = text
            .replace(&format!("?{query}"), "")
            .replace(&format!("&{query}"), "");
        let bytes = text.as_bytes();
        let mut out = String::with_capacity(text.len());
        let mut at = 0;
        let mut copied = 0;
        while at < bytes.len() {
            match hash_query_at(bytes, at) {
                Some(len) => {
                    out.push_str(&text[copied..at]);
                    at += len;
                    copied = at;
                }
                None => at += 1,
            }
        }
        out.push_str(&text[copied..]);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SITE: &str = "https://example.org/game/";

    fn build() -> BuildQuery {
        let page = Url::parse(&format!("{SITE}index.html"), None).unwrap();
        BuildQuery::new(Some("abc1234".to_string()), page)
    }

    fn hashes() -> Vec<(String, String)> {
        [
            ("assets/opt/models/chair.glb", "0123456789ab"),
            ("content/talk/en.json", "ba9876543210"),
            ("assets/a%20b.png", "aaaaaaaaaaaa"),
        ]
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
    }

    #[test]
    fn by_the_builds_id_until_the_hashes_are_known_and_for_files_without_one() {
        let mut b = build();
        assert_eq!(
            b.with_build(&format!("{SITE}assets/models/chair.glb")),
            format!("{SITE}assets/models/chair.glb?v=abc1234")
        );
        b.use_hashes(&hashes(), Url::parse(SITE, None).unwrap());
        assert_eq!(
            b.with_build(&format!("{SITE}assets/models/sofa.glb")),
            format!("{SITE}assets/models/sofa.glb?v=abc1234")
        );
        assert_eq!(
            b.with_build(&format!("{SITE}bundle.json")),
            format!("{SITE}bundle.json?v=abc1234")
        );
    }

    #[test]
    fn by_content_hash_where_the_build_has_one_relative_or_absolute_once() {
        let mut b = build();
        b.use_hashes(&hashes(), Url::parse(SITE, None).unwrap());
        assert_eq!(
            b.with_build(&format!("{SITE}assets/opt/models/chair.glb")),
            format!("{SITE}assets/opt/models/chair.glb?h=0123456789ab")
        );
        assert_eq!(
            b.with_build("/game/content/talk/en.json"),
            "/game/content/talk/en.json?h=ba9876543210"
        );
        assert_eq!(
            b.with_build(&format!("{SITE}assets/a b.png")),
            format!("{SITE}assets/a b.png?h=aaaaaaaaaaaa")
        );
        let hashed = b.with_build(&format!("{SITE}assets/opt/models/chair.glb"));
        assert_eq!(b.with_build(&hashed), hashed);
        assert_eq!(
            b.with_build("https://other.example/game/assets/opt/models/chair.glb"),
            "https://other.example/game/assets/opt/models/chair.glb?v=abc1234"
        );
        assert_eq!(
            b.with_build(&format!("{SITE}assets/opt/models/chair.glb?pack=1")),
            format!("{SITE}assets/opt/models/chair.glb?pack=1&v=abc1234")
        );
        assert_eq!(b.with_build("data:,x"), "data:,x");
    }

    #[test]
    fn keys_that_outlive_a_build_carry_neither_query() {
        let b = build();
        let entry = format!(
            "{{\"url\":\"{SITE}assets/opt/models/chair.glb?h=0123456789ab\",\"far\":\"{SITE}assets/models/far.glb?v=abc1234\"}}"
        );
        let want = format!(
            "{{\"url\":\"{SITE}assets/opt/models/chair.glb\",\"far\":\"{SITE}assets/models/far.glb\"}}"
        );
        assert_eq!(b.without_build(&entry), want);
        assert_eq!(
            b.without_build(&format!("{SITE}x.glb?pack=1&h=0123456789ab")),
            format!("{SITE}x.glb?pack=1")
        );
    }
}
