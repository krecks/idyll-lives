//! `streetTool.slow.test.ts` (1 case, `slow-tests`): step 2's Street tool's live checks on a generated river world: every
//! live verdict is `draw_street`'s, within the per-move budget. (The tool on a hand-made town: `street_tool.rs`.)

use client_base::noise::mulberry32;
use client_base::protocol_town::{RoadKind, TownSize, Villages};
use client_worldgen::macro_::generate_world;
use client_worldgen::roads::Pt;
use client_worldgen::shipped::{content, templates};
use client_worldgen::world_options::PartialWorldOptions;

use super::super::problems::town_issues;
use super::super::street_live::*;

#[test]
fn every_live_verdict_is_draw_streets_within_the_per_move_budget() {
    let (real, t) = (content(), templates());
    let world = generate_world(
        real,
        t,
        "river",
        4242.0,
        None,
        &mut |_| {},
        &PartialWorldOptions {
            town: Some(TownSize::Village),
            villages: Some(Villages::Few),
            ..Default::default()
        },
        None,
    )
    .expect("a river world");
    let a0 = world.open.as_ref().unwrap().areas[0].clone();
    let mut m = mulberry32(9.0);
    let mut rand = move || m.next();
    let (mut agreed, mut refused, mut bridged, mut cut, mut checked) =
        (0usize, 0usize, 0usize, 0usize, 0usize);
    let mut left: Vec<String> = Vec::new();
    let mut blocking: Vec<String> = Vec::new();
    let base = town_issues(&world, t, real, None);
    let mut times: Vec<f64> = Vec::new();
    // (What the live checks keep of the town, made once: the tool makes it as the town is given.)
    let ctx = LiveContext::new(&world, t);
    for k in 0..400 {
        let mut pts: Vec<Pt> = Vec::new();
        let (mut x, mut z) = (
            a0.x - 60.0 + rand() * (a0.w + 120.0),
            a0.z - 60.0 + rand() * (a0.d + 120.0),
        );
        let mut way = rand() * std::f64::consts::PI * 2.0;
        let mut i = 2 + (rand() * 3.0).floor() as i64;
        while i > 0 {
            pts.push([x, z]);
            way += (rand() - 0.5) * 1.6;
            let l = 20.0 + rand() * 80.0;
            (x, z) = (x + way.cos() * l, z + way.sin() * l);
            i -= 1;
        }
        let kind = if rand() < 0.15 {
            RoadKind::Trail
        } else {
            RoadKind::Street
        };
        let t0 = std::time::Instant::now();
        let live = live_street(&world, &ctx, &pts, StreetOptions::of(kind));
        times.push(t0.elapsed().as_secs_f64() * 1000.0);
        let verdict = verdict_of(&world, t, real, &pts, StreetOptions::of(kind), 1.0);
        let why = verdict.as_ref().err().cloned();
        // (What it makes blocks nothing in the Problems list the town didn't have: every street bridged or cutting a footpath,
        // and one in eight of the rest.)
        let (crossed, bridged_road) =
            match &verdict {
                Ok(m) => (
                    m.draft.roads.iter().enumerate().any(|(i, r)| {
                        r.kind == Some(RoadKind::Trail) && world.roads.get(i) != Some(r)
                    }),
                    m.draft
                        .roads
                        .iter()
                        .enumerate()
                        .any(|(i, r)| r.bridge.is_some() && world.roads.get(i) != Some(r)),
                ),
                Err(_) => (false, false),
            };
        if crossed {
            cut += 1;
        }
        if let Ok(m) = &verdict
            && (k % 8 == 0 || crossed || bridged_road)
        {
            checked += 1;
            let fresh: Vec<String> = town_issues(&m.draft, t, real, Some(&base))
                .blocking
                .into_iter()
                .map(|i| i.text)
                .collect();
            if !fresh.is_empty() {
                blocking.push(format!("{pts:?} {kind:?}: {}", fresh.join("; ")));
            }
        }
        if !live.bridges.is_empty() {
            bridged += 1;
        }
        match (&live.why, &why) {
            (Some(lw), _) => {
                refused += 1;
                assert_eq!(why.as_ref(), Some(lw));
                agreed += 1;
            }
            (None, Some(w)) if !unfinished(w) => left.push(w.clone()),
            _ => agreed += 1,
        }
    }
    times.sort_by(|a, b| a.total_cmp(b));
    let median = times[times.len() >> 1];
    let p95 = times[(times.len() as f64 * 0.95).floor() as usize];
    println!(
        "streetTool: {agreed} of 400 strokes judged alike ({refused} refused alike, {bridged} bridged, {cut} cutting a footpath; {checked} drawn checked for problems); left to draw_street: {}; live checks {median:.2} ms median, {p95:.2} ms p95",
        if left.is_empty() {
            "none".to_string()
        } else {
            left.join("; ")
        }
    );
    // (What the live checks leave to draw_street: the network.)
    for why in &left {
        assert!(why.contains("joins none"), "{why}");
    }
    assert_eq!(agreed + left.len(), 400);
    assert!(blocking.is_empty(), "{blocking:?}");
    assert!(median < 5.0, "{median}");
}
