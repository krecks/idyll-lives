//! Layout (RUST-PLAN.md 4.2, U-01, U-02): the interface as a kept tree of elements laid out by taffy (flex and
//! grid) in interface pixels (CSS pixels divided by the interface's scale). An element has a look (what `paint`
//! draws of its box), maybe a label (measured by `text`), and maybe a side in the ARIA mirror (`a11y`). taffy keeps
//! each node's layout: a changed label or style lays out its own branch again, nothing else.
//!
//! `place` then says where every shown element is: its rectangle after the scrolling and the moves of the boxes
//! round it, the window it is clipped to, and its opacity. Scrolling, a transition's step and a loop change
//! places, never the layout.
//!
//! The tree is built and kept by `kit::build` (nodes by key) and acted on by `kit::input`.

use crate::a11y::{Kind, Node};
use crate::paint::Color;
pub use crate::text::Flow;
use crate::text::{self, Text};
use std::collections::HashMap;
use taffy::{AvailableSpace, Display, NodeId, Size, Style, TaffyTree};

pub use taffy;

/// What fills an element's box.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Paint {
    #[default]
    None,
    /// The look's colour.
    Solid,
    /// Glass: the blurred picture behind the box under the look's colour as its tint.
    Glass,
    /// From the look's colour to `to` along `angle` (CSS degrees: 180 runs downwards, 90 to the right).
    Linear { to: Color, angle: f32 },
    /// From the look's colour at the middle to `to` at the corners.
    Radial { to: Color },
    /// From the look's colour at the middle to `to` at the box's sides, halfway between the two at `mid` of the way
    /// (CSS `radial-gradient(closest-side, a, (a + b) / 2 mid, b)`), nothing past the sides.
    RadialSides { to: Color, mid: f32 },
    /// A drawing of `kit::path::Drawings` (an icon) as a mask in the look's colour, fitted into the box.
    Mask(u32),
    /// The part `uv` (left, top, right, bottom in 0..1) of the painter's image `id`, tinted by the look's colour.
    Image { id: u32, uv: [f32; 4] },
    /// A ring's arc in the look's colour: from `start` over `sweep` (in turns, clockwise from the top), `width`
    /// pixels thick.
    Arc { start: f32, sweep: f32, width: f32 },
    /// A mountain's ghost's lines (`Drawings::ghost`), in the look's colour over their soft shadow (`kit::ghost`).
    Ghost,
}

/// A box's soft shadow: blurred by `blur` pixels (0: none), `drop` pixels down, at `alpha` (the theme's colour).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Shadow {
    pub blur: f32,
    pub drop: f32,
    pub alpha: f32,
}

/// What is drawn of an element's box: a rounded rectangle with an inside border (`border` 0: none) and a shadow.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Look {
    pub paint: Paint,
    pub color: Color,
    pub radius: f32,
    pub border: f32,
    pub border_color: Color,
    pub shadow: Shadow,
}

impl Look {
    pub const NONE: Look = Look {
        paint: Paint::None,
        color: [0.0; 4],
        radius: 0.0,
        border: 0.0,
        border_color: [0.0; 4],
        shadow: Shadow {
            blur: 0.0,
            drop: 0.0,
            alpha: 0.0,
        },
    };

    pub const fn fill(color: Color, radius: f32) -> Look {
        Look {
            paint: Paint::Solid,
            color,
            radius,
            ..Look::NONE
        }
    }

    pub const fn border(mut self, width: f32, color: Color) -> Look {
        self.border = width;
        self.border_color = color;
        self
    }

    pub const fn shadow(mut self, shadow: Shadow) -> Look {
        self.shadow = shadow;
        self
    }

    /// Whether anything is drawn.
    pub fn shows(&self) -> bool {
        self.paint != Paint::None || self.border > 0.0
    }
}

/// An element's text.
#[derive(Clone, Debug, PartialEq)]
pub struct Label {
    pub text: String,
    pub style: text::Style,
    pub color: Color,
    pub flow: Flow,
    /// Where the line sits in the width: 0 at the start, 0.5 in the middle, 1 at the end.
    pub align: f32,
    /// Not drawn (a text field that has the focus: the shell's real field shows the text).
    pub hidden: bool,
}

