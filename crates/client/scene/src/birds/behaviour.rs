//! What a bird decides: to feed, perch, follow its mate, flee a threat, sit, flick and forage.

use super::*;

impl<V: BirdView, A: BirdAssets> Birds<V, A> {
    pub(super) fn awake(&self, b: &Bird) -> bool {
        self.hour >= b.wake && self.hour < b.roost
    }

    pub(super) fn plant_at(&self, i: i64) -> Option<&Plant> {
        usize::try_from(i).ok().and_then(|i| self.plants.get(i))
    }

    /// Decides what a bird does next.
    pub(super) fn think(&mut self, b: &mut Bird) {
        let now = self.clock;
        if b.state == State::Roost {
            if self.awake(b) {
                b.state = State::Perch;
                // Wakes with a shake and a preen.
                b.preen_until = now + 1.5 + self.rnd() * 2.0;
                b.next_fly = now + self.between(SPECIES[b.sp].fly) * 0.5;
            }
            return;
        }
        if b.state == State::Fly || now < b.retry_at {
            return;
        }
        let (home, roost_perch) = (b.home as i64, b.roost_perch as i64);
        // Dusk: home to roost; with home out of reach, where it sits, or in the nearest plant.
        if !self.awake(b) {
            if b.state == State::Perch && b.plant == home && b.perch == roost_perch {
                b.state = State::Roost;
            } else if !self.fly_to(b, home, roost_perch, 0.8) {
                let near = self.nearest_plant(b);
                if b.state == State::Perch {
                    b.state = State::Roost;
                } else if near != b.home {
                    let perch = Self::perch_for(self.clock, b, &self.plants[near], &mut self.dice);
                    self.fly_to(b, near as i64, perch as i64, 0.8);
                }
            }
            return;
        }
        if self.scared(b) {
            return;
        }
        // Someone else on the roof ridge's perch when the roof goes: off it.
        if b.state == State::Perch
            && self.plant_at(b.plant).is_some_and(|p| p.kind == Kind::Roof)
            && !self.roof_on
        {
            let (x, z) = (b.x, b.z);
            self.fly_away(b, x, z);
            return;
        }
        if self.calm {
            // Calm: whoever's on the lawn goes home, slowly; nobody else flies about.
            if b.state == State::Ground && now >= b.leave_at {
                let perch = Self::perch_for(self.clock, b, &self.plants[b.home], &mut self.dice);
                self.fly_to(b, home, perch as i64, 0.6);
            }
            return;
        }
        if b.state == State::Ground {
            self.on_lawn(b, now);
        } else {
            self.perched(b, now);
        }
    }

    /// The partner a dove's mate follows about (not while that one's in the air).
    fn leader(&self, b: &Bird) -> Option<usize> {
        match b.partner {
            Some(p) if b.follower && self.birds[p].state != State::Fly => Some(p),
            _ => None,
        }
    }

    /// On the lawn: home when its time's up (or soon after its partner left).
    fn on_lawn(&mut self, b: &mut Bird, now: f64) {
        let mate = self.leader(b);
        // While seed is thrown close by, it stays; nearby on the lawn, it goes over to it rather than home.
        let seed = self.seed_near(b, 12.0);
        if let Some(k) = seed {
            if (self.seed[k * 3] as f64 - b.x).powi(2) + (self.seed[k * 3 + 1] as f64 - b.z).powi(2)
                < 2.5 * 2.5
            {
                b.leave_at = b.leave_at.max(now + 2.0 + self.rnd() * 4.0);
                return;
            }
        }
        if mate.is_some_and(|m| self.birds[m].state != State::Ground) {
            b.leave_at = b.leave_at.min(now + 0.5 + self.rnd());
        }
        if now < b.leave_at {
            return;
        }
        if let Some(k) = seed {
            if self.fly_to_seed(b, k) {
                return;
            }
        }
        match mate.map(|m| (self.birds[m].plant, self.birds[m].perch)) {
            Some((plant, perch)) if plant >= 0 => {
                let near = self.near_perch(plant as usize, perch as usize, b);
                self.fly_to(b, plant, near as i64, 1.0);
            }
            _ => self.fly_home(b),
        }
    }

