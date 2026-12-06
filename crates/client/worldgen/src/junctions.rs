//! Junction plans: a port of web/src/render/shared/junctions.ts (W0-040).
//!
//! The town's junctions as drawn (engine-neutral): where three roads for cars or more meet, each
//! junction's arms (the way out along each, its carriageway, where its crosswalk and stop line are,
//! whether it has a zebra and lights) as the simulation has them (`WorldStructure.junctions`,
//! sim-core `traffic::Signal`), and from them what the renderer draws (`plan_junctions`): the pad of
//! asphalt joining the arms with a kerb return of `KERB_RETURN` m round each corner between two of
//! them, the sidewalk turning that corner, and where the roads' own sidewalks stop for it
//! (`JunctionCuts`). The meshes: `render/shared/roads.ts` `roadMeshes`.
//!
//! Roundabouts keep their own look (a ring round a fountain): no pad, no markings, no corners.

use std::cmp::Ordering;
use std::collections::HashMap;

use client_base::pmath;
use client_base::protocol_town::{RoadEnd, RoadPlan};
use client_base::protocol_world::WorldStructure;
use client_base::road_kinds::{kind_info, oneway_of};

use crate::roads_basics::{SIDEWALK, lengths, point_at};
use crate::roads_query::nearest;

pub use crate::roads_basics::Pt;
pub use client_base::protocol_world::Junction;

/// The radius of a kerb return (m: from the kerb's line round the corner between two arms).
pub const KERB_RETURN: f64 = 3.0;
/// A crosswalk's width along its arm, and how far past it the stop line is (m; sim-core `traffic.rs`).
pub const CROSSWALK: f64 = 3.0;
pub const STOP_PAST: f64 = 0.5;

/// Whether a road has sidewalks (a town street, lane or avenue: `ROAD_KIND`).
pub fn has_sidewalks(r: Option<&RoadPlan>) -> bool {
    r.is_some_and(|r| kind_info(r.kind).sidewalk > 0.0)
}
/// A road's carriageway, kerb to kerb (m): a country road has no sidewalks.
pub fn carriageway(r: &RoadPlan) -> f64 {
    r.width - 2.0 * kind_info(r.kind).sidewalk
}

/// A corner between two arms gets a kerb return only when they are this far apart, and no further (radians): straight on there's no corner, and a sliver of one would reach far out.
const CORNER_LEAST: f64 = (20.0 * std::f64::consts::PI) / 180.0;
const CORNER_MOST: f64 = (160.0 * std::f64::consts::PI) / 180.0;
/// How far past a sidewalk's outer edge its cut by a corner reaches (m; as `sidewalkCut`'s margin).
const CUT_MARGIN: f64 = 0.2;
/// Where along an arm its road's middle is measured from the way out (m), and how far off it may be taken to be (m).
const OFF_AT: f64 = 6.0;
const OFF_MOST: f64 = 1.5;

// ---- the junctions as drawn ---------------------------------------------------------------

/// An arm as drawn: its way out (a unit vector), how far its road's middle runs to the anticlockwise
/// side of that way from the junction's (`off`: a lane begun at a street's kerb meets it a little to
/// one side, its way out taken to a point along it), half its carriageway, whether its road has
/// sidewalks, its crosswalk and stop line (m from the middle), whether there's a zebra on it
/// (`crosswalk`), whether it's lit.
#[derive(Clone, Debug, PartialEq)]
pub struct ArmPlan {
    pub road: f64,
    pub dir: Pt,
    pub off: f64,
    pub half: f64,
    pub walks: bool,
    pub walk_from: f64,
    pub walk_to: f64,
    pub stop: f64,
    pub crosswalk: bool,
    pub lit: bool,
    /// How far out the pad reaches along it (m).
    pub reach: f64,
    /// How far out its road goes (m: a short one ends before its crosswalk, which then isn't drawn).
    pub room: f64,
    /// Which way its cars go: 0 both ways, 1 only in (a one-way road coming to the junction), -1 only out.
    pub flow: i8,
    /// The median down its road's middle (m; 0: none, `ROAD_KIND`).
    pub median: f64,
}

