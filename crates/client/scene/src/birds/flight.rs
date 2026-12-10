//! A bird in the air: where it flies to, the curve it follows and how it lands.

use super::*;

/// Turns the head towards a pose, `rate` per second (high: a snap).
pub(super) fn ease(b: &mut Bird, y: f64, p: f64, r: f64, dt: f64, rate: f64) {
    let k = f64::min(1.0, dt * rate);
    b.hy += (y - b.hy) * k;
    b.hp += (p - b.hp) * k;
    b.hr += (r - b.hr) * k;
}

/// The point `s` of the way along the flight's curve (kept in 32 bits).
pub(super) fn bezier(p: &[f32; 12], s: f64) -> [f32; 3] {
    let u = 1.0 - s;
    let a = u * u * u;
    let c = 3.0 * u * u * s;
    let e = 3.0 * u * s * s;
    let f = s * s * s;
    let g = |i: usize| p[i] as f64;
    [
        (a * g(0) + c * g(3) + e * g(6) + f * g(9)) as f32,
        (a * g(1) + c * g(4) + e * g(7) + f * g(10)) as f32,
        (a * g(2) + c * g(5) + e * g(8) + f * g(11)) as f32,
    ]
}

/// The curve's length (m), in twelve chords.
fn arc(p: &[f32; 12]) -> f64 {
    let mut length = 0.0;
    let (mut x, mut y, mut z) = (p[0] as f64, p[1] as f64, p[2] as f64);
    for k in 1..=12 {
        let at = bezier(p, k as f64 / 12.0);
        length += hypot3(at[0] as f64 - x, at[1] as f64 - y, at[2] as f64 - z);
        (x, y, z) = (at[0] as f64, at[1] as f64, at[2] as f64);
    }
    length
}

impl<V: BirdView, A: BirdAssets> Birds<V, A> {
    /// Off to somewhere else: another plant, the lawn or the roof (by species and the time of day).
    pub(super) fn fly_off(&mut self, b: &mut Bird, plant_only: bool) {
        let sp = &SPECIES[b.sp];
        let wary = b.wary_until > self.clock;
        let roll = if plant_only { 0.5 } else { self.rnd() };
        let (home, at) = (b.home as i64, b.plant);
        if !wary && !plant_only && sp.ground > 0.0 && roll < sp.ground {
            let spot = match self.lawn_spot(b, home) {
                Some(spot) => Some(spot),
                None => self.lawn_spot(b, at),
            };
            if let Some(spot) = spot {
                self.fly_down(b, spot[0], spot[1], 1.0);
                return;
            }
        }
        if !plant_only && sp.roof > 0.0 && self.roof_on && roll > 1.0 - sp.roof {
            if let Some(roof) = self.plants.iter().position(|p| p.kind == Kind::Roof) {
                if libm::hypot(self.plants[roof].x - b.x, self.plants[roof].z - b.z) < 25.0 {
                    let perch = (self.rnd() * self.plants[roof].perch_count() as f64).floor();
                    self.fly_to(b, roof as i64, perch as i64, 1.0);
                    return;
                }
            }
        }
        // Another plant nearby (mostly back home when away), not too near nor far.
        let from = self.plant_at(at).unwrap_or(&self.plants[b.home]);
        let (fx, fz) = (from.x, from.z);
        if at != home && !plant_only && self.rnd() < 0.55 {
            let perch = Self::perch_for(self.clock, b, &self.plants[b.home], &mut self.dice);
            self.fly_to(b, home, perch as i64, 1.0);
            return;
        }
        let mut pick: Option<usize> = None;
        let mut best = f64::NEG_INFINITY;
        for i in 0..self.plants.len() {
            let p = &self.plants[i];
            if i as i64 == at || p.kind == Kind::Roof {
                continue;
            }
            if p.kind == Kind::Bush && sp.height > 0.7 {
                continue;
            }
            let d = libm::hypot(p.x - fx, p.z - fz);
            if d > 30.0 {
                continue;
            }
            let h = &self.plants[b.home];
            let away = libm::hypot(p.x - h.x, p.z - h.z);
            let u = (self.dice)();
            let score = -(d - 8.0).abs() + u * 8.0 - away * 0.25;
            if score > best {
                (best, pick) = (score, Some(i));
            }
        }
        if let Some(pick) = pick {
            let perch = Self::perch_for(self.clock, b, &self.plants[pick], &mut self.dice);
            self.fly_to(b, pick as i64, perch as i64, 1.0);
        }
    }

