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

/// The generated houses among `ids` as nobody lives in them yet (for another thread's cache: `prime_houses`).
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

/// Houses another thread generated (`generated_houses`): the same id always gives the same house.
pub fn prime_houses(t: &Templates, houses: Vec<(String, Option<Arc<HouseTemplate>>)>) {
    for (id, house) in houses {
        t.flats.kept_house(
            format!("{id}#{}", crate::housegen_types::residents_key(None)),
            || house,
        );
    }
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

/// Where a lot goes (`lot_at`): its corner, its facing, and the middle of its front along its road.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct At {
    pub x: f64,
    pub z: f64,
    pub facing: Facing,
    pub anchor: Option<f64>,
}

/// A `snug` lot's front corners are at most this much further from its road than its middle (m).
const SNUG: f64 = 3.0;
/// Every lot of a row stands with the middle of its front this near its road's edge at most (m).
const ROW_SET_BACK: f64 = 8.0;

/// Where a lot `w` wide along its street and `d` deep lies if its front is at the verge of road `road` at frontage
/// `f`: turned to face the road, set back a little more if it must (on a bend); None if it doesn't fit there.
pub fn lot_at(
    ground: &Ground,
    road: &RoadPlan,
    f: &Frontage,
    w: f64,
    d: f64,
    snug: bool,
) -> Option<At> {
    let facing = facing_from(f.n);
    let odd = (facing as u8) % 2 == 1;
    let (ww, dd) = if odd { (d, w) } else { (w, d) };
    let reach = road.width / 2.0 + VERGE;
    let (qx, qz) = (f.p[0] + f.n[0] * reach, f.p[1] + f.n[1] * reach);
    // (Quickly past frontage a lot already takes.)
    if ground.taken_at(qx + f.n[0] * 3.0, qz + f.n[1] * 3.0) {
        return None;
    }
    let (across, along) = if odd { (qx, qz) } else { (qz, qx) };
    let most = 10f64.min((w / 2.0).ceil());
    let mut back = 0.0;
    while back <= most {
        let front = if (facing as u8) < 2 {
            across.ceil() + back
        } else {
            across.floor() - back
        };
        let r = fronting(facing, front, along, ww, dd);
        if !ground.free(&r, MARGIN, false) {
            back += 1.0;
            continue;
        }
        if snug {
            let corners: [Pt; 2] = match facing {
                Facing::North => [[r.x, r.z], [r.x + r.w, r.z]],
                Facing::West => [[r.x, r.z], [r.x, r.z + r.d]],
                Facing::South => [[r.x, r.z + r.d], [r.x + r.w, r.z + r.d]],
                Facing::East => [[r.x + r.w, r.z], [r.x + r.w, r.z + r.d]],
            };
            if corners.iter().any(|&[x, z]| {
                nearest(&road.points, x, z, None).dist > reach + back + SNUG + w / 20.0
            }) {
                return None;
            }
        }
        return Some(At {
            x: r.x,
            z: r.z,
            facing,
            anchor: Some(along),
        });
    }
    None
}

/// A `ww` × `dd` rectangle facing `facing`'s way, its front edge on the tile line `front` and its middle at `along`.
pub fn fronting(facing: Facing, front: f64, along: f64, ww: f64, dd: f64) -> Rect {
    let a = js::round(along - (if (facing as u8) % 2 == 1 { dd } else { ww }) / 2.0);
    match facing {
        Facing::North => rect(a, front, ww, dd),
        Facing::West => rect(front, a, ww, dd),
        Facing::South => rect(a, front - dd, ww, dd),
        Facing::East => rect(front - ww, a, ww, dd),
    }
}

/// Template id of a lot with nothing on it yet (no house template has it): build from the ground up.
pub const EMPTY_LOT: &str = "empty";

/// The draft with the house on `slot` cleared away (an empty lot), or put back (`template`).
pub fn with_lot(town: &NeighbourhoodDraft, slot: usize, template: &str) -> NeighbourhoodDraft {
    let mut out = town.clone();
    if let Some(s) = out.slots.get_mut(slot) {
        s.template = template.to_string();
    }
    out
}

/// Courts (lanes left with a dead end) a town keeps at most; a big world's main town, `BIG_COURTS`.
pub const COURTS: usize = 2;
pub const BIG_COURTS: usize = 3;

/// What goes on a town's lots, as its world's lot mix has them (`mix`, the world's spec): the park (unless `park` is
/// false) and the other public places the world would rather have, farms, and houses to make up `spec.lots`.
pub fn wanted_lots(
    content: &Content,
    t: &Templates,
    mix: &WorldSpec,
    spec: &SizeSpec,
    rand: &mut Rand,
    park: bool,
    avoid: &[String],
) -> Vec<Unplaced> {
    let [fewest, most] = spec.places.unwrap_or(mix.places);
    let count = fewest + (rand() * (most - fewest + 1.0)).floor();
    let prefer = mix.prefer.clone().unwrap_or_default();
    let pool: Vec<&PublicTemplate> = t
        .parks
        .iter()
        .skip(1)
        .filter(|p| p.kind != Some(PublicKind::Outdoor) && p.kind != Some(PublicKind::Place))
        .collect();
    let mut others = shuffled(&pool, rand);
    others.sort_by(|a, b| {
        let p = |x: &PublicTemplate| u8::from(!prefer.contains(&x.id));
        let v = |x: &PublicTemplate| u8::from(avoid.contains(&x.id));
        p(a).cmp(&p(b)).then(v(a).cmp(&v(b)))
    });
    others.truncate(count.max(0.0) as usize);
    let [few_farms, most_farms] = spec.farms.or(mix.farms).unwrap_or([0.0, 0.0]);
    let has_farm = t
        .lot_sizes
        .as_ref()
        .is_some_and(|l| l.get("farm").is_some());
    let farm_count = if has_farm {
        few_farms + (rand() * (most_farms - few_farms + 1.0)).floor()
    } else {
        0.0
    };
    let words: Vec<String> = content
        .names
        .worlds
        .as_ref()
        .and_then(|w| w.get("farm"))
        .map(|f| f.start.clone())
        .unwrap_or_else(|| vec!["Meadow".into(), "Barley".into(), "Clover".into()]);
    let farm_words = shuffled(&words, rand);
    let lot_size = |rand: &mut Rand| {
        if t.lot_sizes.is_none() {
            return LotSize::Medium;
        }
        let r = rand();
        if r < mix.small {
            LotSize::Small
        } else if r < 1.0 - mix.large {
            LotSize::Medium
        } else {
            LotSize::Large
        }
    };
    let garden_of = |rand: &mut Rand| {
        let g = weighted(&mut || rand(), &mix.gardens);
        g.as_deref()
            .and_then(garden_size)
            .expect("a world's gardens are garden sizes")
    };
    let mut wanted: Vec<Unplaced> = Vec::new();
    // On a lot of the frame they are drawn for.
    for p in park.then(|| &t.parks[0]).into_iter().chain(others) {
        wanted.push(Unplaced {
            kind: if p.kind == Some(PublicKind::Shop) {
                SlotKind::Shop
            } else {
                SlotKind::Park
            },
            area: None,
            template: p.id.clone(),
            name: p.name.clone(),
            lot: Some(LotSize::Medium),
            w: Some(t.plot.width),
            d: Some(t.plot.depth),
            garden: None,
            anchor: None,
            farm: None,
            dress: None,
            upper: None,
        });
    }
    for i in 0..farm_count.max(0.0) as usize {
        let g = garden_of(rand);
        let h = house_for(t, LotSize::Farm, g, rand);
        wanted.push(house_unit(
            &format!("{} Farm", farm_words[i % farm_words.len()]),
            LotSize::Farm,
            h,
        ));
    }
    while (wanted.len() as f64) < spec.lots {
        let lot = lot_size(rand);
        let g = garden_of(rand);
        let h = house_for(t, lot, g, rand);
        wanted.push(house_unit("", lot, h));
    }
    wanted
}

/// A house's unplaced lot.
pub fn house_unit(name: &str, lot: LotSize, h: HouseFor) -> Unplaced {
    Unplaced {
        kind: SlotKind::House,
        area: None,
        template: h.template,
        name: name.to_string(),
        lot: Some(lot),
        w: h.w,
        d: h.d,
        garden: h.garden,
        anchor: None,
        farm: None,
        dress: None,
        upper: None,
    }
}

