//! The big-world benchmark: a synthetic open world of hamlets (`common::hamlets::grid`: streets of
//! the shipped houses, with the content's storeys and basement, and open country between them) as
//! big as a town file may be, with as many residents as a town holds. It measures what the open
//! world costs the simulation: how long the world takes to load, how much memory it holds (a
//! counting allocator), how fast it ticks with lower detail on and the view on one hamlet (ticks
//! per second, the 99th percentile and the slowest tick), what the searches cost (tiles expanded
//! per A* search), and how long the town takes to catch up after one object is placed and after
//! one wall is built.
//!
//! Timing depends on the machine, so it is opt-in and prints its numbers:
//! `cargo test --release -p sim-core --test big_world -- --ignored --nocapture`
//! with `SIZE=1024` (default 256), `RESIDENTS=640` (default: as many as a town holds; the hamlets
//! of a 1024 world have homes for about 580) and
//! `HOURS=6` (game hours to run, default 4) in the environment. The world is a town with roads and
//! areas; `OPEN=0` makes it one without them (as the first baseline was measured on).
//! `--features profile` adds where the ticks' time went, phase by phase (`profile.rs`).
//! On macOS each step's instructions are counted too (`step instructions`, `INS_TOP=<n>` for the
//! n steps with the most and their game time): compare builds by those, not by rates, which
//! a busy machine moves by 4× while the counts stay within 0.2 %.
//! `WORLDS=worlds.json` (a file from `cargo world-sample`) runs a real Big town instead,
//! the `WORLD`th in it (default 0), as it was made (`SIZE` and `RESIDENTS` don't apply), the view on
//! the player's home.
//!
//! `WATCH=320` (or any side in tiles) runs it as the game does at 10× (speed 3, the fastest the
//! player picks at any hour) instead: the camera's square of that side round the player's home is
//! the full-detail area and what's drawn (`set_view` and `set_watch`, as the worker's `set_watch`
//! sets both), and each real-time step is `World::advance` and a snapshot written
//! (`sim_core::snapshot::write`). It reports ticks a second, the 99th percentile of a step (10
//! ticks), the slowest game hour and how many residents are at full detail. (Its save hash is not the lot view's: the full-detail area
//! changes what happens.)
//!
//! Both say the slowest game hour (its ticks a second), and print `bench:` lines a script reads
//! (`tools/bench/tiers.sh`).

#[path = "sim/common/mod.rs"]
#[allow(dead_code)] // (The sim tests' helpers: this binary uses a few.)
mod common;

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use sim_core::World;
use sim_core::world::MAX_SIMS;

/// The system allocator, counting the bytes held now and at most.
struct Counting;

static HELD: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let p = unsafe { System.alloc(layout) };
        if !p.is_null() {
            let held = HELD.fetch_add(layout.size(), Ordering::Relaxed) + layout.size();
            PEAK.fetch_max(held, Ordering::Relaxed);
        }
        p
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) };
        HELD.fetch_sub(layout.size(), Ordering::Relaxed);
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let p = unsafe { System.realloc(ptr, layout, new_size) };
        if !p.is_null() {
            if new_size >= layout.size() {
                let grown = new_size - layout.size();
                let held = HELD.fetch_add(grown, Ordering::Relaxed) + grown;
                PEAK.fetch_max(held, Ordering::Relaxed);
            } else {
                HELD.fetch_sub(layout.size() - new_size, Ordering::Relaxed);
            }
        }
        p
    }
}

#[global_allocator]
static ALLOC: Counting = Counting;

