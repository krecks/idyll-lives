//! The Street tool's live checks (`ui/townedit/streetLive.ts`): what a street drawn through the player's points would
//! be, worked out on every pointer move cheaply enough to keep up with it, with where it would be refused and why, so
//! the ghost shows it as the player draws.
//!
//! It takes the line and its ends exactly as `draw_street` does (`street_line`, `street_course`: the same curve, the
//! same snapping, the same T-joins), then puts the generator's rules to it in `draw_street`'s own order, using the same
//! checks for the verdict (`bends`, `room_at`, `clear_of`, `cross_water`) and finding, besides, where along the line
//! each one fails: a bend tighter than 9 m, a junction within 14 m of another, running into or alongside another road,
//! or across a green, a crossing of the water (a bridge stretch, or red where it may not be bridged), and a stretch that
//! climbs more steeply than its kind may, or that the land would need more than `CUT_MAX` m of cut or fill under. The
//! climb is a forecast, not a refusal (`slope`, apart from `why`): the settle is the judge; but a clear excess
//! (`excess`) the tool refuses up front. What it leaves to `draw_street` itself, run when the pointer rests and when
//! the street is ended (`verdict_of`): what is in the way, the roads it is split into at its bridges, the footpaths it
//! cuts and whether the network stays one.

use std::collections::BTreeSet;

use client_base::content_index::Content;
use client_base::protocol_town::{RoadEnd, RoadKind, RoadPlan};
use client_base::road_kinds::kind_info;
use client_worldgen::bridges::{DRAWN_SPAN, WaterWay, bridge_stretch, cross_water, wet_spans};
use client_worldgen::built_surface::{CUT_MAX, CUT_MAX_MOUNTAIN_ROAD, RoadProfile, profile_of};
use client_worldgen::edit::Edited;
use client_worldgen::edit::streets::{
    End, Meeting, ONE_WAY_ENDS, StreetStroke, TRAIL_APART, crossings_of, draw_street, made_kind,
    street_course, street_line, street_width,
};
use client_worldgen::land::{Land, NONE, height_at};
use client_worldgen::land_follow::{Over, OverWhat, over_words, smooth_heights};
use client_worldgen::land_masks::unrle;
use client_worldgen::roads::{
    APART, Box as RoadBox, Fit, Pt, ROOM, bends, clear_of, inside, lengths, nearest, point_at,
    room_at, tangent,
};
use client_worldgen::town_types::{NeighbourhoodDraft, Rect, Templates, plot_rect};

/// A climb this much (rise per m) past what `measureLand` allows, or cut or fill `CLEAR_CUT` m past it, is a clear
/// excess: the tool refuses the street up front rather than leave it to the settle.
pub const CLEAR_CLIMB: f64 = 0.03;
pub const CLEAR_CUT: f64 = 1.0;

/// A stretch along a live street's line (arc lengths, m) drawn otherwise than as a new street: refused, or a bridge.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stretch {
    pub from: f64,
    pub to: f64,
    pub tone: StretchTone,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StretchTone {
    Bad,
    Bridge,
}

/// Where a street would join a road, and whether there is room for a junction there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Join {
    pub at: Pt,
    pub ok: bool,
}

/// What the street drawn through some points would be, as far as the live checks tell (see the top of this file).
#[derive(Clone, Debug, PartialEq)]
pub struct LiveStreet {
    /// Its line: the new stretch of road, or, where it can't be made at all, the line as drawn.
    pub line: Vec<Pt>,
    pub width: f64,
    /// What it would be (a dead end it carries on: that road's kind), and the area it is a street of (-1: none). None:
    /// it can't be made.
    pub kind: Option<RoadKind>,
    pub area: i64,
    /// How it starts and ends. None: it can't be made.
    pub start: Option<End>,
    pub end: Option<End>,
    pub joins: Vec<Join>,
    /// The stretches drawn red or as bridges, by arc length along `line`.
    pub stretches: Vec<Stretch>,
    /// Why it would be refused (the first reason, in `draw_street`'s order); None: as far as the live checks tell, it may
    /// be drawn.
    pub why: Option<String>,
    /// Some of it looks too steep (red), and what the settle would say of it: a forecast, not a refusal.
    pub steep: bool,
    pub slope: Option<String>,
    /// The steepest it would climb (rise per m, as `measureLand` measures it), out of the town's and the villages' boxes.
    pub climb: f64,
    /// It is clearly too steep: the tool refuses it with `slope`.
    pub excess: bool,
    /// Why it can't be ended where it ends yet, though nothing is wrong with it so far.
    pub open: Option<String>,
    /// It ends on a road, or at the world's edge: it is finished there.
    pub reached: bool,
    /// The road its far end (by the last point drawn) joins or carries on; -1: none (the edge, or the open).
    pub finish_on: i64,
    /// Its bridges' lengths over the water (m), those it may have.
    pub bridges: Vec<f64>,
}

