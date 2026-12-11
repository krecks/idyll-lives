//! `webbench land`: the land brushes as a player uses them, end to end on the game (`/`, a bench build), through
//! `window.__land` (`crates/client/app/src/main_loop/land_hook.rs`: strokes a point a frame through the player's own
//! editor, the land read). New game's step 1 with its land shaped: a mound flattened on top (a plateau), a pond on it,
//! a river down to the nearest water, woods painted and a strip cleared, a peak, the brush's 120 m and 1 m ends (the
//! 1 m raise changes one sample at each grid point it crosses); each stroke's frame times, pictures before and after.
//! Then the streets, the town, a household and Move in: the pond is water to the simulation. Build mode's Land tab: a
//! mound by the home paid for, undone (paid back) and redone, water across a road bridged (undone and redone). Saved,
//! the page reloaded and Continued: the land is as it was. A line a check; non-zero exit when one fails; what was
//! measured in `land.json`.
//!
//!   --seed 7 (the page's dice: the same world each run)  --thread main  --headed  --port 5186 | --url <u>
//!   --out <dir> (default bench-results/land-<time>/)

use crate::browser::{self, Args, Res, click, eval, find, sleep, wait, write};
use crate::e2e::{Checks, IN_GAME, hook, menu};
use chromiumoxide::page::Page;
use serde_json::{Map, Value, json};

type P = [f64; 2];

/// A circle of `n` points round `c`, `r` m across, closed.
fn ring(c: P, r: f64, n: usize) -> Vec<P> {
    (0..=n)
        .map(|k| {
            let a = k as f64 / n as f64 * std::f64::consts::TAU;
            [c[0] + a.cos() * r, c[1] + a.sin() * r]
        })
        .collect()
}

/// Points every `step` m (about) from `a` to `b`.
fn line(a: P, b: P, step: f64) -> Vec<P> {
    let n = ((b[0] - a[0]).hypot(b[1] - a[1]) / step).ceil().max(1.0) as usize;
    (0..=n)
        .map(|k| {
            let t = k as f64 / n as f64;
            [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
        })
        .collect()
}

/// Frame times (ms) as frames a second: their count, median, 95th percentile and slowest.
fn spread(xs: &[f64]) -> Value {
    let mut s: Vec<f64> = xs.iter().copied().filter(|x| x.is_finite()).collect();
    s.sort_by(f64::total_cmp);
    let Some(&max) = s.last() else {
        return json!({ "n": 0 });
    };
    let at = |q: f64| {
        browser::round(
            browser::hz(s[((q * s.len() as f64) as usize).min(s.len() - 1)]),
            1,
        )
    };
    json!({ "n": s.len(), "median": at(0.5), "p95": at(0.95), "slowest": browser::round(browser::hz(max), 1) })
}

/// The 1 m grid points a 1 m stroke from `a` to `b` crosses, one a step along each axis: the samples it changes.
fn crossed(a: P, b: P) -> usize {
    let g = |p: P| [(p[0] / 2.0).round(), (p[1] / 2.0).round()];
    let (ga, gb) = (g(a), g(b));
    ((gb[0] - ga[0]).abs() + (gb[1] - ga[1]).abs()) as usize + 1
}

struct Land<'a> {
    page: &'a Page,
    c: Checks,
    report: Map<String, Value>,
}

