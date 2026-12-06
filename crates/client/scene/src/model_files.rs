//! A renderer's model files as they load: the policy of web/src/render/shared/modelFiles.ts (R-04), engine-free and
//! without promises. The renderer asks for a file (`load`), runs the imports it is given (`next_import`) wherever it
//! likes (a job worker), says how each went (`done`), and moves time on once a frame (`tick`: the background
//! retries, and letting go of idle files).
//!
//! Each file is imported once; a failed import is not kept (the next build tries it again), and is tried again in
//! the background 5 s, 30 s and 120 s later, from the start when the browser comes back online, while anyone
//! listens for arrivals (`listen`). Whoever drew something without it (a box, or nothing) learns when it comes
//! (`take_arrived`) and builds it again. At most 3 imports run at once, those a build waits for (`now`) before
//! background ones. A file no built model uses (`use_file`, `release`) is kept among the last 96 such files, then
//! let go of (returned by `tick`), and imported again if it is wanted again. The files kept are the CPU copy of
//! every model's geometry (the readers of `readMesh` take their vertices from them).

use std::collections::{HashMap, VecDeque};

/// After a file fails to load, how long (ms) until it is tried again in the background, try by try.
pub const RETRY_AFTER_MS: [f64; 3] = [5_000.0, 30_000.0, 120_000.0];
/// Files kept that no built model uses (the most recently wanted).
pub const IDLE_FILES: usize = 96;
/// Files imported at once at most: each holds its download, its decoded views and its vertices until it is read.
pub const IMPORTS_AT_ONCE: usize = 3;

enum State<F> {
    /// Waiting for its turn.
    Waiting,
    Importing,
    Loaded(F),
}

struct Failed {
    tries: usize,
    /// When the next background try is due (ms on the `tick` clock).
    due: Option<f64>,
}

pub struct ModelFiles<F> {
    files: HashMap<String, State<F>>,
    /// Waiting their turn: a build's first, then background ones.
    turns_now: VecDeque<String>,
    turns_later: VecDeque<String>,
    importing: usize,
    failed: HashMap<String, Failed>,
    users: HashMap<String, usize>,
    /// Loaded files nothing uses, the least recently wanted first.
    idle: Vec<String>,
    listening: bool,
    arrived: Vec<String>,
    trim_due: bool,
    gone: bool,
    clock: f64,
    idle_limit: usize,
    at_once: usize,
}

impl<F> Default for ModelFiles<F> {
    fn default() -> Self {
        ModelFiles::new(IDLE_FILES, IMPORTS_AT_ONCE)
    }
}

impl<F> ModelFiles<F> {
    pub fn new(idle_limit: usize, at_once: usize) -> ModelFiles<F> {
        ModelFiles {
            files: HashMap::new(),
            turns_now: VecDeque::new(),
            turns_later: VecDeque::new(),
            importing: 0,
            failed: HashMap::new(),
            users: HashMap::new(),
            idle: Vec::new(),
            listening: false,
            arrived: Vec::new(),
            trim_due: false,
            gone: false,
            clock: 0.0,
            idle_limit,
            at_once: at_once.max(1),
        }
    }

    /// The file at `url` if it is loaded; else its import is asked for (once), in its turn (`now`: a build waits
    /// for it, before background ones). Wanted again, an idle file is the last of them to go.
    pub fn load(&mut self, url: &str, now: bool) -> Option<&F> {
        if !self.files.contains_key(url) {
            self.files.insert(url.to_string(), State::Waiting);
            if now {
                self.turns_now.push_back(url.to_string());
            } else {
                self.turns_later.push_back(url.to_string());
            }
        }
        if let Some(i) = self.idle.iter().position(|u| u == url) {
            let u = self.idle.remove(i);
            self.idle.push(u);
        }
        self.get(url)
    }

