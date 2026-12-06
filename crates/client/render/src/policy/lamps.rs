//! The lamps' fades and what they tell (`render/pc/lamps.ts`), and the lot's glows (`lotContents.ts` `applyGlow`,
//! `animateFires`, `update`). A lamp switched off or on fades in a quarter of a second; a room's fill goes out over a
//! second or so as everyone in it falls asleep (or a windowless room empties), and its windows' glow with it, or with
//! its lamps all switched off. The fades are the whole town's (its rooms going dark, nearly every frame of the night),
//! so a change is told (`Told`: the mirrors' held reflections draw again) only when something drawn changed: the
//! viewed house's windows, the lot's shades and fires, the garden's pools, the interior lights.
//!
//! Which lamps light (the four the biggest rooms get first without clustered lamps), their light units and their
//! records are R-07's (`lamps.rs`); this keeps the levels.

use std::collections::{HashMap, HashSet};

/// Seconds over which a room's lights go out (or come back on) as its residents fall asleep (or wake).
pub const LIGHTS_OUT_FADE: f64 = 1.2;
/// Seconds a lamp takes to go off or on at its switch.
pub const LAMP_SWITCH_FADE: f64 = 0.25;

/// What an interior light lights (`RoomLight` of `shared/house.ts`, the parts the fades read): its room (0: none), its
/// lamp's object id (None: a room's fill), whether it follows a use (a hood over a hob: on whatever the hour).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LampUse {
    pub room: u32,
    pub lamp: Option<u32>,
    pub always: bool,
}

/// What the lamps change besides their own light (`LampHooks`): each says whether something drawn changed.
pub trait LampHooks {
    /// The viewed house's windows at their rooms' glow (`HouseBuilder.setWindowGlow`; rooms absent: full).
    fn set_window_glow(&mut self, glow: &HashMap<u32, f64>) -> bool;
    /// The lot's shades and fires at `light` (`Glows::apply`).
    fn apply_glow(&mut self, light: &GlowLight) -> bool;
    /// The garden's pools again.
    fn pools(&mut self) -> bool;
}

/// How lamps and rooms are lit now, for the glows (`GlowLight`).
pub struct GlowLight<'a> {
    /// How far the shades glow (0 by day .. 1 at night).
    pub level: f64,
    /// Where no daylight comes, a lamp's glass as bright to the eye as at night: the night's exposure over now's.
    pub dark: f64,
    lamps: &'a Lamps,
}

impl GlowLight<'_> {
    /// A lamp's level as it fades on or off (1: on).
    pub fn lamp_on(&self, id: u32) -> f64 {
        self.lamps.lamp_on(Some(id))
    }
    /// A room's lights as they go out (1: on).
    pub fn room_on(&self, room: u32) -> f64 {
        self.lamps.window_glow.get(&room).copied().unwrap_or(1.0)
    }
    /// A room no daylight comes into (the basement in view, or a room without windows).
    pub fn dimmed(&self, room: u32) -> bool {
        (self.lamps.storey < 0 && !self.lamps.town) || self.lamps.dimmed.contains(&room)
    }
}

/// Who is in which room this frame (`PlayCanvasRenderer.findDarkRooms`): `dark` the rooms where everyone is asleep,
/// `awake` those with someone awake (a baby doesn't count). `people`: each resident at home, (x, z in lot rows,
/// asleep, a baby); `rooms` the lot's (`width` by `depth`, row by row).
pub fn rooms_seen(
    people: impl IntoIterator<Item = (f64, f64, bool, bool)>,
    rooms: &[u16],
    (width, depth): (f64, f64),
    dark: &mut HashSet<u32>,
    awake: &mut HashSet<u32>,
) {
    dark.clear();
    awake.clear();
    for (px, pz, asleep, baby) in people {
        let (x, z) = (px.floor(), pz.floor());
        let room = if x >= 0.0 && z >= 0.0 && x < width && z < depth {
            rooms.get((z * width + x) as usize).copied().unwrap_or(0)
        } else {
            0
        };
        if room == 0 {
            continue;
        }
        if asleep {
            dark.insert(u32::from(room));
        } else if !baby {
            awake.insert(u32::from(room));
        }
    }
    dark.retain(|r| !awake.contains(r));
}

