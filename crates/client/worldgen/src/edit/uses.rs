//! Step 2's zone brush: a port of web/src/game/edit/uses.ts. A stroke of it painted on a town's plan, and what the brush
//! and the town's Build read of the uses' grid: the cells no use goes on (the water with its shore strip, the roads, off
//! the world) and how far each cell is from a road. A stroke changes the uses alone, so its edit needs no settle.
// (`!(a <= b)` as the TS writes it: true where `a` is NaN.)
#![allow(clippy::neg_cmp_op_on_partial_ord)]

use client_base::pmath;
use client_base::protocol_town::RoadKind;

use super::{Edited, Made};
use crate::land_masks::unrle;
use crate::macro_::{SHORE_GAP, grown};
use crate::open_draft::{OpenWorldDraft, UseLayer};
use crate::roads::{Pt, RoadPlan};
use crate::town_types::NeighbourhoodDraft;
use crate::uses::{USE_CELL, UseKind, pack_uses, unpack_uses, use_code, use_grid, uses_for};

/// A dab of the brush: its middle on the town (m) and how wide it paints (m).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UseStamp {
    pub x: f64,
    pub z: f64,
    pub size: f64,
}

/// A cell is a road's if its middle is this near the road's middle line past half its width (m).
const ROAD_REACH: f64 = 0.5;

/// `draft`'s uses (`open.uses`), or none painted yet on its world's grid.
pub fn uses_of_draft(draft: &NeighbourhoodDraft) -> UseLayer {
    let (cols, rows) = use_grid(draft.width, draft.depth);
    match draft.open.as_ref().and_then(|o| o.uses.as_ref()) {
        Some(l) if l.cols == cols && l.rows == rows => l.clone(),
        _ => uses_for(draft),
    }
}

/// Each cell a road (not a footpath) runs over: its middle within half the road's width and `ROAD_REACH` of the road's
/// middle line.
fn road_cells(roads: &[RoadPlan], cols: usize, rows: usize) -> Vec<u8> {
    let mut out = vec![0u8; cols * rows];
    for r in roads {
        if r.kind == Some(RoadKind::Trail) {
            continue;
        }
        let reach = r.width / 2.0 + ROAD_REACH;
        let span = (reach / USE_CELL).ceil() + 1.0;
        for k in 0..r.points.len().saturating_sub(1) {
            let ([ax, az], [bx, bz]) = (r.points[k], r.points[k + 1]);
            let steps = pmath::hypot(bx - ax, bz - az).ceil().max(1.0);
            let mut j = 0.0;
            while j <= steps {
                let (px, pz) = (ax + ((bx - ax) * j) / steps, az + ((bz - az) * j) / steps);
                let (ci, cj) = ((px / USE_CELL).floor(), (pz / USE_CELL).floor());
                let mut y = (cj - span).max(0.0);
                while y <= (rows as f64 - 1.0).min(cj + span) {
                    let mut x = (ci - span).max(0.0);
                    while x <= (cols as f64 - 1.0).min(ci + span) {
                        if pmath::hypot((x + 0.5) * USE_CELL - px, (y + 0.5) * USE_CELL - pz)
                            <= reach
                        {
                            out[y as usize * cols + x as usize] = 1;
                        }
                        x += 1.0;
                    }
                    y += 1.0;
                }
                j += 1.0;
            }
        }
    }
    out
}

/// The cells of `draft`'s uses grid no use goes on (1, row-major): the water with its shore strip, the roads (not the
/// footpaths) and those whose middle is off the world.
pub fn no_use_cells(draft: &NeighbourhoodDraft) -> Vec<u8> {
    let (w, d) = (draft.width as usize, draft.depth as usize);
    let (cols, rows) = use_grid(draft.width, draft.depth);
    let (cols, rows) = (cols as usize, rows as usize);
    let mut none = road_cells(&draft.roads, cols, rows);
    // The water and its shore strip (lots and buildings keep off it: `SHORE_GAP`), at each cell's middle.
    let wet = draft
        .open
        .as_ref()
        .map(|o| grown(&unrle(&o.water, w * d), w, d, SHORE_GAP));
    for j in 0..rows {
        for i in 0..cols {
            let (x, z) = (
                ((i as f64 + 0.5) * USE_CELL).floor() as usize,
                ((j as f64 + 0.5) * USE_CELL).floor() as usize,
            );
            if x >= w || z >= d || wet.as_ref().is_some_and(|m| m[z * w + x] != 0) {
                none[j * cols + i] = 1;
            }
        }
    }
    none
}

/// How far each cell of `draft`'s uses grid is from the nearest road (not a footpath; m, row-major, to within a cell): a
/// chamfer distance over the grid, kept as the TS's `Float32Array`. Infinity with no roads.
pub fn road_reach(draft: &NeighbourhoodDraft) -> Vec<f32> {
    let (cols, rows) = use_grid(draft.width, draft.depth);
    let (cols, rows) = (cols as usize, rows as usize);
    let on = road_cells(&draft.roads, cols, rows);
    let mut dist = vec![f32::INFINITY; cols * rows];
    for k in 0..on.len() {
        if on[k] != 0 {
            dist[k] = 0.0;
        }
    }
    let (a, b) = (USE_CELL, USE_CELL * std::f64::consts::SQRT_2);
    let relax = |dist: &mut Vec<f32>, k: usize, n: usize, w: f64| {
        let v = dist[n] as f64 + w;
        if v < dist[k] as f64 {
            dist[k] = v as f32;
        }
    };
    for j in 0..rows {
        for i in 0..cols {
            let k = j * cols + i;
            if i > 0 {
                relax(&mut dist, k, k - 1, a);
            }
            if j > 0 {
                relax(&mut dist, k, k - cols, a);
                if i > 0 {
                    relax(&mut dist, k, k - cols - 1, b);
                }
                if i < cols - 1 {
                    relax(&mut dist, k, k - cols + 1, b);
                }
            }
        }
    }
    for j in (0..rows).rev() {
        for i in (0..cols).rev() {
            let k = j * cols + i;
            if i < cols - 1 {
                relax(&mut dist, k, k + 1, a);
            }
            if j < rows - 1 {
                relax(&mut dist, k, k + cols, a);
                if i < cols - 1 {
                    relax(&mut dist, k, k + cols + 1, b);
                }
                if i > 0 {
                    relax(&mut dist, k, k + cols - 1, b);
                }
            }
        }
    }
    dist
}

