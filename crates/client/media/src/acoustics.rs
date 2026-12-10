//! Distance, walls and room sizes.

use crate::audio_kinds::room_size;
use client_base::lens::{DEFAULT_ORBIT, RADIUS_LIMITS, town_blend};
use client_base::render_types::WallMode;

/// The camera's distance: full level up to `near` m; the least left at the play camera's farthest (`floor`)
/// and in the full town view (`town`); the low-pass open (`open` Hz: over half any sample rate, the filter
/// passes everything) up to `near`, falling as distance to the power `dull`, never under `least` Hz.
pub struct Distance {
    pub near: f64,
    pub floor: f64,
    pub town: f64,
    pub open: f64,
    pub dull: f64,
    pub least: f64,
}

pub const DISTANCE: Distance = Distance {
    near: DEFAULT_ORBIT.radius,
    floor: DEFAULT_ORBIT.radius / RADIUS_LIMITS[1],
    town: 0.1,
    open: 24_000.0,
    dull: 1.3,
    least: 1800.0,
};

/// `Math.max(0, Math.min(1, x))` (a NaN stays NaN).
fn clamp01(x: f64) -> f64 {
    if x.is_nan() { x } else { x.clamp(0.0, 1.0) }
}

/// The share of a sound's level left with the camera `radius` m from what it looks at (1 at the game's own zoom and closer).
pub fn distance_gain(radius: f64) -> f64 {
    let r = if radius.is_finite() && radius > 0.0 {
        radius
    } else {
        DISTANCE.near
    };
    let fall = DISTANCE.floor.max((DISTANCE.near / r).min(1.0));
    fall + (DISTANCE.town - DISTANCE.floor) * town_blend(r)
}

/// The low-pass on the world's sounds at that distance (Hz; `DISTANCE.open`: none).
pub fn distance_cutoff(radius: f64) -> f64 {
    let r = if radius.is_finite() && radius > 0.0 {
        radius
    } else {
        DISTANCE.near
    };
    DISTANCE.least.max(
        DISTANCE
            .open
            .min(DISTANCE.open * libm::pow(DISTANCE.near / r, DISTANCE.dull)),
    )
}

/// A sound from another room than the one in view: a low-pass at `cutoff` Hz and `gain` of its level (4 dB
/// down), in full with the camera within `near` m, easing to nothing by `far` m (the game's own zoom).
pub struct Occlude {
    pub cutoff: f64,
    pub gain: f64,
    pub near: f64,
    pub far: f64,
}

pub const OCCLUDE: Occlude = Occlude {
    cutoff: 1500.0,
    gain: 0.63,
    near: 10.0,
    far: DEFAULT_ORBIT.radius,
};

/// How much the camera at `radius` m is in one room (1) rather than over the whole house (0).
pub fn focus(radius: f64) -> f64 {
    let u = clamp01((radius - OCCLUDE.near) / (OCCLUDE.far - OCCLUDE.near));
    1.0 - u * u * (3.0 - 2.0 * u)
}

/// The low-pass (Hz) and the level of a sound muffled by `amount` (0 none, 1 through a wall, in between as the camera closes in).
pub fn muffled(amount: f64) -> Muffled {
    let m = clamp01(amount);
    Muffled {
        cutoff: DISTANCE.open * libm::pow(OCCLUDE.cutoff / DISTANCE.open, m),
        gain: libm::pow(OCCLUDE.gain, m),
    }
}

/// What `muffled` gives: `{ cutoff, gain }`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Muffled {
    pub cutoff: f64,
    pub gain: f64,
}

/// What of a world's structure says where its rooms are (`WorldStructure`).
#[derive(Clone, Debug, Default)]
pub struct RoomMap {
    pub width: f64,
    pub depth: f64,
    /// The room of each tile, row by row (0: outdoors), every storey's rows included.
    pub rooms: Vec<u32>,
}

/// The world's rooms and the view, for the sounds: which room a point is in, how big it is, and whether it is the one looked into.
pub struct Acoustics {
    map: Option<RoomMap>,
    /// Tiles per room id (the world's ids are 16-bit: counted by index, not hashed, over a town's every tile).
    areas: Vec<u32>,
    /// The version of the rooms last counted.
    counted: Option<u64>,
    view_room: u32,
    near: f64,
    wall_scale: f64,
    /// The camera's distance (m).
    pub radius: f64,
}