/// The kerb return between arm `a` and the next round from it (`b`, anticlockwise as x turns to z):
/// the middle of its arc, and how far along each arm its kerb meets the arc. `walk`: a sidewalk turns
/// the corner (one of the two has them).
#[derive(Clone, Debug, PartialEq)]
pub struct CornerPlan {
    pub a: usize,
    pub b: usize,
    pub o: Pt,
    pub ta: f64,
    pub tb: f64,
    pub walk: bool,
}

/// A junction as drawn (not a roundabout's): its middle, its arms anticlockwise, its corners.
#[derive(Clone, Debug, PartialEq)]
pub struct JunctionPlan {
    pub x: f64,
    pub z: f64,
    pub arms: Vec<ArmPlan>,
    pub corners: Vec<CornerPlan>,
}

/// A direction's left and right a quarter turn anticlockwise (x towards z) and clockwise.
pub fn turned_on([x, z]: Pt) -> Pt {
    [-z, x]
}
pub fn turned_back([x, z]: Pt) -> Pt {
    [z, -x]
}

// cache: junctions.ts `plans` (WeakMap left out; the plans are worked out per call).

/// The junctions in `list` as drawn (`roads`: the town's, the arms' `road` indexing them), roundabouts left out.
pub fn plan_junctions(list: &[Junction], roads: &[RoadPlan]) -> Vec<JunctionPlan> {
    let mut out: Vec<JunctionPlan> = Vec::new();
    for j in list {
        if j.roundabout == Some(true) || j.arms.len() < 3 {
            continue;
        }
        let mut arms: Vec<ArmPlan> = j
            .arms
            .iter()
            .map(|a| {
                let l = pmath::hypot(a.dir[0], a.dir[1]);
                let l = if l == 0.0 || l.is_nan() { 1.0 } else { l };
                let r = if a.road >= 0.0 {
                    roads.get(a.road as usize)
                } else {
                    None
                };
                let AL {
                    dir,
                    off,
                    room,
                    out,
                } = arm_line(j, [a.dir[0] / l, a.dir[1] / l], r);
                let walks = has_sidewalks(r);
                // (A one-way road's cars go out along the arm where they go the way its points run out of the junction.)
                let way = r.map_or(0, |r| oneway_of(r.kind, r.oneway));
                let flow: i8 = if way == 0 {
                    0
                } else if way == out {
                    -1
                } else {
                    1
                };
                let median = r.map_or(0.0, |r| kind_info(r.kind).median);
                ArmPlan {
                    road: a.road,
                    dir,
                    off,
                    half: a.width / 2.0,
                    walks,
                    walk_from: a.walk_from,
                    walk_to: a.walk_to,
                    stop: a.stop,
                    crosswalk: a.crosswalk.unwrap_or(walks),
                    lit: a.light.is_some(),
                    reach: a.walk_to.min(room),
                    room,
                    flow,
                    median,
                }
            })
            .collect();
        arms.sort_by(|a, b| {
            let d = pmath::atan2(a.dir[1], a.dir[0]) - pmath::atan2(b.dir[1], b.dir[0]);
            d.partial_cmp(&0.0).unwrap_or(Ordering::Equal)
        });
        let mut corners: Vec<CornerPlan> = Vec::new();
        let n = arms.len();
        for a in 0..n {
            let b = (a + 1) % n;
            let (ad, bd) = (arms[a].dir, arms[b].dir);
            let mut turn = pmath::atan2(bd[1], bd[0]) - pmath::atan2(ad[1], ad[0]);
            if turn <= 0.0 {
                turn += std::f64::consts::PI * 2.0;
            }
            if turn < CORNER_LEAST || turn > CORNER_MOST {
                continue;
            }
            // The arc's middle: `KERB_RETURN` out from both kerbs, on the corner's side of each.
            let Some(o) = offset_meet(
                ad,
                arms[a].off + arms[a].half + KERB_RETURN,
                bd,
                arms[b].half - arms[b].off + KERB_RETURN,
            ) else {
                continue;
            };
            let ta = o[0] * ad[0] + o[1] * ad[1];
            let tb = o[0] * bd[0] + o[1] * bd[1];
            // (Not round to an arm whose road ends before the corner would.)
            if ta <= 0.0 || tb <= 0.0 || ta + 0.5 > arms[a].room || tb + 0.5 > arms[b].room {
                continue;
            }
            let walk = arms[a].walks || arms[b].walks;
            corners.push(CornerPlan {
                a,
                b,
                o,
                ta,
                tb,
                walk,
            });
            arms[a].reach = arms[a].reach.max(ta + 0.5);
            arms[b].reach = arms[b].reach.max(tb + 0.5);
        }
        out.push(JunctionPlan {
            x: j.x,
            z: j.z,
            arms,
            corners,
        });
    }
    out
}

