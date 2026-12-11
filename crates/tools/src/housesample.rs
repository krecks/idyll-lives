//! `cargo house-sample`: sample houses made with the shipped config and content,
//! written as small town files, one building each, for the simulation to check
//! (`cargo test -p sim-core --test sim generated_houses:: -- --ignored`, reading HOUSES).
//!
//! Each house is furnished for one of a few households in turn (empty, a couple, two friends, a family, a couple and
//! a teenager) and checked against them all: the same layout for each, beds enough, no toys without children nor any
//! no child there may use, a child's bed every child there may sleep in, the front door into a shared room, no way
//! through a bathroom, a laundry or a bedroom, and a lot cut to fit the house covering no more and no less than
//! `COVER` says. Each is priced as the game prices a home. Then buildings of flats, the flats over places and places
//! with real storeys above them, each a town of its own, checked as homes are. Problems are listed (exit code 1).
//!
//! `cargo house-sample [out.json] [houses per lot size] [buildings of flats] [--no-timing]`

use std::collections::BTreeMap;
use std::time::Instant;

use crate::worldsample::fixed;
use client_base::js::number_to_string as num;
use client_worldgen::flats::{
    FlatUnit, FlatsTemplate, flat_name, flats_template, floors_id, over_id, place_floors, turner,
};
use client_worldgen::housegen::{garden_name, generate_house};
use client_worldgen::housegen_types::{
    Furnishing, GARDEN_SIZES, GardenSize, ROW_GAP, Residents, residents_key,
};
use client_worldgen::price::{flat_price_of, price_of};
use client_worldgen::shipped::{content, templates};
use client_worldgen::town_types::{
    Axis, Dims, Door, HouseTemplate, Placement, PlannedRoom, Rect, Storey,
};
use serde_json::{Value, json};

pub const USAGE: &str =
    "usage: cargo house-sample [out.json] [houses per lot size] [buildings of flats] [--no-timing]";

/// A house in a row covers more of its narrow lot, whatever its garden.
const ROW_COVER: [f64; 2] = [0.3, 0.6];

/// How much of its lot a house covers (its ground floor), by garden size: least and most.
fn cover_of(g: GardenSize) -> [f64; 2] {
    match g {
        GardenSize::Snug => [0.2, 0.6],
        GardenSize::Roomy => [0.16, 0.45],
        _ => [0.12, 0.32],
    }
}

type Who = Option<Furnishing>;
/// A room kind's count, floor in all, biggest floor and longest side.
type Kind = (f64, f64, f64, f64);

fn residents(couples: f64, adults: f64, children: f64, babies: f64, stages: &[&str]) -> Who {
    Some(Furnishing::Residents(Residents {
        couples,
        adults,
        children,
        babies,
        stages: (!stages.is_empty()).then(|| stages.iter().map(|s| s.to_string()).collect()),
    }))
}

fn the_residents(who: &Who) -> Option<&Residents> {
    match who {
        Some(Furnishing::Residents(r)) => Some(r),
        _ => None,
    }
}

/// `n.toLocaleString()` for a whole number.
fn locale(n: f64) -> String {
    let digits = format!("{}", n.abs().round() as u64);
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    if n < 0.0 { format!("-{out}") } else { out }
}

fn rect_of(r: &PlannedRoom) -> [f64; 4] {
    [r.x, r.z, r.w, r.d]
}

/// A rectangle's edge a door sits on.
fn touches(a: [f64; 4], d: &Door) -> bool {
    let [x, z, w, depth] = a;
    if d.axis == Axis::X {
        (d.z == z || d.z == z + depth) && d.x >= x && d.x < x + w
    } else {
        (d.x == x || d.x == x + w) && d.z >= z && d.z < z + depth
    }
}

/// What's wrong with a home's plan: its `rooms` and `doors`, the first its front door, which opens into the room
/// that `front` says.
fn plan_problems(
    rooms: &[PlannedRoom],
    doors: &[Door],
    front: &dyn Fn(&PlannedRoom) -> bool,
) -> Vec<String> {
    let mut out = vec![];
    let into = doors
        .first()
        .and_then(|d| rooms.iter().find(|r| touches(rect_of(r), d) && front(r)));
    if !into.is_some_and(|r| ["entry", "living", "kitchen", "dining"].contains(&r.kind.as_str())) {
        out.push(format!(
            "front door into {}",
            into.map_or("nothing", |r| r.kind.as_str())
        ));
    }
    if rooms.iter().any(|r| r.kind == "entry") && into.is_none_or(|r| r.kind != "entry") {
        out.push("an entrance hall the front door doesn't open into".into());
    }
    for bath in rooms.iter().filter(|r| r.kind == "bathroom") {
        if let Some(into) = into
            && doors
                .iter()
                .skip(1)
                .any(|d| touches(rect_of(bath), d) && touches(rect_of(into), d))
        {
            out.push(format!(
                "bathroom off the {} the front door opens into",
                into.kind
            ));
        }
    }
    // Nobody walks through a bathroom or a laundry, nor through a bedroom (but into its own bathroom).
    for (i, r) in rooms
        .iter()
        .enumerate()
        .filter(|(_, r)| ["bathroom", "laundry", "bedroom"].contains(&r.kind.as_str()))
    {
        let ways = doors
            .iter()
            .filter(|d| touches(rect_of(r), d))
            .filter(|d| {
                !rooms.iter().enumerate().any(|(j, o)| {
                    j != i && o.kind == "bathroom" && r.kind == "bedroom" && touches(rect_of(o), d)
                })
            })
            .count();
        if ways > 1 {
            out.push(format!(
                "a way through the {} at {},{}",
                r.kind,
                num(r.x),
                num(r.z)
            ));
        }
    }
    out
}

/// The places to sleep a home of `bedrooms` must have for `who` (short of bedrooms, two share one).
fn sleepers(who: &Residents, bedrooms: f64) -> f64 {
    (2.0 * who.couples + who.adults + who.children).min(2.0 * bedrooms)
}

struct Rules {
    kids_categories: Vec<String>,
    kids_groups: Vec<String>,
    beds: Vec<String>,
    child_beds: Vec<String>,
}

