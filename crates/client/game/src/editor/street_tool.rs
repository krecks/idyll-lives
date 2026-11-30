//! The Street tool (`ui/townedit/streetTool.ts`): draws a street, lane, avenue, country road or footpath
//! (`streets::draw_street`), one-way or not, as its card (`StreetChoice`) asks. Clicks set its points, or a drag draws
//! it freehand. The pointer is pulled to a road, a dead end or the world's edge within `PULL_PX` CSS px
//! (`Meeting::magnet`, 10 to 40 m; once a street is begun, only where the street would not be refused there). It is
//! drawn as soon as it reaches a road (or the world's edge); Enter or a double click ends it where it is (Enter: where
//! the pointer rests, as the hint says), carried on to a road within `AUTO_JOIN` m ahead (or nearby) if it may be
//! (`carry_on`), else as a dead end. Backspace takes the last point back, Esc drops it. The street drawn is picked, so
//! its card shows; one split at its bridges, the stretch nearest the last click (`stretch_near`). What goes along it is
//! the card's choice: homes from the lot mix (`draw_street`'s fill), the town's other buildings, or both
//! (`buildup::built_along`, in the same edit: one undo takes the street and what stands along it).
//!
//! As the pointer moves, the street it would make is drawn as a ghost (`street_live`): blue where it may go, its bridges
//! pale, red where it may not (or is too steep) with why under the tools, a mark where it would join a road, and the road
//! it would finish on green; a one-way street, arrows along it the way cars will go (`arrow_ghosts`). Once the pointer
//! rests (`REST` ms), `draw_street` itself is asked, which also says what is in its way (greyed) and anything the live
//! checks leave to it. A street clearly too steep (`LiveStreet::excess`) is refused when ended, not left to the settle.
//!
//! The tool's state, apart from the editor (`StreetDrawing`), is plain: the tests drive it.

use std::sync::Arc;

use client_base::protocol_town::{RoadKind, RoadPlan};
use client_base::render_types::{GhostLot, GhostLotTone, GhostRoad, GhostRoadTone};
use client_base::road_kinds::{kind_info, oneway_of};
use client_worldgen::edit::Edited;
use client_worldgen::edit::buildup::{BuildMode, built_along};
use client_worldgen::edit::streets::{End, Magnet, Meeting, SNAP, street_width, streets_bare};
use client_worldgen::roads::{Pt, lengths, nearest, point_at};
use client_worldgen::town_types::{NeighbourhoodDraft, Templates};

use super::ghosts::{PartialGhosts, lot_box, road_ghost};
use super::street_live::{
    LiveContext, LiveStreet, RunTone, StreetOptions, live_street, new_roads, runs_of, unfinished,
    verdict_of,
};
use super::tools::{Along, Choices, StageTool, TownEditor, along_for, fills_homes};
use super::words::sentence;

/// A press moves less than this (CSS px) and it is a click, not a drag.
const CLICK: f64 = 4.0;
/// A second click this soon (ms) and this near the first (CSS px) is a double click.
const DOUBLE_MS: f64 = 350.0;
const DOUBLE_PX: f64 = 6.0;
/// A freehand drag sets a point every this far over the ground (m).
const FREEHAND: f64 = 2.0;
/// How long the pointer rests (ms) before `draw_street` itself is asked about the street under it.
pub const REST: f64 = 140.0;
/// A join's mark: a square this wide (m).
const MARK: f64 = 4.5;
/// The magnet pulls the pointer this far (CSS px) to a road, a dead end or the world's edge, between `PULL_LEAST` and
/// `PULL_MOST` m.
const PULL_PX: f64 = 28.0;
const PULL_LEAST: f64 = 10.0;
const PULL_MOST: f64 = 40.0;
/// Nothing pulls the pointer back to the road (or the edge) a street starts on within this of its start (m).
const PULL_FROM_START: f64 = 30.0;
/// Enter or a double click carries a street on to a road this near its last point (m).
pub const AUTO_JOIN: f64 = 24.0;
/// How far either side of a point (CSS px) the ground is measured for its scale, where the editor gives none.
const SCALE_SPAN: f64 = 4.0;

/// The line under the tools while the town has no road a car drives (after Clear all: `streets_bare`).
pub const FIRST_STREET: &str = "Draw the first street from road to road: start it at the edge of the world, where the roads come in, and carry it on to the edge again (or to another road), so the town has a way out.";

/// What the street being drawn asks `draw_street` for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StreetAsk {
    pub kind: RoadKind,
    /// The kind is the card's own choice, not `auto` (`StreetStroke::asked`: a street or a lane stays one out of town).
    pub asked: bool,
    pub clear: bool,
    /// What goes along it, as the card asks (`Auto`: by where it runs, `along_for`).
    pub along: Along,
    /// One-way (`StreetStroke::oneway`): +1 the way it is drawn, -1 against it.
    pub oneway: Option<i8>,
}

impl StreetAsk {
    fn options(&self) -> StreetOptions {
        StreetOptions {
            kind: self.kind,
            clear: self.clear,
            asked: self.asked,
            oneway: self.oneway,
        }
    }
}