/// Every place along the roads (`which`: these only; None: all) a lot could front onto, nearest `centre` first (with
/// a little noise: the town's edge is ragged).
pub fn frontage_of(
    roads: &[RoadPlan],
    which: Option<&[usize]>,
    centre: Pt,
    rand: &mut Rand,
) -> Vec<Frontage> {
    let all: Vec<usize> = (0..roads.len()).collect();
    let mut out: Vec<Frontage> = Vec::new();
    for &r in which.unwrap_or(&all) {
        let road = &roads[r];
        let ls = lengths(&road.points);
        let sides: Vec<i8> = road.lots.map_or(vec![1, -1], |s| vec![s]);
        for side in sides {
            let mut list: Vec<Frontage> = Vec::new();
            for (i, &p) in road.points.iter().enumerate() {
                let n = left_of(tangent(&road.points, i, 1)).map(|v| v * f64::from(side));
                list.push(Frontage {
                    road: r as f64,
                    s: ls[i],
                    side,
                    p,
                    n,
                    far: pmath::hypot(p[0] - centre[0], p[1] - centre[1]) + rand() * 10.0,
                });
            }
            // Not where it joins another road, nor right at its ends.
            out.extend(
                list.into_iter()
                    .filter(|f| f.s > 4.0 && f.s < ls[ls.len() - 1] - 4.0),
            );
        }
    }
    out.sort_by(|a, b| {
        a.far
            .partial_cmp(&b.far)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    out
}

/// A plot made of an unplaced lot and where it goes.
fn slot_of(u: &Unplaced, index: usize, x: f64, z: f64, facing: Facing) -> PlotSlot {
    PlotSlot {
        index: index as f64,
        kind: u.kind,
        area: u.area,
        template: u.template.clone(),
        name: u.name.clone(),
        x,
        z,
        facing,
        lot: u.lot,
        w: u.w,
        d: u.d,
        garden: u.garden,
        anchor: u.anchor,
        farm: u.farm.clone(),
        dress: u.dress.clone(),
        upper: u.upper.clone(),
    }
}

struct Sized(Option<LotSize>, Option<f64>, Option<f64>);
impl SlotSize for Sized {
    fn lot(&self) -> Option<LotSize> {
        self.0
    }
    fn w(&self) -> Option<f64> {
        self.1
    }
    fn d(&self) -> Option<f64> {
        self.2
    }
}

/// A lot's rectangle on the town (`plotRect`) from its own sizes and where it goes.
fn rect_at(
    t: &Templates,
    lot: Option<LotSize>,
    w: Option<f64>,
    d: Option<f64>,
    x: f64,
    z: f64,
    facing: Facing,
) -> Rect {
    let Dims { width, depth } = slot_dims(t, &Sized(lot, w, d));
    if (facing as u8) % 2 == 1 {
        rect(x, z, depth, width)
    } else {
        rect(x, z, width, depth)
    }
}

/// Puts lots down along roads on a town's `Ground`: the park on the green if there is one, the public places round
/// the middle, farms out on the edge, the houses from the middle out, each turned to face its road, with a gap or a
/// stretch of meadow after some (`gaps`). Lots with no room anywhere are listed in `dropped`. The caller's `rand`
/// is handed to each call that draws (`put`, `place`), so a stream shared with the caller stays one stream.
pub struct LotPlacer<'a> {
    pub slots: Vec<PlotSlot>,
    /// Each placed lot's frontage, by its index in `slots`, in the order placed.
    pub placed: Vec<(usize, Frontage)>,
    pub dropped: Vec<Dropped>,
    pub ground: Ground,
    content: &'a Content,
    t: &'a Templates,
    roads: &'a [RoadPlan],
    index: RoadIndex<'a>,
    gaps: [f64; 2],
    /// Only where the road runs along all of a lot's front (`lot_at`; a big world's).
    snug: bool,
}

impl<'a> LotPlacer<'a> {
    pub fn new(
        content: &'a Content,
        t: &'a Templates,
        ground: Ground,
        roads: &'a [RoadPlan],
        gaps: [f64; 2],
        snug: bool,
    ) -> Self {
        LotPlacer {
            slots: Vec::new(),
            placed: Vec::new(),
            dropped: Vec::new(),
            ground,
            content,
            t,
            roads,
            index: RoadIndex::new(roads),
            gaps,
            snug,
        }
    }

    /// A lot on the town at `at` (and the land it takes, a gap or a meadow after it; `grow` m round it instead).
    pub fn put(
        &mut self,
        u: &Unplaced,
        at: At,
        f: Option<&Frontage>,
        grow: Option<f64>,
        rand: &mut Rand,
    ) -> usize {
        let index = self.slots.len();
        let mut slot = slot_of(u, index, at.x, at.z, at.facing);
        if at.anchor.is_some() {
            slot.anchor = at.anchor;
        }
        if u.lot == Some(LotSize::Farm) {
            slot.farm = Some(farmstead(self.content, self.t, &slot, rand));
        }
        let r = plot_rect(self.t, &slot);
        self.slots.push(slot);
        if let Some(f) = f {
            self.placed.push((index, f.clone()));
        }
        if let Some(grow) = grow {
            self.ground.take(&r, grow);
            return index;
        }
        // Mostly next door to each other; now and then a gap, or a stretch of meadow.
        let [gap, meadow] = self.gaps;
        let roll = rand();
        let grow = if roll < meadow {
            5.0 + (rand() * 6.0).floor()
        } else if roll < meadow + gap {
            1.0 + (rand() * 2.0).floor()
        } else {
            0.0
        };
        self.ground.take(&r, grow);
        index
    }

    /// Places `wanted` along `frontage` (nearest the middle first), the first on a green round `centre` if it fits
    /// there; those that don't fit are listed in `dropped` (or, `spill`, given back).
    #[allow(clippy::too_many_arguments)]
    pub fn place(
        &mut self,
        wanted: &[Unplaced],
        frontage: &[Frontage],
        greens: &[Vec<Pt>],
        centre: Pt,
        area: Option<f64>,
        spill: bool,
        rand: &mut Rand,
    ) -> Vec<Unplaced> {
        let mut left = Vec::new();
        let (t, roads) = (self.t, self.roads);
        for (k, u0) in wanted.iter().enumerate() {
            let mut u = u0.clone();
            if area.is_some() {
                u.area = area;
            }
            let Dims { width, depth } = slot_dims(t, &u);
            // The park on the green, facing the road nearest it, if it fits there.
            if k == 0 && !greens.is_empty() {
                let [gx, gz] = centre;
                let mut near: Option<(usize, f64, f64)> = None;
                for (r, road) in roads.iter().enumerate() {
                    let n = nearest(&road.points, gx, gz, None);
                    if near.is_none_or(|b| n.dist < b.1) {
                        near = Some((r, n.dist, n.s));
                    }
                }
                let (nr, _, ns) = near.expect("a town has roads");
                let q = point_at(&roads[nr].points, ns, &lengths(&roads[nr].points)).p;
                let facing = facing_from([gx - q[0], gz - q[1]]);
                let (ww, dd) = if (facing as u8) % 2 == 1 {
                    (depth, width)
                } else {
                    (width, depth)
                };
                let r = rect(js::round(gx - ww / 2.0), js::round(gz - dd / 2.0), ww, dd);
                let corners = [
                    [r.x, r.z],
                    [r.x + r.w, r.z],
                    [r.x, r.z + r.d],
                    [r.x + r.w, r.z + r.d],
                ];
                if greens
                    .iter()
                    .any(|g| corners.iter().all(|&[x, z]| inside(g, x, z)))
                    && self.ground.free(&r, MARGIN, true)
                {
                    self.put(
                        &u,
                        At {
                            x: r.x,
                            z: r.z,
                            facing,
                            anchor: None,
                        },
                        None,
                        None,
                        rand,
                    );
                    continue;
                }
            }
            let farm = u.lot == Some(LotSize::Farm);
            let order: Box<dyn Iterator<Item = &Frontage>> = if farm {
                Box::new(frontage.iter().rev())
            } else {
                Box::new(frontage.iter())
            };
            let mut found = false;
            for f in order {
                let Some(at) = lot_at(
                    &self.ground,
                    &roads[f.road as usize],
                    f,
                    width,
                    depth,
                    self.snug,
                ) else {
                    continue;
                };
                if !self.drives_out(&u, at) {
                    continue;
                }
                self.put(&u, at, Some(f), None, rand);
                found = true;
                break;
            }
            if found {
                continue;
            }
            if spill {
                left.push(u0.clone());
            } else {
                self.dropped.push(Dropped {
                    name: u.name.clone(),
                    kind: u.kind,
                    lot: u.lot,
                    place: None,
                });
            }
        }
        left
    }

    /// A row of houses side by side (a terrace, or a semi-detached pair: `units`), along the first of `frontage` where
    /// the whole row fits as one lot: each lot as deep as the deepest, their fronts in line. The land round the row is
    /// taken a metre more. The lots placed, by index (none if it fits nowhere).
    pub fn place_row(
        &mut self,
        units: &[Unplaced],
        frontage: &[Frontage],
        area: Option<f64>,
    ) -> Vec<usize> {
        let (t, roads) = (self.t, self.roads);
        let widths: Vec<f64> = units.iter().map(|u| slot_dims(t, u).width).collect();
        let depth = units
            .iter()
            .map(|u| slot_dims(t, u).depth)
            .fold(f64::NEG_INFINITY, f64::max);
        let total = widths.iter().fold(0.0, |a, b| a + b);
        for f in frontage {
            let road = &roads[f.road as usize];
            let Some(at) = lot_at(&self.ground, road, f, total, depth, self.snug) else {
                continue;
            };
            let row = rect_at(
                t,
                Some(LotSize::Terrace),
                Some(total),
                Some(depth),
                at.x,
                at.z,
                at.facing,
            );
            let fc = at.facing as u8;
            let mut lots: Vec<(f64, f64, Rect, Pt, f64)> = Vec::new();
            let mut along = 0.0;
            for (k, u) in units.iter().enumerate() {
                let w = widths[k];
                let from = if fc == 0 || fc == 3 {
                    along
                } else {
                    total - along - w
                };
                let x = if fc % 2 == 1 { row.x } else { row.x + from };
                let z = if fc % 2 == 1 { row.z + from } else { row.z };
                let r = rect_at(t, u.lot, u.w, Some(depth), x, z, at.facing);
                let mid: Pt = if fc % 2 == 1 {
                    [if fc == 1 { r.x } else { r.x + r.w }, r.z + r.d / 2.0]
                } else {
                    [r.x + r.w / 2.0, if fc == 0 { r.z } else { r.z + r.d }]
                };
                let on = nearest(&road.points, mid[0], mid[1], None);
                // (Every one by the road: on a bend the row's ends stand back from it.)
                if on.dist - road.width / 2.0 > ROW_SET_BACK {
                    break;
                }
                lots.push((x, z, r, mid, on.s));
                along += w;
            }
            if lots.len() < units.len() {
                continue;
            }
            let mut out = Vec::new();
            for (k, u) in units.iter().enumerate() {
                let (x, z, ref r, mid, s) = lots[k];
                let index = self.slots.len();
                let mut slot = slot_of(u, index, x, z, at.facing);
                if area.is_some() {
                    slot.area = area;
                }
                slot.d = Some(depth);
                slot.anchor = Some(if fc % 2 == 1 {
                    r.z + r.d / 2.0
                } else {
                    r.x + r.w / 2.0
                });
                self.slots.push(slot);
                self.placed.push((
                    index,
                    Frontage {
                        s,
                        p: mid,
                        ..f.clone()
                    },
                ));
                self.ground.take(r, 0.0);
                out.push(index);
            }
            self.ground.take(&row, 1.0);
            return out;
        }
        Vec::new()
    }

    /// Whether a car can turn out of a house on lot `u` at `at` onto the road (`drives_out`).
    pub fn drives_out(&self, u: &Unplaced, at: At) -> bool {
        drives_out(
            self.roads,
            &self.index,
            self.t,
            u,
            at,
            &footprint_in(self.content),
        )
    }

    /// House numbers along each road (odd on its left, even on its right), by `names` (by road; those without one are
    /// left as they are). The caller names the roads, its roads lent here.
    pub fn number(&mut self, names: &[Option<String>]) {
        for (r, name) in names.iter().enumerate() {
            let Some(name) = name else { continue };
            let mut along: Vec<(usize, Frontage)> = self
                .placed
                .iter()
                .filter(|(i, f)| {
                    let s = &self.slots[*i];
                    f.road as usize == r
                        && s.kind == SlotKind::House
                        && s.lot != Some(LotSize::Farm)
                })
                .cloned()
                .collect();
            along.sort_by(|a, b| {
                a.1.s
                    .partial_cmp(&b.1.s)
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            for side in [1i8, -1] {
                for (i, (slot, _)) in along.iter().filter(|(_, f)| f.side == side).enumerate() {
                    self.slots[*slot].name =
                        format!("{} {name}", i * 2 + if side > 0 { 1 } else { 2 });
                }
            }
        }
    }
}

/// What a farm's fields grow: two or three of these, a pair of rows each in turn.
const CROPS: [&str; 5] = [
    "garden.vegPatch",
    "garden.pumpkins",
    "garden.sunflowers",
    "garden.strawberries",
    "garden.tomatoes",
];
/// The farmyard behind a farmhouse round its barn, biggest first: [object, fewest, most, turned (rot) or None: any way].
const FARMYARD: [(&str, f64, f64, Option<f64>); 6] = [
    ("farm.silo", 1.0, 1.0, Some(2.0)),
    ("farm.tractor", 0.0, 1.0, None),
    ("farm.coop", 1.0, 1.0, Some(2.0)),
    ("farm.trough", 1.0, 1.0, None),
    ("farm.hayStack", 1.0, 2.0, None),
    ("farm.hayBale", 2.0, 4.0, None),
];
/// A farm's barn (m inside its walls).
const BARN: Dims = Dims {
    width: 8.0,
    depth: 7.0,
};

/// A farm lot's fields and farmyard (plot coordinates, street at z = 0), round a farmhouse that stands as on a large
/// lot: a field of crops in rows beside the house, a fallow field with hay behind it, and a yard behind the house
/// with its barn at the back and the silo, coop and the rest round it.
fn farmstead(content: &Content, t: &Templates, slot: &PlotSlot, rand: &mut Rand) -> Farm {
    let footprint = footprint_in(content);
    let has = |def: &str| content.object(def).is_some();
    let Dims {
        width: pw,
        depth: pd,
    } = slot_dims(t, slot);
    let template = house_template(t, &slot.template, None);
    // The farmhouse's own lot (a fixed layout's: a large one).
    let large = template
        .as_ref()
        .and_then(|h| h.lot)
        .unwrap_or_else(|| lot_dims(t, Some(LotSize::Large)));
    let drive = template
        .as_ref()
        .and_then(|h| driveway(&on_lot(t, h, slot, &footprint), pw, pd, &footprint));
    let east = large
        .width
        .max(drive.as_ref().map_or(0.0, |d| d.x + d.w))
        .ceil()
        + 1.0;
    let mut objects: Vec<Placement> = Vec::new();
    let mut taken: Vec<Rect> = Vec::new();
    let free = |taken: &[Rect], r: &Rect| {
        !taken.iter().any(|o| {
            r.x < o.x + o.w + 1.0
                && r.x + r.w + 1.0 > o.x
                && r.z < o.z + o.d + 1.0
                && r.z + r.d + 1.0 > o.z
        })
    };
    let put = |objects: &mut Vec<Placement>,
               taken: &mut Vec<Rect>,
               def: &str,
               x: f64,
               z: f64,
               rot: f64| {
        let [fw, fd] = footprint(def);
        let (w, d) = if rot % 2.0 == 0.0 { (fw, fd) } else { (fd, fw) };
        objects.push(Placement {
            def: def.to_string(),
            x,
            z,
            rot,
            turn: None,
            offset: None,
            plot: None,
        });
        taken.push(rect(x, z, w, d));
    };

    // Crops beside the house.
    let have: Vec<&str> = CROPS.iter().copied().filter(|d| has(d)).collect();
    let mut crops = shuffled(&have, rand);
    crops.truncate(2 + (rand() * 2.0).floor() as usize);
    // An odd number of tiles across, so its rows of crops line up with the furrows the renderer draws.
    let across = pw - 1.0 - east;
    let crop_field = rect(
        east + 1.0 - across % 2.0,
        2.0,
        across - 1.0 + across % 2.0,
        22f64.min((pd * 0.5).floor()),
    );
    let fallow_z = crop_field.z + crop_field.d + 2.0;
    let fallow = rect(east, fallow_z, crop_field.w, pd - 2.0 - fallow_z);
    if !crops.is_empty() && crop_field.w >= 3.0 {
        // A scarecrow in one of the rows, halfway back.
        let rows = ((crop_field.w - 1.0) / 2.0).floor();
        let scarecrow = has("farm.scarecrow").then(|| {
            (
                crop_field.x + 1.0 + 2.0 * (rand() * rows).floor(),
                crop_field.z + (crop_field.d / 2.0).floor(),
            )
        });
        let (mut i, mut x) = (0usize, crop_field.x + 1.0);
        while x < crop_field.x + crop_field.w - 1.0 {
            let crop = crops[(i / 2) % crops.len()];
            let mut z = crop_field.z + 1.0;
            while z < crop_field.z + crop_field.d - 1.0 {
                if scarecrow == Some((x, z)) {
                    put(&mut objects, &mut taken, "farm.scarecrow", x, z, 2.0);
                } else {
                    put(
                        &mut objects,
                        &mut taken,
                        crop,
                        x,
                        z,
                        if i % 2 == 0 { 1.0 } else { 3.0 },
                    );
                }
                z += 1.0;
            }
            i += 1;
            x += 2.0;
        }
    }
    // Hay on the fallow field.
    let [bw, bd] = footprint("farm.hayBale");
    if has("farm.hayBale") && fallow.d >= bd + 2.0 {
        let n = 3.0 + (rand() * 4.0).floor();
        let mut k = 0.0;
        while k < n {
            let x = fallow.x + 1.0 + (rand() * 1f64.max(fallow.w - 1.0 - bw)).floor();
            let z = fallow.z + 1.0 + (rand() * 1f64.max(fallow.d - 1.0 - bd)).floor();
            if free(&taken, &rect(x, z, bw, bd)) {
                let rot = (rand() * 4.0).floor();
                put(&mut objects, &mut taken, "farm.hayBale", x, z, rot);
            }
            k += 1.0;
        }
    }

    // The farmyard behind the house: its barn at the back, in the middle, its door to the yard.
    let yard = rect(1.0, large.depth + 1.0, east - 2.0, pd - large.depth - 2.0);
    let mut barn = None;
    if yard.w >= BARN.width + 2.0 && yard.d >= BARN.depth + 3.0 {
        let (bx, bz) = (
            yard.x + ((yard.w - BARN.width) / 2.0).floor(),
            yard.z + yard.d - BARN.depth,
        );
        let (x1, z1) = (bx + BARN.width, bz + BARN.depth);
        let door = bx + (BARN.width / 2.0).floor() - 1.0;
        let edge = |x: f64, z: f64, axis: Axis| Door { x, z, axis };
        barn = Some(Barn {
            walls: vec![
                [bx, bz, x1, bz],
                [bx, z1, x1, z1],
                [bx, bz, bx, z1],
                [x1, bz, x1, z1],
            ],
            doors: vec![edge(door, bz, Axis::X), edge(door + 1.0, bz, Axis::X)],
            windows: vec![
                edge(bx, bz + (BARN.depth / 2.0).floor(), Axis::Z),
                edge(x1, bz + (BARN.depth / 2.0).floor(), Axis::Z),
            ],
        });
        taken.push(rect(bx - 1.0, bz - 2.0, BARN.width + 2.0, BARN.depth + 2.0));
    }
    for (def, fewest, most, turned) in FARMYARD {
        if !has(def) {
            continue;
        }
        let n = fewest + (rand() * (most - fewest + 1.0)).floor();
        let mut k = 0.0;
        while k < n {
            for _ in 0..40 {
                let rot = turned.unwrap_or_else(|| (rand() * 4.0).floor());
                let [fw, fd] = footprint(def);
                let (w, d) = if rot % 2.0 == 0.0 { (fw, fd) } else { (fd, fw) };
                if w > yard.w || d > yard.d {
                    break;
                }
                let x = yard.x + (rand() * (yard.w - w + 1.0)).floor();
                // Big buildings stand at the back of the yard, facing the house.
                let z = if turned == Some(2.0) {
                    yard.z + yard.d - d
                } else {
                    yard.z + (rand() * (yard.d - d + 1.0)).floor()
                };
                if !free(&taken, &rect(x, z, w, d)) {
                    continue;
                }
                put(&mut objects, &mut taken, def, x, z, rot);
                break;
            }
            k += 1.0;
        }
    }
    let mut fields = vec![crop_field];
    if fallow.d >= 3.0 {
        fields.push(fallow);
    }
    Farm {
        objects,
        fields,
        barn,
    }
}

/// Driveways are paths wider than this (garden paths are 1 m); see `driveway`.
pub const DRIVEWAY_MIN_WIDTH: f64 = 1.8;
/// How far a driveway goes on across the verge to its road at most (m; a garden path's goes 12).
pub const DRIVE_REACH: f64 = 30.0;
/// How far a garden path goes on across the verge to its road at most (m).
const PATH_REACH: f64 = 24.0;
/// Driveway length past the front wall of the house: room to park a car beside it.
const DRIVEWAY_PAST_FRONT: f64 = 5.4;

/// Driveway of a house layout in plot coordinates (front edge at z = 0): from the street to beside the house, on the
/// side with more room, clear of garden objects. None when neither side has room.
pub fn driveway(
    h: &HouseTemplate,
    pw: f64,
    pd: f64,
    footprint: &dyn Fn(&str) -> [f64; 2],
) -> Option<Rect> {
    driveways(h, pw, pd, footprint, &[]).into_iter().next()
}

/// The driveways a house layout has room for (`driveway`), the one it takes first: one on each side with room, clear
/// of garden objects and of `keep` (a farm's fields and farmyard).
pub fn driveways(
    h: &HouseTemplate,
    pw: f64,
    pd: f64,
    footprint: &dyn Fn(&str) -> [f64; 2],
    keep: &[Rect],
) -> Vec<Rect> {
    let (hx0, hx1) = wall_xs(&h.walls);
    let (hz0, _) = wall_zs(&h.walls);
    let door = h.doors.first().map_or((hx0 + hx1) / 2.0, |d| d.x);
    let d = (hz0 + DRIVEWAY_PAST_FRONT).min(pd - 1.0);
    // (gap, far, right side), sorted by `b.gap - a.gap || b.far - a.far` (stable).
    let mut sides = [
        (pw - hx1, door < (hx0 + hx1) / 2.0, true),
        (hx0, door >= (hx0 + hx1) / 2.0, false),
    ];
    let key = |s: &(f64, bool, bool)| (s.0, s.1);
    let (a, b) = (key(&sides[0]), key(&sides[1]));
    if b.0 - a.0 > 0.0 || (b.0 - a.0 == 0.0 && b.1 && !a.1) {
        sides.swap(0, 1);
    }
    let over = |r: &Rect, o: &Rect| {
        o.x < r.x + r.w && o.x + o.w > r.x && o.z < r.z + r.d && o.z + o.d > r.z
    };
    let blocked = |r: &Rect| {
        keep.iter().any(|o| over(r, o))
            || h.objects.iter().any(|o| {
                let [fw, fd] = footprint(&o.def);
                let (w, d) = if o.rot % 2.0 == 0.0 {
                    (fw, fd)
                } else {
                    (fd, fw)
                };
                over(r, &rect(o.x, o.z, w, d))
            })
    };
    sides
        .iter()
        .filter_map(|&(gap, _, right)| {
            let w = 3f64.min(gap - 0.6);
            if w < 2.3 {
                return None;
            }
            let r = if right {
                rect(hx1 + 0.6f64.min(gap - w - 0.3), 0.0, w, d)
            } else {
                rect(hx0 - 0.6f64.min(gap - w - 0.3) - w, 0.0, w, d)
            };
            (!blocked(&r)).then_some(r)
        })
        .collect()
}

/// The house lots nobody lives on.
pub fn vacant_slots(town: &NeighbourhoodDraft) -> Vec<&PlotSlot> {
    let occupied: HashSet<i64> = town.households.iter().map(|h| h.slot as i64).collect();
    town.slots
        .iter()
        .filter(|s| s.kind == SlotKind::House && !occupied.contains(&(s.index as i64)))
        .collect()
}

// ---- the household's car and garage (client-scene `cars.rs`) ----

/// The family cars' sizes (client-scene `CARS[..FAMILY_CARS]`: length, width), and how many paints there are.
pub const FAMILY_CAR_SIZES: [(f64, f64); 4] = [(4.4, 1.78), (4.0, 1.74), (4.6, 1.88), (4.6, 1.8)];
pub const CAR_PAINTS: usize = 10;
/// Clearance from a driveway's inner end to the car parked on it (m; sim-core `cars::PARK_GAP`).
const PARK_GAP: f64 = 0.45;

/// Where a house's car parks: its middle, which way it faces, its body and paint (indices into client-scene's
/// `CARS`, `CAR_PAINT`) and size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ParkedCar {
    pub x: f64,
    pub z: f64,
    pub yaw: f64,
    pub body: usize,
    pub paint: usize,
    pub len: f64,
    pub wid: f64,
}

/// client-scene `park_car`: the car of the house on `plot` at a driveway's inner end (`x`, `z`), the street on its
/// `front` side.
fn park_car(plot: &Rect, x: f64, z: f64, front: f64, always: bool) -> Option<ParkedCar> {
    if !always && hash(plot.x, plot.z, 20.0) >= 0.8 {
        return None;
    }
    let body = (hash(plot.x, plot.z, 21.0) * 4.0).floor() as usize % 4;
    let (len, wid) = FAMILY_CAR_SIZES[body];
    let pi = std::f64::consts::PI;
    let yaw = (if hash(plot.x, plot.z, 22.0) < 0.65 {
        if front > 0.0 { pi } else { 0.0 }
    } else if front > 0.0 {
        0.0
    } else {
        pi
    }) + (hash(plot.x, plot.z, 23.0) - 0.5) * 0.06;
    Some(ParkedCar {
        x,
        z: z + front * (PARK_GAP + len / 2.0),
        yaw,
        body,
        paint: (hash(plot.x, plot.z, 24.0) * CAR_PAINTS as f64).floor() as usize % CAR_PAINTS,
        len,
        wid,
    })
}

/// The car of the house on `plot` with the driveway `drive` (both on the town; its street on side `facing`), on the
/// town, as the street draws it (client-scene `house_car`). `always`: a car even where the street leaves none.
pub fn house_car(plot: &Rect, facing: Facing, drive: &Rect, always: bool) -> Option<ParkedCar> {
    let turned = (facing as u8) % 2 == 1;
    let laid = |r: &Rect| {
        if turned {
            rect(r.z, -(r.x + r.w), r.d, r.w)
        } else {
            r.clone()
        }
    };
    let front = if matches!(facing, Facing::South | Facing::West) {
        1.0
    } else {
        -1.0
    };
    let d = laid(drive);
    let car = park_car(
        &laid(plot),
        d.x + d.w / 2.0,
        if front > 0.0 { d.z } else { d.z + d.d },
        front,
        always,
    )?;
    if !turned {
        return Some(car);
    }
    Some(ParkedCar {
        x: -car.z,
        z: car.x,
        yaw: car.yaw - std::f64::consts::PI / 2.0,
        ..car
    })
}

/// A garage's wall centre lines, or a house's wall box (`{ x0, z0, x1, z1 }`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Box4 {
    pub x0: f64,
    pub z0: f64,
    pub x1: f64,
    pub z1: f64,
}

/// The garage of the house (`h`: its wall box) on `plot` at the inner end of its driveway `d`, when it has one (about
/// seven in ten) and it fits clear of `blocked` (client-scene `garage_for`).
pub fn garage_for(plot: &Rect, h: &Box4, d: &Rect, front: f64, blocked: &[Rect]) -> Option<Box4> {
    if hash(plot.x, plot.z, 50.0) > 0.7 {
        return None;
    }
    garage_at(plot, h, d, front, blocked)
}

/// The garage `garage_for` gives a house that has one, on any house (client-scene `garage_at`).
pub fn garage_at(plot: &Rect, h: &Box4, d: &Rect, front: f64, blocked: &[Rect]) -> Option<Box4> {
    use crate::garage::{GARAGE_DEPTH, GARAGE_WIDTH};
    const WALL_HALF: f64 = 0.07;
    const GARAGE_CLEAR: f64 = 1.0;
    let to_right = d.x >= h.x1;
    let (lo, hi) = if to_right {
        (h.x1 + 0.35, plot.x + plot.w - 0.45)
    } else {
        (plot.x + 0.45, h.x0 - 0.35)
    };
    let w = (d.w + 0.3).max(GARAGE_WIDTH);
    if hi - lo < w {
        return None;
    }
    let x0 = (d.x + d.w / 2.0 - w / 2.0).max(lo).min(hi - w);
    let x1 = x0 + w;
    let inner = if front > 0.0 { d.z } else { d.z + d.d };
    let (z0, z1) = if front > 0.0 {
        (inner - GARAGE_DEPTH, inner)
    } else {
        (inner, inner + GARAGE_DEPTH)
    };
    if z0 < plot.z + 0.8 || z1 > plot.z + plot.d - 0.8 {
        return None;
    }
    let r = rect(
        x0 - WALL_HALF,
        z0 - WALL_HALF,
        x1 - x0 + 2.0 * WALL_HALF,
        z1 - z0 + 2.0 * WALL_HALF,
    );
    let m = GARAGE_CLEAR;
    if blocked.iter().any(|b| {
        r.x - m < b.x + b.w && r.x + r.w + m > b.x && r.z - m < b.z + b.d && r.z + r.d + m > b.z
    }) {
        return None;
    }
    Some(Box4 { x0, z0, x1, z1 })
}

// ---- the town laid out (`layoutTown`) ----

/// A garage at the inner end of a driveway (`plot`: the slot's index).
#[derive(Clone, Debug, PartialEq)]
pub struct LaidGarage {
    pub plot: usize,
    pub x0: f64,
    pub z0: f64,
    pub x1: f64,
    pub z1: f64,
}

/// A house's driveway (or a flat's bay): the middle of its inner end and of its end at the street, and where its line
/// meets a road (`drive_meets`).
#[derive(Clone, Debug, PartialEq)]
pub struct LaidDrive {
    pub plot: usize,
    pub flat: Option<f64>,
    pub inner: Pt,
    pub street: Pt,
    pub facing: Facing,
    pub meets: Option<DriveMeet>,
}

/// A household's car parked on its driveway (`plot`: the slot's index).
#[derive(Clone, Debug, PartialEq)]
pub struct LaidCar {
    pub plot: usize,
    pub flat: Option<f64>,
    pub car: ParkedCar,
}

/// A plot on the town: its rectangle, whether it is public, where visitors arrive and its storeys.
#[derive(Clone, Debug, PartialEq)]
pub struct LaidPlot {
    pub name: String,
    pub x: f64,
    pub z: f64,
    pub w: f64,
    pub d: f64,
    pub public: bool,
    pub entry: Pt,
    pub storeys: f64,
}

/// A flat filed (`TownLayout.flats`).
#[derive(Clone, Debug, PartialEq)]
pub struct LaidFlat {
    pub id: usize,
    pub name: String,
    pub of: usize,
    pub unit: usize,
    pub storey: f64,
    pub rect: Rect,
    pub door: Pt,
    pub inside: Pt,
    pub entry: Pt,
}

/// Town geometry in world tiles: what `assemble_town` writes and the menu preview draws.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TownLayout {
    pub walls: Vec<Wall>,
    pub doors: Vec<Door>,
    pub windows: Vec<Door>,
    pub objects: Vec<Placement>,
    /// Garden paths (1 m) and driveways (wider than `DRIVEWAY_MIN_WIDTH`).
    pub paths: Vec<Rect>,
    /// Farm fields.
    pub fields: Vec<Rect>,
    pub garages: Vec<LaidGarage>,
    pub porches: Vec<PorchInfo>,
    pub drives: Vec<LaidDrive>,
    pub cars: Vec<LaidCar>,
    pub plots: Vec<LaidPlot>,
    pub facing: Vec<Facing>,
    /// Storeys of the tallest house: storey `k`'s walls and objects are on rows `k * depth ..`.
    pub storeys: f64,
    /// Whether a house has a basement: then basements are on the block of rows after the storeys'.
    pub basement: bool,
    pub fences: Vec<TownFence>,
    pub flats: Vec<LaidFlat>,
    /// Each lot's walls' box on the ground storey, where it has walls.
    pub built: Vec<Option<Rect>>,
    pub floors: Vec<LaidFloor>,
}

