//! Neighbourhood generation and assembly. A town's lots go down along its roads
//! (`LotPlacer`), each with a house layout (generated: `house_template`) or a public place, turned to face its road
//! (`turner`); `layout_town` stamps every lot onto the town and `assemble_town` writes the simulation's town file.
//!
//! Whole worlds are `macro_`'s (`land_draft`, `lay_on`, `generate_from_spec`, `join_up`, `settle_roads`). The town
//! file is built as a `serde_json::Value`, so its keys are sorted: the same JSON, read by keys.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use serde_json::{Value, json};

use client_base::content_index::Content;
use client_base::household_types::HouseholdDraft;
use client_base::js;
use client_base::noise::mulberry32;
use client_base::pmath;
use client_base::protocol_build::Axis as EdgeAxis;
use client_base::protocol_town::{
    LotLook, PavedKind, PavedPiece, PlotKind, RoadKind, RoadPlan, TownArea, WorldLook, WorldSize,
};
use client_base::protocol_world::PorchInfo;

pub use crate::centre::{Ground, MARGIN};
use crate::flats::{
    FlatsTemplate, PlaceFloors, flat_name, flats_in_id, flats_template, place_floors,
};
pub use crate::flats::{Turner, turner};
use crate::floorings::{LaidFloor, PATH_LOOKS, floor_picker, laid_floors, path_looks};
use crate::footprints::rect_poly;
use crate::garden_fences::{
    Blocker, FenceInput, FencePlot, TownFence, edge_key, fence_runs, hash, town_fences,
};
use crate::housegen::{Edge, crown_clear, generate_house, unit_edges};
use crate::housegen_types::{Furnishing, GardenSize, weighted};
use crate::household::{SimBond, household_bonds, household_spawns, residents_of};
use crate::land::encode_land;
use crate::land_masks::rle;
use crate::parking::{DriveLine, clear_of};
use crate::people::{default_residents_most, neighbour_bonds};
use crate::price::{flat_price, home_price};
use crate::roads::{
    Pt, RoadIndex, inside, left_of, lengths, nearest, point_at, road_exits, tangent, walker_blocked,
};
use crate::town_rides::{RideLot, place_rides, rides_for};
pub use crate::town_types::*;
use crate::wealth::{Member, household_funds, savings_of};
use crate::world::{SizeSpec, WorldSpec};

mod assemble;
mod car_garage;
mod drives;
mod farmstead;
mod layout;
mod lots;
mod open_fields;
mod porch_fences;
#[cfg(test)]
mod tests;

use assemble::*;
pub use assemble::{
    AssembleOptions, assemble_town, flats_id_of, homes_on, plot_kind_of, world_look,
};
pub use car_garage::{
    Box4, CAR_PAINTS, FAMILY_CAR_SIZES, ParkedCar, garage_at, garage_for, house_car,
};
use drives::*;
pub use drives::{
    DRIVE_REACH, DRIVE_SQUARE, DRIVEWAY_MIN_WIDTH, DriveMeet, HouseDrive, drive_meets, drives_out,
    driveway, driveways, house_drive, lot_paving, reaches_road, segment_way, vacant_slots,
};
use farmstead::*;
pub use layout::{LaidCar, LaidDrive, LaidFlat, LaidGarage, LaidPlot, TownLayout, layout_town};
pub use lots::{
    At, BIG_COURTS, COURTS, EMPTY_LOT, LotPlacer, frontage_of, fronting, house_unit, lot_at,
    wanted_lots, with_lot,
};
use open_fields::*;
use porch_fences::*;
pub use porch_fences::{drop_crowded_trees, front_porch, front_porch_posts, line_meets};

/// A stream of numbers 0..1.
pub type Rand<'a> = dyn FnMut() -> f64 + 'a;

/// Grass between a road's sidewalk and the lots along it (m).
const VERGE: f64 = 0.5;

/// A thing's footprint as the content has it (`[1, 1]` if it has none).
pub fn footprint_in(content: &Content) -> impl Fn(&str) -> [f64; 2] + '_ {
    |def| {
        content
            .object(def)
            .and_then(|o| o.footprint)
            .map_or([1.0, 1.0], |(w, d)| [w, d])
    }
}

fn rect(x: f64, z: f64, w: f64, d: f64) -> Rect {
    Rect {
        x,
        z,
        w,
        d,
        look: None,
    }
}

