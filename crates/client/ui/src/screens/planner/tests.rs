use super::grid::{self, Mode};
use super::*;
use crate::a11y::{Heard, Kind, Node};
use crate::kit::{Canvas, Pointer, Ui};
use crate::text::tests::text;
use client_base::testing::{check_golden, merged_content};
use serde_json::{Value, json};

fn content() -> Content {
    Content::new(merged_content()).expect("the shipped content")
}

#[test]
fn a_clock_is_a_quarter_hour_of_the_day() {
    assert_eq!(parse_clock("7:30"), Some(450.0));
    assert_eq!(parse_clock("07:30"), Some(450.0));
    assert_eq!(parse_clock("0730"), Some(450.0));
    assert_eq!(parse_clock("18"), Some(1080.0));
    // (Rounded to the quarter hour, as the time input's step does; midnight wraps.)
    assert_eq!(parse_clock("7:22"), Some(435.0));
    assert_eq!(parse_clock("23:58"), Some(0.0));
    assert_eq!(parse_clock("24:00"), None);
    assert_eq!(parse_clock("7:75"), None);
    assert_eq!(parse_clock("soon"), None);
    assert_eq!(parse_clock(""), None);
}

/// `goal_text` and `describe_home_wish` with the shipped content against the golden (`words_golden.json`).
#[test]
fn the_words_match_the_golden() {
    let g: Value = serde_json::from_str(include_str!("words_golden.json")).unwrap();
    let content = content();
    let goals = [
        ("getJob", 1.0, None, None, None),
        ("jobInField", 1.0, None, Some("office"), None),
        ("skill", 4.0, Some("cooking"), None, None),
        ("savings", 12500.0, None, None, None),
        ("friends", 3.0, None, None, None),
        ("own", 400.0, None, None, Some("armchair")),
        ("own", 400.0, None, None, Some("sofa")),
        ("own", 400.0, None, None, Some("nope")),
        ("nothing", 1.0, None, None, None),
    ];
    let goals: Vec<String> = goals
        .into_iter()
        .map(|(def, n, skill, category, object)| {
            goal_text(&content, def, n, skill, category, object)
        })
        .collect();
    let mut parts = vec![("/goals".to_string(), json!(goals))];
    for (i, case) in g["wishes"].as_array().unwrap().iter().enumerate() {
        let wish = serde_json::from_value(case["wish"].clone()).unwrap();
        let got = describe_home_wish(&content, &wish);
        let (kind, label, defs) = match &got.action {
            None => (None, None, None),
            Some(WishAction::Build) => (Some("build"), None, None),
            Some(WishAction::Repair(_)) => (Some("repair"), None, None),
            Some(WishAction::Catalog { label, defs }) => {
                (Some("catalog"), Some(label.clone()), Some(defs.clone()))
            }
        };
        let fields = json!({ "key": got.key, "text": got.text, "icon": got.icon, "kind": kind, "label": label,
            "defs": defs });
        for (k, v) in fields.as_object().unwrap() {
            parts.push((format!("/wishes/{i}/{k}"), v.clone()));
        }
    }
    check_golden(
        "crates/client/ui/src/screens/planner/words_golden.json",
        parts,
    );
}

#[test]
fn a_drag_moves_and_resizes_by_steps() {
    let content = content();
    let block = RoutineIn {
        id: Some(1.0),
        activity: "workout".into(),
        skill: None,
        days: 1.0,
        start: 390.0,
        minutes: 45.0,
    };
    // 130 px down is 300 minutes at 26 px an hour; a column is 100 px wide.
    let moved = grid::dragged(&content, &block, Mode::Move, [210.0, 52.0], 100.0);
    assert_eq!((moved.start, moved.days), (390.0 + 120.0, 4.0));
    // Past the day's ends it stops at the first and the last quarter hour.
    let top = grid::dragged(&content, &block, Mode::Move, [0.0, -1000.0], 100.0);
    assert_eq!(top.start, 0.0);
    let end = grid::dragged(&content, &block, Mode::Move, [0.0, 1000.0], 100.0);
    assert_eq!(end.start, 1440.0 - 15.0);
    // A block is at least one step long and no longer than its activity allows.
    let short = grid::dragged(&content, &block, Mode::Resize, [0.0, -1000.0], 100.0);
    assert_eq!(short.minutes, 15.0);
    let long = grid::dragged(&content, &block, Mode::Resize, [0.0, 1000.0], 100.0);
    assert_eq!(long.minutes, content.planner.max_minutes);
}