/// What the card asks for now.
pub fn ask_of(c: &Choices) -> StreetAsk {
    StreetAsk {
        kind: c.street.stroke_kind(),
        asked: c.street.kind != super::tools::StreetKindChoice::Auto,
        clear: c.street.clear,
        along: c.street.along,
        oneway: c.street.stroke_way(),
    }
}

/// A street being drawn: the points set, and where the pointer is (the line's last point while it moves). No editor in
/// it: what it would make is asked of it (`live`, `ghosts`, `line`).
#[derive(Clone, Debug, Default)]
pub struct StreetDrawing {
    pub points: Vec<Pt>,
    pub cursor: Option<Pt>,
}

impl StreetDrawing {
    pub fn drawing(&self) -> bool {
        !self.points.is_empty()
    }

    /// The line as it stands: the points set, and the pointer's (if it is over the ground).
    pub fn line(&self) -> Vec<Pt> {
        let mut l = self.points.clone();
        l.extend(self.cursor);
        l
    }

    pub fn add(&mut self, p: Pt) {
        if let Some(last) = self.points.last()
            && (p[0] - last[0]).hypot(p[1] - last[1]) < 0.5
        {
            return;
        }
        self.points.push(p);
    }

    /// The last point taken back (Backspace): true if there was one.
    pub fn back(&mut self) -> bool {
        self.points.pop().is_some()
    }

    pub fn clear(&mut self) {
        self.points.clear();
        self.cursor = None;
    }
}

/// A join's mark: a small square round it (a lot outline, as the ghosts have them).
fn mark(at: Pt, ok: bool) -> GhostLot {
    GhostLot {
        x: at[0] - MARK / 2.0,
        z: at[1] - MARK / 2.0,
        w: MARK,
        d: MARK,
        tone: if ok {
            GhostLotTone::New
        } else {
            GhostLotTone::Bad
        },
    }
}

fn meeting_of(draft: &NeighbourhoodDraft, kind: RoadKind) -> Meeting<'_> {
    Meeting::new(&draft.roads, kind == RoadKind::Trail, street_width(kind))
}

/// A one-way street's arrows are this far apart along it (m), the first half that in; each this long and this wide (m).
const ARROW_EVERY: f64 = 18.0;
const ARROW_LENGTH: f64 = 3.2;
const ARROW_WIDE: f64 = 2.4;

/// Arrows along `line` the way cars go (`way`: +1 the way its points run, -1 against them), each a chevron of two
/// strokes as ghost ribbons; none for a two-way street.
pub fn arrow_ghosts(line: &[Pt], way: i8, tone: GhostRoadTone) -> Vec<GhostRoad> {
    if way == 0 || line.len() < 2 {
        return Vec::new();
    }
    let ls = lengths(line);
    let l = ls[ls.len() - 1];
    let n = (l / ARROW_EVERY).floor().max(1.0) as usize;
    let way = way as f64;
    (0..n)
        .map(|k| {
            let at = point_at(line, (l * (k as f64 + 0.5)) / n as f64, &ls);
            let (p, t) = (at.p, at.t);
            let (dx, dz) = (t[0] * way, t[1] * way);
            let tip = [
                p[0] + dx * ARROW_LENGTH / 2.0,
                p[1] + dz * ARROW_LENGTH / 2.0,
            ];
            let back = [
                p[0] - dx * ARROW_LENGTH / 2.0,
                p[1] - dz * ARROW_LENGTH / 2.0,
            ];
            let side = [-dz * (ARROW_WIDE / 2.0), dx * (ARROW_WIDE / 2.0)];
            GhostRoad {
                points: vec![
                    [back[0] + side[0], back[1] + side[1]],
                    tip,
                    [back[0] - side[0], back[1] - side[1]],
                ],
                width: 0.7,
                tone,
            }
        })
        .collect()
}

/// Which way cars go along `line` for a street one-way `way` the way it was drawn from `from` (its first point): +1 the
/// way `line` runs, -1 against it.
pub fn line_way(line: &[Pt], way: i8, from: Pt) -> i8 {
    let (a, b) = (line[0], line[line.len() - 1]);
    let d = |p: Pt| (p[0] - from[0]).hypot(p[1] - from[1]);
    if d(a) <= d(b) { way } else { -way }
}

/// Where a street started at `p` would begin: on a road (a T, at its nearest point) or carrying on its dead end; None:
/// in the open.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StartAt {
    pub at: Pt,
    pub road: usize,
    pub extend: bool,
}

pub fn start_at(draft: &NeighbourhoodDraft, p: Pt, kind: RoadKind) -> Option<StartAt> {
    let meet = meeting_of(draft, kind);
    match meet.snap(p) {
        End::Extend(road, end) => {
            let pts = &draft.roads[road].points;
            Some(StartAt {
                at: if end == 1 { pts[pts.len() - 1] } else { pts[0] },
                road,
                extend: true,
            })
        }
        End::Join(road) => {
            let r = &draft.roads[road];
            let ls = lengths(&r.points);
            Some(StartAt {
                at: point_at(&r.points, meet.index.along(road, p[0], p[1]), &ls).p,
                road,
                extend: false,
            })
        }
        _ => None,
    }
}