    /// The next import to run, if one is waiting and fewer than the limit run: (url, whether a build waits for it).
    pub fn next_import(&mut self) -> Option<(String, bool)> {
        while self.importing < self.at_once {
            let (url, now) = match self.turns_now.pop_front() {
                Some(u) => (u, true),
                None => (self.turns_later.pop_front()?, false),
            };
            if let Some(state @ State::Waiting) = self.files.get_mut(&url) {
                *state = State::Importing;
                self.importing += 1;
                return Some((url, now));
            }
        }
        None
    }

    /// An import given by `next_import` has ended. Only the import counts as the file failing (a file that loads but
    /// can't be built isn't fetched again).
    pub fn done(&mut self, url: &str, result: Result<F, String>) {
        if !matches!(self.files.get(url), Some(State::Importing)) {
            return;
        }
        self.importing -= 1;
        match result {
            Ok(f) => {
                self.files.insert(url.to_string(), State::Loaded(f));
                self.arrived_file(url);
            }
            Err(_) => {
                self.files.remove(url);
                self.failed.entry(url.to_string()).or_insert(Failed {
                    tries: 0,
                    due: None,
                });
                self.schedule_retry(url);
            }
        }
    }

    /// A loaded file: one nothing uses yet is idle; one that had failed is told to the listeners.
    fn arrived_file(&mut self, url: &str) {
        if !self.users.contains_key(url) {
            self.idle.push(url.to_string());
            self.trim_due = true;
        }
        if self.failed.remove(url).is_some() {
            self.arrived.push(url.to_string());
        }
    }

    fn schedule_retry(&mut self, url: &str) {
        let (listening, gone, clock) = (self.listening, self.gone, self.clock);
        let Some(f) = self.failed.get_mut(url) else {
            return;
        };
        if f.due.is_some() || f.tries >= RETRY_AFTER_MS.len() || !listening || gone {
            return;
        }
        f.due = Some(clock + RETRY_AFTER_MS[f.tries]);
    }

    /// Time moves on to `now_ms`: background tries that are due start (one under way for a build is the try),
    /// and idle files past the limit are let go of, the least recently wanted first. Returns those let go of.
    pub fn tick(&mut self, now_ms: f64) -> Vec<(String, F)> {
        self.clock = now_ms;
        let due: Vec<String> = self
            .failed
            .iter()
            .filter(|(_, f)| f.due.is_some_and(|d| d <= now_ms))
            .map(|(u, _)| u.clone())
            .collect();
        for url in due {
            let f = self.failed.get_mut(&url).expect("listed");
            f.due = None;
            f.tries += 1;
            // A load under way (a build's) is this try: if it fails, the next is set from `done`.
            if !self.gone && !self.files.contains_key(&url) {
                self.load(&url, false);
            }
        }
        let mut evicted = Vec::new();
        if self.trim_due {
            self.trim_due = false;
            while self.idle.len() > self.idle_limit {
                let url = self.idle.remove(0);
                if let Some(State::Loaded(f)) = self.files.remove(&url) {
                    evicted.push((url, f));
                }
            }
        }
        evicted
    }

    /// Back online: what failed (in an outage, most likely) is tried again from the start.
    pub fn online(&mut self) {
        let urls: Vec<String> = self.failed.keys().cloned().collect();
        for url in urls {
            if let Some(f) = self.failed.get_mut(&url) {
                f.due = None;
                f.tries = 0;
            }
            self.schedule_retry(&url);
        }
    }

    /// Someone (or no one) rebuilds what was drawn without a file when it comes: only then are failed files tried
    /// in the background.
    pub fn listen(&mut self, on: bool) {
        self.listening = on;
        if on {
            let urls: Vec<String> = self.failed.keys().cloned().collect();
            for url in urls {
                self.schedule_retry(&url);
            }
        }
    }

    /// The files that came after failing (or were told again, `retell`), since the last call.
    pub fn take_arrived(&mut self) -> Vec<String> {
        std::mem::take(&mut self.arrived)
    }

    /// Tells the listeners again that `url` has come (a template still being built when it came was built without it).
    pub fn retell(&mut self, url: &str) {
        self.arrived.push(url.to_string());
    }

