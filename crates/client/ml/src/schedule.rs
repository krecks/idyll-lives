//! When the voices and the language model may work (`web/src/ml/schedule.svelte.ts`, minus the Svelte store and the
//! timers): so they do not fight the game or each other.
//!
//! - their models start loading only once the page has booted (`start_models`) and not while the game holds them
//!   off;
//! - the game holds them off while it works hard (`hold`: a game loading, a focus switch rebuilding the scene): no
//!   model starts and no new line is made until it lets go;
//! - one job at a time on the graphics card across both (`Want::Slot(Device::Gpu)`); jobs on the processor only wait
//!   for holds.
//!
//! A plain value with an explicit clock (ms): the service polls it, nothing here sleeps or calls back. A request
//! returns a `Ticket`; `granted(ticket)` says when its turn came, `free` gives a slot back, `cancel` withdraws a
//! request still waiting (the TS `AbortSignal`).

/// A hold the game forgot to let go of ends by itself after this long (a session that failed to start).
pub const HOLD_MAX_MS: f64 = 120_000.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Device {
    Gpu,
    Cpu,
}

impl Device {
    pub fn as_str(self) -> &'static str {
        match self {
            Device::Gpu => "gpu",
            Device::Cpu => "cpu",
        }
    }
}

/// What waits: a turn for a job on a device, or a model's start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Want {
    Slot(Device),
    ModelStart,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Ticket(u32);
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Hold(u32);

#[derive(Default)]
pub struct Schedule {
    next: u32,
    /// Holds not let go of: (id, reason, when the forgotten one ends).
    holds: Vec<(u32, String, f64)>,
    /// When the last hold ended: lines made across a hold are not the engine's fault.
    released_at: Option<f64>,
    /// The page has booted: models may start, holds permitting.
    started: bool,
    /// Requests waiting, in the order they asked.
    waiting: Vec<(Ticket, Want)>,
    /// Granted and not yet taken back: slots (with their device) and starts.
    granted: Vec<(Ticket, Want)>,
    gpu_busy: bool,
}

/// The processor's threads for a model there: two, so a line still comes faster than it plays, but only beside the
/// three the game keeps busy; on four cores one.
pub fn cpu_threads(cores: usize) -> usize {
    cores.saturating_sub(3).clamp(1, 2)
}

impl Schedule {
    pub fn new() -> Schedule {
        Schedule::default()
    }

    fn pump(&mut self) {
        if !self.holds.is_empty() {
            return;
        }
        let mut still = vec![];
        for (t, w) in std::mem::take(&mut self.waiting) {
            let go = match w {
                Want::ModelStart => self.started,
                Want::Slot(Device::Cpu) => true,
                Want::Slot(Device::Gpu) => !std::mem::replace(&mut self.gpu_busy, true),
            };
            if go {
                self.granted.push((t, w));
            } else {
                still.push((t, w));
            }
        }
        self.waiting = still;
    }

    /// Holds inference and model starts off until `release` (or `HOLD_MAX_MS` passed: `tick` says what forgot).
    pub fn hold(&mut self, now: f64, reason: &str) -> Hold {
        self.next += 1;
        self.holds
            .push((self.next, reason.to_string(), now + HOLD_MAX_MS));
        Hold(self.next)
    }

    /// Lets a hold go (again does nothing).
    pub fn release(&mut self, now: f64, h: Hold) {
        let before = self.holds.len();
        self.holds.retain(|x| x.0 != h.0);
        if self.holds.len() != before {
            self.released_at = Some(now);
            self.pump();
        }
    }

    /// Ends the holds forgotten for `HOLD_MAX_MS`; the reasons, for the console.
    pub fn tick(&mut self, now: f64) -> Vec<String> {
        let gone: Vec<(u32, String)> = self
            .holds
            .iter()
            .filter(|h| now >= h.2)
            .map(|h| (h.0, h.1.clone()))
            .collect();
        for (id, _) in &gone {
            self.release(now, Hold(*id));
        }
        gone.into_iter().map(|g| g.1).collect()
    }

    /// Whether something holds inference off now.
    pub fn held(&self) -> bool {
        !self.holds.is_empty()
    }

    /// Whether inference was held off at any time since `since`.
    pub fn held_since(&self, since: f64) -> bool {
        self.held() || self.released_at.is_some_and(|r| r >= since)
    }

