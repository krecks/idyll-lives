//! What Build mode's screens say, apart from how they show it: the tag by the pointer (`BuyFx`'s `tag`), what a
//! tool costs with the look in hand (`BuildTools`' `price`), and the small words of the cards.

use client_base::content_index::Content;
use client_base::content_types_a::SurfaceKind;
use client_logic::format::money;
use client_logic::game_state::{BuildTool, Game, GarageHover, PorchMode};
use client_logic::land_tools::{LandGroup, cost_label, tool_info};

/// The tag beside the pointer: its words, what it is about, the keys, and whether it is a refusal.
#[derive(Clone, Debug, PartialEq)]
pub struct Tag {
    pub text: String,
    pub sub: Option<String>,
    pub keys: Option<String>,
    pub bad: bool,
}

fn tag_of(
    text: impl Into<String>,
    sub: Option<String>,
    keys: Option<String>,
    bad: bool,
) -> Option<Tag> {
    Some(Tag {
        text: text.into(),
        sub,
        keys,
        bad,
    })
}

/// `moneyChange`: "+$40", "−$1,250".
pub fn money_change(amount: f64, currency: &str) -> String {
    format!(
        "{}{}",
        if amount > 0.0 { '+' } else { '−' },
        money(amount.abs(), currency)
    )
}