impl Rules {
    fn for_kids(&self, def: &str) -> bool {
        content().object(def).is_some_and(|o| {
            self.kids_categories
                .iter()
                .any(|c| c == o.category.as_deref().unwrap_or(""))
                || self
                    .kids_groups
                    .iter()
                    .any(|g| g == o.group.as_deref().unwrap_or(""))
        })
    }
    fn is_bed(&self, def: &str) -> bool {
        content()
            .object(def)
            .is_some_and(|o| o.group.as_deref() == Some("beds"))
            || self.beds.iter().any(|b| b == def)
    }
    fn fits(&self, def: &str, stage: &str) -> bool {
        templates()
            .info
            .as_ref()
            .and_then(|i| i.get(def))
            .and_then(|i| i.used_by.as_ref())
            .is_none_or(|u| u.iter().any(|s| s == stage))
    }
    /// What's wrong with a home's things (`all`, its `bedrooms`) for `who` living there.
    fn furnishing_problems(&self, all: &[&Placement], bedrooms: f64, who: &Who) -> Vec<String> {
        let mut out = vec![];
        let r = the_residents(who);
        let kids = r.is_some_and(|w| w.children + w.babies > 0.0);
        let uniq = |v: Vec<&str>| {
            let mut seen: Vec<&str> = vec![];
            for d in v {
                if !seen.contains(&d) {
                    seen.push(d);
                }
            }
            seen.join(", ")
        };
        if !kids && all.iter().any(|o| self.for_kids(&o.def)) {
            out.push(format!(
                "things for children: {}",
                uniq(
                    all.iter()
                        .filter(|o| self.for_kids(&o.def))
                        .map(|o| o.def.as_str())
                        .collect()
                )
            ));
        }
        let stages: &[String] = r.and_then(|w| w.stages.as_deref()).unwrap_or(&[]);
        let babies = r.is_some_and(|w| w.babies > 0.0);
        let unfit = |def: &str| {
            self.for_kids(def)
                && !babies
                && !stages.is_empty()
                && !stages.iter().any(|s| self.fits(def, s))
        };
        if all.iter().any(|o| unfit(&o.def)) {
            out.push(format!(
                "things for children nobody here may use: {}",
                uniq(
                    all.iter()
                        .filter(|o| unfit(&o.def))
                        .map(|o| o.def.as_str())
                        .collect()
                )
            ));
        }
        let too_small: Vec<&str> = all
            .iter()
            .filter(|o| self.is_bed(&o.def) && self.child_beds.contains(&o.def))
            .filter(|o| stages.iter().any(|s| !self.fits(&o.def, s)))
            .map(|o| o.def.as_str())
            .collect();
        if !too_small.is_empty() {
            out.push(format!(
                "a child's bed a child here may not sleep in: {}",
                uniq(too_small)
            ));
        }
        if let Some(w) = r {
            let beds: Vec<&&Placement> = all.iter().filter(|o| self.is_bed(&o.def)).collect();
            let slots = |o: &Placement| {
                content()
                    .object(&o.def)
                    .and_then(|d| d.slots)
                    .unwrap_or(1.0)
            };
            let doubles = beds.iter().filter(|o| slots(o) >= 2.0).count() as f64;
            let places: f64 = beds.iter().map(|o| slots(o)).sum();
            if places < sleepers(w, bedrooms) {
                out.push(format!(
                    "{} places to sleep for {}",
                    num(places),
                    num(2.0 * w.couples + w.adults + w.children)
                ));
            }
            if w.couples > 0.0 && doubles < w.couples {
                out.push("no bed for two for the couple".into());
            }
        }
        out
    }
}

/// The layout alone (walls, doors, windows, rooms' places), to compare houses furnished for different households.
fn layout_of(h: &HouseTemplate) -> Value {
    let rooms = |r: &Option<Vec<PlannedRoom>>| {
        r.as_ref()
            .map(|r| r.iter().map(rect_of).collect::<Vec<_>>())
    };
    json!([
        h.walls,
        h.doors,
        h.windows,
        h.upper.as_ref().map(|u| &u.walls),
        h.upper.as_ref().map(|u| &u.doors),
        h.basement.as_ref().map(|u| &u.walls),
        h.basement.as_ref().map(|u| &u.doors),
        rooms(&h.rooms),
        h.upper.as_ref().and_then(|u| rooms(&u.rooms)),
        h.basement.as_ref().and_then(|u| rooms(&u.rooms))
    ])
}

fn mean(v: &[f64]) -> f64 {
    v.iter().sum::<f64>() / v.len() as f64
}

fn priced(v: &[f64]) -> String {
    let (lo, hi) = v
        .iter()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), x| {
            (a.min(*x), b.max(*x))
        });
    format!(
        "${} / ${} / ${} ({})",
        locale(lo),
        locale(mean(v).round()),
        locale(hi),
        v.len()
    )
}

/// JSON numbers as JavaScript writes them: a whole number without its point, no negative zero.
fn js_numbers(v: &mut Value) {
    match v {
        Value::Number(n) => {
            if let Some(f) = n
                .as_f64()
                .filter(|f| f.fract() == 0.0 && f.abs() < 1e15 && !n.is_i64() && !n.is_u64())
            {
                *v = Value::from(f as i64);
            }
        }
        Value::Array(a) => a.iter_mut().for_each(js_numbers),
        Value::Object(o) => o.values_mut().for_each(js_numbers),
        _ => {}
    }
}

/// One floor of a building as `building_town` takes it.
struct Floor<'a> {
    walls: &'a [[f64; 4]],
    doors: &'a [Door],
    windows: &'a [Door],
    objects: Vec<(Placement, Option<f64>)>,
    rooms: &'a [PlannedRoom],
}

fn plain<'a>(s: &'a Storey, objects: Vec<(Placement, Option<f64>)>) -> Floor<'a> {
    Floor {
        walls: &s.walls,
        doors: &s.doors,
        windows: s.windows.as_deref().unwrap_or(&[]),
        objects,
        rooms: s.rooms.as_deref().unwrap_or(&[]),
    }
}

fn footprint(def: &str) -> [f64; 2] {
    content()
        .object(def)
        .and_then(|o| o.footprint)
        .map_or([1.0, 1.0], |(w, d)| [w, d])
}

