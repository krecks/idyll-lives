//! The Village tool (`ui/townedit/villageTool.ts`): puts a village down (a hamlet of the place's own kind, with its road
//! to the town and its homes: `villages::place_village`) where the pointer is. Its ghost is the village's box, following
//! the pointer: as the plan's new things where the land lets a village stand there, red where it doesn't, with why under
//! the tools (`can_place_village`). A click puts it down and picks it. A village dragged by its box (its name tag stands in
//! it) is moved on release, its box's ghost following (`move_village`); one clicked is picked. With a village to move from
//! its card ("Move": `VillageChoice::moving`), the ghost is that village's box and a click puts it there.
//!
//! In step 2 (the layout) a village is its streets and zones: the lots it would have are painted as the zones they stand
//! for (`layout_api::village_as_layout`), and its zones move with it. The main town is moved by step 2's "Move the town",
//! which lays it again where it is put.

use client_base::render_types::{GhostBox, GhostBoxTone};
use client_worldgen::edit::Edited;
use client_worldgen::edit::villages::{
    VillageAt, can_move_village, can_place_village, move_village, place_village, village_size,
};
use client_worldgen::town_types::Rect;

use super::ghosts::PartialGhosts;
use super::layout_api::{village_as_layout, village_zones_moved};
use super::pick::{PickWhat, Picked};
use super::tools::{EditStep, StageTool, ToolId, TownEditor};
use super::words::sentence;

/// A press moves less than this (CSS px) and it is a click, not a drag.
const CLICK: f64 = 4.0;

type Box4 = (f64, f64, f64, f64);

/// A village's box as a ghost: the plan's new things' tone where it may go, red where not.
fn box_ghost(b: Box4, ok: bool) -> PartialGhosts {
    PartialGhosts {
        boxes: vec![GhostBox {
            x: b.0,
            z: b.1,
            w: b.2,
            d: b.3,
            tone: if ok {
                GhostBoxTone::New
            } else {
                GhostBoxTone::Bad
            },
        }],
        ..Default::default()
    }
}

fn rect_box(r: &Rect) -> Box4 {
    (r.x, r.z, r.w, r.d)
}

/// A box `w` x `d` round a ground point.
fn around(x: f64, z: f64, w: f64, d: f64) -> Box4 {
    (x - w / 2.0, z - d / 2.0, w, d)
}

/// A village put down, as the step has it: step 2's its streets and zones, step 3's built.
fn placed(ed: &dyn TownEditor, made: Edited) -> Edited {
    if ed.step() == EditStep::Layout {
        village_as_layout(&ed.draft(), made, &ed.t())
    } else {
        made
    }
}

/// A village moved, as the step has it: in step 2 its zones go with it.
fn moved(ed: &dyn TownEditor, made: Edited, area: usize, dx: f64, dz: f64) -> Edited {
    if ed.step() == EditStep::Layout {
        village_zones_moved(&ed.draft(), made, area, dx, dz)
    } else {
        made
    }
}

/// A village edit made (`editor.apply`): what it left for the player to know (no road to it, an old road left ending in
/// the country) said as toasts. Whether it was made.
pub fn apply_village(ed: &mut dyn TownEditor, edited: Edited) -> bool {
    let notes = edited.as_ref().ok().and_then(|m| m.notes.clone());
    if !ed.apply(edited, false) {
        return false;
    }
    for note in notes.unwrap_or_default() {
        ed.toast(&sentence(&note), 6000.0);
    }
    true
}

/// The Village tool taken in hand to move village `area` (the card's "Move"): a click puts it where the pointer is.
pub fn move_with_tool(ed: &mut dyn TownEditor, area: usize) {
    if ed.tool_id() != Some(ToolId::Village) {
        ed.take(Some(ToolId::Village));
    }
    ed.choices().village.moving = Some(area);
}

struct Drag {
    area: usize,
    x0: f64,
    y0: f64,
    g0: [f64; 2],
    moved: bool,
    dx: f64,
    dz: f64,
    why: Option<String>,
}

enum Act {
    Place(f64, f64),
    Move(usize, f64, f64),
}

pub struct VillageTool {
    /// The next village's dice (its shape, name and homes); a new seed after each one put down.
    seed: f64,
    drag: Option<Drag>,
    last: Option<(f64, f64)>,
}

