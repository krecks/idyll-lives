//! The household's car and garage (client-scene `cars.rs`): where a family car parks and where a garage fits.

use super::*;

/// The family cars' sizes (client-scene `CARS[..FAMILY_CARS]`: length, width), and how many paints there are.
pub const FAMILY_CAR_SIZES: [(f64, f64); 4] = [(4.4, 1.78), (4.0, 1.74), (4.6, 1.88), (4.6, 1.8)];
pub const CAR_PAINTS: usize = 10;
/// Clearance from a driveway's inner end to the car parked on it (m; sim-core `cars::PARK_GAP`).
const PARK_GAP: f64 = 0.45;

/// Where a house's car parks: its middle, which way it faces, its body and paint (indices into client-scene's
/// `CARS`, `CAR_PAINT`) and size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ParkedCar {
    pub x: f64,
    pub z: f64,
    pub yaw: f64,
    pub body: usize,
    pub paint: usize,
    pub len: f64,
    pub wid: f64,
}

/// client-scene `park_car`: the car of the house on `plot` at a driveway's inner end (`x`, `z`), the street on its
/// `front` side.
fn park_car(plot: &Rect, x: f64, z: f64, front: f64, always: bool) -> Option<ParkedCar> {
    if !always && hash(plot.x, plot.z, 20.0) >= 0.8 {
        return None;
    }
    let body = (hash(plot.x, plot.z, 21.0) * 4.0).floor() as usize % 4;
    let (len, wid) = FAMILY_CAR_SIZES[body];
    let pi = std::f64::consts::PI;
    let yaw = (if hash(plot.x, plot.z, 22.0) < 0.65 {
        if front > 0.0 { pi } else { 0.0 }
    } else if front > 0.0 {
        0.0
    } else {
        pi
    }) + (hash(plot.x, plot.z, 23.0) - 0.5) * 0.06;
    Some(ParkedCar {
        x,
        z: z + front * (PARK_GAP + len / 2.0),
        yaw,
        body,
        paint: (hash(plot.x, plot.z, 24.0) * CAR_PAINTS as f64).floor() as usize % CAR_PAINTS,
        len,
        wid,
    })
}

/// The car of the house on `plot` with the driveway `drive` (both on the town; its street on side `facing`), on the
/// town, as the street draws it (client-scene `house_car`). `always`: a car even where the street leaves none.
pub fn house_car(plot: &Rect, facing: Facing, drive: &Rect, always: bool) -> Option<ParkedCar> {
    let turned = (facing as u8) % 2 == 1;
    let laid = |r: &Rect| {
        if turned {
            rect(r.z, -(r.x + r.w), r.d, r.w)
        } else {
            r.clone()
        }
    };
    let front = if matches!(facing, Facing::South | Facing::West) {
        1.0
    } else {
        -1.0
    };
    let d = laid(drive);
    let car = park_car(
        &laid(plot),
        d.x + d.w / 2.0,
        if front > 0.0 { d.z } else { d.z + d.d },
        front,
        always,
    )?;
    if !turned {
        return Some(car);
    }
    Some(ParkedCar {
        x: -car.z,
        z: car.x,
        yaw: car.yaw - std::f64::consts::PI / 2.0,
        ..car
    })
}

/// A garage's wall centre lines, or a house's wall box (`{ x0, z0, x1, z1 }`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Box4 {
    pub x0: f64,
    pub z0: f64,
    pub x1: f64,
    pub z1: f64,
}

/// The garage of the house (`h`: its wall box) on `plot` at the inner end of its driveway `d`, when it has one (about
/// seven in ten) and it fits clear of `blocked` (client-scene `garage_for`).
pub fn garage_for(plot: &Rect, h: &Box4, d: &Rect, front: f64, blocked: &[Rect]) -> Option<Box4> {
    if hash(plot.x, plot.z, 50.0) > 0.7 {
        return None;
    }
    garage_at(plot, h, d, front, blocked)
}

/// The garage `garage_for` gives a house that has one, on any house (client-scene `garage_at`).
pub fn garage_at(plot: &Rect, h: &Box4, d: &Rect, front: f64, blocked: &[Rect]) -> Option<Box4> {
    use crate::garage::{GARAGE_DEPTH, GARAGE_WIDTH};
    const WALL_HALF: f64 = 0.07;
    const GARAGE_CLEAR: f64 = 1.0;
    let to_right = d.x >= h.x1;
    let (lo, hi) = if to_right {
        (h.x1 + 0.35, plot.x + plot.w - 0.45)
    } else {
        (plot.x + 0.45, h.x0 - 0.35)
    };
    let w = (d.w + 0.3).max(GARAGE_WIDTH);
    if hi - lo < w {
        return None;
    }
    let x0 = (d.x + d.w / 2.0 - w / 2.0).max(lo).min(hi - w);
    let x1 = x0 + w;
    let inner = if front > 0.0 { d.z } else { d.z + d.d };
    let (z0, z1) = if front > 0.0 {
        (inner - GARAGE_DEPTH, inner)
    } else {
        (inner, inner + GARAGE_DEPTH)
    };
    if z0 < plot.z + 0.8 || z1 > plot.z + plot.d - 0.8 {
        return None;
    }
    let r = rect(
        x0 - WALL_HALF,
        z0 - WALL_HALF,
        x1 - x0 + 2.0 * WALL_HALF,
        z1 - z0 + 2.0 * WALL_HALF,
    );
    let m = GARAGE_CLEAR;
    if blocked.iter().any(|b| {
        r.x - m < b.x + b.w && r.x + r.w + m > b.x && r.z - m < b.z + b.d && r.z + r.d + m > b.z
    }) {
        return None;
    }
    Some(Box4 { x0, z0, x1, z1 })
}
