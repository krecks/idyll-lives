//! The street's own parts: sidewalks, road surfaces and markings, roundabout fountains, median trees, motorway
//! barriers and signs, bridges and overpasses.

use super::*;

/// The static part of chunk at (`x`, `z`), added if new.
fn at(out: &mut Vec<(i64, StaticPart)>, x: f64, z: f64) -> &mut StaticPart {
    let id = key_of(chunk_at(x, z));
    let i = match out.iter().position(|(k, _)| *k == id) {
        Some(i) => i,
        None => {
            out.push((id, StaticPart::default()));
            out.len() - 1
        }
    };
    &mut out[i].1
}

impl TownStreet<'_> {
    pub(super) fn plan_statics(&self) -> Vec<(i64, StaticPart)> {
        let mut out: Vec<(i64, StaticPart)> = Vec::new();
        let base = self.base;
        let inner: Option<(&dyn RoadLevels, &[RoadPlan])> = match (&self.levels, &self.deck) {
            (Some(l), _) => Some((
                l as &dyn RoadLevels,
                self.world
                    .meta
                    .as_ref()
                    .and_then(|m| m.roads.as_deref())
                    .unwrap_or(&[]),
            )),
            (None, Some(d)) => Some((d as &dyn RoadLevels, &base.all[..])),
            _ => None,
        };
        let walk_levels = rebase(inner, &base.walk, &base.walk_at);
        let surf_levels = rebase(inner, &base.surfaced, &base.surfaced_at);
        let trail_levels = rebase(inner, &base.trail, &base.trail_at);
        let road_levels = rebase(inner, &base.roads, &base.roads_at);
        self.static_roads(&mut out, &walk_levels, &surf_levels, &trail_levels);
        self.static_fountains(&mut out, &road_levels);
        self.static_median_trees(&mut out, &road_levels);
        let sl = lv(&surf_levels);
        self.static_barriers(&mut out, sl);
        self.static_decks(&mut out, sl);
        out
    }

    /// Sidewalks, kerbs, the junctions' pads, corners and markings, and the road and trail surfaces, by chunk.
    fn static_roads(
        &self,
        out: &mut Vec<(i64, StaticPart)>,
        walk_levels: &Option<Rebased>,
        surf_levels: &Option<Rebased>,
        trail_levels: &Option<Rebased>,
    ) {
        let base = self.base;
        let mut into = RoadMeshes::new();
        into.walk = Geo::routing();
        into.shadows = Geo::routing();
        into.shadows.color("#000000", 1.0);
        if self.options.ground {
            into.median = Some(Geo::routing());
        }
        let m = road_meshes(
            &base.walk,
            None,
            0.0,
            into,
            MeshParts::Sidewalks,
            &self.junctions,
            None,
            lv(walk_levels),
        );
        for p in m.walk.routed.iter().flatten() {
            let (x, z) = p.middle();
            let target = at(out, x, z);
            if p.n[1].abs() >= UPRIGHT {
                p.replay(&mut target.parts.walk);
            } else {
                upright(p, &mut target.parts.props.geo);
            }
        }
        route(m.shadows.routed.as_deref(), out, &mut |s| {
            &mut s.parts.shadows
        });
        if let Some(md) = &m.median {
            route(md.routed.as_deref(), out, &mut |s| &mut s.median);
        }
        if self.options.ground {
            let mut into = RoadMeshes::new();
            into.surface = Geo::routing();
            into.marks = Some(Geo::routing());
            let surfaced = &base.surfaced;
            let worn = |ri: usize| carriageway(&surfaced[ri]) / 2.0;
            let m = road_meshes(
                surfaced,
                None,
                0.0,
                into,
                MeshParts::Surface,
                &self.junctions,
                Some(&worn),
                lv(surf_levels),
            );
            route(m.surface.routed.as_deref(), out, &mut |s| &mut s.road);
            route(
                m.marks.as_ref().and_then(|g| g.routed.as_deref()),
                out,
                &mut |s| &mut s.marks,
            );
            let mut into = RoadMeshes::new();
            into.surface = Geo::routing();
            let m = road_meshes(
                &base.trail,
                None,
                0.0,
                into,
                MeshParts::Surface,
                &[],
                None,
                lv(trail_levels),
            );
            route(m.surface.routed.as_deref(), out, &mut |s| &mut s.trail);
        }
    }

    /// A fountain in the middle of every roundabout, flowers round it.
    fn static_fountains(&self, out: &mut Vec<(i64, StaticPart)>, road_levels: &Option<Rebased>) {
        let base = self.base;
        let has = self.options.has;
        for road in &base.roads {
            if road.island.as_deref() != Some("fountain") {
                continue;
            }
            let [cx, cz] = centroid(&road.points);
            let y = match (&self.levels, road_levels) {
                (Some(_), Some(l)) => l.road(road, 0.0),
                _ => 0.0,
            };
            let p = &mut at(out, cx, cz).parts;
            p.put(
                has,
                None,
                prop::FOUNTAIN,
                cx,
                cz,
                hash(cx, cz, 90.0) * 6.28,
                0.85,
                0.85,
                y,
            );
            for k in 0..10 {
                let a = (k as f64 / 10.0) * PI * 2.0;
                let flower = Inst::new(
                    cx + client_base::pmath::cos(a) * 2.6,
                    cz + client_base::pmath::sin(a) * 2.6,
                    0.9 + hash(cx, k as f64, 91.0) * 0.3,
                    0.85 + hash(cz, k as f64, 92.0) * 0.3,
                    a,
                );
                p.plants[FLOWERS].push(flower.lifted(y));
            }
        }
    }

    /// Trees down the middle of each avenue's median, none near its junctions.
    fn static_median_trees(&self, out: &mut Vec<(i64, StaticPart)>, road_levels: &Option<Rebased>) {
        let base = self.base;
        let has = self.options.has;
        for road in &base.roads {
            if kind_info(road.kind).median == 0.0 || road.points.len() < 2 {
                continue;
            }
            let ls = lengths(&road.points);
            let total = ls[ls.len() - 1];
            let cut = junction_stretches(road, &self.junctions, Some(&ls));
            let mut s = MEDIAN_TREE_EVERY / 2.0;
            while s < total - 2.0 {
                if !cut
                    .iter()
                    .any(|[a, b]| s > a - MEDIAN_TREE_CLEAR && s < b + MEDIAN_TREE_CLEAR)
                {
                    let p = point_at(&road.points, s, &ls).p;
                    let scale = 0.62 + hash(p[0], p[1], 131.0) * 0.12;
                    let y = road_levels.as_ref().map_or(0.0, |l| l.road(road, s)) + WALK_Y;
                    at(out, p[0], p[1]).parts.put(
                        has,
                        None,
                        MEDIAN_TREE,
                        p[0],
                        p[1],
                        hash(p[0], p[1], 132.0) * 6.28,
                        scale,
                        scale,
                        y,
                    );
                }
                s += MEDIAN_TREE_EVERY;
            }
        }
    }

    /// The concrete barrier between a motorway's two carriageways, at their height, and the motorway signs.
    fn static_barriers(&self, out: &mut Vec<(i64, StaticPart)>, sl: Option<&dyn RoadLevels>) {
        let all = &self.base.surfaced;
        let has = self.options.has;
        for pr in all_barriers(all) {
            for run in &pr.runs {
                let mut g = Geo::routing();
                barrier(
                    &mut g,
                    run,
                    &|q| {
                        sl.map_or(0.0, |l| {
                            (l.road(&all[pr.a], q.sa) + l.road(&all[pr.b], q.sb)) / 2.0
                        }) + ROAD_Y
                    },
                    false,
                );
                route(g.routed.as_deref(), out, &mut |s| &mut s.parts.props.geo);
            }
        }
        for spot in sign_spots(all, sl) {
            at(out, spot.x, spot.z).parts.put(
                has,
                None,
                MOTORWAY_SIGN,
                spot.x,
                spot.z,
                spot.yaw,
                1.0,
                1.0,
                spot.y,
            );
        }
    }

    /// Bridges and causeways, overpasses, a solid ramp's walls.
    fn static_decks(&self, out: &mut Vec<(i64, StaticPart)>, sl: Option<&dyn RoadLevels>) {
        let all = &self.base.surfaced;
        let pairs = motorway_pairs(all);
        struct Into<'o>(&'o mut Vec<(i64, StaticPart)>);
        impl PainterAt for Into<'_> {
            fn painter(&mut self, x: f64, z: f64) -> &mut Painter {
                let id = key_of(chunk_at(x, z));
                let i = match self.0.iter().position(|(k, _)| *k == id) {
                    Some(i) => i,
                    None => {
                        self.0.push((id, StaticPart::default()));
                        self.0.len() - 1
                    }
                };
                &mut self.0[i].1.parts.props
            }
        }
        for (ri, road) in all.iter().enumerate() {
            let concrete = is_separated(road.kind);
            let pair = pairs.get(&ri);
            let deck_fn = |s0: f64| move |u: f64| sl.map_or(0.0, |l| l.road(road, s0 + u));
            let bed = |x: f64, z: f64| {
                self.levels
                    .as_ref()
                    .map_or(0.0, |l| l.surface.land_at(x, z))
            };
            let under = |x: f64, z: f64| self.levels.as_ref().map_or(0.0, |l| l.ground_under(x, z));
            let stops_from = |s0: f64, s1: f64| -> Vec<f64> {
                level_stops(road)
                    .into_iter()
                    .filter(|&s| s > s0 && s < s0 + 1e9)
                    .map(|s| s - s0)
                    .filter(|&u| u < s1 - s0)
                    .collect()
            };
            let deck = |out: &mut Vec<(i64, StaticPart)>, s0: f64, s1: f64, solid: bool| {
                let clear: Vec<[f64; 2]> = road
                    .crosses
                    .iter()
                    .flatten()
                    .filter_map(|c| {
                        let half =
                            ((all.get(c.road as usize).map_or(7.0, |r| r.width)) / 2.0 + 2.0) * 1.6;
                        (c.s > s0 && c.s < s1).then_some([c.s - s0 - half, c.s - s0 + half])
                    })
                    .collect();
                let d = deck_fn(s0);
                let h = sl.map(|_| DeckHeights {
                    deck: &d,
                    ground: &under,
                    stops: stops_from(s0, s1),
                });
                overpass(
                    &stretch_of(road, s0, s1),
                    road.width,
                    &mut Into(out),
                    h.as_ref(),
                    &OverpassOptions {
                        inner: pair.map(|p| p.side as f64),
                        inner_apron: pair.map(|p| p.verge / 2.0),
                        solid,
                        clear,
                    },
                );
            };
            for [s0, s1] in bridge_spans(road) {
                if concrete {
                    deck(out, s0, s1, false);
                } else {
                    let d = deck_fn(s0);
                    let h = sl.map(|_| DeckHeights {
                        deck: &d,
                        ground: &bed,
                        stops: stops_from(s0, s1),
                    });
                    bridge(
                        &stretch_of(road, s0, s1),
                        road.width,
                        &mut Into(out),
                        h.as_ref(),
                    );
                }
            }
            let raised = raised_spans(road);
            for &[s0, s1] in &raised {
                deck(out, s0, s1, false);
            }
            if self.levels.is_none() {
                if let Some(l) = sl {
                    let mut cut = raised.clone();
                    cut.extend(bridge_spans(road));
                    for [s0, s1] in without(&lifted_stretches(road, l), &cut, 0.0) {
                        deck(out, s0, s1, true);
                    }
                }
            }
        }
    }
}
