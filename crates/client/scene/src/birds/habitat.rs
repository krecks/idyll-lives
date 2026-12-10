//! A habitat taken in: the plants birds perch in, the grids round them and the birds that come to live there.

use super::*;

/// The viewed house's roof ridge as the birds' perches: the roofs' highest points (`each` calls its function with every
/// roof vertex, in the world), a perch every half metre along them from end to end; and the roof's top (m), None
/// without a roof.
pub fn roof_ridge(each: impl Fn(&mut dyn FnMut(f64, f64, f64))) -> (Vec<f64>, Option<f64>) {
    let mut top = f64::NEG_INFINITY;
    each(&mut |_x, y, _z| top = top.max(y));
    if top == f64::NEG_INFINITY {
        return (Vec::new(), None);
    }
    // Its ends: the top points' extent along it (a house's ridge runs along x or z), down its middle.
    let (mut x0, mut x1, mut z0, mut z1) = (
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
    );
    each(&mut |x, y, z| {
        if y <= top - 0.03 {
            return;
        }
        x0 = x0.min(x);
        x1 = x1.max(x);
        z0 = z0.min(z);
        z1 = z1.max(z);
    });
    let (mx, mz) = ((x0 + x1) / 2.0, (z0 + z1) / 2.0);
    let (a, b) = if x1 - x0 >= z1 - z0 {
        ([x0, top, mz], [x1, top, mz])
    } else {
        ([mx, top, z0], [mx, top, z1])
    };
    let mut ridge = Vec::new();
    let n = (libm::hypot(b[0] - a[0], b[2] - a[2]) / 0.5).floor();
    // A short ridge (a hipped roof's): its ends, and the point between (in order along it, as hops along it go).
    if n < 3.0 {
        ridge.extend([
            a[0],
            a[1],
            a[2],
            (a[0] + b[0]) / 2.0,
            a[1],
            (a[2] + b[2]) / 2.0,
            b[0],
            b[1],
            b[2],
        ]);
    } else {
        let mut k = 1.0;
        while k < n {
            ridge.extend([
                a[0] + ((b[0] - a[0]) * k) / n,
                a[1],
                a[2] + ((b[2] - a[2]) * k) / n,
            ]);
            k += 1.0;
        }
    }
    (ridge, Some(f64::max(0.0, top)))
}

/// The garden things outdoors that are plants as placed (catalog trees, hedges, roses; a fiddle-leaf fig in the lounge
/// isn't a bird's).
pub fn outdoor_plants(
    world: &WorldStructure,
    content: &Content,
    assets: &dyn BirdAssets,
) -> Vec<PlantPlacement> {
    let mut plants = Vec::new();
    let gd = world.storey_depth.unwrap_or(world.depth);
    for o in &world.objects {
        if o.z >= gd {
            continue;
        }
        let (cx, cz) = client_base::storeys::object_centre(o.x, o.z, o.w, o.d, o.offset);
        let at = cz.floor() * world.width + cx.floor();
        if !(at >= 0.0 && world.rooms.get(at as usize) == Some(&0)) {
            continue;
        }
        let key = content
            .object(&o.def)
            .map_or_else(|| format!("model.{}", o.def), |d| d.model.clone());
        let Some(vary) = assets.model_vary(&key) else {
            continue;
        };
        let v = crate::model_entry::placement_variation(vary, o.x, o.z);
        plants.push(PlantPlacement {
            key,
            x: cx,
            y: o.lift.unwrap_or(0.0),
            z: cz,
            sx: v.size,
            sy: v.size,
            sz: v.size,
            yaw: (o.rot * PI) / 2.0 + (o.turn.unwrap_or(0.0) * PI) / 180.0 + v.turn,
        });
    }
    plants
}

