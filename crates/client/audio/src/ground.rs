//! What the ground is made of at a point, for the footsteps' sound: read from the world's
//! structure the way the house and the street draw it, with nothing asked of the simulation.
//!
//! Indoors a tile has the floor covering laid on it in Build mode (its finish: wood, tile, carpet, stone), else
//! the floor its room gets by what stands in it (a bathroom and a kitchen tiles, a bedroom carpet, anything else
//! wood). Outdoors a road, its pavement and a path are paving, a patio what was laid on it, the rest grass.

use crate::feed::WorldView;
use client_base::protocol_build::ObjectPlacement;
use client_base::protocol_town::RoadPlan;
use client_scene::house::ROOM_FURNITURE;
use client_scene::roads::road_meshes::{road_tiles, town_roads_of};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// What a floor covering's finish (content `floorCoverings`) sounds like underfoot.
fn finish(f: &str) -> Option<&'static str> {
    Some(match f {
        "wood" | "whitewash" | "parquet" | "laminate" | "cork" => "wood",
        "tile" | "checker" | "hex" | "encaustic" | "marble" | "terrazzo" | "lino" => "tile",
        "carpet" | "sisal" => "carpet",
        "stone" | "concrete" | "pavers" | "flagstone" | "slabs" | "hexagons" | "gravel" => "paving",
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

/// Whether two room maps are the same, four tiles at a time (a town's are millions of bytes: a byte at a time is slow).
fn same_rooms(a: &[u16], b: &[u16]) -> bool {
    let words = |c: &[u16; 4]| {
        u64::from(c[0]) | u64::from(c[1]) << 16 | u64::from(c[2]) << 32 | u64::from(c[3]) << 48
    };
    let ((ca, ra), (cb, rb)) = (a.as_chunks::<4>(), b.as_chunks::<4>());
    a.len() == b.len() && ra == rb && ca.iter().zip(cb).all(|(x, y)| words(x) == words(y))
}

/// A world's size (tiles) and roads.
type RoadsOf = ((usize, usize), Option<Vec<RoadPlan>>);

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
    /// What `laid` and `roads` were made of (the world's floor coverings; its size and roads): a world that changed
    /// elsewhere keeps them.
    laid_of: Vec<[f64; 3]>,
    /// The things `floors` was worked out from.
    objects_of: Vec<Rc<ObjectPlacement>>,
    roads_of: Option<RoadsOf>,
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
            laid_of: Vec::new(),
            objects_of: Vec::new(),
            roads_of: None,
        }
    }

    /// The world's structure taken in; whether its size or rooms changed (the room map is another).
    pub fn set_world(&mut self, w: Option<&WorldView>) -> bool {
        let Some(w) = w else {
            self.known = false;
            return false;
        };
        self.known = true;
        let resized = (self.width, self.depth) != (w.width, w.depth);
        self.width = w.width;
        self.depth = w.depth;
        self.ground_depth = w.ground_depth();
        let rooms = resized || !same_rooms(&self.rooms, w.rooms);
        if rooms {
            self.rooms.clear();
            self.rooms.extend_from_slice(w.rooms);
        }
        let floors = w.floors.unwrap_or_default();
        if resized || self.laid_of.as_slice() != floors {
            self.laid = floors
                .iter()
                .map(|[x, z, c]| ((z * w.width + x) as usize, *c as u32))
                .collect();
            self.laid_of = floors.to_vec();
        }
        // Each room's floor by the furniture that says what it is for (again when the rooms or such furniture changed:
        // a list of the same length is looked at by what changed in it).
        let telling: HashSet<&str> = ROOM_FURNITURE
            .iter()
            .flat_map(|(_, ids)| ids.iter().copied())
            .collect();
        let tells = |o: &ObjectPlacement| telling.contains(o.def.as_str());
        // (Only where such furniture stands counts: one in use, its state changed, tells the same.)
        let stands = |a: &ObjectPlacement, b: &ObjectPlacement| {
            a.def == b.def && (a.x, a.z, a.w, a.d) == (b.x, b.z, b.w, b.d)
        };
        let alike = !rooms
            && self.objects_of.len() == w.objects.len()
            && (self.objects_of.iter().zip(w.objects))
                .all(|(a, b)| Rc::ptr_eq(a, b) || stands(a, b) || (!tells(a) && !tells(b)));
        self.objects_of = w.objects.to_vec();
        if !alike {
            let mut defs: HashMap<u16, HashSet<String>> = HashMap::new();
            for o in w.objects.iter().filter(|o| tells(o)) {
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
        }
        // (The street's own map of its roads and pavements.)
        let roads = w.meta.map(|meta| town_roads_of(Some(meta)));
        let size = (w.width as usize, self.ground_depth as usize);
        if self
            .roads_of
            .as_ref()
            .is_none_or(|(s, r)| *s != size || r.as_deref() != roads.as_deref())
        {
            self.roads = roads.as_ref().map(|r| road_tiles(r, size.0, size.1));
            self.roads_of = Some((size, roads.map(Cow::into_owned)));
        }
        self.paths = w
            .meta
            .and_then(|m| m.paths.as_ref())
            .map(|p| p.iter().map(|p| [p.x, p.z, p.w, p.d]).collect())
            .unwrap_or_default();
        rooms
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

#[cfg(test)]
mod tests {
    use super::*;
    use client_base::storeys::StoreyLayout;

    fn world<'a>(version: f64, rooms: &'a [u16], floors: &'a [[f64; 3]]) -> WorldView<'a> {
        WorldView {
            version,
            width: 4.0,
            depth: 4.0,
            layout: StoreyLayout {
                depth: 4.0,
                ..Default::default()
            },
            rooms,
            objects: &[],
            floors: Some(floors),
            meta: None,
        }
    }

    /// A world taken in again follows what changed in it: the coverings laid, and the rooms with a new version.
    #[test]
    fn a_world_taken_in_again_follows_its_changes() {
        let mut g = Ground::new(vec!["carpet".into()]);
        let (none, room) = ([0u16; 16], [1u16; 16]);
        assert!(g.set_world(Some(&world(1.0, &none, &[]))));
        assert_eq!(g.at(1.5, 1.5), "grass");
        assert!(!g.set_world(Some(&world(1.0, &none, &[[1.0, 1.0, 1.0]]))));
        assert_eq!(g.at(1.5, 1.5), "carpet");
        assert!(g.set_world(Some(&world(2.0, &room, &[]))));
        assert_eq!(g.at(1.5, 1.5), "wood");
        assert!(!g.set_world(Some(&world(3.0, &room, &[]))));
    }

    #[test]
    fn room_maps_compare_tile_by_tile() {
        let a = [1u16, 2, 3, 4, 5, 6];
        assert!(same_rooms(&a, &a) && same_rooms(&[], &[]));
        assert!(!same_rooms(&a, &[1, 2, 3, 4, 5, 7]) && !same_rooms(&a, &[1, 2, 3, 9, 5, 6]));
        assert!(!same_rooms(&a, &a[..5]));
    }
}
