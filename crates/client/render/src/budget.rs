//! The frame budgeter (RUST-PLAN.md 2.1 pass 0b, R-01): every rate-driven redraw (mirrors, the still sun map,
//! movers, lamp layers, the thumbnail, portraits and pictures, pose LOD bands) is a job with a rate and a phase, so
//! jobs of the same rate do not land in the same frame; at most one heavy job runs in a frame (the most overdue);
//! an urgent change takes the next frame without a heavy job. A job runs only when wanted (something it draws
//! changed): a still scene runs none.
//!
//! A job is its owner's for as long as the owner keeps its handle: a game's jobs go with the game (the next game's
//! take their places, so a page never fills the 64), and a job's phase is its name's, so each game's jobs have the
//! slots the first game's had.

use std::rc::{Rc, Weak};

/// A job's handle; the job is gone once every copy of it is dropped.
#[derive(Clone, Debug)]
pub struct JobId {
    at: u8,
    /// (The job is its owner's while this lives: `Job::owner`.)
    _owner: Rc<()>,
}

/// The jobs that run this frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Due(u64);

impl Due {
    pub fn has(self, job: &JobId) -> bool {
        self.0 & (1 << job.at) != 0
    }

    pub fn is_empty(self) -> bool {
        self.0 == 0
    }
}

struct Job {
    name: &'static str,
    /// Milliseconds between runs (0: every frame it is wanted).
    interval: f64,
    /// Where in the interval its slots fall (spread from the others').
    phase: f64,
    /// Its next slot (ms).
    next: f64,
    heavy: bool,
    wanted: bool,
    urgent: bool,
    /// Its owner's handle (gone: the place is free).
    owner: Weak<()>,
}

impl Job {
    fn live(&self) -> bool {
        self.owner.strong_count() > 0
    }
}

/// The jobs, at most 64.
#[derive(Default)]
pub struct Budget {
    jobs: Vec<Job>,
    /// Every name a job was added under, in the order they first came: a name's place is its phase.
    names: Vec<&'static str>,
}

/// A slot and a clock this near (ms) are the same instant. A fixed-step run's frames fall on whole milliseconds, a
/// 30 Hz job's every third slot on a tenth of a second: to the float's last bit either came first, by where the
/// run's clock started, and the job ran a frame sooner or later.
const SAME_MS: f64 = 1e-4;

/// The golden ratio's fraction: phases `k · φ` (mod 1) spread out for any number of jobs.
const SPREAD: f64 = 0.618_033_988_749_895;

impl Budget {
    /// A job running at most `hz` times a second (0: every frame it is wanted); `heavy`: at most one such a frame.
    pub fn add(&mut self, name: &'static str, hz: f64, heavy: bool) -> JobId {
        // (By the name, not by the place: the place depends on what was added and dropped before, and a phase that
        // moved with it gave each game loaded in a page other slots, so the same frames drew the sun's map in turn.)
        let k = self
            .names
            .iter()
            .position(|n| *n == name)
            .unwrap_or_else(|| {
                self.names.push(name);
                self.names.len() - 1
            });
        let owner = Rc::new(());
        let job = Job {
            name,
            interval: 0.0,
            phase: (k as f64 * SPREAD).fract(),
            next: f64::NEG_INFINITY,
            heavy,
            wanted: false,
            urgent: false,
            owner: Rc::downgrade(&owner),
        };
        let at = match self.jobs.iter().position(|j| !j.live()) {
            Some(at) => {
                self.jobs[at] = job;
                at
            }
            None => {
                assert!(self.jobs.len() < 64, "the budgeter holds 64 jobs");
                self.jobs.push(job);
                self.jobs.len() - 1
            }
        };
        let id = JobId {
            at: at as u8,
            _owner: owner,
        };
        self.set_rate(&id, hz);
        id
    }

    /// A job's rate now (`?shadowrate=`, a preset change).
    pub fn set_rate(&mut self, job: &JobId, hz: f64) {
        let job = &mut self.jobs[usize::from(job.at)];
        let share = if job.interval > 0.0 {
            job.phase / job.interval
        } else {
            job.phase
        };
        job.interval = if hz > 0.0 { 1000.0 / hz } else { 0.0 };
        job.phase = share * job.interval;
    }