/// How far a point is from the segment `a`–`b`.
fn to_segment([px, pz]: Pt, [ax, az]: Pt, [bx, bz]: Pt) -> f64 {
    let (dx, dz) = (bx - ax, bz - az);
    let l2 = dx * dx + dz * dz;
    let u = if l2 > 0.0 {
        (((px - ax) * dx + (pz - az) * dz) / l2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    pmath::hypot(px - ax - dx * u, pz - az - dz * u)
}

/// `draft` with a stroke of the brush painted as `kind` (None: erased): every cell whose middle is within half a
/// stamp's width of the stroke, but never one no use goes on (`no_use_cells`). `beside`: only cells within so many
/// metres of a road. One stroke, one edit; refused if it changes no cell. It needs no settle.
pub fn paint_uses(
    draft: &NeighbourhoodDraft,
    stamps: &[UseStamp],
    kind: Option<UseKind>,
    beside: Option<f64>,
) -> Edited {
    let Some(open) = draft.open.as_ref() else {
        return Err("Zones are painted on a big world only.".into());
    };
    if stamps.is_empty() {
        return Err("Nothing was painted.".into());
    }
    let layer = uses_of_draft(draft);
    let (cols, rows) = (layer.cols, layer.rows);
    let none = no_use_cells(draft);
    let reach = beside.map(|_| road_reach(draft));
    let code = kind.map_or(0, |k| use_code(k) as u8);
    let mut cells = unpack_uses(&layer);
    let mut changed = 0;
    let mut paint = |cells: &mut Vec<u8>, k: usize| {
        if none[k] != 0
            || reach
                .as_ref()
                .is_some_and(|r| !(r[k] as f64 <= beside.unwrap()))
            || cells[k] == code
        {
            return;
        }
        cells[k] = code;
        changed += 1;
    };
    for (n, st) in stamps.iter().enumerate() {
        let prev = if n > 0 { &stamps[n - 1] } else { st };
        let r = st.size.max(prev.size) / 2.0;
        let (a, b): (Pt, Pt) = ([prev.x, prev.z], [st.x, st.z]);
        let i0 = ((a[0].min(b[0]) - r) / USE_CELL).floor().max(0.0);
        let i1 = ((a[0].max(b[0]) + r) / USE_CELL).floor().min(cols - 1.0);
        let j0 = ((a[1].min(b[1]) - r) / USE_CELL).floor().max(0.0);
        let j1 = ((a[1].max(b[1]) + r) / USE_CELL).floor().min(rows - 1.0);
        let mut j = j0;
        while j <= j1 {
            let mut i = i0;
            while i <= i1 {
                if to_segment([(i + 0.5) * USE_CELL, (j + 0.5) * USE_CELL], a, b) <= r {
                    paint(&mut cells, (j * cols + i) as usize);
                }
                i += 1.0;
            }
            j += 1.0;
        }
        // (The cell under the stamp, however small the brush.)
        let (ci, cj) = ((st.x / USE_CELL).floor(), (st.z / USE_CELL).floor());
        if ci >= 0.0 && cj >= 0.0 && ci < cols && cj < rows {
            paint(&mut cells, (cj * cols + ci) as usize);
        }
    }
    if changed == 0 {
        return Err(if kind.is_some() {
            "There is nothing there to zone: zones go on the land beside the streets.".into()
        } else {
            "There is no zone there to erase.".into()
        });
    }
    let codes: Vec<f64> = cells.iter().map(|&c| c as f64).collect();
    let open = OpenWorldDraft {
        uses: Some(pack_uses(&codes, cols, rows)),
        ..open.clone()
    };
    let mut out = Made::of(
        NeighbourhoodDraft {
            open: Some(open),
            ..draft.clone()
        },
        Vec::new(),
    );
    out.needs_settle = false;
    Ok(out)
}

/// Whether an edit's town must be settled on its land again: every edit's but a stroke of the zone brush.
pub fn needs_settle(edit: &Made) -> bool {
    edit.needs_settle
}

/// `settled` (a plan settled on its land, as the session shows it) with `plan`'s uses: what an edit of the uses alone
/// shows, with no settle.
pub fn with_uses(settled: &NeighbourhoodDraft, plan: &NeighbourhoodDraft) -> NeighbourhoodDraft {
    let Some(open) = settled.open.as_ref() else {
        return settled.clone();
    };
    let uses = plan.open.as_ref().and_then(|o| o.uses.clone());
    if open.uses == uses {
        return settled.clone();
    }
    NeighbourhoodDraft {
        open: Some(OpenWorldDraft {
            uses,
            ..open.clone()
        }),
        ..settled.clone()
    }
}
