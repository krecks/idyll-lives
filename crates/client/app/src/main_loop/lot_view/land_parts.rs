//! A big world's land made in the job workers: the ground, the plants and the lawn, kept between lots.

use super::*;

/// The world as a big world's ground lays it out (`land_world` of the house's copy with the roads' junctions and the
/// parking).
pub(super) fn land_structure(world: &World) -> client_base::protocol_world::WorldStructure {
    let mut s = house::structure(world);
    s.junctions = world.junctions.as_deref().cloned();
    s.parking = world.parking.as_deref().cloned();
    s.car_parks = world.car_parks.as_deref().cloned();
    // (The land reads no version: a world patched since, a door opened, is the same land, `land_parts` keeps it.)
    s.version = 0.0;
    client_scene::nature::render_data::land_world(&s)
}

/// The last big world's ground and plants as made (off the GPU), with the land (`LAND_MADE`'s input) and growth they
/// were made for, the plants with the lawn's mask and the `?diag=` they were made with: another lot's on the same land
/// is a copy, with that lot's slots and pad (a focus switch: half a second of this thread otherwise).
struct KeptLand {
    land: Rc<[u8]>,
    growth: client_scene::nature::Growth,
    ground: Ground<'static>,
    plants: Option<(client_scene::nature::LawnMask, Diag, Plants)>,
}

thread_local! {
    static GROUND_KEPT: RefCell<Option<KeptLand>> = const { RefCell::new(None) };
}

/// The kept plants (`GROUND_KEPT`) for the lawn `mask`, `quality` and `diag` (on the kept ground's land), lowered by
/// `datum`.
pub(super) fn kept_plants(
    mask: &client_scene::nature::LawnMask,
    quality: &QualitySettings,
    diag: Diag,
    datum: f64,
) -> Option<Plants> {
    let land = LAND_MADE.with_borrow(|m| m.input.clone())?;
    GROUND_KEPT.with_borrow(|k| {
        let k = k.as_ref().filter(|k| Rc::ptr_eq(&k.land, &land))?;
        let (m, d, plants) = k.plants.as_ref()?;
        let far = [quality.open_world.woods_far, quality.open_world.flowers_far];
        (m == mask && *d == diag && plants.far == far && plants.casts == quality.landscape_shadows)
            .then(|| plants.unattached(datum))
    })
}

/// `plants` (made afresh on the kept ground's land, with `mask` and `diag`) kept for the next lot.
pub(super) fn keep_plants(mask: client_scene::nature::LawnMask, diag: Diag, plants: &Plants) {
    let Some(land) = LAND_MADE.with_borrow(|m| m.input.clone()) else {
        return;
    };
    GROUND_KEPT.with_borrow_mut(|k| {
        if let Some(k) = k.as_mut().filter(|k| Rc::ptr_eq(&k.land, &land)) {
            k.plants = Some((mask, diag, plants.unattached(plants.datum)));
        }
    });
}

/// The preset's growth: the lawn's share, the woods' squares (the plants grow from the layout made with it).
fn growth(quality: &QualitySettings) -> client_scene::nature::Growth {
    client_scene::nature::Growth {
        lawn_density: quality.lawn_density,
        lawn_lod: quality.street_lod,
        woods_cell: quality.woods_cell,
        big_woods_cell: quality.open_world.woods_cell,
    }
}

/// `ground` (made afresh by `land_ground` for the land `LAND_MADE` has) kept for the next lot, its plants not yet.
pub(super) fn keep_ground(ground: &Ground<'static>, quality: &QualitySettings) {
    let Some(land) = LAND_MADE.with_borrow(|m| m.input.clone()) else {
        return;
    };
    GROUND_KEPT.set(Some(KeptLand {
        land,
        growth: growth(quality),
        ground: ground.unattached(ground.looks),
        plants: None,
    }));
}