fn lot_size(name: &str) -> Option<LotSize> {
    Some(match name {
        "small" => LotSize::Small,
        "medium" => LotSize::Medium,
        "large" => LotSize::Large,
        "farm" => LotSize::Farm,
        "terrace" => LotSize::Terrace,
        _ => return None,
    })
}

fn garden_size(name: &str) -> Option<GardenSize> {
    Some(match name {
        "tight" => GardenSize::Tight,
        "snug" => GardenSize::Snug,
        "roomy" => GardenSize::Roomy,
        "big" => GardenSize::Big,
        _ => return None,
    })
}

// ---- house layouts ----

/// A generated house's id: its size, seed and garden (the same id always gives the same house and lot).
pub fn generated_id(size: LotSize, seed: f64, garden: Option<GardenSize>) -> String {
    let g = garden.map_or(String::new(), |g| {
        format!(":{}", crate::housegen::garden_name(g))
    });
    format!("gen:{}:{}{g}", size.name(), js::to_uint32(seed))
}

/// A shuffled copy (Fisher-Yates), its order drawn from `rand`.
pub fn shuffled<T: Clone>(list: &[T], rand: &mut Rand) -> Vec<T> {
    let mut out = list.to_vec();
    for i in (1..out.len()).rev() {
        let j = (rand() * (i + 1) as f64).floor() as usize;
        out.swap(i, j);
    }
    out
}

/// A house layout by id; a generated one furnished for `residents` (None: nobody lives there; `Shell`: a shell). The
/// generated ones are kept on the templates (`Templates.flats`).
pub fn house_template(
    t: &Templates,
    id: &str,
    residents: Option<&Furnishing>,
) -> Option<Arc<HouseTemplate>> {
    if let Some(rest) = id.strip_prefix("gen:") {
        let key = format!("{id}#{}", crate::housegen_types::residents_key(residents));
        return t.flats.kept_house(key, || {
            let parts: Vec<&str> = rest.split(':').collect();
            let size = parts.first().copied().unwrap_or("");
            let (Some(cfg), Some(info)) = (t.r#gen.as_ref(), t.info.as_ref()) else {
                return None;
            };
            generate_house(
                cfg,
                info,
                lot_dims(t, lot_size(size)),
                t.plot.width,
                size,
                parts.get(1).map_or(f64::NAN, |s| js::to_number(s)),
                t.lamp_tiles.unwrap_or(10.0),
                t.window_tiles.unwrap_or(6.0),
                residents,
                parts.get(2).and_then(|g| garden_size(g)),
            )
            .map(Arc::new)
        });
    }
    t.houses.iter().find(|h| h.id == id).cloned().map(Arc::new)
}

/// The generated houses among `ids` as nobody lives in them yet.
pub fn generated_houses<'a>(
    t: &Templates,
    ids: impl IntoIterator<Item = &'a str>,
) -> Vec<(String, Option<Arc<HouseTemplate>>)> {
    let mut seen = HashSet::new();
    ids.into_iter()
        .filter(|id| id.starts_with("gen:") && seen.insert(*id))
        .map(|id| (id.to_string(), house_template(t, id, None)))
        .collect()
}

/// Plot `s`'s coordinates onto the town (see `turner`).
pub fn turn_onto(t: &Templates, s: &PlotSlot) -> Turner {
    let Dims { width, depth } = slot_dims(t, s);
    turner(s.x, s.z, width, depth, s.facing as u8)
}

/// Farm lots: fields this wide beside the farmhouse's own lot, the farmyard this deep behind it.
const FARM_FIELDS: f64 = 18.0;
const FARM_YARD: f64 = 16.0;

/// One storey of a layout as `on_lot` moves it.
fn moved_storey(f: &Storey, dx: f64, keep: &dyn Fn(&Placement) -> bool) -> Storey {
    Storey {
        walls: f
            .walls
            .iter()
            .map(|w| [w[0] + dx, w[1], w[2] + dx, w[3]])
            .collect(),
        doors: f
            .doors
            .iter()
            .map(|d| Door {
                x: d.x + dx,
                ..d.clone()
            })
            .collect(),
        windows: f.windows.as_ref().map(|ws| {
            ws.iter()
                .map(|d| Door {
                    x: d.x + dx,
                    ..d.clone()
                })
                .collect()
        }),
        objects: f
            .objects
            .iter()
            .map(|o| Placement {
                x: o.x + dx,
                ..o.clone()
            })
            .filter(|o| keep(o))
            .collect(),
        rooms: f.rooms.as_ref().map(|rs| {
            rs.iter()
                .map(|r| PlannedRoom {
                    x: r.x + dx,
                    ..r.clone()
                })
                .collect()
        }),
    }
}

