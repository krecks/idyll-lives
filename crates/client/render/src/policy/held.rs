//! Held frames (`render/pc/heldFrames.ts`, the preset's `holdStillFrames`): a view standing still is drawn a few
//! frames and then held, drawn again when it changes; after a change for `settle_ms` too (a shadow map, a
//! reflection or a lamp's shadow held to its rate draws a little later); with water flowing in view (`motion_ms`)
//! again at that rate, not `holding` in between (the clocks of what moves go on).
//!
//! What changes a view is found by comparing the numbers the renderer samples for it each frame (`draw`'s `sample`:
//! the camera's matrix and lens, the picture's size, the light, the fog, the draw lists' counts); what those cannot
//! show its owner says with `changed`. The frame's hold gate (`frame::Gate`) is told to draw when `draw` says so.

/// Frames still drawn after a change before the view is held.
pub const SETTLE: u32 = 3;

#[derive(Clone, Debug)]
pub struct HeldFrames {
    /// Holding is allowed now (the menus' town standing still, the game paused, nothing being built).
    pub active: bool,
    /// The last frame was held (not drawn).
    pub holding: bool,
    /// After a change, frames are drawn for at least this long (ms) as well as `SETTLE` frames.
    pub settle_ms: f64,
    /// Something in view moves on its own (the water): a held view is drawn every this many ms (0: held as ever).
    pub motion_ms: f64,
    /// The preset's `holdStillFrames`.
    enabled: bool,
    drawn_at: f64,
    left: u32,
    changed_at: f64,
    last: Vec<f64>,
}

impl HeldFrames {
    pub fn new(enabled: bool) -> HeldFrames {
        HeldFrames {
            active: false,
            holding: false,
            settle_ms: 0.0,
            motion_ms: 0.0,
            enabled,
            drawn_at: f64::NEG_INFINITY,
            left: SETTLE,
            changed_at: f64::NEG_INFINITY,
            last: Vec::new(),
        }
    }

    /// Something in the view changed that `sample` can't show: the next frames are drawn.
    pub fn changed(&mut self, now: f64) {
        self.left = SETTLE;
        if self.settle_ms > 0.0 {
            self.changed_at = now;
        }
    }

    /// Whether to draw the frame at `now` (once a frame, the camera posed): false while the view is held.
    /// `sample`: the view's numbers now; `wanted`: something waits for this frame. No allocation once sampled.
    pub fn draw(&mut self, now: f64, sample: &[f64], wanted: bool) -> bool {
        self.holding = false;
        if !self.enabled || !self.active {
            self.left = SETTLE;
            return self.drawn(now);
        }
        if self.last.as_slice() != sample {
            self.last.clear();
            self.last.extend_from_slice(sample);
            self.changed(now);
        }
        if self.left > 0 {
            self.left -= 1;
            return self.drawn(now);
        }
        if (self.settle_ms > 0.0 && now - self.changed_at < self.settle_ms) || wanted {
            return self.drawn(now);
        }
        // (A frame or two of slack: at 60 Hz, every other frame for 30 a second.)
        if self.motion_ms > 0.0 {
            return now - self.drawn_at >= self.motion_ms - 2.0 && self.drawn(now);
        }
        self.holding = true;
        false
    }

    fn drawn(&mut self, now: f64) -> bool {
        self.drawn_at = now;
        true
    }
}

#[cfg(test)]
mod tests {
    // `heldFrames.test.ts`: the renderer's clock fixed and moved by hand; the view's sample is the camera's place.
    use super::*;

    struct View {
        held: HeldFrames,
        clock: f64,
        camera: [f64; 3],
    }

    impl View {
        fn new(enabled: bool) -> View {
            View {
                held: HeldFrames::new(enabled),
                clock: 1000.0,
                camera: [0.0; 3],
            }
        }
        /// The next `n` frames: whether each is drawn.
        fn frames(&mut self, n: usize) -> Vec<bool> {
            (0..n)
                .map(|_| self.held.draw(self.clock, &self.camera, false))
                .collect()
        }
        fn wait(&mut self, ms: f64) {
            self.clock += ms;
        }
    }

    #[test]
    fn a_still_view_is_drawn_a_few_frames_then_held_until_it_changes() {
        let mut v = View::new(true);
        v.held.active = true;
        assert_eq!(v.frames(6), [true, true, true, false, false, false]);
        assert!(v.held.holding);
        // The camera moves: drawn again, then held.
        v.camera = [1.0, 2.0, 3.0];
        assert_eq!(v.frames(5), [true, true, true, false, false]);
        // Told of a change it can't see (a highlight, the thing in hand): the same.
        v.held.changed(v.clock);
        assert_eq!(v.frames(4), [true, true, true, false]);
        // A frame something waits for is drawn.
        assert!(v.held.draw(v.clock, &v.camera, true));
    }

    #[test]
    fn not_active_or_the_preset_without_it_every_frame_is_drawn() {
        let mut off = View::new(true);
        assert!(off.frames(5).into_iter().all(|d| d));
        let mut preset = View::new(false);
        preset.held.active = true;
        assert!(preset.frames(5).into_iter().all(|d| d));
        assert!(!preset.held.holding);
    }

    #[test]
    fn the_paused_games_change_is_drawn_for_settle_ms() {
        let mut v = View::new(true);
        v.held.active = true;
        v.held.settle_ms = 60.0;
        v.frames(4);
        v.held.changed(v.clock);
        assert!(v.frames(6).into_iter().all(|d| d));
        v.wait(80.0);
        assert_eq!(v.frames(2), [false, false]);
    }

    #[test]
    fn water_flowing_in_view_a_held_view_is_drawn_again_every_motion_ms() {
        let mut v = View::new(true);
        v.held.active = true;
        v.frames(4);
        assert!(v.held.holding);
        v.held.motion_ms = 40.0;
        // (The last drawn some frames ago: drawn now, then not until 40 ms on, not holding meanwhile.)
        v.wait(45.0);
        assert_eq!(v.frames(3), [true, false, false]);
        assert!(!v.held.holding);
        v.wait(45.0);
        assert_eq!(v.frames(2), [true, false]);
        // No water in view: held again.
        v.held.motion_ms = 0.0;
        assert_eq!(v.frames(2), [false, false]);
        assert!(v.held.holding);
    }
}