/// What `layout_town` builds as it goes.
struct Laying<'a> {
    content: &'a Content,
    t: &'a Templates,
    town: &'a NeighbourhoodDraft,
    roads: RoadIndex<'a>,
    coverings: HashSet<String>,
    out: TownLayout,
}

impl Laying<'_> {
    /// Things of a layout onto the town, `lift` rows up.
    fn place_all(&mut self, s: &PlotSlot, list: &[Placement], lift: f64) {
        let turn = turn_onto(self.t, s);
        let fp = footprint_in(self.content);
        self.out
            .objects
            .extend(list.iter().map(|o| turn.place(o, &fp, lift)));
    }

    /// A home's floors: its storeys' rooms (plot coordinates), each `lift` rows up (`below`: the basement's), laid by
    /// one picker for the home (`salt`: a flat's own among its building's).
    fn lay(
        &mut self,
        s: &PlotSlot,
        cls: Option<&str>,
        storeys: &[(Option<&[PlannedRoom]>, f64, bool)],
        salt: f64,
    ) {
        let Some(spec) = self.t.r#gen.as_ref().and_then(|g| g.floorings.as_ref()) else {
            return;
        };
        let mut rng =
            mulberry32(js::to_uint32(hash(s.x, s.z, 177.0 + salt) * 2f64.powi(32)) as f64);
        let mut pick = floor_picker(spec, cls, &self.coverings, move || rng.next());
        let turn = turn_onto(self.t, s);
        for &(rooms, lift, below) in storeys {
            for f in laid_floors(rooms, &mut pick, below) {
                let r = turn.rect(&rect(f.x, f.z, f.w, f.d));
                self.out.floors.push(LaidFloor {
                    x: js::round(r.x),
                    z: js::round(r.z) + lift,
                    w: js::round(r.w),
                    d: js::round(r.d),
                    covering: f.covering,
                });
            }
        }
    }

    /// Walls, doors and windows of a layout (a house or a shop), `lift` rows up.
    fn shell(&mut self, s: &PlotSlot, walls: &[Wall], doors: &[Door], windows: &[Door], lift: f64) {
        let turn = turn_onto(self.t, s);
        self.out
            .walls
            .extend(walls.iter().map(|w| turn.wall(w, lift)));
        self.out
            .doors
            .extend(doors.iter().map(|d| turn.edge(d, lift)));
        self.out
            .windows
            .extend(windows.iter().map(|d| turn.edge(d, lift)));
    }

    /// Path `r` (plot `s`'s coordinates) onto the town, with its look where it has one.
    fn lay_path(&mut self, s: &PlotSlot, r: &Rect) {
        let at = turn_onto(self.t, s).rect(r);
        self.out.paths.push(Rect {
            look: r.look.clone(),
            ..at
        });
    }

    /// A path's way on from the front of plot `s` to its road, across the verge (`r`: its stretch on the plot): to the
    /// first road it comes to, or to `onto` (a driveway's). Whether it got there. Laid as `r` is.
    fn verge(&mut self, s: &PlotSlot, r: &Rect, reach: f64, onto: Option<usize>) -> bool {
        let turn = turn_onto(self.t, s);
        let rects: Vec<Rect> = self
            .out
            .plots
            .iter()
            .map(|p| rect(p.x, p.z, p.w, p.d))
            .collect();
        let (roads, list) = (&self.roads, &self.town.roads);
        let on_road = |x: f64, z: f64| match onto {
            None => roads.on_road(x, z, 0.0, None),
            Some(i) => roads.distance(i, x, z, None) < list[i].width / 2.0,
        };
        let k = verge_reach(
            &turn,
            r.x + r.w / 2.0,
            reach,
            &rects,
            s.index as usize,
            &on_road,
        );
        if let Some(k) = k {
            self.lay_path(
                s,
                &Rect {
                    z: -k,
                    d: k,
                    ..r.clone()
                },
            );
        }
        k.is_some()
    }

    /// A porch over the front door of a layout's walls (plot coordinates), where it has one (`front_porch`).
    fn porch_over(&mut self, s: &PlotSlot, walls: &[Wall], front: &Door) {
        if let Some(p) = front_porch(walls, front, &turn_onto(self.t, s), s.index) {
            self.out.porches.push(p);
        }
    }

    /// A garden path from a front door (plot coordinates) to the street, and on across the verge.
    fn path_to(&mut self, s: &PlotSlot, front: &Door, look: Option<String>) {
        let r = Rect {
            x: front.x,
            z: 0.0,
            w: 1.0,
            d: front.z,
            look,
        };
        self.lay_path(s, &r);
        self.verge(s, &r, PATH_REACH, None);
    }
}

fn some_or_empty<T>(v: &Option<Vec<T>>) -> &[T] {
    v.as_deref().unwrap_or(&[])
}

/// Stamps every plot's house layout (or its public place) onto the town, each house with its driveway and maybe a
/// garage, the player's too. Each generated house is furnished for its household (`player`: a new one moving in at
/// `player_slot`, in flat `player_flat`). A house someone lives in has the household's car on its driveway where the
/// street draws one, the player's whenever its driveway gets to the road.
pub fn layout_town(
    content: &Content,
    t: &Templates,
    town: &NeighbourhoodDraft,
    player_slot: Option<usize>,
    player: Option<&HouseholdDraft>,
    player_flat: Option<f64>,
) -> TownLayout {
    let mut l = Laying {
        content,
        t,
        town,
        roads: RoadIndex::new(&town.roads),
        coverings: content
            .floor_coverings
            .iter()
            .map(|c| c.id.clone())
            .collect(),
        out: TownLayout::default(),
    };
    let footprint = footprint_in(content);
    let depth = town.depth;
    let mut living: HashMap<usize, &HouseholdDraft> = HashMap::new();
    for h in &town.households {
        if h.flat.is_none() {
            living.insert(h.slot as usize, &h.household);
        }
    }
    if let (Some(p), Some(slot), None) = (player, player_slot, player_flat) {
        living.insert(slot, p);
    }
    // The flats' households, by building and flat; and the homes stamped as shells.
    let mut flat_living: HashMap<usize, HashMap<usize, &HouseholdDraft>> = HashMap::new();
    for h in &town.households {
        if let Some(f) = h.flat {
            flat_living
                .entry(h.slot as usize)
                .or_default()
                .insert(f as usize, &h.household);
        }
    }
    if let (Some(p), Some(slot), Some(f)) = (player, player_slot, player_flat) {
        flat_living.entry(slot).or_default().insert(f as usize, p);
    }
    let shells: HashSet<(i64, Option<i64>)> = town
        .shells
        .iter()
        .flatten()
        .map(|s| (s.slot as i64, s.flat.map(|f| f as i64)))
        .collect();
    let layout_of = |s: &PlotSlot| {
        let who = living
            .get(&(s.index as usize))
            .map(|h| Furnishing::Residents(residents_of(content, h)));
        let furnish = who.or_else(|| {
            shells
                .contains(&(s.index as i64, None))
                .then_some(Furnishing::Shell)
        });
        house_template(t, &s.template, furnish.as_ref()).map(|h| on_lot(t, &h, s, &footprint))
    };
    // A building's flats, or those over a named place, each furnished for its household or as a shell.
    let flats_of = |s: &PlotSlot| -> Option<FlatsTemplate> {
        let id = flats_id_of(s);
        if id.is_empty() {
            return None;
        }
        let who = flat_living.get(&(s.index as usize));
        let known = who
            .into_iter()
            .flat_map(|w| w.keys().map(|&k| k as f64))
            .chain(
                town.shells
                    .iter()
                    .flatten()
                    .filter(|q| q.slot == s.index)
                    .filter_map(|q| q.flat),
            );
        let n = known.fold(0.0, |m: f64, k| m.max(k + 1.0)) as usize;
        let residents: Vec<Option<Furnishing>> = (0..n)
            .map(|k| match who.and_then(|w| w.get(&k)) {
                Some(h) => Some(Furnishing::Residents(residents_of(content, h))),
                None => shells
                    .contains(&(s.index as i64, Some(k as i64)))
                    .then_some(Furnishing::Shell),
            })
            .collect();
        flats_template(t, id, &residents)
    };
    let mut flats_by: HashMap<usize, FlatsTemplate> = HashMap::new();
    // The named places with real floors above (`PlotSlot.upper` a `floors:` id).
    let mut floors_by: HashMap<usize, PlaceFloors> = HashMap::new();
    for s in &town.slots {
        if let Some(f) = flats_of(s) {
            flats_by.insert(s.index as usize, f);
        }
        if s.kind == SlotKind::Shop
            && let Some(up) = s
                .upper
                .as_deref()
                .filter(|u| u.starts_with("floors:"))
                .and_then(|u| place_floors(t, u))
        {
            floors_by.insert(s.index as usize, up);
        }
    }
    // A public lot's layout: a named place's own, or with the stair hall to the flats over it cut out, or with the
    // stairs to its floors added.
    let place_of = |s: &PlotSlot| -> Option<PublicTemplate> {
        if s.kind == SlotKind::House || s.kind == SlotKind::Flats {
            return None;
        }
        let i = s.index as usize;
        let place = flats_by
            .get(&i)
            .and_then(|f| f.ground.as_ref())
            .or_else(|| floors_by.get(&i).map(|f| &f.ground))
            .or_else(|| t.parks.iter().find(|p| p.id == s.template))?;
        Some(place_on_lot(t, place, s))
    };

    let layouts: Vec<Option<Arc<HouseTemplate>>> = town.slots.iter().map(layout_of).collect();
    let places: Vec<Option<PublicTemplate>> = town.slots.iter().map(place_of).collect();
    lay_plots(&mut l, &layouts, &places, &flats_by, &floors_by);
    let storeys = l.out.plots.iter().fold(1.0, |m: f64, p| m.max(p.storeys));
    let mut basement = false;
    let mut drive_of: HashMap<usize, Rect> = HashMap::new();
    // Where a garage the player builds at the end of a driveway would stand, on a house the town gave none.
    let mut room_for: HashMap<usize, Rect> = HashMap::new();
    // The farms' barns (town tiles): no garden fence runs round one as round a house.
    let mut barns: Vec<Rect> = Vec::new();
    for (i, s) in town.slots.iter().enumerate() {
        let si = s.index as usize;
        let turn = turn_onto(t, s);
        // The flats of a building, or over a place: every storey's stair hall and every flat stamped on its storey's
        // rows, the letterboxes kept by their flats and the yard's things, the path to its street door, its bays,
        // each flat filed, its plot id the next after the ground lots and the flats before.
        if let Some(f) = flats_by.get(&si) {
            lay_flats(
                &mut l,
                s,
                f,
                &turn,
                &footprint,
                &flat_living,
                player_slot,
                player_flat,
            );
        }
        // A place with real floors above: each on its storey's rows.
        if let Some(up) = floors_by.get(&si) {
            for (k, q) in up.floors.iter().enumerate() {
                l.shell(s, &q.walls, &q.doors, &q.windows, (k + 1) as f64 * depth);
                l.place_all(s, &q.objects, (k + 1) as f64 * depth);
            }
        }
        if s.kind == SlotKind::Flats {
            continue;
        }
        if s.kind != SlotKind::House {
            let Some(place) = places[i].as_ref() else {
                continue;
            };
            lay_place(&mut l, s, place, &flats_by, &turn);
            continue;
        }
        // A farm's fields and farmyard, and its barn (an empty farm lot keeps them too).
        if let Some(farm) = &s.farm {
            l.place_all(s, &farm.objects, 0.0);
            l.out
                .fields
                .extend(farm.fields.iter().map(|r| turn.rect(r)));
            if let Some(barn) = &farm.barn {
                l.shell(s, &barn.walls, &barn.doors, &barn.windows, 0.0);
                let (x0, x1) = wall_xs(&barn.walls);
                let (z0, z1) = wall_zs(&barn.walls);
                barns.push(turn.rect(&rect(x0, z0, x1 - x0, z1 - z0)));
            }
        }
        let Some(h) = layouts[i].clone() else {
            continue;
        };
        lay_house(
            &mut l,
            s,
            h,
            &turn,
            &footprint,
            &living,
            player_slot,
            storeys,
            &mut drive_of,
            &mut room_for,
            &mut basement,
        );
    }
    finish_layout(l, &barns, &drive_of, &room_for, storeys, basement)
}

