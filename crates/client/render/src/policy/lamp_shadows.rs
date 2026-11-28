//! Which lamps cast shadows and when their layers are drawn (`render/pc/lampShadows.ts` `LampShadows`): the lamps
//! that can cast (`LampUse::casts`), lit, in a room on the storey in view, nearest the camera's target first (one
//! that casts keeps its place until another is nearer by `KEEP`, `client_scene::lamp_shadows::pick_casters`); none
//! from the town view. A lamp's shadows fade in and out over `FADE` s as it takes or gives up its layer. A layer is
//! drawn once when its lamp takes it, then only when something that casts changed (`moved`; urgent at once, a moving
//! part at the rate) or a resident in its room moved (`residents`, at the rate). R-09 draws the layers.

use client_scene::lamp_shadows::pick_casters;
use std::collections::HashSet;

/// Seconds a lamp's shadows take to fade in or out.
pub const FADE: f64 = 0.4;
/// A lamp that casts keeps its place until another is nearer than this share of its distance.
pub const KEEP: f64 = 0.7;
/// How much of a lamp's light its shadow takes.
pub const STRENGTH: f64 = 0.8;
/// The layers (an atlas's four squares).
pub const LAYERS: usize = 4;

/// A lamp as the shadows need it: where (game space, its lot row's z), its room (0: none), whether it can cast, and
/// whether it is lit now (`on` > 0 and some intensity). None: an interior light not in use.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShadowLamp {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub room: u32,
    pub lamp: Option<u32>,
    pub casts: bool,
    pub lit: bool,
}

#[derive(Clone, Copy, Debug, Default)]
struct Cast {
    /// The lamp it was given to (`placed`), its place: the same lamp is the same key from one placing to the next.
    key: Option<(Option<u32>, [u64; 3])>,
    casting: bool,
    level: f64,
    pending: bool,
    last: f64,
    /// Its layer is to be drawn this frame (`take_redraw`).
    now: bool,
}

/// The view as the lamps have it: the storey in view, each lamp's storey and the first lot row of a storey, and the
/// house seen whole from the town view.
pub trait ShadowView {
    fn storey(&self) -> i32;
    fn storey_of(&self, z: f64) -> i32;
    fn row_of(&self, storey: i32) -> f64;
    fn whole(&self) -> bool;
}

pub struct LampShadows {
    pub lamps: Vec<Option<ShadowLamp>>,
    casts: Vec<Cast>,
    count: usize,
    interval: f64,
    active: usize,
    distance: Vec<f64>,
    casting: Vec<bool>,
    want: Vec<bool>,
}

impl LampShadows {
    /// `lights`: how many interior lights there will ever be; `count`: how many cast at once (at most `LAYERS`);
    /// `rate`: redraws a second for what moves (0: every change).
    pub fn new(lights: usize, count: usize, rate: f64) -> LampShadows {
        LampShadows {
            lamps: vec![None; lights],
            casts: vec![
                Cast {
                    last: f64::NEG_INFINITY,
                    ..Cast::default()
                };
                lights
            ],
            count: count.min(LAYERS),
            interval: if rate > 0.0 { 1000.0 / rate } else { 0.0 },
            active: 0,
            distance: vec![f64::INFINITY; lights],
            casting: vec![false; lights],
            want: vec![false; lights],
        }
    }

    /// Whether light `i` casts now, and its shadows' strength (0..`STRENGTH`).
    pub fn casting(&self, i: usize) -> bool {
        self.casts[i].casting
    }
    pub fn strength(&self, i: usize) -> f64 {
        self.casts[i].level * STRENGTH
    }

    /// Whether light `i`'s layer is drawn in this frame; clears the ask.
    pub fn take_redraw(&mut self, i: usize) -> bool {
        std::mem::take(&mut self.casts[i].now)
    }

    /// The lamps were placed anew: a lamp that cast still does from the light that is its now (its level kept), and
    /// every layer is drawn again.
    pub fn placed(&mut self, now: f64) {
        let mut kept: Vec<(Option<u32>, [u64; 3], f64)> = Vec::new();
        for i in 0..self.casts.len() {
            let key = self.lamps[i].map(|l| (l.lamp, [l.x, l.y, l.z].map(f64::to_bits)));
            if self.casts[i].casting && self.casts[i].key != key {
                if let Some((lamp, at)) = self.casts[i].key {
                    kept.push((lamp, at, self.casts[i].level));
                }
                self.stop(i);
            }
            self.casts[i].key = key;
        }
        for i in 0..self.casts.len() {
            let c = self.casts[i];
            let Some((lamp, at)) = c.key.filter(|_| !c.casting) else {
                continue;
            };
            let Some(&(_, _, level)) = kept.iter().find(|k| k.0 == lamp && k.1 == at) else {
                continue;
            };
            if self.active >= self.count {
                continue;
            }
            self.start(i, now);
            self.casts[i].level = level;
        }
        self.moved(true, now);
    }

    /// Something that casts changed: every layer drawn again, at once (`urgent`: a thing placed or sold, the
    /// storey) or at the rate (a moving part).
    pub fn moved(&mut self, urgent: bool, now: f64) {
        for i in 0..self.casts.len() {
            if self.casts[i].casting {
                self.draw(i, urgent, now);
            }
        }
    }

    /// Residents moved in `rooms`: those rooms' lamps' layers drawn again, at the rate.
    pub fn residents(&mut self, rooms: &HashSet<u32>, now: f64) {
        for i in 0..self.casts.len() {
            let room = self.lamps[i].map_or(0, |l| l.room);
            if self.casts[i].casting && room != 0 && rooms.contains(&room) {
                self.draw(i, false, now);
            }
        }
    }

