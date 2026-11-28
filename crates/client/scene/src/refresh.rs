//! When the world is built again with model files that came after failing: a port of
//! web/src/render/shared/modelRefresh.ts. Sans-IO: there is no timer here. `file_arrived` says how long to wait
//! (re-arming the owner's one timer), and `fire` (the timer going off) and `hold(false)` return the urls to flush.

/// The wait (ms) after the last file came, and the longest from the first.
pub const FILES_SETTLE_MS: f64 = 1500.0;
pub const FILES_WAIT_MS: f64 = 5000.0;

#[derive(Default)]
pub struct ModelRefresh {
    /// In arrival order, each url once (the TS Set's).
    arrived: Vec<String>,
    since: f64,
    held: bool,
}

impl ModelRefresh {
    /// A model file that had failed has come at `now` (ms). Some(delay): arm the timer to `fire` in `delay` ms,
    /// replacing any armed. None: held, nothing to arm.
    pub fn file_arrived(&mut self, url: &str, now: f64) -> Option<f64> {
        if self.arrived.is_empty() {
            self.since = now;
        }
        if !self.arrived.iter().any(|u| u == url) {
            self.arrived.push(url.to_string());
        }
        if self.held {
            return None;
        }
        Some(f64::max(
            0.0,
            f64::min(FILES_SETTLE_MS, self.since + FILES_WAIT_MS - now),
        ))
    }

    /// Holds the builds the files would set off, then lets them go at once: the urls to flush on release (the caller
    /// clears its timer either way).
    pub fn hold(&mut self, on: bool) -> Vec<String> {
        self.held = on;
        if on {
            return Vec::new();
        }
        self.fire()
    }

    /// The armed timer went off: the files gathered.
    pub fn fire(&mut self) -> Vec<String> {
        std::mem::take(&mut self.arrived)
    }

    /// The files gathered go for nothing (the renderer went).
    pub fn dispose(&mut self) {
        self.arrived.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settles_after_the_last_file_but_not_past_the_longest_wait() {
        let mut r = ModelRefresh::default();
        assert_eq!(r.file_arrived("a", 1000.0), Some(1500.0));
        assert_eq!(r.file_arrived("b", 3000.0), Some(1500.0));
        // 5000 ms from the first is 6000: 4500 is 1500 away; 5500 only 500.
        assert_eq!(r.file_arrived("c", 5500.0), Some(500.0));
        assert_eq!(r.file_arrived("d", 7000.0), Some(0.0));
        assert_eq!(r.fire(), ["a", "b", "c", "d"]);
        assert!(r.fire().is_empty());
    }

    #[test]
    fn held_files_are_gathered_and_let_go_at_once() {
        let mut r = ModelRefresh::default();
        assert!(r.hold(true).is_empty());
        assert_eq!(r.file_arrived("a", 0.0), None);
        assert_eq!(r.file_arrived("a", 10.0), None);
        assert_eq!(r.hold(false), ["a"]);
        r.file_arrived("b", 20.0);
        r.dispose();
        assert!(r.fire().is_empty());
    }
}
