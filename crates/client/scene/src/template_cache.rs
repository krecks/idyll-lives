//! Built model templates by key, each built once and kept: a port of web/src/render/shared/templateCache.ts.
//! One built without its file (`failed`) is built again once the file comes: `invalidate` sets it aside, so the next
//! `begin` of its key starts a build afresh, and `dispose_stale` disposes what was set aside. The owner calls
//! `invalidate` only between its builds and `dispose_stale` once a build after it has finished.
//!
//! A template still being built when its file comes can't be told apart yet: it's noted, and if it turns out to be
//! built without the file, the hooks are told of the file again (`retell`).
//!
//! Sans-IO: the TS cache holds promises; here the owner runs the build (an async task or a job) between `begin`
//! and `finish`/`fail`.

use std::collections::{BTreeMap, BTreeSet};

/// What a cache needs of a template: the files it was built without.
pub trait CachedTemplate {
    fn failed(&self) -> &[String];
}

/// How an engine's templates go.
pub trait TemplateHooks<T> {
    /// Tells the scene's or app's listeners of the file at `url` again.
    fn retell(&mut self, url: &str);
    /// Whether the scene or app has gone.
    fn gone(&self) -> bool;
    /// Stops drawing a template set aside.
    fn hide(&mut self, template: &T);
    /// Disposes a template set aside (its materials are shared and stay).
    fn dispose(&mut self, template: T);
}

enum State<T> {
    Building,
    /// The build threw: stays cached as it is.
    Failed,
    /// Built; None is a build that came to nothing (the TS's `null`).
    Built(Option<T>),
}

struct Entry<T> {
    token: u64,
    state: State<T>,
    /// Files that came while it was being built.
    came: BTreeSet<String>,
}

pub struct TemplateCache<T: CachedTemplate, H: TemplateHooks<T>> {
    entries: BTreeMap<String, Entry<T>>,
    /// Set aside by `invalidate`, to be disposed by `dispose_stale`.
    stale: Vec<(String, T)>,
    hooks: H,
    next_token: u64,
    /// Builds started in any cache of this one (the bench's `templateBuilds().started`).
    pub started: u64,
}

impl<T: CachedTemplate, H: TemplateHooks<T>> TemplateCache<T, H> {
    pub fn new(hooks: H) -> Self {
        Self {
            entries: BTreeMap::new(),
            stale: Vec::new(),
            hooks,
            next_token: 0,
            started: 0,
        }
    }

    /// Asks for `key`: Some(token) the first time (or the first since it was set aside), and the caller builds it and
    /// ends with `finish`/`fail` under that token; None when it is built or being built.
    pub fn begin(&mut self, key: &str) -> Option<u64> {
        if self.entries.contains_key(key) {
            return None;
        }
        self.next_token += 1;
        self.started += 1;
        self.entries.insert(
            key.to_string(),
            Entry {
                token: self.next_token,
                state: State::Building,
                came: BTreeSet::new(),
            },
        );
        Some(self.next_token)
    }

    /// The build under `token` is done. Built without a file that came meanwhile: the hooks are told again.
    pub fn finish(&mut self, key: &str, token: u64, value: Option<T>) {
        let Some(e) = self.entries.get_mut(key).filter(|e| e.token == token) else {
            return;
        };
        let came = std::mem::take(&mut e.came);
        let missed: Vec<String> = value.as_ref().map_or(Vec::new(), |v| {
            v.failed()
                .iter()
                .filter(|u| came.contains(*u))
                .cloned()
                .collect()
        });
        e.state = State::Built(value);
        if !missed.is_empty() && !self.hooks.gone() {
            for url in &missed {
                self.hooks.retell(url);
            }
        }
    }

    /// The build under `token` threw: it stays cached as it is.
    pub fn fail(&mut self, key: &str, token: u64) {
        if let Some(e) = self.entries.get_mut(key).filter(|e| e.token == token) {
            e.came.clear();
            e.state = State::Failed;
        }
    }

    /// The template under `key` if it's built (None while it's being built, never asked for, or a null build).
    pub fn built(&self, key: &str) -> Option<&T> {
        match self.entries.get(key) {
            Some(Entry {
                state: State::Built(v),
                ..
            }) => v.as_ref(),
            _ => None,
        }
    }

    pub fn has(&self, key: &str) -> bool {
        self.entries.contains_key(key)
    }

    /// Forgets `key`'s template, without disposing it (whoever calls this does).
    pub fn delete(&mut self, key: &str) -> Option<T> {
        match self.entries.remove(key)?.state {
            State::Built(v) => v,
            _ => None,
        }
    }