    /// Perched: now and then off somewhere (after its partner), a hop to the next twig, a turn.
    fn perched(&mut self, b: &mut Bird, now: f64) {
        if b.sing_until > now || b.preen_until > now {
            return;
        }
        let sp = &SPECIES[b.sp];
        let mate = self.leader(b);
        if let Some(m) = mate {
            let (mplant, mstate) = (self.birds[m].plant, self.birds[m].state);
            if (mplant != b.plant || mstate == State::Ground) && b.next_fly > now + 1.5 {
                b.next_fly = now + 0.4 + self.rnd() * 1.2;
            }
        }
        // Seed thrown nearby: down to it before long, a few at a time.
        let seed = self.seed_near(b, 25.0);
        if seed.is_some() && b.next_fly > now + 8.0 {
            b.next_fly = now + 0.5 + self.rnd() * 7.0;
        }
        if now >= b.next_fly {
            b.next_fly = now + self.between(sp.fly) / (0.4 + self.busy);
            if let Some(k) = seed {
                if self.fly_to_seed(b, k) {
                    return;
                }
            }
            match mate {
                Some(m) => self.follow_mate(b, m),
                None => self.fly_off(b, false),
            }
            return;
        }
        if now < b.next_hop {
            return;
        }
        b.next_hop = now + self.between(sp.hop) / (0.5 + self.busy * 0.5);
        let plant = b.plant;
        let (last, roof) = match self.plant_at(plant) {
            Some(p) => (p.perch_count() as f64 - 1.0, p.kind == Kind::Roof),
            None => return,
        };
        if roof {
            // Along the ridge a little, or a turn.
            let step = if self.rnd() < 0.5 { -1.0 } else { 1.0 };
            let perch = f64::max(0.0, f64::min(last, b.perch as f64 + step));
            self.fly_to(b, plant, perch as i64, 1.0);
            return;
        }
        let next = self.near_perch(plant as usize, b.perch as usize, b);
        if next as i64 != b.perch {
            self.fly_to(b, plant, next as i64, 1.0);
        } else {
            // A turn on the spot, in a flick (`sit`).
            let side = if self.rnd() < 0.5 { -1.0 } else { 1.0 };
            b.turn_to = b.yaw + side * (0.6 + self.rnd() * 1.6);
        }
    }

    /// After its partner: down beside it on the lawn, or to a perch near its.
    fn follow_mate(&mut self, b: &mut Bird, m: usize) {
        let (state, x, z, plant, perch) = {
            let mate = &self.birds[m];
            (mate.state, mate.x, mate.z, mate.plant, mate.perch)
        };
        if state == State::Ground {
            let a = self.rnd() * PI * 2.0;
            let r = 0.4 + self.rnd() * 0.5;
            self.fly_down(b, x + libm::cos(a) * r, z + libm::sin(a) * r, 0.7);
        } else {
            let near = self.near_perch(plant as usize, perch as usize, b);
            self.fly_to(b, plant, near as i64, 1.0);
        }
    }

    /// The residents outdoors on the ground (not upstairs, not indoors behind the walls), once a frame.
    pub(super) fn find_threats(&mut self, f: &BirdFrame) {
        if self.threats.len() < f.resident_count * 2 {
            self.threats = vec![0.0; f.resident_count * 2];
        }
        let mut n = 0;
        for i in 0..f.resident_count {
            if f.visible[i] == 0 || self.feeding(i) {
                continue;
            }
            let hx = f.residents[i * 3] as f64;
            let hz = f.residents[i * 3 + 2] as f64;
            if f.residents[i * 3 + 1] as f64 > THREAT_HEIGHT || self.top_at(hx, hz, 0.0, 0) > 0.0 {
                continue;
            }
            self.threats[n * 2] = hx as f32;
            self.threats[n * 2 + 1] = hz as f32;
            n += 1;
        }
        self.threat_count = n;
    }

