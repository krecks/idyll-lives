//! Naming where the camera looks: a port of web/src/ui/place.ts (W0-113).

use client_base::chunks::distance_to_rect;
use client_base::protocol_town::{FlatInfo, LotsAndFlats, PlotInfo, PlotKind, flat_of};

// (`PlacePlot` is `PlotInfo` here: the TS type is the part of it `placeAt` reads, and `plot_info` needs `PlotInfo` itself.)

/// The town's ground lots and its flats, as the game's views hold them (`game`, a `TagWorld`, the world's
/// structure): a household's or a resident's plot may be a flat (an id past the ground lots, `flat_of`).
#[derive(Clone, Copy, Debug)]
pub struct Lots<'a> {
    pub plots: &'a [PlotInfo],
    pub flats: Option<&'a [FlatInfo]>,
}

/// A household as the place words need it: its name and its plot.
#[derive(Clone, Debug, PartialEq)]
pub struct PlaceHousehold {
    pub name: String,
    pub plot: Option<f64>,
}

/// Plot `id` as a lot: a ground lot's own, or a flat's as a home of its own (its name, its rectangle on the
/// ground's rows, its walls' box that rectangle, one storey, never public; visitors arrive at its building's
/// street door). `None` for none.
pub fn plot_info(w: &Lots, id: Option<f64>) -> Option<PlotInfo> {
    let id = id?;
    // (`flat_of` reads no more of the ground lots than how many there are.)
    let f = flat_of(
        &LotsAndFlats {
            plots: w.plots,
            flats: w.flats,
        },
        id,
    );
    let Some(f) = f else {
        return if id >= 0.0 && id.fract() == 0.0 {
            w.plots.get(id as usize).cloned()
        } else {
            None
        };
    };
    let lot = if f.of >= 0.0 && f.of.fract() == 0.0 {
        w.plots.get(f.of as usize)
    } else {
        None
    };
    Some(PlotInfo {
        id: f.id,
        name: f.name.clone(),
        x: f.x,
        z: f.z,
        w: f.w,
        d: f.d,
        public: false,
        entry: lot.and_then(|l| l.entry),
        house: Some([f.x, f.z, f.x + f.w, f.z + f.d]),
        roof: None,
        storeys: Some(1.0),
        hours: None,
        kind: None,
    })
}

/// The flats of ground lot `lot` (a building of flats', those over a place), by storey, then as the town file lists them.
pub fn flats_in(w: &Lots, lot: f64) -> Vec<FlatInfo> {
    let mut v: Vec<FlatInfo> = w
        .flats
        .unwrap_or(&[])
        .iter()
        .filter(|f| f.of == lot)
        .cloned()
        .collect();
    v.sort_by(|a, b| {
        (a.storey - b.storey)
            .partial_cmp(&0.0)
            .unwrap()
            .then((a.id - b.id).partial_cmp(&0.0).unwrap())
    });
    v
}

/// An area (a hamlet) as `place_at` needs it.
#[derive(Clone, Debug, PartialEq)]
pub struct PlaceArea {
    pub name: String,
    pub x: f64,
    pub z: f64,
    pub w: f64,
    pub d: f64,
}

/// A lot this near (m) still names the place when the point is just off it (the roaming camera's `FOCUS_REACH`).
const REACH: f64 = 12.0;

/// How far (m) a point is from a rectangle (0 inside).
fn distance(x: f64, z: f64, r: (f64, f64, f64, f64)) -> f64 {
    distance_to_rect(x, z, r.0, r.1, r.2, r.3)
}

/// The lot's name: a public place's own (a building of flats' too), a household's ("The Smiths"), else `empty` (its address; `None`: the lot's name).
pub fn lot_title(p: &PlotInfo, households: &[PlaceHousehold], empty: Option<&str>) -> String {
    if p.public || p.kind == Some(PlotKind::Flats) {
        return p.name.clone();
    }
    match households.iter().find(|h| h.plot == Some(p.id)) {
        Some(hh) => format!("The {}s", hh.name),
        None => empty.unwrap_or(&p.name).to_string(),
    }
}

