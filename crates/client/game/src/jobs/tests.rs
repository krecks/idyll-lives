//! `townJobs.slow.test.ts` (with `--features slow-tests`) and `sameContent.test.ts`, case for case, and the client's
//! side over a fake worker. "In the worker" is the real worker's path: the job encoded, `work` run on it with the
//! templates posted (`keep_templates`), the result decoded (the TS's two structured clones). Each world is also held to
//! the TS: `goldens/g09.ts` writes `goldens/jobs.json` from `runTownJob`.

use super::*;
use client_base::js;
use client_base::testing;
use client_web::jobs::{Host, Port, Reply};
use serde_json::Value;
use std::rc::Rc;
use std::sync::OnceLock;

fn content() -> &'static Content {
    static C: OnceLock<Content> = OnceLock::new();
    C.get_or_init(|| Content::new(testing::merged_content()).unwrap())
}

fn files() -> (String, String) {
    (
        testing::public_file("content/houses.json"),
        testing::public_file("content/housegen.json"),
    )
}

/// The page's templates (houses made on them stay with them, as the page's).
fn templates() -> Templates {
    let (h, g) = files();
    templates_of(content(), &h, &g).unwrap()
}

/// The templates as `TownJobs` posts them.
fn posted() -> Vec<u8> {
    let (h, g) = files();
    [h.as_bytes(), &[0], g.as_bytes()].concat()
}

/// A job as the worker runs it, and its world steps told.
fn in_worker(job: &TownJob) -> (TownResult, Vec<WorldStep>) {
    let notes = RefCell::new(vec![]);
    let (no, note) = (
        || false,
        |n: &[u8]| notes.borrow_mut().push(decode(n).unwrap()),
    );
    let mut pass = Pass::new(&no, &note, Some(content()));
    if TEMPLATES.with(|k| k.borrow().is_none()) {
        keep_templates(&pass, &posted()).unwrap();
    }
    let out = work(&mut pass, &encode(job)).unwrap();
    (decode(&out).unwrap(), notes.into_inner())
}

#[cfg(feature = "slow-tests")]
fn goldens() -> &'static Value {
    static G: OnceLock<Value> = OnceLock::new();
    G.get_or_init(|| serde_json::from_str(include_str!("../../goldens/jobs.json")).unwrap())
}

/// Keys sorted, `None` left out (g09.ts's `canon`), FNV-1a 64 of it.
fn hash(v: &Value) -> String {
    fn canon(v: &Value, out: &mut String) {
        match v {
            Value::Array(list) => {
                out.push('[');
                for (i, x) in list.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    canon(x, out);
                }
                out.push(']');
            }
            Value::Object(map) => {
                // (A JS object puts keys that are array indices first, in number order: `Object.fromEntries`.)
                let index = |k: &str| {
                    k.parse::<u32>()
                        .ok()
                        .filter(|i| i.to_string() == k && *i != u32::MAX)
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
                    canon(&map[k], out);
                }
                out.push('}');
            }
            other => out.push_str(&js::stringify(other)),
        }
    }
    let mut s = String::new();
    canon(v, &mut s);
    fnv(&s)
}

fn fnv(s: &str) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.bytes() {
        h = (h ^ b as u64).wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}")
}

fn draft_hash(d: &NeighbourhoodDraft) -> String {
    hash(&client_worldgen::macro_::value::draft_value(d))
}

#[cfg(feature = "slow-tests")]
mod slow {
    use super::*;
    use client_base::protocol_town::{Hills, TownSize};
    use client_worldgen::world::{defaults_of, place_of};

