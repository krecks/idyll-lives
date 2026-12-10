//! Villages round the pieces of dry land: where boxes face, the crossings between them, the course a retry takes and the names they get.

use super::*;

/// The nearest points of two boxes to each other (the middle of where they overlap, along an axis they overlap on).
pub(super) fn facing_pts(a: &Rect, b: &Rect) -> (Pt, Pt) {
    let axis = |a0: f64, a1: f64, b0: f64, b1: f64| -> (f64, f64) {
        if a1 < b0 {
            (a1, b0)
        } else if b1 < a0 {
            (a0, b1)
        } else {
            let m = (a0.max(b0) + a1.min(b1)) / 2.0;
            (m, m)
        }
    };
    let (ax, bx) = axis(a.x, a.x + a.w, b.x, b.x + b.w);
    let (az, bz) = axis(a.z, a.z + a.d, b.z, b.z + b.d);
    ([ax, az], [bx, bz])
}

pub(super) fn rect_gap(a: &Rect, b: &Rect) -> f64 {
    pmath::hypot(
        (a.x - (b.x + b.w)).max(b.x - (a.x + a.w)).max(0.0),
        (a.z - (b.z + b.d)).max(b.z - (a.z + a.d)).max(0.0),
    )
}

/// A straight road from `a` to `b` over the water (`bridge`: its deck, set once the roads are cut to the world).
pub(super) fn crossing(a: Pt, b: Pt, ends: [RoadEnd; 2], name: String) -> RoadPlan {
    RoadPlan {
        points: evenly(&[a, b], 1.0)
            .iter()
            .map(|&[x, z]| [round2(x), round2(z)])
            .collect(),
        width: crate::country_router::ROAD_WIDTH,
        ends,
        name: Some(name),
        lots: None,
        island: None,
        kind: Some(RoadKind::Country),
        area: None,
        bridge: Some([0.0, 0.0]),
        bridges: None,
        oneway: None,
        raised: None,
        crosses: None,
    }
}

/// The land on the pieces of `linked` (`holds`), on a land cut into pieces.
type RegionBox<'a> = Box<dyn Fn(&Rect, f64) -> bool + 'a>;

pub(super) fn linked_region<'a>(
    dry: Option<&'a DryPieces>,
    linked: &[i32],
) -> Option<RegionBox<'a>> {
    let ids = linked.to_vec();
    dry.map(|dp| {
        Box::new(move |r: &Rect, by: f64| ids.iter().any(|&id| dp.holds(id, r, by)))
            as RegionBox<'a>
    })
}

