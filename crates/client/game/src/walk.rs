//! Walk mode (`game/walk.ts` `WalkMode`, and `session.ts`' `useAt` and `lost`): the player walks as one of their
//! household, seen from their own eyes. W/S go forward and back, A/D turn, Q/E step sideways, a drag looks round,
//! F uses what's under the crosshair or talks to whoever is there, Shift runs. The resident chooses nothing on their
//! own meanwhile (`Command::Hold`); each move is a `Steer` to a point just ahead of them. Off the map (in a car, at
//! work) the camera follows them, and walk mode takes up again once they're back.
//!
//! The session owns it (`Session::walk`) and the app feeds it through the session: `walk_key`, `walk_pointer`,
//! `walk_frame`. The camera is told by effects: `WalkView` puts it in the walker's head (the app answers with the
//! heading it starts at, `Walk::looked_from`) and `WalkLook` turns it.

use crate::director::Snap;
use crate::session::{Effect, Seen, Session, WalkTick};
use crate::state::GameControls;
use client_base::chunks::distance_to_rect;
use client_base::pmath;
use client_base::protocol_command::Command;
use client_logic::walk_rules::{
    AHEAD, LOOK, PITCH_MOST, STEER_MS, TURN, WalkKey, in_front, move_dir, wall_on_line, where_is,
};
use std::rc::Rc;

/// F reaches someone this far (tiles) from where the walker stands, and a thing's nearest edge this far.
pub const REACH: f64 = 2.5;
pub const ARM: f64 = 1.5;

fn walk_key(k: &str) -> Option<WalkKey> {
    Some(match k {
        "w" => WalkKey::W,
        "a" => WalkKey::A,
        "s" => WalkKey::S,
        "d" => WalkKey::D,
        "q" => WalkKey::Q,
        "e" => WalkKey::E,
        _ => return None,
    })
}

pub struct WalkMode {
    snap: Rc<Snap>,
    pub sim: Option<f64>,
    heading: f64,
    pitch: f64,
    held: Vec<WalkKey>,
    last_steer: f64,
    last_dir: Option<[f64; 2]>,
    /// The last frame's time (ms; None until the first after entering).
    last: Option<f64>,
    drag: Option<[f64; 2]>,
    /// Shift is down: steers run.
    run: bool,
    last_run: bool,
    /// A steer the simulation refused (`refused`): not sent again until the keys (`keys`) or the way change.
    blocked: Option<(String, [f64; 2])>,
    /// Off the map (in a car, at work): the camera follows them until they're back.
    away: bool,
    /// Steers sent (the cost rule's count: at most one every 150 ms while the way holds).
    pub steers: u32,
}

impl WalkMode {
    pub fn new(snap: Rc<Snap>) -> WalkMode {
        WalkMode {
            snap,
            sim: None,
            heading: 0.0,
            pitch: 0.0,
            held: Vec::new(),
            last_steer: 0.0,
            last_dir: None,
            last: None,
            drag: None,
            run: false,
            last_run: false,
            blocked: None,
            away: false,
            steers: 0,
        }
    }

    fn where_is(&self, id: f64) -> Option<(usize, f64, f64)> {
        let rows = self.snap.rows.borrow();
        if rows.is_empty() {
            return None;
        }
        where_is(&rows, &self.snap.layout, id).map(|(r, x, z)| (r, f64::from(x), f64::from(z)))
    }

    fn look(&self, out: &mut Vec<Effect>) {
        out.push(Effect::WalkLook {
            heading: self.heading,
            pitch: self.pitch,
        });
    }

    fn stop(&self, sim: f64, out: &mut Vec<Effect>) {
        if let Some((_, x, z)) = self.where_is(sim) {
            out.push(Effect::Send(Command::Steer {
                sim,
                x,
                z,
                run: false,
            }));
        }
    }

    /// The held keys and Shift, as a refused steer remembers them.
    fn keys(&self) -> String {
        let mut k: Vec<String> = self.held.iter().map(|h| format!("{h:?}")).collect();
        k.sort();
        k.concat() + if self.run { "+" } else { "" }
    }