impl Label {
    pub fn new(text: &str, style: text::Style, color: Color) -> Label {
        Label {
            text: text.into(),
            style,
            color,
            flow: Flow::Line,
            align: 0.0,
            hidden: false,
        }
    }
}

/// The mirror's side of an element: what the browser is shown of it (`a11y::Node` without its place).
#[derive(Clone, Debug, PartialEq)]
pub struct Access {
    pub kind: Kind,
    /// The element's text in the mirror (a button's words, a status' line); a form element's name.
    pub name: String,
    /// A form element's value.
    pub value: String,
    /// Attributes: `role`, `aria-*`, `class`, `data-*`, `title`, `placeholder`, `tabindex`...
    pub attrs: Vec<(&'static str, String)>,
}

/// A move without a new layout, once every `period` milliseconds (the clock is `place`'s).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Motion {
    #[default]
    None,
    /// An arc turns once a period.
    Spin { period: f32 },
    /// The box slides from `from` to `to` of its own width, again and again.
    Slide { period: f32, from: f32, to: f32 },
    /// The opacity goes from `from` to `to` and back.
    Pulse { period: f32, from: f32, to: f32 },
}

/// What the pointer does on an element (bits of `Element::sense`).
pub mod sense {
    /// A press there is the element's: it can be clicked, and the scene does not get the press.
    pub const CLICK: u8 = 1;
    /// The element follows a held pointer (a drag begins 6 pixels from the press).
    pub const DRAG: u8 = 2;
    /// Its look differs under the pointer.
    pub const HOVER: u8 = 4;
    /// It takes the keyboard's focus.
    pub const FOCUS: u8 = 8;
    /// Nothing of it or inside it takes the pointer, whatever it draws (a tooltip, a drag's ghost).
    pub const THROUGH: u8 = 16;
    /// The wheel scrolls it.
    pub const WHEEL: u8 = 32;
    /// With the focus it takes the arrow keys, Home and End (a radio group, a menu's entry).
    pub const KEYS: u8 = 64;
}

/// A node of the interface.
#[derive(Clone, Debug, PartialEq)]
pub struct Element {
    /// The kit's key of the element (0: none).
    pub id: u64,
    pub look: Look,
    pub label: Option<Label>,
    pub access: Option<Access>,
    pub sense: u8,
    /// What is inside is cut at the box (a scroll area, a meter).
    pub clip: bool,
    /// How far what is inside is scrolled (pixels to the left and up).
    pub scroll: [f32; 2],
    /// Drawn at this opacity and moved by `shift` pixels, with everything inside (a transition's values).
    pub opacity: f32,
    pub shift: [f32; 2],
    pub motion: Motion,
}

impl Default for Element {
    fn default() -> Element {
        Element {
            id: 0,
            look: Look::NONE,
            label: None,
            access: None,
            sense: 0,
            clip: false,
            scroll: [0.0; 2],
            opacity: 1.0,
            shift: [0.0; 2],
            motion: Motion::None,
        }
    }
}

/// Where a shown element is, in interface pixels from the canvas' corner.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    pub node: NodeId,
    /// Left, top, width, height.
    pub rect: [f32; 4],
    /// The window it shows in (the boxes round it that clip).
    pub clip: [f32; 4],
    pub opacity: f32,
    /// The index after its last descendant in the paint order.
    pub end: u32,
    /// A loop's place in its period (0..1).
    pub turn: f32,
    /// It or a box round it lets the pointer through.
    pub through: bool,
}

/// The part of `a` inside `b` (width and height never negative).
pub fn clipped(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    let (l, t) = (a[0].max(b[0]), a[1].max(b[1]));
    let (r, bottom) = (
        (a[0] + a[2]).min(b[0] + b[2]),
        (a[1] + a[3]).min(b[1] + b[3]),
    );
    [l, t, (r - l).max(0.0), (bottom - t).max(0.0)]
}

/// Whether the point is in the rectangle.
pub fn inside([l, t, w, h]: [f32; 4], x: f32, y: f32) -> bool {
    x >= l && x < l + w && y >= t && y < t + h
}

/// What `place_node` hands down a branch.
#[derive(Clone, Copy)]
struct Around {
    at: [f32; 2],
    clip: [f32; 4],
    opacity: f32,
    through: bool,
}

