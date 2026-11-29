//! The ported `web/tests/birds.test.ts`: a day and a night of birds through a recording view, as recorded; a bird's parts
//! as the Babylon renderer computed them, number for number; seed thrown on the lawn. The record is the TS's snapshot
//! (`__snapshots__/birds.test.ts.snap`) and fixture (`fixtures/babylon/birds.json`), read as they are.

use super::*;
use client_base::protocol_world::WorldStructure;
use client_base::testing::public_file;
use serde_json::{Value, json};
use std::cell::Cell;
use std::collections::HashMap;

const SNAPSHOT: &str = include_str!("../../../../../web/tests/__snapshots__/birds.test.ts.snap");
const FIXTURE: &str = include_str!("../../../../../web/tests/fixtures/babylon/birds.json");

/// A fixed sequence of numbers in 0..1 (the same every run): `tests/support/numbers.ts`.
fn numbers(seed: u32) -> Box<dyn FnMut() -> f64> {
    let mut s = seed;
    Box::new(move || {
        s = s.wrapping_mul(1664525).wrapping_add(1013904223);
        s as f64 / 4294967296.0
    })
}

/// The manifest entries as `AssetRegistry.load` merges them: the manifest's own and each pack's.
struct Manifest(HashMap<String, Value>);

impl Manifest {
    fn load() -> Manifest {
        let root: Value = serde_json::from_str(&public_file("assets/manifest.json")).unwrap();
        let mut entries = HashMap::new();
        let mut add = |file: &Value| {
            for (k, v) in file["entries"].as_object().into_iter().flatten() {
                entries.insert(k.clone(), v.clone());
            }
        };
        add(&root);
        for pack in root["packs"].as_array().unwrap() {
            add(&serde_json::from_str::<Value>(&public_file(&format!(
                "assets/{}",
                pack.as_str().unwrap()
            )))
            .unwrap());
        }
        Manifest(entries)
    }

    fn model(&self, key: &str) -> Option<&Value> {
        self.0.get(key).filter(|e| e["type"] == "model")
    }

    fn url_of(&self, species: BirdSpecies) -> String {
        self.model(&species.model_key()).unwrap()["url"]
            .as_str()
            .expect("birds.test: bird without a url")
            .to_string()
    }
}

impl BirdAssets for Rc<Manifest> {
    fn has_bird(&self, species: BirdSpecies) -> bool {
        self.model(&species.model_key()).is_some()
    }

    fn plant(&self, key: &str) -> Option<PlantModel> {
        let e = self.model(key)?;
        let triple = |v: &Value| -> [f64; 3] {
            [
                v[0].as_f64().unwrap(),
                v[1].as_f64().unwrap(),
                v[2].as_f64().unwrap(),
            ]
        };
        let mut entry = crate::model_entry::ModelEntryX::default();
        entry.entry.scale = e["scale"].as_f64();
        entry.entry.rotation_y = e["rotationY"].as_f64();
        entry.entry.offset = e.get("offset").filter(|v| v.is_array()).map(triple);
        entry.extras.fit = e.get("fit").filter(|v| v.is_array()).map(triple);
        Some(PlantModel {
            space: plant_space(&entry),
            perches: e["perches"]
                .as_array()
                .into_iter()
                .flatten()
                .map(triple)
                .collect(),
            habitat: e["habitat"].as_str().map(|h| match h {
                "tree" => PlantHabitat::Tree,
                "conifer" => PlantHabitat::Conifer,
                "hedge" => PlantHabitat::Hedge,
                _ => PlantHabitat::Bush,
            }),
            fitted: e.get("fit").is_some_and(|f| !f.is_null()),
        })
    }

    fn model_vary(&self, key: &str) -> Option<f64> {
        self.model(key).map(|e| e["vary"].as_f64().unwrap_or(0.0))
    }
}

/// The recording view of the TS test: each species' look with its parts' counts and uploads.
struct Recorder {
    assets: Rc<Manifest>,
    log: Vec<String>,
    warbler_comes: Rc<Cell<bool>>,
    wind: f64,
    shown: [bool; 5],
    uploads: [u32; 5],
}

