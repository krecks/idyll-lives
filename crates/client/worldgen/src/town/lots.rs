//! Where lots go along the roads: a lot's corner and facing, the lots a town wants, and `LotPlacer` laying them down.

use super::*;

/// Where a lot goes (`lot_at`): its corner, its facing, and the middle of its front along its road.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct At {
    pub x: f64,
    pub z: f64,
    pub facing: Facing,
    pub anchor: Option<f64>,
}

/// A `snug` lot's front corners are at most this much further from its road than its middle (m).
const SNUG: f64 = 3.0;
/// Every lot of a row stands with the middle of its front this near its road's edge at most (m).
const ROW_SET_BACK: f64 = 8.0;

/// Where a lot `w` wide along its street and `d` deep lies if its front is at the verge of road `road` at frontage
/// `f`: turned to face the road, set back a little more if it must (on a bend); None if it doesn't fit there.
pub fn lot_at(
    ground: &Ground,
    road: &RoadPlan,
    f: &Frontage,
    w: f64,
    d: f64,
    snug: bool,
) -> Option<At> {
    let facing = facing_from(f.n);
    let odd = (facing as u8) % 2 == 1;
    let (ww, dd) = if odd { (d, w) } else { (w, d) };
    let reach = road.width / 2.0 + VERGE;
    let (qx, qz) = (f.p[0] + f.n[0] * reach, f.p[1] + f.n[1] * reach);
    // (Quickly past frontage a lot already takes.)
    if ground.taken_at(qx + f.n[0] * 3.0, qz + f.n[1] * 3.0) {
        return None;
    }
    let (across, along) = if odd { (qx, qz) } else { (qz, qx) };
    let most = 10f64.min((w / 2.0).ceil());
    let mut back = 0.0;
    while back <= most {
        let front = if (facing as u8) < 2 {
            across.ceil() + back
        } else {
            across.floor() - back
        };
        let r = fronting(facing, front, along, ww, dd);
        if !ground.free(&r, MARGIN, false) {
            back += 1.0;
            continue;
        }
        if snug {
            let corners: [Pt; 2] = match facing {
                Facing::North => [[r.x, r.z], [r.x + r.w, r.z]],
                Facing::West => [[r.x, r.z], [r.x, r.z + r.d]],
                Facing::South => [[r.x, r.z + r.d], [r.x + r.w, r.z + r.d]],
                Facing::East => [[r.x + r.w, r.z], [r.x + r.w, r.z + r.d]],
            };
            if corners.iter().any(|&[x, z]| {
                nearest(&road.points, x, z, None).dist > reach + back + SNUG + w / 20.0
            }) {
                return None;
            }
        }
        return Some(At {
            x: r.x,
            z: r.z,
            facing,
            anchor: Some(along),
        });
    }
    None
}

/// A `ww` × `dd` rectangle facing `facing`'s way, its front edge on the tile line `front` and its middle at `along`.
pub fn fronting(facing: Facing, front: f64, along: f64, ww: f64, dd: f64) -> Rect {
    let a = js::round(along - (if (facing as u8) % 2 == 1 { dd } else { ww }) / 2.0);
    match facing {
        Facing::North => rect(a, front, ww, dd),
        Facing::West => rect(front, a, ww, dd),
        Facing::South => rect(a, front - dd, ww, dd),
        Facing::East => rect(front - ww, a, ww, dd),
    }
}

/// Template id of a lot with nothing on it yet (no house template has it): build from the ground up.
pub const EMPTY_LOT: &str = "empty";

/// The draft with the house on `slot` cleared away (an empty lot), or put back (`template`).
pub fn with_lot(town: &NeighbourhoodDraft, slot: usize, template: &str) -> NeighbourhoodDraft {
    let mut out = town.clone();
    if let Some(s) = out.slots.get_mut(slot) {
        s.template = template.to_string();
    }
    out
}

/// Courts (lanes left with a dead end) a town keeps at most; a big world's main town, `BIG_COURTS`.
pub const COURTS: usize = 2;
pub const BIG_COURTS: usize = 3;

