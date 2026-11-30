//! Town jobs (`townJobs.ts`, `town.worker.ts`; RUST-PLAN.md 5, A-04, G-09): lands, towns, worlds, step 2's settles
//! and town files made in a job worker (`client_web::jobs::Jobs`, `job_main`'s `town` arm), so the screen does not
//! freeze. `run_town_job` is what the worker runs; `TownJobs` asks it from the client.
//!
//! What differs from the TS: no page fallback (A-04). A cancel is a flag read between a job's parts (`run_town_job`'s
//! `go_on`), so the worker keeps the houses it made: newest wins by dropping the future of the ask it replaces (the
//! TS's `editTown` queue is that rule). The house templates reach a worker once, posted before its first ask
//! (`TownJobs::ask`), and stay with it with every house it made while it runs (`Templates.flats`).

use client_base::content_index::Content;
use client_base::household_types::HouseholdDraft;
use client_base::noise::mulberry32;
use client_base::protocol_world::WorldStructure;
use client_web::jobs::{Hold, JobError, Jobs, Pass, Stop};
use client_worldgen::build::{LaidTown, build_from_uses};
use client_worldgen::edit::checked::edited_problems;
use client_worldgen::flats::flats_template;
use client_worldgen::housegen_types::{Furnishing, object_infos};
use client_worldgen::household::residents_of;
use client_worldgen::land::{Land, encode_land};
use client_worldgen::land_follow::{EditRefusal, settle_edit, settle_land};
use client_worldgen::macro_::{LayOptions, generate_world, land_draft, lay_on};
use client_worldgen::proposal::{Proposal, proposal_of};
use client_worldgen::roads_basics::Pt;
use client_worldgen::town::{
    AssembleOptions, assemble_town, flats_id_of, generated_houses, house_template,
};
use client_worldgen::town_check::Problems;
use client_worldgen::town_preview::preview_world;
use client_worldgen::town_types::{HouseTemplate, NeighbourhoodDraft, SlotKind, Templates};
use client_worldgen::world::WorldStep;
use client_worldgen::world_options::PartialWorldOptions;
use serde::{Deserialize, Serialize};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

/// Where a town is laid (`town` and `layout` jobs): on `land` (step 1's, with its plan) from `seed` with `options` over
/// the land's own, named `name` (else as the land is); `site`: the middle of its main town; `water_kept`: the land's
/// water as its plan has it (`macro.ts` `layOn`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LayAsk {
    pub land: NeighbourhoodDraft,
    pub seed: f64,
    pub name: Option<String>,
    pub options: PartialWorldOptions,
    pub site: Option<Pt>,
    pub water_kept: bool,
}

/// A household about to move into slot `slot` (flat `flat` of it), for the `furnish` job.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MovingIn {
    pub slot: usize,
    pub flat: Option<usize>,
    pub household: HouseholdDraft,
}

/// A job (`townJobs.ts` `TownJob`; what each makes: there).
#[allow(clippy::large_enum_variant)] // (made once a job, and sent)
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum TownJob {
    Land {
        world: String,
        seed: f64,
        options: PartialWorldOptions,
    },
    Town(LayAsk),
    Layout(LayAsk),
    Build {
        plan: NeighbourhoodDraft,
        proposal: Proposal,
        seed: f64,
    },
    /// `check`: whether the settled town is checked (the TS's `check !== false`). The TS's `ops` was not read.
    Edit {
        plan: NeighbourhoodDraft,
        steps: Option<Vec<NeighbourhoodDraft>>,
        before: Option<Vec<String>>,
        check: bool,
    },
    World {
        world: String,
        seed: f64,
        name: Option<String>,
        options: PartialWorldOptions,
        land: Option<Land>,
    },
    Assemble {
        town: NeighbourhoodDraft,
        player: HouseholdDraft,
        slot: usize,
        options: AssembleOptions,
        random: f64,
    },
    Furnish {
        town: NeighbourhoodDraft,
        households: Vec<MovingIn>,
    },
}

/// Step 2's edits settled (`townJobs.ts` `EditedTown`).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EditedTown {
    pub draft: NeighbourhoodDraft,
    pub preview: WorldStructure,
    pub houses: Vec<(String, Option<Arc<HouseTemplate>>)>,
    pub step: usize,
    pub refused: Vec<EditRefusal>,
    pub marks: Vec<String>,
    pub problems: Option<Problems>,
}

