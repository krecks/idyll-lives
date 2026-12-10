//! The town file (`assemble_town`): the lots' plots, households, sims and meta as the simulation reads them.

use super::*;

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

pub(super) fn value<T: serde::Serialize>(v: &T) -> Value {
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
