//! Build mode held to a recorded golden trace on the village save's home (`golden_build.json`; `BLESS=1` re-records
//! it): the same steps (hovers, presses, drags, clicks, tools, looks, keys), after each the commands sent,
//! the store's Build fields and what the renderer was given. `editFeedback`'s goldens are pairs of worlds before and
//! after a command the simulation carried out.

use super::*;
use crate::session::tests::Rig;
use client_base::testing::check_golden;
use serde_json::{Value, json};

/// The world as the golden script reads it.
fn world_json(w: &World) -> Value {
    json!({
        "version": w.version, "lotVersion": w.lot_version, "mode": w.mode, "width": w.width, "depth": w.depth,
        "storeys": w.storeys, "storeyDepth": w.storey_depth, "basement": w.basement,
        "objects": w.objects.iter().map(|o| &**o).collect::<Vec<_>>(),
        "households": &*w.households, "plots": &*w.plots, "rooms": &*w.rooms, "walls": &*w.walls,
        "openings": &*w.openings, "diagonals": w.diagonals.as_deref(), "fences": w.fences.as_deref(),
        "floors": w.floors.as_deref(), "meta": w.meta.as_deref(), "garages": w.garages.as_deref(),
        "porches": w.porches.as_deref(), "porchPieces": w.porch_pieces.as_deref(), "flats": w.flats.as_deref(),
        "sims": [], "exits": [],
    })
}

fn tmp(name: &str) -> std::path::PathBuf {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../target/tmp");
    std::fs::create_dir_all(&dir).unwrap();
    dir.join(name)
}

/// The village opened and paused (the session tests' rig), its world and the store as the session keeps them.
fn village() -> Rig {
    Rig::village(Rig::quiet())
}

