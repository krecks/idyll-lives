//! No allocation per frame (S-04's row): the residents' scripted lot, once warm, posed frame after frame with the
//! heap counted on this thread.

use super::*;
use std::alloc::{GlobalAlloc, Layout, System};

struct Counting;
thread_local! {
    static ON: Cell<bool> = const { Cell::new(false) };
    static COUNT: Cell<usize> = const { Cell::new(0) };
    static TRACE: Cell<bool> = const { Cell::new(false) };
    static SITES: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        if ON.with(Cell::get) {
            COUNT.with(|c| c.set(c.get() + 1));
            if TRACE.with(Cell::get) {
                ON.with(|o| o.set(false));
                let bt = std::backtrace::Backtrace::force_capture().to_string();
                let site: Vec<&str> = bt
                    .lines()
                    .filter(|l| l.contains("client_scene::") && !l.contains("allocs"))
                    .take(3)
                    .collect();
                SITES.with(|s| s.borrow_mut().push(site.join(" <- ")));
                ON.with(|o| o.set(true));
            }
        }
        unsafe { System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        unsafe { System.dealloc(p, l) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        if ON.with(Cell::get) {
            COUNT.with(|c| c.set(c.get() + 1));
            if TRACE.with(Cell::get) {
                ON.with(|o| o.set(false));
                let bt = std::backtrace::Backtrace::force_capture().to_string();
                let site: Vec<&str> = bt
                    .lines()
                    .filter(|l| l.contains("client_scene::") && !l.contains("allocs"))
                    .take(3)
                    .collect();
                SITES.with(|s| {
                    s.borrow_mut()
                        .push(format!("realloc {}", site.join(" <- ")))
                });
                ON.with(|o| o.set(true));
            }
        }
        unsafe { System.realloc(p, l, n) }
    }
}
#[global_allocator]
static A: Counting = Counting;

/// Allocations while `f` runs (this thread's).
fn counted(f: impl FnOnce()) -> usize {
    COUNT.with(|c| c.set(0));
    ON.with(|o| o.set(true));
    f();
    ON.with(|o| o.set(false));
    COUNT.with(Cell::get)
}

/// The scripted lot (sleeping, a cuddle, sitting at a table, a ride, talking and hugging, carrying, a guitar, a
/// shower, walkers), warm: frames between its scripts' changes allocate nothing; and over the whole run, the frames
/// that do (a clip changing, a new prop asked for) are a few.
#[test]
fn no_allocation_per_frame() {
    let t = Rc::new(Cell::new(0.0));
    let view = RecView {
        part_tops: true,
        cam: Some([0.0, 6.0, 12.0, 720.0, 0.8]),
        ..RecView::default()
    };
    let (mut c, lot, layout) = scripted(view, t.clone());
    let cap = layout.capacity as usize;
    let (mut prev, mut curr) = (vec![0f32; cap], vec![0f32; cap]);
    let mut shadows = vec![0f32; MAX_CHARACTERS * 16];
    let step_s = 1.0 / 20.0;
    let mut tick = 0usize;
    write_snapshot(&lot, &layout, &mut prev, 0.0);
    write_snapshot(&lot, &layout, &mut curr, step_s);
    let mut per_frame = Vec::new();
    for f in 0..30 * 12 {
        let tt = f as f64 / 30.0;
        t.set(tt);
        while (tick + 1) as f64 * step_s <= tt {
            tick += 1;
            prev.copy_from_slice(&curr);
            write_snapshot(&lot, &layout, &mut curr, (tick + 1) as f64 * step_s);
        }
        let alpha = (tt - tick as f64 * step_s) / step_s;
        let now = 1000.0 + tt * 1000.0;
        block_on(c.build_props());
        c.view_mut().cam = Some([
            (tt * 0.3).sin() * (2.0 + tt),
            1.6 + tt * 0.4,
            (tt * 0.3).cos() * (2.0 + tt),
            720.0,
            0.8,
        ]);
        c.set_clock_ms(now);
        let frame = ResidentFrame {
            prev: &prev,
            curr: &curr,
            alpha,
            steps: 1.0,
            layout: &layout,
            now,
        };
        TRACE.with(|x| x.set(f >= 60 && std::env::var("ALLOC_TRACE").is_ok()));
        let n = counted(|| c.update(&frame, &all, &mut shadows, f64::INFINITY, None));
        TRACE.with(|x| x.set(false));
        per_frame.push(n);
    }
    let mut sites: Vec<String> = SITES.with(|s| s.borrow().clone());
    sites.sort();
    let mut counts: Vec<(usize, String)> = Vec::new();
    for s in sites {
        match counts.last_mut() {
            Some((n, l)) if *l == s => *n += 1,
            _ => counts.push((1, s)),
        }
    }
    counts.sort_by_key(|c| std::cmp::Reverse(c.0));
    for (n, s) in counts.iter().take(25) {
        eprintln!("{n} {s}");
    }
    // Once warm (2 s in), most frames allocate nothing; those that do, a clip or a prop changing.
    let warm = &per_frame[60..];
    let quiet = warm.iter().filter(|&&n| n == 0).count();
    let total: usize = warm.iter().sum();
    eprintln!(
        "frames allocating: {} of {}, {total} allocations; worst {}",
        warm.len() - quiet,
        warm.len(),
        warm.iter().max().unwrap()
    );
    assert!(
        quiet * 10 >= warm.len() * 9,
        "{} of {} frames allocate",
        warm.len() - quiet,
        warm.len()
    );
}

/// Six residents standing about and two walking up and down, warm: not one allocation in 8 s of frames (idle
/// variations, blinks, glances, gaits and all).
#[test]
fn no_allocation_in_a_steady_scene() {
    let mut c = characters(
        RecView {
            cam: Some([0.0, 1.6, 6.0, 720.0, 0.8]),
            ..RecView::default()
        },
        true,
    );
    let sims: Vec<SimInfo> = (0..8)
        .map(|i| {
            sim(
                i,
                if i % 2 == 1 { "female" } else { "male" },
                serde_json::json!({}),
            )
        })
        .collect();
    build(&mut c, &sims, &[], Keep::None);
    let (tps, tpm, ds) = tick_rates();
    let layout = layout(&FIELDS, tps, tpm, ds);
    let write = |snap: &mut [f32], t: f64| {
        let k = &layout.sim;
        snap[layout.header.speed as usize] = 1.0;
        snap[layout.header.sim_count as usize] = 8.0;
        for i in 0..8 {
            let o = layout.header_len + i as f64 * layout.sim_stride;
            let walker = i >= 6;
            let u = (t * 0.2 + i as f64) % 2.0;
            for (f, v) in [
                (k.id, i as f64),
                (k.x, i as f64 * 1.5),
                (
                    k.z,
                    if walker {
                        4.0 * if u > 1.0 { 2.0 - u } else { u }
                    } else {
                        0.0
                    },
                ),
                (
                    k.yaw,
                    if walker && u > 1.0 {
                        std::f64::consts::PI
                    } else {
                        0.0
                    },
                ),
                (k.pose, 0.0),
                (k.moving, if walker { 1.0 } else { 0.0 }),
                (k.partner, -1.0),
                (k.emotion, 1.0),
                (k.object, -1.0),
                (k.action, -1.0),
                (k.mood.unwrap(), 0.5),
                (k.away, 0.0),
            ] {
                snap[(o + f) as usize] = v as f32;
            }
        }
    };
    let cap = layout.capacity as usize;
    let (mut prev, mut curr) = (vec![0f32; cap], vec![0f32; cap]);
    let mut shadows = vec![0f32; MAX_CHARACTERS * 16];
    let mut tick = 0;
    write(&mut prev, 0.0);
    write(&mut curr, 0.0);
    let mut allocs = Vec::new();
    for n in 0..60 * 9 {
        let t = n as f64 / 60.0;
        while ((tick + 1) as f64 / tps) <= t {
            tick += 1;
            prev.copy_from_slice(&curr);
            write(&mut curr, tick as f64 / tps);
        }
        let alpha = (t * tps - tick as f64).min(1.0);
        c.set_clock_ms(t * 1000.0);
        let frame = ResidentFrame {
            prev: &prev,
            curr: &curr,
            alpha,
            steps: 1.0,
            layout: &layout,
            now: t * 1000.0,
        };
        TRACE.with(|x| x.set(n >= 60 && std::env::var("ALLOC_TRACE").is_ok()));
        let a = counted(|| c.update(&frame, &all, &mut shadows, f64::INFINITY, None));
        TRACE.with(|x| x.set(false));
        if n >= 60 {
            allocs.push(a);
        }
    }
    for s in SITES.with(|s| s.borrow().clone()) {
        eprintln!("site {s}");
    }
    let total: usize = allocs.iter().sum();
    assert_eq!(
        total,
        0,
        "{} frames allocate",
        allocs.iter().filter(|&&a| a > 0).count()
    );
}

/// The time a frame takes (`cargo test --release -p client-scene --lib residents_frame_time -- --ignored --nocapture`):
/// the scripted lot's 19 residents, and 300 standing about and walking.
#[test]
#[ignore]
fn residents_frame_time() {
    let t = Rc::new(Cell::new(0.0));
    let view = RecView {
        part_tops: true,
        cam: Some([0.0, 6.0, 12.0, 720.0, 0.8]),
        ..RecView::default()
    };
    let (mut c, lot, layout) = scripted(view, t.clone());
    let cap = layout.capacity as usize;
    let (mut prev, mut curr) = (vec![0f32; cap], vec![0f32; cap]);
    let mut shadows = vec![0f32; MAX_CHARACTERS * 16];
    write_snapshot(&lot, &layout, &mut prev, 0.0);
    write_snapshot(&lot, &layout, &mut curr, 0.05);
    let mut tick = 0;
    let started = std::time::Instant::now();
    for f in 0..720 {
        let tt = f as f64 / 30.0;
        t.set(tt);
        while (tick + 1) as f64 * 0.05 <= tt {
            tick += 1;
            prev.copy_from_slice(&curr);
            write_snapshot(&lot, &layout, &mut curr, (tick + 1) as f64 * 0.05);
        }
        step(
            &mut c,
            &prev,
            &curr,
            (tt - tick as f64 * 0.05) / 0.05,
            &layout,
            1000.0 + tt * 1000.0,
            &mut shadows,
            &all,
        );
    }
    eprintln!(
        "scripted lot (19): {:.3} ms a frame",
        started.elapsed().as_secs_f64() * 1000.0 / 720.0
    );
    let n = 300;
    let mut c = characters(
        RecView {
            cam: Some([0.0, 1.6, 6.0, 720.0, 0.8]),
            ..RecView::default()
        },
        true,
    );
    let sims: Vec<SimInfo> = (0..n)
        .map(|i| {
            sim(
                i,
                if i % 2 == 1 { "female" } else { "male" },
                serde_json::json!({}),
            )
        })
        .collect();
    build(&mut c, &sims, &[], Keep::None);
    let (tps, tpm, ds) = tick_rates();
    let layout = super::layout(&FIELDS, tps, tpm, ds);
    let write = |snap: &mut [f32], t: f64| {
        let k = &layout.sim;
        snap[layout.header.speed as usize] = 1.0;
        snap[layout.header.sim_count as usize] = n as f32;
        for i in 0..n {
            let o = layout.header_len + i as f64 * layout.sim_stride;
            let walker = i % 3 == 0;
            let u = (t * 0.2 + i as f64) % 2.0;
            let (x, z) = ((i % 20) as f64 * 1.5, (i / 20) as f64 * 3.0);
            for (f, v) in [
                (k.id, i as f64),
                (k.x, x),
                (
                    k.z,
                    z + if walker {
                        2.0 * if u > 1.0 { 2.0 - u } else { u }
                    } else {
                        0.0
                    },
                ),
                (
                    k.yaw,
                    if walker && u > 1.0 {
                        std::f64::consts::PI
                    } else {
                        0.0
                    },
                ),
                (k.pose, 0.0),
                (k.moving, if walker { 1.0 } else { 0.0 }),
                (k.partner, -1.0),
                (k.emotion, 1.0),
                (k.object, -1.0),
                (k.action, -1.0),
                (k.mood.unwrap(), 0.5),
                (k.away, 0.0),
            ] {
                snap[(o + f) as usize] = v as f32;
            }
        }
    };
    let cap = layout.capacity as usize;
    let (mut prev, mut curr) = (vec![0f32; cap], vec![0f32; cap]);
    write(&mut prev, 0.0);
    write(&mut curr, 0.0);
    let mut tick = 0;
    for (k, label) in [
        "300, each posed in full every frame",
        "300 seen from 20 m (those far off every few frames)",
    ]
    .into_iter()
    .enumerate()
    {
        let near = k == 0;
        c.every_frame = near;
        c.view_mut().cam = Some([15.0, 1.6, 20.0, 720.0, 0.8]);
        let frames = 300;
        let mut spent = 0.0;
        for f in 0..frames {
            let tt = (f + if near { 0 } else { frames }) as f64 / 60.0;
            while ((tick + 1) as f64 / tps) <= tt {
                tick += 1;
                prev.copy_from_slice(&curr);
                write(&mut curr, tick as f64 / tps);
            }
            let s = std::time::Instant::now();
            step(
                &mut c,
                &prev,
                &curr,
                (tt * tps - tick as f64).min(1.0),
                &layout,
                tt * 1000.0,
                &mut shadows,
                &all,
            );
            if f >= 60 {
                spent += s.elapsed().as_secs_f64();
            }
        }
        eprintln!(
            "{label}: {:.3} ms a frame",
            spent * 1000.0 / (frames - 60) as f64
        );
    }
}
