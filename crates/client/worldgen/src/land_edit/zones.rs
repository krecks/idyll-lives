//! What the land makes of the world: its water tiles and zones, and the tiles under a bridge's deck.

use super::*;

// ---- What the land makes of the world: water tiles and zones --------------------------------

/// Samples past the world's edge a water outline is carried on.
const WATER_PAST: usize = 30;
/// How far (m) along its edges a corner of the water's outline is rounded at most.
const WATER_ROUND: f64 = 1.5;

/// Whether the land is wet at 1 m tile (`x`, `z`): its nearest sample is.
pub fn wet_tile(land: &Land, x: f64, z: f64) -> bool {
    let i = jmin(land.cols - 1.0, js::round((x + 0.5) / LAND_CELL));
    let j = jmin(land.rows - 1.0, js::round((z + 0.5) / LAND_CELL));
    let k = (j * land.cols + i) as usize;
    land.wl[k] != NONE && land.wl[k] > land.h[k]
}

/// The land's water as a `w` x `d` world's 1 m tiles (1 wet).
pub fn wet_tiles(land: &Land, w: usize, d: usize) -> Vec<u8> {
    let mut mask = vec![0_u8; w * d];
    for z in 0..d {
        for x in 0..w {
            if wet_tile(land, x as f64, z as f64) {
                mask[z * w + x] = 1;
            }
        }
    }
    mask
}

/// The land's water and cover as `meta.zones`, in the generator's order: water, fields, meadow, woods.
pub fn land_zones(land: &Land, water: bool, cover: bool) -> Vec<WorldZone> {
    let (cols, rows) = (land.cols as i64, land.rows as i64);
    let mut out: Vec<WorldZone> = Vec::new();
    let wet = |i: i64, j: i64| {
        let k = (j.clamp(0, rows - 1) * cols + i.clamp(0, cols - 1)) as usize;
        land.wl[k] != NONE && land.wl[k] > land.h[k]
    };
    if water {
        let m = WATER_PAST as i64;
        let (gw, gd) = (cols + 2 * m, rows + 2 * m);
        let mut mask = vec![0_u8; (gw * gd) as usize];
        for j in 0..gd {
            for i in 0..gw {
                if wet(i - m, j - m) {
                    mask[(j * gw + i) as usize] = 1;
                }
            }
        }
        let shift = -(m as f64) * LAND_CELL - LAND_CELL / 2.0;
        for poly in outlines(&mask, gw as usize, gd as usize, 4.0, LAND_CELL, WATER_ROUND) {
            out.push(WorldZone {
                kind: ZoneKind::Water,
                poly: poly.iter().map(|[x, z]| [x + shift, z + shift]).collect(),
            });
        }
    }
    if cover {
        let (cw, cd) = (
            cover_span(land.cols) as usize,
            cover_span(land.rows) as usize,
        );
        let k = (COVER_CELL / LAND_CELL) as i64;
        for (kind, code, least) in [
            (ZoneKind::Fields, COVER.fields, 8.0),
            (ZoneKind::Meadow, COVER.meadow, 6.0),
            (ZoneKind::Woods, COVER.woods, 6.0),
        ] {
            let mut mask = vec![0_u8; cw * cd];
            let mut any = false;
            for r in 0..cd {
                for c in 0..cw {
                    if land.cover[r * cw + c] != code || wet(c as i64 * k + 1, r as i64 * k + 1) {
                        continue;
                    }
                    mask[r * cw + c] = 1;
                    any = true;
                }
            }
            if any {
                for poly in outlines(&mask, cw, cd, least, COVER_CELL, f64::INFINITY) {
                    out.push(WorldZone { kind, poly });
                }
            }
        }
    }
    out
}

/// The zone kinds in the generator's order.
pub(crate) const ZONE_ORDER: [ZoneKind; 6] = [
    ZoneKind::Water,
    ZoneKind::Hill,
    ZoneKind::Fields,
    ZoneKind::Meadow,
    ZoneKind::Woods,
    ZoneKind::Orchard,
];

/// Zones `derived` from the land put in place of `base`'s kinds they cover, in the generator's order.
pub(super) fn merge_zones(
    base: &[WorldZone],
    derived: &[WorldZone],
    water: bool,
    cover: bool,
) -> Vec<WorldZone> {
    ZONE_ORDER
        .iter()
        .flat_map(|&kind| {
            let take = match kind {
                ZoneKind::Water => water,
                ZoneKind::Hill | ZoneKind::Orchard => false,
                _ => cover,
            };
            (if take { derived } else { base })
                .iter()
                .filter(move |z| z.kind == kind)
                .cloned()
        })
        .collect()
}

/// How far past the water a bridge's deck reaches (m: `bridges::DECK_PAST`'s copy).
const DECK_PAST: f64 = 2.0;

/// The 1 m tiles under road `road`'s deck over `span` .
pub fn deck_tiles(road: &RoadPlan, span: [f64; 2], w: f64, d: f64, mut each: impl FnMut(usize)) {
    let ls = lengths(&road.points);
    let (a, b) = (
        point_at(&road.points, span[0], &ls).p,
        point_at(&road.points, span[1], &ls).p,
    );
    let big_r = road.width / 2.0 + DECK_PAST;
    let (dx, dz) = (b[0] - a[0], b[1] - a[1]);
    let len2 = dx * dx + dz * dz;
    let len2 = if len2 == 0.0 { 1.0 } else { len2 };
    let mut z = jmax(0.0, (jmin(a[1], b[1]) - big_r).floor());
    while z < jmin(d, (jmax(a[1], b[1]) + big_r).ceil()) {
        let mut x = jmax(0.0, (jmin(a[0], b[0]) - big_r).floor());
        while x < jmin(w, (jmax(a[0], b[0]) + big_r).ceil()) {
            let t = jmax(
                0.0,
                jmin(1.0, ((x + 0.5 - a[0]) * dx + (z + 0.5 - a[1]) * dz) / len2),
            );
            if pmath::hypot(x + 0.5 - a[0] - dx * t, z + 0.5 - a[1] - dz * t) <= big_r {
                each((z * w + x) as usize);
            }
            x += 1.0;
        }
        z += 1.0;
    }
}
