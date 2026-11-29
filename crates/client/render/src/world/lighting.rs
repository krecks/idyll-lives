//! How often the hour's light is worked out again (`PlayCanvasRenderer.ts` `update`, interface.md 13): once the
//! clock moved half a game minute (at 10× and super speed the preset's `lightingStep`, Low's ten minutes) and 100 ms
//! passed. Measured there: at speed 5, twenty updates a second took the thread's p95 from 0.4 to 5 ms. Whether the
//! sun's map is drawn again is the map's own rule (`sun_shadow`: `sun_turned`).

/// Game minutes the clock moves before the light is worked out again.
pub const LIGHT_STEP: f64 = 0.5;
/// And no sooner than this (ms) after the last time.
pub const LIGHT_MIN_MS: f64 = 100.0;

/// The light as last worked out.
#[derive(Clone, Copy, Debug)]
pub struct LightSteps {
    /// The minute it is lit for (negative: not yet, or to be lit afresh).
    minute: f64,
    at: f64,
    /// Times the light was worked out (`FrameCounts.lightingUpdates`).
    pub updates: u32,
}

impl Default for LightSteps {
    fn default() -> LightSteps {
        LightSteps {
            minute: -1.0,
            at: 0.0,
            updates: 0,
        }
    }
}

impl LightSteps {
    /// The next frame lights afresh, whatever the clock (a world was built).
    pub fn again(&mut self) {
        self.minute = -1.0;
    }

    /// The minute to light the frame at `now` (ms) for: `minute` (the game's clock) once it is due, else the one lit
    /// last. `speed`: the snapshot's (3 and up: the fast speeds); `step`: the preset's `lightingStep`.
    pub fn minute(&mut self, minute: f64, now: f64, speed: f64, step: f64) -> f64 {
        let step = if speed >= 3.0 {
            LIGHT_STEP.max(step)
        } else {
            LIGHT_STEP
        };
        // (Not lit yet: at once. The TS compared with its -1 there too, having lit once when it was made.)
        let due = now - self.at >= LIGHT_MIN_MS && (minute - self.minute).abs() >= step;
        if self.minute < 0.0 || due {
            self.light(minute, now);
        }
        self.minute
    }

    /// Lit for `minute` at once (the bench's fixed hour, a load).
    pub fn light(&mut self, minute: f64, now: f64) {
        if minute != self.minute {
            self.updates += 1;
        }
        (self.minute, self.at) = (minute, now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_light_follows_the_clock_in_steps() {
        let mut l = LightSteps::default();
        // The first frame lights at once.
        assert_eq!(l.minute(600.2, 0.0, 1.0, 0.5), 600.2);
        // Under half a minute on: as it was.
        assert_eq!(l.minute(600.6, 500.0, 1.0, 0.5), 600.2);
        assert_eq!(l.minute(600.7, 600.0, 1.0, 0.5), 600.7);
        // Half a minute on within 100 ms (a fast clock): not yet.
        assert_eq!(l.minute(601.3, 650.0, 2.0, 0.5), 600.7);
        assert_eq!(l.minute(601.3, 700.0, 2.0, 0.5), 601.3);
        assert_eq!(l.updates, 3);
        // At the fast speeds the preset's step (Low: ten minutes); at the slow ones half a minute whatever it is.
        assert_eq!(l.minute(609.0, 2000.0, 3.0, 10.0), 601.3);
        assert_eq!(l.minute(611.3, 2100.0, 3.0, 10.0), 611.3);
        assert_eq!(l.minute(612.0, 2300.0, 1.0, 10.0), 612.0);
        // The clock set back (a load): lit too.
        assert_eq!(l.minute(300.0, 2500.0, 1.0, 0.5), 300.0);
    }

    #[test]
    fn a_built_world_and_a_fixed_hour_light_at_once() {
        let mut l = LightSteps::default();
        l.minute(600.0, 0.0, 1.0, 0.5);
        // Lit afresh after a build, within the 100 ms and under a step.
        l.again();
        assert_eq!(l.minute(600.1, 10.0, 1.0, 0.5), 600.1);
        // (Just after midnight at a fast speed on Low too: never the "not yet" minute.)
        l.again();
        assert_eq!(l.minute(3.0, 20.0, 3.0, 10.0), 3.0);
        // The bench's hour at once; the same hour again counts nothing.
        l.light(780.0, 30.0);
        l.light(780.0, 40.0);
        assert_eq!(l.minute(780.2, 400.0, 1.0, 0.5), 780.0);
        assert_eq!(l.updates, 4);
    }
}