/// The commands `editFeedback` is held to: each carried out by the simulation, the worlds before and after.
const FEEDBACK: [(&str, &str); 12] = [
    (
        "buy",
        r#"{"type":"buy","household":0,"object":"diningChair","at":[608,542,0]}"#,
    ),
    (
        "buy2",
        r#"{"type":"buy","household":0,"object":"bench","at":[610,541,0]}"#,
    ),
    (
        "move",
        r#"{"type":"moveObject","household":0,"object":3419,"x":610,"z":552,"rot":2}"#,
    ),
    (
        "turn",
        r#"{"type":"moveObject","household":0,"object":3419,"x":610,"z":552,"rot":0}"#,
    ),
    ("sell", r#"{"type":"sell","household":0,"object":3446}"#),
    (
        "walls",
        r#"{"type":"build","household":0,"edits":[{"axis":"h","x":608,"z":542,"kind":"wall"},{"axis":"h","x":609,"z":542,"kind":"wall"}]}"#,
    ),
    (
        "door",
        r#"{"type":"build","household":0,"edits":[{"axis":"h","x":608,"z":546,"kind":"door","style":1}]}"#,
    ),
    (
        "remove",
        r#"{"type":"build","household":0,"edits":[{"axis":"h","x":608,"z":542,"kind":"open"}]}"#,
    ),
    (
        "paint",
        r#"{"type":"paint","household":0,"faces":[{"axis":"h","x":610,"z":546,"side":1,"covering":2}]}"#,
    ),
    (
        "floor",
        r#"{"type":"paintFloor","household":0,"tiles":[{"x":607,"z":547,"covering":3},{"x":608,"z":547,"covering":3}]}"#,
    ),
    (
        "porch",
        r#"{"type":"removePorch","household":0,"axis":"h","x":607,"z":556}"#,
    ),
    (
        "step",
        r#"{"type":"buildPorchPiece","household":0,"kind":"step","x":610,"z":557,"w":2,"d":2,"rot":0}"#,
    ),
];

/// The parts of a world `editFeedback` reads.
fn feedback_world(w: &World) -> Value {
    json!({
        "objects": w.objects.iter().map(|o| &**o).collect::<Vec<_>>(),
        "walls": &*w.walls, "openings": &*w.openings, "diagonals": w.diagonals.as_deref(),
        "fences": w.fences.as_deref(), "floors": w.floors.as_deref(), "garages": w.garages.as_deref(),
        "porches": w.porches.as_deref(), "porchPieces": w.porch_pieces.as_deref(),
    })
}

/// Each of `FEEDBACK` carried out in turn: the worlds before and after.
fn carried_out(rig: &mut Rig) -> Vec<(Rc<World>, Rc<World>)> {
    FEEDBACK
        .iter()
        .map(|(name, command)| {
            let prev = rig.session.world.clone().unwrap();
            rig.session.command(serde_json::from_str(command).unwrap());
            rig.pump();
            let next = rig.session.world.clone().unwrap();
            assert!(
                !Rc::ptr_eq(&prev, &next),
                "{name}: the simulation sent no new world"
            );
            (prev, next)
        })
        .collect()
}

/// What the golden script is given: the world, the store's fields it reads, and worlds before and after commands.
#[test]
#[ignore = "writes target/tmp/g11-input.json for the golden script"]
fn dump_the_golden_scripts_input() {
    let mut rig = village();
    let s = &rig.session;
    let w = s.world.clone().unwrap();
    let mut input = json!({
        "world": world_json(&w),
        "game": {
            "home": s.game.people.home, "funds": s.game.people.funds, "creative": s.game.place.creative,
            "catalog": s.game.place.catalog.as_deref(),
        },
    });
    let pairs = carried_out(&mut rig);
    input["feedback"] = FEEDBACK
        .iter()
        .zip(&pairs)
        .map(|((name, _), (prev, next))| json!({ "name": name, "prev": feedback_world(prev), "next": feedback_world(next) }))
        .collect();
    std::fs::write(tmp("g11-input.json"), input.to_string()).unwrap();
}

const GOLDEN: &str = "crates/client/game/src/build/golden_build.json";

fn golden() -> Value {
    serde_json::from_str(include_str!("golden_build.json")).unwrap()
}

/// Null fields left out, as the golden script leaves its `undefined` ones.
fn no_nulls(v: Value) -> Value {
    match v {
        Value::Array(a) => Value::Array(a.into_iter().map(no_nulls).collect()),
        Value::Object(o) => Value::Object(
            o.into_iter()
                .filter(|(_, v)| !v.is_null())
                .map(|(k, v)| (k, no_nulls(v)))
                .collect(),
        ),
        v => v,
    }
}

/// The golden script's fields under the top level are absent when unset (`undefined`), not null; `keep` names
/// those it set to null.
fn undefined(v: Value, keep: &[&str]) -> Value {
    let Value::Object(top) = v else {
        return no_nulls(v);
    };
    Value::Object(
        top.into_iter()
            .map(|(k, v)| {
                let mut kept: Vec<(String, Value)> = match &v {
                    Value::Object(o) => keep
                        .iter()
                        .filter_map(|f| f.strip_prefix(&format!("{k}.")))
                        .filter(|f| o.get(*f) == Some(&Value::Null))
                        .map(|f| (f.to_string(), Value::Null))
                        .collect(),
                    _ => vec![],
                };
                let mut v = no_nulls(v);
                if let Value::Object(o) = &mut v {
                    o.extend(kept.drain(..));
                }
                (k, v)
            })
            .collect(),
    )
}

fn axis_name(a: EdgeAxis) -> &'static str {
    match a {
        EdgeAxis::H => "h",
        EdgeAxis::V => "v",
        EdgeAxis::Dp => "dp",
        EdgeAxis::Dn => "dn",
    }
}

fn tool_of(name: &str) -> BuildTool {
    match name {
        "wall" => BuildTool::Wall,
        "room" => BuildTool::Room,
        "fence" => BuildTool::Fence,
        "gate" => BuildTool::Gate,
        "paint" => BuildTool::Paint,
        "floor" => BuildTool::Floor,
        "door" => BuildTool::Door,
        "window" => BuildTool::Window,
        "stairs" => BuildTool::Stairs,
        "garage" => BuildTool::Garage,
        "porch" => BuildTool::Porch,
        "roof" => BuildTool::Roof,
        "remove" => BuildTool::Remove,
        "move" => BuildTool::Move,
        _ => BuildTool::Blueprint,
    }
}

fn tool_name(t: BuildTool) -> &'static str {
    match t {
        BuildTool::Wall => "wall",
        BuildTool::Room => "room",
        BuildTool::Fence => "fence",
        BuildTool::Gate => "gate",
        BuildTool::Paint => "paint",
        BuildTool::Floor => "floor",
        BuildTool::Door => "door",
        BuildTool::Window => "window",
        BuildTool::Stairs => "stairs",
        BuildTool::Garage => "garage",
        BuildTool::Porch => "porch",
        BuildTool::Roof => "roof",
        BuildTool::Remove => "remove",
        BuildTool::Move => "move",
        BuildTool::Blueprint => "blueprint",
    }
}