/// What a click over the lot does and costs (`BuyFx`'s `tag`), in Build mode with the pointer on the canvas.
pub fn tag(g: &Game, content: &Content) -> Option<Tag> {
    let b = &g.build;
    let cash = |a: f64| money(a, &content.economy.currency);
    let creative = g.place.creative;
    let funds = g.people.funds;
    if let Some(hint) = &b.pick_hint {
        return tag_of(
            "Pick up",
            Some(hint.clone()),
            None,
            hint.starts_with("Nothing"),
        );
    }
    if b.build_tab == client_logic::game_state::BuildTab::Land {
        // The land brush: what the stroke under way costs so far, or what the brush does here.
        let l = &b.land;
        if !l.ready {
            return None;
        }
        let (tool, group) = tool_info(b.land_brush.tool);
        if l.stroking {
            let (text, bad) = cost_label(l.cost, creative, funds, Some(&cash));
            return tag_of(
                text,
                Some(tool.label.into()),
                Some("Esc or right-click cancels".into()),
                bad,
            );
        }
        if l.refused {
            let sub = if group == LandGroup::Water && tool.id.name() != "dry" {
                "Water keeps off lots and roads"
            } else {
                "Lots and roads stay as they are"
            };
            return tag_of(tool.label, Some(sub.into()), None, true);
        }
        return None;
    }
    let placing = b.placing.as_ref();
    if g.furnishing() || (b.build_tool == BuildTool::Stairs && placing.is_some()) {
        let placing = placing?;
        let def = content.object(&placing.def)?;
        let misfit = b
            .place_hint
            .clone()
            .unwrap_or_else(|| "Doesn't fit here".into());
        let turn = if content.turns(def) {
            " · Shift+R 15° · Shift: freely"
        } else {
            ""
        };
        if placing.object_id.is_some() {
            return tag_of(
                format!("Move {}", def.name),
                (!b.place_valid).then_some(misfit),
                Some(format!("R rotate{turn} · Del sell · Esc put back")),
                !b.place_valid,
            );
        }
        let keys = Some(format!("R rotate{turn} · Esc put back"));
        let price = def.price.unwrap_or(0.0);
        let short = if creative { 0.0 } else { price - funds };
        if short > 0.0 {
            return tag_of(
                def.name.clone(),
                Some(format!("{} short", cash(short))),
                keys,
                true,
            );
        }
        let text = if creative { "Free".into() } else { cash(price) };
        let sub = if b.place_valid {
            def.name.clone()
        } else {
            misfit
        };
        return tag_of(text, Some(sub), keys, !b.place_valid);
    }
    let tool = b.build_tool;
    let build_tab = b.build_tab == client_logic::game_state::BuildTab::Build;
    let catalog = g.place.catalog.as_deref();
    if tool == BuildTool::Garage && build_tab {
        let build = catalog.and_then(|c| c.build.garage).unwrap_or(0.0);
        return match b.garage_hover.as_ref()? {
            GarageHover::Sell => {
                let resale = catalog.map_or(0.0, |c| c.object_rules.resale);
                let back = if creative {
                    0.0
                } else {
                    js_round(build * resale)
                };
                tag_of(
                    "Take down the garage",
                    (back != 0.0).then(|| format!("Sells for {}", cash(back))),
                    Some("Click · Del".into()),
                    false,
                )
            }
            GarageHover::Build {
                drive,
                valid,
                reason,
            } => {
                let price = if creative { 0.0 } else { build };
                let what = if *drive {
                    "Garage at the end of the driveway"
                } else {
                    "Garage"
                };
                let keys = (!drive).then(|| "R turns its door".to_string());
                if !valid {
                    return tag_of(
                        what,
                        Some(reason.clone().unwrap_or_else(|| "Doesn't fit here".into())),
                        keys,
                        true,
                    );
                }
                tag_of(
                    if price != 0.0 {
                        cash(price)
                    } else {
                        "Free".into()
                    },
                    Some(what.into()),
                    keys,
                    false,
                )
            }
        };
    }
    if tool == BuildTool::Porch && build_tab {
        let h = b.porch_hover.as_ref()?;
        if !h.build {
            let sub = (h.price != 0.0).then(|| format!("Sells for {}", cash(h.price)));
            return tag_of(
                format!("Take down the {}", h.what.to_lowercase()),
                sub,
                Some("Click · Del".into()),
                false,
            );
        }
        let keys = (b.porch_mode != PorchMode::Door).then(|| "R turns it".to_string());
        if !h.valid {
            return tag_of(
                h.what.clone(),
                Some(
                    h.reason
                        .clone()
                        .unwrap_or_else(|| "Doesn't fit here".into()),
                ),
                keys,
                true,
            );
        }
        return tag_of(
            if h.price != 0.0 {
                cash(h.price)
            } else {
                "Free".into()
            },
            Some(h.what.clone()),
            keys,
            false,
        );
    }
    if b.build_edges == 0.0 {
        return None;
    }
    let cost = b.build_cost;
    let short = !g.affords(cost);
    let short_by = || format!("{} short", cash(cost - funds));
    let price_or_free = || {
        if cost != 0.0 {
            cash(cost)
        } else {
            "Free".into()
        }
    };
    match tool {
        BuildTool::Paint | BuildTool::Floor => {
            let (n, unit) = if tool == BuildTool::Paint {
                (b.paint_faces, "face")
            } else {
                (b.floor_tiles, "tile")
            };
            let label = if tool == BuildTool::Paint {
                cover_label(content, b.build_look.cover)
            } else {
                floor_label(content, b.build_look.floor)
            };
            let sub = format!(
                "{label} · {} {unit}{}",
                js_num(n),
                if n == 1.0 { "" } else { "s" }
            );
            return if short {
                tag_of(short_by(), Some(sub), None, true)
            } else {
                tag_of(price_or_free(), Some(sub), None, false)
            };
        }
        BuildTool::Gate => {
            if !b.build_valid {
                return tag_of(
                    "Gate",
                    Some(if short {
                        short_by()
                    } else {
                        "Not into a wall".into()
                    }),
                    None,
                    true,
                );
            }
            return (cost > 0.0).then(|| Tag {
                text: cash(cost),
                sub: Some("Gate".into()),
                keys: None,
                bad: false,
            });
        }
        BuildTool::Door | BuildTool::Window => {
            let label = if tool == BuildTool::Door {
                "Door"
            } else {
                "Window"
            };
            if !b.build_valid {
                let why = if short {
                    short_by()
                } else {
                    b.build_why
                        .clone()
                        .unwrap_or_else(|| "Needs a full-height wall".into())
                };
                return tag_of(label, Some(why), None, true);
            }
            return (cost > 0.0).then(|| Tag {
                text: cash(cost),
                sub: Some(label.into()),
                keys: None,
                bad: false,
            });
        }
        _ => {}
    }
    let n = b.build_edges;
    let wall_up = tool == BuildTool::Remove && b.build_wall_up;
    let what = if wall_up {
        if n == 1.0 {
            "Close up the opening".into()
        } else {
            format!("Close up {} openings", js_num(n))
        }
    } else if tool == BuildTool::Remove {
        format!("Tear down {} m", js_num(n))
    } else if let Some([w, d]) = b.build_room {
        format!("{} × {} room · {} m", js_num(w), js_num(d), js_num(n))
    } else {
        format!(
            "{} m of {}",
            js_num(n),
            if tool == BuildTool::Fence {
                "fence"
            } else {
                "wall"
            }
        )
    };
    if !b.build_valid {
        let why = if short {
            short_by()
        } else {
            b.build_why
                .clone()
                .unwrap_or_else(|| "Can't build here".into())
        };
        return tag_of(what, Some(why), None, true);
    }
    if b.build_start.is_none() {
        if wall_up {
            return tag_of(
                price_or_free(),
                Some("Click to wall it up".into()),
                None,
                false,
            );
        }
        let sub = match tool {
            BuildTool::Remove => "Drag to tear down",
            BuildTool::Room => "Drag out a room",
            _ => "Drag to draw",
        };
        return (cost > 0.0).then(|| Tag {
            text: cash(cost),
            sub: Some(sub.into()),
            keys: None,
            bad: false,
        });
    }
    tag_of(price_or_free(), Some(what), None, false)
}

