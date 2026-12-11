//! The Construct tab (`BuildPanel`, `BuildTools`, `LookPicker`, `Blueprints`), laid out as Furnish's: the tools as
//! its category chips, the looks for the tool in hand as its tiles below (made from the content: finish and colour,
//! leaf, glazing, fence kind, roof shape, staircase, porch piece), the blueprints; in the dock's head the tool's
//! how-to and, at the right, the look chosen and the tool's settings.

use super::tiles::{
    GAP, TILE, category_chip, columns, picture, picture_of, price_tag, price_words, tile_el,
};
use super::*;
use crate::kit::Field;
use crate::kit::path::{Drawing, circle, rect};
use crate::layout::Paint;
use client_base::content_types_a::StairShape;
use client_base::content_types_b::{DoorLeaf, FenceKind, Panes, RoofShape, Shutters, WallFinish};
use client_logic::flat_build::flat_refuses;
use client_logic::game_state::{BuildLook, BuildTool, PorchMode};
use client_logic::place::{Lots, plot_info};
use client_render::preview::items::{Piece, floor_key, piece_key, roof_key, wall_key};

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

/// The tools in their groups, each with its name (a screen reader's; the chips show a hairline between groups).
pub(super) const TOOLS: [(&str, &[Tool]); 5] = [
    (
        "Structure",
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
    ),
    (
        "Surfaces",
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
                "Floors go inside rooms, paving in the garden; every tile can have its own.",
            ),
        ],
    ),
    (
        "Openings",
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
    ),
    (
        "Edit",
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
    ),
    (
        "Plans",
        &[tool(
            BuildTool::Blueprint,
            "Blueprints",
            "icon.ui.blueprint",
            "",
            "Save the house you built, or build a saved one on a cleared lot",
            "A blueprint is built all at once, turned to face the street, and paid like building it by hand.",
        )],
    ),
];

/// The interface's own drawings (once): the Land tab's hills, Redo, "as made", the stairs and the porch pieces
/// (single colour: tinted by the element).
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

/// A look tile's picture: layers of one colour each over the same box (`view`), drawn as masks.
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

    /// The picture as large as a tile `width` wide holds it, with room round it for the price (each layer's drawing
    /// named `name.i`, made once).
    fn fill_tile(&self, b: &mut Build, name: &str, width: f32) {
        let s = ((width - 24.0) / self.view[2]).min((TILE - 24.0) / self.view[3]);
        b.with(
            El::new().size(self.view[2] * s, self.view[3] * s).fixed(),
            |b| {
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
            },
        );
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
        "flagstone" => "#938D80",
        "slabs" => "#97938A",
        "hexagons" => "#A99C86",
        "gravel" => "#A89B88",
        _ => "#FFFFFF",
    }
}

pub(super) fn panel(b: &mut Build, ui: &mut BuildUi, v: &View) {
    const TIP: &str = "Build your home. Pick a tool, then drag on your lot to draw walls and rooms, or click a wall to fit doors and windows. Point at a tool for what it costs; the cursor shows what each edit will. Residents and furniture can't be shut in. Esc or right-click cancels.";
    let g = v.game;
    let tool = TOOLS
        .iter()
        .flat_map(|t| t.1.iter())
        .find(|t| t.id == g.build.build_tool)
        .unwrap_or(&TOOLS[0].1[0]);
    dock(
        b,
        ui,
        v,
        "Construct",
        Some(("construct", TIP)),
        |b, ui| head(b, ui, v, tool),
        |b, ui| {
            // As Furnish's: the tools as a row of chips over the tool's looks as tiles.
            let col = El::column().key("build").gap(8.0).h(DOCK_BODY).w_full();
            b.with(col, |b| {
                tools(b, ui, v);
                body(b, ui, v, tool);
            });
        },
    );
}

/// The dock's head: the tool's how-to; at the right, where Furnish has its filters, the look in hand with what it
/// costs and the tool's own settings (a wall's form, a porch piece's size).
fn head(b: &mut Build, ui: &mut BuildUi, v: &View, tool: &Tool) {
    let draws = !matches!(
        tool.id,
        BuildTool::Roof
            | BuildTool::Blueprint
            | BuildTool::Stairs
            | BuildTool::Garage
            | BuildTool::Porch
    );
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
        // Paving lies tile by tile in the garden: no room for a Shift-click to fill.
        if tool.id == BuildTool::Floor && paving_in_hand(v.content, v.game.build.build_look.floor) {
            hint = hint.replace(" · Shift-click: a whole room", "");
        }
        if draws {
            hint += " · Esc or right-click cancels";
        }
        b.add(El::text(&hint, SMALL, TEXT).cut());
    });
    b.add(El::spacer());
    settings(b, ui, v, tool.id);
}

