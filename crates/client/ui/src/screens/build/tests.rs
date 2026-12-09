//! Build mode's screens built headless: what is in the mirror, and what a press asks of the game.

use super::*;
use crate::a11y::Node;
use crate::kit::{Canvas, Pointer, Ui};
use crate::text::tests::text;
use client_base::household_types::HouseholdDraft;
use client_base::protocol_build::{EdgeEdit, FacePaint};
use client_base::protocol_command::ItemAction;
use client_base::protocol_ui::{GoalIn, Lifespan, RoutineIn, SocialEvent};
use client_base::render_types::WallMode;
use client_base::testing::merged_content;
use client_logic::game_state::{BuildTool, BuyFilter, Customising, GameMode, Placing, PorchMode};

/// The game as the screens' asks leave it, and every control called (with its arguments).
#[derive(Default)]
struct Rec {
    game: Game,
    calls: Vec<String>,
}

impl Host for Rec {
    fn game_mut(&mut self) -> &mut Game {
        &mut self.game
    }

    fn sound(&mut self, name: &'static str) {
        self.calls.push(format!("sound {name}"));
    }
}

impl GameControls for Rec {
    fn set_speed(&mut self, speed: f64) {
        self.calls.push(format!("set_speed {:?}", (speed,)));
    }
    fn toggle_pause(&mut self) {
        self.calls.push("toggle_pause".into());
    }
    fn select_sim(&mut self, id: f64) {
        self.calls.push(format!("select_sim {:?}", (id,)));
    }
    fn inspect(&mut self, id: Option<f64>) {
        self.calls.push(format!("inspect {:?}", (id,)));
    }
    fn follow(&mut self, id: Option<f64>) {
        self.calls.push(format!("follow {:?}", (id,)));
    }
    fn enter_walk(&mut self, id: f64) {
        self.calls.push(format!("enter_walk {:?}", (id,)));
    }
    fn exit_walk(&mut self) {
        self.calls.push("exit_walk".into());
    }
    fn open_talk(&mut self, id: Option<f64>) {
        self.calls.push(format!("open_talk {:?}", (id,)));
    }
    fn answer(&mut self, words: &str, before: &str) {
        self.calls.push(format!("answer {:?}", (words, before)));
    }
    fn frame_house(&mut self) {
        self.calls.push("frame_house".into());
    }
    fn toggle_journal(&mut self) {
        self.calls.push("toggle_journal".into());
    }
    fn set_lifespan(&mut self, lifespan: Lifespan) {
        self.calls.push(format!("set_lifespan {:?}", (lifespan,)));
    }
    fn adopt(&mut self, child: bool) {
        self.calls.push(format!("adopt {:?}", (child,)));
    }
    fn set_player_moves(&mut self, enabled: bool) {
        self.calls
            .push(format!("set_player_moves {:?}", (enabled,)));
    }
    fn show_event(&mut self, event: &SocialEvent) {
        self.calls.push(format!("show_event {:?}", (event,)));
    }
    fn open_planner(&mut self, who: Option<Option<f64>>) {
        self.calls.push(format!("open_planner {:?}", (who,)));
    }
    fn set_routines(&mut self, sim: Option<f64>, routines: Vec<RoutineIn>) {
        self.calls
            .push(format!("set_routines {:?}", (sim, routines)));
    }
    fn skip_household_routine(&mut self, sim: f64, routine: f64, skip: bool) {
        self.calls
            .push(format!("skip_household_routine {:?}", (sim, routine, skip)));
    }
    fn add_goal(&mut self, sim: f64, goal: GoalIn) {
        self.calls.push(format!("add_goal {:?}", (sim, goal)));
    }
    fn remove_goal(&mut self, sim: f64, index: f64) {
        self.calls.push(format!("remove_goal {:?}", (sim, index)));
    }
    fn move_goal(&mut self, sim: f64, index: f64, to: f64) {
        self.calls.push(format!("move_goal {:?}", (sim, index, to)));
    }
    fn accept_suggestion(&mut self, sim: f64, index: f64) {
        self.calls
            .push(format!("accept_suggestion {:?}", (sim, index)));
    }
    fn dismiss_suggestion(&mut self, sim: f64, index: f64) {
        self.calls
            .push(format!("dismiss_suggestion {:?}", (sim, index)));
    }
    fn accept_purchase(&mut self, sim: f64) {
        self.calls.push(format!("accept_purchase {:?}", (sim,)));
    }
    fn decline_purchase(&mut self, sim: f64) {
        self.calls.push(format!("decline_purchase {:?}", (sim,)));
    }
    fn open_catalog(&mut self, filter: BuyFilter) {
        self.calls.push(format!("open_catalog {:?}", (filter,)));
    }
    fn join_career(&mut self, career: f64, level: f64) {
        self.calls
            .push(format!("join_career {:?}", (career, level)));
    }
    fn quit_career(&mut self) {
        self.calls.push("quit_career".into());
    }
    fn visit(&mut self, plot: f64) {
        self.calls.push(format!("visit {:?}", (plot,)));
    }
    fn go_home(&mut self) {
        self.calls.push("go_home".into());
    }
    fn look_at(&mut self, x: f64, z: f64) {
        self.calls.push(format!("look_at {:?}", (x, z)));
    }
    fn look_inside(&mut self, plot: Option<f64>) {
        self.calls.push(format!("look_inside {:?}", (plot,)));
    }
    fn socialize(&mut self, target: f64, social: f64) {
        self.calls.push(format!("socialize {:?}", (target, social)));
    }
    fn phone(&mut self, action: f64, contact: Option<f64>) {
        self.calls.push(format!("phone {:?}", (action, contact)));
    }
    fn use_object(&mut self, object_id: f64, interaction: f64) {
        self.calls
            .push(format!("use_object {:?}", (object_id, interaction)));
    }
    fn use_item(&mut self, item_id: f64, action: ItemAction) {
        self.calls.push(format!("use_item {:?}", (item_id, action)));
    }
    fn walk_to(&mut self, sim: f64, x: f64, z: f64) {
        self.calls.push(format!("walk_to {:?}", (sim, x, z)));
    }
    fn switch_lamp(&mut self, object_id: f64) {
        self.calls.push(format!("switch_lamp {:?}", (object_id,)));
    }
    fn draw_curtains(&mut self, object_id: f64) {
        self.calls.push(format!("draw_curtains {:?}", (object_id,)));
    }
    fn cancel_action(&mut self, index: f64) {
        self.calls.push(format!("cancel_action {:?}", (index,)));
    }
    fn set_wall_mode(&mut self, mode: WallMode) {
        self.calls.push(format!("set_wall_mode {:?}", (mode,)));
    }
    fn close_menu(&mut self) {
        self.calls.push("close_menu".into());
    }
    fn open_pause_menu(&mut self) {
        self.calls.push("open_pause_menu".into());
    }
    fn set_mode(&mut self, mode: GameMode) {
        self.calls.push(format!("set_mode {:?}", (mode,)));
    }
    fn set_build_tab(&mut self, tab: BuildTab) {
        self.calls.push(format!("set_build_tab {:?}", (tab,)));
    }
    fn start_placing(&mut self, def: &str) {
        self.calls.push(format!("start_placing {:?}", (def,)));
    }
    fn start_moving(&mut self, object_id: f64) {
        self.calls.push(format!("start_moving {:?}", (object_id,)));
    }
    fn reset_size(&mut self, object_id: f64) {
        self.calls.push(format!("reset_size {:?}", (object_id,)));
    }
    fn rotate_placing(&mut self, fine: bool) {
        self.calls.push(format!("rotate_placing {:?}", (fine,)));
    }
    fn cancel_placing(&mut self) {
        self.calls.push("cancel_placing".into());
    }
    fn sell(&mut self, object_id: f64) {
        self.calls.push(format!("sell {:?}", (object_id,)));
    }
    fn repair(&mut self, object_id: f64) {
        self.calls.push(format!("repair {:?}", (object_id,)));
    }
    fn undo(&mut self) {
        self.calls.push("undo".into());
    }
    fn redo(&mut self) {
        self.calls.push("redo".into());
    }
    fn land_reset(&mut self) {
        self.calls.push("land_reset".into());
    }
    fn recolor(&mut self, object_id: f64, colors: Option<&PartColors>) {
        self.calls
            .push(format!("recolor {:?}", (object_id, colors)));
    }
    fn color_placing(&mut self, colors: Option<PartColors>) {
        self.calls.push(format!("color_placing {:?}", (colors,)));
    }
    fn upgrade(&mut self, object_id: f64) {
        self.calls.push(format!("upgrade {:?}", (object_id,)));
    }
    fn toggle_eyedropper(&mut self) {
        self.calls.push("toggle_eyedropper".into());
    }
    fn set_storey(&mut self, storey: f64) {
        self.calls.push(format!("set_storey {:?}", (storey,)));
    }
    fn build_garage_at_drive(&mut self) {
        self.calls.push("build_garage_at_drive".into());
    }
    fn sell_garage(&mut self) {
        self.calls.push("sell_garage".into());
    }
    fn remove_porch_here(&mut self) {
        self.calls.push("remove_porch_here".into());
    }
    fn set_porch_mode(&mut self, mode: PorchMode, size: Option<[f64; 2]>) {
        self.calls
            .push(format!("set_porch_mode {:?}", (mode, size)));
    }
    fn set_roof(&mut self, style: f64, color: f64) {
        self.calls.push(format!("set_roof {:?}", (style, color)));
    }
    fn save_blueprint(&mut self, name: &str) {
        self.calls.push(format!("save_blueprint {:?}", (name,)));
    }
    fn build_blueprint(&mut self, id: &str) {
        self.calls.push(format!("build_blueprint {:?}", (id,)));
    }
    fn set_build_tool(&mut self, tool: BuildTool) {
        self.calls.push(format!("set_build_tool {:?}", (tool,)));
    }
    fn pick_stair(&mut self, index: f64) {
        self.calls.push(format!("pick_stair {:?}", (index,)));
    }
    fn build(&mut self, edits: Vec<EdgeEdit>) {
        self.calls.push(format!("build {:?}", (edits,)));
    }
    fn paint(&mut self, faces: Vec<FacePaint>) {
        self.calls.push(format!("paint {:?}", (faces,)));
    }
    fn move_in(&mut self, household: &HouseholdDraft) {
        self.calls.push(format!("move_in {:?}", (household,)));
    }
    fn debug_report(&mut self, note: &str) {
        self.calls.push(format!("debug_report {:?}", (note,)));
    }
    fn current_state(&mut self) {
        self.calls.push("current_state".into());
    }
}

