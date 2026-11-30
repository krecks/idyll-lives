//! Doors and windows: picked with their tool and resized by their arrows (`pressOpening`, `hoverOpening`).

use super::{BuildBuy, Edge, Point, send};
use crate::session::Effect;
use crate::state::{BuildTool, Game};
use client_base::js;
use client_base::protocol_build::{
    EdgeAxis, EdgeEdit, EdgeKind, MAX_HEAD, MIN_DOOR_HEAD, MIN_WINDOW,
};
use client_base::protocol_command::Command;
use client_base::render_types::ResizeHandle;

/// The widest window (edges) and door (a double door).
const MAX_WINDOW_RUN: f64 = 6.0;
const MAX_DOOR_RUN: f64 = 2.0;
/// A door's own top (centimetres; house.ts `DOOR_HEIGHT`).
const DOOR_HEAD: f64 = 210.0;

/// Doors or windows side by side in one straight wall, the same style and size: one wide window or a double door.
/// `line`: the wall's z (`h`) or x (`v`); the run covers edges `start .. start + len - 1` along it. Centimetres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OpeningRun {
    pub axis: EdgeAxis,
    pub line: f64,
    pub start: f64,
    pub len: f64,
    pub door: bool,
    pub style: f64,
    pub sill: f64,
    pub head: f64,
    /// Whether the player set them (else the style's own).
    pub sized: bool,
}

impl OpeningRun {
    fn kind(&self) -> EdgeKind {
        if self.door {
            EdgeKind::Door
        } else {
            EdgeKind::Window
        }
    }

    fn edges(&self) -> Vec<Edge> {
        (0..self.len.max(0.0) as i64)
            .map(|k| {
                let a = self.start + k as f64;
                if self.axis == EdgeAxis::H {
                    Edge {
                        axis: self.axis,
                        x: a,
                        z: self.line,
                    }
                } else {
                    Edge {
                        axis: self.axis,
                        x: self.line,
                        z: a,
                    }
                }
            })
            .collect()
    }
}

/// An arrow being dragged: which, the height it was taken at, the run as dragged, whether it can be.
#[derive(Clone, Debug, PartialEq)]
pub struct OpeningDrag {
    handle: String,
    from: Option<f64>,
    now: OpeningRun,
    valid: bool,
}

impl BuildBuy {
    /// Build mode's Door or Window tool (they pick and resize doors and windows).
    pub(super) fn opening_tool(game: &Game) -> bool {
        Self::building(game) && matches!(game.build.build_tool, BuildTool::Door | BuildTool::Window)
    }

    /// Whether doors or windows on two neighbouring edges make one (house.ts `joins`).
    fn joined(&self, axis: EdgeAxis, x: f64, z: f64, step: f64) -> bool {
        let kind = self.edge_state(Edge { axis, x, z });
        if kind != EdgeKind::Door && kind != EdgeKind::Window {
            return false;
        }
        let h = axis == EdgeAxis::H;
        let (nx, nz) = if h { (x + step, z) } else { (x, z + step) };
        let (px, pz) = if h {
            (if step > 0.0 { x + 1.0 } else { x }, z)
        } else {
            (x, if step > 0.0 { z + 1.0 } else { z })
        };
        let open = |axis, x, z| self.edge_state(Edge { axis, x, z }) == EdgeKind::Open;
        let crossed = if h {
            !open(EdgeAxis::V, px, pz) || !open(EdgeAxis::V, px, pz - 1.0)
        } else {
            !open(EdgeAxis::H, px, pz) || !open(EdgeAxis::H, px - 1.0, pz)
        };
        if crossed || self.edge_state(Edge { axis, x: nx, z: nz }) != kind {
            return false;
        }
        let (a, b) = (
            self.look_of(Edge { axis, x, z }),
            self.look_of(Edge { axis, x: nx, z: nz }),
        );
        a.style.unwrap_or(0.0) == b.style.unwrap_or(0.0) && a.sill == b.sill && a.head == b.head
    }

