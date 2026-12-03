//! The cars' CPU rules (`render/pc/cars.ts`, `vehicles.ts`) that decide what is written and what the sun's map
//! hears: a car that moves, comes or goes draws the map again when it casts into it where it is now or where it was
//! the frame before (at the fastest speed a car goes tens of metres a frame: one driving off out of the map left its
//! shadow behind); a car driving looks the ground up under its axles once a frame (its body and its contact shadow)
//! and under each wheel; a car standing is put on the ground again as soon as the land brush moves it. Its wheels
//! turn and steer by the way it went, its body tilts as it speeds up and slows down.
//!
//! The car's look, its doors, its own draw or its look's parked draw, and the snapshot's pose along its way are
//! S-08's and R-18's; this keeps the per-car state those read and write.

use std::f64::consts::PI;

/// Further than this in a frame (m) a vehicle was put there, not driven; at speed, as far as `FASTEST` m a second of
/// drive time goes in the frame.
pub const JUMP: f64 = 10.0;
pub const FASTEST: f64 = 30.0;
/// Height of the body and wheels over the ground.
pub const LIFT: f64 = 0.015;
/// How far the front wheels steer at most (rad), and how quickly they follow the way it turns (per second).
pub const STEER_MAX: f64 = 0.5;
pub const STEER_RATE: f64 = 8.0;
/// The body's tilt at most (rad), per m/s² of drive time, and how quickly it settles (per second).
pub const PITCH_MAX: f64 = 0.03;
pub const PITCH_PER_ACCEL: f64 = 0.006;
pub const PITCH_RATE: f64 = 5.0;
/// How quickly the speed the tilt goes by follows the car's (per second).
pub const SPEED_RATE: f64 = 4.0;

/// `JUMP` for a frame `real` s long, `drive` s of drive time a real second.
pub fn jump_over(real: f64, drive: f64) -> f64 {
    JUMP.max(FASTEST * drive * real)
}

/// An angle into −π..π.
pub fn wrap_angle(a: f64) -> f64 {
    let mut a = a % (PI * 2.0);
    if a > PI {
        a -= PI * 2.0;
    }
    if a < -PI {
        a += PI * 2.0;
    }
    a
}

/// Where a vehicle is (game space), its way (rad, nose along (sin, cos)), and how it is shown (0 out of town or not
/// at all, 1 parked, 2 driving).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Spot {
    pub x: f64,
    pub z: f64,
    pub yaw: f64,
    pub shown: u8,
}

/// A wheel: its side (+1: +x), where it is from the middle (m), whether it steers.
#[derive(Clone, Copy, Debug)]
pub struct Wheel {
    pub side: f64,
    pub x: f64,
    pub z: f64,
    pub front: bool,
}

/// Where a vehicle stands on the ground: under its middle (`y`) and its pitch from under its axles (rad, nose up);
/// worked out once an update (`stamp`) while it stays put.
#[derive(Clone, Copy, Debug)]
pub struct Stand {
    pub y: f64,
    pub pitch: f64,
    at: (f64, f64, f64, f64),
    stamp: u64,
}

impl Default for Stand {
    fn default() -> Stand {
        Stand {
            y: 0.0,
            pitch: 0.0,
            at: (f64::NAN, f64::NAN, f64::NAN, f64::NAN),
            stamp: u64::MAX,
        }
    }
}

/// A car's shape as the rules read it: its wheel radius, wheelbase and wheels.
#[derive(Clone, Copy, Debug)]
pub struct Shape {
    pub wheel_r: f64,
    pub wheel_base: f64,
    pub wheels: [Wheel; 4],
}

/// One car's state.
#[derive(Clone, Debug)]
pub struct Car {
    pub shape: Shape,
    /// Where it is this frame, and where it was the frame before.
    pub at: Spot,
    pub last: Spot,
    /// Where it was drawn last frame: its shadow in the sun's map with it.
    cast_from: (f64, f64),
    pub spin: f64,
    pub steer: f64,
    pub pitch: f64,
    pub speed: f64,
    /// A door open (its own draw while it is).
    pub ajar: bool,
    /// Drawn, and by its own draw (driving, tilted, a door open) rather than its look's parked draw.
    pub drawn: bool,
    pub owned: bool,
    pub stand: Stand,
    /// Its four wheels' heights (centre) and its body's ground, as last written.
    pub wheel_y: [f64; 4],
}

impl Car {
    pub fn new(shape: Shape, x: f64, z: f64, yaw: f64) -> Car {
        let at = Spot {
            x,
            z,
            yaw,
            shown: 0,
        };
        Car {
            shape,
            at,
            last: at,
            cast_from: (x, z),
            spin: 0.0,
            steer: 0.0,
            pitch: 0.0,
            speed: 0.0,
            ajar: false,
            drawn: false,
            owned: false,
            stand: Stand::default(),
            wheel_y: [0.0; 4],
        }
    }
}

