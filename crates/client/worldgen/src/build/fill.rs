//! The fill: public lots, painted and named places, rows along streets, and where a lot fits.

use super::*;

// ---- the fill ---------------------------------------------------------------------------------------

/// A public lot of `template` as `wanted_lots` makes one, in area `area`; none for a named place's layout.
pub(super) fn public_lot(t: &Templates, template: &str, area: usize) -> Option<Unplaced> {
    let p = t.parks.iter().find(|q| q.id == template)?;
    if p.kind == Some(PublicKind::Place) {
        return None;
    }
    Some(Unplaced {
        kind: if p.kind == Some(PublicKind::Shop) {
            SlotKind::Shop
        } else {
            SlotKind::Park
        },
        area: Some(area as f64),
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
    })
}

/// The uses grid a fill reads.
pub(super) struct Grid<'g> {
    pub(super) codes: &'g [u8],
    pub(super) cols: usize,
    pub(super) rows: usize,
}

/// Puts each of `wanted` along `frontage` as `LotPlacer.place` puts a lot, but only where the cells under it are
/// painted `kind`. How many went down.
#[allow(clippy::too_many_arguments)]
pub(super) fn place_painted(
    placer: &mut LotPlacer,
    rand: &mut dyn FnMut() -> f64,
    t: &Templates,
    roads: &[RoadPlan],
    wanted: &[Unplaced],
    frontage: &[Frontage],
    g: &Grid,
    kind: UseKind,
) -> usize {
    let mut n = 0;
    for u in wanted {
        let Dims { width, depth } = slot_dims(t, u);
        for f in frontage {
            let Some(at) = lot_at(
                &placer.ground,
                &roads[f.road as usize],
                f,
                width,
                depth,
                true,
            ) else {
                continue;
            };
            if !placer.drives_out(u, at) {
                continue;
            }
            if !painted(
                g.codes,
                &rect_cells(
                    &plot_rect(t, &placed(u, 0.0, at.x, at.z, at.facing)),
                    g.cols,
                    g.rows,
                ),
                kind,
            ) {
                continue;
            }
            placer.put(u, at, Some(f), None, rand);
            n += 1;
            break;
        }
    }
    n
}

/// Puts each of `wanted` (named places' lots) along `frontage` as the generator puts one, only where painted
/// `kind`; `fit`: moved up to `FIT_REACH` m along its road to where most of the cells under it are. How many went down.
#[allow(clippy::too_many_arguments)]
pub(super) fn place_named(
    placer: &mut LotPlacer,
    rand: &mut dyn FnMut() -> f64,
    t: &Templates,
    roads: &[RoadPlan],
    wanted: &[Unplaced],
    frontage: &[Frontage],
    g: &Grid,
    kind: UseKind,
    fit: bool,
) -> usize {
    let mut n = 0;
    for u in wanted {
        let Dims { width, depth } = slot_dims(t, u);
        let tried = |placer: &LotPlacer, k: usize| {
            let f = &frontage[k];
            let road = &roads[f.road as usize];
            let at = lot_at(&placer.ground, road, f, width, depth, false)?;
            if !place_reaches(t, road, u, at.x, at.z, at.facing) {
                return None;
            }
            let r = plot_rect(t, &placed(u, 0.0, at.x, at.z, at.facing));
            let cells = rect_cells(&r, g.cols, g.rows);
            if !painted(g.codes, &cells, kind) {
                return None;
            }
            let share = cells.iter().filter(|&&c| g.codes[c] == code(kind)).count() as f64
                / cells.len() as f64;
            Some((k, at, share))
        };
        let mut pick = None;
        for k in 0..frontage.len() {
            pick = tried(placer, k);
            if pick.is_some() {
                break;
            }
        }
        let Some(mut pk) = pick else { continue };
        if fit && pk.2 < 1.0 {
            let (road, side, s) = (frontage[pk.0].road, frontage[pk.0].side, frontage[pk.0].s);
            for k in 0..frontage.len() {
                let f = &frontage[k];
                if f.road != road || f.side != side || (f.s - s).abs() > FIT_REACH || k == pk.0 {
                    continue;
                }
                if let Some(other) = tried(placer, k)
                    && other.2 > pk.2
                {
                    pk = other;
                }
            }
        }
        placer.put(u, pk.1, Some(&frontage[pk.0]), None, rand);
        n += 1;
    }
    n
}

