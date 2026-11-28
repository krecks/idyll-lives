//! Frame cap in whole refreshes: a port of web/src/render/shared/pacing.ts (W0-068).

use client_base::js::round;

/// A cap may round up this much (60 is 72 on 144 Hz, rather than 48).
const ROUND_UP: f64 = 1.25;
/// Leeway for a measured rate a little off the screen's nominal one (75.4 Hz still shows a 60 cap as 75).
const TOLERANCE: f64 = 1.02;
/// Refresh intervals kept to measure the display's rate.
const SAMPLES: usize = 64;
/// How many intervals make a first estimate.
const FIRST_ESTIMATE: usize = 16;
/// How often the estimate is worked out again (refreshes).
const ESTIMATE_EVERY: usize = 32;
/// Gaps between refreshes outside this range (ms) aren't refreshes: a hidden tab, a stopped loop, a timer.
const SHORTEST: f64 = 1000.0 / 500.0;
const LONGEST: f64 = 1000.0 / 20.0;

/// Every how many refreshes to draw, for a cap (frames per second; 0: none) on a display refreshing `hz` times a second.
pub fn pacing_divisor(cap: f64, hz: f64) -> f64 {
    if !(cap > 0.0) || !(hz > 0.0) {
        return 1.0;
    }
    f64::max(1.0, (hz / (cap * ROUND_UP * TOLERANCE)).ceil())
}

/// The display's refresh interval from gaps between refreshes (ms, sorted): the usual short gap.
/// Longer gaps are refreshes a busy frame missed, so it's the average of the gaps around the
/// shortest usual one (the 10th percentile; one-off short gaps, as after a late frame, don't count).
pub fn refresh_interval(sorted: &[f64]) -> f64 {
    let floor = sorted
        .get((sorted.len() as f64 * 0.1).floor() as usize)
        .copied()
        .unwrap_or(f64::NAN);
    let mut sum = 0.0;
    let mut count = 0.0;
    for &gap in sorted {
        if gap < floor * 0.75 || gap > floor * 1.5 {
            continue;
        }
        sum += gap;
        count += 1.0;
    }
    sum / count
}

/// The frame rate cap, paced in whole display refreshes. The renderer's `requestAnimationFrame`
/// is the caller's: it calls `on_refresh(time)` at each refresh while a frame is asked for
/// (`request_animation_frame`), and draws when that says true.
pub struct FramePacer {
    /// The display's refresh interval as measured (ms; 60 Hz until measured).
    pub interval: f64,
    /// The refreshes per drawn frame.
    pub divisor: f64,
    /// The refresh timestamp of the frame being drawn (ms, the `performance.now()` clock).
    pub frame_time: f64,
    /// The pending request (any non-zero id), for a caller that keeps one.
    pub request_id: Option<u32>,
    cap: f64,
    /// A frame is asked for.
    callback: bool,
    /// A refresh is asked for.
    raf: bool,
    last_tick: f64,
    last_drawn: f64,
    gaps: [f64; SAMPLES],
    gap_count: usize,
    /// Frames on demand (`manual`): drawn by `release`, never at a refresh.
    on_demand: bool,
}

impl Default for FramePacer {
    fn default() -> Self {
        Self::new()
    }
}

impl FramePacer {
    pub fn new() -> Self {
        FramePacer {
            interval: 1000.0 / 60.0,
            divisor: 1.0,
            frame_time: 0.0,
            request_id: None,
            cap: 0.0,
            callback: false,
            raf: false,
            last_tick: 0.0,
            last_drawn: f64::NEG_INFINITY,
            gaps: [0.0; SAMPLES],
            gap_count: 0,
            on_demand: false,
        }
    }

    /// Frames per second at most (0: every refresh).
    pub fn set_cap(&mut self, fps: f64) {
        self.cap = fps;
        self.divisor = pacing_divisor(fps, 1000.0 / self.interval);
    }

    /// The display's refresh rate as measured (Hz).
    pub fn refresh_hz(&self) -> f64 {
        1000.0 / self.interval
    }

    /// Asks for a frame at a coming refresh (`requestAnimationFrame`); returns the request id.
    pub fn request_animation_frame(&mut self) -> u32 {
        self.callback = true;
        if self.on_demand {
            return 1;
        }
        self.raf = true;
        1
    }