    /// Asks for a turn (or a model start). Nothing to wait for: it is `granted` at once.
    pub fn request(&mut self, w: Want) -> Ticket {
        self.next += 1;
        let t = Ticket(self.next);
        self.waiting.push((t, w));
        self.pump();
        t
    }

    pub fn granted(&self, t: Ticket) -> bool {
        self.granted.iter().any(|g| g.0 == t)
    }

    /// Whether the request is still in the queue.
    pub fn waiting(&self, t: Ticket) -> bool {
        self.waiting.iter().any(|g| g.0 == t)
    }

    /// A job's turn done (or a granted start taken): a graphics-card turn lets the next one go.
    pub fn free(&mut self, t: Ticket) {
        let Some(i) = self.granted.iter().position(|g| g.0 == t) else {
            return;
        };
        if self.granted.remove(i).1 == Want::Slot(Device::Gpu) {
            self.gpu_busy = false;
            self.pump();
        }
    }

    /// Withdraws a request that still waits (its signal aborted); false when it was granted already.
    pub fn cancel(&mut self, t: Ticket) -> bool {
        let before = self.waiting.len();
        self.waiting.retain(|g| g.0 != t);
        self.waiting.len() != before
    }

    /// Models may start (as soon as nothing holds them off): the page has booted and had an idle moment; idempotent.
    pub fn start_models(&mut self) {
        if !self.started {
            self.started = true;
            self.pump();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // `web/tests/inferenceSchedule.test.ts`, case for case.

    #[test]
    fn one_job_at_a_time_on_the_graphics_card_in_order_the_processor_beside_it() {
        let mut s = Schedule::new();
        let a = s.request(Want::Slot(Device::Gpu));
        let b = s.request(Want::Slot(Device::Gpu));
        let c = s.request(Want::Slot(Device::Cpu));
        assert_eq!(
            (s.granted(a), s.granted(b), s.granted(c)),
            (true, false, true)
        );
        s.free(a);
        assert!(s.granted(b));
        s.free(b);
        s.free(c);
    }

    #[test]
    fn a_hold_keeps_every_job_waiting_until_it_is_let_go() {
        let mut s = Schedule::new();
        let h = s.hold(0.0, "test");
        assert!(s.held());
        let job = s.request(Want::Slot(Device::Cpu));
        assert!(!s.granted(job));
        let since = 5.0;
        s.release(10.0, h);
        // (Again does nothing.)
        s.release(20.0, h);
        assert!(s.granted(job));
        assert!(!s.held());
        assert!(s.held_since(since));
        s.free(job);
    }

    #[test]
    fn a_forgotten_hold_ends_by_itself() {
        let mut s = Schedule::new();
        s.hold(0.0, "forgotten");
        assert!(s.held());
        assert!(s.tick(HOLD_MAX_MS - 1.0).is_empty());
        assert!(s.held());
        assert_eq!(s.tick(HOLD_MAX_MS), vec!["forgotten".to_string()]);
        assert!(!s.held());
        assert!(s.tick(HOLD_MAX_MS * 2.0).is_empty());
    }

    #[test]
    fn a_job_aborted_while_it_waits_gives_up_its_place() {
        let mut s = Schedule::new();
        let first = s.request(Want::Slot(Device::Gpu));
        let aborted = s.request(Want::Slot(Device::Gpu));
        let after = s.request(Want::Slot(Device::Gpu));
        assert!(s.cancel(aborted));
        assert!(!s.cancel(first), "a granted turn is not withdrawn");
        s.free(first);
        assert!(s.granted(after));
        assert!(!s.granted(aborted));
        s.free(after);
    }

    #[test]
    fn models_start_once_allowed_and_not_while_held() {
        let mut s = Schedule::new();
        let may = s.request(Want::ModelStart);
        assert!(!s.granted(may));
        let h = s.hold(0.0, "loading");
        s.start_models();
        assert!(!s.granted(may));
        s.release(1.0, h);
        assert!(s.granted(may));
        // Once started, a later ask is granted at once.
        assert!(s.granted_now(Want::ModelStart));
    }

    #[test]
    fn the_processors_threads_leave_the_game_three_cores() {
        assert_eq!(cpu_threads(2), 1);
        assert_eq!(cpu_threads(4), 1);
        assert_eq!(cpu_threads(5), 2);
        assert_eq!(cpu_threads(16), 2);
    }

    impl Schedule {
        fn granted_now(&mut self, w: Want) -> bool {
            let t = self.request(w);
            self.granted(t)
        }
    }
}
