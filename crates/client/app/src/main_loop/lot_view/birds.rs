//! The garden birds drawn (the life is `client_scene::birds::Birds`): each species' model in its
//! five parts (`BIRD_PARTS`), made with the street's models (`make_parts`, the street's slots), its
//! copies on the lot's side core, a part's copies placed again when the birds wrote its matrices. They cast nothing.
//! Where they live (`habitat`): the garden things outdoors, the street's plants, the woods near the viewed lot.

use super::Assets;
use super::{LotView, dice, street};
use client_base::assets_types::MaterialEntry;
use client_base::protocol_world::WorldStructure;
use client_base::render_types::ViewRect;
use client_render::assets::model::LoadedFile;
use client_render::device::Gpu;
use client_render::frame::Renderer;
use client_render::gpu::instances::{InstanceRow, flags};
use client_render::lot::Camera;
use client_render::lot::{Kind, Lot, Scene, pieces};
use client_render::street::Street;
use client_scene::birds::{
    BIRD_PARTS, BirdAssets, BirdEntry, BirdHabitat, BirdLook, BirdSpecies, BirdView, PlantHabitat,
    PlantModel, bird_look, no_bird_look, outdoor_plants, plant_space,
};
use client_scene::math::multiply;
use client_scene::model_entry::ModelEntryX;
use client_scene::nature::{LandscapeLayout, PlantPlacement};
use serde_json::Value;
use std::rc::Rc;

/// The identity matrix (column-major).
const IDENTITY: [f64; 16] = [
    1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
];

/// Part `k` of the bird model `key` as the street keeps it (`Street::set_model`).
pub fn part_key(key: &str, k: usize) -> String {
    format!("{key}|{k}")
}

/// Which of `BIRD_PARTS` a piece is (the nearest of its nodes named so), -1 none (drawn with the body).
fn part_of(nodes: &[String]) -> i32 {
    nodes
        .iter()
        .find_map(|n| BIRD_PARTS.iter().position(|p| p == n))
        .map_or(-1, |k| k as i32)
}

/// The bird model `key`'s five parts made in `scene` (the street's slots first) and kept by the street: the pieces
/// of no part with the body.
pub fn make_parts(
    street: &mut Street,
    scene: &mut Scene,
    key: &str,
    entry: &ModelEntryX,
    file: &LoadedFile,
    finish: &dyn Fn(&str) -> Option<MaterialEntry>,
) {
    let mut split = file.clone();
    for p in &mut split.pieces {
        p.part = part_of(&p.nodes);
        p.full = None;
    }
    let p = pieces(entry, &split, finish);
    for k in 0..BIRD_PARTS.len() {
        let mut parts = Vec::new();
        for part in if k == 0 { vec![-1, 0] } else { vec![k as i32] } {
            let t = scene.template_of(&split, &p, Some(part), finish);
            parts.extend(scene.templates[t].iter().cloned());
        }
        street.set_model(&part_key(key, k), parts, None);
    }
}

/// The manifest's entries, as the birds ask of them.
pub struct Manifest(pub Rc<Assets>);

impl Manifest {
    fn entry(&self, key: &str) -> Option<&Value> {
        self.0.entries.get(key).filter(|e| e["type"] == "model")
    }
}

impl BirdAssets for Manifest {
    fn has_bird(&self, species: BirdSpecies) -> bool {
        self.entry(&species.model_key()).is_some()
    }