/// A layout moved onto plot `s`'s lot: centred across it, front kept at the street (a farmhouse stands at its west
/// end, its fields beside it). Things that would end up off the lot are left out.
pub fn on_lot(
    t: &Templates,
    h: &Arc<HouseTemplate>,
    s: &impl SlotSize,
    footprint: &dyn Fn(&str) -> [f64; 2],
) -> Arc<HouseTemplate> {
    let Dims { width, depth } = slot_dims(t, s);
    let frame = h.lot.unwrap_or(t.plot);
    // A fixed layout's farmhouse stands where it would on a large lot.
    let dx = if s.lot() != Some(LotSize::Farm) {
        ((width - frame.width) / 2.0).floor()
    } else if h.lot.is_some() {
        0.0
    } else {
        ((lot_dims(t, Some(LotSize::Large)).width - t.plot.width) / 2.0).floor()
    };
    if dx == 0.0 && depth >= frame.depth {
        return h.clone();
    }
    let keep = |o: &Placement| {
        let [fw, fd] = footprint(&o.def);
        let (w, d) = if o.rot % 2.0 == 0.0 {
            (fw, fd)
        } else {
            (fd, fw)
        };
        o.x >= 0.0 && o.z >= 0.0 && o.x + w <= width && o.z + d <= depth
    };
    let ground = moved_storey(
        &Storey {
            walls: h.walls.clone(),
            doors: h.doors.clone(),
            windows: h.windows.clone(),
            objects: h.objects.clone(),
            rooms: h.rooms.clone(),
        },
        dx,
        &keep,
    );
    Arc::new(HouseTemplate {
        walls: ground.walls,
        doors: ground.doors,
        windows: ground.windows,
        objects: ground.objects,
        rooms: ground.rooms,
        spawns: h.spawns.iter().map(|[x, z]| [x + dx, *z]).collect(),
        upper: h.upper.as_ref().map(|f| moved_storey(f, dx, &keep)),
        basement: h.basement.as_ref().map(|f| moved_storey(f, dx, &keep)),
        ..(**h).clone()
    })
}

/// A public place moved onto plot `s`'s lot like a house layout (`on_lot`): centred across it, front kept at the
/// street, its storey above with it.
pub fn place_on_lot(t: &Templates, p: &PublicTemplate, s: &impl SlotSize) -> PublicTemplate {
    let dx = ((slot_dims(t, s).width - p.lot.unwrap_or(t.plot).width) / 2.0).floor();
    if dx == 0.0 {
        return p.clone();
    }
    let door = |d: &Door| Door {
        x: d.x + dx,
        ..d.clone()
    };
    let wall = |w: &Wall| [w[0] + dx, w[1], w[2] + dx, w[3]];
    let thing = |o: &Placement| Placement {
        x: o.x + dx,
        ..o.clone()
    };
    PublicTemplate {
        walls: p.walls.as_ref().map(|ws| ws.iter().map(wall).collect()),
        doors: p.doors.as_ref().map(|ds| ds.iter().map(door).collect()),
        windows: p.windows.as_ref().map(|ds| ds.iter().map(door).collect()),
        objects: p.objects.iter().map(thing).collect(),
        paths: p.paths.as_ref().map(|rs| {
            rs.iter()
                .map(|r| Rect {
                    x: r.x + dx,
                    ..r.clone()
                })
                .collect()
        }),
        entry: p.entry.map(|[x, z]| [x + dx, z]),
        upper: p.upper.as_ref().map(|u| PublicUpper {
            walls: u.walls.iter().map(wall).collect(),
            doors: u.doors.iter().map(door).collect(),
            windows: u.windows.as_ref().map(|ds| ds.iter().map(door).collect()),
            objects: u.objects.iter().map(thing).collect(),
        }),
        ..p.clone()
    }
}

fn min_max(v: impl Iterator<Item = f64>) -> (f64, f64) {
    v.fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), x| {
        (lo.min(x), hi.max(x))
    })
}

fn wall_xs(walls: &[Wall]) -> (f64, f64) {
    min_max(walls.iter().flat_map(|w| [w[0], w[2]]))
}