/// Files each lot as a plot: its rectangle, whether it is public, where visitors arrive and its storeys.
fn lay_plots(
    l: &mut Laying,
    layouts: &[Option<Arc<HouseTemplate>>],
    places: &[Option<PublicTemplate>],
    flats_by: &HashMap<usize, FlatsTemplate>,
    floors_by: &HashMap<usize, PlaceFloors>,
) {
    let (t, town) = (l.t, l.town);
    for (i, s) in town.slots.iter().enumerate() {
        // Visitors arrive in front of the door (the first spawn point of the house layout; a flats building's street door).
        let f = flats_by.get(&(s.index as usize));
        let spawn = layouts[i]
            .as_ref()
            .and_then(|h| h.spawns.first().copied())
            .or_else(|| places[i].as_ref().and_then(|p| p.entry))
            .or_else(|| f.map(|f| f.entry));
        let entry = turn_onto(t, s).point(spawn.unwrap_or([slot_dims(t, s).width / 2.0, 1.5]));
        let upper = match &layouts[i] {
            Some(h) => h.upper.is_some(),
            None => places[i].as_ref().is_some_and(|p| p.upper.is_some()),
        };
        let storeys = (if upper { 2.0f64 } else { 1.0 })
            .max(f.map_or(1.0, |f| f.storeys))
            .max(
                floors_by
                    .get(&(s.index as usize))
                    .map_or(0.0, |f| f.floors.len() as f64)
                    + 1.0,
            );
        let r = plot_rect(t, s);
        l.out.plots.push(LaidPlot {
            name: s.name.clone(),
            x: r.x,
            z: r.z,
            w: r.w,
            d: r.d,
            public: s.kind != SlotKind::House && s.kind != SlotKind::Flats,
            entry,
            storeys,
        });
    }
}

/// Lays a lot's flats: storeys, units, the yard's things, its paths and porch, each flat filed, its bays and cars.
#[allow(clippy::too_many_arguments)]
fn lay_flats(
    l: &mut Laying,
    s: &PlotSlot,
    f: &FlatsTemplate,
    turn: &Turner,
    footprint: &dyn Fn(&str) -> [f64; 2],
    flat_living: &HashMap<usize, HashMap<usize, &HouseholdDraft>>,
    player_slot: Option<usize>,
    player_flat: Option<f64>,
) {
    let (t, town) = (l.t, l.town);
    let depth = town.depth;
    let si = s.index as usize;
    let first = town.slots.len() + l.out.flats.len();
    for (k, q) in f.shell.iter().enumerate() {
        l.shell(s, &q.walls, &q.doors, &q.windows, k as f64 * depth);
        l.place_all(s, &q.objects, k as f64 * depth);
    }
    for (k, u) in f.units.iter().enumerate() {
        let lift = u.storey * depth;
        l.shell(s, &u.layout.walls, &u.layout.doors, &u.layout.windows, lift);
        l.place_all(s, &u.layout.objects, lift);
        l.lay(
            s,
            Some(&u.layout.class),
            &[(Some(&u.layout.rooms), lift, false)],
            1.0 + k as f64,
        );
    }
    for o in &f.outside {
        let mut p = turn.place(&o.p, &footprint, 0.0);
        p.plot = o.unit.map(|u| first as f64 + u);
        l.out.objects.push(p);
    }
    // (A flats building's paths at once and its porch over its street door; over a place, after the place's own.)
    if s.kind == SlotKind::Flats {
        flats_ways(l, s, f);
        if let Some(q) = f.shell.first() {
            l.porch_over(s, &q.walls, &f.front);
        }
    }
    let tile = |[x, z]: Pt, lift: f64| {
        let [tx, tz] = turn.point([x + 0.5, z + 0.5]);
        [tx.floor(), tz.floor() + lift]
    };
    let at = |p: Pt, lift: f64| {
        let [x, z] = turn.point(p);
        [
            js::round(x * 100.0) / 100.0,
            js::round(z * 100.0) / 100.0 + lift,
        ]
    };
    let entry = at(f.entry, 0.0);
    for (k, u) in f.units.iter().enumerate() {
        l.out.flats.push(LaidFlat {
            id: first + k,
            name: flat_name(&s.name, k),
            of: si,
            unit: k,
            storey: u.storey,
            rect: turn.rect(&u.rect),
            door: tile(u.door, u.storey * depth),
            inside: at(u.inside, u.storey * depth),
            entry,
        });
    }
    let who = flat_living.get(&si);
    for bay in &f.bays {
        let meets = line_meets(&town.roads, &l.roads, turn, &bay.rect);
        let reaches = match meets.filter(|m| m.square) {
            Some(m) => l.verge(s, &bay.rect, DRIVE_REACH, Some(m.road)),
            None => false,
        };
        l.out.paths.push(turn.rect(&bay.rect));
        l.out.drives.push(LaidDrive {
            plot: si,
            flat: Some(bay.unit),
            inner: turn.point([bay.rect.x + bay.rect.w / 2.0, bay.rect.d]),
            street: turn.point([bay.rect.x + bay.rect.w / 2.0, 0.0]),
            facing: s.facing,
            meets,
        });
        let mine = Some(si) == player_slot && Some(bay.unit) == player_flat;
        let lived = who.is_some_and(|w| w.contains_key(&(bay.unit as usize)));
        if reaches
            && (lived || mine)
            && let Some(car) = house_car(&plot_rect(t, s), s.facing, &turn.rect(&bay.rect), mine)
        {
            l.out.cars.push(LaidCar {
                plot: si,
                flat: Some(bay.unit),
                car,
            });
        }
    }
}

/// Lays a public lot's named place: its shell and things, the storey above, its door's path and porch, its paths.
fn lay_place(
    l: &mut Laying,
    s: &PlotSlot,
    place: &PublicTemplate,
    flats_by: &HashMap<usize, FlatsTemplate>,
    turn: &Turner,
) {
    let depth = l.town.depth;
    let si = s.index as usize;
    l.shell(
        s,
        some_or_empty(&place.walls),
        some_or_empty(&place.doors),
        some_or_empty(&place.windows),
        0.0,
    );
    l.place_all(s, &place.objects, 0.0);
    // The storey above (a named place's), on its own rows of the lot as a house's.
    if let Some(up) = &place.upper {
        l.shell(s, &up.walls, &up.doors, some_or_empty(&up.windows), depth);
        l.place_all(s, &up.objects, depth);
    }
    // (Its own front door: with flats over it, not theirs.)
    let front = flats_by.get(&si).map(|f| &f.front);
    let door = some_or_empty(&place.doors)
        .iter()
        .find(|d| front.is_none_or(|f| d.x != f.x || d.z != f.z || d.axis != f.axis));
    if let Some(door) = door {
        l.path_to(s, door, None);
        l.porch_over(s, some_or_empty(&place.walls), door);
    }
    for r in some_or_empty(&place.paths) {
        l.out.paths.push(turn.rect(r));
    }
    if let Some(f) = flats_by.get(&si) {
        flats_ways(l, s, f);
    }
}

/// Lays a house lot: the house's floors, path, porch and paving, its driveway, car and garage (or room for one), its rides.
#[allow(clippy::too_many_arguments)]
fn lay_house(
    l: &mut Laying,
    s: &PlotSlot,
    h: Arc<HouseTemplate>,
    turn: &Turner,
    footprint: &dyn Fn(&str) -> [f64; 2],
    living: &HashMap<usize, &HouseholdDraft>,
    player_slot: Option<usize>,
    storeys: f64,
    drive_of: &mut HashMap<usize, Rect>,
    room_for: &mut HashMap<usize, Rect>,
    basement: &mut bool,
) {
    let (content, t, town) = (l.content, l.t, l.town);
    let si = s.index as usize;
    let Dims {
        width: pw,
        depth: pd,
    } = slot_dims(t, s);
    if lay_house_floors(l, s, &h, storeys) {
        *basement = true;
    }
    // A garden path from the front door to the street, and a porch over the door; each house its own paving.
    let mut prng = mulberry32(js::to_uint32(hash(s.x, s.z, 193.0) * 2f64.powi(32)) as f64);
    let looks = path_looks(
        t.r#gen.as_ref().and_then(|g| g.paving.as_ref()),
        h.class.as_deref(),
        &mut || prng.next(),
    );
    let look_name = |k: crate::floorings::PathLook| PATH_LOOKS[k as usize].to_string();
    if let Some(front) = h.doors.first() {
        l.path_to(s, front, looks.map(|x| look_name(x.path)));
        l.porch_over(s, &h.walls, front);
    }
    // A driveway beside the house, crossing the verge to the road: on the side whose line meets its road squarely.
    let side = house_drive(t, s, &h, &town.roads, &l.roads, &footprint);
    let who = living.get(&si).copied();
    let rides =
        |l: &mut Laying, car: bool, drive: Option<&Rect>, garages: &[Rect], room: &[Rect]| {
            let Some(who) = who else { return };
            let defs = rides_for(content, who, car, [s.x, s.z]);
            let front: Vec<Rect> = h
                .doors
                .first()
                .map(|d| rect(d.x, 0.0, 1.0, d.z))
                .into_iter()
                .collect();
            let objects: Vec<Placement> = h
                .objects
                .iter()
                .chain(s.farm.iter().flat_map(|f| &f.objects))
                .cloned()
                .collect();
            let keep: Vec<Rect> = s
                .farm
                .iter()
                .flat_map(|f| f.fields.iter().cloned())
                .chain(room.iter().cloned())
                .collect();
            let posts = front_porch_posts(&h.walls, h.doors.first());
            let lot = RideLot {
                width: pw,
                depth: pd,
                walls: &h.walls,
                doors: &h.doors,
                objects: &objects,
                paths: &front,
                drive,
                garages,
                keep: &keep,
                posts: &posts,
            };
            let placed = place_rides(content, &lot, &defs, &|k| hash(s.x, s.z, 90.0 + k));
            l.place_all(s, &placed, 0.0);
        };
    let Some(side) = side else {
        rides(l, false, None, &[], &[]);
        return;
    };
    let drive = side.r.clone();
    let laid_drive = Rect {
        look: looks.map(|x| look_name(x.drive)),
        ..drive.clone()
    };
    l.lay_path(s, &laid_drive);
    let drive_on_town = turn.rect(&drive);
    drive_of.insert(si, drive_on_town.clone());
    // (Its way across the verge to the road it meets squarely; else to the first road it comes to, and no car.)
    let reaches = match side.meets.filter(|m| m.square) {
        Some(m) => l.verge(s, &laid_drive, DRIVE_REACH, Some(m.road)),
        None => {
            l.verge(s, &laid_drive, DRIVE_REACH, None);
            false
        }
    };
    l.out.drives.push(LaidDrive {
        plot: si,
        flat: None,
        inner: turn.point([drive.x + drive.w / 2.0, drive.d]),
        street: turn.point([drive.x + drive.w / 2.0, 0.0]),
        facing: s.facing,
        meets: side.meets,
    });
    // The household's car on it (the player's always), where it gets onto the road.
    let mine = Some(si) == player_slot;
    let car = if reaches && (living.contains_key(&si) || mine) {
        house_car(&plot_rect(t, s), s.facing, &drive_on_town, mine)
    } else {
        None
    };
    if let Some(car) = car {
        l.out.cars.push(LaidCar {
            plot: si,
            flat: None,
            car,
        });
    }
    // A garage at its inner end, clear of what's in the garden: laid out as the plot is, at the plot's place on
    // the town, then turned onto the town.
    let (ox, oz) = (s.x, s.z);
    let shift = |r: &Rect| rect(r.x + ox, r.z + oz, r.w, r.d);
    let (hx0, hx1) = wall_xs(&h.walls);
    let (hz0, hz1) = wall_zs(&h.walls);
    let bx = Box4 {
        x0: hx0 + ox,
        z0: hz0 + oz,
        x1: hx1 + ox,
        z1: hz1 + oz,
    };
    let things: Vec<Rect> = h
        .objects
        .iter()
        .chain(s.farm.iter().flat_map(|f| &f.objects))
        .map(|o| {
            let [fw, fd] = footprint(&o.def);
            shift(&if o.rot % 2.0 == 0.0 {
                rect(o.x, o.z, fw, fd)
            } else {
                rect(o.x, o.z, fd, fw)
            })
        })
        .collect();
    let lot = rect(ox, oz, pw, pd);
    let walled = !h.walls.is_empty();
    let garage = if walled {
        garage_for(&lot, &bx, &shift(&drive), -1.0, &things)
    } else {
        None
    };
    let on_town = |g: &Box4| turn.rect(&rect(g.x0 - ox, g.z0 - oz, g.x1 - g.x0, g.z1 - g.z0));
    let on_plot = |g: &Box4| {
        rect(
            g.x0 - ox - 0.07,
            g.z0 - oz - 0.07,
            g.x1 - g.x0 + 0.14,
            g.z1 - g.z0 + 0.14,
        )
    };
    if let Some(g) = garage {
        let r = on_town(&g);
        l.out.garages.push(LaidGarage {
            plot: si,
            x0: r.x,
            z0: r.z,
            x1: r.x + r.w,
            z1: r.z + r.d,
        });
        rides(l, car.is_some(), Some(&drive), &[on_plot(&g)], &[]);
    } else {
        // (As Build mode finds it: clear of the things outdoors, not those indoors.)
        let outdoors: Vec<Rect> = things
            .iter()
            .filter(|r| r.x + r.w <= bx.x0 || r.x >= bx.x1 || r.z + r.d <= bx.z0 || r.z >= bx.z1)
            .cloned()
            .collect();
        let room = if walled {
            garage_at(&lot, &bx, &shift(&drive), -1.0, &outdoors)
        } else {
            None
        };
        if let Some(g) = &room {
            room_for.insert(si, on_town(g));
        }
        let room: Vec<Rect> = room.iter().map(on_plot).collect();
        rides(l, car.is_some(), Some(&drive), &[], &room);
    }
}