/// What the live checks keep of a plan draft (made once per draft: the pointer asks many times over).
pub struct LiveContext {
    /// The water's 1 m tiles, unpacked.
    wet: Option<Vec<u8>>,
    /// The land the town is laid on as the settle measures a new road against it (`settled_land`; none in a classic world).
    land: Option<Land>,
    mountains: bool,
    plots: Vec<Rect>,
}

/// `land` as the settle measures a new road's cut and fill against it: its dry heights with the finer hills smoothed
/// out (`smooth_heights`), as `gentleUnder` smooths the land under anything built before the town is graded in.
fn settled_land(land: &Land) -> Land {
    let smooth = smooth_heights(land);
    let mut h = land.h.clone();
    for k in 0..h.len() {
        if land.wl[k] == NONE || land.wl[k] <= land.h[k] {
            h[k] = client_base::js::round(smooth[k] as f64 * 100.0).clamp(-32767.0, 32767.0) as i16;
        }
    }
    Land { h, ..land.clone() }
}

impl LiveContext {
    /// What the live checks keep of `draft` (`t` for its lots' rectangles). The smoothed land takes tens of
    /// milliseconds on a big world: make it before the first pointer move asks (`warm_live`).
    pub fn new(draft: &NeighbourhoodDraft, t: &Templates) -> Self {
        let open = draft.open.as_ref();
        LiveContext {
            wet: open.map(|o| unrle(&o.water, (draft.width * draft.depth) as usize)),
            land: open.and_then(|o| o.land.as_ref()).map(settled_land),
            mountains: draft
                .world
                .as_ref()
                .and_then(|w| w.options.as_ref())
                .is_some_and(|o| o.hills == client_base::protocol_town::Hills::Mountains),
            plots: draft.slots.iter().map(|s| plot_rect(t, s)).collect(),
        }
    }
}

/// A `draw_street` refusal of a street that is not finished rather than one that may not be: it reaches no road yet,
/// its dead end is longer than a court, or it is one-way with an end on no road yet.
pub fn unfinished(why: &str) -> bool {
    why == "it joins none of the roads"
        || why.contains("past the last road it meets")
        || why.starts_with("a bridge needs a road on at each end")
        || why == ONE_WAY_ENDS
}

/// Stretches merged where they meet or overlap (of one tone), and clamped to `[0, L]`.
fn merged(list: &[Stretch], l: f64) -> Vec<Stretch> {
    let mut out: Vec<Stretch> = Vec::new();
    for tone in [StretchTone::Bridge, StretchTone::Bad] {
        let mut of: Vec<Stretch> = list
            .iter()
            .filter(|s| s.tone == tone)
            .map(|s| Stretch {
                from: s.from.max(0.0),
                to: s.to.min(l),
                tone,
            })
            .filter(|s| s.to > s.from)
            .collect();
        of.sort_by(|a, b| a.from.total_cmp(&b.from));
        for s in of {
            match out.last_mut() {
                Some(last) if last.tone == tone && s.from <= last.to + 0.5 => {
                    last.to = last.to.max(s.to)
                }
                _ => out.push(s),
            }
        }
    }
    out
}