/// Where the pointer at `p` (on the ground) is pulled to by the magnet (`Meeting::magnet`) within `reach` m, for a
/// street of `kind`: beside a road, a dead end or the world's edge; else `p` itself. Once a street is begun (`first`,
/// its first point), not back to the road it starts on (or the edge, if it starts by one) within `PULL_FROM_START` m of
/// its start.
pub fn pull_at(
    draft: &NeighbourhoodDraft,
    p: Pt,
    reach: f64,
    kind: RoadKind,
    first: Option<Pt>,
) -> (Pt, Option<Magnet>) {
    let meet = meeting_of(draft, kind);
    let apart = |a: Pt, b: Pt| (a[0] - b[0]).hypot(a[1] - b[1]);
    let on = first.map(|f| meet.snap(f));
    let from: Option<i64> = match (on, first) {
        (Some(End::Join(r) | End::Extend(r, _)), _) => Some(r as i64),
        (_, Some(f))
            if f[0]
                .min(f[1])
                .min(draft.width - f[0])
                .min(draft.depth - f[1])
                <= SNAP =>
        {
            Some(-1)
        }
        _ => None,
    };
    let keep = |at: Pt, road: i64| {
        !(first.is_some_and(|f| Some(road) == from && apart(at, f) < PULL_FROM_START))
    };
    let pull = meet.magnet(p, reach, draft.width, draft.depth, &keep);
    (pull.map_or(p, |m| m.at), pull)
}

/// How far the magnet reaches (m) where a CSS px is `per_px` m on the ground: `PULL_PX` px, held between `PULL_LEAST`
/// and `PULL_MOST` m.
pub fn pull_reach(per_px: f64) -> f64 {
    PULL_LEAST.max(PULL_MOST.min(PULL_PX * per_px))
}

/// The street through `pts`, ended with Enter or a double click, carried on to a road within `AUTO_JOIN` m: along its
/// last stretch's way first, else to the nearest point of a road (or a dead end) that near its last point; each only if
/// the live checks pass it, finished on that road (`live_street`). None: neither may be.
pub fn carry_on(
    draft: &NeighbourhoodDraft,
    ctx: &LiveContext,
    pts: &[Pt],
    ask: &StreetAsk,
) -> Option<(Vec<Pt>, LiveStreet)> {
    if pts.len() < 2 {
        return None;
    }
    let meet = meeting_of(draft, ask.kind);
    let (a, b) = (pts[pts.len() - 2], pts[pts.len() - 1]);
    let l = (b[0] - a[0]).hypot(b[1] - a[1]);
    let l = if l == 0.0 { 1.0 } else { l };
    let dir: Pt = [(b[0] - a[0]) / l, (b[1] - a[1]) / l];
    let mut tries: Vec<Pt> = Vec::new();
    let half = draft.roads.iter().fold(0.0f64, |w, o| w.max(o.width)) / 2.0;
    // (Along its way: the first point ahead on a road it may join, at that road's middle.)
    let mut d = 1.0;
    'ahead: while d <= AUTO_JOIN {
        let q: Pt = [b[0] + dir[0] * d, b[1] + dir[1] * d];
        for (r, m) in meet.index.around(q[0], q[1], half) {
            if !meet.joinable(r) || m.dist > draft.roads[r].width / 2.0 {
                continue;
            }
            tries.push(
                point_at(
                    &draft.roads[r].points,
                    m.s,
                    &lengths(&draft.roads[r].points),
                )
                .p,
            );
            break 'ahead;
        }
        d += 1.0;
    }
    if let Some(near) = meet.magnet(b, AUTO_JOIN, draft.width, draft.depth, &|_, road| road >= 0) {
        tries.push(near.at);
    }
    for end in tries {
        let mut points = pts.to_vec();
        points.push(end);
        let live = live_street(draft, ctx, &points, ask.options());
        if live.why.is_none()
            && live.reached
            && live.finish_on >= 0
            && !live.excess
            && live.open.is_none()
        {
            return Some((points, live));
        }
    }
    None
}

/// Of the roads a street was drawn as (`made`: split at its bridges), the one to pick: the nearest `at` (the last click)
/// that isn't a bridge's deck, else the nearest deck. (The first was the stretch before the first bridge, wherever the
/// street was finished.)
pub fn stretch_near(roads: &[RoadPlan], made: &[usize], at: Pt) -> Option<usize> {
    let mut best: Option<(usize, bool, f64)> = None;
    for &road in made {
        let Some(r) = roads.get(road) else { continue };
        let deck = r.bridge.is_some();
        let dist = nearest(&r.points, at[0], at[1], None).dist;
        let better = match best {
            None => true,
            Some((_, bd, bdist)) => (bd && !deck) || (bd == deck && dist < bdist),
        };
        if better {
            best = Some((road, deck, dist));
        }
    }
    best.map(|b| b.0)
}

