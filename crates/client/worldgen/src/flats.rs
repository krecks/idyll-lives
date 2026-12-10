//! Flats: a building of several homes on one lot, each a plot of its own on one storey: a walk-up of 2 or 3 storeys
//! round a stair hall (`flats:<seed>:<storeys>:<wide>[:p]`), the flats over a named place
//! (`over:<place>:<seed>:<storeys>`) and the real storeys above an office or a hall
//! (`floors:<place>:<seed>:<storeys>:<use>`). Each id is seeded: the same id always gives the same building.
//!
//! Everything is in plot coordinates (its street at z = 0) on the ground's rows, as a house layout is. What is
//! made is kept in `FlatsCache`, with the `Templates` it was made from.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use crate::town_types::HouseTemplate;

use client_base::content_types_a::Layer;
use client_base::js;
use client_base::noise::mulberry32;
use client_base::protocol_town::{BuildingUse, LotLook, RoofShape};
use serde::{Deserialize, Serialize};

use crate::housegen::{
    self, Blind, Edge, FlatBases, FlatFrame, FlatPlan, FloorPlan, Rng, StairHallSpec, Tile,
    beside_tiles, generate_flat, place_floor, shuffle, stair_hall, thing_size, thing_tiles,
    unit_edges, walked, wall_runs,
};
use crate::housegen_types::{Furnishing, HouseGenConfig, ObjectInfoMap, residents_key};
use crate::surfaces::front_tile;
use crate::town_types::{
    Axis, Dims, Door, Placement, PlannedRoom, PublicKind, PublicTemplate, Rect, Templates, Wall,
};

mod building;
mod cache;
mod floors_above;
mod over_place;
#[cfg(test)]
mod tests;

use building::*;
use cache::*;
pub use cache::{FlatsCache, flats_template, place_floors};
use floors_above::*;
use over_place::*;

/// A thing a flat keeps though it stands outside it (`unit`: the flat's index in `FlatsTemplate.units`): its letterbox
/// by the street door.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct KeptPlacement {
    #[serde(flatten)]
    pub p: Placement,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<f64>,
}

/// A flat's layout in its building (plot coordinates on the ground's rows): its front door first.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FlatLayout {
    pub class: String,
    pub description: String,
    pub walls: Vec<Wall>,
    pub doors: Vec<Door>,
    pub windows: Vec<Door>,
    pub objects: Vec<Placement>,
    pub rooms: Vec<PlannedRoom>,
}

/// A flat: on `storey`, its rectangle `rect`, `door` the hall's tile before its front door and `inside` the middle of
/// the tile behind it, its bedrooms and its layout, furnished for who lives there.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FlatUnit {
    pub storey: f64,
    pub rect: Rect,
    pub door: [f64; 2],
    pub inside: [f64; 2],
    pub bedrooms: f64,
    pub layout: FlatLayout,
}

/// A parking bay in the front strip, a flat's (`unit`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Bay {
    pub rect: Rect,
    pub unit: f64,
}

/// A building of flats on its lot, or the flats over a named place.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FlatsTemplate {
    pub id: String,
    pub name: String,
    pub description: String,
    pub lot: Dims,
    pub storeys: f64,
    #[serde(rename = "box")]
    pub bx: Rect,
    pub hall: Rect,
    pub front: Door,
    pub entry: [f64; 2],
    pub shell: Vec<FloorPlan>,
    pub units: Vec<FlatUnit>,
    pub bays: Vec<Bay>,
    pub outside: Vec<KeptPlacement>,
    pub paths: Vec<Rect>,
    pub look: LotLook,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ground: Option<PublicTemplate>,
}

/// A named place with real storeys above its ground floor: its layout as `ground` (the stairs added), and each
/// storey above (`floors[0]` is storey 1).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlaceFloors {
    pub id: String,
    pub place: String,
    pub storeys: f64,
    pub ground: PublicTemplate,
    pub floors: Vec<FloorPlan>,
}

