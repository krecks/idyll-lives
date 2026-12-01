//! The Construct tab (`BuildPanel`, `BuildTools`, `LookPicker`, `Blueprints`): the tools in groups, the looks for
//! the tool in hand beside them (made from the content: finish and colour, leaf, glazing, fence kind, roof shape),
//! the blueprints; one line of how-to in the dock's head.

use super::*;
use crate::kit::Field;
use crate::kit::path::{Drawing, circle, rect};
use crate::layout::Paint;
use client_base::content_types_a::StairShape;
use client_base::content_types_b::{DoorLeaf, FenceKind, Panes, RoofShape, Shutters, WallFinish};
use client_logic::flat_build::flat_refuses;
use client_logic::game_state::{BuildLook, BuildTool, PorchMode};
use client_logic::place::{Lots, plot_info};

/// A tool of the toolbar.
pub(super) struct Tool {
    pub id: BuildTool,
    pub label: &'static str,
    pub icon: &'static str,
    pub unit: &'static str,
    pub hint: &'static str,
    pub note: &'static str,
}

const fn tool(
    id: BuildTool,
    label: &'static str,
    icon: &'static str,
    unit: &'static str,
    hint: &'static str,
    note: &'static str,
) -> Tool {
    Tool {
        id,
        label,
        icon,
        unit,
        hint,
        note,
    }
}

pub(super) const TOOLS: [&[Tool]; 5] = [
    &[
        tool(
            BuildTool::Wall,
            "Wall",
            "icon.ui.wall",
            "/m",
            "Drag along the grid to build · at 45° for a diagonal",
            "Furniture can't stand on tiles a diagonal wall crosses.",
        ),
        tool(
            BuildTool::Room,
            "Room",
            "icon.ui.room",
            "/m",
            "Drag out a rectangle, then add a door",
            "An empty room can be closed off; residents and furniture can't be shut in.",
        ),
        tool(
            BuildTool::Fence,
            "Fence",
            "icon.ui.fence",
            "/m",
            "Drag along the grid, then add a gate",
            "Fences keep a garden outdoors (no floor, no roof); leave a gate so nobody is shut in.",
        ),
        tool(
            BuildTool::Gate,
            "Gate",
            "icon.ui.gate",
            "",
            "Click a fence (or open ground) to fit a gate",
            "Leave a gate so nobody is shut in.",
        ),
        tool(
            BuildTool::Garage,
            "Garage",
            "icon.ui.garage",
            "",
            "Click the driveway for one at its end, or anywhere on your lot · R turns it · click your garage to take it down",
            "A garage for the car, outdoors on the ground. The car parks in front of one at the end of the driveway. One per home; taken down, it sells back like furniture.",
        ),
        tool(
            BuildTool::Porch,
            "Porch",
            "icon.ui.porch",
            "",
            "Click a door for a porch over it, or pick a piece and click your lot · R turns a piece · click one to take it down",
            "A porch over an outside door on the ground floor: a landing, two posts, a little gabled roof and a lamp, in your house’s colours. Or make your own from posts, canopies and step platforms. Posts can’t be walked through; taken down, they all sell back like furniture.",
        ),
        tool(
            BuildTool::Stairs,
            "Stairs",
            "icon.ui.stairs",
            "",
            "Pick a staircase, click where it starts · R turns it · click your stairs to move them",
            "Build the storey above first. Stairs placed in the basement lead up into a room on the ground floor. A flight is climbed from the front, a spiral from any side; nothing can stand on the steps or where they come up.",
        ),
        tool(
            BuildTool::Roof,
            "Roof",
            "icon.ui.roof",
            "",
            "Pick a shape and a colour: the whole roof changes at once",
            "The roof covers every room of the house. Changing it is free.",
        ),
    ],
    &[
        tool(
            BuildTool::Paint,
            "Paint",
            "icon.skill.creativity",
            "",
            "Click the side of a wall, or drag along walls · Shift-click: a whole room",
            "Each side of a wall has its own covering.",
        ),
        tool(
            BuildTool::Floor,
            "Floor",
            "icon.ui.floor",
            "",
            "Click a tile, or drag over several · Shift-click: a whole room",
            "Floors go inside rooms; every tile can have its own.",
        ),
    ],
    &[
        tool(
            BuildTool::Door,
            "Door",
            "icon.ui.door",
            "",
            "Click a wall to fit a door · click one to resize it",
            "Doors go into full-height walls, straight or diagonal; pick another style to replace one.",
        ),
        tool(
            BuildTool::Window,
            "Window",
            "icon.ui.window",
            "",
            "Click a wall to fit a window · click one to resize it",
            "Windows go into full-height walls, straight or diagonal; pick another style to replace one.",
        ),
    ],
    &[
        tool(
            BuildTool::Remove,
            "Remove",
            "icon.ui.eraser",
            "/m",
            "Drag along walls to tear them down · click a door or window to wall it up",
            "Residents and furniture can't be shut in.",
        ),
        tool(
            BuildTool::Move,
            "Move",
            "icon.ui.move",
            "",
            "Drag a room where it should go",
            "The room's walls, doors, windows, floor and furniture come along; walls it shares with another room stay.",
        ),
    ],
    &[tool(
        BuildTool::Blueprint,
        "Blueprints",
        "icon.ui.blueprint",
        "",
        "Save the house you built, or build a saved one on a cleared lot",
        "A blueprint is built all at once, turned to face the street, and paid like building it by hand.",
    )],
];

