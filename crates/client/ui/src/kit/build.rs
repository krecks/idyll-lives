//! Building (RUST-PLAN.md 4.2 "Reactivity"): a screen is a function that says what is on it, element by element;
//! the kit keeps a node for each (by key, or by its place among its siblings), brings it up to date, removes what
//! is no longer said, and hands back what happened on each since the last build (`Response`). A handler runs where
//! the element is built: `if b.button(..).clicked { .. }`.
//!
//! A screen is built again only when something happened: an input on one of its elements, a transition under way,
//! or its owner's `Ui::invalidate`. `Build::memo` then skips a panel whose `generation` is the one it was last
//! built with: its nodes, their layout and their state stay as they are.

use super::el::{El, Move, key};
use super::{Id, Kept, Ui};
use crate::layout::taffy::NodeId;
use crate::layout::{Element, sense};

/// The id of the child with key `own` under the element `parent`.
pub fn id_under(parent: Id, own: impl std::hash::Hash) -> Id {
    key((parent, key(own)))
}

/// What happened on an element since it was last built, and how it stands.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Response {
    pub id: Id,
    /// The pointer is over it.
    pub hovered: bool,
    /// The pointer went down on it and is still held.
    pub pressed: bool,
    /// It has the keyboard's focus.
    pub focused: bool,
    /// Pressed and let go on it, or activated from the keyboard.
    pub clicked: bool,
    /// How often since the last build (two activations may come within a frame).
    pub clicks: u8,
    /// It was double-clicked (told once, after the second click).
    pub double: bool,
    /// Clicked with the right button.
    pub secondary: bool,
    /// While it is dragged: how far the pointer is from where it went down.
    pub drag: Option<[f32; 2]>,
    /// The drag ended there (the same measure).
    pub dropped: Option<[f32; 2]>,
    /// An arrow key, Home or End pressed while it had the focus (`KeyboardEvent.key`).
    pub key: Option<String>,
    /// Every such key since the last build, in order (`key` is the last).
    pub keys: Vec<String>,
    /// A form element's new value from the browser.
    pub value: Option<String>,
    /// Enter was pressed in a text field; Escape was.
    pub submitted: bool,
    pub cancelled: bool,
    /// A press outside it, or Escape (a popup or a dialog is to close).
    pub dismissed: bool,
    /// Where the last layout put it (None: not laid out yet).
    pub rect: Option<[f32; 4]>,
    /// It was made by this build.
    pub new: bool,
}

/// An element being built: its node, and the children said so far.
pub(super) struct Open {
    pub node: NodeId,
    pub id: Id,
    pub kids: Vec<NodeId>,
    /// The next child without a key is this one of them.
    pub auto: u32,
    pub memo: bool,
    /// A memo that must be built again next time whatever its generation (a transition runs inside).
    pub stale: bool,
    /// What it put into the overlay.
    pub portals: Vec<NodeId>,
}

impl Open {
    pub fn new(node: NodeId, id: Id) -> Open {
        Open {
            node,
            id,
            kids: Vec::new(),
            auto: 0,
            memo: false,
            stale: false,
            portals: Vec::new(),
        }
    }
}

/// A screen being built.
pub struct Build<'a> {
    pub ui: &'a mut Ui,
    pub(super) stack: Vec<Open>,
    /// The overlay's children in order: dialogs, popups.
    pub(super) overlay: Vec<NodeId>,
}