const CANVAS: Canvas = Canvas {
    width: 1600.0,
    height: 1000.0,
    ratio: 1.0,
};

struct Page {
    ui: Ui,
    build: BuildUi,
    content: Content,
    rec: Rec,
    now: f64,
}

impl Page {
    fn new() -> Page {
        let content = Content::new(merged_content()).expect("the shipped content");
        let mut rec = Rec::default();
        rec.game.live.mode = GameMode::Build;
        rec.game.people.funds = 5000.0;
        let mut page = Page {
            ui: Ui::new(text()),
            build: BuildUi::default(),
            content,
            rec,
            now: 0.0,
        };
        page.step(100.0);
        page.step(100.0);
        page
    }

    fn step(&mut self, ms: f64) {
        self.now += ms;
        let Page {
            ui,
            build,
            content,
            rec,
            now,
            ..
        } = self;
        let paint = |_: &str| {
            vec![
                PaintSlot {
                    material: "body".into(),
                    label: "Body".into(),
                },
                PaintSlot {
                    material: "legs".into(),
                    label: "Legs".into(),
                },
            ]
        };
        let picture = |_: &str| None;
        let view = View {
            game: &rec.game,
            content,
            tips_seen: &[],
            clock24h: true,
            reduced_motion: false,
            paint: &paint,
            picture: &picture,
            staged: false,
            blueprints: &[],
        };
        ui.invalidate();
        build.before(ui);
        ui.frame(*now, CANVAS, || 0.0, &mut |b| {
            build_mode(b, build, &view, *now)
        });
        build.run(rec);
    }