/// The kept tree and where its elements were placed.
pub struct Tree {
    taffy: TaffyTree<Element>,
    root: NodeId,
    /// Every shown element in paint order (a parent before its children).
    placed: Vec<Placed>,
    index: HashMap<NodeId, u32>,
    size: [f32; 2],
    /// A shown element loops: its place depends on the clock.
    pub looping: bool,
    /// A node that lost its last child keeps a hidden one (by parent). taffy 0.15.1 keeps a node's list of
    /// out-of-flow children (absolutely placed ones) until the node is laid out as a container again, which a
    /// node without children never is: the next layout would read the removed nodes.
    fillers: HashMap<NodeId, NodeId>,
}

impl Tree {
    /// A tree whose root has `style` (it is given the canvas' size at layout).
    pub fn new(style: Style) -> Tree {
        let mut taffy = TaffyTree::new();
        // (A new leaf in a new tree cannot fail; nor can the edits below on nodes this tree made.)
        let root = taffy
            .new_leaf_with_context(style, Element::default())
            .expect("a root");
        Tree {
            taffy,
            root,
            placed: Vec::new(),
            index: HashMap::new(),
            size: [0.0; 2],
            looping: false,
            fillers: HashMap::new(),
        }
    }

    pub fn root(&self) -> NodeId {
        self.root
    }

    /// The canvas the tree was laid out for, in interface pixels.
    pub fn size(&self) -> [f32; 2] {
        self.size
    }

    /// A new node, not in the tree yet (`set_children` puts it under its parent).
    pub fn make(&mut self, style: Style, element: Element) -> NodeId {
        self.taffy
            .new_leaf_with_context(style, element)
            .expect("a node")
    }

    /// A new last child of `parent`.
    pub fn add(&mut self, parent: NodeId, style: Style, element: Element) -> NodeId {
        let node = self.make(style, element);
        self.taffy.add_child(parent, node).expect("the parent");
        node
    }

    pub fn children(&self, node: NodeId) -> Vec<NodeId> {
        let filler = self.fillers.get(&node);
        let mut children = self.taffy.children(node).unwrap_or_default();
        children.retain(|c| Some(c) != filler);
        children
    }

    pub fn parent(&self, node: NodeId) -> Option<NodeId> {
        self.taffy.parent(node)
    }

    /// `node` has no child left: it gets its hidden one (see `fillers`).
    fn fill(&mut self, node: NodeId) {
        let filler = match self.fillers.get(&node) {
            Some(filler) => *filler,
            None => {
                let hidden = Style {
                    display: Display::None,
                    ..Style::default()
                };
                let filler = self.taffy.new_leaf(hidden).expect("a node");
                self.fillers.insert(node, filler);
                filler
            }
        };
        self.taffy.set_children(node, &[filler]).expect("the node");
    }

    /// `parent`'s children are `children`, in this order (its branch is laid out again).
    pub fn set_children(&mut self, parent: NodeId, children: &[NodeId]) {
        if children.is_empty() {
            return self.fill(parent);
        }
        self.taffy
            .set_children(parent, children)
            .expect("the parent");
    }

    /// The node and everything under it leave the tree; `gone` is told each element's id.
    pub fn remove(&mut self, node: NodeId, gone: &mut impl FnMut(u64)) {
        let parent = self.taffy.parent(node);
        self.remove_branch(node, gone);
        if let Some(parent) = parent
            && self.taffy.children(parent).is_ok_and(|c| c.is_empty())
        {
            self.fill(parent);
        }
    }

    fn remove_branch(&mut self, node: NodeId, gone: &mut impl FnMut(u64)) {
        for child in self.children(node) {
            self.remove_branch(child, gone);
        }
        if let Some(filler) = self.fillers.remove(&node) {
            let _ = self.taffy.remove(filler);
        }
        if let Some(element) = self.taffy.get_node_context(node) {
            gone(element.id);
        }
        let _ = self.taffy.remove(node);
    }

    pub fn element(&self, node: NodeId) -> &Element {
        self.taffy.get_node_context(node).expect("an element")
    }

    /// The element, to change its look or its mirror side (no new layout).
    pub fn element_mut(&mut self, node: NodeId) -> &mut Element {
        self.taffy.get_node_context_mut(node).expect("an element")
    }