/// `Math.round`.
fn js_round(v: f64) -> f64 {
    client_base::js::round(v)
}

/// A number as JS writes it.
pub fn js_num(v: f64) -> String {
    client_base::js::number_to_string(v)
}

/// The wall covering of look `cover` (0: the house's own).
pub fn cover_label(content: &Content, cover: f64) -> String {
    if cover == 0.0 {
        return "House default".into();
    }
    content
        .wall_coverings
        .get(cover as usize - 1)
        .map_or(String::new(), |c| c.label.clone())
}

/// The floor covering of look `floor` (0: the room's own).
pub fn floor_label(content: &Content, floor: f64) -> String {
    if floor == 0.0 {
        return "Room default".into();
    }
    content
        .floor_coverings
        .get(floor as usize - 1)
        .map_or(String::new(), |c| c.label.clone())
}

/// What the wall covering `cover` costs a face (0: the house default, free).
pub fn cover_price(content: &Content, cover: f64) -> f64 {
    (cover != 0.0)
        .then(|| content.wall_coverings.get(cover as usize - 1))
        .flatten()
        .and_then(|c| c.price)
        .unwrap_or(0.0)
}

/// What the floor covering `floor` costs a tile (0: the room default, free).
pub fn floor_price(content: &Content, floor: f64) -> f64 {
    (floor != 0.0)
        .then(|| content.floor_coverings.get(floor as usize - 1))
        .flatten()
        .and_then(|c| c.price)
        .unwrap_or(0.0)
}