    /// The scene has gone: no more tries, nobody to tell.
    pub fn dispose(&mut self) {
        self.gone = true;
        self.listening = false;
        self.failed.clear();
        self.arrived.clear();
    }

    /// A model built from the file at `url` is in use (until `release`).
    pub fn use_file(&mut self, url: &str) {
        *self.users.entry(url.to_string()).or_insert(0) += 1;
        self.idle.retain(|u| u != url);
    }

    /// A model built from the file at `url` has gone: the file is kept a while, then let go of once nothing uses it.
    pub fn release(&mut self, url: &str) {
        let left = self.users.get(url).copied().unwrap_or(0).saturating_sub(1);
        if left > 0 {
            self.users.insert(url.to_string(), left);
            return;
        }
        self.users.remove(url);
        if matches!(self.files.get(url), Some(State::Loaded(_)))
            && !self.idle.iter().any(|u| u == url)
        {
            self.idle.push(url.to_string());
        }
        self.trim_due = true;
    }

    /// No import is waiting or under way.
    pub fn settled(&self) -> bool {
        self.files.values().all(|s| matches!(s, State::Loaded(_)))
    }

    /// Whether the file at `url` is imported, or being imported, and kept.
    pub fn has(&self, url: &str) -> bool {
        self.files.contains_key(url)
    }

    pub fn get(&self, url: &str) -> Option<&F> {
        match self.files.get(url) {
            Some(State::Loaded(f)) => Some(f),
            _ => None,
        }
    }