/// A big world's ground: its land laid out (the world's size, lots, meta and junctions: `land_world`), every
/// tile shaded, the pads drawn; `home`: the viewed plot's middle, whose pad is the datum. Or the one kept for the same
/// land (`GROUND_KEPT`) copied. True: made afresh. shortcut: the land's world is leaked (the layout borrows it for as
/// long as the lot lives; one a land here), until the session keeps the world the landscape is laid from.
pub(super) fn land_ground(
    world: &World,
    home: [f64; 2],
    slot: u16,
    stone: u16,
    reach: [f64; 2],
    quality: &QualitySettings,
    shaded: Option<&[u8]>,
) -> (Land, bool) {
    let growth = growth(quality);
    let land = LAND_MADE.with_borrow(|m| m.input.clone());
    let kept = GROUND_KEPT.with_borrow(|k| {
        let KeptLand { ground, .. } = k.as_ref().filter(|k| {
            land.as_ref().is_some_and(|land| Rc::ptr_eq(&k.land, land))
                && k.growth == growth
                && k.ground.looks.reach == reach
        })?;
        let datum = ground.layout.pad_at(home[0], home[1]).unwrap_or(0.0);
        Some(ground.unattached(Looks {
            slot,
            stone,
            datum,
            reach,
        }))
    });
    let made = kept.is_none();
    let ground = kept.unwrap_or_else(|| {
        let land: &'static client_base::protocol_world::WorldStructure =
            Box::leak(Box::new(land_structure(world)));
        let layout = client_scene::nature::LandscapeLayout::new(land, growth);
        let datum = layout.pad_at(home[0], home[1]).unwrap_or(0.0);
        // (Its tiles' shading made in a job worker meanwhile, where it was: the same land, `Ground::shaded`.)
        Ground::shaded(
            layout,
            Looks {
                slot,
                stone,
                datum,
                reach,
            },
            shaded,
        )
    });
    // Its water: the flow worked out, the sheet, the ponds; the clouds' band's picture.
    let datum = ground.looks.datum;
    let water = Water::new(&ground.layout, ground.tiles.frame.expect("laid"), datum);
    ((ground, water, client_render::sky::clouds_rgba()), made)
}

/// The world as the lawn reads it: the house's copy with what it leaves out (fences' damp feet and shade, the roads'
/// junctions, the poles).
pub(super) fn lawn_structure(world: &World) -> client_base::protocol_world::WorldStructure {
    client_base::protocol_world::WorldStructure {
        fences: world.fences.as_deref().cloned(),
        junctions: world.junctions.as_deref().cloned(),
        parking: world.parking.as_deref().cloned(),
        car_parks: world.car_parks.as_deref().cloned(),
        light_poles: world.light_poles.as_deref().cloned(),
        taxi_bays: world.taxi_bays.as_deref().cloned(),
        pull_over_streets: world.pull_over_streets.as_deref().cloned(),
        flats: world.flats.as_deref().cloned(),
        exits: (*world.exits).clone(),
        ..house::structure(world)
    }
}

thread_local! {
    /// The job workers a big world's grass field's land part and its ground tiles' shading are made in, side by side,
    /// while its lot builds; None (a page without the shell's files): made on this thread.
    pub(super) static LAND_JOBS: RefCell<Option<[client_web::jobs::Jobs; 2]>> = const { RefCell::new(None) };
}

/// A big world's land parts made in the job workers (its ground's shading, its grass field's land part), kept for the
/// land they were made from: a focus switch on the same land asks for neither again (2 s of every switch otherwise).
#[derive(Default)]
struct LandMade {
    input: Option<Rc<[u8]>>,
    parts: [Option<Rc<Vec<u8>>>; 2],
}

thread_local! {
    static LAND_MADE: RefCell<LandMade> = RefCell::default();
}

/// A land part: kept from an earlier build of the same land, or asked of a job worker (for this land's `input`).
pub(super) enum LandPart {
    Kept(Rc<Vec<u8>>),
    Asked(client_web::jobs::Answer, Rc<[u8]>),
}

