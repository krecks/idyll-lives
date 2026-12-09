//! The editor's panel without a browser: the tools' selectors in the mirror, and what a press asks for.

use super::*;
use crate::a11y::Node;
use crate::kit::{Canvas, Pointer, Ui};
use crate::text::tests::text;

const CANVAS: Canvas = Canvas {
    width: 1200.0,
    height: 1400.0,
    ratio: 1.0,
};

struct Page {
    ui: Ui,
    editor: Editor,
    asks: Vec<EditAsk>,
    now: f64,
}

impl Page {
    fn new(editor: Editor) -> Page {
        let mut page = Page {
            ui: Ui::new(text()),
            editor,
            asks: Vec::new(),
            now: 0.0,
        };
        page.frame();
        page.frame();
        page
    }

    fn frame(&mut self) {
        self.now += 500.0;
        let e = &mut self.editor;
        self.ui.invalidate();
        self.ui.frame(self.now, CANVAS, || 0.0, &mut |b| {
            b.with(El::column().key("side").w(320.0), |b| {
                panel(b, e, |_, _| {})
            });
        });
        self.asks.append(&mut self.editor.asks);
    }

    fn nodes(&self) -> Vec<Node> {
        self.ui.tree.nodes(self.ui.scale())
    }

    fn attr<'a>(n: &'a Node, a: &str) -> Option<&'a str> {
        n.attrs
            .iter()
            .find(|(k, _)| *k == a)
            .map(|(_, v)| v.as_str())
    }

    fn find(&self, ok: impl Fn(&Node) -> bool) -> Node {
        self.nodes().into_iter().find(ok).expect("the element")
    }

    fn click(&mut self, node: &Node) {
        let [x, y, w, h] = node.rect;
        let (x, y) = (x + w / 2.0, y + h / 2.0);
        self.ui.pointer(Pointer::Move, x, y, -1);
        assert!(
            self.ui.pointer(Pointer::Down, x, y, 0),
            "{} takes the press",
            node.name
        );
        self.ui.pointer(Pointer::Up, x, y, 0);
        self.frame();
        self.frame();
    }
}

fn tools() -> Vec<Tool> {
    ["select", "street", "lot", "village", "remove"]
        .into_iter()
        .map(|id| Tool {
            id,
            label: id,
            icon: "",
            does: "Does it.",
        })
        .collect()
}

#[test]
fn the_palette_says_its_tools_and_the_lot_card_its_choices() {
    let mut page = Page::new(Editor {
        tools: tools(),
        tool: Some(2),
        card: ToolCard::Lot(LotCard::default()),
        checked: true,
        ..Editor::default()
    });
    let lot = page.find(|n| Page::attr(n, "data-tool") == Some("lot"));
    assert_eq!(Page::attr(&lot, "aria-checked"), Some("true"));
    assert_eq!(Page::attr(&lot, "role"), Some("radio"));
    let street = page.find(|n| Page::attr(n, "data-tool") == Some("street"));
    assert_eq!(Page::attr(&street, "aria-checked"), Some("false"));
    page.click(&street);
    assert_eq!(page.asks, vec![EditAsk::Take(1)]);
    // (`.lot-card [role="radio"]` with "Flats": the home's kind.)
    let flats = page.find(|n| n.name == "Flats" && Page::attr(n, "role") == Some("radio"));
    page.click(&flats);
    assert!(page.asks.contains(&EditAsk::HomeKind(1)));
    // Nothing blocks: the Problems list says so.
    assert!(
        page.nodes()
            .iter()
            .any(|n| n.name.starts_with("None: the town is ready"))
    );
}

#[test]
fn a_road_picked_offers_its_kinds_and_removal_and_takes_a_new_name() {
    let mut page = Page::new(Editor {
        tools: tools(),
        picked: Picked::Road(RoadPicked {
            eyebrow: "Street · 120 m".into(),
            name_label: "Street name",
            name: "Mill Lane".into(),
            kind: Some((0, true)),
            removal: Removal {
                line: "Nothing else goes with it.".into(),
                refused: false,
                button: "Remove Mill Lane".into(),
            },
            build_mode: 2,
            along: "Nothing fronts it.".into(),
            ..RoadPicked::default()
        }),
        blocking: vec![Problem {
            text: "Fernway is cut off.".into(),
            at: true,
        }],
        checked: true,
        ..Editor::default()
    });
    // (`[role="radiogroup"][aria-label="Change its kind"] [role="radio"]` with "Avenue".)
    let group = page.find(|n| Page::attr(n, "aria-label") == Some("Change its kind"));
    assert_eq!(Page::attr(&group, "role"), Some("radiogroup"));
    let avenue = page.find(|n| n.name == "Avenue");
    page.click(&avenue);
    assert!(page.asks.contains(&EditAsk::RoadKind(2)));
    let switch =
        page.find(|n| Page::attr(n, "aria-label") == Some("Clear what's in the way of it wider"));
    assert_eq!(Page::attr(&switch, "role"), Some("switch"));
    let remove = page.find(|n| n.name == "Remove Mill Lane");
    page.click(&remove);
    assert!(page.asks.contains(&EditAsk::RemoveRoad));
    let field = page.find(|n| Page::attr(n, "class").is_some_and(|c| c.contains("rename")));
    assert_eq!(field.name, "Street name");
    let problem = page.find(|n| n.name == "Fernway is cut off.");
    page.click(&problem);
    assert!(page.asks.contains(&EditAsk::Go(true, 0)));
}

#[test]
fn a_name_field_left_after_another_street_is_picked_renames_nothing() {
    let road = |name: &str| {
        Picked::Road(RoadPicked {
            name_label: "Street name",
            name: name.into(),
            ..RoadPicked::default()
        })
    };
    let mut page = Page::new(Editor {
        tools: tools(),
        picked: road("Bench Street"),
        picked_key: "Some(Road(1))".into(),
        ..Editor::default()
    });
    // (The field still focused after its name was taken, as after Enter; then another street picked on the stage, and
    // the field left.)
    let field = page.find(|n| Page::attr(n, "class").is_some_and(|c| c.contains("rename")));
    page.ui.heard(crate::a11y::Heard::Focus(field.id, true));
    page.frame();
    page.editor.picked = road("Elm Drive");
    page.editor.picked_key = "Some(Road(2))".into();
    page.frame();
    page.ui.heard(crate::a11y::Heard::Focus(field.id, false));
    page.frame();
    page.frame();
    assert!(
        !page.asks.iter().any(|a| matches!(a, EditAsk::Rename(_))),
        "{:?}",
        page.asks
    );
}

#[test]
fn a_name_field_left_unchanged_after_its_name_was_taken_renames_nothing() {
    let road = |name: &str| {
        Picked::Road(RoadPicked {
            name_label: "Street name",
            name: name.into(),
            ..RoadPicked::default()
        })
    };
    let mut page = Page::new(Editor {
        tools: tools(),
        picked: road("Birch Street"),
        picked_key: "Some(Road(1))".into(),
        ..Editor::default()
    });
    // (Focused, the name taken by Enter: the street is called otherwise from then on; the field then left.)
    let field = page.find(|n| Page::attr(n, "class").is_some_and(|c| c.contains("rename")));
    page.ui.heard(crate::a11y::Heard::Focus(field.id, true));
    page.frame();
    page.editor.picked = road("Bench Street");
    page.frame();
    page.ui.heard(crate::a11y::Heard::Focus(field.id, false));
    page.frame();
    page.frame();
    assert!(
        !page.asks.iter().any(|a| matches!(a, EditAsk::Rename(_))),
        "{:?}",
        page.asks
    );
}