impl Land<'_> {
    async fn call(&self, js: &str) -> Res<Value> {
        eval(self.page, &format!("window.__land.{js}")).await
    }

    async fn free(&self, radius: f64, near: P) -> Option<P> {
        let v = self
            .call(&format!("findFree({radius}, {})", json!(near)))
            .await
            .ok()?;
        Some([v[0].as_f64()?, v[1].as_f64()?])
    }

    /// Each point's `[height, wet, free, cover]`.
    async fn sample(&self, points: &[P]) -> Res<Vec<Value>> {
        let v = self.call(&format!("sample({})", json!(points))).await?;
        Ok(v.as_array().cloned().unwrap_or_default())
    }

    async fn height(&self, p: P) -> f64 {
        self.sample(&[p])
            .await
            .ok()
            .and_then(|s| s.first()?[0].as_f64())
            .unwrap_or(f64::NAN)
    }

    async fn wet(&self, p: P) -> bool {
        self.sample(&[p])
            .await
            .ok()
            .and_then(|s| s.first()?[1].as_bool())
            .unwrap_or(false)
    }

    /// A stroke, its frames' times told and kept; a check that it changed the land.
    async fn stroke(
        &mut self,
        name: &str,
        tool: &str,
        points: &[P],
        radius: f64,
        strength: f64,
        height: Option<f64>,
    ) -> Res<Value> {
        let r = self
            .call(&format!(
                "stroke({tool:?}, {}, {radius}, {strength}, {})",
                json!(points),
                json!(height)
            ))
            .await?;
        let frames: Vec<f64> = r["frames"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_f64)
            .skip(1)
            .collect();
        let f = spread(&frames);
        println!(
            "     {name}: frames {f}{}",
            r["hint"]
                .as_str()
                .map(|h| format!(" · {h}"))
                .unwrap_or_default()
        );
        self.report.insert(
            name.into(),
            json!({ "frames": f, "changed": r["changed"], "hint": r["hint"] }),
        );
        self.c.check(
            &format!("{name} changed the land"),
            r["changed"] == true,
            &r["hint"],
        );
        Ok(r)
    }

    async fn shot(&self, name: &str) -> Res<()> {
        sleep(1500).await;
        self.c.shot(self.page, name).await
    }

    /// Step 1's camera over `p`, `radius` m off.
    async fn look(&self, p: P, radius: f64) -> Res<()> {
        for _ in 0..3 {
            self.call(&format!("look({}, {}, {radius})", p[0], p[1]))
                .await?;
            sleep(700).await;
        }
        Ok(())
    }

    /// The game's camera on `p`, `radius` m off, looking down at it.
    async fn aim(&self, p: P, radius: f64) {
        hook(self.page, &format!("__controls.lookAt({}, {})", p[0], p[1])).await;
        sleep(2500).await;
        hook(
            self.page,
            &format!(
                "__camera({{ target: [{}, 0, {}], radius: {radius}, beta: 0.95 }})",
                p[0], p[1]
            ),
        )
        .await;
        sleep(2500).await;
    }

    async fn funds(&self) -> f64 {
        hook(self.page, "__osw.structure()").await["funds"]
            .as_f64()
            .unwrap_or(f64::NAN)
    }

    /// How many bridges the land's water made on the road nearest `p`.
    async fn bridges(&self, p: P) -> f64 {
        let r = self
            .call(&format!("nearestRoad({}, {})", p[0], p[1]))
            .await
            .unwrap_or_default();
        r["bridges"].as_f64().unwrap_or(-1.0)
    }

    /// Build mode's Land tab up, its land surveyed.
    async fn land_tab(&self) -> Res<()> {
        hook(self.page, "__controls.setMode('build')").await;
        hook(self.page, "__controls.setBuildTab('land')").await;
        wait(self.page, "(async () => { try { return !!(await window.__land.stats()); } catch { return false; } })()", 60_000, 200).await?;
        Ok(())
    }
}

pub async fn main(args: Args) -> Res<()> {
    let out = browser::out_dir(&args, "land-");
    let server = browser::server(args.opt("url"), args.num("port", 5186.0) as u16, None).await?;
    let opt = browser::asset_server();
    let chrome = browser::launch(browser::Launch {
        headless: !args.has("headed"),
        throughput: false,
        profile: None,
        size: (1920, 1080),
    })
    .await?;
    let page = chrome.page(None).await?;
    let mut l = Land {
        page: &page,
        c: Checks::new(&out),
        report: Map::new(),
    };
    let done = run(&args, &mut l, &server.url, &opt).await;
    chrome.close().await;
    write(
        &out.join("land.json"),
        browser::pretty(&Value::Object(l.report)),
    );
    done?;
    l.c.end()
}