fn room_json(r: &PlannedRoom, at: &Rect, lift: f64) -> Value {
    let mut v = serde_json::to_value(r).unwrap_or(Value::Null);
    v["x"] = json!(at.x);
    v["z"] = json!(at.z + lift);
    v["w"] = json!(at.w);
    v["d"] = json!(at.d);
    v
}

/// A building as a town of its own: `lot` turned `facing`, its `floors` (each a list of layouts on that storey's rows),
/// what stands outside, its lot (`ground`) and its flats as plots (each `of` the lot).
#[allow(clippy::too_many_arguments)]
fn building_town(
    lot: Dims,
    facing: u8,
    floors: &[Vec<Floor>],
    outside: &[(Placement, Option<f64>)],
    ground: (&str, [f64; 2], bool, &str),
    flats: &[(&FlatUnit, [f64; 2])],
    who: &[Who],
    shell_at: &[bool],
) -> (Vec<Value>, Value) {
    let turn = turner(0.0, 0.0, lot.width, lot.depth, facing);
    let (w, d) = if facing % 2 == 1 {
        (lot.depth, lot.width)
    } else {
        (lot.width, lot.depth)
    };
    let all: Vec<(&Floor, f64)> = floors
        .iter()
        .enumerate()
        .flat_map(|(k, list)| list.iter().map(move |f| (f, k as f64 * d)))
        .collect();
    let tile_on = |p: [f64; 2], lift: f64| {
        let c = turn.point([p[0] + 0.5, p[1] + 0.5]);
        [c[0].floor(), c[1].floor() + lift]
    };
    let keep = |o: &(Placement, Option<f64>), lift: f64| {
        let mut p = turn.place(&o.0, &footprint, lift);
        if let Some(u) = o.1 {
            p.plot = Some(1.0 + u);
        }
        serde_json::to_value(p).unwrap_or(Value::Null)
    };
    let rooms: Vec<Value> = all
        .iter()
        .flat_map(|(f, lift)| {
            f.rooms.iter().map(|r| {
                room_json(
                    r,
                    &turn.rect(&Rect {
                        x: r.x,
                        z: r.z,
                        w: r.w,
                        d: r.d,
                        look: None,
                    }),
                    *lift,
                )
            })
        })
        .collect();
    let mut plots = vec![
        json!({"name": ground.0, "x": 0, "z": 0, "w": w, "d": d, "public": ground.2, "kind": ground.3, "entry": turn.point(ground.1)}),
    ];
    for (i, (u, entry)) in flats.iter().enumerate() {
        let r = turn.rect(&u.rect);
        let [ix, iz] = turn.point(u.inside);
        plots.push(json!({"name": flat_name(ground.0, i), "x": r.x, "z": r.z, "w": r.w, "d": r.d, "public": false, "kind": "flat", "of": 0, "storey": u.storey, "entry": turn.point(*entry), "door": tile_on(u.door, u.storey * d), "inside": [ix, iz + u.storey * d]}));
    }
    let households: Vec<Value> = who
        .iter()
        .enumerate()
        .flat_map(|(i, w)| {
            (w.is_some() && !shell_at[i]).then(|| {
                if i == 0 {
                    json!({"name": format!("Flat {}", i + 1), "plot": 1 + i, "player": true})
                } else {
                    json!({"name": format!("Flat {}", i + 1), "plot": 1 + i})
                }
            })
        })
        .collect();
    let town = json!({
        "width": w, "depth": d, "storeys": floors.len(),
        "walls": all.iter().flat_map(|(f, lift)| f.walls.iter().map(|x| turn.wall(x, *lift))).collect::<Vec<_>>(),
        "doors": all.iter().flat_map(|(f, lift)| f.doors.iter().map(|x| turn.edge(x, *lift))).collect::<Vec<_>>(),
        "windows": all.iter().flat_map(|(f, lift)| f.windows.iter().map(|x| turn.edge(x, *lift))).collect::<Vec<_>>(),
        "objects": all.iter().flat_map(|(f, lift)| f.objects.iter().map(|o| keep(o, *lift))).chain(outside.iter().map(|o| keep(o, 0.0))).collect::<Vec<_>>(),
        "plots": plots, "households": households, "sims": [],
    });
    (rooms, town)
}

struct Check<'a> {
    rules: &'a Rules,
    problems: &'a mut Vec<String>,
}

impl Check<'_> {
    /// Checks flat `u` of building `label` for `who`; its layout against the same flat furnished for nobody (`bare`).
    fn flat(&mut self, label: &str, u: &FlatUnit, bare: &FlatUnit, who: &Who) {
        let layout = |f: &FlatUnit| {
            json!([
                f.layout.walls,
                f.layout.doors,
                f.layout.windows,
                f.layout.rooms
            ])
        };
        if layout(u) != layout(bare) {
            self.problems.push(format!("{label}: another layout"));
        }
        if matches!(who, Some(Furnishing::Shell)) {
            let stairs = templates().r#gen.as_ref().map(|g| g.stairs.as_str());
            let loose: Vec<&str> = u
                .layout
                .objects
                .iter()
                .filter(|o| {
                    self.rules.is_bed(&o.def)
                        || content().object(&o.def).is_some_and(|d| {
                            d.group.as_deref() == Some("seating")
                                || (d.category.as_deref() == Some("living")
                                    && Some(o.def.as_str()) != stairs)
                        })
                })
                .map(|o| o.def.as_str())
                .collect();
            if !loose.is_empty() {
                let mut seen: Vec<&str> = vec![];
                for d in loose {
                    if !seen.contains(&d) {
                        seen.push(d);
                    }
                }
                self.problems
                    .push(format!("{label}: a shell with {}", seen.join(", ")));
            }
            if !u
                .layout
                .objects
                .iter()
                .any(|o| o.def == "toilet" || o.def == "toiletCompact")
            {
                self.problems
                    .push(format!("{label}: a shell without a toilet"));
            }
            return;
        }
        let objects: Vec<&Placement> = u.layout.objects.iter().collect();
        for p in self.rules.furnishing_problems(&objects, u.bedrooms, who) {
            self.problems.push(format!("{label}: {p}"));
        }
        // Its front door: the hall's tile before it, the flat's behind it.
        let (ix, iz) = (u.inside[0].floor(), u.inside[1].floor());
        let in_flat = |x: f64, z: f64, r: [f64; 4]| {
            x >= r[0] && z >= r[1] && x < r[0] + r[2] && z < r[1] + r[3]
        };
        let rect = [u.rect.x, u.rect.z, u.rect.w, u.rect.d];
        if in_flat(u.door[0], u.door[1], rect) || !in_flat(ix, iz, rect) {
            self.problems.push(format!(
                "{label}: its door at {},{} isn't from the hall",
                num(u.door[0]),
                num(u.door[1])
            ));
        }
        for p in plan_problems(&u.layout.rooms, &u.layout.doors, &|r| {
            in_flat(ix, iz, rect_of(r))
        }) {
            self.problems.push(format!("{label}: {p}"));
        }
        for o in &u.layout.objects {
            let [fw, fd] = footprint(&o.def);
            let (w, d) = if o.rot % 2.0 == 0.0 {
                (fw, fd)
            } else {
                (fd, fw)
            };
            if !in_flat(o.x, o.z, rect) || !in_flat(o.x + w - 1.0, o.z + d - 1.0, rect) {
                self.problems.push(format!(
                    "{label}: the {} at {},{} is out of the flat",
                    o.def,
                    num(o.x),
                    num(o.z)
                ));
            }
        }
    }
}

