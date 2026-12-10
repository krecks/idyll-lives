//! The editor's undo and redo stacks: patches cut from a stroke, swapped back in, and kept within budget.

use super::*;

pub(super) fn cut<T: Copy>(from: &[T], cols: usize, r: &LandRect) -> Vec<T> {
    let mut out = Vec::with_capacity(((r.i1 - r.i0) * (r.j1 - r.j0)) as usize);
    for j in r.j0 as usize..r.j1 as usize {
        out.extend_from_slice(&from[j * cols + r.i0 as usize..j * cols + r.i1 as usize]);
    }
    out
}

pub(super) fn copy_rect<T: Copy>(from: &[T], to: &mut [T], cols: usize, r: &LandRect) {
    for j in r.j0 as usize..r.j1 as usize {
        let (a, b) = (j * cols + r.i0 as usize, j * cols + r.i1 as usize);
        to[a..b].copy_from_slice(&from[a..b]);
    }
}

fn swap_rect<T: Copy>(
    patch: &mut [T],
    land: &mut [T],
    shadow: &mut [T],
    cols: usize,
    r: &LandRect,
) {
    let w = (r.i1 - r.i0) as usize;
    for j in r.j0 as usize..r.j1 as usize {
        for i in r.i0 as usize..r.i1 as usize {
            let (k, p) = (j * cols + i, (j - r.j0 as usize) * w + (i - r.i0 as usize));
            let v = land[k];
            land[k] = patch[p];
            shadow[k] = patch[p];
            patch[p] = v;
        }
    }
}

fn patch_bytes(p: &LandPatch) -> usize {
    p.h.as_ref().map_or(0, |h| h.len() * 2)
        + p.wl.as_ref().map_or(0, |h| h.len() * 2)
        + p.flow.as_ref().map_or(0, |h| h.len())
        + p.cover.as_ref().map_or(0, |c| c.data.len())
}

/// The smallest rectangle of a `cols` x `rows` grid where `a` and `b` differ; None if they don't.
pub(super) fn differs<T: PartialEq>(
    a: &[T],
    b: &[T],
    cols: usize,
    rows: usize,
) -> Option<LandRect> {
    let (mut i0, mut j0, mut i1, mut j1) = (cols, rows, None, 0);
    for j in 0..rows {
        for i in 0..cols {
            let k = j * cols + i;
            if a[k] == b[k] {
                continue;
            }
            i0 = i0.min(i);
            i1 = Some(i1.map_or(i, |v: usize| v.max(i)));
            j0 = j0.min(j);
            j1 = j;
        }
    }
    i1.map(|i1| LandRect {
        i0: i0 as f64,
        j0: j0 as f64,
        i1: i1 as f64 + 1.0,
        j1: j1 as f64 + 1.0,
    })
}

impl LandEditor {
    // ---- The stacks ----------------------------------------------------------------------------

    pub(super) fn patch_of(&self, stroke: &StrokeState) -> Option<LandPatch> {
        let rect = stroke.touched?;
        let cols = self.land.cols as usize;
        if tool_kind(stroke.brush.tool) == ToolKind::Cover {
            let cells = cover_cells(&self.land, &rect);
            return Some(LandPatch {
                rect,
                h: None,
                wl: None,
                flow: None,
                cover: Some(CoverPatch {
                    rect: cells,
                    data: cut(
                        &self.shadow.cover,
                        cover_span(self.land.cols) as usize,
                        &cells,
                    ),
                }),
            });
        }
        Some(LandPatch {
            rect,
            h: Some(cut(&self.shadow.h, cols, &rect)),
            wl: Some(cut(&self.shadow.wl, cols, &rect)),
            flow: Some(cut(&self.shadow.flow, cols, &rect)),
            cover: None,
        })
    }

    /// A point brush dragged on to (`x`, `z`): a stamp on each grid point from the last one to the one nearest it.
    pub(super) fn points_to(&mut self, brush: Brush, x: f64, z: f64) -> Option<LandRect> {
        let g = point_grid(brush.tool);
        let index = |v: f64| js::round((v - g.offset) / g.unit);
        let (ia, ja) = (index(self.last[0]), index(self.last[1]));
        let (ib, jb) = (index(x), index(z));
        let (n, m) = ((ib - ia).abs(), (jb - ja).abs());
        if n == 0.0 && m == 0.0 {
            if self.pending < HOLD_EVERY
                || (tool_kind(brush.tool) != ToolKind::Earth && brush.tool != LandTool::Level)
            {
                return None;
            }
            let rect = self.stamp_at(self.last[0], self.last[1], self.pending);
            self.pending = 0.0;
            return rect;
        }
        let each = self.pending / (n + m);
        let mut out = None;
        let (mut a, mut b) = (0.0, 0.0);
        let sign = |v: f64| {
            if v > 0.0 {
                1.0
            } else if v < 0.0 {
                -1.0
            } else {
                0.0
            }
        };
        while a < n || b < m {
            if (a + 0.5) / n < (b + 0.5) / m {
                a += 1.0;
            } else {
                b += 1.0;
            }
            self.last = [
                g.offset + (ia + sign(ib - ia) * a) * g.unit,
                g.offset + (ja + sign(jb - ja) * b) * g.unit,
            ];
            let r = self.stamp_at(self.last[0], self.last[1], each);
            out = union_rect(out, r);
        }
        self.pending = 0.0;
        out
    }

