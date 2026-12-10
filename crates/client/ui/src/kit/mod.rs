//! The kit: what every screen is made of.
//!
//! - `Ui`: the interface's state between frames: the kept tree, the text, the atlas, the quads, the mirror, where
//!   the pointer and the focus are, what moves. `Ui::frame` is a frame of it: the screen is built when something
//!   happened (`build`), laid out, placed, painted into the list, and the mirror's changes are handed back. A
//!   still interface does none of it.
//! - `Build`, `El`, `Response` (`build`, `el`): how a screen says what is on it and hears what happened.
//! - `input`: the pointer, the wheel and the keys, and what the mirror's elements report: hover, press and
//!   capture, drags, the focus, popups closed from outside.
//! - `motion`: transitions on opacity and place, values that follow a target, all off with reduced motion.
//! - `widgets`, `overlay`, `scroll`: the widgets, each a method of `Build`: buttons, menu entries, switches, check
//!   boxes, segmented and tab rows, sliders, text fields, selects, meters, the busy line, badges; dialogs,
//!   confirmations, popups, menus, tooltips, toasts; scroll areas, virtual lists, lists reordered by dragging.
//! - `path`: drawings from SVG path data (icons as tinted masks, a map as an image).
//! - `theme`: the colours, radii, shadows, times and type.
//!
//! Lengths are interface pixels: CSS pixels divided by the interface's scale (`Ui::set_scale`, 0.5 to 2).

mod build;
pub mod el;
pub mod ghost;
mod input;
mod motion;
mod overlay;
pub mod path;
mod scroll;
pub mod theme;
pub mod widgets;

pub use build::{Build, Response, id_under};
pub use el::{El, Move, key};
pub use input::Pointer;
pub use overlay::Side;
pub use widgets::{Button, Field, MenuItem, Tone, Typed};

use crate::a11y::{Kind, Mirror, Op};
use crate::layout::taffy::prelude::*;
use crate::layout::taffy::{NodeId, Style};
use crate::layout::{Element, Label, Look, Tree, mirror_id, sense};
use crate::paint::{self, Atlas, List, Scene, rgb};
use crate::text::{self, Flow, Text};
use path::Drawings;
use std::collections::HashMap;

/// An element's key through the whole tree (its own key under its parent's).
pub type Id = u64;

/// New glyphs a frame may rasterise (25 µs each before the browser has optimised the code, 2.4 ms then; a third
/// of that later); a panel's other new glyphs come the frames after.
const GLYPHS_A_FRAME: u32 = 96;
/// A tooltip shows after the pointer rested this long (ms).
const TIP_MS: f64 = 500.0;
/// Loops (a spinner, a sweep) are drawn at most this often (ms): 60 Hz.
const LOOP_MS: f64 = 1000.0 / 61.0;

/// The canvas as the page shows it: CSS pixels and device pixels a CSS pixel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Canvas {
    pub width: f32,
    pub height: f32,
    pub ratio: f32,
}

/// What a frame of the interface gives back.
#[derive(Debug, Default)]
pub struct Out {
    /// The mirror's changes, for the shell.
    pub ops: Vec<Op>,
    /// The quads changed: pass 14 is to be drawn again.
    pub changed: bool,
    /// Another frame is wanted without waiting for an input (a transition, a loop, the mirror's tick).
    pub more: bool,
}

/// A held pointer.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Press {
    pub id: Id,
    /// Where it went down (interface pixels).
    pub at: [f32; 2],
    /// It went 6 pixels from there: a drag.
    pub moved: bool,
    pub button: i8,
}

/// Where a popup sits (`overlay`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Popup {
    pub anchor: [f32; 4],
    pub side: Side,
    /// The element that opens and closes it: a press there is not a press outside.
    pub toggle: Option<Id>,
    /// A dialog: what is outside it is out of reach.
    pub modal: bool,
}