    /// Something the job draws changed: it runs at its next slot.
    pub fn want(&mut self, job: &JobId) {
        self.jobs[usize::from(job.at)].wanted = true;
    }

    /// It must run at once: the next frame without a heavy job, whatever its rate.
    pub fn urgent(&mut self, job: &JobId) {
        let job = &mut self.jobs[usize::from(job.at)];
        job.wanted = true;
        job.urgent = true;
    }

    pub fn name(&self, job: &JobId) -> &'static str {
        self.jobs[usize::from(job.at)].name
    }

    /// A job is wanted (frames must keep coming until it has run).
    pub fn pending(&self) -> bool {
        self.jobs.iter().any(|j| j.wanted && j.live())
    }

    /// A wanted job would run at `now`.
    pub fn any_due(&self, now: f64) -> bool {
        self.jobs
            .iter()
            .any(|j| j.live() && j.wanted && (j.urgent || j.next <= now + SAME_MS))
    }

    /// The jobs that run in the frame at `now` (ms), taken off the wanted list.
    pub fn plan(&mut self, now: f64) -> Due {
        let mut due = 0u64;
        // The heavy one: urgent first, then the most overdue.
        let heavy = self
            .jobs
            .iter()
            .enumerate()
            .filter(|(_, j)| {
                j.live() && j.heavy && j.wanted && (j.urgent || j.next <= now + SAME_MS)
            })
            .min_by(|(_, a), (_, b)| b.urgent.cmp(&a.urgent).then(a.next.total_cmp(&b.next)))
            .map(|(i, _)| i);
        for (i, job) in self.jobs.iter_mut().enumerate() {
            let runs = if job.heavy {
                heavy == Some(i)
            } else {
                job.live() && job.wanted && (job.urgent || job.next <= now + SAME_MS)
            };
            if !runs {
                continue;
            }
            due |= 1 << i;
            job.wanted = false;
            job.urgent = false;
            // The first slot after now, on its phase.
            job.next = if job.interval > 0.0 {
                job.phase
                    + ((now + SAME_MS - job.phase) / job.interval)
                        .floor()
                        .mul_add(job.interval, job.interval)
            } else {
                now
            };
        }
        Due(due)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs `frames` frames of `step` ms with every job wanted each frame; the frames (indices) each job ran in.
    fn run(budget: &mut Budget, jobs: &[JobId], frames: usize, step: f64) -> Vec<Vec<usize>> {
        let mut ran = vec![vec![]; jobs.len()];
        for f in 0..frames {
            for j in jobs {
                budget.want(j);
            }
            let due = budget.plan(f as f64 * step);
            for (k, j) in jobs.iter().enumerate() {
                if due.has(j) {
                    ran[k].push(f);
                }
            }
        }
        ran
    }

    #[test]
    fn nothing_runs_unwanted() {
        let mut b = Budget::default();
        let sun = b.add("sun still", 30.0, true);
        assert!(!b.pending());
        assert!(b.plan(0.0).is_empty());
        b.want(&sun);
        assert!(b.pending());
        assert!(b.plan(1.0).has(&sun));
        assert!(!b.pending());
    }

    #[test]
    fn a_game_after_another_has_the_same_jobs() {
        let mut b = Budget::default();
        let game = |b: &mut Budget, extra: bool| {
            // (What a game adds before its sun map differs from game to game: pictures, a thumbnail.)
            let more = extra.then(|| b.add("thumbnail", 0.0, true));
            let jobs = [
                b.add("sun still", 30.0, true),
                b.add("sun movers", 30.0, false),
            ];
            let ran = run(b, &jobs, 120, 1000.0 / 60.0);
            drop(more);
            ran
        };
        let first = game(&mut b, false);
        // More games than the budgeter has places: each takes the last one's, in the same slots.
        for k in 0..40 {
            assert_eq!(game(&mut b, k % 2 == 0), first, "game {k}");
        }
        // A job whose owner is gone keeps no frame coming.
        let gone = b.add("sun movers", 30.0, false);
        b.want(&gone);
        drop(gone);
        assert!(!b.pending() && !b.any_due(1e9) && b.plan(1e9).is_empty());
    }

    #[test]
    fn a_frame_on_a_slot_is_on_it_wherever_the_clock_started() {
        // Frames a 60th of a second apart on whole milliseconds, as a fixed-step run draws them, from clocks that
        // started at different whole seconds: a 30 Hz job wanted every frame runs in the same frames.
        let frames = |from: f64| {
            let mut b = Budget::default();
            let job = b.add("sun still", 30.0, true);
            (1..=600)
                .filter(|k| {
                    b.want(&job);
                    b.plan(from + (f64::from(*k) * 1000.0 / 60.0).floor())
                        .has(&job)
                })
                .collect::<Vec<_>>()
        };
        let first = frames(3000.0);
        for second in [7.0, 61.0, 1234.0, 86_400.0, 2_000_003.0] {
            assert_eq!(frames(second * 1000.0), first, "from second {second}");
        }
        assert!((290..=310).contains(&first.len()), "{}", first.len());
    }

    #[test]
    fn a_job_keeps_its_rate() {
        let mut b = Budget::default();
        let movers = b.add("sun movers", 15.0, false);
        // 120 Hz frames for a second: 15 runs.
        let ran = run(&mut b, &[movers], 120, 1000.0 / 120.0);
        assert!((15..=16).contains(&ran[0].len()), "{:?}", ran[0]);
    }

    #[test]
    fn at_most_one_heavy_job_a_frame_and_none_starves() {
        let mut b = Budget::default();
        let jobs = [
            b.add("mirror", 10.0, true),
            b.add("sun still", 10.0, true),
            b.add("lamp layers", 15.0, true),
            b.add("pose bands", 30.0, false),
        ];
        let ran = run(&mut b, &jobs, 120, 1000.0 / 120.0);
        for f in 0..120 {
            let heavy = ran[..3].iter().filter(|r| r.contains(&f)).count();
            assert!(heavy <= 1, "frame {f}: {heavy} heavy jobs");
        }
        // Each still gets its rate (a frame's delay at most).
        assert!(
            ran[0].len() >= 9 && ran[1].len() >= 9 && ran[2].len() >= 14,
            "{ran:?}"
        );
        // The light job is never held back by the heavy ones.
        assert!(ran[3].len() >= 30, "{:?}", ran[3]);
    }

    #[test]
    fn same_rate_jobs_take_different_frames() {
        let mut b = Budget::default();
        let a = b.add("mirror 1", 10.0, false);
        let c = b.add("mirror 2", 10.0, false);
        let ran = run(&mut b, &[a, c], 120, 1000.0 / 120.0);
        // After the first frame (both were never run) their slots are a phase apart.
        let together = ran[0][1..].iter().filter(|f| ran[1].contains(f)).count();
        assert_eq!(together, 0, "{ran:?}");
    }

    #[test]
    fn urgent_takes_the_next_free_frame() {
        let mut b = Budget::default();
        let sun = b.add("sun still", 1.0, true);
        let mirror = b.add("mirror", 1.0, true);
        b.want(&sun);
        assert!(b.plan(0.0).has(&sun));
        // Off its slot, an urgent change still runs at once.
        b.urgent(&sun);
        assert!(b.plan(10.0).has(&sun));
        // Two urgent heavy jobs: one a frame.
        b.urgent(&sun);
        b.urgent(&mirror);
        let first = b.plan(20.0);
        let second = b.plan(30.0);
        assert!(first.has(&sun) != first.has(&mirror));
        assert!(second.has(&sun) != second.has(&mirror));
        assert!(!b.pending());
    }

    #[test]
    fn rate_zero_runs_every_wanted_frame() {
        let mut b = Budget::default();
        let mirror = b.add("mirror", 0.0, false);
        let ran = run(&mut b, &[mirror], 10, 8.0);
        assert_eq!(ran[0].len(), 10);
    }
}
