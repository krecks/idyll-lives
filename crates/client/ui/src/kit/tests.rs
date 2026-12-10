use super::*;
use crate::a11y::{Heard, Node};
use crate::text::tests::text;

const CANVAS: Canvas = Canvas {
    width: 800.0,
    height: 600.0,
    ratio: 2.0,
};

fn clock() -> f64 {
    0.0
}

/// What the test screen shows.
#[derive(Default)]
struct State {
    count: u32,
    on: bool,
    checked: bool,
    speed: usize,
    tab: usize,
    volume: f64,
    name: String,
    look: usize,
    dialog: bool,
    ask: bool,
    answer: Option<bool>,
    menu: bool,
    picked: Option<usize>,
    order: Vec<&'static str>,
    generation: u64,
    panel_builds: u32,
    wide: usize,
    submitted: u32,
    toast: bool,
    /// Nothing that loops is shown.
    quiet: bool,
}

fn screen(b: &mut Build, s: &mut State) {
    b.with(El::column().gap(8.0).pad(16.0).w(360.0), |b| {
        if b.button(Button::new("Count").tip("Counts one up")).clicked {
            s.count += 1;
        }
        b.add(
            El::text(
                &format!("Pressed {} times", s.count),
                theme::SMALL,
                theme::TEXT_MUTED,
            )
            .access(Kind::Box, &format!("Pressed {} times", s.count))
            .role("status"),
        );
        b.toggle("One-way", &mut s.on);
        b.checkbox("Autosave", &mut s.checked);
        b.segmented(
            "Speed",
            &[
                ("Pause", false),
                ("Play", false),
                ("Fast", true),
                ("Faster", false),
            ],
            &mut s.speed,
            true,
        );
        b.tabs("Pages", &["Needs", "Skills", "Phone"], &mut s.tab, false);
        b.slider("Volume", &mut s.volume, 0.0, 100.0, 1.0);
        let typed = b.field(Field::new("Street name").placeholder("A name"), &mut s.name);
        s.submitted += u32::from(typed.submitted);
        b.select("Look", &["Soft", "Sharp", "Plain"], &mut s.look);
        b.meter("Hunger", 0.4, theme::GOOD, "40 %, fine");
        if !s.quiet {
            b.busy("Building the town", Some(0.5));
        }
        if b.button(Button::new("Settings")).clicked {
            s.dialog = true;
        }
        if b.button(Button::new("Delete")).clicked {
            s.ask = true;
        }
        let more = b.button(Button::new("More"));
        if more.clicked {
            s.menu = !s.menu;
        }
        if let (true, Some(anchor)) = (s.menu, more.rect) {
            let entries = [
                ("Rename", None, true),
                ("Sell", None, false),
                ("Move out", None, true),
            ];
            if let Some(out) = b.menu("More", anchor, Side::Below, Some(more.id), &entries) {
                s.picked = out.or(s.picked);
                s.menu = false;
            }
        }
        b.memo(s.generation, El::column().key("panel"), |b| {
            s.panel_builds += 1;
            s.wide = b.breakpoint(&[300.0, 500.0]);
            b.label("Household", theme::TITLE, theme::TEXT);
        });
        let names = s.order.clone();
        if let Some((from, to)) = b.reorder(El::column().key("goals"), &names, 30.0, |b, i| {
            b.label(names[i], theme::BODY, theme::TEXT);
        }) {
            let moved = s.order.remove(from);
            s.order.insert(to, moved);
        }
        if s.toast {
            b.toast("Saved");
        }
    });
    if s.dialog {
        s.dialog = !b.modal("Settings", 420.0, |b| {
            b.field(Field::new("Save name"), &mut s.name);
            b.button(Button::new("Reset this page"));
        });
    }
    if s.ask {
        s.answer = b.confirm(
            "Delete the save?",
            "It cannot be brought back.",
            "Delete",
            true,
        );
        s.ask = s.answer.is_none();
    }
}

struct Page {
    ui: Ui,
    state: State,
    now: f64,
    /// Every op the mirror was told.
    ops: Vec<Op>,
}

impl Page {
    fn new() -> Page {
        let mut page = Page {
            ui: Ui::new(text()),
            state: State {
                volume: 40.0,
                order: vec!["Cook", "Read", "Jog"],
                ..State::default()
            },
            now: 0.0,
            ops: Vec::new(),
        };
        page.frame();
        page
    }

    /// A frame 200 ms on (past the mirror's tick and the fast transitions).
    fn frame(&mut self) -> Out {
        self.step(200.0)
    }

    fn step(&mut self, ms: f64) -> Out {
        self.now += ms;
        let state = &mut self.state;
        let out = self
            .ui
            .frame(self.now, CANVAS, clock, &mut |b| screen(b, state));
        self.ops.extend(out.ops.iter().cloned());
        out
    }

    fn nodes(&self) -> Vec<Node> {
        self.ui.tree.nodes(self.ui.scale())
    }

    /// The mirror node with `name` as its text or its `aria-label`, and this role (a button without a role
    /// attribute is a `button`).
    fn node(&self, role: &str, name: &str) -> Node {
        self.find(role, name)
            .unwrap_or_else(|| panic!("no {role} named {name}"))
    }

