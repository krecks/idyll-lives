//! The Select tool (`ui/townedit/selectTool.ts`): a click on a lot (a home, a building of flats, a civic or another named
//! place), a street, a village or the main town picks it, and its card says what can be done to it. What the pointer is
//! over is lit as it goes.

use super::pick::PickWhat;
use super::tools::{StageTool, TownEditor};

pub struct SelectTool;

impl StageTool for SelectTool {
    fn down(&mut self, ed: &mut dyn TownEditor, x: f64, y: f64) -> bool {
        let p = ed.pick(x, y, PickWhat::ALL);
        ed.select(p);
        true
    }
    fn move_(&mut self, _ed: &mut dyn TownEditor, _x: f64, _y: f64) {}
    fn up(&mut self, _ed: &mut dyn TownEditor) {}
    fn hover(&mut self, ed: &mut dyn TownEditor, x: f64, y: f64) {
        let p = ed.pick(x, y, PickWhat::ALL);
        ed.hover(p);
    }
    fn leave(&mut self, ed: &mut dyn TownEditor) {
        ed.hover(None);
    }
    fn cancel(&mut self, _ed: &mut dyn TownEditor) {}
}