fn wall_zs(walls: &[Wall]) -> (f64, f64) {
    min_max(walls.iter().flat_map(|w| [w[1], w[3]]))
}

/// Whether a layout's house fits on a lot of `size` (with a metre to spare around its walls).
pub fn fits_lot(t: &Templates, h: &HouseTemplate, size: LotSize) -> bool {
    let Dims { width, depth } = lot_dims(t, Some(house_lot(Some(size))));
    let dx = ((width - t.plot.width) / 2.0).floor();
    let (x0, x1) = wall_xs(&h.walls);
    let (_, z1) = wall_zs(&h.walls);
    x0 + dx >= 1.0 && x1 + dx <= width - 1.0 && z1 <= depth - 1.0
}

/// A house for a new lot (`house_for`): its template, its lot's own width and depth and its garden.
#[derive(Clone, Debug, PartialEq)]
pub struct HouseFor {
    pub template: String,
    pub w: Option<f64>,
    pub d: Option<f64>,
    pub garden: Option<GardenSize>,
}

/// A house for a new lot of `size` with a `garden` round it, and the lot's own width and depth: a generated house on
/// a lot cut to fit it, else a fixed layout that fits.
pub fn house_for(t: &Templates, size: LotSize, garden: GardenSize, rand: &mut Rand) -> HouseFor {
    if t.r#gen.is_some() {
        let id = generated_id(
            house_lot(Some(size)),
            js::to_uint32(rand() * 2f64.powi(31)) as f64,
            Some(garden),
        );
        if let Some(h) = house_template(t, &id, None) {
            let (w, d) = lot_of(&h, size);
            return HouseFor {
                template: id,
                w,
                d,
                garden: Some(garden),
            };
        }
    }
    let fitting: Vec<&HouseTemplate> = t.houses.iter().filter(|h| fits_lot(t, h, size)).collect();
    let list: Vec<&HouseTemplate> = if fitting.is_empty() {
        t.houses.iter().collect()
    } else {
        fitting
    };
    HouseFor {
        template: list[(rand() * list.len() as f64).floor() as usize]
            .id
            .clone(),
        w: None,
        d: None,
        garden: None,
    }
}

/// A generated house's lot (a farm's: its fields beside it, its farmyard behind).
fn lot_of(h: &HouseTemplate, size: LotSize) -> (Option<f64>, Option<f64>) {
    match h.lot {
        None => (None, None),
        Some(l) if size == LotSize::Farm => {
            (Some(l.width + FARM_FIELDS), Some(l.depth + FARM_YARD))
        }
        Some(l) => (Some(l.width), Some(l.depth)),
    }
}

/// The draft with the lot of `slot` cut for a `garden` of another size round its house (the same house), its front
/// kept where it was; unchanged when that lot doesn't fit there.
pub fn with_garden(
    t: &Templates,
    town: &NeighbourhoodDraft,
    slot: usize,
    garden: GardenSize,
) -> NeighbourhoodDraft {
    let Some(old) = town.slots.get(slot) else {
        return town.clone();
    };
    if old.garden == Some(garden) || !old.template.starts_with("gen:") {
        return town.clone();
    }
    let parts: Vec<&str> = old.template.split(':').collect();
    let Some(size) = parts.get(1).and_then(|s| lot_size(s)) else {
        return town.clone();
    };
    let template = generated_id(
        size,
        js::to_number(parts.get(2).copied().unwrap_or("")),
        Some(garden),
    );
    let Some(h) = house_template(t, &template, None) else {
        return town.clone();
    };
    let was = plot_rect(t, old);
    let (w, d) = lot_of(&h, old.lot.unwrap_or(LotSize::Medium));
    let cut = PlotSlot {
        w: w.or(old.w),
        d: d.or(old.d),
        ..old.clone()
    };
    let now = plot_rect(t, &cut);
    // The front stays on the street, its middle where it was cut round (`anchor`).
    let front = [was.z, was.x, was.z + was.d, was.x + was.w][old.facing as usize];
    let anchor = old.anchor.unwrap_or(if (old.facing as u8) % 2 == 1 {
        was.z + was.d / 2.0
    } else {
        was.x + was.w / 2.0
    });
    let at = fronting(old.facing, front, anchor, now.w, now.d);
    let mut ground = Ground::new(
        town.width as usize,
        town.depth as usize,
        &town.roads,
        &town.greens,
    );
    for s in &town.slots {
        if s.index as usize != slot {
            ground.take(&plot_rect(t, s), 0.0);
        }
    }
    // (Nor onto a town centre's square.)
    for q in town
        .open
        .as_ref()
        .and_then(|o| o.squares.as_ref())
        .into_iter()
        .flatten()
    {
        ground.take(&bounds_of(q), 0.0);
    }
    if !ground.free(&at, 1.0, false) {
        return town.clone();
    }
    let mut out = town.clone();
    out.slots[slot] = PlotSlot {
        x: at.x,
        z: at.z,
        template,
        garden: Some(garden),
        ..cut
    };
    out
}