#[test]
fn keys_move_resize_turn_and_remove_a_block() {
    let content = content();
    let mut list = vec![RoutineIn {
        id: Some(1.0),
        activity: "workout".into(),
        skill: None,
        days: 1.0,
        start: 390.0,
        minutes: 45.0,
    }];
    for (key, start, minutes, days) in [
        ("ArrowDown", 405.0, 45.0, 1.0),
        ("ArrowUp", 390.0, 45.0, 1.0),
        ("Shift+ArrowDown", 390.0, 60.0, 1.0),
        ("Shift+ArrowUp", 390.0, 45.0, 1.0),
        ("ArrowRight", 390.0, 45.0, 2.0),
        ("ArrowLeft", 390.0, 45.0, 1.0),
        ("ArrowLeft", 390.0, 45.0, 64.0),
    ] {
        assert!(grid::key_edit(&content, &mut list, 0, key), "{key}");
        let r = &list[0];
        assert_eq!(
            (r.start, r.minutes, r.days),
            (start, minutes, days),
            "{key}"
        );
    }
    assert!(!grid::key_edit(&content, &mut list, 0, "Home"));
    assert!(grid::key_edit(&content, &mut list, 0, "Delete"));
    assert!(list.is_empty());
}

const CANVAS: Canvas = Canvas {
    width: 1400.0,
    height: 1000.0,
    ratio: 1.0,
};

/// The planner over the sample household, built headless.
struct Page {
    ui: Ui,
    planner: Planner,
    content: Content,
    sims: Vec<client_base::protocol_ui::SimView>,
    household: Vec<Routine>,
    now: f64,
    cmds: Vec<Cmd>,
}

impl Page {
    fn new() -> Page {
        let mut page = Page {
            ui: Ui::new(text()),
            planner: Planner::default(),
            content: content(),
            sims: sample::sims(3),
            household: sample::household(),
            now: 0.0,
            cmds: Vec::new(),
        };
        page.planner.show(Some(1.0));
        page.step(100.0);
        page.step(100.0);
        page
    }

    fn step(&mut self, ms: f64) {
        self.now += ms;
        if self.planner.due(self.now) {
            self.ui.invalidate();
        }
        let Page {
            ui,
            planner,
            content,
            sims,
            household,
            ..
        } = self;
        let data = Data {
            content,
            sims,
            household,
            day: 3.0,
            clock24h: true,
            creative: false,
            broken: &[],
            portrait: &|_| None,
        };
        ui.frame(self.now, CANVAS, || 0.0, &mut |b| planner.view(b, &data));
        self.cmds.extend(self.planner.take());
    }

    fn nodes(&self) -> Vec<Node> {
        self.ui.tree.nodes(self.ui.scale())
    }

    fn node(&self, name: &str) -> Node {
        self.nodes()
            .into_iter()
            .find(|n| {
                n.name == name || n.attrs.iter().any(|(k, v)| *k == "aria-label" && v == name)
            })
            .unwrap_or_else(|| {
                panic!(
                    "no node named {name}: {:?}",
                    self.nodes()
                        .iter()
                        .map(|n| (&n.name, n.rect))
                        .collect::<Vec<_>>()
                )
            })
    }

    fn centre(&self, name: &str) -> [f32; 2] {
        let [x, y, w, h] = self.node(name).rect;
        [x + w / 2.0, y + h / 2.0]
    }

    fn click(&mut self, name: &str) {
        let [x, y] = self.centre(name);
        self.ui.pointer(Pointer::Move, x, y, -1);
        self.ui.pointer(Pointer::Down, x, y, 0);
        self.ui.pointer(Pointer::Up, x, y, 0);
        self.step(50.0);
    }

    /// A block taken at its middle (or `at` below its top edge) and dragged by `by` pixels.
    fn drag(&mut self, from: [f32; 2], by: [f32; 2]) {
        self.ui.pointer(Pointer::Move, from[0], from[1], -1);
        self.ui.pointer(Pointer::Down, from[0], from[1], 0);
        self.step(20.0);
        for k in 1..=4 {
            let f = k as f32 / 4.0;
            self.ui
                .pointer(Pointer::Move, from[0] + by[0] * f, from[1] + by[1] * f, -1);
            self.step(20.0);
        }
        self.ui
            .pointer(Pointer::Up, from[0] + by[0], from[1] + by[1], 0);
        self.step(20.0);
    }

    fn key(&mut self, key: &str) {
        self.ui.key(key, false);
        self.step(20.0);
    }

    fn focus(&mut self, name: &str) {
        let id = self.node(name).id;
        self.ui.heard(Heard::Focus(id, true));
        self.step(20.0);
    }

    /// The week as the sim was last told it.
    fn sent(&self) -> Option<&Vec<RoutineIn>> {
        self.cmds.iter().rev().find_map(|c| match c {
            Cmd::SetRoutines(_, list) => Some(list),
            _ => None,
        })
    }
}