    fn find(&self, role: &str, name: &str) -> Option<Node> {
        self.nodes().into_iter().find(|n| {
            let attr = |a: &str| {
                n.attrs
                    .iter()
                    .find(|(k, _)| *k == a)
                    .map(|(_, v)| v.as_str())
            };
            let is = attr("role").unwrap_or(match n.kind {
                Kind::Button => "button",
                Kind::Text { .. } => "textbox",
                Kind::Range { .. } => "slider",
                Kind::Select => "combobox",
                Kind::Box | Kind::Path => "",
            });
            is == role && (attr("aria-label").unwrap_or(&n.name) == name)
        })
    }

    fn attr(&self, role: &str, name: &str, attr: &str) -> Option<String> {
        self.node(role, name)
            .attrs
            .into_iter()
            .find(|(k, _)| *k == attr)
            .map(|(_, v)| v)
    }

    /// A press and release in the middle of the node.
    fn click(&mut self, role: &str, name: &str) {
        let [x, y, w, h] = self.node(role, name).rect;
        let (x, y) = (x + w / 2.0, y + h / 2.0);
        self.ui.pointer(Pointer::Move, x, y, -1);
        assert!(
            self.ui.pointer(Pointer::Down, x, y, 0),
            "{name} takes the press"
        );
        self.ui.pointer(Pointer::Up, x, y, 0);
        self.frame();
    }

    /// The browser's focus goes to the node, as Tab or a tool would move it.
    fn focus(&mut self, role: &str, name: &str) -> u32 {
        let id = self.node(role, name).id;
        self.ui.heard(Heard::Focus(id, true));
        self.frame();
        id
    }

    fn key(&mut self, key: &str) -> bool {
        let took = self.ui.key(key, self.ui.text_focused());
        self.frame();
        took
    }
}

#[test]
fn every_widget_has_its_element_role_and_name_in_the_mirror() {
    let page = Page::new();
    for (role, name) in [
        ("button", "Count"),
        ("status", "Pressed 0 times"),
        ("switch", "One-way"),
        ("checkbox", "Autosave"),
        ("radiogroup", "Speed"),
        ("radio", "Play"),
        ("tablist", "Pages"),
        ("tab", "Skills"),
        ("slider", "Volume"),
        ("textbox", "Street name"),
        ("combobox", "Look"),
        ("progressbar", "Hunger"),
        ("status", ""),
        ("progressbar", "Building the town"),
        ("button", "Move Cook"),
    ] {
        page.node(role, name);
    }
    // States and values as the tools' selectors read them.
    assert_eq!(
        page.attr("switch", "One-way", "aria-checked").as_deref(),
        Some("false")
    );
    assert_eq!(
        page.attr("radio", "Pause", "aria-checked").as_deref(),
        Some("true")
    );
    assert_eq!(page.attr("radio", "Fast", "disabled").as_deref(), Some(""));
    assert_eq!(
        page.attr("tab", "Needs", "aria-selected").as_deref(),
        Some("true")
    );
    assert_eq!(
        page.attr("progressbar", "Hunger", "aria-valuenow")
            .as_deref(),
        Some("40")
    );
    assert_eq!(
        page.attr("progressbar", "Hunger", "aria-valuetext")
            .as_deref(),
        Some("40 %, fine")
    );
    assert_eq!(
        page.attr("combobox", "Look", "options").as_deref(),
        Some("Soft\nSharp\nPlain")
    );
    assert_eq!(
        page.attr("button", "Count", "aria-description").as_deref(),
        Some("Counts one up")
    );
    assert_eq!(page.node("slider", "Volume").value, "40");
    assert_eq!(page.node("combobox", "Look").value, "0");
    // A radio is inside its group, the group's one tab stop on the chosen one.
    let group = page.node("radiogroup", "Speed");
    assert_eq!(page.node("radio", "Play").parent, group.id);
    assert_eq!(
        page.attr("radio", "Pause", "tabindex").as_deref(),
        Some("0")
    );
    assert_eq!(
        page.attr("radio", "Play", "tabindex").as_deref(),
        Some("-1")
    );
    // Everything the shell was told so far came with its place and order.
    assert!(page.ops.iter().any(|op| matches!(op, Op::Order(0, _))));
}

#[test]
fn a_press_clicks_and_the_keyboard_activates() {
    let mut page = Page::new();
    page.click("button", "Count");
    assert_eq!(page.state.count, 1);
    page.node("status", "Pressed 1 times");
    // Enter on the focused button is the browser's click on its mirror element.
    let id = page.focus("button", "Count");
    page.ui.heard(Heard::Activate(id));
    page.frame();
    assert_eq!(page.state.count, 2);
    // A press that leaves the button before it is let go clicks nothing.
    let [x, y, w, h] = page.node("button", "Count").rect;
    page.ui.pointer(Pointer::Down, x + w / 2.0, y + h / 2.0, 0);
    assert!(
        page.ui.pointer(Pointer::Move, x + w + 200.0, y, -1),
        "held: still the button's"
    );
    page.ui.pointer(Pointer::Up, x + w + 200.0, y, 0);
    page.frame();
    assert_eq!(page.state.count, 2);
    // Beside the column the pointer is the scene's.
    assert!(!page.ui.pointer(Pointer::Move, 700.0, 300.0, -1));
    assert!(!page.ui.pointer(Pointer::Down, 700.0, 300.0, 0));
    page.ui.pointer(Pointer::Up, 700.0, 300.0, 0);
}

