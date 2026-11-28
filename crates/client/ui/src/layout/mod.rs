//! Layout (RUST-PLAN.md 4.2, U-01): the interface as a kept tree of elements laid out by taffy (flex and grid) in
//! CSS pixels. An element has a look (what `paint` draws of its box), maybe a label (measured by `text`), and maybe
//! a role in the ARIA mirror (`a11y`). taffy keeps each node's layout: a changed label or style lays out its own
//! branch again, nothing else.
//!
//! Not here yet (U-02): container-width breakpoints, scroll areas, the global scale in the root (callers lay out in
//! CSS pixels and `paint` multiplies by the pixel ratio), keyed rebuilds.

use crate::a11y::{Node, Role};
use crate::paint::Color;
use crate::text::{self, Text};
use taffy::{AvailableSpace, Display, NodeId, Size, Style, TaffyTree};

pub use taffy;

/// What is drawn of an element's box.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Look {
    #[default]
    None,
    /// A rounded rectangle with an inside border (`border` 0: none).
    Fill {
        color: Color,
        radius: f32,
        border: f32,
        border_color: Color,
    },
    /// A glass panel: the blurred picture behind it under the theme's tint, a 1 px border and a soft shadow.
    Glass { radius: f32 },
}

/// An element's text.
#[derive(Clone, Debug, PartialEq)]
pub struct Label {
    pub text: String,
    pub style: text::Style,
    pub color: Color,
    /// Wrapped at the element's width (else one line).
    pub wrap: bool,
    /// Not drawn (a text field that has the focus: the shell's real field shows the text).
    pub hidden: bool,
}

impl Label {
    pub fn new(text: &str, style: text::Style, color: Color) -> Label {
        Label {
            text: text.into(),
            style,
            color,
            wrap: false,
            hidden: false,
        }
    }
}

/// The mirror's side of an element: its key, role, name and (a form element's) value.
#[derive(Clone, Debug, PartialEq)]
pub struct Access {
    pub id: u32,
    pub role: Role,
    pub name: String,
    pub value: String,
}

/// A node of the interface.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Element {
    pub look: Look,
    pub label: Option<Label>,
    pub access: Option<Access>,
}

/// The kept tree and where its elements were placed.
pub struct Tree {
    taffy: TaffyTree<Element>,
    root: NodeId,
    /// Every shown element in paint order (a parent before its children), with its left, top, width and height
    /// in CSS pixels from the canvas' corner.
    placed: Vec<(NodeId, [f32; 4])>,
    size: [f32; 2],
}

impl Tree {
    /// A tree whose root has `style` (it is given the canvas' size at layout).
    pub fn new(style: Style) -> Tree {
        let mut taffy = TaffyTree::new();
        // (A new leaf in a new tree cannot fail; nor can the edits below on nodes this tree made.)
        let root = taffy.new_leaf(style).expect("a root");
        Tree {
            taffy,
            root,
            placed: Vec::new(),
            size: [0.0; 2],
        }
    }

    pub fn root(&self) -> NodeId {
        self.root
    }

    /// A new last child of `parent`.
    pub fn add(&mut self, parent: NodeId, style: Style, element: Element) -> NodeId {
        let node = self
            .taffy
            .new_leaf_with_context(style, element)
            .expect("a node");
        self.taffy.add_child(parent, node).expect("the parent");
        node
    }

    pub fn element(&self, node: NodeId) -> &Element {
        self.taffy.get_node_context(node).expect("an element")
    }

    /// The element, to change its look or its mirror side (no new layout).
    pub fn element_mut(&mut self, node: NodeId) -> &mut Element {
        self.taffy.get_node_context_mut(node).expect("an element")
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
        self.taffy.mark_dirty(node).expect("the node");
        true
    }

    pub fn style(&self, node: NodeId) -> Style {
        self.taffy.style(node).expect("the node").clone()
    }

    /// The node's style changed: its branch is laid out again.
    pub fn set_style(&mut self, node: NodeId, style: Style) {
        self.taffy.set_style(node, style).expect("the node");
    }