/// What is kept of an element between builds.
pub(crate) struct Kept {
    pub node: NodeId,
    /// The build it was last said in.
    pub seen: u32,
    /// A memo panel's generation.
    pub memo: Option<u64>,
    pub stale: bool,
    pub portals: Vec<NodeId>,
    /// On its way out (its exit transition runs).
    pub leaving: bool,
    pub exit: Option<Move>,
    pub tip: Option<String>,
    pub popup: Option<Popup>,
    /// A dialog's: where the focus was when it opened.
    pub restore: Option<Id>,
    /// A virtual list: other rows are built when it scrolls.
    pub rows: bool,
    /// A widget's own open state (a select's list).
    pub open: bool,
    // What happened since the last build.
    pub clicks: u8,
    pub double: bool,
    pub secondary: bool,
    pub dropped: Option<[f32; 2]>,
    /// The keys pressed since (in order: several can come within a frame).
    pub keys: Vec<String>,
    pub value: Option<String>,
    pub submitted: bool,
    pub cancelled: bool,
    pub dismissed: bool,
}

impl Kept {
    fn new(node: NodeId, seen: u32) -> Kept {
        Kept {
            node,
            seen,
            memo: None,
            stale: false,
            portals: Vec::new(),
            leaving: false,
            exit: None,
            tip: None,
            popup: None,
            restore: None,
            rows: false,
            open: false,
            clicks: 0,
            double: false,
            secondary: false,
            dropped: None,
            keys: Vec::new(),
            value: None,
            submitted: false,
            cancelled: false,
            dismissed: false,
        }
    }
}

/// The interface between frames.
pub struct Ui {
    pub text: Text,
    pub tree: Tree,
    pub drawings: Drawings,
    pub list: List,
    pub atlas: Atlas,
    pub mirror: Mirror,
    pub(crate) kept: HashMap<Id, Kept>,
    /// The root's three layers: the screen, the overlay (dialogs, popups) and the tooltip.
    base: NodeId,
    overlay: NodeId,
    tips: NodeId,
    pub(crate) serial: u32,
    /// The clock of the frame (ms).
    pub(crate) now: f64,
    /// The canvas in interface pixels; device pixels an interface pixel; interface pixels a CSS pixel's worth.
    pub(crate) size: [f32; 2],
    device: f32,
    scale: f32,
    pub(crate) reduced_motion: bool,
    // The pointer and the focus.
    pub(crate) pointer: [f32; 2],
    pub(crate) hover: Option<Id>,
    hover_since: f64,
    tip_shown: bool,
    pub(crate) press: Option<Press>,
    /// A press that began on the scene (a popup closes when it ends without a drag).
    world_press: Option<[f32; 2]>,
    /// A scroll bar held: the area, its axis (0 horizontal, 1 vertical), the pointer's and the scroll's place when it went down.
    bar_drag: Option<(Id, usize, f32, f32)>,
    /// The scroll areas scrolled lately (element id, when): their bars show (`paint::BAR_SHOWN`).
    pub(crate) scrolled: Vec<(u64, f64)>,
    pub(crate) focus: Option<Id>,
    /// The focus shows: it came by the keyboard.
    pub(crate) keyboard: bool,
    composing: bool,
    // What the next frame has to do.
    /// The screen is to be built.
    dirty: bool,
    dirty_next: bool,
    pub(crate) relayout: bool,
    /// Places changed without a layout (a scroll, a transition).
    pub(crate) replace: bool,
    pub(crate) repaint: bool,
    /// The mirror's nodes may have changed, or some wait for their tick.
    mirror_due: bool,
    /// Glass is drawn with its blur (off: the `noglass` switch).
    glass: bool,
    /// A response was taken in this build: its handler may have changed what the screen shows.
    pub(crate) acted: bool,
    /// A value of this build is on its way to its target.
    pub(crate) animating: bool,
    loop_at: f64,
    pub(crate) tweens: HashMap<Id, motion::Tween>,
    pub(crate) runs: Vec<motion::Run>,
    /// Containers asked for their breakpoints: the breaks and where the element stood.
    pub(crate) queries: HashMap<Id, (Vec<f32>, usize)>,
    /// The last frame's work (ms): build, layout, paint; for the F3 overlay and the measures.
    pub work: [f64; 3],
    /// Builds, layouts and paints so far.
    pub counts: [u64; 3],
}