/// What a job made (`townJobs.ts` `TownResult`).
#[allow(clippy::large_enum_variant)] // (made once a job, and sent)
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum TownResult {
    Land {
        draft: NeighbourhoodDraft,
        preview: WorldStructure,
    },
    Town(LaidTown),
    Layout {
        proposal: Proposal,
        town: LaidTown,
    },
    Build(LaidTown),
    Edit(EditedTown),
    World(LaidTown),
    Assemble {
        lot: String,
    },
    /// How many houses were furnished, and in how long (ms).
    Furnish {
        houses: usize,
        ms: f64,
    },
}

/// The house templates from `houses.json` and `housegen.json` (unreadable: only the fixed layouts) with the content's
/// object infos and tiles (`town.ts` `loadTemplates`).
pub fn templates_of(content: &Content, houses: &str, housegen: &str) -> Result<Templates, String> {
    let mut t: Templates = serde_json::from_str(houses).map_err(|e| e.to_string())?;
    t.r#gen = serde_json::from_str(housegen).ok();
    t.info = Some(object_infos(content));
    t.lamp_tiles = Some(content.lamp_tiles);
    t.window_tiles = Some(content.window_tiles);
    Ok(t)
}

/// Runs a job (`runTownJob`). `go_on`: told each world step as it is done (`Some`), and asked between the job's parts
/// (`None`) whether to go on; false stops the job (`Stop::Cancelled`) at the next part.
pub fn run_town_job(
    content: &Content,
    t: &Templates,
    job: &TownJob,
    go_on: &mut dyn FnMut(Option<WorldStep>) -> bool,
) -> Result<TownResult, Stop> {
    let going = Cell::new(true);
    let mut step = |s: WorldStep| {
        if !go_on(Some(s)) {
            going.set(false);
        }
    };
    let part = |going: &Cell<bool>| match going.get() {
        true => Ok(()),
        false => Err(Stop::Cancelled),
    };
    Ok(match job {
        TownJob::World {
            world,
            seed,
            name,
            options,
            land,
        } => {
            let laid = generate_world(
                content,
                t,
                world,
                *seed,
                name.as_deref(),
                &mut step,
                options,
                land.as_ref(),
            )
            .map_err(Stop::Failed)?;
            part(&going)?;
            TownResult::World(laid_out(content, t, &laid, &mut step))
        }
        TownJob::Land {
            world,
            seed,
            options,
        } => {
            let draft = land_draft(content, world, options, *seed);
            let preview = preview_world(content, t, &draft, None);
            TownResult::Land { draft, preview }
        }
        TownJob::Town(ask) => {
            let laid = lay(content, t, ask, &mut step)?;
            part(&going)?;
            TownResult::Town(laid_out(content, t, &laid, &mut step))
        }
        TownJob::Layout(ask) => {
            let laid = lay(content, t, ask, &mut step)?;
            part(&going)?;
            let town = laid_out(content, t, &laid, &mut step);
            part(&going)?;
            let proposal = proposal_of(&town.draft, town.plan.as_ref(), town.marks.as_deref(), t);
            let settled = settle_edit(
                &proposal.plan,
                |d| preview_world(content, t, d, None),
                None,
                None,
            );
            let (draft, mut preview) = (settled.draft, settled.world);
            if regraded(&proposal.plan) {
                land_into(&mut preview, &draft, true);
            }
            let town = LaidTown {
                houses: vec![],
                plan: Some(proposal.plan.clone()),
                marks: Some(settled.marks),
                draft,
                preview,
            };
            TownResult::Layout { proposal, town }
        }
        TownJob::Build {
            plan,
            proposal,
            seed,
        } => TownResult::Build(build_from_uses(Some(proposal), plan, t, content, *seed)),
        TownJob::Edit {
            plan,
            steps,
            before,
            check,
        } => TownResult::Edit(edited(
            content,
            t,
            plan,
            steps.as_deref(),
            before.as_deref(),
            *check,
        )),
        TownJob::Assemble {
            town,
            player,
            slot,
            options,
            random,
        } => {
            let mut dice = mulberry32(*random);
            let lot = assemble_town(content, t, town, player, *slot, options, &mut || {
                dice.next()
            });
            TownResult::Assemble {
                lot: lot.map_err(Stop::Failed)?,
            }
        }
        TownJob::Furnish { town, households } => {
            let t0 = now();
            let houses = furnish(content, t, town, households);
            TownResult::Furnish {
                houses,
                ms: now() - t0,
            }
        }
    })
}