#[test]
fn switches_boxes_and_choices_flip_and_arrow_keys_step_through_a_group() {
    let mut page = Page::new();
    page.click("switch", "One-way");
    assert!(page.state.on);
    assert_eq!(
        page.attr("switch", "One-way", "aria-checked").as_deref(),
        Some("true")
    );
    page.click("checkbox", "Autosave");
    assert!(page.state.checked);
    page.click("radio", "Play");
    assert_eq!(page.state.speed, 1);
    // A disabled option takes no press.
    let [x, y, w, h] = page.node("radio", "Fast").rect;
    page.ui.pointer(Pointer::Down, x + w / 2.0, y + h / 2.0, 0);
    page.ui.pointer(Pointer::Up, x + w / 2.0, y + h / 2.0, 0);
    page.frame();
    assert_eq!(page.state.speed, 1);
    // → from Play passes over Fast to Faster, and the focus goes with it; → again wraps to Pause.
    page.focus("radio", "Play");
    page.ops.clear();
    assert!(page.key("ArrowRight"));
    assert_eq!(page.state.speed, 3);
    let faster = page.node("radio", "Faster").id;
    assert!(page.ops.contains(&Op::Focus(faster)), "{:?}", page.ops);
    assert_eq!(
        page.attr("radio", "Faster", "tabindex").as_deref(),
        Some("0")
    );
    page.key("ArrowRight");
    assert_eq!(page.state.speed, 0);
    page.key("End");
    assert_eq!(page.state.speed, 3);
    // Tabs the same.
    page.focus("tab", "Needs");
    page.key("ArrowLeft");
    assert_eq!(page.state.tab, 2);
    // A key nobody of the interface takes is left to the game.
    assert!(!page.key("j"));
    // The focus shows after a key: the last quads are the ring.
    assert!(page.ui.keyboard);
}

#[test]
fn a_slider_follows_the_pointer_and_the_browsers_value() {
    let mut page = Page::new();
    let [x, y, w, h] = page.node("slider", "Volume").rect;
    // A press at three quarters of the track (the thumb's middle runs from 8 to width - 8).
    let at = x + 8.0 + (w - 16.0) * 0.75;
    page.ui.pointer(Pointer::Down, at, y + h / 2.0, 0);
    page.frame();
    assert_eq!(page.state.volume, 75.0);
    // Dragged past the end, outside the box: it stays the slider's.
    page.ui.pointer(Pointer::Move, x + w + 80.0, y + 90.0, -1);
    page.frame();
    assert_eq!(page.state.volume, 100.0);
    page.ui.pointer(Pointer::Up, x + w + 80.0, y + 90.0, 0);
    page.frame();
    assert_eq!(page.node("slider", "Volume").value, "100");
    // The arrow keys move the real range in the browser; its value comes back and is not told again.
    let id = page.node("slider", "Volume").id;
    page.ops.clear();
    page.ui.heard(Heard::Value(id, "43".into()));
    page.frame();
    assert_eq!(page.state.volume, 43.0);
    assert!(
        !page
            .ops
            .iter()
            .any(|op| matches!(op, Op::Set { node, value: true } if node.id == id)),
        "{:?}",
        page.ops
    );
}

#[test]
fn a_text_field_is_the_browsers_while_it_has_the_focus() {
    let mut page = Page::new();
    let id = page.node("textbox", "Street name").id;
    let field = |page: &Page| {
        let (_, e) = page
            .ui
            .tree
            .placed()
            .find(|(_, e)| mirror_id(e.id) == id)
            .expect("the field");
        e.clone()
    };
    // Empty and without the focus: the placeholder is drawn.
    let label = field(&page).label.expect("a label");
    assert_eq!((label.text.as_str(), label.hidden), ("A name", false));
    page.focus("textbox", "Street name");
    assert!(page.ui.text_focused());
    assert!(matches!(
        page.node("textbox", "Street name").kind,
        Kind::Text { live: true, .. }
    ));
    assert!(field(&page).label.expect("a label").hidden);
    // Typed: the value is the screen's; Enter submits; a key typed there is not the game's.
    page.ui.heard(Heard::Value(id, "Bench Street".into()));
    page.frame();
    assert_eq!(page.state.name, "Bench Street");
    assert!(page.key("j"));
    assert!(page.key("Enter"));
    assert_eq!(page.state.submitted, 1);
    // Escape gives the focus up.
    page.ops.clear();
    assert!(page.key("Escape"));
    assert!(page.ops.contains(&Op::Focus(0)), "{:?}", page.ops);
    page.ui.heard(Heard::Focus(id, false));
    page.frame();
    assert!(!page.ui.text_focused());
    let label = field(&page).label.expect("a label");
    assert_eq!((label.text.as_str(), label.hidden), ("Bench Street", false));
}