    fn nodes(&self) -> Vec<Node> {
        self.ui.tree.nodes(self.ui.scale())
    }

    fn find(&self, name: &str) -> Option<Node> {
        self.nodes().into_iter().find(|n| {
            n.name == name || n.attrs.iter().any(|(k, v)| *k == "aria-label" && v == name)
        })
    }

    fn node(&self, name: &str) -> Node {
        self.find(name).unwrap_or_else(|| {
            panic!(
                "no node named {name}: {:?}",
                self.nodes()
                    .iter()
                    .map(|n| n.name.clone())
                    .collect::<Vec<_>>()
            )
        })
    }

    fn attr(&self, name: &str, attr: &str) -> Option<String> {
        self.node(name)
            .attrs
            .iter()
            .find(|(k, _)| *k == attr)
            .map(|(_, v)| v.clone())
    }

    /// The tab named `name`: whether it is selected.
    fn selected(&self, name: &str) -> bool {
        self.nodes().iter().any(|n| {
            n.name == name
                && n.attrs.iter().any(|(k, v)| *k == "role" && v == "tab")
                && n.attrs
                    .iter()
                    .any(|(k, v)| *k == "aria-selected" && v == "true")
        })
    }

    /// The catalog's tiles' names.
    fn tiles(&self) -> Vec<String> {
        self.nodes()
            .into_iter()
            .filter(|n| n.attrs.iter().any(|(k, v)| *k == "class" && v == "card"))
            .filter_map(|n| {
                n.attrs
                    .iter()
                    .find(|(k, _)| *k == "aria-label")
                    .map(|(_, v)| v.clone())
            })
            .collect()
    }