impl<V: BirdView, A: BirdAssets> Birds<V, A> {
    /// The plants within range of the view with perches, and the roof ridge.
    pub(super) fn gather(&self, h: &BirdHabitat) -> Vec<Plant> {
        let range = self.quality.range;
        let mut plants = Vec::new();
        if let Some(view) = &h.view {
            for group in h.plants.iter() {
                for p in group {
                    let dx = f64::max(f64::max(view.x - p.x, 0.0), p.x - (view.x + view.w));
                    let dz = f64::max(f64::max(view.z - p.z, 0.0), p.z - (view.z + view.d));
                    if dx * dx + dz * dz > range * range {
                        continue;
                    }
                    if let Some(plant) = self.plant_of(p) {
                        plants.push(plant);
                    }
                }
            }
        }
        if h.ridge.len() >= 3 {
            let perches: Vec<f32> = h.ridge.iter().map(|&v| v as f32).collect();
            let n = perches.len() / 3;
            let mid = n / 2;
            plants.push(Plant {
                key: "roof".into(),
                kind: Kind::Roof,
                conifer: false,
                x: perches[mid * 3] as f64,
                y: 0.0,
                z: perches[mid * 3 + 2] as f64,
                heights: vec![0.0; n],
                top: perches[1] as f64,
                radius: 0.0,
                roosts: vec![mid],
                seed: place_hash(perches[0] as f64, perches[2] as f64, 7.0),
                wind_x: 0.0,
                wind_z: 0.0,
                sway: Cell::new(0.0),
                swayed: Cell::new(-1),
                perches,
            });
        }
        plants
    }