#[test]
fn a_select_opens_its_list_and_takes_the_browsers_choice() {
    let mut page = Page::new();
    page.click("combobox", "Look");
    page.frame();
    let list = page.node("listbox", "Look");
    // The list sits under the select, and it is as wide at least.
    let select = page.node("combobox", "Look").rect;
    assert_eq!(list.rect[1], select[1] + select[3] + 6.0);
    assert!(list.rect[2] >= select[2]);
    page.click("option", "Sharp");
    assert_eq!(page.state.look, 1);
    page.step(400.0);
    assert!(
        page.find("listbox", "Look").is_none(),
        "closed after the pick"
    );
    // The tools set the real select: its value is the option's index.
    let id = page.node("combobox", "Look").id;
    page.ui.heard(Heard::Value(id, "2".into()));
    page.frame();
    assert_eq!(page.state.look, 2);
    // Open again, a press beside it closes it without a choice; so does Escape.
    page.click("combobox", "Look");
    page.node("listbox", "Look");
    page.click("button", "Count");
    page.step(400.0);
    assert!(page.find("listbox", "Look").is_none());
    assert_eq!(page.state.look, 2);
    page.click("combobox", "Look");
    assert!(page.key("Escape"));
    page.step(400.0);
    assert!(page.find("listbox", "Look").is_none());
}

#[test]
fn a_dialog_takes_the_focus_keeps_it_and_gives_it_back() {
    let mut page = Page::new();
    let opener = page.focus("button", "Settings");
    page.ops.clear();
    page.ui.heard(Heard::Activate(opener));
    page.frame();
    assert!(page.ui.modal());
    let dialog = page.node("dialog", "Settings");
    assert_eq!(dialog.rect, [0.0, 0.0, 800.0, 600.0]);
    // The focus went into it: its first button.
    let close = page.node("button", "Close");
    assert!(page.ops.contains(&Op::Focus(close.id)), "{:?}", page.ops);
    // What is outside it is inert; what is inside is its child.
    let nodes = page.nodes();
    let inert = |n: &Node| {
        page.ops.iter().any(
        |op| matches!(op, Op::Set { node, .. } if node.id == n.id && node.attrs.iter().any(|a| a.0 == "inert")),
    )
    };
    let count = nodes
        .iter()
        .find(|n| n.name == "Count")
        .expect("the button");
    assert!(
        nodes
            .iter()
            .filter(|n| n.parent == 0 && n.id != dialog.id)
            .all(inert)
    );
    assert!(!inert(&dialog) && count.parent != dialog.id);
    assert_eq!(
        page.node("button", "Reset this page").parent,
        page.node("textbox", "Save name").parent
    );
    // A press on what is behind it reaches nothing there.
    let before = page.state.count;
    let [x, y, w, h] = count.rect;
    assert!(page.ui.pointer(Pointer::Down, x + w / 2.0, y + h / 2.0, 0));
    page.ui.pointer(Pointer::Up, x + w / 2.0, y + h / 2.0, 0);
    page.frame();
    assert_eq!(page.state.count, before);
    // (That press was on the scrim: the dialog closed.)
    assert!(!page.state.dialog);
    page.step(500.0);
    assert!(!page.ui.modal() && page.find("dialog", "Settings").is_none());

    // Again, closed by Escape, which the game does not see; the focus goes back to the button that opened it.
    page.focus("button", "Settings");
    page.ui.heard(Heard::Activate(opener));
    page.frame();
    page.ui
        .heard(Heard::Focus(page.node("button", "Close").id, true));
    page.ops.clear();
    assert!(page.key("Escape"));
    assert!(!page.state.dialog);
    page.step(500.0);
    assert!(page.ops.contains(&Op::Focus(opener)), "{:?}", page.ops);
}

#[test]
fn a_confirmation_answers() {
    let mut page = Page::new();
    page.click("button", "Delete");
    let ask = page.node("alertdialog", "Delete the save?");
    assert!(ask.attrs.contains(&("aria-modal", "true".into())));
    // The focus starts on Cancel.
    assert_eq!(
        page.ui.focus.map(mirror_id),
        Some(page.node("button", "Cancel").id)
    );
    // The red button inside the question confirms (the first Delete is the screen's own, behind it).
    let yes = page
        .nodes()
        .into_iter()
        .rfind(|n| n.name == "Delete")
        .expect("the confirming button");
    page.ui.heard(Heard::Activate(yes.id));
    page.frame();
    assert_eq!(page.state.answer, Some(true));
    page.click("button", "Delete");
    page.key("Escape");
    assert_eq!(page.state.answer, Some(false));
}

