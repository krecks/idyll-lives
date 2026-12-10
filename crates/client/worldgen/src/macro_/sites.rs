//! Fitting village sites on the land: the planes and boxes a hamlet may stand on, and `Gen`, which finds where each goes.

use super::*;

/// What `villages_from` puts down: a hamlet, its box's corner, whether it is turned across.
pub(super) struct Put {
    pub(super) hamlet: Hamlet,
    pub(super) x: f64,
    pub(super) z: f64,
    pub(super) swap: bool,
}

/// A box's gentle ground (`planeOf`): its mean height, its tilt and its middle.
#[derive(Clone, Copy, Debug)]
pub(super) struct Plane {
    mean: f64,
    bx: f64,
    bz: f64,
    cx: f64,
    cz: f64,
}

impl Plane {
    fn at(&self, [x, z]: Pt) -> f64 {
        self.mean + self.bx * (x - self.cx) + self.bz * (z - self.cz)
    }
}

/// A site's fit worked out once (`siteFit`): its box, its steepest slope, its plane (a place's world only).
#[derive(Clone, Debug)]
pub(super) struct SiteFit {
    rect: Rect,
    steep: f64,
    plane: Option<Plane>,
}

/// An area's named places to go down once every home has found room: its units (the main town's), its frontage near
/// its heart, the area.
pub(super) type Later = (Option<Vec<Unplaced>>, Vec<Frontage>, usize);

/// A site's fit's key: the candidate, the box's width and depth, how far the generator relaxed (as bits).
pub(super) type SiteKey = (usize, u64, u64, u64);

/// The world being laid before its country roads: what the villages are placed against.
pub(super) struct Gen<'g> {
    pub(super) content: &'g Content,
    pub(super) spec: &'g WorldSpec,
    pub(super) land: &'g Cells,
    pub(super) valley: bool,
    pub(super) reachable: bool,
    pub(super) river: Option<&'g River>,
    pub(super) lake: Pt,
    pub(super) main_centre: Pt,
    pub(super) candidates: Vec<Pt>,
    pub(super) crossings: Vec<[Pt; 2]>,
    pub(super) dry: Option<&'g DryPieces>,
    pub(super) w: f64,
    pub(super) d: f64,
    pub(super) site_fits: RefCell<HashMap<SiteKey, Option<SiteFit>>>,
    pub(super) planes: RefCell<HashMap<[u64; 4], Plane>>,
}

fn rect_key(r: &Rect) -> [u64; 4] {
    [r.x.to_bits(), r.z.to_bits(), r.w.to_bits(), r.d.to_bits()]
}

