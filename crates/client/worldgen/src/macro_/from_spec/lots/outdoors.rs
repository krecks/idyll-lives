//! What goes down among the lots: outdoor places and their trails, orchards, the dense pass, the lots numbered.

use super::*;

impl Lots<'_> {
    /// Outdoor places, a trail to each from its area's roads (kept off the water, the car parks and the motorway).
    pub(in super::super) fn outdoor_places(&mut self, dr: &mut Draft) {
        let (t, spec) = (self.t, self.spec);
        let Lots {
            base_roads,
            dp,
            parks,
            trails,
            pads,
            ..
        } = self;
        let (w, d) = (dr.w, dr.d);
        let (wu, du) = (w as usize, d as usize);
        let (land, plans, water_mask) = (&dr.land, &dr.plans, &dr.water_mask);
        let road_names = &mut dr.road_names;
        let mut rand = || dr.world_rand.borrow_mut().next();
        let rect_of = |s: &PlotSlot| plot_rect(t, s);
        // (A trail keeps off the water and the car parks; and the motorway and its ramps, their edges and a little more.)
        let mut keep_off = water_mask.clone();
        let off_motor = raster_roads(
            base_roads.iter().filter(|r| is_separated(r.kind)),
            wu,
            du,
            &|r| r.width / 2.0 + 3.0,
            0.0,
            None,
            None,
        );
        for (i, &m) in off_motor.iter().enumerate() {
            if m != 0 {
                keep_off[i] = 1;
            }
        }
        for p in parks.iter() {
            tiles_of(&p.park.poly, 0.5, &mut |x, z| {
                if x >= 0.0 && z >= 0.0 && x < w && z < d {
                    keep_off[(z * w + x) as usize] = 1;
                }
                false
            });
        }
        // ---- outdoor places, a trail to each from its area's roads ----
        let mut next = 0;
        for (a, plan) in plans.iter().enumerate() {
            let count = between(&mut rand, spec.spots_per_area) + if a == 0 { 1.0 } else { 0.0 };
            for _ in 0..count as usize {
                let id = &spec.spots[next % spec.spots.len()];
                next += 1;
                let Some(place) = t
                    .parks
                    .iter()
                    .rev()
                    .find(|p| p.kind == Some(PublicKind::Outdoor) && &p.id == id)
                else {
                    continue;
                };
                let reach = if spec.classic {
                    f64::INFINITY
                } else {
                    SPOT_REACH
                };
                let Some(pieces::Spot {
                    x,
                    z,
                    facing,
                    w: sw,
                    d: sd,
                }) = site_for(
                    place,
                    plan,
                    land,
                    &dp.lots.ground,
                    water_mask,
                    t,
                    &mut rand,
                    w,
                    d,
                    reach,
                )
                else {
                    continue;
                };
                let u = Unplaced {
                    kind: SlotKind::Outdoor,
                    area: Some(a as f64),
                    template: place.id.clone(),
                    name: format!("{} {}", plan.name, place.name),
                    lot: Some(LotSize::Medium),
                    w: Some(sw),
                    d: Some(sd),
                    garden: None,
                    anchor: None,
                    farm: None,
                    dress: None,
                    upper: None,
                };
                let slot = dp.lots.put(
                    &u,
                    At {
                        x,
                        z,
                        facing,
                        anchor: None,
                    },
                    None,
                    None,
                    &mut rand,
                );
                let r = rect_of(&dp.lots.slots[slot]);
                // (A pad a hair below 0 rounds to 0, not -0.)
                let pad = js::round(land.at(r.x + r.w / 2.0, r.z + r.d / 2.0) * 10.0) / 10.0;
                pads.insert(
                    slot as u32,
                    if pad == 0.0 || pad.is_nan() { 0.0 } else { pad },
                );
                let trail = trail_to(
                    &dp.lots.slots[slot],
                    plan,
                    base_roads,
                    &dp.lots.slots,
                    &keep_off,
                    land,
                    t,
                    w,
                    d,
                );
                // (No way to it: no place there, then. It is the last lot put down.)
                let Some(mut trail) = trail else {
                    dp.lots.slots.pop();
                    pads.remove(&(slot as u32));
                    continue;
                };
                let slot_name = dp.lots.slots[slot].name.clone();
                trail.name = Some(unique_name(
                    road_names,
                    &format!("{slot_name} Trail"),
                    &format!("{slot_name} Path"),
                ));
                trail.area = Some(a as f64);
                // (Nothing else goes down on it.)
                for &[x, z] in &trail.points {
                    dp.lots
                        .ground
                        .take(&rect(x.floor() - 1.0, z.floor() - 1.0, 3.0, 3.0), 0.0);
                }
                trails.push(trail);
            }
        }
    }

    /// Orchards: rows of fruit trees beside each farm (behind it, else to one side).
    pub(in super::super) fn orchards(&mut self, dr: &mut Draft) {
        let t = self.t;
        let dp = &mut self.dp;
        let land = &dr.land;
        let rect_of = |s: &PlotSlot| plot_rect(t, s);
        let mut orchards: Vec<Rect> = Vec::new();
        let wet_in = |r: &Rect| {
            [0.0, 0.5, 1.0].iter().any(|&u| {
                [0.0, 0.5, 1.0]
                    .iter()
                    .any(|&v| land.wet(r.x + r.w * u, r.z + r.d * v, 0.0))
            })
        };
        for i in 0..dp.lots.slots.len() {
            let s = &dp.lots.slots[i];
            if s.lot != Some(LotSize::Farm) {
                continue;
            }
            let r = rect_of(s);
            let (gp, o) = (ORCHARD_GAP, ORCHARD);
            let back = [
                rect(r.x, r.z + r.d + gp, r.w, o),
                rect(r.x + r.w + gp, r.z, o, r.d),
                rect(r.x, r.z - gp - o, r.w, o),
                rect(r.x - gp - o, r.z, o, r.d),
            ];
            let f = s.facing as usize;
            let tries = [&back[f], &back[(f + 1) % 4], &back[(f + 3) % 4]];
            let Some(at) = tries
                .iter()
                .find(|q| dp.lots.ground.free(q, 8.0, false) && !wet_in(q))
                .map(|q| (*q).clone())
            else {
                continue;
            };
            dp.lots.ground.take(&at, 2.0);
            orchards.push(at);
        }

        self.orchards = orchards;
    }

    /// The dense pass: every street built up with real lots, the centre shoulder to shoulder.
    pub(in super::super) fn dense_pass(&mut self, dr: &mut Draft) {
        let (t, spec) = (self.t, self.spec);
        let Lots {
            dp, ways_country, ..
        } = self;
        let (land, plans, centre) = (&dr.land, &dr.plans, &dr.centre);
        let dense_on = !spec.classic;
        let mut dense = || dr.dense_stream.next();
        let gentle_by = |p: Pt| gentle(spec, land, p);
        if dense_on {
            dp.lay(&mut dense, None, None);
            let boxes: Vec<Rect> = plans.iter().map(|p| p.rect.clone()).collect();
            dp.approaches(&mut dense, ways_country, &|a, p| {
                off_rect(&boxes[a], p) < (if a == 0 { APPROACH } else { 0.5 }) && gentle_by(p)
            });
            let polys: Vec<Vec<Pt>> = centre.iter().map(|c| c.poly.clone()).collect();
            raise_places(t, &mut dp.lots.slots, &polys, &mut dense);
        }
    }

    /// No lot whose front door gets no path to a road: left out, the lots after it numbered again.
    pub(in super::super) fn number_lots(&mut self, dr: &mut Draft) {
        let (content, t) = (self.content, self.t);
        let Lots {
            base_roads,
            dp,
            names,
            parks,
            pads,
            ..
        } = self;
        let world_roads = &mut dr.world_roads;
        let rect_of = |s: &PlotSlot| plot_rect(t, s);
        let road_idx = RoadIndex::new(base_roads);
        let rects: Vec<Rect> = dp.lots.slots.iter().map(rect_of).collect();
        let pathless: Vec<f64> = dp
            .lots
            .slots
            .iter()
            .filter(|s| !reaches_road(content, t, &road_idx, &rects, s))
            .map(|s| s.index)
            .collect();
        // (Listed as they were named before the numbering; numbered with the pathless still among them, as the placed lots
        // keep them.)
        let gone: Vec<Dropped> = dp
            .lots
            .slots
            .iter()
            .filter(|s| pathless.contains(&s.index))
            .map(|s| Dropped {
                name: s.name.clone(),
                kind: s.kind,
                lot: s.lot,
                place: None,
            })
            .collect();
        dp.lots.number(names);
        for (r, n) in names.iter().enumerate() {
            if let Some(n) = n {
                world_roads[r].name = Some(n.clone());
            }
        }
        let mut slots = std::mem::take(&mut dp.lots.slots);
        let mut dropped = std::mem::take(&mut dp.lots.dropped);
        if !pathless.is_empty() {
            dropped.extend(gone);
            let kept: Vec<PlotSlot> = slots
                .iter()
                .filter(|s| !pathless.contains(&s.index))
                .cloned()
                .collect();
            let now: HashMap<u64, usize> = kept
                .iter()
                .enumerate()
                .map(|(k, s)| (s.index.to_bits(), k))
                .collect();
            let was = std::mem::take(pads);
            for (k, h) in was {
                if let Some(&to) = now.get(&f64::from(k).to_bits()) {
                    pads.insert(to as u32, h);
                }
            }
            for p in parks.iter_mut() {
                if let Some(s) = p.park.serves {
                    p.park.serves = now.get(&s.to_bits()).map(|&k| k as f64);
                }
            }
            slots = kept
                .into_iter()
                .enumerate()
                .map(|(k, mut s)| {
                    s.index = k as f64;
                    s
                })
                .collect();
        }
        dr.slots = slots;
        dr.dropped = dropped;
    }
}