#[test]
fn a_menu_moves_the_focus_with_the_arrows_and_closes_from_outside() {
    let mut page = Page::new();
    page.click("button", "More");
    let menu = page.node("menu", "More");
    assert_eq!(page.node("menuitem", "Sell").parent, menu.id);
    // The focus starts on the first entry; ↓ passes over the disabled one; ↑ from the first goes round.
    let id = |page: &Page, name: &str| page.node("menuitem", name).id;
    assert_eq!(page.ui.focus.map(mirror_id), Some(id(&page, "Rename")));
    page.ui.heard(Heard::Focus(id(&page, "Rename"), true));
    assert!(page.key("ArrowDown"));
    assert_eq!(page.ui.focus.map(mirror_id), Some(id(&page, "Move out")));
    page.key("ArrowDown");
    assert_eq!(page.ui.focus.map(mirror_id), Some(id(&page, "Rename")));
    // A press on the button that opened it is that button's own (it closes the menu itself, once).
    page.click("button", "More");
    assert!(!page.state.menu);
    page.step(400.0);
    assert!(page.find("menu", "More").is_none());
    // Open again: an entry picks.
    page.click("button", "More");
    page.click("menuitem", "Move out");
    assert_eq!((page.state.picked, page.state.menu), (Some(2), false));
    // Open again: a click on the scene closes it, a drag there (the camera's) does not.
    page.click("button", "More");
    page.ui.pointer(Pointer::Down, 700.0, 300.0, 0);
    page.ui.pointer(Pointer::Move, 740.0, 300.0, -1);
    page.ui.pointer(Pointer::Up, 740.0, 300.0, 0);
    page.frame();
    assert!(page.state.menu, "a drag on the scene leaves it open");
    page.ui.pointer(Pointer::Down, 700.0, 300.0, 0);
    page.ui.pointer(Pointer::Up, 701.0, 300.0, 0);
    page.frame();
    assert!(!page.state.menu);
}

#[test]
fn rows_are_put_in_another_order_by_the_grip_and_by_the_keys() {
    let mut page = Page::new();
    let [x, y, w, h] = page.node("button", "Move Cook").rect;
    let (x, y) = (x + w / 2.0, y + h / 2.0);
    // Dragged two rows down (rows are 30 high) and dropped.
    page.ui.pointer(Pointer::Down, x, y, 0);
    page.ui.pointer(Pointer::Move, x, y + 40.0, -1);
    page.frame();
    // While it is held its row follows the pointer and the next one makes room.
    let read = page.node("button", "Move Read").rect;
    let cook = page.node("button", "Move Cook").rect;
    assert_eq!(cook[1], y - h / 2.0 + 40.0);
    assert!(read[1] < y + 30.0 - h / 2.0, "{read:?}");
    page.ui.pointer(Pointer::Move, x, y + 62.0, -1);
    page.ui.pointer(Pointer::Up, x, y + 62.0, 0);
    page.frame();
    assert_eq!(page.state.order, ["Read", "Jog", "Cook"]);
    // ↑ on its grip moves it one up; the focus stays on the grip.
    let grip = page.focus("button", "Move Cook");
    assert!(page.key("ArrowUp"));
    assert_eq!(page.state.order, ["Read", "Cook", "Jog"]);
    assert_eq!(page.ui.focus.map(mirror_id), Some(grip));
    // A press without a drag is no move.
    page.click("button", "Move Read");
    assert_eq!(page.state.order, ["Read", "Cook", "Jog"]);
}

#[test]
fn a_still_interface_does_nothing_and_a_memo_is_built_only_for_its_generation() {
    let mut page = Page::new();
    page.state.quiet = true;
    page.ui.invalidate();
    // (The first frames bring the glyphs in, 96 new ones a frame.)
    let frames = (0..20).take_while(|_| page.frame().more).count();
    assert!((1..20).contains(&frames), "{frames}");
    let counts = page.ui.counts;
    let builds = page.state.panel_builds;
    // Nothing happened: no build, no layout, no paint, nothing told, no frame asked for.
    let out = page.frame();
    assert_eq!(page.ui.counts, counts);
    assert!(out.ops.is_empty() && !out.changed && !out.more, "{out:?}");
    // A pointer over nothing that senses it changes nothing either.
    page.ui.pointer(Pointer::Move, 700.0, 500.0, -1);
    let out = page.frame();
    assert_eq!((page.ui.counts, out.changed), (counts, false));
    // The screen is built again for a click elsewhere: the panel is not, until its generation changes.
    page.click("button", "Count");
    assert!(page.ui.counts[0] > counts[0]);
    assert_eq!(page.state.panel_builds, builds);
    page.state.generation += 1;
    page.ui.invalidate();
    page.frame();
    assert_eq!(page.state.panel_builds, builds + 1);
    // The panel is 328 wide (the column's 360 less its padding): past the first breakpoint, not the second.
    assert_eq!(page.state.wide, 1);
}

#[test]
fn a_container_crossing_a_breakpoint_is_built_again() {
    let mut ui = Ui::new(text());
    let mut width = 600.0;
    let mut seen = Vec::new();
    let frame = |ui: &mut Ui, width: f32, now: f64, seen: &mut Vec<usize>| {
        ui.frame(now, CANVAS, clock, &mut |b| {
            b.with(El::row().w(width), |b| {
                b.with(El::row().key("bar").grow(), |b| {
                    seen.push(b.breakpoint(&[780.0]));
                });
            });
        })
    };
    frame(&mut ui, width, 0.0, &mut seen);
    // Before the first layout the canvas (800 wide) stood in; the layout said 600: built again, narrow.
    assert_eq!(seen, [1, 0]);
    width = 790.0;
    ui.invalidate();
    frame(&mut ui, width, 16.0, &mut seen);
    assert_eq!(seen, [1, 0, 0, 1]);
    // Nothing changed: not built at all.
    frame(&mut ui, width, 32.0, &mut seen);
    assert_eq!(seen.len(), 4);
}

