//! A neighbourhood draft on the land: what the land gives back to it, and the land a draft surveys.

use super::*;

// ---- The draft ------------------------------------------------------------------------------

/// `draft` on `editor`'s land, for the town file and step 2.
pub fn apply_land(draft: &NeighbourhoodDraft, editor: &LandEditor) -> NeighbourhoodDraft {
    let Some(open) = &draft.open else {
        return draft.clone();
    };
    let mut rest = open.clone();
    rest.land = None;
    if !editor.land.edited {
        if open.land.as_ref().is_some_and(|l| l.seeded == "follow") {
            return draft.clone();
        }
        return NeighbourhoodDraft {
            open: Some(rest),
            ..draft.clone()
        };
    }
    let changed = editor.changed();
    if changed.water {
        rest.water = editor.water(Some(editor.generated.water.as_ref().unwrap_or(&open.water)));
    }
    if changed.water || changed.cover {
        rest.zones = editor.zones_of(Some(
            editor.generated.zones.as_deref().unwrap_or(&open.zones),
        ));
    }
    rest.land = Some(editor.land.clone());
    NeighbourhoodDraft {
        open: Some(rest),
        ..draft.clone()
    }
}

/// A rough survey of a generated world's land without the renderer.
pub fn survey_draft(draft: &NeighbourhoodDraft) -> Land {
    let (w, d) = (draft.width, draft.depth);
    let cols = (w / LAND_CELL).ceil();
    let rows = (d / LAND_CELL).ceil();
    let (cw, cd) = (cover_span(cols), cover_span(rows));
    let n = (cols * rows) as usize;
    let mut land = Land {
        cols,
        rows,
        h: vec![0; n],
        wl: vec![NONE; n],
        cover: vec![0; (cw * cd) as usize],
        flow: None,
        seeded: "drawn".into(),
        edited: false,
    };
    let open = draft.open.as_ref();
    let relief = open.and_then(|o| o.relief.as_ref());
    let water = open.map(|o| unrle(&o.water, (w * d) as usize));
    for j in 0..rows as usize {
        for i in 0..cols as usize {
            let (x, z) = (i as f64 * LAND_CELL, j as f64 * LAND_CELL);
            let k = j * cols as usize + i;
            if let Some(r) = relief {
                let gx = jmin(r.cols - 1.0, jmax(0.0, x / r.cell - 0.5));
                let gz = jmin(r.rows - 1.0, jmax(0.0, z / r.cell - 0.5));
                let (x0, z0) = (gx.floor(), gz.floor());
                let (x1, z1) = (jmin(r.cols - 1.0, x0 + 1.0), jmin(r.rows - 1.0, z0 + 1.0));
                let (u, v) = (gx - x0, gz - z0);
                let at = |c: f64, q: f64| r.h[(q * r.cols + c) as usize];
                land.h[k] = js::round(
                    ((at(x0, z0) * (1.0 - u) + at(x1, z0) * u) * (1.0 - v)
                        + (at(x0, z1) * (1.0 - u) + at(x1, z1) * u) * v)
                        * 10.0,
                ) as i16;
            }
            if let Some(m) = &water
                && m[(jmin(d - 1.0, z) * w + jmin(w - 1.0, x)) as usize] != 0
            {
                land.wl[k] = SEA_CM;
                land.h[k] = SEA_CM - 100;
            }
        }
    }
    let zones = open.map(|o| o.zones.as_slice()).unwrap_or(&[]);
    for (kind, code) in [
        (ZoneKind::Fields, COVER.fields),
        (ZoneKind::Meadow, COVER.meadow),
        (ZoneKind::Woods, COVER.woods),
    ] {
        for zone in zones.iter().filter(|z| z.kind == kind) {
            let poly = &zone.poly;
            let (xs, zs): (Vec<f64>, Vec<f64>) = poly.iter().map(|p| (p[0], p[1])).unzip();
            let lo = |v: &[f64]| v.iter().fold(f64::INFINITY, |a, &b| jmin(a, b));
            let hi = |v: &[f64]| v.iter().fold(f64::NEG_INFINITY, |a, &b| jmax(a, b));
            let (c0, c1) = (
                jmax(0.0, (lo(&xs) / COVER_CELL).floor()),
                jmin(cw, (hi(&xs) / COVER_CELL).ceil()),
            );
            let (r0, r1) = (
                jmax(0.0, (lo(&zs) / COVER_CELL).floor()),
                jmin(cd, (hi(&zs) / COVER_CELL).ceil()),
            );
            let mut r = r0;
            while r < r1 {
                let mut c = c0;
                while c < c1 {
                    if inside(poly, (c + 0.5) * COVER_CELL, (r + 0.5) * COVER_CELL) {
                        land.cover[(r * cw + c) as usize] = code;
                    }
                    c += 1.0;
                }
                r += 1.0;
            }
        }
    }
    land
}