    /// The door or window on an edge with its neighbours of the same kind, style and size (None: none there).
    pub(super) fn opening_run(&self, axis: EdgeAxis, x: f64, z: f64) -> Option<OpeningRun> {
        let kind = self.edge_state(Edge { axis, x, z });
        if kind != EdgeKind::Door && kind != EdgeKind::Window {
            return None;
        }
        let h = axis == EdgeAxis::H;
        let (mut cx, mut cz) = (x, z);
        while self.joined(axis, cx, cz, -1.0) {
            if h { cx -= 1.0 } else { cz -= 1.0 }
        }
        let start = if h { cx } else { cz };
        let mut len = 1.0;
        while self.joined(axis, cx, cz, 1.0) {
            len += 1.0;
            if h { cx += 1.0 } else { cz += 1.0 }
        }
        let look = self.look_of(Edge { axis, x, z });
        let style = look.style.unwrap_or(0.0);
        let door = kind == EdgeKind::Door;
        let spec = (!door)
            .then(|| self.content.window_styles.get(style as usize))
            .flatten();
        let sill = look
            .sill
            .unwrap_or_else(|| js::round(spec.map_or(0.9, |s| s.sill) * 100.0));
        let head = look.head.unwrap_or_else(|| {
            if door {
                DOOR_HEAD
            } else {
                js::round(spec.map_or(2.1, |s| s.head) * 100.0)
            }
        });
        Some(OpeningRun {
            axis,
            line: if h { z } else { x },
            start,
            len,
            door,
            style,
            sill: if door { 0.0 } else { sill },
            head,
            sized: look.sill.is_some() || look.head.is_some(),
        })
    }

    /// Arrows for a door or window: its two ends along the wall, its top, and a window's sill.
    fn opening_handles(r: &OpeningRun) -> Vec<ResizeHandle> {
        let at = |a: f64, y: f64| {
            if r.axis == EdgeAxis::H {
                (a, y, r.line)
            } else {
                (r.line, y, a)
            }
        };
        let (sill, head) = (r.sill / 100.0, r.head / 100.0);
        let mid = if r.door {
            head / 2.0
        } else {
            (sill + head) / 2.0
        };
        let dir = |s: f64| {
            if r.axis == EdgeAxis::H {
                [s, 0.0, 0.0]
            } else {
                [0.0, 0.0, s]
            }
        };
        let handle = |id: &str, (x, y, z): (f64, f64, f64), dir: [f64; 3], wall: Option<bool>| {
            ResizeHandle {
                id: id.into(),
                x,
                y,
                z,
                dir,
                wall,
            }
        };
        let mut out = vec![
            handle("a-", at(r.start - 0.2, mid), dir(-1.0), Some(true)),
            handle("a+", at(r.start + r.len + 0.2, mid), dir(1.0), Some(true)),
            handle(
                "up",
                at(r.start + r.len / 2.0, head + 0.25),
                [0.0, 1.0, 0.0],
                None,
            ),
        ];
        if !r.door {
            out.push(handle(
                "down",
                at(r.start + r.len / 2.0, 0.15f64.max(sill - 0.25)),
                [0.0, -1.0, 0.0],
                None,
            ));
        }
        out
    }

    pub(super) fn sync_opening_handles(&mut self) {
        let d = self.opening_drag.as_ref();
        let r = d.map(|d| d.now).or(self.opening_sel);
        let hot = d
            .map(|d| d.handle.clone())
            .or_else(|| self.hot_handle.clone());
        let key = r.map_or(String::new(), |r| {
            format!(
                "o:{:?}:{}:{}:{}:{}:{}:{}",
                r.axis,
                r.line,
                r.start,
                r.len,
                r.sill,
                r.head,
                hot.as_deref().unwrap_or("null")
            )
        });
        if self.handles_key.as_deref() == Some(key.as_str()) {
            return;
        }
        self.handles_key = Some(key);
        self.set_handles(r.map(|r| (Self::opening_handles(&r), hot)));
    }

    /// Door or Window tool: a press on an arrow of the picked one resizes it; on a door or window of the tool's kind
    /// in the style picked, picks it (another style is replaced, as a click does).
    pub(super) fn press_opening(&mut self, ground: Option<Point>, game: &mut Game) -> bool {
        if let (Some(handle), Some(sel)) = (self.handle_under.clone(), self.opening_sel) {
            self.opening_drag = Some(OpeningDrag {
                handle,
                from: None,
                now: sel,
                valid: true,
            });
            self.set_left_drag(false);
            self.hover_opening(game);
            return true;
        }
        let Some(g) = ground else { return false };
        let Some(e) = self
            .nearest_wall(g)
            .filter(|e| matches!(e.axis, EdgeAxis::H | EdgeAxis::V))
        else {
            return false;
        };
        let Some(run) = self.opening_run(e.axis, e.x, e.z) else {
            return false;
        };
        let door = game.build.build_tool == BuildTool::Door;
        let look = game.build.build_look;
        let style = if door { look.door } else { look.window };
        if run.door != door || run.style != style {
            return false;
        }
        self.opening_sel = Some(run);
        self.clear(game);
        self.handles_key = None;
        self.sync(game);
        true
    }