/// Which neighbours' houses (`boxes`, bucketed in `grid`) have someone up in them (`findDarkRooms`' `neighboursUp`): `people`
/// as `rooms_seen`'s; one asleep or a baby doesn't count. `ground_z`: a lot row back to the ground storey's (upstairs is a
/// storey's own rows).
pub fn houses_up(
    people: &[(f64, f64, bool, bool)],
    boxes: &[client_scene::box_grid::Box],
    grid: &client_scene::box_grid::BoxGrid,
    ground_z: impl Fn(f64) -> f64,
) -> Vec<bool> {
    let mut up = vec![false; boxes.len()];
    for &(px, pz, asleep, baby) in people {
        if asleep || baby {
            continue;
        }
        if let Ok(h) = usize::try_from(grid.find(boxes, px, ground_z(pz))) {
            up[h] = true;
        }
    }
    up
}

/// What a fade changed: the interior lights need setting again (`lights`), and whether a drawn change is to be told.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Told {
    pub lights: bool,
    pub told: bool,
}

#[derive(Default)]
pub struct Lamps {
    /// The interior lights' uses and how far on each is (1 on, 0 out).
    pub lights: Vec<(Option<LampUse>, f64)>,
    /// The lot's lamps (not those that follow a use).
    lot_lamps: Vec<LampUse>,
    /// The lamps switched off, and since when nothing fades.
    lamps_off: Option<HashSet<u32>>,
    settled: bool,
    lamp_fade: HashMap<u32, f64>,
    unlit_rooms: HashSet<u32>,
    window_glow: HashMap<u32, f64>,
    dimmed: HashSet<u32>,
    dark: HashSet<u32>,
    awake: HashSet<u32>,
    /// The time of day's lamp level and exposure, and the night's exposure.
    pub lamps_level: f64,
    pub exposure: f64,
    pub night_exposure: f64,
    /// The storey in view (-1: the basement), and the menus' town shown.
    pub storey: i32,
    pub town: bool,
}

impl Lamps {
    pub fn new(night_exposure: f64) -> Lamps {
        Lamps {
            settled: true,
            exposure: 1.0,
            night_exposure,
            ..Lamps::default()
        }
    }

    /// How far lamp `id` is on (1 on, 0 off, between while it fades; a light without a switch: 1).
    pub fn lamp_on(&self, id: Option<u32>) -> f64 {
        id.map_or(1.0, |id| {
            self.lamp_fade.get(&id).copied().unwrap_or(
                if self.lamps_off.as_ref().is_some_and(|o| o.contains(&id)) {
                    0.0
                } else {
                    1.0
                },
            )
        })
    }

    /// A room's windows' glow (1: full).
    pub fn window_glow(&self, room: u32) -> f64 {
        self.window_glow.get(&room).copied().unwrap_or(1.0)
    }

    /// The rooms without windows on the storey in view: their lights are on by day too.
    pub fn set_dimmed(&mut self, rooms: HashSet<u32>) {
        self.dimmed = rooms;
    }

    /// The lights' uses, in the order the interior lights take them (`place`'s sort is R-07's).
    pub fn place(&mut self, uses: Vec<Option<LampUse>>) {
        self.lot_lamps = uses
            .iter()
            .flatten()
            .filter(|u| u.lamp.is_some() && !u.always)
            .copied()
            .collect();
        self.find_unlit_rooms();
        self.lights = uses
            .into_iter()
            .map(|u| {
                let on = match u {
                    Some(u) if u.lamp.is_some() => self.lamp_on(u.lamp),
                    Some(u) if self.fill_out(u.room) => 0.0,
                    _ => 1.0,
                };
                (u, on)
            })
            .collect();
    }

    /// Lamps switched off: those switched since the last fade out or in (the first time, as they are).
    pub fn set_lamps_off(&mut self, off: HashSet<u32>) {
        let first = self.lamps_off.is_none();
        for id in &off {
            self.lamp_fade
                .entry(*id)
                .or_insert(if first { 0.0 } else { 1.0 });
        }
        self.lamps_off = Some(off);
        self.settled = false;
        self.find_unlit_rooms();
    }

    /// The time of day's lamp level and exposure: the lights and the glows again (always told: the lights changed).
    pub fn apply_lighting(
        &mut self,
        lamps: f64,
        exposure: f64,
        hooks: &mut impl LampHooks,
    ) -> Told {
        self.lamps_level = lamps;
        self.exposure = exposure.max(1e-3);
        self.apply_glow(false, hooks);
        Told {
            lights: true,
            told: true,
        }
    }