    /// Whether resident row `i` is throwing seed now (not a threat).
    fn feeding(&self, i: usize) -> bool {
        (0..self.seed_count).any(|k| self.seed[k * 3 + 2] as f64 == i as f64)
    }

    /// The seed nearest a bird within `range` m (its index in `seed`), None for none; only for the ground birds, not when wary.
    fn seed_near(&self, b: &Bird, range: f64) -> Option<usize> {
        if SPECIES[b.sp].ground <= 0.0 || b.wary_until > self.clock {
            return None;
        }
        let mut pick = None;
        let mut best = range * range;
        for k in 0..self.seed_count {
            let d = (self.seed[k * 3] as f64 - b.x).powi(2)
                + (self.seed[k * 3 + 1] as f64 - b.z).powi(2);
            if d < best {
                (best, pick) = (d, Some(k));
            }
        }
        pick
    }

    /// Down to the seed (`seed[k]`): a spot of lawn round where it lands. False if there's none.
    fn fly_to_seed(&mut self, b: &mut Bird, k: usize) -> bool {
        let sx = self.seed[k * 3] as f64;
        let sz = self.seed[k * 3 + 1] as f64;
        for _ in 0..12 {
            let a = self.rnd() * PI * 2.0;
            let r = 0.35 + self.rnd() * 1.0;
            let x = sx + libm::cos(a) * r;
            let z = sz + libm::sin(a) * r;
            if !self.lawn(x, z) {
                continue;
            }
            self.fly_down(b, x, z, 1.0);
            return b.state == State::Fly;
        }
        false
    }

    /// A resident or the camera close: up into the nearest plant away from them. True if it fled.
    fn scared(&mut self, b: &mut Bird) -> bool {
        if self.calm && b.state != State::Ground {
            return false;
        }
        let sp = &SPECIES[b.sp];
        let mut threat: Option<usize> = None;
        if b.state == State::Ground || b.y < LOW_PERCH {
            let reach = if b.state == State::Ground {
                sp.wary
            } else {
                sp.wary * 0.6
            };
            let t = &self.threats;
            for k in 0..self.threat_count {
                if (t[k * 2] as f64 - b.x).powi(2) + (t[k * 2 + 1] as f64 - b.z).powi(2)
                    < reach * reach
                {
                    threat = Some(k);
                }
            }
        }
        let c = self.eye;
        let camera = (c[0] - b.x).powi(2) + (c[1] - b.y).powi(2) + (c[2] - b.z).powi(2)
            < CAMERA_WARY * CAMERA_WARY;
        if threat.is_none() && !camera {
            return false;
        }
        if threat.is_some() {
            self.stats.scared_by += 1;
        } else {
            self.stats.scared_camera += 1;
        }
        b.wary_until = self.clock + 20.0 + self.rnd() * 40.0;
        if let Some(k) = threat {
            let (tx, tz) = (self.threats[k * 2] as f64, self.threats[k * 2 + 1] as f64);
            self.fly_away(b, tx, tz);
        } else {
            self.fly_away(b, c[0], c[2]);
        }
        true
    }