    /// The label changed in a way that changes its size: its branch is laid out again.
    pub fn measure_again(&mut self, node: NodeId) {
        self.taffy.mark_dirty(node).expect("the node");
    }

    /// The label's words changed: its branch is laid out again. Whether they differ.
    pub fn set_text(&mut self, node: NodeId, text: &str) -> bool {
        let Some(label) = &mut self.element_mut(node).label else {
            return false;
        };
        if label.text == text {
            return false;
        }
        label.text = text.to_string();
        self.measure_again(node);
        true
    }

    pub fn style(&self, node: NodeId) -> &Style {
        self.taffy.style(node).expect("the node")
    }

    /// The node's style changed: its branch is laid out again.
    pub fn set_style(&mut self, node: NodeId, style: Style) {
        self.taffy.set_style(node, style).expect("the node");
    }

    /// The tree laid out on a canvas of `width` × `height` interface pixels and placed at `now` (ms). Clean
    /// branches keep their layout.
    pub fn layout(&mut self, text: &mut Text, width: f32, height: f32, now: f64) {
        if self.size != [width, height] {
            self.size = [width, height];
            let mut style = self.style(self.root).clone();
            style.size = Size {
                width: taffy::Dimension::length(width),
                height: taffy::Dimension::length(height),
            };
            self.set_style(self.root, style);
        }
        let space = Size {
            width: AvailableSpace::Definite(width),
            height: AvailableSpace::Definite(height),
        };
        self.taffy
            .compute_layout_with_measure(self.root, space, |inputs, _, element, style| {
                taffy::compute_leaf_layout(
                    inputs,
                    style,
                    |_, _| 0.0,
                    |known, available| {
                        let Some(label) = element.and_then(|e| e.label.as_ref()) else {
                            return Size::ZERO;
                        };
                        // (A cut line is measured whole: its box may shrink, `paint` cuts it at what it got.)
                        let wrap = label.flow == Flow::Wrap;
                        let width = known.width.or(match available.width {
                            AvailableSpace::Definite(w) if wrap => Some(w),
                            _ => None,
                        });
                        let (width, flow) = if wrap {
                            (width, Flow::Wrap)
                        } else {
                            (None, Flow::Line)
                        };
                        let shaped = text.shape(&label.text, label.style, width, flow);
                        Size {
                            // (Chrome's 1/64 px units, rounded up: boxes of words no wider than its.)
                            width: known.width.unwrap_or((shaped.width * 64.0).ceil() / 64.0),
                            // (Chrome's line boxes are as tall as their line height in its 1/64 px units, not
                            // whole pixels: rows of `line-height: 1.15` text don't drift a pixel down a list.)
                            height: known
                                .height
                                .unwrap_or((shaped.height * 64.0).round() / 64.0),
                        }
                    },
                )
            })
            .expect("a layout");
        self.place(now);
    }

    /// Where everything is at `now` (ms), from the kept layout: after a scroll, a transition's step or a loop's.
    pub fn place(&mut self, now: f64) {
        self.placed.clear();
        self.index.clear();
        self.looping = false;
        let around = Around {
            at: [0.0; 2],
            clip: [0.0, 0.0, self.size[0], self.size[1]],
            opacity: 1.0,
            through: false,
        };
        self.place_node(self.root, around, now);
    }