impl VillageTool {
    pub fn new(ed: &mut dyn TownEditor) -> Self {
        VillageTool {
            seed: ed.seed(),
            drag: None,
            last: None,
        }
    }

    /// Village `area` moved by (`dx`, `dz`): its box there shown, blue or red, and the line saying so; why not, if it
    /// can't go.
    fn show_move(
        ed: &mut dyn TownEditor,
        area: usize,
        dx: f64,
        dz: f64,
        verb: &str,
    ) -> Option<String> {
        let draft = ed.draft();
        let a = draft.open.as_ref().expect("a big world").areas[area].clone();
        match can_move_village(&draft, &ed.t(), area as i64, dx, dz) {
            Err(why) => {
                ed.preview(Some(box_ghost((a.x + dx, a.z + dz, a.w, a.d), false)));
                ed.hint(Some(&sentence(&why)));
                Some(sentence(&why))
            }
            Ok(fit) => {
                ed.preview(Some(box_ghost(rect_box(&fit), true)));
                ed.hint(Some(&format!("{verb} to move {} here.", a.name)));
                None
            }
        }
    }

    /// What the tool would do under (`x`, `y`): its ghost and line shown; the edit to make there, if one may be made.
    fn look(&mut self, ed: &mut dyn TownEditor, x: f64, y: f64) -> Option<Act> {
        self.last = Some((x, y));
        let draft = ed.draft();
        let t = ed.t();
        let g = ed.ground(x, y);
        let (Some(g), Some(open)) = (g, draft.open.as_ref()) else {
            ed.preview(None);
            ed.hint(None);
            ed.hover(None);
            return None;
        };
        let village = *ed.choices().village_ref();
        if let Some(moving) = village
            .moving
            .filter(|m| *m > 0 && open.areas.get(*m).is_some())
        {
            let a = &open.areas[moving];
            let (dx, dz) = (
                client_base::js::round(g[0] - (a.x + a.w / 2.0)),
                client_base::js::round(g[1] - (a.z + a.d / 2.0)),
            );
            ed.hover(None);
            return if Self::show_move(ed, moving, dx, dz, "Click").is_some() {
                None
            } else {
                Some(Act::Move(moving, dx, dz))
            };
        }
        let over = ed.pick(
            x,
            y,
            PickWhat {
                areas: true,
                ..Default::default()
            },
        );
        if let Some(Picked::Village(area)) = over {
            ed.hover(over);
            ed.preview(None);
            ed.hint(Some(&format!(
                "Drag {} to move it, or click it to see what can be done to it.",
                open.areas
                    .get(area)
                    .map_or("the village", |a| a.name.as_str())
            )));
            return None;
        }
        ed.hover(None);
        match can_place_village(&draft, &t, g[0], g[1], village.swap) {
            Err(why) => {
                let [w, d] = village_size(&draft, village.swap);
                ed.preview(Some(box_ghost(around(g[0], g[1], w, d), false)));
                ed.hint(Some(&if over == Some(Picked::Town) {
                    format!("{} The main town moves with Move the town.", sentence(&why))
                } else {
                    sentence(&why)
                }));
                None
            }
            Ok(fit) => {
                ed.preview(Some(box_ghost(rect_box(&fit), true)));
                ed.hint(Some(if ed.step() == EditStep::Layout {
                    "Click to put a village down here: its streets, a road to the town and its zones."
                } else {
                    "Click to put a village down here: its streets, a road to the town and its homes."
                }));
                Some(Act::Place(g[0], g[1]))
            }
        }
    }

    /// A refusal for a click where `look` found nothing to do: what the hint says.
    fn refuse_here(ed: &mut dyn TownEditor, x: f64, y: f64) {
        let draft = ed.draft();
        let (Some(g), Some(open)) = (ed.ground(x, y), draft.open.as_ref()) else {
            return;
        };
        let village = *ed.choices().village_ref();
        if let Some(moving) = village.moving.filter(|m| open.areas.get(*m).is_some()) {
            let a = &open.areas[moving];
            if let Err(why) = can_move_village(
                &draft,
                &ed.t(),
                moving as i64,
                g[0] - (a.x + a.w / 2.0),
                g[1] - (a.z + a.d / 2.0),
            ) {
                ed.refuse(&why);
            }
            return;
        }
        if let Err(why) = can_place_village(&draft, &ed.t(), g[0], g[1], village.swap) {
            ed.refuse(&why);
        }
    }
}