/// The ghosts of a live street: its line in runs (new, bridge, red), its joins' marks; and, from `draw_street`'s verdict
/// when it is in, the roads it makes and what it clears. One-way (`oneway`: the way it is drawn, from its first point
/// `from`), arrows along it.
pub fn street_ghosts(
    draft: &NeighbourhoodDraft,
    t: &Templates,
    live: &LiveStreet,
    verdict: Option<&Edited>,
    oneway: Option<(i8, Pt)>,
) -> PartialGhosts {
    let mut ghosts = PartialGhosts::default();
    let refused = matches!(verdict, Some(Err(why)) if !unfinished(why));
    let made = match verdict {
        Some(Ok(m)) if live.why.is_none() => Some(m),
        _ => None,
    };
    // (The road it would finish on, green, under the rest.)
    if live.reached
        && live.finish_on >= 0
        && live.why.is_none()
        && let Some(r) = draft.roads.get(live.finish_on as usize)
    {
        ghosts.roads.push(road_ghost(r, GhostRoadTone::Join));
    }
    if let Some(m) = made.filter(|_| live.slope.is_none()) {
        // What it makes, as `draw_street` makes it (cut at the kerbs, split at its bridges).
        let fresh = new_roads(draft, &m.draft, m.made.as_deref());
        for &i in &fresh {
            ghosts
                .roads
                .push(road_ghost(&m.draft.roads[i], GhostRoadTone::New));
        }
        for &i in &fresh {
            let r = &m.draft.roads[i];
            ghosts.roads.extend(arrow_ghosts(
                &r.points,
                oneway_of(r.kind, r.oneway),
                GhostRoadTone::Join,
            ));
        }
    } else {
        // (The line as the live checks have it: where it is refused, or looks too steep, red.)
        let whole = if refused && live.why.is_none() {
            vec![super::street_live::Stretch {
                from: 0.0,
                to: f64::INFINITY,
                tone: super::street_live::StretchTone::Bad,
            }]
        } else {
            live.stretches.clone()
        };
        for run in runs_of(&live.line, &whole) {
            ghosts.roads.push(GhostRoad {
                points: run.points,
                width: live.width,
                tone: match run.tone {
                    RunTone::New => GhostRoadTone::New,
                    RunTone::Bad => GhostRoadTone::Bad,
                    RunTone::Bridge => GhostRoadTone::Bridge,
                },
            });
        }
        if let Some((way, from)) = oneway
            && live.line.len() > 1
        {
            ghosts.roads.extend(arrow_ghosts(
                &live.line,
                line_way(&live.line, way, from),
                GhostRoadTone::Join,
            ));
        }
    }
    // What it clears out of its way.
    if let Some(m) = made {
        for &i in &m.cleared {
            if let Some(s) = draft.slots.get(i) {
                let b = lot_box(t, s);
                ghosts.lots.push(GhostLot {
                    x: b.x,
                    z: b.z,
                    w: b.w,
                    d: b.d,
                    tone: GhostLotTone::Gone,
                });
            }
        }
    }
    for j in &live.joins {
        ghosts.lots.push(mark(j.at, j.ok));
    }
    ghosts
}

/// A street ended with Enter carried on to a road just ahead (`carry_on`): its live checks, and `draw_street`'s verdict
/// on it.
#[derive(Clone, Debug)]
pub struct Carried {
    pub live: LiveStreet,
    pub verdict: Edited,
}

/// What the street under the pointer would be, in words ("A street of Ashby", "A country road with a 30 m bridge").
/// Once `draw_street` has had its say (`verdict`), as it makes it: a country road whose dead-end stretch it makes a
/// street (past a court: no taxi turns round in a country road) is "a street", or "... then a street to its dead end".
pub fn kind_line(
    draft: &NeighbourhoodDraft,
    live: &LiveStreet,
    verdict: Option<&Edited>,
) -> String {
    let area = (live.area >= 0)
        .then(|| {
            draft
                .open
                .as_ref()
                .and_then(|o| o.areas.get(live.area as usize))
        })
        .flatten()
        .map(|a| a.name.clone());
    // (A town's kinds of an area; with none yet, a street.)
    let kind = live.kind.unwrap_or(RoadKind::Street);
    let article = kind_info(Some(kind)).article;
    let named = if kind == RoadKind::Trail || kind == RoadKind::Country {
        String::new()
    } else {
        area.as_ref()
            .map(|a| format!(" of {a}"))
            .unwrap_or_default()
    };
    let mut what = format!("{}{named}", super::words::upper_first(article));
    let bridges = if live.bridges.is_empty() {
        String::new()
    } else if live.bridges.len() == 1 {
        format!(
            " with a {} m bridge",
            client_base::js::number_to_string(live.bridges[0])
        )
    } else {
        format!(" with {} bridges", live.bridges.len())
    };
    let mut then = String::new();
    if live.kind == Some(RoadKind::Country)
        && let Some(Ok(m)) = verdict
    {
        let kinds: Vec<Option<RoadKind>> = new_roads(draft, &m.draft, m.made.as_deref())
            .iter()
            .filter_map(|&i| m.draft.roads.get(i).map(|r| (r.bridge.is_some(), r.kind)))
            .filter(|(bridge, _)| !bridge)
            .map(|(_, k)| k)
            .collect();
        if kinds.contains(&Some(RoadKind::Street)) {
            if kinds.iter().all(|k| *k == Some(RoadKind::Street)) {
                what = "A street".into();
            } else {
                then = ", then a street to its dead end".into();
            }
        }
    }
    format!("{what}{bridges}{then}")
}