    /// Home from the lawn (or the nearest plant to it, if home is far).
    pub(super) fn fly_home(&mut self, b: &mut Bird) {
        let home = &self.plants[b.home];
        let pick = if libm::hypot(home.x - b.x, home.z - b.z) > 10.0 {
            self.nearest_plant(b)
        } else {
            b.home
        };
        let perch = Self::perch_for(self.clock, b, &self.plants[pick], &mut self.dice);
        self.fly_to(b, pick as i64, perch as i64, 1.0);
    }

    /// Up and away from a threat at (tx, tz): the nearest plant at least 4 m from it, well up.
    pub(super) fn fly_away(&mut self, b: &mut Bird, tx: f64, tz: f64) {
        let mut pick: Option<usize> = None;
        let mut best = f64::INFINITY;
        for (i, p) in self.plants.iter().enumerate() {
            if p.kind == Kind::Roof && !self.roof_on {
                continue;
            }
            if libm::hypot(p.x - tx, p.z - tz) < 4.0 + p.radius || p.top < 1.5 {
                continue;
            }
            let d = libm::hypot(p.x - b.x, p.z - b.z) - if i == b.home { 2.0 } else { 0.0 };
            if d < best {
                (best, pick) = (d, Some(i));
            }
        }
        let pick = pick.unwrap_or(b.home);
        // The highest perch there.
        let mut perch = 0;
        for k in 0..self.plants[pick].perch_count() {
            let u = (self.dice)();
            let p = &self.plants[pick].perches;
            if p[k * 3 + 1] as f64 > p[perch * 3 + 1] as f64 - u * 0.6 {
                perch = k;
            }
        }
        self.fly_to(b, pick as i64, perch as i64, 1.15);
    }

    /// The plant nearest a bird (its home if there's none).
    pub(super) fn nearest_plant(&self, b: &Bird) -> usize {
        let mut pick = b.home;
        let mut best = f64::INFINITY;
        for (i, p) in self.plants.iter().enumerate() {
            if p.kind == Kind::Roof {
                continue;
            }
            let d = libm::hypot(p.x - b.x, p.z - b.z);
            if d < best {
                (best, pick) = (d, i);
            }
        }
        pick
    }

    /// A perch of `plant` this bird likes (by its species' height; off low perches while wary); `r` the dice.
    pub(super) fn perch_for(
        clock: f64,
        b: &Bird,
        plant: &Plant,
        r: &mut dyn FnMut() -> f64,
    ) -> usize {
        let n = plant.perch_count();
        let mut pick = 0;
        let mut best = f64::NEG_INFINITY;
        let wary = b.wary_until > clock;
        for k in 0..n {
            let h = if plant.top > 0.0 {
                (plant.perches[k * 3 + 1] as f64 - plant.y) / plant.top
            } else {
                0.0
            };
            let score = -(h - if wary { 1.0 } else { SPECIES[b.sp].height }).abs() + r() * 0.5;
            if score > best {
                (best, pick) = (score, k);
            }
        }
        pick
    }

    /// A free perch of plant `at` near `perch` (within a hop), or `perch` itself.
    pub(super) fn near_perch(&mut self, at: usize, perch: usize, b: &Bird) -> usize {
        let n = self.plants[at].perch_count();
        self.occupy(at, n, b);
        let mut pick = perch;
        let mut best = f64::INFINITY;
        for k in 0..n {
            if k == perch || self.taken[k] != 0 {
                continue;
            }
            let u = (self.dice)();
            let p = &self.plants[at].perches;
            let (px, py, pz) = (
                p[perch * 3] as f64,
                p[perch * 3 + 1] as f64,
                p[perch * 3 + 2] as f64,
            );
            let d = hypot3(
                p[k * 3] as f64 - px,
                (p[k * 3 + 1] as f64 - py) * 1.5,
                p[k * 3 + 2] as f64 - pz,
            );
            let score = d + u * 0.6;
            if d < HOP_MAX && score < best {
                (best, pick) = (score, k);
            }
        }
        pick
    }