impl Build<'_> {
    fn child_id(&mut self, own: Option<u64>) -> Id {
        let parent = self.stack.last_mut().expect("an open element");
        let id = match own {
            Some(own) => key((parent.id, own)),
            None => {
                parent.auto += 1;
                key((parent.id, "#", parent.auto))
            }
        };
        // (The same key twice under one parent: the second is told apart, so no node is used twice.)
        match self.ui.kept.get(&id) {
            Some(kept) if kept.seen == self.ui.serial => key((id, "again")),
            _ => id,
        }
    }

    /// The kept node of `id` brought up to `el`, or a new one; what happened on it.
    fn node(&mut self, id: Id, el: El) -> (NodeId, Response) {
        let ui = &mut *self.ui;
        let mut element = Element {
            id,
            look: el.look,
            label: el.label,
            access: el.access,
            sense: el.sense,
            clip: el.clip,
            motion: el.motion,
            ..Element::default()
        };
        let mut response = Response {
            id,
            ..Response::default()
        };
        let node = match ui.kept.get_mut(&id) {
            Some(kept) => {
                let node = kept.node;
                kept.seen = ui.serial;
                kept.tip = el.tip;
                kept.exit = el.exit;
                let revived = std::mem::take(&mut kept.leaving);
                response.clicks = std::mem::take(&mut kept.clicks);
                response.clicked = response.clicks > 0;
                response.double = std::mem::take(&mut kept.double);
                response.secondary = std::mem::take(&mut kept.secondary);
                response.dropped = kept.dropped.take();
                response.keys = std::mem::take(&mut kept.keys);
                response.key = response.keys.last().cloned();
                response.value = kept.value.take();
                response.submitted = std::mem::take(&mut kept.submitted);
                response.cancelled = std::mem::take(&mut kept.cancelled);
                response.dismissed = std::mem::take(&mut kept.dismissed);
                if revived {
                    // (It was on its way out: it comes back from where it is.)
                    ui.come(
                        node,
                        id,
                        el.enter.unwrap_or(Move::FADE),
                        el.opacity.unwrap_or(1.0),
                    );
                }
                let old = ui.tree.element(node);
                element.scroll = old.scroll;
                // A running transition keeps its place; otherwise an element that no longer asks for an opacity
                // (a disabled button enabled again) is drawn whole, not at the one it had.
                let moving = ui.runs.iter().any(|r| r.id == id);
                element.opacity = el.opacity.unwrap_or(if moving { old.opacity } else { 1.0 });
                element.shift = el
                    .shift
                    .unwrap_or(if moving { old.shift } else { [0.0; 2] });
                if *old != element {
                    let measure = old.label.as_ref().map(|l| (&l.text, l.style, l.flow))
                        != element.label.as_ref().map(|l| (&l.text, l.style, l.flow));
                    // (A shift and an opacity are applied as the tree is placed: a new one alone needs a placing, not a layout.)
                    ui.replace |= old.shift != element.shift || old.opacity != element.opacity;
                    *ui.tree.element_mut(node) = element;
                    if measure {
                        ui.tree.measure_again(node);
                        ui.relayout = true;
                    }
                    ui.repaint = true;
                }
                if *ui.tree.style(node) != el.style {
                    ui.tree.set_style(node, el.style);
                    ui.relayout = true;
                }
                node
            }
            None => {
                element.opacity = el.opacity.unwrap_or(1.0);
                element.shift = el.shift.unwrap_or_default();
                let node = ui.tree.make(el.style, element);
                let mut kept = Kept::new(node, ui.serial);
                kept.tip = el.tip;
                kept.exit = el.exit;
                ui.kept.insert(id, kept);
                ui.relayout = true;
                response.new = true;
                if let Some(from) = el.enter {
                    ui.come(node, id, from, el.opacity.unwrap_or(1.0));
                }
                if el.autofocus {
                    ui.focus_on(Some(id));
                }
                node
            }
        };
        response.hovered = ui.hover == Some(id);
        response.focused = ui.focus == Some(id);
        if let Some(press) = ui.press.filter(|p| p.id == id) {
            response.pressed = true;
            if press.moved && el.sense & sense::DRAG != 0 {
                response.drag = Some([ui.pointer[0] - press.at[0], ui.pointer[1] - press.at[1]]);
            }
        }
        response.rect = ui.tree.rect(node);
        ui.acted |= response.clicked
            || response.double
            || response.secondary
            || response.dropped.is_some()
            || response.key.is_some()
            || response.value.is_some()
            || response.submitted
            || response.cancelled
            || response.dismissed;
        (node, response)
    }

    /// An element begins: what is built until `close` is inside it.
    pub fn open(&mut self, el: El) -> Response {
        let id = self.child_id(el.key);
        let (node, response) = self.node(id, el);
        self.stack
            .last_mut()
            .expect("an open element")
            .kids
            .push(node);
        self.stack.push(Open::new(node, id));
        response
    }

    /// The element opened last ends: its children are the ones built since.
    pub fn close(&mut self) {
        let open = self.stack.pop().expect("an open element");
        self.ui.set_kids(open.node, open.kids);
        if open.memo {
            let kept = self.ui.kept.get_mut(&open.id).expect("kept");
            kept.stale = open.stale;
            kept.portals = open.portals;
        }
    }

    /// An element with nothing inside.
    pub fn add(&mut self, el: El) -> Response {
        let response = self.open(el);
        self.close();
        response
    }

    /// An element and, inside it, what `inside` builds.
    pub fn with(&mut self, el: El, inside: impl FnOnce(&mut Build)) -> Response {
        let response = self.open(el);
        inside(self);
        self.close();
        response
    }

    /// A panel that is only built when `generation` differs from the one it was last built with, or when
    /// something happened inside it (an input, a transition). Else its nodes stay as they are. (`key` is needed:
    /// the panel must be the same one every time.)
    pub fn memo(&mut self, generation: u64, el: El, inside: impl FnOnce(&mut Build)) {
        let id = match el.key {
            Some(own) => key((self.stack.last().expect("an open element").id, own)),
            None => self.child_id(None),
        };
        if let Some(kept) = self.ui.kept.get_mut(&id)
            && kept.memo == Some(generation)
            && !kept.stale
            && !kept.leaving
        {
            kept.seen = self.ui.serial;
            let (node, portals) = (kept.node, kept.portals.clone());
            self.stack
                .last_mut()
                .expect("an open element")
                .kids
                .push(node);
            for open in self.stack.iter_mut().filter(|o| o.memo) {
                open.portals.extend(&portals);
            }
            self.overlay.extend(portals);
            return;
        }
        let (node, _) = self.node(id, el);
        self.ui.kept.get_mut(&id).expect("kept").memo = Some(generation);
        self.stack
            .last_mut()
            .expect("an open element")
            .kids
            .push(node);
        let mut open = Open::new(node, id);
        open.memo = true;
        self.stack.push(open);
        inside(self);
        self.close();
    }

    /// An element in the overlay, over everything built in place (a dialog, a popup, a dragged row's ghost),
    /// keyed under the element being built. Later ones lie over earlier ones.
    pub fn portal(&mut self, el: El, inside: impl FnOnce(&mut Build)) -> Response {
        let id = self.child_id(el.key);
        let (node, response) = self.node(id, el);
        self.overlay.push(node);
        for open in self.stack.iter_mut().filter(|o| o.memo) {
            open.portals.push(node);
        }
        self.stack.push(Open::new(node, id));
        inside(self);
        self.close();
        response
    }

    /// `el` as wide as the room it is in: growing in a row, the parent's width in a column.
    pub fn across(&self, el: El) -> El {
        use crate::layout::taffy::FlexDirection;
        let parent = self.stack.last().expect("an open element").node;
        match self.ui.tree.style(parent).flex_direction {
            FlexDirection::Row | FlexDirection::RowReverse => el.grow(),
            _ => el.w_full(),
        }
    }

    /// The id of the element being built.
    pub fn id(&self) -> Id {
        self.stack.last().expect("an open element").id
    }

    /// The id the next child with this key gets.
    pub fn id_of(&self, own: impl std::hash::Hash) -> Id {
        id_under(self.id(), own)
    }

    /// The clock (ms).
    pub fn now(&self) -> f64 {
        self.ui.now
    }

    /// The pointer, in interface pixels.
    pub fn pointer(&self) -> [f32; 2] {
        self.ui.pointer
    }

    /// The canvas, in interface pixels.
    pub fn canvas(&self) -> [f32; 2] {
        self.ui.size
    }

    /// Where the last layout put element `id`.
    pub fn rect(&self, id: Id) -> Option<[f32; 4]> {
        self.ui.rect(id)
    }

    /// A container's breakpoints (RUST-PLAN.md 4.2 "Layout"): how many of `breaks` (ascending widths) the
    /// element being built is at least as wide as. The screen is built again when a layout moves it across one.
    /// Before the first layout the canvas' width stands in.
    pub fn breakpoint(&mut self, breaks: &[f32]) -> usize {
        let open = self.stack.last().expect("an open element");
        let width = self
            .ui
            .tree
            .rect(open.node)
            .map_or(self.ui.size[0], |r| r[2]);
        let at = breaks.iter().filter(|b| width >= **b).count();
        self.ui.queries.insert(open.id, (breaks.to_vec(), at));
        at
    }

    /// A value that follows `target` over `ms` milliseconds on the theme's curve: what it is now. `name` tells
    /// the values of one element apart. While it moves, the screen is built again every frame.
    pub fn tween(&mut self, name: &str, target: f32, ms: f32) -> f32 {
        self.tween_of(self.id(), name, target, ms)
    }

    /// A value like `tween`'s that belongs to element `id` (a child not built yet).
    pub fn tween_of(&mut self, id: Id, name: &str, target: f32, ms: f32) -> f32 {
        let (value, moving) = self.ui.tween(id, key((id, name)), target, ms);
        if moving {
            self.ui.animating = true;
            for open in self.stack.iter_mut().filter(|o| o.memo) {
                open.stale = true;
            }
        }
        value
    }

    /// Whether the pointer is over element `id`, and whether it is held on it: as of the last input, so an
    /// element's look can follow them in the build that makes it.
    pub fn held(&self, id: Id) -> (bool, bool) {
        (
            self.ui.hover == Some(id),
            self.ui.press.is_some_and(|p| p.id == id),
        )
    }

    /// A widget's own open state (a select's list), kept with element `id`.
    pub fn is_open(&self, id: Id) -> bool {
        self.ui.kept.get(&id).is_some_and(|k| k.open)
    }

    pub fn set_open(&mut self, id: Id, open: bool) {
        if let Some(kept) = self.ui.kept.get_mut(&id) {
            kept.open = open;
        }
        self.ui.acted = true;
    }

    /// The keyboard's focus goes to element `id` (None: to none).
    pub fn focus(&mut self, id: Option<Id>) {
        self.ui.focus_on(id);
    }

    /// Whether the focus shows (it came by the keyboard).
    pub fn focus_shows(&self) -> bool {
        self.ui.keyboard
    }
}