impl BirdView for Recorder {
    fn build(&mut self, species: BirdSpecies, _key: &str) -> BirdLook {
        let e = self.assets.model(&species.model_key()).unwrap();
        let url = self.assets.url_of(species);
        let failed = species == BirdSpecies::Warbler && !self.warbler_comes.get();
        let rests: Vec<Option<Mat4>> = (0..5)
            .map(|k| {
                let k = k as f64;
                let mut m = [0.0; 16];
                translation(
                    0.013 * k,
                    0.081 + 0.011 * k,
                    if k == 1.0 { 0.043 } else { -0.031 * k },
                    &mut m,
                );
                r32(&mut m);
                Some(m)
            })
            .collect();
        self.shown[species as usize] = false;
        self.uploads[species as usize] = 0;
        if failed {
            no_bird_look(Some(vec![url]))
        } else {
            let b = &e["bird"];
            bird_look(
                &BirdEntry {
                    length: b["length"].as_f64().unwrap(),
                    perch_height: b["perchHeight"].as_f64().unwrap(),
                    pitch: b["pitch"].as_f64().unwrap(),
                },
                &rests,
            )
        }
    }

    fn dispose_stale(&mut self) {}

    fn show(&mut self, visible: bool, counts: [usize; 5]) {
        for i in 0..5 {
            self.shown[i] = visible && counts[i] > 0;
        }
    }

    fn set_buffers(&mut self, species: BirdSpecies, look: &BirdLook, visible: bool) {
        self.shown[species as usize] = visible && look.count > 0;
        self.log.push(format!(
            "{} buffers {}/{}",
            species.id(),
            look.count,
            look.capacity
        ));
    }

    fn updated(&mut self, species: BirdSpecies, _look: &BirdLook, _part: usize) {
        self.uploads[species as usize] += 1;
    }

    fn sway(&self, x: f64, z: f64) -> f64 {
        libm::sin(self.wind + x * 0.21 + z * 0.17) * 0.0022
    }

    fn dispose(&mut self) {}
}

/// The lot of the TS test (as `bench-results/stage9c/equal.ts`).
struct Lot {
    world: Rc<WorldStructure>,
    view: ViewRect,
    garden: Vec<PlantPlacement>,
    outdoor: Vec<PlantPlacement>,
    street: Vec<PlantPlacement>,
    woods: Vec<PlantPlacement>,
    ridge: Vec<f64>,
    roof_top: Option<f64>,
}

fn at(key: &str, x: f64, z: f64, s: f64, yaw: f64, sx: f64, sz: f64) -> PlantPlacement {
    PlantPlacement {
        key: key.into(),
        x,
        y: 0.0,
        z,
        sx,
        sy: s,
        sz,
        yaw,
    }
}