/// The interface's own drawings (once): the Land tab's hills, Redo, "as made", the wall forms, the stairs and the
/// porch pieces (single colour: tinted by the element).
pub(super) fn drawings(b: &mut Build) {
    let d = &mut b.ui.drawings;
    let mut add = |name: &str, view: [f32; 4], paths: &[(&str, bool)]| {
        let mut dr = Drawing::new(view);
        for (p, fill) in paths {
            if *fill {
                dr.fill(*p, [0.0, 0.0, 0.0, 1.0], false);
            } else {
                dr.stroke(*p, [0.0, 0.0, 0.0, 1.0], 2.0);
            }
        }
        d.name(name, dr);
    };
    let v = [0.0, 0.0, 24.0, 24.0];
    add(
        "build.land",
        v,
        &[(
            "M1.5 20.5 8.5 9l4 6 2.5-3.5 7.5 9zM17.5 7.5a2.5 2.5 0 1 0 0-5 2.5 2.5 0 0 0 0 5z",
            false,
        )],
    );
    add(
        "build.redo",
        v,
        &[
            ("M15 14l5-5-5-5", false),
            ("M20 9H9.5a5.5 5.5 0 0 0 0 11H13", false),
        ],
    );
    add(
        "build.made",
        [0.0, 0.0, 16.0, 16.0],
        &[("M3 13 13 3", false)],
    );
    add(
        "build.heart",
        v,
        &[(
            "M12 21s-7.5-4.6-9.6-9.2C1 8.6 3 5 6.5 5c2 0 3.6 1.1 5.5 3.2C13.9 6.1 15.5 5 17.5 5 21 5 23 8.6 21.6 11.8 19.5 16.4 12 21 12 21z",
            true,
        )],
    );
    let star = "M12 2.5l2.9 6.1 6.6.8-4.9 4.6 1.3 6.6L12 17.3l-5.9 3.3 1.3-6.6-4.9-4.6 6.6-.8z";
    add("build.star", v, &[(star, true)]);
    add("build.star.empty", v, &[(star, false)]);
    add(
        "build.form.full",
        [0.0, 0.0, 22.0, 22.0],
        &[(&rect(5.0, 2.0, 12.0, 18.0, 1.5), true)],
    );
    add(
        "build.form.half",
        [0.0, 0.0, 22.0, 22.0],
        &[(&rect(5.0, 11.0, 12.0, 9.0, 1.5), true)],
    );
    add(
        "build.stair.spiral",
        v,
        &[
            (&circle(12.0, 12.0, 9.0), false),
            ("M12 12V4M12 12l7 2M12 12l-6 4", false),
        ],
    );
    add("build.stair.flight", v, &[("M3 20h5v-5h5v-5h5V5", false)]);
    add(
        "build.porch.door",
        v,
        &[
            ("M4 10 12 4l8 6", false),
            ("M6 9v11M18 9v11M3 20h18", false),
            ("M10 20v-6h4v6", false),
        ],
    );
    add(
        "build.porch.post",
        v,
        &[("M12 4v14M8.5 20h7M10 18h4", false)],
    );
    add(
        "build.porch.canopy",
        v,
        &[("M3 14 12 6l9 8", false), ("M7 13v7M17 13v7", false)],
    );
    add(
        "build.porch.step",
        v,
        &[("M3 18h4v-3h14", false), ("M3 21h18", false)],
    );
}

/// A card's picture: layers of one colour each over the same box (`view`), drawn as masks.
struct Art {
    view: [f32; 4],
    layers: Vec<(String, Color, Option<f32>)>,
}

impl Art {
    fn new(w: f32, h: f32) -> Art {
        Art {
            view: [0.0, 0.0, w, h],
            layers: Vec::new(),
        }
    }

    fn fill(&mut self, d: impl Into<String>, c: Color) -> &mut Art {
        self.layers.push((d.into(), c, None));
        self
    }

    fn line(&mut self, d: impl Into<String>, c: Color, width: f32) -> &mut Art {
        self.layers.push((d.into(), c, Some(width)));
        self
    }

    /// The picture at `size` pixels (each layer's drawing named `name.i`, made once).
    fn show(&self, b: &mut Build, name: &str, size: [f32; 2]) {
        b.with(El::new().size(size[0], size[1]).fixed(), |b| {
            for (i, (d, color, width)) in self.layers.iter().enumerate() {
                let key = format!("{name}.{i}");
                let id = match b.ui.drawings.named(&key) {
                    Some(id) => id,
                    None => {
                        let mut dr = Drawing::new(self.view);
                        let black = [0.0, 0.0, 0.0, 1.0];
                        match width {
                            Some(w) => dr.shapes.push(crate::kit::path::Shape {
                                d: d.clone(),
                                ink: crate::kit::path::Ink::Stroke {
                                    width: *w,
                                    dash: [0.0; 2],
                                    round: false,
                                },
                                color: black,
                            }),
                            None => {
                                dr.fill(d.clone(), black, false);
                            }
                        }
                        b.ui.drawings.name(&key, dr)
                    }
                };
                let mut el = El::new().cover();
                el.look = Look {
                    paint: Paint::Mask(id),
                    color: *color,
                    ..Look::NONE
                };
                b.add(el.through());
            }
        });
    }
}

fn c(hex: &str) -> Color {
    rgb(words::hex(hex), 1.0)
}

fn ca(hex: u32, a: f32) -> Color {
    rgb(hex, a)
}

/// Rough colour of each wall finish's texture, so a swatch shows what the tint does to it.
fn wall_base(f: WallFinish) -> &'static str {
    match f {
        WallFinish::Plaster => "#F4F0E8",
        WallFinish::Wallpaper => "#F2EEE8",
        WallFinish::Siding => "#EDEBE6",
        WallFinish::Brick => "#B55A40",
        WallFinish::Wood => "#EFEBE4",
        WallFinish::Stone => "#A39C90",
        WallFinish::Tile => "#F2F2F0",
    }
}

/// Rough colour of each floor finish's texture.
fn floor_base(f: &str) -> &'static str {
    match f {
        "wood" => "#C9A27C",
        "whitewash" => "#E9E3DA",
        "tile" => "#F2F2F0",
        "carpet" => "#E4DDD2",
        "stone" => "#A39C90",
        "parquet" => "#C8A47A",
        "checker" => "#8A8886",
        "hex" => "#E6E6E2",
        "terrazzo" => "#D8CFC0",
        "marble" => "#E8E6E2",
        "cork" => "#B88C5E",
        "lino" => "#EAE6DC",
        "concrete" => "#9C9C98",
        "pavers" => "#A4563E",
        "encaustic" => "#9A5A44",
        "sisal" => "#C8B286",
        "laminate" => "#C4A27C",
        _ => "#FFFFFF",
    }
}