    /// Perched or roosting: on its branch as it sways, glancing, flicking, preening, singing, asleep.
    pub(super) fn sit(&mut self, b: &mut Bird, dt: f64) {
        let Some(plant) = self.plant_at(b.plant) else {
            return;
        };
        let at = self.perch_point(plant, b.perch as usize);
        b.x = at[0] as f64;
        b.y = at[1] as f64;
        b.z = at[2] as f64;
        if dt <= 0.0 {
            return;
        }
        let now = self.clock;
        let sp = &SPECIES[b.sp];
        if b.state == State::Roost {
            // Asleep: head turned back into its feathers, puffed up, still.
            ease(b, 2.5, 0.45, 0.0, dt, 3.0);
            b.puff = lerp(b.puff, 1.1, f64::min(1.0, dt * 0.5));
            b.tail = lerp(b.tail, -0.05, f64::min(1.0, dt));
            return;
        }
        b.puff = lerp(
            b.puff,
            if b.sing_until > now { 1.04 } else { 1.0 },
            f64::min(1.0, dt * 2.0),
        );
        if !b.turn_to.is_nan() {
            // Turning round on the twig: quick, with a little lift off it.
            let left = turn(b.yaw, b.turn_to);
            b.yaw += left * f64::min(1.0, dt * 16.0);
            b.y += f64::min(0.02, left.abs() * 0.012);
            if left.abs() < 0.02 {
                b.turn_to = f64::NAN;
            }
        }
        if b.sing_until > now {
            // Singing: head up, a little sway of it.
            ease(
                b,
                libm::sin(now * 3.0 + b.id as f64) * 0.25,
                -0.45,
                0.0,
                dt,
                10.0,
            );
        } else if b.preen_until > now {
            // Preening: head round to its back and wings, nibbling.
            let side = if b.id % 2 == 1 { 1.0 } else { -1.0 };
            ease(
                b,
                side * 2.2 + libm::sin(now * 17.0) * 0.12,
                0.55 + libm::sin(now * 23.0) * 0.1,
                side * 0.3,
                dt,
                8.0,
            );
        } else {
            if now >= b.next_glance {
                b.next_glance = now + self.between(sp.glance) * if self.calm { 3.0 } else { 1.0 };
                let back = self.rnd() < 0.25;
                b.hy_to = if back { 0.0 } else { (self.rnd() - 0.5) * 2.2 };
                b.hp_to = if back { 0.0 } else { (self.rnd() - 0.6) * 0.5 };
                b.hr_to = if sp.cock && self.rnd() < 0.3 {
                    (self.rnd() - 0.5) * 0.8
                } else {
                    0.0
                };
            }
            ease(
                b,
                b.hy_to,
                b.hp_to,
                b.hr_to,
                dt,
                if self.calm { 3.0 } else { sp.snap },
            );
            if now >= b.next_preen {
                b.next_preen = now + self.between(sp.preen);
                b.preen_until = now + 1.5 + self.rnd() * 2.5;
            }
        }
        self.flick(b, now);
    }

    /// The tail's flick (up fast, down slower; a blackbird holds it up longer).
    fn flick(&mut self, b: &mut Bird, now: f64) {
        let sp = &SPECIES[b.sp];
        if let Some(gap) = sp.flick {
            if !self.calm && now >= b.next_flick {
                b.next_flick = now + self.between(gap);
                b.flick_at = now;
            }
        }
        let t = now - b.flick_at;
        b.tail = if t < 0.0 || t > 2.0 {
            0.0
        } else {
            (if t < 0.05 {
                t / 0.05
            } else {
                libm::exp(-(t - 0.05) / sp.flick_hold)
            }) * sp.flick_amp
        };
    }

