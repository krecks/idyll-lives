//! Small helpers of the planning: corner and edge keys, routes, and merging plans' parts.

use super::*;

/// A grid corner's key (`x:z`).
pub(super) fn corner(x: f64, z: f64) -> (i64, i64) {
    ((x * 2.0) as i64, (z * 2.0) as i64)
}

pub(super) fn edge(axis: Axis, x: f64, z: f64) -> (u8, i64, i64) {
    (
        if axis == Axis::H { 0 } else { 1 },
        (x * 2.0) as i64,
        (z * 2.0) as i64,
    )
}

pub(super) fn set_in<T: Clone>(list: &mut Vec<(String, T)>, key: &str, v: T) {
    match list.iter_mut().find(|(k, _)| k == key) {
        Some((_, x)) => *x = v,
        None => list.push((key.to_string(), v)),
    }
}

/// Polygons kept by a routing geometry into the chunk each one's middle is in.
pub(super) fn route(
    list: Option<&[Routed]>,
    out: &mut Vec<(i64, StaticPart)>,
    target: &mut dyn FnMut(&mut StaticPart) -> &mut Geo,
) {
    for p in list.into_iter().flatten() {
        let (x, z) = p.middle();
        let id = key_of(chunk_at(x, z));
        let i = match out.iter().position(|(k, _)| *k == id) {
            Some(i) => i,
            None => {
                out.push((id, StaticPart::default()));
                out.len() - 1
            }
        };
        p.replay(target(&mut out[i].1));
    }
}

/// A sidewalk's face that stands up, in the plain finish, in the colour the sidewalk's texture shows it in (`WalkGeo`).
pub(super) fn upright(p: &Routed, g: &mut Geo) {
    let [r, gg, b, _] = p.rgba;
    let hex = format!(
        "#{:02x}{:02x}{:02x}",
        js::round(r * 255.0) as u32,
        js::round(gg * 255.0) as u32,
        js::round(b * 255.0) as u32
    );
    g.color(
        &as_drawn(&hex, SIDEWALK_MATERIAL, None),
        encode_finish(1.0, 0.0),
    );
    g.kind = crate::geometry::Cut::Keep;
    g.mask_a = crate::geometry::LOOK::All;
    g.mask_b = crate::geometry::LOOK::All;
    g.poly(
        &p.points,
        p.n,
        None,
        p.alphas.as_deref(),
        p.tints.as_deref(),
    );
}

/// A lot's place (its rectangle), as chunk keys name it.
pub(super) fn place_of(p: &PlotInfo) -> String {
    format!("{},{},{},{}", p.x, p.z, p.w, p.d)
}

/// Merges a part into a chunk being assembled, `dy` m higher.
pub(super) fn merge_parts(into: &mut ChunkPlan, p: &Parts, dy: f64) {
    into.props.merge(&p.props.geo, dy);
    into.glow.merge(&p.glow.geo, dy);
    into.pools.merge(&p.pools, dy);
    into.shadows.merge(&p.shadows, dy);
    into.walk.merge(&p.walk, dy);
    for (k, list) in p.plants.iter().enumerate() {
        if list.is_empty() {
            continue;
        }
        let to = batch(&mut into.batches, FOLIAGE[k]);
        to.extend(list.iter().map(|i| i.lifted(dy)));
    }
    for (k, items) in &p.things {
        let to = batch(&mut into.batches, k);
        to.extend(items.iter().map(|i| i.lifted(dy)));
    }
}

/// Silhouette parts merged by name, `dy` m higher.
pub(super) fn merge_silhouettes(
    into: &mut SilhouettePlan<'static>,
    s: &SilhouettePlan<'static>,
    dy: f64,
) {
    for part in &s.parts {
        match into.parts.iter_mut().find(|p| p.name == part.name) {
            Some(same) => {
                same.geo.merge(&part.geo, dy);
            }
            None => {
                let mut geo = Geo::new();
                geo.merge(&part.geo, dy);
                into.parts.push(HousePart {
                    geo,
                    ..part.clone()
                });
            }
        }
    }
    for (spec, panes) in &s.homes {
        if dy != 0.0 {
            let mut g = Geo::new();
            g.merge(panes, dy);
            into.homes.push((spec.clone(), g));
        } else {
            into.homes.push((spec.clone(), panes.clone()));
        }
    }
    for l in &s.lamps {
        let mut l: Lamp = *l;
        l.0[1] += dy;
        into.lamps.push(l);
    }
}