/// Where along `pts` it bends tighter than 9 m (arc lengths), stepping as `roads.ts` `bends` does.
fn tight_at(pts: &[Pt]) -> Vec<Stretch> {
    let ls = lengths(pts);
    let l = ls[ls.len() - 1];
    let mut out = Vec::new();
    let mut prev: Option<Pt> = None;
    let mut s = 0.0;
    while s + 3.0 <= l + 1e-6 {
        let a = point_at(pts, s, &ls).p;
        let b = point_at(pts, l.min(s + 3.0), &ls).p;
        let h = (b[0] - a[0]).hypot(b[1] - a[1]);
        let h = if h == 0.0 { 1.0 } else { h };
        let t: Pt = [(b[0] - a[0]) / h, (b[1] - a[1]) / h];
        if let Some(p) = prev
            && (p[0] * t[1] - p[1] * t[0])
                .atan2(p[0] * t[0] + p[1] * t[1])
                .abs()
                > 3.0 / 9.0
        {
            out.push(Stretch {
                from: s - 4.0,
                to: s + 4.0,
                tone: StretchTone::Bad,
            });
        }
        prev = Some(t);
        s += 3.0;
    }
    out
}

/// Where along `pts` it is not clear of the roads and greens (as `clear_of` judges each point: arc lengths).
#[allow(clippy::too_many_arguments)]
fn unclear_at(
    pts: &[Pt],
    width: f64,
    roads: &[RoadPlan],
    m: &Meeting,
    greens: &[Vec<Pt>],
    from: i64,
    to: i64,
    apart: f64,
) -> Vec<Stretch> {
    let ls = lengths(pts);
    let l = ls[ls.len() - 1];
    let widest = roads.iter().fold(width, |a, r| a.max(r.width));
    let mut out = Vec::new();
    for i in 0..pts.len() {
        let [x, z] = pts[i];
        let (s, u) = (ls[i], l - ls[i]);
        let mut bad = s > 4.0 && u > 4.0 && greens.iter().any(|g| inside(g, x, z));
        let t = tangent(pts, i, 1);
        for (r, near) in m.index.around(x, z, widest / 2.0 + apart) {
            if bad {
                break;
            }
            if m.crossable(r) {
                continue;
            }
            let clear = roads[r].width / 2.0 + width / 2.0 + 1.0;
            let free = clear * 1.8 + 1.0;
            if near.dist < clear
                && !((r as i64 == from && s < free) || (r as i64 == to && u < free))
            {
                bad = true;
            } else if s > 20.0
                && u > 20.0
                && near.dist < roads[r].width / 2.0 + apart
                && (t[0] * near.t[0] + t[1] * near.t[1]).abs()
                    > (35.0 * std::f64::consts::PI / 180.0).cos()
            {
                let q = point_at(&roads[r].points, near.s, &lengths(&roads[r].points)).p;
                if ((x - q[0]) * near.t[0] + (z - q[1]) * near.t[1]).abs() < near.dist * 0.5 {
                    bad = true;
                }
            }
        }
        if bad {
            out.push(Stretch {
                from: s - 2.0,
                to: s + 2.0,
                tone: StretchTone::Bad,
            });
        }
    }
    out
}

/// The lots under a line (within its width and 1.5 m, as `draw_street` clears them), of those whose rectangles `plots`
/// near `box`.
fn under_line(plots: &[Rect], pts: &[Pt], half: f64) -> BTreeSet<usize> {
    let fold =
        |k: usize, f: fn(f64, f64) -> f64, init: f64| pts.iter().fold(init, |a, p| f(a, p[k]));
    let bx = [
        fold(0, f64::min, f64::INFINITY) - half,
        fold(1, f64::min, f64::INFINITY) - half,
        fold(0, f64::max, f64::NEG_INFINITY) + half,
        fold(1, f64::max, f64::NEG_INFINITY) + half,
    ];
    let mut out = BTreeSet::new();
    for (i, r) in plots.iter().enumerate() {
        if r.x > bx[2] || r.x + r.w < bx[0] || r.z > bx[3] || r.z + r.d < bx[1] {
            continue;
        }
        for &[x, z] in pts {
            if ((r.x - x).max(0.0).max(x - r.x - r.w)).hypot((r.z - z).max(0.0).max(z - r.z - r.d))
                < half
            {
                out.insert(i);
                break;
            }
        }
    }
    out
}

