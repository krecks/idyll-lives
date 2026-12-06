//! What the sim refuses in a flat: a port of web/src/game/flatBuild.ts (W0-110).
//!
//! Building in a flat, as the simulation allows it: inside the flat only. Its building's roof, outside, yard and
//! stairs are the building's, so Build mode's tools for them do nothing there (`ui/buy/BuildTools.svelte` greys them
//! out, saying why), and a wall, door or window goes only between two of the flat's own tiles (`buildmode.ts`).

use client_base::protocol_town::{LotsAndFlats, flat_of};

/// Build mode's tools (`ui/state.svelte.ts` `BuildTool`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BuildTool {
    Wall,
    Room,
    Fence,
    Gate,
    Paint,
    Floor,
    Door,
    Window,
    Stairs,
    Garage,
    Porch,
    Roof,
    Remove,
    Move,
    Blueprint,
}

/// What the simulation refuses in a flat, by build tool, in its words (sim-core `not_a_flat` and its stairs rule): a
/// flat is built on inside only, its building's roof, outside, yard and stairs the building's.
fn in_a_flat(tool: BuildTool) -> Option<&'static str> {
    match tool {
        BuildTool::Roof => Some("In a flat you build inside it only: no roof"),
        BuildTool::Garage => Some("In a flat you build inside it only: no garage"),
        BuildTool::Porch => Some("In a flat you build inside it only: no porch"),
        BuildTool::Blueprint => Some("In a flat you build inside it only: no blueprints"),
        BuildTool::Move => Some("In a flat you build inside it only: no moving rooms"),
        BuildTool::Stairs => Some("A flat is all on one storey: no stairs in it"),
        BuildTool::Fence | BuildTool::Gate => {
            Some("A flat has no garden of its own: its building's yard is the building's")
        }
        _ => None,
    }
}

/// Why the household can't use build tool `tool` at home `home` (a flat of `lots`), or None: a house refuses none.
pub fn flat_refuses(
    tool: BuildTool,
    home: Option<f64>,
    lots: &LotsAndFlats,
) -> Option<&'static str> {
    match home {
        Some(h) if flat_of(lots, h).is_some() => in_a_flat(tool),
        _ => None,
    }
}

/// A wall, door or window in a flat goes between two of its own tiles: its outer walls are the building's (sim-core `edge_in_flat`).
pub const FLAT_WALLS: &str = "A flat's outer walls are the building's: build inside it";

#[cfg(test)]
mod tests {
    use super::*;
    use client_base::protocol_town::{FlatInfo, PlotInfo};

    // A two-storey building (plot 0) with four flats (ids 1..4), as the realTown fixture has.
    fn world() -> (Vec<PlotInfo>, Vec<FlatInfo>) {
        let plots = vec![PlotInfo {
            id: 0.0,
            name: "Mill Court".into(),
            x: 4.0,
            z: 4.0,
            w: 20.0,
            d: 26.0,
            public: false,
            entry: Some([13.5, 17.5]),
            house: Some([5.0, 8.0, 22.0, 17.0]),
            roof: None,
            storeys: Some(2.0),
            hours: None,
            kind: None,
        }];
        let flats = (1..=4)
            .map(|id| FlatInfo {
                id: id as f64,
                of: 0.0,
                storey: ((id - 1) / 2) as f64,
                x: 5.0,
                z: 8.0,
                w: 7.0,
                d: 9.0,
                name: format!("Flat {id}, Mill Court"),
                door: [12.0, 15.0],
            })
            .collect();
        (plots, flats)
    }

    const REFUSED: [BuildTool; 8] = [
        BuildTool::Roof,
        BuildTool::Garage,
        BuildTool::Porch,
        BuildTool::Blueprint,
        BuildTool::Move,
        BuildTool::Stairs,
        BuildTool::Fence,
        BuildTool::Gate,
    ];
    const ALLOWED: [BuildTool; 7] = [
        BuildTool::Wall,
        BuildTool::Room,
        BuildTool::Paint,
        BuildTool::Floor,
        BuildTool::Door,
        BuildTool::Window,
        BuildTool::Remove,
    ];

    #[test]
    fn the_tools_the_simulation_refuses_in_a_flat_say_why() {
        let (plots, flats) = world();
        let w = LotsAndFlats {
            plots: &plots,
            flats: Some(&flats),
        };
        for t in REFUSED {
            assert!(flat_refuses(t, Some(1.0), &w).is_some());
        }
        for t in ALLOWED {
            assert_eq!(flat_refuses(t, Some(1.0), &w), None);
        }
        assert_eq!(
            flat_refuses(BuildTool::Roof, Some(1.0), &w),
            Some("In a flat you build inside it only: no roof")
        );
        assert_eq!(
            flat_refuses(BuildTool::Stairs, Some(3.0), &w),
            Some("A flat is all on one storey: no stairs in it")
        );
    }

    #[test]
    fn in_a_house_or_with_no_home_none_is_refused() {
        let (plots, flats) = world();
        let w = LotsAndFlats {
            plots: &plots,
            flats: Some(&flats),
        };
        for t in REFUSED.into_iter().chain(ALLOWED) {
            assert_eq!(flat_refuses(t, Some(0.0), &w), None);
            assert_eq!(flat_refuses(t, None, &w), None);
        }
    }
    // not ported: flatHome.test.ts "flats for sale" cases need places/tags/price (other modules).
}