#[test]
fn the_planner_is_in_the_mirror_with_roles_and_names() {
    let page = Page::new();
    for name in [
        "Planner",
        "Everyone",
        "Ada",
        "Ben",
        "Work out",
        "Sleep",
        "Presets",
        "Week",
        "Calendar",
        "Work out, Mon 06:30, 45 min",
        "Train: Cooking, Tue 18:00, 1 h",
    ] {
        page.node(name);
    }
    // The household's blocks to skip, as check boxes: the second is off.
    page.node("Eat · 07:30");
    let read = page.node("Read & study · 16:00");
    assert!(
        read.attrs
            .iter()
            .any(|(k, v)| *k == "aria-checked" && v == "false")
    );
}

#[test]
fn the_goals_are_under_the_week_in_the_side_column() {
    let mut page = Page::new();
    // (The side column scrolls: the goals are below what is shown first.)
    page.ui.wheel(1100.0, 400.0, 700.0, 0);
    page.step(50.0);
    for name in [
        "Move Reach Cooking level 4",
        "Move Save $5,000",
        "Buy",
        "No",
        "Yes",
        "Not now",
        "Drop goal Reach Cooking level 4",
        "New goal",
    ] {
        page.node(name);
    }
    page.node("Progress of Reach Cooking level 4");
}

#[test]
fn a_chosen_activity_is_added_where_the_calendar_is_clicked() {
    let mut page = Page::new();
    page.click("Read & study");
    assert_eq!(
        page.node("Read & study")
            .attrs
            .iter()
            .find(|(k, _)| *k == "aria-pressed")
            .map(|a| a.1.as_str()),
        Some("true")
    );
    page.planner.grid.refresh(&page.ui);
    let [x, y, w, _] = page.planner.grid.body.expect("laid out");
    // Thursday at 10:00 (a column is a seventh of the width; an hour is 26 px).
    page.ui.pointer(
        Pointer::Move,
        x + w * 3.5 / 7.0,
        y + 600.0 * 26.0 / 60.0,
        -1,
    );
    page.ui
        .pointer(Pointer::Down, x + w * 3.5 / 7.0, y + 600.0 * 26.0 / 60.0, 0);
    page.ui
        .pointer(Pointer::Up, x + w * 3.5 / 7.0, y + 600.0 * 26.0 / 60.0, 0);
    page.step(50.0);
    page.node("Read & study, Thu 10:00, 1 h");
    page.step(400.0);
    let list = page.sent().expect("sent").clone();
    assert_eq!(list.len(), 4);
    assert_eq!(list[3].days, 8.0);
    // The new block is the one being edited.
    page.node("Activity");
    page.node("Duration");
    // A click on the chip again lets it go.
    page.click("Read & study");
    assert_eq!(
        page.node("Read & study")
            .attrs
            .iter()
            .find(|(k, _)| *k == "aria-pressed")
            .map(|a| a.1.as_str()),
        Some("false")
    );
}

#[test]
fn a_dragged_block_moves_and_goes_to_the_sim_when_it_is_let_go() {
    let mut page = Page::new();
    let from = page.centre("Work out, Mon 06:30, 45 min");
    // Two days over and 130 px (5 hours) down, in steps.
    page.planner.grid.refresh(&page.ui);
    let col = page.planner.grid.body.expect("the grid is laid out")[2] / 7.0;
    page.drag(from, [col * 2.0, 26.0 * 3.0]);
    // (Nothing is sent before the edit's 300 ms are over.)
    assert!(page.sent().is_none());
    page.step(350.0);
    let list = page.sent().expect("the week was sent").clone();
    let moved = list.iter().find(|r| r.activity == "workout").unwrap();
    // (Mon Wed Fri two days on: Wed Fri Sun.)
    assert_eq!((moved.start, moved.days), (390.0 + 180.0, 84.0));
    assert_eq!(list.len(), 3);
    assert!(matches!(page.cmds.last(), Some(Cmd::SetRoutines(Some(id), _)) if *id == 1.0));
}

#[test]
fn a_block_is_resized_by_its_bottom_edge_and_moved_by_keys() {
    let mut page = Page::new();
    let [x, y, w, h] = page.node("Work out, Mon 06:30, 45 min").rect;
    // The handle is the last 7 px of the block.
    page.drag([x + w / 2.0, y + h - 3.0], [0.0, 26.0]);
    page.step(350.0);
    let list = page.sent().expect("sent").clone();
    assert_eq!(
        list.iter()
            .find(|r| r.activity == "workout")
            .unwrap()
            .minutes,
        105.0
    );

    page.focus("Sleep, Mon 22:30, 8 h");
    page.key("ArrowDown");
    page.key("Shift+ArrowUp");
    page.step(350.0);
    let list = page.sent().unwrap().clone();
    let sleep = list.iter().find(|r| r.activity == "sleep").unwrap();
    assert_eq!(
        (sleep.start, sleep.minutes),
        (22.0 * 60.0 + 45.0, 8.0 * 60.0 - 15.0)
    );
}