fn lot() -> Lot {
    const W: usize = 56;
    let mut rooms = vec![0u16; W * W];
    for z in 22..30 {
        for x in 20..30 {
            rooms[z * W + x] = 1;
        }
    }
    let m = json!({ "positions": [], "normals": [], "uvs": [], "indices": [] });
    let plot = |id: u32, x: f64, z: f64, w: f64, d: f64, house: [f64; 4], extra: Value| {
        let mut p = json!({ "id": id, "name": format!("Plot {id}"), "x": x, "z": z, "w": w, "d": d, "public": false, "entry": null, "house": house });
        for (k, v) in extra.as_object().into_iter().flatten() {
            p[k] = v.clone();
        }
        p
    };
    let world: WorldStructure = serde_json::from_value(json!({
        "version": 1, "lotVersion": 1, "mode": "living", "width": W, "depth": W, "storeys": 2,
        "objects": [{ "id": 1, "def": "chair", "x": 16, "z": 18, "w": 1, "d": 1, "rot": 0, "quality": 0, "sellValue": null }],
        "sims": [], "households": [], "exits": [], "walls": [], "openings": [],
        "plots": [plot(0, 16.0, 16.0, 20.0, 20.0, [20.0, 22.0, 30.0, 30.0], json!({})), plot(1, 38.0, 16.0, 16.0, 20.0, [42.0, 22.0, 50.0, 30.0], json!({ "roof": [0, 0], "storeys": 1 }))],
        "rooms": rooms, "floors": [[18, 20, 1]],
        "meta": { "streets": [{ "x": 0, "z": 38, "w": W, "d": 4 }], "paths": [{ "x": 24, "z": 30, "w": 2, "d": 8 }] },
        "meshes": { "walls": m, "wallsLow": m, "floors": m }
    }))
    .expect("the lot's world");
    // A gabled roof's ridge along x at z 26, 7.35 m up.
    let (ridge, roof_top) = roof_ridge(|f| {
        let mut x = 20.0;
        while x <= 30.0 {
            for [y, z] in [[5.8, 22.0], [7.35, 26.0], [5.8, 30.0]] {
                f(x, y, z);
            }
            x += 0.5;
        }
    });
    Lot {
        world: Rc::new(world),
        view: ViewRect {
            x: 16.0,
            z: 16.0,
            w: 20.0,
            d: 20.0,
        },
        garden: vec![
            at("model.tree", 18.0, 18.0, 1.1, 0.4, 1.1, 1.1),
            at("model.tree.maple", 33.0, 19.0, 0.9, 2.0, 0.9, 0.9),
            at("model.tree.birch", 18.0, 33.0, 1.0, 1.1, 1.0, 1.0),
            at("model.bush", 31.0, 31.0, 1.0, 0.3, 1.0, 1.0),
            at("model.garden.hedge", 21.0, 34.0, 1.0, 0.0, 2.5, 0.8),
            at("model.bush.flowering", 34.0, 27.0, 1.2, 1.0, 1.2, 1.2),
        ],
        outdoor: vec![
            at("model.garden.rosebush", 17.0, 25.0, 1.0, 0.2, 1.0, 1.0),
            at("model.tree.fruit", 26.0, 35.0, 1.0, 0.6, 1.0, 1.0),
            at("model.garden.lemonTree", 35.0, 35.0, 1.0, 0.0, 1.0, 1.0),
        ],
        street: vec![
            at("model.tree.blossom", 8.0, 37.0, 1.0, 0.1, 1.0, 1.0),
            at("model.tree.magnolia", 46.0, 37.0, 1.1, 3.0, 1.1, 1.1),
            at("model.hedge", 40.0, 34.0, 1.0, 1.57, 3.0, 0.7),
            at("model.pine", 52.0, 12.0, 1.2, 0.0, 1.2, 1.2),
            at("model.spruce", 6.0, 10.0, 1.3, 0.0, 1.3, 1.3),
        ],
        woods: vec![
            at("model.tree.willow", 3.0, 50.0, 1.4, 0.0, 1.4, 1.4),
            at("model.cypress", 50.0, 52.0, 1.0, 0.0, 1.0, 1.0),
            at("model.tree.japaneseMaple", 12.0, 4.0, 1.0, 0.0, 1.0, 1.0),
            at("model.bush.small", 45.0, 5.0, 1.0, 0.0, 1.0, 1.0),
        ],
        ridge,
        roof_top,
    }
}

impl Lot {
    fn habitat(&self, groups: Vec<Vec<PlantPlacement>>, hour: f64) -> BirdHabitat {
        BirdHabitat {
            world: self.world.clone(),
            view: Some(self.view.clone()),
            plants: Rc::new(groups),
            ridge: self.ridge.clone(),
            roof_top: self.roof_top,
            house_top: Rc::new(|p: &PlotInfo| p.storeys.unwrap_or(2.0) * 2.8 + 2.6),
            hour,
        }
    }

    fn all(&self) -> Vec<Vec<PlantPlacement>> {
        vec![
            self.garden.clone(),
            self.outdoor.clone(),
            self.street.clone(),
            self.woods.clone(),
        ]
    }
}