pub(super) fn panel(b: &mut Build, ui: &mut BuildUi, v: &View) {
    const TIP: &str = "Build your home. Pick a tool, then drag on your lot to draw walls and rooms, or click a wall to fit doors and windows. Point at a tool for what it costs; the cursor shows what each edit will. Residents and furniture can't be shut in. Esc or right-click cancels.";
    let g = v.game;
    let all = TOOLS.iter().flat_map(|t| t.iter());
    let tool = all
        .clone()
        .find(|t| t.id == g.build.build_tool)
        .unwrap_or(&TOOLS[0][0]);
    let draws = !matches!(
        tool.id,
        BuildTool::Roof
            | BuildTool::Blueprint
            | BuildTool::Stairs
            | BuildTool::Garage
            | BuildTool::Porch
    );
    dock(
        b,
        ui,
        v,
        "Construct",
        Some(("construct", TIP)),
        |b, _| {
            let row = El::row()
                .key(("hint", tool.label))
                .gap(4.0)
                .min_w(0.0)
                .align(AlignItems::CENTER)
                .enter(Move {
                    shift: [-6.0, 0.0],
                    ..Move::FADE.over(300.0)
                });
            b.with(row, |b| {
                b.add(El::text(tool.label, Style::new(12.0, 700), BUILD).fixed());
                let mut hint = tool.hint.to_string();
                if draws {
                    hint += " · Esc or right-click cancels";
                }
                b.add(El::text(&hint, SMALL, TEXT).cut());
            });
        },
        |b, ui| {
            let wrap = El::row()
                .key("build")
                .gap(10.0)
                .wrap()
                .align(AlignItems::CENTER)
                .w_full();
            b.with(wrap, |b| {
                tools(b, ui, v);
                if g.build.build_tool == BuildTool::Blueprint {
                    let el = El::column().key("look").w_full().max_h(DOCK_BODY - 80.0);
                    b.scroll(el, |b| blueprints(b, ui, v));
                } else {
                    let el =
                        El::column().key("look").grow().min_w(0.0).style(|s| {
                            s.flex_basis = crate::layout::taffy::Dimension::length(360.0)
                        });
                    b.with(el, |b| look_picker(b, ui, v, g.build.build_tool));
                }
            });
        },
    );
}

/// The toolbar: a radio group of the tools in groups, each with what it costs (or why it is off) in its tip.
fn tools(b: &mut Build, ui: &mut BuildUi, v: &View) {
    let g = v.game;
    let home = g.people.home_plot();
    let lots = client_base::protocol_town::LotsAndFlats {
        plots: &g.place.plots,
        flats: Some(&g.place.flats),
    };
    let diagonal = match g.place.catalog.as_deref() {
        Some(c) if g.build.build_tool == BuildTool::Wall => {
            if g.place.creative {
                " A diagonal wall is free.".to_string()
            } else {
                let p = c
                    .build
                    .diagonal_wall
                    .unwrap_or_else(|| client_base::js::round(c.build.wall * 1.414));
                format!(" A diagonal wall costs {} a tile.", cash(v, p))
            }
        }
        _ => String::new(),
    };
    let group = El::row()
        .key("tools")
        .gap(2.0)
        .fixed()
        .role("radiogroup")
        .named("Build tool");
    b.with(group, |b| {
        for (gi, set) in TOOLS.iter().enumerate() {
            let mut el =
                El::row()
                    .key(gi)
                    .gap(2.0)
                    .pad_ltrb(if gi == 0 { 0.0 } else { 7.0 }, 0.0, 7.0, 0.0);
            if gi > 0 {
                el = el.look(Look::NONE.border(0.0, HAIRLINE));
            }
            b.with(el, |b| {
                if gi > 0 {
                    b.add(
                        El::new()
                            .w(1.0)
                            .h(40.0)
                            .fixed()
                            .bg(HAIRLINE, 0.0)
                            .margin(0.0, 0.0, 6.0, 0.0),
                    );
                }
                for t in set.iter() {
                    let underground = g.place.storey < 0.0
                        && matches!(
                            t.id,
                            BuildTool::Window
                                | BuildTool::Fence
                                | BuildTool::Gate
                                | BuildTool::Roof
                        );
                    let upstairs = g.place.storey != 0.0
                        && matches!(t.id, BuildTool::Garage | BuildTool::Porch);
                    let flat = flat_refuses(t.id, home, &lots);
                    let disabled = underground || upstairs || flat.is_some();
                    let price = words::tool_price(g, v.content, t.id);
                    let cost = if price.is_empty() {
                        String::new()
                    } else {
                        format!(" · {price}{}", if price == "Free" { "" } else { t.unit })
                    };
                    let why = match flat {
                        Some(f) => format!("{f}."),
                        None if underground => "Not in the basement.".into(),
                        None if upstairs => "Only on the ground.".into(),
                        None => t.note.into(),
                    };
                    let diag = if t.id == BuildTool::Wall {
                        diagonal.as_str()
                    } else {
                        ""
                    };
                    let tip = format!("{}{cost} — {why}{diag}", t.label);
                    let active = g.build.build_tool == t.id;
                    let mut el = El::column()
                        .key(t.label)
                        .w(54.0)
                        .gap(2.0)
                        .pad_ltrb(2.0, 5.0, 2.0, 4.0)
                        .align(AlignItems::CENTER)
                        .fixed()
                        .access(Kind::Button, t.label)
                        .role("radio")
                        .attr("aria-checked", active.to_string())
                        .tip(&tip);
                    if active {
                        el = el.look(Look::fill(SURFACE, RADIUS_SM).shadow(SHADOW_SM));
                    }
                    el = if disabled {
                        el.attr("disabled", "").opacity(0.4)
                    } else {
                        el.sense(FOCUSABLE)
                    };
                    let r = b.with(el, |b| {
                        let (fill, ink) = if active {
                            (BUILD, TEXT_INVERSE)
                        } else {
                            (BUILD_SOFT, BUILD)
                        };
                        b.with(
                            El::row().size(30.0, 30.0).center().fixed().bg(fill, 9.0),
                            |b| b.icon(t.icon, 18.0, ink),
                        );
                        b.add(El::text(
                            t.label,
                            Style::new(11.0, 650),
                            if active { BUILD } else { TEXT_MUTED },
                        ));
                    });
                    if r.clicked && !active {
                        ui.play("tab");
                        let id = t.id;
                        ui.ask(move |h| h.set_build_tool(id));
                    }
                }
            });
        }
    });
}

/// A look's radio button: `on` is the one in hand.
fn pick_el(key: impl std::hash::Hash, name: &str, on: bool, tip: &str) -> El {
    El::row()
        .key(key)
        .access(Kind::Button, "")
        .role("radio")
        .named(name)
        .attr("aria-checked", on.to_string())
        .tip(tip)
        .sense(FOCUSABLE)
}

/// A swatch of `fill` (`.swatch`): ringed in Build's colour when it is the one in hand.
fn swatch(key: impl std::hash::Hash, name: &str, fill: Color, on: bool, tip: &str) -> El {
    pick_el(key, name, on, tip)
        .size(26.0, 26.0)
        .center()
        .fixed()
        .look(Look::fill(fill, 7.0).border(
            if on { 2.5 } else { 1.0 },
            if on { BUILD } else { ca(0, 0.12) },
        ))
}