    /// The fades of a frame (`dt` s): `dark`, `awake`: the rooms where everyone is asleep, and those with someone awake.
    pub fn frame(
        &mut self,
        dt: f64,
        dark: &HashSet<u32>,
        awake: &HashSet<u32>,
        hooks: &mut impl LampHooks,
    ) -> Told {
        self.dark.clone_from(dark);
        self.awake.clone_from(awake);
        let switched = self.fade_lamps(dt);
        let lit = self.lamps_level > 0.0 || self.storey < 0 || !self.dimmed.is_empty();
        let mut out = Told::default();
        if self.fade_room_lights(dt) && lit {
            out = Told {
                lights: true,
                told: true,
            };
        }
        if (self.fade_window_glow(dt) || switched) && lit {
            let windows = hooks.set_window_glow(&self.window_glow);
            out.told |= self.apply_glow(windows, hooks);
        }
        out
    }

    /// How far the shades' glow and the garden's pools are up: from dusk as the lamps come up, none in town.
    pub fn glow_level(&self) -> f64 {
        if self.town {
            0.0
        } else {
            ((self.lamps_level - 0.35) / 0.5).clamp(0.0, 1.0)
        }
    }

    /// The shades' glow and the garden's pools; `windows`: the house's windows changed. Whether to tell.
    fn apply_glow(&mut self, windows: bool, hooks: &mut impl LampHooks) -> bool {
        let light = GlowLight {
            level: self.glow_level(),
            dark: self.night_exposure / self.exposure,
            lamps: self,
        };
        let shades = hooks.apply_glow(&light);
        hooks.pools() || shades || windows
    }

    fn fill_out(&self, room: u32) -> bool {
        self.dark.contains(&room) || (self.dimmed.contains(&room) && !self.awake.contains(&room))
    }

    fn find_unlit_rooms(&mut self) {
        let off = |id: u32| self.lamps_off.as_ref().is_some_and(|o| o.contains(&id));
        let lit: HashSet<u32> = self
            .lot_lamps
            .iter()
            .filter(|u| !u.lamp.is_some_and(off))
            .map(|u| u.room)
            .collect();
        self.unlit_rooms = self
            .lot_lamps
            .iter()
            .filter(|u| u.room != 0 && u.lamp.is_some_and(off) && !lit.contains(&u.room))
            .map(|u| u.room)
            .collect();
    }

    fn fade_lamps(&mut self, dt: f64) -> bool {
        if self.settled {
            return false;
        }
        let step = (dt / LAMP_SWITCH_FADE).min(1.0);
        let off = self.lamps_off.as_ref();
        let mut changed = false;
        self.lamp_fade.retain(|id, on| {
            let target = if off.is_some_and(|o| o.contains(id)) {
                0.0
            } else {
                1.0
            };
            if *on == target && target == 0.0 {
                return true;
            }
            *on = ease(*on, target, step);
            changed = true;
            *on != 1.0
        });
        self.settled = !changed;
        changed
    }

    fn fade_room_lights(&mut self, dt: f64) -> bool {
        let step = (dt / LIGHTS_OUT_FADE).min(1.0);
        let mut changed = false;
        for i in 0..self.lights.len() {
            let (use_, on) = self.lights[i];
            let next = match use_ {
                Some(u) if u.lamp.is_some() => self.lamp_on(u.lamp),
                _ => ease(
                    on,
                    if use_.is_some_and(|u| self.fill_out(u.room)) {
                        0.0
                    } else {
                        1.0
                    },
                    step,
                ),
            };
            changed |= next != on;
            self.lights[i].1 = next;
        }
        changed
    }

    fn fade_window_glow(&mut self, dt: f64) -> bool {
        let step = (dt / LIGHTS_OUT_FADE).min(1.0);
        for room in self.dark.iter().chain(&self.unlit_rooms) {
            self.window_glow.entry(*room).or_insert(1.0);
        }
        let (dark, unlit) = (&self.dark, &self.unlit_rooms);
        let mut changed = false;
        self.window_glow.retain(|room, on| {
            let target = if dark.contains(room) || unlit.contains(room) {
                0.0
            } else {
                1.0
            };
            if *on == target && target == 0.0 {
                return true;
            }
            *on = ease(*on, target, step);
            changed = true;
            *on != 1.0
        });
        changed
    }
}