/// Which way a lot on the side of a road that `n` points to faces (towards the road).
pub fn facing_from([nx, nz]: Pt) -> Facing {
    if nz.abs() >= nx.abs() {
        if nz > 0.0 {
            Facing::North
        } else {
            Facing::South
        }
    } else if nx > 0.0 {
        Facing::West
    } else {
        Facing::East
    }
}

fn value_of<T: serde::de::DeserializeOwned>(v: Value) -> T {
    serde_json::from_value(v).expect("a town file part")
}

/// What the town tests share: the shipped content and templates, the palettes, the goldens and their generated
/// worlds, and the hashes they pin.
#[cfg(test)]
pub(crate) mod fixtures {
    use super::*;
    use crate::household::Palettes;
    use crate::land::decode_land;
    use crate::open_draft::OpenWorldDraft;
    use client_base::testing;
    use serde_json::Value;
    use std::collections::BTreeMap;
    use std::sync::OnceLock;

    pub(crate) use crate::housegen::tests::{content, fnv};

    /// Keys sorted, `None` left out: the form the goldens hash. As `JSON.stringify` writes an object,
    /// its keys that are array indices come first, in number order.
    pub(crate) fn canon<T: serde::Serialize>(v: &T) -> String {
        let mut out = String::new();
        write_canon(&serde_json::to_value(v).unwrap(), &mut out);
        out
    }