/// A live street that can't be made at all: the line as drawn (or shaped), red, and why.
fn cannot(line: Vec<Pt>, width: f64, why: String) -> LiveStreet {
    let l = if line.len() > 1 {
        let ls = lengths(&line);
        ls[ls.len() - 1]
    } else {
        0.0
    };
    LiveStreet {
        line,
        width,
        kind: None,
        area: -1,
        start: None,
        end: None,
        joins: Vec::new(),
        stretches: if l > 0.0 {
            vec![Stretch {
                from: 0.0,
                to: l,
                tone: StretchTone::Bad,
            }]
        } else {
            Vec::new()
        },
        why: Some(why),
        steep: false,
        slope: None,
        climb: 0.0,
        excess: false,
        open: None,
        reached: false,
        finish_on: -1,
        bridges: Vec::new(),
    }
}

/// What a street drawn is asked to be (as `draw_street` takes it, `StreetStroke`): its `kind` (`asked`: the card's own
/// choice, `StreetStroke::asked`), clearing what is in its way (`clear`, the default) or not, and one-way (`oneway`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StreetOptions {
    pub kind: RoadKind,
    pub clear: bool,
    pub asked: bool,
    pub oneway: Option<i8>,
}

impl StreetOptions {
    /// A street of `kind`, clearing what is in its way.
    pub fn of(kind: RoadKind) -> Self {
        StreetOptions {
            kind,
            clear: true,
            asked: false,
            oneway: None,
        }
    }
}

fn kind_word(k: RoadKind) -> &'static str {
    match k {
        RoadKind::Street => "street",
        RoadKind::Lane => "lane",
        RoadKind::Country => "country",
        RoadKind::Trail => "trail",
        RoadKind::Avenue => "avenue",
        RoadKind::Motorway => "motorway",
        RoadKind::Ramp => "ramp",
    }
}

fn on_road(e: End) -> bool {
    e != End::Free
}

fn road_of(e: End) -> Option<usize> {
    match e {
        End::Join(r) | End::Extend(r, _) => Some(r),
        _ => None,
    }
}