    fn place_node(&mut self, node: NodeId, around: Around, now: f64) {
        if self.taffy.style(node).expect("the node").display == Display::None {
            return;
        }
        let layout = self.taffy.layout(node).expect("the node");
        let element = self.taffy.get_node_context(node).expect("an element");
        let (w, h) = (layout.size.width, layout.size.height);
        let mut at = [
            around.at[0] + layout.location.x + element.shift[0],
            around.at[1] + layout.location.y + element.shift[1],
        ];
        let mut opacity = around.opacity * element.opacity;
        let mut turn = 0.0;
        let phase = |period: f32| (now / f64::from(period.max(1.0))).fract() as f32;
        match element.motion {
            Motion::None => {}
            Motion::Spin { period } => turn = phase(period),
            Motion::Slide { period, from, to } => {
                // (Eased in and out, as the sweep it stands for.)
                let t = phase(period);
                let t = t * t * (3.0 - 2.0 * t);
                at[0] += (from + (to - from) * t) * w;
            }
            Motion::Pulse { period, from, to } => {
                let t = 1.0 - (phase(period) * 2.0 - 1.0).abs();
                opacity *= from + (to - from) * t;
            }
        }
        if element.motion != Motion::None {
            self.looping = true;
        }
        let rect = [at[0], at[1], w, h];
        let inner = Around {
            at: [at[0] - element.scroll[0], at[1] - element.scroll[1]],
            clip: if element.clip {
                clipped(rect, around.clip)
            } else {
                around.clip
            },
            opacity,
            through: around.through || element.sense & sense::THROUGH != 0,
        };
        let slot = self.placed.len();
        self.index.insert(node, slot as u32);
        self.placed.push(Placed {
            node,
            rect,
            clip: around.clip,
            opacity,
            end: 0,
            turn,
            through: inner.through,
        });
        for child in self.children(node) {
            self.place_node(child, inner, now);
        }
        self.placed[slot].end = self.placed.len() as u32;
    }

    /// The shown elements in paint order with their places, as the last `place` put them.
    pub fn placed(&self) -> impl Iterator<Item = (&Placed, &Element)> {
        self.placed
            .iter()
            .filter_map(|p| Some((p, self.taffy.get_node_context(p.node)?)))
    }

    /// The node's place (None: not shown).
    pub fn placed_of(&self, node: NodeId) -> Option<&Placed> {
        self.index.get(&node).map(|i| &self.placed[*i as usize])
    }

    /// The node's rectangle (None: not shown).
    pub fn rect(&self, node: NodeId) -> Option<[f32; 4]> {
        self.placed_of(node).map(|p| p.rect)
    }

    /// Where the node's content starts inside its box (its padding and border) and the content's width.
    pub fn content(&self, node: NodeId) -> ([f32; 2], f32) {
        let layout = self.taffy.layout(node).expect("the node");
        let (left, top) = (
            layout.padding.left + layout.border.left,
            layout.padding.top + layout.border.top,
        );
        let across = left + layout.padding.right + layout.border.right;
        ([left, top], layout.size.width - across)
    }

    /// How far the node's content reaches past its box, to the right and down: how far it can scroll.
    pub fn overflow(&self, node: NodeId) -> [f32; 2] {
        let layout = self.taffy.layout(node).expect("the node");
        let reach = layout.scrollable_overflow_rect;
        let across = layout.size.width - layout.border.left - layout.border.right;
        let down = layout.size.height - layout.border.top - layout.border.bottom;
        [
            (reach.right - across).max(0.0),
            (reach.bottom - down).max(0.0),
        ]
    }

    /// The topmost element under the point (interface pixels) that has one of `senses`: what a press, a hover or
    /// a wheel there is for.
    pub fn hit(&self, x: f32, y: f32, senses: u8) -> Option<NodeId> {
        self.placed
            .iter()
            .rev()
            .find(|p| {
                !p.through
                    && inside(p.rect, x, y)
                    && inside(p.clip, x, y)
                    && self.element(p.node).sense & senses != 0
            })
            .map(|p| p.node)
    }

    /// Whether the point is on a drawn or pressable part of the interface (else it is the scene's).
    pub fn covers(&self, x: f32, y: f32) -> bool {
        self.placed.iter().any(|p| {
            let e = self.element(p.node);
            !p.through
                && inside(p.rect, x, y)
                && inside(p.clip, x, y)
                && (e.look.shows() || e.sense & (sense::CLICK | sense::DRAG) != 0)
        })
    }

    /// The mirror's nodes: every shown element with a mirror side, a parent before its children, places in CSS
    /// pixels (`scale` CSS pixels an interface pixel). An element scrolled out of its window keeps its node, with
    /// no size.
    pub fn nodes(&self, scale: f32) -> Vec<Node> {
        // (The elements with a mirror side that are still open in the walk: the last is the next one's parent.)
        let mut open: Vec<(u32, u32)> = Vec::new();
        let mut nodes = Vec::new();
        for (i, (p, e)) in self.placed().enumerate() {
            while open.last().is_some_and(|(end, _)| *end <= i as u32) {
                open.pop();
            }
            let Some(access) = &e.access else {
                continue;
            };
            let id = mirror_id(e.id);
            nodes.push(Node {
                id,
                parent: open.last().map_or(0, |(_, id)| *id),
                kind: access.kind.clone(),
                name: access.name.clone(),
                value: access.value.clone(),
                rect: clipped(p.rect, p.clip).map(|v| v * scale),
                attrs: access.attrs.clone(),
            });
            open.push((p.end, id));
        }
        nodes
    }
}