/// The tools as Furnish's category chips, a radio group in their groups; each chip's tip says what it costs (or
/// why it is off).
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
    let row = El::row()
        .key("tools")
        .gap(3.0)
        .h(28.0)
        .w_full()
        .fixed()
        .align(AlignItems::CENTER)
        .role("radiogroup")
        .named("Build tool");
    b.scroll_x(row, |b| {
        for (gi, (name, set)) in TOOLS.iter().enumerate() {
            if gi > 0 {
                b.vdivider(("sep", gi), 16.0, [4.0, 0.0, 4.0, 0.0]);
            }
            let group = El::row()
                .key(gi)
                .gap(3.0)
                .fixed()
                .align(AlignItems::CENTER)
                .role("group")
                .named(name);
            b.with(group, |b| {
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
                    let r = category_chip(b, t.label, t.icon, t.label, active, |el| {
                        let el = el
                            .role("radio")
                            .attr("aria-checked", active.to_string())
                            .tip(&tip);
                        if disabled {
                            el.attr("disabled", "").opacity(0.4)
                        } else {
                            el.sense(FOCUSABLE)
                        }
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

/// Under the tools: the tool's looks as tiles (scrolling like Furnish's grid), else what it has instead.
fn body(b: &mut Build, ui: &mut BuildUi, v: &View, tool: &Tool) {
    match tool.id {
        BuildTool::Blueprint => {
            b.scroll(El::column().key("look").w_full(), |b| blueprints(b, ui, v));
        }
        BuildTool::Garage => garage(b, ui, v),
        BuildTool::Remove => row(b, "remove", |b| {
            b.add(El::text(
                "Tearing down walls, doors, windows and fences is free.",
                SMALL,
                TEXT_MUTED,
            ));
        }),
        _ => {
            let key = ("looks", tool.label);
            // (A hair narrower than a full row's share, so rounding never wraps its last tile.)
            let width = columns(b, b.id_of(key)).1 - 0.1;
            let el = El::column()
                .key(key)
                .gap(GAP)
                .w_full()
                .pad_ltrb(2.0, 2.0, 4.0, 2.0);
            b.scroll(el, |b| looks(b, ui, v, tool.id, width));
        }
    }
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

/// A group of look tiles: a radio group wrapping its tiles in rows, as Furnish's grid.
fn group(b: &mut Build, name: &str, inside: impl FnOnce(&mut Build)) {
    let el = El::row()
        .key(name)
        .gap(GAP)
        .wrap()
        .w_full()
        .fixed()
        .role("radiogroup")
        .named(name);
    b.with(el, inside);
}

/// A look's tile, a radio of its group, `width` wide (Furnish's tile): `art` fills it, its price (`amount` with its
/// `unit`) small in the corner, red where the funds don't reach; named `name`, its tip `about` (else the name) and
/// the price. Whether another look was picked.
#[allow(clippy::too_many_arguments)]
fn look_tile(
    b: &mut Build,
    v: &View,
    key: &str,
    name: &str,
    about: Option<&str>,
    on: bool,
    width: f32,
    price: Option<(f64, &str)>,
    art: impl FnOnce(&mut Build),
) -> bool {
    let about = about.unwrap_or(name);
    let tip = match price {
        Some((p, unit)) => format!("{about} · {}", price_words(v, p, unit)),
        None => about.to_string(),
    };
    let el = tile_el(b, key, b.id_of(key), width, on)
        .access(Kind::Button, "")
        .role("radio")
        .named(name)
        .attr("aria-checked", on.to_string())
        .tip(&tip)
        .sense(FOCUSABLE);
    b.with(el, |b| {
        let pad = El::new()
            .absolute(Some(4.0), Some(4.0), Some(4.0), Some(4.0))
            .center();
        b.with(pad, art);
        if let Some((p, unit)) = price {
            price_tag(b, v, p, unit);
        }
    })
    .clicked
        && !on
}

/// A colour filling its tile (a covering's, the roof's), `words` on it (the defaults' "Auto").
fn swatch(b: &mut Build, fill: Color, words: &str) {
    let el = El::new()
        .cover()
        .center()
        .look(Look::fill(fill, 8.0).border(1.0, ca(0, 0.08)));
    b.with(el, |b| {
        if !words.is_empty() {
            b.add(El::text(words, Style::new(12.0, 700), TEXT_MUTED));
        }
    });
}

/// Whether the floor covering in hand (`look.floor`: 0 the room default, else index + 1) is paving.
fn paving_in_hand(content: &Content, floor: f64) -> bool {
    floor >= 1.0
        && content
            .floor_coverings
            .get(floor as usize - 1)
            .is_some_and(|f| f.outdoor)
}

/// A look's tile's face (the tile `key`'s): the picture of `model` as the house draws it (a covering's patch, a door,
/// a window, a roof), `stand_in` until the picture comes (or for good, without a model).
fn real(
    b: &mut Build,
    ui: &mut BuildUi,
    v: &View,
    (model, key): (Option<&str>, &str),
    w: f32,
    stand_in: impl FnOnce(&mut Build),
) {
    let shown = b.rect(b.id_of(key)).is_some();
    if !model.is_some_and(|m| picture_of(b, ui, v, m, [1.0, 1.0], w, false, shown)) {
        stand_in(b);
    }
}

/// The floor coverings' tiles: the paving's (`outdoor`) or the rooms'.
fn floor_tiles(b: &mut Build, ui: &mut BuildUi, v: &View, w: f32, outdoor: bool) {
    let floor = v.game.build.build_look.floor;
    for (i, f) in v.content.floor_coverings.iter().enumerate() {
        if f.outdoor != outdoor {
            continue;
        }
        let n = (i + 1) as f64;
        let fill = rgb(words::multiply(floor_base(&f.finish), &f.color), 1.0);
        let price = Some((f.price.unwrap_or(0.0), ""));
        let model = floor_key(&f.finish, &f.color);
        if look_tile(b, v, &f.id, &f.label, None, floor == n, w, price, |b| {
            real(b, ui, v, (model.as_deref(), &f.id), w, |b| {
                swatch(b, fill, "")
            })
        }) {
            set(ui, move |l| l.floor = n);
        }
    }
}

/// The tool's looks as tiles: coverings, styles, the roof's shapes and colours, staircases, porch pieces.
fn looks(b: &mut Build, ui: &mut BuildUi, v: &View, tool: BuildTool, w: f32) {
    let g = v.game;
    let content = v.content;
    let look = g.build.build_look;
    let prices = g.place.catalog.as_ref().map(|c| c.build.clone());
    match tool {
        BuildTool::Wall | BuildTool::Room | BuildTool::Paint
            if !content.wall_coverings.is_empty() =>
        {
            group(b, "Wall covering", |b| {
                let on = look.cover == 0.0;
                let about = "House default: siding outside, wallpaper inside";
                if look_tile(
                    b,
                    v,
                    "auto",
                    "House default",
                    Some(about),
                    on,
                    w,
                    None,
                    |b| swatch(b, rgb(0xece6d8, 1.0), "Auto"),
                ) {
                    set(ui, |l| l.cover = 0.0);
                }
                for (i, c) in content.wall_coverings.iter().enumerate() {
                    let n = (i + 1) as f64;
                    let fill = rgb(words::multiply(wall_base(c.finish), &c.color), 1.0);
                    let price = Some((c.price.unwrap_or(0.0), ""));
                    let model = wall_key(c.finish, &c.color);
                    if look_tile(
                        b,
                        v,
                        &c.id,
                        &c.label,
                        None,
                        look.cover == n,
                        w,
                        price,
                        |b| real(b, ui, v, (Some(&model), &c.id), w, |b| swatch(b, fill, "")),
                    ) {
                        set(ui, move |l| l.cover = n);
                    }
                }
            })
        }
        // One list at a time, as the head's Indoor | Paving says (the covering in hand): the paving would otherwise sit
        // under every room floor, out of sight.
        BuildTool::Floor
            if !content.floor_coverings.is_empty() && paving_in_hand(content, look.floor) =>
        {
            group(b, "Paving", |b| floor_tiles(b, ui, v, w, true));
        }
        BuildTool::Floor if !content.floor_coverings.is_empty() => {
            group(b, "Floor covering", |b| {
                let on = look.floor == 0.0;
                let about = "Room default: wood, tiles in kitchens and bathrooms, carpet in bedrooms; in the garden, takes paving up";
                if look_tile(
                    b,
                    v,
                    "auto",
                    "Room default",
                    Some(about),
                    on,
                    w,
                    None,
                    |b| swatch(b, rgb(0xece6d8, 1.0), "Auto"),
                ) {
                    set(ui, |l| l.floor = 0.0);
                }
                floor_tiles(b, ui, v, w, false);
            });
        }
        BuildTool::Door if !content.door_styles.is_empty() => group(b, "Door style", |b| {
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
                let on = look.door == i as f64;
                let model = piece_key(Piece::Door(i));
                if look_tile(b, v, &d.id, &d.label, None, on, w, Some((price, "")), |b| {
                    real(b, ui, v, (Some(&model), &d.id), w, |b| {
                        art.fill_tile(b, &format!("build.door.{i}"), w)
                    })
                }) {
                    set(ui, move |l| l.door = i as f64);
                }
            }
        }),
        BuildTool::Window if !content.window_styles.is_empty() => group(b, "Window style", |b| {
            // (The opening in the drawing: 34 px tall for a 2.8 m wall.)
            let wy = |m: f64| (34.0 - (m / 2.8) * 34.0) as f32;
            for (i, s) in content.window_styles.iter().enumerate() {
                let x0 = 3.0 + s.inset as f32 * 24.0;
                let x1 = 27.0 - s.inset as f32 * 24.0;
                let (y0, y1) = (wy(s.head), wy(s.sill));
                let mut art = Art::new(30.0, 34.0);
                art.fill(rect(1.0, 1.0, 28.0, 33.0, 1.0), c("#E9E4DA"));
                let shutters = match &s.shutters {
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
                if matches!(s.panes, Panes::Cross | Panes::Bar | Panes::Transom) {
                    art.line(format!("M15 {y0}V{y1}"), white, 1.0);
                }
                match s.panes {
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
                let price = s.price.or(prices.as_ref().map(|p| p.window)).unwrap_or(0.0);
                let on = look.window == i as f64;
                let model = piece_key(Piece::Window(i));
                if look_tile(b, v, &s.id, &s.label, None, on, w, Some((price, "")), |b| {
                    real(b, ui, v, (Some(&model), &s.id), w, |b| {
                        art.fill_tile(b, &format!("build.window.{i}"), w)
                    })
                }) {
                    set(ui, move |l| l.window = i as f64);
                }
            }
        }),
        BuildTool::Fence | BuildTool::Gate if !content.fence_styles.is_empty() => {
            group(b, "Fence style", |b| {
                let gate = tool == BuildTool::Gate;
                for (i, f) in content.fence_styles.iter().enumerate() {
                    let art = fence_art(f.kind, f.height.unwrap_or(1.0) as f32, c(&f.color), gate);
                    let price = f
                        .price
                        .or(prices.as_ref().and_then(|p| p.fence))
                        .unwrap_or(0.0)
                        + if gate {
                            prices.as_ref().and_then(|p| p.gate).unwrap_or(0.0)
                        } else {
                            0.0
                        };
                    let unit = if gate { "" } else { "/m" };
                    let name = format!("build.{}.{i}", if gate { "gate" } else { "fence" });
                    let on = look.fence == i as f64;
                    let model = piece_key(if gate {
                        Piece::Gate(i)
                    } else {
                        Piece::Fence(i)
                    });
                    if look_tile(
                        b,
                        v,
                        &f.id,
                        &f.label,
                        None,
                        on,
                        w,
                        Some((price, unit)),
                        |b| {
                            real(b, ui, v, (Some(&model), &f.id), w, |b| {
                                art.fill_tile(b, &name, w)
                            })
                        },
                    ) {
                        set(ui, move |l| l.fence = i as f64);
                    }
                }
            })
        }
        BuildTool::Roof if !content.roof_styles.is_empty() => {
            let roof = home_roof(v);
            let colour = c(content
                .roof_colors
                .get(roof.map_or(0, |r| r[1] as usize))
                .map_or("#5C626A", |r| r.color.as_str()));
            group(b, "Roof shape", |b| {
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
                    let model = piece_key(Piece::Roof(i, roof.map_or(0, |x| x[1] as usize)));
                    if look_tile(b, v, &r.id, &r.label, None, on, w, None, |b| {
                        real(b, ui, v, (Some(&model), &r.id), w, |b| {
                            art.fill_tile(b, &format!("build.roof.{i}"), w)
                        })
                    }) {
                        let color = roof.map_or(0.0, |x| x[1]);
                        ui.play("tab");
                        ui.ask(move |h| h.set_roof(i as f64, color));
                    }
                }
            });
            group(b, "Roof colour", |b| {
                for (i, r) in content.roof_colors.iter().enumerate() {
                    let on = roof.is_some_and(|x| x[1] == i as f64);
                    let model = roof_key(&r.color);
                    if look_tile(b, v, &r.id, &r.label, None, on, w, None, |b| {
                        real(b, ui, v, (Some(&model), &r.id), w, |b| {
                            swatch(b, c(&r.color), "")
                        })
                    }) {
                        let style = roof.map_or(0.0, |x| x[0]);
                        ui.play("tab");
                        ui.ask(move |h| h.set_roof(style, i as f64));
                    }
                }
            });
        }
        BuildTool::Stairs => {
            let stairs = content.staircases();
            if stairs.is_empty() {
                return;
            }
            group(b, "Staircase", |b| {
                for (i, d) in stairs.iter().enumerate() {
                    let on = look.stair == i as f64;
                    let icon = if d.stair == Some(StairShape::Spiral) {
                        "build.stair.spiral"
                    } else {
                        "build.stair.flight"
                    };
                    let shown = b.rect(b.id_of(d.id.as_str())).is_some();
                    let price = Some((d.price.unwrap_or(0.0), ""));
                    if look_tile(b, v, &d.id, &d.name, None, on, w, price, |b| {
                        if !picture(b, ui, v, d, w, false, shown) {
                            b.icon(icon, 40.0, TEXT_MUTED);
                        }
                    }) {
                        ui.play("tab");
                        ui.ask(move |h| h.pick_stair(i as f64));
                    }
                }
            });
        }
        BuildTool::Porch => group(b, "Porch", |b| {
            let mode = g.build.porch_mode;
            for (m, label, icon, unit) in PORCH {
                let price = Some((porch_price(v, m), unit));
                if look_tile(b, v, label, label, None, mode == m, w, price, |b| {
                    b.icon(icon, 40.0, TEXT_MUTED)
                }) {
                    ui.play("tab");
                    ui.ask(move |h| h.set_porch_mode(m, None));
                }
            }
        }),
        _ => {}
    }
}

/// A fence of `kind`, `height` m tall in `col`, ringed as a gate when `gate`.
fn fence_art(kind: FenceKind, height: f32, col: Color, gate: bool) -> Art {
    let top = 34.0 - height * 22.0;
    let mut art = Art::new(30.0, 34.0);
    art.line("M0 33.5h30", c("#8BB86A"), 1.5);
    match kind {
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
    art
}

/// The head's right for the tool in hand: the look chosen and what it costs; a wall's form, a porch piece's size.
fn settings(b: &mut Build, ui: &mut BuildUi, v: &View, tool: BuildTool) {
    let g = v.game;
    let content = v.content;
    let look = g.build.build_look;
    match tool {
        BuildTool::Wall | BuildTool::Room | BuildTool::Paint => {
            if !content.wall_coverings.is_empty() {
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
            }
            if tool != BuildTool::Paint {
                let mut form = look.form as usize;
                let forms = [("Full", false), ("Half", false)];
                if b.segmented_at("Wall form", &forms, &mut form, false, 12.5) {
                    set(ui, move |l| l.form = form as f64);
                }
            }
        }
        BuildTool::Floor if !content.floor_coverings.is_empty() => {
            let price = (look.floor != 0.0)
                .then(|| {
                    content
                        .floor_coverings
                        .get(look.floor as usize - 1)
                        .and_then(|c| c.price)
                })
                .flatten()
                .unwrap_or(0.0);
            let paving = paving_in_hand(content, look.floor);
            let mut small = if price != 0.0 {
                format!(" {} a tile", cash(v, price))
            } else {
                String::new()
            };
            if !paving {
                small += " · Shift: the whole room";
            }
            chosen(b, &words::floor_label(content, look.floor), &small);
            // Paving goes only outdoors and the floors only indoors: the covering in hand says which tiles a drag
            // lays, so the switch picks a covering of the other kind (the first paving; the room default).
            if let Some(first) = content.floor_coverings.iter().position(|f| f.outdoor) {
                let mut at = usize::from(paving);
                if b.segmented_at(
                    "Floor kind",
                    &[("Indoor", false), ("Paving", false)],
                    &mut at,
                    false,
                    12.5,
                ) {
                    let floor = if at == 1 { first as f64 + 1.0 } else { 0.0 };
                    set(ui, move |l| l.floor = floor);
                }
            }
        }
        BuildTool::Roof if !content.roof_styles.is_empty() => {
            let name = match home_roof(v) {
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
        }
        BuildTool::Stairs => {
            let stairs = content.staircases();
            if let Some(def) = stairs.get(look.stair as usize).or(stairs.first()) {
                let price = price_words(v, def.price.unwrap_or(0.0), "");
                chosen(b, &def.name, &format!(" · {price}"));
            }
        }
        BuildTool::Porch => porch_size(b, ui, v),
        _ => {}
    }
}

/// The roof over the home: its shape and colour (`None`: the house's own).
fn home_roof(v: &View) -> Option<[f64; 2]> {
    let g = v.game;
    let lots = Lots {
        plots: &g.place.plots,
        flats: Some(&g.place.flats),
    };
    plot_info(&lots, g.people.home_plot()).and_then(|p| p.roof)
}

/// The Garage tool's own: build one at the driveway's end, or take the home's down.
fn garage(b: &mut Build, ui: &mut BuildUi, v: &View) {
    let g = v.game;
    row(b, "garage", |b| {
        let creative = g.place.creative;
        let build = g
            .place
            .catalog
            .as_ref()
            .and_then(|c| c.build.garage)
            .unwrap_or(0.0);
        if g.build.home_garage {
            let resale = g
                .place
                .catalog
                .as_ref()
                .map_or(0.0, |c| c.object_rules.resale);
            let refund = client_base::js::round(build * resale * if creative { 0.0 } else { 1.0 });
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
                &price_words(v, price, ""),
                " · or click your lot · R turns its door",
            );
        }
    });
}

/// The Porch tool's things: a porch over a door and the pieces, with the unit each is paid by.
const PORCH: [(PorchMode, &str, &str, &str); 4] = [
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

/// What a porch thing costs (a tile of it for a canopy or step).
fn porch_price(v: &View, m: PorchMode) -> f64 {
    let p = v.game.place.catalog.as_ref().map(|c| &c.build);
    match m {
        PorchMode::Door => p.and_then(|p| p.porch),
        PorchMode::Post => p.and_then(|p| p.porch_post),
        PorchMode::Canopy => p.and_then(|p| p.porch_canopy),
        PorchMode::Step => p.and_then(|p| p.porch_step),
    }
    .unwrap_or(0.0)
}

/// The porch piece in hand, its size (a canopy's or step's, with kit buttons a step each way) and what it costs.
fn porch_size(b: &mut Build, ui: &mut BuildUi, v: &View) {
    let g = v.game;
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
    let (label, unit) = PORCH
        .iter()
        .find(|t| t.0 == mode)
        .map_or(("", ""), |t| (t.1, t.3));
    let tiles = if unit.is_empty() {
        1.0
    } else {
        size[0] * size[1]
    };
    let p = if g.place.creative {
        0.0
    } else {
        porch_price(v, mode) * tiles
    };
    let how = if mode == PorchMode::Door {
        " · click a door; click a porch to take it down"
    } else {
        " · R turns it; click one to take it down"
    };
    chosen(b, label, &format!(" · {}{how}", price_words(v, p, "")));
    if !matches!(mode, PorchMode::Canopy | PorchMode::Step) {
        return;
    }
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
                let button = Button::new(words)
                    .small()
                    .tone(Tone::Ghost)
                    .disabled(off)
                    .tip(name);
                b.button(Button { name, ..button }).clicked
            };
            let mut by = 0.0;
            if step(b, less, "−", size[i] <= 1.0) {
                by = -1.0;
            }
            b.add(El::text(&words::js_num(size[i]), Style::new(12.0, 700), TEXT).tabular());
            if step(b, more, "+", size[i] >= most(mode)[i]) {
                by = 1.0;
            }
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