    /// Each frame (`dt` s): which lamps cast (nearest the camera's target `tx`, `tz`), their fades, redraws held back.
    pub fn frame(&mut self, dt: f64, tx: f64, tz: f64, view: &impl ShadowView, now: f64) {
        let wanted = self.choose(tx, tz, view);
        if !wanted && self.active == 0 {
            return;
        }
        // (With time held still, the benchmark's pictures, the shadows are as they settle.)
        let step = if dt > 0.0 { (dt / FADE).min(1.0) } else { 1.0 };
        // Those giving up their place first: a place is free once its lamp's shadows are out.
        for i in 0..self.casts.len() {
            if !self.casts[i].casting || self.want[i] {
                continue;
            }
            self.casts[i].level = (self.casts[i].level - step).max(0.0);
            if self.casts[i].level <= 0.0 {
                self.stop(i);
            }
        }
        for i in 0..self.casts.len() {
            if !self.want[i] {
                continue;
            }
            if !self.casts[i].casting {
                if self.active >= self.count {
                    continue;
                }
                self.start(i, now);
            }
            let c = &mut self.casts[i];
            c.level = (c.level + step).min(1.0);
            if c.pending && now - c.last >= self.interval {
                self.draw(i, true, now);
            }
        }
    }

    fn choose(&mut self, tx: f64, tz: f64, view: &impl ShadowView) -> bool {
        let storey = view.storey();
        let none = view.whole();
        for i in 0..self.casts.len() {
            self.casting[i] = self.casts[i].casting;
            self.distance[i] = f64::INFINITY;
            let Some(l) = self.lamps[i].filter(|l| !none && l.casts && l.room != 0 && l.lit) else {
                continue;
            };
            let k = view.storey_of(l.z);
            if k == storey {
                self.distance[i] = (l.x - tx).hypot(l.z - view.row_of(k) - tz);
            }
        }
        pick_casters(
            &self.distance,
            &self.casting,
            self.count,
            KEEP,
            &mut self.want,
        )
    }

    fn start(&mut self, i: usize, now: f64) {
        let c = &mut self.casts[i];
        *c = Cast {
            key: c.key,
            casting: true,
            level: 0.0,
            pending: false,
            last: now,
            now: true,
        };
        self.active += 1;
    }

    fn stop(&mut self, i: usize) {
        let c = &mut self.casts[i];
        if !c.casting {
            return;
        }
        *c = Cast {
            key: c.key,
            last: c.last,
            ..Cast::default()
        };
        self.active -= 1;
    }

    fn draw(&mut self, i: usize, urgent: bool, now: f64) {
        let c = &mut self.casts[i];
        if urgent || self.interval <= 0.0 || now - c.last >= self.interval {
            c.pending = false;
            c.last = now;
            c.now = true;
        } else {
            c.pending = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Flat;
    impl ShadowView for Flat {
        fn storey(&self) -> i32 {
            0
        }
        fn storey_of(&self, _: f64) -> i32 {
            0
        }
        fn row_of(&self, _: i32) -> f64 {
            0.0
        }
        fn whole(&self) -> bool {
            false
        }
    }

    fn lamp(x: f64, room: u32) -> Option<ShadowLamp> {
        Some(ShadowLamp {
            x,
            y: 1.5,
            z: 0.0,
            room,
            lamp: Some(room),
            casts: true,
            lit: true,
        })
    }

    #[test]
    fn the_nearest_lit_lamps_cast_fading_in_and_keep_their_place_until_another_is_clearly_nearer() {
        let mut s = LampShadows::new(3, 1, 15.0);
        s.lamps = vec![
            lamp(0.0, 1),
            lamp(4.0, 2),
            Some(ShadowLamp {
                casts: false,
                ..lamp(1.0, 3).unwrap()
            }),
        ];
        s.frame(0.2, 0.0, 0.0, &Flat, 0.0);
        assert!(s.casting(0) && !s.casting(1) && !s.casting(2));
        assert!((s.strength(0) - 0.5 * STRENGTH).abs() < 1e-12);
        assert!(s.take_redraw(0) && !s.take_redraw(0));
        // The target halfway between: the one casting keeps its place.
        s.frame(0.2, 2.1, 0.0, &Flat, 100.0);
        assert!(s.casting(0));
        // Clearly nearer the other: the first fades out, then the other takes the layer.
        s.frame(0.2, 3.9, 0.0, &Flat, 200.0);
        assert!(s.casting(0) && s.strength(0) < STRENGTH);
        s.frame(0.4, 3.9, 0.0, &Flat, 300.0);
        assert!(!s.casting(0));
        s.frame(0.2, 3.9, 0.0, &Flat, 400.0);
        assert!(s.casting(1) && s.take_redraw(1));
    }

    #[test]
    fn a_layer_is_drawn_again_for_residents_in_its_room_at_the_rate_and_at_once_for_a_thing_placed()
    {
        let mut s = LampShadows::new(1, 4, 10.0);
        s.lamps = vec![lamp(0.0, 1)];
        s.frame(0.4, 0.0, 0.0, &Flat, 0.0);
        assert!(s.take_redraw(0));
        let room = HashSet::from([1]);
        s.residents(&room, 50.0);
        assert!(!s.take_redraw(0));
        // Held back: drawn once the rate allows.
        s.frame(1.0 / 60.0, 0.0, 0.0, &Flat, 100.0);
        assert!(s.take_redraw(0));
        // Someone in another room: nothing.
        s.residents(&HashSet::from([2]), 300.0);
        assert!(!s.take_redraw(0));
        s.moved(true, 301.0);
        assert!(s.take_redraw(0));
    }
}
