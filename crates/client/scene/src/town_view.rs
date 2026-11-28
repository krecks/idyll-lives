//! The town view's shared state: a port of web/src/render/shared/townView.ts. What the renderer (camera stream) writes
//! each frame and the town-scale drawing and the HUD's town tags read. One value the app owns, not a global.

/// Where to fly the camera: a town point, optionally a radius to end at, and a resident to select and follow.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TownGoTo {
    pub x: f64,
    pub z: f64,
    pub radius: Option<f64>,
    pub select: Option<u32>,
}

/// A world point to CSS pixels on the canvas (`[x, y, depth m]`), or None behind the camera or off screen.
pub type Project = Box<dyn Fn(f64, f64, f64) -> Option<[f64; 3]>>;

#[derive(Default)]
pub struct TownViewState {
    /// `town_blend(radius)`: 0 in the play view, 1 in the full town view.
    pub blend: f64,
    /// The orbit's radius (m).
    pub radius: f64,
    /// The orbit's target (town metres).
    pub target: (f64, f64),
    pub project: Option<Project>,
    /// Fly there; None until the renderer is up.
    pub go_to: Option<Box<dyn FnMut(TownGoTo)>>,
}

impl TownViewState {
    pub fn project(&self, x: f64, y: f64, z: f64) -> Option<[f64; 3]> {
        self.project.as_ref().and_then(|p| p(x, y, z))
    }

    /// Flies there; whether the renderer was up to take it.
    pub fn fly_to(&mut self, to: TownGoTo) -> bool {
        match &mut self.go_to {
            Some(f) => {
                f(to);
                true
            }
            None => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::RefCell, rc::Rc};

    #[test]
    fn starts_in_the_play_view_and_forwards_flights_once_up() {
        let mut v = TownViewState::default();
        assert_eq!((v.blend, v.radius, v.target), (0.0, 0.0, (0.0, 0.0)));
        assert!(v.project(1.0, 2.0, 3.0).is_none());
        let to = TownGoTo {
            x: 4.0,
            z: 5.0,
            radius: Some(90.0),
            select: Some(7),
        };
        assert!(!v.fly_to(to));
        let seen = Rc::new(RefCell::new(None));
        let s = seen.clone();
        v.go_to = Some(Box::new(move |t| *s.borrow_mut() = Some(t)));
        v.project = Some(Box::new(|x, y, z| Some([x, y, z])));
        assert!(v.fly_to(to));
        assert_eq!(*seen.borrow(), Some(to));
        assert_eq!(v.project(1.0, 2.0, 3.0), Some([1.0, 2.0, 3.0]));
    }
}