/// A row of terraced houses `units` along the first of `frontage` where the whole row fits as one lot on land painted
/// terraces and flats. The lots placed.
pub(super) fn row_along(
    placer: &mut LotPlacer,
    t: &Templates,
    roads: &[RoadPlan],
    units: &[Unplaced],
    frontage: &[Frontage],
    g: &Grid,
) -> Vec<usize> {
    let total = units.iter().fold(0.0, |n, u| n + slot_dims(t, u).width);
    let depth = units
        .iter()
        .fold(f64::NEG_INFINITY, |m, u| m.max(slot_dims(t, u).depth));
    for f in frontage {
        let Some(at) = lot_at(
            &placer.ground,
            &roads[f.road as usize],
            f,
            total,
            depth,
            true,
        ) else {
            continue;
        };
        let row = Unplaced {
            lot: Some(LotSize::Terrace),
            w: Some(total),
            d: Some(depth),
            ..units[0].clone()
        };
        if !painted(
            g.codes,
            &rect_cells(
                &plot_rect(t, &placed(&row, 0.0, at.x, at.z, at.facing)),
                g.cols,
                g.rows,
            ),
            UseKind::Rows,
        ) {
            continue;
        }
        let laid = placer.place_row(units, std::slice::from_ref(f), units[0].area);
        if !laid.is_empty() {
            return laid;
        }
    }
    Vec::new()
}

/// The smallest home's lot (m along its road, m deep).
const SMALLEST: [f64; 2] = [12.0, 16.0];

/// Whether any of `frontage` has room for the smallest home's lot on land painted homes.
pub(super) fn room_along(
    placer: &LotPlacer,
    roads: &[RoadPlan],
    frontage: &[Frontage],
    g: &Grid,
) -> bool {
    let [w, d] = SMALLEST;
    frontage.iter().any(|f| {
        lot_at(&placer.ground, &roads[f.road as usize], f, w, d, true).is_some_and(|at| {
            let r = if (at.facing as u8) % 2 == 1 {
                rect(at.x, at.z, d, w)
            } else {
                rect(at.x, at.z, w, d)
            };
            painted(g.codes, &rect_cells(&r, g.cols, g.rows), UseKind::Homes)
        })
    })
}

/// The middle of cell `k` of a grid `cols` wide (m).
pub(super) fn cell_mid(k: usize, cols: usize) -> Pt {
    [
        ((k % cols) as f64 + 0.5) * USE_CELL,
        ((k / cols) as f64 + 0.5) * USE_CELL,
    ]
}

