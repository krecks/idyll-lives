//! The macro port held to the TS: `goldens/g07.ts` writes `goldens/macro.json` (each world's canonical JSON hash, and
//! its parts'); every world here is made again in Rust and hashed the same way. `G07_FULL=/tmp/r07` writes each Rust
//! world's canonical JSON (`/tmp/r07.<label>.json`) to diff with g07.ts's `FULL`.

use std::sync::OnceLock;

use serde_json::{Map, Value, json};

use super::*;
use crate::land::land_hash;
use crate::town::fixtures::{canon, content, fnv, templates};
use crate::world::{ClassicKind, classic};

fn goldens() -> &'static Value {
    static G: OnceLock<Value> = OnceLock::new();
    G.get_or_init(|| serde_json::from_str(include_str!("../../goldens/macro.json")).unwrap())
}

fn to<T: serde::Serialize>(v: &T) -> Value {
    serde_json::to_value(v).unwrap()
}

/// A draft as both sides hash it: its land as its `landHash`, the rest as the TS's JSON.
pub(crate) fn draft_value(d: &NeighbourhoodDraft) -> Value {
    let mut m = Map::new();
    m.insert("name".into(), json!(d.name));
    if let Some(s) = &d.size {
        m.insert("size".into(), to(s));
    }
    m.insert("width".into(), json!(d.width));
    m.insert("depth".into(), json!(d.depth));
    m.insert("slots".into(), to(&d.slots));
    m.insert("roads".into(), to(&d.roads));
    m.insert("greens".into(), to(&d.greens));
    m.insert("households".into(), to(&d.households));
    if let Some(s) = &d.shells {
        m.insert("shells".into(), to(s));
    }
    if let Some(r) = d.residents_most {
        m.insert("residentsMost".into(), json!(r));
    }
    if let Some(s) = d.seed {
        m.insert("seed".into(), json!(s));
    }
    if let Some(w) = &d.world {
        m.insert("world".into(), to(w));
    }
    if let Some(dg) = &d.diagnostics {
        m.insert("diagnostics".into(), to(dg));
    }
    if let Some(o) = &d.open {
        let mut v = Map::new();
        v.insert("areas".into(), to(&o.areas));
        v.insert("zones".into(), to(&o.zones));
        v.insert("water".into(), to(&o.water));
        v.insert(
            "pads".into(),
            Value::Object(
                o.pads
                    .iter()
                    .map(|(k, h)| (k.to_string(), json!(h)))
                    .collect(),
            ),
        );
        v.insert("parking".into(), to(&o.parking));
        let mut opt = |k: &str, x: Option<Value>| {
            if let Some(x) = x {
                v.insert(k.into(), x);
            }
        };
        opt("carParks", o.car_parks.as_ref().map(to));
        opt("places", o.places.as_ref().map(to));
        opt("centre", o.centre.as_ref().map(to));
        opt("highStreets", o.high_streets.as_ref().map(to));
        opt("squares", o.squares.as_ref().map(to));
        opt("relief", o.relief.as_ref().map(to));
        opt(
            "heights",
            o.heights.as_ref().map(|h| {
                let cells: Map<String, Value> =
                    h.h.iter()
                        .enumerate()
                        .map(|(i, x)| (i.to_string(), json!(*x as f64)))
                        .collect();
                json!({ "cell": h.cell, "cols": h.cols, "rows": h.rows, "h": Value::Object(cells) })
            }),
        );
        opt("land", o.land.as_ref().map(|l| json!(land_hash(Some(l)))));
        opt("plan", o.plan.as_ref().map(to));
        opt("site", o.site.as_ref().map(to));
        opt("uses", o.uses.as_ref().map(to));
        opt(
            "gentle",
            o.gentle.as_ref().map(|list| {
                Value::Array(
                    list.iter()
                        .map(|g| {
                            json!({ "area": { "x": g.area.x, "z": g.area.z, "w": g.area.w, "d": g.area.d },
                                "box": { "x0": g.bbox.x0, "z0": g.bbox.z0, "x1": g.bbox.x1, "z1": g.bbox.z1 },
                                "a": g.a, "bx": g.bx, "bz": g.bz, "cx": g.cx, "cz": g.cz })
                        })
                        .collect(),
                )
            }),
        );
        m.insert("open".into(), Value::Object(v));
    }
    Value::Object(m)
}