/// A flats building as a slot takes it: its template id, its name, its lot's size and its look.
#[derive(Clone, Debug, PartialEq)]
pub struct FlatsSlot {
    pub template: String,
    pub name: String,
    pub w: f64,
    pub d: f64,
    pub dress: LotLook,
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

fn hrect(r: &Rect) -> housegen::Rect {
    housegen::Rect::new(r.x, r.z, r.w, r.d)
}

/// A plot's coordinates onto the town: turned to face `facing` (0 north, 1 west, 2 south, 3
/// east), its corner at (`x`, `z`), `width` × `depth` before turning.
#[derive(Clone, Copy, Debug)]
pub struct Turner {
    pub x: f64,
    pub z: f64,
    pub width: f64,
    pub depth: f64,
    pub facing: u8,
}

/// A plot's `Turner` (`town.rs` re-exports it).
pub fn turner(x: f64, z: f64, width: f64, depth: f64, facing: u8) -> Turner {
    Turner {
        x,
        z,
        width,
        depth,
        facing,
    }
}

impl Turner {
    pub fn point(&self, [px, pz]: [f64; 2]) -> [f64; 2] {
        let Turner {
            x, z, width, depth, ..
        } = *self;
        match self.facing {
            0 => [x + px, z + pz],
            1 => [x + pz, z + width - px],
            2 => [x + width - px, z + depth - pz],
            _ => [x + depth - pz, z + px],
        }
    }
    pub fn rect(&self, rc: &Rect) -> Rect {
        let [ax, az] = self.point([rc.x, rc.z]);
        let [bx, bz] = self.point([rc.x + rc.w, rc.z + rc.d]);
        // (Rounded: a driveway's 9.4 m stays 9.4 m turned round.)
        let r = |v: f64| js::round(v * 1e6) / 1e6;
        rect(
            r(ax.min(bx)),
            r(az.min(bz)),
            r((bx - ax).abs()),
            r((bz - az).abs()),
        )
    }
    /// `lift`: rows to the storey.
    pub fn wall(&self, &[x0, z0, x1, z1]: &Wall, lift: f64) -> Wall {
        let (a, b) = (self.point([x0, z0]), self.point([x1, z1]));
        [a[0], a[1] + lift, b[0], b[1] + lift]
    }
    /// Doors and windows sit on tile edges; turning the plot moves an edge's start corner (and turns its axis a quarter).
    pub fn edge(&self, d: &Door, lift: f64) -> Door {
        let [ax, az] = self.point([d.x, d.z]);
        let [bx, bz] = self.point(if d.axis == Axis::X {
            [d.x + 1.0, d.z]
        } else {
            [d.x, d.z + 1.0]
        });
        if az == bz {
            Door {
                x: ax.min(bx),
                z: az + lift,
                axis: Axis::X,
            }
        } else {
            Door {
                x: ax,
                z: az.min(bz) + lift,
                axis: Axis::Z,
            }
        }
    }
    pub fn place(
        &self,
        o: &Placement,
        footprint: &dyn Fn(&str) -> [f64; 2],
        lift: f64,
    ) -> Placement {
        let [fw, fd] = footprint(&o.def);
        let (w, d) = if o.rot % 2.0 == 0.0 {
            (fw, fd)
        } else {
            (fd, fw)
        };
        let at = self.rect(&rect(o.x, o.z, w, d));
        // Turned with the plot, a thing set off its tile's middle stands off the other way.
        let off = o.offset.map(|[a, b]| match self.facing {
            0 => [a, b],
            1 => [b, -a],
            2 => [-a, -b],
            _ => [-b, a],
        });
        Placement {
            def: o.def.clone(),
            x: at.x,
            z: at.z + lift,
            rot: (o.rot + self.facing as f64) % 4.0,
            turn: o.turn.filter(|&t| t != 0.0),
            offset: off,
            plot: None,
        }
    }
}

/// The id of a building of flats (see the module's note).
pub fn flats_id(seed: f64, storeys: f64, wide: bool, bays: bool) -> String {
    format!(
        "flats:{}:{}:{}{}",
        js::to_uint32(seed),
        js::number_to_string(storeys),
        wide as u8,
        if bays { ":p" } else { "" }
    )
}

/// The id of the flats over a named place of layout `place`.
pub fn over_id(place: &str, seed: f64, storeys: f64) -> String {
    format!(
        "over:{place}:{}:{}",
        js::to_uint32(seed),
        js::number_to_string(storeys)
    )
}

/// The id of a named place of layout `place` with real storeys above it furnished as a `use`'s.
pub fn floors_id(place: &str, seed: f64, storeys: f64, use_: &str) -> String {
    format!(
        "floors:{place}:{}:{}:{use_}",
        js::to_uint32(seed),
        js::number_to_string(storeys)
    )
}

/// `Number(part) || 1`.
fn number_or_one(part: Option<&str>) -> f64 {
    let n = part.map_or(f64::NAN, js::to_number);
    if n == 0.0 || n.is_nan() { 1.0 } else { n }
}

/// The storeys of a building of flats, the flats over a place or a place with floors above it, by its id (1: none).
pub fn storeys_of_id(id: &str) -> f64 {
    let parts: Vec<&str> = id.split(':').collect();
    match parts[0] {
        "flats" => number_or_one(parts.get(2).copied()),
        "over" | "floors" => number_or_one(parts.get(3).copied()),
        _ => 1.0,
    }
}

/// How many flats a building of flats or the flats over a place have, by its id (0: neither).
pub fn flats_in_id(id: &str) -> f64 {
    let parts: Vec<&str> = id.split(':').collect();
    match parts[0] {
        "flats" => storeys_of_id(id) * if parts.get(3) == Some(&"1") { 2.0 } else { 1.0 },
        "over" => storeys_of_id(id) - 1.0,
        _ => 0.0,
    }
}

/// What the flats of a building are called: `Flat 3, Mill Court`.
pub fn flat_name(building: &str, unit: usize) -> String {
    format!("Flat {}, {building}", unit + 1)
}

/// Where a building of flats goes: the town's centre or the rest of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlatsZone {
    Centre,
    Town,
}