/// `lot_title` within a sentence: "on the way to the Smiths".
pub fn lot_in_sentence(p: &PlotInfo, households: &[PlaceHousehold]) -> String {
    let name = lot_title(p, households, None);
    if p.public || p.kind == Some(PlotKind::Flats) {
        return name;
    }
    match name.strip_prefix("The ") {
        Some(rest) => format!("the {rest}"),
        None => name,
    }
}

/// "The Smiths · Millbrook": the lot at (or near) `x`, `z` and the area round it; "" when it's neither.
pub fn place_at(
    x: f64,
    z: f64,
    plots: &[PlotInfo],
    households: &[PlaceHousehold],
    areas: &[PlaceArea],
) -> String {
    let mut lot: Option<&PlotInfo> = None;
    let mut best = REACH;
    for p in plots {
        let d = distance(x, z, (p.x, p.z, p.w, p.d));
        if d >= best {
            continue;
        }
        best = d;
        lot = Some(p);
        if d == 0.0 {
            break;
        }
    }
    let mut parts: Vec<String> = Vec::new();
    if let Some(lot) = lot {
        parts.push(lot_title(lot, households, None));
    }
    let area = areas
        .iter()
        .find(|a| distance(x, z, (a.x, a.z, a.w, a.d)) == 0.0);
    if let Some(area) = area
        && parts.first() != Some(&area.name)
    {
        parts.push(area.name.clone());
    }
    parts.join(" · ")
}

/// A resident's trip (`SimView.trip`): the plot it goes to and, when known, the minute of day it ends.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SimTrip {
    pub to: f64,
    pub at: Option<f64>,
}

/// A resident on their way somewhere (`SimView.trip`), in words: "On the way home · back about
/// 17:40", "On the way to the Smiths · there about 14:20"; without the time when it isn't known
/// (the sim works it out only for residents whose details are shown). `home`: their household's
/// plot; `lots` the town's lots and flats (a trip may go to a flat); `time` writes a minute of day as
/// the player's clock does.
pub fn trip_text(
    trip: &SimTrip,
    home: Option<f64>,
    lots: &Lots,
    households: &[PlaceHousehold],
    time: &dyn Fn(f64) -> String,
    ride: Option<SimRide>,
) -> String {
    let when = |word: &str| match trip.at {
        None => String::new(),
        Some(at) => format!(" · {word} about {}", time(at)),
    };
    if Some(trip.to) == home {
        let head = match ride {
            Some(r) => ride_text(r.kind, SimRideTo::Home),
            None => "On the way home".to_string(),
        };
        return format!("{head}{}", when("back"));
    }
    let p = plot_info(lots, Some(trip.to));
    let going = match ride {
        Some(SimRide {
            kind,
            to: SimRideTo::Out,
        }) => {
            if kind == SimRideKind::Bike {
                "Cycling"
            } else {
                "Riding the e-scooter"
            }
        }
        _ => "On the way",
    };
    let place = match &p {
        Some(p) => lot_in_sentence(p, households),
        None => "somewhere".to_string(),
    };
    format!("{going} to {place}{}", when("there"))
}

/// What a resident rides.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SimRideKind {
    Bike,
    Scooter,
}

/// Where a resident rides to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SimRideTo {
    Work,
    School,
    Out,
    Home,
}

/// What a resident rides on their way (`SimView.ride`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SimRide {
    pub kind: SimRideKind,
    pub to: SimRideTo,
}