/// The look in hand changes (`set`).
fn set(ui: &mut BuildUi, change: impl FnOnce(&mut BuildLook) + 'static) {
    ui.play("tab");
    ui.ask(move |h| change(&mut h.game_mut().build.build_look));
}

/// The chosen look's name and what it costs (`.chosen`).
fn chosen(b: &mut Build, name: &str, small: &str) {
    let el = El::row()
        .key("chosen")
        .fixed()
        .max_w(260.0)
        .align(AlignItems::CENTER);
    b.with(el, |b| {
        b.add(El::text(name, Style::new(12.0, 650), TEXT).fixed());
        if !small.is_empty() {
            b.add(El::text(small, Style::new(12.0, 600), TEXT_MUTED).cut());
        }
    });
}

/// A card of a look (`.card`): its picture, name and price.
fn card(
    b: &mut Build,
    key: usize,
    name: &str,
    on: bool,
    art: &Art,
    art_name: &str,
    price: &str,
) -> bool {
    let el = pick_el(key, name, on, name)
        .key(key)
        .w(64.0)
        .gap(2.0)
        .pad_xy(4.0, 5.0)
        .fixed()
        .style(|s| s.flex_direction = crate::layout::taffy::FlexDirection::Column)
        .align(AlignItems::CENTER)
        .look(Look::fill(SURFACE, RADIUS_SM).border(
            if on { 2.0 } else { 1.0 },
            if on { BUILD } else { HAIRLINE },
        ));
    b.with(el, |b| {
        art.show(b, art_name, [art.view[2], art.view[3]]);
        b.add(
            El::text(name, Style::new(10.5, 650), TEXT)
                .cut()
                .max_w(56.0),
        );
        if !price.is_empty() {
            b.add(El::text(price, Style::new(10.0, 600), TEXT_MUTED).tabular());
        }
    })
    .clicked
}

