//! The Lot tool (`ui/townedit/lotTool.ts`): puts down what its card chose (`LotPick`) along the road nearest the pointer,
//! as the generator would put one there (`lots::can_place`: off the corners, on free ground, a car able to drive out; a
//! building of flats drawn as the generator draws one there, what it is said under the tools). Its ghost follows the
//! pointer, snapped to where it would go: blue where it fits, red where it doesn't, with why under the tools. A click puts
//! it down (`add_lot`). A lot dragged is moved (`move_lot`), keeping its house, garden and kind; one clicked is picked.
//!
//! A civic place is a lot of its own, of its layout's size: the one chosen of those the area under the pointer lacks
//! (`civic_chosen`), snapped along the nearest road as the generator puts one (`buildup::add_civic`). The ghost is its lot.

use client_base::render_types::{GhostLot, GhostLotTone};
use client_worldgen::edit::Edited;
use client_worldgen::edit::buildup::{CivicOp, add_civic, area_of_road};
use client_worldgen::edit::ground::RoadSpot;
use client_worldgen::edit::lots::{LotChoice, LotWhat, add_lot, can_place, move_lot};
use client_worldgen::places::{CIVIC, civic_label, draft_area_size};

use super::ghosts::{PartialGhosts, lot_box};
use super::lot_choice::{choice_of, choice_size, civic_chosen};
use super::pick::{Picked, lot_at_point, spot_near};
use super::tools::{LotGroup, StageTool, TownEditor};
use super::words::sentence;

/// A press moves less than this (CSS px) and it is a click, not a drag.
const CLICK: f64 = 4.0;

/// A lot being dragged: which, where the press was, and where it would go now.
struct Drag {
    slot: usize,
    x0: f64,
    y0: f64,
    moved: bool,
    at: Option<RoadSpot>,
    why: Option<String>,
}

/// What a look under the pointer found to put down.
enum Placing {
    Civic(Box<Edited>),
    Lot(RoadSpot, LotChoice),
}

pub struct LotTool {
    /// The house the next lot gets (the ghost shows it; a new one after each lot put down).
    seed: f64,
    drag: Option<Drag>,
    last: Option<(f64, f64)>,
    /// Why the civic place can't go where the pointer last was.
    civic_why: Option<String>,
}

impl LotTool {
    pub fn new(ed: &mut dyn TownEditor) -> Self {
        LotTool {
            seed: ed.seed(),
            drag: None,
            last: None,
            civic_why: None,
        }
    }

    /// A red box about the size of what is put down, at a ground point (where it can't go).
    fn bad_at(ed: &mut dyn TownEditor, x: f64, z: f64) -> PartialGhosts {
        let c = ed.choices().lot.clone();
        let (w, d) = choice_size(&ed.t(), &c, Some(&ed.draft()));
        PartialGhosts {
            lots: vec![GhostLot {
                x: x - w / 2.0,
                z: z - d / 2.0,
                w,
                d,
                tone: GhostLotTone::Bad,
            }],
            ..Default::default()
        }
    }

