//! The country roads: between the areas,
//! over the bridges between pieces of dry land, out of the world, to the causeways, on from every port, more bridges
//! over a river, the motorway laid. A port is known by its road and end, a way by its place
//! in its list.

use std::collections::HashMap;

use client_base::js;
use client_base::noise::between;
use client_base::pmath;
use client_base::protocol_town::{RoadEnd, RoadKind, RoadPlan, Villages};

use crate::country_cells::{CELL, Cells};
use crate::country_router::{
    CTRL_APART, CountryRouter, FACING, Onward, Port, ROAD_WIDTH, ROUTE_GRADE, SIDE_COST, TRIES,
    Way, along, way_in,
};
use crate::land_pieces::DryPieces;
use crate::motorway::{MotorwayLaid, MotorwayRoute, finish_motorway, gate_ends};
use crate::roads::{
    Pt, RoadIndex, curve, dist, evenly, left_of, lengths, nearest, point_at, round2,
    straight_around,
};
use crate::town::{BIG_COURTS, COURTS};
use crate::world::{WaterKind, WorldSpec};

use super::land::{River, across};
use super::pieces::AreaPlan;
use super::{
    BRIDGE_APART, BRIDGE_CLEAR, BRIDGE_IN, BRIDGE_SPAN, DECK_PAST, PIECE_BRIDGES_APART,
    PIECE_TRIES, Rand, WORDS, by_num, off_rect, unique_name,
};

/// A country road leaves an area by a port within `SWING` (radians) of the way it is going, else swinging round
/// costs it `SWING_COST` m a radian more; a T off a street facing within `SIDE_FACING`, `SIDE_APART` m from the area's
/// other roads where it leaves its street and `SIDE_DEPTH` m as it crosses.
const SWING: f64 = std::f64::consts::PI / 6.0;
const SWING_COST: f64 = 120.0;
const SIDE_FACING: f64 = std::f64::consts::PI / 4.0;
const SIDE_APART: f64 = 24.0;
const SIDE_DEPTH: f64 = 16.0;
/// How many of the likeliest ways out of each area a country road between two looks at.
const WAYS: usize = 5;
/// A country road between two areas goes straight on to a street of the other this near (m), where it bends less
/// than `STRAIGHT_BEND` (radians) over 28 m.
const STRAIGHT_ON: f64 = 160.0;
const STRAIGHT_BEND: f64 = 0.6;
/// Two areas' ways that face each other within this (radians) of the line between them are joined by it.
const HEAD_ON: f64 = std::f64::consts::PI / 15.0;
/// A T leaves a street where it turns less than this (radians) over 14 m either side.
const T_BEND: f64 = 0.3;
/// A road out of a place's world looks for the lowest of an edge this far either way; a metre more than it may climb
/// counts this much against that edge (m).
const EDGE_WINDOW: f64 = 200.0;
const OVER_CLIMB: f64 = 40.0;

/// Where a bridge could cross between two pieces of dry land: its ends, the piece each is on.
#[derive(Clone, Debug)]
pub(super) struct Link {
    pub a: Pt,
    pub b: Pt,
    pub pieces: [i32; 2],
}

/// A country road as it will be laid (`made`): the road, the ways it leaves and comes in by, how bad it is, its cells.
#[derive(Clone, Debug)]
struct Made {
    road: RoadPlan,
    pa: Way,
    pb: Way,
    bad: i32,
    cells: Option<Vec<usize>>,
}

/// `roadsNear`: which roads pass within `r` m of a point round a box (to 40 m out): -1 none, the road if one, -2 more.
struct RoadsNear {
    x0: f64,
    z0: f64,
    w: usize,
    d: usize,
    r: f64,
    grid: Vec<i32>,
}

const G: f64 = 2.0;

impl RoadsNear {
    fn new(rect: &crate::town_types::Rect, r: f64) -> Self {
        let w = ((rect.w + 80.0) / G).ceil() as usize;
        let d = ((rect.d + 80.0) / G).ceil() as usize;
        RoadsNear {
            x0: rect.x - 40.0,
            z0: rect.z - 40.0,
            w,
            d,
            r,
            grid: vec![-1; w * d],
        }
    }

    fn add(&mut self, roads: &[RoadPlan], i: usize) {
        let pts = &roads[i].points;
        let reach = (self.r / G).ceil() as i64;
        let (w, d) = (self.w as i64, self.d as i64);
        for k in 0..pts.len().saturating_sub(1) {
            let steps = f64::max(1.0, (dist(pts[k], pts[k + 1]) / G).ceil());
            let mut j = 0.0;
            while j <= steps {
                let px = pts[k][0] + ((pts[k + 1][0] - pts[k][0]) * j) / steps;
                let pz = pts[k][1] + ((pts[k + 1][1] - pts[k][1]) * j) / steps;
                let (cx, cz) = (
                    ((px - self.x0) / G).floor() as i64,
                    ((pz - self.z0) / G).floor() as i64,
                );
                for z in (cz - reach).max(0)..=(cz + reach).min(d - 1) {
                    let dz = self.z0 + (z as f64 + 0.5) * G - pz;
                    for x in (cx - reach).max(0)..=(cx + reach).min(w - 1) {
                        let at = (z * w + x) as usize;
                        let dx = self.x0 + (x as f64 + 0.5) * G - px;
                        let g = self.grid[at];
                        if g == i as i32 || g == -2 || dx * dx + dz * dz >= self.r * self.r {
                            continue;
                        }
                        self.grid[at] = if g == -1 { i as i32 } else { -2 };
                    }
                }
                j += 1.0;
            }
        }
    }

    fn at(&self, [px, pz]: Pt) -> i32 {
        let (x, z) = (((px - self.x0) / G).floor(), ((pz - self.z0) / G).floor());
        if x < 0.0 || z < 0.0 || x >= self.w as f64 || z >= self.d as f64 {
            -1
        } else {
            self.grid[z as usize * self.w + x as usize]
        }
    }
}

/// Per area, `roads_near` its own roads, and how many of the world's roads it has been told about (`sideGrids`).
struct SideGrids {
    roads: usize,
    apart: RoadsNear,
    depth: RoadsNear,
}

/// A country road with nothing but its points, ends and name yet.
fn country(points: Vec<Pt>, name: &str) -> RoadPlan {
    RoadPlan {
        points,
        width: crate::country_router::COUNTRY_WIDTH,
        ends: [RoadEnd::Join, RoadEnd::Join],
        name: Some(name.to_string()),
        lots: None,
        island: None,
        kind: Some(RoadKind::Country),
        area: None,
        bridge: None,
        bridges: None,
        oneway: None,
        raised: None,
        crosses: None,
    }
}

fn same_port(a: &Port, b: &Port) -> bool {
    a.road == b.road && a.end == b.end && a.area == b.area
}

/// What the country-road phase leaves (`Ways::finish`).
pub(super) struct Finished {
    pub roads: Vec<RoadPlan>,
    pub plans: Vec<AreaPlan>,
    pub failed: Vec<String>,
    pub road_names: Vec<String>,
    pub area_block: Vec<u8>,
}