impl super::tools::Choices {
    /// What the Village tool is set to (a copy).
    pub fn village_ref(&self) -> &super::tools::VillageChoice {
        &self.village
    }
}

impl StageTool for VillageTool {
    fn down(&mut self, ed: &mut dyn TownEditor, x: f64, y: f64) -> bool {
        let Some(g) = ed.ground(x, y) else {
            return false;
        };
        let draft = ed.draft();
        // (A village being moved goes where the click is.)
        if ed.choices().village.moving.is_none()
            && let Some(Picked::Village(area)) = ed.pick(
                x,
                y,
                PickWhat {
                    areas: true,
                    ..Default::default()
                },
            )
        {
            self.drag = Some(Drag {
                area,
                x0: x,
                y0: y,
                g0: g,
                moved: false,
                dx: 0.0,
                dz: 0.0,
                why: None,
            });
            return true;
        }
        let Some(act) = self.look(ed, x, y) else {
            Self::refuse_here(ed, x, y);
            return true;
        };
        match act {
            Act::Move(area, dx, dz) => {
                let made = move_village(&draft, &ed.t(), area as i64, dx, dz);
                let made = moved(ed, made, area, dx, dz);
                if apply_village(ed, made) {
                    ed.choices().village.moving = None;
                    ed.select(Some(Picked::Village(area)));
                }
            }
            Act::Place(px, pz) => {
                let swap = ed.choices().village.swap;
                let made = place_village(
                    &draft,
                    &ed.t(),
                    &ed.content(),
                    VillageAt {
                        x: px,
                        z: pz,
                        swap,
                        seed: self.seed,
                    },
                );
                let made = placed(ed, made);
                if apply_village(ed, made) {
                    self.seed = ed.seed();
                    let n = ed.draft().open.as_ref().map_or(0, |o| o.areas.len());
                    ed.select(Some(Picked::Village(n - 1)));
                }
            }
        }
        self.look(ed, x, y);
        true
    }

    fn move_(&mut self, ed: &mut dyn TownEditor, x: f64, y: f64) {
        let Some(d) = self.drag.as_mut() else { return };
        if !d.moved && (x - d.x0).hypot(y - d.y0) < CLICK {
            return;
        }
        d.moved = true;
        ed.hover(None);
        let Some(g) = ed.ground(x, y) else { return };
        d.dx = client_base::js::round(g[0] - d.g0[0]);
        d.dz = client_base::js::round(g[1] - d.g0[1]);
        let (area, dx, dz) = (d.area, d.dx, d.dz);
        let why = Self::show_move(ed, area, dx, dz, "Let go");
        self.drag.as_mut().expect("under way").why = why;
    }

    fn up(&mut self, ed: &mut dyn TownEditor) {
        let Some(d) = self.drag.take() else { return };
        if !d.moved {
            ed.select(Some(Picked::Village(d.area)));
        } else if d.why.is_none() && (d.dx != 0.0 || d.dz != 0.0) {
            let made = move_village(&ed.draft(), &ed.t(), d.area as i64, d.dx, d.dz);
            let made = moved(ed, made, d.area, d.dx, d.dz);
            if apply_village(ed, made) {
                ed.select(Some(Picked::Village(d.area)));
            }
        } else if let Some(why) = &d.why {
            ed.refuse(why);
        }
        ed.preview(None);
        if let Some((x, y)) = self.last {
            self.look(ed, x, y);
        }
    }

    fn hover(&mut self, ed: &mut dyn TownEditor, x: f64, y: f64) {
        self.look(ed, x, y);
    }

    fn leave(&mut self, ed: &mut dyn TownEditor) {
        self.last = None;
        ed.preview(None);
        ed.hint(None);
        ed.hover(None);
    }

    fn cancel(&mut self, ed: &mut dyn TownEditor) {
        self.drag = None;
        ed.preview(None);
        ed.hint(None);
    }
}
