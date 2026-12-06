//! A room's lamp bounce and sky share: a port of web/src/render/shared/roomLight.ts (W0-059).

use std::sync::LazyLock;

use serde_json::{Value, json};

use crate::tune::tuned;

/// A room is lamplit by how much lamplight it has for its size: wholly with `full` lamps of power 1 on in a room of up
/// to `area` tiles (a larger room needs as many more), a room's dim fill (a room without a lamp) counting as `fill` of
/// one. Low draws four lamps in all, so a big room there is partly lamplit, and keeps that much of the sky's light.
/// - `bounce`: the lamps' light off the walls and the floor, lighting from every side what no lamp faces, as a share of
///   a lamp's brightness, in a room wholly lamplit.
/// - `sky`: the share of the sky's fill and ambient, and of the moon's light, left by night in a room wholly lamplit.
///   Outdoors and in a room with its lights out it is 1. It comes in over `night` of the time of day's lamp level
///   (dusk to night): while the sky outside is still light, a room with its lamps on is as light as the day leaves it.
/// - `day_ambient`, `day_fill`: by day, the share a room has of the sky's ambient and of its hemispheric fill.
///   `day_tint`: the colour both take in a room: the light in a room has come off its floor and walls, and is warmer
///   than the sky's. All three go back to the garden's over `night`, as the lamps come on (`room_day`).
#[derive(Clone, Debug, PartialEq)]
pub struct Room {
    pub sky: f64,
    pub bounce: f64,
    pub full: f64,
    pub fill: f64,
    pub area: f64,
    pub night: [f64; 2],
    pub day_ambient: f64,
    pub day_fill: f64,
    pub day_tint: String,
}

/// `ROOM` as the source writes it, before `tuned`.
fn room_base() -> Value {
    json!({ "sky": 0.15, "bounce": 0.08, "full": 1, "fill": 0.3, "area": 16, "night": [0.4, 0.85], "dayAmbient": 1.14, "dayFill": 1.14, "dayTint": "#FFEEDA" })
}

fn from_value(v: &Value) -> Room {
    let n = |k: &str| v[k].as_f64().unwrap_or(f64::NAN);
    Room {
        sky: n("sky"),
        bounce: n("bounce"),
        full: n("full"),
        fill: n("fill"),
        area: n("area"),
        night: [
            v["night"][0].as_f64().unwrap_or(f64::NAN),
            v["night"][1].as_f64().unwrap_or(f64::NAN),
        ],
        day_ambient: n("dayAmbient"),
        day_fill: n("dayFill"),
        day_tint: v["dayTint"].as_str().unwrap_or("").to_string(),
    }
}

/// The room-light constants (see [`Room`]), through `tuned`.
pub static ROOM: LazyLock<Room> = LazyLock::new(|| from_value(&tuned("room", &room_base())));

fn night_of(lamps: f64, room: &Room) -> f64 {
    ((lamps - room.night[0]) / (room.night[1] - room.night[0]))
        .max(0.0)
        .min(1.0)
}

/// A room's shares of the sky's ambient and of its fill at the time of day's lamp level `lamps` (0 by day, 1 at night),
/// and how much of `day_tint` they take (1 by day, 0 at night).
#[derive(Clone, Debug, PartialEq)]
pub struct RoomDay {
    pub ambient: f64,
    pub fill: f64,
    pub tint: f64,
}

/// A room's shares of the sky's ambient and of its fill at the time of day's lamp level `lamps` (0 by day, 1 at night),
/// and how much of `day_tint` they take (1 by day, 0 at night).
pub fn room_day(lamps: f64, room: &Room) -> RoomDay {
    let night = night_of(lamps, room);
    RoomDay {
        ambient: room.day_ambient + (1.0 - room.day_ambient) * night,
        fill: room.day_fill + (1.0 - room.day_fill) * night,
        tint: 1.0 - night,
    }
}

/// How far a room's bounce is up, and the sky's share (both 0..1).
#[derive(Clone, Debug, PartialEq)]
pub struct RoomLight {
    pub bounce: f64,
    pub sky: f64,
}