async fn run(args: &Args, l: &mut Land<'_>, base: &str, opt: &str) -> Res<()> {
    let page = l.page;
    let seed = args.num("seed", 7.0) as i64;
    browser::init(page, &browser::settings_script("")).await?;
    browser::init(page, &browser::seeded(seed)).await?;
    let log = browser::page_log(page, false).await?;
    let thread = if args.flag("thread", "worker") == "main" {
        "&thread=main"
    } else {
        ""
    };
    let url = format!(
        "{base}/?{}&random={seed}&wind=12{thread}",
        browser::opt_query(opt)
    );
    browser::goto(page, &url).await?;
    menu(page).await?;
    click(
        page,
        &find("button,[role=button]", Some("^New game$")),
        60_000,
    )
    .await?;
    let enabled = |name: &'static str| async move {
        wait(
            page,
            &format!("!!({})", find("button", Some(name))),
            180_000,
            100,
        )
        .await
    };
    enabled("Lay out the streets").await?;
    l.shot("1-world").await?;

    // ---- Step 1: the land shaped ----
    click(
        page,
        &find("[role=radio]", Some("^Shape the land$")),
        20_000,
    )
    .await?;
    wait(page, "(async () => { try { return !!(await window.__land.stats()); } catch { return false; } })()", 60_000, 100).await?;
    let mound = l
        .free(38.0, [f64::NAN; 2])
        .await
        .ok_or("no free land for the mound")?;
    l.look(mound, 160.0).await?;
    l.shot("2-before").await?;
    let before = l.height(mound).await;
    for k in 1..=3 {
        l.stroke(
            &format!("mound {k}"),
            "raise",
            &ring(mound, 4.0, 40),
            14.0,
            0.3,
            None,
        )
        .await?;
    }
    let mut plateau = vec![mound];
    plateau.extend(ring(mound, 5.0, 40));
    for k in 1..=2 {
        l.stroke(
            &format!("plateau {k}"),
            "flatten",
            &plateau,
            12.0,
            1.0,
            None,
        )
        .await?;
    }
    let top = l.height(mound).await;
    let rim: Vec<f64> = l
        .sample(&ring(mound, 6.0, 12))
        .await?
        .iter()
        .filter_map(|s| s[0].as_f64())
        .collect();
    let flat =
        rim.iter().copied().fold(f64::MIN, f64::max) - rim.iter().copied().fold(f64::MAX, f64::min);
    l.c.check(
        &format!(
            "the plateau rose {:.1} m, its top flat to {flat:.2} m",
            top - before
        ),
        top - before >= 2.0,
        json!({ "before": before, "top": top, "rim": rim }),
    );
    l.shot("3-plateau").await?;

    l.stroke("pond", "lake", &ring(mound, 2.0, 12), 6.0, 0.4, None)
        .await?;
    let pond_wet = l.wet(mound).await;
    l.c.check("the pond on the plateau is water", pond_wet, pond_wet);
    l.shot("4-pond").await?;

    // A river down to the nearest water: from as far up the land as a river can start and still only fall to a shore.
    if let Some((from, to)) = river_run(l, mound).await? {
        l.look([(from[0] + to[0]) / 2.0, (from[1] + to[1]) / 2.0], 260.0)
            .await?;
        l.shot("5-before-river").await?;
        l.stroke("river", "river", &line(from, to, 3.0), 7.0, 0.5, None)
            .await?;
        l.shot("5-river").await?;
    } else {
        l.c.check("a way down to the water for a river", false, "none found");
    }

    // Woods painted on open land, then a strip cleared through them.
    let woods = l
        .free(30.0, [mound[0] + 80.0, mound[1] + 20.0])
        .await
        .ok_or("no free land for the woods")?;
    let across = line(
        [woods[0] - 22.0, woods[1]],
        [woods[0] + 22.0, woods[1]],
        2.0,
    );
    let wooded = |s: &[Value]| s.iter().filter(|p| p[3] == 1).count();
    let was = l.sample(&across).await?;
    println!(
        "     woods: {} of {} points along the stroke were woods before it",
        wooded(&was),
        was.len()
    );
    // (Woods painted over woods change nothing: the land there cleared first.)
    if wooded(&was) > 0 {
        l.stroke("clear before the woods", "clear", &across, 24.0, 1.0, None)
            .await?;
    }
    l.look(woods, 160.0).await?;
    l.shot("6-before-woods").await?;
    l.stroke("woods", "woods", &across, 24.0, 1.0, None).await?;
    let now = l.sample(&across).await?;
    l.c.check(
        &format!(
            "woods painted ({} of {} points woods)",
            wooded(&now),
            now.len()
        ),
        wooded(&now) == now.len(),
        json!(now),
    );
    l.shot("6-woods").await?;
    l.stroke(
        "clear",
        "clear",
        &line(
            [woods[0], woods[1] - 26.0],
            [woods[0], woods[1] + 26.0],
            2.0,
        ),
        12.0,
        1.0,
        None,
    )
    .await?;
    l.shot("7-cleared").await?;

    let peak = l
        .free(80.0, [mound[0] - 160.0, mound[1] - 120.0])
        .await
        .ok_or("no free land for the peak")?;
    l.look(peak, 500.0).await?;
    l.shot("8-before-peak").await?;
    let low = l.height(peak).await;
    l.stroke(
        "peak",
        "peak",
        &[peak, [peak[0] + 1.0, peak[1]]],
        80.0,
        0.5,
        Some(45.0),
    )
    .await?;
    let high = l.height(peak).await;
    l.c.check(
        &format!("the peak rose {:.0} m", high - low),
        high - low > 20.0,
        json!([low, high]),
    );
    l.shot("8-peak").await?;

    // The brush's ends: 120 m strokes (the stamp budget is 8 ms a frame), a 1 m raise across the grid.
    if let Some(wide) = l.free(70.0, [mound[0] + 40.0, mound[1] - 160.0]).await {
        l.look(wide, 400.0).await?;
        for (tool, strength) in [("raise", 0.5), ("smooth", 1.0), ("lake", 0.5)] {
            let points = line(
                [wide[0] - 30.0, wide[1] - 10.0],
                [wide[0] + 30.0, wide[1] + 10.0],
                1.5,
            );
            l.stroke(
                &format!("{tool} 120 m"),
                tool,
                &points,
                60.0,
                strength,
                None,
            )
            .await?;
        }
        l.shot("9-120m").await?;
    } else {
        l.c.check(
            "free land 140 m across for the 120 m strokes",
            false,
            "none",
        );
    }
    let spot = l
        .free(24.0, [mound[0] + 60.0, mound[1] + 60.0])
        .await
        .ok_or("no free land for the 1 m stroke")?;
    let (a, b) = (
        [spot[0] - 20.3, spot[1] - 10.6],
        [spot[0] + 19.7, spot[1] + 9.4],
    );
    let c = [(spot[0] / 2.0).round(), (spot[1] / 2.0).round()];
    let grid: Vec<P> = (-14..=14)
        .flat_map(|j| {
            (-24..=24).map(move |i| [(c[0] + f64::from(i)) * 2.0, (c[1] + f64::from(j)) * 2.0])
        })
        .collect();
    let h0 = l.sample(&grid).await?;
    l.stroke("raise 1 m", "raise", &line(a, b, 0.7), 0.5, 1.0, None)
        .await?;
    let h1 = l.sample(&grid).await?;
    let changed = h0.iter().zip(&h1).filter(|(p, q)| p[0] != q[0]).count();
    let want = crossed(a, b);
    l.c.check(
        &format!("a 1 m raise across {want} grid points changed {changed} samples"),
        changed == want,
        changed,
    );
    l.look(spot, 60.0).await?;
    l.shot("9-1m").await?;
    l.report.insert("step1".into(), l.call("stats()").await?);

    // ---- Steps 2 to 5 ----
    for (name, next) in [
        ("Lay out the streets", "Build the town"),
        ("Build the town", "Choose a household"),
    ] {
        click(page, &find("button", Some(name)), 20_000).await?;
        enabled(next).await?;
    }
    l.shot("10-town").await?;
    click(page, &find("button", Some("Choose a household")), 20_000).await?;
    wait(page, "(() => { const f = document.querySelectorAll('.offer .face'); return f.length > 0 && [...f].every((x) => x.querySelector('img')); })()", 180_000, 100).await?;
    click(
        page,
        "document.querySelector('.offer .card[data-home] .go')",
        20_000,
    )
    .await?;
    wait(
        page,
        "!!document.querySelector('.btn.move-in:not(:disabled)')",
        180_000,
        100,
    )
    .await?;
    click(page, "document.querySelector('.btn.move-in')", 20_000).await?;
    let anyway = find("button", Some("^Move in anyway$"));
    wait(page, &format!("!!({anyway}) || ({IN_GAME})"), 180_000, 100).await?;
    if browser::truthy(&eval(page, &format!("!!({anyway})")).await?) {
        click(page, &anyway, 10_000).await?;
    }
    wait(page, IN_GAME, 180_000, 100).await?;
    l.c.check("moved in: the game is up", true, "");
    sleep(4000).await;
    l.shot("11-play").await?;

    // ---- In the game ----
    l.land_tab().await?;
    let sim_wet =
        |p: P| async move { hook(page, &format!("__land.simWet({}, {})", p[0], p[1])).await };
    let wet = sim_wet(mound).await;
    l.c.check(
        "the pond made in step 1 is water to the simulation",
        wet == true,
        &wet,
    );
    l.aim(mound, 70.0).await;
    l.shot("12-pond-in-play").await?;

    let home = hook(page, "__osw.home()").await;
    let home = [
        home["x"].as_f64().unwrap_or(0.0) + home["w"].as_f64().unwrap_or(0.0) / 2.0,
        home["z"].as_f64().unwrap_or(0.0) + home["d"].as_f64().unwrap_or(0.0) / 2.0,
    ];
    let by = l.free(14.0, home).await.ok_or("no free land by the home")?;
    l.aim(by, 75.0).await;
    let f0 = l.funds().await;
    let h0 = l.height(by).await;
    let ring_by: Vec<P> = (0..40)
        .map(|k| {
            [
                by[0] + (k as f64 / 6.0).cos() * 3.0,
                by[1] + (k as f64 / 6.0).sin() * 3.0,
            ]
        })
        .collect();
    l.stroke("Land tab mound", "raise", &ring_by, 10.0, 0.8, None)
        .await?;
    let f1 = l.funds().await;
    let h1 = l.height(by).await;
    l.c.check(
        &format!(
            "the mound by the home rose {:.1} m and was paid (${f0} → ${f1})",
            h1 - h0
        ),
        f1 < f0 && h1 > h0,
        json!([f0, f1, h0, h1]),
    );
    l.shot("13-land-tab-mound").await?;
    hook(page, "__controls.undo()").await;
    let back = wait(
        page,
        &format!("(async () => (await window.__osw.structure()).funds === {f0})()"),
        10_000,
        200,
    )
    .await
    .is_ok();
    l.c.check(
        &format!("undo pays it back (${})", l.funds().await),
        back && (l.height(by).await - h0).abs() < 0.01,
        l.height(by).await,
    );
    hook(page, "__controls.redo()").await;
    let again = wait(
        page,
        &format!("(async () => (await window.__osw.structure()).funds === {f1})()"),
        10_000,
        200,
    )
    .await
    .is_ok();
    l.c.check(
        &format!("redo pays again (${})", l.funds().await),
        again && (l.height(by).await - h1).abs() < 0.01,
        l.height(by).await,
    );

    // Water across a road: the road bridged, undone and redone.
    let road = l
        .call(&format!("nearestRoad({}, {}, 'country')", home[0], home[1]))
        .await?;
    let road = if road.is_null() {
        l.call(&format!("nearestRoad({}, {})", home[0], home[1]))
            .await?
    } else {
        road
    };
    if let (Some(x), Some(z), Some(ax), Some(az)) = (
        road["at"][0].as_f64(),
        road["at"][1].as_f64(),
        road["along"][0].as_f64(),
        road["along"][1].as_f64(),
    ) {
        let b0 = l.bridges([x, z]).await;
        l.aim([x, z], 80.0).await;
        let across: Vec<P> = (0..=10)
            .map(|k| {
                let s = f64::from(k) * 2.0 - 10.0;
                [x - az * s, z + ax * s]
            })
            .collect();
        l.stroke("water across the road", "lake", &across, 6.0, 0.6, None)
            .await?;
        let b1 = l.bridges([x, z]).await;
        l.shot("14-bridge").await?;
        hook(page, "__controls.undo()").await;
        sleep(1500).await;
        let b2 = l.bridges([x, z]).await;
        hook(page, "__controls.redo()").await;
        sleep(1500).await;
        let b3 = l.bridges([x, z]).await;
        l.c.check(
            &format!("water across a road bridges it, undone and redone (bridges {b0} → {b1} → {b2} → {b3})"),
            b1 > b0 && b2 == b0 && b3 == b1,
            json!({ "road": road, "bridges": [b0, b1, b2, b3] }),
        );
    } else {
        l.c.check("a road by the home to bridge", false, &road);
    }

    // Saved, reloaded and Continued: the land as it was.
    let points = [mound, by, peak, spot];
    let kept = l.sample(&points).await?;
    hook(page, "__osw.save('Land')").await;
    browser::goto(page, &url).await?;
    menu(page).await?;
    click(page, "document.querySelector('button.continue')", 60_000).await?;
    wait(page, IN_GAME, 180_000, 100).await?;
    l.land_tab().await?;
    let back = l.sample(&points).await?;
    let same = kept.iter().zip(&back).all(|(a, b)| {
        (a[0].as_f64().unwrap_or(0.0) - b[0].as_f64().unwrap_or(1e9)).abs() < 0.01 && a[1] == b[1]
    });
    let wet = sim_wet(mound).await;
    l.c.check(
        "saved and Continued: the land and the pond as they were",
        same && wet == true,
        json!({ "before": kept, "after": back, "simWet": wet }),
    );
    l.aim(mound, 70.0).await;
    l.shot("15-continued").await?;

    let bad: Vec<String> = log
        .lock()
        .expect("log")
        .iter()
        .filter(|e| e.contains("pageerror") || e.contains("panicked"))
        .cloned()
        .collect();
    l.c.check("no page error or panic", bad.is_empty(), bad.join(" | "));
    Ok(())
}