fn placing_json(p: &crate::state::Placing) -> Value {
    json!({ "def": p.def, "rot": p.rot, "turn": p.turn, "objectId": p.object_id, "colors": p.colors,
        "size": p.size, "tall": p.tall })
}

/// A step's `set`: the store's fields as the golden script writes them.
fn set(game: &mut Game, set: &Value) {
    use crate::state::{BuildTab, Placing, PorchMode};
    for (k, v) in set.as_object().unwrap() {
        let b = &mut *game.build;
        match k.as_str() {
            "mode" => {
                game.live.mode = match v.as_str().unwrap() {
                    "build" => GameMode::Build,
                    "create" => GameMode::Create,
                    _ => GameMode::Live,
                }
            }
            "buildTab" => {
                b.build_tab = match v.as_str().unwrap() {
                    "build" => BuildTab::Build,
                    "home" => BuildTab::Home,
                    "land" => BuildTab::Land,
                    _ => BuildTab::Furnish,
                }
            }
            "buildTool" => b.build_tool = tool_of(v.as_str().unwrap()),
            "buildLook" => {
                let l = &mut b.build_look;
                for (f, n) in v.as_object().unwrap() {
                    let n = n.as_f64().unwrap();
                    match f.as_str() {
                        "cover" => l.cover = n,
                        "floor" => l.floor = n,
                        "form" => l.form = n,
                        "door" => l.door = n,
                        "window" => l.window = n,
                        "fence" => l.fence = n,
                        "stair" => l.stair = n,
                        other => panic!("buildLook.{other}"),
                    }
                }
            }
            "placing" => {
                b.placing = (!v.is_null()).then(|| Placing {
                    def: v["def"].as_str().unwrap().into(),
                    rot: v["rot"].as_f64().unwrap(),
                    turn: v["turn"].as_f64().unwrap(),
                    colors: None,
                    object_id: v["objectId"].as_f64(),
                    size: None,
                    tall: None,
                })
            }
            "porchMode" => {
                b.porch_mode = match v.as_str().unwrap() {
                    "post" => PorchMode::Post,
                    "canopy" => PorchMode::Canopy,
                    "step" => PorchMode::Step,
                    _ => PorchMode::Door,
                }
            }
            "porchSize" => b.porch_size = [v[0].as_f64().unwrap(), v[1].as_f64().unwrap()],
            "eyedropper" => b.eyedropper = v.as_bool().unwrap(),
            other => panic!("set {other}"),
        }
    }
}

/// The store's Build fields as the golden script reads them.
fn build_json(game: &Game) -> Value {
    use crate::state::GarageHover;
    let b = &game.build;
    let l = b.build_look;
    json!({
        "buildCost": b.build_cost, "buildValid": b.build_valid, "buildWhy": b.build_why, "buildEdges": b.build_edges,
        "paintFaces": b.paint_faces, "floorTiles": b.floor_tiles, "buildRoom": b.build_room,
        "buildWallUp": b.build_wall_up, "buildStart": b.build_start, "placeValid": b.place_valid,
        "placeHint": b.place_hint, "placeRefused": b.place_refused,
        "placing": b.placing.as_ref().map(placing_json), "buySelection": b.buy_selection,
        "garageHover": b.garage_hover.as_ref().map(|h| match h {
            GarageHover::Sell => json!({ "kind": "sell" }),
            GarageHover::Build { drive, valid, reason } =>
                json!({ "kind": "build", "drive": drive, "valid": valid, "reason": reason }),
        }),
        "porchHover": b.porch_hover.as_ref().map(|h| json!({ "kind": if h.build { "build" } else { "remove" },
            "what": h.what, "price": h.price, "valid": h.valid, "reason": h.reason })),
        "pickHint": b.pick_hint, "homeGarage": b.home_garage, "drivewayGarage": b.driveway_garage,
        "storey": game.place.storey,
        "buildLook": { "cover": l.cover, "floor": l.floor, "form": l.form, "door": l.door, "window": l.window,
            "fence": l.fence, "stair": l.stair },
        "garageRot": b.garage_rot, "porchRot": b.porch_rot,
    })
}