/// What was last worked out, for which line, and `draw_street`'s verdict on it once the pointer rested.
struct Shown {
    key: String,
    live: LiveStreet,
    verdict: Option<Edited>,
    carried: Option<Carried>,
}

/// A press under way: where, and whether it became a drag.
struct Press {
    x: f64,
    y: f64,
    moved: bool,
}

pub struct StreetTool {
    s: StreetDrawing,
    press: Option<Press>,
    /// The last click let go (for a double click): when and where.
    last_click: Option<(f64, f64, f64)>,
    /// The seed of the street's homes and names (a new one after each street drawn).
    seed: f64,
    shown: Option<Shown>,
    /// The pointer rests: `draw_street` asked at this time, of this line.
    rest: Option<(f64, String, Vec<Pt>, StreetAsk)>,
    /// The last scale measured (m a CSS px).
    per_px: f64,
    /// What the live checks keep of the plan draft, made once per draft.
    ctx: Option<(Arc<NeighbourhoodDraft>, LiveContext)>,
}

impl StreetTool {
    pub fn new(ed: &mut dyn TownEditor) -> Self {
        StreetTool {
            s: StreetDrawing::default(),
            press: None,
            last_click: None,
            seed: ed.seed(),
            shown: None,
            rest: None,
            per_px: 1.0,
            ctx: None,
        }
    }

    /// What the street being drawn is, for the tests and the card.
    pub fn drawing(&self) -> &StreetDrawing {
        &self.s
    }

    /// What the live checks keep of the town made ahead of the first move (the smoothed land takes tens of milliseconds
    /// on a big world).
    pub fn warm(&mut self, ed: &dyn TownEditor) {
        self.context(ed);
    }

    fn context(&mut self, ed: &dyn TownEditor) -> (Arc<NeighbourhoodDraft>, &LiveContext) {
        let draft = ed.draft();
        if !self
            .ctx
            .as_ref()
            .is_some_and(|(d, _)| Arc::ptr_eq(d, &draft))
        {
            let c = LiveContext::new(&draft, &ed.t());
            self.ctx = Some((draft.clone(), c));
        }
        (draft, &self.ctx.as_ref().expect("just made").1)
    }

    fn live(&mut self, ed: &dyn TownEditor, pts: &[Pt], ask: &StreetAsk) -> LiveStreet {
        let (draft, ctx) = self.context(ed);
        live_street(&draft, ctx, pts, ask.options())
    }

    fn key_of(ed: &dyn TownEditor, pts: &[Pt], ask: &StreetAsk) -> String {
        format!(
            "{:?}|{}|{}|{}|{}|{}",
            ask.kind,
            ask.asked,
            ask.clear,
            ask.oneway.unwrap_or(0),
            ed.version(),
            pts.iter()
                .map(|[x, z]| format!(
                    "{},{}",
                    client_base::js::to_fixed(*x, 1),
                    client_base::js::to_fixed(*z, 1)
                ))
                .collect::<Vec<_>>()
                .join(";")
        )
    }

    /// How many m a CSS px is on the ground at (`x`, `y`): the editor's own measure if it has one, else the ground either
    /// side of the point; the last found where there is none.
    fn scale_at(&mut self, ed: &dyn TownEditor, x: f64, y: f64) -> f64 {
        if let Some(own) = ed.scale(x, y) {
            self.per_px = own;
            return own;
        }
        if let (Some(a), Some(b)) = (ed.ground(x - SCALE_SPAN, y), ed.ground(x + SCALE_SPAN, y)) {
            let m = (b[0] - a[0]).hypot(b[1] - a[1]) / (2.0 * SCALE_SPAN);
            if m > 0.0 && m.is_finite() {
                self.per_px = m;
            }
        }
        self.per_px
    }

    /// The ground under (`x`, `y`) pulled by the magnet (`pull_at`). A street's first point is pulled as it is; a later
    /// one only where the street through it would not be refused (`live_street`), so a corner set near a road stays where
    /// it is set rather than end the street there for nothing (its live checks kept for `show`).
    fn pulled(&mut self, ed: &mut dyn TownEditor, x: f64, y: f64, g: Pt) -> Pt {
        let ask = ask_of(ed.choices());
        let reach = pull_reach(self.scale_at(ed, x, y));
        let draft = ed.draft();
        let first = self.s.points.first().copied().filter(|_| self.s.drawing());
        let (at, pull) = pull_at(&draft, g, reach, ask.kind, first);
        if pull.is_none() || !self.s.drawing() {
            return at;
        }
        let mut pts = self.s.points.clone();
        pts.push(at);
        let key = Self::key_of(ed, &pts, &ask);
        let live = match &self.shown {
            Some(sh) if sh.key == key => sh.live.clone(),
            _ => self.live(ed, &pts, &ask),
        };
        if live.why.is_some() {
            return g;
        }
        if self.shown.as_ref().is_none_or(|sh| sh.key != key) {
            self.shown = Some(Shown {
                key,
                live,
                verdict: None,
                carried: None,
            });
        }
        at
    }