impl Ui {
    /// An empty interface set in `text`'s face.
    pub fn new(text: Text) -> Ui {
        let mut tree = Tree::new(Style::default());
        let layer = || Style {
            position: Position::Absolute,
            inset: Rect::length(0.0),
            ..Style::default()
        };
        let through = || Element {
            sense: sense::THROUGH,
            ..Element::default()
        };
        let base = tree.add(tree.root(), layer(), Element::default());
        let overlay = tree.add(tree.root(), layer(), Element::default());
        let tips = tree.add(tree.root(), layer(), through());
        // The kit's own drawings (24 units, lines of 2 as the icons').
        let mut drawings = Drawings::default();
        for (name, d) in [
            ("kit.check", "M5 12.5l4.5 4.5L19 7.5"),
            ("kit.chevron", "M6 9l6 6 6-6"),
            ("kit.arrow", "M5 12h14M13 6l6 6-6 6"),
            ("kit.close", "M6 6l12 12M18 6L6 18"),
            (
                "kit.grip",
                "M9 6h.01M15 6h.01M9 12h.01M15 12h.01M9 18h.01M15 18h.01",
            ),
        ] {
            let mut drawing = path::Drawing::new([0.0, 0.0, 24.0, 24.0]);
            drawing.stroke(
                d,
                [0.0, 0.0, 0.0, 1.0],
                if name == "kit.grip" { 2.6 } else { 2.0 },
            );
            drawings.name(name, drawing);
        }
        Ui {
            text,
            tree,
            drawings,
            list: List::default(),
            atlas: Atlas::default(),
            mirror: Mirror::default(),
            kept: HashMap::new(),
            base,
            overlay,
            tips,
            serial: 0,
            now: 0.0,
            size: [0.0; 2],
            device: 1.0,
            scale: 1.0,
            reduced_motion: false,
            pointer: [-1.0; 2],
            hover: None,
            hover_since: 0.0,
            tip_shown: false,
            press: None,
            world_press: None,
            bar_drag: None,
            scrolled: Vec::new(),
            focus: None,
            keyboard: false,
            composing: false,
            dirty: true,
            dirty_next: false,
            relayout: false,
            replace: false,
            repaint: false,
            mirror_due: true,
            glass: true,
            acted: false,
            animating: false,
            loop_at: 0.0,
            tweens: HashMap::new(),
            runs: Vec::new(),
            queries: HashMap::new(),
            work: [0.0; 3],
            counts: [0; 3],
        }
    }

    /// What the screen shows changed (the game's state, a setting): it is built again next frame.
    pub fn invalidate(&mut self) {
        self.dirty = true;
    }

    /// The interface's scale (the Interface setting, 0.5 to 2): CSS pixels an interface pixel.
    pub fn set_scale(&mut self, scale: f32) {
        self.scale = scale.clamp(0.5, 2.0);
    }

    pub fn scale(&self) -> f32 {
        self.scale
    }

    /// Glass with its blur, or (the `noglass` switch) as its tint alone over the picture.
    pub fn set_glass(&mut self, on: bool) {
        self.repaint |= self.glass != on;
        self.glass = on;
    }

    /// Reduced motion (the setting, or the system's): transitions end at once.
    pub fn set_reduced_motion(&mut self, on: bool) {
        self.reduced_motion = on;
    }

    /// Whether a text field of the interface has the focus (the shell then prevents no key's default).
    pub fn text_focused(&self) -> bool {
        self.focus
            .and_then(|id| self.kept.get(&id))
            .and_then(|k| self.tree.element(k.node).access.as_ref())
            .is_some_and(|a| matches!(a.kind, Kind::Text { .. }))
    }

    /// Whether the tooltip is up.
    pub fn tip_shown(&self) -> bool {
        self.tip_shown
    }

    /// Whether a composition (an IME's) is under way in a text field.
    pub fn composing(&self) -> bool {
        self.composing
    }

    /// Whether a dialog is open (the game's keys rest behind it).
    pub fn modal(&self) -> bool {
        self.tree.children(self.overlay).iter().any(|n| {
            self.kept
                .get(&self.tree.element(*n).id)
                .is_some_and(|k| k.popup.is_some_and(|p| p.modal) && !k.leaving)
        })
    }