fn birds_with(
    dice: Box<dyn FnMut() -> f64>,
    debugging: bool,
) -> (Birds<Recorder, Rc<Manifest>>, Rc<Cell<bool>>) {
    let assets = Rc::new(Manifest::load());
    let warbler = Rc::new(Cell::new(false));
    let view = Recorder {
        assets: assets.clone(),
        log: Vec::new(),
        warbler_comes: warbler.clone(),
        wind: 0.0,
        shown: [false; 5],
        uploads: [0; 5],
    };
    (Birds::new(view, assets, debugging, dice), warbler)
}

/// The TS test's hash of a text: FNV over the bytes read as 32-bit floats.
fn fnv(text: &str) -> String {
    let mut h: u32 = 2166136261;
    for b in text.bytes() {
        h = (h ^ (b as f32).to_bits()).wrapping_mul(16777619);
    }
    format!("{h:x}")
}

fn frame(
    camera: [f64; 3],
    heads: Vec<f32>,
    visible: Vec<u8>,
    seed: Vec<f32>,
    seed_count: usize,
) -> BirdFrame {
    BirdFrame {
        dt: 0.0,
        speed: 1.0,
        hour: 0.0,
        camera,
        resident_count: visible.len(),
        residents: heads,
        visible,
        seed,
        seed_count,
        calm: false,
        roof: true,
    }
}

#[test]
fn the_roof_ridge_a_perch_every_half_metre_along_the_top() {
    let lot = lot();
    assert_eq!(lot.roof_top, Some(7.35));
    assert_eq!(lot.ridge.len() / 3, 19);
    assert_eq!(lot.ridge[..3], [20.5, 7.35, 26.0]);
    assert_eq!(roof_ridge(|_| {}), (Vec::new(), None));
}