/// The street drawn through `points` on `draft` as the live checks see it (see the top of this file), asked as `ask`
/// says; one-way, it is open till it ends on a road at both ends.
pub fn live_street(
    draft: &NeighbourhoodDraft,
    c: &LiveContext,
    points: &[Pt],
    ask: StreetOptions,
) -> LiveStreet {
    let StreetOptions {
        kind,
        clear,
        asked,
        oneway,
    } = ask;
    let trail = kind == RoadKind::Trail;
    let width = street_width(kind);
    let (w, d) = (draft.width, draft.depth);
    let shaped = match street_line(points, w, d, width) {
        Ok(s) => s,
        Err(why) => return cannot(points.to_vec(), width, why),
    };
    let meet = Meeting::new(&draft.roads, trail, width);
    let course = match street_course(&meet, &shaped) {
        Ok(c) => c,
        Err(why) => return cannot(shaped.points, width, why),
    };
    let roads = &draft.roads;
    let named = |r: usize| roads[r].name.clone().unwrap_or_else(|| "a road".into());
    let client_worldgen::edit::streets::StreetCourse {
        start,
        end,
        junctions,
        part,
        head,
        foot,
        ..
    } = course;
    let ls = lengths(&part);
    let l = ls[ls.len() - 1];
    let mut list: Vec<Stretch> = Vec::new();
    let mut why: Option<String> = None;
    macro_rules! refuse {
        ($reason:expr, $wh:expr $(,)?) => {{
            let reason: String = $reason;
            why.get_or_insert(reason);
            list.extend_from_slice($wh);
        }};
    }
    let dist = |a: Pt, b: Pt| (a[0] - b[0]).hypot(a[1] - b[1]);
    let near = |p: Pt| {
        if dist(p, part[0]) <= dist(p, part[part.len() - 1]) {
            0.0
        } else {
            l
        }
    };
    let by = |p: Pt, reach: f64| {
        let s = near(p);
        Stretch {
            from: s - reach,
            to: s + reach,
            tone: StretchTone::Bad,
        }
    };

    // ---- the generator's rules, in draw_street's order ----
    let mut around: Vec<Pt> =
        head[head.len().saturating_sub(20)..head.len().saturating_sub(1)].to_vec();
    around.extend(&part);
    around.extend(foot.iter().skip(1).take(19));
    if bends(&around).tight {
        let at = tight_at(&part);
        let wh = if !at.is_empty() {
            at
        } else if !head.is_empty() {
            vec![Stretch {
                from: 0.0,
                to: 8.0,
                tone: StretchTone::Bad,
            }]
        } else {
            vec![Stretch {
                from: l - 8.0,
                to: l,
                tone: StretchTone::Bad,
            }]
        };
        refuse!("it bends tighter than 9 m".into(), &wh[..]);
    }
    let mut joins: Vec<Join> = Vec::new();
    let skip = |r: usize| meet.crossable(r);
    for &(at, road) in &junctions {
        let ok = room_at(&meet.index, at, &[road], Some(&skip));
        joins.push(Join { at, ok });
        if !ok {
            refuse!(
                format!(
                    "it meets {} within {} m of another junction",
                    named(road),
                    client_base::js::number_to_string(ROOM)
                ),
                &[by(at, ROOM)],
            );
        }
    }
    if matches!(start, End::Extend(..)) {
        joins.push(Join {
            at: part[0],
            ok: true,
        });
    }
    if matches!(end, End::Extend(..)) {
        joins.push(Join {
            at: part[part.len() - 1],
            ok: true,
        });
    }
    if junctions.len() == 2 && dist(junctions[0].0, junctions[1].0) < ROOM {
        refuse!(
            format!(
                "its two junctions are within {} m of each other",
                client_base::js::number_to_string(ROOM)
            ),
            &[Stretch {
                from: 0.0,
                to: l,
                tone: StretchTone::Bad
            }],
        );
    }
    let from_road = road_of(start).map_or(-1, |r| r as i64);
    let to_road = road_of(end).map_or(-1, |r| r as i64);
    let fit = Fit {
        box_: RoadBox { w, d },
        margin: Some(-0.5),
        greens: Some(draft.greens.clone()),
    };
    let apart = if trail { TRAIL_APART } else { APART };
    if !clear_of(
        &part,
        width,
        roads,
        &meet.index,
        &fit,
        from_road,
        to_road,
        apart,
        Some(&skip),
    ) {
        let at = unclear_at(
            &part,
            width,
            roads,
            &meet,
            &draft.greens,
            from_road,
            to_road,
            apart,
        );
        let wh = if at.is_empty() {
            vec![Stretch {
                from: 0.0,
                to: l,
                tone: StretchTone::Bad,
            }]
        } else {
            at
        };
        if part.iter().enumerate().any(|(i, &[x, z])| {
            ls[i] > 4.0 && l - ls[i] > 4.0 && draft.greens.iter().any(|g| inside(g, x, z))
        }) {
            refuse!("it runs across a green".into(), &wh);
        } else if !clear_of(
            &part,
            width,
            roads,
            &meet.index,
            &fit,
            from_road,
            to_road,
            0.0,
            Some(&skip),
        ) {
            refuse!("it runs into another road".into(), &wh);
        } else {
            refuse!(
                format!(
                    "it runs closer than {} m alongside another road",
                    client_base::js::number_to_string(apart)
                ),
                &wh,
            );
        }
    }

    // ---- what it would be ----
    let (made, area): (RoadKind, i64) = if let End::Extend(r, _) = start {
        (
            roads[r].kind.unwrap_or(RoadKind::Street),
            roads[r].area.map_or(-1, |a| a as i64),
        )
    } else {
        let (k, a) = made_kind(draft, &part, kind, asked);
        (k, a.map_or(-1, |a| a as i64))
    };

    // ---- the water: a bridge over each crossing (the last first, as draw_street bridges them) ----
    let mut bridges: Vec<f64> = Vec::new();
    let mut decks: Vec<Stretch> = Vec::new();
    let mut bridge_open: Option<String> = None;
    if let Some(wet) = c.wet.as_deref() {
        let spans = wet_spans(&part, wet, w, d);
        if !spans.is_empty() && trail {
            let wh: Vec<Stretch> = spans
                .iter()
                .map(|s| Stretch {
                    from: s[0],
                    to: s[1],
                    tone: StretchTone::Bad,
                })
                .collect();
            refuse!("a footpath does not cross the water".into(), &wh);
        } else if !spans.is_empty() {
            // (Not the dead ends it carries on: they are of the road it makes.)
            let base = if let End::Extend(r, _) = start {
                Some(r)
            } else {
                None
            };
            let merging = match (start, end) {
                (End::Extend(..), End::Extend(r, _)) => Some(r),
                _ => None,
            };
            let others: Vec<RoadPlan> = roads
                .iter()
                .enumerate()
                .filter(|(i, _)| Some(*i) != base && Some(*i) != merging && !meet.crossable(*i))
                .map(|(_, r)| r.clone())
                .collect();
            // (What the street clears is out of the bridge's way; what it doesn't, stays.)
            let gone = if clear {
                under_line(&c.plots, &part, width / 2.0 + 1.5)
            } else {
                BTreeSet::new()
            };
            let plots: Vec<Rect> = c
                .plots
                .iter()
                .enumerate()
                .filter(|(i, _)| !gone.contains(i))
                .map(|(_, r)| r.clone())
                .collect();
            let join = |e: End| {
                if matches!(e, End::Join(_) | End::Extend(..)) {
                    RoadEnd::Join
                } else {
                    RoadEnd::Dead
                }
            };
            let ends = [join(start), join(end)];
            // (Each crossing laid on the line as drawn up to it, as draw_street lays it on the road before the bridges
            // after it.)
            let mut line: Vec<Pt> = part.clone();
            let mut first = true;
            let mut crossings = crossings_of(&spans);
            crossings.reverse();
            for span in crossings {
                let [a, b] = bridge_stretch(l, span);
                let way = WaterWay {
                    wet,
                    w,
                    d,
                    roads: &others,
                    plots: &plots,
                    land: draft.open.as_ref().and_then(|o| o.land.as_ref()),
                    most: DRAWN_SPAN,
                };
                let crossed = cross_water(
                    &line,
                    if first {
                        ends
                    } else {
                        [ends[0], RoadEnd::Join]
                    },
                    span,
                    &way,
                );
                first = false;
                let crossed = match crossed {
                    Ok(c) => c,
                    Err(e) => {
                        // (One wanting a road on beyond it is a street not finished yet: said, not drawn red.)
                        if e.starts_with("a bridge needs a road on at each end") {
                            bridge_open.get_or_insert(e);
                        } else {
                            refuse!(
                                e,
                                &[Stretch {
                                    from: a,
                                    to: b,
                                    tone: StretchTone::Bad
                                }]
                            );
                        }
                        continue;
                    }
                };
                let fit = &crossed.fit;
                list.push(Stretch {
                    from: fit.a,
                    to: fit.b,
                    tone: StretchTone::Bridge,
                });
                // (Its deck, where the land under it is not judged: along the line as drawn, where the deck's ends
                // are nearest.)
                let bl = lengths(&crossed.bridge);
                let deck = fit.deck.unwrap_or([0.0, 0.0]);
                let (d0, d1) = (
                    point_at(&crossed.bridge, deck[0], &bl).p,
                    point_at(&crossed.bridge, deck[1], &bl).p,
                );
                let (s0, s1) = (
                    nearest(&part, d0[0], d0[1], Some(&ls)).s,
                    nearest(&part, d1[0], d1[1], Some(&ls)).s,
                );
                decks.push(Stretch {
                    from: s0.min(s1),
                    to: s0.max(s1),
                    tone: StretchTone::Bridge,
                });
                let water = wet_spans(&crossed.bridge, wet, w, d);
                bridges.insert(
                    0,
                    client_base::js::round(match (water.first(), water.last()) {
                        (Some(f), Some(la)) => la[1] - f[0],
                        _ => 0.0,
                    }),
                );
                if let Some(before) = crossed.before {
                    line = before;
                }
            }
        }
    }

    // ---- the land: no steeper than its kind may climb, and no more cut or fill under it than the settle allows ----
    let mut slope: Option<String> = None;
    let (mut climb, mut excess) = (0.0, false);
    if let Some(land) = c.land.as_ref().filter(|_| made != RoadKind::Trail) {
        let most = if c.mountains && made == RoadKind::Country {
            CUT_MAX_MOUNTAIN_ROAD
        } else {
            CUT_MAX
        };
        let held = |e: End, p: Pt| {
            if matches!(e, End::Join(_) | End::Extend(..)) {
                Some(height_at(land, p[0], p[1]))
            } else {
                None
            }
        };
        let profile = profile_of(
            &part,
            made,
            land,
            (held(start, part[0]), held(end, part[part.len() - 1])),
        );
        let boxes = draft.open.as_ref().map_or(&[][..], |o| &o.areas[..]);
        let judged: Vec<bool> = (0..profile.s.len())
            .map(|i| {
                !boxes.iter().any(|b| {
                    profile.x[i] >= b.x
                        && profile.x[i] <= b.x + b.w
                        && profile.z[i] >= b.z
                        && profile.z[i] <= b.z + b.d
                })
            })
            .collect();
        let climbs = climb_of(&profile, made, Some(&judged));
        climb = climbs.steepest;
        let mut wh: Vec<Stretch> = climbs
            .over
            .iter()
            .map(|&[from, to]| Stretch {
                from,
                to,
                tone: StretchTone::Bad,
            })
            .collect();
        let mut cut = 0.0f64;
        for i in 0..profile.s.len() {
            let s = profile.s[i];
            if !judged[i]
                || profile.cut[i].abs() <= most
                || decks.iter().any(|dk| s >= dk.from && s <= dk.to)
            {
                continue;
            }
            cut = cut.max(profile.cut[i].abs());
            wh.push(Stretch {
                from: s - 1.5,
                to: s + 1.5,
                tone: StretchTone::Bad,
            });
        }
        let grade = kind_info(Some(made)).grade;
        if !climbs.over.is_empty() {
            slope = Some(over_words(
                &Over {
                    what: OverWhat::Climb,
                    by: climb,
                    most: grade,
                },
                "it",
                kind_word(made),
            ));
        } else if cut > 0.0 {
            slope = Some(over_words(
                &Over {
                    what: OverWhat::Cut,
                    by: cut,
                    most,
                },
                "it",
                kind_word(made),
            ));
        }
        excess = climb > grade + 0.01 + CLEAR_CLIMB || cut > most + CLEAR_CUT;
        list.extend(wh);
    }

    // ---- whether it may end where it ends ----
    let open = if !on_road(start) && !on_road(end) {
        Some("it joins no road yet: start or end it on one".to_string())
    } else if bridge_open.is_some() {
        bridge_open
    } else if oneway.is_some() && !trail && (!on_road(start) || !on_road(end)) {
        Some(ONE_WAY_ENDS.to_string())
    } else {
        None
    };
    // (Its far end is the one nearest the last point drawn: a dead end it carries on is its start, whichever end the
    // player drew it from.)
    let last = points[points.len() - 1];
    let far = if near(last) == 0.0 { start } else { end };
    let reached = on_road(far);
    let finish_on = road_of(far).map_or(-1, |r| r as i64);
    let stretches = merged(&list, l);
    LiveStreet {
        line: part,
        width,
        kind: Some(made),
        area,
        start: Some(start),
        end: Some(end),
        joins,
        stretches,
        why,
        steep: slope.is_some(),
        slope,
        climb,
        excess,
        open,
        reached,
        finish_on,
        bridges,
    }
}