    /// Which of plant `at`'s `n` perches another bird than `b` sits on or is flying to (1 each). (`b` is out of the
    /// list while it moves, a stand-in on no plant in its place.)
    fn occupy(&mut self, at: usize, n: usize, _b: &Bird) {
        if self.taken.len() < n {
            self.taken = vec![0; n];
        }
        self.taken[..n].fill(0);
        for o in &self.birds {
            if o.plant == at as i64 && o.state != State::Ground && o.perch >= 0 {
                self.taken[o.perch as usize] = 1;
            }
        }
    }

    /// A spot on the lawn near plant `plant`, clear of people.
    pub(super) fn lawn_spot(&mut self, b: &Bird, plant: i64) -> Option<[f64; 2]> {
        let (px, pz, radius) = {
            let p = self.plant_at(plant)?;
            (p.x, p.z, p.radius)
        };
        for _ in 0..10 {
            let a = self.rnd() * PI * 2.0;
            let r = radius + 0.6 + self.rnd() * GAIT[SPECIES[b.sp].gait].reach;
            let x = px + libm::cos(a) * r;
            let z = pz + libm::sin(a) * r;
            if self.lawn(x, z) {
                return Some([x, z]);
            }
        }
        None
    }

    /// Where a perch is now, bent with its branch by the wind (each plant's sway found once a frame).
    pub(super) fn perch_point(&self, plant: &Plant, perch: usize) -> [f32; 3] {
        if plant.swayed.get() != self.frame {
            plant.swayed.set(self.frame);
            plant
                .sway
                .set(if plant.wind_x != 0.0 || plant.wind_z != 0.0 {
                    self.view.sway(plant.x, plant.z)
                } else {
                    0.0
                });
        }
        let p = &plant.perches;
        let h = plant.heights[perch] as f64;
        let bend = plant.sway.get() * h * h;
        [
            (p[perch * 3] as f64 + bend * plant.wind_x) as f32,
            p[perch * 3 + 1],
            (p[perch * 3 + 2] as f64 + bend * plant.wind_z) as f32,
        ]
    }

    /// Sets off for `perch` of `plant` (speed: times the species' cruise); false if it can't (then it waits a moment
    /// before deciding again).
    pub(super) fn fly_to(&mut self, b: &mut Bird, plant: i64, perch: i64, speed: f64) -> bool {
        let Some(target) = self.plant_at(plant) else {
            return false;
        };
        let at = self.perch_point(target, perch as usize);
        let home = plant == b.home as i64;
        if !self.plan(
            b,
            at[0] as f64,
            at[1] as f64,
            at[2] as f64,
            speed,
            false,
            home,
        ) {
            b.retry_at = self.clock + 1.0 + self.rnd() * 1.5;
            return false;
        }
        b.plant = plant;
        b.perch = perch;
        true
    }

    /// Sets off down to the lawn at (x, z).
    pub(super) fn fly_down(&mut self, b: &mut Bird, x: f64, z: f64, speed: f64) {
        if !self.lawn(x, z) {
            return;
        }
        // (The town's ground is level, at 0.)
        if !self.plan(b, x, 0.0, z, speed, true, false) {
            return;
        }
        b.plant = -1;
        b.perch = -1;
    }