/// Lays a house's storeys and basement and their rooms' floors; true if it has a basement.
fn lay_house_floors(l: &mut Laying, s: &PlotSlot, h: &HouseTemplate, storeys: f64) -> bool {
    let depth = l.town.depth;
    let mut on_basement = false;
    l.shell(s, &h.walls, &h.doors, some_or_empty(&h.windows), 0.0);
    l.place_all(s, &h.objects, 0.0);
    // The storey above, on its own rows of the lot.
    if let Some(up) = &h.upper {
        l.shell(s, &up.walls, &up.doors, some_or_empty(&up.windows), depth);
        l.place_all(s, &up.objects, depth);
    }
    // The basement, on the rows after every storey's.
    if let Some(b) = &h.basement {
        l.shell(
            s,
            &b.walls,
            &b.doors,
            some_or_empty(&b.windows),
            storeys * depth,
        );
        l.place_all(s, &b.objects, storeys * depth);
        on_basement = true;
    }
    l.lay(
        s,
        h.class.as_deref(),
        &[
            (h.rooms.as_deref(), 0.0, false),
            (
                h.upper.as_ref().and_then(|u| u.rooms.as_deref()),
                depth,
                false,
            ),
            (
                h.basement.as_ref().and_then(|b| b.rooms.as_deref()),
                storeys * depth,
                true,
            ),
        ],
        0.0,
    );
    on_basement
}

/// The town's layout once every lot is laid: crowded trees dropped, each lot's built box, the garden fences.
fn finish_layout(
    l: Laying,
    barns: &[Rect],
    drive_of: &HashMap<usize, Rect>,
    room_for: &HashMap<usize, Rect>,
    storeys: f64,
    basement: bool,
) -> TownLayout {
    let (content, town) = (l.content, l.town);
    let depth = town.depth;
    let mut out = l.out;
    drop_crowded_trees(content, &out.walls, &mut out.objects, depth);
    // (Each lot's house, place or building: its walls' box on the ground, a farm's barn left out.)
    let in_barn = |w: &Wall| {
        barns.iter().any(|r| {
            w[0].min(w[2]) >= r.x
                && w[0].max(w[2]) <= r.x + r.w
                && w[1].min(w[3]) >= r.z
                && w[1].max(w[3]) <= r.z + r.d
        })
    };
    let kept: Vec<Wall> = out.walls.iter().filter(|w| !in_barn(w)).copied().collect();
    let box_in = walls_box(&kept, depth);
    out.built = out
        .plots
        .iter()
        .map(|p| {
            box_in(&rect(p.x, p.z, p.w, p.d)).map(|b| rect(b[0], b[1], b[2] - b[0], b[3] - b[1]))
        })
        .collect();
    out.fences = garden_fences_of(content, town, &out, drive_of, room_for, barns);
    out.facing = town.slots.iter().map(|s| s.facing).collect();
    out.storeys = storeys;
    out.basement = basement;
    out
}

/// A building's paths and the path to its street door.
fn flats_ways(l: &mut Laying, s: &PlotSlot, f: &FlatsTemplate) {
    let turn = turn_onto(l.t, s);
    for r in &f.paths {
        l.out.paths.push(turn.rect(r));
    }
    l.path_to(s, &f.front, None);
}

/// The box of the ground storey's `walls` (those under `depth`) inside a rectangle, as [x0, z0, x1, z1] (sim-core
/// `house_bounds`), None where none is.
fn walls_box(walls: &[Wall], depth: f64) -> impl Fn(&Rect) -> Option<[f64; 4]> + '_ {
    // (The walls by the 16 m cell their first corner is in.)
    let mut cells: HashMap<(i64, i64), Vec<&Wall>> = HashMap::new();
    for w in walls {
        if w[1].max(w[3]) > depth {
            continue;
        }
        let k = (
            (w[0].min(w[2]) / 16.0).floor() as i64,
            (w[1].min(w[3]) / 16.0).floor() as i64,
        );
        cells.entry(k).or_default().push(w);
    }
    move |r: &Rect| {
        let mut bx: Option<[f64; 4]> = None;
        for cx in (r.x / 16.0).floor() as i64..=((r.x + r.w) / 16.0).floor() as i64 {
            for cz in (r.z / 16.0).floor() as i64..=((r.z + r.d) / 16.0).floor() as i64 {
                for &&[x0, z0, x1, z1] in cells.get(&(cx, cz)).into_iter().flatten() {
                    if x0.min(x1) < r.x
                        || x0.max(x1) > r.x + r.w
                        || z0.min(z1) < r.z
                        || z0.max(z1) > r.z + r.d
                    {
                        continue;
                    }
                    let (ax, az, bxx, bz) = (x0.min(x1), z0.min(z1), x0.max(x1), z0.max(z1));
                    bx = Some(match bx {
                        Some(b) => [b[0].min(ax), b[1].min(az), b[2].max(bxx), b[3].max(bz)],
                        None => [ax, az, bxx, bz],
                    });
                }
            }
        }
        bx
    }
}

/// The porch over a layout's front door (plot coordinates), turned onto the town: where the door stands in the front
/// of the box of its walls (sim-core `porches.rs`). On the door's street side.
pub fn front_porch(walls: &[Wall], front: &Door, turn: &Turner, plot: f64) -> Option<PorchInfo> {
    if !porched_front(walls, front) {
        return None;
    }
    let e = turn.edge(front, 0.0);
    // The way out of the door (towards the street, -z on the plot), turned.
    let [ax, az] = turn.point([front.x + 0.5, front.z]);
    let [bx, bz] = turn.point([front.x + 0.5, front.z - 1.0]);
    let sign = |v: f64| {
        if v > 0.0 {
            1.0
        } else if v < 0.0 {
            -1.0
        } else {
            v
        }
    };
    Some(if e.axis == Axis::X {
        PorchInfo {
            plot,
            axis: EdgeAxis::H,
            x: e.x,
            z: e.z,
            out: sign(bz - az),
        }
    } else {
        PorchInfo {
            plot,
            axis: EdgeAxis::V,
            x: e.x,
            z: e.z,
            out: sign(bx - ax),
        }
    })
}

/// Whether a layout's front door gets a porch: in a wall along x at the front of the box of its walls.
fn porched_front(walls: &[Wall], front: &Door) -> bool {
    if front.axis != Axis::X || walls.is_empty() {
        return false;
    }
    let (x0, x1) = wall_xs(walls);
    let (z0, _) = wall_zs(walls);
    front.z == z0 && front.x >= x0 && front.x < x1
}

/// The tiles the posts of the porch over a layout's front door stand on (plot coordinates), where it has one.
pub fn front_porch_posts(walls: &[Wall], front: Option<&Door>) -> Vec<[f64; 2]> {
    match front {
        Some(f) if porched_front(walls, f) => vec![[f.x - 1.0, f.z - 2.0], [f.x + 1.0, f.z - 2.0]],
        _ => Vec::new(),
    }
}

/// Takes out the trees whose crowns would grow into a house, their own lot's or a neighbour's (content `crown`,
/// `crown_clear`): the town's ground-storey walls (those below `depth` are upper storeys and the basement).
pub fn drop_crowded_trees(
    content: &Content,
    walls: &[Wall],
    objects: &mut Vec<Placement>,
    depth: f64,
) {
    let crown_of = |def: &str| content.object(def).and_then(|o| o.crown).unwrap_or(0.0);
    if !objects.iter().any(|o| crown_of(&o.def) > 0.0) {
        return;
    }
    let edges = unit_edges(walls.iter().filter(|w| w[1].max(w[3]) <= depth));
    // Only the walls round each tree are looked at.
    let mut near: HashMap<(i64, i64), Vec<Edge>> = HashMap::new();
    for e in edges {
        near.entry(((e.xf() / 8.0).floor() as i64, (e.zf() / 8.0).floor() as i64))
            .or_default()
            .push(e);
    }
    let mut i = objects.len();
    while i > 0 {
        i -= 1;
        let o = &objects[i];
        let def = content.object(&o.def);
        let crown = def.and_then(|d| d.crown).unwrap_or(0.0);
        if crown <= 0.0 || o.z >= depth {
            continue;
        }
        let (fw, fd) = def.and_then(|d| d.footprint).unwrap_or((1.0, 1.0));
        let (w, d) = if o.rot % 2.0 != 0.0 {
            (fd, fw)
        } else {
            (fw, fd)
        };
        let (cx, cz) = (o.x + w / 2.0, o.z + d / 2.0);
        let (kx, kz) = ((cx / 8.0).floor() as i64, (cz / 8.0).floor() as i64);
        let round = (-1..=1)
            .flat_map(|dz| (-1..=1).map(move |dx| (kx + dx, kz + dz)))
            .flat_map(|k| near.get(&k).into_iter().flatten().copied());
        if !crown_clear(round, cx, cz, crown) {
            objects.remove(i);
        }
    }
}

fn grect(r: &Rect) -> crate::garage::Rect {
    crate::garage::Rect {
        x: r.x,
        z: r.z,
        w: r.w,
        d: r.d,
    }
}

/// The town's garden fences, hedges and field fences, from its layout (the player's lot's too: theirs to change).
fn garden_fences_of(
    content: &Content,
    town: &NeighbourhoodDraft,
    layout: &TownLayout,
    drive_of: &HashMap<usize, Rect>,
    room_for: &HashMap<usize, Rect>,
    barns: &[Rect],
) -> Vec<TownFence> {
    let dd = town.depth;
    // Wall edges on the ground storey (and the edges in front of things, below): no fence there.
    let mut walls: HashSet<(u8, i64, i64)> =
        unit_edges(layout.walls.iter().filter(|w| w[1].max(w[3]) <= dd))
            .into_iter()
            .map(|e| edge_key(if e.h { EdgeAxis::H } else { EdgeAxis::V }, e.xf(), e.zf()))
            .collect();
    // What stands on the ground (not a rug, nor what hangs on a wall or stands on a top), and the garages.
    let mut blockers: Vec<Blocker> = layout
        .garages
        .iter()
        .map(|g| rect(g.x0, g.z0, g.x1 - g.x0, g.z1 - g.z0))
        .chain(barns.iter().cloned())
        .map(|r| Blocker {
            r: grect(&r),
            use_: false,
        })
        .collect();
    for o in &layout.objects {
        if o.z >= dd {
            continue;
        }
        let def = content.object(&o.def);
        if def
            .and_then(|d| d.layer)
            .is_some_and(|l| l != client_base::content_types_a::Layer::Floor)
        {
            continue;
        }
        let (fw, fd) = def.and_then(|d| d.footprint).unwrap_or((1.0, 1.0));
        let (w, d) = if o.rot % 2.0 == 0.0 {
            (fw, fd)
        } else {
            (fd, fw)
        };
        blockers.push(Blocker {
            r: crate::garage::Rect {
                x: o.x,
                z: o.z,
                w,
                d,
            },
            use_: def.is_some_and(|d| !d.interactions.is_empty()),
        });
        // Nor between a thing and the tiles in front of it, nor round one set off its tile's middle.
        let sides = [
            (true, o.z + d, o.x, w),
            (false, o.x + w, o.z, d),
            (true, o.z, o.x, w),
            (false, o.x, o.z, d),
        ];
        for (k, (h, line, from, n)) in sides.into_iter().enumerate() {
            if k as f64 != o.rot % 4.0 && o.offset.is_none() {
                continue;
            }
            let mut i = 0.0;
            while i < n {
                walls.insert(if h {
                    edge_key(EdgeAxis::H, from + i, line)
                } else {
                    edge_key(EdgeAxis::V, line, from + i)
                });
                i += 1.0;
            }
        }
    }
    let plots = town
        .slots
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let p = &layout.plots[i];
            let home = s.kind == SlotKind::House;
            let si = s.index as usize;
            let garage = layout
                .garages
                .iter()
                .find(|g| g.plot == si)
                .map(|g| rect(g.x0, g.z0, g.x1 - g.x0, g.z1 - g.z0))
                .or_else(|| room_for.get(&si).cloned());
            let b = layout.built[i].as_ref();
            FencePlot {
                rect: crate::garage::Rect {
                    x: p.x,
                    z: p.z,
                    w: p.w,
                    d: p.d,
                },
                facing: f64::from(s.facing as u8),
                house: b.filter(|_| home).map(|b| [b.x, b.z, b.x + b.w, b.z + b.d]),
                home,
                drive: drive_of.get(&si).map(grect),
                garage: garage.as_ref().map(grect),
                fenced: true,
            }
        })
        .collect();
    let roads = RoadIndex::new(&town.roads);
    let on_road = |x: f64, z: f64| roads.on_road(x, z, 0.0, None);
    town_fences(&FenceInput {
        plots,
        fields: layout.fields.iter().map(grect).collect(),
        walls,
        blockers,
        paths: layout.paths.iter().map(grect).collect(),
        on_road: Some(&on_road),
    })
}

/// How far (m) a way out of a lot at `x` along its front (plot coordinates; `turn`: the lot's) runs on across the verge
/// till it is on a road (`on_road`): `reach` m at most, over no other lot of `rects` (but lot `own`'s) past 12 m. None:
/// it gets to none.
fn verge_reach(
    turn: &Turner,
    x: f64,
    reach: f64,
    rects: &[Rect],
    own: usize,
    on_road: &dyn Fn(f64, f64) -> bool,
) -> Option<f64> {
    let mut k = 1.0;
    while k <= reach {
        let [px, pz] = turn.point([x, -k + 0.5]);
        if k > 12.0
            && rects
                .iter()
                .enumerate()
                .any(|(i, p)| i != own && px > p.x && px < p.x + p.w && pz > p.z && pz < p.z + p.d)
        {
            return None;
        }
        if on_road(px, pz) {
            return Some(k);
        }
        k += 1.0;
    }
    None
}

/// Where the line of a driveway or a bay `r` (plot coordinates, its street end at z = 0; `turn`: its lot's) meets its
/// road (`drive_meets`).
pub fn line_meets(
    roads: &[RoadPlan],
    index: &RoadIndex,
    turn: &Turner,
    r: &Rect,
) -> Option<DriveMeet> {
    let (a, b) = (
        turn.point([r.x + r.w / 2.0, 0.0]),
        turn.point([r.x + r.w / 2.0, -1.0]),
    );
    drive_meets(roads, index, a, [b[0] - a[0], b[1] - a[1]], DRIVE_REACH)
}

/// A driveway beside a house (`house_drive`) and where its line meets its road.
#[derive(Clone, Debug, PartialEq)]
pub struct HouseDrive {
    pub r: Rect,
    pub meets: Option<DriveMeet>,
}

/// The driveway `layout_town` lays beside house `h` (laid on lot `s`): of the sides it has room for, clear of a farm's
/// fields and farmyard, the one whose line meets its road squarely, else the first. None: no room for one.
pub fn house_drive(
    t: &Templates,
    s: &PlotSlot,
    h: &HouseTemplate,
    roads: &[RoadPlan],
    index: &RoadIndex,
    footprint: &dyn Fn(&str) -> [f64; 2],
) -> Option<HouseDrive> {
    let Dims { width, depth } = slot_dims(t, s);
    let turn = turn_onto(t, s);
    let farmland: Vec<Rect> = s
        .farm
        .iter()
        .flat_map(|f| {
            f.fields.iter().cloned().chain(f.objects.iter().map(|o| {
                let [fw, fd] = footprint(&o.def);
                if o.rot % 2.0 == 0.0 {
                    rect(o.x, o.z, fw, fd)
                } else {
                    rect(o.x, o.z, fd, fw)
                }
            }))
        })
        .collect();
    let sides: Vec<HouseDrive> = driveways(h, width, depth, footprint, &farmland)
        .into_iter()
        .map(|r| {
            let meets = line_meets(roads, index, &turn, &r);
            HouseDrive { r, meets }
        })
        .collect();
    sides
        .iter()
        .find(|o| o.meets.is_some_and(|m| m.square))
        .or(sides.first())
        .cloned()
}

