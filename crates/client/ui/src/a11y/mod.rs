//! The ARIA mirror's model (RUST-PLAN.md 4.2, U-01, U-02): what the shell shows of the interface to screen readers
//! and to Playwright. One node a widget, with its kind, text, value, attributes (role, states, classes, data), its
//! parent node and its place in CSS pixels; `Mirror::diff` says what changed since the shell was last told. The
//! shell (`client-shell/src/mirror.rs`) makes one transparent element a node over the widget: a `<button>`, a real
//! `<input>` for a text field or a range, a real `<select>`, a `<div>` for a group, a dialog or a live region.
//!
//! Rates: buttons and boxes are told at most every `INTERVAL_MS` (10 Hz). Form elements are told at once: the
//! tools read `.value` right after they act, and the text field is the real `<input>` while it has the focus, so
//! its rectangle must follow the drawn field without a tick's delay. So is a node whose attributes changed (a
//! state: `aria-checked`, `aria-pressed`, `disabled`): places and words wait for the tick, states do not.
//!
//! A value the shell reported (typed, or moved by the arrow keys) is `heard`, not told back, and a change of
//! anything else leaves the element's value alone: an echo arriving after the next keystroke would undo it.
//!
//! The focus is the browser's: Tab walks the mirror's elements in their order (the paint order, kept by
//! `Op::Order`), and the shell reports where it went (`Heard::Focus`). Where the interface moves it itself (arrow
//! keys in a radio group, a dialog opening), it asks with `Mirror::focus`.

use std::collections::BTreeMap;

/// At most one change of the slow nodes in this many milliseconds.
pub const INTERVAL_MS: f64 = 100.0;

/// What element a node is in the browser.
#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    /// A `<button>` whose text is the node's name: a pointer press goes on by its coordinates, a keyboard or
    /// assistive click activates the node. A `role` attribute makes it a switch, a radio, a tab, a menu item.
    Button,
    /// A real `<input>` (`type` attribute: text, search, number; text without one). While it has the focus it is
    /// the field (caret, selection, composition, paste): the shell sets its text in the face at `size` CSS pixels
    /// and `weight`, in `color` (0xRRGGBB), `pad` pixels from the left edge. `live`: the element shows its text
    /// and the interface does not draw it. (The interface says so, on the focus the shell reported: the hand-over
    /// is then one frame of both, never one of neither.)
    Text {
        size: f32,
        weight: u16,
        color: u32,
        pad: f32,
        live: bool,
    },
    /// A real `<input type="range">`: arrow keys move it in the browser and the value comes back.
    Range { min: f64, max: f64, step: f64 },
    /// A `<div>`: with a `role` a group, a dialog, a list, a live region (`role="status"`: its name is read when
    /// it changes); its name is its text unless an `aria-label` attribute names it.
    Box,
    /// A real `<select>`: its options are the lines of the `options` attribute, its value the chosen one's index.
    Select,
    /// A `<div>` holding an `<svg class="ghost">` of one `<path>` whose data is the node's name (CSS px from the
    /// node's corner), unfilled and unstroked: a drawing the tools look for (a mountain's ghost); the interface
    /// draws it.
    Path,
}

impl Kind {
    /// A real form element: told at once.
    fn form(&self) -> bool {
        matches!(self, Kind::Text { .. } | Kind::Range { .. } | Kind::Select)
    }
}

/// A widget as the mirror shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    /// The widget's key: the same as long as the widget lives. Never 0.
    pub id: u32,
    /// The node it is inside (0: the mirror's root).
    pub parent: u32,
    pub kind: Kind,
    /// A button's or a box's text; a form element's accessible name.
    pub name: String,
    /// A form element's value.
    pub value: String,
    /// Left, top, width, height in CSS pixels.
    pub rect: [f32; 4],
    /// Attributes as they are set on the element.
    pub attrs: Vec<(&'static str, String)>,
}

/// A change for the shell.
#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    /// A node made, or changed (the whole node: they are small). `value`: the element's value is to be set (the
    /// node is new, or the interface changed the value). Without it the element keeps what it holds: what was
    /// typed since may be newer than what the interface knew when it said this.
    Set {
        node: Node,
        value: bool,
    },
    Remove(u32),
    /// The children of a node (0: the root) in their order, which is the order Tab walks them in.
    Order(u32, Vec<u32>),
    /// The browser's focus goes to the node (0: to none).
    Focus(u32),
}