#[test]
fn what_leaves_fades_out_first_and_reduced_motion_ends_it_at_once() {
    let mut page = Page::new();
    page.state.quiet = true;
    page.state.toast = true;
    page.ui.invalidate();
    let out = page.step(16.0);
    // It comes in: there at once for the mirror, on its way for the eye, and frames are asked for.
    assert!(out.more);
    let toast = page.node("status", "Saved").id;
    let opacity = |page: &Page| {
        page.ui
            .tree
            .placed()
            .find(|(_, e)| mirror_id(e.id) == toast)
            .map(|(p, _)| p.opacity)
    };
    assert_eq!(opacity(&page), Some(0.0));
    page.step(100.0);
    let part = opacity(&page).expect("shown");
    assert!(part > 0.5 && part < 1.0, "{part}");
    let out = page.step(400.0);
    assert_eq!(opacity(&page), Some(1.0));
    assert!(!page.step(16.0).more && out.changed);
    // It goes: out of the mirror at once, drawn until its fade ends.
    page.state.toast = false;
    page.ui.invalidate();
    page.step(16.0);
    assert!(page.find("status", "Saved").is_none());
    assert!(opacity(&page).is_some());
    page.step(160.0);
    let part = opacity(&page).expect("still drawn");
    assert!(part < 0.5, "{part}");
    page.step(400.0);
    assert_eq!(opacity(&page), None);

    // Reduced motion: there at once, gone at once.
    page.ui.set_reduced_motion(true);
    page.state.toast = true;
    page.ui.invalidate();
    let out = page.step(16.0);
    assert_eq!(opacity(&page), Some(1.0));
    assert!(!out.more || page.step(120.0).ops.is_empty());
    page.state.toast = false;
    page.ui.invalidate();
    page.step(16.0);
    assert_eq!(opacity(&page), None);
}

#[test]
fn a_tooltip_shows_when_the_pointer_rests() {
    let mut page = Page::new();
    let [x, y, w, h] = page.node("button", "Count").rect;
    page.ui.pointer(Pointer::Move, x + w / 2.0, y + h / 2.0, -1);
    let tip = |page: &Page| {
        page.ui
            .tree
            .placed()
            .find(|(_, e)| e.label.as_ref().is_some_and(|l| l.text == "Counts one up"))
            .map(|(p, _)| p.rect)
    };
    // Not yet; frames are asked for while it waits.
    let out = page.step(100.0);
    assert!(tip(&page).is_none() && out.more);
    page.step(450.0);
    let rect = tip(&page).expect("shown");
    // Under the button, and it takes no pointer.
    assert_eq!(rect[1], y + h + 6.0);
    assert!(!page.ui.tree.covers(rect[0] + 2.0, rect[1] + 2.0));
    // The pointer leaves: gone.
    page.ui.pointer(Pointer::Move, 700.0, 500.0, -1);
    page.step(16.0);
    assert!(tip(&page).is_none());
}

#[test]
fn a_scroll_area_scrolls_by_the_wheel_its_bar_and_the_focus_and_builds_only_near_rows() {
    let mut ui = Ui::new(text());
    let mut built = Vec::new();
    let frame = |ui: &mut Ui, now: f64, built: &mut Vec<usize>| {
        built.clear();
        ui.frame(now, CANVAS, clock, &mut |b| {
            b.with(El::column().size(300.0, 400.0), |b| {
                b.rows(El::column().key("jobs"), 1000, 40.0, |b, i| {
                    built.push(i);
                    b.button(Button::new(&format!("Job {i}")));
                });
            });
        })
    };
    frame(&mut ui, 0.0, &mut built);
    // The first build knew no window (the canvas' height stood in): 19 rows. The layout says 400: the next has 14.
    assert_eq!(built.len(), 19);
    ui.invalidate();
    frame(&mut ui, 16.0, &mut built);
    assert_eq!((built[0], built.len()), (0, 14));
    // At rest no bar shows (Chrome's overlay bars).
    assert!(ui.scrolled.is_empty());
    // The wheel: 4,000 pixels down (in lines of 40: 100 lines). The interface took it; rows 96 to 113 are built.
    assert!(ui.wheel(100.0, 100.0, 100.0, 1));
    frame(&mut ui, 32.0, &mut built);
    assert_eq!((built[0], built.len()), (96, 18));
    // Its bar shows while it scrolls, and is gone a second after.
    assert_eq!(ui.scrolled.len(), 1);
    assert!(frame(&mut ui, 40.0, &mut built).more);
    let top = |ui: &Ui, name: &str| {
        let nodes = ui.tree.nodes(1.0);
        nodes.iter().find(|n| n.name == name).map(|n| n.rect[1])
    };
    assert_eq!(top(&ui, "Job 100"), Some(0.0));
    // Over the scene the wheel is the scene's.
    assert!(!ui.wheel(600.0, 100.0, 100.0, 1));
    // The focus goes to a row below the window: it is brought into view.
    let below = ui
        .tree
        .nodes(1.0)
        .into_iter()
        .find(|n| n.name == "Job 112")
        .expect("built");
    assert_eq!(
        below.rect[3], 0.0,
        "out of the window: no size in the mirror"
    );
    ui.heard(Heard::Focus(below.id, true));
    frame(&mut ui, 48.0, &mut built);
    assert_eq!(top(&ui, "Job 112"), Some(360.0));
    // The bar: dragged to the very top.
    let bar = paint::bar([0.0, 0.0, 300.0, 400.0], 39_600.0, 4120.0).expect("a bar");
    let (x, y) = (bar[0] + 3.0, bar[1] + 3.0);
    assert!(ui.pointer(Pointer::Down, x, y, 0));
    ui.pointer(Pointer::Move, x, y - 300.0, -1);
    ui.pointer(Pointer::Up, x, y - 300.0, 0);
    frame(&mut ui, 64.0, &mut built);
    assert_eq!((built[0], top(&ui, "Job 0")), (0, Some(0.0)));
    frame(&mut ui, 64.0 + 2.0 * paint::BAR_SHOWN, &mut built);
    assert!(ui.scrolled.is_empty());
}