/// What the renderer was last given, as the golden script's stub keeps it.
fn shown_json(p: &BuildPreview) -> Value {
    let kind = |k: EdgeKind| match k {
        EdgeKind::Wall => "wall",
        EdgeKind::Door => "door",
        EdgeKind::Window => "window",
        EdgeKind::Open => "open",
        EdgeKind::Fence => "fence",
        EdgeKind::Gate => "gate",
    };
    json!({
        "ghost": p.ghost.as_ref().map(|g| json!({
            "model": g.model, "def": g.def, "colors": g.colors, "x": g.x, "z": g.z, "rot": g.rot, "turn": g.turn,
            "offset": g.offset, "lift": g.lift, "w": g.w, "d": g.d,
            "resize": g.resize.as_ref().map(|r| json!({ "from": r.from, "size": r.size, "tall": r.tall, "ceiling": r.ceiling })),
            "front": g.front.as_ref().map(|f| json!({ "x": f.x, "z": f.z, "out": f.out })),
            "valid": g.valid, "wall": g.wall })),
        "edges": p.edges.iter().map(|e| json!({ "axis": axis_name(e.axis), "x": e.x, "z": e.z, "kind": kind(e.kind),
            "form": e.form, "style": e.style, "cover": e.cover, "sill": e.sill, "head": e.head })).collect::<Vec<_>>(),
        "edgesValid": p.edges_valid,
        "paint": p.paint.as_ref().map(|(faces, cover)| json!({
            "faces": faces.iter().map(|f| json!({ "axis": axis_name(f.axis), "x": f.x, "z": f.z, "side": f.side,
                "half": f.half })).collect::<Vec<_>>(),
            "cover": cover })),
        "floor": p.floor.as_ref().map(|(tiles, cover)| json!({ "tiles": tiles, "cover": cover })),
        "garage": p.garage.as_ref().map(|g| json!({ "x0": g.x0, "z0": g.z0, "x1": g.x1, "z1": g.z1, "rot": g.rot,
            "valid": g.valid, "sell": g.sell })),
        "porch": p.porch.as_ref().map(|q| json!({ "boxes": q.boxes, "valid": q.valid })),
        "handles": p.handles.as_ref().map(|(list, hot)| json!({
            "list": list.iter().map(|h| json!({ "id": h.id, "x": h.x, "y": h.y, "z": h.z, "dir": h.dir, "wall": h.wall }))
                .collect::<Vec<_>>(),
            "hot": hot })),
        "grid": p.grid.as_ref().map(|g| json!({ "x": g.x, "z": g.z, "w": g.w, "d": g.d })),
        "keepHidden": p.keep_hidden.is_some(),
        "leftDrag": p.left_drag,
    })
}

fn picked_json(p: Option<Picked>) -> Value {
    match p {
        None => Value::Null,
        Some(Picked::Tool(t)) => json!({ "kind": "tool", "tool": tool_name(t) }),
        Some(Picked::Thing(t)) => {
            json!({ "kind": "object", "def": t.def, "colors": t.colors, "rot": t.rot,
            "turn": t.turn, "size": t.size, "tall": t.tall })
        }
    }
}