    /// Where the last layout put element `id` (interface pixels).
    pub fn rect(&self, id: Id) -> Option<[f32; 4]> {
        self.tree.rect(self.kept.get(&id)?.node)
    }

    /// The element whose mirror id is `id`.
    pub(crate) fn by_mirror(&self, id: u32) -> Option<Id> {
        self.kept.keys().copied().find(|k| mirror_id(*k) == id)
    }

    /// The keyboard's focus goes to element `id` (None: to none), in the browser too.
    pub fn focus_on(&mut self, id: Option<Id>) {
        if self.focus == id {
            return;
        }
        self.touch(self.focus);
        self.touch(id);
        self.focus = id;
        self.mirror.focus(id.map_or(0, mirror_id));
        self.mirror_due = true;
        if let Some(id) = id {
            self.show(id);
        }
    }

    /// Something happened on element `id`: the screen is built again, and the memo panels round the element
    /// with it.
    pub(crate) fn touch(&mut self, id: Option<Id>) {
        let Some(kept) = id.and_then(|id| self.kept.get(&id)) else {
            return;
        };
        self.dirty = true;
        let mut node = Some(kept.node);
        while let Some(at) = node {
            let id = self.tree.element(at).id;
            if let Some(kept) = self.kept.get_mut(&id)
                && kept.memo.is_some()
            {
                kept.stale = true;
            }
            node = self.tree.parent(at);
        }
    }

    /// `parent`'s children are `kids` from now on: what is no longer among them leaves the tree, at once or when
    /// its exit transition ends.
    pub(crate) fn set_kids(&mut self, parent: NodeId, mut kids: Vec<NodeId>) {
        let old = self.tree.children(parent);
        if old == kids {
            return;
        }
        for (at, child) in old.iter().enumerate() {
            if kids.contains(child) {
                continue;
            }
            let id = self.tree.element(*child).id;
            let (leaving, exit) = self
                .kept
                .get(&id)
                .map_or((false, None), |k| (k.leaving, k.exit));
            match exit.filter(|_| !self.reduced_motion) {
                Some(to) => {
                    if !leaving {
                        self.go(*child, id, to);
                    }
                    kids.insert(at.min(kids.len()), *child);
                }
                None => self.drop_node(*child),
            }
        }
        self.tree.set_children(parent, &kids);
        self.relayout = true;
    }

    /// The node and what is under it leave the tree and the kept state.
    pub(crate) fn drop_node(&mut self, node: NodeId) {
        let mut gone = Vec::new();
        self.tree.remove(node, &mut |id| gone.push(id));
        let mut restore = None;
        for id in gone {
            if let Some(kept) = self.kept.remove(&id) {
                restore = restore.or(kept.restore);
            }
            self.queries.remove(&id);
            if self.focus == Some(id) {
                self.focus = None;
            }
            if self.hover == Some(id) {
                self.hover = None;
            }
            if self.press.is_some_and(|p| p.id == id) {
                self.press = None;
            }
        }
        let kept = &self.kept;
        self.tweens.retain(|_, t| kept.contains_key(&t.owner));
        self.runs.retain(|r| kept.contains_key(&r.id));
        self.relayout = true;
        // (A dialog went: the focus goes back to where it was.)
        if let Some(id) = restore.filter(|id| self.kept.contains_key(id)) {
            self.focus_on(Some(id));
        }
    }

    /// The screen built once.
    fn build(&mut self, screen: &mut dyn FnMut(&mut Build)) {
        self.dirty = false;
        self.acted = false;
        self.serial += 1;
        let (base, overlay) = (self.base, self.overlay);
        let mut b = Build {
            ui: self,
            stack: vec![build::Open::new(base, 0)],
            overlay: Vec::new(),
        };
        screen(&mut b);
        let root = b.stack.pop().expect("the root");
        debug_assert!(b.stack.is_empty(), "an element was left open");
        let over = b.overlay;
        self.set_kids(base, root.kids);
        self.set_kids(overlay, over);
        self.dirty |= self.acted;
        self.mirror_due = true;
        self.counts[0] += 1;
    }