    /// Into their eyes (as walk mode starts, and back from away): held again, the view theirs.
    fn view(&self, sim: f64, row: usize, out: &mut Vec<Effect>) {
        out.push(Effect::Send(Command::Hold { sim, on: true }));
        out.push(Effect::WalkView(Some(row)));
    }
}

impl crate::session::Walk for WalkMode {
    fn enter(&mut self, id: f64, out: &mut Vec<Effect>) -> bool {
        self.exit(out);
        let Some((row, ..)) = self.where_is(id) else {
            return false;
        };
        self.sim = Some(id);
        self.pitch = 0.0;
        self.last = None;
        self.view(id, row, out);
        true
    }

    fn looked_from(&mut self, heading: f64) {
        self.heading = heading;
    }

    fn exit(&mut self, out: &mut Vec<Effect>) {
        let Some(sim) = self.sim.take() else {
            return;
        };
        self.held.clear();
        self.drag = None;
        self.run = false;
        self.blocked = None;
        self.away = false;
        if self.last_dir.is_some() {
            self.stop(sim, out);
        }
        self.last_dir = None;
        out.push(Effect::WalkView(None));
        out.push(Effect::Send(Command::Hold { sim, on: false }));
    }

    fn facing(&self, reach: f64) -> Option<f64> {
        let me = self.sim.and_then(|s| self.where_is(s))?;
        let rows = self.snap.rows.borrow();
        let l = &self.snap.layout;
        let read = |i: f64| f64::from(rows[i as usize]);
        let mut best = None;
        let mut best_d = f64::INFINITY;
        for i in 0..read(l.header.sim_count) as usize {
            let o = l.header_len + i as f64 * l.sim_stride;
            let (id, x, z) = (read(o + l.sim.id), read(o + l.sim.x), read(o + l.sim.z));
            let d = pmath::hypot(x - me.1, z - me.2);
            if Some(id) == self.sim
                || read(o + l.sim.away) != 0.0
                || d >= best_d
                || !in_front((me.1, me.2), self.heading, x, z, reach)
            {
                continue;
            }
            best = Some(id);
            best_d = d;
        }
        best
    }

    fn key(&mut self, key: &str, down: bool, blocked: bool, shift: bool) -> bool {
        // (Shift itself, or any key with it: running is whether it's down now.)
        self.run = shift;
        let k = key.to_lowercase();
        if down && blocked {
            return false;
        }
        if k == "f" {
            return down;
        }
        if let Some(w) = walk_key(&k) {
            if down {
                if !self.held.contains(&w) {
                    self.held.push(w);
                }
            } else {
                self.held.retain(|h| *h != w);
            }
        }
        false
    }

    fn blur(&mut self) {
        self.held.clear();
        self.run = false;
    }

    fn refused(&mut self) {
        if let Some(dir) = self.last_dir {
            self.blocked = Some((self.keys(), dir));
        }
    }

    fn pointer(&mut self, down: Option<bool>, x: f64, y: f64, out: &mut Vec<Effect>) {
        match down {
            Some(true) => self.drag = Some([x, y]),
            Some(false) => self.drag = None,
            None => {
                let Some([dx, dy]) = self.drag else { return };
                self.heading -= (x - dx) * LOOK;
                self.pitch = (self.pitch - (y - dy) * LOOK).clamp(-PITCH_MOST, PITCH_MOST);
                self.drag = Some([x, y]);
                self.look(out);
            }
        }
    }