    /// The flight's curve from where the bird is to (x, y, z): out and up, then in to land, lifted over any house in the
    /// way. False (it stays) if the end is inside one.
    fn plan(
        &mut self,
        b: &mut Bird,
        x: f64,
        y: f64,
        z: f64,
        speed: f64,
        down: bool,
        home: bool,
    ) -> bool {
        let sp = &SPECIES[b.sp];
        let d = libm::hypot(x - b.x, z - b.z);
        // (Nothing further than the next garden or two, but home.)
        if d > 40.0 && !home {
            return false;
        }
        // Never to a spot inside a house (its roof ridge is on it).
        if self.top_at(x, z, 0.0, 0) > y + 0.2 {
            return false;
        }
        let hop = d < HOP_MAX && (y - b.y).abs() < 1.2;
        let (ux, uz) = if d > 1e-3 {
            ((x - b.x) / d, (z - b.z) / d)
        } else {
            (libm::sin(b.yaw), libm::cos(b.yaw))
        };
        let style = &FLIGHT[sp.flight];
        let lift0 = if hop {
            0.08 + d * 0.25
        } else {
            style.lift[0] + d * style.lift[1]
        };
        let lift1 = if hop {
            lift0
        } else {
            style.land[if down { 0 } else { 1 }]
        };
        let mut p = [0.0f32; 12];
        p[0] = b.x as f32;
        p[1] = b.y as f32;
        p[2] = b.z as f32;
        p[3] = (b.x + ux * d * 0.3) as f32;
        p[4] = (b.y + lift0) as f32;
        p[5] = (b.z + uz * d * 0.3) as f32;
        p[6] = (x - ux * d * 0.3) as f32;
        p[7] = (y + lift1) as f32;
        p[8] = (z - uz * d * 0.3) as f32;
        p[9] = x as f32;
        p[10] = y as f32;
        p[11] = z as f32;
        // Up over the houses: where the curve dips under a roof (with room to spare), both middle points rise. A house
        // it leaves or lands by (a shrub by its wall, its ridge) is kept to its walls.
        let by =
            self.houses_by(b.x, b.z, CLEAR_SIDE + 0.6) | self.houses_by(x, z, CLEAR_SIDE + 0.6);
        let mut raised = 0.0;
        for _ in 0..4 {
            let mut raise: f64 = 0.0;
            for k in 1..16 {
                let s = k as f64 / 16.0;
                let at = bezier(&p, s);
                let need = self.top_at(at[0] as f64, at[2] as f64, CLEAR_SIDE, by);
                if need <= 0.0 {
                    continue;
                }
                let w = 3.0 * s * (1.0 - s);
                if (at[1] as f64) < need + CLEAR {
                    raise = raise.max((need + CLEAR - at[1] as f64) / f64::max(0.2, w));
                }
            }
            if raise <= 0.0 {
                break;
            }
            p[4] = (p[4] as f64 + raise) as f32;
            p[7] = (p[7] as f64 + raise) as f32;
            raised += raise;
        }
        // Not straight up a wall and over: somewhere else instead (birds go round, or not at all).
        if raised > f64::max(4.0, d * 0.6) {
            return false;
        }
        b.path = p;
        let length = arc(&b.path);
        let v = (if hop { 2.2 } else { sp.speed }) * speed * if self.calm { 0.6 } else { 1.0 };
        b.dur = if hop {
            0.22 + d * 0.16
        } else {
            length / v + 0.35
        };
        b.t = 0.0;
        b.hop = hop;
        // A bound every couple of metres (bounding; a blackbird's shallower ones).
        b.bounds = if style.bound != 0.0 && !hop {
            f64::max(1.0, js::round(length / style.bound))
        } else {
            0.0
        };
        b.state = State::Fly;
        b.turn_to = f64::NAN;
        if hop {
            self.stats.hops += 1;
        } else {
            self.stats.flights += 1;
        }
        if down {
            self.stats.lawn += 1;
        } else if self.debugging && self.top_at(x, z, 0.0, 0) > 0.0 {
            self.stats.roof += 1;
        }
        b.sing_until = -1.0;
        b.preen_until = -1.0;
        true
    }

