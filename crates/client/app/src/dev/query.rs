//! A dev page's flags: the page's query string (`?keys=a,b&still`), decoded. A flag without a value is there (`has`).

/// The query of a page's address, as pairs in order.
#[derive(Default, Clone, Debug)]
pub struct Query(Vec<(String, String)>);

fn decoded(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => out.push(b' '),
            b'%' if b
                .get(i + 1..i + 3)
                .is_some_and(|h| h.iter().all(u8::is_ascii_hexdigit)) =>
            {
                let h = std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("00");
                out.push(u8::from_str_radix(h, 16).unwrap_or(b'?'));
                i += 2;
            }
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

impl Query {
    /// The flags of `url` (everything after the first `?`, up to a `#`).
    pub fn of(url: &str) -> Query {
        let Some((_, q)) = url.split_once('?') else {
            return Query::default();
        };
        let q = q.split('#').next().unwrap_or("");
        Query(
            q.split('&')
                .filter(|p| !p.is_empty())
                .map(|p| match p.split_once('=') {
                    Some((k, v)) => (decoded(k), decoded(v)),
                    None => (decoded(p), String::new()),
                })
                .collect(),
        )
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.0
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }

    pub fn has(&self, key: &str) -> bool {
        self.get(key).is_some()
    }

    /// A number (the flag is there with a number in it).
    pub fn num(&self, key: &str) -> Option<f64> {
        self.get(key)?.parse().ok().filter(|n: &f64| n.is_finite())
    }

    /// A comma list.
    pub fn list(&self, key: &str) -> Option<Vec<String>> {
        Some(self.get(key)?.split(',').map(String::from).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flags_with_and_without_values() {
        let q = Query::of("http://x/rs/?dev=characters&manual&skin=%23F3D6C2&cols=6#top");
        assert_eq!(q.get("dev"), Some("characters"));
        assert!(q.has("manual"));
        assert_eq!(q.get("skin"), Some("#F3D6C2"));
        assert_eq!(q.num("cols"), Some(6.0));
        assert_eq!(q.get("nothing"), None);
        assert_eq!(q.list("dev"), Some(vec!["characters".to_string()]));
    }
}