    /// The tree laid out and placed; then what depends on the layout: popups by their anchors, scrolls inside
    /// their limits, containers across their breakpoints.
    fn lay_out(&mut self) {
        let [width, height] = self.size;
        self.tree.layout(&mut self.text, width, height, self.now);
        if self.place_popups() {
            self.tree.layout(&mut self.text, width, height, self.now);
        }
        if self.clamp_scrolls() {
            self.tree.place(self.now);
        }
        let mut crossed = Vec::new();
        for (id, (breaks, at)) in &self.queries {
            let width = self.rect(*id).map(|r| r[2]);
            if width.is_some_and(|w| breaks.iter().filter(|b| w >= **b).count() != *at) {
                crossed.push(*id);
            }
        }
        for id in crossed {
            self.touch(Some(id));
        }
        self.relayout = false;
        self.replace = false;
        self.repaint = true;
        self.mirror_due = true;
        self.counts[1] += 1;
    }

    /// A frame of the interface at `now` (ms) on `canvas`: `screen` builds it when something happened. `clock`
    /// reads a clock in ms for the work's times (the browser's `performance.now`).
    pub fn frame(
        &mut self,
        now: f64,
        canvas: Canvas,
        clock: fn() -> f64,
        screen: &mut dyn FnMut(&mut Build),
    ) -> Out {
        self.now = now;
        let size = [canvas.width / self.scale, canvas.height / self.scale];
        let device = canvas.ratio * self.scale;
        if (size, device) != (self.size, self.device) {
            (self.size, self.device) = (size, device);
            self.dirty = true;
            self.relayout = true;
        }
        if size[0] <= 0.0 || size[1] <= 0.0 {
            return Out::default();
        }
        self.dirty |= std::mem::take(&mut self.dirty_next);
        self.step();
        self.tip();
        let mut work = [0.0; 3];
        // (A handler that changed the screen's state has it built again before it is laid out; a container that
        // crossed a breakpoint in the layout has it built again after. Both settle in a round or two.)
        for _ in 0..4 {
            if !self.dirty {
                break;
            }
            let start = clock();
            self.animating = false;
            self.build(screen);
            work[0] += clock() - start;
            if self.dirty {
                continue;
            }
            // (A build that changed looks alone needs no layout.)
            if self.relayout {
                let start = clock();
                self.lay_out();
                work[1] += clock() - start;
            }
        }
        self.dirty_next |= self.animating;
        if self.relayout {
            let start = clock();
            self.lay_out();
            work[1] += clock() - start;
        } else if self.replace {
            self.tree.place(now);
            self.replace = false;
            self.repaint = true;
            self.mirror_due = true;
        } else if self.tree.looping && now - self.loop_at >= LOOP_MS {
            // (A loop moves nothing the mirror shows.)
            self.tree.place(now);
            self.repaint = true;
        }
        // (A shown bar is painted again each frame till it has faded.)
        self.scrolled
            .retain(|(_, at)| now - at < paint::BAR_SHOWN + 50.0);
        self.repaint |= !self.scrolled.is_empty();
        let bars: Vec<(u64, f64)> = self
            .scrolled
            .iter()
            .map(|&(id, at)| (id, now - at))
            .collect();
        let changed = self.repaint || self.atlas.starved;
        if changed {
            let start = clock();
            self.repaint = false;
            self.loop_at = now;
            self.atlas.start(GLYPHS_A_FRAME);
            // (A text field shows the focus by its own border.)
            let ring = self
                .focus
                .filter(|_| self.keyboard && !self.text_focused())
                .and_then(|id| self.kept.get(&id))
                .map(|k| (k.node, theme::ACCENT));
            let mut scene = Scene {
                text: &mut self.text,
                atlas: &mut self.atlas,
                drawings: &self.drawings,
                scale: self.device,
                ring,
                glass: self.glass,
                bars: &bars,
            };
            paint::draw(&mut self.list, &self.tree, &mut scene);
            work[2] = clock() - start;
            self.counts[2] += 1;
            self.work = work;
        }
        let mut ops = Vec::new();
        if self.mirror_due {
            let mut nodes = self.tree.nodes(self.scale);
            // A dialog is open: what is outside it is out of the keyboard's and the readers' reach.
            if let Some(dialog) = self.dialog() {
                for node in nodes.iter_mut().filter(|n| n.parent == 0 && n.id != dialog) {
                    node.attrs.push(("inert", String::new()));
                }
            }
            (ops, self.mirror_due) = self.mirror.diff(now, &nodes);
        }
        Out {
            ops,
            changed,
            more: self.mirror_due
                || self.dirty
                || self.dirty_next
                || !self.runs.is_empty()
                || self.tree.looping
                || !self.scrolled.is_empty()
                || self.atlas.starved
                || (self.hover_tip().is_some() && !self.tip_shown),
        }
    }