    /// Each file kept (the memory census's).
    pub fn each(&self) -> impl Iterator<Item = &F> {
        self.files.values().filter_map(|s| match s {
            State::Loaded(f) => Some(f),
            _ => None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs every import that may start, each giving its url (or failing where `fail` says); returns their urls.
    fn run(f: &mut ModelFiles<String>, fail: impl Fn(&str) -> bool) -> Vec<String> {
        let mut started = Vec::new();
        while let Some((url, _)) = f.next_import() {
            started.push(url.clone());
            let result = if fail(&url) {
                Err("no".into())
            } else {
                Ok(url.clone())
            };
            f.done(&url, result);
        }
        started
    }

    fn evicted(f: &mut ModelFiles<String>) -> Vec<String> {
        f.tick(0.0).into_iter().map(|(u, _)| u).collect()
    }

    #[test]
    fn a_file_is_imported_once_while_it_is_kept() {
        let mut f = ModelFiles::new(2, 3);
        assert!(f.load("a", true).is_none());
        assert!(f.load("a", true).is_none());
        assert_eq!(run(&mut f, |_| false), ["a"]);
        assert_eq!(f.load("a", true).map(String::as_str), Some("a"));
        assert!(run(&mut f, |_| false).is_empty());
    }

    #[test]
    fn files_nothing_uses_go_the_least_recently_wanted_first_and_files_in_use_stay() {
        let mut f = ModelFiles::new(2, 3);
        let mut imported = Vec::new();
        for url in ["a", "b", "c"] {
            f.load(url, true);
            imported.extend(run(&mut f, |_| false));
            f.use_file(url);
        }
        // Nothing is idle yet: nothing goes.
        assert!(evicted(&mut f).is_empty());
        f.release("a");
        f.release("b");
        // `a` wanted again before `c` is let go of: `b` is the least recently wanted.
        assert!(f.load("a", true).is_some());
        f.release("c");
        assert_eq!(evicted(&mut f), ["b"]);
        // Wanted again after it went: imported again.
        f.load("b", true);
        imported.extend(run(&mut f, |_| false));
        assert_eq!(imported, ["a", "b", "c", "b"]);
    }

    #[test]
    fn a_file_used_twice_stays_until_both_let_go_of_it() {
        let mut f = ModelFiles::new(0, 3);
        f.load("a", true);
        run(&mut f, |_| false);
        f.use_file("a");
        f.use_file("a");
        f.release("a");
        assert!(evicted(&mut f).is_empty());
        assert!(f.has("a"));
        f.release("a");
        assert_eq!(evicted(&mut f), ["a"]);
        assert!(!f.has("a"));
    }

    #[test]
    fn a_file_read_ahead_of_time_is_idle_until_a_model_is_built_from_it() {
        let mut f = ModelFiles::new(1, 3);
        f.load("a", false);
        run(&mut f, |_| false);
        f.load("b", false);
        run(&mut f, |_| false);
        assert_eq!(evicted(&mut f), ["a"]);
        f.use_file("b");
        f.load("c", false);
        run(&mut f, |_| false);
        assert!(evicted(&mut f).is_empty());
    }

    #[test]
    fn settled_waits_for_every_import_under_way() {
        let mut f = ModelFiles::<String>::default();
        f.load("slow", true);
        assert!(!f.settled());
        let (url, now) = f.next_import().unwrap();
        assert!(now);
        assert!(!f.settled());
        f.done(&url, Ok(url.clone()));
        assert!(f.settled());
    }

    #[test]
    fn a_few_files_are_imported_at_a_time_the_ones_a_build_waits_for_first() {
        let mut f = ModelFiles::<String>::new(96, 2);
        for (url, now) in [
            ("a", true),
            ("b", true),
            ("later", false),
            ("c", true),
            ("d", true),
        ] {
            f.load(url, now);
        }
        let first: Vec<String> = std::iter::from_fn(|| f.next_import().map(|(u, _)| u)).collect();
        assert_eq!(first, ["a", "b"]);
        f.done("a", Ok("a".into()));
        // (A build's file before the one read ahead of time.)
        assert_eq!(f.next_import().map(|(u, _)| u).as_deref(), Some("c"));
        assert!(f.next_import().is_none());
        f.done("b", Ok("b".into()));
        f.done("c", Ok("c".into()));
        let rest: Vec<String> = std::iter::from_fn(|| f.next_import().map(|(u, _)| u)).collect();
        assert_eq!(rest, ["d", "later"]);
        // Only the given number at once, whatever failed: a failure passes its turn on too.
        let mut g = ModelFiles::<String>::new(96, 1);
        g.load("x", true);
        g.load("y", true);
        assert_eq!(run(&mut g, |u| u == "x"), ["x", "y"]);
        assert!(!g.has("x"));
        assert_eq!(g.get("y").map(String::as_str), Some("y"));
    }

    #[test]
    fn a_failed_file_is_tried_again_in_the_background_and_its_arrival_told() {
        let mut f = ModelFiles::<String>::default();
        f.listen(true);
        f.load("a", true);
        run(&mut f, |_| true);
        assert!(!f.has("a"));
        // Not before 5 s; then a background try, which fails again: the next waits 30 s.
        f.tick(4_999.0);
        assert!(f.next_import().is_none());
        f.tick(5_000.0);
        assert_eq!(f.next_import(), Some(("a".to_string(), false)));
        f.done("a", Err("no".into()));
        f.tick(34_999.0);
        assert!(f.next_import().is_none());
        f.tick(35_000.0);
        assert_eq!(run(&mut f, |_| false), ["a"]);
        assert_eq!(f.take_arrived(), ["a"]);
        assert!(f.take_arrived().is_empty());
        // Nobody listening: no background tries.
        let mut g = ModelFiles::<String>::default();
        g.load("b", true);
        run(&mut g, |_| true);
        g.tick(1e9);
        assert!(g.next_import().is_none());
        // After the third try nothing more, until the browser is back online.
        let mut h = ModelFiles::<String>::default();
        h.listen(true);
        h.load("c", true);
        run(&mut h, |_| true);
        for at in [5_000.0, 35_000.0, 155_000.0] {
            h.tick(at);
            assert_eq!(run(&mut h, |_| true), ["c"]);
        }
        h.tick(1e9);
        assert!(h.next_import().is_none());
        h.online();
        h.tick(1e9 + 5_000.0);
        assert_eq!(run(&mut h, |_| false), ["c"]);
    }
}
