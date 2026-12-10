//! The town laid out (`layout_town`): every lot stamped onto the town, with its house, flats, drive, car and floors.

use super::*;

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