/// Whether lot `s` (`rects`: every lot's `plot_rect`; `index`: the town's roads') gets a garden path from its front
/// door to a road, as `layout_town` lays it. A lot with no front door needs none.
pub fn reaches_road(
    content: &Content,
    t: &Templates,
    index: &RoadIndex,
    rects: &[Rect],
    s: &PlotSlot,
) -> bool {
    let footprint = footprint_in(content);
    let door: Option<Door> = match s.kind {
        SlotKind::House => house_template(t, &s.template, None)
            .and_then(|h| on_lot(t, &h, s, &footprint).doors.first().cloned()),
        SlotKind::Flats => flats_template(t, &s.template, &[]).map(|f| f.front),
        SlotKind::Shop => t
            .parks
            .iter()
            .find(|q| q.id == s.template)
            .and_then(|p| place_on_lot(t, p, s).doors.and_then(|d| d.first().cloned())),
        _ => None,
    };
    let Some(door) = door else { return true };
    let on_road = |x: f64, z: f64| index.on_road(x, z, 0.0, None);
    verge_reach(
        &turn_onto(t, s),
        door.x + 0.5,
        PATH_REACH,
        rects,
        s.index as usize,
        &on_road,
    )
    .is_some()
}

/// The flats template id of a slot's flats: a flats building's own, or the flats over a named place; '' for none.
pub fn flats_id_of(s: &PlotSlot) -> &str {
    if s.kind == SlotKind::Flats {
        &s.template
    } else {
        s.upper
            .as_deref()
            .filter(|u| u.starts_with("over:"))
            .unwrap_or("")
    }
}

/// How many homes lot `s` holds, read from its ids (no template made): a house's one, a building of flats' flats, the
/// flats over a named place; none on another lot. `farms`: whether a farm counts as a home.
pub fn homes_on(s: &PlotSlot, farms: bool) -> f64 {
    if s.kind == SlotKind::House {
        return if farms || s.lot != Some(LotSize::Farm) {
            1.0
        } else {
            0.0
        };
    }
    flats_in_id(flats_id_of(s))
}

/// A lot's kind as the town file and the structure have it.
pub fn plot_kind_of(s: &PlotSlot) -> PlotKind {
    match s.kind {
        SlotKind::House if s.lot == Some(LotSize::Farm) => PlotKind::Farm,
        SlotKind::House => PlotKind::Home,
        SlotKind::Flats => PlotKind::Flats,
        SlotKind::Shop => PlotKind::Shop,
        SlotKind::Outdoor => PlotKind::Countryside,
        SlotKind::Park => PlotKind::Public,
    }
}

/// What the renderer needs to know about a town's world (it survives save/load in `meta`).
pub fn world_look(town: &NeighbourhoodDraft, fields: &[Rect]) -> Option<WorldLook> {
    let w = town.world.as_ref()?;
    Some(WorldLook {
        kind: w.kind.clone(),
        size: Some(w.size.unwrap_or(WorldSize::Big)),
        landscape: w.landscape.clone(),
        options: w.options.clone(),
        fields: (!fields.is_empty()).then(|| value_of(value(&fields))),
        town_seed: None,
        people_seed: None,
        shaped: None,
        edited: None,
    })
}

/// How `assemble_town` assembles the town file.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AssembleOptions {
    /// `player` is the neighbour household already living at the player's slot.
    pub existing: bool,
    /// The player's home is this flat of the building on their slot.
    pub flat: Option<f64>,
    pub mode: String,
    pub lifespan: String,
}

impl Default for AssembleOptions {
    fn default() -> Self {
        AssembleOptions {
            existing: false,
            flat: None,
            mode: "living".into(),
            lifespan: "normal".into(),
        }
    }
}

fn value<T: serde::Serialize>(v: &T) -> Value {
    serde_json::to_value(v).expect("the town file's parts are JSON")
}

fn rect_json(r: &Rect) -> Value {
    let mut o = json!({ "x": r.x, "z": r.z, "w": r.w, "d": r.d });
    if let Some(l) = &r.look {
        o["look"] = json!(l);
    }
    o
}

/// Builds the simulation's town file. A new player household moves in as household 0, before the neighbours. With
/// `existing`, `player` is the neighbour household already living at `player_slot`: it stays where it is in the list
/// and only becomes the player's. `rand` rolls its dice (who among the neighbours are friends, rivals). Err: nobody
/// lives in the house an existing household is said to.
pub fn assemble_town(
    content: &Content,
    t: &Templates,
    town: &NeighbourhoodDraft,
    player: &HouseholdDraft,
    player_slot: usize,
    opts: &AssembleOptions,
    rand: &mut Rand,
) -> Result<String, String> {
    let AssembleOptions {
        existing,
        flat: player_flat,
        mode,
        lifespan,
    } = opts;
    let existing = *existing;
    let lay = layout_town(
        content,
        t,
        town,
        Some(player_slot),
        (!existing).then_some(player),
        *player_flat,
    );
    let footprint = footprint_in(content);
    if existing
        && !town
            .households
            .iter()
            .any(|h| h.slot as usize == player_slot && h.flat == *player_flat)
    {
        return Err("Nobody lives in that house.".into());
    }
    // Each flat's plot id: after every lot on the ground, in the order the layout filed them.
    let flat_id: HashMap<(usize, usize), usize> =
        lay.flats.iter().map(|f| ((f.of, f.unit), f.id)).collect();
    let plot_of = |slot: usize, flat: Option<f64>| match flat {
        None => slot,
        Some(f) => *flat_id.get(&(slot, f as usize)).unwrap_or(&slot),
    };
    // A new household first, then the neighbours (one of whom may be the player's).
    let mut residents: Vec<Resident> = Vec::new();
    if !existing {
        residents.push(Resident {
            household: player,
            slot: player_slot,
            flat: *player_flat,
            player: true,
        });
    }
    for h in &town.households {
        residents.push(Resident {
            household: &h.household,
            slot: h.slot as usize,
            flat: h.flat,
            player: existing && h.slot as usize == player_slot && h.flat == *player_flat,
        });
    }
    let home = &town.slots[player_slot];
    let empty_lot = player_flat.is_none() && house_template(t, &home.template, None).is_none();
    let households = households_of(
        content, t, town, &residents, existing, mode, empty_lot, &plot_of,
    );
    let (sims, sim_households, mut relationships) =
        sims_of(content, t, town, &lay, &residents, &footprint);
    // Neighbours have history with each other; a newly arrived player household doesn't.
    let newcomers = if existing { 0 } else { player.members.len() };
    let homes: Vec<Pt> = residents
        .iter()
        .map(|r| [town.slots[r.slot].x, town.slots[r.slot].z])
        .collect();
    relationships.extend(neighbour_bonds(
        &sim_households,
        &homes,
        rand,
        newcomers,
        Some(&content.bond_presets),
    ));

    let seed = town
        .seed
        .unwrap_or_else(|| f64::from(js::to_uint32(rand() * 2f64.powi(31))));
    let mut meta = town_meta(town, &lay, seed);
    let drives: Vec<LaidDrive> = lay
        .drives
        .iter()
        .map(|d| LaidDrive {
            plot: plot_of(d.plot, d.flat),
            ..d.clone()
        })
        .collect();
    let cars: Vec<LaidCar> = lay
        .cars
        .iter()
        .map(|c| LaidCar {
            plot: plot_of(c.plot, c.flat),
            ..c.clone()
        })
        .collect();
    let open = open_world_fields(t, town, &drives, &cars, &lay.built);
    if let Some(m) = open.meta {
        meta.extend(m);
    }
    // How the named places' lots look from outside, by plot.
    let looks: serde_json::Map<String, Value> = town
        .slots
        .iter()
        .enumerate()
        .filter_map(|(i, s)| {
            s.dress
                .as_ref()
                .map(|d: &LotLook| (i.to_string(), value(d)))
        })
        .collect();
    if !looks.is_empty() {
        meta.insert("lotLooks".into(), Value::Object(looks));
    }
    // Residents leave town (for work) where its roads lead out of it.
    let exits = open
        .exits
        .unwrap_or_else(|| value(&road_exits(&town.roads, town.width, town.depth)));
    let filed = filed_plots(town, &lay);
    let residents_most = town
        .residents_most
        .unwrap_or_else(|| default_residents_most(sims.len() as f64));
    let mut file = serde_json::Map::new();
    let mut put = |k: &str, v: Value| {
        file.insert(k.to_string(), v);
    };
    put("mode", json!(mode));
    put("lifespan", json!(lifespan));
    put(
        "size",
        value(
            &town
                .world
                .as_ref()
                .and_then(|w| w.size)
                .unwrap_or(WorldSize::Big),
        ),
    );
    put("width", json!(town.width));
    put("depth", json!(town.depth));
    put("storeys", json!(lay.storeys));
    if lay.basement {
        put("basement", json!(true));
    }
    put("walls", value(&lay.walls));
    put("doors", value(&lay.doors));
    put("windows", value(&lay.windows));
    let fences = fence_values(&lay);
    put("fences", Value::Array(fences));
    put(
        "floors",
        Value::Array(
            lay.floors
                .iter()
                .map(|f| json!({ "x": f.x, "z": f.z, "w": f.w, "d": f.d, "covering": f.covering }))
                .collect(),
        ),
    );
    put("objects", value(&lay.objects));
    put("plots", Value::Array(filed));
    put("households", Value::Array(households));
    put("sims", Value::Array(sims));
    put("relationships", value(&relationships));
    put("residentsMost", json!(residents_most));
    put("exits", exits);
    put(
        "garages",
        Value::Array(
            lay.garages
                .iter()
                .map(|g| json!({ "plot": g.plot, "x0": g.x0, "z0": g.z0, "x1": g.x1, "z1": g.z1 }))
                .collect(),
        ),
    );
    put("porches", value(&lay.porches));
    put("roads", value(&town.roads));
    put("areas", value(&open.areas));
    for (k, v) in open.file {
        put(&k, v);
    }
    put("meta", Value::Object(meta));
    Ok(js::stringify(&Value::Object(file)))
}

/// A household moving into the town: a new one, or a neighbour (who may be the player's).
struct Resident<'h> {
    household: &'h HouseholdDraft,
    slot: usize,
    flat: Option<f64>,
    player: bool,
}

/// Each household as filed: name, plot and player, and the funds of all but a new one outside living mode.
#[allow(clippy::too_many_arguments)]
fn households_of(
    content: &Content,
    t: &Templates,
    town: &NeighbourhoodDraft,
    residents: &[Resident],
    existing: bool,
    mode: &str,
    empty_lot: bool,
    plot_of: &dyn Fn(usize, Option<f64>) -> usize,
) -> Vec<Value> {
    let households: Vec<Value> = residents
        .iter()
        .enumerate()
        .map(|(i, r)| {
            let fresh = !existing && i == 0;
            let mut o = json!({ "name": r.household.name.trim(), "plot": plot_of(r.slot, r.flat), "player": r.player });
            if !(fresh && mode != "living") {
                let empty = fresh && empty_lot;
                let slot = &town.slots[r.slot];
                let price = match r.flat {
                    None => home_price(content, t, slot, empty),
                    Some(f) => flat_price(content, t, flats_id_of(slot), f as usize),
                };
                let members: Vec<Member> = r.household.members.iter().map(|m| Member { age: m.age, job: m.job.as_ref() }).collect();
                o["funds"] = json!(household_funds(content, savings_of(content, &members), price, empty));
            }
            o
        })
        .collect();
    households
}

/// The residents as sims at their homes' spawns, the household of each, and the bonds within each household.
fn sims_of(
    content: &Content,
    t: &Templates,
    town: &NeighbourhoodDraft,
    lay: &TownLayout,
    residents: &[Resident],
    footprint: &dyn Fn(&str) -> [f64; 2],
) -> (Vec<Value>, Vec<usize>, Vec<SimBond>) {
    let mut sims: Vec<Value> = Vec::new();
    let mut sim_households: Vec<usize> = Vec::new();
    let mut relationships: Vec<SimBond> = Vec::new();
    for (index, r) in residents.iter().enumerate() {
        let slot = &town.slots[r.slot];
        let template = house_template(t, &slot.template, None);
        // (A flat's household at home behind its own door.)
        let in_flat = r.flat.and_then(|f| {
            lay.flats
                .iter()
                .find(|q| q.of == r.slot && q.unit == f as usize)
        });
        let spawns: Vec<Pt> = match in_flat {
            Some(f) => vec![f.inside],
            None => {
                let turn = turn_onto(t, slot);
                let list = template.map_or_else(
                    || vec![[slot_dims(t, slot).width / 2.0, 1.5]],
                    |h| on_lot(t, &h, slot, &footprint).spawns.clone(),
                );
                list.into_iter().map(|p| turn.point(p)).collect()
            }
        };
        relationships.extend(household_bonds(r.household, sims.len() as f64));
        for (m, spawn) in household_spawns(r.household, index as f64, &spawns)
            .into_iter()
            .enumerate()
        {
            // Their jobs as drafted: the simulation gives them the skills for their grade. Children have none.
            let member = &r.household.members[m];
            let mut o = value(&spawn);
            if let Some(job) = member.job.as_ref().filter(|_| content.is_adult(member.age)) {
                o["job"] = json!({ "career": job.career, "level": job.level });
            }
            sims.push(o);
            sim_households.push(index);
        }
    }
    (sims, sim_households, relationships)
}

/// The town file's `meta` before the open world's: kind, name, roads, greens, paths, facing, seed, world look.
fn town_meta(
    town: &NeighbourhoodDraft,
    lay: &TownLayout,
    seed: f64,
) -> serde_json::Map<String, Value> {
    let mut meta = serde_json::Map::new();
    meta.insert("kind".into(), json!("town"));
    meta.insert("name".into(), json!(town.name));
    meta.insert("roads".into(), value(&town.roads));
    meta.insert("greens".into(), value(&town.greens));
    meta.insert(
        "paths".into(),
        Value::Array(lay.paths.iter().map(rect_json).collect()),
    );
    meta.insert("facing".into(), value(&lay.facing));
    meta.insert("seed".into(), json!(seed));
    if let Some(w) = world_look(town, &lay.fields) {
        meta.insert("world".into(), value(&w));
    }
    meta.insert("gardenFences".into(), json!(true));
    meta
}

/// Every plot as filed: the lots on the ground with their opening hours, then every flat.
fn filed_plots(town: &NeighbourhoodDraft, lay: &TownLayout) -> Vec<Value> {
    // A public lot's opening hours, as its place has them.
    let hours: HashMap<i64, Value> = town
        .open
        .iter()
        .flat_map(|o| o.places.iter().flatten())
        .filter_map(|p| p.hours.as_ref().map(|h| (p.plot as i64, value(h))))
        .collect();
    let mut filed: Vec<Value> = lay
        .plots
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let mut o = json!({
                "name": p.name, "x": p.x, "z": p.z, "w": p.w, "d": p.d, "public": p.public, "entry": p.entry, "storeys": p.storeys,
                "area": town.slots[i].area.unwrap_or(0.0), "kind": value(&plot_kind_of(&town.slots[i])),
            });
            if let Some(h) = hours.get(&(i as i64)) {
                o["hours"] = h.clone();
            }
            o
        })
        .collect();
    // Then every flat, a plot of its own on its storey inside its building's lot (`of`), entered by the building's street door.
    for f in &lay.flats {
        let s = &town.slots[f.of];
        filed.push(json!({
            "name": f.name, "x": f.rect.x, "z": f.rect.z, "w": f.rect.w, "d": f.rect.d, "public": false, "entry": f.entry, "storeys": 1,
            "area": s.area.unwrap_or(0.0), "kind": "flat", "of": f.of, "storey": f.storey, "door": f.door, "inside": f.inside,
        }));
    }
    filed
}

/// The garden fences as filed: runs of line and style, gates marked.
fn fence_values(lay: &TownLayout) -> Vec<Value> {
    let fences: Vec<Value> = fence_runs(&lay.fences)
        .iter()
        .map(|f| {
            let mut o = json!({ "line": f.line, "style": f.style });
            if f.gate {
                o["gate"] = json!(true);
            }
            o
        })
        .collect();
    fences
}

/// A driveway's line meets its road no further from square than this: the cosine of the angle between it and the
/// road's side (sim-core `cars::OBLIQUE` is 0.5, and a little to spare).
pub const DRIVE_SQUARE: f64 = 0.55;

