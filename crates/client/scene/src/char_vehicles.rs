//! Bikes and scooters under riders: a port of web/src/render/shared/characters/vehicles.ts (W0-085).

/// What a thing to ride is, as drawn ridden.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MountKind {
    Bike,
    Scooter,
}

/// The rider's clips (`clips/rides.ts`): sat on a grown-up's bike or a child's, or stood on an e-scooter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MountClip {
    RideBike,
    RideBikeChild,
    RideScooter,
}

impl MountClip {
    /// The clip's name as the TypeScript spells it.
    pub fn name(self) -> &'static str {
        match self {
            MountClip::RideBike => "rideBike",
            MountClip::RideBikeChild => "rideBikeChild",
            MountClip::RideScooter => "rideScooter",
        }
    }
}

/// A wheel: the node, its axle (x, height) and its radius.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Wheel {
    pub node: &'static str,
    pub x: f64,
    pub h: f64,
    pub r: f64,
}

/// A bike's cranks: the node, its axle (x, height), how long a crank is (axle to pedal), how far out from the
/// middle each pedal is, how many times round the back wheel goes for each turn of them (the gear), and how far
/// forward of straight down the rider's right pedal (on the model's -z side: facing +x, +z is to the left) is in
/// the model (rad; back is negative).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cranks {
    pub node: &'static str,
    pub x: f64,
    pub h: f64,
    pub len: f64,
    pub out: f64,
    pub gear: f64,
    pub rest: f64,
}

/// A thing to ride, as drawn ridden.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mount {
    pub kind: MountKind,
    pub clip: MountClip,
    /// Where the rider is over it: a bike's saddle top where they sit, an e-scooter's deck between the feet (x, height).
    pub seat: (f64, f64),
    /// The grips' middles: x, height, and how far each is out from the middle (z).
    pub grips: (f64, f64, f64),
    /// The nodes drawn while it's ridden that don't turn (its frame; not its stand, folded away).
    pub still: &'static [&'static str],
    /// Its wheels: the node, its axle (x, height) and its radius.
    pub wheels: [Wheel; 2],
    pub cranks: Option<Cranks>,
}

const fn wheels(front: (f64, f64, f64), rear: (f64, f64, f64)) -> [Wheel; 2] {
    [
        Wheel {
            node: "wheel_front",
            x: front.0,
            h: front.1,
            r: front.2,
        },
        Wheel {
            node: "wheel_rear",
            x: rear.0,
            h: rear.1,
            r: rear.2,
        },
    ]
}

const fn cranks(x: f64, h: f64, len: f64, out: f64, gear: f64) -> Option<Cranks> {
    Some(Cranks {
        node: "cranks",
        x,
        h,
        len,
        out,
        gear,
        rest: -std::f64::consts::FRAC_PI_2,
    })
}

/// The mounts by object id, in the TypeScript's key order.
pub const MOUNTS: [(&str, Mount); 7] = [
    (
        "bicycle",
        Mount {
            kind: MountKind::Bike,
            clip: MountClip::RideBike,
            seat: (-0.3, 0.85),
            grips: (0.2, 0.975, 0.272),
            still: &["frame"],
            wheels: wheels((0.55, 0.335, 0.335), (-0.55, 0.335, 0.335)),
            cranks: cranks(-0.07, 0.29, 0.17, 0.12, 2.2),
        },
    ),
    (
        "bicycleChild",
        Mount {
            kind: MountKind::Bike,
            clip: MountClip::RideBikeChild,
            seat: (-0.17, 0.52),
            grips: (0.16, 0.66, 0.2),
            still: &["frame"],
            wheels: wheels((0.28, 0.18, 0.18), (-0.28, 0.18, 0.18)),
            cranks: cranks(-0.05, 0.19, 0.105, 0.09, 1.8),
        },
    ),
    (
        "mountainBike",
        Mount {
            kind: MountKind::Bike,
            clip: MountClip::RideBike,
            seat: (-0.34, 0.865),
            grips: (0.35, 0.958, 0.235),
            still: &["frame"],
            wheels: wheels((0.56, 0.345, 0.345), (-0.56, 0.345, 0.345)),
            cranks: cranks(-0.08, 0.3, 0.17, 0.13, 1.95),
        },
    ),
    (
        "roadBike",
        Mount {
            kind: MountKind::Bike,
            clip: MountClip::RideBike,
            seat: (-0.35, 0.89),
            grips: (0.305, 0.8, 0.205),
            still: &["frame"],
            wheels: wheels((0.56, 0.345, 0.345), (-0.56, 0.345, 0.345)),
            cranks: cranks(-0.06, 0.3, 0.17, 0.12, 2.65),
        },
    ),
    (
        "cargoBike",
        Mount {
            kind: MountKind::Bike,
            clip: MountClip::RideBike,
            seat: (-0.835, 0.865),
            grips: (-0.12, 0.972, 0.272),
            still: &["frame"],
            wheels: wheels((1.035, 0.3, 0.3), (-1.035, 0.3, 0.3)),
            cranks: cranks(-0.595, 0.3, 0.17, 0.135, 1.9),
        },
    ),
    (
        "eBike",
        Mount {
            kind: MountKind::Bike,
            clip: MountClip::RideBike,
            seat: (-0.32, 0.87),
            grips: (0.235, 0.988, 0.26),
            still: &["frame"],
            wheels: wheels((0.57, 0.335, 0.335), (-0.57, 0.335, 0.335)),
            cranks: cranks(-0.07, 0.29, 0.17, 0.13, 2.05),
        },
    ),
    (
        "eScooter",
        Mount {
            kind: MountKind::Scooter,
            clip: MountClip::RideScooter,
            seat: (-0.01, 0.125),
            grips: (0.284, 1.03, 0.23),
            still: &["frame"],
            wheels: wheels((0.37, 0.105, 0.105), (-0.36, 0.105, 0.105)),
            cranks: None,
        },
    ),
];

/// The mount of an object id (`MOUNTS[id]`), if it is one.
pub fn mount(id: &str) -> Option<&'static Mount> {
    MOUNTS.iter().find(|(k, _)| *k == id).map(|(_, m)| m)
}

/// Every node drawn of a ridden `mount`, the still ones first.
pub fn mount_nodes(mount: &Mount) -> Vec<&'static str> {
    let mut out: Vec<&'static str> = mount.still.to_vec();
    out.extend(mount.wheels.iter().map(|w| w.node));
    if let Some(c) = &mount.cranks {
        out.push(c.node);
    }
    out
}

/// Getting on and off (s): the thing slides from where it stands to under its rider, or back, and the rider's
/// clip fades over as long.
pub const MOUNT_SECONDS: f64 = 0.45;
/// Pedalling no faster than this (turns a second): sped-up games would only blur the legs.
pub const MOST_CADENCE: f64 = 1.6;

// not ported: no test case in web/tests touches this module (bikeRide, riderReveal do not name it).
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mounts_are_listed_in_order_and_nodes_follow() {
        assert_eq!(MOUNTS.len(), 7);
        assert_eq!(MOUNTS[0].0, "bicycle");
        assert_eq!(MOUNTS[6].0, "eScooter");
        let b = mount("bicycle").unwrap();
        assert_eq!(
            mount_nodes(b),
            vec!["frame", "wheel_front", "wheel_rear", "cranks"]
        );
        let s = mount("eScooter").unwrap();
        assert_eq!(mount_nodes(s), vec!["frame", "wheel_front", "wheel_rear"]);
        assert_eq!(s.clip.name(), "rideScooter");
        assert_eq!(b.cranks.unwrap().rest, -std::f64::consts::PI / 2.0);
    }
}
