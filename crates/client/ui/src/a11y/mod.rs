//! The ARIA mirror's model (RUST-PLAN.md 4.2, U-01): what the shell shows of the interface to screen readers and to
//! Playwright. One node a widget, with its role, name, value and place in CSS pixels; `Mirror::diff` says what
//! changed since the shell was last told. The shell (`client-shell/src/mirror.rs`) makes one transparent element a
//! node over the widget: a `<button>`, a real `<input>` for a text field or a range, a live region for a status.
//!
//! Rates: buttons, statuses and groups are told at most every `INTERVAL_MS` (10 Hz). Form elements are told at
//! once: the tools read `.value` right after they act, and the text field is the real `<input>` while it has the
//! focus, so its rectangle must follow the drawn field without a tick's delay.
//!
//! A value the shell reported (typed, or moved by the arrow keys) is `heard`, not told back, and a change of
//! anything else leaves the element's value alone: an echo arriving after the next keystroke would undo it.

use std::collections::BTreeMap;

/// At most one change of the slow nodes in this many milliseconds.
pub const INTERVAL_MS: f64 = 100.0;

/// What a node is to the browser.
#[derive(Clone, Debug, PartialEq)]
pub enum Role {
    /// A `<button>`: a pointer press goes on by its coordinates, a keyboard or assistive click activates the node.
    Button,
    /// A real `<input type="text">`. While it has the focus it is the field (caret, selection, composition, paste):
    /// the shell sets its text in the face at `size` CSS pixels and `weight`, in `color` (0xRRGGBB), `pad` pixels
    /// from the left edge. `live`: the element shows its text and the interface does not draw it. (The interface
    /// says so, on the focus the shell reported: the hand-over is then one frame of both, never one of neither.)
    TextField {
        size: f32,
        weight: u16,
        color: u32,
        pad: f32,
        live: bool,
    },
    /// A real `<input type="range">`: arrow keys move it in the browser and the value comes back.
    Range { min: f64, max: f64, step: f64 },
    /// A live region (`role="status"`): its name is read when it changes.
    Status,
    /// A named group of widgets (`role="group"`).
    Group,
}

impl Role {
    /// A real form element: told at once.
    fn form(&self) -> bool {
        matches!(self, Role::TextField { .. } | Role::Range { .. })
    }
}

/// A widget as the mirror shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    /// The widget's key: the same as long as the widget lives.
    pub id: u32,
    pub role: Role,
    /// The accessible name.
    pub name: String,
    /// A form element's value.
    pub value: String,
    /// Left, top, width, height in CSS pixels.
    pub rect: [f32; 4],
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
}

/// What the shell was told.
#[derive(Debug, Default)]
pub struct Mirror {
    told: BTreeMap<u32, Node>,
    /// When the slow nodes were last told.
    slow_at: Option<f64>,
}

impl Mirror {
    /// The changes to tell at `now` (ms) for the interface's `nodes`, and whether slower ones wait for their tick
    /// (the caller asks again within `INTERVAL_MS`).
    pub fn diff(&mut self, now: f64, nodes: &[Node]) -> (Vec<Op>, bool) {
        let due = self.slow_at.is_none_or(|at| now - at >= INTERVAL_MS);
        let mut ops = Vec::new();
        let mut waiting = false;
        for node in nodes {
            let told = self.told.get(&node.id);
            if told == Some(node) {
                continue;
            }
            if due || node.role.form() {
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
            if due || self.told[&id].role.form() {
                self.told.remove(&id);
                ops.push(Op::Remove(id));
            } else {
                waiting = true;
            }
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

    fn node(id: u32, role: Role, name: &str, value: &str) -> Node {
        Node {
            id,
            role,
            name: name.into(),
            value: value.into(),
            rect: [10.0, 20.0, 80.0, 24.0],
        }
    }

    fn set(node: &Node, value: bool) -> Op {
        Op::Set {
            node: node.clone(),
            value,
        }
    }

    const RANGE: Role = Role::Range {
        min: 0.0,
        max: 100.0,
        step: 1.0,
    };

    #[test]
    fn only_changes_are_told_and_slow_nodes_at_ten_hertz() {
        let mut m = Mirror::default();
        let mut nodes = vec![
            node(1, Role::Button, "Count", ""),
            node(2, RANGE, "Volume", "40"),
            node(3, Role::Status, "Pressed 0 times", ""),
        ];
        let (ops, waiting) = m.diff(0.0, &nodes);
        assert_eq!(ops.len(), 3);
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
        // A widget that went is removed.
        nodes.remove(0);
        assert_eq!(m.diff(250.0, &nodes).0, [Op::Remove(1)]);
    }

    #[test]
    fn a_value_the_shell_reported_is_not_told_back() {
        let mut m = Mirror::default();
        let mut nodes = vec![node(
            7,
            Role::TextField {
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
}
