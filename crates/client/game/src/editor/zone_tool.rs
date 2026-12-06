//! The zone brush (step 2; `ui/townedit/zoneTool.ts`): paints what the land is to be used for (`uses`) with the card's
//! use, or erases it (`ZoneChoice`). A drag is one stroke: its dabs are painted over the town as the pointer goes (the
//! overlay shows the stroke before it is taken), and the stroke is one edit, one step of undo, taken when the button is
//! let go. The brush's ring follows the pointer in the use's colour.
//!
//! Zones never go on the water, its shore, a road or off the world (`edit::uses::paint_uses`); with "Beside streets only"
//! the brush paints only near a road. Painting needs no land settled under it (`needs_settle`): the session shows the
//! town as it is with the new zones.

use std::sync::Arc;

use client_base::render_types::{LandCursor, LandCursorTone};
use client_worldgen::roads::Pt;
use client_worldgen::town_types::NeighbourhoodDraft;
use client_worldgen::uses::use_label;

use super::layout_api::{BESIDE_STREETS, UseStamp, paint_uses};
use super::tools::{StageTool, TownEditor, ZONE_SIZES};

/// The ring's inner edge as a share of its radius (the brush paints its whole disc: the band only reads as a ring).
const INNER: f64 = 0.82;
/// Dabs along a drag at most this share of the brush's radius apart, so a quick drag leaves no gaps.
const SPACING: f64 = 0.4;

/// The stroke under way: the plan it is painted on, its dabs, and the plan with it painted so far.
struct Stroke {
    base: Arc<NeighbourhoodDraft>,
    stamps: Vec<UseStamp>,
    painted: Arc<NeighbourhoodDraft>,
}

#[derive(Default)]
pub struct ZoneTool {
    stroke: Option<Stroke>,
}

impl ZoneTool {
    pub fn new() -> Self {
        Self::default()
    }

    fn radius(ed: &mut dyn TownEditor) -> f64 {
        ed.choices().zone.size / 2.0
    }

    /// Erasing goes anywhere; painting with "Beside streets only" only within reach of a road.
    fn beside(ed: &mut dyn TownEditor) -> Option<f64> {
        let z = ed.choices().zone;
        (z.kind.is_some() && z.beside).then_some(BESIDE_STREETS)
    }

    /// The brush's ring at ground point `g` (none: off the land).
    fn ring(ed: &mut dyn TownEditor, g: Option<Pt>) {
        let radius = Self::radius(ed);
        let kind = ed.choices().zone.kind;
        ed.brush(g.map(|[x, z]| LandCursor {
            x,
            z,
            radius,
            inner: radius * INNER,
            tone: kind.map_or(LandCursorTone::Erase, LandCursorTone::Use),
        }));
    }

    fn say(ed: &mut dyn TownEditor) {
        let z = ed.choices().zone;
        let what = match z.kind {
            Some(k) => format!("paint {}", use_label(k)),
            None => "erase zones".into(),
        };
        ed.hint(Some(&format!(
            "Drag to {what}{}. One stroke is one undo.",
            if z.kind.is_some() && z.beside {
                " beside the streets"
            } else {
                ""
            }
        )));
    }

    /// A dab at `g`, painted on the stroke so far as the line on from the last (`paint_uses` paints along it): shown on
    /// the overlay.
    fn dab(&mut self, ed: &mut dyn TownEditor, g: Pt) {
        let radius = Self::radius(ed);
        let (size, kind) = {
            let z = ed.choices().zone;
            (z.size, z.kind)
        };
        let beside = Self::beside(ed);
        let Some(s) = self.stroke.as_mut() else {
            return;
        };
        let last = s.stamps.last().copied();
        if let Some(l) = last
            && (g[0] - l.x).hypot(g[1] - l.z) < 1.0f64.max(radius * SPACING)
        {
            return;
        }
        let stamp = UseStamp {
            x: g[0],
            z: g[1],
            size,
        };
        s.stamps.push(stamp);
        let line: Vec<UseStamp> = match last {
            Some(l) => vec![l, stamp],
            None => vec![stamp],
        };
        // (A dab that changes nothing is refused: the stroke goes on.)
        if let Ok(made) = paint_uses(&s.painted, &line, kind, beside) {
            s.painted = Arc::new(made.draft);
            ed.show_uses(Some(s.painted.clone()));
        }
    }
}

impl StageTool for ZoneTool {
    fn down(&mut self, ed: &mut dyn TownEditor, x: f64, y: f64) -> bool {
        let Some(g) = ed.ground(x, y) else {
            return false;
        };
        let base = ed.draft();
        self.stroke = Some(Stroke {
            base: base.clone(),
            stamps: Vec::new(),
            painted: base,
        });
        self.dab(ed, g);
        Self::ring(ed, Some(g));
        true
    }

    fn move_(&mut self, ed: &mut dyn TownEditor, x: f64, y: f64) {
        let g = ed.ground(x, y);
        Self::ring(ed, g);
        if let Some(g) = g {
            self.dab(ed, g);
        }
    }

    fn up(&mut self, ed: &mut dyn TownEditor) {
        let Some(s) = self.stroke.take() else { return };
        let (kind, beside) = (ed.choices().zone.kind, Self::beside(ed));
        // (The stroke as one edit: every dab painted on the plan it began on, as one line.)
        let made = if !Arc::ptr_eq(&s.painted, &s.base) {
            paint_uses(&s.base, &s.stamps, kind, beside).ok()
        } else {
            None
        };
        if let Some(m) = made
            && Arc::ptr_eq(&ed.draft(), &s.base)
        {
            ed.apply(Ok(m), false);
        }
        ed.show_uses(None);
    }

    fn hover(&mut self, ed: &mut dyn TownEditor, x: f64, y: f64) {
        let g = ed.ground(x, y);
        Self::ring(ed, g);
        if g.is_some() {
            Self::say(ed);
        } else {
            ed.hint(None);
        }
    }

    fn leave(&mut self, ed: &mut dyn TownEditor) {
        Self::ring(ed, None);
        ed.hint(None);
    }

    fn cancel(&mut self, ed: &mut dyn TownEditor) {
        self.stroke = None;
        Self::ring(ed, None);
        ed.show_uses(None);
        ed.hint(None);
    }

    fn key(&mut self, ed: &mut dyn TownEditor, key: &str) -> bool {
        // ([ and ] step the brush's size down and up.)
        if key != "[" && key != "]" {
            return false;
        }
        let size = ed.choices().zone.size;
        let at = ZONE_SIZES
            .iter()
            .position(|s| *s == size)
            .map_or(-1, |i| i as i64)
            + if key == "]" { 1 } else { -1 };
        ed.choices().zone.size = ZONE_SIZES[at.clamp(0, ZONE_SIZES.len() as i64 - 1) as usize];
        true
    }
}