/// The mirror's id of the element with the kit's id `id` (never 0: that is the mirror's root).
pub fn mirror_id(id: u64) -> u32 {
    ((id ^ (id >> 32)) as u32).max(1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::tests::text;
    use taffy::prelude::*;

    const INK: Color = [0.1, 0.1, 0.1, 1.0];

    fn button(id: u64, name: &str) -> Element {
        Element {
            id,
            look: Look::fill([0.36, 0.49, 0.98, 1.0], 10.0),
            label: Some(Label::new(name, text::Style::new(12.0, 600), INK)),
            access: Some(Access {
                kind: Kind::Button,
                name: name.into(),
                value: String::new(),
                attrs: Vec::new(),
            }),
            sense: sense::CLICK,
            ..Default::default()
        }
    }

    #[test]
    fn a_panel_is_laid_out_and_only_the_changed_branch_again() {
        let mut text = text();
        let mut tree = Tree::new(Style {
            padding: Rect::length(20.0),
            align_items: AlignItems::START,
            ..Default::default()
        });
        let panel = tree.add(
            tree.root(),
            Style {
                flex_direction: FlexDirection::Column,
                gap: Size::length(8.0),
                padding: Rect::length(12.0),
                size: Size {
                    width: length(240.0),
                    height: auto(),
                },
                ..Default::default()
            },
            Element {
                look: Look {
                    paint: Paint::Glass,
                    radius: 14.0,
                    ..Look::NONE
                },
                ..Default::default()
            },
        );
        let title = tree.add(
            panel,
            Style::default(),
            Element {
                label: Some(Label::new("Household", text::Style::new(13.0, 650), INK)),
                ..Default::default()
            },
        );
        let pressed = tree.add(
            panel,
            Style {
                padding: Rect {
                    left: length(12.0),
                    right: length(12.0),
                    top: length(6.0),
                    bottom: length(6.0),
                },
                align_self: Some(AlignSelf::START),
                ..Default::default()
            },
            button(7, "Count"),
        );
        tree.layout(&mut text, 800.0, 600.0, 0.0);
        let [px, py, pw, ph] = tree.rect(panel).expect("shown");
        assert_eq!((px, py, pw), (20.0, 20.0, 240.0));
        let [tx, ty, _, th] = tree.rect(title).expect("shown");
        assert_eq!((tx, ty), (32.0, 32.0));
        // Chrome's `line-height: normal` for Inter at 13 px: ascent 13 and descent 3, each rounded.
        assert_eq!(th, 16.0);
        let [bx, by, bw, bh] = tree.rect(pressed).expect("shown");
        assert_eq!((bx, by), (32.0, 32.0 + th + 8.0));
        let label = text
            .shape("Count", text::Style::new(12.0, 600), None, Flow::Line)
            .width;
        assert_eq!(bw, (label + 24.0).round());
        assert_eq!(ph, 12.0 + th + 8.0 + bh + 12.0);

        // The press is the button's inside it, nobody's beside it on the panel (which still keeps it from the
        // scene), the scene's outside.
        assert_eq!(tree.hit(bx + 2.0, by + 2.0, sense::CLICK), Some(pressed));
        assert_eq!(tree.hit(px + 2.0, py + 2.0, sense::CLICK), None);
        assert!(tree.covers(px + 2.0, py + 2.0) && !tree.covers(500.0, 500.0));
        let nodes = tree.nodes(1.0);
        assert_eq!(nodes.len(), 1);
        assert_eq!(
            (nodes[0].id, nodes[0].parent, nodes[0].rect),
            (7, 0, [bx, by, bw, bh])
        );

        // New words: shaped once more, and the button grows; the title is not shaped again.
        let before = text.shapings;
        assert!(tree.set_text(pressed, "Count again"));
        assert!(!tree.set_text(pressed, "Count again"));
        tree.layout(&mut text, 800.0, 600.0, 0.0);
        assert_eq!(text.shapings, before + 1);
        assert!(tree.rect(pressed).expect("shown")[2] > bw);

        // Hidden: gone from the paint order and from the mirror.
        let mut style = tree.style(panel).clone();
        style.display = Display::None;
        tree.set_style(panel, style);
        tree.layout(&mut text, 800.0, 600.0, 0.0);
        assert!(tree.rect(pressed).is_none() && tree.nodes(1.0).is_empty());
    }

    #[test]
    fn a_scrolled_box_clips_moves_and_keeps_the_mirror() {
        let mut text = text();
        let mut tree = Tree::new(Style::default());
        let list = tree.add(
            tree.root(),
            Style {
                flex_direction: FlexDirection::Column,
                size: Size {
                    width: length(100.0),
                    height: length(50.0),
                },
                overflow: taffy::Point {
                    x: taffy::Overflow::Hidden,
                    y: taffy::Overflow::Scroll,
                },
                ..Default::default()
            },
            Element {
                id: 1,
                clip: true,
                access: Some(Access {
                    kind: Kind::Box,
                    name: String::new(),
                    value: String::new(),
                    attrs: vec![("role", "list".into())],
                }),
                ..Default::default()
            },
        );
        let row = Style {
            size: Size {
                width: length(100.0),
                height: length(30.0),
            },
            flex_shrink: 0.0,
            ..Default::default()
        };
        let rows: Vec<_> = (0..4)
            .map(|i| tree.add(list, row.clone(), button(10 + i, "Row")))
            .collect();
        tree.layout(&mut text, 400.0, 300.0, 0.0);
        // Four rows of 30 in a box of 50: 70 to scroll.
        assert_eq!(tree.overflow(list), [0.0, 70.0]);
        // The third row is out of the window: no press reaches it, and its mirror node has no size.
        assert_eq!(tree.hit(5.0, 65.0, sense::CLICK), None);
        let nodes = tree.nodes(2.0);
        assert_eq!(nodes[1].rect, [0.0, 0.0, 200.0, 60.0]);
        assert_eq!((nodes[2].parent, nodes[2].rect[3]), (1, 40.0));
        assert_eq!(nodes[3].rect[3], 0.0);
        // Scrolled by 60: the third row is at the top, without a new layout.
        tree.element_mut(list).scroll = [0.0, 60.0];
        tree.place(0.0);
        assert_eq!(tree.rect(rows[2]), Some([0.0, 0.0, 100.0, 30.0]));
        assert_eq!(tree.hit(5.0, 5.0, sense::CLICK), Some(rows[2]));
    }

    #[test]
    fn opacity_and_moves_reach_what_is_inside_and_a_loop_follows_the_clock() {
        let mut text = text();
        let mut tree = Tree::new(Style::default());
        let size = Size {
            width: length(40.0),
            height: length(10.0),
        };
        let outer = tree.add(
            tree.root(),
            Style {
                size,
                ..Default::default()
            },
            Element {
                opacity: 0.5,
                shift: [0.0, 12.0],
                sense: sense::THROUGH,
                ..Default::default()
            },
        );
        let inner = tree.add(
            outer,
            Style {
                size,
                ..Default::default()
            },
            Element {
                opacity: 0.5,
                sense: sense::CLICK,
                motion: Motion::Slide {
                    period: 1000.0,
                    from: -1.0,
                    to: 1.0,
                },
                ..Default::default()
            },
        );
        tree.layout(&mut text, 100.0, 100.0, 500.0);
        let placed = *tree.placed_of(inner).expect("shown");
        // Half way through the period the slide is half way: at its own place.
        assert_eq!(
            (placed.rect, placed.opacity),
            ([0.0, 12.0, 40.0, 10.0], 0.25)
        );
        assert!(tree.looping);
        // Inside a box that lets the pointer through, nothing takes it.
        assert_eq!(tree.hit(5.0, 15.0, sense::CLICK), None);
        tree.place(0.0);
        assert_eq!(tree.rect(inner).expect("shown")[0], -40.0);
    }
}
