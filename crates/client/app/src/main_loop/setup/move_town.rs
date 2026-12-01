//! Step 2's "Move the town" (`CreateLayout.svelte`'s `moveTool`, U-07K): with it in hand the town's box follows the
//! pointer over the land as a ghost, kept on the land; a click lays the layout out again with the town's middle there
//! (the generator's `site`), asked first when the player's streets and zones, or their changes to the built town, would
//! go. The same question (`SetupConfirm`) is asked before another layout and before the town or the villages change.

use super::{NewGame, Step};
use client_base::render_types::{GhostBox, GhostBoxTone, TownGhosts};
use client_game::editor::tools::TownEditor;
use client_logic::new_game::{Change, goes_words, what_goes};
use client_ui::screens::setup::Asked;
use client_web::events::{CTRL, Input, PointerKind};
use client_worldgen::roads::Pt;
use client_worldgen::world::land_size;

/// A choice asked about first, done once the player says yes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pending {
    Move(Pt),
    ProposeAgain,
    Choose(&'static str, usize),
}

/// The tool's state.
#[derive(Default)]
pub struct Mover {
    /// Where the player put the town (its box's middle, m) and the land's key it was put on (`app.site`).
    site: Option<(String, Pt)>,
    /// The choice asked about (`Setup::asked` says it).
    pending: Option<Pending>,
    /// The town's box as a ghost (x, z, w, d: m), while the pointer is over the land.
    pub ghost: Option<[f64; 4]>,
    /// The left button went down on the land with the tool in hand: its release is the tool's too.
    down: bool,
}

/// The main town's box (w, d; m): the one laid, else about a town's.
fn box_of(draft: Option<&client_worldgen::town_types::NeighbourhoodDraft>) -> (f64, f64) {
    draft
        .and_then(|d| d.open.as_ref()?.areas.first())
        .map_or((220.0, 180.0), |a| (a.w, a.d))
}

/// The middle of a box `w` × `d` centred on (`x`, `z`), kept on a land `size` (m) and rounded to the metre.
fn site_at([x, z]: Pt, (w, d): (f64, f64), size: (f64, f64)) -> Pt {
    let clamp = |v: f64, half: f64, size: f64| v.min(size - half).max(half).round();
    [clamp(x, w / 2.0, size.0), clamp(z, d / 2.0, size.1)]
}

impl NewGame {
    /// The site asked of the layout on the land of key `land` (none on another land: `app.site = null`).
    pub(super) fn site_on(&self, land: &str) -> Option<Pt> {
        self.mv
            .site
            .as_ref()
            .filter(|(k, _)| k == land)
            .map(|s| s.1)
    }

    /// The site, for a debug report.
    pub(super) fn site(&self) -> Option<Pt> {
        self.mv.site.as_ref().map(|s| s.1)
    }

    /// The site a debug report had, on its land.
    pub(super) fn set_site(&mut self, site: Option<Pt>) {
        self.mv.site = site
            .zip(self.land.as_ref())
            .map(|(s, (_, k))| (k.clone(), s));
    }

    /// What going on would throw away, asked about first (`whatGoes('propose', …).ask`).
    fn goes(&mut self) -> Vec<client_logic::new_game::Ask> {
        // (The layout editor's edits, as `app.layout.edited` says them: its session's while it is attached, else
        // those kept for this layout.)
        let kept = self.layout.as_ref().is_some_and(|l| {
            self.te
                .kept
                .layout
                .as_ref()
                .is_some_and(|k| k.0 == l.key && k.1.edits() > 0)
        });
        let live = self.ui.step == Step::Streets
            && self.with_editor(|ed, _| ed.edits() > 0).unwrap_or(false);
        let layout_edited = kept || live;
        what_goes(Change::Propose, layout_edited, self.te.kept.world_edited).ask
    }

    /// `go` done now, or asked first (`text`, its yes `yes`) when it would throw the player's work away (`unlessEdited`).
    pub(super) fn unless_edited(&mut self, text: &str, yes: &str, go: Pending, now: f64) {
        let ask = self.goes();
        if ask.is_empty() {
            return self.go(go, now);
        }
        self.ui.asked = Some(Asked {
            text: format!("{text}: {} go.", goes_words(&ask)),
            yes: yes.into(),
            no: "Keep my layout".into(),
        });
        self.mv.pending = Some(go);
    }

    /// The question answered.
    pub(super) fn answer(&mut self, yes: bool, now: f64) {
        self.ui.asked = None;
        if let Some(go) = self.mv.pending.take().filter(|_| yes) {
            self.go(go, now);
        }
    }

    fn go(&mut self, go: Pending, now: f64) {
        match go {
            Pending::Move(site) => {
                if let Some((_, key)) = &self.land {
                    self.mv.site = Some((key.clone(), site));
                }
                self.put_down();
                self.propose();
            }
            Pending::ProposeAgain => {
                self.code.town_seed = Some(super::roll());
                self.propose();
            }
            Pending::Choose(key, i) => self.choose(key, i, now),
        }
    }

