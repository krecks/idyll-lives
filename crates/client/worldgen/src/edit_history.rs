//! Undo and redo of drafts: a port of web/src/game/edit/history.ts, web/src/game/edit/edited.ts (W0-042).

use std::sync::Arc;

use crate::town_types::NeighbourhoodDraft;

/// How many edits back undo reaches.
pub const HISTORY_MOST: usize = 50;

/// Step 2's undo and redo: the town's plan drafts as the edits made them (unsettled, with no copy of
/// the land), the last `HISTORY_MOST` kept. Undo and redo give a draft to settle again like any edit;
/// an edit the settle refused is dropped (`revert`). Drafts are shared, compared by identity.
#[derive(Clone)]
pub struct TownHistory {
    /// The town as it was laid (what `reset` goes back to).
    pub base: Arc<NeighbourhoodDraft>,
    drafts: Vec<Arc<NeighbourhoodDraft>>,
    at: usize,
    /// How many edits the first draft kept is from the town as it was laid (more than `HISTORY_MOST` edits drop the oldest).
    dropped: usize,
}

impl TownHistory {
    /// `base`: the town as it was laid (what `reset` goes back to).
    pub fn new(base: Arc<NeighbourhoodDraft>) -> Self {
        TownHistory {
            drafts: vec![base.clone()],
            base,
            at: 0,
            dropped: 0,
        }
    }

    /// The draft as it stands.
    pub fn draft(&self) -> Arc<NeighbourhoodDraft> {
        self.drafts[self.at].clone()
    }

    /// How many edits the draft as it stands is from the town as it was laid (0: none, or all undone).
    pub fn edits(&self) -> usize {
        self.dropped + self.at
    }

    pub fn can_undo(&self) -> bool {
        self.at > 0
    }

    pub fn can_redo(&self) -> bool {
        self.at + 1 < self.drafts.len()
    }

    /// An edit made: `draft` from now on (what could be redone is gone).
    pub fn push(&mut self, draft: Arc<NeighbourhoodDraft>) {
        self.drafts.truncate(self.at + 1);
        self.drafts.push(draft);
        if self.drafts.len() > HISTORY_MOST + 1 {
            self.drafts.remove(0);
            self.dropped += 1;
        }
        self.at = self.drafts.len() - 1;
    }

    /// The draft before the last edit; None if there is none.
    pub fn undo(&mut self) -> Option<Arc<NeighbourhoodDraft>> {
        if !self.can_undo() {
            return None;
        }
        self.at -= 1;
        Some(self.drafts[self.at].clone())
    }

    /// The edit undone last made again; None if there is none.
    pub fn redo(&mut self) -> Option<Arc<NeighbourhoodDraft>> {
        if !self.can_redo() {
            return None;
        }
        self.at += 1;
        Some(self.drafts[self.at].clone())
    }

    /// Back to `draft`, a plan the edits went through, when the settle refused the edit made on it
    /// (`landFollow.ts` `settleEdit`): the edits since are dropped, none to redo (a refused edit
    /// redone would only be refused again). A plan no longer kept (more than `HISTORY_MOST` back, or
    /// dropped by an edit after an undo) is taken on as an edit. The draft as it stands then.
    pub fn revert(&mut self, draft: Arc<NeighbourhoodDraft>) -> Arc<NeighbourhoodDraft> {
        match self.drafts[..=self.at]
            .iter()
            .rposition(|d| Arc::ptr_eq(d, &draft))
        {
            None => self.push(draft),
            Some(at) => {
                self.drafts.truncate(at + 1);
                self.at = at;
            }
        }
        self.draft()
    }

    /// Back to the town as it was laid, every edit dropped (none can be redone).
    pub fn reset(&mut self) -> Arc<NeighbourhoodDraft> {
        self.drafts = vec![self.base.clone()];
        self.at = 0;
        self.dropped = 0;
        self.base.clone()
    }
}

/// What a town edit gives (step 2's tools, `game/edit/`): the town's plan draft with the edit made,
/// and what it cleared out of the way (lots, by their index in the draft it was made on), or why it
/// was refused. An edit is a pure function from draft to draft; the land is settled under the result
/// later (`landFollow.ts` `settleEdit`).
#[derive(Clone, Debug, PartialEq)]
pub enum Edited {
    Made {
        draft: Arc<NeighbourhoodDraft>,
        cleared_lots: Vec<usize>,
        /// An edit that was made but left something the player should know of, as clauses.
        notes: Option<Vec<String>>,
        /// A street drawn says which roads it made (its own pieces, by their index in the draft).
        made: Option<Vec<usize>>,
    },
    Refused(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan(name: &str) -> Arc<NeighbourhoodDraft> {
        let d = NeighbourhoodDraft {
            name: name.to_string(),
            size: None,
            width: 400.0,
            depth: 400.0,
            slots: vec![],
            roads: vec![],
            greens: vec![],
            households: vec![],
            shells: None,
            residents_most: None,
            seed: None,
            world: None,
            open: None,
            diagnostics: None,
        };
        Arc::new(d)
    }

    #[test]
    fn push_undo_redo_revert_reset() {
        let a = plan("a");
        let mut h = TownHistory::new(a.clone());
        assert!(!h.can_undo() && !h.can_redo() && h.edits() == 0);
        let b = plan("b");
        h.push(b.clone());
        assert!(Arc::ptr_eq(&h.draft(), &b) && h.edits() == 1);
        assert!(Arc::ptr_eq(&h.undo().unwrap(), &a));
        assert!(h.undo().is_none() && h.can_redo());
        assert!(Arc::ptr_eq(&h.redo().unwrap(), &b));
        assert!(h.redo().is_none());
        let c = plan("c");
        h.push(c.clone());
        assert!(Arc::ptr_eq(&h.revert(b.clone()), &b) && !h.can_redo());
        assert!(Arc::ptr_eq(&h.reset(), &a) && h.edits() == 0);
    }

    #[test]
    fn keeps_the_last_fifty() {
        let mut h = TownHistory::new(plan("0"));
        for i in 0..60 {
            h.push(plan(&i.to_string()));
        }
        assert_eq!(h.edits(), 60);
        let mut n = 0;
        while h.undo().is_some() {
            n += 1;
        }
        assert_eq!(n, HISTORY_MOST);
    }
}
