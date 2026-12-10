//! New game's screens without a browser: what each step shows in the mirror (its classes), and what a press or
//! a key asks for.

use super::*;
use crate::a11y::Node;
use crate::kit::{Canvas, Pointer, Ui};
use crate::text::tests::text;

const CANVAS: Canvas = Canvas {
    width: 1600.0,
    height: 900.0,
    ratio: 1.0,
};

struct Page {
    ui: Ui,
    setup: Setup,
    now: f64,
}

impl Page {
    fn new(setup: Setup) -> Page {
        let mut page = Page {
            ui: Ui::new(text()),
            setup,
            now: 0.0,
        };
        page.frame();
        page.frame();
        page
    }

    fn frame(&mut self) {
        self.now += 500.0;
        let setup = &mut self.setup;
        self.ui.invalidate();
        self.ui
            .frame(self.now, CANVAS, || 0.0, &mut |b| screen(b, setup));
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

    fn classed(&self, class: &str) -> Vec<Node> {
        self.nodes()
            .into_iter()
            .filter(|n| Self::attr(n, "class").is_some_and(|v| v.split(' ').any(|c| c == class)))
            .collect()
    }

    fn named(&self, name: &str) -> Node {
        self.nodes()
            .into_iter()
            .find(|n| Self::attr(n, "aria-label").unwrap_or(&n.name) == name)
            .unwrap_or_else(|| panic!("nothing named {name}"))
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

    fn asks(&mut self) -> Vec<Ask> {
        std::mem::take(&mut self.setup.asks)
    }
}

fn land() -> Setup {
    Setup {
        code: "country-mhs-k2x9q".into(),
        places: vec![
            ("Countryside", "a"),
            ("River", "b"),
            ("Heath", "c"),
            ("Island", "d"),
            ("Farm", "e"),
        ],
        land: vec![Choices {
            key: "size",
            label: "Size",
            options: vec![("Small", false), ("Medium", false), ("Large", false)],
            chosen: 1,
        }],
        ready: true,
        figures: vec![("480 × 480".into(), "m".into())],
        ..Setup::default()
    }
}

#[test]
fn step_one_says_its_step_offers_the_places_and_takes_the_way_on() {
    let mut page = Page::new(land());
    let eyebrow = page
        .classed("eyebrow")
        .into_iter()
        .find(|n| n.name.starts_with("Step"))
        .expect("the eyebrow");
    assert_eq!(eyebrow.name, "Step 1 of 5 · Land");
    assert_eq!(page.classed("places").len(), 1);
    assert_eq!(page.classed("place").len(), 5);
    assert!(
        !page.classed("back").is_empty()
            && !page.classed("panel").is_empty()
            && !page.classed("stats").is_empty()
    );
    let on: Vec<_> = page
        .classed("place")
        .into_iter()
        .filter(|n| Page::attr(n, "aria-checked") == Some("true"))
        .collect();
    assert_eq!(on.len(), 1);
    // A place clicked asks for it; the size too.
    let river = page.named("River");
    page.click(&river);
    assert_eq!(page.asks(), vec![Ask::Place(1)]);
    let large = page.named("Large");
    page.click(&large);
    assert_eq!(page.asks(), vec![Ask::Choose("size", 2)]);
    // The way on: shut while the land is made, open once it is.
    page.setup.making = Some(Making {
        title: "A new land".into(),
        steps: vec![("land", "Shaping the land")],
        done: vec![],
    });
    page.frame();
    assert_eq!(page.classed("making").len(), 1);
    let next = page.named("Lay out the streets →");
    assert!(Page::attr(&next, "disabled").is_some());
    page.setup.making = None;
    page.frame();
    let next = page.named("Lay out the streets →");
    assert_eq!(Page::attr(&next, "class"), Some("btn primary"));
    page.click(&next);
    assert_eq!(page.asks(), vec![Ask::Next]);
    let back = page.named("Menu");
    page.click(&back);
    assert_eq!(page.asks(), vec![Ask::Menu]);
}

#[test]
fn arrows_in_the_place_grid_go_by_one_across_and_by_a_row_down() {
    assert_eq!(place_key("ArrowDown", 0, 9, 3), Some(3));
    assert_eq!(place_key("ArrowDown", 7, 9, 3), None);
    assert_eq!(place_key("ArrowRight", 8, 9, 3), Some(0));
    assert_eq!(place_key("ArrowLeft", 0, 9, 3), Some(8));
    assert_eq!(place_key("ArrowUp", 4, 9, 3), Some(1));
    assert_eq!(place_key("Enter", 4, 9, 3), None);
}

#[test]
fn the_place_grid_is_three_across_beside_the_world_and_as_many_as_fit_stacked() {
    assert_eq!(land_panel::place_columns(1600.0, Step::Land), 3);
    assert_eq!(land_panel::place_columns(700.0, Step::Land), 8);
}

#[test]
fn step_four_offers_cards_with_faces_and_plays_the_one_chosen() {
    let member = |name: &str, face| Member {
        name: name.into(),
        who: format!("{name}, 34"),
        traits: "Neat".into(),
        face,
        ..Member::default()
    };
    let offer = |key: &str, name: &str, face| Offer {
        key: key.into(),
        name: name.into(),
        street: "Mill Lane".into(),
        place: "Ashby".into(),
        band: Some((2, "Family home, $120,000".into())),
        members: vec![member("Ana", face), member("Petr", None)],
        ..Offer::default()
    };
    let setup = Setup {
        step: Step::Household,
        ready: true,
        name: "Ashby".into(),
        offers: vec![
            offer("4", "Novak", Some([0.0, 0.0, 0.1, 0.1])),
            offer("9:1", "Berg", None),
        ],
        households: (12, 40),
        ..Setup::default()
    };
    let mut page = Page::new(setup);
    let cards: Vec<_> = page
        .classed("card")
        .into_iter()
        .filter(|n| Page::attr(n, "data-home").is_some())
        .collect();
    assert_eq!(
        cards
            .iter()
            .map(|c| Page::attr(c, "data-home").unwrap())
            .collect::<Vec<_>>(),
        ["4", "9:1"]
    );
    assert_eq!(page.classed("face").len(), 4);
    // Only a drawn face has its image.
    let images = page
        .nodes()
        .into_iter()
        .filter(|n| Page::attr(n, "role") == Some("img"))
        .count();
    assert_eq!(images, 1);
    // "Create your own" opens Creation; so does the way on while no card is chosen; a card looked at names its household.
    let own = page.named("Create your own");
    assert!(Page::attr(&own, "disabled").is_none());
    let way = page.classed("primary").pop().expect("the way on");
    assert_eq!(way.name, "Create your own →");
    let pick = page.named("Look at the Bergs' home");
    page.click(&pick);
    assert_eq!(page.asks(), vec![Ask::Look("9:1".into())]);
    page.setup.focus = Some("9:1".into());
    page.frame();
    let way = page.named("Play the Bergs →");
    page.click(&way);
    assert_eq!(page.asks(), vec![Ask::Play("9:1".into())]);
    let go = page.named("Play the Novaks");
    page.click(&go);
    assert_eq!(page.asks(), vec![Ask::Play("4".into())]);
    let others = page.named("Show others");
    page.click(&others);
    assert_eq!(page.asks(), vec![Ask::ShowOthers]);
}

#[test]
fn step_five_moves_in() {
    let setup = Setup {
        step: Step::Home,
        ready: true,
        home: Home {
            family: "Novak".into(),
            living: "Living at 4 Mill Lane".into(),
            name: "A cottage".into(),
            staying: true,
            chosen: "4".into(),
            ..Home::default()
        },
        ..Setup::default()
    };
    let mut page = Page::new(setup);
    let way = page.classed("move-in").pop().expect("Move in");
    assert_eq!(way.name, "Play the Novaks →");
    page.click(&way);
    assert_eq!(page.asks(), vec![Ask::MoveIn]);
}

#[test]
fn step_five_lists_the_homes_to_choose_from_and_chooses_one() {
    let row = |key: &str, title: &str, own: bool, dear: bool| HomeRow {
        key: key.into(),
        building: None,
        title: title.into(),
        sub: if own {
            "Their home".into()
        } else {
            "Willowwater · 3 bedrooms".into()
        },
        price: if own {
            String::new()
        } else {
            "$120,000".into()
        },
        dear,
        own,
        ..HomeRow::default()
    };
    let setup = Setup {
        step: Step::Home,
        ready: true,
        home: Home {
            family: "Novak".into(),
            living: "Living at 4 Mill Lane".into(),
            name: "4 Mill Lane".into(),
            staying: true,
            lines: vec![("Saved".into(), "$80,000".into(), String::new())],
            rows: vec![
                row("4", "4 Mill Lane", true, false),
                row("9", "9 Mill Lane", false, false),
                row("12", "12 Mill Lane", false, true),
            ],
            chosen: "4".into(),
            ..Home::default()
        },
        ..Setup::default()
    };
    let mut page = Page::new(setup);
    // Closed beside the world (`ChooseHome`'s `listOpen`): its header says how many, and opens it.
    assert!(page.classed("option").is_empty());
    let toggle = page.classed("toggle").pop().expect("the list's header");
    assert_eq!(Page::attr(&toggle, "aria-expanded"), Some("false"));
    page.click(&toggle);
    assert_eq!(page.asks(), vec![Ask::HomesOpen(true)]);
    page.setup.homes_open = Some(true);
    page.frame();
    let list = page
        .nodes()
        .into_iter()
        .find(|n| Page::attr(n, "role") == Some("listbox"))
        .expect("a listbox");
    assert_eq!(
        Page::attr(&list, "aria-label"),
        Some("Homes to choose from")
    );
    let options = page.classed("option");
    assert_eq!(options.len(), 3);
    assert_eq!(Page::attr(&options[0], "aria-selected"), Some("true"));
    assert_eq!(Page::attr(&options[1], "aria-selected"), Some("false"));
    assert!(page.classed("dear").len() == 1, "the dear one is marked");
    assert_eq!(page.named("Saved $80,000").name, "Saved $80,000");
    page.click(&options[1].clone());
    assert_eq!(
        page.asks(),
        vec![Ask::HomeHover(Some(0)), Ask::Home("9".into())]
    );
}

#[test]
fn step_five_s_chips_glide_to_the_world_or_an_area_and_choose_which_homes_are_lit() {
    let setup = Setup {
        step: Step::Home,
        ready: true,
        home: Home {
            family: "Novak".into(),
            living: "Moving in".into(),
            hint: "Choose one of the 4 homes for sale on the map".into(),
            areas: vec![("Ashby".into(), 3), ("Brook".into(), 0)],
            chip: Some(0),
            lit_choice: true,
            within: 3,
            for_sale: 4,
            shut: Some("Choose a home first".into()),
            ..Home::default()
        },
        ..Setup::default()
    };
    let mut page = Page::new(setup);
    let world = page.named("Whole world");
    assert_eq!(Page::attr(&world, "aria-pressed"), Some("true"));
    // An area's chip with its homes lit; one with none has no count.
    assert_eq!(page.classed("n").len(), 3);
    let ashby = page.named("Ashby");
    page.click(&ashby);
    assert_eq!(page.asks(), vec![Ask::Shot(Some(0))]);
    let all = page.named("All for sale");
    assert_eq!(Page::attr(&all, "aria-checked"), Some("false"));
    page.click(&all);
    assert_eq!(page.asks(), vec![Ask::LitAll(true)]);
    // With no home chosen Move in is shut.
    let way = page.classed("move-in").pop().expect("Move in");
    assert!(Page::attr(&way, "disabled").is_some());
    // The tags keep clear of the chips.
    assert!(!page.setup.blocks.is_empty());
}

#[test]
fn step_five_on_a_narrow_canvas_opens_the_list_first_and_hides_the_legend() {
    let mut setup = Setup {
        step: Step::Home,
        ready: true,
        home: Home {
            family: "Novak".into(),
            living: "Moving in".into(),
            areas: vec![("Ashby".into(), 1)],
            rows: vec![HomeRow {
                key: "9".into(),
                title: "9 Mill Lane".into(),
                ..HomeRow::default()
            }],
            ..Home::default()
        },
        ..Setup::default()
    };
    let wide = nodes_at(&mut setup, 1600.0, 900.0);
    assert!(
        wide.iter()
            .any(|n| Page::attr(n, "class") == Some("legend menu-glass"))
    );
    let narrow = nodes_at(&mut setup, 740.0, 1000.0);
    assert!(
        !narrow
            .iter()
            .any(|n| Page::attr(n, "class") == Some("legend menu-glass"))
    );
    let list = class_rect(&narrow, "list");
    let who = narrow
        .iter()
        .find(|n| Page::attr(n, "aria-label") == Some("Moving in"))
        .expect("who moves")
        .rect;
    assert!(list[1] < who[1], "the list first: {list:?} {who:?}");
    assert!(
        narrow
            .iter()
            .any(|n| Page::attr(n, "role") == Some("option"))
    );
}

#[test]
fn the_stage_s_tags_stand_over_their_lots_and_ask_for_them() {
    let tag = |plot: usize, x: f32, kind: &'static str| StageTag {
        plot,
        title: format!("Lot {plot}"),
        sub: "Mill Lane".into(),
        kind,
        at: [x, 600.0],
        selected: plot == 7,
        hover: false,
        edge: false,
    };
    let mut bare = tag(5, 300.0, "sale");
    bare.sub.clear();
    let setup = Setup {
        step: Step::Town,
        ready: true,
        tags: vec![tag(3, 700.0, "park"), tag(7, 1100.0, "home"), bare],
        ..Setup::default()
    };
    let mut page = Page::new(setup);
    let tags = page.classed("tag");
    assert_eq!(tags.len(), 3);
    // (Each as large as `tag_size` says, the stage lays the tags out at that size; the selected one drawn 1.06 times
    // it.)
    let scale = page.ui.scale();
    for (t, sub) in tags.iter().zip(["Mill Lane", "Mill Lane", ""]) {
        let title = Page::attr(t, "aria-label")
            .and_then(|n| n.split(" · ").next())
            .unwrap_or_default();
        let k = if title == "Lot 7" { 1.06 } else { 1.0 };
        let [w, h] = tag_size(&mut page.ui.text, title, sub).map(|v| v * k);
        let [_, _, tw, th] = t.rect.map(|v| v / scale);
        assert!(
            (tw - w).abs() < 1.5 && (th - h).abs() < 1.5,
            "{title}: laid out {tw} × {th}, measured {w} × {h}"
        );
    }
    // (Centred across the stem's foot, standing 10 px over it.)
    let [x, y, w, h] = tags[0].rect;
    assert!(
        (x + w / 2.0 - 700.0).abs() < 1.0 && (y + h - 590.0).abs() < 1.0,
        "{:?}",
        tags[0].rect
    );
    assert_eq!(page.classed("selected").len(), 1);
    page.click(&tags[1].clone());
    assert_eq!(page.asks(), vec![Ask::TagHover(Some(7)), Ask::Tag(7)]);
    // (Off the tag onto the town: told once.)
    page.ui.pointer(Pointer::Move, 5.0, 5.0, -1);
    page.frame();
    page.frame();
    assert_eq!(page.asks(), vec![Ask::TagHover(None)]);
}

#[test]
fn shape_the_land_shows_the_brushes_and_asks_for_tools_undo_and_reset() {
    let mut page = Page::new(land());
    // The switch over the land's choices: Shape the land asked for.
    let shape = page.named("Shape the land");
    assert_eq!(Page::attr(&shape, "role"), Some("radio"));
    page.click(&shape);
    assert_eq!(page.asks(), vec![Ask::Shape(true)]);
    // Up but not surveyed yet: no palette, a status line.
    page.setup.shape.on = true;
    page.frame();
    assert!(page.classed("palette").is_empty());
    assert_eq!(page.classed("surveying").len(), 1);
    // Surveyed: the four groups' fourteen tools, the tool in hand checked, the sliders, the hint, the keys.
    page.setup.shape.ready = true;
    page.setup.shape.can_undo = true;
    page.frame();
    assert_eq!(page.classed("palette").len(), 1);
    let tools = page.classed("tool");
    assert_eq!(tools.len(), 14);
    let on: Vec<_> = tools
        .iter()
        .filter(|n| Page::attr(n, "aria-checked") == Some("true"))
        .collect();
    assert_eq!(on.len(), 1);
    assert_eq!(on[0].name, "Raise");
    assert_eq!(page.classed("slider").len(), 4, "two rows and their inputs");
    let size = page
        .classed("value")
        .into_iter()
        .map(|n| n.name)
        .collect::<Vec<_>>();
    assert_eq!(size, vec!["30 m".to_string(), "50%".to_string()]);
    assert!(
        page.classed("hint")
            .iter()
            .any(|n| n.name.starts_with("Raise Hold and drag"))
    );
    // A tool picked: the brush asked for with it.
    let range = page.named("Range");
    page.click(&range);
    let asked = page.asks();
    assert!(
        matches!(asked.as_slice(), [Ask::Brush(b)] if b.tool == client_logic::land_tools::LandTool::Range),
        "{asked:?}"
    );
    // Undo; Redo shut with nothing to redo; Reset asks first.
    let undo = page.named("Undo");
    page.click(&undo);
    assert_eq!(page.asks(), vec![Ask::LandUndo]);
    assert!(Page::attr(&page.named("Redo"), "disabled").is_some());
    page.setup.shape.can_reset = true;
    page.frame();
    let reset = page.named("Reset the land");
    page.click(&reset);
    assert!(page.asks().is_empty());
    let all = page.named("Reset all");
    page.click(&all);
    assert_eq!(page.asks(), vec![Ask::LandReset]);
}

fn creator() -> Setup {
    use client_logic::creator::{Card, MemberRow, View};
    let view = View {
        eyebrow: "Step 4 of 5 · Household".into(),
        back: "Households".into(),
        next: "Choose a home →".into(),
        family: "Lind".into(),
        members: vec![
            MemberRow {
                name: "Ada".into(),
                ..MemberRow::default()
            },
            MemberRow {
                name: "Bo".into(),
                ..MemberRow::default()
            },
        ],
        max_members: 8,
        bonds_tab: true,
        name: "Ada".into(),
        randomize: "Randomize Ada".into(),
        traits: vec![Card {
            id: "neat".into(),
            label: "Neat".into(),
            desc: "Tidy".into(),
            ..Card::default()
        }],
        ..View::default()
    };
    Setup {
        step: Step::Household,
        ready: true,
        creator: Some(Creator {
            view,
            hear: "Hear Ada".into(),
            ..Creator::default()
        }),
        ..Setup::default()
    }
}

#[test]
fn creation_shows_its_members_and_tabs_and_asks_for_each_change() {
    use client_logic::creator::Edit;
    let mut page = Page::new(creator());
    assert_eq!(page.classed("cas").len(), 1, "Creation covers the steps");
    let tabs: Vec<Node> = page
        .nodes()
        .into_iter()
        .filter(|n| Page::attr(n, "role") == Some("tab"))
        .collect();
    assert_eq!(tabs.len(), 5, "Identity, Look, Traits, Perks, Bonds");
    assert_eq!(Page::attr(&tabs[0], "aria-selected"), Some("true"));
    page.click(&tabs[1]);
    assert_eq!(page.asks(), vec![Ask::Edit(Edit::Tab(1))]);
    let add = page.named("Add member");
    page.click(&add);
    assert_eq!(page.asks(), vec![Ask::Edit(Edit::Add)]);
    let next = page.named("Choose a home →");
    page.click(&next);
    assert_eq!(page.asks(), vec![Ask::CreatorNext]);
    let back = page.named("Households");
    page.click(&back);
    assert_eq!(page.asks(), vec![Ask::CreatorBack]);
    // Problems are said once asked for.
    if let Some(c) = &mut page.setup.creator {
        c.view.problems = vec!["Give your household a name".into()];
    }
    page.frame();
    assert!(
        page.nodes()
            .iter()
            .any(|n| Page::attr(n, "role") == Some("alert"))
    );
}

#[test]
fn step_four_s_own_card_opens_creation_then_plays_the_household_made() {
    let mut setup = creator();
    setup.creator = None;
    let mut page = Page::new(setup);
    let own = page.named("Create your own");
    page.click(&own);
    assert_eq!(page.asks(), vec![Ask::Create]);
    page.setup.own = Some(Offer {
        key: "own".into(),
        name: "Lind".into(),
        members: vec![Member {
            name: "Ada".into(),
            ..Member::default()
        }],
        ..Offer::default()
    });
    page.frame();
    assert_eq!(page.classed("made").len(), 1);
    let change = page.named("Change");
    page.click(&change);
    assert_eq!(page.asks(), vec![Ask::Create]);
    let pick = page.named("Choose your own household, the Linds");
    page.click(&pick);
    assert_eq!(page.asks(), vec![Ask::ChooseOwn]);
}

#[test]
fn a_narrow_canvas_stacks_the_head_the_world_and_the_panel() {
    let narrow = Canvas {
        width: 740.0,
        height: 1000.0,
        ratio: 1.0,
    };
    let mut ui = Ui::new(text());
    let mut setup = Setup {
        step: Step::Streets,
        name: "Silverfield".into(),
        ready: true,
        ..Setup::default()
    };
    for k in 1..4 {
        ui.invalidate();
        ui.frame(500.0 * f64::from(k), narrow, || 0.0, &mut |b| {
            screen(b, &mut setup)
        });
    }
    let nodes = ui.tree.nodes(ui.scale());
    let rect = |class: &str| {
        nodes
            .iter()
            .find(|n| Page::attr(n, "class").is_some_and(|v| v.split(' ').any(|c| c == class)))
            .unwrap_or_else(|| panic!("no .{class}"))
            .rect
    };
    let (head, view, panel) = (rect("head"), rect("view"), rect("panel"));
    // The head on top, then the world, then the panel as tall as the world, all across the frame; no figures.
    assert_eq!((head[0], head[1], head[2]), (20.0, 16.0, 700.0));
    assert!(
        (view[1] - (head[1] + head[3] + 12.0)).abs() < 0.5,
        "{head:?} {view:?}"
    );
    assert!(
        (panel[1] - (view[1] + view[3] + 12.0)).abs() < 0.5,
        "{view:?} {panel:?}"
    );
    assert!(
        (panel[3] - view[3]).abs() < 0.5 && (panel[1] + panel[3] - 904.0).abs() < 0.5,
        "{head:?} {view:?} {panel:?}"
    );
    assert!(
        nodes
            .iter()
            .all(|n| Page::attr(n, "class") != Some("stats"))
    );
    // The stage frames the world under the way on.
    let [l, t, r, b] = stage_box([740.0, 1000.0], Step::Streets);
    assert_eq!((l, r), (20.0, 720.0));
    assert!(
        t > view[1] + 40.0 && (b - (view[1] + view[3])).abs() < 0.5,
        "{t} {b} {view:?}"
    );
    // Wider: the side panel and the view beside it.
    assert!(!stacked(761.0, Step::Streets) && stacked(740.0, Step::Household));
}

/// Builds `setup` at a canvas `width` × `height` a few frames; its nodes.
fn nodes_at(setup: &mut Setup, width: f32, height: f32) -> Vec<Node> {
    let canvas = Canvas {
        width,
        height,
        ratio: 1.0,
    };
    let mut ui = Ui::new(text());
    for k in 1..4 {
        ui.invalidate();
        ui.frame(500.0 * f64::from(k), canvas, || 0.0, &mut |b| {
            screen(b, setup)
        });
    }
    ui.tree.nodes(ui.scale())
}

fn class_rect(nodes: &[Node], class: &str) -> [f32; 4] {
    nodes
        .iter()
        .find(|n| Page::attr(n, "class").is_some_and(|v| v.split(' ').any(|c| c == class)))
        .unwrap_or_else(|| panic!("no .{class}"))
        .rect
}

#[test]
fn narrow_layouts_put_nine_places_in_a_row_stack_step_four_and_hide_the_figures() {
    // Step 1 at 740 px: the nine places in one row (`minmax(68px, 1fr)`), three beside the world.
    let mut land = Setup {
        places: vec![("Place", ""); 9],
        figures: vec![("12".into(), "roads".into())],
        ..Setup::default()
    };
    let columns = |nodes: &[Node]| {
        nodes
            .iter()
            .find(|n| Page::attr(n, "class") == Some("places"))
            .and_then(|n| Page::attr(n, "data-columns"))
            .map(str::to_string)
    };
    assert_eq!(
        columns(&nodes_at(&mut land, 740.0, 1000.0)).as_deref(),
        Some("9")
    );
    assert_eq!(
        columns(&nodes_at(&mut land, 1920.0, 1080.0)).as_deref(),
        Some("3")
    );
    // The figures shown beside the world only over 1120 px.
    let figures = |nodes: &[Node]| {
        nodes
            .iter()
            .any(|n| Page::attr(n, "class") == Some("stats"))
    };
    assert!(figures(&nodes_at(&mut land, 1121.0, 900.0)));
    assert!(!figures(&nodes_at(&mut land, 1120.0, 900.0)));
    // Step 4 at 740 px: the head, then the world over the cards (1.8 shares), then the choices (1).
    let mut household = Setup {
        step: Step::Household,
        name: "Silverfield".into(),
        ready: true,
        ..Setup::default()
    };
    let nodes = nodes_at(&mut household, 740.0, 1000.0);
    let (view, panel, offer) = (
        class_rect(&nodes, "view"),
        class_rect(&nodes, "panel"),
        class_rect(&nodes, "offer"),
    );
    assert!(
        (view[3] / panel[3] - 1.8).abs() < 0.05,
        "{view:?} {panel:?}"
    );
    assert_eq!((offer[0], offer[2]), (20.0, 700.0));
    assert!(offer[1] > view[1] + 110.0 && (offer[1] + offer[3] - (view[1] + view[3])).abs() < 0.5);
    let [_, t, _, b] = stage_box([740.0, 1000.0], Step::Household);
    assert!(
        t < offer[1] && (b - (offer[1] - 10.0)).abs() < 0.5,
        "{t} {b} {offer:?}"
    );
}

#[test]
fn move_the_town_is_taken_up_and_a_question_asked_first_is_answered() {
    let mut page = Page::new(Setup {
        step: Step::Streets,
        name: "Silverfield".into(),
        ready: true,
        figures: vec![("12".into(), "roads".into())],
        ..Setup::default()
    });
    let mover = page.named("Move the town");
    assert_eq!(Page::attr(&mover, "aria-pressed"), Some("false"));
    page.click(&mover);
    assert_eq!(page.asks(), vec![Ask::MoveTown]);
    page.setup.moving = true;
    page.frame();
    assert_eq!(
        Page::attr(&page.named("Move the town"), "aria-pressed"),
        Some("true")
    );
    assert!(page.classed("hint").iter().any(|n| {
        n.name
            .starts_with("Click the land where the town should go.")
    }));
    page.setup.asked = Some(Asked {
        text: "Moving the town lays out the streets again: your streets and zones go.".into(),
        yes: "Move the town".into(),
        no: "Keep my layout".into(),
    });
    page.frame();
    assert_eq!(page.classed("confirm").len(), 1);
    let keep = page.named("Keep my layout");
    page.click(&keep);
    assert_eq!(page.asks(), vec![Ask::Answer(false)]);
    let yes = page
        .classed("danger")
        .into_iter()
        .next()
        .expect("the question's yes");
    page.click(&yes);
    assert_eq!(page.asks(), vec![Ask::Answer(true)]);
}

#[test]
fn step_five_asks_first_when_there_are_fewer_beds_than_sleepers() {
    let setup = Setup {
        step: Step::Home,
        ready: true,
        home: Home {
            family: "Novak".into(),
            living: "Moving in".into(),
            chosen: "9".into(),
            beds: Some("3 people are moving in, but this home has 2 bed places.".into()),
            ..Home::default()
        },
        ..Setup::default()
    };
    let mut page = Page::new(setup);
    let way = page.classed("move-in").pop().expect("Move in");
    page.click(&way);
    assert!(page.asks().is_empty(), "asked first, not moved in");
    assert!(page.setup.home.asking_beds);
    page.frame();
    let anyway = page.named("Move in anyway");
    page.click(&anyway);
    assert_eq!(page.asks(), vec![Ask::MoveIn]);
    assert!(!page.setup.home.asking_beds);
}

#[test]
fn creation_look_tab_toggles_face_groups() {
    let mut setup = creator();
    setup.creator.as_mut().unwrap().view.tab = 1;
    let mut page = Page::new(setup);
    // Only the first face group is open initially.
    assert!(page.nodes().iter().any(|n| n.name == "Jaw"));
    assert!(!page.nodes().iter().any(|n| n.name == "Cheekbones"));
    let cheeks = page.named("Cheeks");
    page.click(&cheeks);
    assert!(page.nodes().iter().any(|n| n.name == "Cheekbones"));
    let all = page.named("All");
    page.click(&all);
    assert!(page.nodes().iter().any(|n| n.name == "Lips"));
}