/// A clock in ms (the browser's in a worker; natively for the tests).
fn now() -> f64 {
    #[cfg(target_arch = "wasm32")]
    return client_web::worker::now();
    #[cfg(not(target_arch = "wasm32"))]
    return std::time::UNIX_EPOCH
        .elapsed()
        .map_or(0.0, |d| d.as_secs_f64() * 1000.0);
}

fn lay(
    content: &Content,
    t: &Templates,
    ask: &LayAsk,
    step: &mut dyn FnMut(WorldStep),
) -> Result<NeighbourhoodDraft, Stop> {
    let lay = LayOptions {
        town_seed: Some(ask.seed),
        water_kept: ask.water_kept,
        site: ask.site,
        ..Default::default()
    };
    let name = ask.name.as_deref().unwrap_or(&ask.land.name);
    lay_on(content, t, &ask.land, &ask.options, &lay, Some(name), step).map_err(Stop::Failed)
}

/// Whether `settleLand` gives a draft other than the one it was given (the TS's `draft !== laid`): `withLand` made it
/// a land (one the town follows, or one seeded from its heights).
fn settled_anew(laid: &NeighbourhoodDraft) -> bool {
    laid.open.as_ref().is_some_and(|o| {
        o.land
            .as_ref()
            .map_or(o.heights.is_some(), |l| l.seeded == "follow")
    })
}

/// Whether `settleEdit` gives a draft other than `plan` (the TS's `draft !== job.plan`): its land is one the town
/// follows.
fn regraded(plan: &NeighbourhoodDraft) -> bool {
    plan.open
        .as_ref()
        .and_then(|o| o.land.as_ref())
        .is_some_and(|l| l.seeded == "follow")
}

/// The settled land coded into `preview` (with its zones, `zones`).
fn land_into(preview: &mut WorldStructure, draft: &NeighbourhoodDraft, zones: bool) {
    let Some(o) = draft.open.as_ref() else {
        return;
    };
    let Some(land) = o.land.as_ref() else {
        return;
    };
    // (A preview always has its meta.)
    let Some(meta) = preview.meta.as_mut() else {
        return;
    };
    if zones {
        meta.zones = Some(o.zones.clone());
    }
    meta.land = Some(encode_land(land, None));
}

/// A town just laid with its land settled under it, its preview, its houses and its plan (`laidOut`).
fn laid_out(
    content: &Content,
    t: &Templates,
    laid: &NeighbourhoodDraft,
    step: &mut dyn FnMut(WorldStep),
) -> LaidTown {
    let settled = settle_land(
        laid,
        |d| preview_world(content, t, d, None),
        None,
        &content.career_categories,
        false,
    );
    let draft = settled.draft;
    let mut preview = settled.world;
    if settled_anew(laid) {
        land_into(&mut preview, &draft, false);
    }
    step(WorldStep::Grade);
    let houses = generated_houses(t, draft.slots.iter().map(|s| s.template.as_str()));
    step(WorldStep::Houses);
    // (The land as laid: what was given up gone from the town, but its land not graded. A land the town follows is
    // always graded into a new one: the TS's `draft.open.land !== land`.)
    let land = laid.open.as_ref().and_then(|o| o.land.as_ref());
    let plan = land
        .filter(|l| draft.open.is_some() && l.seeded == "follow")
        .map(|l| {
            let mut p = draft.clone();
            p.open.as_mut().unwrap().land = Some(l.clone());
            p
        });
    LaidTown {
        marks: plan.as_ref().map(|_| settled.marks),
        plan,
        preview,
        houses,
        draft,
    }
}