    /// Resizing a door or window: the run and heights its arrow has been dragged to, previewed.
    pub(super) fn hover_opening(&mut self, game: &mut Game) {
        let (Some(mut d), Some(sel)) = (self.opening_drag.clone(), self.opening_sel) else {
            return;
        };
        let mut now = sel;
        let most = if sel.door {
            MAX_DOOR_RUN
        } else {
            MAX_WINDOW_RUN
        };
        let clamp = |v: f64, lo: f64, hi: f64| lo.max(hi.min(v));
        // Where the pointer is on the wall's own plane (the ground behind it would run away).
        let row = if sel.axis == EdgeAxis::H {
            sel.line
        } else {
            sel.start
        };
        let hit = self.pick_on_wall(sel.axis == EdgeAxis::H, sel.line, row, game);
        if let Some([along, _]) = hit {
            if d.handle == "a+" {
                now.len = clamp(js::round(along) - sel.start, 1.0, most);
            }
            if d.handle == "a-" {
                let end = sel.start + sel.len;
                now.start = clamp(js::round(along), end - most, end - 1.0);
                now.len = end - now.start;
            }
        }
        if (d.handle == "up" || d.handle == "down")
            && let Some([_, h]) = hit
        {
            let from = *d.from.get_or_insert(h);
            // In 10 cm steps, or with Shift held to the centimetre.
            let cm = if self.shift { 1.0 } else { 10.0 };
            let steps = js::round(((h - from) * 100.0) / cm) * cm;
            if d.handle == "up" {
                let low = if sel.door {
                    MIN_DOOR_HEAD
                } else {
                    sel.sill + MIN_WINDOW
                };
                now.head = clamp(sel.head + steps, low, MAX_HEAD);
            } else {
                now.sill = clamp(sel.sill + steps, 0.0, sel.head - MIN_WINDOW);
            }
            now.sized = true;
        }
        d.now = now;
        let edits = self.opening_edits(&sel, &now);
        // Every edge it takes needs a full-height wall (or the same kind of opening) already there.
        let fits = now.edges().iter().all(|e| {
            let state = self.edge_state(*e);
            (state == EdgeKind::Wall && !self.half(*e)) || state == sel.kind()
        });
        if game.build.build_why.is_some() {
            game.build.build_why = None;
        }
        let cost = if game.place.creative {
            0.0
        } else {
            self.cost(&edits, game)
        };
        d.valid = fits && self.edges_buildable(&edits, game) && game.affords(cost);
        if game.build.build_cost != cost || game.build.build_valid != d.valid {
            let b = &mut *game.build;
            (b.build_cost, b.build_valid) = (cost, d.valid);
        }
        let shown: Vec<EdgeEdit> = now
            .edges()
            .iter()
            .map(|e| {
                let mut edit = e.edit(sel.kind());
                edit.style = Some(sel.style);
                if now.sized {
                    edit.sill = (!sel.door).then_some(now.sill);
                    edit.head = Some(now.head);
                }
                edit
            })
            .collect();
        self.set_edges(&shown, d.valid);
        self.opening_drag = Some(d);
        self.sync(game);
    }

    /// The build edits that turn run `from` into `to`: its edges with the new size, walls where it no longer reaches.
    fn opening_edits(&self, from: &OpeningRun, to: &OpeningRun) -> Vec<EdgeEdit> {
        let kept: Vec<(f64, f64)> = to.edges().iter().map(|e| (e.x, e.z)).collect();
        let mut out: Vec<EdgeEdit> = to
            .edges()
            .iter()
            .map(|e| {
                let mut edit = e.edit(to.kind());
                edit.style = Some(to.style);
                if to.sized {
                    edit.sill = (!to.door).then_some(to.sill);
                    edit.head = Some(to.head);
                }
                edit
            })
            .collect();
        out.extend(
            from.edges()
                .iter()
                .filter(|e| !kept.contains(&(e.x, e.z)))
                .map(|e| e.edit(EdgeKind::Wall)),
        );
        out
    }

    /// End of an arrow drag on a door or window: makes the change. True if it was one.
    pub(super) fn release_opening(&mut self, game: &mut Game, out: &mut Vec<Effect>) -> bool {
        let Some(d) = self.opening_drag.take() else {
            return false;
        };
        self.set_left_drag(true);
        let n = d.now;
        if let Some(sel) = self.opening_sel {
            let changed = n.start != sel.start
                || n.len != sel.len
                || n.sill != sel.sill
                || n.head != sel.head;
            if changed && d.valid {
                let edits = self.opening_edits(&sel, &n);
                send(
                    out,
                    Command::Build {
                        household: game.people.home,
                        edits,
                    },
                );
                self.opening_sel = Some(n);
            }
        }
        self.clear(game);
        self.handles_key = None;
        self.sync(game);
        true
    }
}