#[test]
fn a_day_and_a_night_of_birds_as_recorded() {
    let lot = lot();
    let (mut birds, warbler_comes) = birds_with(numbers(9), true);
    let mut cam = [26.0, 12.0, 8.0];
    let mut heads = vec![0.0f32; 12];
    let mut f = frame(cam, heads.clone(), vec![0; 4], Vec::new(), 0);
    if let Some(job) = birds.set_quality(BirdQuality {
        count: 40.0,
        range: 50.0,
    }) {
        birds.finish_habitat(job);
    }
    birds.set_habitat(lot.habitat(lot.all(), 4.5));
    const FRAMES: usize = 9000;
    let mut record: Vec<String> = Vec::new();
    let mut second: Vec<String> = Vec::new();
    let mut forager: Option<(f64, f64)> = None;
    for n in 0..FRAMES {
        let fr = n as f64;
        birds.view.wind += 1.0 / 60.0;
        let u = fr / FRAMES as f64;
        f.hour = (4.6 + u * 27.0) % 24.0;
        f.speed =
            [1.0, 1.0, 2.0, 3.0, 1.0, 0.0, 4.0, 5.0, 1.0, 1.0][(fr / 400.0).floor() as usize % 10];
        f.dt = if n % 397 == 0 {
            0.4
        } else if n % 213 == 0 {
            0.0
        } else {
            1.0 / 60.0
        };
        f.calm = u > 0.42 && u < 0.47;
        f.roof = (fr / 700.0).floor() as usize % 3 != 1;
        let t = fr / 600.0;
        if n % 300 == 0 {
            forager = birds
                .debug()
                .birds
                .iter()
                .find(|b| b.state == "ground" || (b.state == "perch" && b.y < 2.0))
                .map(|b| (b.x, b.z));
        }
        let near = match forager {
            Some(p) if n % 300 > 120 => p,
            _ => (2.0, 2.0),
        };
        heads = vec![
            (26.0 + libm::cos(t) * 9.0) as f32,
            1.6,
            (26.0 + libm::sin(t) * 9.0) as f32,
            25.0,
            1.6,
            26.0,
            18.0,
            4.5,
            18.0,
            (near.0 + 3.0 - ((n % 300) as f64 - 120.0) / 60.0) as f32,
            1.7,
            (near.1 + 0.5) as f32,
        ];
        f.residents = heads.clone();
        f.visible = vec![u8::from(n % 4000 < 3000), 1, 1, 1];
        let heard: Vec<(f64, f64, f64, f64)> = birds
            .heard()
            .iter()
            .map(|b| (b.id, b.x, b.y, b.z))
            .collect();
        let dive = if n % 900 > 850 && !heard.is_empty() {
            Some(heard[(n >> 4) % heard.len()])
        } else {
            None
        };
        cam = match dive {
            Some((_, x, y, z)) => [x + 0.6, y + 0.4, z],
            None => [
                26.0 + libm::cos(t * 0.3) * 22.0,
                14.0,
                26.0 + libm::sin(t * 0.3) * 22.0,
            ],
        };
        f.camera = cam;
        birds.set_visible(!(u > 0.3 && u < 0.32));
        if n % 211 == 0 && !heard.is_empty() {
            birds.sings(heard[(n / 211) % heard.len()].0 as u32, (2 + n % 5) as f64);
        }
        if n % 487 == 0 {
            let list = birds.debug().birds;
            if !list.is_empty() {
                birds.debug_fly(
                    list[(n / 487) % list.len()].id,
                    [
                        FlyWhere::Plant,
                        FlyWhere::Ground,
                        FlyWhere::Roof,
                        FlyWhere::Home,
                    ][(n / 487) % 4],
                );
            }
        }
        if n == 1350 {
            let mut groups = lot.all();
            groups[0].remove(0);
            birds.set_habitat(lot.habitat(groups, f.hour));
        }
        // (The TS's `await setQuality` here is a habitat begun and made stale by the next one, before anything
        // finishes it: the preset is set and nothing else changes.)
        if n == 1800 {
            let _ = birds.set_quality(BirdQuality {
                count: 6.0,
                range: 18.0,
            });
        }
        if n == 2250 {
            let _ = birds.set_quality(BirdQuality {
                count: 40.0,
                range: 50.0,
            });
        }
        if n == 3150 {
            warbler_comes.set(true);
            let url = birds.assets.url_of(BirdSpecies::Warbler);
            if let Some(job) = birds.file_arrived(&url) {
                birds.finish_habitat(job);
            }
        }
        if n == 5400 {
            birds.clear();
            birds.set_habitat(lot.habitat(lot.all(), f.hour));
        }
        let moved = birds.update(&f);
        let drawn: Vec<String> = birds
            .in_use
            .iter()
            .map(|&si| {
                format!(
                    "{} {} {} {}",
                    SPECIES[si].id.id(),
                    birds.looks[si].as_ref().unwrap().count,
                    if birds.view.shown[si] {
                        "shown"
                    } else {
                        "hidden"
                    },
                    birds.view.uploads[si]
                )
            })
            .collect();
        let sung: Vec<String> = birds
            .heard()
            .iter()
            .map(|b| {
                format!(
                    "{} {}{}",
                    b.id,
                    b.song,
                    if b.perched { " perched" } else { "" }
                )
            })
            .collect();
        second.push(moved.to_string());
        second.extend(drawn);
        second.extend(std::mem::take(&mut birds.view.log));
        second.push(sung.join(", "));
        for &si in &birds.in_use {
            let look = birds.looks[si].as_ref().unwrap();
            for b in &look.buffers {
                for (i, v) in b.iter().enumerate().take(look.count * 16) {
                    assert!(
                        v.is_finite(),
                        "frame {n}: {} drawn with {v} at {i}",
                        SPECIES[si].id.id()
                    );
                }
            }
        }
        if n % 600 == 599 {
            let d = birds.debug();
            let mut states: Vec<(&str, u32)> = Vec::new();
            for b in &d.birds {
                match states.iter_mut().find(|(s, _)| *s == b.state) {
                    Some(s) => s.1 += 1,
                    None => states.push((b.state, 1)),
                }
            }
            let json = states
                .iter()
                .map(|(s, c)| format!("\"{s}\":{c}"))
                .collect::<Vec<_>>()
                .join(",");
            record.push(format!(
                "{} s: {} birds {{{json}}} {}",
                (n + 1) / 60,
                d.birds.len(),
                fnv(&second.join("\n"))
            ));
            second.clear();
        }
    }
    let s = birds.debug().stats;
    record.push(format!(
        "{{\"flights\":{},\"hops\":{},\"lawn\":{},\"roof\":{},\"scaredBy\":{},\"scaredCamera\":{},\"inside\":{}}}",
        s.flights, s.hops, s.lawn, s.roof, s.scared_by, s.scared_camera, s.inside
    ));
    // Through a whole day: flights and hops, visits to the lawn and the roof, scares; never inside a house.
    assert_eq!(s.inside, 0);
    for v in [
        s.flights,
        s.hops,
        s.lawn,
        s.roof,
        s.scared_by,
        s.scared_camera,
    ] {
        assert!(v > 0);
    }
    let want: Vec<&str> = SNAPSHOT
        .lines()
        .skip_while(|l| *l != "[")
        .skip(1)
        .take_while(|l| *l != "]")
        .map(|l| l.trim_start_matches("  \"").trim_end_matches("\","))
        .collect();
    assert_eq!(record, want);
    birds.dispose();
}