    /// A step-2 option changed (the town or the villages): asked first as the TS's `setOption`, unless it is the one
    /// chosen already.
    pub(super) fn choose_town(&mut self, key: &'static str, i: usize, now: f64) {
        if self.ui.town.iter().any(|c| c.key == key && c.chosen == i) {
            return;
        }
        let label = if key == "town" { "town" } else { "villages" };
        self.unless_edited(
            &format!("Changing the {label} lays out the streets again"),
            &format!("Change the {label}"),
            Pending::Choose(key, i),
            now,
        );
    }

    /// "Move the town" taken up (the editor's tool put down) or put down.
    pub(super) fn toggle_move(&mut self) {
        let on = !self.ui.moving;
        self.put_down();
        if on {
            self.ui.moving = true;
            self.with_editor(|ed, _| {
                ed.take(None);
                ed.select(None);
            });
        }
    }

    /// "Move the town" put down, its ghost gone.
    pub(super) fn put_down(&mut self) {
        self.ui.moving = false;
        self.mv.down = false;
        self.ghost(None);
    }

    /// The town's box as a ghost on the land stage (None: none).
    fn ghost(&mut self, at: Option<[f64; 4]>) {
        if self.mv.ghost == at {
            return;
        }
        self.mv.ghost = at;
        let ghosts = at.map(|[x, z, w, d]| TownGhosts {
            boxes: vec![GhostBox {
                x,
                z,
                w,
                d,
                tone: GhostBoxTone::Outline,
            }],
            roads: Vec::new(),
            lots: Vec::new(),
        });
        self.land_stage.view.set_ghosts(ghosts);
    }

    /// The site the town's box would go to with the pointer at canvas point (`x`, `y`) (None: not over the land).
    fn site_under(&self, x: f64, y: f64) -> Option<Pt> {
        let p = self.land_stage.pick(x, y)?;
        let size = self.land.as_ref().map_or_else(
            || {
                let s = land_size(self.code.size);
                (s, s)
            },
            |(d, _)| (d.width, d.depth),
        );
        let draft = self.layout.as_ref().map(|l| &l.draft);
        Some(site_at([p[0], p[2]], box_of(draft), size))
    }

    /// Input to step 2's stage while "Move the town" is in hand (`moveTool`): the box's ghost under the pointer, a
    /// click on the land moves the town there, Escape puts it down; the rest is the camera's. None: the tool is not in
    /// hand (the editor's tools have the input).
    pub(super) fn move_input(&mut self, event: &Input, now: f64) -> Option<bool> {
        if self.ui.step != Step::Streets || !self.ui.moving {
            return None;
        }
        let shown = (self.ui.moving, self.ui.asked.is_some());
        let took = self.move_event(event, now);
        // (The panel says what changed: the tool put down, the question asked.)
        if (self.ui.moving, self.ui.asked.is_some()) != shown {
            self.fill();
        }
        Some(took)
    }

    fn move_event(&mut self, event: &Input, now: f64) -> bool {
        match *event {
            Input::Key {
                down: true,
                ref key,
                editable: false,
                ..
            } if key == "Escape" => {
                self.put_down();
                true
            }
            Input::Pointer {
                kind: PointerKind::Down,
                x,
                y,
                button: 0,
                mods,
                ..
            } if mods & CTRL == 0 && self.ui.asked.is_none() => match self.site_under(x, y) {
                Some(site) => {
                    self.mv.down = true;
                    self.unless_edited(
                        "Moving the town lays out the streets again",
                        "Move the town",
                        Pending::Move(site),
                        now,
                    );
                    true
                }
                None => self.land_stage.event(event),
            },
            Input::Pointer {
                kind: PointerKind::Up | PointerKind::Cancel,
                ..
            } if std::mem::take(&mut self.mv.down) => true,
            Input::Pointer {
                kind: PointerKind::Move,
                x,
                y,
                ..
            } => {
                if !self.land_stage.event(event) {
                    let draft = self.layout.as_ref().map(|l| &l.draft);
                    let (w, d) = box_of(draft);
                    let at = self
                        .site_under(x, y)
                        .map(|[sx, sz]| [sx - w / 2.0, sz - d / 2.0, w, d]);
                    self.ghost(at);
                }
                true
            }
            Input::Pointer {
                kind: PointerKind::Leave,
                ..
            } => {
                self.ghost(None);
                self.land_stage.event(event)
            }
            _ => self.land_stage.event(event),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_box_is_kept_on_the_land() {
        let size = (1000.0, 800.0);
        assert_eq!(
            site_at([500.4, 400.6], (220.0, 180.0), size),
            [500.0, 401.0]
        );
        // (Past the land's corner: the box's edge on the land's edge.)
        assert_eq!(
            site_at([-50.0, 900.0], (220.0, 180.0), size),
            [110.0, 710.0]
        );
        assert_eq!(box_of(None), (220.0, 180.0));
    }
}