// The golden trace: 190-odd hovers, presses, drags, releases, clicks, tools and looks on the village's home, through
// every tool. After each, the same commands sent, the same store fields, the same previews as recorded.
#[test]
fn build_mode_plays_the_golden_trace() {
    let golden = golden();
    let mut rig = village();
    let world = rig.session.world.clone().unwrap();
    let mut b = BuildBuy::new(rig.session.content.clone());
    b.set_structure(&world);
    let game = &mut rig.session.game;
    // (The golden script's store holds the ground storey in view; the village opens on the first of the household's.)
    game.place.storey = 0.0;
    let mut parts = Vec::new();
    let pair = |v: &Value| {
        v.as_array()
            .map(|a| [a[0].as_f64().unwrap(), a[1].as_f64().unwrap()])
    };
    let v3 = |v: &Value| {
        [
            v[0].as_f64().unwrap(),
            v[1].as_f64().unwrap(),
            v[2].as_f64().unwrap(),
        ]
    };
    let traced = golden["trace"].as_array().unwrap();
    for (i, t) in traced.iter().enumerate() {
        let step = &t["step"];
        b.ray = (!step["ray"].is_null()).then(|| (v3(&step["ray"]["o"]), v3(&step["ray"]["d"])));
        b.handle_under = step["handle"].as_str().map(String::from);
        let object = step["object"].as_f64();
        let mut out = Vec::new();
        let mut picked = Value::Null;
        if !step["set"].is_null() {
            set(game, &step["set"]);
        }
        if step["modeChanged"] == true {
            b.mode_changed(game, &mut out);
        }
        if let Some(m) = step["modifiers"].as_object() {
            b.modifiers(m["alt"] == true, m["shift"] == true, game, &mut out);
        }
        if step.get("hover").is_some() {
            b.hover(pair(&step["hover"]), object, [0.0, 0.0], game, &mut out);
        }
        if !step["press"].is_null() {
            b.press(pair(&step["press"]), [0.0, 0.0], game, &mut out);
        }
        if !step["release"].is_null() {
            b.release(
                pair(&step["release"]),
                step["moved"] == true,
                game,
                &mut out,
            );
        }
        if !step["click"].is_null() {
            b.click(pair(&step["click"]), object, game, &mut out);
        }
        if step["cancel"] == true {
            BuildMode::cancel(&mut b, game, &mut out);
        }
        if step["cancelDrawing"] == true {
            b.cancel_drawing(game, &mut out);
        }
        if step["abort"] == true {
            b.abort_press(game, &mut out);
        }
        if step["rotateGarage"] == true {
            b.rotate_garage(game, &mut out);
        }
        if step["rotatePorch"] == true {
            b.rotate_porch(game, &mut out);
        }
        if !step["pick"].is_null() {
            picked = picked_json(BuildMode::pick(&mut b, pair(&step["pick"]), object, game));
        }
        b.sync(game);
        let sent: Vec<Value> = out
            .into_iter()
            .map(|e| match e {
                Effect::Send(c) => serde_json::to_value(c).unwrap(),
                other => panic!("step {i}: {other:?}"),
            })
            .collect();
        parts.push((format!("/trace/{i}/sent"), json!(sent)));
        let build = undefined(build_json(game), &["placing.objectId", "porchHover.reason"]);
        parts.push((format!("/trace/{i}/build"), build));
        parts.push((
            format!("/trace/{i}/shown"),
            undefined(shown_json(&b.preview), &["handles.hot"]),
        ));
        if !step["pick"].is_null() {
            parts.push((format!("/trace/{i}/picked"), no_nulls(picked)));
        }
    }
    check_golden(GOLDEN, parts);
    assert!(traced.len() > 150);
}

// `editFeedback` on the worlds around each of `FEEDBACK`, carried out by the simulation: the same effects and sound.
#[test]
fn edit_feedback_is_as_recorded() {
    let golden = golden();
    let mut rig = village();
    let pairs = carried_out(&mut rig);
    let want = golden["feedback"].as_array().unwrap();
    assert_eq!(want.len(), FEEDBACK.len());
    let mut parts = Vec::new();
    for (i, ((name, _), (prev, next))) in FEEDBACK.iter().zip(&pairs).enumerate() {
        assert_eq!(want[i]["name"], *name);
        let (effects, sound) = edit_feedback(prev, next);
        let kind = |k: client_base::render_types::BuildEffectKind| format!("{k:?}").to_lowercase();
        let effects: Vec<Value> = effects
            .iter()
            .map(|e| json!({ "kind": kind(e.kind), "x": e.x, "z": e.z, "w": e.w, "d": e.d, "objectId": e.object_id }))
            .collect();
        parts.push((format!("/feedback/{i}/effects"), no_nulls(json!(effects))));
        parts.push((format!("/feedback/{i}/sound"), json!(sound)));
    }
    check_golden(GOLDEN, parts);
}

