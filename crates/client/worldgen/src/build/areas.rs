//! The town's areas: their bounds and the areas a layout asks for.

use super::*;

// ---- areas ------------------------------------------------------------------------------------------

fn bounds(pts: &[Pt]) -> Rect {
    let lo = |k: usize| pts.iter().fold(f64::INFINITY, |a, p| a.min(p[k]));
    let hi = |k: usize| pts.iter().fold(f64::NEG_INFINITY, |a, p| a.max(p[k]));
    rect(lo(0), lo(1), hi(0) - lo(0), hi(1) - lo(1))
}

/// `draft`'s areas as Build makes them: the draft and the new villages' indices.
pub fn areas_for(
    draft: &NeighbourhoodDraft,
    content: &Content,
    seed: f64,
    dirty: Option<&[u8]>,
    fresh: Option<&BTreeSet<usize>>,
) -> (NeighbourhoodDraft, Vec<usize>) {
    let Some(open) = draft.open.as_ref().filter(|o| !o.areas.is_empty()) else {
        return (draft.clone(), Vec::new());
    };
    let mut areas: Vec<TownArea> = open.areas.clone();
    let mut roads = draft.roads.clone();
    let mut grow: Vec<Vec<Rect>> = vec![Vec::new(); areas.len()];
    let nearest_area = |areas: &[TownArea], pts: &[Pt]| {
        let (mut best, mut far) = (0usize, f64::INFINITY);
        for (k, a) in areas.iter().enumerate() {
            for &p in pts {
                let d = off_rect(&area_rect(a), p);
                if d < far {
                    best = k;
                    far = d;
                }
            }
        }
        (best, far)
    };
    // Streets and lanes of no area: the nearest within reach takes them in.
    let mut pending: Vec<usize> = Vec::new();
    for i in 0..roads.len() {
        let r = &roads[i];
        if r.area.is_some() || r.kind == Some(RoadKind::Country) || r.bridge.is_some() {
            continue;
        }
        let (area, far) = nearest_area(&areas, &r.points);
        if r.kind != Some(RoadKind::Trail) && far > NEAR_AREA {
            pending.push(i);
            continue;
        }
        let trail = r.kind == Some(RoadKind::Trail);
        let b = bounds(&r.points);
        roads[i].area = Some(area as f64);
        if !trail {
            grow[area].push(b);
        }
    }
    // A painted cluster out of every area's reach, along streets of no area: a village of its own.
    let mut villages: Vec<usize> = Vec::new();
    let layer = uses_of_draft(draft);
    let (cols, rows) = (layer.cols as usize, layer.rows as usize);
    let codes = unpack_uses(&layer);
    if !pending.is_empty() {
        let mut far = vec![0u8; codes.len()];
        for k in 0..codes.len() {
            if codes[k] == 0 {
                continue;
            }
            let c: Pt = [
                ((k % cols) as f64 + 0.5) * USE_CELL,
                ((k / cols) as f64 + 0.5) * USE_CELL,
            ];
            if areas.iter().all(|a| off_rect(&area_rect(a), c) > NEAR_AREA) {
                far[k] = 1;
            }
        }
        let mut seen = vec![0u8; codes.len()];
        let spec = spec_for(draft);
        for k0 in 0..far.len() {
            if far[k0] == 0 || seen[k0] != 0 {
                continue;
            }
            let mut cells = Vec::new();
            let mut stack = vec![k0];
            seen[k0] = 1;
            while let Some(k) = stack.pop() {
                cells.push(k);
                let (i, j) = ((k % cols) as i64, (k / cols) as i64);
                for dj in -1..=1 {
                    for di in -1..=1 {
                        let (a, b) = (i + di, j + dj);
                        if a < 0 || b < 0 || a >= cols as i64 || b >= rows as i64 {
                            continue;
                        }
                        let n = b as usize * cols + a as usize;
                        if far[n] != 0 && seen[n] == 0 {
                            seen[n] = 1;
                            stack.push(n);
                        }
                    }
                }
            }
            if cells.len() < VILLAGE_CELLS
                || dirty.is_some_and(|d| !cells.iter().any(|&k| d[k] != 0))
            {
                continue;
            }
            // (Its streets: those of no area running by it, its frontage.)
            let mut near = vec![0u8; codes.len()];
            for &k in &cells {
                near[k] = 1;
            }
            let by = grown(&near, cols, rows, (24.0 / USE_CELL).ceil() as usize);
            let own: Vec<usize> = pending
                .iter()
                .copied()
                .filter(|&i| {
                    roads[i].points.iter().any(|&[x, z]| {
                        let (ci, cj) = ((x / USE_CELL).floor(), (z / USE_CELL).floor());
                        ci >= 0.0
                            && cj >= 0.0
                            && ci < cols as f64
                            && cj < rows as f64
                            && by[(cj * cols as f64 + ci) as usize] == 1
                    })
                })
                .collect();
            if own.is_empty() {
                continue;
            }
            let mut pts: Vec<Pt> = cells
                .iter()
                .flat_map(|&k| {
                    let (i, j) = ((k % cols) as f64, (k / cols) as f64);
                    [
                        [i * USE_CELL, j * USE_CELL],
                        [(i + 1.0) * USE_CELL, (j + 1.0) * USE_CELL],
                    ]
                })
                .collect();
            for &i in &own {
                pts.extend(&roads[i].points);
            }
            let b = bounds(&pts);
            let bx = rect(
                b.x.floor(),
                b.z.floor(),
                (b.x + b.w).ceil() - b.x.floor(),
                (b.z + b.d).ceil() - b.z.floor(),
            );
            if areas
                .iter()
                .any(|a| dist(middle(&area_rect(a)), middle(&bx)) < AREA_APART)
            {
                continue;
            }
            let names: Vec<String> = areas.iter().map(|a| a.name.clone()).collect();
            let mut rand = stream(mix(seed, &["village", &num(villages.len() as f64)]));
            let name = hamlet_of(content, &spec, &mut rand, areas.len() - 1, &names).name;
            areas.push(TownArea {
                name,
                kind: AreaKind::Hamlet,
                x: bx.x,
                z: bx.z,
                w: bx.w,
                d: bx.d,
            });
            let at = areas.len() - 1;
            grow.push(Vec::new());
            villages.push(at);
            for &i in &own {
                roads[i].area = Some(at as f64);
            }
            pending.retain(|i| !own.contains(i));
        }
    }
    // The rest of the roads of no area: the nearest area's, its box as it was.
    for &i in &pending {
        let (a, _) = nearest_area(&areas, &roads[i].points);
        roads[i].area = Some(a as f64);
    }
    // The stretches to be built grow their areas' boxes.
    let mut placed_open = open.clone();
    placed_open.areas = areas.clone();
    let placed_draft = NeighbourhoodDraft {
        roads: roads.clone(),
        open: Some(placed_open),
        ..draft.clone()
    };
    for st in stretches_of(&placed_draft, dirty, fresh) {
        if dirty.is_some() && !st.dirty {
            continue;
        }
        let r = &roads[st.road];
        let a = match r.area {
            Some(a) => a as usize,
            None => {
                let (area, far) = nearest_area(&areas, &[st.mid]);
                if far > NEAR_AREA {
                    continue;
                }
                area
            }
        };
        let ls = lengths(&r.points);
        let back = r.width / 2.0 + 18.0;
        let mut pts = Vec::new();
        for s in [st.s0, st.s1] {
            let pa = point_at(&r.points, s, &ls);
            let [lx, lz] = left_of(pa.t);
            let nn = [lx * st.side as f64, lz * st.side as f64];
            pts.push(pa.p);
            pts.push([pa.p[0] + nn[0] * back, pa.p[1] + nn[1] * back]);
        }
        grow[a].push(bounds(&pts));
    }
    for k in 0..grow.len() {
        if grow[k].is_empty() {
            continue;
        }
        let a = &areas[k];
        let mut pts: Vec<Pt> = vec![[a.x, a.z], [a.x + a.w, a.z + a.d]];
        for r in &grow[k] {
            pts.push([r.x, r.z]);
            pts.push([r.x + r.w, r.z + r.d]);
        }
        let b = bounds(&pts);
        let x = b.x.floor().max(0.0);
        let z = b.z.floor().max(0.0);
        let bx = rect(
            x,
            z,
            draft.width.min((b.x + b.w).ceil()) - x,
            draft.depth.min((b.z + b.d).ceil()) - z,
        );
        if areas
            .iter()
            .enumerate()
            .any(|(j, o)| j != k && dist(middle(&area_rect(o)), middle(&bx)) < AREA_APART)
        {
            continue;
        }
        areas[k] = TownArea {
            x: bx.x,
            z: bx.z,
            w: bx.w,
            d: bx.d,
            ..areas[k].clone()
        };
    }
    let mut out = placed_draft;
    out.open.as_mut().unwrap().areas = areas;
    (out, villages)
}