/// Whether a house on lot `u` at `at` (on `roads`, `index` their index) has a driveway whose line meets a road
/// squarely (`drive_meets`), or no room for one.
pub fn drives_out(
    roads: &[RoadPlan],
    index: &RoadIndex,
    t: &Templates,
    u: &Unplaced,
    at: At,
    footprint: &dyn Fn(&str) -> [f64; 2],
) -> bool {
    let house = if u.kind == SlotKind::House {
        house_template(t, &u.template, None)
    } else {
        None
    };
    let Some(house) = house else { return true };
    let Dims { width, depth } = slot_dims(t, u);
    let sides = driveways(
        &on_lot(t, &house, u, footprint),
        width,
        depth,
        footprint,
        &[],
    );
    let turn = turner(at.x, at.z, width, depth, at.facing as u8);
    sides.is_empty()
        || sides.iter().any(|r| {
            let (a, b) = (
                turn.point([r.x + r.w / 2.0, 0.0]),
                turn.point([r.x + r.w / 2.0, -1.0]),
            );
            drive_meets(roads, index, a, [b[0] - a[0], b[1] - a[1]], DRIVE_REACH)
                .is_some_and(|m| m.square)
        })
}

/// Where a driveway meets its road (`drive_meets`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DriveMeet {
    pub road: usize,
    /// How far along the road (m), where the driveway's line gets nearest its middle.
    pub s: f64,
    /// Whether it meets the road squarely enough for a car to turn onto it (`DRIVE_SQUARE`).
    pub square: bool,
}

/// Where a driveway's line, on from its end at the plot's edge (`street`, running `way`), first comes onto a road a
/// car can drive (not a trail), within `reach` m: that road, how far along it the line gets nearest its middle, and
/// whether it meets it squarely there (sim-core `Bay::new`). None: none.
pub fn drive_meets(
    list: &[RoadPlan],
    roads: &RoadIndex,
    street: Pt,
    way: Pt,
    reach: f64,
) -> Option<DriveMeet> {
    let at = |k: f64| [street[0] + way[0] * k, street[1] + way[1] * k];
    let widest = list.iter().fold(0f64, |m, r| m.max(r.width));
    let mut k = 0.5;
    while k <= reach {
        let [x, z] = at(k);
        let mut on: Option<(usize, f64)> = None;
        for (road, hit) in roads.around(x, z, widest / 2.0) {
            if list[road].kind == Some(RoadKind::Trail)
                || hit.dist > list[road].width / 2.0
                || on.is_some_and(|o| o.1 <= hit.dist)
            {
                continue;
            }
            on = Some((road, hit.dist));
        }
        let Some((road, dist)) = on else {
            k += 0.5;
            continue;
        };
        // On it: on along the line while that takes it nearer the road's middle.
        let width = list[road].width;
        let (mut best, mut kb) = (dist, k);
        let mut j = k + 0.25;
        while j <= k + width {
            let [x, z] = at(j);
            let d = roads.distance(road, x, z, Some(width));
            if d >= best {
                break;
            }
            (best, kb) = (d, j);
            j += 0.25;
        }
        let [x, z] = at(kb);
        let s = roads.along(road, x, z);
        let [tx, tz] = segment_way(&list[road].points, s);
        return Some(DriveMeet {
            road,
            s,
            square: (tx * way[1] - tz * way[0]).abs() >= DRIVE_SQUARE,
        });
    }
    None
}

/// The way a polyline's segment at arc length `s` runs (a unit direction; as sim-core `Road::tangent`).
pub fn segment_way(pts: &[Pt], s: f64) -> Pt {
    let ls = lengths(pts);
    let mut i = 1;
    while i < pts.len() - 1 && ls[i] <= s {
        i += 1;
    }
    let (a, b) = (pts[i - 1], pts[i]);
    let h = pmath::hypot(b[0] - a[0], b[1] - a[1]);
    let l = if h == 0.0 { 1.0 } else { h };
    [(b[0] - a[0]) / l, (b[1] - a[1]) / l]
}

