//! The Remove tool (`ui/townedit/removeTool.ts`): a click on a lot or a street removes it (a building of flats with its
//! flats, a place with the flats over it); a street takes with it what stands on it and the roads it leaves joined to
//! nothing (`streets::what_goes`). As the pointer goes over one, what would go is greyed on the town and said under the
//! tools; what may not go (the town's last home, its last park, a street the roads need) is red, with why.

use client_base::render_types::{GhostLotTone, GhostRoadTone};
use client_worldgen::edit::lots::{removal_refused, remove_lots_edit};
use client_worldgen::edit::streets::{Goes, remove_road, what_goes};
use std::collections::BTreeSet;

use super::ghosts::{PartialGhosts, lot_box, lot_ghost, road_ghost};
use super::pick::{PickWhat, Picked};
use super::tools::{StageTool, TownEditor};
use super::words::{flats_line, listed, made_streets_line, sentence, what_goes_line};

const WHAT: PickWhat = PickWhat {
    lots: true,
    roads: true,
    areas: false,
};

/// What removing `p` would do: its ghosts, and a line saying it (or why it may not go: `refused`).
struct Removal {
    ghosts: PartialGhosts,
    line: String,
}

fn removal(
    ed: &dyn TownEditor,
    p: Picked,
    goes: &mut Option<(usize, Result<Goes, String>)>,
) -> Option<Removal> {
    let draft = ed.draft();
    let t = ed.t();
    match p {
        Picked::Lot(slot) => {
            let s = draft.slots.get(slot)?;
            let why = removal_refused(&draft, &BTreeSet::from([slot]));
            let flats = flats_line(s);
            Some(Removal {
                ghosts: PartialGhosts {
                    lots: vec![lot_ghost(
                        &lot_box(&t, s),
                        if why.is_some() {
                            GhostLotTone::Bad
                        } else {
                            GhostLotTone::Gone
                        },
                    )],
                    ..Default::default()
                },
                line: match why {
                    Some(w) => w.to_string(),
                    None => format!(
                        "Removes {}{}.",
                        s.name,
                        flats
                            .map(|f| format!(", and with it {f}"))
                            .unwrap_or_default()
                    ),
                },
            })
        }
        Picked::Road(road) => {
            let r = draft.roads.get(road)?;
            // (`what_goes` for a road of the plan as it stands, kept: the pointer asks again and again.)
            if goes.as_ref().is_none_or(|g| g.0 != road) {
                *goes = Some((road, what_goes(&draft, &t, road as i64)));
            }
            match &goes.as_ref().expect("just made").1 {
                Err(why) => Some(Removal {
                    ghosts: PartialGhosts {
                        roads: vec![road_ghost(r, GhostRoadTone::Bad)],
                        ..Default::default()
                    },
                    line: sentence(why),
                }),
                Ok(g) => {
                    let also = what_goes_line(&draft, g, road);
                    let streets = made_streets_line(&draft, g);
                    Some(Removal {
                        ghosts: PartialGhosts {
                            roads: g
                                .roads
                                .iter()
                                .map(|&i| road_ghost(&draft.roads[i], GhostRoadTone::Bad))
                                .collect(),
                            lots: g
                                .lots
                                .iter()
                                .map(|&i| {
                                    lot_ghost(&lot_box(&t, &draft.slots[i]), GhostLotTone::Gone)
                                })
                                .collect(),
                            ..Default::default()
                        },
                        line: format!(
                            "Removes {}{}.{}",
                            r.name.as_deref().unwrap_or("this road"),
                            if also.is_empty() {
                                String::new()
                            } else {
                                format!(", and with it {}", listed(&also))
                            },
                            streets.map(|s| format!(" {s}")).unwrap_or_default()
                        ),
                    })
                }
            }
        }
        _ => None,
    }
}

#[derive(Default)]
pub struct RemoveTool {
    /// What the pointer was last over, and where (looked at again after an edit).
    last: Option<(f64, f64)>,
    /// The last road asked about (`what_goes`), for the draft it was asked of.
    goes: Option<(usize, Result<Goes, String>)>,
    goes_of: Option<std::sync::Arc<client_worldgen::town_types::NeighbourhoodDraft>>,
}

impl RemoveTool {
    pub fn new() -> Self {
        Self::default()
    }

    fn look(&mut self, ed: &mut dyn TownEditor, x: f64, y: f64) {
        self.last = Some((x, y));
        let draft = ed.draft();
        if self
            .goes_of
            .as_ref()
            .is_none_or(|d| !std::sync::Arc::ptr_eq(d, &draft))
        {
            self.goes = None;
            self.goes_of = Some(draft);
        }
        let p = ed.pick(x, y, WHAT);
        let r = p.and_then(|p| removal(ed, p, &mut self.goes));
        ed.preview(r.as_ref().map(|r| r.ghosts.clone()));
        ed.hint(r.as_ref().map(|r| r.line.as_str()));
    }
}

impl StageTool for RemoveTool {
    fn down(&mut self, ed: &mut dyn TownEditor, x: f64, y: f64) -> bool {
        let Some(p) = ed.pick(x, y, WHAT) else {
            return false;
        };
        let draft = ed.draft();
        match p {
            Picked::Lot(slot) => {
                ed.apply(remove_lots_edit(&draft, &BTreeSet::from([slot])), false);
            }
            Picked::Road(road) => {
                let t = ed.t();
                ed.apply(remove_road(&draft, &t, road as i64), false);
            }
            _ => {}
        }
        self.look(ed, x, y);
        true
    }
    fn move_(&mut self, _ed: &mut dyn TownEditor, _x: f64, _y: f64) {}
    fn up(&mut self, _ed: &mut dyn TownEditor) {}
    fn hover(&mut self, ed: &mut dyn TownEditor, x: f64, y: f64) {
        self.look(ed, x, y);
    }
    fn leave(&mut self, ed: &mut dyn TownEditor) {
        self.last = None;
        ed.preview(None);
        ed.hint(None);
    }
    fn cancel(&mut self, ed: &mut dyn TownEditor) {
        if let Some((x, y)) = self.last {
            self.look(ed, x, y);
        }
    }
}
