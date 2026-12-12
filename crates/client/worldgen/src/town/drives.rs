//! Driveways: where a lot's runs out to its road, where it meets the road, and the paving of a lot.

use super::*;

/// Driveways are paths wider than this (garden paths are 1 m); see `driveway`.
pub const DRIVEWAY_MIN_WIDTH: f64 = 1.8;
/// How far a driveway goes on across the verge to its road at most (m; a garden path's goes 12).
pub const DRIVE_REACH: f64 = 30.0;
/// How far a garden path goes on across the verge to its road at most (m).
pub(super) const PATH_REACH: f64 = 24.0;
/// Driveway length past the front wall of the house: room to park a car beside it.
const DRIVEWAY_PAST_FRONT: f64 = 5.4;

/// Driveway of a house layout in plot coordinates (front edge at z = 0): from the street to beside the house, on the
/// side with more room, clear of garden objects. None when neither side has room.
pub fn driveway(
    h: &HouseTemplate,
    pw: f64,
    pd: f64,
    footprint: &dyn Fn(&str) -> [f64; 2],
) -> Option<Rect> {
    driveways(h, pw, pd, footprint, &[]).into_iter().next()
}

/// The driveways a house layout has room for (`driveway`), the one it takes first: one on each side with room, clear
/// of garden objects and of `keep` (a farm's fields and farmyard).
pub fn driveways(
    h: &HouseTemplate,
    pw: f64,
    pd: f64,
    footprint: &dyn Fn(&str) -> [f64; 2],
    keep: &[Rect],
) -> Vec<Rect> {
    let (hx0, hx1) = wall_xs(&h.walls);
    let (hz0, _) = wall_zs(&h.walls);
    let door = h.doors.first().map_or((hx0 + hx1) / 2.0, |d| d.x);
    let d = (hz0 + DRIVEWAY_PAST_FRONT).min(pd - 1.0);
    // (gap, far, right side), sorted by `b.gap - a.gap || b.far - a.far` (stable).
    let mut sides = [
        (pw - hx1, door < (hx0 + hx1) / 2.0, true),
        (hx0, door >= (hx0 + hx1) / 2.0, false),
    ];
    let key = |s: &(f64, bool, bool)| (s.0, s.1);
    let (a, b) = (key(&sides[0]), key(&sides[1]));
    if b.0 - a.0 > 0.0 || (b.0 - a.0 == 0.0 && b.1 && !a.1) {
        sides.swap(0, 1);
    }
    let over = |r: &Rect, o: &Rect| {
        o.x < r.x + r.w && o.x + o.w > r.x && o.z < r.z + r.d && o.z + o.d > r.z
    };
    let blocked = |r: &Rect| {
        keep.iter().any(|o| over(r, o))
            || h.objects.iter().any(|o| {
                let [fw, fd] = footprint(&o.def);
                let (w, d) = if o.rot % 2.0 == 0.0 {
                    (fw, fd)
                } else {
                    (fd, fw)
                };
                over(r, &rect(o.x, o.z, w, d))
            })
    };
    sides
        .iter()
        .filter_map(|&(gap, _, right)| {
            let w = 3f64.min(gap - 0.6);
            if w < 2.3 {
                return None;
            }
            let r = if right {
                rect(hx1 + 0.6f64.min(gap - w - 0.3), 0.0, w, d)
            } else {
                rect(hx0 - 0.6f64.min(gap - w - 0.3) - w, 0.0, w, d)
            };
            (!blocked(&r)).then_some(r)
        })
        .collect()
}

/// The house lots nobody lives on.
pub fn vacant_slots(town: &NeighbourhoodDraft) -> Vec<&PlotSlot> {
    let occupied: HashSet<i64> = town.households.iter().map(|h| h.slot as i64).collect();
    town.slots
        .iter()
        .filter(|s| s.kind == SlotKind::House && !occupied.contains(&(s.index as i64)))
        .collect()
}

/// A driveway beside a house (`house_drive`) and where its line meets its road.
#[derive(Clone, Debug, PartialEq)]
pub struct HouseDrive {
    pub r: Rect,
    pub meets: Option<DriveMeet>,
}

/// The driveway `layout_town` lays beside house `h` (laid on lot `s`): of the sides it has room for, clear of a farm's
/// fields and farmyard, the one whose line meets its road squarely away from a junction, else squarely, else the
/// first. None: no room for one.
pub fn house_drive(
    t: &Templates,
    s: &PlotSlot,
    h: &HouseTemplate,
    roads: &[RoadPlan],
    index: &RoadIndex,
    footprint: &dyn Fn(&str) -> [f64; 2],
) -> Option<HouseDrive> {
    let Dims { width, depth } = slot_dims(t, s);
    let turn = turn_onto(t, s);
    let farmland: Vec<Rect> = s
        .farm
        .iter()
        .flat_map(|f| {
            f.fields.iter().cloned().chain(f.objects.iter().map(|o| {
                let [fw, fd] = footprint(&o.def);
                if o.rot % 2.0 == 0.0 {
                    rect(o.x, o.z, fw, fd)
                } else {
                    rect(o.x, o.z, fd, fw)
                }
            }))
        })
        .collect();
    let sides: Vec<HouseDrive> = driveways(h, width, depth, footprint, &farmland)
        .into_iter()
        .map(|r| {
            let meets = line_meets(roads, index, &turn, &r);
            HouseDrive { r, meets }
        })
        .collect();
    // (Clear of a junction where a side is: a car turning in or out there stood in the junction's
    // way, and those coming round the corner met it.)
    sides
        .iter()
        .find(|o| o.meets.is_some_and(|m| m.square && !m.by_junction))
        .or_else(|| sides.iter().find(|o| o.meets.is_some_and(|m| m.square)))
        .or(sides.first())
        .cloned()
}