/// The ground under a point (game space), or none (0 everywhere).
pub type Ground = Box<dyn Fn(f64, f64) -> f64>;
/// Whether a vehicle at a point can cast into the sun's map (`SunShadows::reaches`), or anywhere (none).
pub type InMap = Box<dyn Fn(f64, f64) -> bool>;

pub struct Cars {
    pub cars: Vec<Car>,
    /// The cars cast sun shadows.
    shadows: bool,
    ground: Option<Ground>,
    in_map: Option<InMap>,
    stamp: u64,
    last_now: f64,
    /// A car that casts into the sun's map moved, came or went this update; a parked draw changed there too.
    pub moved: bool,
    pub still_moved: bool,
    /// The cars whose wheels and contact shadow were written this update (their rows to send up).
    pub written: Vec<usize>,
}

impl Cars {
    pub fn new(shadows: bool) -> Cars {
        Cars {
            cars: Vec::new(),
            shadows,
            ground: None,
            in_map: None,
            stamp: 0,
            last_now: 0.0,
            moved: false,
            still_moved: false,
            written: Vec::new(),
        }
    }

    pub fn set_shadow_test(&mut self, in_map: Option<InMap>) {
        self.in_map = in_map;
    }

    /// The ground they stand on; the cars standing, parked ones too, put on it again at once (the land brush).
    pub fn set_ground(&mut self, ground: Option<Ground>) {
        self.ground = ground;
        self.stamp += 1;
        self.written.clear();
        for i in 0..self.cars.len() {
            self.restate(i);
            if self.cars[i].drawn {
                self.write(i);
            }
        }
    }

    /// Each car where the snapshot puts it this frame (`spots`, a car each, the caller's pose), at `now` (ms), the
    /// game at playback `rate` and `drive_scale` s of drive time a step.
    pub fn update(&mut self, spots: &[Spot], now: f64, rate: f64, drive_scale: f64) {
        let real = ((now - self.last_now) / 1000.0).clamp(0.0, 0.1);
        let drive = rate * drive_scale;
        self.last_now = now;
        self.stamp += 1;
        self.moved = false;
        self.still_moved = false;
        self.written.clear();
        for (i, spot) in spots.iter().enumerate().take(self.cars.len()) {
            let car = &mut self.cars[i];
            car.cast_from = (car.last.x, car.last.z);
            car.at = *spot;
            let shown = car.at.shown != car.last.shown;
            car.last.shown = car.at.shown;
            let mut changed = false;
            if car.at.shown != 0 {
                let at = car.at;
                changed = at.x != car.last.x || at.z != car.last.z || at.yaw != car.last.yaw;
                // (Paused, nothing goes on settling.)
                if changed {
                    roll(car, real, drive);
                } else if rate > 0.0 {
                    changed = settle(car, real, drive);
                }
                car.last = at;
            }
            if changed && car.drawn {
                self.written.push(i);
                if self.casts_moved(i) {
                    self.moved = true;
                }
            }
            if changed || shown {
                self.restate(i);
            }
        }
        for k in 0..self.written.len() {
            self.write(self.written[k]);
        }
    }

    /// Whether car `i` moving, coming or going changes the sun's map: where it is now casts into it, or where it was.
    fn casts_moved(&self, i: usize) -> bool {
        let c = &self.cars[i];
        let reaches = |x, z| self.in_map.as_ref().is_none_or(|m| m(x, z));
        self.shadows && (reaches(c.at.x, c.at.z) || reaches(c.cast_from.0, c.cast_from.1))
    }

    /// How car `i` is drawn now (by its own draw, its look's parked draw, or not at all).
    fn restate(&mut self, i: usize) {
        let c = &self.cars[i];
        let drawn = c.at.shown != 0;
        let owned = drawn && (c.at.shown == 2 || c.pitch != 0.0 || c.ajar);
        if drawn != c.drawn || owned != c.owned {
            if drawn && !c.drawn && !self.written.contains(&i) {
                self.written.push(i);
            }
            if self.casts_moved(i) {
                self.moved = true;
                self.still_moved = true;
            }
            let c = &mut self.cars[i];
            c.drawn = drawn;
            c.owned = owned;
        }
    }