    /// In flight: along the curve, wings beating, banking, landing.
    pub(super) fn fly(&mut self, b: &mut Bird, dt: f64) {
        if dt <= 0.0 {
            return;
        }
        let sp = &SPECIES[b.sp];
        let style = &FLIGHT[sp.flight];
        b.t = b.dur.min(b.t + dt);
        let tau = b.t / b.dur;
        // Quick away, slowing to land.
        let s = 0.35 * tau + 0.65 * tau * tau * (3.0 - 2.0 * tau);
        // The end moves with its branch.
        if let Some(plant) = self.plant_at(b.plant) {
            let at = self.perch_point(plant, b.perch as usize);
            b.path[9] = at[0];
            b.path[10] = at[1];
            b.path[11] = at[2];
        }
        let at = bezier(&b.path, s);
        // (Where it was: its heading and climb.)
        let (px, py, pz) = (b.x, b.y, b.z);
        let x = at[0] as f64;
        let mut y = at[1] as f64;
        let z = at[2] as f64;
        // Bounding: rising while it flaps, falling with its wings shut.
        let mut flapping = true;
        if b.bounds > 0.0 {
            let cycle = tau * b.bounds;
            y += style.bound_amp * libm::sin(PI * tau) * libm::sin(cycle * PI * 2.0);
            flapping = libm::cos(cycle * PI * 2.0) > style.flaps_above || tau < 0.15 || tau > 0.82;
        }
        b.x = x;
        b.y = y;
        b.z = z;
        // (A check: never through a house, short of perching on its ridge.)
        if self.debugging {
            let top = self.top_at(x, z, 0.0, 0);
            if y < top - 0.3 {
                self.stats.inside += 1;
                if self.debug_inside.len() < 20 {
                    let round2 = |v: f64| js::round(v * 100.0) / 100.0;
                    self.debug_inside.push(InsideNote {
                        species: sp.id.id(),
                        at: [round2(x), round2(y), round2(z)],
                        top,
                        path: b.path.iter().map(|&v| round2(v as f64)).collect(),
                        hop: b.hop,
                    });
                }
            }
        }
        // Heading and bank from the way it goes.
        let vx = (x - px) / dt;
        let vy = (y - py) / dt;
        let vz = (z - pz) / dt;
        let vh = libm::hypot(vx, vz);
        if vh > 0.2 {
            let want = libm::atan2(vx, vz);
            let dy = turn(b.yaw, want);
            let rate = if b.hop { 18.0 } else { 7.0 };
            let step = dy * f64::min(1.0, dt * rate);
            b.yaw += step;
            b.roll = lerp(
                b.roll,
                f64::max(
                    -0.7,
                    f64::min(0.7, (-step / dt) * 0.12 * f64::min(1.0, vh / 4.0)),
                ),
                f64::min(1.0, dt * 6.0),
            );
        }
        let flare = smoothstep(0.78, 1.0, tau) * if b.hop { 0.4 } else { 1.0 };
        let climb = -libm::atan2(vy, f64::max(0.5, vh)) * 0.5;
        let level = b
            .look
            .and_then(|i| self.looks[i].as_ref())
            .map_or(0.0, |l| l.pitch);
        // Level in flight (the model sits nose-up), nose up to land.
        b.pitch = (if b.hop { level * 0.4 } else { level }) * (1.0 - flare) + climb * (1.0 - flare)
            - flare * 0.65;
        // Wings: a burst to take off, beats (or shut, bounding), held out to glide, spread wide to land.
        let hz = f64::min(15.0, sp.flap_hz * if tau < 0.15 { 1.25 } else { 1.0 });
        if b.hop {
            b.spread = if b.t < b.dur * 0.85 { 1.0 } else { 0.0 };
            b.phase += dt * PI * 2.0 * hz;
            b.flap = 0.3 + 0.8 * libm::sin(b.phase);
        } else if flare > 0.05 {
            b.spread = 1.0;
            b.phase += dt * PI * 2.0 * hz * 0.8;
            b.flap = 0.35 + 0.9 * libm::sin(b.phase) * (0.5 + 0.5 * flare);
        } else if style.glides && libm::sin(tau * b.dur * 1.6) > 0.55 && tau > 0.2 {
            // A dove's glide, wings held a little up.
            b.spread = 1.0;
            b.flap = lerp(b.flap, 0.18, f64::min(1.0, dt * 10.0));
        } else if !flapping {
            b.spread = 0.0;
            b.flap = 0.0;
        } else {
            b.spread = 1.0;
            b.phase += dt * PI * 2.0 * hz;
            b.flap = 0.15 + 0.95 * libm::sin(b.phase);
        }
        b.hy = lerp(b.hy, 0.0, f64::min(1.0, dt * 12.0));
        b.hp = lerp(b.hp, -b.pitch * 0.5, f64::min(1.0, dt * 12.0));
        b.hr = 0.0;
        b.bob = 0.0;
        b.tail = lerp(
            b.tail,
            flare * 0.5 + if flapping { 0.05 } else { -0.1 },
            f64::min(1.0, dt * 10.0),
        );
        b.puff = 1.0;
        if b.t >= b.dur {
            self.land(b);
        }
    }

    fn land(&mut self, b: &mut Bird) {
        let sp = &SPECIES[b.sp];
        b.pitch = 0.0;
        b.roll = 0.0;
        b.spread = 0.0;
        b.flap = 0.0;
        b.hp = 0.0;
        // Blackbirds raise the tail as they land; others flick it.
        b.flick_at = self.clock;
        if b.plant >= 0 {
            b.state = State::Perch;
            b.next_hop = self.clock + self.between(sp.hop);
        } else {
            b.state = State::Ground;
            b.y = 0.0;
            b.leave_at = self.clock
                + self.between(sp.ground_stay) * if b.wary_until > self.clock { 0.3 } else { 1.0 };
            b.next_step = self.clock + 0.4 + self.rnd();
            b.steps = 0.0;
            b.step_t = 0.0;
            b.step_dur = 0.0;
        }
    }
}