    /// The mirror id of the topmost open dialog's layer.
    fn dialog(&self) -> Option<u32> {
        self.tree.children(self.overlay).iter().rev().find_map(|n| {
            let id = self.tree.element(*n).id;
            let kept = self.kept.get(&id)?;
            (kept.popup.is_some_and(|p| p.modal) && !kept.leaving).then(|| mirror_id(id))
        })
    }

    /// The hovered element's tooltip text, when nothing is held.
    fn hover_tip(&self) -> Option<&str> {
        if self.press.is_some() {
            return None;
        }
        self.kept.get(&self.hover?)?.tip.as_deref()
    }

    /// The tooltip: shown when the pointer rested on an element that has one, taken away when it left.
    fn tip(&mut self) {
        let due = self.hover_tip().is_some() && self.now - self.hover_since >= TIP_MS;
        if due == self.tip_shown {
            return;
        }
        self.tip_shown = due;
        for child in self.tree.children(self.tips) {
            self.tree.remove(child, &mut |_| {});
        }
        self.relayout = true;
        let (Some(words), Some(anchor)) = (
            self.hover_tip().map(String::from).filter(|_| due),
            self.hover.and_then(|id| self.rect(id)),
        ) else {
            return;
        };
        // (Multi-sentence tips wrap at a readable width instead of running across the whole screen.)
        let style = text::Style::new(12.0, 550);
        let [w, h] = self.size;
        let max_content = (w - 32.0).clamp(120.0, 320.0);
        let shaped = self
            .text
            .shape(&words, style, Some(max_content), Flow::Wrap);
        let width = shaped.width.ceil() + 16.0;
        let height = (shaped.height.ceil() + 10.0).max(26.0);
        let left =
            (anchor[0] + anchor[2] / 2.0 - width / 2.0).clamp(8.0, (w - width - 8.0).max(8.0));
        let below = anchor[1] + anchor[3] + 6.0;
        let top = if below + height > h {
            (anchor[1] - height - 6.0).max(8.0)
        } else {
            below
        };
        let mut label = Label::new(&words, style, theme::TEXT_INVERSE);
        label.flow = Flow::Wrap;
        label.align = if shaped.height > style.size * 1.5 {
            0.0
        } else {
            0.5
        };
        self.tree.add(
            self.tips,
            Style {
                position: Position::Absolute,
                inset: Rect {
                    left: length(left),
                    top: length(top),
                    right: auto(),
                    bottom: auto(),
                },
                size: Size {
                    width: length(width),
                    height: length(height),
                },
                padding: Rect {
                    left: length(8.0),
                    right: length(8.0),
                    top: length(5.0),
                    bottom: length(5.0),
                },
                ..Style::default()
            },
            Element {
                look: Look::fill(rgb(0x1d2230, 0.92), 8.0).shadow(theme::SHADOW_SM),
                label: Some(label),
                ..Element::default()
            },
        );
    }

    /// The theme's most used text rasterised ahead (at load, behind the loading screen): the printable ASCII in
    /// `styles`, at each quarter-pixel place, so a panel's first show has little left to rasterise.
    pub fn warm(&mut self, styles: &[text::Style], canvas: Canvas) {
        let scale = canvas.ratio * self.scale;
        let ascii: String = (' '..='~').collect();
        self.atlas.start(u32::MAX);
        for style in styles {
            let shaped = self.text.shape(&ascii, *style, None, Flow::Line);
            for (glyph, _) in &shaped.glyphs {
                for bin in 0..4 {
                    let key = glyph
                        .physical((bin as f32 * 0.25 - glyph.x * scale, 0.0), scale)
                        .cache_key;
                    self.atlas.slot(&mut self.text, key);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