impl Default for Acoustics {
    fn default() -> Self {
        Self::new()
    }
}

impl Acoustics {
    pub fn new() -> Self {
        Acoustics {
            map: None,
            areas: Vec::new(),
            counted: None,
            view_room: 0,
            near: 0.0,
            wall_scale: 1.0,
            radius: DISTANCE.near,
        }
    }

    /// The world's rooms (counted again only when they changed: `version` is another number than the last time).
    pub fn set_world(&mut self, map: Option<RoomMap>, version: u64) {
        self.map = map;
        let Some(map) = &self.map else { return };
        if self.counted == Some(version) {
            return;
        }
        self.counted = Some(version);
        self.areas.clear();
        for &id in &map.rooms {
            let i = id as usize;
            if id != 0 && i <= usize::from(u16::MAX) {
                if i >= self.areas.len() {
                    self.areas.resize(i + 1, 0);
                }
                self.areas[i] += 1;
            }
        }
    }

    /// The camera looks at tile point (`x`, `z`: the world's rows, the storey in view's) from `radius` m.
    pub fn look(&mut self, x: f64, z: f64, radius: f64) {
        self.radius = if radius.is_finite() && radius > 0.0 {
            radius
        } else {
            DISTANCE.near
        };
        self.view_room = self.room_at(x, z);
        self.near = focus(self.radius);
    }

    /// How far the camera is in on a room indoors (0..1): 0 looking at the garden or the street, or from the game's own zoom out.
    pub fn inside(&self) -> f64 {
        if self.view_room != 0 { self.near } else { 0.0 }
    }

    /// The room at a tile point (the world's rows; 0: outdoors, or off the map).
    pub fn room_at(&self, x: f64, z: f64) -> u32 {
        let Some(m) = &self.map else { return 0 };
        let tx = x.floor();
        let tz = z.floor();
        if !(tx >= 0.0 && tx < m.width && tz >= 0.0 && tz < m.depth) {
            return 0;
        }
        let i = tz * m.width + tx;
        m.rooms.get(i as usize).copied().unwrap_or(0)
    }