pub fn main_with(args: &[String]) -> i32 {
    match run(args.to_vec()) {
        Ok(code) => code,
        Err(why) => {
            eprintln!("{why}\n{USAGE}");
            2
        }
    }
}

#[derive(Default)]
struct Stats {
    tried: f64,
    made: f64,
    two: f64,
    basements: f64,
    value: f64,
    seats: f64,
    dining: f64,
    tops: f64,
    rooms: f64,
    backs: f64,
    garden_doors: f64,
}

fn run(mut args: Vec<String>) -> Result<i32, String> {
    let timing = !args.iter().any(|a| a == "--no-timing");
    args.retain(|a| a != "--no-timing");
    if let Some(a) = args.iter().find(|a| a.starts_with("--")) {
        return Err(format!("no flag {a}"));
    }
    let out = args
        .first()
        .cloned()
        .unwrap_or_else(|| "houses.json".into());
    let per_size: u32 = args
        .get(1)
        .map_or(Ok(60), |v| v.parse().map_err(|_| format!("no count {v}")))?;
    let per_flats: u32 = args
        .get(2)
        .map_or(Ok(24), |v| v.parse().map_err(|_| format!("no count {v}")))?;
    let (c, t) = (content(), templates());
    let cfg = t.r#gen.as_ref().ok_or("no housegen.json")?;
    let info = t.info.clone().ok_or("no object infos")?;
    let households: [(&str, Who); 5] = [
        ("empty", None),
        ("couple", residents(1.0, 0.0, 0.0, 0.0, &[])),
        ("friends", residents(0.0, 2.0, 0.0, 0.0, &[])),
        ("family", residents(1.0, 0.0, 2.0, 0.0, &["child", "child"])),
        ("teenager", residents(1.0, 0.0, 1.0, 0.0, &["teen"])),
    ];
    let spec = cfg.residents.as_ref();
    let rules = Rules {
        kids_categories: spec
            .and_then(|r| r.kids_only.categories.clone())
            .unwrap_or_default(),
        kids_groups: spec
            .and_then(|r| r.kids_only.groups.clone())
            .unwrap_or_default(),
        beds: spec
            .map(|r| {
                [&r.beds.couple, &r.beds.single, &r.beds.child]
                    .into_iter()
                    .flatten()
                    .chain(r.beds.bunk.iter().flatten())
                    .cloned()
                    .collect()
            })
            .unwrap_or_default(),
        child_beds: spec.map(|r| r.beds.child.clone()).unwrap_or_default(),
    };
    let mut problems: Vec<String> = vec![];
    let mut towns: Vec<Value> = vec![];
    let mut stats = Stats::default();
    let mut covers: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    let mut kinds: Vec<(String, Kind)> = vec![];
    let classes: Vec<String> = cfg
        .classes
        .entries()
        .map(|(_, c)| c.label.clone())
        .filter(|c| c != "flat")
        .collect();
    let mut prices: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    let object_price = |def: &str| c.object(def).and_then(|o| o.price).unwrap_or(0.0);
    let rates = c.economy.home_price.as_ref();
    let row_label = |label: Option<&str>| {
        cfg.classes
            .entries()
            .any(|(_, k)| k.row == Some(true) && Some(k.label.as_str()) == label)
    };
    let sizes: Vec<(String, Dims)> = t
        .lot_sizes
        .as_ref()
        .map(|r| {
            r.entries()
                .filter(|(k, _)| *k != "farm")
                .map(|(k, d)| (k.to_string(), *d))
                .collect()
        })
        .unwrap_or_default();

    for (size, lot) in &sizes {
        for seed in 1..=per_size {
            stats.tried += 1.0;
            let garden = GARDEN_SIZES[seed as usize % GARDEN_SIZES.len()];
            let name = format!("{size} {} {}", seed * 7919, garden_name(garden));
            let variants: Vec<(&str, &Who, Option<HouseTemplate>)> = households
                .iter()
                .map(|(n, who)| {
                    (
                        *n,
                        who,
                        generate_house(
                            cfg,
                            &info,
                            *lot,
                            t.plot.width,
                            size,
                            (seed * 7919) as f64,
                            c.lamp_tiles,
                            c.window_tiles,
                            who.as_ref(),
                            Some(garden),
                        ),
                    )
                })
                .collect();
            if variants
                .iter()
                .any(|v| v.2.is_none() != variants[0].2.is_none())
            {
                problems.push(format!("{name}: made for some households, not others"));
            }
            for (household, who, v) in &variants {
                let Some(v) = v else { continue };
                if let Some(first) = &variants[0].2 {
                    if layout_of(v) != layout_of(first) {
                        problems.push(format!("{name} ({household}): another layout"));
                    }
                    if v.lot != first.lot {
                        problems.push(format!("{name} ({household}): another lot"));
                    }
                }
                let all: Vec<&Placement> = v
                    .objects
                    .iter()
                    .chain(v.upper.iter().flat_map(|u| &u.objects))
                    .chain(v.basement.iter().flat_map(|u| &u.objects))
                    .collect();
                let rooms = v.rooms.as_deref().unwrap_or(&[]);
                let front = |r: &PlannedRoom| v.doors.first().is_some_and(|d| r.z == d.z);
                for p in rules
                    .furnishing_problems(&all, v.bedrooms, who)
                    .into_iter()
                    .chain(plan_problems(rooms, &v.doors, &front))
                {
                    problems.push(format!("{name} ({household}): {p}"));
                }
            }
            let (household, _, h) = &variants[seed as usize % variants.len()];
            let Some(h) = h else { continue };
            stats.made += 1.0;
            let ground = h.rooms.as_deref().unwrap_or(&[]);
            if ground.is_empty() {
                problems.push(format!("{name}: no rooms planned"));
            }
            let x0 = ground.iter().map(|r| r.x).fold(f64::INFINITY, f64::min);
            let x1 = ground
                .iter()
                .map(|r| r.x + r.w)
                .fold(f64::NEG_INFINITY, f64::max);
            let z0 = ground.iter().map(|r| r.z).fold(f64::INFINITY, f64::min);
            let z1 = ground
                .iter()
                .map(|r| r.z + r.d)
                .fold(f64::NEG_INFINITY, f64::max);
            match &h.lot {
                None => problems.push(format!("{name}: no lot cut to fit the house")),
                Some(l) => {
                    let row = row_label(h.class.as_deref());
                    let cover = ((x1 - x0) * (z1 - z0)) / (l.width * l.depth);
                    let [least, most] = if row { ROW_COVER } else { cover_of(garden) };
                    let off = if row {
                        x0 != 0.0 || x1 != l.width - ROW_GAP
                    } else {
                        x0 < 1.0 || x1 > l.width - 1.0
                    };
                    if off || z1 > l.depth - 4.0 {
                        problems.push(format!(
                            "{name}: the house ({}..{} × ..{}) off its {}×{} lot",
                            num(x0),
                            num(x1),
                            num(z1),
                            num(l.width),
                            num(l.depth)
                        ));
                    }
                    if cover < least || cover > most {
                        problems.push(format!(
                            "{name}: covers {}% of its {}×{} lot",
                            fixed(cover * 100.0, 0),
                            num(l.width),
                            num(l.depth)
                        ));
                    }
                    covers
                        .entry(format!("{size} {}", garden_name(garden)))
                        .or_default()
                        .push(cover);
                }
            }
            let outer: Vec<&Door> = h
                .doors
                .iter()
                .skip(1)
                .filter(|d| {
                    (if d.axis == Axis::X {
                        d.z == z1
                    } else {
                        d.x == x0 || d.x == x1
                    }) && d.z >= z0
                })
                .collect();
            if !outer.is_empty() {
                stats.garden_doors += 1.0;
            }
            if outer.iter().any(|d| d.axis == Axis::X) {
                stats.backs += 1.0;
            }
            match &h.class {
                None => problems.push(format!("{name}: no house class")),
                Some(cls) => {
                    let bare = variants[0].2.as_ref().ok_or("no bare house")?;
                    let d = bare.lot.unwrap_or(*lot);
                    let total = price_of(&object_price, rates, Some(bare), d.width, d.depth).total;
                    for k in [cls.clone(), format!("{cls} {}", garden_name(garden))] {
                        prices.entry(k).or_default().push(total);
                    }
                    prices
                        .entry(format!("empty {}", garden_name(garden)))
                        .or_default()
                        .push(price_of(&object_price, rates, None, d.width, d.depth).total);
                }
            }
            if h.upper.is_some() {
                stats.two += 1.0;
            }
            if h.basement.is_some() {
                stats.basements += 1.0;
            }
            let all: Vec<&Placement> = h
                .objects
                .iter()
                .chain(h.upper.iter().flat_map(|u| &u.objects))
                .chain(h.basement.iter().flat_map(|u| &u.objects))
                .collect();
            stats.value += all.iter().map(|o| object_price(&o.def)).sum::<f64>();
            let seats = all
                .iter()
                .filter(|o| c.object(&o.def).is_some_and(|d| d.seat_at.is_some()))
                .count() as f64;
            stats.seats += seats;
            if seats > 0.0 {
                stats.dining += 1.0;
            }
            stats.tops += all
                .iter()
                .filter(|o| {
                    c.object(&o.def).is_some_and(|d| {
                        d.layer == Some(client_base::content_types_a::Layer::Surface)
                    })
                })
                .count() as f64;
            for r in h
                .rooms
                .iter()
                .flatten()
                .chain(h.upper.iter().flat_map(|u| u.rooms.iter().flatten()))
                .chain(h.basement.iter().flat_map(|u| u.rooms.iter().flatten()))
            {
                let entry = match kinds.iter().position(|k| k.0 == r.kind) {
                    Some(i) => i,
                    None => {
                        kinds.push((r.kind.clone(), (0.0, 0.0, 0.0, 0.0)));
                        kinds.len() - 1
                    }
                };
                let k = &mut kinds[entry].1;
                *k = (
                    k.0 + 1.0,
                    k.1 + r.w * r.d,
                    k.2.max(r.w * r.d),
                    k.3.max(r.w).max(r.d),
                );
                stats.rooms += 1.0;
            }
            // On its own lot, turned to face a street on any side.
            let facing = (seed % 4) as u8;
            let l = h.lot.unwrap_or(*lot);
            // (A house in a row, its wall on its lot's edge, on a town a metre wider all round.)
            let pad = if row_label(h.class.as_deref()) {
                1.0
            } else {
                0.0
            };
            let turn = turner(pad, pad, l.width, l.depth, facing);
            let (w, d) = if facing % 2 == 1 {
                (l.depth + 2.0 * pad, l.width + 2.0 * pad)
            } else {
                (l.width + 2.0 * pad, l.depth + 2.0 * pad)
            };
            let storeys = if h.upper.is_some() { 2.0 } else { 1.0 };
            let floors: [(Option<&Storey>, f64); 3] = [
                (None, 0.0),
                (h.upper.as_ref(), d),
                (h.basement.as_ref(), storeys * d),
            ];
            let ground_floor = Storey {
                walls: h.walls.clone(),
                doors: h.doors.clone(),
                windows: h.windows.clone(),
                objects: h.objects.clone(),
                rooms: h.rooms.clone(),
            };
            let floors: Vec<(&Storey, f64)> = floors
                .into_iter()
                .filter_map(|(s, lift)| {
                    if lift == 0.0 && s.is_none() {
                        Some((&ground_floor, 0.0))
                    } else {
                        s.map(|s| (s, lift))
                    }
                })
                .collect();
            let rooms: Vec<Value> = floors
                .iter()
                .flat_map(|(f, lift)| {
                    f.rooms.iter().flatten().map(|r| {
                        room_json(
                            r,
                            &turn.rect(&Rect {
                                x: r.x,
                                z: r.z,
                                w: r.w,
                                d: r.d,
                                look: None,
                            }),
                            *lift,
                        )
                    })
                })
                .collect();
            let mut town = json!({
                "width": w, "depth": d, "storeys": storeys,
                "walls": floors.iter().flat_map(|(f, lift)| f.walls.iter().map(|x| turn.wall(x, *lift))).collect::<Vec<_>>(),
                "doors": floors.iter().flat_map(|(f, lift)| f.doors.iter().map(|x| turn.edge(x, *lift))).collect::<Vec<_>>(),
                "windows": floors.iter().flat_map(|(f, lift)| f.windows.iter().flatten().map(|x| turn.edge(x, *lift))).collect::<Vec<_>>(),
                "objects": floors.iter().flat_map(|(f, lift)| f.objects.iter().map(|o| turn.place(o, &footprint, *lift))).collect::<Vec<_>>(),
                "plots": [{"name": "Home", "x": pad, "z": pad, "w": w - 2.0 * pad, "d": d - 2.0 * pad, "entry": h.spawns.first().map(|s| turn.point(*s))}],
                "households": [{"name": "Test", "plot": 0, "player": true}],
                "sims": [],
            });
            if h.basement.is_some() {
                town["basement"] = json!(true);
            }
            towns.push(json!({"size": size, "garden": garden_name(garden), "facing": facing, "seed": seed * 7919, "household": household, "name": h.name, "description": h.description, "rooms": rooms, "town": town}));
        }
    }

    // ---- buildings of flats, flats over places, floors above places ----
    let cycle: Vec<&Who> = households
        .iter()
        .map(|h| &h.1)
        .filter(|w| w.is_some())
        .collect();
    let mut flat_prices: Vec<f64> = vec![];
    let mut build_ms: Vec<f64> = vec![];
    let (
        mut buildings,
        mut flats_n,
        mut over,
        mut over_flats,
        mut floors_n,
        mut floor_rooms,
        mut shells,
        mut bays,
    ) = (0, 0, 0, 0, 0, 0, 0, 0);
    let mut checker = Check {
        rules: &rules,
        problems: &mut problems,
    };
    for seed in 1..=per_flats {
        let id = format!(
            "flats:{}:{}:{}{}",
            seed * 104729,
            2 + seed % 2,
            (seed >> 1) % 2,
            if (seed >> 2) % 2 == 1 { ":p" } else { "" }
        );
        let t0 = Instant::now();
        let bare = flats_template(t, &id, &[]);
        build_ms.push(t0.elapsed().as_secs_f64() * 1000.0);
        let Some(bare) = bare else {
            checker.problems.push(format!("{id}: no building"));
            continue;
        };
        // A household in each flat, one a shell now and then.
        let who: Vec<Who> = (0..bare.units.len())
            .map(|i| {
                if seed % 3 == 0 && i == bare.units.len() - 1 {
                    Some(Furnishing::Shell)
                } else {
                    cycle[(seed as usize + i) % cycle.len()].clone()
                }
            })
            .collect();
        let Some(b) = flats_template(t, &id, &who) else {
            continue;
        };
        buildings += 1;
        flats_n += b.units.len();
        shells += who
            .iter()
            .filter(|w| matches!(w, Some(Furnishing::Shell)))
            .count();
        bays += b.bays.len();
        for (i, u) in b.units.iter().enumerate() {
            checker.flat(&format!("{id} flat {}", i + 1), u, &bare.units[i], &who[i]);
        }
        for i in 0..bare.units.len() {
            flat_prices.push(flat_price_of(&object_price, rates, &bare, i).total);
        }
        let letterboxes = b.outside.iter().filter(|o| o.unit.is_some()).count();
        if letterboxes != b.units.len() {
            checker.problems.push(format!(
                "{id}: {letterboxes} letterboxes for {} flats",
                b.units.len()
            ));
        }
        let facing = (seed % 4) as u8;
        let (rooms, town) = flats_town(&b, facing, &who, None);
        towns.push(json!({"kind": "flats", "size": "flats", "facing": facing, "seed": seed * 104729, "household": who.iter().map(|w| if matches!(w, Some(Furnishing::Shell)) { "shell".to_string() } else { residents_key(w.as_ref()) }).collect::<Vec<_>>().join(" "), "name": b.name, "description": b.description,
            "flats": b.units.iter().enumerate().map(|(i, u)| json!({"plot": 1 + i, "need": match the_residents(&who[i]) { Some(r) => sleepers(r, u.bedrooms), None => 0.0 }})).collect::<Vec<_>>(), "rooms": rooms, "town": town}));
    }
    // Flats over the places that may have them, two and three storeys.
    for place in [
        "shopSmall",
        "shopGoods",
        "cafeSmall",
        "restaurant",
        "boutique",
        "villageShop",
        "farmShop",
    ] {
        for storeys in [2.0, 3.0] {
            for seed in 1..=2u32 {
                let id = over_id(place, seed as f64 * 7919.0 + storeys, storeys);
                let Some(bare) = flats_template(t, &id, &[]) else {
                    if place != "restaurant" {
                        checker.problems.push(format!("{id}: no flats over it"));
                    }
                    continue;
                };
                let who: Vec<Who> = (0..bare.units.len())
                    .map(|i| cycle[(seed as usize + i + storeys as usize) % cycle.len()].clone())
                    .collect();
                let Some(b) = flats_template(t, &id, &who) else {
                    continue;
                };
                over += 1;
                over_flats += b.units.len();
                for (i, u) in b.units.iter().enumerate() {
                    checker.flat(&format!("{id} flat {}", i + 1), u, &bare.units[i], &who[i]);
                }
                let facing = ((seed as f64 + storeys) % 4.0) as u8;
                let (rooms, town) = flats_town(
                    &b,
                    facing,
                    &who,
                    b.ground
                        .as_ref()
                        .map(|g| (g.name.as_str(), g.entry.unwrap_or([b.lot.width / 2.0, 1.5]))),
                );
                let ground = b.ground.as_ref().ok_or("no ground")?;
                towns.push(json!({"kind": "flats", "ground": "place", "size": place, "facing": facing, "seed": seed as f64 * 7919.0 + storeys, "household": who.iter().map(|w| residents_key(w.as_ref())).collect::<Vec<_>>().join(" "), "name": ground.name, "description": b.description,
                    "flats": b.units.iter().enumerate().map(|(i, u)| json!({"plot": 1 + i, "need": the_residents(&who[i]).map_or(0.0, |r| sleepers(r, u.bedrooms))})).collect::<Vec<_>>(), "rooms": rooms, "town": town}));
            }
        }
    }
    // Real storeys above the places that may have them.
    const FLOORS: [(&str, &str); 14] = [
        ("officeSuite", "office"),
        ("bank", "office"),
        ("newspaper", "office"),
        ("solicitors", "office"),
        ("police", "office"),
        ("medical", "office"),
        ("works", "office"),
        ("armyReserve", "office"),
        ("fireStation", "workshop"),
        ("garage", "workshop"),
        ("workshopUnit", "workshop"),
        ("studios", "workshop"),
        ("builders", "workshop"),
        ("parishHall", "hall"),
    ];
    for (place, use_) in FLOORS {
        for storeys in [2.0, 3.0] {
            let id = floors_id(place, 7919.0 + storeys, storeys, use_);
            let Some(b) = place_floors(t, &id) else {
                if storeys == 2.0 || use_ == "office" {
                    checker.problems.push(format!("{id}: no floors above it"));
                }
                continue;
            };
            floors_n += 1;
            floor_rooms += b.floors.iter().map(|f| f.rooms.len()).sum::<usize>();
            let g = &b.ground;
            let lot = g.lot.unwrap_or(t.plot);
            let ground_floor = Storey {
                walls: g.walls.clone().unwrap_or_default(),
                doors: g.doors.clone().unwrap_or_default(),
                windows: g.windows.clone(),
                objects: vec![],
                rooms: None,
            };
            let mut floors: Vec<Vec<Floor>> = vec![vec![plain(
                &ground_floor,
                g.objects.iter().map(|o| (o.clone(), None)).collect(),
            )]];
            for f in &b.floors {
                floors.push(vec![Floor {
                    walls: &f.walls,
                    doors: &f.doors,
                    windows: &f.windows,
                    objects: f.objects.iter().map(|o| (o.clone(), None)).collect(),
                    rooms: &f.rooms,
                }]);
            }
            let facing = (storeys as u32 % 4) as u8;
            let entry = g.entry.unwrap_or([lot.width / 2.0, 1.5]);
            let (rooms, town) = building_town(
                lot,
                facing,
                &floors,
                &[],
                (&g.name, entry, true, "shop"),
                &[],
                &[],
                &[],
            );
            towns.push(json!({"kind": "place", "ground": "place", "size": place, "facing": facing, "seed": 7919.0 + storeys, "household": use_, "name": g.name, "description": format!("{} with {} real storey{} above it", g.name, num(storeys - 1.0), if storeys > 2.0 { "s" } else { "" }), "rooms": rooms, "town": town}));
        }
    }
    let problems = &mut *checker.problems;
    build_ms.sort_by(f64::total_cmp);
    let at_share = |q: f64| {
        build_ms
            .get(
                ((q * build_ms.len() as f64).floor() as usize)
                    .min(build_ms.len().saturating_sub(1)),
            )
            .copied()
            .unwrap_or(0.0)
    };
    println!(
        "{buildings} buildings of flats ({flats_n} flats, {shells} shells, {bays} bays), {over} places with {over_flats} flats over them, {floors_n} places with {floor_rooms} rooms on storeys above"
    );
    println!(
        "  buildings of flats made at {} a second (median; 90%: {}, slowest {}), {} made at {} a second overall",
        fixed(1000.0 / at_share(0.5).max(1e-9), 0),
        fixed(1000.0 / at_share(0.9).max(1e-9), 0),
        fixed(1000.0 / at_share(1.0).max(1e-9), 0),
        build_ms.len(),
        fixed(
            build_ms.len() as f64 * 1000.0 / build_ms.iter().sum::<f64>().max(1e-9),
            0
        )
    );
    if timing && 1000.0 / at_share(0.5).max(1e-9) < 1000.0 / 15.0 {
        problems.push(format!(
            "buildings of flats are made at {} a second (median), under 67",
            fixed(1000.0 / at_share(0.5).max(1e-9), 0)
        ));
    }
    if !flat_prices.is_empty() {
        prices.insert("flat".into(), flat_prices);
    }
    if stats.made < stats.tried * 0.9 {
        problems.push(format!(
            "only {} of {} houses made",
            num(stats.made),
            num(stats.tried)
        ));
    }
    towns.iter_mut().for_each(js_numbers);
    std::fs::write(
        &out,
        serde_json::to_string(&towns).map_err(|e| e.to_string())?,
    )
    .map_err(|e| format!("{out}: {e}"))?;
    println!(
        "{} of {} houses made ({} with two storeys, {} with a basement) → {out}",
        num(stats.made),
        num(stats.tried),
        num(stats.two),
        num(stats.basements)
    );
    let per = |n: f64| fixed(n / stats.made.max(1.0), 1);
    println!(
        "  per house: ${} of things, {} chairs at tables ({} houses with some), {} things on tops",
        per(stats.value),
        per(stats.seats),
        num(stats.dining),
        per(stats.tops)
    );
    println!(
        "  {} houses with a garden door ({} in the back wall, the others in a side wall)",
        num(stats.garden_doors),
        num(stats.backs)
    );
    println!(
        "  {} rooms per house; by kind (count, mean and largest floor, longest side):",
        per(stats.rooms)
    );
    let mut by_count: Vec<&(String, Kind)> = kinds.iter().collect();
    by_count.sort_by(|a, b| b.1.0.total_cmp(&a.1.0));
    for (k, v) in by_count {
        println!(
            "    {k}: {}, {} m², up to {} m², {} m long",
            num(v.0),
            fixed(v.1 / v.0, 1),
            num(v.2),
            num(v.3)
        );
    }
    println!("  share of the lot a house covers (least, mean, most), by house and garden size:");
    for (k, v) in &covers {
        let (lo, hi) = v
            .iter()
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), x| {
                (a.min(*x), b.max(*x))
            });
        println!(
            "    {k}: {}",
            [lo, mean(v), hi]
                .iter()
                .map(|c| format!("{}%", fixed(c * 100.0, 0)))
                .collect::<Vec<_>>()
                .join(", ")
        );
    }
    println!("  prices (least / mean / most, and how many), by house class and garden size:");
    for cls in &classes {
        let Some(p) = prices.get(cls) else { continue };
        println!("    {cls}: {}", priced(p));
        for g in GARDEN_SIZES {
            if let Some(p) = prices.get(&format!("{cls} {}", garden_name(g))) {
                println!("      {}: {}", garden_name(g), priced(p));
            }
        }
    }
    println!(
        "  an empty lot (a house's lot, the house cleared away): {}",
        GARDEN_SIZES
            .iter()
            .filter_map(|g| prices
                .get(&format!("empty {}", garden_name(*g)))
                .map(|p| format!("{} {}", garden_name(*g), priced(p))))
            .collect::<Vec<_>>()
            .join(", ")
    );
    // The bigger the class, the dearer: a bungalow and a town house are much the same, so they may swap a little.
    let means: Vec<(&String, f64)> = classes
        .iter()
        .filter_map(|c| prices.get(c).map(|p| (c, mean(p))))
        .collect();
    for (i, (a, pa)) in means.iter().enumerate() {
        for (b, pb) in &means[i + 1..] {
            let near = *a == "bungalow" && *b == "town house";
            if if near { *pb < pa * 0.85 } else { pb <= pa } {
                problems.push(format!(
                    "a {b} costs ${} on average, a {a} ${}: the bigger, the dearer",
                    locale(pb.round()),
                    locale(pa.round())
                ));
            }
        }
    }
    // Flats are the cheapest homes.
    if let Some(p) = prices.get("flat") {
        let flat = mean(p);
        println!("    flat: {}", priced(p));
        for (c, p) in &means {
            if *p <= flat {
                problems.push(format!(
                    "a {c} costs {} on average, a flat {}: flats are the cheapest homes",
                    locale(p.round()),
                    locale(flat.round())
                ));
            }
        }
    }
    for t in towns.iter().take(8) {
        println!(
            "  {}: {} — {}",
            t["size"].as_str().unwrap_or(""),
            t["name"].as_str().unwrap_or(""),
            t["description"].as_str().unwrap_or("")
        );
    }
    if !problems.is_empty() {
        println!("{} problems:", problems.len());
        for p in problems.iter().take(60) {
            println!("  {p}");
        }
        return Ok(1);
    }
    Ok(0)
}