    fn world(kind: &str, seed: f64, name: Option<&str>, options: PartialWorldOptions) {
        let label = format!("{kind} {seed}");
        let job = TownJob::World {
            world: kind.into(),
            seed,
            name: name.map(String::from),
            options,
            land: None,
        };
        let (made, _) = in_worker(&job);
        let TownResult::World(made) = made else {
            panic!("not a world")
        };
        // The page's: the world laid, its land settled under it.
        let (c, t) = (content(), templates());
        let laid = generate_world(c, &t, kind, seed, name, &mut |_| {}, &options, None).unwrap();
        let preview = |d: &NeighbourhoodDraft| preview_world(c, &t, d, None);
        let draft = settle_land(&laid, preview, None, &c.career_categories, false).draft;
        let open = draft.open.as_ref().unwrap();
        assert_eq!(open.land.as_ref().unwrap().seeded, "follow");
        assert!(
            made.draft == draft,
            "{label}: the worker's draft is not the page's"
        );
        // (Its options kept with it: the place's own, but for those chosen.)
        let mut want = defaults_of(place_of(kind));
        want.town = options.town.unwrap_or(want.town);
        want.hills = options.hills.unwrap_or(want.hills);
        assert_eq!(draft.world.as_ref().unwrap().options, Some(want));
        assert!(
            made.preview == preview_world(c, &t, &draft, None),
            "{label}: preview"
        );
        // Every generated house its lots use, as the page makes it.
        let mut ids: Vec<&str> = draft
            .slots
            .iter()
            .map(|s| s.template.as_str())
            .filter(|id| id.starts_with("gen:"))
            .collect();
        ids.sort();
        ids.dedup();
        let mut got: Vec<&str> = made.houses.iter().map(|(id, _)| id.as_str()).collect();
        got.sort();
        assert_eq!(got, ids);
        for (id, house) in &made.houses {
            assert_eq!(house, &house_template(&t, id, None), "{label}: {id}");
        }
        // And as the TS makes them.
        let g = &goldens()[&label];
        assert_eq!(draft_hash(&made.draft), g["draft"], "{label}: draft");
        assert_eq!(serde_json::to_value(&got).unwrap(), g["houses"]);
        for (id, house) in &made.houses {
            assert_eq!(
                hash(&serde_json::to_value(house).unwrap()),
                g["built"][id],
                "{label}: house {id}"
            );
        }
        assert_eq!(
            made.plan.as_ref().map(draft_hash),
            g["plan"].as_str().map(String::from)
        );
        assert_eq!(serde_json::to_value(&made.marks).unwrap(), g["marks"]);
    }

    #[test]
    fn country_7_the_workers_world_is_the_pages() {
        world("country", 7.0, None, PartialWorldOptions::default());
    }

    #[test]
    fn farm_3141_the_workers_world_is_the_pages() {
        world("farm", 3141.0, None, PartialWorldOptions::default());
    }

    #[test]
    fn seaside_271828_the_workers_world_is_the_pages() {
        let options = PartialWorldOptions {
            town: Some(TownSize::Town),
            hills: Some(Hills::Hilly),
            ..Default::default()
        };
        world("seaside", 271828.0, Some("Typed In"), options);
    }

    #[test]
    fn forest_99_the_workers_world_is_the_pages() {
        world("forest", 99.0, None, PartialWorldOptions::default());
    }

    #[test]
    fn a_world_tells_its_steps_in_turn_and_is_the_same_world_for_it() {
        let job = TownJob::World {
            world: "country".into(),
            seed: 909.0,
            name: None,
            options: PartialWorldOptions::default(),
            land: None,
        };
        let (made, steps) = in_worker(&job);
        use WorldStep::*;
        assert_eq!(steps, [Land, Roads, Homes, Grade, Houses]);
        let TownResult::World(made) = made else {
            panic!("not a world")
        };
        let (c, t) = (content(), templates());
        let laid = generate_world(
            c,
            &t,
            "country",
            909.0,
            None,
            &mut |_| {},
            &PartialWorldOptions::default(),
            None,
        )
        .unwrap();
        let draft = settle_land(
            &laid,
            |d| preview_world(c, &t, d, None),
            None,
            &c.career_categories,
            false,
        )
        .draft;
        assert!(made.draft == draft);
        let g = &goldens()["country 909"];
        assert_eq!(serde_json::to_value(steps).unwrap(), g["steps"]);
        assert_eq!(draft_hash(&draft), g["draft"]);
    }