    /// A one-way street's way as drawn, from its first point, for its arrows.
    fn way_of(&self, ask: &StreetAsk) -> Option<(i8, Pt)> {
        ask.oneway.zip(self.s.points.first().copied())
    }

    /// The ghosts and the line under the tools for the street as it stands.
    fn show(&mut self, ed: &mut dyn TownEditor) {
        self.rest = None;
        let pts = self.s.line();
        let ask = ask_of(ed.choices());
        let draft = ed.draft();
        if !self.s.drawing() {
            self.shown = None;
            let Some(cursor) = self.s.cursor else {
                ed.preview(None);
                ed.hint(if streets_bare(&draft) {
                    Some(FIRST_STREET)
                } else {
                    None
                });
                return;
            };
            let from = start_at(&draft, cursor, ask.kind);
            ed.preview(from.map(|f| PartialGhosts {
                lots: vec![mark(f.at, true)],
                ..Default::default()
            }));
            let line = match from {
                Some(f) => {
                    let name = draft.roads[f.road].name.as_deref();
                    format!(
                        "Click to start {}, or drag to draw one.",
                        if f.extend {
                            format!("carrying on {}", name.unwrap_or("this road"))
                        } else {
                            format!("a street off {}", name.unwrap_or("this road"))
                        }
                    )
                }
                None if streets_bare(&draft) => FIRST_STREET.to_string(),
                None => "Click on a road to start a street off it, or anywhere to start one there; drag to draw it freehand.".to_string(),
            };
            ed.hint(Some(&line));
            return;
        }
        if pts.len() < 2 {
            ed.preview(Some(PartialGhosts {
                lots: vec![mark(pts[0], true)],
                ..Default::default()
            }));
            ed.hint(Some("Click to set its next point, or drag to draw it."));
            return;
        }
        let key = Self::key_of(ed, &pts, &ask);
        if self.shown.as_ref().is_none_or(|sh| sh.key != key) {
            let live = self.live(ed, &pts, &ask);
            self.shown = Some(Shown {
                key: key.clone(),
                live,
                verdict: None,
                carried: None,
            });
        }
        let sh = self.shown.as_ref().expect("just made");
        if let Some(kind) = sh.live.kind.filter(|k| *k != RoadKind::Trail) {
            let area = sh.live.area;
            let c = &mut ed.choices().street;
            c.shown = kind;
            c.shown_area = area;
        }
        let t = ed.t();
        let sh = self.shown.as_ref().expect("made");
        ed.preview(Some(street_ghosts(
            &draft,
            &t,
            &sh.live,
            sh.verdict.as_ref(),
            self.way_of(&ask),
        )));
        let line = self.line_of(&draft, sh, self.press.is_some());
        ed.hint(Some(&line));
        // (`draw_street` itself once the pointer rests: too slow for every move on a big town.)
        if sh.verdict.is_none() && sh.live.why.is_none() {
            self.rest = Some((ed.now() + REST, key, pts, ask));
        }
    }

    /// `draw_street`'s verdict on the line under the pointer, if the pointer is still where it rested.
    fn settle(&mut self, ed: &mut dyn TownEditor, key: String, pts: Vec<Pt>, ask: StreetAsk) {
        if self.shown.as_ref().is_none_or(|s| s.key != key) {
            return;
        }
        let draft = ed.draft();
        let (t, content) = (ed.t(), ed.content());
        let verdict = verdict_of(&draft, &t, &content, &pts, ask.options(), self.seed);
        let reached = self.shown.as_ref().is_some_and(|s| s.live.reached);
        // (What Enter would make of it: carried on to a road just ahead, if it may be, as `finish` carries it.)
        let on = if reached {
            None
        } else {
            let ctx = self.context(ed).1;
            carry_on(&draft, ctx, &pts, &ask)
        };
        let carried = on.and_then(|(points, live)| {
            let v = verdict_of(&draft, &t, &content, &points, ask.options(), self.seed);
            v.is_ok().then_some(Carried { live, verdict: v })
        });
        let sh = self.shown.as_mut().expect("checked");
        sh.verdict = Some(verdict);
        sh.carried = carried;
        let sh = self.shown.as_ref().expect("checked");
        ed.preview(Some(street_ghosts(
            &draft,
            &t,
            &sh.live,
            sh.verdict.as_ref(),
            self.way_of(&ask),
        )));
        let line = self.line_of(&draft, sh, self.press.is_some());
        ed.hint(Some(&line));
    }