    /// The size of the room a sound at a tile point is made in; None outdoors (no reverb).
    pub fn size_at(&self, x: f64, z: f64) -> Option<&'static str> {
        let room = self.room_at(x, z);
        if room != 0 {
            Some(room_size(
                self.areas.get(room as usize).copied().unwrap_or(0) as f64,
            ))
        } else {
            None
        }
    }

    /// Sets the wall display mode, scaling wall muffling accordingly.
    pub fn set_walls(&mut self, walls: WallMode) {
        self.wall_scale = match walls {
            WallMode::Up => 1.0,
            WallMode::Cutaway => 0.7,
            WallMode::Down => 0.3,
        };
    }

    /// How muffled a sound made at a tile point is (0..1): in another room than the one in view, by how far the camera is in on it.
    pub fn muffle_at(&self, x: f64, z: f64) -> f64 {
        if self.room_at(x, z) == self.view_room {
            0.0
        } else {
            self.near * self.wall_scale
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use client_base::lens::{TOWN_FULL, TOWN_MAX};

    fn db(x: f64) -> f64 {
        20.0 * x.log10()
    }
    fn close(a: f64, x: f64, d: i32) -> bool {
        (a - x).abs() < 0.5 * 10f64.powi(-d)
    }

    #[test]
    #[allow(clippy::assertions_on_constants)] // the test checks the constant itself
    fn at_the_games_own_zoom_and_closer_a_sound_is_as_it_was_made() {
        for r in [RADIUS_LIMITS[0], 12.0, DEFAULT_ORBIT.radius] {
            assert_eq!(distance_gain(r), 1.0);
            assert_eq!(distance_cutoff(r), DISTANCE.open);
        }
        assert!(DISTANCE.open >= 48000.0 / 2.0);
        // The `spaced` half: `offline`'s tests.
    }

    #[test]
    fn further_out_it_falls_and_dulls_and_never_to_nothing() {
        let mut gain = 1.0;
        let mut cutoff = DISTANCE.open;
        let mut r = DEFAULT_ORBIT.radius + 1.0;
        while r <= TOWN_MAX {
            let g = distance_gain(r);
            let c = distance_cutoff(r);
            assert!(g <= gain);
            assert!(c <= cutoff);
            gain = g;
            cutoff = c;
            r += 1.0;
        }
        assert!(close(db(distance_gain(48.0)), -6.02, 1));
        assert!(close(db(distance_gain(RADIUS_LIMITS[1])), -11.95, 1));
        assert!(close(db(distance_gain(TOWN_FULL)), -20.0, 1));
        assert!(distance_gain(TOWN_MAX) >= DISTANCE.town);
        assert_eq!(distance_cutoff(TOWN_MAX), DISTANCE.least);
        assert_eq!(distance_gain(0.0), 1.0);
        assert_eq!(distance_gain(f64::NAN), 1.0);
    }

    #[test]
    fn closed_in_on_a_room_the_others_are_muffled() {
        assert_eq!(focus(RADIUS_LIMITS[0]), 1.0);
        assert_eq!(focus(OCCLUDE.near), 1.0);
        assert!(close(focus(17.0), 0.5, 1));
        assert_eq!(focus(DEFAULT_ORBIT.radius), 0.0);
        assert_eq!(focus(TOWN_MAX), 0.0);
        assert_eq!(
            muffled(0.0),
            Muffled {
                cutoff: DISTANCE.open,
                gain: 1.0
            }
        );
        assert!(close(muffled(1.0).cutoff, OCCLUDE.cutoff, 6));
        assert!(close(db(muffled(1.0).gain), -4.0, 1));
    }

    #[test]
    fn which_room_a_sound_is_in_how_big_it_is_and_whether_it_is_in_view() {
        // A lot 8 wide, two storeys of 4 rows: a 2 x 2 bathroom (1) and a 4 x 3 kitchen (2) on the ground, a 6 x 4 loft (3) above.
        let mut rooms = vec![0u32; 8 * 8];
        for z in 0..2 {
            for x in 0..2 {
                rooms[z * 8 + x] = 1;
            }
        }
        for z in 0..3 {
            for x in 3..7 {
                rooms[z * 8 + x] = 2;
            }
        }
        for z in 4..8 {
            for x in 0..6 {
                rooms[z * 8 + x] = 3;
            }
        }
        let mut a = Acoustics::new();
        assert_eq!(a.size_at(1.0, 1.0), None);
        a.set_world(
            Some(RoomMap {
                width: 8.0,
                depth: 8.0,
                rooms,
            }),
            1,
        );
        assert_eq!(a.room_at(0.5, 1.9), 1);
        assert_eq!(a.room_at(7.5, 0.5), 0);
        assert_eq!(a.room_at(-1.0, 0.0), 0);
        assert_eq!(a.room_at(3.0, 99.0), 0);
        assert_eq!(a.size_at(0.5, 0.5), Some("small"));
        assert_eq!(a.size_at(4.0, 1.0), Some("medium"));
        assert_eq!(a.size_at(7.5, 3.5), None);
        assert_eq!(a.size_at(2.0, 6.0), Some("medium"));
        // Close in on the kitchen: the bathroom, the loft and the garden are behind walls.
        a.look(4.0, 1.0, 8.0);
        assert_eq!(a.muffle_at(5.0, 2.0), 0.0);
        assert_eq!(a.muffle_at(0.5, 0.5), 1.0);
        assert_eq!(a.muffle_at(2.0, 6.0), 1.0);
        assert_eq!(a.muffle_at(7.5, 3.5), 1.0);
        // From the game's own zoom the whole house is in view.
        a.look(4.0, 1.0, DEFAULT_ORBIT.radius);
        assert_eq!(a.muffle_at(0.5, 0.5), 0.0);
        // Looking at the garden from close: indoors is behind a wall, the garden is not.
        a.look(7.5, 3.5, 8.0);
        assert_eq!(a.muffle_at(7.2, 0.5), 0.0);
        assert_eq!(a.muffle_at(4.0, 1.0), 1.0);
        // Cutaway and Down wall modes ease wall muffling cleanly.
        a.set_walls(WallMode::Cutaway);
        assert!(close(a.muffle_at(4.0, 1.0), 0.7, 6));
        a.set_walls(WallMode::Down);
        assert!(close(a.muffle_at(4.0, 1.0), 0.3, 6));
        a.set_walls(WallMode::Up);
        assert_eq!(a.muffle_at(4.0, 1.0), 1.0);
        assert_eq!(room_size(9.0), "small");
        assert_eq!(room_size(10.0), "medium");
        assert_eq!(room_size(500.0), "large");
    }

    // space "a far sound ..." and "a muffled sound ...": `offline`'s tests.
}