    /// Car `i` on the ground: its body's stand and its wheels' heights.
    fn write(&mut self, i: usize) {
        let stamp = self.stamp;
        let ground = self.ground.as_deref();
        let car = &mut self.cars[i];
        standing(ground, stamp, car.at, car.shape.wheel_base, &mut car.stand);
        let (s, c) = car.at.yaw.sin_cos();
        for (w, wheel) in car.shape.wheels.iter().enumerate() {
            let (wx, wz) = (
                car.at.x + wheel.x * c + wheel.z * s,
                car.at.z - wheel.x * s + wheel.z * c,
            );
            car.wheel_y[w] = car.shape.wheel_r + LIFT + ground.map_or(0.0, |g| g(wx, wz));
        }
    }
}

/// Where a vehicle at `at`, `wheel_base` m between its axles, stands (into `out`), worked out once a `stamp`.
pub fn standing(
    ground: Option<&dyn Fn(f64, f64) -> f64>,
    stamp: u64,
    at: Spot,
    wheel_base: f64,
    out: &mut Stand,
) {
    let key = (at.x, at.z, at.yaw, wheel_base);
    if out.stamp == stamp && out.at == key {
        return;
    }
    out.stamp = stamp;
    out.at = key;
    let Some(g) = ground else {
        out.y = 0.0;
        out.pitch = 0.0;
        return;
    };
    // (Its nose along (sin yaw, cos yaw).)
    let (fx, fz) = (
        at.yaw.sin() * wheel_base / 2.0,
        at.yaw.cos() * wheel_base / 2.0,
    );
    let front = g(at.x + fx, at.z + fz);
    let back = g(at.x - fx, at.z - fz);
    out.y = (front + back) / 2.0;
    out.pitch = if wheel_base > 0.0 {
        (front - back).atan2(wheel_base)
    } else {
        0.0
    };
}

/// A car moved from `last` to `at`: its wheels turn by the way it went, the front ones steer by how it turned, its
/// body tilts by how its speed changed; put there (further than `jump_over`), it stops.
pub fn roll(car: &mut Car, real: f64, drive: f64) {
    let (at, last) = (car.at, car.last);
    let (dx, dz) = (at.x - last.x, at.z - last.z);
    if dx.hypot(dz) > jump_over(real, drive) {
        car.speed = 0.0;
        return;
    }
    let along = dx * at.yaw.sin() + dz * at.yaw.cos();
    car.spin = (car.spin + along / car.shape.wheel_r) % (PI * 2.0);
    // Turning by `turn` over `along` metres: a circle the front wheels steer round (a bicycle's).
    if along.abs() > 1e-3 && real > 0.0 {
        let turn = wrap_angle(at.yaw - last.yaw);
        let goal = (turn * car.shape.wheel_base / along)
            .atan()
            .clamp(-STEER_MAX, STEER_MAX);
        car.steer += (goal - car.steer) * (1.0 - (-real * STEER_RATE).exp());
    }
    if real > 0.0 && drive > 0.0 {
        tilt(car, along / (real * drive), real, drive);
    }
}

/// A car standing still: its tilt settles, its wheels straighten once parked. Whether either changed.
pub fn settle(car: &mut Car, real: f64, drive: f64) -> bool {
    let mut changed = false;
    if car.at.shown == 1 && car.steer != 0.0 {
        car.steer = if car.steer.abs() < 0.01 {
            0.0
        } else {
            car.steer * (-real * STEER_RATE).exp()
        };
        changed = true;
    }
    if car.speed != 0.0 || car.pitch != 0.0 {
        changed |= tilt(car, 0.0, real, drive);
    }
    changed
}

/// The body's tilt for its speed now (m a second of drive time): nose up speeding up. Whether it changed.
fn tilt(car: &mut Car, speed: f64, real: f64, drive: f64) -> bool {
    if real <= 0.0 || drive <= 0.0 {
        return false;
    }
    let was = car.speed;
    car.speed += (speed - car.speed) * (1.0 - (-real * SPEED_RATE).exp());
    if car.speed.abs() < 0.01 && speed == 0.0 {
        car.speed = 0.0;
    }
    let accel = (car.speed.abs() - was.abs()) / (real * drive);
    let goal = (accel * PITCH_PER_ACCEL).clamp(-PITCH_MAX, PITCH_MAX);
    let pitch = car.pitch;
    car.pitch += (goal - car.pitch) * (1.0 - (-real * PITCH_RATE).exp());
    if car.pitch.abs() < 1e-4 && goal == 0.0 {
        car.pitch = 0.0;
    }
    car.pitch != pitch
}

#[cfg(test)]
mod tests {
    // `carShadowMap.test.ts`: `CARS[0]` (wheel radius 0.32, wheelbase 2.65, `wheelAt`'s wheels) and the layout's
    // drive scale 4, from the TS; speed 5 is past `PLAYBACK_RATE` (rate 1, as the TS's `?? 1`).
    use super::*;
    use std::cell::Cell;
    use std::rc::Rc;

