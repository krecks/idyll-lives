//! Road kind table: a port of web/src/core/roadKinds.ts (W0-009).
//!
//! What each kind of road is (`RoadKind`): one table, read by the generator, the land's grading, the junctions and
//! the Street tool alike.
//!
//! A motorway is two `motorway` roads, one carriageway each way about 9 m apart, each one-way; the barrier and the
//! verge between them are the renderer's alone. Its ramps are one-way `ramp` roads that `merge` with it.

use crate::protocol_town::RoadKind;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RoadKindInfo {
    /// Its width (m), kerb to kerb with the sidewalks (`RoadPlan.width`), the median in it too.
    pub width: f64,
    /// Each sidewalk's width with its kerb (m); 0: none (a country road's verge is the land's).
    pub sidewalk: f64,
    /// The median down its middle (m); 0: none (a motorway's carriageways are two roads, the verge between them not in either).
    pub median: f64,
    /// Its lanes each way (a one-way road's, its one way); 0: none for cars.
    pub lanes_each_way: f64,
    /// The steepest it climbs (rise per m); a trail's is a measure only (it lies on the land).
    pub grade: f64,
    /// Whether it is the motorway's: a carriageway or a ramp, apart from every other road (`is_separated`). Cars go only
    /// one way along it, whatever `RoadPlan.oneway` says (`oneway_of`); nobody walks along it; it joins only its own kind
    /// (a carriageway its ramps); the generator lays it, the Street tool never draws it.
    pub separated: bool,
    /// How far (m) from its middle it keeps its land to itself, nothing else laid there (`roads.ts` `keepOf`): a carriageway's embankment and verge, a ramp's own; 0, its edge enough.
    pub keep: f64,
    /// What it is called on its own ("Country road"), and in a sentence ("a country road").
    pub label: &'static str,
    pub article: &'static str,
}

#[allow(clippy::too_many_arguments)] // one table row
const fn info(
    width: f64,
    sidewalk: f64,
    median: f64,
    lanes_each_way: f64,
    grade: f64,
    separated: bool,
    keep: f64,
    label: &'static str,
    article: &'static str,
) -> RoadKindInfo {
    RoadKindInfo {
        width,
        sidewalk,
        median,
        lanes_each_way,
        grade,
        separated,
        keep,
        label,
        article,
    }
}

/// The table, in `ROAD_KINDS` order; read it with `road_kind`.
pub static ROAD_KIND: [RoadKindInfo; 7] = [
    info(7.0, 1.35, 0.0, 1.0, 0.08, false, 0.0, "Street", "a street"),
    info(6.0, 1.35, 0.0, 1.0, 0.08, false, 0.0, "Lane", "a lane"),
    info(
        7.0,
        0.0,
        0.0,
        1.0,
        0.12,
        false,
        0.0,
        "Country road",
        "a country road",
    ),
    info(
        2.0,
        0.0,
        0.0,
        0.0,
        0.22,
        false,
        0.0,
        "Footpath",
        "a footpath",
    ),
    info(
        14.0,
        1.35,
        2.6,
        2.0,
        0.08,
        false,
        0.0,
        "Avenue",
        "an avenue",
    ),
    // Two 3.5 m lanes and a 2 m shoulder.
    info(
        9.0,
        0.0,
        0.0,
        2.0,
        0.05,
        true,
        25.0,
        "Motorway",
        "a motorway",
    ),
    info(
        5.0,
        0.0,
        0.0,
        1.0,
        0.08,
        true,
        10.0,
        "Slip road",
        "a slip road",
    ),
];

/// Every kind, in the table's order.
pub const ROAD_KINDS: [RoadKind; 7] = [
    RoadKind::Street,
    RoadKind::Lane,
    RoadKind::Country,
    RoadKind::Trail,
    RoadKind::Avenue,
    RoadKind::Motorway,
    RoadKind::Ramp,
];

/// `ROAD_KIND[kind]`.
pub fn road_kind(kind: RoadKind) -> &'static RoadKindInfo {
    &ROAD_KIND[kind as usize]
}

/// A road's kind (`street` when it says none).
pub fn kind_of(kind: Option<RoadKind>) -> RoadKind {
    kind.unwrap_or(RoadKind::Street)
}

/// What a road's kind is (`ROAD_KIND`).
pub fn kind_info(kind: Option<RoadKind>) -> &'static RoadKindInfo {
    road_kind(kind_of(kind))
}

/// Whether a kind is the motorway's, a carriageway or a ramp (`RoadKindInfo.separated`); no kind: a street, not.
pub fn is_separated(kind: Option<RoadKind>) -> bool {
    road_kind(kind_of(kind)).separated
}

/// Which way cars go along a road: +1 the way its points run, -1 against them, 0 both ways. A kind that is one-way
/// (`RoadKindInfo.separated`: a motorway's carriageway, a ramp) without `RoadPlan.oneway` goes the way its points run.
pub fn oneway_of(kind: Option<RoadKind>, oneway: Option<i8>) -> i8 {
    oneway.unwrap_or(if kind_info(kind).separated { 1 } else { 0 })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_new_kinds() {
        let avenue = road_kind(RoadKind::Avenue);
        let motorway = road_kind(RoadKind::Motorway);
        let ramp = road_kind(RoadKind::Ramp);
        assert_eq!(
            (
                avenue.width,
                avenue.median,
                avenue.lanes_each_way,
                avenue.separated
            ),
            (14.0, 2.6, 2.0, false)
        );
        assert!(motorway.width >= 2.0 * 3.5 + 1.0);
        assert_eq!(
            (
                motorway.lanes_each_way,
                motorway.separated,
                motorway.sidewalk
            ),
            (2.0, true, 0.0)
        );
        assert_eq!(
            (ramp.width, ramp.lanes_each_way, ramp.separated),
            (5.0, 1.0, true)
        );
        assert!(std::ptr::eq(kind_info(None), road_kind(RoadKind::Street)));
        assert_eq!(oneway_of(Some(RoadKind::Ramp), None), 1);
        assert_eq!(oneway_of(Some(RoadKind::Motorway), Some(-1)), -1);
        assert_eq!(oneway_of(None, None), 0);
        assert_eq!(ROAD_KINDS.len(), ROAD_KIND.len());
    }

    // not ported: roadKinds "the kinds that were keep their widths, sidewalks and grades" needs game/roads, countryRouter, macro, edit/streets, builtSurface
    // not ported: roadKinds "sidewalks and carriageways as they were" needs render/shared/junctions
}