    /// Where a civic place would go at ground point `g`: its ghost and line shown; the edit that puts it down, if it fits.
    fn civic_look(&mut self, ed: &mut dyn TownEditor, g: [f64; 2]) -> Option<Edited> {
        let draft = ed.draft();
        let no = |this: &mut Self, ed: &mut dyn TownEditor, why: String| {
            this.civic_why = Some(why.clone());
            let b = Self::bad_at(ed, g[0], g[1]);
            ed.preview(Some(b));
            ed.hint(Some(&sentence(&why)));
            None
        };
        let Some(at) = spot_near(&draft, g[0], g[1]) else {
            return no(
                self,
                ed,
                "a civic place goes along a street of the town or a village: come nearer one"
                    .into(),
            );
        };
        let area = area_of_road(&draft, at.road as usize);
        if area >= 0 && ed.choices().lot.civic_area != area {
            ed.choices().lot.civic_area = area;
        }
        let pick = ed.choices().lot.clone();
        let civic = if area < 0 {
            -1
        } else {
            civic_chosen(&draft, &pick, area)
        };
        if civic < 0 {
            let why = if area < 0 {
                "a civic place goes along a street of the town or a village".to_string()
            } else {
                format!(
                    "{} has every civic place already",
                    draft
                        .open
                        .as_ref()
                        .and_then(|o| o.areas.get(area as usize))
                        .map_or("the town", |a| a.name.as_str())
                )
            };
            return no(self, ed, why);
        }
        let (t, content) = (ed.t(), ed.content());
        let e = add_civic(
            &draft,
            &t,
            &content,
            CivicOp {
                civic: civic as usize,
                road: at.road as usize,
                s: at.s,
                side: at.side,
                seed: self.seed,
            },
        );
        let m = match e {
            Err(why) => return no(self, ed, why),
            Ok(m) => m,
        };
        self.civic_why = None;
        let b = lot_box(&t, m.draft.slots.last().expect("the civic lot"));
        ed.preview(Some(PartialGhosts {
            lots: vec![GhostLot {
                x: b.x,
                z: b.z,
                w: b.w,
                d: b.d,
                tone: GhostLotTone::New,
            }],
            ..Default::default()
        }));
        let size = draft_area_size(&draft, area as f64);
        ed.hint(Some(&format!(
            "Click to put the {} down on {}.",
            civic_label(&CIVIC[civic as usize], size).to_lowercase(),
            draft
                .roads
                .get(at.road as usize)
                .and_then(|r| r.name.as_deref())
                .unwrap_or("this road")
        )));
        Some(Ok(m))
    }

    /// Where the new lot would go under (`x`, `y`): its ghost and line shown; what to put down where, if it fits.
    fn look(&mut self, ed: &mut dyn TownEditor, x: f64, y: f64) -> Option<Placing> {
        self.last = Some((x, y));
        let draft = ed.draft();
        let t = ed.t();
        let Some(g) = ed.ground(x, y) else {
            ed.preview(None);
            ed.hint(None);
            ed.hover(None);
            return None;
        };
        if let Some(over) = lot_at_point(&draft, &t, g[0], g[1]) {
            ed.hover(Some(Picked::Lot(over)));
            ed.preview(None);
            ed.hint(Some(&format!(
                "Drag {} to move it, or click it to see what can be done to it.",
                draft.slots[over].name
            )));
            return None;
        }
        ed.hover(None);
        let pick = ed.choices().lot.clone();
        if pick.group == LotGroup::Civic {
            return self
                .civic_look(ed, g)
                .and_then(|e| e.is_ok().then_some(Placing::Civic(Box::new(e))));
        }
        let Some(choice) = choice_of(&t, &pick) else {
            ed.preview(None);
            ed.hint(None);
            return None;
        };
        let Some(at) = spot_near(&draft, g[0], g[1]) else {
            let b = Self::bad_at(ed, g[0], g[1]);
            ed.preview(Some(b));
            ed.hint(Some("A lot goes along a road: come nearer one."));
            return None;
        };
        match can_place(&draft, &t, at, &LotWhat::New(choice.clone()), self.seed) {
            Err(why) => {
                let b = Self::bad_at(ed, g[0], g[1]);
                ed.preview(Some(b));
                ed.hint(Some(&sentence(&why)));
                None
            }
            Ok(fit) => {
                ed.preview(Some(PartialGhosts {
                    lots: vec![GhostLot {
                        x: fit.x,
                        z: fit.z,
                        w: fit.w,
                        d: fit.d,
                        tone: GhostLotTone::New,
                    }],
                    ..Default::default()
                }));
                ed.hint(Some(&format!(
                    "{}Click to put it down on {}.",
                    fit.about.map(|a| format!("{a} ")).unwrap_or_default(),
                    draft
                        .roads
                        .get(at.road as usize)
                        .and_then(|r| r.name.as_deref())
                        .unwrap_or("this road")
                )));
                Some(Placing::Lot(at, choice))
            }
        }
    }