/// The longest straight run (40 m or more) from free land down to a shore near `near` that only falls on the way in:
/// its start and its shore.
async fn river_run(l: &Land<'_>, near: P) -> Res<Option<(P, P)>> {
    let stats = l.call("stats()").await?;
    let (w, d) = (
        stats["cols"].as_f64().unwrap_or(0.0) * 2.0,
        stats["rows"].as_f64().unwrap_or(0.0) * 2.0,
    );
    let step = 12.0;
    let grid: Vec<P> = (0..(d / step) as usize)
        .flat_map(|j| {
            (0..(w / step) as usize).map(move |i| [4.0 + i as f64 * step, 4.0 + j as f64 * step])
        })
        .collect();
    let wet: std::collections::HashSet<(i64, i64)> = l
        .sample(&grid)
        .await?
        .iter()
        .zip(&grid)
        .filter(|(s, _)| s[1] == true)
        .map(|(_, p)| (p[0] as i64, p[1] as i64))
        .collect();
    let is_wet = |x: f64, z: f64| wet.contains(&(x as i64, z as i64));
    let mut shores: Vec<P> = grid
        .iter()
        .copied()
        .filter(|&[x, z]| {
            is_wet(x, z)
                && [[step, 0.0], [-step, 0.0], [0.0, step], [0.0, -step]]
                    .iter()
                    .any(|[dx, dz]| !is_wet(x + dx, z + dz))
        })
        .collect();
    let far = |p: &P| (p[0] - near[0]).hypot(p[1] - near[1]);
    shores.sort_by(|a, b| far(a).total_cmp(&far(b)));
    for shore in shores.into_iter().take(60) {
        let low = l.height(shore).await;
        let rays: Vec<P> = (0..24)
            .flat_map(|a| {
                let t = f64::from(a) / 24.0 * std::f64::consts::TAU;
                (1..=40).map(move |s| {
                    [
                        shore[0] + t.cos() * f64::from(s) * 4.0,
                        shore[1] + t.sin() * f64::from(s) * 4.0,
                    ]
                })
            })
            .collect();
        let at = l.sample(&rays).await?;
        let mut best: Option<(P, usize)> = None;
        for a in 0..24 {
            let (mut last, mut top) = (None, f64::MIN);
            for s in 0..40 {
                let k = a * 40 + s;
                let (h, wet, free) = (
                    at[k][0].as_f64().unwrap_or(0.0),
                    at[k][1] == true,
                    at[k][2].as_f64().unwrap_or(0.0),
                );
                if wet {
                    continue;
                }
                // (Out from the water the land only rises: in to it, the river only falls.)
                if free < 0.6 || h - low > 5.0 || h < top - 0.3 {
                    break;
                }
                top = top.max(h);
                last = Some((rays[k], s));
            }
            if let Some((p, s)) = last
                && best.is_none_or(|(_, b)| s > b)
            {
                best = Some((p, s));
            }
        }
        if let Some((from, s)) = best
            && s >= 9
        {
            return Ok(Some((from, shore)));
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_1m_stroke_crosses_one_sample_a_grid_step_and_frames_spread() {
        // (40 m across and 20 m down on the 2 m grid: 20 + 10 steps, and the first point.)
        assert_eq!(crossed([0.0, 0.0], [40.0, 20.0]), 31);
        assert_eq!(crossed([1.0, 1.0], [1.4, 1.4]), 1);
        let l = line([0.0, 0.0], [10.0, 0.0], 3.0);
        assert_eq!((l.len(), l[0], l[4]), (5, [0.0, 0.0], [10.0, 0.0]));
        assert_eq!(
            spread(&[16.7, 16.7, 33.3, f64::NAN]),
            json!({ "n": 3, "median": 59.9, "p95": 30.0, "slowest": 30.0 })
        );
        assert_eq!(spread(&[]), json!({ "n": 0 }));
    }
}
