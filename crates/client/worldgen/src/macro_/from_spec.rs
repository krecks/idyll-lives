//! The big world laid out from a spec and a seed.

use super::*;

mod lots;
mod places;
mod roads;
mod site;
mod zones;

use crate::world::SizeSpec;
use client_base::noise::{Forkable, Mulberry32};
use client_base::protocol_town::TownPlace;
use lots::Lots;

/// What a world being laid is so far: the inputs, then what each step of `generate_from_spec` leaves for the next.
/// Each step's function reads and writes only its own part; what refers to another part of the world holds an index.
pub(super) struct Draft<'a> {
    content: &'a Content,
    t: &'a Templates,
    spec: &'a WorldSpec,
    seed: f64,
    name: Option<&'a str>,
    step: &'a mut dyn FnMut(WorldStep),
    shaped: Option<&'a Land>,
    lay: &'a LayOptions,
    /// The land a place's town is laid on, whether its water stays, and the seed of the town's own draws.
    plan: Option<&'a LandPlan>,
    kept: bool,
    town_seed: f64,
    /// The world's draws; the sections' own streams are apart from it.
    world_rand: RefCell<Forkable>,
    rolled_name: String,
    tagline: String,
    w: f64,
    d: f64,
    land: Cells,
    gw: usize,
    gd: usize,
    n_cells: usize,
    nseed: f64,
    failed: Vec<String>,
    // The land (`land_hills`).
    valley: bool,
    massif: f64,
    dry_owned: Option<DryPieces>,
    plan_river: Option<River>,
    site_at: Option<Pt>,
    // The main town (`main_town`).
    main_spec: SizeSpec,
    main_name: String,
    water_side: WaterSide,
    lake: Pt,
    coast: Vec<Pt>,
    ox: f64,
    oz: f64,
    river_owned: Option<River>,
    laying: Laying,
    // The crossings (`bridges_and_causeways`), the hamlets' ground (`hamlet_ground`).
    crossings: Vec<[Pt; 2]>,
    causeways: Vec<(Pt, Pt, usize)>,
    main_centre: Pt,
    hamlets: usize,
    reachable: bool,
    candidates: Vec<Pt>,
    wet1m: Option<Vec<u8>>,
    links: Vec<Link>,
    linked: Vec<i32>,
    unreached: Vec<String>,
    // The motorway's course (`motorway_and_villages`).
    motor_water: Vec<u8>,
    motorway: Option<MotorwayRoute>,
    no_motorway: String,
    failed_before: usize,
    missing: f64,
    // The roads as the country-road phase leaves them (`country_roads`).
    world_roads: Vec<RoadPlan>,
    plans: Vec<AreaPlan>,
    road_names: Vec<String>,
    area_block: Vec<u8>,
    // Water (`water_and_woods`).
    kept_water: Vec<Vec<Pt>>,
    water_polys: Vec<Vec<Pt>>,
    water_mask: Vec<u8>,
    // What the lots are laid on (`lots::ground_for_lots`).
    all_greens: Vec<Vec<Pt>>,
    ground: Option<Ground>,
    centre: Option<Centre>,
    dense_stream: Mulberry32,
    centre_flats_stream: Mulberry32,
    // What the lots leave (`lots::Lots`), then the places the tags name and the zones.
    slots: Vec<PlotSlot>,
    dropped: Vec<Dropped>,
    parking: Vec<ParkingBay>,
    car_parks: Vec<CarPark>,
    pads: BTreeMap<u32, f64>,
    orchards: Vec<Rect>,
    farm_middles: Vec<Pt>,
    places: Vec<TownPlace>,
    zones: Vec<WorldZone>,
    wild: Vec<u8>,
    fields: Vec<u8>,
    laid_land: Option<Land>,
}