    /// Where the lot being dragged would go under (`x`, `y`): its place now greyed, the new one blue or red.
    fn drag_to(&mut self, ed: &mut dyn TownEditor, x: f64, y: f64) {
        let Some(drag) = self.drag.as_mut() else {
            return;
        };
        let draft = ed.draft();
        let t = ed.t();
        let s = &draft.slots[drag.slot];
        let g = ed.ground(x, y);
        let at = g.and_then(|g| spot_near(&draft, g[0], g[1]));
        let b = lot_box(&t, s);
        let from = GhostLot {
            x: b.x,
            z: b.z,
            w: b.w,
            d: b.d,
            tone: GhostLotTone::Gone,
        };
        let (Some(g), Some(at)) = (g, at) else {
            drag.at = None;
            drag.why = Some("A lot goes along a road: come nearer one.".into());
            ed.preview(Some(PartialGhosts {
                lots: vec![from],
                ..Default::default()
            }));
            ed.hint(drag.why.as_deref());
            return;
        };
        let fit = can_place(&draft, &t, at, &LotWhat::Slot(drag.slot), 0.0);
        drag.at = Some(at);
        drag.why = fit.as_ref().err().map(|w| sentence(w));
        let to = match &fit {
            Err(_) => GhostLot {
                x: g[0] - b.w / 2.0,
                z: g[1] - b.d / 2.0,
                w: b.w,
                d: b.d,
                tone: GhostLotTone::Bad,
            },
            Ok(f) => GhostLot {
                x: f.x,
                z: f.z,
                w: f.w,
                d: f.d,
                tone: GhostLotTone::New,
            },
        };
        ed.preview(Some(PartialGhosts {
            lots: vec![from, to],
            ..Default::default()
        }));
        let line = drag.why.clone().unwrap_or_else(|| {
            format!(
                "Let go to move {} to {}.",
                s.name,
                draft
                    .roads
                    .get(at.road as usize)
                    .and_then(|r| r.name.as_deref())
                    .unwrap_or("this road")
            )
        });
        ed.hint(Some(&line));
    }
}

impl StageTool for LotTool {
    fn down(&mut self, ed: &mut dyn TownEditor, x: f64, y: f64) -> bool {
        let Some(g) = ed.ground(x, y) else {
            return false;
        };
        if let Some(over) = lot_at_point(&ed.draft(), &ed.t(), g[0], g[1]) {
            self.drag = Some(Drag {
                slot: over,
                x0: x,
                y0: y,
                moved: false,
                at: None,
                why: None,
            });
            return true;
        }
        match self.look(ed, x, y) {
            Some(placing) => {
                // (Homes are put down click after click: the town is built again once the clicks pause.)
                let e = match placing {
                    Placing::Civic(e) => *e,
                    Placing::Lot(at, choice) => {
                        add_lot(&ed.draft(), &ed.t(), &ed.content(), at, &choice, self.seed)
                    }
                };
                if ed.apply(e, true) {
                    self.seed = ed.seed();
                }
                self.look(ed, x, y);
            }
            None if ed.choices().lot.group == LotGroup::Civic => {
                let why = self
                    .civic_why
                    .clone()
                    .unwrap_or_else(|| "nothing to put down".into());
                ed.refuse(&why);
            }
            None => {
                let draft = ed.draft();
                let t = ed.t();
                let pick = ed.choices().lot.clone();
                let choice = choice_of(&t, &pick);
                let at = spot_near(&draft, g[0], g[1]);
                let fit = choice
                    .zip(at)
                    .map(|(c, a)| can_place(&draft, &t, a, &LotWhat::New(c), self.seed));
                let why = match fit {
                    Some(Err(why)) => why,
                    _ if at.is_some() => "nothing to put down".into(),
                    _ => "a lot goes along a road: come nearer one".into(),
                };
                ed.refuse(&why);
            }
        }
        true
    }

    fn move_(&mut self, ed: &mut dyn TownEditor, x: f64, y: f64) {
        let Some(d) = self.drag.as_mut() else { return };
        if !d.moved && (x - d.x0).hypot(y - d.y0) < CLICK {
            return;
        }
        d.moved = true;
        ed.hover(None);
        self.drag_to(ed, x, y);
    }

    fn up(&mut self, ed: &mut dyn TownEditor) {
        let Some(d) = self.drag.take() else { return };
        if !d.moved {
            ed.select(Some(Picked::Lot(d.slot)));
        } else if let (Some(at), None) = (d.at, &d.why) {
            ed.apply(move_lot(&ed.draft(), &ed.t(), d.slot, at), false);
        } else {
            ed.refuse(d.why.as_deref().unwrap_or("it can’t go there"));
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