/// What goes on a town's lots, as its world's lot mix has them (`mix`, the world's spec): the park (unless `park` is
/// false) and the other public places the world would rather have, farms, and houses to make up `spec.lots`.
pub fn wanted_lots(
    content: &Content,
    t: &Templates,
    mix: &WorldSpec,
    spec: &SizeSpec,
    rand: &mut Rand,
    park: bool,
    avoid: &[String],
) -> Vec<Unplaced> {
    let [fewest, most] = spec.places.unwrap_or(mix.places);
    let count = fewest + (rand() * (most - fewest + 1.0)).floor();
    let prefer = mix.prefer.clone().unwrap_or_default();
    let pool: Vec<&PublicTemplate> = t
        .parks
        .iter()
        .skip(1)
        .filter(|p| p.kind != Some(PublicKind::Outdoor) && p.kind != Some(PublicKind::Place))
        .collect();
    let mut others = shuffled(&pool, rand);
    others.sort_by(|a, b| {
        let p = |x: &PublicTemplate| u8::from(!prefer.contains(&x.id));
        let v = |x: &PublicTemplate| u8::from(avoid.contains(&x.id));
        p(a).cmp(&p(b)).then(v(a).cmp(&v(b)))
    });
    others.truncate(count.max(0.0) as usize);
    let [few_farms, most_farms] = spec.farms.or(mix.farms).unwrap_or([0.0, 0.0]);
    let has_farm = t
        .lot_sizes
        .as_ref()
        .is_some_and(|l| l.get("farm").is_some());
    let farm_count = if has_farm {
        few_farms + (rand() * (most_farms - few_farms + 1.0)).floor()
    } else {
        0.0
    };
    let words: Vec<String> = content
        .names
        .worlds
        .as_ref()
        .and_then(|w| w.get("farm"))
        .map(|f| f.start.clone())
        .unwrap_or_else(|| vec!["Meadow".into(), "Barley".into(), "Clover".into()]);
    let farm_words = shuffled(&words, rand);
    let lot_size = |rand: &mut Rand| {
        if t.lot_sizes.is_none() {
            return LotSize::Medium;
        }
        let r = rand();
        if r < mix.small {
            LotSize::Small
        } else if r < 1.0 - mix.large {
            LotSize::Medium
        } else {
            LotSize::Large
        }
    };
    let garden_of = |rand: &mut Rand| {
        let g = weighted(&mut || rand(), &mix.gardens);
        g.as_deref()
            .and_then(garden_size)
            .expect("a world's gardens are garden sizes")
    };
    let mut wanted: Vec<Unplaced> = Vec::new();
    // On a lot of the frame they are drawn for.
    for p in park.then(|| &t.parks[0]).into_iter().chain(others) {
        wanted.push(Unplaced {
            kind: if p.kind == Some(PublicKind::Shop) {
                SlotKind::Shop
            } else {
                SlotKind::Park
            },
            area: None,
            template: p.id.clone(),
            name: p.name.clone(),
            lot: Some(LotSize::Medium),
            w: Some(t.plot.width),
            d: Some(t.plot.depth),
            garden: None,
            anchor: None,
            farm: None,
            dress: None,
            upper: None,
        });
    }
    for i in 0..farm_count.max(0.0) as usize {
        let g = garden_of(rand);
        let h = house_for(t, LotSize::Farm, g, rand);
        wanted.push(house_unit(
            &format!("{} Farm", farm_words[i % farm_words.len()]),
            LotSize::Farm,
            h,
        ));
    }
    while (wanted.len() as f64) < spec.lots {
        let lot = lot_size(rand);
        let g = garden_of(rand);
        let h = house_for(t, lot, g, rand);
        wanted.push(house_unit("", lot, h));
    }
    wanted
}

/// A house's unplaced lot.
pub fn house_unit(name: &str, lot: LotSize, h: HouseFor) -> Unplaced {
    Unplaced {
        kind: SlotKind::House,
        area: None,
        template: h.template,
        name: name.to_string(),
        lot: Some(lot),
        w: h.w,
        d: h.d,
        garden: h.garden,
        anchor: None,
        farm: None,
        dress: None,
        upper: None,
    }
}