/// Step 2's edits settled (`edited`): `settleEdit`, the settled land coded into the preview, the new houses, the checks.
fn edited(
    content: &Content,
    t: &Templates,
    plan: &NeighbourhoodDraft,
    steps: Option<&[NeighbourhoodDraft]>,
    before: Option<&[String]>,
    check: bool,
) -> EditedTown {
    let settled = settle_edit(plan, |d| preview_world(content, t, d, None), before, steps);
    let (draft, mut preview) = (settled.draft, settled.world);
    if regraded(plan) {
        land_into(&mut preview, &draft, true);
    }
    // (The client has the houses of the town it settled last.)
    let had: HashSet<&str> = match steps {
        Some(s) if s.len() > 1 => s[0].slots.iter().map(|s| s.template.as_str()).collect(),
        _ => HashSet::new(),
    };
    let ids = draft.slots.iter().map(|s| s.template.as_str());
    let houses = generated_houses(t, ids.filter(|id| !had.contains(id)));
    EditedTown {
        problems: check.then(|| edited_problems(&draft, t, content)),
        preview,
        houses,
        step: settled.step,
        refused: settled.refused,
        marks: settled.marks,
        draft,
    }
}

/// The houses of `town` furnished for `households` (as `layoutTown` furnishes them), kept with the houses made: how
/// many.
fn furnish(
    content: &Content,
    t: &Templates,
    town: &NeighbourhoodDraft,
    households: &[MovingIn],
) -> usize {
    let mut houses = 0;
    // (A building's flats furnished together, for every household in them, as `layoutTown` asks for them; in the
    // order their slots first come, as the TS's `Map`.)
    let mut flats: BTreeMap<usize, Vec<Option<Furnishing>>> = BTreeMap::new();
    let mut order = vec![];
    for m in households {
        let residents = Furnishing::Residents(residents_of(content, &m.household));
        if let Some(f) = m.flat {
            let list = flats.entry(m.slot).or_insert_with(|| {
                order.push(m.slot);
                vec![]
            });
            if list.len() <= f {
                list.resize(f + 1, None);
            }
            list[f] = Some(residents);
        } else if let Some(s) = town.slots.get(m.slot).filter(|s| s.kind == SlotKind::House)
            && house_template(t, &s.template, Some(&residents)).is_some()
        {
            houses += 1;
        }
    }
    for slot in order {
        let residents = &flats[&slot];
        let id = town.slots.get(slot).map_or("", flats_id_of);
        if !id.is_empty() && flats_template(t, id, residents).is_some() {
            houses += residents.iter().filter(|r| r.is_some()).count();
        }
    }
    houses
}

// ---- the worker's side --------------------------------------------------------------------------------------------

thread_local! {
    /// The templates posted to this worker (`TownJobs::ask`), with every house its jobs made.
    static TEMPLATES: RefCell<Option<Templates>> = const { RefCell::new(None) };
}

/// The `town-templates` post: `houses.json`, a 0 byte, `housegen.json`.
pub fn keep_templates(pass: &Pass, input: &[u8]) -> Result<Vec<u8>, Stop> {
    let content = pass.content()?;
    let cut = input.iter().position(|&b| b == 0).unwrap_or(input.len());
    let (houses, housegen) = (&input[..cut], input.get(cut + 1..).unwrap_or(&[]));
    let houses = std::str::from_utf8(houses).map_err(|e| Stop::Failed(e.to_string()))?;
    let housegen = std::str::from_utf8(housegen).map_err(|e| Stop::Failed(e.to_string()))?;
    let t = templates_of(content, houses, housegen).map_err(Stop::Failed)?;
    TEMPLATES.with(|k| *k.borrow_mut() = Some(t));
    Ok(vec![])
}

/// The `town` job: `input` a `TownJob`, the answer its `TownResult` (both as `encode` writes them); each world step a
/// note (its name), each part a pass.
pub fn work(pass: &mut Pass, input: &[u8]) -> Result<Vec<u8>, Stop> {
    let content = pass.content()?;
    let job: TownJob = decode(input).map_err(Stop::Failed)?;
    TEMPLATES.with(|k| {
        let kept = k.borrow();
        let t = kept
            .as_ref()
            .ok_or_else(|| Stop::Failed("the town worker has no templates".into()))?;
        let result = run_town_job(content, t, &job, &mut |s| {
            if let Some(s) = s {
                pass.note(&encode(&s));
            }
            pass.step().is_ok()
        })?;
        Ok(encode(&result))
    })
}