/// A building of flats (or the flats over a place, `ground`) as a town of its own.
fn flats_town(
    b: &FlatsTemplate,
    facing: u8,
    who: &[Who],
    over: Option<(&str, [f64; 2])>,
) -> (Vec<Value>, Value) {
    let shell_at: Vec<bool> = who
        .iter()
        .map(|w| matches!(w, Some(Furnishing::Shell)))
        .collect();
    let flats: Vec<(&FlatUnit, [f64; 2])> = b.units.iter().map(|u| (u, b.entry)).collect();
    let outside: Vec<(Placement, Option<f64>)> =
        b.outside.iter().map(|o| (o.p.clone(), o.unit)).collect();
    let mut floors: Vec<Vec<Floor>> = vec![];
    // (Each storey: the building's shell, then the layouts of the flats on it.)
    let ground_floor = b.ground.as_ref().map(|g| Storey {
        walls: g.walls.clone().unwrap_or_default(),
        doors: g.doors.clone().unwrap_or_default(),
        windows: g.windows.clone(),
        objects: vec![],
        rooms: None,
    });
    for (k, s) in b.shell.iter().enumerate() {
        let mut list: Vec<Floor> = vec![];
        if k == 0
            && let (Some(g), Some(gf)) = (&b.ground, &ground_floor)
        {
            list.push(plain(
                gf,
                g.objects.iter().map(|o| (o.clone(), None)).collect(),
            ));
        }
        list.push(Floor {
            walls: &s.walls,
            doors: &s.doors,
            windows: &s.windows,
            objects: s.objects.iter().map(|o| (o.clone(), None)).collect(),
            rooms: &s.rooms,
        });
        for u in b.units.iter().filter(|u| u.storey == k as f64) {
            let l = &u.layout;
            list.push(Floor {
                walls: &l.walls,
                doors: &l.doors,
                windows: &l.windows,
                objects: l.objects.iter().map(|o| (o.clone(), None)).collect(),
                rooms: &l.rooms,
            });
        }
        floors.push(list);
    }
    let ground = match over {
        Some((name, entry)) => (name, entry, true, "shop"),
        None => (b.name.as_str(), b.entry, false, "flats"),
    };
    building_town(
        b.lot, facing, &floors, &outside, ground, &flats, who, &shell_at,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_written_as_the_browser_writes_them() {
        assert_eq!(locale(1234567.0), "1,234,567");
        assert_eq!(locale(999.0), "999");
    }

    #[test]
    fn a_few_houses_and_flats_are_made_and_written() {
        let out = std::env::temp_dir().join("house-sample-test.json");
        let args: Vec<String> = [out.to_str().unwrap(), "2", "2", "--no-timing"]
            .map(String::from)
            .to_vec();
        let code = run(args).unwrap();
        let file: Value = serde_json::from_str(&std::fs::read_to_string(&out).unwrap()).unwrap();
        assert!(file.as_array().unwrap().len() > 6);
        assert!(code == 0 || code == 1);
    }
}
