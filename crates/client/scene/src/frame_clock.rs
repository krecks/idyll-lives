//! The renderer's clock for what is drawn at a rate of its own: a port of web/src/render/shared/frameClock.ts.
//! The wall clock, or in fixed-step playback the time of the frame being drawn, so the same frames draw the same
//! whatever each cost. The wall clock (`performance.now()`, ms) is passed in: the module reads no time of its own.

use client_base::noise::{mulberry32, Mulberry32};

#[derive(Default)]
pub struct FrameClock {
    fixed: Option<f64>,
    /// The latest time the clock has been fixed at (fixed-step playback runs ahead of the wall clock).
    latest: f64,
    /// Fixed-step playback's dice (`restart_dice`), or none: the caller's own random.
    dice: Option<Mulberry32>,
}

impl FrameClock {
    /// Now (ms): the frame's time in fixed-step playback, else `wall`.
    pub fn frame_now(&self, wall: f64) -> f64 {
        self.fixed.unwrap_or(wall)
    }

    /// Fixed-step playback: the clock reads `time` until it is set again (None: the wall clock again).
    pub fn fix(&mut self, time: Option<f64>) {
        self.fixed = time;
        if let Some(t) = time {
            self.latest = f64::max(self.latest, t);
        }
    }

    /// Where a new stretch of fixed-step playback starts: a whole millisecond a second past the wall clock and past
    /// every frame drawn before.
    pub fn fixed_start(&self, wall: f64) -> f64 {
        f64::max(wall, self.latest).ceil() + 1000.0
    }

    /// Dice for what the eye alone sees: `random` (the platform's) or, in fixed-step playback, a stream that starts
    /// again with `restart_dice`.
    pub fn frame_random(&mut self, random: impl FnOnce() -> f64) -> f64 {
        match &mut self.dice {
            Some(d) => d.next(),
            None => random(),
        }
    }

    /// Fixed-step playback: its dice from the start (`on`), or the platform's again.
    pub fn restart_dice(&mut self, on: bool) {
        self.dice = on.then(|| mulberry32(1.0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_playback_is_repeatable() {
        let run = |c: &mut FrameClock| {
            c.restart_dice(true);
            c.fix(Some(c.fixed_start(5000.0)));
            let t = c.frame_now(9999.0);
            (t, c.frame_random(|| 0.123), c.frame_random(|| 0.123))
        };
        let mut c = FrameClock::default();
        let a = run(&mut c);
        // The second stretch starts past the first one's frames, and its dice are the same.
        let b = run(&mut c);
        assert_eq!(a.0, 6000.0);
        assert_eq!(b.0, 7000.0);
        assert_eq!((a.1, a.2), (b.1, b.2));
        // Goldens: the TS's mulberry32(1).
        assert_eq!((a.1, a.2), (0.6270739405881613, 0.002735721180215478));
        c.fix(None);
        c.restart_dice(false);
        assert_eq!(c.frame_now(42.0), 42.0);
        assert_eq!(c.frame_random(|| 0.123), 0.123);
    }
}