    /// Forgets every template, without disposing them; what was set aside stays for `dispose_stale`.
    pub fn clear(&mut self) {
        self.entries.clear();
    }

    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.entries.keys().map(String::as_str)
    }

    /// Calls `f` with every template built and its key.
    pub fn for_each_built(&self, mut f: impl FnMut(&T, &str)) {
        for (k, e) in &self.entries {
            if let State::Built(Some(v)) = &e.state {
                f(v, k);
            }
        }
    }

    /// Hides the templates set aside (until `dispose_stale`), or the one under `key`.
    pub fn hide_stale(&mut self, key: Option<&str>) {
        for (k, t) in &self.stale {
            if key.is_none_or(|key| key == k) {
                self.hooks.hide(t);
            }
        }
    }

    /// The file at `url` has come: the templates built without it are set aside (still drawn, until `dispose_stale`)
    /// and the next `begin` of their keys builds them again. Their keys.
    pub fn invalidate(&mut self, url: &str) -> Vec<String> {
        let mut keys = Vec::new();
        let names: Vec<String> = self.entries.keys().cloned().collect();
        for key in names {
            let e = self.entries.get_mut(&key).unwrap();
            let failed = match &e.state {
                State::Building => {
                    e.came.insert(url.to_string());
                    continue;
                }
                State::Built(Some(t)) => t.failed().iter().any(|u| u == url),
                _ => false,
            };
            if !failed {
                continue;
            }
            if let Some(Entry {
                state: State::Built(Some(t)),
                ..
            }) = self.entries.remove(&key)
            {
                self.stale.push((key.clone(), t));
                keys.push(key);
            }
        }
        keys
    }

    /// Disposes the templates built without their files and forgets them: for when nothing draws them any more.
    pub fn drop_failed(&mut self) {
        let names: Vec<String> = self.entries.keys().cloned().collect();
        for key in names {
            let has_failed = matches!(&self.entries[&key].state, State::Built(Some(t)) if !t.failed().is_empty());
            if !has_failed {
                continue;
            }
            if let Some(Entry {
                state: State::Built(Some(t)),
                ..
            }) = self.entries.remove(&key)
            {
                self.stale.push((key, t));
            }
        }
        self.dispose_stale(None);
    }

    /// Disposes the templates set aside, or those under `keys`; whether there were any.
    pub fn dispose_stale(&mut self, keys: Option<&[String]>) -> bool {
        let (going, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut self.stale)
            .into_iter()
            .partition(|(k, _)| keys.is_none_or(|ks| ks.contains(k)));
        self.stale = kept;
        let any = !going.is_empty();
        for (_, t) in going {
            self.hooks.dispose(t);
        }
        any
    }

    pub fn hooks(&self) -> &H {
        &self.hooks
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct T(&'static str, Vec<String>);
    impl CachedTemplate for T {
        fn failed(&self) -> &[String] {
            &self.1
        }
    }
    #[derive(Default)]
    struct Log(Vec<String>);
    impl TemplateHooks<T> for Log {
        fn retell(&mut self, url: &str) {
            self.0.push(format!("retell {url}"));
        }
        fn gone(&self) -> bool {
            false
        }
        fn hide(&mut self, t: &T) {
            self.0.push(format!("hide {}", t.0));
        }
        fn dispose(&mut self, t: T) {
            self.0.push(format!("dispose {}", t.0));
        }
    }
    fn t(name: &'static str, failed: &[&str]) -> Option<T> {
        Some(T(name, failed.iter().map(|s| s.to_string()).collect()))
    }

    #[test]
    fn built_once_set_aside_when_its_file_comes_then_built_afresh() {
        let mut c = TemplateCache::new(Log::default());
        let tok = c.begin("k").unwrap();
        assert!(c.begin("k").is_none());
        assert!(c.built("k").is_none());
        c.finish("k", tok, t("old", &["a.glb"]));
        assert_eq!(c.built("k").unwrap().0, "old");
        assert!(c.invalidate("other.glb").is_empty());
        assert_eq!(c.invalidate("a.glb"), ["k"]);
        c.hide_stale(Some("nope"));
        c.hide_stale(None);
        let tok2 = c.begin("k").unwrap();
        c.finish("k", tok2, t("new", &[]));
        assert!(c.dispose_stale(Some(&["k".to_string()])));
        assert!(!c.dispose_stale(None));
        assert_eq!(c.hooks().0, ["hide old", "dispose old"]);
        assert_eq!(c.built("k").unwrap().0, "new");
        assert_eq!(c.started, 2);
    }

    #[test]
    fn a_file_that_came_mid_build_is_told_again() {
        let mut c = TemplateCache::new(Log::default());
        let tok = c.begin("k").unwrap();
        assert!(c.invalidate("a.glb").is_empty());
        c.finish("k", tok, t("x", &["a.glb", "b.glb"]));
        assert_eq!(c.hooks().0, ["retell a.glb"]);
        // A key set aside and rebuilt makes a stale token's finish a no-op.
        c.invalidate("a.glb");
        let tok2 = c.begin("k").unwrap();
        c.finish("k", tok, t("stale", &[]));
        assert!(c.built("k").is_none());
        c.finish("k", tok2, None);
        assert!(c.has("k") && c.built("k").is_none());
        c.drop_failed();
        assert_eq!(c.hooks().0.last().unwrap(), "dispose x");
    }
}