/// On a bike or an e-scooter, in words: "Cycling to work", "Riding the e-scooter home", "Cycling out" (a visit or an outing, its place unknown here).
pub fn ride_text(kind: SimRideKind, to: SimRideTo) -> String {
    let verb = if kind == SimRideKind::Bike {
        "Cycling"
    } else {
        "Riding the e-scooter"
    };
    let to = match to {
        SimRideTo::Home => "home",
        SimRideTo::Out => "out",
        SimRideTo::Work => "to work",
        SimRideTo::School => "to school",
    };
    format!("{verb} {to}")
}

/// Where a work taxi is in its errand.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SimTaxiState {
    Wait,
    Work,
    Home,
}

/// The work taxi a resident waits for or rides (`SimView.taxi`, sim-core `taxi.rs`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SimTaxi {
    pub state: SimTaxiState,
    pub at: Option<f64>,
}

/// The work taxi, in words: "Waiting for the taxi", "Taxi to work · there about 08:40" (to school
/// for a pupil, `job` false), "Taxi home". `time` writes a minute of day as the player's clock does.
pub fn taxi_text(taxi: &SimTaxi, job: bool, time: &dyn Fn(f64) -> String) -> String {
    match taxi.state {
        SimTaxiState::Wait => return "Waiting for the taxi".to_string(),
        SimTaxiState::Home => return "Taxi home".to_string(),
        SimTaxiState::Work => {}
    }
    let when = match taxi.at {
        None => String::new(),
        Some(at) => format!(" · there about {}", time(at)),
    };
    format!("Taxi to {}{when}", if job { "work" } else { "school" })
}

/// What `way_text` reads of a resident (`SimView`'s `trip`, `ride`, `taxi` and `job`; `job` is whether they have one).
#[derive(Clone, Copy, Debug, Default)]
pub struct SimWay {
    pub trip: Option<SimTrip>,
    pub ride: Option<SimRide>,
    pub taxi: Option<SimTaxi>,
    pub job: bool,
}