fn look_picker(b: &mut Build, ui: &mut BuildUi, v: &View, tool: BuildTool) {
    let g = v.game;
    let content = v.content;
    let look = g.build.build_look;
    let prices = g.place.catalog.as_ref().map(|c| c.build.clone());
    let free_or = |p: f64| if p != 0.0 { cash(v, p) } else { "Free".into() };
    match tool {
        BuildTool::Wall | BuildTool::Room | BuildTool::Paint => row(b, "walls", |b| {
            if tool != BuildTool::Paint {
                let forms = El::row()
                    .key("forms")
                    .gap(2.0)
                    .pad(2.0)
                    .fixed()
                    .bg(HAIRLINE, RADIUS_SM)
                    .role("radiogroup")
                    .named("Wall form");
                b.with(forms, |b| {
                    for (i, (name, art)) in
                        [("Full", "build.form.full"), ("Half", "build.form.half")]
                            .into_iter()
                            .enumerate()
                    {
                        let on = look.form == i as f64;
                        let mut el = pick_el(name, name, on, name)
                            .h(30.0)
                            .gap(3.0)
                            .pad_ltrb(5.0, 0.0, 9.0, 0.0)
                            .fixed()
                            .align(AlignItems::CENTER);
                        if on {
                            el = el.look(Look::fill(SURFACE, 8.0).shadow(SHADOW_SM));
                        }
                        let ink = if on { BUILD } else { TEXT_MUTED };
                        if b.with(el, |b| {
                            b.icon(art, 18.0, crate::paint::faded(ink, 0.7));
                            b.add(El::text(name, Style::new(12.0, 650), ink));
                        })
                        .clicked
                            && !on
                        {
                            set(ui, move |l| l.form = i as f64);
                        }
                    }
                });
            }
            if content.wall_coverings.is_empty() {
                return;
            }
            let row = El::row()
                .key("covers")
                .gap(4.0)
                .pad_xy(2.0, 3.0)
                .grow()
                .min_w(150.0)
                .clip()
                .role("radiogroup")
                .named("Wall covering");
            b.with(row, |b| {
                let on = look.cover == 0.0;
                let auto = swatch(
                    "auto",
                    "House default",
                    rgb(0xece6d8, 1.0),
                    on,
                    "House default: siding outside, wallpaper inside",
                );
                if b.with(auto, |b| {
                    b.add(El::text("A", Style::new(11.0, 750), TEXT_MUTED));
                })
                .clicked
                    && !on
                {
                    set(ui, |l| l.cover = 0.0);
                }
                for (i, w) in content.wall_coverings.iter().enumerate() {
                    let n = (i + 1) as f64;
                    let on = look.cover == n;
                    let tip = format!(
                        "{}{}",
                        w.label,
                        w.price
                            .filter(|p| *p != 0.0)
                            .map_or(" · free".into(), |p| format!(" · {} a face", cash(v, p)))
                    );
                    let fill = rgb(words::multiply(wall_base(w.finish), &w.color), 1.0);
                    if b.add(swatch(w.id.as_str(), &w.label, fill, on, &tip))
                        .clicked
                        && !on
                    {
                        set(ui, move |l| l.cover = n);
                    }
                }
            });
            let price = (look.cover != 0.0)
                .then(|| {
                    content
                        .wall_coverings
                        .get(look.cover as usize - 1)
                        .and_then(|c| c.price)
                })
                .flatten()
                .unwrap_or(0.0);
            let mut small = if price != 0.0 {
                format!(" {} a face", cash(v, price))
            } else {
                String::new()
            };
            if tool == BuildTool::Paint {
                small += " · Shift: the whole room";
            }
            chosen(b, &words::cover_label(content, look.cover), &small);
        }),
        BuildTool::Floor if !content.floor_coverings.is_empty() => row(b, "floors", |b| {
            let row = El::row()
                .key("floors")
                .gap(4.0)
                .pad_xy(2.0, 3.0)
                .grow()
                .min_w(150.0)
                .clip()
                .role("radiogroup")
                .named("Floor covering");
            b.with(row, |b| {
                let on = look.floor == 0.0;
                let auto = swatch(
                    "auto",
                    "Room default",
                    rgb(0xece6d8, 1.0),
                    on,
                    "Room default: wood, tiles in kitchens and bathrooms, carpet in bedrooms",
                );
                if b.with(auto, |b| {
                    b.add(El::text("A", Style::new(11.0, 750), TEXT_MUTED));
                })
                .clicked
                    && !on
                {
                    set(ui, |l| l.floor = 0.0);
                }
                for (i, f) in content.floor_coverings.iter().enumerate() {
                    let n = (i + 1) as f64;
                    let on = look.floor == n;
                    let tip = format!(
                        "{}{}",
                        f.label,
                        f.price
                            .filter(|p| *p != 0.0)
                            .map_or(" · free".into(), |p| format!(" · {} a tile", cash(v, p)))
                    );
                    let fill = rgb(words::multiply(floor_base(&f.finish), &f.color), 1.0);
                    if b.add(swatch(f.id.as_str(), &f.label, fill, on, &tip))
                        .clicked
                        && !on
                    {
                        set(ui, move |l| l.floor = n);
                    }
                }
            });
            let price = (look.floor != 0.0)
                .then(|| {
                    content
                        .floor_coverings
                        .get(look.floor as usize - 1)
                        .and_then(|c| c.price)
                })
                .flatten()
                .unwrap_or(0.0);
            let small = format!(
                "{} · Shift: the whole room",
                if price != 0.0 {
                    format!(" {} a tile", cash(v, price))
                } else {
                    String::new()
                }
            );
            chosen(b, &words::floor_label(content, look.floor), &small);
        }),
        BuildTool::Door if !content.door_styles.is_empty() => cards_row(b, "Door style", |b| {
            for (i, d) in content.door_styles.iter().enumerate() {
                let paint = d.color.as_deref().map_or(c("#3E5A4A"), c);
                let mut art = Art::new(24.0, 34.0);
                art.fill(rect(2.0, 1.0, 20.0, 33.0, 1.0), c("#E9E4DA"));
                match d.leaf {
                    DoorLeaf::Oak => {
                        art.fill(rect(4.0, 3.0, 16.0, 31.0, 0.0), c("#B07A4A"))
                            .line("M8 4v29M12 4v29M16 4v29", c("#8F5E35"), 0.6);
                    }
                    DoorLeaf::Panel => {
                        art.fill(rect(4.0, 3.0, 16.0, 31.0, 0.0), paint)
                            .line(rect(6.5, 6.0, 11.0, 10.0, 0.6), ca(0, 0.18), 1.0)
                            .line(rect(6.5, 19.0, 11.0, 12.0, 0.6), ca(0, 0.18), 1.0);
                    }
                    _ => {
                        let h = if d.leaf == DoorLeaf::HalfGlass {
                            12.0
                        } else {
                            26.0
                        };
                        art.fill(rect(4.0, 3.0, 16.0, 31.0, 0.0), paint)
                            .fill(rect(6.0, 5.0, 12.0, h, 0.0), c("#BFE0F0"));
                        if d.leaf == DoorLeaf::Glass {
                            art.line("M6 17.5h12", paint, 1.2);
                        }
                    }
                }
                art.fill(circle(17.5, 20.0, 1.0), c("#C9AC6A"));
                let price = d.price.or(prices.as_ref().map(|p| p.door)).unwrap_or(0.0);
                if card(
                    b,
                    i,
                    &d.label,
                    look.door == i as f64,
                    &art,
                    &format!("build.door.{i}"),
                    &cash(v, price),
                ) && look.door != i as f64
                {
                    set(ui, move |l| l.door = i as f64);
                }
            }
        }),
        BuildTool::Window if !content.window_styles.is_empty() => {
            cards_row(b, "Window style", |b| {
                // (The opening in the drawing: 34 px tall for a 2.8 m wall.)
                let wy = |m: f64| (34.0 - (m / 2.8) * 34.0) as f32;
                for (i, w) in content.window_styles.iter().enumerate() {
                    let x0 = 3.0 + w.inset as f32 * 24.0;
                    let x1 = 27.0 - w.inset as f32 * 24.0;
                    let (y0, y1) = (wy(w.head), wy(w.sill));
                    let mut art = Art::new(30.0, 34.0);
                    art.fill(rect(1.0, 1.0, 28.0, 33.0, 1.0), c("#E9E4DA"));
                    let shutters = match &w.shutters {
                        Shutters::Flag(true) => Some(1.0),
                        Shutters::House(_) => Some(0.45),
                        Shutters::Flag(false) => None,
                    };
                    if let Some(a) = shutters {
                        let shade = ca(0x5b6e86, a);
                        art.fill(rect(x0 - 4.0, y0, 3.0, y1 - y0, 0.0), shade)
                            .fill(rect(x1 + 1.0, y0, 3.0, y1 - y0, 0.0), shade);
                    }
                    art.fill(rect(x0, y0, x1 - x0, y1 - y0, 0.0), c("#BFE0F0"))
                        .line(rect(x0, y0, x1 - x0, y1 - y0, 0.0), c("#FFFFFF"), 1.2);
                    let white = c("#FFFFFF");
                    if matches!(w.panes, Panes::Cross | Panes::Bar | Panes::Transom) {
                        art.line(format!("M15 {y0}V{y1}"), white, 1.0);
                    }
                    match w.panes {
                        Panes::Cross => {
                            art.line(format!("M{x0} {}H{x1}", (y0 + y1) / 2.0 - 1.2), white, 1.0);
                        }
                        Panes::Transom => {
                            art.line(format!("M{x0} {}H{x1}", y0 + 5.0), white, 1.0);
                        }
                        Panes::Grid => {
                            let (a, bb) = (x0 + (x1 - x0) / 3.0, x0 + 2.0 * (x1 - x0) / 3.0);
                            art.line(
                                format!(
                                    "M{a} {y0}V{y1}M{bb} {y0}V{y1}M{x0} {}H{x1}",
                                    (y0 + y1) / 2.0
                                ),
                                white,
                                1.0,
                            );
                        }
                        _ => {}
                    }
                    let price = w.price.or(prices.as_ref().map(|p| p.window)).unwrap_or(0.0);
                    if card(
                        b,
                        i,
                        &w.label,
                        look.window == i as f64,
                        &art,
                        &format!("build.window.{i}"),
                        &cash(v, price),
                    ) && look.window != i as f64
                    {
                        set(ui, move |l| l.window = i as f64);
                    }
                }
            })
        }
        BuildTool::Fence | BuildTool::Gate if !content.fence_styles.is_empty() => {
            cards_row(b, "Fence style", |b| {
                let gate = tool == BuildTool::Gate;
                for (i, f) in content.fence_styles.iter().enumerate() {
                    let top = 34.0 - f.height.unwrap_or(1.0) as f32 * 22.0;
                    let col = c(&f.color);
                    let mut art = Art::new(30.0, 34.0);
                    art.line("M0 33.5h30", c("#8BB86A"), 1.5);
                    match f.kind {
                        FenceKind::Picket => {
                            let pickets: String = [3.0f32, 9.0, 15.0, 21.0, 27.0]
                                .iter()
                                .map(|x| format!("M{} 33V{}l2-2 2 2V33z", x - 2.0, top + 2.0))
                                .collect();
                            art.fill(pickets, col).line(
                                format!("M0 {}h30M0 {}h30", top + 6.0, top + 15.0),
                                col,
                                1.6,
                            );
                        }
                        FenceKind::Rails => {
                            art.line(format!("M3 33V{top}M27 33V{top}"), col, 3.0).line(
                                format!(
                                    "M0 {}h30M0 {}h30M0 {}h30",
                                    top + 3.0,
                                    top + 10.0,
                                    top + 17.0
                                ),
                                col,
                                2.0,
                            );
                        }
                        FenceKind::Slats => {
                            let slats: String = (0..7)
                                .map(|k| top + 1.0 + 4.0 * k as f32)
                                .filter(|y| *y < 32.0)
                                .map(|y| rect(1.0, y, 28.0, 2.6, 0.0))
                                .collect();
                            art.fill(slats, col);
                        }
                        FenceKind::Iron => {
                            let bars: String = [3, 7, 11, 15, 19, 23, 27]
                                .iter()
                                .map(|x| format!("M{x} 33V{}", top + 1.0))
                                .collect();
                            let knobs: String = [3.0f32, 7.0, 11.0, 15.0, 19.0, 23.0, 27.0]
                                .iter()
                                .map(|x| circle(*x, top, 1.0))
                                .collect();
                            art.line(format!("M0 {}h30M0 32h30", top + 4.0), col, 1.4)
                                .line(bars, col, 1.0)
                                .fill(knobs, col);
                        }
                        FenceKind::Hedge => {
                            let balls: String = [5.0f32, 12.0, 19.0, 26.0]
                                .iter()
                                .map(|x| circle(*x, top + 3.0, 3.4))
                                .collect();
                            let dots: String = [5.0f32, 12.0, 19.0, 26.0]
                                .iter()
                                .map(|x| circle(x - 2.0, top + 9.0, 1.6))
                                .collect();
                            art.fill(rect(1.0, top + 1.0, 28.0, 33.0 - top, 4.0), col)
                                .fill(balls, col)
                                .fill(dots, ca(0, 0.14));
                        }
                        FenceKind::Stone => {
                            art.fill(rect(0.0, top, 30.0, 34.0 - top, 1.0), col).line(
                                format!(
                                    "M0 {}h30M10 {top}v5M22 {}v5M5 {}v{}",
                                    top + 5.0,
                                    top + 5.0,
                                    top + 5.0,
                                    29.0 - top
                                ),
                                ca(0, 0.18),
                                0.8,
                            );
                        }
                    }
                    if gate {
                        art.line(
                            rect(8.0, top - 1.0, 14.0, 33.0 - top, 1.0),
                            c("#C9A24A"),
                            1.6,
                        );
                    }
                    let price = f
                        .price
                        .or(prices.as_ref().and_then(|p| p.fence))
                        .unwrap_or(0.0)
                        + if gate {
                            prices.as_ref().and_then(|p| p.gate).unwrap_or(0.0)
                        } else {
                            0.0
                        };
                    let words = format!("{}{}", cash(v, price), if gate { "" } else { "/m" });
                    let name = format!("build.{}.{i}", if gate { "gate" } else { "fence" });
                    if card(b, i, &f.label, look.fence == i as f64, &art, &name, &words)
                        && look.fence != i as f64
                    {
                        set(ui, move |l| l.fence = i as f64);
                    }
                }
            })
        }
        BuildTool::Roof if !content.roof_styles.is_empty() => roof(b, ui, v),
        BuildTool::Stairs => {
            let stairs = content.staircases();
            if stairs.is_empty() {
                return;
            }
            row(b, "stairs", |b| {
                let row = El::row()
                    .key("stairs")
                    .gap(4.0)
                    .pad_xy(2.0, 3.0)
                    .fixed()
                    .role("radiogroup")
                    .named("Staircase");
                b.with(row, |b| {
                    for (i, d) in stairs.iter().enumerate() {
                        let on = look.stair == i as f64;
                        let tip = format!(
                            "{}{}",
                            d.name,
                            d.price
                                .filter(|p| *p != 0.0)
                                .map_or(" · free".into(), |p| format!(" · {}", cash(v, p)))
                        );
                        let art = if d.stair == Some(StairShape::Spiral) {
                            "build.stair.spiral"
                        } else {
                            "build.stair.flight"
                        };
                        if b.with(
                            swatch(d.id.as_str(), &d.name, c("#EDE7DC"), on, &tip),
                            |b| b.icon(art, 18.0, TEXT),
                        )
                        .clicked
                            && !on
                        {
                            ui.play("tab");
                            ui.ask(move |h| h.pick_stair(i as f64));
                        }
                    }
                });
                let def = stairs.get(look.stair as usize).or(stairs.first());
                chosen(
                    b,
                    def.map_or("", |d| d.name.as_str()),
                    &format!(" · {}", free_or(def.and_then(|d| d.price).unwrap_or(0.0))),
                );
            });
        }
        BuildTool::Garage => row(b, "garage", |b| {
            let creative = g.place.creative;
            let build = prices.as_ref().and_then(|p| p.garage).unwrap_or(0.0);
            if g.build.home_garage {
                let resale = g
                    .place
                    .catalog
                    .as_ref()
                    .map_or(0.0, |c| c.object_rules.resale);
                let refund =
                    client_base::js::round(build * resale * if creative { 0.0 } else { 1.0 });
                let words = if refund != 0.0 {
                    format!("Take down the garage · +{}", cash(v, refund))
                } else {
                    "Take down the garage".into()
                };
                if b.button(Button::new(&words)).clicked {
                    ui.play("tab");
                    ui.ask(|h| h.sell_garage());
                }
                chosen(b, "", "One garage per home");
            } else {
                let price = if creative { 0.0 } else { build };
                let tip = if g.build.driveway_garage {
                    "Build one where the driveway ends, beside the house"
                } else {
                    "No driveway with room at its end"
                };
                let off = !g.build.driveway_garage || !g.affords(price);
                if b.button(
                    Button::new("At the end of the driveway")
                        .disabled(off)
                        .tip(tip),
                )
                .clicked
                {
                    ui.play("tab");
                    ui.ask(|h| h.build_garage_at_drive());
                }
                chosen(
                    b,
                    &free_or(price),
                    " · or click your lot · R turns its door",
                );
            }
        }),
        BuildTool::Porch => porch(b, ui, v),
        BuildTool::Remove => row(b, "remove", |b| {
            b.add(El::text(
                "Tearing down walls, doors, windows and fences is free.",
                SMALL,
                TEXT_MUTED,
            ));
        }),
        _ => {}
    }
}