    fn click(&mut self, name: &str) {
        let rect = self.node(name).rect;
        self.press(rect);
    }

    /// The node named `name` inside the group named `group`, clicked.
    fn click_in(&mut self, group: &str, name: &str) {
        let parent = self.node(group).id;
        let n = self.nodes().into_iter().find(|n| {
            n.parent == parent
                && (n.name == name || n.attrs.iter().any(|(k, v)| *k == "aria-label" && v == name))
        });
        self.press(n.unwrap_or_else(|| panic!("no {name} in {group}")).rect);
    }

    fn press(&mut self, [x, y, w, h]: [f32; 4]) {
        let (x, y) = (x + w / 2.0, y + h / 2.0);
        self.ui.pointer(Pointer::Move, x, y, -1);
        self.ui.pointer(Pointer::Down, x, y, 0);
        self.ui.pointer(Pointer::Up, x, y, 0);
        self.step(50.0);
        self.step(50.0);
    }

    fn called(&self, call: &str) -> bool {
        self.rec.calls.iter().any(|c| c == call)
    }
}

#[test]
fn the_catalog_is_in_the_mirror_and_a_tile_picks_its_item() {
    let mut page = Page::new();
    for name in [
        "Furnish",
        "Build mode",
        "Construct",
        "Home",
        "Land",
        "Undo",
        "Redo",
        "Eyedropper",
        "Search furniture",
        "Furniture category",
        "Everything",
    ] {
        page.node(name);
    }
    assert!(page.selected("Furnish"));
    assert_eq!(page.attr("Undo", "disabled").as_deref(), Some(""));
    // A tile: its name and price in the mirror; a press starts placing it.
    let def = page
        .content
        .shop
        .iter()
        .find(|d| d.stairs != Some(true) && d.price.is_some_and(|p| p > 0.0 && p < 5000.0))
        .unwrap()
        .clone();
    let label = format!(
        "{}, {}",
        def.name,
        money(def.price.unwrap(), &page.content.economy.currency)
    );
    page.click(&label);
    assert!(
        page.called(&format!("start_placing ({:?},)", def.id)),
        "{:?}",
        page.rec.calls
    );
    assert!(page.called("sound pick"));
    // In hand: its card above the dock, and "Put it back".
    page.rec.game.build.placing = Some(Placing {
        def: def.id.clone(),
        rot: 0.0,
        turn: 0.0,
        colors: None,
        object_id: None,
        size: None,
        tall: None,
    });
    page.step(50.0);
    page.node("In hand");
    // Its card's turntable: an image named "Preview", the one the bench's tools drag to turn it (and the one a
    // screen reader reads: the mirror's element takes its name from this attribute).
    let preview = page.node("Preview");
    assert_eq!(page.attr("Preview", "role").as_deref(), Some("img"));
    assert!(
        preview.rect[2] > 0.0 && preview.rect[3] > 0.0,
        "{:?}",
        preview.rect
    );
    page.click("Put it back");
    assert!(page.called("cancel_placing"));
}

#[test]
fn a_category_and_the_search_narrow_the_catalog() {
    let mut page = Page::new();
    let first = page.content.buy_categories[0].label.clone();
    let id = page.content.buy_categories[0].id.clone();
    let of = |p: &Page, name: &str| {
        p.content
            .shop
            .iter()
            .find(|d| name.starts_with(&format!("{}, ", d.name)))
            .and_then(|d| d.category.clone())
    };
    assert!(
        page.tiles()
            .iter()
            .any(|t| of(&page, t) != Some(id.clone()))
    );
    page.click(&first);
    assert!(page.selected(&first));
    let shown = page.tiles();
    assert!(
        !shown.is_empty() && shown.iter().all(|t| of(&page, t) == Some(id.clone())),
        "{shown:?}"
    );
    // A wish narrows it to what it names, and its chip clears it.
    page.click("Everything");
    page.rec.game.live.buy_filter = Some(BuyFilter {
        label: "A sofa".into(),
        defs: Some(["sofa".to_string()].into_iter().collect()),
        ..BuyFilter::default()
    });
    page.step(50.0);
    assert_eq!(page.tiles().len(), 1);
    page.click("A sofa");
    assert!(page.rec.game.live.buy_filter.is_none());
}

