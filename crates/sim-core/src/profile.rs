//! Per-phase timing for `World::tick_once`, behind the `profile` feature.
//!
//! `cargo run --release --features profile --example tickbench` prints where a tick's time
//! goes, phase by phase. Without the feature `phase` is a plain call the optimiser removes, so
//! normal builds pay nothing.
//!
//! The numbers are wall-clock on the calling thread. Each phase costs one `Instant::now` pair
//! (tens of nanoseconds), so a phase that runs every tick has a small, even overhead; the
//! shares between phases are what matters.
//!
//! On macOS each phase also counts the instructions it retired (`proc_pid_rusage`, less the call's
//! own, measured once): the work itself, which a busy machine doesn't change as it does the time.
//! `totals` gives them per phase so far, for a step's own split (the big-world benchmark's
//! `INS_PHASES`).
//!
//! A phase whose name has a `/` in it is a part of another (`cars::update/reblock`), or a call
//! made from many (`path/find_path_with`): it is listed after the phases, its share of the same
//! whole, and left out of that whole (it is already in its phase's time).

#[cfg(feature = "profile")]
mod enabled {
    use std::cell::RefCell;
    use std::time::{Duration, Instant};

    thread_local! {
        /// (phase, total time, calls, instructions) in the order each phase was first seen.
        static PHASES: RefCell<Vec<(&'static str, Duration, u64, u64)>> = const { RefCell::new(Vec::new()) };
        /// The instructions one `instructions` call itself retires (measured once).
        static OVERHEAD: u64 = {
            let mut d: Vec<u64> = (0..64).map(|_| { let a = super::instructions(); super::instructions() - a }).collect();
            d.sort_unstable();
            d[d.len() / 2]
        };
    }

    /// Times `f` as the phase `name`, adding its wall time to that phase's total.
    pub fn phase<R>(name: &'static str, f: impl FnOnce() -> R) -> R {
        let start = start();
        let out = f();
        end(name, start);
        out
    }

    /// The start of a phase not run as a closure (`end`).
    pub fn start() -> (Instant, u64) {
        (Instant::now(), super::instructions())
    }

    /// Adds the time and the instructions since `start` to the phase `name`.
    pub fn end(name: &'static str, start: (Instant, u64)) {
        let ins = (super::instructions() - start.1).saturating_sub(OVERHEAD.with(|o| *o));
        let dt = start.0.elapsed();
        PHASES.with(|p| {
            let mut p = p.borrow_mut();
            match p.iter_mut().find(|(n, ..)| *n == name) {
                Some((_, total, calls, count)) => {
                    *total += dt;
                    *calls += 1;
                    *count += ins;
                }
                None => p.push((name, dt, 1, ins)),
            }
        });
    }

    /// Each phase's instructions so far (a step's own: the difference of two).
    pub fn totals() -> Vec<(&'static str, u64)> {
        PHASES.with(|p| p.borrow().iter().map(|e| (e.0, e.3)).collect())
    }

    // (Investigation only: a per-tick record of the slow ticks.)
    thread_local! {
        static LAST: RefCell<Vec<(&'static str, Duration, u64, u64)>> = const { RefCell::new(Vec::new()) };
        static MAXES: RefCell<Vec<(&'static str, Duration, u64)>> = const { RefCell::new(Vec::new()) };
        static TICKS: RefCell<std::collections::VecDeque<TickRec>> = const { RefCell::new(std::collections::VecDeque::new()) };
    }

    /// The most tick records kept (`TICKS`), the oldest dropped past it: three game days of
    /// every tick with `TICK_ALL`.
    const TICKS_KEPT: usize = 3 * crate::clock::TICKS_PER_DAY as usize;

    /// The wall time (ms) over which a tick is kept (`tick_end`): `TICK_MS` (default 2), none
    /// with `TICK_ALL`. Read once.
    fn keep_over_ms() -> Option<f64> {
        static KEEP: std::sync::OnceLock<Option<f64>> = std::sync::OnceLock::new();
        *KEEP.get_or_init(|| {
            std::env::var("TICK_ALL").is_err().then(|| {
                std::env::var("TICK_MS")
                    .ok()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(2.0)
            })
        })
    }

    /// One tick's own phases (time, calls), the longest single call of the parts noted with
    /// `note_max` (and how many of them took over 0.2 ms), and counts.
    #[derive(Clone, Debug)]
    pub struct TickRec {
        pub tick: u64,
        pub wall: Duration,
        pub phases: Vec<(&'static str, Duration, u64)>,
        pub maxes: Vec<(&'static str, Duration, u64)>,
        pub counts: Vec<(&'static str, u64)>,
    }

    /// The longest single `name` this tick (and the count of those over 0.2 ms).
    pub fn note_max(name: &'static str, d: Duration) {
        MAXES.with(|m| {
            let mut m = m.borrow_mut();
            let over = u64::from(d > Duration::from_micros(200));
            match m.iter_mut().find(|(n, ..)| *n == name) {
                Some((_, most, n)) => {
                    *most = (*most).max(d);
                    *n += over;
                }
                None => m.push((name, d, over)),
            }
        });
    }

    /// The end of a tick: kept if `wall` is over `TICK_MS` (default 2 ms) or every tick with `TICK_ALL`.
    pub fn tick_end(tick: u64, wall: Duration, counts: Vec<(&'static str, u64)>) {
        let now: Vec<_> = PHASES.with(|p| p.borrow().clone());
        let last = LAST.with(|l| std::mem::replace(&mut *l.borrow_mut(), now.clone()));
        let maxes = MAXES.with(|m| std::mem::take(&mut *m.borrow_mut()));
        if keep_over_ms().is_some_and(|ms| wall.as_secs_f64() * 1000.0 < ms) {
            return;
        }
        let phases = now
            .iter()
            .map(|&(n, d, c, _)| {
                let (d0, c0) = last
                    .iter()
                    .find(|e| e.0 == n)
                    .map_or((Duration::ZERO, 0), |e| (e.1, e.2));
                (n, d - d0, c - c0)
            })
            .filter(|e| e.2 > 0)
            .collect();
        TICKS.with(|t| {
            let mut t = t.borrow_mut();
            if t.len() == TICKS_KEPT {
                t.pop_front();
            }
            t.push_back(TickRec {
                tick,
                wall,
                phases,
                maxes,
                counts,
            })
        });
    }

    pub fn take_ticks() -> Vec<TickRec> {
        TICKS.with(|t| std::mem::take(&mut *t.borrow_mut()).into())
    }

    /// Forgets every phase so far (start a fresh measurement).
    pub fn reset() {
        PHASES.with(|p| p.borrow_mut().clear());
        LAST.with(|p| p.borrow_mut().clear());
    }

    /// One line per phase, heaviest first, then the parts (names with a `/`), heaviest first:
    /// total ms, share of the phases' whole, ns a tick and calls a tick. Empty before anything is
    /// measured.
    pub fn report() -> String {
        PHASES.with(|p| {
            let p = p.borrow();
            let part = |name: &str| name.contains('/');
            let total: Duration = p.iter().filter(|e| !part(e.0)).map(|e| e.1).sum();
            let ticks = p
                .iter()
                .filter(|e| !part(e.0))
                .map(|e| e.2)
                .max()
                .unwrap_or(0);
            let ms_total = total.as_secs_f64() * 1000.0;
            let mut rows: Vec<_> = p
                .iter()
                .map(|&(name, d, calls, ins)| {
                    let ms = d.as_secs_f64() * 1000.0;
                    let share = if ms_total == 0.0 {
                        0.0
                    } else {
                        100.0 * ms / ms_total
                    };
                    let ns = d.as_nanos() as f64 / ticks.max(1) as f64;
                    (
                        name,
                        ms,
                        share,
                        ns,
                        calls as f64 / ticks.max(1) as f64,
                        ins as f64 / 1e6,
                    )
                })
                .collect();
            rows.sort_by(|a, b| part(a.0).cmp(&part(b.0)).then(b.1.total_cmp(&a.1)));
            let mut out = format!(
                "{:>9} {:>6} {:>9} {:>6} {:>10}  {}\n",
                "ms", "%", "ns/tick", "calls", "M instr", "phase"
            );
            let mut parts = false;
            for (name, ms, share, ns, calls, ins) in rows {
                if part(name) && !parts {
                    parts = true;
                    out += "  (parts of the phases above, and calls made from many of them)\n";
                }
                out += &format!("{ms:9.1} {share:6.1} {ns:9.1} {calls:6.2} {ins:10.1}  {name}\n");
            }
            out
        })
    }
}

#[cfg(not(feature = "profile"))]
mod disabled {
    /// No-op: the `profile` feature is off, so the optimiser removes the call.
    #[inline(always)]
    pub fn phase<R>(_name: &'static str, f: impl FnOnce() -> R) -> R {
        f()
    }

    /// Nothing: the `profile` feature is off.
    pub struct Start;

    /// No-op: the `profile` feature is off.
    #[inline(always)]
    pub fn start() -> Start {
        Start
    }

    /// No-op: the `profile` feature is off.
    #[inline(always)]
    pub fn end(_name: &'static str, _start: Start) {}

    /// No-op: the `profile` feature is off.
    #[inline(always)]
    pub fn reset() {}

    /// Empty: the `profile` feature is off.
    pub fn report() -> String {
        String::new()
    }

    /// Empty: the `profile` feature is off.
    pub fn totals() -> Vec<(&'static str, u64)> {
        Vec::new()
    }
}

/// Instructions this process has retired so far (macOS: `proc_pid_rusage`'s `ri_instructions`); 0
/// elsewhere.
#[cfg(target_os = "macos")]
pub fn instructions() -> u64 {
    unsafe extern "C" {
        fn proc_pid_rusage(pid: i32, flavor: i32, buffer: *mut u64) -> i32;
    }
    // (`struct rusage_info_v4`, flavor 4: 37 words, `ri_instructions` the 32nd.)
    let mut info = [0u64; 37];
    // SAFETY: the buffer is as large as `rusage_info_v4`, which flavor 4 writes.
    let ok = unsafe { proc_pid_rusage(std::process::id() as i32, 4, info.as_mut_ptr()) };
    if ok == 0 { info[31] } else { 0 }
}

/// Instructions retired: not counted here (macOS only).
#[cfg(not(target_os = "macos"))]
pub fn instructions() -> u64 {
    0
}

#[cfg(not(feature = "profile"))]
pub use disabled::{end, phase, report, reset, start, totals};
#[cfg(feature = "profile")]
pub use enabled::{
    TickRec, end, note_max, phase, report, reset, start, take_ticks, tick_end, totals,
};
