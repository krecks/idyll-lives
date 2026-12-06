//! Work done in idle moments: a port of web/src/render/shared/idle.ts. A worker has no `requestIdleCallback`, so an
//! idle moment is the frame's slack: the owner, after a frame, calls `slack_moment` with the time its frame budget
//! has left. Sans-IO: the caller reads the clock and runs the timer.

/// Idle time (ms) left below which `BuildAhead` waits for the next idle moment.
pub const IDLE_SLICE_MS: f64 = 6.0;
/// The longest wait (ms) a caller gives an idle moment before taking it as it is.
pub const IDLE_TIMEOUT_MS: f64 = 2000.0;
/// Where there is no frame slack to read: the wait (ms) standing in for an idle moment, and the time (ms) it is taken to have.
pub const NO_IDLE_WAIT_MS: f64 = 50.0;
pub const NO_IDLE_SLICE_MS: f64 = 8.0;

/// An idle moment: ends at `end` (the `performance.now()` clock, ms).
#[derive(Clone, Copy)]
pub struct IdleMoment {
    pub end: f64,
}

impl IdleMoment {
    /// A moment of `slice_ms` starting at `now` (a frame's slack, or `NO_IDLE_SLICE_MS` after `NO_IDLE_WAIT_MS`).
    pub fn at(now: f64, slice_ms: f64) -> Self {
        Self {
            end: now + slice_ms,
        }
    }

    pub fn time_remaining(&self, now: f64) -> f64 {
        f64::max(0.0, self.end - now)
    }
}

/// Jobs run in idle moments, as many as fit in each: models built ahead without holding up a frame.
#[derive(Default)]
pub struct BuildAhead {
    jobs: std::collections::VecDeque<Box<dyn FnOnce()>>,
}

impl BuildAhead {
    pub fn new(jobs: Vec<Box<dyn FnOnce()>>) -> Self {
        Self { jobs: jobs.into() }
    }

    pub fn is_done(&self) -> bool {
        self.jobs.is_empty()
    }

    /// Runs jobs in `moment` (at least one, then while `IDLE_SLICE_MS` is left); `current` false drops what is left.
    /// `now` reads the clock. Whether jobs are left for the next moment.
    pub fn run_moment(&mut self, moment: IdleMoment, now: impl Fn() -> f64, current: bool) -> bool {
        if !current {
            self.jobs.clear();
            return false;
        }
        while let Some(job) = self.jobs.pop_front() {
            job();
            if self.jobs.is_empty() || moment.time_remaining(now()) < IDLE_SLICE_MS {
                break;
            }
        }
        !self.jobs.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::Cell, rc::Rc};

    #[test]
    fn runs_what_fits_then_waits_and_stops_when_not_current() {
        let ran = Rc::new(Cell::new(0));
        let clock = Rc::new(Cell::new(0.0));
        let jobs: Vec<Box<dyn FnOnce()>> = (0..5)
            .map(|_| {
                let (r, c) = (ran.clone(), clock.clone());
                Box::new(move || {
                    r.set(r.get() + 1);
                    c.set(c.get() + 3.0); // each job takes 3 ms
                }) as Box<dyn FnOnce()>
            })
            .collect();
        let mut b = BuildAhead::new(jobs);
        let c = clock.clone();
        // 10 ms moment: after job 1, 7 left (>= 6) runs job 2; 4 left stops.
        assert!(b.run_moment(IdleMoment::at(0.0, 10.0), || c.get(), true));
        assert_eq!(ran.get(), 2);
        // A moment with no slack still runs one job.
        assert!(b.run_moment(IdleMoment::at(6.0, 0.0), || c.get(), true));
        assert_eq!(ran.get(), 3);
        assert!(!b.run_moment(IdleMoment::at(9.0, 100.0), || c.get(), false));
        assert_eq!(ran.get(), 3);
        assert!(b.is_done());
        assert_eq!(IdleMoment::at(1.0, 8.0).time_remaining(20.0), 0.0);
    }
}