/// What happened on a mirror element, as the shell reports it.
#[derive(Clone, Debug, PartialEq)]
pub enum Heard {
    /// A keyboard or assistive click on a button.
    Activate(u32),
    /// A form element's value after an `input` event.
    Value(u32, String),
    /// The node took the focus, or lost it.
    Focus(u32, bool),
    /// A composition (an IME's) began in a text field, or ended.
    Composing(u32, bool),
}

/// What the shell was told.
#[derive(Debug, Default)]
pub struct Mirror {
    told: BTreeMap<u32, Node>,
    orders: BTreeMap<u32, Vec<u32>>,
    /// When the slow nodes were last told.
    slow_at: Option<f64>,
    /// A focus asked for and not told yet (its node may wait for its tick).
    focus: Option<u32>,
}

impl Mirror {
    /// The browser's focus is to go to node `id` (0: to none), once the shell has the node.
    pub fn focus(&mut self, id: u32) {
        self.focus = Some(id);
    }

    /// The changes to tell at `now` (ms) for the interface's `nodes` (a parent before its children, siblings in
    /// their order), and whether slower ones wait for their tick (the caller asks again within `INTERVAL_MS`).
    pub fn diff(&mut self, now: f64, nodes: &[Node]) -> (Vec<Op>, bool) {
        let due = self.slow_at.is_none_or(|at| now - at >= INTERVAL_MS);
        let mut ops = Vec::new();
        let mut waiting = false;
        let mut orders: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
        for node in nodes {
            orders.entry(node.parent).or_default().push(node.id);
            let told = self.told.get(&node.id);
            if told == Some(node) {
                continue;
            }
            // (A node inside one the shell does not have yet waits with it.)
            let parent = node.parent == 0 || self.told.contains_key(&node.parent);
            // (A state that flipped, `aria-checked`, `disabled`: the tools read it right after they act.)
            let state = told.is_some_and(|t| t.attrs != node.attrs);
            if parent && (due || node.kind.form() || state) {
                let value = told.is_none_or(|t| t.value != node.value);
                self.told.insert(node.id, node.clone());
                ops.push(Op::Set {
                    node: node.clone(),
                    value,
                });
            } else {
                waiting = true;
            }
        }
        let gone: Vec<u32> = self
            .told
            .keys()
            .filter(|id| !nodes.iter().any(|n| n.id == **id))
            .copied()
            .collect();
        for id in gone {
            if due || self.told[&id].kind.form() {
                self.told.remove(&id);
                self.orders.remove(&id);
                ops.push(Op::Remove(id));
            } else {
                waiting = true;
            }
        }
        for (parent, order) in orders {
            if self.orders.get(&parent) == Some(&order) {
                continue;
            }
            if order.iter().all(|id| self.told.contains_key(id)) {
                ops.push(Op::Order(parent, order.clone()));
                self.orders.insert(parent, order);
            }
        }
        if let Some(id) = self.focus
            && (id == 0 || self.told.contains_key(&id))
        {
            self.focus = None;
            ops.push(Op::Focus(id));
        } else if self.focus.is_some() {
            waiting = true;
        }
        if due && !ops.is_empty() {
            self.slow_at = Some(now);
        }
        (ops, waiting)
    }