    fn tick(
        &mut self,
        now: f64,
        busy: bool,
        gone: bool,
        fits: &dyn Fn(f64, f64) -> bool,
        out: &mut Vec<Effect>,
    ) -> WalkTick {
        let Some(sim) = self.sim else {
            return WalkTick::Here;
        };
        let dt = self
            .last
            .map_or(0.0, |last| ((now - last) / 1000.0).min(0.1));
        self.last = Some(now);
        let Some((row, x, z)) = self.where_is(sim) else {
            if gone {
                return WalkTick::Lost;
            }
            if self.away {
                return WalkTick::Here;
            }
            self.away = true;
            self.last_dir = None;
            self.blocked = None;
            out.push(Effect::WalkView(None));
            return WalkTick::Away;
        };
        let back = self.away;
        if back {
            self.away = false;
            // (The camera comes back level, as `WalkView` puts it.)
            self.pitch = 0.0;
            self.view(sim, row, out);
        }
        let tick = if back { WalkTick::Back } else { WalkTick::Here };
        // (A menu, the chat or a dialog open: held keys wait, and walk again once it's closed if still down.)
        let way = if busy {
            move_dir(&[], self.heading)
        } else {
            move_dir(&self.held, self.heading)
        };
        if way.turn != 0.0 {
            self.heading -= way.turn * TURN * dt;
            self.look(out);
        }
        let Some(dir) = way.dir else {
            if self.last_dir.is_some() && self.blocked.is_none() {
                self.stop(sim, out);
            }
            self.last_dir = None;
            self.blocked = None;
            return tick;
        };
        // (Turning while walking bends the way a little each frame: a new steer only once it's bent ~8°.)
        let bent = |a: Option<[f64; 2]>| a.is_none_or(|l| l[0] * dir[0] + l[1] * dir[1] < 0.99);
        if let Some((keys, was)) = &self.blocked
            && *keys == self.keys()
            && !bent(Some(*was))
        {
            return tick;
        }
        self.blocked = None;
        if !bent(self.last_dir) && self.run == self.last_run && now - self.last_steer < STEER_MS {
            return tick;
        }
        let (x, z) = (x + dir[0] * AHEAD, z + dir[1] * AHEAD);
        if !fits(x, z) {
            return tick;
        }
        self.last_steer = now;
        self.last_dir = Some(dir);
        self.last_run = self.run;
        self.steers += 1;
        out.push(Effect::Send(Command::Steer {
            sim,
            x,
            z,
            run: self.run,
        }));
        tick
    }

    fn walking(&self) -> bool {
        self.sim.is_some() && (!self.held.is_empty() || self.last_dir.is_some())
    }
}

impl Session {
    /// Keys go to a menu, the chat or a dialog instead (`busy`): held keys wait, they don't steer.
    fn walk_busy(&self) -> bool {
        let live = &self.game.live;
        live.menu.is_some()
            || live.social_menu.is_some()
            || live.pause_menu
            || self.game.people.talk_with.is_some()
            || live.town_open
            || live.planner_open
            || live.job_board_open
            || self.app.overlay
    }

    /// A key down or up while walking (the session's `key` leaves walk mode's own to it). `typed`: with Ctrl, ⌘
    /// or Alt, a repeat, or into a text field. `shift`: Shift is down (running). `centre`: the canvas' middle (CSS
    /// px), where F uses.
    pub fn walk_key(
        &mut self,
        key: &str,
        down: bool,
        typed: bool,
        shift: bool,
        centre: [f64; 2],
        seen: &dyn Seen,
    ) {
        if self.game.people.walking.is_none() || (down && typed) {
            return;
        }
        let blocked = self.walk_busy();
        if self.walk.key(key, down, blocked, shift) {
            self.walk_use(centre[0], centre[1], seen);
        }
    }

    /// The window lost the focus: every key let go.
    pub fn walk_blur(&mut self) {
        self.walk.blur();
    }

    /// The pointer while walking: a press starts a look round (`Some(true)`), the release ends it, a move turns it.
    pub fn walk_pointer(&mut self, down: Option<bool>, x: f64, y: f64) {
        if self.game.people.walking.is_some() {
            let mut out = Vec::new();
            self.walk.pointer(down, x, y, &mut out);
            out.into_iter().for_each(|e| self.push(e));
        }
    }

