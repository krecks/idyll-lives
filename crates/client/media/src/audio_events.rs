//! Event rules and the small generator: a port of web/src/audio/events.ts, web/src/audio/random.ts (W0-089).

use crate::audio_catalog::EVENTS;
use client_base::content_types_a::InteractionDef;
use client_base::js;
use std::collections::HashSet;

/// Whether one more door may sound at audio time `t` (s); if so it is counted in `recent`.
pub fn door_may(recent: &mut Vec<f64>, t: f64) -> bool {
    let d = &EVENTS.door;
    recent.retain(|&at| t - at < d.within);
    let keep = recent.len();
    if keep as f64 >= d.voices || (keep > 0 && t - recent[keep - 1] < d.apart) {
        return false;
    }
    recent.push(t);
    true
}

/// A car's row at the last look: `shown` 0 out of sight, 1 parked, 2 driving; `doors` a bit per open door.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CarLook {
    pub shown: i32,
    pub doors: i32,
}

/// What a car's row says happened (`door`, `start`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CarHappened {
    pub door: bool,
    pub start: bool,
}

/// What a car's row says happened since the last look (`was`): a door shut (one open last look is shut now, the car
/// in sight), or a parked car setting off. Nothing on the first look at it, nor for a car just coming into sight
/// (into town). A work taxi (`taxi`) stands at each stop with its engine running: moving off again is no start.
pub fn car_events(was: Option<CarLook>, shown: i32, doors: i32, taxi: bool) -> CarHappened {
    match was {
        Some(w) if w.shown != 0 => CarHappened {
            door: shown != 0 && (w.doors & !doors) != 0,
            start: !taxi && w.shown == 1 && shown == 2,
        },
        _ => CarHappened {
            door: false,
            start: false,
        },
    }
}

/// The ids that joined or left a set; none on the first sight of it (`was` None). Order: joined, then left, each in
/// the sets' iteration order (a `HashSet` has none: callers sort, as the TS test does).
pub fn changed(was: Option<&HashSet<i32>>, now: &HashSet<i32>) -> Vec<i32> {
    let Some(was) = was else { return Vec::new() };
    let mut out: Vec<i32> = now.iter().filter(|id| !was.contains(id)).copied().collect();
    out.extend(was.iter().filter(|id| !now.contains(id)).copied());
    out
}

/// The sounds of a use: `sound` and `endSound`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UseSounds {
    pub sound: Option<String>,
    pub end_sound: Option<String>,
}

/// What a use says it sounds like (content `sound`, played while it lasts or once as it starts, and `endSound`, once
/// as it ends) done as animation `tag`. Done as its self-serve (`selfServe`: a household's own cart, the bar's drink
/// poured by the customer; another animation than the use's own) nobody serves or takes money: the use's own sounds
/// are not heard, only the self-serve's `endSound` (a shop counter's till, paid at on the way out).
pub fn use_sounds(use_def: Option<&InteractionDef>, tag: Option<&str>) -> UseSounds {
    let Some(u) = use_def else {
        return UseSounds::default();
    };
    if let Some(s) = &u.self_serve
        && tag != u.anim.as_deref()
    {
        return UseSounds {
            sound: None,
            end_sound: s.end_sound.clone(),
        };
    }
    UseSounds {
        sound: u.sound.clone(),
        end_sound: u.end_sound.clone(),
    }
}