// `body_box`, `body_edges`, `body_crosses` (sim-core's rules mirrored), on recorded values.
#[test]
fn bodies_stand_across_tiles_as_recorded() {
    use super::buy::{body_box, body_crosses, body_edges};
    let golden = golden();
    let cases = golden["bodies"].as_array().unwrap();
    assert!(cases.len() >= 4);
    let f = |v: &Value| v.as_f64().unwrap();
    let mut parts = Vec::new();
    for (i, c) in cases.iter().enumerate() {
        let a: Vec<Value> = c["args"].as_array().unwrap().clone();
        let pair = |v: &Value| [f(&v[0]), f(&v[1])];
        let (x, z, w, d, rot, offset, extent) = (
            f(&a[0]),
            f(&a[1]),
            f(&a[2]),
            f(&a[3]),
            f(&a[4]),
            pair(&a[5]),
            pair(&a[6]),
        );
        let b = body_box(x, z, w, d, rot, offset, extent);
        let crosses: Vec<Value> = c["crosses"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| {
                let (tx, tz) = (f(&t[0]), f(&t[1]));
                json!([
                    t[0],
                    t[1],
                    body_crosses(b, tx, tz, EdgeAxis::Dp),
                    body_crosses(b, tx, tz, EdgeAxis::Dn)
                ])
            })
            .collect();
        parts.push((format!("/bodies/{i}/box"), json!(b)));
        parts.push((
            format!("/bodies/{i}/edges"),
            json!(body_edges(x, z, w, d, rot, offset, extent)),
        ));
        parts.push((format!("/bodies/{i}/crosses"), json!(crosses)));
    }
    check_golden(GOLDEN, parts);
}

