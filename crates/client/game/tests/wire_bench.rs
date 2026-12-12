//! Throwaway: the town jobs' wire (JSON) sizes and times, natively, against postcard.
//! `cargo test --release -p client-game --test wire_bench -- --ignored --nocapture`

use client_base::content_index::Content;
use client_base::protocol_town::{LandSize, TownSize};
use client_base::testing;
use client_game::jobs::*;
use client_worldgen::world_options::PartialWorldOptions;
use serde::{Serialize, de::DeserializeOwned};
use std::time::Instant;

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

/// The best of `n` runs, as operations a second.
fn best<R>(n: usize, mut f: impl FnMut() -> R) -> (f64, R) {
    let mut b = f64::MAX;
    let mut out = None;
    for _ in 0..n {
        let t = Instant::now();
        let r = f();
        b = b.min(ms(t));
        out = Some(r);
    }
    (1000.0 / b.max(1e-9), out.unwrap())
}

fn row<T: Serialize + DeserializeOwned>(label: &str, v: &T) {
    let (enc, j) = best(5, || encode(v));
    let (dec, _) = best(5, || decode::<T>(&j).unwrap());
    let (val, _) = best(5, || {
        serde_json::from_slice::<serde_json::Value>(&j).unwrap()
    });
    let p = postcard::to_allocvec(v);
    let pc = match &p {
        Ok(p) => {
            let (penc, _) = best(5, || postcard::to_allocvec(v).unwrap());
            let (pdec, r) = best(5, || postcard::from_bytes::<T>(p).map(drop));
            format!(
                "postcard {:>9} B enc {:8.0}/s dec {:8.0}/s {:?}",
                p.len(),
                penc,
                pdec,
                r.err()
            )
        }
        Err(e) => format!("postcard err {e}"),
    };
    println!(
        "{label:<34} json {:>9} B enc {:8.0}/s dec {:8.0}/s (Value {:8.0}/s) | {pc}",
        j.len(),
        enc,
        dec,
        val
    );
}

#[test]
#[ignore]
fn town_jobs_wire() {
    let content = Content::new(testing::merged_content()).unwrap();
    let h = testing::public_file("content/houses.json");
    let g = testing::public_file("content/housegen.json");
    let t = templates_of(&content, &h, &g).unwrap();
    println!("templates post: {} B", h.len() + g.len() + 1);
    for (kind, town, size) in [
        ("country", None, None),
        ("country", Some(TownSize::City), Some(LandSize::Large)),
    ] {
        let options = PartialWorldOptions {
            town,
            size,
            ..Default::default()
        };
        let label = format!("{kind} {:?} {:?}", town, size);
        let land_job = TownJob::Land {
            world: kind.into(),
            seed: 7.0,
            options,
        };
        let tt = Instant::now();
        let land = run_town_job(&content, &t, &land_job, &mut |_| true).unwrap();
        println!("-- {label}: land job ran at {:.1} jobs/s", 1000.0 / ms(tt));
        row(&format!("{label} Land result"), &land);
        let job = TownJob::World {
            world: kind.into(),
            seed: 7.0,
            name: None,
            options,
            land: None,
        };
        let tt = Instant::now();
        let made = run_town_job(&content, &t, &job, &mut |_| true).unwrap();
        println!("-- {label}: world job ran at {:.1} jobs/s", 1000.0 / ms(tt));
        row(&format!("{label} World result"), &made);
        let TownResult::World(laid) = &made else {
            panic!()
        };
        row(&format!("{label}   .preview"), &laid.preview);
        row(&format!("{label}   .draft"), &laid.draft);
        row(
            &format!("{label}   .houses ({})", laid.houses.len()),
            &laid.houses,
        );
        // A settle as the editor asks it: the plan and a batch of steps.
        let plan = laid.plan.clone().unwrap_or_else(|| laid.draft.clone());
        let edit = TownJob::Edit {
            plan: plan.clone(),
            steps: Some(vec![laid.draft.clone(), plan.clone()]),
            before: None,
            check: false,
        };
        row(&format!("{label} Edit ask (2 steps)"), &edit);
        let tt = Instant::now();
        let settled = run_town_job(&content, &t, &edit, &mut |_| true).unwrap();
        println!("-- {label}: edit job ran at {:.1} jobs/s", 1000.0 / ms(tt));
        row(&format!("{label} Edit result"), &settled);
        if town.is_none() {
            std::fs::create_dir_all("/tmp/wirebench/data").unwrap();
            std::fs::write("/tmp/wirebench/data/edit_result.json", encode(&settled)).unwrap();
        }
        // The land jobs' input: the land of the preview.
        let land = client_scene::nature::render_data::land_world(&laid.preview);
        row(&format!("{label} land-grass/shade ask"), &land);
        let j = serde_json::to_vec(&land).unwrap();
        let tt = Instant::now();
        let grass = client_scene::nature::render_data::grass_job(&j).unwrap();
        println!(
            "-- {label}: grass job at {:.1} jobs/s, {} B out",
            1000.0 / ms(tt),
            grass.len()
        );
    }
}