    /// Each frame while walking: the held keys steer; the walker gone from the map ends walk mode. Whether it wants
    /// the next frame (a key held or a walk to stop).
    pub fn walk_frame(&mut self, now: f64) -> bool {
        if self.game.people.walking.is_none() {
            return false;
        }
        self.now = now;
        let busy = self.walk_busy();
        let world = self.world.clone();
        let fits = |x: f64, z: f64| {
            world
                .as_ref()
                .is_some_and(|w| x >= 0.0 && z >= 0.0 && x < w.width && z < w.depth)
        };
        let walker = self.game.people.walking;
        let gone = walker.is_none_or(|w| !self.game.people.player_sims().contains(&w));
        let mut out = Vec::new();
        let tick = self.walk.tick(now, busy, gone, &fits, &mut out);
        // (In a car or at work: the camera goes with them, and walk mode takes up again once they're back.)
        if tick == WalkTick::Back {
            self.follow(None);
        }
        out.into_iter().for_each(|e| self.push(e));
        match tick {
            WalkTick::Lost => {
                self.exit_walk();
                self.toast("Walk mode ended: they left.");
                return false;
            }
            WalkTick::Away => self.follow(walker),
            _ => {}
        }
        self.walk.walking()
    }

    /// F, within reach and with no wall between: whoever is under the crosshair, else the thing there (its uses),
    /// else whoever stands in front; else a word why not.
    pub fn walk_use(&mut self, x: f64, y: f64, seen: &dyn Seen) {
        let Some(walker) = self.game.people.walking else {
            return;
        };
        let Some((snap, layout)) = seen.snapshot() else {
            return;
        };
        let Some((_, mx, mz)) = where_is(snap, layout, walker) else {
            return;
        };
        let (mx, mz) = (f64::from(mx), f64::from(mz));
        let at_of =
            |id: f64| where_is(snap, layout, id).map(|(_, x, z)| (f64::from(x), f64::from(z)));
        let walled = |s: &Session, tx: f64, tz: f64| {
            wall_on_line(mx, mz, tx, tz, &|ax, az, bx, bz| {
                s.build.wall_across(ax, az, bx, bz)
            })
        };
        let aimed = self.sim_at(x, y, seen).filter(|&id| id != walker);
        let them = aimed.and_then(at_of);
        let mut far = them.is_some_and(|(tx, tz)| pmath::hypot(tx - mx, tz - mz) > REACH);
        if let (Some(sim), Some((tx, tz))) = (aimed, them)
            && !far
        {
            return self.walk_talk(walker, sim, walled(self, tx, tz), x, y);
        }
        let hit = seen.pick(x, y);
        let item = hit
            .item_id
            .and_then(|id| self.items.iter().find(|i| i.id == id))
            .map(|i| (i.id, i.x, i.z));
        if let Some((id, ix, iz)) = item {
            if pmath::hypot(ix - mx, iz - mz) <= ARM {
                let wall = walled(self, ix, iz);
                return self.walk_open(wall, |s| s.open_item_menu(id, x, y));
            }
            far = true;
        }
        let placed = hit.object_id.and_then(|id| {
            self.world
                .as_ref()?
                .objects
                .iter()
                .find(|o| o.id == id)
                .cloned()
        });
        if let Some(o) = placed {
            // (The nearest point of its footprint: a sofa or a bed is reached from any side of it.)
            let [w, d] = if o.w != 0.0 && o.d != 0.0 {
                [o.w, o.d]
            } else {
                let (a, b) = self
                    .content
                    .object(&o.def)
                    .and_then(|d| d.footprint)
                    .unwrap_or((1.0, 1.0));
                if o.rot % 2.0 == 0.0 { [a, b] } else { [b, a] }
            };
            if distance_to_rect(mx, mz, o.x, o.z, w, d) <= ARM {
                let px = mx.clamp(o.x, o.x + w - 0.01);
                let pz = mz.clamp(o.z, o.z + d - 0.01);
                let wall = walled(self, px, pz);
                return self.walk_open(wall, |s| s.open_menu(o.id, x, y));
            }
            far = true;
        }
        if let Some(sim) = self.walk.facing(REACH)
            && let Some((tx, tz)) = at_of(sim)
        {
            return self.walk_talk(walker, sim, walled(self, tx, tz), x, y);
        }
        let word = if far {
            "Too far: step closer."
        } else {
            "Nothing to use here."
        };
        self.game.toasts.say(word, self.now, 1500.0);
    }