/// Each world's hash (and its parts', where it differs) against the golden's.
pub(crate) struct Check {
    bad: Vec<String>,
}

impl Check {
    pub(crate) fn new() -> Self {
        Check { bad: Vec::new() }
    }

    pub(crate) fn world(&mut self, label: &str, d: &NeighbourhoodDraft) {
        let want = &goldens()["worlds"][label];
        assert!(!want.is_null(), "{label}: not in macro.json");
        let v = draft_value(d);
        let text = canon(&v);
        if let Ok(dir) = std::env::var("G07_FULL") {
            let file: String = label
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
                .collect();
            std::fs::write(format!("{dir}.{file}.json"), &text).unwrap();
        }
        if fnv(&text) == want["hash"].as_str().unwrap() {
            return;
        }
        let obj = v.as_object().unwrap();
        let mut parts: Vec<String> = Vec::new();
        for (k, h) in want["parts"].as_object().unwrap() {
            let got = match k.strip_prefix("open.") {
                Some(o) => obj.get("open").and_then(|x| x.get(o)),
                None => obj.get(k.as_str()),
            };
            if got.is_none_or(|g| fnv(&canon(g)) != h.as_str().unwrap()) {
                parts.push(k.clone());
            }
        }
        self.bad.push(format!("{label} ({})", parts.join(", ")));
    }

    pub(crate) fn done(self) {
        assert!(
            self.bad.is_empty(),
            "{} worlds differ from the TS: {:?}",
            self.bad.len(),
            self.bad
        );
    }
}

fn classic_kind(s: &str) -> ClassicKind {
    *crate::world::CLASSIC_KINDS
        .iter()
        .find(|k| k.as_str() == s)
        .unwrap()
}

/// classicWorlds.slow.test.ts's worlds (its 35 pins).
const PINS: [(&str, f64); 35] = [
    ("small", 11.0),
    ("small", 22.0),
    ("medium", 11.0),
    ("medium", 22.0),
    ("dense", 11.0),
    ("dense", 22.0),
    ("farm", 11.0),
    ("farm", 22.0),
    ("seaside", 11.0),
    ("seaside", 22.0),
    ("mountain", 11.0),
    ("mountain", 22.0),
    ("lakeside", 11.0),
    ("lakeside", 22.0),
    ("forest", 11.0),
    ("forest", 22.0),
    ("dense", 808114082.0),
    ("dense", 45.0),
    ("small", 199762.0),
    ("forest", 223520.0),
    ("medium", 104735.0),
    ("mountain", 231441.0),
    ("lakeside", 239360.0),
    ("farm", 271032.0),
    ("small", 278952.0),
    ("forest", 278953.0),
    ("forest", 425059.0),
    ("lakeside", 215603.0),
    ("forest", 320330.0),
    ("dense", 320329.0),
    ("seaside", 215602.0),
    ("forest", 104735.0),
    ("forest", 112654.0),
    ("lakeside", 225304.0),
    ("small", 314192.0),
];

pub(crate) fn classic_world(kind: &str, seed: f64) -> NeighbourhoodDraft {
    generate_from_spec(
        content(),
        templates(),
        &classic(classic_kind(kind)),
        seed,
        None,
        &mut |_| {},
        None,
        None,
    )
    .unwrap()
}

/// `ONLY=<part of a label>` runs only those worlds (to chase one).
fn only(label: &str) -> bool {
    std::env::var("ONLY").map_or(true, |o| label.contains(&o))
}

#[test]
fn the_first_classic_world_is_the_tss() {
    let mut c = Check::new();
    c.world("classic small 11", &classic_world("small", 11.0));
    c.done();
}