    fn write_canon(v: &Value, out: &mut String) {
        match v {
            Value::Array(list) => {
                out.push('[');
                for (i, x) in list.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    write_canon(x, out);
                }
                out.push(']');
            }
            Value::Object(map) => {
                let index = |k: &str| {
                    k.parse::<u32>()
                        .ok()
                        .filter(|n| n.to_string() == k && *n != u32::MAX)
                };
                let mut keys: Vec<&String> = map.keys().collect();
                keys.sort_by(|a, b| match (index(a), index(b)) {
                    (Some(x), Some(y)) => x.cmp(&y),
                    (Some(_), None) => std::cmp::Ordering::Less,
                    (None, Some(_)) => std::cmp::Ordering::Greater,
                    (None, None) => a.cmp(b),
                });
                out.push('{');
                for (i, k) in keys.into_iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    out.push_str(&serde_json::to_string(k).unwrap());
                    out.push(':');
                    write_canon(&map[k], out);
                }
                out.push('}');
            }
            other => out.push_str(&js::stringify(other)),
        }
    }

    /// The shipped templates, made once (their houses kept as the game keeps them).
    pub(crate) fn templates() -> &'static Templates {
        static T: OnceLock<Templates> = OnceLock::new();
        T.get_or_init(crate::housegen::tests::templates)
    }

    /// The base manifest's palettes (`AssetRegistry.load(manifest, [])`).
    pub(crate) fn palettes() -> &'static Palettes {
        static P: OnceLock<Palettes> = OnceLock::new();
        P.get_or_init(|| {
            let m: Value =
                serde_json::from_str(&testing::public_file("assets/manifest.json")).unwrap();
            let one = |k: &str| -> Vec<String> {
                m["entries"][k]["colors"]
                    .as_array()
                    .map_or(vec!["#CCCCCC".into()], |a| {
                        a.iter().map(|c| c.as_str().unwrap().to_string()).collect()
                    })
            };
            Palettes {
                skin: one("palette.skin"),
                hair: one("palette.hair"),
                eyes: one("palette.eyes"),
                outfit: one("palette.outfit"),
            }
        })
    }

    pub(crate) fn goldens() -> &'static Value {
        crate::bless::file("town.json", include_str!("../goldens/town.json"))
    }

    fn drafts() -> &'static Value {
        crate::bless::file(
            "town_drafts.json",
            include_str!("../goldens/town_drafts.json"),
        )
    }

    fn of<T: serde::de::DeserializeOwned>(v: &Value) -> T {
        serde_json::from_value(v.clone()).unwrap()
    }
    fn opt<T: serde::de::DeserializeOwned>(v: &Value) -> Option<T> {
        (!v.is_null()).then(|| of(v))
    }

    /// One of the goldens' generated worlds (`hamlet`, `village`, or a classic `kind seed`), as its draft.
    pub(crate) fn draft(name: &str) -> NeighbourhoodDraft {
        let v = &drafts()[name];
        let o = &v["open"];
        let open = (!o.is_null()).then(|| OpenWorldDraft {
            areas: of(&o["areas"]),
            zones: of(&o["zones"]),
            water: of(&o["water"]),
            pads: o["pads"].as_object().map_or(BTreeMap::new(), |m| {
                m.iter()
                    .map(|(k, v)| (k.parse().unwrap(), v.as_f64().unwrap()))
                    .collect()
            }),
            parking: opt(&o["parking"]).unwrap_or_default(),
            car_parks: opt(&o["carParks"]),
            places: opt(&o["places"]),
            centre: opt(&o["centre"]),
            high_streets: opt(&o["highStreets"]),
            squares: opt(&o["squares"]),
            relief: opt(&o["relief"]),
            heights: None,
            land: (!o["land"].is_null()).then(|| decode_land(&of(&o["land"]))),
            plan: opt(&o["plan"]),
            site: opt(&o["site"]),
            gentle: None,
            uses: opt(&o["uses"]),
        });
        NeighbourhoodDraft {
            name: of(&v["name"]),
            size: opt(&v["size"]),
            width: of(&v["width"]),
            depth: of(&v["depth"]),
            slots: of(&v["slots"]),
            roads: of(&v["roads"]),
            greens: of(&v["greens"]),
            households: of(&v["households"]),
            shells: opt(&v["shells"]),
            residents_most: opt(&v["residentsMost"]),
            seed: opt(&v["seed"]),
            world: opt(&v["world"]),
            open,
            diagnostics: opt(&v["diagnostics"]),
        }
    }

    /// `JSON.stringify` of a town's households as the goldens hash them: the first wave's (`{ household, slot, flat }`)
    /// before `first`, the second wave's (`{ slot, flat, household }`) after.
    pub(crate) fn households_text(list: &[DraftHousehold], first: usize) -> String {
        let parts: Vec<String> = list
            .iter()
            .enumerate()
            .map(|(i, h)| {
                let household = js::stringify(&h.household);
                let flat = h.flat.map_or(String::new(), |f| {
                    format!(",\"flat\":{}", js::number_to_string(f))
                });
                let slot = js::number_to_string(h.slot);
                if i < first {
                    format!("{{\"household\":{household},\"slot\":{slot}{flat}}}")
                } else {
                    format!("{{\"slot\":{slot}{flat},\"household\":{household}}}")
                }
            })
            .collect();
        format!("[{}]", parts.join(","))
    }

    /// A Rust value's canonical hash against the golden's.
    pub(crate) struct Check {
        bad: Vec<String>,
    }

    impl Check {
        pub(crate) fn new() -> Check {
            Check { bad: vec![] }
        }
        /// The canonical form's hash.
        pub(crate) fn canon<T: serde::Serialize>(&mut self, label: &str, v: &T, want: &Value) {
            self.text(label, canon(v), want);
        }
        /// A text's hash (the text as `JSON.stringify` writes it).
        pub(crate) fn text(&mut self, label: &str, s: String, want: &Value) {
            if crate::bless::held(fnv(&s).into(), want).is_err() {
                self.bad.push(label.to_string());
            }
        }
        /// `got` against the golden's part `want`, to the bit (re-recorded with `BLESS=1`).
        pub(crate) fn same<T: serde::Serialize>(&mut self, label: &str, got: T, want: &Value) {
            if let Err(got) = crate::bless::held(serde_json::to_value(got).unwrap(), want) {
                self.bad.push(format!("{label}: {got} != {want}"));
            }
        }
        pub(crate) fn done(self) {
            crate::bless::done();
            assert!(
                self.bad.is_empty(),
                "{} differ from the golden, first: {:?}",
                self.bad.len(),
                &self.bad[..self.bad.len().min(8)]
            );
        }
    }

    /// The canonical JSON of a town file (its text parsed and written with sorted keys).
    pub(crate) fn file_canon(file: &str) -> String {
        canon(&serde_json::from_str::<Value>(file).unwrap())
    }
}
