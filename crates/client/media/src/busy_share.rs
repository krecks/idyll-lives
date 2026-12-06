//! Is speech making frames worse: a port of web/src/voice/busyShare.ts (W0-097).

/// Whether making speech makes something worse (`index.ts`: the frames, the simulation keeping up):
/// moments (frames, the simulation's seconds) counted while speech is being made and while it isn't,
/// and how many of each went badly (slow, behind).
#[derive(Debug, Clone)]
pub struct BusyShare {
    busy: f64,
    busy_bad: f64,
    idle: f64,
    idle_bad: f64,
    window: f64,
    share: f64,
}

impl BusyShare {
    /// Judged every `window` busy moments: worse when over `share` of them went badly.
    pub fn new(window: f64, share: f64) -> Self {
        Self {
            busy: 0.0,
            busy_bad: 0.0,
            idle: 0.0,
            idle_bad: 0.0,
            window,
            share,
        }
    }

    /// Counts a moment. True once `window` busy ones say speech makes it worse: over `share` of them
    /// bad, and over twice the idle ones' share (a game slow anyway isn't the voices' fault); the
    /// count then starts again.
    pub fn add(&mut self, busy: bool, bad: bool) -> bool {
        if busy {
            self.busy += 1.0;
            if bad {
                self.busy_bad += 1.0;
            }
        } else {
            self.idle += 1.0;
            if bad {
                self.idle_bad += 1.0;
            }
        }
        if self.busy < self.window {
            return false;
        }
        let busy_share = self.busy_bad / self.busy;
        let idle_share = if self.idle != 0.0 {
            self.idle_bad / self.idle
        } else {
            0.0
        };
        self.reset();
        busy_share > self.share && busy_share > idle_share * 2.0
    }

    pub fn reset(&mut self) {
        self.busy = 0.0;
        self.busy_bad = 0.0;
        self.idle = 0.0;
        self.idle_bad = 0.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn judged_every_window_of_busy_moments_and_only_when_speech_makes_it_worse() {
        let mut share = BusyShare::new(10.0, 0.3);
        for i in 0..9 {
            assert!(!share.add(true, i < 4));
        }
        assert!(share.add(true, false));
        for i in 0..10 {
            share.add(false, i < 5);
        }
        let mut verdict = false;
        for i in 0..10 {
            verdict = share.add(true, i < 4);
        }
        assert!(!verdict);
    }

    #[test]
    fn the_simulation_falling_behind_pauses_the_voices_though_the_frames_are_smooth() {
        let mut frames = BusyShare::new(120.0, 0.1);
        let mut sim = BusyShare::new(20.0, 0.3);
        let mut sim_paused = -1;
        let mut second = 1;
        while second <= 30 && sim_paused < 0 {
            for _ in 0..60 {
                assert!(!frames.add(true, false));
            }
            if sim.add(true, true) {
                sim_paused = second;
            }
            second += 1;
        }
        assert_eq!(sim_paused, 20);
    }
}