#[test]
fn overlapping_blocks_are_outlined_and_not_sent() {
    let mut page = Page::new();
    // The workout is moved onto the sleep: two blocks overlap.
    page.focus("Work out, Mon 06:30, 45 min");
    for _ in 0..64 {
        page.key("ArrowDown");
    }
    page.step(1000.0);
    assert!(page.sent().is_none(), "an overlapping week is not sent");
    let hint = page.node("Two blocks overlap (outlined red): move or shorten one. Nothing is saved until they don't.");
    assert_eq!(hint.kind, Kind::Box);
}

#[test]
fn a_goal_is_moved_by_its_grip_keys() {
    let mut page = Page::new();
    page.focus("Move Reach Cooking level 4");
    page.key("ArrowDown");
    assert!(page.cmds.contains(&Cmd::MoveGoal(1.0, 0, 1)));
}

#[test]
fn the_week_is_sent_once_and_taken_back_from_the_sim() {
    let mut page = Page::new();
    page.focus("Sleep, Mon 22:30, 8 h");
    page.key("Shift+ArrowUp");
    page.key("Shift+ArrowUp");
    page.step(100.0);
    assert!(
        page.sent().is_none(),
        "300 ms after the last edit, not before"
    );
    page.step(250.0);
    assert_eq!(
        page.cmds
            .iter()
            .filter(|c| matches!(c, Cmd::SetRoutines(..)))
            .count(),
        1
    );
    // 400 ms later the sim's own list is shown again.
    page.step(500.0);
    assert!(page.planner.local.is_none());
    assert!(!page.planner.pending());
}

#[test]
fn keys_that_come_within_one_frame_all_count() {
    let mut page = Page::new();
    page.focus("Train: Cooking, Tue 18:00, 1 h");
    for key in ["ArrowDown", "Shift+ArrowDown", "ArrowRight"] {
        page.ui.key(key, false);
    }
    page.step(100.0);
    page.step(300.0);
    let list = page.sent().expect("sent").clone();
    let train = list.iter().find(|r| r.activity == "train").unwrap();
    assert_eq!(
        (train.start, train.minutes, train.days),
        (1095.0, 75.0, 84.0)
    );
}

#[test]
fn an_activity_dragged_from_the_palette_is_added_where_it_is_dropped() {
    let mut page = Page::new();
    // A block is selected first (the editor is shown beside the week).
    page.click("Sleep, Mon 22:30, 8 h");
    let from = page.centre("Create");
    page.planner.grid.refresh(&page.ui);
    let [x, y, w, _] = page.planner.grid.body.expect("laid out");
    // Saturday at 10:00.
    let to = [x + w * 5.5 / 7.0, y + 600.0 * 26.0 / 60.0];
    page.drag(from, [to[0] - from[0], to[1] - from[1]]);
    page.step(400.0);
    let list = page.sent().expect("sent").clone();
    let created = list
        .iter()
        .find(|r| r.activity == "create")
        .expect("a block of the dragged activity");
    assert_eq!((created.days, created.start), (32.0, 600.0));
}

#[test]
fn closing_with_overlapping_blocks_warns_before_discarding() {
    let mut page = Page::new();
    page.focus("Work out, Mon 06:30, 45 min");
    for _ in 0..64 {
        page.key("ArrowDown");
    }
    page.step(50.0);
    // Attempting to close asks before discarding overlapping edits.
    page.click("Close");
    assert!(page.planner.open, "planner stays open on conflict");
    page.node("Discard & close");
    page.click("Keep editing");
    assert!(page.planner.open);
    page.click("Close");
    page.click("Discard & close");
    assert!(!page.planner.open);
    assert!(page.sent().is_none());
}

#[test]
fn copy_from_copies_another_residents_schedule() {
    let mut page = Page::new();
    page.click("Copy schedule from");
    let ben_opt = page
        .nodes()
        .into_iter()
        .find(|n| n.name == "Ben" && n.attrs.iter().any(|(k, v)| *k == "role" && v == "option"))
        .expect("Ben option in copy menu");
    let [x, y, w, h] = ben_opt.rect;
    page.ui.pointer(Pointer::Move, x + w / 2.0, y + h / 2.0, -1);
    page.ui.pointer(Pointer::Down, x + w / 2.0, y + h / 2.0, 0);
    page.ui.pointer(Pointer::Up, x + w / 2.0, y + h / 2.0, 0);
    page.step(50.0);
    page.click("Replace");
    page.step(400.0);
    let sent = page.sent().expect("copied schedule sent");
    let bens_len = page.sims[1].plan.as_ref().unwrap().routines.len();
    assert_eq!(sent.len(), bens_len);
}
