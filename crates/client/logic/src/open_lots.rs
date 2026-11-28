//! Which lots may be drawn open: a port of web/src/game/openLots.ts (W0-109).
//!
//! The per-world cache of flats by building (a WeakMap in the TS) is left out: the flats are scanned in order.

use std::collections::HashSet;

/// `Pick<SimView, 'id' | 'plot' | 'awayUntil'>`: what `may_open` reads of a resident.
#[derive(Clone, Debug, PartialEq)]
pub struct OpenSim {
    pub id: f64,
    pub plot: Option<f64>,
    pub away_until: Option<f64>,
}

/// `Pick<FlatInfo, 'id' | 'of'>`: a flat and the building it is in.
#[derive(Clone, Debug, PartialEq)]
pub struct OpenFlat {
    pub id: f64,
    pub of: f64,
}

/// The state `may_open` reads.
#[derive(Clone, Debug)]
pub struct OpenLots<'a> {
    /// The household's home (a lot, or a flat), if it has one.
    pub home: Option<f64>,
    /// The plot the player chose to look inside (a lot, or a flat), if any.
    pub look_inside: Option<f64>,
    pub sims: &'a [OpenSim],
    /// The household's members (ids).
    pub mine: &'a HashSet<u64>,
    /// The town's flats (`WorldStructure.flats`): a building opens with them.
    pub flats: Option<&'a [OpenFlat]>,
}

/// Whether plot `plot` (a lot, or a flat) may be shown open now.
pub fn may_open(plot: f64, s: &OpenLots) -> bool {
    if s.home == Some(plot) || s.look_inside == Some(plot) {
        return true;
    }
    for sim in s.sims {
        if sim.plot == Some(plot) && sim.away_until.is_none() && s.mine.contains(&(sim.id as u64)) {
            return true;
        }
    }
    if let Some(flats) = s.flats {
        for f in flats.iter().filter(|f| f.of == plot) {
            if may_open(f.id, s) {
                return true;
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    const BUILDING: f64 = 0.0;
    const FLATS: [f64; 4] = [1.0, 2.0, 3.0, 4.0];

    fn sim(id: f64, plot: f64, away_until: Option<f64>) -> OpenSim {
        OpenSim {
            id,
            plot: Some(plot),
            away_until,
        }
    }

    fn real_flats() -> Vec<OpenFlat> {
        FLATS
            .iter()
            .map(|&id| OpenFlat { id, of: BUILDING })
            .collect()
    }

    fn mine() -> HashSet<u64> {
        HashSet::from([10])
    }

    #[test]
    fn the_home_opens() {
        let (m, sims) = (mine(), [sim(10.0, 1.0, None), sim(20.0, 2.0, None)]);
        let s = OpenLots {
            home: Some(1.0),
            look_inside: None,
            sims: &sims,
            mine: &m,
            flats: None,
        };
        assert!(may_open(1.0, &s));
        // a neighbour's house stays closed, though they are in
        assert!(!may_open(2.0, &s));
        // the lot looked inside opens
        let s2 = OpenLots {
            look_inside: Some(2.0),
            ..s.clone()
        };
        assert!(may_open(2.0, &s2));
    }

    #[test]
    fn a_lot_one_of_the_household_is_on_opens() {
        let (m, sims) = (mine(), [sim(10.0, 2.0, None), sim(20.0, 2.0, None)]);
        let s = OpenLots {
            home: Some(1.0),
            look_inside: None,
            sims: &sims,
            mine: &m,
            flats: None,
        };
        assert!(may_open(2.0, &s));
    }

    #[test]
    fn one_away_at_work_opens_nothing() {
        let (m, sims) = (mine(), [sim(10.0, 3.0, Some(1020.0))]);
        let s = OpenLots {
            home: Some(1.0),
            look_inside: None,
            sims: &sims,
            mine: &m,
            flats: None,
        };
        assert!(!may_open(3.0, &s));
    }

    #[test]
    fn without_a_home_only_those_lots_open() {
        let m = mine();
        let none: [OpenSim; 0] = [];
        let s = OpenLots {
            home: None,
            look_inside: None,
            sims: &none,
            mine: &m,
            flats: None,
        };
        assert!(!may_open(1.0, &s));
        let sims = [sim(10.0, 4.0, None)];
        let s = OpenLots { sims: &sims, ..s };
        assert!(may_open(4.0, &s));
    }

    // The real town: Mill Court, its flats 1 to 4. The player's household lives in flat 1; a
    // neighbour, resident 20, is at home in flat 2.
    #[test]
    fn building_of_flats() {
        let (one, two, three) = (FLATS[0], FLATS[1], FLATS[2]);
        let (m, flats) = (mine(), real_flats());
        let at_home = [sim(10.0, one, None), sim(20.0, two, None)];
        let base = OpenLots {
            home: Some(one),
            look_inside: None,
            sims: &at_home,
            mine: &m,
            flats: Some(&flats),
        };

        // the home flat opens, and its building with it; the neighbours stay closed
        assert!(may_open(one, &base));
        assert!(may_open(BUILDING, &base));
        assert!(!may_open(two, &base));
        assert!(!may_open(three, &base));

        // one of yours visiting a neighbour's flat opens it
        let visiting = [sim(10.0, two, None), sim(20.0, two, None)];
        assert!(may_open(
            two,
            &OpenLots {
                sims: &visiting,
                ..base.clone()
            }
        ));

        // one of yours in the hall or the yard opens the building, not its flats
        let hall = [sim(10.0, BUILDING, None)];
        let s = OpenLots {
            home: None,
            sims: &hall,
            ..base.clone()
        };
        assert!(may_open(BUILDING, &s));
        assert!(!FLATS.iter().any(|&f| may_open(f, &s)));

        // a flat looked inside opens with its building; the building looked inside opens none of its flats
        let none: [OpenSim; 0] = [];
        let flat = OpenLots {
            home: None,
            sims: &none,
            look_inside: Some(three),
            ..base.clone()
        };
        assert!(may_open(BUILDING, &flat));
        let opened: Vec<f64> = FLATS
            .iter()
            .copied()
            .filter(|&f| may_open(f, &flat))
            .collect();
        assert_eq!(opened, vec![three]);
        let building = OpenLots {
            look_inside: Some(BUILDING),
            ..flat.clone()
        };
        assert!(may_open(BUILDING, &building));
        assert!(!FLATS.iter().any(|&f| may_open(f, &building)));

        // a building none of yours lives in, is in or looks inside stays closed
        let other = [sim(20.0, two, None)];
        let s = OpenLots {
            home: Some(7.0),
            sims: &other,
            ..base.clone()
        };
        assert!(!may_open(BUILDING, &s));
    }
}