/// What `arm_line` gives: the way, the offset, the room and `out`.
struct AL {
    dir: Pt,
    off: f64,
    room: f64,
    out: i8,
}

/// An arm's line as its road runs `OFF_AT` m out along the way `dir` out of junction `j`: the way it
/// runs there, and how far to the anticlockwise side of the junction's middle (as given, no offset:
/// its road isn't there); and `out`, whether its road's points run out of the junction along it (1) or
/// in (-1).
fn arm_line(j: &Junction, dir: Pt, r: Option<&RoadPlan>) -> AL {
    let as_ = AL {
        dir,
        off: 0.0,
        room: f64::INFINITY,
        out: 1,
    };
    let Some(r) = r else { return as_ };
    if r.points.len() < 2 {
        return as_;
    }
    let (x, z) = (j.x + dir[0] * OFF_AT, j.z + dir[1] * OFF_AT);
    let ls = lengths(&r.points);
    let near = nearest(&r.points, x, z, Some(&ls));
    let (dist, s) = (near.dist, near.s);
    let end = if r.ends[0] == RoadEnd::Loop {
        f64::INFINITY
    } else {
        0.0
    };
    let at = point_at(&r.points, s, &ls);
    let (p, t) = (at.p, at.t);
    let k: i8 = if t[0] * dir[0] + t[1] * dir[1] < 0.0 {
        -1
    } else {
        1
    };
    // (How far on its road goes past there, the way out.)
    let past = if end != 0.0 {
        end
    } else if k > 0 {
        ls[ls.len() - 1] - s
    } else {
        s
    };
    let room = OFF_AT.max(OFF_AT + past);
    if dist > OFF_MOST {
        return AL {
            room: if dist > OFF_AT { f64::INFINITY } else { room },
            out: k,
            ..as_
        };
    }
    let kf = f64::from(k);
    let way: Pt = [t[0] * kf, t[1] * kf];
    if way[0] * dir[0] + way[1] * dir[1] < pmath::cos((30.0 * std::f64::consts::PI) / 180.0) {
        return AL {
            room,
            out: k,
            ..as_
        };
    }
    let n = turned_on(way);
    AL {
        dir: way,
        off: (p[0] - j.x) * n[0] + (p[1] - j.z) * n[1],
        room,
        out: k,
    }
}

/// The point (from a junction's middle) `da` m to the anticlockwise side of the line along `a`
/// and `db` m to the clockwise side of the one along `b` (None: the two run the same way).
pub fn offset_meet(a: Pt, da: f64, b: Pt, db: f64) -> Option<Pt> {
    // p · turnedOn(a) = da, p · turnedBack(b) = db.
    let (n1, n2) = (turned_on(a), turned_back(b));
    let det = n1[0] * n2[1] - n1[1] * n2[0];
    if det.abs() < 1e-6 {
        return None;
    }
    Some([
        (da * n2[1] - db * n1[1]) / det,
        (n1[0] * db - n2[0] * da) / det,
    ])
}

/// The town's junctions as drawn: the simulation's (`WorldStructure.junctions`).
pub fn junctions_of(world: &WorldStructure, roads: &[RoadPlan]) -> Vec<JunctionPlan> {
    plan_junctions(world.junctions.as_deref().unwrap_or(&[]), roads)
}

// ---- where the roads' sidewalks stop for them -----------------------------------------------

/// A stretch of an arm's side where the roads' sidewalks stop for its corner: from the junction's middle out along `dir` to `to`, on `side` (+1 anticlockwise) out to `wide` m.
#[derive(Clone, Copy, Debug)]
struct Cut {
    x: f64,
    z: f64,
    dir: Pt,
    side: f64,
    to: f64,
    wide: f64,
}

// cache: junctions.ts `cutsOf` (WeakMap left out; `JunctionCuts::of` builds a new one per call).

/// Where the roads' own sidewalks stop for the junctions' corners: along each arm on a corner's
/// side, out from the junction's middle to where its kerb meets the corner's arc (the corner's
/// sidewalk goes on round from there). Filed by 16 m cells.
pub struct JunctionCuts {
    cells: HashMap<i64, Vec<Cut>>,
}