    /// Each plant's birds (nearest the lot first, so a smaller preset keeps the birds nearest: always the same ones),
    /// of the species `usable` says.
    pub(super) fn populate(
        &mut self,
        plants: &[Plant],
        usable: &[bool; 5],
        view: Option<&ViewRect>,
    ) -> Vec<Bird> {
        let mut old: std::collections::HashMap<String, Bird> = std::mem::take(&mut self.birds)
            .into_iter()
            .map(|b| (b.key.clone(), b))
            .collect();
        let mut birds: Vec<Bird> = Vec::new();
        let (cx, cz) = view.map_or((0.0, 0.0), |v| (v.x + v.w / 2.0, v.z + v.d / 2.0));
        let mut order: Vec<usize> = (0..plants.len())
            .filter(|&i| plants[i].kind != Kind::Roof)
            .collect();
        let far = |i: usize| (plants[i].x - cx).powi(2) + (plants[i].z - cz).powi(2);
        order.sort_by(|&a, &b| {
            (far(a) - far(b))
                .partial_cmp(&0.0)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        let count = self.quality.count;
        for i in order {
            if birds.len() as f64 >= count {
                break;
            }
            let plant = &plants[i];
            let mut r = seeded(plant.seed);
            // A big tree two or three, a small one one or two; a bush or a stretch of hedge now and then.
            let n = if plant.kind == Kind::Tree {
                if plant.top > 6.0 {
                    2.0 + (r.next() * 2.0).floor()
                } else {
                    1.0 + (r.next() * 2.0).floor()
                }
            } else if r.next() < (if plant.top > 1.2 { 0.25 } else { 0.12 }) {
                1.0
            } else {
                0.0
            };
            let mut roosting = 0;
            let mut roost_of = || {
                let k = plant.roosts[roosting % plant.roosts.len()];
                roosting += 1;
                k
            };
            let mut k = 0.0;
            while k < n && (birds.len() as f64) < count {
                let roll = r.next();
                let Some(sp) = self.pick_species(plant, roll, usable) else {
                    break;
                };
                let key = format!(
                    "{},{},{}",
                    js::number_to_string(js::round(plant.x * 10.0)),
                    js::number_to_string(js::round(plant.z * 10.0)),
                    js::number_to_string(k)
                );
                let prior = old.remove(&key);
                let roost_perch = roost_of();
                let first = self.make_bird(prior, key.clone(), sp, i, plants, roost_perch);
                birds.push(first);
                let first_at = birds.len() - 1;
                if SPECIES[sp].pair && (birds.len() as f64) < count {
                    let mate_key = format!("{key}m");
                    let prior = old.remove(&mate_key);
                    let roost_perch = roost_of();
                    let mut mate = self.make_bird(prior, mate_key, sp, i, plants, roost_perch);
                    mate.partner = Some(first_at);
                    mate.follower = true;
                    birds.push(mate);
                    birds[first_at].partner = Some(birds.len() - 1);
                }
                k += 1.0;
            }
        }
        birds
    }

    /// Each species' buffers, sized to its birds, and each bird's slot in them (written whole next frame).
    pub(super) fn assign_slots(&mut self, usable: &[bool; 5]) {
        let mut in_use = Vec::new();
        for si in 0..SPECIES.len() {
            let drawn = usable[si];
            let mut slot = 0;
            for b in self.birds.iter_mut() {
                if b.sp != si {
                    continue;
                }
                b.look = drawn.then_some(si);
                b.slot = slot;
                slot += 1;
                // (Its slot may have held another bird, its wings spread: every part written anew.)
                b.drawn.fill(f32::NAN);
            }
            if drawn {
                in_use.push(si);
                self.size(si, slot);
            }
        }
        // Species no longer about.
        for si in std::mem::take(&mut self.in_use) {
            if !in_use.contains(&si) {
                self.size(si, 0);
            }
        }
        self.in_use = in_use;
    }

    /// The town's lawn mask per ground tile (the landscape's lawn, less the patios and round the houses), and the houses as boxes.
    pub(super) fn grids(&mut self, h: &BirdHabitat) {
        let world = &*h.world;
        let w = world.width as usize;
        let d = ground_depth(world) as usize;
        self.width = w;
        self.depth = d;
        let mut blocked = vec![0u8; w * d];
        // Where no lawn grows (paved, fields, indoors, under furniture, the patios).
        let bare = self.bare.bare_tiles(world, None);
        for (i, &b) in bare.iter().enumerate().take(w * d) {
            if b != 0 {
                blocked[i] = 1;
            }
        }
        let mut fill = |x0: f64, z0: f64, x1: f64, z1: f64| {
            let mut z = f64::max(0.0, z0.floor());
            while z < f64::min(d as f64, z1.ceil()) {
                let mut x = f64::max(0.0, x0.floor());
                while x < f64::min(w as f64, x1.ceil()) {
                    blocked[z as usize * w + x as usize] = 1;
                    x += 1.0;
                }
                z += 1.0;
            }
        };
        // Houses: their walls up to their roofs' tops (the viewed one's roof as built, if known).
        let mut boxes: Vec<f64> = Vec::new();
        for p in &world.plots {
            let Some([x0, z0, x1, z1]) = p.house else {
                continue;
            };
            let viewed = h.view.as_ref().is_some_and(|v| p.x == v.x && p.z == v.z);
            let top = match h.roof_top {
                Some(top) if viewed => top,
                _ => (h.house_top)(p),
            };
            boxes.extend([x0, z0, x1, z1, top]);
            fill(x0 - 0.3, z0 - 0.3, x1 + 0.3, z1 + 0.3);
        }
        // The viewed house as it is now (rooms built past its box).
        if let Some(view) = &h.view {
            let (mut x0, mut z0, mut x1, mut z1) = (
                f64::INFINITY,
                f64::INFINITY,
                f64::NEG_INFINITY,
                f64::NEG_INFINITY,
            );
            let mut z = view.z;
            while z < f64::min(d as f64, view.z + view.d) {
                let mut x = view.x;
                while x < f64::min(w as f64, view.x + view.w) {
                    // (An index past the rooms is a room, as `undefined !== 0`.)
                    let at = z * w as f64 + x;
                    if !(at >= 0.0 && world.rooms.get(at as usize) == Some(&0)) {
                        (x0, z0, x1, z1) = (x0.min(x), z0.min(z), x1.max(x + 1.0), z1.max(z + 1.0));
                    }
                    x += 1.0;
                }
                z += 1.0;
            }
            if x1 > x0 {
                boxes.extend([
                    x0,
                    z0,
                    x1,
                    z1,
                    h.roof_top
                        .unwrap_or(world.storeys.unwrap_or(1.0) * WALL_HEIGHT + ROOF_RISE),
                ]);
            }
        }
        self.blocked = blocked;
        self.boxes = boxes.into_iter().map(|v| v as f32).collect();
    }

    /// Whether a bird may stand on the ground here (lawn in the town, clear of everything).
    pub(super) fn lawn(&self, x: f64, z: f64) -> bool {
        for k in 0..5 {
            // The point and four round it, a bird's reach away.
            let tx = (x + if k == 0 {
                0.0
            } else if k % 2 == 1 {
                0.18
            } else {
                -0.18
            })
            .floor();
            let tz = (z + if k == 0 {
                0.0
            } else if k < 3 {
                0.18
            } else {
                -0.18
            })
            .floor();
            if tx < 0.0
                || tz < 0.0
                || tx >= self.width as f64
                || tz >= self.depth as f64
                || self.blocked[tz as usize * self.width + tx as usize] != 0
            {
                return false;
            }
        }
        true
    }

    /// The top of the house a point is in (m; 0 in the open), its walls widened by `margin` (m) but for the houses
    /// `except` says (bit per box: one a flight starts or ends right by).
    pub(super) fn top_at(&self, x: f64, z: f64, margin: f64, except: u32) -> f64 {
        let b = &self.boxes;
        let mut top = 0.0;
        let (mut i, mut k) = (0, 0u32);
        while i < b.len() {
            let m = if except & 1u32.wrapping_shl(k) != 0 {
                0.0
            } else {
                margin
            };
            if x > b[i] as f64 - m
                && x < b[i + 2] as f64 + m
                && z > b[i + 1] as f64 - m
                && z < b[i + 3] as f64 + m
                && b[i + 4] as f64 > top
            {
                top = b[i + 4] as f64;
            }
            i += 5;
            k += 1;
        }
        top
    }

    /// The houses (bits, as `top_at`'s `except`) within `margin` of a point.
    pub(super) fn houses_by(&self, x: f64, z: f64, margin: f64) -> u32 {
        let b = &self.boxes;
        let mut bits = 0;
        let (mut i, mut k) = (0, 0u32);
        while i < b.len() && k < 31 {
            if x > b[i] as f64 - margin
                && x < b[i + 2] as f64 + margin
                && z > b[i + 1] as f64 - margin
                && z < b[i + 3] as f64 + margin
            {
                bits |= 1 << k;
            }
            i += 5;
            k += 1;
        }
        bits
    }

    /// A placed plant's perches in the world, if its model has any.
    fn plant_of(&self, p: &PlantPlacement) -> Option<Plant> {
        let entry = self.assets.plant(&p.key)?;
        if entry.perches.is_empty() || entry.fitted {
            return None;
        }
        let n = entry.perches.len();
        let mut perches = vec![0.0f32; n * 3];
        let mut heights = vec![0.0f32; n];
        let (c, s) = (libm::cos(p.yaw), libm::sin(p.yaw));
        let mut top: f64 = 0.0;
        let mut radius: f64 = 0.0;
        let mut depth = Vec::with_capacity(n);
        for (i, &[x, y, z]) in entry.perches.iter().enumerate() {
            let m = transform_point(&entry.space, x, y, z);
            let (lx, ly, lz) = (m[0] * p.sx, m[1] * p.sy, m[2] * p.sz);
            perches[i * 3] = (p.x + lx * c + lz * s) as f32;
            perches[i * 3 + 1] = (p.y + ly) as f32;
            perches[i * 3 + 2] = (p.z - lx * s + lz * c) as f32;
            // (As the shader: nothing below the model's ground bends.)
            heights[i] = f64::max(0.0, m[1]) as f32;
            top = top.max(ly);
            let out = libm::hypot(lx, lz);
            radius = radius.max(out);
            // Roost deep in the crown, well up.
            depth.push(out - ly * 0.3);
        }
        let mut roosts: Vec<usize> = (0..n).collect();
        roosts.sort_by(|&a, &b| {
            (depth[a] - depth[b])
                .partial_cmp(&0.0)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        let [wx, wz] = wind_direction(p.yaw, p.sx, p.sz);
        let tree = matches!(
            entry.habitat,
            Some(PlantHabitat::Tree | PlantHabitat::Conifer)
        );
        Some(Plant {
            key: p.key.clone(),
            kind: if tree { Kind::Tree } else { Kind::Bush },
            conifer: entry.habitat == Some(PlantHabitat::Conifer),
            x: p.x,
            y: p.y,
            z: p.z,
            perches,
            heights,
            top,
            radius,
            roosts,
            seed: place_hash(p.x, p.z, f64::from(0xb1du32)),
            wind_x: wx,
            wind_z: wz,
            sway: Cell::new(0.0),
            swayed: Cell::new(-1),
        })
    }

    fn pick_species(&self, plant: &Plant, roll: f64, usable: &[bool; 5]) -> Option<usize> {
        let h = if plant.kind == Kind::Bush {
            2
        } else if plant.conifer {
            1
        } else {
            0
        };
        let mut sum = 0.0;
        for i in 0..SPECIES.len() {
            if usable[i] {
                sum += SPECIES[i].habitat[h];
            }
        }
        let mut at = roll * sum;
        for i in 0..SPECIES.len() {
            if !usable[i] {
                continue;
            }
            at -= SPECIES[i].habitat[h];
            if at <= 0.0 {
                return Some(i);
            }
        }
        None
    }

    fn make_bird(
        &mut self,
        old: Option<Bird>,
        key: String,
        sp_i: usize,
        home: usize,
        plants: &[Plant],
        roost_perch: usize,
    ) -> Bird {
        let sp = &SPECIES[sp_i];
        let mut id: u32 = 7;
        for c in key.bytes() {
            id = id.wrapping_mul(31).wrapping_add(c as u32);
        }
        // Its own randoms (the plant's only choose how many live there, and which).
        let mut r = seeded(id as f64 / 4294967296.0);
        let size = sp.show * (0.95 + r.next() * 0.1);
        let wake = sp.wake + (r.next() - 0.5) * 0.5;
        let roost = sp.roost + (r.next() - 0.5) * 0.5;
        if let Some(mut old) = old.filter(|o| o.sp == sp_i) {
            // Carries on where it is: on the same plant if that's still there (found by where it stands), else home.
            old.home = home;
            old.roost_perch = roost_perch;
            if old.plant >= 0 || old.state == State::Fly {
                let was = self.plant_at(old.plant);
                let same = was.and_then(|was| {
                    plants.iter().position(|p| {
                        p.kind == was.kind
                            && (p.x - was.x).abs() < 0.05
                            && (p.z - was.z).abs() < 0.05
                    })
                });
                old.plant = same.unwrap_or(home) as i64;
                let last = plants[old.plant as usize].perch_count() as i64 - 1;
                old.perch = (if old.perch < 0 { 0 } else { old.perch }).min(last);
                if same.is_none() {
                    old.perch = if old.state == State::Roost {
                        roost_perch as i64
                    } else {
                        Self::perch_for(self.clock, &old, &plants[home], &mut self.dice) as i64
                    };
                }
                if old.state == State::Fly && same.is_none() {
                    old.state = State::Perch;
                }
                if old.state == State::Ground {
                    old.state = State::Perch;
                }
            } else if !self.lawn(old.x, old.z) {
                old.plant = home as i64;
                old.perch = Self::perch_for(self.clock, &old, &plants[home], &mut self.dice) as i64;
                old.state = State::Perch;
            }
            old.partner = None;
            old.follower = false;
            return old;
        }
        let plant = &plants[home];
        let yaw = r.next() * PI * 2.0;
        let next_flick = r.next() * 3.0;
        let next_preen = sp.preen[0] + r.next() * (sp.preen[1] - sp.preen[0]);
        let next_hop = sp.hop[0] + r.next() * (sp.hop[1] - sp.hop[0]);
        let next_fly = sp.fly[0] + r.next() * (sp.fly[1] - sp.fly[0]);
        let mut b = Bird {
            key,
            id,
            sp: sp_i,
            look: None,
            slot: 0,
            size,
            home,
            partner: None,
            follower: false,
            wake,
            roost,
            roost_perch,
            state: State::Perch,
            retry_at: 0.0,
            plant: home as i64,
            perch: 0,
            x: plant.x,
            y: plant.y,
            z: plant.z,
            yaw,
            turn_to: f64::NAN,
            pitch: 0.0,
            roll: 0.0,
            hy: 0.0,
            hp: 0.0,
            hr: 0.0,
            bob: 0.0,
            hy_to: 0.0,
            hp_to: 0.0,
            hr_to: 0.0,
            tail: 0.0,
            spread: 0.0,
            flap: 0.0,
            phase: 0.0,
            puff: 1.0,
            next_glance: 0.0,
            next_flick,
            next_preen,
            preen_until: -1.0,
            flick_at: -10.0,
            next_hop,
            next_fly,
            sing_until: -1.0,
            wary_until: -1.0,
            path: [0.0; 12],
            dur: 0.0,
            t: 0.0,
            bounds: 0.0,
            hop: false,
            leave_at: 0.0,
            next_step: 0.0,
            step: [0.0; 4],
            step_t: 0.0,
            step_dur: 0.0,
            steps: 0.0,
            peck: -1.0,
            fresh: true,
            drawn: [f32::NAN; pose::COUNT],
        };
        // Asleep on its roost when the game starts at night.
        let asleep = !self.awake(&b);
        b.perch = if asleep {
            roost_perch as i64
        } else {
            Self::perch_for(self.clock, &b, plant, &mut || r.next()) as i64
        };
        if asleep {
            b.state = State::Roost;
        }
        let at = self.perch_point(plant, b.perch as usize);
        (b.x, b.y, b.z) = (at[0] as f64, at[1] as f64, at[2] as f64);
        b
    }
}