/// How steeply a road's profile climbs, as `measureLand` measures a road of `kind`: the steepest rise per m between
/// samples more than half a metre apart, and the stretches between them steeper than the kind's grade by more than 1 %
/// (arc lengths). `judged`: per sample, whether it counts (a step counts where both its samples do; all, if not given).
pub struct Climb {
    pub steepest: f64,
    pub over: Vec<[f64; 2]>,
}

pub fn climb_of(profile: &RoadProfile, kind: RoadKind, judged: Option<&[bool]>) -> Climb {
    let (s, y) = (&profile.s, &profile.y);
    let grade = kind_info(Some(kind)).grade;
    let mut steepest = 0.0f64;
    let mut over = Vec::new();
    for k in 0..s.len().saturating_sub(1) {
        if s[k + 1] - s[k] <= 0.5 || judged.is_some_and(|j| !(j[k] && j[k + 1])) {
            continue;
        }
        let g = (y[k + 1] - y[k]).abs() / (s[k + 1] - s[k]);
        steepest = steepest.max(g);
        if g > grade + 0.01 {
            over.push([s[k], s[k + 1]]);
        }
    }
    Climb { steepest, over }
}

/// `draw_street`'s own verdict on the street drawn through `points`, asked as `ask` says, its names from `seed` (no
/// homes along it: what it would be, not what it fills).
pub fn verdict_of(
    draft: &NeighbourhoodDraft,
    t: &Templates,
    content: &Content,
    points: &[Pt],
    ask: StreetOptions,
    seed: f64,
) -> Edited {
    draw_street(
        draft,
        t,
        content,
        &StreetStroke {
            points: points.to_vec(),
            kind: ask.kind,
            asked: ask.asked,
            oneway: ask.oneway,
            clear: ask.clear,
            fill: false,
            seed,
        },
    )
}