    /// The line under the tools: why it may not go, or what it is and what a click would do (`carried`: what Enter makes
    /// of it, carried on to a road just ahead).
    fn line_of(&self, draft: &NeighbourhoodDraft, sh: &Shown, pressed: bool) -> String {
        let (live, verdict, carried) = (&sh.live, sh.verdict.as_ref(), sh.carried.as_ref());
        if let Some(why) = &live.why {
            return sentence(why);
        }
        if let Some(Err(why)) = verdict
            && !unfinished(why)
        {
            return sentence(why);
        }
        // (Clearly too steep: refused when ended. A little too steep is the settle's to judge: said, and the street may
        // still be drawn for it to.)
        if live.excess {
            return format!(
                "{} Draw it another way, where the land is gentler.",
                sentence(live.slope.as_deref().unwrap_or(""))
            );
        }
        if let Some(slope) = &live.slope {
            return format!(
                "{} The town would refuse it once brought up to date.",
                sentence(slope)
            );
        }
        let what = kind_line(draft, live, verdict);
        let clears = match verdict {
            Some(Ok(m)) => m.cleared.len(),
            _ => 0,
        };
        let also = match clears {
            0 => String::new(),
            1 => ", clearing a lot out of its way".to_string(),
            n => format!(", clearing {n} lots out of its way"),
        };
        let joins = (live.finish_on >= 0)
            .then(|| {
                draft
                    .roads
                    .get(live.finish_on as usize)
                    .and_then(|r| r.name.clone())
            })
            .flatten();
        if live.reached {
            return match joins {
                Some(j) => format!(
                    "{what}{also}. Joins {j} — {} to finish.",
                    if pressed { "let go" } else { "click" }
                ),
                None => format!(
                    "{what}{also}. {} to draw it.",
                    if pressed { "Let go" } else { "Click" }
                ),
            };
        }
        if let Some(c) = carried
            && let Ok(m) = &c.verdict
        {
            let onto = draft
                .roads
                .get(c.live.finish_on.max(0) as usize)
                .and_then(|r| r.name.clone())
                .unwrap_or_else(|| "the road".into());
            let n = m.cleared.len();
            let clearing = match n {
                0 => String::new(),
                1 => ", clearing a lot out of its way".to_string(),
                n => format!(", clearing {n} lots out of its way"),
            };
            return format!(
                "{}{clearing}. Click to set a point; Enter or a double click carries it on to {onto} just ahead.",
                kind_line(draft, &c.live, Some(&c.verdict))
            );
        }
        let open = live.open.clone().or_else(|| match verdict {
            Some(Err(why)) => Some(why.clone()),
            _ => None,
        });
        match open {
            Some(o) => format!("{what}{also}. {}", sentence(&o)),
            None => format!(
                "{what}{also}. Click to set a point; Enter or a double click ends it here as a dead end, or on a road just ahead."
            ),
        }
    }

    /// The street drawn, and what goes along it: homes by `draw_street`'s own fill, the town's buildings (and homes with
    /// them) by build-up, in the one edit (one undo).
    fn drawn(&self, ed: &dyn TownEditor, pts: &[Pt], ask: &StreetAsk, asked: Along) -> Edited {
        // (In step 2 nothing goes along a street: its zones decide what Build puts there.)
        let along = if ed.step() == super::tools::EditStep::Layout {
            Along::None
        } else {
            asked
        };
        let before = ed.draft();
        let (t, content) = (ed.t(), ed.content());
        let e = client_worldgen::edit::streets::draw_street(
            &before,
            &t,
            &content,
            &client_worldgen::edit::streets::StreetStroke {
                points: pts.to_vec(),
                kind: ask.kind,
                asked: ask.asked,
                oneway: ask.oneway,
                clear: ask.clear,
                fill: fills_homes(along),
                seed: self.seed,
            },
        );
        match along {
            Along::Buildings => {
                built_along(&before, e, &t, &content, BuildMode::Buildings, self.seed)
            }
            Along::Both => built_along(&before, e, &t, &content, BuildMode::Both, self.seed),
            _ => e,
        }
    }

    /// The street drawn as it stands (`as_dead_end`: ended where it is, carried on to a road nearby if it may be
    /// (`carry_on`), else only if it reached a road): true if it was. `at_pointer`: ended where the pointer rests, not at
    /// the last point set (Enter: the line the hint spoke of, `s.line()`).
    fn finish(&mut self, ed: &mut dyn TownEditor, as_dead_end: bool, at_pointer: bool) -> bool {
        self.rest = None;
        let mut pts = if at_pointer {
            self.s.line()
        } else {
            self.s.points.clone()
        };
        if pts.len() < 2 {
            if as_dead_end {
                ed.refuse("a street is drawn with two points or more");
            }
            return false;
        }
        let ask = ask_of(ed.choices());
        let mut live = self.live(ed, &pts, &ask);
        if !as_dead_end && !live.reached {
            return false;
        }
        // (Ended short of a road: carried on to one nearby, if draw_street takes it so; else ended where it is.)
        let mut edited: Option<Edited> = None;
        if as_dead_end && !live.reached {
            let draft = ed.draft();
            let on = {
                let ctx = self.context(ed).1;
                carry_on(&draft, ctx, &pts, &ask)
            };
            if let Some((points, on_live)) = on {
                let tried = self.drawn(ed, &points, &ask, along_for(ask.along, on_live.area));
                if tried.is_ok() {
                    (pts, live, edited) = (points, on_live, Some(tried));
                }
            }
        }
        if let Some(why) = live.why.clone() {
            ed.refuse(&why);
            return false;
        }
        if live.excess {
            ed.refuse(live.slope.as_deref().unwrap_or(""));
            return false;
        }
        let before = ed.draft();
        let edited = match edited {
            Some(e) => e,
            None => self.drawn(ed, &pts, &ask, along_for(ask.along, live.area)),
        };
        let (made, left_out, ok) = match &edited {
            Ok(m) => (m.made.clone(), m.left_out, true),
            Err(_) => (None, None, false),
        };
        if !ed.apply(edited, false) || !ok {
            return false;
        }
        if let Some(n) = left_out.filter(|n| *n > 0) {
            ed.refuse(&format!(
                "{} left out along it, where the ground is too steep",
                if n == 1 {
                    "a building was".to_string()
                } else {
                    format!("{n} buildings were")
                }
            ));
        }
        let after = ed.draft();
        let made = new_roads(&before, &after, made.as_deref());
        let road = stretch_near(&after.roads, &made, pts[pts.len() - 1]);
        self.s.clear();
        self.shown = None;
        self.seed = ed.seed();
        if let Some(road) = road {
            ed.select(Some(super::pick::Picked::Road(road)));
        }
        // (The card lists the stretches while the draft has them, by name: `drawn_stretches`.)
        ed.choices().street.drawn = made
            .iter()
            .map(|&r| (r, after.roads[r].name.clone().unwrap_or_default()))
            .collect();
        ed.preview(None);
        ed.hint(None);
        true
    }