#[test]
fn the_construct_tab_picks_tools_and_looks() {
    let mut page = Page::new();
    page.rec.game.build.build_tab = BuildTab::Build;
    page.step(50.0);
    page.node("Build tool");
    page.click("Door");
    assert!(page.called(&format!("set_build_tool ({:?},)", BuildTool::Door)));
    page.rec.game.build.build_tool = BuildTool::Door;
    page.step(50.0);
    page.node("Door style");
    let second = page.content.door_styles[1].label.clone();
    page.click(&second);
    assert_eq!(page.rec.game.build.build_look.door, 1.0);
    // Walls: the form and the covering.
    page.rec.game.build.build_tool = BuildTool::Wall;
    page.step(50.0);
    page.click("Half");
    assert_eq!(page.rec.game.build.build_look.form, 1.0);
    let cover = page.content.wall_coverings[2].label.clone();
    page.click(&cover);
    assert_eq!(page.rec.game.build.build_look.cover, 3.0);
    // The porch's pieces and a canopy's size.
    page.rec.game.build.build_tool = BuildTool::Porch;
    page.rec.game.build.porch_mode = PorchMode::Canopy;
    page.step(50.0);
    page.click("Wider");
    assert!(
        page.called(&format!(
            "set_porch_mode ({:?}, {:?})",
            PorchMode::Canopy,
            Some([3.0, 2.0])
        )),
        "{:?}",
        page.rec.calls
    );
    // Blueprints: a name and Save.
    page.rec.game.build.build_tool = BuildTool::Blueprint;
    page.step(50.0);
    page.click("Save this house");
    assert!(
        page.rec
            .calls
            .iter()
            .any(|c| c.starts_with("save_blueprint")),
        "{:?}",
        page.rec.calls
    );
}

#[test]
fn the_colour_studio_colours_the_thing_in_hand_on_done() {
    let mut page = Page::new();
    let def = page
        .content
        .shop
        .iter()
        .find(|d| d.stairs != Some(true))
        .unwrap()
        .id
        .clone();
    page.rec.game.build.placing = Some(Placing {
        def: def.clone(),
        rot: 0.0,
        turn: 0.0,
        colors: None,
        object_id: None,
        size: None,
        tall: None,
    });
    page.rec.game.build.customising = Some(Customising {
        def,
        object_id: None,
    });
    page.step(50.0);
    let name = page.content.object_colors[0].label.clone();
    page.node("Parts");
    page.click("Legs");
    assert_eq!(page.attr("Legs", "aria-checked").as_deref(), Some("true"));
    page.click_in("Colour of the legs", &name);
    page.click("Done");
    let color = page.content.object_colors[0].color.to_lowercase();
    assert!(
        page.rec
            .calls
            .iter()
            .any(|c| c.starts_with("color_placing") && c.contains("legs") && c.contains(&color)),
        "{:?}",
        page.rec.calls
    );
    assert!(page.rec.game.build.customising.is_none());
}

/// How long a build of the catalog takes (`cargo test -p client-ui --lib build::tests::time -- --ignored --nocapture`).
#[test]
#[ignore]
fn time() {
    let mut page = Page::new();
    page.rec.game.people.roster = (0..3)
        .map(|i| client_base::protocol_build::SimInfo {
            id: f64::from(i),
            name: format!("Ann {i}"),
            household: 0.0,
            traits: vec!["bookworm".into(), "foodie".into()],
            ..serde_json::from_value(serde_json::json!({"id":0,"name":"","household":0,"gender":"female","attractedTo":[],"appearance":null,"traits":[],"perks":[]})).unwrap()
        })
        .collect();
    for _ in 0..5 {
        page.step(16.0);
    }
    let t = std::time::Instant::now();
    for _ in 0..50 {
        page.step(16.0);
    }
    let ms = t.elapsed().as_secs_f64() * 1000.0 / 50.0;
    println!(
        "a frame with the catalog built: {ms:.3} ms; work {:?}",
        page.ui.work
    );
}