/// The country-road phase of a world being laid.
pub(super) struct Ways<'g> {
    land: &'g Cells,
    pub router: CountryRouter<'g>,
    spec: &'g WorldSpec,
    pub roads: Vec<RoadPlan>,
    pub plans: Vec<AreaPlan>,
    river: Option<&'g River>,
    crossings: Vec<[Pt; 2]>,
    dry: Option<&'g DryPieces>,
    links: Vec<Link>,
    pub failed: Vec<String>,
    pub road_names: Vec<String>,
    side_grids: HashMap<usize, SideGrids>,
    other_streets: HashMap<usize, Vec<RoadPlan>>,
    area_piece: Vec<i32>,
}

impl<'g> Ways<'g> {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        land: &'g Cells,
        router: CountryRouter<'g>,
        spec: &'g WorldSpec,
        roads: Vec<RoadPlan>,
        plans: Vec<AreaPlan>,
        river: Option<&'g River>,
        crossings: Vec<[Pt; 2]>,
        dry: Option<&'g DryPieces>,
        links: Vec<Link>,
    ) -> Self {
        Ways {
            land,
            router,
            spec,
            roads,
            plans,
            river,
            crossings,
            dry,
            links,
            failed: Vec::new(),
            road_names: Vec::new(),
            side_grids: HashMap::new(),
            other_streets: HashMap::new(),
            area_piece: Vec::new(),
        }
    }

    /// The roads, the areas, what failed, the roads' names so far, and which area's box covers each cell.
    pub fn finish(self) -> Finished {
        Finished {
            roads: self.roads,
            plans: self.plans,
            failed: self.failed,
            road_names: self.road_names,
            area_block: self.router.area_block,
        }
    }

    fn bank(&self, p: Pt) -> i8 {
        match self.river {
            Some(r) if p[1] < r.z(p[0]) => -1,
            Some(_) => 1,
            None => 0,
        }
    }

    /// Whether a straight way at `q` would cross the motorway's land but by a gate.
    fn off_motorway(&self, q: Pt) -> bool {
        self.router.blocked[self.land.cell(q[0], q[1])] == 0
    }

    /// How far a way heading `dir` from `p` is from heading for `toward`, as metres of road.
    fn swing(p: Pt, dir: Pt, toward: Pt) -> f64 {
        let l = super::pieces::or_one(dist(p, toward));
        let cos = (dir[0] * (toward[0] - p[0]) + dir[1] * (toward[1] - p[1])) / l;
        f64::max(0.0, pmath::acos(cos.clamp(-1.0, 1.0)) - SWING) * SWING_COST
    }

    fn name(&mut self, base: &str, alt: &str) -> String {
        unique_name(&mut self.road_names, base, alt)
    }

    /// A port of an area by its road and end, marked as having a country road on from it.
    fn mark_used(&mut self, q: &Port) {
        for plan in &mut self.plans {
            for p in &mut plan.ports {
                if p.road == q.road && p.end == q.end {
                    p.used = true;
                }
            }
        }
    }

    /// Area `a`'s grids, brought up to the roads laid since (`gridsOf`).
    fn grids_of(&mut self, a: usize) {
        let r = self.plans[a].rect.clone();
        if !self.side_grids.contains_key(&a) {
            let mut apart = RoadsNear::new(&r, SIDE_APART);
            let mut depth = RoadsNear::new(&r, SIDE_DEPTH);
            for &i in &self.plans[a].roads {
                apart.add(&self.roads, i);
            }
            for &i in &self.plans[a].roads {
                depth.add(&self.roads, i);
            }
            self.side_grids.insert(
                a,
                SideGrids {
                    roads: self.roads.len(),
                    apart,
                    depth,
                },
            );
        }
        let g = self.side_grids.get_mut(&a).unwrap();
        // (Country roads into the area since: from a T.)
        while g.roads < self.roads.len() {
            let road = &self.roads[g.roads];
            if road.kind == Some(RoadKind::Country)
                && road.points.iter().any(|&[x, z]| {
                    x > r.x - 30.0 && z > r.z - 30.0 && x < r.x + r.w + 30.0 && z < r.z + r.d + 30.0
                })
            {
                g.depth.add(&self.roads, g.roads);
            }
            g.roads += 1;
        }
    }

    /// Where way `w` (out of another area), straight on, comes to one of area `b`'s roads within `STRAIGHT_ON` m: the
    /// point and how far.
    fn straight_on(&mut self, w: &Way, b: usize) -> Option<(Pt, f64)> {
        self.grids_of(b);
        let land = self.land;
        let mut to: i64 = -1;
        let mut d = 2.0;
        while d <= STRAIGHT_ON {
            let q: Pt = [w.p[0] + w.dir[0] * d, w.p[1] + w.dir[1] * d];
            d += 2.0;
            let owner = self.router.area_block[land.cell(q[0], q[1])] as i64;
            let from = w.port.as_ref().map_or(-2, |p| p.area) + 1;
            if land.wet(q[0], q[1], 3.0)
                || !self.off_motorway(q)
                || (owner != 0 && owner != b as i64 + 1 && owner != from)
            {
                return None;
            }
            let g = &self.side_grids[&b];
            let by = g.depth.at(q);
            if by == -1 {
                continue;
            }
            if by == -2
                || !self.plans[b].roads.contains(&(by as usize))
                || (to >= 0 && by as i64 != to)
            {
                return None;
            }
            to = by as i64;
            let pts = &self.roads[by as usize].points;
            let ls = lengths(pts);
            let at = nearest(pts, q[0], q[1], Some(&ls));
            if at.dist > 2.0 {
                continue;
            }
            let pa = point_at(pts, at.s, &ls);
            let apart = g.apart.at(pa.p);
            let ok = (pa.t[0] * w.dir[0] + pa.t[1] * w.dir[1]).abs() <= pmath::sin(SIDE_FACING)
                && straight_around(pts, at.s, 14.0, STRAIGHT_BEND, &ls)
                && (apart == -1 || apart == by)
                && at.s > 20.0
                && at.s < ls[ls.len() - 1] - 20.0;
            return ok.then(|| (pa.p, dist(w.p, pa.p)));
        }
        None
    }

    /// Whether way `w` out of area `a` and way `v` into area `b` face each other head on, with nothing between them
    /// but land (`headOn`).
    fn head_on(&self, w: &Way, v: &Way, a: usize, b: usize) -> bool {
        let land = self.land;
        let l = dist(w.p, v.p);
        if l < CELL || l > STRAIGHT_ON {
            return false;
        }
        let u: Pt = [(v.p[0] - w.p[0]) / l, (v.p[1] - w.p[1]) / l];
        if u[0] * w.dir[0] + u[1] * w.dir[1] < pmath::cos(HEAD_ON)
            || -(u[0] * v.dir[0] + u[1] * v.dir[1]) < pmath::cos(HEAD_ON)
        {
            return false;
        }
        let index = RoadIndex::new(&self.roads);
        let mut d = 2.0;
        while d < l - 1.0 {
            let q: Pt = [w.p[0] + u[0] * d, w.p[1] + u[1] * d];
            let owner = self.router.area_block[land.cell(q[0], q[1])] as usize;
            if land.wet(q[0], q[1], 3.0)
                || !self.off_motorway(q)
                || (owner != 0 && owner != a + 1 && owner != b + 1)
            {
                return false;
            }
            if d > ROAD_WIDTH
                && d < l - ROAD_WIDTH
                && index.nearest(q[0], q[1], Some(ROAD_WIDTH)).is_some()
            {
                return false;
            }
            d += 2.0;
        }
        true
    }

    /// Ways out of area `a` towards `toward` by a T off one of its streets or lanes, the best
    /// first, none two within `SIDE_APART` of each other.
    fn side_t(&mut self, a: usize, toward: Pt) -> Vec<(Way, f64)> {
        if !self.other_streets.contains_key(&a) {
            let list: Vec<RoadPlan> = self
                .roads
                .iter()
                .filter(|o| {
                    o.area.is_some_and(|x| x != a as f64)
                        && o.kind != Some(RoadKind::Trail)
                        && o.kind != Some(RoadKind::Country)
                })
                .cloned()
                .collect();
            self.other_streets.insert(a, list);
        }
        self.grids_of(a);
        let land = self.land;
        let others = RoadIndex::new(&self.other_streets[&a]);
        let r = self.plans[a].rect.clone();
        let near = |p: Pt, m: f64| {
            p[0] > r.x - m && p[1] > r.z - m && p[0] < r.x + r.w + m && p[1] < r.z + r.d + m
        };
        let g = &self.side_grids[&a];
        let cost = self.router.cost(&[]);
        let mut found: Vec<(Way, f64)> = Vec::new();
        for &ri in &self.plans[a].roads {
            let pts = &self.roads[ri].points;
            let ls = lengths(pts);
            let ll = ls[ls.len() - 1];
            let mut s = 20.0;
            while s <= ll - 20.0 {
                let here = s;
                s += 4.0;
                if !straight_around(pts, here, 14.0, T_BEND, &ls) {
                    continue;
                }
                let pa = point_at(pts, here, &ls);
                let p = pa.p;
                let l = super::pieces::or_one(dist(p, toward));
                let u: Pt = [(toward[0] - p[0]) / l, (toward[1] - p[1]) / l];
                let left = left_of(pa.t);
                let k = if left[0] * u[0] + left[1] * u[1] >= 0.0 {
                    1.0
                } else {
                    -1.0
                };
                let n: Pt = [left[0] * k, left[1] * k];
                if n[0] * u[0] + n[1] * u[1] < pmath::cos(SIDE_FACING) {
                    continue;
                }
                let apart = g.apart.at(p);
                if !(apart == -1 || apart == ri as i32)
                    || others.nearest(p[0], p[1], Some(SIDE_APART)).is_some()
                {
                    continue;
                }
                let mut reach = 0.0;
                let mut d = 4.0;
                while d < 200.0 {
                    let q: Pt = [p[0] + n[0] * d, p[1] + n[1] * d];
                    let by = g.depth.at(q);
                    if land.wet(q[0], q[1], 4.0)
                        || (by != -1 && (by != ri as i32 || d > SIDE_DEPTH))
                    {
                        break;
                    }
                    let cell = land.cell(q[0], q[1]);
                    if !near(q, 0.0) && self.router.area_block[cell] == 0 {
                        // (Over the land beyond, first.)
                        if cost(cell) < f64::INFINITY {
                            reach = d;
                        }
                        break;
                    }
                    d += 4.0;
                }
                if reach == 0.0 {
                    continue;
                }
                let out: Pt = [p[0] + n[0] * reach, p[1] + n[1] * reach];
                let score = reach + dist(out, toward) + Self::swing(out, n, toward) + SIDE_COST;
                found.push((
                    Way {
                        p,
                        dir: n,
                        reach: Some(reach),
                        port: None,
                    },
                    score,
                ));
            }
        }
        found.sort_by(|x, y| by_num(x.1, y.1));
        let mut kept: Vec<(Way, f64)> = Vec::new();
        for (i, w) in found.iter().enumerate() {
            if found[..i].iter().all(|o| dist(o.0.p, w.0.p) >= SIDE_APART) {
                kept.push(w.clone());
            }
        }
        kept
    }

    /// Whether port `q` is no road end any more: another area's street or lane comes up to it (`continued`).
    fn continued(&self, q: &Port) -> bool {
        self.roads.iter().any(|o| {
            o.area.is_some_and(|x| x != q.area as f64)
                && o.kind != Some(RoadKind::Trail)
                && o.kind != Some(RoadKind::Country)
                && nearest(&o.points, q.p[0], q.p[1], None).dist
                    <= o.width.max(self.roads[q.road].width) / 2.0 + 1.0
        })
    }

    /// The ways a country road leaves area `a` towards `toward` (or comes into it from there), the likeliest first
    /// (`waysOut`).
    fn ways_out(&mut self, a: usize, toward: Pt) -> Vec<(Way, f64)> {
        let ports: Vec<Port> = self.plans[a]
            .ports
            .iter()
            .filter(|q| !self.continued(q))
            .cloned()
            .collect();
        let mut out: Vec<(Way, f64)> = ports
            .iter()
            .map(|q| {
                let w = self.router.via(&self.roads, q, toward);
                let score = dist(w.p, toward)
                    + Self::swing(w.p, w.dir, toward)
                    + self.router.taken_cost(&w);
                (w, score)
            })
            .collect();
        out.extend(self.side_t(a, toward).into_iter().take(3));
        out.sort_by(|x, y| by_num(x.1, y.1));
        out
    }

    /// The tries of routing a country road from any of `outs` into any of `ins` (heading `toward`), the best kept, the
    /// way in and then the way out it used dropped while it turns too sharply. `pa`: the way out it always leaves by.
    fn tried(
        &self,
        mut outs: Vec<Way>,
        mut ins: Vec<Way>,
        toward: Pt,
        fixed: Option<&Way>,
        mut made: Option<Made>,
    ) -> Option<Made> {
        let land = self.land;
        let mut tries = 0;
        while tries < TRIES
            && !outs.is_empty()
            && !ins.is_empty()
            && made.as_ref().is_none_or(|m| m.bad > 0)
        {
            let ends: Vec<Pt> = outs
                .iter()
                .chain(&ins)
                .flat_map(|w| w.port.as_ref().map(|p| [p.p, w.p]))
                .flatten()
                .collect();
            let goals: Vec<(usize, f64)> = ins
                .iter()
                .map(|w| (self.router.out_cell(w), self.router.way_cost(w)))
                .collect();
            let intos: Vec<_> = ins.iter().map(way_in).collect();
            let goal = |i: usize, h: Option<usize>, loose: bool| -> f64 {
                let mut best = -1.0;
                for (k, &(cell, extra)) in goals.iter().enumerate() {
                    if cell == i && intos[k](h, loose) && (best < 0.0 || extra < best) {
                        best = extra;
                    }
                }
                best
            };
            let goal_at: Vec<Pt> = goals.iter().map(|g| land.centre(g.0)).collect();
            let guess = |i: usize| {
                let c = land.centre(i);
                goal_at
                    .iter()
                    .fold(f64::INFINITY, |m, &e| m.min(dist(c, e)))
                    / CELL
            };
            let costs = self.router.costs(&ends);
            let Some(found) = self
                .router
                .route(&outs, &goal, &guess, Some(toward), &costs)
            else {
                break;
            };
            let end = found.cells[found.cells.len() - 1];
            let mut fits: Vec<usize> = (0..goals.len())
                .filter(|&k| goals[k].0 == end && intos[k](found.h, true))
                .collect();
            fits.sort_by(|&x, &y| by_num(goals[x].1, goals[y].1));
            let pb_at = fits.first().copied().unwrap_or_else(|| {
                goals
                    .iter()
                    .position(|g| g.0 == end)
                    .expect("the route ends at a goal")
            });
            let pb = ins[pb_at].clone();
            let pa = fixed.cloned().unwrap_or_else(|| outs[found.from].clone());
            let road = self.router.road(
                &pa,
                &found.cells,
                Some(&pb),
                [RoadEnd::Join, RoadEnd::Join],
                "",
            );
            let bad = self.router.fault(&road);
            if made.as_ref().is_none_or(|m| bad < m.bad) {
                made = Some(Made {
                    road,
                    pa: pa.clone(),
                    pb,
                    bad,
                    cells: Some(found.cells.clone()),
                });
            }
            // (No way it steers between any of them: none without them either.)
            if bad == 0 || !found.steered {
                break;
            }
            if tries % 2 == 0 {
                ins.remove(pb_at);
            } else if fixed.is_some() {
                outs.clear();
            } else {
                outs.remove(found.from);
            }
            tries += 1;
        }
        made
    }

    /// Lays `made` (in pieces where it runs along a road laid already), each piece named by `base`/`alt`: whether its
    /// first piece leaves its way out and its last comes to its way in.
    fn lay_made(&mut self, made: &Made, base: &str, alt: &str) -> (bool, bool) {
        let laid = self.router.course(
            &self.roads,
            made.road.clone(),
            &made.pa,
            made.cells.as_deref(),
            Some(&made.pb),
            -1,
        );
        for road in laid.laid {
            let name = self.name(base, alt);
            let settled = self.router.settle(road);
            self.roads.push(RoadPlan {
                name: Some(name),
                ..settled
            });
        }
        (laid.first, laid.last)
    }

    /// The country roads between the areas: a tree of them, and a loop or two; then the bridges between pieces.
    pub fn connect_areas(&mut self) {
        // (Two areas' streets meeting end to end: their ports are a way on already, kept as they are.)
        for a in 0..self.plans.len() {
            for k in 0..self.plans[a].ports.len() {
                let q = self.plans[a].ports[k].clone();
                if self.continued(&q) {
                    self.plans[a].ports[k].used = true;
                }
            }
        }
        // Prim's tree over the areas, then the shortest edge it left out.
        if let Some(dp) = self.dry {
            self.area_piece = self.plans.iter().map(|a| dp.of(a.centre)).collect();
        }
        let n = self.plans.len();
        let apart = |me: &Self, a: usize, b: usize| -> f64 {
            let river_split = me.river.is_some()
                && a != 0
                && b != 0
                && me.bank(me.plans[a].centre) != me.bank(me.plans[b].centre);
            let piece_split = me.dry.is_some() && me.area_piece[a] != me.area_piece[b];
            if river_split || piece_split {
                f64::INFINITY
            } else {
                dist(me.plans[a].centre, me.plans[b].centre)
            }
        };
        let mut in_tree = vec![0usize];
        let mut edges: Vec<(usize, usize)> = Vec::new();
        while in_tree.len() < n {
            let mut best: Option<(usize, usize, f64)> = None;
            for &a in &in_tree {
                for b in 0..n {
                    if !in_tree.contains(&b) && best.is_none_or(|x| apart(self, a, b) < x.2) {
                        best = Some((a, b, apart(self, a, b)));
                    }
                }
            }
            let (a, b, d) = best.expect("areas left");
            if self.dry.is_some() && d == f64::INFINITY {
                in_tree.push(b);
                continue;
            }
            edges.push((a, b));
            in_tree.push(b);
        }
        let loops = if n >= 6 {
            2
        } else if n >= 3 {
            1
        } else {
            0
        };
        for _ in 0..loops {
            let mut extra: Option<(usize, usize, f64)> = None;
            for a in 0..n {
                for b in a + 1..n {
                    if edges
                        .iter()
                        .any(|&(x, y)| (x == a && y == b) || (x == b && y == a))
                    {
                        continue;
                    }
                    let d = apart(self, a, b);
                    if d < 560.0 && extra.is_none_or(|e| d < e.2) {
                        extra = Some((a, b, d));
                    }
                }
            }
            if let Some((a, b, _)) = extra {
                edges.push((a, b));
            }
        }
        // (The bridges and causeways laid already have theirs.)
        for r in &self.roads {
            if let (Some(_), Some(name)) = (r.bridge, &r.name)
                && !name.is_empty()
                && !self.road_names.contains(name)
            {
                self.road_names.push(name.clone());
            }
        }
        let main_centre = self.plans[0].centre;
        for (a, b) in edges {
            self.connect(a, b, main_centre);
        }
        if self.dry.is_some() && !self.links.is_empty() {
            self.bridge_pieces();
        }
    }

    /// The country road between areas `a` and `b`.
    fn connect(&mut self, a: usize, b: usize, main_centre: Pt) {
        // (By a river, the road keeps to the bank the area other than the main town is on.)
        let side = self.bank(self.plans[if a == 0 { b } else { a }].centre);
        let on_bank = |me: &Self, list: Vec<(Way, f64)>| -> Vec<Way> {
            list.into_iter()
                .filter(|w| me.river.is_none() || me.bank(w.0.p) == side)
                .map(|w| w.0)
                .take(WAYS)
                .collect()
        };
        let (ca, cb) = (self.plans[a].centre, self.plans[b].centre);
        let wo = self.ways_out(a, cb);
        let outs = on_bank(self, wo);
        let wi = self.ways_out(b, ca);
        let ins = on_bank(self, wi);
        let mut made: Option<Made> = None;
        // Near enough, a way out of one straight on to a street of the other, meeting it in a T.
        let mut direct: Vec<(Way, Pt, f64)> = Vec::new();
        for (w, to) in outs
            .iter()
            .map(|w| (w, b))
            .chain(ins.iter().map(|w| (w, a)))
            .collect::<Vec<_>>()
        {
            if let Some((p, len)) = self.straight_on(w, to) {
                direct.push((w.clone(), p, len + self.router.way_cost(w) * CELL));
            }
        }
        direct.sort_by(|x, y| by_num(x.2, y.2));
        let direct = direct.into_iter().next();
        // (A place's: a way out of one facing a way into the other head on, straight from one to the other.)
        let faced = if self.spec.classic {
            None
        } else {
            let mut list: Vec<(Way, Way, f64)> = Vec::new();
            for w in &outs {
                for v in &ins {
                    if self.head_on(w, v, a, b) {
                        list.push((
                            w.clone(),
                            v.clone(),
                            dist(w.p, v.p)
                                + (self.router.way_cost(w) + self.router.way_cost(v)) * CELL,
                        ));
                    }
                }
            }
            list.sort_by(|x, y| by_num(x.2, y.2));
            list.into_iter().next()
        };
        match (faced, direct) {
            (Some(f), d) if d.as_ref().is_none_or(|d| f.2 < d.2) => {
                let pts = curve(&evenly(&[f.0.p, f.1.p], CTRL_APART), 1.0, false);
                made = Some(Made {
                    road: country(pts, ""),
                    pa: f.0,
                    pb: f.1,
                    bad: 0,
                    cells: None,
                });
            }
            (_, Some(d)) => {
                let pts = curve(&evenly(&[d.0.p, d.1], CTRL_APART), 1.0, false);
                let pb = Way::at(d.1, [-d.0.dir[0], -d.0.dir[1]]);
                made = Some(Made {
                    road: country(pts, ""),
                    pa: d.0,
                    pb,
                    bad: 0,
                    cells: None,
                });
            }
            _ => {}
        }
        let span = super::pieces::or_one(dist(ca, cb));
        let toward: Pt = [(cb[0] - ca[0]) / span, (cb[1] - ca[1]) / span];
        let Some(made) = self.tried(outs, ins, toward, None, made) else {
            let line = format!(
                "no country road between {} and {}",
                self.plans[a].name, self.plans[b].name
            );
            self.failed.push(line);
            return;
        };
        let far = if b == 0 {
            a
        } else if a == 0 {
            b
        } else if dist(ca, main_centre) > dist(cb, main_centre) {
            a
        } else {
            b
        };
        let near = if far == a { b } else { a };
        let (base, alt) = (
            format!("{} Road", self.plans[far].name),
            format!("{} Lane", self.plans[near].name),
        );
        let (first, last) = self.lay_made(&made, &base, &alt);
        if first && let Some(p) = &made.pa.port {
            self.mark_used(p);
        }
        if last && let Some(p) = &made.pb.port {
            self.mark_used(p);
        }
    }

    /// The areas on piece `id`, the nearest `p` first.
    fn areas_on(&self, id: i32, p: Pt) -> Vec<usize> {
        let mut list: Vec<usize> = (0..self.plans.len())
            .filter(|&k| self.area_piece[k] == id)
            .collect();
        list.sort_by(|&x, &y| {
            by_num(
                off_rect(&self.plans[x].rect, p),
                off_rect(&self.plans[y].rect, p),
            )
        });
        list
    }

    /// A bridge to each piece of dry land with an area on it from the main town's.
    fn bridge_pieces(&mut self) {
        let populated: Vec<i32> = self.area_piece.clone();
        let mut joined: Vec<i32> = vec![self.area_piece[0]];
        let mut lost: Vec<i32> = Vec::new();
        let mid = |[a, b]: [Pt; 2]| -> Pt { [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0] };
        struct Oriented {
            a: Pt,
            b: Pt,
            from: i32,
            to: i32,
            score: f64,
        }
        loop {
            let mut all: Vec<Oriented> = Vec::new();
            for l in &self.links {
                let (ja, jb) = (joined.contains(&l.pieces[0]), joined.contains(&l.pieces[1]));
                if ja == jb {
                    continue;
                }
                let (a, b, from, to) = if ja {
                    (l.a, l.b, l.pieces[0], l.pieces[1])
                } else {
                    (l.b, l.a, l.pieces[1], l.pieces[0])
                };
                if !populated.contains(&to) || lost.contains(&to) {
                    continue;
                }
                let score = off_rect(&self.plans[self.areas_on(from, a)[0]].rect, a)
                    + off_rect(&self.plans[self.areas_on(to, b)[0]].rect, b);
                all.push(Oriented {
                    a,
                    b,
                    from,
                    to,
                    score,
                });
            }
            all.sort_by(|x, y| by_num(x.score, y.score));
            if all.is_empty() {
                break;
            }
            let index = RoadIndex::new(&self.roads);
            let open = |me: &Self, l: &Oriented, clear: f64| -> bool {
                evenly(&[l.a, l.b], 4.0).iter().all(|&q| {
                    me.plans.iter().all(|plan| off_rect(&plan.rect, q) >= clear)
                        && index.nearest(q[0], q[1], Some(12.0)).is_none()
                        && me.off_motorway(q)
                }) && me
                    .crossings
                    .iter()
                    .all(|&c| dist(mid(c), mid([l.a, l.b])) >= PIECE_BRIDGES_APART)
            };
            let to = all
                .iter()
                .find(|l| open(self, l, BRIDGE_CLEAR))
                .or_else(|| all.iter().find(|l| open(self, l, 12.0)))
                .unwrap_or(&all[0])
                .to;
            let first_b = all.iter().find(|l| l.to == to).unwrap().b;
            let village = self.plans[self.areas_on(to, first_b)[0]].name.clone();
            // (Each pass's tries worked out before any is laid: until one is, the roads stay as they are.)
            let passes: Vec<Vec<&Oriented>> = [BRIDGE_CLEAR, 12.0]
                .iter()
                .map(|&clear| {
                    all.iter()
                        .filter(|o| o.to == to && open(self, o, clear))
                        .take(PIECE_TRIES)
                        .collect()
                })
                .collect();
            drop(index);
            let mut done = false;
            for tries in passes {
                for l in tries {
                    let at = self.roads.len();
                    let len = dist(l.a, l.b);
                    let u: Pt = [(l.b[0] - l.a[0]) / len, (l.b[1] - l.a[1]) / len];
                    let ka = self.areas_on(l.from, l.a)[0];
                    let kb = self.areas_on(l.to, l.b)[0];
                    let ma = self.approach(
                        &Port {
                            road: at,
                            end: 0,
                            area: -1,
                            p: l.a,
                            dir: [-u[0], -u[1]],
                            used: false,
                        },
                        ka,
                    );
                    let mb = match &ma {
                        Some(_) => self.approach(
                            &Port {
                                road: at,
                                end: 1,
                                area: -1,
                                p: l.b,
                                dir: u,
                                used: false,
                            },
                            kb,
                        ),
                        None => None,
                    };
                    let (Some(ma), Some(mb)) = (ma, mb) else {
                        continue;
                    };
                    let bridge = self.name(
                        &format!("{village} Bridge"),
                        &format!("{village} Old Bridge"),
                    );
                    self.roads.push(super::crossing(
                        l.a,
                        l.b,
                        [RoadEnd::Join, RoadEnd::Join],
                        bridge,
                    ));
                    self.crossings.push([l.a, l.b]);
                    for (made, place) in [
                        (ma, self.plans[kb].name.clone()),
                        (mb, self.plans[ka].name.clone()),
                    ] {
                        let (_, last) = self.lay_made(
                            &made,
                            &format!("{place} Road"),
                            &format!("{place} Lane"),
                        );
                        if last && let Some(p) = &made.pb.port {
                            self.mark_used(p);
                        }
                    }
                    done = true;
                    break;
                }
                if done {
                    break;
                }
            }
            if done {
                joined.push(to);
            } else {
                lost.push(to);
                self.failed.push(format!("no bridge to {village}"));
            }
        }
    }

    /// A country road from port `q` (a bridge's end, heading off it) to area `k`; None if
    /// there is no way (or only over the water).
    fn approach(&mut self, q: &Port, k: usize) -> Option<Made> {
        let w = Way {
            p: q.p,
            dir: q.dir,
            reach: None,
            port: Some(q.clone()),
        };
        if let Some((p, _)) = self.straight_on(&w, k) {
            let pts = curve(&evenly(&[w.p, p], CTRL_APART), 1.0, false);
            let pb = Way::at(p, [-w.dir[0], -w.dir[1]]);
            return Some(Made {
                road: country(pts, ""),
                pa: w,
                pb,
                bad: 0,
                cells: None,
            });
        }
        let ins: Vec<Way> = self
            .ways_out(k, w.p)
            .into_iter()
            .take(WAYS)
            .map(|x| x.0)
            .collect();
        let ck = self.plans[k].centre;
        let span = super::pieces::or_one(dist(w.p, ck));
        let toward: Pt = [(ck[0] - w.p[0]) / span, (ck[1] - w.p[1]) / span];
        let made = self.tried(vec![w.clone()], ins, toward, Some(&w), None);
        made.filter(|m| m.bad < 3)
    }

    /// The ways out of the world (from the ports left over, to the nearest edge), and the country roads to an island's
    /// causeways.
    pub fn ways_out_of_world(&mut self, rand: &mut Rand, causeways: &[(Pt, Pt, usize)]) {
        let land = self.land;
        let (gw, gd) = (land.gw, land.gd);
        let (w, d) = (land.w, land.d);
        let outs = if self.spec.water == WaterKind::Island {
            0.0
        } else {
            between(&mut || rand(), self.spec.exits)
        };
        const EDGE_NAME: [&str; 4] = ["North", "East", "South", "West"];
        let mut used_edges: Vec<usize> = Vec::new();
        let mut no_way: HashMap<(usize, u8), Vec<usize>> = HashMap::new();
        let mut made = 0.0;
        let dry_edge: Vec<bool> = (0..4)
            .map(|side| {
                let n = if side % 2 == 1 { gd } else { gw };
                (0..n).any(|k| {
                    let i = [k, k * gw + gw - 1, (gd - 1) * gw + k, k * gw][side];
                    self.router.wet_near[i] == 0
                })
            })
            .collect();
        let classic = self.spec.classic;
        let over_climb = |p: Pt, side: usize, dd: f64| -> f64 {
            if classic {
                return 0.0;
            }
            let along_ = if side % 2 == 1 { p[1] } else { p[0] };
            let mut low = f64::INFINITY;
            let mut t = f64::max(0.0, along_ - EDGE_WINDOW);
            while t <= (if side % 2 == 1 { d } else { w }).min(along_ + EDGE_WINDOW) {
                let (x, z) = if side % 2 == 1 {
                    (if side == 1 { w - 1.0 } else { 0.0 }, t)
                } else {
                    (t, if side == 2 { d - 1.0 } else { 0.0 })
                };
                low = low.min(land.at(x, z));
                t += CELL;
            }
            f64::max(0.0, (low - land.at(p[0], p[1])).abs() - ROUTE_GRADE * dd) * OVER_CLIMB
        };
        let mut tries = 0.0;
        while made < outs && tries < outs + 12.0 {
            tries += 1.0;
            let mut ports: Vec<Port> = self
                .plans
                .iter()
                .flat_map(|p| p.ports.clone())
                .filter(|q| !self.continued(q))
                .collect();
            ports.sort_by_key(|q| q.used);
            let mut best: Option<(Port, usize, f64)> = None;
            for q in &ports {
                for (side, dd) in [q.p[1], w - q.p[0], d - q.p[1], q.p[0]]
                    .into_iter()
                    .enumerate()
                {
                    if !dry_edge[side]
                        || no_way
                            .get(&(q.road, q.end))
                            .is_some_and(|l| l.contains(&side))
                    {
                        continue;
                    }
                    // (Not across the river to its far edge.)
                    if self.river.is_some()
                        && side % 2 == 0
                        && self.bank(q.p) != if side == 0 { -1 } else { 1 }
                    {
                        continue;
                    }
                    let f = FACING[side];
                    let score = dd - (q.dir[0] * f[0] + q.dir[1] * f[1]) * 80.0
                        + if q.used { 400.0 } else { 0.0 }
                        + if used_edges.contains(&side) {
                            500.0
                        } else {
                            0.0
                        }
                        + over_climb(q.p, side, dd);
                    if best.as_ref().is_none_or(|b| score < b.2) {
                        best = Some((q.clone(), side, score));
                    }
                }
            }
            let Some((q, side, _)) = best else { break };
            let f = FACING[side];
            let toward: Pt = [q.p[0] + f[0] * 400.0, q.p[1] + f[1] * 400.0];
            // (A T off a street facing the edge, if the port doesn't.)
            let tee = if q.dir[0] * f[0] + q.dir[1] * f[1] < pmath::cos(SIDE_FACING) {
                self.side_t(q.area as usize, toward)
                    .into_iter()
                    .next()
                    .map(|x| x.0)
            } else {
                None
            };
            let from = tee.unwrap_or_else(|| self.router.via(&self.roads, &q, toward));
            let on_edge = |i: usize| {
                [
                    i / gw == 0,
                    i % gw == gw - 1,
                    i / gw == gd - 1,
                    i.is_multiple_of(gw),
                ][side]
            };
            let ends: Vec<Pt> = from.port.as_ref().map_or(Vec::new(), |p| vec![p.p, from.p]);
            let goal = |i: usize, h: Option<usize>, _: bool| {
                if on_edge(i) && h.is_none_or(|h| along(h, f) > 0.9) {
                    0.0
                } else {
                    -1.0
                }
            };
            let guess = |i: usize| {
                [
                    (i / gw) as f64,
                    (gw - 1 - i % gw) as f64,
                    (gd - 1 - i / gw) as f64,
                    (i % gw) as f64,
                ][side]
            };
            let costs = self.router.costs(&ends);
            let found =
                self.router
                    .route(std::slice::from_ref(&from), &goal, &guess, Some(f), &costs);
            drop(costs);
            let Some(found) = found else {
                // (Another port or edge, then.)
                no_way.entry((q.road, q.end)).or_default().push(side);
                continue;
            };
            let whole = self.router.to_edge(&from, &found.cells, side, "");
            let laid = self.router.course(
                &self.roads,
                whole,
                &from,
                Some(&found.cells),
                None,
                side as i64,
            );
            for road in laid.laid {
                let name = self.name(
                    &format!("{} Road", EDGE_NAME[side]),
                    &format!("{} Lane", EDGE_NAME[side]),
                );
                let settled = self.router.settle(road);
                self.roads.push(RoadPlan {
                    name: Some(name),
                    ..settled
                });
            }
            if from.port.is_some() && laid.first {
                self.mark_used(&q);
            }
            used_edges.push(side);
            made += 1.0;
        }
        // An island's causeways: a country road to each from the nearest port (one nobody took first).
        for &(cp, cdir, croad) in causeways {
            let way = Way::at(cp, cdir);
            let goal_cell = self.router.out_cell(&way);
            let comes_in = way_in(&way);
            let mut ports: Vec<Port> = self
                .plans
                .iter()
                .flat_map(|p| p.ports.clone())
                .filter(|q| !self.continued(q))
                .collect();
            ports.sort_by(|x, y| {
                x.used
                    .cmp(&y.used)
                    .then(by_num(dist(x.p, cp), dist(y.p, cp)))
            });
            let mut laid_one = false;
            for q in ports.iter().take(4) {
                let from = self.router.via(&self.roads, q, cp);
                let ends = vec![q.p, from.p, cp];
                let l = super::pieces::or_one(dist(from.p, cp));
                let goal = |i: usize, h: Option<usize>, loose: bool| {
                    if i == goal_cell && comes_in(h, loose) {
                        0.0
                    } else {
                        -1.0
                    }
                };
                let guess = |i: usize| dist(land.centre(i), cp) / CELL;
                let costs = self.router.costs(&ends);
                let found = self.router.route(
                    std::slice::from_ref(&from),
                    &goal,
                    &guess,
                    Some([(cp[0] - from.p[0]) / l, (cp[1] - from.p[1]) / l]),
                    &costs,
                );
                drop(costs);
                let Some(found) = found else { continue };
                let area = self.plans[q.area as usize].name.clone();
                let whole = self.router.road(
                    &from,
                    &found.cells,
                    Some(&way),
                    [RoadEnd::Join, RoadEnd::Join],
                    "",
                );
                let laid = self.router.course(
                    &self.roads,
                    whole,
                    &from,
                    Some(&found.cells),
                    Some(&way),
                    -1,
                );
                for road in laid.laid {
                    let name = self.name(&format!("{area} Road"), &format!("{area} Lane"));
                    let settled = self.router.settle(road);
                    self.roads.push(RoadPlan {
                        name: Some(name),
                        ..settled
                    });
                }
                if laid.first && from.port.is_some() {
                    self.mark_used(q);
                }
                laid_one = true;
                made += 1.0;
                break;
            }
            if !laid_one {
                let line = format!(
                    "no country road to the {}",
                    self.roads[croad].name.as_deref().unwrap_or("undefined")
                );
                self.failed.push(line);
            }
        }
        let least = self.spec.exits[0];
        if made < least {
            let words = WORDS
                .get(least as usize)
                .map_or_else(|| js::number_to_string(least), |w| w.to_string());
            self.failed.push(format!(
                "{} ways out of the world ({words} or more wanted)",
                js::number_to_string(made)
            ));
        }
    }

    /// The country road on from port `q` (of area `k`; -1: a bridge's end) as it would be laid (`wayOn`).
    fn way_on(&mut self, q: &Port, k: i64) -> Option<Onward> {
        let others: Vec<Port> = self
            .plans
            .iter()
            .enumerate()
            .filter(|(a, _)| *a as i64 != k)
            .flat_map(|(_, o)| {
                o.ports
                    .iter()
                    .filter(|x| !x.used && !self.continued(x))
                    .cloned()
            })
            .collect();
        self.router.onward(&self.roads, q, &others)
    }

    /// Lays the country road on from a port, named for `place`: whether its first piece leaves the port (`layOn`).
    fn lay_on(&mut self, on: &Onward, place: &str) -> bool {
        let laid = self.router.lay_onward(&self.roads, on);
        for road in laid.laid {
            let name = self.name(&format!("{place} Road"), &format!("{place} Lane"));
            self.roads.push(RoadPlan {
                name: Some(name),
                ..road
            });
        }
        if laid.last
            && let Some(to) = &on.made.to
        {
            self.mark_used(to);
        }
        laid.first
    }

    /// Ports nobody took: a country road on from each, to the nearest country road, another area's port nobody took
    /// or the edge of the world, whichever is nearest.
    pub fn ports_on(&mut self) {
        let land = self.land;
        for k in 0..self.plans.len() {
            for i in 0..self.plans[k].ports.len() {
                let q = self.plans[k].ports[i].clone();
                if q.used || self.continued(&q) {
                    continue;
                }
                let Some(on) = self.way_on(&q, k as i64) else {
                    // (A place's street running out to the shore, or up to land no country road could climb: it ends there.)
                    let shore = !self.spec.classic
                        && [8.0, 16.0, 24.0, 32.0, 40.0, 48.0, 56.0]
                            .iter()
                            .any(|&d| land.wet(q.p[0] + q.dir[0] * d, q.p[1] + q.dir[1] * d, 4.0));
                    if !shore && !self.router.steep_on.iter().any(|s| same_port(s, &q)) {
                        let line = format!("no country road on from {}", self.plans[k].name);
                        self.failed.push(line);
                    }
                    continue;
                };
                let place = self.plans[k].name.clone();
                if self.lay_on(&on, &place) {
                    self.plans[k].ports[i].used = true;
                }
            }
        }
    }

    /// More bridges over a river (a few villages round the town: one; many: two), the most useful first, each laid
    /// only if a country road goes on from both its ends.
    pub fn more_bridges(&mut self) {
        let (Some(river), Some(options)) = (self.river, self.spec.options.as_ref()) else {
            return;
        };
        let land = self.land;
        let (w, d) = (land.w, land.d);
        let mut more = match options.villages {
            Villages::None => 0,
            Villages::Few => 1,
            Villages::Many => 2,
        };
        let index = RoadIndex::new(&self.roads);
        let heading = |x: f64| pmath::atan2(river.z(x + 4.0) - river.z(x - 4.0), 8.0);
        let mut sites: Vec<(Pt, Pt, f64)> = Vec::new();
        let mut x = 80.0;
        while x <= w - 80.0 && more > 0 {
            let here = x;
            x += 8.0;
            if (heading(here - 24.0) - heading(here + 24.0)).abs() > 0.2 {
                continue;
            }
            let slope = (river.z(here + 1.0) - river.z(here - 1.0)) / 2.0;
            let l = pmath::hypot(1.0, slope);
            let back = river.half(here) / l + BRIDGE_IN;
            let a: Pt = [
                round2(here + (slope / l) * back),
                round2(river.z(here) - back / l),
            ];
            let Some((wet, b, _)) = across(river, a, BRIDGE_IN + 4.0) else {
                continue;
            };
            if wet[1] - wet[0] + 2.0 * DECK_PAST > BRIDGE_SPAN {
                continue;
            }
            let pts = evenly(&[a, b], 2.0);
            if [a, b].iter().any(|p| {
                p[0].min(p[1]).min(w - p[0]).min(d - p[1]) < 40.0 || land.wet(p[0], p[1], 2.0)
            }) {
                continue;
            }
            if pts.iter().any(|&p| {
                self.plans
                    .iter()
                    .any(|plan| off_rect(&plan.rect, p) < BRIDGE_CLEAR)
                    || index.nearest(p[0], p[1], Some(12.0)).is_some()
                    || !self.off_motorway(p)
            }) {
                continue;
            }
            let near = |p: Pt| {
                index
                    .nearest(p[0], p[1], Some(300.0))
                    .map_or(300.0, |n| n.dist)
            };
            sites.push((a, b, near(a) + near(b)));
        }
        drop(index);
        sites.sort_by(|x, y| by_num(x.2, y.2));
        let mid = |[a, b]: [Pt; 2]| -> Pt { [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0] };
        for (a, b, _) in sites {
            if more <= 0 {
                break;
            }
            if self
                .crossings
                .iter()
                .any(|&c| dist(mid(c), mid([a, b])) < BRIDGE_APART)
            {
                continue;
            }
            let at = self.roads.len();
            let len = dist(a, b);
            let u: Pt = [(b[0] - a[0]) / len, (b[1] - a[1]) / len];
            let ends = [
                Port {
                    road: at,
                    end: 0,
                    area: -1,
                    p: a,
                    dir: [-u[0], -u[1]],
                    used: false,
                },
                Port {
                    road: at,
                    end: 1,
                    area: -1,
                    p: b,
                    dir: u,
                    used: false,
                },
            ];
            let ons: Vec<Option<Onward>> = ends.iter().map(|q| self.way_on(q, -1)).collect();
            // (Not one both of whose roads on run out of the world: it would join nothing, a network of its own.)
            if ons.iter().any(Option::is_none) || ons.iter().flatten().all(|o| o.made.side >= 0) {
                continue;
            }
            let place_near = |me: &Self, p: Pt| -> String {
                let mut on_bank: Vec<&AreaPlan> = me
                    .plans
                    .iter()
                    .filter(|plan| me.bank(plan.centre) == me.bank(p))
                    .collect();
                on_bank.sort_by(|x, y| by_num(dist(x.centre, p), dist(y.centre, p)));
                on_bank
                    .first()
                    .copied()
                    .unwrap_or(&me.plans[0])
                    .name
                    .clone()
            };
            let named = place_near(self, a);
            let bridge = self.name(&format!("{named} Bridge"), &format!("{named} Old Bridge"));
            self.roads.push(super::crossing(
                a,
                b,
                [RoadEnd::Join, RoadEnd::Join],
                bridge,
            ));
            self.crossings.push([a, b]);
            for (e, on) in ons.into_iter().enumerate() {
                let place = place_near(self, ends[e].p);
                if !self.lay_on(on.as_ref().unwrap(), &place) {
                    let line = format!(
                        "no country road on from {}",
                        self.roads[at].name.as_deref().unwrap_or("undefined")
                    );
                    self.failed.push(line);
                }
            }
            more -= 1;
        }
    }

    /// The motorway laid on `route` over the roads laid since (`finishMotorway`), named among the roads' names.
    pub fn finish_motorway(
        &mut self,
        route: &MotorwayRoute,
        wet: &dyn Fn(f64, f64) -> bool,
        town: Pt,
        height: &dyn Fn(f64, f64) -> f64,
    ) -> Option<MotorwayLaid> {
        let (roads, names) = (&self.roads, &mut self.road_names);
        finish_motorway(
            route,
            roads,
            wet,
            town,
            roads.len(),
            &mut |wanted: &str| unique_name(names, wanted, &format!("{wanted} Old")),
            Some(height),
        )
    }

    /// A country road from the main town under the motorway at its junction's gate, then on from there. Whether one
    /// was laid.
    pub fn junction_link(&mut self, route: &MotorwayRoute, main_centre: Pt) -> bool {
        let land = self.land;
        let (_, far, dir) = gate_ends(route, main_centre);
        let goal_cell = land.cell(far[0], far[1]);
        let outs: Vec<Way> = self
            .ways_out(0, far)
            .into_iter()
            .take(WAYS)
            .map(|x| x.0)
            .collect();
        if outs.is_empty() {
            return false;
        }
        let ends: Vec<Pt> = outs
            .iter()
            .flat_map(|w| w.port.as_ref().map(|p| [p.p, w.p]))
            .flatten()
            .collect();
        let goal = |i: usize, h: Option<usize>, _: bool| {
            if i == goal_cell && h.is_none_or(|h| along(h, dir) > 0.9) {
                0.0
            } else {
                -1.0
            }
        };
        let guess = |i: usize| dist(land.centre(i), far) / CELL;
        let costs = self.router.costs(&ends);
        let found = self.router.route(&outs, &goal, &guess, Some(dir), &costs);
        drop(costs);
        let Some(found) = found else { return false };
        let from = outs[found.from].clone();
        let end = Way::at([round2(far[0]), round2(far[1])], [-dir[0], -dir[1]]);
        let town = self.plans[0].name.clone();
        let whole = self.router.road(
            &from,
            &found.cells,
            Some(&end),
            [RoadEnd::Join, RoadEnd::Join],
            "",
        );
        let laid = self.router.course(
            &self.roads,
            whole,
            &from,
            Some(&found.cells),
            Some(&end),
            -1,
        );
        for road in laid.laid {
            let name = self.name(&format!("{town} Road"), &format!("{town} Lane"));
            let settled = self.router.settle(road);
            self.roads.push(RoadPlan {
                name: Some(name),
                ..settled
            });
        }
        if laid.first
            && let Some(p) = &from.port
        {
            self.mark_used(p);
        }
        // (On from its far end.)
        let q = Port {
            road: self.roads.len() - 1,
            end: 1,
            area: -1,
            p: end.p,
            dir,
            used: false,
        };
        let on = self.way_on(&q, -1);
        let laid_on = match &on {
            Some(on) => self.lay_on(on, &town),
            None => false,
        };
        if !laid_on {
            self.roads[q.road].ends[1] = RoadEnd::Dead;
        }
        true
    }

    /// Ports still nobody's (no way on from them): their roads end there, inside their area.
    pub fn ends_of_ports(&mut self) {
        for k in 0..self.plans.len() {
            for i in 0..self.plans[k].ports.len() {
                let q = self.plans[k].ports[i].clone();
                let road = &mut self.roads[q.road];
                road.ends[q.end as usize] = if q.used { RoadEnd::Join } else { RoadEnd::Dead };
                if q.used {
                    continue;
                }
                // (A bridge stays whole: a bridge to nowhere is a fault.)
                if road.bridge.is_some() {
                    let line = format!(
                        "no country road on from {}",
                        road.name.as_deref().unwrap_or("undefined")
                    );
                    self.failed.push(line);
                    continue;
                }
                // A dead end stops inside its area, not out in the fields.
                let r = self.plans[k].rect.clone();
                let within = |[x, z]: Pt| {
                    x > r.x + 10.0 && z > r.z + 10.0 && x < r.x + r.w - 10.0 && z < r.z + r.d - 10.0
                };
                let mut pts = self.roads[q.road].points.clone();
                if q.end == 0 {
                    pts.reverse();
                }
                let mut keep = pts.len();
                while keep > 2 && !within(pts[keep - 1]) {
                    keep -= 1;
                }
                // (Not back past where another road joins it.)
                let width = self.roads[q.road].width;
                for (oi, o) in self.roads.iter().enumerate() {
                    if oi == q.road {
                        continue;
                    }
                    for e in [o.points[0], o.points[o.points.len() - 1]] {
                        let mut k2 = pts.len() as i64 - 1;
                        while k2 >= keep as i64 {
                            if dist(pts[k2 as usize], e) <= o.width.max(width) / 2.0 + 1.0 {
                                keep = k2 as usize + 1;
                                break;
                            }
                            k2 -= 1;
                        }
                    }
                }
                // (An area at its courts already: cut back to the last road that meets it, joined there.)
                let courts = self
                    .roads
                    .iter()
                    .filter(|o| {
                        o.area == Some(k as f64)
                            && o.kind != Some(RoadKind::Trail)
                            && o.ends.contains(&RoadEnd::Dead)
                    })
                    .map(|o| o.ends.iter().filter(|&&e| e == RoadEnd::Dead).count())
                    .sum::<usize>();
                if courts > if k == 0 { BIG_COURTS } else { COURTS }
                    && let Some(met) = (1..pts.len()).rev().find(|&k2| {
                        self.roads.iter().enumerate().any(|(oi, o)| {
                            oi != q.road
                                && [o.points[0], o.points[o.points.len() - 1]]
                                    .iter()
                                    .any(|&e| dist(pts[k2], e) <= o.width.max(width) / 2.0 + 1.0)
                        })
                    })
                {
                    keep = met + 1;
                    self.roads[q.road].ends[q.end as usize] = RoadEnd::Join;
                }
                if keep < pts.len() {
                    pts.truncate(keep);
                    if q.end == 0 {
                        pts.reverse();
                    }
                    self.roads[q.road].points = pts;
                }
            }
        }
    }
}