#[test]
fn the_scale_sizes_the_interface_and_the_mirror_stays_in_css_pixels() {
    let mut page = Page::new();
    let at_one = page.node("button", "Count").rect;
    page.ui.set_scale(2.0);
    page.frame();
    let at_two = page.node("button", "Count").rect;
    // Twice as large on the page, at the same place in interface pixels.
    assert_eq!(at_two[3], at_one[3] * 2.0);
    assert_eq!([at_two[0], at_two[1]], [at_one[0] * 2.0, at_one[1] * 2.0]);
    // A press in CSS pixels still finds it.
    page.click("button", "Count");
    assert_eq!(page.state.count, 1);
}

#[test]
fn text_rasterised_ahead_is_not_rasterised_again_and_a_frame_takes_only_its_share() {
    let mut ui = Ui::new(text());
    let frame = |ui: &mut Ui, now: f64| {
        ui.frame(now, CANVAS, clock, &mut |b| {
            b.with(El::column().w(700.0), |b| {
                for line in [
                    "The quick brown fox jumps over the lazy dog",
                    "0123456789 !?&%",
                    "PACK MY BOX WITH FIVE DOZEN LIQUOR JUGS",
                ] {
                    b.label(line, theme::BODY, theme::TEXT);
                    b.label(line, theme::SMALL, theme::TEXT);
                }
            });
        })
    };
    // Cold: 96 new glyphs a frame, and frames are asked for until all are in.
    // (A space takes its turn too and has no ink.)
    let out = frame(&mut ui, 0.0);
    assert!(
        (90..=96).contains(&ui.atlas.rasterised),
        "{}",
        ui.atlas.rasterised
    );
    assert!(out.more && ui.atlas.starved);
    let mut frames = 1;
    loop {
        let out = frame(&mut ui, f64::from(frames) * 16.0);
        frames += 1;
        if !out.more {
            break;
        }
    }
    let all = ui.atlas.rasterised;
    assert!(frames >= 2 && all > 96, "{frames} {all}");

    // Warmed at load in the two styles: the same screen's first frame has nothing left to rasterise.
    let mut ui = Ui::new(text());
    ui.warm(&[theme::BODY, theme::SMALL], CANVAS);
    let warmed = ui.atlas.rasterised;
    let out = frame(&mut ui, 0.0);
    assert_eq!(ui.atlas.rasterised, warmed);
    assert!(!ui.atlas.starved && out.changed);
}

#[test]
fn a_slider_is_right_after_one_build() {
    // The thumb is placed by shares of the track, not by a width an earlier layout said.
    let mut ui = Ui::new(text());
    let mut value = 40.0;
    ui.frame(0.0, CANVAS, clock, &mut |b| {
        b.with(El::row().w(316.0), |b| {
            b.slider("Volume", &mut value, 0.0, 100.0, 1.0);
        });
    });
    assert_eq!(ui.counts[0], 1);
    let thumb = ui
        .tree
        .placed()
        .find(|(p, e)| p.rect[2] == 16.0 && p.rect[3] == 16.0 && e.look.radius == 8.0)
        .map(|(p, _)| p.rect)
        .expect("the thumb");
    // 40 of 100 along the 300 the thumb's middle travels.
    assert_eq!(thumb[0], 120.0);
}

#[test]
fn a_switch_flipped_moves_its_knob_across() {
    // (The knob's x inside the switch: the placed box of the switch's size, then its child.)
    fn knob(page: &Page) -> f32 {
        let placed: Vec<_> = page.ui.tree.placed().map(|(p, _)| p.rect).collect();
        let at = placed
            .iter()
            .position(|r| (r[2] / r[3] - 42.0 / 24.0).abs() < 0.01)
            .expect("the switch placed");
        (placed[at + 1][0] - placed[at][0]) / (placed[at][2] / 42.0)
    }
    let mut page = Page::new();
    // (Nothing that loops: a loop places the tree on its own clock.)
    page.state.quiet = true;
    page.frame();
    assert_eq!(knob(&page), 3.0);
    page.click("switch", "One-way");
    for _ in 0..3 {
        page.frame();
    }
    // It failed before the shift made a placing: the track turned, the knob stayed at the left.
    assert_eq!(knob(&page), 21.0);
}