/// A row of look cards (doors, windows, fences, roof shapes), a radio group.
fn cards_row(b: &mut Build, label: &str, inside: impl FnOnce(&mut Build)) {
    let el = El::row()
        .key(("cards", label))
        .gap(6.0)
        .pad_xy(10.0, 8.0)
        .min_w(0.0)
        .wrap()
        .bg(SURFACE, RADIUS_SM)
        .role("radiogroup")
        .named(label);
    b.with(el, inside);
}

/// The roof over the home: its shape and colour, changed at once (`setRoof`).
fn roof(b: &mut Build, ui: &mut BuildUi, v: &View) {
    let g = v.game;
    let content = v.content;
    let lots = Lots {
        plots: &g.place.plots,
        flats: Some(&g.place.flats),
    };
    let roof = plot_info(&lots, g.people.home_plot()).and_then(|p| p.roof);
    let colour = c(content
        .roof_colors
        .get(roof.map_or(0, |r| r[1] as usize))
        .map_or("#5C626A", |r| r.color.as_str()));
    row(b, "roof", |b| {
        let shapes = El::row()
            .key("shapes")
            .gap(6.0)
            .fixed()
            .role("radiogroup")
            .named("Roof shape");
        b.with(shapes, |b| {
            for (i, r) in content.roof_styles.iter().enumerate() {
                let on = roof.is_some_and(|x| x[0] == i as f64);
                let rise = if r.shape == RoofShape::Flat {
                    0.0
                } else {
                    ((r.pitch.unwrap_or(34.0).to_radians().tan() * 12.0) as f32).min(16.0)
                };
                let mut art = Art::new(30.0, 34.0);
                art.fill(rect(5.0, 20.0, 20.0, 13.0, 0.0), c("#E9E4DA"))
                    .fill(rect(12.0, 25.0, 6.0, 8.0, 0.0), c("#B07A4A"));
                match r.shape {
                    RoofShape::Flat => art.fill(rect(3.0, 17.0, 24.0, 3.5, 0.5), colour),
                    RoofShape::Hip => art.fill(
                        format!(
                            "M2 21 L{} {} H{} L28 21Z",
                            8.0 + rise * 0.15,
                            21.0 - rise,
                            22.0 - rise * 0.15
                        ),
                        colour,
                    ),
                    RoofShape::Gable => {
                        art.fill(format!("M2 21 L15 {} L28 21Z", 21.0 - rise), colour)
                    }
                };
                // (The roof's colour is the mask's tint: the drawing's name does not depend on it.)
                if card(b, i, &r.label, on, &art, &format!("build.roof.{i}"), "") && !on {
                    let color = roof.map_or(0.0, |x| x[1]);
                    ui.play("tab");
                    ui.ask(move |h| h.set_roof(i as f64, color));
                }
            }
        });
        let swatches = El::row()
            .key("colours")
            .gap(4.0)
            .pad_xy(2.0, 3.0)
            .grow()
            .min_w(150.0)
            .clip()
            .role("radiogroup")
            .named("Roof colour");
        b.with(swatches, |b| {
            for (i, r) in content.roof_colors.iter().enumerate() {
                let on = roof.is_some_and(|x| x[1] == i as f64);
                if b.add(swatch(r.id.as_str(), &r.label, c(&r.color), on, &r.label))
                    .clicked
                    && !on
                {
                    let style = roof.map_or(0.0, |x| x[0]);
                    ui.play("tab");
                    ui.ask(move |h| h.set_roof(style, i as f64));
                }
            }
        });
        let name = match roof {
            Some([s, col]) => format!(
                "{} · {}",
                content
                    .roof_styles
                    .get(s as usize)
                    .map_or("", |r| r.label.as_str()),
                content
                    .roof_colors
                    .get(col as usize)
                    .map_or("", |r| r.label.as_str())
            ),
            None => "The house’s own roof".into(),
        };
        chosen(b, &name, " · free");
    });
}