    /// Frames on demand (true): the refresh asked for is let go, and the frame waits for `release`; false: at the refreshes again.
    pub fn manual(&mut self, on: bool) {
        if on == self.on_demand {
            return;
        }
        self.on_demand = on;
        if on {
            self.raf = false;
            self.last_tick = 0.0;
        } else if self.callback && !self.raf {
            self.raf = true;
        }
    }

    /// Frames on demand: draws the frame asked for now, at `time` (ms). False when none was asked for (the loop stopped).
    pub fn release(&mut self, time: f64) -> bool {
        if !self.on_demand || !self.callback {
            return false;
        }
        self.callback = false;
        self.last_drawn = time;
        self.frame_time = time;
        true
    }

    /// `cancelAnimationFrame`: no frame is asked for any more.
    pub fn cancel_animation_frame(&mut self) {
        self.callback = false;
        self.raf = false;
        self.last_tick = 0.0;
    }

    /// A display refresh at `time` (ms): true when this refresh draws the frame asked for
    /// (`frame_time` is then `time`); false when it waits for a later one, or none is asked for.
    /// Does nothing when no refresh is asked for.
    pub fn on_refresh(&mut self, time: f64) -> bool {
        if !self.raf {
            return false;
        }
        self.raf = false;
        if self.last_tick != 0.0 {
            self.measure(time - self.last_tick);
        }
        self.last_tick = time;
        if !self.callback {
            return false;
        }
        // Not this refresh: wait for the next (rounded: a refresh is never exactly on time).
        if self.divisor > 1.0 && round((time - self.last_drawn) / self.interval) < self.divisor {
            self.raf = true;
            return false;
        }
        self.callback = false;
        self.last_drawn = time;
        self.frame_time = time;
        true
    }

    fn measure(&mut self, gap: f64) {
        if gap < SHORTEST || gap > LONGEST {
            return;
        }
        self.gaps[self.gap_count % SAMPLES] = gap;
        self.gap_count += 1;
        let count = self.gap_count;
        if count != FIRST_ESTIMATE && !count.is_multiple_of(ESTIMATE_EVERY) {
            return;
        }
        let n = count.min(SAMPLES);
        let mut sorted = self.gaps[..n].to_vec();
        sorted.sort_by(f64::total_cmp);
        let interval = refresh_interval(&sorted);
        // (Small drift isn't a new display: keep the divisor steady.)
        if (interval - self.interval).abs() <= self.interval * 0.005 {
            return;
        }
        self.interval = interval;
        self.divisor = pacing_divisor(self.cap, 1000.0 / interval);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn divisors() {
        assert_eq!(pacing_divisor(60.0, 144.0), 2.0);
        assert_eq!(pacing_divisor(60.0, 120.0), 2.0);
        assert_eq!(pacing_divisor(60.0, 75.0), 1.0);
        assert_eq!(pacing_divisor(30.0, 144.0), 4.0);
        assert_eq!(pacing_divisor(0.0, 144.0), 1.0);
        assert_eq!(pacing_divisor(60.0, 0.0), 1.0);
    }

    #[test]
    fn interval_of_sorted_gaps() {
        let mut g = vec![8.3; 20];
        g.push(16.6);
        g.push(30.0);
        assert!((refresh_interval(&g) - 8.3).abs() < 0.005);
    }

    #[test]
    fn pacer_draws_every_divisor_refresh() {
        let mut p = FramePacer::new();
        p.set_cap(30.0); // 60 Hz: divisor 2
        assert_eq!(p.divisor, 2.0);
        let mut drawn = vec![];
        for i in 1..=6 {
            let t = i as f64 * 1000.0 / 60.0;
            p.request_animation_frame();
            if p.on_refresh(t) {
                drawn.push(i);
            }
        }
        assert_eq!(drawn, vec![1, 3, 5]);
    }

    #[test]
    fn on_demand_release() {
        let mut p = FramePacer::new();
        p.manual(true);
        assert!(!p.release(5.0));
        p.request_animation_frame();
        assert!(p.release(5.0));
        assert_eq!(p.frame_time, 5.0);
    }
}