/// classicWorlds.slow: every classic world's draft equal to the TS's (whose JSON's SHA-256 is the pin: g07.ts checks).
#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow: --features slow-tests")]
fn the_classic_worlds_are_the_tss() {
    let mut c = Check::new();
    for (kind, seed) in PINS {
        let label = format!("classic {kind} {}", js::number_to_string(seed));
        if only(&label) {
            c.world(&label, &classic_world(kind, seed));
        }
    }
    c.done();
}

fn options(
    town: Option<TownSize>,
    villages: Option<client_base::protocol_town::Villages>,
    size: Option<client_base::protocol_town::LandSize>,
) -> PartialWorldOptions {
    PartialWorldOptions {
        town,
        villages,
        hills: None,
        woods: None,
        size,
    }
}

fn new_world(kind: &str, seed: f64, o: &PartialWorldOptions) -> NeighbourhoodDraft {
    generate_world(
        content(),
        templates(),
        kind,
        seed,
        None,
        &mut |_| {},
        o,
        None,
    )
    .unwrap()
}

/// A place's worlds as a new game makes them (`generateWorld`: its land, then its town laid on it).
#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow: --features slow-tests")]
fn the_places_worlds_are_the_tss() {
    let mut c = Check::new();
    for kind in [
        "country", "farm", "seaside", "lakeside", "river", "mountain", "forest", "heath", "island",
    ] {
        let label = format!("world {kind} 11");
        if only(&label) {
            c.world(
                &label,
                &new_world(kind, 11.0, &PartialWorldOptions::default()),
            );
        }
    }
    for kind in ["seaside", "river"] {
        let label = format!("world {kind} 7 city");
        if only(&label) {
            c.world(
                &label,
                &new_world(kind, 7.0, &options(Some(TownSize::City), None, None)),
            );
        }
    }
    c.done();
}

/// `land` with a river cross carved into it (landFirst.slow's `crossed`).
pub(crate) fn crossed(land: &NeighbourhoodDraft) -> NeighbourhoodDraft {
    let mut out = land.clone();
    let open = out.open.as_mut().unwrap();
    let shaped = open.land.as_mut().unwrap();
    shaped.edited = true;
    let w = land.width;
    let (cols, rows) = (shaped.cols as usize, shaped.rows as usize);
    for j in 0..rows {
        for i in 0..cols {
            let (x, z) = (
                i as f64 * crate::land::LAND_CELL,
                j as f64 * crate::land::LAND_CELL,
            );
            if (x - w / 2.0 + 3.0 * pmath::sin(z / 8.0)).abs() >= 15.0
                && (z - w / 2.0 + 3.0 * pmath::sin(x / 8.0)).abs() >= 15.0
            {
                continue;
            }
            let k = j * cols + i;
            shaped.h[k] = shaped.h[k].min(-150);
            shaped.wl[k] = -40;
        }
    }
    out
}

fn town_on(
    land: &NeighbourhoodDraft,
    seed: f64,
    kept: bool,
    site: Option<Pt>,
) -> Result<NeighbourhoodDraft, String> {
    let lay = LayOptions {
        town_seed: Some(seed),
        water_kept: kept,
        site,
        ..Default::default()
    };
    lay_on(
        content(),
        templates(),
        land,
        &PartialWorldOptions::default(),
        &lay,
        Some(&land.name),
        &mut |_| {},
    )
}