fn base64(text: &str) -> Vec<u8> {
    let val = |c: u8| match c {
        b'A'..=b'Z' => c - b'A',
        b'a'..=b'z' => c - b'a' + 26,
        b'0'..=b'9' => c - b'0' + 52,
        b'+' => 62,
        _ => 63,
    } as u32;
    let mut out = Vec::new();
    let (mut acc, mut bits) = (0u32, 0);
    for c in text.bytes().filter(|&c| c != b'=') {
        acc = (acc << 6) | val(c);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    out
}

#[test]
fn a_birds_parts_drawn_as_the_babylon_renderer_computed_them_number_for_number() {
    let fixture: Value = serde_json::from_str(FIXTURE).unwrap();
    let fields: Vec<&str> = fixture["fields"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f.as_str().unwrap())
        .collect();
    let cases = fixture["cases"].as_u64().unwrap() as usize;
    let inputs: Vec<f64> = base64(fixture["inputs"]["f64"].as_str().unwrap())
        .chunks(8)
        .map(|b| f64::from_le_bytes(b.try_into().unwrap()))
        .collect();
    let want: Vec<u32> = base64(fixture["parts"]["f32"].as_str().unwrap())
        .chunks(4)
        .map(|b| u32::from_le_bytes(b.try_into().unwrap()))
        .collect();
    let lot = lot();
    let (mut birds, _) = birds_with(numbers(3), false);
    let _ = birds.set_quality(BirdQuality {
        count: 40.0,
        range: 50.0,
    });
    birds.set_habitat(lot.habitat(lot.all(), 9.0));
    let mut checked = 0;
    for n in 0..cases {
        let i = n % birds.birds.len();
        let mut b = std::mem::replace(&mut birds.birds[i], Bird::placeholder());
        let si = b.look.expect("a drawn look");
        // The recorded pose, the bird's size, and its look's middle and pivots.
        let v: HashMap<&str, f64> = fields
            .iter()
            .enumerate()
            .map(|(k, f)| (*f, inputs[n * fields.len() + k]))
            .collect();
        (b.x, b.y, b.z, b.yaw, b.pitch, b.roll) =
            (v["x"], v["y"], v["z"], v["yaw"], v["pitch"], v["roll"]);
        (
            b.hy, b.hp, b.hr, b.bob, b.tail, b.puff, b.spread, b.flap, b.size,
        ) = (
            v["hy"],
            v["hp"],
            v["hr"],
            v["bob"],
            v["tail"],
            v["puff"],
            v["spread"],
            v["flap"],
            v["size"],
        );
        let look = birds.looks[si].as_mut().unwrap();
        look.centre = v["centre"];
        look.pivots = std::iter::once(look.pivots[0])
            .chain((1..5).map(|k| {
                [
                    v[format!("pivot{k}x").as_str()],
                    v[format!("pivot{k}y").as_str()],
                    v[format!("pivot{k}z").as_str()],
                ]
            }))
            .collect();
        b.drawn.fill(f32::NAN);
        birds.write(&mut b);
        let o = b.slot * 16;
        let look = birds.looks[si].as_ref().unwrap();
        for part in 0..5 {
            let got: Vec<u32> = look.buffers[part][o..o + 16]
                .iter()
                .map(|v| v.to_bits())
                .collect();
            assert_eq!(
                got,
                want[(n * 5 + part) * 16..(n * 5 + part + 1) * 16],
                "case {n} part {part}"
            );
        }
        birds.birds[i] = b;
        checked += 1;
    }
    assert_eq!(checked, 300);
    birds.dispose();
}

#[test]
fn seed_thrown_on_the_lawn_brings_the_ground_birds_down_round_it_and_they_stay_by_the_one_throwing_it()
 {
    let lot = lot();
    let (mut birds, _) = birds_with(numbers(3), true);
    // One resident on the lawn by the garden's trees, sitting, throwing seed a metre in front of them.
    let mut f = frame(
        [26.0, 14.0, 6.0],
        vec![18.0, 1.1, 24.9],
        vec![1],
        vec![18.0, 26.0, 0.0],
        1,
    );
    f.dt = 1.0 / 60.0;
    f.hour = 9.0;
    let _ = birds.set_quality(BirdQuality {
        count: 40.0,
        range: 50.0,
    });
    birds.set_habitat(lot.habitat(lot.all(), 9.0));
    let near = |birds: &Birds<Recorder, Rc<Manifest>>| {
        birds
            .debug()
            .birds
            .iter()
            .filter(|b| b.state == "ground" && libm::hypot(b.x - 18.0, b.z - 26.0) < 1.6)
            .count()
    };
    let (mut most, mut flew) = (0, 0);
    let mut was: HashMap<u32, &str> = HashMap::new();
    for _ in 0..60 * 120 {
        birds.update(&f);
        most = most.max(near(&birds));
        // Nobody by the seed flies up from the one throwing it (only when their time's up, away from it).
        for b in birds.debug().birds {
            if was.get(&b.id) == Some(&"ground")
                && b.state == "fly"
                && libm::hypot(b.x - 18.0, b.z - 26.0) < 1.6
            {
                flew += 1;
            }
            was.insert(b.id, b.state);
        }
    }
    assert!(most >= 3);
    assert_eq!(flew, 0);
    assert_eq!(birds.debug().stats.scared_by, 0);
    // The seed gone, they go back to their trees in time.
    f.seed_count = 0;
    for _ in 0..60 * 90 {
        birds.update(&f);
    }
    assert!(near(&birds) < most);
    birds.dispose();
}

/// `cargo test --release -p client-scene --lib birds_timing -- --ignored --nocapture`: the cost of a frame of the birds
/// (28 birds, the day's frames, the recording view).
#[test]
#[ignore]
fn birds_timing() {
    let lot = lot();
    let (mut birds, _) = birds_with(numbers(9), false);
    let _ = birds.set_quality(BirdQuality {
        count: 40.0,
        range: 50.0,
    });
    birds.set_habitat(lot.habitat(lot.all(), 8.0));
    let mut f = frame(
        [26.0, 14.0, 6.0],
        vec![40.0, 1.6, 40.0],
        vec![1],
        Vec::new(),
        0,
    );
    f.dt = 1.0 / 60.0;
    f.hour = 8.0;
    let frames = 20_000;
    let start = std::time::Instant::now();
    for n in 0..frames {
        f.hour = 6.0 + (n as f64 / frames as f64) * 12.0;
        birds.update(&f);
    }
    println!(
        "{} birds: {:.4} ms a frame",
        birds.birds.len(),
        start.elapsed().as_secs_f64() * 1000.0 / frames as f64
    );
}