/// What tool `tool` costs with the look in hand (`BuildTools`' `price`): per metre for walls, per face for paint,
/// per tile for floors; "" before the simulation's prices came.
pub fn tool_price(g: &Game, content: &Content, tool: BuildTool) -> String {
    let Some(prices) = g.place.catalog.as_deref().map(|c| &c.build) else {
        return String::new();
    };
    let cash = |a: f64| money(a, &content.economy.currency);
    if tool == BuildTool::Blueprint {
        return String::new();
    }
    if g.place.creative || tool == BuildTool::Roof || tool == BuildTool::Move {
        return "Free".into();
    }
    let look = &g.build.build_look;
    if tool == BuildTool::Stairs {
        let stairs = content.staircases();
        let def = stairs.get(look.stair as usize).or(stairs.first());
        let p = def.and_then(|d| d.price).unwrap_or(0.0);
        return if p != 0.0 { cash(p) } else { "Free".into() };
    }
    let fence = || {
        content
            .fence_styles
            .get(look.fence as usize)
            .and_then(|f| f.price)
            .or(prices.fence)
            .unwrap_or(0.0)
    };
    let p = match tool {
        BuildTool::Wall | BuildTool::Room => prices.wall,
        BuildTool::Paint => cover_price(content, look.cover),
        BuildTool::Floor => floor_price(content, look.floor),
        BuildTool::Fence => fence(),
        BuildTool::Gate => fence() + prices.gate.unwrap_or(0.0),
        BuildTool::Door => content
            .door_styles
            .get(look.door as usize)
            .and_then(|d| d.price)
            .unwrap_or(prices.door),
        BuildTool::Window => content
            .window_styles
            .get(look.window as usize)
            .and_then(|w| w.price)
            .unwrap_or(prices.window),
        BuildTool::Garage => prices.garage.unwrap_or(0.0),
        BuildTool::Porch => prices.porch.unwrap_or(0.0),
        BuildTool::Remove => prices.remove,
        _ => 0.0,
    };
    if p != 0.0 { cash(p) } else { "Free".into() }
}

/// The tops a seat tucks under, in words (`seatKinds`: "tables and desks").
pub fn seat_kinds(kinds: &[SurfaceKind]) -> String {
    let words: Vec<&str> = kinds
        .iter()
        .map(|k| match k {
            SurfaceKind::Table => "tables",
            SurfaceKind::Bar => "bars",
            SurfaceKind::Counter => "counters",
            SurfaceKind::Desk => "desks",
            SurfaceKind::Low => "low tables",
            SurfaceKind::Shelf => "shelves",
        })
        .collect();
    and_list(&words, ", ", " and ")
}

/// "a", "a and b", "a, b and c" (`sep` between all but the last two).
pub fn and_list(words: &[&str], sep: &str, last: &str) -> String {
    match words {
        [] => String::new(),
        [one] => one.to_string(),
        [rest @ .., end] => format!("{}{last}{end}", rest.join(sep)),
    }
}

/// Centimetres as metres (`metres`: "1", "1.5", "1.25").
pub fn metres(cm: f64) -> String {
    let digits = if cm % 100.0 == 0.0 {
        0
    } else if cm % 10.0 == 0.0 {
        1
    } else {
        2
    };
    format!("{:.*}", digits, cm / 100.0)
}

/// The palette's name of a colour, or the colour in capitals ("As made" without one).
pub fn color_name(content: &Content, color: Option<&str>) -> String {
    let Some(color) = color else {
        return "As made".into();
    };
    content
        .object_colors
        .iter()
        .find(|c| c.color.eq_ignore_ascii_case(color))
        .map_or_else(|| color.to_uppercase(), |c| c.label.clone())
}

/// `#rrggbb` as 0xRRGGBB (black where it is not a colour).
pub fn hex(s: &str) -> u32 {
    u32::from_str_radix(s.trim_start_matches('#'), 16).unwrap_or(0)
}

/// Two colours multiplied (a finish's base under its tint: the swatches).
pub fn multiply(a: &str, b: &str) -> u32 {
    let (a, b) = (hex(a), hex(b));
    let ch = |c: u32, i: u32| (c >> (16 - 8 * i)) & 0xff;
    (0..3).fold(0, |out, i| {
        let v = (f64::from(ch(a, i) * ch(b, i)) / 255.0).round() as u32;
        out | (v << (16 - 8 * i))
    })
}