impl LandPart {
    /// The part's bytes (None: its job failed); one asked for is kept while the land is the last one asked for.
    pub(super) async fn get(self, k: usize) -> Option<Rc<Vec<u8>>> {
        match self {
            LandPart::Kept(b) => Some(b),
            LandPart::Asked(answer, input) => {
                let b = Rc::new(answer.await.ok()?);
                LAND_MADE.with_borrow_mut(|m| {
                    if m.input.as_ref().is_some_and(|i| Rc::ptr_eq(i, &input)) {
                        m.parts[k] = Some(b.clone());
                    }
                });
                Some(b)
            }
        }
    }
}

/// The shading and the grass of the land `input` (`land_structure`'s, serialised), kept or asked of the job workers;
/// None: no job workers (made on this thread).
pub(super) fn land_parts(input: Vec<u8>) -> Option<[LandPart; 2]> {
    let jobs = LAND_JOBS.with(|j| j.borrow().clone());
    LAND_MADE.with_borrow_mut(|m| {
        if m.input.as_deref() != Some(&input[..]) {
            *m = LandMade {
                input: Some(input.into()),
                parts: [None, None],
            };
        }
        let input = m.input.clone()?;
        let part = |k: usize, kind: &str| match &m.parts[k] {
            Some(b) => Some(LandPart::Kept(b.clone())),
            None => Some(LandPart::Asked(
                jobs.as_ref()?[k].ask(kind, input.to_vec(), None),
                input.clone(),
            )),
        };
        Some([part(0, "land-shade")?, part(1, "land-grass")?])
    })
}

/// Big worlds' grass (its land part) and ground shading made in job workers of `script` (`job-worker.js`) from now on.
pub fn land_jobs(script: &str) {
    let jobs = || client_web::jobs::Jobs::web(script, None, client_web::jobs::IDLE_MS);
    LAND_JOBS.with(|j| *j.borrow_mut() = Some([jobs(), jobs()]));
}

/// The ground's mesh this far round the lot's middle (m).
const LAWN_REACH: f32 = 256.0;
/// The ground's finest squares (2 m) this far round it.
const LAWN_NEAR: f32 = 64.0;

/// The lawn round the lot at `centre`: the land laid out as the landscape does (`LandscapeLayout`), the grass field
/// with the town's mask (`grass_field`), the ground's grid shaded by the land, all
/// lowered by the datum (a land the town follows: the lot's pad), the lots left out there.
pub(super) fn lawn_parts(world: &World, centre: [f32; 3], slot: u16) -> LawnParts {
    use client_scene::nature::grass::grass_field;
    use client_scene::nature::{Growth, LandscapeLayout};
    let t0 = js_sys::Date::now();
    let structure = lawn_structure(world);
    let layout = LandscapeLayout::new(&structure, Growth::default());
    let painter = layout.painter();
    let mut field = grass_field(&structure, &painter, layout.ring);
    let (cx, cz) = (f64::from(centre[0]), f64::from(centre[2]));
    let datum = layout.pad_at(cx, cz).unwrap_or(0.0) as f32;
    for k in (0..field.ground.len()).step_by(3) {
        field.ground[k] -= datum;
    }
    // A big world's nearest tiles' 2 m squares round the lot, its far tiles' 8 m past them, that one lowered 0.3 m
    // so the near grid is the one seen where both are.
    let shade = |p: &mut [f32]| {
        let mut c = vec![0.0; p.len() / 3 * 4];
        painter.shade_terrain(p, &mut c);
        c
    };
    let grid = |reach: f32, step: f32, lower: f32| {
        let at = [centre[0] - reach, centre[2] - reach];
        ground_grid(
            at,
            step,
            (reach * 2.0 / step) as usize,
            datum + lower,
            shade,
        )
    };
    let mut ground = grid(LAWN_NEAR, 2.0, 0.0);
    let far = grid(LAWN_REACH, 8.0, 0.3);
    let base = ground.vertices.len() as u32;
    ground.vertices.extend(far.vertices);
    ground.indices.extend(far.indices.iter().map(|i| i + base));
    // shortcut: no pad mask: the lots' slabs are not drawn yet, so the grid stands in for them too (inside a
    // lot the built surface is the pad's height); pass the mask (`roads::pads::pad_mask`) once the slabs come.
    let pads = None;
    let count = |v: &[u8]| v.iter().filter(|b| **b > 0).count();
    web_sys::console::log_1(
        &format!(
            "[client] the lot's lawn: {:.0} ms; field {}x{}, patches {}/{}, town {}x{} ({} lawn, {} of {} shaded), lawn map {} B, ground {} vertices",
            js_sys::Date::now() - t0,
            field.w,
            field.d,
            count(&field.patches),
            field.patches.len(),
            field.town_w,
            field.town_d,
            count(&field.town),
            count(&field.shade),
            field.shade.len(),
            field.lawn.len(),
            ground.vertices.len()
        )
        .into(),
    );
    LawnParts {
        field,
        ground,
        slot,
        pads,
    }
}