/// The road a driveway with no way onto one leads to and how far along it (m): the road nearest the end of it at the
/// plot's edge (`street`), passing over a trail nearer it. None: none within 24 m.
fn nearest_road(list: &[RoadPlan], roads: &RoadIndex, street: Pt) -> Option<(usize, f64)> {
    let mut near: Vec<(usize, crate::roads::Around)> = roads
        .around(street[0], street[1], 24.0)
        .into_iter()
        .filter(|(r, _)| list[*r].kind != Some(RoadKind::Trail))
        .collect();
    near.sort_by(|x, y| {
        x.1.dist
            .partial_cmp(&y.1.dist)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    near.first().map(|(r, a)| (*r, a.s))
}

/// The paved ground of the lots (`WorldMeta.paving`): the open ground of a named place's or a flats building's lot
/// whose middle is in a town's centre (`court`), a flats building's front strip elsewhere (`court`), and a workshop's
/// open ground anywhere (`yard`). `built`: each lot's walls' box on the ground.
pub fn lot_paving(
    t: &Templates,
    town: &NeighbourhoodDraft,
    built: &[Option<Rect>],
) -> Vec<PavedPiece> {
    let centres: Vec<&Vec<Pt>> = town
        .open
        .iter()
        .flat_map(|o| o.centre.iter().flatten())
        .map(|c| &c.poly)
        .collect();
    let mut out = Vec::new();
    for s in &town.slots {
        let flats = s.kind == SlotKind::Flats;
        let workshop = s
            .dress
            .as_ref()
            .is_some_and(|d| d.use_ == client_base::protocol_town::BuildingUse::Workshop);
        if !flats && !(s.kind == SlotKind::Shop && s.dress.is_some()) {
            continue;
        }
        let ll = plot_rect(t, s);
        let in_centre = centres
            .iter()
            .any(|poly| inside(poly, ll.x + ll.w / 2.0, ll.z + ll.d / 2.0));
        if !in_centre && !flats && !workshop {
            continue;
        }
        let b = built.get(s.index as usize).cloned().flatten();
        // (Round the building: before it, behind it, and either side of it.)
        let parts: Vec<Rect> = match &b {
            None => vec![ll.clone()],
            Some(b) => vec![
                rect(ll.x, ll.z, ll.w, b.z - ll.z),
                rect(ll.x, b.z + b.d, ll.w, ll.z + ll.d - b.z - b.d),
                rect(ll.x, b.z, b.x - ll.x, b.d),
                rect(b.x + b.w, b.z, ll.x + ll.w - b.x - b.w, b.d),
            ],
        };
        // (Out of the centre, a flats building's front strip only: the part on its road's side.)
        let front = [0, 3, 1, 2][s.facing as usize];
        let kept: Vec<Rect> = if in_centre || workshop {
            parts
        } else if b.is_some() {
            vec![parts[front].clone()]
        } else {
            vec![]
        };
        for r in kept {
            if r.w > 0.0 && r.d > 0.0 {
                out.push(PavedPiece {
                    kind: if workshop {
                        PavedKind::Yard
                    } else {
                        PavedKind::Court
                    },
                    poly: rect_poly(&r),
                    plot: Some(s.index),
                });
            }
        }
    }
    out
}

/// The town file's open-world fields (`openWorldFields`): its areas, the driveways and cars, the typed exits, the
/// rest of the file (`file`) and of its `meta`.
struct OpenFields {
    areas: Vec<TownArea>,
    exits: Option<Value>,
    file: Vec<(String, Value)>,
    meta: Option<serde_json::Map<String, Value>>,
}

fn open_world_fields(
    t: &Templates,
    town: &NeighbourhoodDraft,
    drives: &[LaidDrive],
    cars: &[LaidCar],
    built: &[Option<Rect>],
) -> OpenFields {
    let areas: Vec<TownArea> = match &town.open {
        Some(o) => o.areas.clone(),
        None => vec![value_of(
            json!({ "name": town.name, "kind": "hamlet", "x": 0, "z": 0, "w": town.width, "d": town.depth }),
        )],
    };
    let roads = RoadIndex::new(&town.roads);
    let r2 = |v: f64| js::round(v * 100.0) / 100.0;
    let r3 = |v: f64| js::round(v * 1000.0) / 1000.0;
    let at_s = |road: usize, s: f64| {
        point_at(
            &town.roads[road].points,
            s,
            &lengths(&town.roads[road].points),
        )
        .p
    };
    // Where each driveway meets the road it leads to (not a trail), the way it runs to it, and the way out along it.
    let mut streets: HashMap<usize, f64> = HashMap::new();
    let filed: Vec<Value> = drives
        .iter()
        .map(|d| {
            let fc = d.facing as u8;
            let across = if fc == 1 { -1.0 } else if fc == 3 { 1.0 } else { 0.0 };
            let road = d.meets.map(|m| (m.road, m.s)).or_else(|| nearest_road(&town.roads, &roads, d.street));
            let at = road.map_or(d.street, |(r, s)| at_s(r, s));
            let mut o = json!({ "plot": d.plot, "x": r2(d.inner[0]), "z": r2(d.inner[1]), "front": if fc == 0 { -1.0 } else if fc == 2 { 1.0 } else { 0.0 } });
            if across != 0.0 {
                o["frontX"] = json!(across);
            }
            o["street"] = json!(r2(at[1]));
            if let Some((r, s)) = road {
                o["road"] = json!(r);
                o["s"] = json!(r2(s));
            }
            streets.entry(d.plot).or_insert(r2(at[1]));
            o
        })
        .collect();
    let parked: Vec<Value> = cars
        .iter()
        .map(|c| {
            let p = &c.car;
            json!({
                "plot": c.plot, "x": r3(p.x), "z": r3(p.z), "yaw": r3(p.yaw), "street": streets.get(&c.plot).copied().unwrap_or(r3(p.z)),
                "len": p.len, "wid": p.wid, "body": p.body, "paint": p.paint,
            })
        })
        .collect();
    let Some(open) = &town.open else {
        return OpenFields {
            areas,
            exits: None,
            file: vec![
                ("drives".into(), Value::Array(filed)),
                ("cars".into(), Value::Array(parked)),
            ],
            meta: None,
        };
    };
    let ways: Vec<RoadPlan> = town
        .roads
        .iter()
        .filter(|r| r.kind != Some(RoadKind::Trail))
        .cloned()
        .collect();
    let exits: Vec<Value> = road_exits(&ways, town.width, town.depth)
        .iter()
        .map(|[x, z]| json!({ "x": x, "z": z, "kind": "road" }))
        .collect();
    let paving = lot_paving(t, town, built);
    // The bays as the draft lays them, but any by a driveway as laid now: sim-core `by_a_mouth`, `parking::Drives`.
    let lines = crate::parking::Drives::new(
        drives
            .iter()
            .filter_map(|d| {
                d.meets.map(|m| DriveLine {
                    inner: d.inner,
                    mouth: at_s(m.road, m.s),
                })
            })
            .collect(),
    );
    let kept: Vec<_> = open
        .parking
        .iter()
        .filter(|b| clear_of(std::slice::from_ref(*b), &lines))
        .collect();
    let mut used: Vec<f64> = kept.iter().filter_map(|b| b.park).collect();
    used.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    used.dedup();
    let parking: Vec<Value> = kept
        .iter()
        .map(|b| {
            let mut b = (*b).clone();
            b.park = b
                .park
                .map(|p| used.iter().position(|u| *u == p).unwrap() as f64);
            value(&b)
        })
        .collect();
    let car_parks: Vec<Value> = used
        .iter()
        .map(|&k| {
            value(
                &open
                    .car_parks
                    .as_ref()
                    .expect("bays in a car park have its car parks")[k as usize],
            )
        })
        .collect();
    // (The motorway's ground where it lies on the land, and its ramps': nobody on foot there.)
    let blocked = walker_blocked(&town.roads, town.width as usize, town.depth as usize);
    let mut terrain = json!({ "water": open.water });
    if let Some(b) = blocked {
        terrain["blocked"] = value(&rle(&b));
    }
    let mut file = vec![("terrain".to_string(), terrain)];
    if !parking.is_empty() {
        file.push(("parking".into(), Value::Array(parking)));
    }
    if !car_parks.is_empty() {
        file.push(("carParks".into(), Value::Array(car_parks)));
    }
    file.push(("drives".into(), Value::Array(filed)));
    file.push(("cars".into(), Value::Array(parked)));
    let mut meta = serde_json::Map::new();
    meta.insert("zones".into(), value(&open.zones));
    meta.insert("pads".into(), value(&open.pads));
    meta.insert("areas".into(), value(&areas));
    if let Some(p) = &open.places {
        meta.insert("places".into(), value(p));
    }
    if let Some(c) = &open.centre {
        meta.insert("centre".into(), value(c));
    }
    if !paving.is_empty() {
        meta.insert("paving".into(), value(&paving));
    }
    if let Some(r) = &open.relief {
        meta.insert("relief".into(), value(r));
    }
    if let Some(land) = open
        .land
        .as_ref()
        .filter(|l| l.edited || l.seeded == "follow")
    {
        meta.insert("land".into(), value(&encode_land(land, None)));
    }
    OpenFields {
        areas,
        exits: Some(Value::Array(exits)),
        file,
        meta: Some(meta),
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

    /// A Rust value's canonical hash against the golden's, with its canonical JSON written where `G06_FULL` says.
    pub(crate) struct Check {
        bad: Vec<String>,
        full: Vec<String>,
    }

    impl Check {
        pub(crate) fn new() -> Check {
            Check {
                bad: vec![],
                full: vec![],
            }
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
            self.full.push(format!("{label}\t{s}"));
        }
        /// `got` against the golden's part `want`, to the bit (re-recorded with `BLESS=1`).
        pub(crate) fn same<T: serde::Serialize>(&mut self, label: &str, got: T, want: &Value) {
            if let Err(got) = crate::bless::held(serde_json::to_value(got).unwrap(), want) {
                self.bad.push(format!("{label}: {got} != {want}"));
            }
        }
        pub(crate) fn done(self, file: &str) {
            crate::bless::done();
            if let Ok(dir) = std::env::var("G06_FULL") {
                std::fs::write(format!("{dir}.{file}"), self.full.join("\n") + "\n").unwrap();
            }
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

#[cfg(test)]
mod tests {
    use super::fixtures::*;
    use super::*;
    use crate::household::random_household;
    use crate::people::{People, fill_town, homes_of, offered, people_streams, populate};
    use serde_json::Value;

    fn n(v: &Value) -> f64 {
        v.as_f64().unwrap()
    }

    /// The hash of a town file: its canonical JSON.
    fn file_hash(c: &mut Check, label: &str, file: &str, want: &Value) {
        c.text(label, file_canon(file), want);
    }

    fn homes_json(content: &Content, t: &Templates, town: &NeighbourhoodDraft) -> Value {
        Value::Array(
            homes_of(content, t, town)
                .iter()
                .map(|h| {
                    let mut o = json!({ "slot": h.slot, "bedrooms": h.bedrooms, "price": h.price });
                    if let Some(f) = h.flat {
                        o["flat"] = json!(f);
                    }
                    o
                })
                .collect(),
        )
    }

    // ---- the generated worlds' people and town files (seededPeople's, moveIn's and homes' worlds) ----

    #[test]
    fn the_worlds_people_and_town_files_match_the_goldens() {
        let (c, t, p) = (content(), templates(), palettes());
        let mut check = Check::new();
        for w in goldens()["worlds"].as_array().unwrap() {
            let label = w["label"].as_str().unwrap();
            let town = draft(if label.starts_with("hamlet") {
                "hamlet"
            } else {
                "village"
            });
            let streams = people_streams(n(&w["seed"]));
            let first = populate(c, p, t, &town, None, People::Streams(&streams));
            check.text(
                &format!("{label} first"),
                households_text(&first.households, usize::MAX),
                &w["first"],
            );
            let mut o = streams.offer();
            check.same(
                &format!("{label} offer"),
                offered(&first, &mut || o.next(), None),
                &w["offer"],
            );
            let home = vacant_slots(&first)[0].index as usize;
            check.same(&format!("{label} home"), home, &w["home"]);
            let filled = fill_town(c, p, t, &first, home, &streams, &Default::default());
            check.text(
                &format!("{label} filled"),
                households_text(&filled.households, first.households.len()),
                &w["filled"],
            );
            check.canon(
                &format!("{label} shells"),
                &filled.shells.clone().unwrap_or_default(),
                &w["shells"],
            );
            check.canon(
                &format!("{label} homes"),
                &homes_json(c, t, &town),
                &w["homes"],
            );
            let player = random_household(c, p, Some(2), &[], false, &mut {
                let mut r = mulberry32(1.0);
                move || r.next()
            });
            let bonds = |seed: f64| {
                let mut r = mulberry32(seed);
                move || r.next()
            };
            let living = AssembleOptions::default();
            let file = assemble_town(
                c,
                t,
                &filled,
                &player,
                home,
                &living,
                &mut bonds(f64::from(streams.bonds)),
            )
            .unwrap();
            file_hash(&mut check, &format!("{label} file"), &file, &w["file"]);
            let file = assemble_town(
                c,
                t,
                &first,
                &player,
                home,
                &living,
                &mut bonds(f64::from(streams.bonds)),
            )
            .unwrap();
            file_hash(
                &mut check,
                &format!("{label} first file"),
                &file,
                &w["firstFile"],
            );
            if let Some(own) = first.households.iter().find(|h| h.flat.is_none()) {
                let opts = AssembleOptions {
                    existing: true,
                    ..Default::default()
                };
                let file = assemble_town(
                    c,
                    t,
                    &first,
                    &own.household,
                    own.slot as usize,
                    &opts,
                    &mut bonds(3.0),
                )
                .unwrap();
                file_hash(
                    &mut check,
                    &format!("{label} own file"),
                    &file,
                    &w["ownFile"],
                );
            }
            if let Some(own) = first.households.iter().find(|h| h.flat.is_some()) {
                let opts = AssembleOptions {
                    existing: true,
                    flat: own.flat,
                    ..Default::default()
                };
                let file = assemble_town(
                    c,
                    t,
                    &first,
                    &own.household,
                    own.slot as usize,
                    &opts,
                    &mut bonds(3.0),
                )
                .unwrap();
                file_hash(
                    &mut check,
                    &format!("{label} flat own file"),
                    &file,
                    &w["flatOwn"]["file"],
                );
            }
            if !w["flatHome"].is_null() {
                let (slot, flat) = (
                    n(&w["flatHome"]["slot"]) as usize,
                    n(&w["flatHome"]["flat"]),
                );
                let opts = crate::people::FillOptions {
                    avoid: vec![player.name.clone()],
                    flat: Some(flat),
                    ..Default::default()
                };
                let in_flat = fill_town(c, p, t, &first, slot, &streams, &opts);
                check.text(
                    &format!("{label} in flat filled"),
                    households_text(&in_flat.households, first.households.len()),
                    &w["flatHome"]["filled"],
                );
                let opts = AssembleOptions {
                    flat: Some(flat),
                    ..Default::default()
                };
                let file =
                    assemble_town(c, t, &in_flat, &player, slot, &opts, &mut bonds(3.0)).unwrap();
                file_hash(
                    &mut check,
                    &format!("{label} in flat file"),
                    &file,
                    &w["flatHome"]["file"],
                );
            }
            let empty = with_lot(&filled, home, EMPTY_LOT);
            let file =
                assemble_town(c, t, &empty, &player, home, &living, &mut bonds(4.0)).unwrap();
            file_hash(
                &mut check,
                &format!("{label} empty file"),
                &file,
                &w["emptyFile"],
            );
        }
        check.done("worlds");
    }

    // ---- the lots a town puts down ----

    #[test]
    fn the_lots_a_town_puts_down_match_the_goldens() {
        let (c, t) = (content(), templates());
        let mut check = Check::new();
        for g in goldens()["lots"].as_array().unwrap() {
            let label = g["label"].as_str().unwrap();
            let town = draft(if label.contains("village") {
                "village"
            } else {
                "hamlet"
            });
            let spec = crate::world::spec_of(
                crate::world::place_of(g["kind"].as_str().unwrap()),
                &crate::world_options::PartialWorldOptions {
                    town: Some(client_base::protocol_town::TownSize::Village),
                    ..Default::default()
                },
            );
            let mut rng = mulberry32(n(&g["seed"]));
            let rand = &mut || rng.next();
            let wanted = wanted_lots(c, t, &spec, &spec.town, rand, true, &[]);
            check.canon(&format!("{label} wanted"), &wanted, &g["wanted"]);
            let centre = [town.width / 2.0, town.depth / 2.0];
            let ground = Ground::new(
                town.width as usize,
                town.depth as usize,
                &town.roads,
                &town.greens,
            );
            let mut placer = LotPlacer::new(c, t, ground, &town.roads, spec.gaps, true);
            let front = frontage_of(&town.roads, None, centre, rand);
            check.canon(
                &format!("{label} frontage"),
                &front[..front.len().min(400)].to_vec(),
                &g["frontage"],
            );
            check.same(
                &format!("{label} frontage count"),
                front.len(),
                &g["frontageCount"],
            );
            let left = placer.place(&wanted, &front, &town.greens, centre, Some(0.0), true, rand);
            let units = crate::dense::terrace_units(t, 3, 0, rand);
            let row = placer.place_row(&units, &front, Some(0.0));
            let names: Vec<Option<String>> = (0..town.roads.len())
                .map(|i| (i % 2 == 1).then(|| format!("Road {i}")))
                .collect();
            placer.number(&names);
            check.canon(&format!("{label} slots"), &placer.slots, &g["slots"]);
            let placed: Vec<(f64, &Frontage)> =
                placer.placed.iter().map(|(i, f)| (*i as f64, f)).collect();
            check.canon(&format!("{label} placed"), &placed, &g["placed"]);
            check.canon(&format!("{label} left"), &left, &g["left"]);
            check.same(&format!("{label} row"), &row, &g["row"]);
            check.canon(&format!("{label} dropped"), &placer.dropped, &g["dropped"]);
            check.text(
                &format!("{label} ground"),
                mask_text(&placer.ground.mask()),
                &g["ground"],
            );
        }
        check.done("lots");
    }

    /// A mask as the goldens hash it: its runs (`rle`) joined by commas.
    pub(crate) fn mask_text(mask: &[u8]) -> String {
        rle(mask)
            .iter()
            .map(|v| js::number_to_string(*v))
            .collect::<Vec<_>>()
            .join(",")
    }

    // ---- driveways, on the goldens' drafts ----

    /// sim-core `cars::OBLIQUE`: the least cosine of a driveway's line to its road's side.
    const OBLIQUE: f64 = 0.5;

    fn way_at(pts: &[Pt], s: f64) -> Pt {
        let (mut i, mut at) = (1, 0.0);
        while i < pts.len() - 1 {
            let l = pmath::hypot(pts[i][0] - pts[i - 1][0], pts[i][1] - pts[i - 1][1]);
            if at + l > s {
                break;
            }
            at += l;
            i += 1;
        }
        let (a, b) = (pts[i - 1], pts[i]);
        let h = pmath::hypot(b[0] - a[0], b[1] - a[1]);
        let l = if h == 0.0 { 1.0 } else { h };
        [(b[0] - a[0]) / l, (b[1] - a[1]) / l]
    }

    fn off(pts: &[Pt], [x, z]: Pt) -> f64 {
        let mut best = f64::INFINITY;
        for i in 1..pts.len() {
            let ([ax, az], [bx, bz]) = (pts[i - 1], pts[i]);
            let (dx, dz) = (bx - ax, bz - az);
            let l2 = dx * dx + dz * dz;
            let f = (((x - ax) * dx + (z - az) * dz) / if l2 == 0.0 { 1.0 } else { l2 })
                .clamp(0.0, 1.0);
            best = best.min(pmath::hypot(x - ax - f * dx, z - az - f * dz));
        }
        best
    }

    fn points(r: &Value) -> Vec<Pt> {
        serde_json::from_value(r["points"].clone()).unwrap()
    }

    /// What's wrong with the way out of each car's driveway in a town file (none: an empty list).
    fn way_out_problems(file: &Value) -> Vec<String> {
        let roads = file["roads"].as_array().unwrap();
        let rects = file["meta"]["paths"].as_array().unwrap();
        let paved = |q: Pt| {
            rects.iter().any(|r| {
                q[0] >= n(&r["x"]) - 0.05
                    && q[0] <= n(&r["x"]) + n(&r["w"]) + 0.05
                    && q[1] >= n(&r["z"]) - 0.05
                    && q[1] <= n(&r["z"]) + n(&r["d"]) + 0.05
            }) || roads
                .iter()
                .any(|r| r["kind"] != "trail" && off(&points(r), q) <= n(&r["width"]) / 2.0)
        };
        let mut problems = Vec::new();
        for car in file["cars"].as_array().unwrap() {
            let plot = &car["plot"];
            let Some(drive) = file["drives"]
                .as_array()
                .unwrap()
                .iter()
                .find(|d| d["plot"] == *plot)
            else {
                continue;
            };
            if drive["road"].is_null() || drive["s"].is_null() {
                problems.push(format!("plot {plot}: its driveway meets no road"));
                continue;
            }
            let road = &roads[n(&drive["road"]) as usize];
            let way: Pt = if drive["frontX"].as_f64().is_some_and(|v| v != 0.0) {
                [n(&drive["frontX"]), 0.0]
            } else {
                [0.0, n(&drive["front"])]
            };
            let tt = way_at(&points(road), n(&drive["s"]));
            let square = (tt[0] * way[1] - tt[1] * way[0]).abs();
            if square < OBLIQUE {
                problems.push(format!(
                    "plot {plot}: its driveway comes alongside road {} ({square:.2} of square)",
                    drive["road"]
                ));
            }
            let mut k = 0.0;
            loop {
                let q = [n(&car["x"]) + way[0] * k, n(&car["z"]) + way[1] * k];
                if off(&points(road), q) <= n(&road["width"]) / 2.0 {
                    break;
                }
                if k > 40.0 {
                    problems.push(format!(
                        "plot {plot}: its driveway's line doesn't get to its road"
                    ));
                    break;
                }
                if !paved(q) {
                    problems.push(format!(
                        "plot {plot}: grass at {:.1},{:.1} on its way to its road",
                        q[0], q[1]
                    ));
                    break;
                }
                k += 0.25;
            }
        }
        problems
    }

    /// A sample world's town file: its households and the player from `Math.random` seeded
    /// by its seed (past the draws the generator took), the player in the first empty house.
    fn sample_file(c: &mut Check, g: &Value) -> Value {
        let (cn, t, p) = (content(), templates(), palettes());
        let (kind, seed) = (g["kind"].as_str().unwrap(), n(&g["seed"]));
        let label = format!("driveways {kind} {seed}");
        let draft = draft(&format!("{kind} {seed}"));
        let mut rng = mulberry32(seed);
        for _ in 0..n(&g["draws"]) as usize {
            rng.next();
        }
        let rand = &mut || rng.next();
        let town = populate(cn, p, t, &draft, None, People::Rand(rand));
        c.text(
            &format!("{label} households"),
            households_text(&town.households, usize::MAX),
            &g["households"],
        );
        let home = vacant_slots(&town)[0].index as usize;
        c.same(&format!("{label} home"), home, &g["home"]);
        let player = random_household(cn, p, Some(2), &[], false, rand);
        let file = assemble_town(
            cn,
            t,
            &town,
            &player,
            home,
            &AssembleOptions::default(),
            rand,
        )
        .unwrap();
        file_hash(c, &format!("{label} file"), &file, &g["file"]);
        serde_json::from_str(&file).unwrap()
    }

    #[test]
    fn every_car_can_turn_out_of_its_driveway_onto_its_road() {
        let mut check = Check::new();
        for g in goldens()["driveways"].as_array().unwrap() {
            let file = sample_file(&mut check, g);
            assert!(!file["cars"].as_array().unwrap().is_empty());
            assert_eq!(
                way_out_problems(&file),
                Vec::<String>::new(),
                "{} {}",
                g["kind"],
                g["seed"]
            );
        }
        check.done("driveways");
    }

    #[test]
    fn a_driveway_across_a_trail_is_paved_all_the_way_to_its_road() {
        let mut check = Check::new();
        let g = goldens()["driveways"]
            .as_array()
            .unwrap()
            .iter()
            .find(|g| g["kind"] == "forest" && g["seed"] == 320330)
            .unwrap();
        let file = sample_file(&mut check, g);
        let roads = file["roads"].as_array().unwrap();
        let crossing = file["cars"].as_array().unwrap().iter().any(|car| {
            let Some(drive) = file["drives"]
                .as_array()
                .unwrap()
                .iter()
                .find(|d| d["plot"] == car["plot"])
            else {
                return false;
            };
            if drive["road"].is_null() {
                return false;
            }
            let road = &roads[n(&drive["road"]) as usize];
            let way: Pt = if drive["frontX"].as_f64().is_some_and(|v| v != 0.0) {
                [n(&drive["frontX"]), 0.0]
            } else {
                [0.0, n(&drive["front"])]
            };
            let mut k = 0.0;
            while k < 40.0 {
                let q = [n(&car["x"]) + way[0] * k, n(&car["z"]) + way[1] * k];
                if off(&points(road), q) <= n(&road["width"]) / 2.0 {
                    return false;
                }
                if roads
                    .iter()
                    .any(|r| r["kind"] == "trail" && off(&points(r), q) <= n(&r["width"]) / 2.0)
                {
                    return true;
                }
                k += 0.25;
            }
            false
        });
        assert!(
            crossing,
            "no driveway across a trail in forest 320330: find another world that has one"
        );
        assert_eq!(way_out_problems(&file), Vec::<String>::new());
        check.done("trail");
    }

    #[test]
    fn the_driveways_lines_match_the_goldens() {
        let (c, t) = (content(), templates());
        let mut check = Check::new();
        for (k, name) in ["hamlet", "village"].into_iter().enumerate() {
            let town = draft(name);
            let lines: Vec<Value> =
                crate::parking::drive_lines(t, &town.slots, &town.roads, &footprint_in(c))
                    .iter()
                    .map(|l| json!({ "inner": l.inner, "mouth": l.mouth }))
                    .collect();
            assert!(!lines.is_empty());
            check.canon(
                &format!("drive lines {k}"),
                &lines,
                &goldens()["driveLines"][k],
            );
        }
        check.done("lines");
    }

    // ---- small rules ----

    #[test]
    fn a_lot_faces_its_road_and_fronts_it() {
        assert_eq!(facing_from([0.0, 1.0]), Facing::North);
        assert_eq!(facing_from([0.0, -1.0]), Facing::South);
        assert_eq!(facing_from([1.0, 0.5]), Facing::West);
        assert_eq!(facing_from([-1.0, 0.5]), Facing::East);
        let r = fronting(Facing::South, 50.0, 20.0, 10.0, 12.0);
        assert_eq!((r.x, r.z, r.w, r.d), (15.0, 38.0, 10.0, 12.0));
        assert_eq!(
            generated_id(LotSize::Small, -1.0, Some(GardenSize::Tight)),
            "gen:small:4294967295:tight"
        );
        assert_eq!(generated_id(LotSize::Medium, 7.0, None), "gen:medium:7");
    }

    #[test]
    fn homes_on_a_lot_are_read_from_its_ids() {
        let t = templates();
        let town = draft("hamlet");
        for s in &town.slots {
            let made = match s.kind {
                SlotKind::House => f64::from(s.lot != Some(LotSize::Farm)),
                _ if flats_id_of(s).is_empty() => 0.0,
                _ => flats_template(t, flats_id_of(s), &[]).map_or(0.0, |b| b.units.len() as f64),
            };
            assert_eq!(homes_on(s, false), made, "{}", s.name);
        }
        assert!(town.slots.iter().any(|s| s.kind == SlotKind::Flats));
    }
}

#[cfg(test)]
mod measure {
    // `cargo test -p client-worldgen --release measure -- --ignored --nocapture`: the first wave, the second and a town
    // file of the golden hamlet and of a classic dense world.
    use super::fixtures::*;
    use super::*;
    use crate::household::random_household;
    use crate::people::{FillOptions, People, fill_town, people_streams, populate};
    use std::time::Instant;

    #[test]
    #[ignore]
    fn measure() {
        let (c, t, p) = (content(), templates(), palettes());
        for name in ["hamlet", "dense 320329"] {
            let town = draft(name);
            let streams = people_streams(2026.0);
            // (Once to make the houses, as the town worker has them by then.)
            let first = populate(c, p, t, &town, None, People::Streams(&streams));
            let home = vacant_slots(&first)[0].index as usize;
            let filled = fill_town(c, p, t, &first, home, &streams, &FillOptions::default());
            let mut r = mulberry32(1.0);
            let player = random_household(c, p, Some(2), &[], false, &mut || r.next());
            let file = || {
                let mut r = mulberry32(3.0);
                assemble_town(
                    c,
                    t,
                    &filled,
                    &player,
                    home,
                    &AssembleOptions::default(),
                    &mut || r.next(),
                )
                .unwrap()
            };
            file();
            let time = |what: &str, n: u32, f: &dyn Fn()| {
                let at = Instant::now();
                for _ in 0..n {
                    f();
                }
                println!(
                    "{name}: {what} {:.1} ms",
                    at.elapsed().as_secs_f64() * 1000.0 / f64::from(n)
                );
            };
            time("populate", 10, &|| {
                drop(populate(c, p, t, &town, None, People::Streams(&streams)))
            });
            time("fill", 10, &|| {
                drop(fill_town(
                    c,
                    p,
                    t,
                    &first,
                    home,
                    &streams,
                    &FillOptions::default(),
                ))
            });
            time("town file", 10, &|| drop(file()));
        }
    }
}