/// The roads a street drawn on `before` made (`after.made`: its own pieces, not the footpaths it cut), else those
/// `after.draft` has that `before` hasn't (by the road itself: the edits keep the roads they leave as they were).
pub fn new_roads(
    before: &NeighbourhoodDraft,
    after_draft: &NeighbourhoodDraft,
    made: Option<&[usize]>,
) -> Vec<usize> {
    if let Some(m) = made {
        return m.to_vec();
    }
    after_draft
        .roads
        .iter()
        .enumerate()
        .filter(|(_, r)| !before.roads.contains(r))
        .map(|(i, _)| i)
        .collect()
}

/// A run of a live line: its points and its tone.
#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    pub points: Vec<Pt>,
    pub tone: RunTone,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunTone {
    New,
    Bad,
    Bridge,
}

/// `line` split into runs by `stretches` (arc lengths): each run's points (the cut points put in) and its tone, a
/// refused stretch over a bridge's, a bridge's over the new street's.
pub fn runs_of(line: &[Pt], stretches: &[Stretch]) -> Vec<Run> {
    if line.len() < 2 {
        return Vec::new();
    }
    let ls = lengths(line);
    let l = ls[ls.len() - 1];
    let tone_at = |s: f64| {
        let has = |t: StretchTone| {
            stretches
                .iter()
                .any(|x| x.tone == t && s >= x.from && s <= x.to)
        };
        if has(StretchTone::Bad) {
            RunTone::Bad
        } else if has(StretchTone::Bridge) {
            RunTone::Bridge
        } else {
            RunTone::New
        }
    };
    let mut cuts: Vec<f64> = vec![0.0, l];
    for x in stretches {
        for s in [x.from, x.to] {
            if s > 0.0 && s < l {
                cuts.push(s);
            }
        }
    }
    cuts.sort_by(|a, b| a.total_cmp(b));
    cuts.dedup();
    let mut out: Vec<Run> = Vec::new();
    for k in 0..cuts.len().saturating_sub(1) {
        let (a, b) = (cuts[k], cuts[k + 1]);
        if b - a < 0.05 {
            continue;
        }
        let tone = tone_at((a + b) / 2.0);
        let mut pts: Vec<Pt> = vec![point_at(line, a, &ls).p];
        for i in 0..line.len() {
            if ls[i] > a + 0.01 && ls[i] < b - 0.01 {
                pts.push(line[i]);
            }
        }
        pts.push(point_at(line, b, &ls).p);
        match out.last_mut() {
            Some(last) if last.tone == tone => last.points.extend(pts.into_iter().skip(1)),
            _ => out.push(Run { points: pts, tone }),
        }
    }
    out
}

/// A stretch the last street drawn was made as.
#[derive(Clone, Debug, PartialEq)]
pub struct DrawnStretch {
    pub road: usize,
    pub name: String,
    pub deck: bool,
}

/// The stretches the last street drawn was made as (`streetChoice.drawn`), while `draft` still has them all as they
/// were named; none for a street not split.
pub fn drawn_stretches(roads: &[RoadPlan], drawn: &[(usize, String)]) -> Vec<DrawnStretch> {
    if drawn.len() < 2
        || drawn.iter().any(|(r, name)| {
            roads
                .get(*r)
                .is_none_or(|x| x.name.as_deref().unwrap_or("") != name)
        })
    {
        return Vec::new();
    }
    drawn
        .iter()
        .map(|(road, name)| DrawnStretch {
            road: *road,
            name: name.clone(),
            deck: roads[*road].bridge.is_some(),
        })
        .collect()
}
