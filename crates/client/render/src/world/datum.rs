//! The datum (`render/pc/space.ts` `setDatum`, `PlayCanvasRenderer.ts` `applyDatum`; interface.md 9): on a land
//! the town follows, the viewed lot's pad height. Heights the renderer hands out (`heightAt`, `simHead`, the
//! camera's target) and picking's planes are relative to it, so the viewed lot's floor is at 0 for them.
//!
//! There is no mirrored root and no lowered world here: everything is drawn at its game height. The camera works
//! in heights less the datum and adds it back for what it draws (`client_scene::camera`: `PlayCamera::apply_datum`,
//! `GameCamera::drawn`); the viewed lot's own layers, built on a floor at 0, are raised by it (`lift`). The menus'
//! town draws at 0 (`drawn`).

/// The datum taken on, and whether the menus' town is shown (it draws at 0 and keeps the game's for the way back).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Datum {
    value: f64,
    pub town: bool,
}

/// The datum of a build: the viewed plot's pad on a land the town follows (`surface.padY(view)`), else 0.
pub fn of(pad: Option<f64>) -> f64 {
    pad.filter(|y| y.is_finite()).unwrap_or(0.0)
}

impl Datum {
    /// The game's datum (m, game space).
    pub fn value(&self) -> f64 {
        self.value
    }

    /// The datum what is drawn now stands on: 0 in the menus' town.
    pub fn drawn(&self) -> f64 {
        if self.town { 0.0 } else { self.value }
    }

    /// Takes on `d`. Some(shift) when it changed: the camera's target moves by it in the same frame so nothing jumps
    /// (`PlayCamera::apply_datum` does), and the sun's map is drawn again.
    pub fn apply(&mut self, d: f64) -> Option<f64> {
        if d == self.value {
            return None;
        }
        let shift = self.value - d;
        self.value = d;
        Some(shift)
    }

    /// A game height as handed out (less the datum), and back.
    pub fn handed(&self, game: f64) -> f64 {
        game - self.drawn()
    }

    pub fn game(&self, handed: f64) -> f64 {
        handed + self.drawn()
    }

    /// A placement of the viewed lot's layers (column-major, built on a floor at 0) where it is drawn.
    pub fn lift(&self, m: &mut [f64; 16]) {
        m[13] += self.drawn();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_datum_shifts_the_target_once() {
        let mut d = Datum::default();
        assert_eq!(d.apply(0.0), None);
        // The pad 1.5 m up: the target, in heights less the datum, moves 1.5 m down; what is drawn stays.
        assert_eq!(d.apply(1.5), Some(-1.5));
        assert_eq!(d.apply(1.5), None);
        assert_eq!(d.apply(-0.25), Some(1.75));
        assert_eq!(d.handed(2.0), 2.25);
        assert_eq!(d.game(d.handed(7.0)), 7.0);
        let mut m = [0.0; 16];
        d.lift(&mut m);
        assert_eq!(m[13], -0.25);
    }

    #[test]
    fn the_menus_town_draws_at_zero_and_keeps_the_games() {
        let mut d = Datum::default();
        d.apply(2.0);
        d.town = true;
        assert_eq!((d.drawn(), d.value()), (0.0, 2.0));
        assert_eq!(d.handed(3.0), 3.0);
        d.town = false;
        assert_eq!(d.drawn(), 2.0);
        // No pad (a flat town, no lot in view): 0.
        assert_eq!(
            (of(None), of(Some(f64::NAN)), of(Some(0.4))),
            (0.0, 0.0, 0.4)
        );
    }
}