/// `on` a `step` towards `target`.
fn ease(on: f64, target: f64, step: f64) -> f64 {
    if target > on {
        target.min(on + step)
    } else {
        target.max(on - step)
    }
}

/// A fire's flicker at `seconds`, about 0.86..1, each fire's own (its id shifts the waves apart).
pub fn fire_flicker(id: u32, seconds: f64) -> f64 {
    let id = f64::from(id);
    let breath = 0.5 * (seconds * 2.1 + id * 1.7).sin();
    let flutter = 0.3 * (seconds * 7.7 + id * 2.9).sin();
    let crackle = 0.2 * (seconds * 17.3 + id * 4.1).sin();
    0.93 + 0.07 * (breath + flutter + crackle)
}

/// What glows of one model (its shades, a screen, a fire's flames): each copy's room, lamp (None: by its room) and
/// object, and its brightness and gain (`colors`: r, g, b the level, a the gain), as the GPU has them.
#[derive(Clone, Debug, Default)]
pub struct Glow {
    pub rooms: Vec<u32>,
    pub lamps: Vec<Option<u32>>,
    pub ids: Vec<u32>,
    pub screen: bool,
    /// A light fitting's glass: lit `LAMP_GLASS` times as bright.
    pub glass: bool,
    /// A fire's flames: each copy's base brightness, which the flicker wavers about.
    pub base: Option<Vec<f32>>,
    pub colors: Vec<f32>,
    /// Drawn (anything lit), and its colours written since the renderer last sent them up.
    pub enabled: bool,
    pub dirty: bool,
}

impl Glow {
    /// Copy `i` at brightness `f` times `gain`; whether that changed it (compared as stored: as f32).
    fn set(&mut self, i: usize, f: f64, gain: f64) -> bool {
        let (f, gain) = (f as f32, gain as f32);
        let c = &mut self.colors[i * 4..i * 4 + 4];
        if c[0] == f && c[3] == gain {
            return false;
        }
        c.copy_from_slice(&[f, f, f, gain]);
        self.dirty = true;
        true
    }
}

/// The lot's glows and their flicker clock (`LotContents`' glow part).
#[derive(Default)]
pub struct Glows {
    pub glows: Vec<Glow>,
    /// The screens and fires' flicker clock (ms), on only while the game runs; the frame time it last moved at.
    flicker_time: f64,
    flicker_at: f64,
    /// The objects residents use this frame (screens are lit by it), and the last glow level.
    pub screen_on: HashSet<u32>,
    level: f64,
    pub reduced_motion: bool,
}

impl Glows {
    /// The shades' and fires' glow at `light`: each copy as bright as its lamp or its room's lights at the lamps'
    /// level; a glow with nothing lit isn't drawn. Whether a glow changed.
    pub fn apply(&mut self, light: &GlowLight) -> bool {
        self.level = light.level;
        let mut any = false;
        for g in 0..self.glows.len() {
            if self.glows[g].screen {
                any |= self.write_screen(g);
                continue;
            }
            let g = &mut self.glows[g];
            let (mut lit, mut changed) = (false, false);
            for i in 0..g.rooms.len() {
                let room = g.rooms[i];
                let on = match g.lamps[i] {
                    Some(lamp) => light.lamp_on(lamp),
                    None if room != 0 => light.room_on(room),
                    None => 1.0,
                };
                let dark = room != 0 && light.dimmed(room);
                let f = if dark { 1.0 } else { light.level } * on;
                lit |= f > 0.0;
                if let Some(base) = &mut g.base {
                    // A fire: the flicker wavers its colour about the base, so only the base changing is a change.
                    if base[i] == f as f32 {
                        continue;
                    }
                    base[i] = f as f32;
                }
                let gain = if g.glass {
                    crate::units::LAMP_GLASS * if dark { light.dark } else { 1.0 }
                } else {
                    1.0
                };
                changed |= g.set(i, f, gain);
            }
            any |= changed || g.enabled != lit;
            g.enabled = lit;
        }
        any
    }

