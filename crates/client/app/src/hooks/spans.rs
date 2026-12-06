//! Perf spans and allocation counters (`web/src/debug/perf.ts`, `memtrace.ts`). A span is a name, a start (ms on the
//! worker's clock) and a length; `__perfReport().entries` lists them with the job workers' (`client_web::jobs`), and
//! `slowest` those over 20 ms. The counting allocator replaces `memtrace`: typed-array wrapping has no meaning in
//! wasm, every allocation passes the allocator, so it counts them all (`__memCensus().alloc`).

use serde_json::{Value, json};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::RefCell;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// Spans kept, the newest (the TS kept 500).
const MAX: usize = 500;
/// Spans at or over this are `slowest` (the TS's 20 ms).
const SLOW_MS: f64 = 20.0;

#[derive(Clone, Debug, PartialEq)]
pub struct Span {
    pub name: String,
    pub start: f64,
    pub ms: f64,
    pub detail: Option<String>,
}

thread_local! {
    static SPANS: RefCell<Vec<Span>> = const { RefCell::new(Vec::new()) };
}

/// A span that took `ms` from `start` (`worker::now`'s clock); a dev build's play log has it as a `perf` line.
pub fn record(name: &str, start: f64, ms: f64, detail: Option<String>) {
    #[cfg(feature = "dev")]
    if crate::debug::devlog::on() {
        let start = (start - client_web::worker::time_origin()).round();
        crate::debug::devlog::line(
            "perf",
            json!({ "name": name, "start": start, "ms": (ms * 10.0).round() / 10.0, "detail": detail }),
        );
    }
    SPANS.with(|s| {
        let mut s = s.borrow_mut();
        // (The newest kept, the oldest let go: the TS's `entries.shift()`.)
        if s.len() >= MAX {
            s.remove(0);
        }
        s.push(Span {
            name: name.into(),
            start,
            ms,
            detail,
        });
    });
}

/// `__perfReport().entries` and `.slowest`: the spans so far and those over 20 ms, longest first.
pub fn report(origin: f64, others: impl Iterator<Item = Span>) -> (Value, Value) {
    let mut all: Vec<Span> = SPANS.with(|s| s.borrow().clone());
    all.extend(others);
    all.sort_by(|a, b| a.start.total_cmp(&b.start));
    let row = |s: &Span| json!({ "name": s.name, "start": s.start - origin, "ms": s.ms, "detail": s.detail });
    let mut slow: Vec<&Span> = all.iter().filter(|s| s.ms >= SLOW_MS).collect();
    slow.sort_by(|a, b| b.ms.total_cmp(&a.ms));
    (
        all.iter().map(row).collect(),
        slow.into_iter().map(row).collect(),
    )
}

/// The system allocator, counted (the client's in bench builds only, `lib.rs`). Two relaxed adds a call: the cost is inside the noise of an allocation.
pub struct Counting;

static ALLOCS: AtomicU64 = AtomicU64::new(0);
static FREES: AtomicU64 = AtomicU64::new(0);
static BYTES: AtomicU64 = AtomicU64::new(0);
static FREED: AtomicU64 = AtomicU64::new(0);
static PEAK: AtomicU64 = AtomicU64::new(0);

// SAFETY: every call is the system allocator's own; the counters are only read.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        ALLOCS.fetch_add(1, Relaxed);
        let total = BYTES.fetch_add(l.size() as u64, Relaxed) + l.size() as u64;
        PEAK.fetch_max(total.saturating_sub(FREED.load(Relaxed)), Relaxed);
        unsafe { System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        FREES.fetch_add(1, Relaxed);
        FREED.fetch_add(l.size() as u64, Relaxed);
        unsafe { System.dealloc(p, l) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, new: usize) -> *mut u8 {
        // (A move is a free and an allocation; the growth is bytes.)
        ALLOCS.fetch_add(1, Relaxed);
        FREES.fetch_add(1, Relaxed);
        BYTES.fetch_add(new as u64, Relaxed);
        FREED.fetch_add(l.size() as u64, Relaxed);
        unsafe { System.realloc(p, l, new) }
    }
}

/// Allocations made so far (what a frame's difference counts).
pub fn allocs() -> u64 {
    ALLOCS.load(Relaxed)
}

/// `__memCensus().alloc`: the counts since the client started.
pub fn alloc_json() -> Value {
    let (bytes, freed) = (BYTES.load(Relaxed), FREED.load(Relaxed));
    json!({ "allocs": ALLOCS.load(Relaxed), "frees": FREES.load(Relaxed), "bytes": bytes, "freedBytes": freed,
        "liveBytes": bytes.saturating_sub(freed), "peakBytes": PEAK.load(Relaxed) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slowest_are_the_spans_over_20_ms_longest_first() {
        record("a", 10.0, 5.0, None);
        record("b", 20.0, 30.0, Some("x".into()));
        record("c", 30.0, 45.0, None);
        let (entries, slow) = report(10.0, std::iter::empty());
        assert_eq!(entries[0]["name"], "a");
        assert_eq!(entries[0]["start"], 0.0);
        assert_eq!(slow.as_array().unwrap().len(), 2);
        assert_eq!(slow[0]["name"], "c");
        assert_eq!(slow[1]["detail"], "x");
    }
}