    #[test]
    fn the_workers_town_file_is_the_pages_its_dice_from_the_jobs_seed() {
        use client_worldgen::household::{Palettes, random_household};
        use client_worldgen::people::{People, populate};
        use client_worldgen::town::vacant_slots;
        let (c, t) = (content(), templates());
        let m: Value = serde_json::from_str(&testing::public_file("assets/manifest.json")).unwrap();
        let one = |k: &str| -> Vec<String> {
            m["entries"][k]["colors"]
                .as_array()
                .map_or(vec!["#CCCCCC".into()], |a| {
                    a.iter().map(|c| c.as_str().unwrap().to_string()).collect()
                })
        };
        let palettes = Palettes {
            skin: one("palette.skin"),
            hair: one("palette.hair"),
            eyes: one("palette.eyes"),
            outfit: one("palette.outfit"),
        };
        let mut roll = mulberry32(1.0);
        let mut rand = || roll.next();
        let world = generate_world(
            c,
            &t,
            "country",
            4242.0,
            None,
            &mut |_| {},
            &PartialWorldOptions::default(),
            None,
        )
        .unwrap();
        let town = populate(c, &palettes, &t, &world, None, People::Rand(&mut rand));
        let player = random_household(c, &palettes, Some(2), &[], false, &mut rand);
        let slot = vacant_slots(&town)[0].index as usize;
        let job = TownJob::Assemble {
            town: town.clone(),
            player: player.clone(),
            slot,
            options: AssembleOptions::default(),
            random: 12345.0,
        };
        let lot = |job: &TownJob, worker: bool| {
            let made = match worker {
                true => in_worker(job).0,
                false => run_town_job(c, &t, job, &mut |_| true).unwrap(),
            };
            let TownResult::Assemble { lot } = made else {
                panic!("not a town file")
            };
            lot
        };
        let a = lot(&job, true);
        assert_eq!(a, lot(&job, false));
        let mut other = job.clone();
        if let TownJob::Assemble { random, .. } = &mut other {
            *random = 54321.0;
        }
        let other = lot(&other, false);
        // (Another seed: other bonds between the neighbours, the same town.)
        let plots = |s: &str| serde_json::from_str::<Value>(s).unwrap()["plots"].clone();
        assert_eq!(plots(&other), plots(&a));
        let g = &goldens()["assemble 4242"];
        assert_eq!(draft_hash(&town), g["town"]);
        assert_eq!(hash(&serde_json::to_value(&player).unwrap()), g["player"]);
        assert_eq!(slot, g["slot"].as_u64().unwrap() as usize);
        // (Town files held to the TS as `town.rs`'s tests hold them: their canonical JSON.)
        let file = |s: &str| hash(&serde_json::from_str(s).unwrap());
        if let Ok(to) = std::env::var("G09_FULL") {
            std::fs::write(format!("{to}.lot.json"), &a).unwrap();
        }
        assert_eq!(file(&a), g["lot"]);
        assert_eq!(file(&other), g["other"]);
        // seededPeople's "the furnish job furnishes the houses the households about to move in need, and the town
        // file is the same after it" (its town here the one above): a house each, in the worker that makes the file.
        let ahead: Vec<MovingIn> = town
            .households
            .iter()
            .map(|h| MovingIn {
                slot: h.slot as usize,
                flat: h.flat.map(|f| f as usize),
                household: h.household.clone(),
            })
            .collect();
        let furnish = TownJob::Furnish {
            town: town.clone(),
            households: ahead.clone(),
        };
        let (TownResult::Furnish { houses, .. }, _) = in_worker(&furnish) else {
            panic!("not furnished")
        };
        assert_eq!(houses, ahead.len());
        assert_eq!(lot(&job, true), a);
    }
}

// ---- `sameContent.test.ts`: the TS compared drafts by content where they were not the same object (the menus' town
// is not built again for a new draft object of it). A Rust draft is a value: two drafts hold the same content when
// they are `==`, and the wire form (`encode`) keeps every part of one, so a draft back from the worker is `==` to
// the one sent. The cases, on drafts and on the JSON values `==` is held to. ----