    /// Screens are lit only while a resident uses them, and flicker a little while they run.
    fn write_screen(&mut self, g: usize) -> bool {
        let t = self.flicker_time / 1000.0;
        let level = self.level;
        let glow = &mut self.glows[g];
        let (mut changed, mut on) = (false, false);
        for i in 0..glow.ids.len() {
            let id = glow.ids[i];
            let mut f = 0.0;
            if self.screen_on.contains(&id) {
                on = true;
                let idf = f64::from(id);
                let flicker = if self.reduced_motion {
                    1.0
                } else {
                    0.9 + 0.1
                        * (0.5 + 0.5 * (t * 17.3 + idf * 1.7).sin())
                        * (0.6 + 0.4 * (t * 41.1 + idf * 2.3).sin())
                };
                f = (0.55 + 0.45 * level) * flicker;
            }
            changed |= glow.set(i, f, 1.0);
        }
        if glow.enabled == on {
            return changed;
        }
        glow.enabled = on;
        true
    }

    /// Fires flicker about their base while their flames sway (`burning`: near the camera, not on Low, not with
    /// Reduce motion), else hold steady. Whether a glow changed.
    pub fn animate_fires(&mut self, burning: impl Fn(u32) -> bool) -> bool {
        let t = self.flicker_time / 1000.0;
        let mut any = false;
        for g in &mut self.glows {
            let Some(n) = g.base.as_ref().map(Vec::len) else {
                continue;
            };
            for i in 0..n {
                let b = f64::from(g.base.as_ref().map_or(0.0, |b| b[i]));
                let id = g.ids[i];
                let f = if b > 0.0 && burning(id) {
                    b * fire_flicker(id, t)
                } else {
                    b
                };
                any |= g.set(i, f, 1.0);
            }
        }
        any
    }

    /// The game's frame at `now` (ms), at playback `rate` (0: paused, the flicker holds): the screens (`screen_on`
    /// set by the caller) and the fires. Whether a glow changed (the mirrors show them).
    pub fn update(&mut self, now: f64, rate: f64, burning: impl Fn(u32) -> bool) -> bool {
        if rate > 0.0 {
            self.flicker_time += (now - self.flicker_at).max(0.0);
        }
        self.flicker_at = now;
        let mut screens = false;
        for g in 0..self.glows.len() {
            if self.glows[g].screen {
                screens |= self.write_screen(g);
            }
        }
        self.animate_fires(burning) || screens
    }
}

#[cfg(test)]
mod tests {
    // `lampChanges.test.ts`.
    use super::*;

    /// The lamps' hooks: the house's windows drawn or not, the lot's glows.
    struct Hooks {
        windows: bool,
        lot: Option<Glows>,
    }

    impl LampHooks for Hooks {
        fn set_window_glow(&mut self, _: &HashMap<u32, f64>) -> bool {
            self.windows
        }
        fn apply_glow(&mut self, light: &GlowLight) -> bool {
            self.lot.as_mut().is_some_and(|l| l.apply(light))
        }
        fn pools(&mut self) -> bool {
            false
        }
    }

    fn lamps(hooks: &mut Hooks) -> Lamps {
        let mut l = Lamps::new(1.0);
        l.apply_lighting(1.0, 1.0, hooks);
        l
    }

    /// The lot's one glow, a fire out of doors (no room, no switch).
    fn fire(enabled: bool, base: f32) -> Glows {
        Glows {
            glows: vec![Glow {
                rooms: vec![0],
                lamps: vec![None],
                ids: vec![5],
                base: Some(vec![base]),
                colors: vec![0.0; 4],
                enabled,
                ..Glow::default()
            }],
            ..Glows::default()
        }
    }

    #[test]
    fn a_room_fading_that_nothing_drawn_shows_isnt_told_one_whose_windows_are_drawn_is() {
        let mut hooks = Hooks {
            windows: false,
            lot: None,
        };
        let mut l = lamps(&mut hooks);
        // A neighbour's room (not drawn here) falls asleep: its glow fades over a second or so.
        let dark = HashSet::from([7]);
        let mut told = 0;
        for _ in 0..10 {
            told += u32::from(l.frame(1.0 / 60.0, &dark, &HashSet::new(), &mut hooks).told);
        }
        assert_eq!(told, 0);
        // The viewed house's windows change with it: told, each frame it does.
        hooks.windows = true;
        assert!(l.frame(1.0 / 60.0, &dark, &HashSet::new(), &mut hooks).told);
    }