#[test]
fn a_button_enabled_again_is_drawn_whole() {
    let mut ui = Ui::new(text());
    let frame = |ui: &mut Ui, now: f64, off: bool| {
        ui.invalidate();
        ui.frame(now, CANVAS, clock, &mut |b| {
            b.button(Button::new("Undo").disabled(off));
        });
    };
    let opacity = |ui: &Ui| {
        let id = ui
            .tree
            .nodes(ui.scale())
            .into_iter()
            .find(|n| n.name == "Undo")
            .expect("Undo")
            .id;
        ui.tree
            .placed()
            .find(|(_, e)| mirror_id(e.id) == id)
            .map(|(p, _)| p.opacity)
    };
    frame(&mut ui, 0.0, true);
    frame(&mut ui, 500.0, true);
    assert_eq!(opacity(&ui), Some(0.45));
    // Something to undo now: it was drawn at the disabled 0.45 for good.
    frame(&mut ui, 1000.0, false);
    assert_eq!(opacity(&ui), Some(1.0));
}

#[test]
fn long_select_dropdowns_and_horizontal_bars_scroll_and_tips_wrap() {
    let mut ui = Ui::new(text());
    let mut picked = 0usize;
    let options: Vec<String> = (1..=15).map(|i| format!("Option {i}")).collect();
    let refs: Vec<&str> = options.iter().map(String::as_str).collect();
    let long_tip = "This is a much longer tooltip explaining multiple things about a button so it wraps instead of stretching across the entire screen.";
    let mut now = 0.0;
    let mut step = |ui: &mut Ui, dt: f64| {
        now += dt;
        ui.invalidate();
        ui.frame(now, CANVAS, clock, &mut |b| {
            b.with(El::column().w(240.0).gap(8.0).pad(12.0), |b| {
                b.select("Long", &refs, &mut picked);
                b.button(Button::new("Hint").tip(long_tip));
                b.scroll_x(El::row().key("xbar").w_full().h(30.0).gap(8.0), |b| {
                    for i in 0..10 {
                        b.add(El::new().key(i).w(60.0).h(24.0).fixed());
                    }
                });
            });
        });
    };
    step(&mut ui, 0.0);
    // Open the select popup and scroll down to reach the bottom options.
    let sel = ui
        .tree
        .nodes(ui.scale())
        .into_iter()
        .find(|n| n.name == "Long")
        .unwrap();
    let [sx, sy, sw, sh] = sel.rect;
    ui.pointer(Pointer::Move, sx + sw / 2.0, sy + sh / 2.0, -1);
    ui.pointer(Pointer::Down, sx + sw / 2.0, sy + sh / 2.0, 0);
    ui.pointer(Pointer::Up, sx + sw / 2.0, sy + sh / 2.0, 0);
    step(&mut ui, 200.0);
    let list = ui
        .tree
        .nodes(ui.scale())
        .into_iter()
        .find(|n| n.attrs.iter().any(|(k, v)| *k == "role" && v == "listbox"))
        .expect("listbox open");
    let [lx, ly, lw, lh] = list.rect;
    assert!(ui.wheel(lx + lw / 2.0, ly + lh / 2.0, 400.0, 0));
    step(&mut ui, 50.0);
    let opt15 = ui
        .tree
        .nodes(ui.scale())
        .into_iter()
        .find(|n| n.name == "Option 15")
        .expect("Option 15");
    assert!(
        opt15.rect[1] + opt15.rect[3] <= ly + lh + 2.0,
        "Option 15 scrolled into listbox view: {:?} vs {:?}",
        opt15.rect,
        list.rect
    );
    // Close popup.
    ui.key("Escape", false);
    step(&mut ui, 200.0);
    // Horizontal scroll container scrolls with vertical wheel too.
    assert!(ui.wheel(100.0, 96.0, 120.0, 0));
    step(&mut ui, 50.0);
    assert!(!ui.scrolled.is_empty(), "horizontal wheel scrolled");
    // Hover "Hint" long enough for tooltip and verify it wraps inside 340px width and > 26px height.
    let hint = ui
        .tree
        .nodes(ui.scale())
        .into_iter()
        .find(|n| n.name == "Hint")
        .unwrap();
    let [hx, hy, hw, hh] = hint.rect;
    ui.pointer(Pointer::Move, hx + hw / 2.0, hy + hh / 2.0, -1);
    step(&mut ui, 600.0);
    assert!(ui.tip_shown());
    let tip_rect = ui
        .tree
        .placed()
        .last()
        .map(|(p, _)| p.rect)
        .expect("tooltip placed");
    assert!(tip_rect[2] <= 340.0, "tooltip wrapped: {tip_rect:?}");
    assert!(tip_rect[3] > 28.0, "tooltip multi-line: {tip_rect:?}");
}