    /// The shell reported node `id`'s value: it is what the element holds, so it is not told back.
    pub fn heard(&mut self, id: u32, value: &str) {
        if let Some(node) = self.told.get_mut(&id) {
            node.value = value.to_string();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(id: u32, kind: Kind, name: &str, value: &str) -> Node {
        Node {
            id,
            parent: 0,
            kind,
            name: name.into(),
            value: value.into(),
            rect: [10.0, 20.0, 80.0, 24.0],
            attrs: Vec::new(),
        }
    }

    fn set(node: &Node, value: bool) -> Op {
        Op::Set {
            node: node.clone(),
            value,
        }
    }

    const RANGE: Kind = Kind::Range {
        min: 0.0,
        max: 100.0,
        step: 1.0,
    };

    #[test]
    fn only_changes_are_told_and_slow_nodes_at_ten_hertz() {
        let mut m = Mirror::default();
        let mut nodes = vec![
            node(1, Kind::Button, "Count", ""),
            node(2, RANGE, "Volume", "40"),
            node(3, Kind::Box, "Pressed 0 times", ""),
        ];
        let (ops, waiting) = m.diff(0.0, &nodes);
        assert_eq!(ops.len(), 4);
        assert_eq!(ops[3], Op::Order(0, vec![1, 2, 3]));
        assert!(!waiting);
        assert_eq!(m.diff(10.0, &nodes), (vec![], false));
        // 30 ms later the status and the range change: the range is told at once, the status waits for its tick.
        nodes[1].value = "41".into();
        nodes[2].name = "Pressed 1 times".into();
        let (ops, waiting) = m.diff(30.0, &nodes);
        assert_eq!(ops, [set(&nodes[1], true)]);
        assert!(waiting);
        let (ops, waiting) = m.diff(100.0, &nodes);
        assert_eq!(ops, [set(&nodes[2], false)]);
        assert!(!waiting);
        // 10 ms after that tick the button is pressed down and moves: its state is told at once (with its place).
        nodes[0].attrs = vec![("aria-pressed", "true".into())];
        nodes[0].rect[1] += 1.0;
        assert_eq!(m.diff(110.0, &nodes), (vec![set(&nodes[0], false)], false));
        // A move alone waits.
        nodes[0].rect[1] += 1.0;
        assert_eq!(m.diff(120.0, &nodes), (vec![], true));
        assert_eq!(m.diff(210.0, &nodes).0, [set(&nodes[0], false)]);
        // A widget that went is removed, and the order of the rest is told.
        nodes.remove(0);
        assert_eq!(
            m.diff(350.0, &nodes).0,
            [Op::Remove(1), Op::Order(0, vec![2, 3])]
        );
    }

    #[test]
    fn a_value_the_shell_reported_is_not_told_back() {
        let mut m = Mirror::default();
        let mut nodes = vec![node(
            7,
            Kind::Text {
                size: 12.0,
                weight: 500,
                color: 0x1c2430,
                pad: 8.0,
                live: false,
            },
            "Street name",
            "",
        )];
        m.diff(0.0, &nodes);
        // Typed in the browser: the client takes the value, the mirror knows the element holds it.
        m.heard(7, "Bench");
        nodes[0].value = "Bench".into();
        assert_eq!(m.diff(5.0, &nodes), (vec![], false));
        // Set by the game: told, at once.
        nodes[0].value = "Bench Street".into();
        assert_eq!(m.diff(6.0, &nodes).0, [set(&nodes[0], true)]);
        // The field moved (a scrolling panel): told at once, not on the tick, and its value is left alone.
        nodes[0].rect[1] += 3.0;
        assert_eq!(m.diff(7.0, &nodes).0, [set(&nodes[0], false)]);
    }

    #[test]
    fn children_follow_their_parent_and_a_focus_waits_for_its_node() {
        let mut m = Mirror::default();
        let mut nodes = vec![node(1, Kind::Button, "Open", "")];
        m.diff(0.0, &nodes);
        // 20 ms later a dialog opens with a field in it and asks for the focus on the field: the field is a form
        // element, but its dialog waits for the tick, and so do the field and the focus.
        let mut dialog = node(2, Kind::Box, "", "");
        dialog.attrs = vec![("role", "dialog".into())];
        let mut field = node(
            3,
            Kind::Text {
                size: 12.0,
                weight: 500,
                color: 0,
                pad: 8.0,
                live: false,
            },
            "Name",
            "",
        );
        field.parent = 2;
        nodes.extend([dialog, field]);
        m.focus(3);
        assert_eq!(m.diff(20.0, &nodes), (vec![], true));
        let (ops, waiting) = m.diff(100.0, &nodes);
        assert_eq!(
            ops,
            [
                set(&nodes[1], true),
                set(&nodes[2], true),
                Op::Order(0, vec![1, 2]),
                Op::Order(2, vec![3]),
                Op::Focus(3),
            ]
        );
        assert!(!waiting);
    }
}