    #[test]
    fn a_fire_burning_on_the_lot_isnt_told_while_a_room_elsewhere_fades() {
        let mut hooks = Hooks {
            windows: false,
            lot: Some(fire(false, 0.0)),
        };
        let mut l = lamps(&mut hooks);
        assert!(hooks.lot.as_ref().unwrap().glows[0].enabled);
        let dark = HashSet::from([7]);
        let mut told = 0;
        for i in 0..10 {
            let lot = hooks.lot.as_mut().unwrap();
            lot.flicker_time = f64::from(i) * 16.0;
            lot.animate_fires(|_| true);
            told += u32::from(l.frame(1.0 / 60.0, &dark, &HashSet::new(), &mut hooks).told);
        }
        assert_eq!(told, 0);
    }

    #[test]
    fn a_fires_flicker_is_told_while_the_game_runs_and_stands_still_while_paused() {
        let mut lot = fire(true, 1.0);
        lot.update(0.0, 1.0, |_| true);
        assert!(lot.update(16.0, 1.0, |_| true));
        // Paused: the flicker holds, and nothing is told (a paused frame stays held).
        lot.update(32.0, 0.0, |_| true);
        assert!(!lot.update(48.0, 0.0, |_| true));
    }

    #[test]
    fn a_lamp_switched_off_fades_out_in_a_quarter_second_and_its_room_goes_unlit() {
        let mut hooks = Hooks {
            windows: true,
            lot: None,
        };
        let mut l = lamps(&mut hooks);
        l.place(vec![Some(LampUse {
            room: 3,
            lamp: Some(9),
            always: false,
        })]);
        l.set_lamps_off(HashSet::new());
        l.set_lamps_off(HashSet::from([9]));
        assert_eq!(l.lamp_on(Some(9)), 1.0);
        let none = HashSet::new();
        let t = l.frame(0.125, &none, &none, &mut hooks);
        assert!(t.lights && t.told);
        assert_eq!(l.lamp_on(Some(9)), 0.5);
        l.frame(0.125, &none, &none, &mut hooks);
        assert_eq!(l.lights[0].1, 0.0);
        // Its room's windows go out with it, over 1.2 s.
        assert!(l.window_glow(3) < 1.0);
        for _ in 0..12 {
            l.frame(0.1, &none, &none, &mut hooks);
        }
        assert_eq!(l.window_glow(3), 0.0);
        // Settled: nothing more to tell.
        assert_eq!(l.frame(0.1, &none, &none, &mut hooks), Told::default());
    }

    #[test]
    fn rooms_seen_keeps_a_room_with_someone_awake_lit_and_a_baby_counts_for_no_one() {
        // A 4 x 2 lot: room 1 at x 0..2, room 2 at x 2..4; outdoors past it.
        let rooms = [1, 1, 2, 2, 1, 1, 2, 2];
        let (mut dark, mut awake) = (HashSet::new(), HashSet::new());
        let people = [
            (0.5, 0.5, true, false),  // asleep in room 1
            (1.5, 1.2, false, false), // awake in room 1: it stays lit
            (2.5, 0.5, true, false),  // asleep in room 2
            (3.5, 1.5, false, true),  // a baby awake in room 2: still dark
            (9.0, 0.5, false, false), // out of the lot
        ];
        rooms_seen(people, &rooms, (4.0, 2.0), &mut dark, &mut awake);
        assert_eq!(dark, HashSet::from([2]));
        assert_eq!(awake, HashSet::from([1]));
    }

    #[test]
    fn houses_up_counts_the_awake_upstairs_too_and_not_the_asleep() {
        use client_scene::box_grid::BoxGrid;
        let boxes = [
            [0.0, 0.0, 10.0, 10.0],
            [20.0, 0.0, 30.0, 10.0],
            [40.0, 0.0, 50.0, 10.0],
        ];
        let grid = BoxGrid::new(&boxes, 32.0);
        let people = [
            (5.0, 5.0, true, false),     // asleep in the first: it stays dark
            (25.0, 105.0, false, false), // awake upstairs (rows 100 on) in the second
            (45.0, 5.0, false, true),    // a baby in the third: dark
            (70.0, 5.0, false, false),   // in no house
        ];
        let up = houses_up(&people, &boxes, &grid, |z| {
            if z >= 100.0 { z - 100.0 } else { z }
        });
        assert_eq!(up, [false, true, false]);
    }
}