// A gate goes onto the edge under the pointer by a click and by a drag: the drag used to preview a gate and build
// nothing (and, taken by nobody, it panned the camera instead).
#[test]
fn a_gate_goes_down_on_release_by_a_click_and_by_a_drag() {
    let mut rig = village();
    let world = rig.session.world.clone().unwrap();
    let mut b = BuildBuy::new(rig.session.content.clone());
    b.set_structure(&world);
    let game = &mut rig.session.game;
    game.place.storey = 0.0;
    set(
        game,
        &json!({ "mode": "build", "buildTab": "build", "buildTool": "gate" }),
    );
    let mut out = Vec::new();
    let (from, to) = ([608.5, 545.0], [610.5, 545.0]);
    assert!(
        b.press(Some(from), [0.0, 0.0], game, &mut out),
        "the press is taken"
    );
    assert!(out.is_empty(), "the press builds nothing");
    b.release(Some(to), true, game, &mut out);
    let edits: Vec<Value> = out
        .iter()
        .flat_map(|e| match e {
            Effect::Send(Command::Build { edits, .. }) => serde_json::to_value(edits)
                .unwrap()
                .as_array()
                .cloned()
                .unwrap(),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(edits.len(), 1, "{edits:?}");
    assert_eq!(edits[0]["kind"], "gate", "{edits:?}");
}

// The eyedropper over a wall takes its covering, from the ground beside it; a pointer whose ground point is
// further off than PICK_WALL takes the floor instead (aim at the wall's foot, not its face).
#[test]
fn the_eyedropper_takes_a_walls_covering() {
    let mut rig = village();
    let mut world = (*rig.session.world.clone().unwrap()).clone();
    // A wall of the home, given a covering on both faces here (the village's own walls carry none).
    let mut walls: Vec<_> = world.walls.to_vec();
    let wall = walls
        .iter_mut()
        .find(|w| matches!(w.axis, Axis::H | Axis::V) && w.z > 500.0)
        .expect("a wall");
    wall.faces = Some([3.0, 3.0]);
    let (axis, x, z) = (wall.axis, wall.x, wall.z);
    world.walls = std::rc::Rc::new(walls);
    let mut b = BuildBuy::new(rig.session.content.clone());
    b.set_structure(&world);
    let near = if axis == Axis::H {
        [x + 0.5, z + 0.2]
    } else {
        [x + 0.2, z + 0.5]
    };
    let far = if axis == Axis::H {
        [x + 0.5, z + 2.0]
    } else {
        [x + 2.0, z + 0.5]
    };
    let pick = |b: &mut BuildBuy, at: [f64; 2], game: &mut Game| {
        set(
            game,
            &json!({ "mode": "build", "buildTab": "build", "buildTool": "wall", "eyedropper": true }),
        );
        game.build.build_look.cover = 0.0;
        let picked = BuildMode::pick(b, Some(at), None, game);
        (picked, game.build.build_look.cover)
    };
    let (picked, cover) = pick(&mut b, near, &mut rig.session.game);
    assert!(picked.is_some(), "nothing picked at {near:?}");
    assert_eq!(cover, 3.0, "{near:?} {axis:?} {x} {z}");
    // A pointer well away from the wall's foot: not the wall, and the covering left alone.
    let (_, cover) = pick(&mut b, far, &mut rig.session.game);
    assert_eq!(cover, 0.0, "{far:?}");
}

// The Floor tool lays paving in the garden and floors in the rooms, as the simulation takes them: a drag along a row of
// the home with paving offers the garden's tiles only, priced, and the simulation lays every one; with a floor, the
// room's only. Upstairs, outside the rooms, it offers nothing.
#[test]
fn the_floor_tool_paves_the_garden_and_floors_the_rooms_as_the_simulation_does() {
    let mut rig = village();
    let world = rig.session.world.clone().unwrap();
    let content = rig.session.content.clone();
    let mut b = BuildBuy::new(content.clone());
    b.set_structure(&world);
    let first = |outdoor: bool| {
        let i = content
            .floor_coverings
            .iter()
            .position(|f| f.outdoor == outdoor);
        i.unwrap() as f64 + 1.0
    };
    let (paving, floor) = (first(true), first(false));
    let game = &mut rig.session.game;
    game.place.storey = 0.0;
    set(
        game,
        &json!({ "mode": "build", "buildTab": "build", "buildTool": "floor" }),
    );
    let h = b.home(game).unwrap();
    // A row of the home with rooms and garden in it.
    let row = |z: f64| (0..h.w as usize).map(move |i| (h.x + i as f64, z));
    let z = (0..h.d as usize)
        .map(|i| h.z + i as f64)
        .find(|&z| row(z).any(|(x, z)| b.indoors(x, z)) && row(z).any(|(x, z)| !b.indoors(x, z)))
        .expect("a row with a room and garden");
    let (x0, x1) = (h.x + 0.5, h.x + h.w - 0.5);
    let drag = |b: &mut BuildBuy, game: &mut Game, covering: f64| {
        game.build.build_look.floor = covering;
        let mut out = Vec::new();
        b.press(Some([x0, z + 0.5]), [0.0, 0.0], game, &mut out);
        b.hover(Some([x1, z + 0.5]), None, [0.0, 0.0], game, &mut out);
        let shown = b.preview.floor.clone().map(|f| f.0).unwrap_or_default();
        let cost = game.build.build_cost;
        b.release(Some([x1, z + 0.5]), true, game, &mut out);
        (shown, cost, out)
    };
    let (shown, cost, out) = drag(&mut b, game, paving);
    let garden: Vec<[f64; 2]> = row(z)
        .filter(|&(x, z)| !b.indoors(x, z))
        .map(|(x, z)| [x, z])
        .collect();
    assert_eq!(shown, garden, "the garden's tiles of the row");
    let price = content.floor_coverings[paving as usize - 1].price.unwrap();
    assert!(
        game.place.creative || cost == price * garden.len() as f64,
        "{cost}"
    );
    let (indoor, ..) = drag(&mut b, game, floor);
    assert!(
        !indoor.is_empty() && indoor.iter().all(|t| b.indoors(t[0], t[1])),
        "{indoor:?}"
    );
    // The paving sent is laid, every tile of it.
    for e in out {
        let Effect::Send(c) = e else { panic!("{e:?}") };
        rig.session.command(c);
    }
    rig.pump();
    let laid = rig.session.world.clone().unwrap();
    let floors: &[[f64; 3]] = laid.floors.as_deref().map_or(&[], |v| v);
    for [x, z] in &garden {
        assert!(floors.contains(&[*x, *z, paving]), "{x},{z} not paved");
    }
    // Upstairs: no garden to pave.
    let game = &mut rig.session.game;
    assert!(
        world.storeys.unwrap_or(1.0) > 1.0,
        "the village builds upstairs"
    );
    game.place.storey = 1.0;
    let up = b.home(game).unwrap();
    let outside = (0..(up.w * up.d) as usize)
        .map(|i| {
            (
                up.x + (i % up.w as usize) as f64,
                up.z + (i / up.w as usize) as f64,
            )
        })
        .find(|&(x, z)| !b.indoors(x, z))
        .unwrap();
    game.build.build_look.floor = paving;
    let mut out = Vec::new();
    b.hover(
        Some([outside.0 + 0.5, outside.1 + 0.5]),
        None,
        [0.0, 0.0],
        game,
        &mut out,
    );
    assert!(b.preview.floor.is_none(), "upstairs at {outside:?}");
}