/// Whether lot `s` (`rects`: every lot's `plot_rect`; `index`: the town's roads') gets a garden path from its front
/// door to a road, as `layout_town` lays it. A lot with no front door needs none.
pub fn reaches_road(
    content: &Content,
    t: &Templates,
    index: &RoadIndex,
    rects: &[Rect],
    s: &PlotSlot,
) -> bool {
    let footprint = footprint_in(content);
    let door: Option<Door> = match s.kind {
        SlotKind::House => house_template(t, &s.template, None)
            .and_then(|h| on_lot(t, &h, s, &footprint).doors.first().cloned()),
        SlotKind::Flats => flats_template(t, &s.template, &[]).map(|f| f.front),
        SlotKind::Shop => t
            .parks
            .iter()
            .find(|q| q.id == s.template)
            .and_then(|p| place_on_lot(t, p, s).doors.and_then(|d| d.first().cloned())),
        _ => None,
    };
    let Some(door) = door else { return true };
    let on_road = |x: f64, z: f64| index.on_road(x, z, 0.0, None);
    verge_reach(
        &turn_onto(t, s),
        door.x + 0.5,
        PATH_REACH,
        rects,
        s.index as usize,
        &on_road,
    )
    .is_some()
}

/// A driveway's line meets its road no further from square than this: the cosine of the angle between it and the
/// road's side (sim-core `cars::OBLIQUE` is 0.5, and a little to spare).
pub const DRIVE_SQUARE: f64 = 0.55;

/// Whether a house on lot `u` at `at` (on `roads`, `index` their index) has a driveway whose line meets a road
/// squarely (`drive_meets`), or no room for one.
pub fn drives_out(
    roads: &[RoadPlan],
    index: &RoadIndex,
    t: &Templates,
    u: &Unplaced,
    at: At,
    footprint: &dyn Fn(&str) -> [f64; 2],
) -> bool {
    let house = if u.kind == SlotKind::House {
        house_template(t, &u.template, None)
    } else {
        None
    };
    let Some(house) = house else { return true };
    let Dims { width, depth } = slot_dims(t, u);
    let sides = driveways(
        &on_lot(t, &house, u, footprint),
        width,
        depth,
        footprint,
        &[],
    );
    let turn = turner(at.x, at.z, width, depth, at.facing as u8);
    sides.is_empty()
        || sides.iter().any(|r| {
            let (a, b) = (
                turn.point([r.x + r.w / 2.0, 0.0]),
                turn.point([r.x + r.w / 2.0, -1.0]),
            );
            drive_meets(roads, index, a, [b[0] - a[0], b[1] - a[1]], DRIVE_REACH)
                .is_some_and(|m| m.square)
        })
}

/// Where a driveway meets its road (`drive_meets`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DriveMeet {
    pub road: usize,
    /// How far along the road (m), where the driveway's line gets nearest its middle.
    pub s: f64,
    /// Whether it meets the road squarely enough for a car to turn onto it (`DRIVE_SQUARE`).
    pub square: bool,
    /// Whether it meets it by a junction, within `MOUTH_CLEAR` of another road (`house_drive`
    /// takes the other side if that's clear).
    pub by_junction: bool,
}

/// How far a driveway's mouth keeps from another road's edge, where it can (m): past the
/// junction's crosswalk (some 6 m on from its corner) and a car's length to turn in by.
const MOUTH_CLEAR: f64 = 12.0;