    /// The street being drawn dropped.
    fn drop_it(&mut self, ed: &mut dyn TownEditor) {
        self.rest = None;
        self.press = None;
        self.last_click = None;
        self.s.clear();
        self.shown = None;
        ed.preview(None);
        ed.hint(None);
    }

    fn ground_pt(ed: &dyn TownEditor, x: f64, y: f64) -> Option<Pt> {
        ed.ground(x, y)
    }
}

impl StageTool for StreetTool {
    fn down(&mut self, ed: &mut dyn TownEditor, x: f64, y: f64) -> bool {
        let Some(g) = Self::ground_pt(ed, x, y) else {
            return false;
        };
        let now = ed.now();
        if let Some((at, lx, ly)) = self.last_click
            && self.s.points.len() >= 2
            && now - at < DOUBLE_MS
            && (x - lx).hypot(y - ly) < DOUBLE_PX
        {
            self.last_click = None;
            self.press = None;
            self.finish(ed, true, false);
            return true;
        }
        self.press = Some(Press { x, y, moved: false });
        let p = self.pulled(ed, x, y, g);
        self.s.add(p);
        self.s.cursor = None;
        self.show(ed);
        true
    }

    fn move_(&mut self, ed: &mut dyn TownEditor, x: f64, y: f64) {
        let Some(press) = self.press.as_mut() else {
            return;
        };
        if !press.moved && (x - press.x).hypot(y - press.y) < CLICK {
            return;
        }
        press.moved = true;
        let Some(g) = Self::ground_pt(ed, x, y) else {
            return;
        };
        let far_enough = match self.s.points.last() {
            None => true,
            Some(last) => (g[0] - last[0]).hypot(g[1] - last[1]) >= FREEHAND,
        };
        if far_enough {
            self.s.add(g);
        }
        // (The points of a drag as drawn; its end, where the pointer is, pulled by the magnet.)
        self.s.cursor = Some(self.pulled(ed, x, y, g));
        self.show(ed);
    }

    fn up(&mut self, ed: &mut dyn TownEditor) {
        let Some(p) = self.press.take() else { return };
        if p.moved
            && let Some(c) = self.s.cursor
        {
            self.s.add(c);
        }
        self.last_click = if p.moved {
            None
        } else {
            Some((ed.now(), p.x, p.y))
        };
        // (A click or a drag that reached a road ends the street there.)
        if !self.finish(ed, false, false) {
            self.show(ed);
        }
    }

    fn hover(&mut self, ed: &mut dyn TownEditor, x: f64, y: f64) {
        self.s.cursor = Self::ground_pt(ed, x, y).map(|g| self.pulled(ed, x, y, g));
        self.show(ed);
    }

    fn leave(&mut self, ed: &mut dyn TownEditor) {
        self.s.cursor = None;
        if self.s.drawing() {
            self.show(ed);
        } else {
            self.rest = None;
            ed.preview(None);
            ed.hint(None);
        }
    }

    fn cancel(&mut self, ed: &mut dyn TownEditor) {
        self.drop_it(ed);
    }

    fn key(&mut self, ed: &mut dyn TownEditor, key: &str) -> bool {
        if !self.s.drawing() {
            return false;
        }
        match key {
            "Escape" => {
                self.drop_it(ed);
                true
            }
            "Backspace" | "Delete" => {
                if self.press.is_some() {
                    return true;
                }
                self.s.back();
                self.shown = None;
                self.show(ed);
                true
            }
            "Enter" => {
                // (Where the pointer rests, as the hint said: "Enter ... ends it here".)
                if self.press.is_none() {
                    self.finish(ed, true, true);
                }
                true
            }
            _ => false,
        }
    }

    fn tick(&mut self, ed: &mut dyn TownEditor) {
        if let Some((due, ..)) = &self.rest
            && ed.now() >= *due
            && let Some((_, key, pts, ask)) = self.rest.take()
        {
            self.settle(ed, key, pts, ask);
        }
    }
}
