//! What the ground is made of at a point, for the footsteps' sound (`audio/surfaces.ts`): read from the world's
//! structure the way the house and the street draw it, with nothing asked of the simulation.
//!
//! Indoors a tile has the floor covering laid on it in Build mode (its finish: wood, tile, carpet, stone), else
//! the floor its room gets by what stands in it (a bathroom and a kitchen tiles, a bedroom carpet, anything else
//! wood). Outdoors a road, its pavement and a path are paving, a patio what was laid on it, the rest grass.

use crate::feed::WorldView;
use client_scene::house::ROOM_FURNITURE;
use client_scene::roads::road_meshes::{road_tiles, town_roads_of};
use std::collections::{HashMap, HashSet};

/// What a floor covering's finish (content `floorCoverings`) sounds like underfoot.
fn finish(f: &str) -> Option<&'static str> {
    Some(match f {
        "wood" | "whitewash" | "parquet" | "laminate" | "cork" => "wood",
        "tile" | "checker" | "hex" | "encaustic" | "marble" | "terrazzo" | "lino" => "tile",
        "carpet" | "sisal" => "carpet",
        "stone" | "concrete" | "pavers" => "paving",
        _ => return None,
    })
}

/// The floor a room gets by its furniture, as the house draws it (`HousePlanner.build`'s `kindOf`).
fn room_floor(defs: Option<&HashSet<String>>) -> &'static str {
    let Some(defs) = defs else { return "wood" };
    let has = |kind: &str| {
        ROOM_FURNITURE
            .iter()
            .find(|(k, _)| *k == kind)
            .is_some_and(|(_, ids)| ids.iter().any(|id| defs.contains(*id)))
    };
    if has("bath") {
        "tile"
    } else if has("living") {
        "wood"
    } else if has("bedroom") && !has("kitchen") {
        "carpet"
    } else if has("kitchen") && !has("bedroom") {
        "tile"
    } else {
        "wood"
    }
}

/// The ground of a world: what is underfoot at a tile point.
pub struct Ground {
    /// The content's floor coverings' finishes, in their order (a tile's covering is an index into them, plus 1).
    finishes: Vec<String>,
    width: f64,
    depth: f64,
    ground_depth: f64,
    rooms: Vec<u16>,
    laid: HashMap<usize, u32>,
    floors: HashMap<u16, &'static str>,
    roads: Option<Vec<u8>>,
    paths: Vec<[f64; 4]>,
    known: bool,
}

impl Ground {
    pub fn new(finishes: Vec<String>) -> Ground {
        Ground {
            finishes,
            width: 0.0,
            depth: 0.0,
            ground_depth: 0.0,
            rooms: Vec::new(),
            laid: HashMap::new(),
            floors: HashMap::new(),
            roads: None,
            paths: Vec::new(),
            known: false,
        }
    }

    pub fn set_world(&mut self, w: Option<&WorldView>) {
        let Some(w) = w else {
            self.known = false;
            return;
        };
        self.known = true;
        self.width = w.width;
        self.depth = w.depth;
        self.ground_depth = w.ground_depth();
        self.rooms.clear();
        self.rooms.extend_from_slice(w.rooms);
        self.laid = w
            .floors
            .unwrap_or_default()
            .iter()
            .map(|[x, z, c]| ((z * w.width + x) as usize, *c as u32))
            .collect();
        // Each room's floor by the furniture that says what it is for.
        let telling: HashSet<&str> = ROOM_FURNITURE
            .iter()
            .flat_map(|(_, ids)| ids.iter().copied())
            .collect();
        let mut defs: HashMap<u16, HashSet<String>> = HashMap::new();
        for o in w.objects {
            if !telling.contains(o.def.as_str()) {
                continue;
            }
            let (mut z, z1) = (o.z, o.z + o.d);
            while z < z1 {
                let mut x = o.x;
                while x < o.x + o.w {
                    let room = if x >= 0.0 && x < w.width && z >= 0.0 && z < w.depth {
                        w.rooms
                            .get((z * w.width + x) as usize)
                            .copied()
                            .unwrap_or(0)
                    } else {
                        0
                    };
                    if room != 0 {
                        defs.entry(room).or_default().insert(o.def.clone());
                    }
                    x += 1.0;
                }
                z += 1.0;
            }
        }
        self.floors = defs
            .iter()
            .map(|(room, set)| (*room, room_floor(Some(set))))
            .collect();
        // (The street's own map of its roads and pavements.)
        self.roads = w.meta.map(|meta| {
            road_tiles(
                &town_roads_of(Some(meta)),
                w.width as usize,
                self.ground_depth as usize,
            )
        });
        self.paths = w
            .meta
            .and_then(|m| m.paths.as_ref())
            .map(|p| p.iter().map(|p| [p.x, p.z, p.w, p.d]).collect())
            .unwrap_or_default();
    }

    /// What is underfoot at tile point (`x`, `z`: the world's rows, a storey's own): `wood`, `tile`, `carpet`,
    /// `grass` or `paving`.
    pub fn at(&self, x: f64, z: f64) -> &'static str {
        if !self.known {
            return "grass";
        }
        let (tx, tz) = (x.floor(), z.floor());
        if !(tx >= 0.0 && tx < self.width && tz >= 0.0 && tz < self.depth) {
            return "grass";
        }
        let i = (tz * self.width + tx) as usize;
        if let Some(c) = self.laid.get(&i).filter(|c| **c > 0)
            && let Some(f) = self.finishes.get(*c as usize - 1).and_then(|f| finish(f))
        {
            return f;
        }
        let room = self.rooms.get(i).copied().unwrap_or(0);
        if room != 0 {
            return self.floors.get(&room).copied().unwrap_or("wood");
        }
        // Outdoors on a storey above the ground: a deck.
        if tz >= self.ground_depth {
            return "wood";
        }
        if self
            .roads
            .as_ref()
            .and_then(|r| r.get(i))
            .is_some_and(|v| *v != 0)
        {
            return "paving";
        }
        for [px, pz, pw, pd] in &self.paths {
            if x >= *px && x < px + pw && z >= *pz && z < pz + pd {
                return "paving";
            }
        }
        "grass"
    }
}