impl JunctionCuts {
    pub fn of(list: &[JunctionPlan]) -> JunctionCuts {
        let mut me = JunctionCuts {
            cells: HashMap::new(),
        };
        for j in list {
            for c in &j.corners {
                if !c.walk {
                    continue;
                }
                let (a, b) = (&j.arms[c.a], &j.arms[c.b]);
                me.file(Cut {
                    x: j.x,
                    z: j.z,
                    dir: a.dir,
                    side: 1.0,
                    to: c.ta,
                    wide: a.off + a.half + SIDEWALK + CUT_MARGIN,
                });
                me.file(Cut {
                    x: j.x,
                    z: j.z,
                    dir: b.dir,
                    side: -1.0,
                    to: c.tb,
                    wide: b.half - b.off + SIDEWALK + CUT_MARGIN,
                });
            }
        }
        me
    }

    fn file(&mut self, c: Cut) {
        let (ex, ez) = (c.x + c.dir[0] * c.to, c.z + c.dir[1] * c.to);
        let r = c.wide;
        let (z0, z1) = (
            ((c.z.min(ez) - r) / 16.0).floor() as i64,
            ((c.z.max(ez) + r) / 16.0).floor() as i64,
        );
        let (x0, x1) = (
            ((c.x.min(ex) - r) / 16.0).floor() as i64,
            ((c.x.max(ex) + r) / 16.0).floor() as i64,
        );
        for cz in z0..=z1 {
            for cx in x0..=x1 {
                self.cells.entry(cx * 65536 + cz).or_default().push(c);
            }
        }
    }

    /// Whether a sidewalk stops at (x, z) for a junction's corner.
    pub fn cut(&self, x: f64, z: f64) -> bool {
        self.near(x, z, 0.0)
    }