    pub(super) fn stamp_at(&mut self, x: f64, z: f64, dt: f64) -> Option<LandRect> {
        let stroke = self.active.as_mut()?;
        let brush = stroke.brush;
        let all = self.earth_on_built
            && matches!(tool_kind(brush.tool), ToolKind::Earth | ToolKind::Water);
        let free = self.free.clone();
        let every = |_: f64, _: f64| 1.0;
        let f: &dyn Fn(f64, f64) -> f64 = if all { &every } else { &*free };
        let wet = self
            .wettable
            .as_deref()
            .map(|w| w as &dyn Fn(f64, f64) -> bool);
        stamp(
            &mut self.land,
            &brush,
            &crate::land_brush::Stamp { x, z, dt },
            stroke,
            f,
            wet,
        )
    }

    pub(super) fn differ(&self, patch: &LandPatch) -> bool {
        let cols = self.land.cols as usize;
        fn same<T: PartialEq>(old: &[T], now: &[T], width: usize, r: &LandRect) -> bool {
            let w = (r.i1 - r.i0) as usize;
            for j in r.j0 as usize..r.j1 as usize {
                for i in r.i0 as usize..r.i1 as usize {
                    if old[(j - r.j0 as usize) * w + (i - r.i0 as usize)] != now[j * width + i] {
                        return false;
                    }
                }
            }
            true
        }
        if patch
            .h
            .as_ref()
            .is_some_and(|h| !same(h, &self.land.h, cols, &patch.rect))
        {
            return true;
        }
        if patch
            .wl
            .as_ref()
            .is_some_and(|h| !same(h, &self.land.wl, cols, &patch.rect))
        {
            return true;
        }
        let flow = self.land.flow.as_deref().unwrap_or(&[]);
        if patch
            .flow
            .as_ref()
            .is_some_and(|h| !same(h, flow, cols, &patch.rect))
        {
            return true;
        }
        patch.cover.as_ref().is_some_and(|c| {
            !same(
                &c.data,
                &self.land.cover,
                cover_span(self.land.cols) as usize,
                &c.rect,
            )
        })
    }

    /// The copy of the land before a stroke brought up to it over `rect` (samples) and `cells` (cover).
    pub(super) fn sync(&mut self, rect: &LandRect, cells: Option<LandRect>) {
        let cols = self.land.cols as usize;
        copy_rect(&self.land.h, &mut self.shadow.h, cols, rect);
        copy_rect(&self.land.wl, &mut self.shadow.wl, cols, rect);
        copy_rect(flows_of(&mut self.land), &mut self.shadow.flow, cols, rect);
        let cells = cells.unwrap_or_else(|| cover_cells(&self.land, rect));
        copy_rect(
            &self.land.cover,
            &mut self.shadow.cover,
            cover_span(self.land.cols) as usize,
            &cells,
        );
    }

    pub(super) fn swap(&mut self, id: u64) {
        let cols = self.land.cols as usize;
        let cw = cover_span(self.land.cols) as usize;
        flows_of(&mut self.land);
        let (patch, _) = self.patches.get_mut(&id).unwrap();
        let rect = patch.rect;
        if let Some(h) = patch.h.as_mut() {
            swap_rect(h, &mut self.land.h, &mut self.shadow.h, cols, &rect);
        }
        if let Some(wl) = patch.wl.as_mut() {
            swap_rect(wl, &mut self.land.wl, &mut self.shadow.wl, cols, &rect);
        }
        if let Some(flow) = patch.flow.as_mut() {
            swap_rect(
                flow,
                self.land.flow.as_mut().unwrap(),
                &mut self.shadow.flow,
                cols,
                &rect,
            );
        }
        if let Some(c) = patch.cover.as_mut() {
            swap_rect(
                &mut c.data,
                &mut self.land.cover,
                &mut self.shadow.cover,
                cw,
                &c.rect,
            );
        }
    }

    pub(super) fn push(
        &mut self,
        patch: LandPatch,
        tool: Option<LandTool>,
        priced: Option<Priced>,
    ) -> u64 {
        let id = self.next;
        self.next += 1;
        self.patches.insert(
            id,
            (
                patch,
                Kept {
                    tool,
                    refund: false,
                    priced,
                },
            ),
        );
        self.undone.push(id);
        self.drop_redo();
        while self.undone.len() > 1
            && (self.undone.len() > UNDO_STROKES || self.bytes() > UNDO_BYTES)
        {
            let gone = self.undone.remove(0);
            self.patches.remove(&gone);
        }
        self.mark_edited();
        id
    }

    pub(super) fn bytes(&self) -> usize {
        self.undone
            .iter()
            .chain(&self.redone)
            .map(|id| patch_bytes(&self.patches[id].0))
            .sum()
    }

    /// `land.edited`: shaped before the editor had it, or differing now from how it was surveyed.
    pub(super) fn mark_edited(&mut self) {
        let o = &self.original;
        let land = &self.land;
        let flow = land.flow.as_deref().unwrap_or(&o.flow);
        self.land.edited = self.edited_before
            || land.h != o.h
            || land.wl != o.wl
            || flow != o.flow.as_slice()
            || land.cover != o.cover;
    }

    pub(super) fn deck_set(&self) -> &HashSet<usize> {
        self.decks.get_or_init(|| {
            let mut set = HashSet::new();
            let (w, d) = (self.world.width, self.world.depth);
            for r in &self.world.roads {
                for span in bridge_spans(r) {
                    deck_tiles(r, span, w, d, |t| {
                        set.insert(t);
                    });
                }
            }
            set
        })
    }
}