/// The land first, then towns on it (`landDraft`, `layOn`): kept as planned, its water changed, another seed, a river
/// cross painted (a village on every piece, bridges between), a site moved, a shaped land laid again with no plan.
#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow: --features slow-tests")]
fn the_lands_and_their_towns_are_the_tss() {
    use client_base::protocol_town::{LandSize, Villages};
    let mut c = Check::new();
    let river = land_draft(
        content(),
        "river",
        &options(Some(TownSize::Village), Some(Villages::Few), None),
        7.0,
    );
    c.world("land river village", &river);
    if only("river village") {
        c.world(
            "town river village kept",
            &town_on(&river, 7.0, true, None).unwrap(),
        );
        c.world(
            "town river village changed",
            &town_on(&river, 7.0, false, None).unwrap(),
        );
        c.world(
            "town river village seed 99",
            &town_on(&river, 99.0, true, None).unwrap(),
        );
    }
    let large = options(
        Some(TownSize::Village),
        Some(Villages::Few),
        Some(LandSize::Large),
    );
    let heath = land_draft(content(), "heath", &large, 5.0);
    c.world("land heath large", &heath);
    if only("heath large") {
        let cross = crossed(&heath);
        c.world(
            "town heath large crossed",
            &town_on(&cross, 5.0, false, None).unwrap(),
        );
        let w = heath.width;
        c.world(
            "town heath large crossed moved",
            &town_on(&cross, 5.0, false, Some([w * 0.25, w * 0.25])).unwrap(),
        );
        let shaped = cross.open.as_ref().unwrap().land.as_ref().unwrap();
        let again = generate_world(
            content(),
            templates(),
            "heath",
            5.0,
            None,
            &mut |_| {},
            &large,
            Some(shaped),
        )
        .unwrap();
        c.world("world heath large crossed again", &again);
    }
    let alone = land_draft(
        content(),
        "heath",
        &options(
            Some(TownSize::Village),
            Some(Villages::None),
            Some(LandSize::Large),
        ),
        5.0,
    );
    c.world("land heath alone", &alone);
    if only("heath alone") {
        c.world(
            "town heath alone crossed",
            &town_on(&crossed(&alone), 5.0, false, None).unwrap(),
        );
    }
    c.done();
}

/// Worlds with their land settled under them (townJobs.ts `laidOut`): the preview (`preview.rs`) and the settle the
/// slow tests use, held to the TS's.
#[test]
#[cfg_attr(not(feature = "slow-tests"), ignore = "slow: --features slow-tests")]
fn settled_worlds_are_the_tss() {
    let mut c = Check::new();
    for kind in ["country", "mountain"] {
        let label = format!("settled world {kind} 11");
        if only(&label) {
            let laid = new_world(kind, 11.0, &PartialWorldOptions::default());
            let settled = crate::land_follow::settle_land(
                &laid,
                |d| super::preview::preview_parts(content(), templates(), d),
                None,
                &content().career_categories,
                false,
            );
            c.world(&label, &settled.draft);
        }
    }
    c.done();
}

/// What a world takes to lay out (native; `cargo test -p client-worldgen --release macro_::tests::measure -- --ignored
/// --nocapture`), beside the TS's time in Bun (macro.json's `ms`, from g07.ts's run). Each world made once first (its
/// houses kept on the templates, as the game's job worker keeps them), then timed.
#[test]
#[ignore = "a measure: --ignored --nocapture"]
fn measure() {
    let worlds: [(&str, &dyn Fn() -> NeighbourhoodDraft); 4] = [
        ("classic small 11", &|| classic_world("small", 11.0)),
        ("classic dense 320329", &|| classic_world("dense", 320329.0)),
        ("world country 11", &|| {
            new_world("country", 11.0, &PartialWorldOptions::default())
        }),
        ("world river 7 city", &|| {
            new_world("river", 7.0, &options(Some(TownSize::City), None, None))
        }),
    ];
    for (label, make) in worlds {
        let t0 = std::time::Instant::now();
        make();
        let first = t0.elapsed().as_secs_f64() * 1000.0;
        let t0 = std::time::Instant::now();
        let n = 3;
        for _ in 0..n {
            std::hint::black_box(make());
        }
        let ms = t0.elapsed().as_secs_f64() * 1000.0 / n as f64;
        let ts = goldens()["worlds"][label]["ms"]
            .as_f64()
            .unwrap_or(f64::NAN);
        println!(
            "{label}: first {first:.0} ms, again {ms:.0} ms (TS in Bun, in g07.ts's run: {ts} ms)"
        );
    }
}