    /// The tree laid out on a canvas of `width` × `height` CSS pixels. Clean branches keep their layout.
    pub fn layout(&mut self, text: &mut Text, width: f32, height: f32) {
        if self.size != [width, height] {
            self.size = [width, height];
            let mut style = self.style(self.root);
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
                        let width = known.width.or(match available.width {
                            AvailableSpace::Definite(w) if label.wrap => Some(w),
                            _ => None,
                        });
                        let shaped =
                            text.shape(&label.text, label.style, width.filter(|_| label.wrap));
                        Size {
                            width: known.width.unwrap_or(shaped.width.ceil()),
                            height: known.height.unwrap_or(shaped.height.ceil()),
                        }
                    },
                )
            })
            .expect("a layout");
        self.placed.clear();
        let mut stack = vec![(self.root, 0.0, 0.0)];
        while let Some((node, x, y)) = stack.pop() {
            if self.taffy.style(node).expect("the node").display == Display::None {
                continue;
            }
            let layout = self.taffy.layout(node).expect("the node");
            let (x, y) = (x + layout.location.x, y + layout.location.y);
            self.placed
                .push((node, [x, y, layout.size.width, layout.size.height]));
            // (Popped in order: the first child first.)
            let children = self.taffy.children(node).expect("the node");
            stack.extend(children.into_iter().rev().map(|c| (c, x, y)));
        }
    }

    /// The shown elements in paint order with their rectangles (CSS pixels), as the last layout placed them.
    pub fn placed(&self) -> impl Iterator<Item = (NodeId, [f32; 4], &Element)> {
        self.placed
            .iter()
            .filter_map(|(node, rect)| Some((*node, *rect, self.taffy.get_node_context(*node)?)))
    }

    /// The node's rectangle (None: not shown).
    pub fn rect(&self, node: NodeId) -> Option<[f32; 4]> {
        self.placed.iter().find(|(n, _)| *n == node).map(|p| p.1)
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

    /// The topmost element with a role under the point (CSS pixels): what a press there is for.
    pub fn hit(&self, x: f32, y: f32) -> Option<NodeId> {
        self.placed()
            .filter(|(_, [l, t, w, h], e)| {
                e.access.is_some() && x >= *l && x < l + w && y >= *t && y < t + h
            })
            .last()
            .map(|(node, ..)| node)
    }

    /// Whether the point is on a drawn part of the interface (else it is the scene's).
    pub fn covers(&self, x: f32, y: f32) -> bool {
        self.placed().any(|(_, [l, t, w, h], e)| {
            e.look != Look::None && x >= l && x < l + w && y >= t && y < t + h
        })
    }

    /// The mirror's nodes: every shown element with a role.
    pub fn nodes(&self) -> Vec<Node> {
        self.placed()
            .filter_map(|(_, rect, e)| {
                let access = e.access.as_ref()?;
                Some(Node {
                    id: access.id,
                    role: access.role.clone(),
                    name: access.name.clone(),
                    value: access.value.clone(),
                    rect,
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::tests::text;
    use taffy::prelude::*;

    const INK: Color = [0.1, 0.1, 0.1, 1.0];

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
                look: Look::Glass { radius: 14.0 },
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
        let button = tree.add(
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
            Element {
                look: Look::Fill {
                    color: [0.36, 0.49, 0.98, 1.0],
                    radius: 10.0,
                    border: 0.0,
                    border_color: [0.0; 4],
                },
                label: Some(Label::new("Count", text::Style::new(12.0, 600), INK)),
                access: Some(Access {
                    id: 1,
                    role: Role::Button,
                    name: "Count".into(),
                    value: String::new(),
                }),
            },
        );
        tree.layout(&mut text, 800.0, 600.0);
        let [px, py, pw, ph] = tree.rect(panel).expect("shown");
        assert_eq!((px, py, pw), (20.0, 20.0, 240.0));
        let [tx, ty, _, th] = tree.rect(title).expect("shown");
        assert_eq!((tx, ty), (32.0, 32.0));
        assert_eq!(th, (13.0f32 * 1.4).ceil());
        let [bx, by, bw, bh] = tree.rect(button).expect("shown");
        assert_eq!((bx, by), (32.0, 32.0 + th + 8.0));
        let label = text.shape("Count", text::Style::new(12.0, 600), None).width;
        assert_eq!(bw, label.ceil() + 24.0);
        assert_eq!(ph, 12.0 + th + 8.0 + bh + 12.0);

        // The press is the button's inside it, the panel's beside it (no role: nobody's), the scene's outside.
        assert_eq!(tree.hit(bx + 2.0, by + 2.0), Some(button));
        assert_eq!(tree.hit(px + 2.0, py + 2.0), None);
        assert!(tree.covers(px + 2.0, py + 2.0) && !tree.covers(500.0, 500.0));
        let nodes = tree.nodes();
        assert_eq!(nodes.len(), 1);
        assert_eq!((nodes[0].id, nodes[0].rect), (1, [bx, by, bw, bh]));

        // New words: shaped once more, and the button grows; the title is not shaped again.
        let before = text.shapings;
        assert!(tree.set_text(button, "Count again"));
        assert!(!tree.set_text(button, "Count again"));
        tree.layout(&mut text, 800.0, 600.0);
        assert_eq!(text.shapings, before + 1);
        assert!(tree.rect(button).expect("shown")[2] > bw);

        // Hidden: gone from the paint order and from the mirror.
        let mut style = tree.style(panel);
        style.display = Display::None;
        tree.set_style(panel, style);
        tree.layout(&mut text, 800.0, 600.0);
        assert!(tree.rect(button).is_none() && tree.nodes().is_empty());
    }
}