fn env(name: &str, default: usize) -> usize {
    std::env::var(name)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

fn mb(bytes: usize) -> f64 {
    bytes as f64 / (1024.0 * 1024.0)
}

/// How often something that took `d` fits in a second.
fn per_s(d: Duration) -> f64 {
    1.0 / d.as_secs_f64().max(1e-9)
}

use sim_core::profile::instructions;

/// A step's instructions by phase (`sim_core::profile::totals`).
type Phases = Vec<(&'static str, u64)>;

#[test]
#[ignore]
fn big_world_benchmark() {
    let size = env("SIZE", 256) as i64;
    let residents = env("RESIDENTS", MAX_SIMS);
    let hours = env("HOURS", 4) as u64;
    let open = env("OPEN", 1) != 0;
    let content = common::content();
    let real = std::env::var("WORLDS").ok().map(|path| {
        let file = std::fs::read_to_string(&path).expect("the WORLDS file");
        let worlds: serde_json::Value = serde_json::from_str(&file).expect("WORLDS is JSON");
        worlds[env("WORLD", 0)]["town"].to_string()
    });
    let (town, hamlets) = match &real {
        Some(town) => (town.clone(), Vec::new()),
        None => common::hamlets::grid(&content, 7, size, 6, residents, open),
    };

    // Loading: the town file to a world, as a new game does.
    let before = HELD.load(Ordering::Relaxed);
    PEAK.store(before, Ordering::Relaxed);
    let start = Instant::now();
    let mut w = World::from_json(&content, &town, 7).expect("the big world loads");
    let load = start.elapsed();
    let (held, peak) = (
        HELD.load(Ordering::Relaxed) - before,
        PEAK.load(Ordering::Relaxed) - before,
    );
    eprintln!(
        "{size}² ({}): {} hamlets, {} plots, {} objects, {} residents, grid {}×{} ({} storeys{})",
        if real.is_some() {
            "a real Big town"
        } else if open {
            "big, with roads"
        } else {
            "no open-world fields"
        },
        hamlets.len(),
        w.plots.len(),
        w.objects.len(),
        w.sims.len(),
        w.lot.width,
        w.lot.depth,
        w.storeys,
        if w.lowest_storey() < 0 {
            " and a basement"
        } else {
            ""
        },
    );
    eprintln!(
        "load {:.2} loads/s, heap {:.1} MB held after loading ({:.1} MB at most while loading)",
        per_s(load),
        mb(held),
        mb(peak)
    );

    // Ticking: lower detail on, the view on the first hamlet (where the player lives); or (WATCH)
    // the camera's square round it, as the game streams it.
    w.lod = true;
    let view = hamlets.first().copied().unwrap_or_else(|| {
        let home = w.households.iter().find(|h| h.player).and_then(|h| h.plot);
        let p = &w.plots[home.expect("a player household with a home") as usize];
        [p.x, p.z, p.x + p.w, p.z + p.d]
    });
    let watch = std::env::var("WATCH")
        .ok()
        .and_then(|v| v.parse::<i32>().ok())
        .map(|side| {
            let (cx, cz) = ((view[0] + view[2]) / 2, (view[1] + view[3]) / 2);
            let (w0, d0) = (w.lot.width as i32, w.storey_depth());
            let x0 = (cx - side / 2).clamp(0, (w0 - side).max(0));
            let z0 = (cz - side / 2).clamp(0, (d0 - side).max(0));
            [x0, z0, (x0 + side).min(w0), (z0 + side).min(d0)]
        });
    match watch {
        Some(rect) => {
            w.set_view(Some(rect));
            w.set_watch(Some(rect));
            w.apply(sim_core::Command::SetSpeed { speed: 3 })
                .expect("10×");
            eprintln!("watch {rect:?} at speed 3 (10×), a step and a snapshot at a time");
        }
        None => w.set_view(Some(view)),
    }
    sim_core::path::take_search_stats();
    // The first tick finds the rooms, the walkable regions and the indexes from scratch: part of
    // starting the game, timed on its own.
    let t = Instant::now();
    w.tick_once();
    eprintln!(
        "first tick {:.1} ticks/s (load and first tick {:.2} per second)",
        per_s(t.elapsed()),
        per_s(load + t.elapsed())
    );
    let ticks = hours * 60 * sim_core::TICKS_PER_MINUTE;
    let hour_ticks = 60 * sim_core::TICKS_PER_MINUTE;
    let mut times = Vec::with_capacity(ticks as usize);
    sim_core::profile::reset();
    // (The public parking spots taken, by cars on a trip there or on their way to one: the most at
    // once, and the ticks nine in ten or more were taken; outside the timing.)
    let spots = w.travel.file.parking.len();
    let (mut most_parked, mut full_ticks) = (0, 0u64);
    let mut ticking = Duration::ZERO;
    // (Each game hour's time, and with WATCH each step's and how many were at full detail.)
    let mut hourly = vec![Duration::ZERO; hours as usize];
    let mut steps: Vec<Duration> = Vec::new();
    // (Each step's instructions and its first tick, with WATCH.)
    let mut step_ins: Vec<(u64, u64)> = Vec::new();
    // `INS_PHASES=<M>` (with `--features profile`): each step over that many million
    // instructions, split by phase (its first tick, its instructions, the phases' own).
    let heavy = env("INS_PHASES", 0) as u64 * 1_000_000;
    let mut heavy_steps: Vec<(u64, u64, Phases)> = Vec::new();
    let (mut detail_sum, mut detail_most, mut detail_n) = (0usize, 0usize, 0usize);
    let start_tick = w.tick;
    let mut snapshot = vec![0f32; sim_core::snapshot::CAPACITY];
    while w.tick - start_tick < ticks {
        let before = w.tick;
        let ins = instructions();
        let phases_before = if heavy > 0 {
            sim_core::profile::totals()
        } else {
            Vec::new()
        };
        let t = Instant::now();
        if watch.is_some() {
            w.advance();
            sim_core::snapshot::write(&w, &mut snapshot);
        } else {
            w.tick_once();
        }
        let dt = t.elapsed();
        let ins = instructions() - ins;
        ticking += dt;
        let ran = (w.tick - before).max(1);
        if watch.is_some() {
            steps.push(dt);
            step_ins.push((ins, before));
            if heavy > 0 && ins > heavy {
                let was = |n: &str| phases_before.iter().find(|p| p.0 == n).map_or(0, |p| p.1);
                let mut own: Vec<(&'static str, u64)> = sim_core::profile::totals()
                    .into_iter()
                    .map(|(n, v)| (n, v - was(n)))
                    .filter(|p| p.1 > 0)
                    .collect();
                own.sort_unstable_by_key(|p| std::cmp::Reverse(p.1));
                heavy_steps.push((before, ins, own));
            }
            let full = (0..w.sims.len())
                .filter(|&i| w.sims[i].here() && w.full_detail(i))
                .count();
            detail_sum += full;
            detail_most = detail_most.max(full);
            detail_n += 1;
        }
        // (A step's ticks, each its share of the step's time.)
        for k in 0..ran {
            times.push(dt / ran as u32);
            let hour = ((before + k - start_tick) / hour_ticks) as usize;
            if let Some(h) = hourly.get_mut(hour) {
                *h += dt / ran as u32;
            }
        }
        let parked = w.cars.iter().filter(|c| c.trip.is_some()).count();
        most_parked = most_parked.max(parked);
        full_ticks += ran * u64::from(spots > 0 && parked * 10 >= spots * 9);
    }
    let ticks = w.tick - start_tick;
    let total = ticking;
    let searches = sim_core::path::take_search_stats();
    let mut slowest: Vec<(Duration, usize)> = times.iter().copied().zip(0..).collect();
    slowest.sort_unstable_by(|a, b| b.cmp(a));
    let from = w.tick - ticks;
    let at = |t: usize| {
        let m = sim_core::clock::total_minutes(from + t as u64) as u32 % (24 * 60);
        format!("{:02}:{:02}", m / 60, m % 60)
    };
    // `SLOW=<ticks/s>`: every tick slower than that, with its game time.
    if let Some(slow) = std::env::var("SLOW")
        .ok()
        .and_then(|v| v.parse::<f64>().ok())
    {
        for (t, d) in times.iter().enumerate().filter(|(_, d)| per_s(**d) < slow) {
            eprintln!("slow tick {t} at {}: {:.0} ticks/s", at(t), per_s(*d));
        }
    }
    eprintln!(
        "slowest ticks (ticks/s, tick, time): {:?}",
        slowest[..5.min(slowest.len())]
            .iter()
            .map(|(d, t)| (format!("{:.0}", per_s(*d)), *t, at(*t)))
            .collect::<Vec<_>>()
    );
    times.sort_unstable();
    let p99 = times[(times.len() * 99 / 100).min(times.len() - 1)];
    let max = *times.last().unwrap();
    let rate = ticks as f64 / total.as_secs_f64();
    eprintln!(
        "{ticks} ticks ({hours} game hours): {rate:.0} ticks/s, {:.0} ticks/s at p99, {:.0} ticks/s at the slowest",
        per_s(p99),
        per_s(max),
    );
    // The slowest game hour, at its own rate (a hitch spreads over its hour; the rush hours are
    // what 10× must keep up with).
    let (worst_hour, worst) = hourly
        .iter()
        .copied()
        .enumerate()
        .max_by_key(|&(_, d)| d)
        .unwrap_or((0, Duration::ZERO));
    let worst_rate = hour_ticks as f64 / worst.as_secs_f64().max(1e-9);
    let worst_at = sim_core::clock::total_minutes(start_tick + worst_hour as u64 * hour_ticks)
        as u32
        % (24 * 60)
        / 60;
    eprintln!("slowest game hour {worst_at:02}:00: {worst_rate:.0} ticks/s");
    let step_p99 = if steps.is_empty() {
        0.0
    } else {
        steps.sort_unstable();
        let at = (steps.len() * 99 / 100).min(steps.len() - 1);
        eprintln!(
            "{} steps of {} ticks: p99 {:.1} steps/s, slowest {:.1} steps/s (real time needs {} a second); full detail {:.0} residents on average, {detail_most} at most",
            steps.len(),
            sim_core::clock::TICKS_PER_STEP[3],
            per_s(steps[at]),
            per_s(*steps.last().unwrap()),
            sim_core::TICKS_PER_SECOND,
            detail_sum as f64 / detail_n.max(1) as f64,
        );
        per_s(steps[at])
    };
    // A step's work in instructions (what to compare builds by: unlike its time, a busy machine
    // doesn't change it). `INS_TOP=<n>`: the n steps with the most, with their game time.
    if step_ins.iter().any(|s| s.0 > 0) {
        let mut sorted: Vec<u64> = step_ins.iter().map(|s| s.0).collect();
        sorted.sort_unstable();
        let q = |f: f64| {
            sorted[((sorted.len() as f64 * f) as usize).min(sorted.len() - 1)] as f64 / 1e6
        };
        eprintln!(
            "step instructions (M): total {:.0}, median {:.1}, p99 {:.1}, p99.9 {:.1}, max {:.1}",
            sorted.iter().sum::<u64>() as f64 / 1e6,
            q(0.5),
            q(0.99),
            q(0.999),
            q(1.0),
        );
        let top = env("INS_TOP", 0);
        if top > 0 {
            let mut most = step_ins.clone();
            most.sort_unstable_by_key(|a| std::cmp::Reverse(a.0));
            for (ins, tick) in most.iter().take(top) {
                eprintln!(
                    "  {:.1} M at {} (tick {})",
                    *ins as f64 / 1e6,
                    at((tick - from) as usize),
                    tick
                );
            }
        }
    }
    heavy_steps.sort_unstable_by_key(|s| std::cmp::Reverse(s.1));
    for (tick, ins, own) in heavy_steps.iter().take(env("INS_TOP", 10)) {
        let when = at((tick - from) as usize);
        eprintln!(
            "heavy step at {when} (tick {tick}): {:.1} M",
            *ins as f64 / 1e6
        );
        for (name, v) in own.iter().take(14) {
            eprintln!("    {:8.1} M  {name}", *v as f64 / 1e6);
        }
    }
    // (One line for scripts: ticks/s, the slowest hour's, its hour, a step's p99 steps/s, full detail on
    // average and at most.)
    eprintln!(
        "bench: rate {rate:.0} worst_hour {worst_rate:.0} at {worst_at:02} step_p99 {step_p99:.1} full {:.0} full_most {detail_most}",
        detail_sum as f64 / detail_n.max(1) as f64,
    );
    // (Where the ticks' time went, phase by phase: with `--features profile` only.)
    eprint!("{}", sim_core::profile::report());
    // (The work taxis: runs booked, riders left at the kerb, and arrivals at work, each list the
    // latest 4096: of runs timed to be there in time, how many after the start; of late runs.)
    let t = &w.taxis;
    let late = |l: &[(u32, i64)]| l.iter().filter(|a| a.1 > 0).count();
    eprintln!(
        "taxis: {} runs, {} left at the kerb; {} arrivals timed in time ({} late), {} by late runs ({} late)",
        t.next_id,
        t.left_behind,
        t.arrivals.len(),
        late(&t.arrivals),
        t.late_arrivals.len(),
        late(&t.late_arrivals),
    );
    #[cfg(feature = "profile")]
    eprint!("{}", sim_core::cars::census::report());
    for (h, d) in hourly.iter().enumerate() {
        let at = sim_core::clock::total_minutes(start_tick + h as u64 * hour_ticks) as u32
            % (24 * 60)
            / 60;
        eprintln!(
            "hour {h} ({at:02}:00): {:.0} ticks/s",
            hour_ticks as f64 / d.as_secs_f64()
        );
    }
    #[cfg(feature = "profile")]
    {
        let mut slow = sim_core::profile::take_ticks();
        eprintln!("slow ticks recorded: {}", slow.len());
        let hm = |t: u64| {
            let m = sim_core::clock::total_minutes(t) as u32;
            format!("d{} {:02}:{:02}", m / (24 * 60), m % (24 * 60) / 60, m % 60)
        };
        // (How many slow ticks fell in each game hour.)
        let mut by_hour = std::collections::BTreeMap::<String, (usize, f64)>::new();
        for r in &slow {
            let m = sim_core::clock::total_minutes(r.tick) as u32;
            let e = by_hour
                .entry(format!("d{} {:02}h", m / (24 * 60), m % (24 * 60) / 60))
                .or_default();
            e.0 += 1;
            e.1 += r.wall.as_secs_f64();
        }
        // (Per hour: how many, and the rate of them taken together, in ticks/s.)
        let by_hour: std::collections::BTreeMap<_, _> = by_hour
            .into_iter()
            .map(|(k, (n, secs))| (k, (n, (n as f64 / secs.max(1e-9)).round())))
            .collect();
        eprintln!("slow ticks by hour (count, ticks/s): {by_hour:?}");
        if std::env::var("TICK_ALL").is_ok() {
            for r in &slow {
                eprintln!(
                    "TICK {} {} {:.0} ticks/s | {} | {} | {}",
                    r.tick,
                    hm(r.tick),
                    per_s(r.wall),
                    r.phases
                        .iter()
                        .map(|e| format!("{}={:.0}/{}", e.0, per_s(e.1), e.2))
                        .collect::<Vec<_>>()
                        .join(" "),
                    r.maxes
                        .iter()
                        .map(|e| format!("{}={:.0}/{}", e.0, per_s(e.1), e.2))
                        .collect::<Vec<_>>()
                        .join(" "),
                    r.counts
                        .iter()
                        .map(|e| format!("{}={}", e.0, e.1))
                        .collect::<Vec<_>>()
                        .join(" "),
                );
            }
        }
        slow.sort_by_key(|r| std::cmp::Reverse(r.wall));
        for r in slow.iter().take(env("TOP", 25)) {
            let mut ph: Vec<_> = r.phases.iter().filter(|e| per_s(e.1) <= 10_000.0).collect();
            ph.sort_by_key(|e| std::cmp::Reverse(e.1));
            eprintln!(
                "SLOW tick {} ({}): {:.0} ticks/s | {} | max {} | {}",
                r.tick,
                hm(r.tick),
                per_s(r.wall),
                ph.iter()
                    .map(|e| format!("{} {:.0}/{}", e.0, per_s(e.1), e.2))
                    .collect::<Vec<_>>()
                    .join(", "),
                r.maxes
                    .iter()
                    .map(|e| format!("{} {:.0} ({} <5000/s)", e.0, per_s(e.1), e.2))
                    .collect::<Vec<_>>()
                    .join(", "),
                r.counts
                    .iter()
                    .map(|e| format!("{} {}", e.0, e.1))
                    .collect::<Vec<_>>()
                    .join(", "),
            );
        }
    }
    eprintln!(
        "A*: {} searches, {:.0} tiles each on average, {} at most; {} found no way or gave up, {:.0} tiles each",
        searches.searches,
        searches.nodes as f64 / searches.searches.max(1) as f64,
        searches.max_nodes,
        searches.failed,
        searches.failed_nodes as f64 / searches.failed.max(1) as f64,
    );
    eprintln!(
        "parking: {spots} public spots, at most {most_parked} taken at once, nine in ten or more taken {:.1} game hours of {hours}",
        full_ticks as f64 / (60 * sim_core::TICKS_PER_MINUTE) as f64
    );
    eprintln!(
        "heap {:.1} MB held after ticking ({:.1} MB at most), {} residents and {} cars by then",
        mb(HELD.load(Ordering::Relaxed) - before),
        mb(PEAK.load(Ordering::Relaxed) - before),
        w.sims.iter().filter(|s| s.here()).count(),
        w.cars.len(),
    );

    let t = Instant::now();
    let json = w.save_json();
    let saved = t.elapsed();
    let t = Instant::now();
    World::from_save_json(&content, &json).expect("the save loads");
    // (The save's hash: a change meant to keep results as they were keeps it.)
    let hash = json.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    });
    eprintln!(
        "save {:.0} KB (hash {hash:016x}) at {:.1} saves/s, loaded back at {:.1} loads/s",
        json.len() as f64 / 1024.0,
        per_s(saved),
        per_s(t.elapsed())
    );
    eprintln!("bench: hash {hash:016x}");

    // One object placed in the player's garden (the rooms are scored again for it as it's
    // placed: `catch_up_rooms`), then what catching up costs: the walkable regions, the
    // objects-by-plot index and the links (`refresh_navigation`).
    let home = w
        .households
        .iter()
        .position(|h| h.player)
        .expect("a player household");
    let plot = &w.plots[w.households[home].plot.expect("a home") as usize];
    let spots: Vec<[i32; 3]> = (plot.z..plot.z + plot.d)
        .flat_map(|z| (plot.x..plot.x + plot.w).map(move |x| [x, z, 0]))
        .collect();
    let mut tried = None;
    let mut placing = Duration::ZERO;
    let placed = spots.iter().any(|&at| {
        let t = Instant::now();
        let r = w.apply(sim_core::Command::Buy {
            household: home as u32,
            object: "plant".into(),
            at: Some(at),
            colors: Default::default(),
            turn: None,
            offset: None,
            size: None,
            tall: None,
        });
        placing = t.elapsed();
        tried = r.as_ref().err().map(|e| e.to_string());
        r.is_ok()
    });
    if placed {
        let t = Instant::now();
        w.refresh_walkable();
        let reach = t.elapsed();
        let t = Instant::now();
        w.refresh_navigation();
        let index = t.elapsed();
        // (And finding every room again, as a wall built does.)
        let t = Instant::now();
        w.refresh_rooms();
        let all_rooms = t.elapsed();
        eprintln!(
            "one object placed at {:.0}/s (its rooms scored again), then walkable regions catch up at {:.0}/s, objects' index and links at {:.0}/s (all the rooms found again: {:.0}/s)",
            per_s(placing),
            per_s(reach),
            per_s(index),
            per_s(all_rooms)
        );
    } else {
        eprintln!("one object placed: nowhere to put it ({tried:?})");
    }

    // One wall built in the player's garden (the rooms found again round it as it's built,
    // then scored), then what catching up costs, as for the object.
    let mut tried = None;
    let mut building = Duration::ZERO;
    let built = spots.iter().any(|&[x, z, _]| {
        if w.lot.room_at(x, z) != sim_core::lot::OUTDOORS
            || w.lot.room_at(x, z - 1) != sim_core::lot::OUTDOORS
        {
            return false;
        }
        let t = Instant::now();
        let r = w.apply(sim_core::Command::Build {
            household: home as u32,
            edits: vec![sim_core::command::EdgeEdit::new(
                sim_core::command::EdgeAxis::H,
                x,
                z,
                sim_core::command::EdgeKind::Wall,
            )],
        });
        building = t.elapsed();
        tried = r.as_ref().err().map(|e| e.to_string());
        r.is_ok()
    });
    if built {
        let t = Instant::now();
        w.refresh_walkable();
        let reach = t.elapsed();
        let t = Instant::now();
        w.refresh_navigation();
        let index = t.elapsed();
        eprintln!(
            "one wall built at {:.0}/s (its rooms found and scored again), then walkable regions catch up at {:.0}/s, objects' index and links at {:.0}/s",
            per_s(building),
            per_s(reach),
            per_s(index)
        );
    } else {
        eprintln!("one wall built: nowhere to put it ({tried:?})");
    }

    // A garage built on the player's lot (only its tiles' walking changes: `cars::garages_changed`),
    // then what catching up costs, as for the object.
    let mut tried: std::collections::BTreeMap<String, usize> = Default::default();
    let mut garaging = Duration::ZERO;
    let home_plot = w.households[home].plot.expect("a home");
    w.apply(sim_core::Command::AddFunds {
        household: home as u32,
        amount: 100_000,
    })
    .expect("money for it");
    let built = w.garages.iter().all(|g| g.plot != home_plot)
        && spots.iter().any(|&[x, z, _]| {
            [0u8, 1].into_iter().any(|rot| {
                // (On 4 × 6 tiles from (x, z), or 6 × 4 turned, its walls in the middle of them.)
                let (gw, gd) = if rot == 0 { (3.2, 5.4) } else { (5.4, 3.2) };
                let (x0, z0) = (
                    x as f32 + (if rot == 0 { 4.0 } else { 6.0 } - gw) / 2.0,
                    z as f32 + (if rot == 0 { 6.0 } else { 4.0 } - gd) / 2.0,
                );
                let t = Instant::now();
                let r = w.apply(sim_core::Command::BuildGarage {
                    household: home as u32,
                    x0,
                    z0,
                    x1: x0 + gw,
                    z1: z0 + gd,
                    rot,
                });
                garaging = t.elapsed();
                if let Err(e) = &r {
                    *tried.entry(e.to_string()).or_default() += 1;
                }
                r.is_ok()
            })
        });
    if built {
        let t = Instant::now();
        w.refresh_walkable();
        let reach = t.elapsed();
        let t = Instant::now();
        w.refresh_navigation();
        let index = t.elapsed();
        eprintln!(
            "one garage built at {:.0}/s, then walkable regions catch up at {:.0}/s, objects' index and links at {:.0}/s",
            per_s(garaging),
            per_s(reach),
            per_s(index)
        );
    } else {
        eprintln!("one garage built: nowhere to put it ({tried:?})");
    }
}