    /// Whether a sidewalk stops for a junction's corner within `r` m of (x, z).
    pub fn near(&self, x: f64, z: f64, r: f64) -> bool {
        let (z0, z1) = (
            ((z - r) / 16.0).floor() as i64,
            ((z + r) / 16.0).floor() as i64,
        );
        let (x0, x1) = (
            ((x - r) / 16.0).floor() as i64,
            ((x + r) / 16.0).floor() as i64,
        );
        for cz in z0..=z1 {
            for cx in x0..=x1 {
                let Some(list) = self.cells.get(&(cx * 65536 + cz)) else {
                    continue;
                };
                for c in list {
                    let (dx, dz) = (x - c.x, z - c.z);
                    let along = dx * c.dir[0] + dz * c.dir[1];
                    // (Anticlockwise of the way out: `turned_on`.)
                    let across = (-dx * c.dir[1] + dz * c.dir[0]) * c.side;
                    let out = pmath::hypot(
                        (-along).max(0.0).max(along - c.to),
                        (-across).max(0.0).max(across - c.wide),
                    );
                    if out <= r {
                        return true;
                    }
                }
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use client_base::protocol_world::JunctionArmInfo;

    fn line(x0: f64, z0: f64, x1: f64, z1: f64, n: usize) -> Vec<Pt> {
        (0..=n)
            .map(|i| {
                [
                    x0 + (x1 - x0) * i as f64 / n as f64,
                    z0 + (z1 - z0) * i as f64 / n as f64,
                ]
            })
            .collect()
    }
    fn street() -> RoadPlan {
        road(line(0.0, 50.0, 100.0, 50.0, 100))
    }
    fn road(points: Vec<Pt>) -> RoadPlan {
        serde_json::from_value(
            serde_json::json!({ "points": points, "width": 7, "ends": ["out", "out"] }),
        )
        .unwrap()
    }
    fn arm(road: f64, dir: Pt, light: Option<f64>) -> JunctionArmInfo {
        JunctionArmInfo {
            road,
            dir,
            width: 4.3,
            walk_from: 6.0,
            walk_to: 9.0,
            stop: 9.5,
            crosswalk: None,
            light,
        }
    }
    fn close(a: f64, b: f64, d: i32) -> bool {
        (a - b).abs() < 0.5 * 10f64.powi(-d)
    }

    #[test]
    fn a_roundabout_keeps_its_own_look_no_pad_markings_or_corners() {
        let arms = (0..3)
            .map(|k| {
                arm(
                    0.0,
                    [libm::cos(f64::from(k) * 2.0), libm::sin(f64::from(k) * 2.0)],
                    None,
                )
            })
            .collect();
        let list = vec![Junction {
            x: 0.0,
            z: 0.0,
            roundabout: Some(true),
            arms,
        }];
        assert!(plan_junctions(&list, &[street()]).is_empty());
    }

    // A hand-made crossroads (the test's `only(CROSS)` without `deriveJunctions`): four corners.
    #[test]
    fn a_crossroads_has_four_corners_and_the_sidewalks_stop_for_them() {
        let roads = vec![street(), road(line(50.0, 0.0, 50.0, 100.0, 100))];
        let arms = vec![
            arm(0.0, [1.0, 0.0], Some(0.0)),
            arm(0.0, [-1.0, 0.0], Some(1.0)),
            arm(1.0, [0.0, 1.0], Some(2.0)),
            arm(1.0, [0.0, -1.0], Some(3.0)),
        ];
        let list = vec![Junction {
            x: 50.0,
            z: 50.0,
            roundabout: None,
            arms,
        }];
        let plans = plan_junctions(&list, &roads);
        assert_eq!(plans.len(), 1);
        let j = &plans[0];
        assert_eq!(j.corners.len(), 4);
        let half = 3.5 - SIDEWALK;
        for c in &j.corners {
            assert!(
                close(c.o[0].abs(), half + KERB_RETURN, 1)
                    && close(c.o[1].abs(), half + KERB_RETURN, 1)
            );
            assert!(c.walk);
        }
        let cuts = JunctionCuts::of(&plans);
        assert!(cuts.cut(50.0 + half + 1.0, 50.0 + half + 0.5));
        assert!(!cuts.cut(20.0, 20.0));
    }

    use crate::junctions_derive::{derive_junctions, plans_of};
    use crate::roads_shapes::trim_joins;

    fn kinded(points: Vec<Pt>, ends: [&str; 2], kind: Option<&str>) -> RoadPlan {
        let mut v = serde_json::json!({ "points": points, "width": 7, "ends": ends });
        if let Some(k) = kind {
            v["kind"] = k.into();
        }
        serde_json::from_value(v).unwrap()
    }
    fn t_roads() -> Vec<RoadPlan> {
        trim_joins(&[
            street(),
            kinded(
                line(50.0, 50.0, 50.0, 90.0, 40),
                ["join", "dead"],
                Some("lane"),
            ),
        ])
    }
    fn cross_roads() -> Vec<RoadPlan> {
        vec![street(), road(line(50.0, 0.0, 50.0, 100.0, 100))]
    }
    fn country_roads() -> Vec<RoadPlan> {
        vec![
            street(),
            kinded(
                line(50.0, 50.0, 50.0, 100.0, 50),
                ["join", "out"],
                Some("country"),
            ),
        ]
    }
    fn lane_off(x: f64, south: bool) -> RoadPlan {
        let pts = if south {
            line(x, 50.0, x, 90.0, 40)
        } else {
            line(x, 50.0, x, 10.0, 40)
        };
        kinded(pts, ["join", "dead"], Some("lane"))
    }
    fn near(a: f64, b: f64) -> bool {
        close(a, b, 2)
    }

    #[test]
    fn a_lane_off_a_street_is_a_t_three_arms_its_middle_on_the_street() {
        let t = t_roads();
        let js = derive_junctions(&t);
        assert_eq!(js.len(), 1);
        let j = &js[0];
        assert!(close(j.x, 50.0, 1) && close(j.z, 50.0, 1));
        assert_eq!(j.roundabout, None);
        let ways: Vec<[i64; 3]> = j
            .arms
            .iter()
            .map(|a| {
                [
                    a.dir[0].round() as i64,
                    a.dir[1].round() as i64,
                    a.road as i64,
                ]
            })
            .collect();
        for w in [[1, 0, 0], [-1, 0, 0], [0, 1, 1]] {
            assert!(ways.contains(&w), "{ways:?}");
        }
        let half = 3.5 - SIDEWALK;
        for a in &j.arms {
            assert!(near(a.width, 2.0 * half));
            assert!(near(a.walk_to - a.walk_from, CROSSWALK));
            assert!(near(a.stop - a.walk_to, STOP_PAST));
            assert!(a.walk_from >= 6.0);
            assert_eq!(a.light, None);
        }
        let zebras: Vec<[i64; 2]> = j
            .arms
            .iter()
            .filter(|a| a.crosswalk == Some(true))
            .map(|a| [a.dir[0].round() as i64, a.dir[1].round() as i64])
            .collect();
        assert_eq!(zebras, vec![[-1, 0]]);
    }

    #[test]
    fn a_crossroads_is_lit_every_arm_with_a_zebra_a_country_t_lit_but_for_the_country_road_its_arms()
     {
        let x = &derive_junctions(&cross_roads())[0];
        assert!(
            x.arms
                .iter()
                .all(|a| a.light.is_some() && a.crosswalk == Some(true))
        );
        let c = &derive_junctions(&country_roads())[0];
        assert!(c.arms.iter().all(|a| a.light.is_some()));
        assert_eq!(
            c.arms
                .iter()
                .map(|a| a.crosswalk == Some(true))
                .collect::<Vec<_>>(),
            c.arms.iter().map(|a| a.road == 0.0).collect::<Vec<_>>()
        );
    }

    #[test]
    fn two_quiet_ts_close_together_along_a_street_share_one_zebra_far_apart_one_each() {
        for south in [true, false] {
            let js = derive_junctions(&trim_joins(&[
                street(),
                lane_off(40.0, true),
                lane_off(57.0, south),
            ]));
            assert_eq!(js.len(), 2);
            let zebras: Vec<f64> = js
                .iter()
                .flat_map(|j| {
                    j.arms
                        .iter()
                        .filter(|a| a.crosswalk == Some(true))
                        .map(|a| j.x + a.dir[0] * (a.walk_from + CROSSWALK / 2.0))
                        .collect::<Vec<_>>()
                })
                .collect();
            assert_eq!(zebras.len(), 1);
            assert!(zebras[0] > 40.0 && zebras[0] < 57.0);
        }
        let far = derive_junctions(&trim_joins(&[
            street(),
            lane_off(20.0, true),
            lane_off(80.0, false),
        ]));
        assert_eq!(
            far.iter()
                .map(|j| j.arms.iter().filter(|a| a.crosswalk == Some(true)).count())
                .collect::<Vec<_>>(),
            vec![1, 1]
        );
    }

    #[test]
    fn country_roads_meeting_give_way_three_or_four_a_country_road_meeting_a_street_is_lit() {
        let country = |pts: Vec<Pt>, ends: [&str; 2]| kinded(pts, ends, Some("country"));
        let t = &derive_junctions(&[
            country(line(0.0, 50.0, 100.0, 50.0, 100), ["out", "out"]),
            country(line(50.0, 50.0, 50.0, 100.0, 50), ["join", "out"]),
        ])[0];
        assert_eq!(t.arms.len(), 3);
        assert!(
            t.arms
                .iter()
                .all(|a| a.light.is_none() && a.crosswalk != Some(true))
        );
        let x = &derive_junctions(&[
            country(line(0.0, 50.0, 100.0, 50.0, 100), ["out", "out"]),
            country(line(50.0, 0.0, 50.0, 100.0, 100), ["out", "out"]),
        ])[0];
        assert_eq!(x.arms.len(), 4);
        assert!(x.arms.iter().all(|a| a.light.is_none()));
        let c = &derive_junctions(&country_roads())[0];
        assert!(c.arms.iter().all(|a| a.light.is_some()));
    }

    #[test]
    fn two_streets_crossing_are_a_crossroads_a_country_road_joining_a_street_a_country_t() {
        assert_eq!(derive_junctions(&cross_roads())[0].arms.len(), 4);
        let plans = plans_of(&country_roads());
        assert_eq!(plans.len(), 1);
        let c = &plans[0];
        assert_eq!(c.arms.len(), 3);
        let arm = c.arms.iter().find(|a| a.road == 1.0).unwrap();
        assert!(near(arm.half, 3.5));
        assert!(!arm.walks);
        assert_eq!(c.arms.iter().filter(|a| a.walks).count(), 2);
    }

    // not ported: "junctions as drawn", "road markings" and "stop lines across every lane coming in" need
    // `roadMeshes`, `Kerb`, `walkStops`, `roadIndex` (render/shared/roads.ts) and `Geo`.
}