    /// F on someone: their socials and Talk…, unless a wall is between.
    fn walk_talk(&mut self, walker: f64, sim: f64, walled: bool, x: f64, y: f64) {
        if walled {
            self.game.toasts.say("Out of reach.", self.now, 1500.0);
        } else {
            self.open_social_menu(walker, sim, x, y);
        }
    }

    /// F on a thing: its menu (`open`), unless a wall is between or there's nothing to do with it.
    fn walk_open(&mut self, walled: bool, open: impl FnOnce(&mut Session) -> bool) {
        let word = if walled {
            "Out of reach."
        } else if !open(self) {
            "Nothing to do with that here."
        } else {
            return;
        };
        self.game.toasts.say(word, self.now, 1500.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::Walk;
    use client_base::snapshot_layout::{HeaderLayout, SimLayout, SnapshotLayout};

    fn snap(rows: &[(f64, f64, f64, f64)]) -> Rc<Snap> {
        let layout = SnapshotLayout {
            header_len: 1.0,
            sim_stride: 4.0,
            header: HeaderLayout {
                sim_count: 0.0,
                ..HeaderLayout::default()
            },
            sim: SimLayout {
                id: 0.0,
                x: 1.0,
                z: 2.0,
                away: 3.0,
                ..SimLayout::default()
            },
            ..SnapshotLayout::default()
        };
        let s = Snap::new(layout);
        let mut f = vec![rows.len() as f32];
        for (id, x, z, away) in rows {
            f.extend([*id as f32, *x as f32, *z as f32, *away as f32]);
        }
        s.rows.replace(f);
        s
    }

    fn sent(out: &[Effect]) -> Vec<String> {
        out.iter().map(|e| format!("{e:?}")).collect()
    }

    #[test]
    fn walking_holds_the_resident_steers_ahead_and_stops() {
        let s = snap(&[(4.0, 5.0, 5.0, 0.0), (7.0, 6.5, 5.2, 0.0)]);
        let mut w = WalkMode::new(s.clone());
        let mut out = Vec::new();
        assert!(!w.enter(9.0, &mut out));
        assert!(w.enter(4.0, &mut out));
        assert_eq!(
            sent(&out),
            ["Send(Hold { sim: 4.0, on: true })", "WalkView(Some(0))"]
        );
        w.looked_from(0.0);
        out.clear();
        let fits = |x: f64, _: f64| x < 100.0;
        assert_eq!(w.tick(0.0, false, false, &fits, &mut out), WalkTick::Here);
        w.key("W", true, false, false);
        assert!(w.walking());
        w.tick(16.0, false, false, &fits, &mut out);
        // (Ahead along heading 0: +x by 1.2 tiles.)
        assert_eq!(
            sent(&out),
            ["Send(Steer { sim: 4.0, x: 6.2, z: 5.0, run: false })"]
        );
        // The way holds: no steer again within 150 ms; after it, one.
        w.tick(100.0, false, false, &fits, &mut out);
        assert_eq!(out.len(), 1);
        w.tick(170.0, false, false, &fits, &mut out);
        assert_eq!(out.len(), 2);
        // Shift down: a run at once, the way the same.
        w.key("Shift", true, false, true);
        w.tick(180.0, false, false, &fits, &mut out);
        assert_eq!(
            sent(&out[2..]),
            ["Send(Steer { sim: 4.0, x: 6.2, z: 5.0, run: true })"]
        );
        w.key("Shift", false, false, false);
        out.truncate(2);
        // Somebody in front within reach.
        assert_eq!(w.facing(REACH), Some(7.0));
        // A menu opens: the walker stops where they stand, the held key waits.
        w.tick(200.0, true, false, &fits, &mut out);
        assert_eq!(
            sent(&out[2..]),
            ["Send(Steer { sim: 4.0, x: 5.0, z: 5.0, run: false })"]
        );
        assert!(w.walking());
        // F uses; a key typed while blocked is not taken.
        assert!(w.key("f", true, false, false));
        assert!(!w.key("a", true, true, false));
        w.key("w", false, false, false);
        assert!(!w.walking());
        out.clear();
        w.exit(&mut out);
        assert_eq!(
            sent(&out),
            ["WalkView(None)", "Send(Hold { sim: 4.0, on: false })"]
        );
    }

    #[test]
    fn a_refused_steer_is_not_sent_again_until_the_keys_change() {
        let s = snap(&[(4.0, 5.0, 5.0, 0.0)]);
        let mut w = WalkMode::new(s.clone());
        let mut out = Vec::new();
        w.enter(4.0, &mut out);
        w.looked_from(0.0);
        out.clear();
        let fits = |_: f64, _: f64| true;
        w.key("w", true, false, false);
        w.tick(0.0, false, false, &fits, &mut out);
        assert_eq!(out.len(), 1);
        w.refused();
        w.tick(500.0, false, false, &fits, &mut out);
        assert_eq!(out.len(), 1);
        // Running is other keys: sent.
        w.key("Shift", true, false, true);
        w.tick(600.0, false, false, &fits, &mut out);
        assert_eq!(out.len(), 2);
        // Let go of a refused walk: no stop sent for it.
        w.refused();
        w.key("w", false, false, true);
        w.tick(700.0, false, false, &fits, &mut out);
        assert_eq!(out.len(), 2);
    }

    #[test]
    fn a_drag_looks_round_a_turn_key_turns_and_off_the_map_waits_or_is_lost() {
        let s = snap(&[(4.0, 5.0, 5.0, 0.0)]);
        let mut w = WalkMode::new(s.clone());
        let mut out = Vec::new();
        w.enter(4.0, &mut out);
        w.looked_from(1.0);
        out.clear();
        w.pointer(Some(true), 100.0, 100.0, &mut out);
        w.pointer(None, 110.0, 1000.0, &mut out);
        let Effect::WalkLook { heading, pitch } = out[0] else {
            panic!()
        };
        assert!((heading - 0.95).abs() < 1e-12);
        assert_eq!(pitch, -PITCH_MOST);
        w.pointer(Some(false), 0.0, 0.0, &mut out);
        w.pointer(None, 0.0, 0.0, &mut out);
        assert_eq!(out.len(), 1);
        // D turns the heading down at 120°/s; a frame's step at most 0.1 s.
        let fits = |_: f64, _: f64| true;
        w.tick(0.0, false, false, &fits, &mut out);
        w.key("d", true, false, false);
        w.tick(500.0, false, false, &fits, &mut out);
        let Some(Effect::WalkLook { heading, .. }) = out.last() else {
            panic!()
        };
        assert!((heading - (0.95 - TURN * 0.1)).abs() < 1e-12);
        // Off the map (in a car, at work): the view leaves their head once, and is back in it when they are.
        s.rows.borrow_mut()[4] = 1.0;
        out.clear();
        assert_eq!(w.tick(600.0, false, false, &fits, &mut out), WalkTick::Away);
        assert_eq!(w.tick(700.0, false, false, &fits, &mut out), WalkTick::Here);
        assert_eq!(sent(&out), ["WalkView(None)"]);
        s.rows.borrow_mut()[4] = 0.0;
        out.clear();
        assert_eq!(w.tick(800.0, false, false, &fits, &mut out), WalkTick::Back);
        assert_eq!(
            sent(&out[..2]),
            ["Send(Hold { sim: 4.0, on: true })", "WalkView(Some(0))"]
        );
        // Gone for good: lost.
        s.rows.borrow_mut()[4] = 1.0;
        assert_eq!(w.tick(900.0, false, true, &fits, &mut out), WalkTick::Lost);
    }
}