thread_local! {
    /// The last big world's grass field (its town part made, not lowered) and the land part it grew from (`LAND_MADE`'s):
    /// the next lot's on the same land made again only round what changed on the lawn (a focus switch: nothing, or a
    /// door; `lawn_changes`).
    static TOWN_GRASS: RefCell<Option<(Rc<Vec<u8>>, client_scene::nature::grass::GrassField)>> =
        const { RefCell::new(None) };
}

/// A big world's lawn (`lawn_parts` there): the grass field alone, its land part from the job (`part`, as
/// `grass_bytes` wrote it; None: made here from the ground's layout, the same land: `render_data`), its town mask made
/// here (or the last one's carried over: `TOWN_GRASS`), lowered by the lot's pad as the land is (the ground is the
/// land's own: no mesh).
pub(super) fn lawn_on_land(
    world: &World,
    centre: [f32; 3],
    slot: u16,
    layout: &client_scene::nature::LandscapeLayout,
    part: Option<Rc<Vec<u8>>>,
) -> LawnParts {
    use client_scene::nature::grass::{grass_field, town_grass};
    use client_scene::nature::render_data::{grass_of_bytes, with_town_grass};
    use client_scene::nature::{LawnChange, lawn_changes};
    let t0 = js_sys::Date::now();
    let structure = lawn_structure(world);
    let from_job = part.is_some();
    let kept = TOWN_GRASS
        .take()
        .filter(|(b, _)| part.as_ref().is_some_and(|p| Rc::ptr_eq(p, b)));
    let mut field = match kept {
        Some((_, mut field))
            if let Some(was) = field.made_for().cloned()
                && let Some(rects) = lawn_changes(&was, &structure) =>
        {
            let change = LawnChange {
                was: &was,
                rects: &rects,
            };
            town_grass(&mut field, &structure, None, None, Some(&change));
            field
        }
        _ => match part.as_deref().and_then(|b| grass_of_bytes(b)) {
            Some(part) => with_town_grass(part, &structure),
            None => grass_field(&structure, &layout.painter(), layout.ring),
        },
    };
    if let Some(part) = part {
        TOWN_GRASS.set(Some((part, field.clone())));
    }
    let (cx, cz) = (f64::from(centre[0]), f64::from(centre[2]));
    let datum = layout.pad_at(cx, cz).unwrap_or(0.0) as f32;
    for k in (0..field.ground.len()).step_by(3) {
        field.ground[k] -= datum;
    }
    web_sys::console::log_1(
        &format!(
            "[client] the land's lawn: {:.0} ms here (its land part {}); field {}x{}, town {}x{}",
            js_sys::Date::now() - t0,
            if from_job { "from a job" } else { "made here" },
            field.w,
            field.d,
            field.town_w,
            field.town_d,
        )
        .into(),
    );
    LawnParts {
        field,
        ground: client_render::lawn::Ground::default(),
        slot,
        pads: None,
    }
}

/// A big world's ground, its water and the clouds' band's picture (`land_ground`).
pub(super) type Land = (Ground<'static>, Water, Vec<u8>);