/// A resident on their way (`SimView`'s `taxi`, `trip` and `ride`), in words: the work taxi
/// (`taxi_text`), else the trip (`trip_text`), else the ride (`ride_text`); "" when they aren't on
/// their way. `home`, `lots`, `households` and `time` as `trip_text`'s.
pub fn way_text(
    s: &SimWay,
    home: Option<f64>,
    lots: &Lots,
    households: &[PlaceHousehold],
    time: &dyn Fn(f64) -> String,
) -> String {
    if let Some(t) = &s.taxi {
        return taxi_text(t, s.job, time);
    }
    if let Some(t) = &s.trip {
        return trip_text(t, home, lots, households, time, s.ride);
    }
    if let Some(r) = s.ride {
        return ride_text(r.kind, r.to);
    }
    String::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[allow(clippy::too_many_arguments)]
    fn plot(
        id: f64,
        name: &str,
        x: f64,
        z: f64,
        w: f64,
        d: f64,
        public: bool,
        kind: Option<PlotKind>,
    ) -> PlotInfo {
        PlotInfo {
            id,
            name: name.into(),
            x,
            z,
            w,
            d,
            public,
            entry: None,
            house: None,
            roof: None,
            storeys: None,
            hours: None,
            kind,
        }
    }

    fn plots() -> Vec<PlotInfo> {
        vec![
            plot(0.0, "1 Elm Row", 0.0, 0.0, 20.0, 30.0, false, None),
            plot(1.0, "3 Elm Row", 20.0, 0.0, 20.0, 30.0, false, None),
            plot(2.0, "Village green", 60.0, 0.0, 40.0, 40.0, true, None),
        ]
    }
    fn households() -> Vec<PlaceHousehold> {
        vec![PlaceHousehold {
            name: "Smith".into(),
            plot: Some(0.0),
        }]
    }
    fn areas() -> Vec<PlaceArea> {
        vec![PlaceArea {
            name: "Millbrook".into(),
            x: 0.0,
            z: 0.0,
            w: 120.0,
            d: 60.0,
        }]
    }
    fn time(m: f64) -> String {
        format!("{}:{:02}", (m / 60.0).floor(), m % 60.0)
    }
    fn trip(to: f64, at: Option<f64>) -> SimTrip {
        SimTrip { to, at }
    }

    #[test]
    fn the_lot_under_the_camera_and_the_hamlet_round_it() {
        let (p, h, a) = (plots(), households(), areas());
        assert_eq!(place_at(10.0, 10.0, &p, &h, &a), "The Smiths · Millbrook");
        assert_eq!(place_at(30.0, 10.0, &p, &h, &a), "3 Elm Row · Millbrook");
        assert_eq!(
            place_at(80.0, 20.0, &p, &h, &a),
            "Village green · Millbrook"
        );
    }

    #[test]
    fn just_off_a_lot_names_it_far_off_only_the_hamlet_or_nothing() {
        let (p, h, a) = (plots(), households(), areas());
        assert_eq!(place_at(50.0, 10.0, &p, &h, &a), "3 Elm Row · Millbrook");
        assert_eq!(place_at(110.0, 55.0, &p, &h, &a), "Millbrook");
        assert_eq!(place_at(500.0, 500.0, &p, &h, &a), "");
        assert_eq!(place_at(10.0, 10.0, &p, &h, &[]), "The Smiths");
    }

    #[test]
    fn a_resident_on_the_way_where_to_and_when() {
        let (p, h) = (plots(), households());
        let lots = Lots {
            plots: &p,
            flats: None,
        };
        let t = |tr: SimTrip| trip_text(&tr, Some(1.0), &lots, &h, &time, None);
        assert_eq!(
            t(trip(1.0, Some(17.0 * 60.0 + 40.0))),
            "On the way home · back about 17:40"
        );
        assert_eq!(
            t(trip(0.0, Some(14.0 * 60.0 + 20.0))),
            "On the way to the Smiths · there about 14:20"
        );
        assert_eq!(
            t(trip(2.0, Some(9.0 * 60.0))),
            "On the way to Village green · there about 9:00"
        );
        // (The time only comes with a resident's details.)
        assert_eq!(t(trip(1.0, None)), "On the way home");
        assert_eq!(t(trip(0.0, None)), "On the way to the Smiths");
    }

    #[test]
    fn a_resident_riding_cycling_or_on_the_e_scooter_to_work_to_school_or_home() {
        let (p, h) = (plots(), households());
        let lots = Lots {
            plots: &p,
            flats: None,
        };
        let ride = |kind, to| Some(SimRide { kind, to });
        assert_eq!(
            ride_text(SimRideKind::Bike, SimRideTo::Work),
            "Cycling to work"
        );
        assert_eq!(
            ride_text(SimRideKind::Bike, SimRideTo::School),
            "Cycling to school"
        );
        assert_eq!(
            ride_text(SimRideKind::Scooter, SimRideTo::Work),
            "Riding the e-scooter to work"
        );
        assert_eq!(
            trip_text(
                &trip(1.0, Some(17.0 * 60.0 + 40.0)),
                Some(1.0),
                &lots,
                &h,
                &time,
                ride(SimRideKind::Bike, SimRideTo::Home)
            ),
            "Cycling home · back about 17:40"
        );
        assert_eq!(
            trip_text(
                &trip(1.0, None),
                Some(1.0),
                &lots,
                &h,
                &time,
                ride(SimRideKind::Scooter, SimRideTo::Home)
            ),
            "Riding the e-scooter home"
        );
        assert_eq!(ride_text(SimRideKind::Bike, SimRideTo::Out), "Cycling out");
        assert_eq!(
            trip_text(
                &trip(0.0, None),
                Some(1.0),
                &lots,
                &h,
                &time,
                ride(SimRideKind::Bike, SimRideTo::Out)
            ),
            "Cycling to the Smiths"
        );
    }

    #[test]
    fn a_flat_is_a_home_of_its_own_its_household_by_name_its_building_by_its_own() {
        let mut p = plots();
        let court = plot(
            3.0,
            "Mill Court",
            120.0,
            0.0,
            20.0,
            26.0,
            false,
            Some(PlotKind::Flats),
        );
        p.push(court.clone());
        let flats = vec![FlatInfo {
            id: 4.0,
            of: 3.0,
            storey: 1.0,
            x: 121.0,
            z: 4.0,
            w: 7.0,
            d: 9.0,
            name: "Flat 3, Mill Court".into(),
            door: [128.0, 45.0],
        }];
        let lots = Lots {
            plots: &p,
            flats: Some(&flats),
        };
        let mut who = households();
        who.push(PlaceHousehold {
            name: "Cole".into(),
            plot: Some(4.0),
        });
        let f = plot_info(&lots, Some(4.0)).unwrap();
        assert_eq!(
            (f.id, f.name.as_str(), f.x, f.w, f.public),
            (4.0, "Flat 3, Mill Court", 121.0, 7.0, false)
        );
        assert_eq!(plot_info(&lots, Some(3.0)), Some(court.clone()));
        assert_eq!(plot_info(&lots, Some(9.0)), None);
        assert_eq!(flats_in(&lots, 3.0), flats);
        assert_eq!(
            trip_text(&trip(4.0, None), Some(1.0), &lots, &who, &time, None),
            "On the way to the Coles"
        );
        assert_eq!(
            trip_text(&trip(3.0, None), Some(1.0), &lots, &who, &time, None),
            "On the way to Mill Court"
        );
        assert_eq!(lot_title(&court, &who, Some("Empty")), "Mill Court");
    }

    #[test]
    fn a_resident_on_their_way_the_trip_then_the_ride() {
        let (p, h) = (plots(), households());
        let lots = Lots {
            plots: &p,
            flats: None,
        };
        let way = |s: SimWay| way_text(&s, Some(1.0), &lots, &h, &time);
        let bike = Some(SimRide {
            kind: SimRideKind::Bike,
            to: SimRideTo::Work,
        });
        assert_eq!(
            way(SimWay {
                trip: Some(trip(0.0, None)),
                ride: bike,
                ..Default::default()
            }),
            "On the way to the Smiths"
        );
        assert_eq!(
            way(SimWay {
                trip: Some(trip(1.0, Some(17.0 * 60.0 + 40.0))),
                ..Default::default()
            }),
            "On the way home · back about 17:40"
        );
        assert_eq!(
            way(SimWay {
                ride: bike,
                ..Default::default()
            }),
            "Cycling to work"
        );
        assert_eq!(way(SimWay::default()), "");
    }

    #[test]
    fn a_resident_and_the_work_taxi_waiting_at_the_kerb_in_it_to_work_or_school_home_in_it() {
        let (p, h) = (plots(), households());
        let lots = Lots {
            plots: &p,
            flats: None,
        };
        let way = |s: SimWay| way_text(&s, Some(1.0), &lots, &h, &time);
        let taxi = |state, at| Some(SimTaxi { state, at });
        assert_eq!(
            way(SimWay {
                taxi: taxi(SimTaxiState::Wait, None),
                job: true,
                ..Default::default()
            }),
            "Waiting for the taxi"
        );
        assert_eq!(
            way(SimWay {
                taxi: taxi(SimTaxiState::Work, Some(8.0 * 60.0 + 40.0)),
                job: true,
                ..Default::default()
            }),
            "Taxi to work · there about 8:40"
        );
        assert_eq!(
            way(SimWay {
                taxi: taxi(SimTaxiState::Work, None),
                job: false,
                ..Default::default()
            }),
            "Taxi to school"
        );
        assert_eq!(
            way(SimWay {
                taxi: taxi(SimTaxiState::Home, Some(18.0 * 60.0)),
                job: true,
                trip: Some(trip(1.0, None)),
                ..Default::default()
            }),
            "Taxi home"
        );
    }
}