/// Every place along the roads (`which`: these only; None: all) a lot could front onto, nearest `centre` first (with
/// a little noise: the town's edge is ragged).
pub fn frontage_of(
    roads: &[RoadPlan],
    which: Option<&[usize]>,
    centre: Pt,
    rand: &mut Rand,
) -> Vec<Frontage> {
    let all: Vec<usize> = (0..roads.len()).collect();
    let mut out: Vec<Frontage> = Vec::new();
    for &r in which.unwrap_or(&all) {
        let road = &roads[r];
        let ls = lengths(&road.points);
        let sides: Vec<i8> = road.lots.map_or(vec![1, -1], |s| vec![s]);
        for side in sides {
            let mut list: Vec<Frontage> = Vec::new();
            for (i, &p) in road.points.iter().enumerate() {
                let n = left_of(tangent(&road.points, i, 1)).map(|v| v * f64::from(side));
                list.push(Frontage {
                    road: r as f64,
                    s: ls[i],
                    side,
                    p,
                    n,
                    far: pmath::hypot(p[0] - centre[0], p[1] - centre[1]) + rand() * 10.0,
                });
            }
            // Not where it joins another road, nor right at its ends.
            out.extend(
                list.into_iter()
                    .filter(|f| f.s > 4.0 && f.s < ls[ls.len() - 1] - 4.0),
            );
        }
    }
    out.sort_by(|a, b| {
        a.far
            .partial_cmp(&b.far)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    out
}

/// A plot made of an unplaced lot and where it goes.
fn slot_of(u: &Unplaced, index: usize, x: f64, z: f64, facing: Facing) -> PlotSlot {
    PlotSlot {
        index: index as f64,
        kind: u.kind,
        area: u.area,
        template: u.template.clone(),
        name: u.name.clone(),
        x,
        z,
        facing,
        lot: u.lot,
        w: u.w,
        d: u.d,
        garden: u.garden,
        anchor: u.anchor,
        farm: u.farm.clone(),
        dress: u.dress.clone(),
        upper: u.upper.clone(),
    }
}

struct Sized(Option<LotSize>, Option<f64>, Option<f64>);
impl SlotSize for Sized {
    fn lot(&self) -> Option<LotSize> {
        self.0
    }
    fn w(&self) -> Option<f64> {
        self.1
    }
    fn d(&self) -> Option<f64> {
        self.2
    }
}

/// A lot's rectangle on the town (`plotRect`) from its own sizes and where it goes.
fn rect_at(
    t: &Templates,
    lot: Option<LotSize>,
    w: Option<f64>,
    d: Option<f64>,
    x: f64,
    z: f64,
    facing: Facing,
) -> Rect {
    let Dims { width, depth } = slot_dims(t, &Sized(lot, w, d));
    if (facing as u8) % 2 == 1 {
        rect(x, z, depth, width)
    } else {
        rect(x, z, width, depth)
    }
}

/// Puts lots down along roads on a town's `Ground`: the park on the green if there is one, the public places round
/// the middle, farms out on the edge, the houses from the middle out, each turned to face its road, with a gap or a
/// stretch of meadow after some (`gaps`). Lots with no room anywhere are listed in `dropped`. The caller's `rand`
/// is handed to each call that draws (`put`, `place`), so a stream shared with the caller stays one stream.
pub struct LotPlacer<'a> {
    pub slots: Vec<PlotSlot>,
    /// Each placed lot's frontage, by its index in `slots`, in the order placed.
    pub placed: Vec<(usize, Frontage)>,
    pub dropped: Vec<Dropped>,
    pub ground: Ground,
    content: &'a Content,
    t: &'a Templates,
    roads: &'a [RoadPlan],
    index: RoadIndex<'a>,
    gaps: [f64; 2],
    /// Only where the road runs along all of a lot's front (`lot_at`; a big world's).
    snug: bool,
}

impl<'a> LotPlacer<'a> {
    pub fn new(
        content: &'a Content,
        t: &'a Templates,
        ground: Ground,
        roads: &'a [RoadPlan],
        gaps: [f64; 2],
        snug: bool,
    ) -> Self {
        LotPlacer {
            slots: Vec::new(),
            placed: Vec::new(),
            dropped: Vec::new(),
            ground,
            content,
            t,
            roads,
            index: RoadIndex::new(roads),
            gaps,
            snug,
        }
    }

    /// A lot on the town at `at` (and the land it takes, a gap or a meadow after it; `grow` m round it instead).
    pub fn put(
        &mut self,
        u: &Unplaced,
        at: At,
        f: Option<&Frontage>,
        grow: Option<f64>,
        rand: &mut Rand,
    ) -> usize {
        let index = self.slots.len();
        let mut slot = slot_of(u, index, at.x, at.z, at.facing);
        if at.anchor.is_some() {
            slot.anchor = at.anchor;
        }
        if u.lot == Some(LotSize::Farm) {
            slot.farm = Some(farmstead(self.content, self.t, &slot, rand));
        }
        let r = plot_rect(self.t, &slot);
        self.slots.push(slot);
        if let Some(f) = f {
            self.placed.push((index, f.clone()));
        }
        if let Some(grow) = grow {
            self.ground.take(&r, grow);
            return index;
        }
        // Mostly next door to each other; now and then a gap, or a stretch of meadow.
        let [gap, meadow] = self.gaps;
        let roll = rand();
        let grow = if roll < meadow {
            5.0 + (rand() * 6.0).floor()
        } else if roll < meadow + gap {
            1.0 + (rand() * 2.0).floor()
        } else {
            0.0
        };
        self.ground.take(&r, grow);
        index
    }

    /// Places `wanted` along `frontage` (nearest the middle first), the first on a green round `centre` if it fits
    /// there; those that don't fit are listed in `dropped` (or, `spill`, given back).
    #[allow(clippy::too_many_arguments)]
    pub fn place(
        &mut self,
        wanted: &[Unplaced],
        frontage: &[Frontage],
        greens: &[Vec<Pt>],
        centre: Pt,
        area: Option<f64>,
        spill: bool,
        rand: &mut Rand,
    ) -> Vec<Unplaced> {
        let mut left = Vec::new();
        let (t, roads) = (self.t, self.roads);
        for (k, u0) in wanted.iter().enumerate() {
            let mut u = u0.clone();
            if area.is_some() {
                u.area = area;
            }
            let Dims { width, depth } = slot_dims(t, &u);
            // The park on the green, facing the road nearest it, if it fits there.
            if k == 0 && !greens.is_empty() {
                let [gx, gz] = centre;
                let mut near: Option<(usize, f64, f64)> = None;
                for (r, road) in roads.iter().enumerate() {
                    let n = nearest(&road.points, gx, gz, None);
                    if near.is_none_or(|b| n.dist < b.1) {
                        near = Some((r, n.dist, n.s));
                    }
                }
                let (nr, _, ns) = near.expect("a town has roads");
                let q = point_at(&roads[nr].points, ns, &lengths(&roads[nr].points)).p;
                let facing = facing_from([gx - q[0], gz - q[1]]);
                let (ww, dd) = if (facing as u8) % 2 == 1 {
                    (depth, width)
                } else {
                    (width, depth)
                };
                let r = rect(js::round(gx - ww / 2.0), js::round(gz - dd / 2.0), ww, dd);
                let corners = [
                    [r.x, r.z],
                    [r.x + r.w, r.z],
                    [r.x, r.z + r.d],
                    [r.x + r.w, r.z + r.d],
                ];
                if greens
                    .iter()
                    .any(|g| corners.iter().all(|&[x, z]| inside(g, x, z)))
                    && self.ground.free(&r, MARGIN, true)
                {
                    self.put(
                        &u,
                        At {
                            x: r.x,
                            z: r.z,
                            facing,
                            anchor: None,
                        },
                        None,
                        None,
                        rand,
                    );
                    continue;
                }
            }
            let farm = u.lot == Some(LotSize::Farm);
            let order: Box<dyn Iterator<Item = &Frontage>> = if farm {
                Box::new(frontage.iter().rev())
            } else {
                Box::new(frontage.iter())
            };
            let mut found = false;
            for f in order {
                let Some(at) = lot_at(
                    &self.ground,
                    &roads[f.road as usize],
                    f,
                    width,
                    depth,
                    self.snug,
                ) else {
                    continue;
                };
                if !self.drives_out(&u, at) {
                    continue;
                }
                self.put(&u, at, Some(f), None, rand);
                found = true;
                break;
            }
            if found {
                continue;
            }
            if spill {
                left.push(u0.clone());
            } else {
                self.dropped.push(Dropped {
                    name: u.name.clone(),
                    kind: u.kind,
                    lot: u.lot,
                    place: None,
                });
            }
        }
        left
    }

    /// A row of houses side by side (a terrace, or a semi-detached pair: `units`), along the first of `frontage` where
    /// the whole row fits as one lot: each lot as deep as the deepest, their fronts in line. The land round the row is
    /// taken a metre more. The lots placed, by index (none if it fits nowhere).
    pub fn place_row(
        &mut self,
        units: &[Unplaced],
        frontage: &[Frontage],
        area: Option<f64>,
    ) -> Vec<usize> {
        let (t, roads) = (self.t, self.roads);
        let widths: Vec<f64> = units.iter().map(|u| slot_dims(t, u).width).collect();
        let depth = units
            .iter()
            .map(|u| slot_dims(t, u).depth)
            .fold(f64::NEG_INFINITY, f64::max);
        let total = widths.iter().fold(0.0, |a, b| a + b);
        for f in frontage {
            let road = &roads[f.road as usize];
            let Some(at) = lot_at(&self.ground, road, f, total, depth, self.snug) else {
                continue;
            };
            let row = rect_at(
                t,
                Some(LotSize::Terrace),
                Some(total),
                Some(depth),
                at.x,
                at.z,
                at.facing,
            );
            let fc = at.facing as u8;
            let mut lots: Vec<(f64, f64, Rect, Pt, f64)> = Vec::new();
            let mut along = 0.0;
            for (k, u) in units.iter().enumerate() {
                let w = widths[k];
                let from = if fc == 0 || fc == 3 {
                    along
                } else {
                    total - along - w
                };
                let x = if fc % 2 == 1 { row.x } else { row.x + from };
                let z = if fc % 2 == 1 { row.z + from } else { row.z };
                let r = rect_at(t, u.lot, u.w, Some(depth), x, z, at.facing);
                let mid: Pt = if fc % 2 == 1 {
                    [if fc == 1 { r.x } else { r.x + r.w }, r.z + r.d / 2.0]
                } else {
                    [r.x + r.w / 2.0, if fc == 0 { r.z } else { r.z + r.d }]
                };
                let on = nearest(&road.points, mid[0], mid[1], None);
                // (Every one by the road: on a bend the row's ends stand back from it.)
                if on.dist - road.width / 2.0 > ROW_SET_BACK {
                    break;
                }
                lots.push((x, z, r, mid, on.s));
                along += w;
            }
            if lots.len() < units.len() {
                continue;
            }
            let mut out = Vec::new();
            for (k, u) in units.iter().enumerate() {
                let (x, z, ref r, mid, s) = lots[k];
                let index = self.slots.len();
                let mut slot = slot_of(u, index, x, z, at.facing);
                if area.is_some() {
                    slot.area = area;
                }
                slot.d = Some(depth);
                slot.anchor = Some(if fc % 2 == 1 {
                    r.z + r.d / 2.0
                } else {
                    r.x + r.w / 2.0
                });
                self.slots.push(slot);
                self.placed.push((
                    index,
                    Frontage {
                        s,
                        p: mid,
                        ..f.clone()
                    },
                ));
                self.ground.take(r, 0.0);
                out.push(index);
            }
            self.ground.take(&row, 1.0);
            return out;
        }
        Vec::new()
    }

    /// Whether a car can turn out of a house on lot `u` at `at` onto the road (`drives_out`).
    pub fn drives_out(&self, u: &Unplaced, at: At) -> bool {
        drives_out(
            self.roads,
            &self.index,
            self.t,
            u,
            at,
            &footprint_in(self.content),
        )
    }

    /// House numbers along each road (odd on its left, even on its right), by `names` (by road; those without one are
    /// left as they are). The caller names the roads, its roads lent here.
    pub fn number(&mut self, names: &[Option<String>]) {
        for (r, name) in names.iter().enumerate() {
            let Some(name) = name else { continue };
            let mut along: Vec<(usize, Frontage)> = self
                .placed
                .iter()
                .filter(|(i, f)| {
                    let s = &self.slots[*i];
                    f.road as usize == r
                        && s.kind == SlotKind::House
                        && s.lot != Some(LotSize::Farm)
                })
                .cloned()
                .collect();
            along.sort_by(|a, b| {
                a.1.s
                    .partial_cmp(&b.1.s)
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            for side in [1i8, -1] {
                for (i, (slot, _)) in along.iter().filter(|(_, f)| f.side == side).enumerate() {
                    self.slots[*slot].name =
                        format!("{} {name}", i * 2 + if side > 0 { 1 } else { 2 });
                }
            }
        }
    }
}