/// The light of a room of `area` tiles whose lamps' brightness sums to `flux` (a lamp of power 1 full on is 1), at the
/// time of day's lamp level `lamps` (0 by day, 1 at night): how far its bounce is up, and the sky's share (both 0..1).
pub fn room_light(flux: f64, area: f64, lamps: f64, room: &Room) -> RoomLight {
    let lamplit = (flux.max(0.0) / (area / room.area).max(1.0) / room.full).min(1.0);
    let night = night_of(lamps, room);
    RoomLight {
        bounce: lamplit,
        sky: 1.0 + (room.sky - 1.0) * lamplit * night,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64, d: i32) -> bool {
        (a - b).abs() < 0.5 * 10f64.powi(-d)
    }

    #[test]
    fn by_day_a_room_is_lit_as_it_was() {
        let r = &*ROOM;
        assert_eq!(
            room_light(0.0, 12.0, 0.0, r),
            RoomLight {
                bounce: 0.0,
                sky: 1.0
            }
        );
        assert_eq!(room_light(3.0, 12.0, 0.0, r).sky, 1.0);
        assert_eq!(room_light(3.0, 12.0, 0.0, r).bounce, 1.0);
    }

    #[test]
    fn by_day_a_room_has_its_own_shares() {
        let r = &*ROOM;
        assert_eq!(
            room_day(0.0, r),
            RoomDay {
                ambient: r.day_ambient,
                fill: r.day_fill,
                tint: 1.0
            }
        );
        assert_eq!(
            room_day(1.0, r),
            RoomDay {
                ambient: 1.0,
                fill: 1.0,
                tint: 0.0
            }
        );
        assert!(r.day_ambient > 1.0);
        assert!(r.day_fill > 1.0);
        let t = Room {
            day_ambient: 0.6,
            day_fill: 1.5,
            ..r.clone()
        };
        assert_eq!(
            room_day(0.0, &t),
            RoomDay {
                ambient: 0.6,
                fill: 1.5,
                tint: 1.0
            }
        );
        assert_eq!(
            room_day(r.night[0], &t),
            RoomDay {
                ambient: 0.6,
                fill: 1.5,
                tint: 1.0
            }
        );
        assert!(close(
            room_day((r.night[0] + r.night[1]) / 2.0, &t).ambient,
            0.8,
            9
        ));
        assert_eq!(
            room_day(1.0, &t),
            RoomDay {
                ambient: 1.0,
                fill: 1.0,
                tint: 0.0
            }
        );
    }

    #[test]
    fn at_night_a_dark_room_keeps_the_moon() {
        let r = &*ROOM;
        assert_eq!(
            room_light(0.0, 12.0, 1.0, r),
            RoomLight {
                bounce: 0.0,
                sky: 1.0
            }
        );
        assert_eq!(room_light(2.0, 12.0, 1.0, r).bounce, 1.0);
        assert!(close(room_light(2.0, 12.0, 1.0, r).sky, r.sky, 9));
    }

    #[test]
    fn the_change_comes_in_with_the_lamps() {
        let r = &*ROOM;
        let one = room_light(0.25, 12.0, 1.0, r);
        assert!(close(one.bounce, 0.25 / r.full, 9));
        assert!(close(one.sky, 1.0 + (r.sky - 1.0) * one.bounce, 9));
        assert_eq!(room_light(2.0, 12.0, r.night[0], r).sky, 1.0);
        let dusk = room_light(2.0, 12.0, (r.night[0] + r.night[1]) / 2.0, r).sky;
        assert!(close(dusk, (1.0 + r.sky) / 2.0, 6));
    }

    #[test]
    fn a_big_room_needs_more_lamps() {
        let r = &*ROOM;
        assert!(close(
            room_light(r.full, r.area * 3.0, 1.0, r).bounce,
            1.0 / 3.0,
            9
        ));
        assert_eq!(room_light(r.full * 3.0, r.area * 3.0, 1.0, r).bounce, 1.0);
        assert_eq!(
            room_light(r.full / 2.0, 4.0, 1.0, r),
            room_light(r.full / 2.0, r.area, 1.0, r)
        );
    }
}
