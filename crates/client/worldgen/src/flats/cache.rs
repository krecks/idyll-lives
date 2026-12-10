//! The caches of built flats: a bounded `Lru` per kind of result, shared through `FlatsCache`.

use super::*;

/// The buildings, the flats' plans and the places with floors made so far, each kept till this many more have been
/// asked for (the least lately asked for dropped first: one asked for again is made again, the same).
const KEEP_BUILDINGS: usize = 1024;
const KEEP_PLANS: usize = 4096;

/// A map that keeps the `most` latest asked for.
pub(super) struct Lru<V> {
    map: HashMap<String, (V, u64)>,
    clock: u64,
    most: usize,
}

impl<V: Clone> Lru<V> {
    fn new(most: usize) -> Self {
        Lru {
            map: HashMap::new(),
            clock: 0,
            most,
        }
    }
    /// The value for `key` (`make` makes it if there is none), kept as the latest asked for.
    fn kept(&mut self, key: String, make: impl FnOnce() -> V) -> V {
        self.clock += 1;
        if let Some(e) = self.map.get_mut(&key) {
            e.1 = self.clock;
            return e.0.clone();
        }
        let v = make();
        self.map.insert(key, (v.clone(), self.clock));
        if self.map.len() > self.most {
            let oldest = self
                .map
                .iter()
                .min_by_key(|(_, (_, at))| *at)
                .map(|(k, _)| k.clone())
                .unwrap();
            self.map.remove(&oldest);
        }
        v
    }
}

/// What the flats made so far keep (see the module's note).
struct Caches {
    bases: FlatBases,
    buildings: Lru<Option<FlatsTemplate>>,
    plans: Lru<Option<FlatPlan>>,
    floors: Lru<Option<PlaceFloors>>,
    /// The generated houses (`town::house_template`), by id and residents.
    houses: Lru<Option<Arc<HouseTemplate>>>,
}

/// The flats a `Templates` has made (its `flats` field): a clone starts with none, as it may be changed.
pub struct FlatsCache(Arc<Mutex<Caches>>);

impl Default for FlatsCache {
    fn default() -> Self {
        FlatsCache(Arc::new(Mutex::new(Caches {
            bases: FlatBases::default(),
            buildings: Lru::new(KEEP_BUILDINGS),
            plans: Lru::new(KEEP_PLANS),
            floors: Lru::new(KEEP_BUILDINGS),
            houses: Lru::new(KEEP_HOUSES),
        })))
    }
}

/// The generated houses kept: a whole world twice over (empty and lived in).
const KEEP_HOUSES: usize = 2048;

impl FlatsCache {
    /// `town::house_template`'s cache: the house `key` names, made by `make` if it isn't kept.
    pub fn kept_house(
        &self,
        key: String,
        make: impl FnOnce() -> Option<Arc<HouseTemplate>>,
    ) -> Option<Arc<HouseTemplate>> {
        {
            let mut c = self.0.lock().unwrap();
            if c.houses.map.contains_key(&key) {
                return c.houses.kept(key, || unreachable!("kept"));
            }
        }
        // (Made without the lock held: making a house may ask for flats.)
        let h = make();
        self.0.lock().unwrap().houses.kept(key, || h)
    }
}

impl Clone for FlatsCache {
    fn clone(&self) -> Self {
        FlatsCache::default()
    }
}

impl std::fmt::Debug for FlatsCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("FlatsCache")
    }
}

/// A building of flats (`flats:`) or the flats over a place (`over:`) by its id, each flat furnished for
/// `residents[i]` (None: nobody lives there yet, furnished as for sale; `Shell`: a shell); the layout is the same for
/// anyone. None if the id makes none.
pub fn flats_template(
    t: &Templates,
    id: &str,
    residents: &[Option<Furnishing>],
) -> Option<FlatsTemplate> {
    let at = format!(
        "{id}#{}",
        residents
            .iter()
            .map(|r| residents_key(r.as_ref()))
            .collect::<Vec<_>>()
            .join("/")
    );
    let mut c = t.flats.0.lock().unwrap();
    let c = &mut *c;
    let (buildings, made) = (&mut c.buildings, (&mut c.bases, &mut c.plans));
    buildings.kept(at, || {
        let parts: Vec<&str> = id.split(':').collect();
        let num = |i: usize| parts.get(i).map_or(f64::NAN, |p| js::to_number(p));
        let mut b = match parts[0] {
            "flats" => flats_building(
                t,
                made,
                num(1),
                num(2),
                parts.get(3) == Some(&"1"),
                parts.get(4) == Some(&"p"),
                residents,
            ),
            "over" => flats_over(
                t,
                made,
                parts.get(1).copied().unwrap_or(""),
                num(2),
                num(3),
                residents,
            ),
            _ => None,
        };
        if let Some(b) = b.as_mut() {
            b.id = id.to_string();
        }
        b
    })
}

/// A named place with real storeys above it (`floors:`) by its id; None if the id makes none.
pub fn place_floors(t: &Templates, id: &str) -> Option<PlaceFloors> {
    let mut c = t.flats.0.lock().unwrap();
    c.floors.kept(id.to_string(), || {
        let parts: Vec<&str> = id.split(':').collect();
        if parts[0] != "floors" {
            return None;
        }
        let num = |i: usize| parts.get(i).map_or(f64::NAN, |p| js::to_number(p));
        floors_above(
            t,
            id,
            parts.get(1).copied().unwrap_or(""),
            num(2),
            num(3),
            parts.get(4).copied().unwrap_or("office"),
        )
    })
}

pub(super) type Made<'a> = (&'a mut FlatBases, &'a mut Lru<Option<FlatPlan>>);

/// A flat's plan in `frame` (kept: the same seed, frame and furnishing give the same flat).
pub(super) fn flat_plan(
    t: &Templates,
    made: &mut Made,
    frame: &FlatFrame,
    seed: f64,
    residents: Option<&Furnishing>,
) -> Option<FlatPlan> {
    let at = format!(
        "{}:{:?}#{}",
        js::number_to_string(seed),
        frame,
        residents_key(residents)
    );
    let (bases, plans) = made;
    plans.kept(at, || {
        generate_flat(
            t.r#gen.as_ref()?,
            t.info.as_ref()?,
            frame,
            seed,
            t.lamp_tiles.unwrap_or(10.0),
            t.window_tiles.unwrap_or(6.0),
            residents,
            bases,
        )
    })
}