/// A job, a result or a step as it crosses to or from the worker.
pub fn encode<T: Serialize>(v: &T) -> Vec<u8> {
    serde_json::to_vec(v).expect("a town job is JSON")
}

pub fn decode<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> Result<T, String> {
    serde_json::from_slice(bytes).map_err(|e| e.to_string())
}

// ---- the client's side --------------------------------------------------------------------------------------------

/// The town worker, asked from the client (`townJob`, `editTown`, `holdTownWorker`, `furnishAhead`).
pub struct TownJobs {
    jobs: Jobs,
    /// `houses.json`, 0, `housegen.json`: posted to each worker before its first ask.
    templates: Vec<u8>,
    /// The worker the templates went to (`Jobs::run`).
    sent_to: Cell<u32>,
    /// Kept for the houses furnished ahead, until the next `Assemble` is done (`furnish_ahead`).
    furnished: RefCell<Option<Hold>>,
}

impl TownJobs {
    /// Town jobs on `jobs` (`Jobs::web(script, Some(content), IDLE_MS)`), with the templates' two files.
    pub fn new(jobs: Jobs, houses: &str, housegen: &str) -> TownJobs {
        let mut templates = houses.as_bytes().to_vec();
        templates.push(0);
        templates.extend_from_slice(housegen.as_bytes());
        TownJobs {
            jobs,
            templates,
            sent_to: Cell::new(0),
            furnished: RefCell::new(None),
        }
    }

    /// Runs `job` in the town worker. Dropping the future drops the job (newest wins: replace the future held, as
    /// `editTown` did); the worker keeps the houses it made. `on_step`: a world's steps as they are done.
    pub async fn ask(
        &self,
        job: &TownJob,
        on_step: Option<Box<dyn FnMut(WorldStep)>>,
    ) -> Result<TownResult, JobError> {
        let run = self.jobs.run();
        if run == 0 || run != self.sent_to.get() {
            let to = self.jobs.post("town-templates", self.templates.clone());
            self.sent_to.set(to);
        }
        let on_note = on_step.map(|mut f| {
            Box::new(move |note: &[u8]| {
                if let Ok(s) = decode(note) {
                    f(s);
                }
            }) as Box<dyn FnMut(&[u8])>
        });
        let result = self.jobs.ask("town", encode(job), on_note).await;
        // (The houses furnished ahead are of no more use once the town file is made.)
        if matches!(job, TownJob::Assemble { .. }) {
            self.let_furnished_go();
        }
        decode(&result?).map_err(JobError::Failed)
    }

    /// Keeps the town worker running while the `Hold` lives: step 2's editor while it is open, since a fresh worker
    /// has none of the town's houses made and its first settle makes them all again.
    pub fn hold(&self) -> Hold {
        self.jobs.hold()
    }

    /// Furnishes ahead, in the town worker, the houses of `town` for the households about to move in
    /// (`furnishAhead`); the worker is kept until the next `Assemble` is done or `let_furnished_go`. How many houses,
    /// and in how long (ms). shortcut: no 15-minute end to that hold (the TS's `FURNISHED_KEPT_MS`), nor is it let go
    /// when this future is dropped; New game's end calls `let_furnished_go`.
    pub async fn furnish_ahead(
        &self,
        town: &NeighbourhoodDraft,
        households: Vec<MovingIn>,
    ) -> Result<(usize, f64), JobError> {
        *self.furnished.borrow_mut() = Some(self.jobs.hold());
        let job = TownJob::Furnish {
            town: town.clone(),
            households,
        };
        match self.ask(&job, None).await {
            Ok(TownResult::Furnish { houses, ms }) => Ok((houses, ms)),
            other => {
                // (Failed: nothing furnished worth keeping the worker for.)
                self.let_furnished_go();
                Err(other
                    .err()
                    .unwrap_or(JobError::Failed("not furnished".into())))
            }
        }
    }

    pub fn let_furnished_go(&self) {
        self.furnished.borrow_mut().take();
    }
}

#[cfg(test)]
mod tests;