/// The Porch tool's things: a porch over a door and the pieces, with what each costs, and a piece's size.
fn porch(b: &mut Build, ui: &mut BuildUi, v: &View) {
    let g = v.game;
    let prices = g.place.catalog.as_ref().map(|c| c.build.clone());
    let price_of = |m: PorchMode| {
        let p = prices.as_ref();
        match m {
            PorchMode::Door => p.and_then(|p| p.porch),
            PorchMode::Post => p.and_then(|p| p.porch_post),
            PorchMode::Canopy => p.and_then(|p| p.porch_canopy),
            PorchMode::Step => p.and_then(|p| p.porch_step),
        }
        .unwrap_or(0.0)
    };
    // (sim-core `CANOPY_MOST`, `STEP_MOST`: tiles across and deep.)
    let most = |m: PorchMode| match m {
        PorchMode::Canopy => [3.0, 6.0],
        PorchMode::Step => [4.0, 4.0],
        _ => [1.0, 1.0],
    };
    let mode = g.build.porch_mode;
    let size = [
        g.build.porch_size[0].min(most(mode)[0]),
        g.build.porch_size[1].min(most(mode)[1]),
    ];
    let things = [
        (PorchMode::Door, "Porch over a door", "build.porch.door", ""),
        (PorchMode::Post, "Post", "build.porch.post", ""),
        (PorchMode::Canopy, "Canopy", "build.porch.canopy", " a tile"),
        (
            PorchMode::Step,
            "Step platform",
            "build.porch.step",
            " a tile",
        ),
    ];
    let creative = g.place.creative;
    row(b, "porch", |b| {
        let group = El::row()
            .key("pieces")
            .gap(4.0)
            .pad_xy(2.0, 3.0)
            .fixed()
            .role("radiogroup")
            .named("Porch");
        b.with(group, |b| {
            for (m, label, art, unit) in things {
                let on = mode == m;
                let p = price_of(m);
                let tip = format!(
                    "{label}{}",
                    if creative || p == 0.0 {
                        " · free".into()
                    } else {
                        format!(" · {}{unit}", cash(v, p))
                    }
                );
                if b.with(swatch(label, label, c("#EDE7DC"), on, &tip), |b| {
                    b.icon(art, 18.0, TEXT)
                })
                .clicked
                    && !on
                {
                    ui.play("tab");
                    ui.ask(move |h| h.set_porch_mode(m, None));
                }
            }
        });
        if matches!(mode, PorchMode::Canopy | PorchMode::Step) {
            let group = El::row()
                .key("size")
                .gap(4.0)
                .fixed()
                .align(AlignItems::CENTER)
                .role("group")
                .named("Size");
            b.with(group, |b| {
                for i in 0..2 {
                    let (less, more) = if i == 0 {
                        ("Narrower", "Wider")
                    } else {
                        ("Less deep", "Deeper")
                    };
                    let step = |b: &mut Build, name: &str, words: &str, off: bool| {
                        let el = El::row()
                            .key(name)
                            .size(22.0, 22.0)
                            .center()
                            .fixed()
                            .bg(HAIRLINE, 6.0)
                            .access(Kind::Button, "")
                            .named(name);
                        let el = if off {
                            el.attr("disabled", "").opacity(0.4)
                        } else {
                            el.sense(FOCUSABLE)
                        };
                        b.with(el, |b| {
                            b.add(El::text(words, Style::new(13.0, 700), TEXT));
                        })
                        .clicked
                    };
                    let by = if step(b, less, "−", size[i] <= 1.0) {
                        -1.0
                    } else if step(b, more, "+", size[i] >= most(mode)[i]) {
                        1.0
                    } else {
                        0.0
                    };
                    b.add(El::text(&words::js_num(size[i]), Style::new(12.0, 700), TEXT).tabular());
                    if i == 0 {
                        b.add(El::text("×", SMALL, TEXT_MUTED));
                    }
                    if by != 0.0 {
                        let mut next = size;
                        next[i] = (size[i] + by).clamp(1.0, most(mode)[i]);
                        ui.play("tab");
                        ui.ask(move |h| h.set_porch_mode(mode, Some(next)));
                    }
                }
            });
        }
        let (label, unit) = things
            .iter()
            .find(|t| t.0 == mode)
            .map_or(("", ""), |t| (t.1, t.3));
        let tiles = if unit.is_empty() {
            1.0
        } else {
            size[0] * size[1]
        };
        let p = if creative {
            0.0
        } else {
            price_of(mode) * tiles
        };
        let how = if mode == PorchMode::Door {
            " · click a door; click a porch to take it down"
        } else {
            " · R turns it; click one to take it down"
        };
        chosen(
            b,
            label,
            &format!(
                " · {}{how}",
                if p != 0.0 { cash(v, p) } else { "Free".into() }
            ),
        );
    });
}