/// A small seeded generator (xorshift32), for the player's own choices that should come out the same each time.
pub fn random(seed: f64) -> impl FnMut() -> f64 {
    let mut s = match js::to_uint32(seed) {
        0 => 1,
        n => n,
    };
    move || {
        s ^= s << 13;
        s ^= s >> 17;
        s ^= s << 5;
        s as f64 / 4294967296.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio_catalog::{once_kinds, once_level};
    use crate::audio_kinds::{EVENT_THINGS, ONCE_EVENTS, made};
    use client_base::content_types_a::ObjectDef;
    use client_base::testing::public_file;

    fn set(v: &[i32]) -> HashSet<i32> {
        v.iter().copied().collect()
    }
    fn look(shown: i32, doors: i32) -> Option<CarLook> {
        Some(CarLook { shown, doors })
    }
    fn ev(door: bool, start: bool) -> CarHappened {
        CarHappened { door, start }
    }

    #[test]
    fn never_two_closer_than_apart() {
        let d = &EVENTS.door;
        let mut recent = vec![];
        assert!(door_may(&mut recent, 10.0));
        assert!(!door_may(&mut recent, 10.0 + d.apart / 2.0));
        assert!(door_may(&mut recent, 10.0 + d.apart + 0.01));
        assert_eq!(recent.len(), 2);
    }

    #[test]
    fn at_most_voices_within_within() {
        let d = &EVENTS.door;
        let mut recent = vec![];
        let gap = d.apart + 0.01;
        let mut t = 0.0;
        for _ in 0..d.voices as usize {
            assert!(door_may(&mut recent, t));
            t += gap;
        }
        assert!(gap * d.voices < d.within);
        assert!(!door_may(&mut recent, t));
        assert_eq!(recent.len(), d.voices as usize);
        assert!(door_may(&mut recent, d.within + 0.001));
    }

    #[test]
    fn a_street_of_gates_stays_calm() {
        let d = &EVENTS.door;
        let mut recent = vec![];
        let mut heard: Vec<f64> = vec![];
        let mut t = 0.0;
        while t < 30.0 {
            if door_may(&mut recent, t) {
                heard.push(t);
            }
            t += 0.02;
        }
        assert!(heard.len() > 10);
        for &t in &heard {
            let n = heard
                .iter()
                .filter(|&&u| u >= t && u < t + d.within)
                .count();
            assert!(n as f64 <= d.voices);
        }
        for k in 1..heard.len() {
            assert!(heard[k] - heard[k - 1] >= d.apart);
        }
    }

    #[test]
    fn a_door_bit_clearing_is_a_door_shut() {
        assert_eq!(car_events(look(1, 0b01), 1, 0, false), ev(true, false));
        assert_eq!(car_events(look(1, 0b11), 1, 0b10, false), ev(true, false));
        assert_eq!(car_events(look(1, 0), 1, 0b01, false), ev(false, false));
        assert_eq!(car_events(look(1, 0b01), 1, 0b01, false), ev(false, false));
        assert!(car_events(look(2, 0b100), 2, 0, false).door);
        assert!(!car_events(look(1, 0b01), 0, 0, false).door);
    }

    #[test]
    fn parked_then_driving_is_a_start() {
        assert_eq!(car_events(look(1, 0), 2, 0, false), ev(false, true));
        assert!(!car_events(look(2, 0), 2, 0, false).start);
        assert!(!car_events(look(2, 0), 1, 0, false).start);
        assert_eq!(car_events(look(1, 0b1), 2, 0, false), ev(true, true));
    }

    #[test]
    fn a_work_taxi_moving_off_is_no_start() {
        assert_eq!(car_events(look(1, 0), 2, 0, true), ev(false, false));
        assert_eq!(car_events(look(1, 0b10), 2, 0, true), ev(true, false));
        assert!(car_events(look(1, 0b10), 1, 0, true).door);
    }

    #[test]
    fn a_first_sight_says_nothing() {
        assert_eq!(car_events(None, 2, 0, false), ev(false, false));
        assert_eq!(car_events(None, 1, 0b1, false), ev(false, false));
        assert_eq!(car_events(look(0, 0b1), 2, 0, false), ev(false, false));
        assert_eq!(car_events(look(0, 0), 1, 0, false), ev(false, false));
    }

    #[test]
    fn curtains_changed() {
        assert!(changed(None, &set(&[1, 2])).is_empty());
        assert!(changed(Some(&set(&[1, 2])), &set(&[1, 2])).is_empty());
        let mut c = changed(Some(&set(&[1, 2])), &set(&[2, 3]));
        c.sort();
        assert_eq!(c, vec![1, 3]);
        assert_eq!(changed(Some(&set(&[])), &set(&[4])), vec![4]);
        assert_eq!(changed(Some(&set(&[4])), &set(&[])), vec![4]);
    }

    #[test]
    fn each_sound_is_made_and_once_ones_have_a_level() {
        let m = made();
        for kind in EVENT_THINGS {
            assert!(m.contains(&kind));
        }
        let once = once_kinds();
        for kind in ONCE_EVENTS {
            assert!(once.contains(&kind));
            assert!(once_level(kind).unwrap() > 0.0);
        }
    }

    fn use_of(file: &str, object: &str, id: &str) -> InteractionDef {
        let v: serde_json::Value =
            serde_json::from_str(&public_file(&format!("content/{file}"))).unwrap();
        let objects: Vec<ObjectDef> = serde_json::from_value(v["objects"].clone()).unwrap();
        objects
            .into_iter()
            .find(|o| o.id == object)
            .unwrap()
            .interactions
            .into_iter()
            .find(|i| i.id == id)
            .unwrap()
    }
    fn s(x: &str) -> Option<String> {
        Some(x.to_string())
    }

    #[test]
    fn served_the_till_rings_at_own_cart_nobody_is_paid() {
        let u = use_of("community.json", "iceCreamCart", "iceCream");
        assert_eq!(use_sounds(Some(&u), u.anim.as_deref()).end_sound, s("till"));
        let ss = u.self_serve.as_ref().unwrap().anim.clone();
        assert_eq!(
            use_sounds(Some(&u), ss.as_deref()),
            UseSounds {
                sound: None,
                end_sound: None
            }
        );
    }

    #[test]
    fn a_drink_poured_by_the_customer_is_not_rung_up() {
        let drink = use_of("civic.json", "barCounter", "drink");
        assert_eq!(
            use_sounds(Some(&drink), drink.anim.as_deref()).sound,
            s("till")
        );
        let ss = drink.self_serve.as_ref().unwrap().anim.clone();
        assert_eq!(use_sounds(Some(&drink), ss.as_deref()).sound, None);
        let treat = use_of("community.json", "shopCounter", "treat");
        assert_eq!(
            use_sounds(Some(&treat), treat.anim.as_deref()).end_sound,
            s("till")
        );
        let ss = treat.self_serve.as_ref().unwrap().anim.clone();
        assert_eq!(use_sounds(Some(&treat), ss.as_deref()).end_sound, s("till"));
    }

    #[test]
    fn a_use_without_self_serve_sounds_as_it_says() {
        let f = use_of("catalog2/outdoor.json", "letterbox", "fetchPost");
        assert_eq!(
            use_sounds(Some(&f), f.anim.as_deref()).sound,
            s("letterbox")
        );
        assert_eq!(use_sounds(Some(&f), Some("idle")).sound, s("letterbox"));
        assert_eq!(use_sounds(None, Some("idle")), UseSounds::default());
    }

    #[test]
    fn random_is_xorshift32() {
        let mut r = random(1.0);
        // 1 -> 270369 -> 67634689 -> 2092800 ... computed by hand for the first step.
        let mut s: u32 = 1;
        s ^= s << 13;
        s ^= s >> 17;
        s ^= s << 5;
        assert_eq!(r(), s as f64 / 4294967296.0);
        assert_eq!(random(0.0)(), random(1.0)());
    }
}