    const SHAPE: Shape = Shape {
        wheel_r: 0.32,
        wheel_base: 2.65,
        wheels: [
            Wheel {
                side: 1.0,
                x: 0.902,
                z: 1.325,
                front: true,
            },
            Wheel {
                side: -1.0,
                x: -0.902,
                z: 1.325,
                front: true,
            },
            Wheel {
                side: 1.0,
                x: 0.902,
                z: -1.325,
                front: false,
            },
            Wheel {
                side: -1.0,
                x: -0.902,
                z: -1.325,
                front: false,
            },
        ],
    };
    const DRIVE: f64 = 4.0;

    fn cars(shadows: bool) -> Cars {
        let mut c = Cars::new(shadows);
        c.cars.push(Car::new(SHAPE, 10.0, 10.0, 0.0));
        c
    }

    #[test]
    fn a_car_driving_off_out_of_the_map_or_out_of_town_draws_it_again() {
        let mut c = cars(true);
        // The map's square and the reach round it: x below 40.
        c.set_shadow_test(Some(Box::new(|x, _| x < 40.0)));
        let mut now = 0.0;
        let mut step = |c: &mut Cars, x: f64, shown: u8| {
            now += 1000.0 / 60.0;
            c.update(
                &[Spot {
                    x,
                    z: 10.0,
                    yaw: PI / 2.0,
                    shown,
                }],
                now,
                1.0,
                DRIVE,
            );
            c.moved
        };
        assert!(step(&mut c, 10.0, 2));
        step(&mut c, 10.0, 2);
        // Standing (its tilt settled): nothing to draw again.
        for _ in 0..300 {
            step(&mut c, 10.0, 2);
        }
        assert!(!step(&mut c, 10.0, 2));
        // Moving within the map: drawn again.
        assert!(step(&mut c, 11.0, 2));
        // Out of it in one frame (60 m at the fastest speed): drawn again, from where it was.
        assert!(step(&mut c, 71.0, 2));
        // On out there: the map as it is.
        assert!(!step(&mut c, 73.0, 2));
        // Back in, then out of town where it stands in the map: drawn again.
        step(&mut c, 20.0, 2);
        assert!(step(&mut c, 20.0, 0));
    }

    #[test]
    fn a_car_driving_looks_the_ground_up_under_its_axles_once_a_frame_and_under_each_wheel() {
        let mut c = cars(false);
        let looks = Rc::new(Cell::new(0));
        let counted = looks.clone();
        // A slope up along x: 0.1 m a metre.
        c.set_ground(Some(Box::new(move |x, _| {
            counted.set(counted.get() + 1);
            x * 0.1
        })));
        let mut now = 0.0;
        let mut step = |c: &mut Cars, x: f64| {
            now += 1000.0 / 60.0;
            c.update(
                &[Spot {
                    x,
                    z: 10.0,
                    yaw: PI / 2.0,
                    shown: 2,
                }],
                now,
                1.0,
                DRIVE,
            );
        };
        step(&mut c, 10.0);
        step(&mut c, 10.5);
        looks.set(0);
        step(&mut c, 11.0);
        // (Two under its axles, four under its wheels: not its axles again for its contact shadow.)
        assert_eq!(looks.get(), 6);
        // Its nose along +x: the front wheels on the ground at x + half its wheelbase, each on its own.
        let half = SHAPE.wheel_base / 2.0;
        for (w, wheel) in SHAPE.wheels.iter().enumerate() {
            let y = c.cars[0].wheel_y[w] - SHAPE.wheel_r - LIFT;
            assert!((y - (11.0 + if wheel.front { half } else { -half }) * 0.1).abs() < 5e-5);
        }
    }

    #[test]
    fn a_car_parked_stands_on_the_ground_again_as_soon_as_the_land_moves_under_it() {
        let mut c = cars(false);
        c.set_ground(Some(Box::new(|_, _| 1.0)));
        for i in 0..3 {
            c.update(
                &[Spot {
                    x: 10.0,
                    z: 10.0,
                    yaw: 0.0,
                    shown: 1,
                }],
                f64::from(i) * 17.0,
                1.0,
                DRIVE,
            );
        }
        let heights = |c: &Cars| {
            (
                c.cars[0].wheel_y[0] - SHAPE.wheel_r - LIFT,
                c.cars[0].stand.y,
            )
        };
        let (wheel, body) = heights(&c);
        assert!((wheel - 1.0).abs() < 5e-5);
        assert_eq!(body, 1.0);
        // The land raised by 2 m under it: there before the next snapshot.
        c.set_ground(Some(Box::new(|_, _| 3.0)));
        let (wheel, body) = heights(&c);
        assert!((wheel - 3.0).abs() < 5e-5);
        assert_eq!(body, 3.0);
    }
}