impl<'a> Draft<'a> {
    /// The world before any step: its inputs, its draws' streams and its size. Steps fill in the rest; what
    /// they have not yet is empty (or the spec's own).
    #[allow(clippy::too_many_arguments)]
    fn new(
        content: &'a Content,
        t: &'a Templates,
        spec: &'a WorldSpec,
        seed: f64,
        name: Option<&'a str>,
        step: &'a mut dyn FnMut(WorldStep),
        shaped: Option<&'a Land>,
        lay: &'a LayOptions,
    ) -> Self {
        let plan = lay.plan.as_ref();
        let kept = plan.is_some() && lay.water_kept;
        let town_seed = lay.town_seed.unwrap_or(seed);
        let world_rand = RefCell::new(forkable(town_seed));
        let mut rand = || world_rand.borrow_mut().next();
        let rolled_name = world_name(content, &spec.names, &mut rand);
        let tagline = world_tagline(content, spec, &mut rand);
        let rolled_w = js::round(range(&mut rand, spec.world[0], spec.world[1]) / 64.0) * 64.0;
        let (w, d) = match shaped {
            Some(s) => (s.cols * LAND_CELL, s.rows * LAND_CELL),
            None => (rolled_w, rolled_w),
        };
        let land = match shaped {
            Some(s) => cells8(s),
            None => Cells::new(w, d),
        };
        let (gw, gd) = (land.gw, land.gd);
        let n_cells = gw * gd;
        let nseed = (seed % 100000.0) + 17.0;
        let failed: Vec<String> = Vec::new();
        Draft {
            content,
            t,
            spec,
            seed,
            name,
            step,
            shaped,
            lay,
            plan,
            kept,
            town_seed,
            world_rand,
            rolled_name,
            tagline,
            w,
            d,
            land,
            gw,
            gd,
            n_cells,
            nseed,
            failed,
            valley: false,
            massif: 0.0,
            dry_owned: None,
            plan_river: None,
            site_at: None,
            main_spec: spec.town.clone(),
            main_name: String::new(),
            water_side: WaterSide::Zmin,
            lake: [0.0, 0.0],
            coast: Vec::new(),
            ox: 0.0,
            oz: 0.0,
            river_owned: None,
            laying: Laying {
                w,
                d,
                roads: Vec::new(),
                plans: Vec::new(),
            },
            crossings: Vec::new(),
            causeways: Vec::new(),
            main_centre: [0.0, 0.0],
            hamlets: 0,
            reachable: false,
            candidates: Vec::new(),
            wet1m: None,
            links: Vec::new(),
            linked: Vec::new(),
            unreached: Vec::new(),
            motor_water: Vec::new(),
            motorway: None,
            no_motorway: String::new(),
            failed_before: 0,
            missing: 0.0,
            world_roads: Vec::new(),
            plans: Vec::new(),
            road_names: Vec::new(),
            area_block: Vec::new(),
            kept_water: Vec::new(),
            water_polys: Vec::new(),
            water_mask: Vec::new(),
            all_greens: Vec::new(),
            ground: None,
            centre: None,
            dense_stream: mulberry32(xor_seed(town_seed, 0x2545f491)),
            centre_flats_stream: mulberry32(xor_seed(town_seed, 0x51ed270b)),
            slots: Vec::new(),
            dropped: Vec::new(),
            parking: Vec::new(),
            car_parks: Vec::new(),
            pads: BTreeMap::new(),
            orchards: Vec::new(),
            farm_middles: Vec::new(),
            places: Vec::new(),
            zones: Vec::new(),
            wild: Vec::new(),
            fields: Vec::new(),
            laid_land: None,
        }
    }
}

/// A big world laid out from `spec` and `seed` (the same spec and seed always give the same world). `step`: told as
/// each part of it is done. Err: no dry land holds the town.
#[allow(clippy::too_many_arguments)]
pub fn generate_from_spec(
    content: &Content,
    t: &Templates,
    spec: &WorldSpec,
    seed: f64,
    name: Option<&str>,
    step: &mut dyn FnMut(WorldStep),
    shaped: Option<&Land>,
    lay: Option<&LayOptions>,
) -> Result<NeighbourhoodDraft, String> {
    // A place's town is always laid on a land: planned and seeded bare here if it was given none.
    if !spec.classic && shaped.is_none() {
        let bare = bare_draft(content, spec, seed);
        let open = bare.open.expect("a bare land's draft is open");
        let lay = LayOptions {
            plan: open.plan.clone(),
            water_kept: true,
            ..lay.cloned().unwrap_or_default()
        };
        return generate_from_spec(
            content,
            t,
            spec,
            seed,
            name,
            step,
            open.land.as_ref(),
            Some(&lay),
        );
    }
    let empty = LayOptions::default();
    let lay = lay.unwrap_or(&empty);
    let mut dr = Draft::new(content, t, spec, seed, name, step, shaped, lay);
    site::land_hills(&mut dr);
    site::main_town(&mut dr)?;
    site::bridges_and_causeways(&mut dr);
    site::hamlet_ground(&mut dr);
    roads::motorway_and_villages(&mut dr);
    if let Some(again) = roads::country_roads(&mut dr)? {
        return Ok(again);
    }
    roads::ponds(&mut dr);
    site::water_and_woods(&mut dr);
    lots::ground_for_lots(&mut dr);

    let base_roads = dr.world_roads.clone();
    let centres: Vec<Centre> = dr.centre.iter().cloned().collect();
    let mut lots = Lots::new(&mut dr, &base_roads, &centres);
    lots.square_parking(&mut dr);
    lots.lots_per_area(&mut dr);
    lots.spill_homes(&mut dr);
    lots.farmsteads(&mut dr);
    lots.homeless_places(&mut dr);
    lots.parking_in_areas(&mut dr);
    lots.outdoor_places(&mut dr);
    lots.orchards(&mut dr);
    lots.dense_pass(&mut dr);
    lots.number_lots(&mut dr);
    lots.bays_clear_of_drives(&mut dr);
    places::name_places(&mut dr);
    places::densest_high_street(&mut dr);
    places::tag_places(&mut dr);
    zones::land_cover(&mut dr);
    zones::shaped_land(&mut dr);
    Ok(zones::draft_of(dr))
}