/// Where outdoor place `place` goes on a patch of green, scored as the generator scores a site.
#[allow(clippy::too_many_arguments)]
pub(super) fn site_in(
    place: &PublicTemplate,
    cells: &[usize],
    home: Pt,
    land: &Cells,
    water: &[u8],
    ground: &Ground,
    t: &Templates,
    g: &Grid,
    w: f64,
    d: f64,
    reach: Option<&[f32]>,
) -> Option<(f64, f64, Facing)> {
    let frame = place.lot.unwrap_or(t.plot);
    let wet = |x: f64, z: f64| {
        x >= 0.0 && z >= 0.0 && x < w && z < d && water[(z.floor() * w + x.floor()) as usize] == 1
    };
    let mut best: Option<((f64, f64, Facing), f64)> = None;
    use crate::town_types::PublicSite;
    for &k in cells {
        let c = cell_mid(k, g.cols);
        let mut n: Pt = [c[0] - home[0], c[1] - home[1]];
        let score;
        match place.site {
            Some(PublicSite::Water) => {
                let (mut sx, mut sz, mut hits) = (0.0, 0.0, 0);
                for a in 0..16 {
                    let ang = (a as f64 / 16.0) * std::f64::consts::PI * 2.0;
                    let (dx, dz) = (pmath::cos(ang), pmath::sin(ang));
                    if wet(c[0] + dx * 16.0, c[1] + dz * 16.0) {
                        sx += dx;
                        sz += dz;
                        hits += 1;
                    }
                }
                if hits == 0 || hits > 9 {
                    continue;
                }
                n = [sx, sz];
                score = -(hits as f64);
            }
            Some(PublicSite::Hill) => {
                score = -land.at(c[0], c[1]) + land.slope(land.cell(c[0], c[1])) * 60.0
            }
            Some(PublicSite::Woods) => {
                let mut trees = 0.0;
                for dz in -1..=1 {
                    for dx in -1..=1 {
                        trees += land.woods
                            [land.cell(c[0] + dx as f64 * 16.0, c[1] + dz as f64 * 16.0)]
                            as f64;
                    }
                }
                if trees < 5.0 {
                    continue;
                }
                score = -trees + land.slope(land.cell(c[0], c[1])) * 60.0;
            }
            _ => {
                score = land.woods[land.cell(c[0], c[1])] as f64 * 4.0
                    + land.slope(land.cell(c[0], c[1])) * 60.0
            }
        }
        // (Only a site that would score better is tested.)
        if best.as_ref().is_some_and(|b| score >= b.1) {
            continue;
        }
        let facing = if n[1].abs() >= n[0].abs() {
            if n[1] > 0.0 {
                Facing::North
            } else {
                Facing::South
            }
        } else if n[0] > 0.0 {
            Facing::West
        } else {
            Facing::East
        };
        let (fw, fd) = if (facing as u8) % 2 == 1 {
            (frame.depth, frame.width)
        } else {
            (frame.width, frame.depth)
        };
        let r = rect(
            js::round(c[0] - fw / 2.0),
            js::round(c[1] - fd / 2.0),
            fw,
            fd,
        );
        if !ground.free(
            &rect(r.x - 3.0, r.z - 3.0, r.w + 6.0, r.d + 6.0),
            8.0,
            false,
        ) {
            continue;
        }
        let shore = [0.0, 0.5, 1.0].iter().any(|&u| {
            [0.0, 0.5, 1.0]
                .iter()
                .any(|&q| wet(r.x - 2.0 + (r.w + 4.0) * u, r.z - 2.0 + (r.d + 4.0) * q))
        });
        if land.wet(c[0], c[1], 0.0) || shore {
            continue;
        }
        let under = rect_cells(&r, g.cols, g.rows);
        if !painted(g.codes, &under, UseKind::Green)
            || reach.is_some_and(|re| under.iter().any(|&q| re[q] as f64 <= SPOT_NEAR))
        {
            continue;
        }
        best = Some(((r.x, r.z, facing), score));
    }
    best.map(|b| b.0)
}

/// The patches of green in `codes` but the cells of `taken`, in the grid's order.
pub(super) fn green_patches(
    codes: &[u8],
    cols: usize,
    rows: usize,
    taken: &[usize],
) -> Vec<Vec<usize>> {
    let mut seen = vec![0u8; codes.len()];
    for &k in taken {
        seen[k] = 1;
    }
    let green = code(UseKind::Green);
    let mut out = Vec::new();
    for k0 in 0..codes.len() {
        if seen[k0] != 0 || codes[k0] != green {
            continue;
        }
        let mut cells = Vec::new();
        let mut stack = vec![k0];
        seen[k0] = 1;
        while let Some(k) = stack.pop() {
            cells.push(k);
            let (i, j) = ((k % cols) as i64, (k / cols) as i64);
            for (a, b) in [(i + 1, j), (i - 1, j), (i, j + 1), (i, j - 1)] {
                if a < 0 || b < 0 || a >= cols as i64 || b >= rows as i64 {
                    continue;
                }
                let n = b as usize * cols + a as usize;
                if seen[n] != 0 || codes[n] != green {
                    continue;
                }
                seen[n] = 1;
                stack.push(n);
            }
        }
        out.push(cells);
    }
    out
}

/// The ground lent between the dense pass's placer (which keeps it) and another placer, either way.
pub(super) fn lend(pass: &mut DensePass, p: &mut LotPlacer) {
    std::mem::swap(&mut pass.lots.ground, &mut p.ground);
}

/// A placer for Build's fill (its ground lent from the pass when it lays).
pub(super) fn placer_on<'a>(
    content: &'a Content,
    t: &'a Templates,
    roads: &'a [RoadPlan],
) -> LotPlacer<'a> {
    LotPlacer::new(
        content,
        t,
        Ground::new(0, 0, &[], &[]),
        roads,
        [0.0, 0.0],
        true,
    )
}