/// A village on every piece of dry land big enough for one that a crossing reaches from a piece with an area on it.
/// How many it put down.
#[allow(clippy::too_many_arguments)]
pub(super) fn village_per_piece(
    g: &Gen,
    laying: &mut Laying,
    rand: &mut Rand,
    wet1m: &[u8],
    links: &mut Vec<Link>,
    linked: &mut Vec<i32>,
    unreached: &mut Vec<String>,
    off_route: Option<&dyn Fn(&Rect) -> bool>,
) -> usize {
    let pieces = g.dry.expect("a land cut into pieces");
    let (w, d) = (g.w, g.d);
    let spec = g.spec;
    for s in bridge_sites(wet1m, w as usize, d as usize, PIECE_SPAN, 24.0) {
        let a: Pt = [
            round2(s.a[0] - s.u[0] * BRIDGE_IN),
            round2(s.a[1] - s.u[1] * BRIDGE_IN),
        ];
        let b: Pt = [
            round2(s.b[0] + s.u[0] * BRIDGE_IN),
            round2(s.b[1] + s.u[1] * BRIDGE_IN),
        ];
        let (pa, pb) = (pieces.of(a), pieces.of(b));
        if pa >= 0 && pb >= 0 && pa != pb {
            links.push(Link {
                a,
                b,
                pieces: [pa, pb],
            });
        }
    }
    let hb = spec.hamlet.box_;
    let least = (((hb.w + 48.0) / CELL).ceil() * ((hb.d + 48.0) / CELL).ceil()) as usize;
    let reaches = |links: &[Link], linked: &[i32], id: i32| -> Vec<Link> {
        links
            .iter()
            .filter(|l| {
                (l.pieces[0] == id && linked.contains(&l.pieces[1]))
                    || (l.pieces[1] == id && linked.contains(&l.pieces[0]))
            })
            .cloned()
            .collect()
    };
    let mut tried: Vec<i32> = Vec::new();
    let mut n = 0;
    while let Some(id) = pieces.by_size.iter().copied().find(|&k| {
        !tried.contains(&k)
            && !linked.contains(&k)
            && pieces.sizes[k as usize] >= least
            && !reaches(links, linked, k).is_empty()
    }) {
        tried.push(id);
        let ends: Vec<(Pt, Vec<Pt>)> = reaches(links, linked, id)
            .iter()
            .map(|l| {
                (
                    if l.pieces[0] == id { l.a } else { l.b },
                    evenly(&[l.a, l.b], 4.0),
                )
            })
            .collect();
        let boxes: Vec<Rect> = laying.plans.iter().map(|a| a.rect.clone()).collect();
        let holds = |r: &Rect, by: f64| pieces.holds(id, r, by);
        let site = HamletSite {
            water: spec.water,
            boxes: &boxes,
            region: Some(&holds),
            crossings: &g.crossings,
            relax: 0.0,
            clear: off_route,
        };
        let first = rand() < 0.35;
        let mut best: Option<(Pt, bool, f64)> = None;
        for swap in [first, !first] {
            let (bw, bd) = if swap { (hb.d, hb.w) } else { (hb.w, hb.d) };
            let mut z = EDGE + bd / 2.0;
            while z <= d - EDGE - bd / 2.0 {
                let mut x = EDGE + bw / 2.0;
                while x <= w - EDGE - bw / 2.0 {
                    let p: Pt = [x, z];
                    x += 16.0;
                    if pieces.of(p) != id
                        || !pieces.holds(
                            id,
                            &rect(
                                js::round(p[0] - bw / 2.0),
                                js::round(p[1] - bd / 2.0),
                                bw,
                                bd,
                            ),
                            24.0,
                        )
                    {
                        continue;
                    }
                    if laying
                        .plans
                        .iter()
                        .fold(f64::INFINITY, |m, a| m.min(dist(a.centre, p)))
                        < AREA_APART
                    {
                        continue;
                    }
                    let Some((r, steep)) = hamlet_fits(g.land, p, [bw, bd], &site) else {
                        continue;
                    };
                    let clear: Vec<&(Pt, Vec<Pt>)> = ends
                        .iter()
                        .filter(|e| e.1.iter().all(|&q| off_rect(&r, q) >= BRIDGE_CLEAR))
                        .collect();
                    if clear.is_empty() {
                        continue;
                    }
                    if g.reachable {
                        let joins = laying.plans.iter().fold(&laying.plans[0], |a, b| {
                            if dist(b.centre, p) < dist(a.centre, p) {
                                b
                            } else {
                                a
                            }
                        });
                        if (g.box_height(&r) - g.box_height(&joins.rect)).abs()
                            > REACHABLE * COUNTRY_GRADE * rect_gap(&r, &joins.rect)
                        {
                            continue;
                        }
                    }
                    let own = g.plane_of(&r);
                    if laying
                        .plans
                        .iter()
                        .any(|o| g.planes_apart(&own, &r, &o.rect))
                    {
                        continue;
                    }
                    let score = steep * 40.0
                        + g.land.at(p[0], p[1]) * if g.reachable { MOUNTAIN_LOW } else { 0.02 }
                        + clear
                            .iter()
                            .fold(f64::INFINITY, |m, e| m.min(off_rect(&r, e.0)))
                            / 40.0;
                    if best.is_none_or(|b| score < b.2) {
                        best = Some((p, swap, score));
                    }
                }
                z += 16.0;
            }
            if best.is_some() {
                break;
            }
        }
        let Some((p, swap, _)) = best else { continue };
        let (bw, bd) = if swap { (hb.d, hb.w) } else { (hb.w, hb.d) };
        let names: Vec<String> = laying.plans.iter().map(|a| a.name.clone()).collect();
        let hamlet = hamlet_of(g.content, spec, rand, laying.plans.len() - 1, &names);
        put_hamlet(
            laying,
            &hamlet,
            js::round(p[0] - bw / 2.0),
            js::round(p[1] - bd / 2.0),
            swap,
        );
        linked.push(id);
        n += 1;
    }
    for &id in &pieces.by_size {
        if linked.contains(&id) || pieces.sizes[id as usize] < least {
            continue;
        }
        let why = if tried.contains(&id) {
            "no site on it for a village a bridge could reach".to_string()
        } else {
            format!(
                "no bridge of {} m or less reaches it",
                js::number_to_string(PIECE_SPAN)
            )
        };
        let ha = js::round((pieces.sizes[id as usize] as f64 * CELL * CELL) / 10000.0);
        unreached.push(format!(
            "No village on {} ha of dry land: {why}.",
            js::number_to_string(ha)
        ));
    }
    n
}

pub(super) fn next_course(lay: &LayOptions, note: &str) -> LayOptions {
    let skip = lay.motorway_skip.unwrap_or(0) + 1;
    if skip < MOTORWAY_COURSES {
        LayOptions {
            motorway_skip: Some(skip),
            ..lay.clone()
        }
    } else {
        LayOptions {
            no_motorway: Some(note.to_string()),
            ..lay.clone()
        }
    }
}

/// A road's name, then its lane's, then the street's other words before a number (`uniqueName`).
pub(super) fn unique_name(names: &mut Vec<String>, base: &str, alt: &str) -> String {
    const MORE_STREETS: [&str; 4] = ["Way", "Close", "Row", "Drive"];
    let mut pick: Vec<String> = vec![base.to_string(), alt.to_string()];
    if let Some(stem) = base.strip_suffix(" Road") {
        pick.extend(MORE_STREETS.iter().map(|w| format!("{stem} {w}")));
    }
    let name = pick
        .into_iter()
        .find(|n| !names.contains(n))
        .unwrap_or_else(|| format!("{alt} {}", names.len()));
    names.push(name.clone());
    name
}