/// A building of flats for a lot in `zone`, drawn from `rand`: in the centre mostly three storeys with a flat each
/// side of the hall and no bays, elsewhere mostly two, some narrow, half with bays. None if the content has no flats.
pub fn flats_for(t: &Templates, zone: FlatsZone, rand: &mut Rng) -> Option<FlatsSlot> {
    let centre = zone == FlatsZone::Centre;
    let storeys = if rand() < if centre { 0.75 } else { 0.3 } {
        3.0
    } else {
        2.0
    };
    let wide = rand() < if centre { 0.85 } else { 0.65 };
    let bays = rand() < if centre { 0.2 } else { 0.5 };
    let id = flats_id(
        js::to_uint32(rand() * 2147483648.0) as f64,
        storeys,
        wide,
        bays,
    );
    let b = flats_template(t, &id, &[])?;
    Some(FlatsSlot {
        template: id,
        name: b.name,
        w: b.lot.width,
        d: b.lot.depth,
        dress: b.look,
    })
}

/// The flats over a named place of layout `place`, `storeys` high in all, drawn from `rand`: its id, or None where
/// none fit.
pub fn flats_over_for(t: &Templates, place: &str, storeys: f64, rand: &mut Rng) -> Option<String> {
    let id = over_id(place, js::to_uint32(rand() * 2147483648.0) as f64, storeys);
    flats_template(t, &id, &[]).map(|_| id)
}

/// A named place of layout `place` with real storeys above it, `storeys` high in all, furnished as a `use`'s, drawn
/// from `rand`: its id, or None where none fit.
pub fn floors_for(
    t: &Templates,
    place: &str,
    use_: &str,
    storeys: f64,
    rand: &mut Rng,
) -> Option<String> {
    let id = floors_id(
        place,
        js::to_uint32(rand() * 2147483648.0) as f64,
        storeys,
        use_,
    );
    place_floors(t, &id).map(|_| id)
}

/// The stairs' length (tiles): a flat's door is on the first row past a stair hall's flights, or behind it.
fn stair_len(cfg: &HouseGenConfig, info: &ObjectInfoMap) -> f64 {
    info.get(&cfg.stairs).map_or(4.0, |o| o.footprint[1])
}

/// What a thing costs, as its object's info has it (0: none given).
fn price_in(info: &ObjectInfoMap, def: &str) -> f64 {
    info.get(def).and_then(|o| o.price).unwrap_or(0.0)
}

/// A flat beside a stair hall, in its building: its rectangle `r` (the hall on its +x side if `left`, else on its -x
/// side), from `plan` laid out in its own frame, turned into the building; its front door's tile in the hall and the
/// middle of the one behind it.
fn place_flat(
    plan: &FlatPlan,
    r: &Rect,
    left: bool,
    footprint: &dyn Fn(&str) -> [f64; 2],
) -> (FlatLayout, [f64; 2], [f64; 2]) {
    // Turned as a lot onto a town: its street (the hall) to the east (3) or to the west (1).
    let turn = turner(r.x, r.z, r.d, r.w, if left { 3 } else { 1 });
    let layout = FlatLayout {
        class: plan.class.clone(),
        description: plan.description.clone(),
        walls: plan.walls.iter().map(|w| turn.wall(w, 0.0)).collect(),
        doors: plan.doors.iter().map(|d| turn.edge(d, 0.0)).collect(),
        windows: plan.windows.iter().map(|d| turn.edge(d, 0.0)).collect(),
        objects: plan
            .objects
            .iter()
            .map(|o| turn.place(o, footprint, 0.0))
            .collect(),
        rooms: plan
            .rooms
            .iter()
            .map(|p| {
                let t = turn.rect(&rect(p.x, p.z, p.w, p.d));
                PlannedRoom {
                    kind: p.kind.clone(),
                    x: t.x,
                    z: t.z,
                    w: t.w,
                    d: t.d,
                }
            })
            .collect(),
    };
    let front = &layout.doors[0];
    let (hall_x, home_x) = if left {
        (front.x, front.x - 1.0)
    } else {
        (front.x - 1.0, front.x)
    };
    let (door, inside) = ([hall_x, front.z], [home_x + 0.5, front.z + 0.5]);
    (layout, door, inside)
}
