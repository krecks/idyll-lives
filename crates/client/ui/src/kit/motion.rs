//! Motion (RUST-PLAN.md 4.2 "Animation"): only opacity and place move, never a layout.
//!
//! - A value that follows its target (`Build::tween`): a switch's knob, a hover's tint. The screen is built again
//!   each frame while one moves.
//! - An element's coming and going (`El::enter`, `El::exit`): its opacity and its shift run from or to a `Move`
//!   without a build; a leaving element stays in the tree, out of the pointer's and the mirror's reach, until its
//!   run ends.
//! - Loops (`layout::Motion`: a spinner, a sweep, a pulse) are read off the clock when the tree is placed.
//!
//! With reduced motion every transition ends at once (loops stay: a spinner that stands still reads as stuck).

use super::el::Move;
use super::theme::ease;
use super::{Id, Ui};
use crate::layout::sense;
use crate::layout::taffy::NodeId;

/// A value on its way.
pub(crate) struct Tween {
    /// The element it belongs to (it goes with it).
    pub owner: Id,
    from: f32,
    to: f32,
    start: f64,
    ms: f32,
}

/// An element's opacity and shift on their way.
pub(crate) struct Run {
    pub node: NodeId,
    pub id: Id,
    from: (f32, [f32; 2]),
    to: (f32, [f32; 2]),
    start: f64,
    ms: f32,
    /// The element leaves the tree at the end.
    remove: bool,
}

impl Ui {
    /// The value `id` (of element `owner`) following `target` over `ms`: where it is now, and whether it still
    /// moves.
    pub(crate) fn tween(&mut self, owner: Id, id: Id, target: f32, ms: f32) -> (f32, bool) {
        let now = self.now;
        if self.reduced_motion || ms <= 0.0 {
            self.tweens.remove(&id);
            return (target, false);
        }
        let tween = self.tweens.entry(id).or_insert(Tween {
            owner,
            from: target,
            to: target,
            start: now,
            ms,
        });
        let at = |t: &Tween| {
            let along = ((now - t.start) / f64::from(t.ms)) as f32;
            (t.from + (t.to - t.from) * ease(along), along < 1.0)
        };
        if tween.to != target {
            // (A new target: from where the value is now.)
            *tween = Tween {
                owner,
                from: at(tween).0,
                to: target,
                start: now,
                ms,
            };
        }
        at(tween)
    }

    fn run(&mut self, node: NodeId, id: Id, to: (f32, [f32; 2]), over: Move, remove: bool) {
        self.runs.retain(|r| r.id != id);
        let element = self.tree.element(node);
        self.runs.push(Run {
            node,
            id,
            from: (element.opacity, element.shift),
            to,
            start: self.now + f64::from(over.delay),
            ms: over.ms.max(1.0),
            remove,
        });
    }

    /// The element comes: from `from` (a new one) or from where it is (one that was leaving) to its place, at
    /// `opacity` (its own: a disabled entry's is less than 1).
    pub(crate) fn come(&mut self, node: NodeId, id: Id, from: Move, opacity: f32) {
        if self.reduced_motion {
            let element = self.tree.element_mut(node);
            (element.opacity, element.shift) = (opacity, [0.0; 2]);
            self.runs.retain(|r| r.id != id);
            return;
        }
        if !self.runs.iter().any(|r| r.id == id) {
            let element = self.tree.element_mut(node);
            (element.opacity, element.shift) = (from.opacity, from.shift);
        }
        self.run(node, id, (opacity, [0.0; 2]), from, false);
        self.replace = true;
    }

    /// The element goes: to `to`, then out of the tree. Until then nothing of it takes the pointer and the
    /// mirror does not show it.
    pub(crate) fn go(&mut self, node: NodeId, id: Id, to: Move) {
        if let Some(kept) = self.kept.get_mut(&id) {
            kept.leaving = true;
        }
        let element = self.tree.element_mut(node);
        element.sense |= sense::THROUGH;
        self.strip(node);
        self.run(node, id, (to.opacity, to.shift), to, true);
        self.replace = true;
    }

    /// The branch's mirror sides taken away (it is leaving).
    fn strip(&mut self, node: NodeId) {
        self.tree.element_mut(node).access = None;
        for child in self.tree.children(node) {
            self.strip(child);
        }
    }

    /// The runs a frame further: opacities and shifts set, ended runs taken out, leavers removed.
    pub(crate) fn step(&mut self) {
        if self.runs.is_empty() {
            return;
        }
        let now = self.now;
        let mut ended = Vec::new();
        for run in &self.runs {
            let along = ((now - run.start) / f64::from(run.ms)) as f32;
            let t = ease(along);
            let element = self.tree.element_mut(run.node);
            element.opacity = run.from.0 + (run.to.0 - run.from.0) * t;
            element.shift = [0, 1].map(|i| run.from.1[i] + (run.to.1[i] - run.from.1[i]) * t);
            if along >= 1.0 {
                ended.push((run.id, run.node, run.remove));
            }
        }
        self.replace = true;
        self.runs
            .retain(|r| !ended.iter().any(|(id, ..)| *id == r.id));
        for (_, node, remove) in ended {
            if remove {
                self.drop_node(node);
            }
        }
    }
}