    fn plant(&self, key: &str) -> Option<PlantModel> {
        let e = self.entry(key)?;
        let triple = |v: &Value| -> Option<[f64; 3]> {
            Some([v[0].as_f64()?, v[1].as_f64()?, v[2].as_f64()?])
        };
        let entry: ModelEntryX = serde_json::from_value(e.clone()).ok()?;
        Some(PlantModel {
            space: plant_space(&entry),
            perches: e["perches"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(triple)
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
        self.entry(key).map(|e| e["vary"].as_f64().unwrap_or(0.0))
    }
}

/// A part's meshes on the side core by its key (the street's: `Street::model_meshes`).
pub type MeshesOf<'a> = dyn FnMut(&mut Lot, &str) -> Option<Vec<(u32, Kind)>> + 'a;

/// A part's matrices to place again, or a species shown or hidden.
enum Pending {
    Part(usize, usize, Vec<f32>),
    Shown(usize, bool),
}

/// The birds' side of the engine (`BirdView`): what they write is queued, then placed on the side core (`flush`).
pub struct BirdDraw {
    assets: Rc<Assets>,
    pending: Vec<Pending>,
    region: Option<u32>,
    /// Each species' parts' copies, and whether the species is shown.
    ids: [[Vec<u32>; 5]; 5],
    shown: [bool; 5],
    /// Each species' parts' matrices as last placed (placed again when it is shown).
    last: [[Vec<f32>; 5]; 5],
    /// The plants' wind this frame: its clock (s, `Frame::wind_s`) and strength (`Lot::wind`).
    pub wind: [f64; 2],
}

impl BirdDraw {
    pub fn new(assets: Rc<Assets>) -> BirdDraw {
        BirdDraw {
            assets,
            pending: Vec::new(),
            region: None,
            ids: Default::default(),
            shown: [false; 5],
            last: Default::default(),
            wind: [0.0, 1.0],
        }
    }

    /// The side core is a new one: the copies go up again (`flush` places what was last written).
    pub fn forget(&mut self) {
        self.region = None;
        self.ids = Default::default();
        for s in 0..5 {
            if self.shown[s] {
                self.pending.push(Pending::Shown(s, true));
            }
        }
    }

    /// What the birds wrote since, placed on `lot`'s side core: part meshes from `meshes` (the street's), each matrix
    /// `datum` lower (the world as drawn). True when the picture changed.
    pub fn flush(&mut self, lot: &mut Lot, gpu: &Gpu, meshes: &mut MeshesOf, datum: f32) -> bool {
        if self.pending.is_empty() {
            return false;
        }
        let region = *self
            .region
            .get_or_insert_with(|| lot.side(gpu).draws.add_region([0.0, 0.0, 0.0, 1e6]));
        let mut due = [[false; 5]; 5];
        for p in std::mem::take(&mut self.pending) {
            match p {
                Pending::Part(s, k, m) => {
                    self.last[s][k] = m;
                    due[s][k] = true;
                }
                Pending::Shown(s, on) => {
                    self.shown[s] = on;
                    due[s] = [true; 5];
                }
            }
        }
        for (s, parts) in due.iter().enumerate() {
            let key = BirdSpecies::ALL[s].model_key();
            for (k, &d) in parts.iter().enumerate() {
                if !d {
                    continue;
                }
                let m = if self.shown[s] {
                    meshes(lot, &part_key(&key, k)).unwrap_or_default()
                } else {
                    Vec::new()
                };
                let copies: Vec<[f32; 16]> = self.last[s][k]
                    .as_chunks::<16>()
                    .0
                    .iter()
                    .map(|c| {
                        let mut c = *c;
                        c[13] -= datum;
                        c
                    })
                    .collect();
                let ids = &mut self.ids[s][k];
                if !m.is_empty() && ids.len() == copies.len() * m.len() {
                    // (As many as before: moved in place, nothing recorded again.)
                    for (c, at) in copies.iter().zip(ids.chunks(m.len())) {
                        lot.side_move(at, InstanceRow::rows_of(c));
                    }
                    continue;
                }
                lot.side_unplace(region, ids);
                *ids = lot.side_place(gpu, region, &m, &copies, flags::SHOWN);
            }
        }
        true
    }
}

impl BirdView for BirdDraw {
    fn build(&mut self, _species: BirdSpecies, key: &str) -> BirdLook {
        let files = self.assets.files.borrow();
        let (Some(e), Some(file)) = (self.assets.entries.get(key), files.get(key)) else {
            return no_bird_look(None);
        };
        let b = &e["bird"];
        let entry = BirdEntry {
            length: b["length"].as_f64().unwrap_or(0.12),
            perch_height: b["perchHeight"].as_f64().unwrap_or(0.0),
            pitch: b["pitch"].as_f64().unwrap_or(0.0),
        };
        // (The parts' rests in the entry's space: its pieces' `space`.)
        let model: Option<ModelEntryX> = serde_json::from_value(e.clone()).ok();
        let space = model.map_or(IDENTITY, |m| pieces(&m, file, &|_| None).space);
        let rests: Vec<_> = BIRD_PARTS
            .iter()
            .map(|n| {
                let rest = file
                    .named
                    .iter()
                    .find(|(name, _)| name == n)
                    .map_or(IDENTITY, |(_, m)| *m);
                let mut out = [0.0; 16];
                multiply(&rest, &space, &mut out);
                Some(out)
            })
            .collect();
        bird_look(&entry, &rests)
    }

    fn dispose_stale(&mut self) {}

    fn show(&mut self, visible: bool, counts: [usize; 5]) {
        for (s, &n) in counts.iter().enumerate() {
            self.pending.push(Pending::Shown(s, visible && n > 0));
        }
    }

    fn set_buffers(&mut self, species: BirdSpecies, look: &BirdLook, visible: bool) {
        let s = species as usize;
        for k in 0..BIRD_PARTS.len() {
            self.updated(species, look, k);
        }
        self.pending
            .push(Pending::Shown(s, visible && look.count > 0));
    }

    fn updated(&mut self, species: BirdSpecies, look: &BirdLook, part: usize) {
        let n = look.count * 16;
        let m = look
            .buffers
            .get(part)
            .map_or(&[][..], |b| &b[..n.min(b.len())]);
        self.pending
            .push(Pending::Part(species as usize, part, m.to_vec()));
    }

    /// The plants' sway at (x, z) per m² of height, as the wind shader bends them.
    fn sway(&self, x: f64, z: f64) -> f64 {
        client_scene::nature::decor::wind_sway_at(self.wind[0], self.wind[1], x, z)
    }

    fn dispose(&mut self) {}
}

/// The street's copies of plant models as the birds place them (`StreetPlant`: where, its scale, its turn).
pub fn street_plants(street: &Street, assets: &Manifest) -> Vec<PlantPlacement> {
    street
        .model_copies()
        .filter(|(k, _)| assets.plant(k).is_some())
        .map(|(k, m)| {
            let len = |a: usize| {
                f64::from(m[a])
                    .hypot(f64::from(m[a + 1]))
                    .hypot(f64::from(m[a + 2]))
            };
            PlantPlacement {
                key: k.to_string(),
                x: f64::from(m[12]),
                y: f64::from(m[13]),
                z: f64::from(m[14]),
                sx: len(0),
                sy: len(4),
                sz: len(8),
                yaw: f64::from(-m[2]).atan2(f64::from(m[0])),
            }
        })
        .collect()
}

/// Where the birds live round the viewed lot `view` of `world` at `hour`: its garden dressing (`garden`), the garden
/// things outdoors, the street's plants, the woods within `range`, the viewed house's roof ridge and top (`ridge`:
/// `roof_ridge`'s; `GameBirds.settle`).
#[allow(clippy::too_many_arguments)]
pub fn habitat(
    world: Rc<WorldStructure>,
    view: ViewRect,
    garden: Vec<PlantPlacement>,
    content: &client_base::content_index::Content,
    assets: &Manifest,
    street: &Street,
    land: Option<&LandscapeLayout>,
    range: f64,
    hour: f64,
    (ridge, roof_top): (Vec<f64>, Option<f64>),
) -> BirdHabitat {
    let woods = land.map_or_else(Vec::new, |l| {
        l.woods_near(
            view.x + view.w / 2.0,
            view.z + view.d / 2.0,
            view.w.hypot(view.d) / 2.0 + range,
        )
    });
    let plants = vec![
        garden,
        outdoor_plants(&world, content, assets),
        street_plants(street, assets),
        woods,
    ];
    let planner = client_scene::house::HousePlanner::new();
    BirdHabitat {
        world,
        view: Some(view),
        plants: Rc::new(plants),
        ridge,
        roof_top,
        house_top: Rc::new(move |p| {
            p.house.map_or(0.0, |house| {
                planner.roof_top(&client_scene::house::FarPlot {
                    x: p.x,
                    z: p.z,
                    house,
                    roof: p.roof,
                    storeys: p.storeys,
                    cover: None,
                    boxes: None,
                    garage: None,
                })
            })
        }),
        hour,
    }
}

impl LotView {
    /// The garden birds' frame: their habitat round the viewed lot, a step of their life, drawn; whether they changed.
    pub(super) fn birds_frame(
        &mut self,
        s: &mut Street,
        renderer: &Renderer,
        camera: &Camera,
        dt: f64,
        menus: bool,
    ) -> bool {
        let lot = self.lot.as_mut().expect("made");
        let mut changed = false;
        // The garden birds: their habitat round the viewed lot once its street is planned, a
        // frame of their life, what they wrote placed (`?diag=nobirds`: none, to measure what they cost).
        if let (Some(assets), Some(content), Some(world), Some(view)) = (
            &self.assets,
            &self.content,
            &self.world,
            self.viewing.filter(|_| !renderer.diag.has("nobirds")),
        ) {
            use client_scene::birds::{BirdFrame, BirdQuality, Birds};
            let q = renderer.quality.settings.birds;
            let life = self.birds.get_or_insert_with(|| {
                let mut b = Birds::new(
                    BirdDraw::new(assets.clone()),
                    Manifest(assets.clone()),
                    false,
                    Box::new(dice),
                );
                if let Some(job) = b.set_quality(BirdQuality {
                    count: q.count,
                    range: q.range,
                }) {
                    b.finish_habitat(job);
                }
                b
            });
            if self.birds_for != Some(view) && s.is_planned() {
                self.birds_for = Some(view);
                let [x, z, w, d] = view;
                life.set_habitat(habitat(
                    Rc::new(street::street_world(world)),
                    ViewRect { x, z, w, d },
                    self.garden.to_vec(),
                    content,
                    &Manifest(assets.clone()),
                    s,
                    self.ground.as_ref().map(|g| &g.layout),
                    q.range,
                    (self.minute / 60.0) % 24.0,
                    // (The house is drawn the pad lower than the birds' game heights.)
                    {
                        let pad = s.pad().unwrap_or(0.0);
                        let (ridge, top) = &self.ridge;
                        let ridge = ridge.chunks(3).flat_map(|p| [p[0], p[1] + pad, p[2]]);
                        (ridge.collect(), top.map(|t| t + pad))
                    },
                ));
                web_sys::console::log_1(
                    &format!(
                        "[client] the birds' habitat: a roof ridge of {} perches",
                        self.ridge.0.len() / 3
                    )
                    .into(),
                );
            }
            // The plants' wind as drawn: a bird on a branch sways with it.
            let clock = renderer.held_wind.unwrap_or(renderer.shown_ms() / 1000.0);
            life.view.wind = [clock, f64::from(lot.wind)];
            life.set_visible(!menus);
            let pad = s.pad().unwrap_or(0.0);
            let eye = camera.eye.map(f64::from);
            life.update(&BirdFrame {
                dt: dt / 1000.0,
                speed: self.speed,
                hour: (self.minute / 60.0) % 24.0,
                camera: [eye[0], eye[1] + pad, eye[2]],
                residents: Vec::new(),
                resident_count: 0,
                visible: Vec::new(),
                seed: Vec::new(),
                seed_count: 0,
                calm: self.reduced_motion,
                // (The viewed house's roof as drawn (whole from the town view, or with the walls up), with a
                // storey above ground in view: `roofShown() && storey >= 0`.)
                roof: (self.whole || self.roof_up) && self.storey_shown.is_some_and(|k| k >= 0.0),
            });
            changed |= life.view.flush(
                lot,
                &renderer.gpu,
                &mut |lot, key| s.model_meshes(lot, &renderer.gpu, key).map(|m| m.0),
                pad as f32,
            );
        }
        changed
    }
}