/// A silhouettes plan with no borrow left in its specs (the viewed house's `walled` is used while it is planned).
pub(super) fn unbind(p: SilhouettePlan<'_>) -> SilhouettePlan<'static> {
    SilhouettePlan {
        parts: p.parts,
        homes: p.homes.into_iter().map(|(s, g)| (unbound(s), g)).collect(),
        lamps: p.lamps,
    }
}

/// A spec with no borrow left (`walled` dropped).
fn unbound(s: SilhouetteSpec<'_>) -> SilhouetteSpec<'static> {
    SilhouetteSpec {
        x0: s.x0,
        z0: s.z0,
        x1: s.x1,
        z1: s.z1,
        lot: s.lot,
        home: s.home,
        dressing_only: s.dressing_only,
        front: s.front,
        door: s.door,
        porches: s.porches,
        pieces: s.pieces,
        walled: None,
        garage: s.garage,
        roof: s.roof,
        cover: s.cover,
        storeys: s.storeys,
        boxes: s.boxes,
        lived: s.lived,
    }
}

/// A striped awning along a shop front, over the windows and the door.
pub(super) fn awning(l: &PlotLayout, parts: &mut Parts) {
    let h = l.house.unwrap();
    let front_wall = if l.front > 0.0 { h[3] + T } else { h[1] - T };
    let (x0, x1) = (h[0] + 0.5, h[2] - 0.5);
    let (a, b) = *pick(&AWNINGS, l.plot.x, l.plot.z, 76.0);
    let (tx, tz) = town_point(l.turned, (x0 + x1) / 2.0, front_wall);
    let props = &mut parts.props;
    props.at(
        tx,
        tz,
        town_yaw(l.turned, if l.front > 0.0 { 0.0 } else { PI }),
        0.0,
    );
    let half = (x1 - x0) / 2.0;
    let n = f64::max(2.0, js::round((x1 - x0) / 0.5)) as usize;
    for i in 0..n {
        let (u0, u1) = (
            -half + ((x1 - x0) * i as f64) / n as f64,
            -half + ((x1 - x0) * (i + 1) as f64) / n as f64,
        );
        props.paint(if i % 2 != 0 { b } else { a }, 0.85, 0.0);
        props.poly(
            &[
                [u0, 2.55, 0.0],
                [u1, 2.55, 0.0],
                [u1, 2.2, 0.95],
                [u0, 2.2, 0.95],
            ],
            [0.0, 0.94, 0.35],
        );
        props.poly(
            &[
                [u0, 2.04, 0.95],
                [u0, 2.2, 0.95],
                [u1, 2.2, 0.95],
                [u1, 2.04, 0.95],
            ],
            [0.0, 0.0, 1.0],
        );
        props.poly(
            &[
                [u0, 2.04, 0.95],
                [u1, 2.04, 0.95],
                [u1, 2.55, 0.0],
                [u0, 2.55, 0.0],
            ],
            [0.0, -0.94, -0.35],
        );
    }
    props.paint("#3A3D41", 0.5, 0.5);
    for u in [-half, half] {
        props.r#box(u - 0.02, 2.2, 0.0, u + 0.02, 2.24, 0.95, "");
    }
    let (bx, bz) = town_point(l.turned, (x0 + x1) / 2.0, front_wall + l.front * 0.6);
    blob(
        &mut parts.shadows,
        bx,
        bz,
        half,
        0.6,
        town_yaw(l.turned, 0.0),
        0.25,
        0.02,
    );
}