    /// On the lawn: hopping, running or walking about, pecking, looking up.
    pub(super) fn forage(&mut self, b: &mut Bird, dt: f64) {
        if dt <= 0.0 {
            return;
        }
        let now = self.clock;
        let sp = &SPECIES[b.sp];
        let gait = &GAIT[sp.gait];
        if b.step_t < b.step_dur {
            // A move under way.
            b.step_t = b.step_dur.min(b.step_t + dt);
            let s = b.step_t / b.step_dur;
            let st = b.step.map(|v| v as f64);
            if gait.bobs {
                // Walking at an even pace, the head thrust forward, then held still as the body catches up.
                b.x = lerp(st[0], st[2], s);
                b.z = lerp(st[1], st[3], s);
                let pace = (s * b.steps) % 1.0;
                let length = b
                    .look
                    .and_then(|i| self.looks[i].as_ref())
                    .map_or(0.0, |l| l.length);
                b.bob = (if pace < 0.4 {
                    pace / 0.4
                } else {
                    1.0 - (pace - 0.4) / 0.6
                }) * 0.075
                    * length;
                b.y = 0.0;
            } else {
                let hops = f64::max(1.0, b.steps);
                let u = s * hops;
                let k = f64::min(hops - 1.0, u.floor());
                let f = u - k;
                let e = (k + f * f * (3.0 - 2.0 * f)) / hops;
                b.x = lerp(st[0], st[2], e);
                b.z = lerp(st[1], st[3], e);
                b.y = libm::sin(PI * f) * gait.lift;
            }
            b.yaw +=
                turn(b.yaw, libm::atan2(st[2] - st[0], st[3] - st[1])) * f64::min(1.0, dt * 20.0);
            ease(b, 0.0, gait.head_pitch, 0.0, dt, 12.0);
            return;
        }
        b.bob = lerp(b.bob, 0.0, f64::min(1.0, dt * 8.0));
        if b.peck >= 0.0 {
            // Pecks: head down and up, quickly.
            b.peck += dt;
            let n = (b.peck / 0.22).floor();
            let f = (b.peck % 0.22) / 0.22;
            b.hp = if f < 0.4 {
                f / 0.4
            } else {
                1.0 - (f - 0.4) / 0.6
            };
            b.hy = lerp(b.hy, 0.0, f64::min(1.0, dt * 10.0));
            b.pitch = lerp(b.pitch, 0.2, f64::min(1.0, dt * 8.0));
            if n >= b.steps {
                b.peck = -1.0;
                b.pitch = 0.0;
            }
            return;
        }
        b.pitch = lerp(b.pitch, 0.0, f64::min(1.0, dt * 8.0));
        if now < b.next_step {
            // Looking about (a blackbird stands tall and cocks its head to listen).
            if now >= b.next_glance {
                b.next_glance = now + self.between(sp.glance) * if self.calm { 3.0 } else { 1.0 };
                b.hy_to = (self.rnd() - 0.5) * 1.6;
                b.hp_to = if gait.listens {
                    -0.25
                } else {
                    (self.rnd() - 0.6) * 0.4
                };
                b.hr_to = if gait.listens && self.rnd() < 0.5 {
                    (self.rnd() - 0.5) * 0.9
                } else {
                    0.0
                };
            }
            ease(
                b,
                b.hy_to,
                b.hp_to,
                b.hr_to,
                dt,
                if self.calm { 3.0 } else { sp.snap },
            );
            self.flick(b, now);
            return;
        }
        // Next: a peck or two, or a move (by the seed, more pecks, and moves towards it).
        let seed = self.seed_near(b, 6.0);
        let (sx, sz) = seed.map_or((0.0, 0.0), |k| {
            (self.seed[k * 3] as f64, self.seed[k * 3 + 1] as f64)
        });
        let to_seed = if seed.is_some() {
            libm::hypot(sx - b.x, sz - b.z)
        } else {
            f64::INFINITY
        };
        if self.rnd() < (if to_seed < 1.4 { 0.8 } else { gait.pecks }) {
            b.peck = 0.0;
            b.steps = 1.0 + (self.rnd() * gait.peck_max).floor();
            b.next_step = now + 0.3 + self.rnd() * 0.6;
            return;
        }
        let hops = gait.steps[0] + (self.rnd() * gait.steps[1]).floor();
        // Keep near where it came down: wander, turning back towards its tree's side as it strays.
        let (hx, hz, hr) = {
            let home = &self.plants[b.home];
            (home.x, home.z, home.radius)
        };
        let away = libm::hypot(b.x - hx, b.z - hz);
        let mut dir = b.yaw + (self.rnd() - 0.5) * 2.2;
        if away > hr + 6.0 {
            dir = libm::atan2(hx - b.x, hz - b.z) + (self.rnd() - 0.5);
        }
        if to_seed < f64::INFINITY && to_seed > 0.6 {
            dir = libm::atan2(sx - b.x, sz - b.z) + (self.rnd() - 0.5) * 0.8;
        }
        for _ in 0..6 {
            let tx = b.x + libm::sin(dir) * hops * gait.stride;
            let tz = b.z + libm::cos(dir) * hops * gait.stride;
            if self.lawn(tx, tz) {
                b.step = [b.x as f32, b.z as f32, tx as f32, tz as f32];
                b.steps = hops;
                b.step_t = 0.0;
                b.step_dur = hops * gait.pace;
                break;
            }
            dir += PI / 3.0 + self.rnd();
        }
        b.next_step = now + b.step_dur + self.between(gait.pause);
    }
}