impl Gen<'_> {
    fn cells_in(&self, r: &Rect, each: &mut dyn FnMut(usize)) {
        let (gw, gd) = (self.land.gw as f64, self.land.gd as f64);
        let mut z = (r.z / CELL).floor().max(0.0);
        while z <= (gd - 1.0).min(((r.z + r.d) / CELL).floor()) {
            let mut x = (r.x / CELL).floor().max(0.0);
            while x <= (gw - 1.0).min(((r.x + r.w) / CELL).floor()) {
                each((z * gw + x) as usize);
                x += 1.0;
            }
            z += 1.0;
        }
    }

    pub(super) fn box_height(&self, r: &Rect) -> f64 {
        let land = self.land;
        let (mut sum, mut n) = (0.0, 0.0);
        self.cells_in(r, &mut |i| {
            sum += land.height[i] as f64;
            n += 1.0;
        });
        if n != 0.0 { sum / n } else { 0.0 }
    }

    /// The gentle ground a box's town is eased to (cached by the box: the land does not change meanwhile).
    pub(super) fn plane_of(&self, r: &Rect) -> Plane {
        if let Some(p) = self.planes.borrow().get(&rect_key(r)) {
            return *p;
        }
        let land = self.land;
        let mut pts: Vec<Pt> = Vec::new();
        let mut hs: Vec<f64> = Vec::new();
        self.cells_in(r, &mut |i| {
            pts.push(land.centre(i));
            hs.push(land.height[i] as f64);
        });
        let n = if pts.is_empty() {
            1.0
        } else {
            pts.len() as f64
        };
        let cx = pts.iter().fold(0.0, |t, p| t + p[0]) / n;
        let cz = pts.iter().fold(0.0, |t, p| t + p[1]) / n;
        let mean = hs.iter().fold(0.0, |t, h| t + h) / n;
        let (mut sxx, mut sxz, mut szz, mut sxh, mut szh) = (0.0, 0.0, 0.0, 0.0, 0.0);
        for (i, &[x, z]) in pts.iter().enumerate() {
            let (dx, dz, dh) = (x - cx, z - cz, hs[i] - mean);
            sxx += dx * dx;
            sxz += dx * dz;
            szz += dz * dz;
            sxh += dx * dh;
            szh += dz * dh;
        }
        let det = sxx * szz - sxz * sxz;
        let (mut bx, mut bz) = if det.abs() > 1e-9 {
            ((sxh * szz - szh * sxz) / det, (szh * sxx - sxh * sxz) / det)
        } else {
            (0.0, 0.0)
        };
        let tilt = pmath::hypot(bx, bz);
        if tilt > GENTLE_TILT {
            bx = (bx * GENTLE_TILT) / tilt;
            bz = (bz * GENTLE_TILT) / tilt;
        }
        let p = Plane {
            mean,
            bx,
            bz,
            cx,
            cz,
        };
        self.planes.borrow_mut().insert(rect_key(r), p);
        p
    }

    /// Whether box `r` (its plane `own`) and box `o` are too far apart in height where they come nearest.
    pub(super) fn planes_apart(&self, own: &Plane, r: &Rect, o: &Rect) -> bool {
        let (pa, pb) = facing_pts(r, o);
        (own.at(pa) - self.plane_of(o).at(pb)).abs()
            > REACHABLE * COUNTRY_GRADE * rect_gap(r, o) + PLANE_SLACK
    }

    fn quarter(&self, p: Pt) -> u8 {
        u8::from(p[0] >= self.w / 2.0) + if p[1] < self.d / 2.0 { 0 } else { 2 }
    }

    fn bank(&self, p: Pt) -> i8 {
        match self.river {
            Some(r) if p[1] < r.z(p[0]) => -1,
            Some(_) => 1,
            None => 0,
        }
    }

    /// `hamlet_fits` at site `at` of `candidates`, clear of `boxes` by `BOX_GAP` and as `clear` keeps it (`siteFit`).
    fn site_fit(
        &self,
        at: usize,
        bw: f64,
        bd: f64,
        relax: f64,
        boxes: &[Rect],
        clear: Option<&dyn Fn(&Rect) -> bool>,
    ) -> Option<SiteFit> {
        let key = (at, bw.to_bits(), bd.to_bits(), relax.to_bits());
        let cached = self.site_fits.borrow().get(&key).cloned();
        let fit = match cached {
            Some(f) => f,
            None => {
                let site = HamletSite {
                    water: self.spec.water,
                    boxes: &[],
                    region: None,
                    crossings: &self.crossings,
                    relax,
                    clear: None,
                };
                let fit = hamlet_fits(self.land, self.candidates[at], [bw, bd], &site).map(
                    |(rect, steep)| {
                        let plane = (!self.spec.classic).then(|| self.plane_of(&rect));
                        SiteFit { rect, steep, plane }
                    },
                );
                self.site_fits.borrow_mut().insert(key, fit.clone());
                fit
            }
        }?;
        if boxes.iter().any(|a| boxes_near(&fit.rect, a)) || clear.is_some_and(|c| !c(&fit.rect)) {
            return None;
        }
        Some(fit)
    }

    /// The villages from the `from`th to the `target`th, with `draw`'s draws: where each
    /// goes (laid on a land of their own; the caller puts them on the world, or only counts them).
    pub(super) fn villages_from(
        &self,
        plans: &[AreaPlan],
        from: usize,
        target: usize,
        clear: Option<&dyn Fn(&Rect) -> bool>,
        region: Option<Region>,
        draw: &mut Rand,
    ) -> Vec<Put> {
        let spec = self.spec;
        let land = self.land;
        let mut boxes: Vec<Rect> = plans.iter().map(|a| a.rect.clone()).collect();
        let mut centres: Vec<Pt> = plans.iter().map(|a| a.centre).collect();
        let mut names: Vec<String> = plans.iter().map(|a| a.name.clone()).collect();
        let mut aside = Laying {
            w: self.w,
            d: self.d,
            roads: Vec::new(),
            plans: Vec::new(),
        };
        let mut out = Vec::new();
        let mut n = from;
        let mut relax = 0.0;
        while n < target {
            let held: Vec<u8> = centres.iter().map(|&c| self.quarter(c)).collect();
            let swap = draw() < 0.35;
            let hb = spec.hamlet.box_;
            let (bw, bd) = if swap { (hb.d, hb.w) } else { (hb.w, hb.d) };
            let mut best: Option<(Pt, f64)> = None;
            for j in 0..self.candidates.len() {
                let at = if relax != 0.0 {
                    self.candidates.len() - 1 - j
                } else {
                    j
                };
                let p = self.candidates[at];
                let near = centres
                    .iter()
                    .fold(f64::INFINITY, |m, &c| m.min(dist(c, p)));
                if near < AREA_APART || near > AREA_REACH + relax * 90.0 {
                    continue;
                }
                let fit = if self.dry.is_some() {
                    let site = HamletSite {
                        water: spec.water,
                        boxes: &boxes,
                        region,
                        crossings: &self.crossings,
                        relax,
                        clear,
                    };
                    hamlet_fits(land, p, [bw, bd], &site).map(|(rect, steep)| SiteFit {
                        rect,
                        steep,
                        plane: None,
                    })
                } else {
                    self.site_fit(at, bw, bd, relax, &boxes, clear)
                };
                let Some(fit) = fit else { continue };
                if self.reachable {
                    let joins = (0..centres.len()).fold(0, |a, k| {
                        if dist(centres[k], p) < dist(centres[a], p) {
                            k
                        } else {
                            a
                        }
                    });
                    if (self.box_height(&fit.rect) - self.box_height(&boxes[joins])).abs()
                        > REACHABLE * COUNTRY_GRADE * rect_gap(&fit.rect, &boxes[joins])
                    {
                        continue;
                    }
                }
                // (Drawn for every site that fits so far: one the next rule turns away leaves the draws after it as they were.)
                let jitter = draw() * 0.5;
                if !spec.classic {
                    let plane = fit.plane.unwrap_or_else(|| self.plane_of(&fit.rect));
                    if boxes
                        .iter()
                        .any(|o| self.planes_apart(&plane, &fit.rect, o))
                    {
                        continue;
                    }
                }
                let low = if self.reachable {
                    MOUNTAIN_LOW
                } else if self.valley {
                    0.08
                } else {
                    0.02
                };
                let mut score = (near - AREA_AIM).abs() / 40.0
                    + fit.steep * 40.0
                    + land.at(p[0], p[1]) * low
                    + if held.contains(&self.quarter(p)) {
                        0.0
                    } else {
                        -5.0
                    };
                if n == 0 && spec.water == WaterKind::Sea {
                    score += if land.wet(p[0], p[1], bw.max(bd) / 2.0 + 70.0) {
                        -6.0
                    } else {
                        6.0
                    };
                }
                if n == 0 && self.river.is_some() {
                    score += if self.bank(p) != self.bank(self.main_centre) {
                        -6.0
                    } else {
                        6.0
                    };
                }
                if n == 0 && spec.water == WaterKind::Lake {
                    let (lake, mc) = (self.lake, self.main_centre);
                    score += (if (p[0] - lake[0]) * (mc[0] - lake[0])
                        + (p[1] - lake[1]) * (mc[1] - lake[1])
                        < 0.0
                    {
                        -6.0
                    } else {
                        6.0
                    }) + if land.wet(p[0], p[1], bw.max(bd) / 2.0 + 60.0) {
                        -3.0
                    } else {
                        3.0
                    };
                }
                score += jitter;
                if best.is_none_or(|b| score < b.1) {
                    best = Some((p, score));
                }
            }
            let Some((p, _)) = best else {
                // (No room where it should be: a little further, on steeper land.)
                let was = relax;
                relax += 1.0;
                if was >= 1.0 {
                    n += 1;
                }
                continue;
            };
            let hamlet = hamlet_of(self.content, spec, draw, boxes.len() - 1, &names);
            let (x, z) = (js::round(p[0] - bw / 2.0), js::round(p[1] - bd / 2.0));
            let k = put_hamlet(&mut aside, &hamlet, x, z, swap);
            boxes.push(aside.plans[k].rect.clone());
            centres.push(aside.plans[k].centre);
            names.push(aside.plans[k].name.clone());
            out.push(Put { hamlet, x, z, swap });
            n += 1;
        }
        out
    }
}