/// The Blueprints tool (`Blueprints`): keep the house as a blueprint, or build a saved one on an empty lot.
fn blueprints(b: &mut Build, ui: &mut BuildUi, v: &View) {
    let g = v.game;
    let household = g
        .people
        .households
        .get(g.people.home as usize)
        .map(|h| h.name.clone());
    let fallback = format!("The {} house", household.as_deref().unwrap_or("new"));
    b.with(
        El::row()
            .key("save")
            .gap(8.0)
            .w_full()
            .align(AlignItems::CENTER),
        |b| {
            b.with(El::row().key("name").grow().max_w(320.0), |b| {
                let typed = b.field(
                    Field::new("Blueprint name").placeholder(&fallback).max(32),
                    &mut ui.blueprint_name,
                );
                if typed.submitted {
                    save_blueprint(ui, &fallback);
                }
            });
            let icon = b.ui.drawings.named("icon.ui.save");
            if b.button(Button::new("Save this house").with_icon(icon))
                .clicked
            {
                save_blueprint(ui, &fallback);
            }
        },
    );
    if v.blueprints.is_empty() {
        b.add(El::text(
            "No blueprints yet. Saved houses stay in this browser, for any game.",
            SMALL,
            TEXT_MUTED,
        ));
        return;
    }
    let list = El::column().key("list").gap(6.0).w_full().role("list");
    b.with(list, |b| {
        for bp in v.blueprints {
            let el = El::row()
                .key(bp.id.as_str())
                .gap(10.0)
                .pad(8.0)
                .w_full()
                .align(AlignItems::CENTER)
                .look(surface())
                .role("listitem");
            b.with(el, |b| {
                b.with(
                    El::row()
                        .size(56.0, 40.0)
                        .center()
                        .fixed()
                        .bg(SURFACE_MUTED, 8.0),
                    |b| b.icon("icon.ui.blueprint", 28.0, TEXT_MUTED),
                );
                b.with(El::column().gap(1.0).grow().min_w(0.0), |b| {
                    b.add(El::text(&bp.name, STRONG, TEXT).cut());
                    let things = if bp.things == 1.0 { "thing" } else { "things" };
                    let words = format!(
                        "{} × {} m lot · {} walls · {} {things} · {}",
                        words::js_num(bp.w),
                        words::js_num(bp.d),
                        words::js_num(bp.walls),
                        words::js_num(bp.things),
                        bp.date
                    );
                    b.add(El::text(&words, SMALL, TEXT_MUTED).cut());
                });
                if b.button(
                    Button::new("Build here").tip("Build it on your lot (it has to be empty)"),
                )
                .clicked
                {
                    ui.play("tab");
                    let id = bp.id.clone();
                    ui.ask(move |h| h.build_blueprint(&id));
                }
                let delete = format!("Delete {}", bp.name);
                if let Some(trash) = b.ui.drawings.named("icon.ui.trash")
                    && b.button(Button::icon(trash, &delete).tip("Delete this blueprint"))
                        .clicked
                {
                    ui.play("close");
                    ui.removed.push(bp.id.clone());
                }
            });
        }
    });
}

fn save_blueprint(ui: &mut BuildUi, fallback: &str) {
    let trimmed = ui.blueprint_name.trim();
    let name = if trimmed.is_empty() {
        fallback.to_string()
    } else {
        trimmed.to_string()
    };
    ui.blueprint_name.clear();
    ui.play("tab");
    ui.ask(move |h| h.save_blueprint(&name));
}