/// Where a driveway's line, on from its end at the plot's edge (`street`, running `way`), first comes onto a road a
/// car can drive (not a trail), within `reach` m: that road, how far along it the line gets nearest its middle, and
/// whether it meets it squarely there (sim-core `Bay::new`). None: none.
pub fn drive_meets(
    list: &[RoadPlan],
    roads: &RoadIndex,
    street: Pt,
    way: Pt,
    reach: f64,
) -> Option<DriveMeet> {
    let at = |k: f64| [street[0] + way[0] * k, street[1] + way[1] * k];
    let widest = list.iter().fold(0f64, |m, r| m.max(r.width));
    let mut k = 0.5;
    while k <= reach {
        let [x, z] = at(k);
        let mut on: Option<(usize, f64)> = None;
        for (road, hit) in roads.around(x, z, widest / 2.0) {
            if list[road].kind == Some(RoadKind::Trail)
                || hit.dist > list[road].width / 2.0
                || on.is_some_and(|o| o.1 <= hit.dist)
            {
                continue;
            }
            on = Some((road, hit.dist));
        }
        let Some((road, dist)) = on else {
            k += 0.5;
            continue;
        };
        // On it: on along the line while that takes it nearer the road's middle.
        let width = list[road].width;
        let (mut best, mut kb) = (dist, k);
        let mut j = k + 0.25;
        while j <= k + width {
            let [x, z] = at(j);
            let d = roads.distance(road, x, z, Some(width));
            if d >= best {
                break;
            }
            (best, kb) = (d, j);
            j += 0.25;
        }
        let [x, z] = at(kb);
        let s = roads.along(road, x, z);
        let [tx, tz] = segment_way(&list[road].points, s);
        return Some(DriveMeet {
            road,
            s,
            square: (tx * way[1] - tz * way[0]).abs() >= DRIVE_SQUARE,
            by_junction: roads.on_road(x, z, MOUTH_CLEAR, Some(road)),
        });
    }
    None
}

/// The way a polyline's segment at arc length `s` runs (a unit direction; as sim-core `Road::tangent`).
pub fn segment_way(pts: &[Pt], s: f64) -> Pt {
    let ls = lengths(pts);
    let mut i = 1;
    while i < pts.len() - 1 && ls[i] <= s {
        i += 1;
    }
    let (a, b) = (pts[i - 1], pts[i]);
    let h = pmath::hypot(b[0] - a[0], b[1] - a[1]);
    let l = if h == 0.0 { 1.0 } else { h };
    [(b[0] - a[0]) / l, (b[1] - a[1]) / l]
}

/// The road a driveway with no way onto one leads to and how far along it (m): the road nearest the end of it at the
/// plot's edge (`street`), passing over a trail nearer it. None: none within 24 m.
pub(super) fn nearest_road(
    list: &[RoadPlan],
    roads: &RoadIndex,
    street: Pt,
) -> Option<(usize, f64)> {
    let mut near: Vec<(usize, crate::roads::Around)> = roads
        .around(street[0], street[1], 24.0)
        .into_iter()
        .filter(|(r, _)| list[*r].kind != Some(RoadKind::Trail))
        .collect();
    near.sort_by(|x, y| {
        x.1.dist
            .partial_cmp(&y.1.dist)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    near.first().map(|(r, a)| (*r, a.s))
}

/// The paved ground of the lots (`WorldMeta.paving`): the open ground of a named place's or a flats building's lot
/// whose middle is in a town's centre (`court`), a flats building's front strip elsewhere (`court`), and a workshop's
/// open ground anywhere (`yard`). `built`: each lot's walls' box on the ground.
pub fn lot_paving(
    t: &Templates,
    town: &NeighbourhoodDraft,
    built: &[Option<Rect>],
) -> Vec<PavedPiece> {
    let centres: Vec<&Vec<Pt>> = town
        .open
        .iter()
        .flat_map(|o| o.centre.iter().flatten())
        .map(|c| &c.poly)
        .collect();
    let mut out = Vec::new();
    for s in &town.slots {
        let flats = s.kind == SlotKind::Flats;
        let workshop = s
            .dress
            .as_ref()
            .is_some_and(|d| d.use_ == client_base::protocol_town::BuildingUse::Workshop);
        if !flats && !(s.kind == SlotKind::Shop && s.dress.is_some()) {
            continue;
        }
        let ll = plot_rect(t, s);
        let in_centre = centres
            .iter()
            .any(|poly| inside(poly, ll.x + ll.w / 2.0, ll.z + ll.d / 2.0));
        if !in_centre && !flats && !workshop {
            continue;
        }
        let b = built.get(s.index as usize).cloned().flatten();
        // (Round the building: before it, behind it, and either side of it.)
        let parts: Vec<Rect> = match &b {
            None => vec![ll.clone()],
            Some(b) => vec![
                rect(ll.x, ll.z, ll.w, b.z - ll.z),
                rect(ll.x, b.z + b.d, ll.w, ll.z + ll.d - b.z - b.d),
                rect(ll.x, b.z, b.x - ll.x, b.d),
                rect(b.x + b.w, b.z, ll.x + ll.w - b.x - b.w, b.d),
            ],
        };
        // (Out of the centre, a flats building's front strip only: the part on its road's side.)
        let front = [0, 3, 1, 2][s.facing as usize];
        let kept: Vec<Rect> = if in_centre || workshop {
            parts
        } else if b.is_some() {
            vec![parts[front].clone()]
        } else {
            vec![]
        };
        for r in kept {
            if r.w > 0.0 && r.d > 0.0 {
                out.push(PavedPiece {
                    kind: if workshop {
                        PavedKind::Yard
                    } else {
                        PavedKind::Court
                    },
                    poly: rect_poly(&r),
                    plot: Some(s.index),
                });
            }
        }
    }
    out
}