fn draft() -> NeighbourhoodDraft {
    let world = generate_world(
        content(),
        &templates(),
        "country",
        7.0,
        None,
        &mut |_| {},
        &PartialWorldOptions::default(),
        None,
    );
    world.unwrap()
}

#[test]
fn a_copy_keys_in_another_order_and_an_undefined_key_are_the_same() {
    let v = |s: &str| serde_json::from_str::<Value>(s).unwrap();
    let d = draft();
    assert!(d == d.clone());
    // (Across the worker: what goes is what comes back.)
    assert!(decode::<NeighbourhoodDraft>(&encode(&d)).unwrap() == d);
    assert_eq!(v(r#"{"a":1,"b":[2,3]}"#), v(r#"{"b":[2,3],"a":1}"#));
    // (A key left out is `None`, as one undefined: the same draft.)
    let mut none = d.clone();
    none.residents_most = None;
    let mut text: Value = serde_json::from_slice(&encode(&none)).unwrap();
    text.as_object_mut().unwrap().remove("residents_most");
    assert!(serde_json::from_value::<NeighbourhoodDraft>(text).unwrap() == none);
}

#[test]
fn any_difference_however_deep_is_not() {
    let d = draft();
    let mut moved = d.clone();
    moved.slots[0].x += 0.5;
    assert!(d != moved);
    let mut land = d.clone();
    let l = land.open.as_mut().unwrap().land.as_mut().unwrap();
    l.h[0] += 1;
    assert!(d != land);
    let mut longer = d.clone();
    longer.greens.push(vec![]);
    assert!(d != longer);
    let mut more = d.clone();
    more.residents_most = Some(more.residents_most.unwrap_or(0.0) + 1.0);
    assert!(d != more);
    let v = |s: &str| serde_json::from_str::<Value>(s).unwrap();
    assert_ne!(v(r#"{"a":null}"#), v(r#"{"a":0}"#));
    assert_ne!(v("[1]"), v(r#"{"0":1}"#));
}

#[test]
fn a_draft_crosses_to_the_worker_and_back_to_the_bit() {
    // (The TS's "a Map or a class is the same only as itself" has no counterpart: a Rust draft has no identity. What
    // stands in for it: nothing is lost on the wire, so the worker's draft is never compared with a lossy copy.)
    let d = draft();
    let back: NeighbourhoodDraft = decode(&encode(&d)).unwrap();
    assert!(back == d);
    assert_eq!(draft_hash(&back), draft_hash(&d));
}

// ---- the client's side, over a fake worker that runs `work` ----

#[derive(Default)]
struct Sent(RefCell<Vec<(u32, client_web::jobs::Ask)>>);

struct FakeHost(Rc<Sent>, Rc<Cell<u32>>);
struct FakePort(Rc<Sent>, u32);

impl Host for FakeHost {
    fn start(&mut self, run: u32) -> Result<Box<dyn Port>, String> {
        self.1.set(self.1.get() + 1);
        Ok(Box::new(FakePort(self.0.clone(), run)))
    }
    fn cancel(&self, _: u32) {}
    fn timer(&mut self, _: Option<f64>) {}
    fn now(&self) -> f64 {
        0.0
    }
    fn broke(&self, _: &str) {}
}

impl Port for FakePort {
    fn post(&self, ask: &client_web::jobs::Ask) -> Result<(), String> {
        self.0.0.borrow_mut().push((self.1, ask.clone()));
        Ok(())
    }
    fn terminate(&self) {}
}

/// Runs what was sent, in a worker per run (its templates as posted to it), and tells `jobs` the replies.
fn serve(jobs: &Jobs, sent: &Sent, kept: &mut BTreeMap<u32, bool>) {
    let asks: Vec<_> = sent.0.borrow_mut().drain(..).collect();
    for (run, ask) in asks {
        let notes = RefCell::new(vec![]);
        let (no, note) = (|| false, |n: &[u8]| notes.borrow_mut().push(n.to_vec()));
        let mut pass = Pass::new(&no, &note, Some(content()));
        if ask.kind == "town-templates" {
            keep_templates(&pass, &ask.input).unwrap();
            kept.insert(run, true);
            continue;
        }
        assert!(
            kept.contains_key(&run),
            "a town job before its worker had the templates"
        );
        let output = work(&mut pass, &ask.input).unwrap();
        for note in notes.into_inner() {
            jobs.hear(run, Reply::Note { id: ask.id, note });
        }
        let ran = Default::default();
        jobs.hear(
            run,
            Reply::Answer {
                id: ask.id,
                output,
                ran,
            },
        );
    }
}

fn block_on<F: std::future::Future>(f: F, mut serve: impl FnMut()) -> F::Output {
    use std::task::{Context, Poll, Waker};
    let mut f = std::pin::pin!(f);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(out) = f.as_mut().poll(&mut cx) {
            return out;
        }
        serve();
    }
}

#[test]
fn the_town_jobs_post_the_templates_once_a_worker_and_hold_it_for_the_houses_furnished_ahead() {
    let sent = Rc::new(Sent::default());
    let starts = Rc::new(Cell::new(0));
    let jobs = Jobs::new(Box::new(FakeHost(sent.clone(), starts.clone())), 1000.0);
    let (h, g) = files();
    let towns = TownJobs::new(jobs.clone(), &h, &g);
    let mut kept = BTreeMap::new();
    let land = TownJob::Land {
        world: "country".into(),
        seed: 5.0,
        options: PartialWorldOptions::default(),
    };
    let steps = Rc::new(RefCell::new(vec![]));
    let told = steps.clone();
    let on_step: Box<dyn FnMut(WorldStep)> = Box::new(move |s| told.borrow_mut().push(s));
    let made = block_on(towns.ask(&land, Some(on_step)), || {
        serve(&jobs, &sent, &mut kept)
    });
    let Ok(TownResult::Land { draft, .. }) = made else {
        panic!("no land")
    };
    assert!(draft == land_draft(content(), "country", &PartialWorldOptions::default(), 5.0));
    assert!(steps.borrow().is_empty(), "a land tells no world steps");
    // A second ask goes to the same worker, which has the templates already; a town's steps reach the asker.
    let town = TownJob::Town(LayAsk {
        land: draft.clone(),
        seed: 5.0,
        name: None,
        options: PartialWorldOptions::default(),
        site: None,
        water_kept: true,
    });
    let told = steps.clone();
    let on_step: Box<dyn FnMut(WorldStep)> = Box::new(move |s| told.borrow_mut().push(s));
    block_on(towns.ask(&town, Some(on_step)), || {
        serve(&jobs, &sent, &mut kept)
    })
    .unwrap();
    assert_eq!((starts.get(), kept.len()), (1, 1));
    assert_eq!(steps.borrow().last(), Some(&WorldStep::Houses));
    // Furnishing ahead holds the worker until the town file is made.
    let town = draft;
    let held = block_on(towns.furnish_ahead(&town, vec![]), || {
        serve(&jobs, &sent, &mut kept)
    });
    assert_eq!(held.unwrap().0, 0);
    assert!(towns.furnished.borrow().is_some());
    jobs.idle();
    assert_eq!(jobs.run(), 1, "held");
    towns.let_furnished_go();
    jobs.idle();
    assert_eq!(jobs.run(), 0);
    // A fresh worker is sent the templates again.
    block_on(towns.ask(&land, None), || serve(&jobs, &sent, &mut kept)).unwrap();
    assert_eq!((starts.get(), kept.len()), (2, 2));
}

#[test]
fn a_cancel_stops_a_job_at_its_next_part() {
    let t = templates();
    let land = land_draft(content(), "country", &PartialWorldOptions::default(), 3.0);
    let job = TownJob::Town(LayAsk {
        land,
        seed: 3.0,
        name: None,
        options: PartialWorldOptions::default(),
        site: None,
        water_kept: true,
    });
    let mut asked = vec![];
    let out = run_town_job(content(), &t, &job, &mut |s| {
        asked.push(s);
        // (Cancelled as its roads are told: it stops before its land is settled.)
        s != Some(WorldStep::Roads)
    });
    assert_eq!(out.err(), Some(Stop::Cancelled));
    assert!(!asked.contains(&Some(WorldStep::Grade)));
}

/// A city's settles timed (`cargo test -p client-game --release -- --ignored --nocapture a_citys`): the first `edit` job
/// of a worker making every house, then one with them made, and the wire's cost both ways.
#[test]
#[ignore]
fn a_citys_settle_timed() {
    use client_base::protocol_town::TownSize;
    let options = PartialWorldOptions {
        town: Some(TownSize::City),
        ..Default::default()
    };
    let t0 = std::time::Instant::now();
    let job = TownJob::World {
        world: "country".into(),
        seed: 7.0,
        name: None,
        options,
        land: None,
    };
    let (TownResult::World(city), _) = in_worker(&job) else {
        panic!("not a world")
    };
    println!(
        "city: {} lots, made in {:.0} ms",
        city.draft.slots.len(),
        t0.elapsed().as_secs_f64() * 1e3
    );
    // Step 3's village ghost on every pointer move over the city's land: the first after an edit, then the rest.
    let (plan, t) = (city.plan.clone().unwrap(), templates());
    let at = |k: usize| {
        (
            (k * 37 % 97) as f64 / 97.0 * plan.width,
            (k * 61 % 89) as f64 / 89.0 * plan.depth,
        )
    };
    let t0 = std::time::Instant::now();
    let _ = client_worldgen::edit::villages::can_place_village(&plan, &t, at(0).0, at(0).1, false);
    let first = t0.elapsed().as_secs_f64() * 1e3;
    let t0 = std::time::Instant::now();
    for k in 1..=500 {
        let _ = client_worldgen::edit::villages::can_place_village(
            &plan,
            &t,
            at(k).0,
            at(k).1,
            k % 2 == 0,
        );
    }
    println!(
        "can_place_village on the city: first {first:.2} ms, then {:.3} ms a move",
        t0.elapsed().as_secs_f64() * 1e3 / 500.0
    );
    // A fresh worker (no houses made), then the same worker again.
    TEMPLATES.with(|k| *k.borrow_mut() = None);
    let edit = TownJob::Edit {
        plan: city.plan.clone().unwrap(),
        steps: None,
        before: city.marks.clone(),
        check: true,
    };
    for label in ["cold", "warm", "warm"] {
        let t0 = std::time::Instant::now();
        let input = encode(&edit);
        let enc = t0.elapsed();
        let (TownResult::Edit(e), _) = in_worker(&edit) else {
            panic!("not settled")
        };
        let all = t0.elapsed();
        if label == "cold" {
            let kb = |v: Value| serde_json::to_vec(&v).unwrap().len() / 1024;
            let p = serde_json::to_value(&e.preview).unwrap();
            let parts: Vec<String> = p
                .as_object()
                .unwrap()
                .iter()
                .map(|(k, v)| format!("{k} {}", kb(v.clone())))
                .collect();
            let d = serde_json::to_value(&e.draft).unwrap();
            let open: Vec<String> = d["open"]
                .as_object()
                .unwrap()
                .iter()
                .map(|(k, v)| format!("{k} {}", kb(v.clone())))
                .collect();
            println!(
                "preview KB: {}\ndraft KB {}; open: {}",
                parts.join(", "),
                kb(d.clone()),
                open.join(", ")
            );
        }
        let t1 = std::time::Instant::now();
        let out = encode(&TownResult::Edit(e));
        let back: TownResult = decode(&out).unwrap();
        let wire = t1.elapsed();
        drop(back);
        println!(
            "settle {label}: {:.0} ms in all (job in {:.0} KB, encoded in {:.1} ms; answer {:.0} KB, encoded + decoded in {:.1} ms)",
            all.as_secs_f64() * 1e3,
            input.len() as f64 / 1024.0,
            enc.as_secs_f64() * 1e3,
            out.len() as f64 / 1024.0,
            wire.as_secs_f64() * 1e3
        );
    }
}
