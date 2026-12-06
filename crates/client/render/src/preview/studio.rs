//! The preview studio (`render/preview/studio.ts`): a lot of its own on the game's device (no second device, no
//! canvas of its own) running the game's own residents (`Characters` on the renderer's `View`: the same meshes,
//! clips and face rig as in play, the same skin pass and surfaces) under studio lights, drawn into a texture over a
//! transparent clear.
//!
//! Residents are driven like in the game, by a snapshot: a synthetic one in which everyone stands idle, plus stage
//! directions (gestures, expressions, eye contact). Row 0 is the household creator's stage; rows 1.. hold a batch
//! of portraits, standing far off to the side.
//!
//! Building rows is the characters' own async `build` (its files fetched): `want_build` takes the residents out
//! for it, the owner runs `build` and gives them back with `built`. Meanwhile the studio is not `ready`.

use super::portraits::{Row, Stand};
use crate::assets::sky::SkyFile;
use crate::device::Gpu;
use crate::frame::{Diag, Frame};
use crate::lot::{Camera, Light, Lot, Scene, Surface};
use crate::pipelines::{Layouts, Set};
use crate::residents::{self, Residents, View};
use crate::sun_shadow::SunShadow;
use crate::units::{StudioLight, StudioLights};
use client_base::content_index::Content;
use client_base::protocol_build::{SimInfo, SimLook};
use client_base::render_types::{Shading, WallMode};
use client_base::snapshot_layout::{HeaderLayout, SimField, SnapshotLayout, sim_fields};
use client_scene::characters::expressions::StageDirection;
use client_scene::characters::residents::{CharacterFiles, Characters, Keep, ResidentFrame, World};
use client_scene::characters::rig::MAX_CHARACTERS;
use client_scene::environment::{Lighting, RGB, XYZ};
use std::rc::Rc;

/// The synthetic snapshot's fields (`studio.ts` `FIELDS`).
const FIELDS: [SimField; 16] = [
    SimField::Id,
    SimField::X,
    SimField::Z,
    SimField::Yaw,
    SimField::Pose,
    SimField::Moving,
    SimField::Social,
    SimField::Outcome,
    SimField::Partner,
    SimField::Anim,
    SimField::Emotion,
    SimField::Role,
    SimField::Away,
    SimField::Object,
    SimField::Action,
    SimField::Mood,
];
const HEADER_LEN: usize = 6;

/// The studio's other lights (`studio.ts` `lights`): a cool fill from the right without highlights, two rims from
/// behind; and its contrast after the tone mapping (`CONTRAST`).
pub fn studio_lights() -> StudioLights {
    let light = |way, strength, colour, highlights| StudioLight {
        way,
        strength,
        colour,
        highlights,
    };
    StudioLights {
        lights: vec![
            light([0.78, -0.2, -0.6], 0.95, [0.84, 0.9, 1.0], false),
            light([0.45, -0.4, 0.8], 2.8, [1.0, 0.96, 0.92], true),
            light([-0.6, -0.3, 0.75], 1.5, [0.86, 0.92, 1.0], true),
        ],
        contrast: 1.08,
    }
}

/// The studio's light (`studio.ts` `lights`, in the dev pages' units as `page_lighting`): the warm key from the upper
/// left of the view, the sky's fill, the sky's reflections at 0.7, exposure 1.15 (the other lights: `studio_lights`).
pub fn studio_lighting() -> Lighting {
    let rgb = |r, g, b| RGB { r, g, b };
    let d: [f64; 3] = [-0.5, -0.58, -0.64];
    let n = d.iter().map(|v| v * v).sum::<f64>().sqrt();
    Lighting {
        sun_direction: XYZ {
            x: d[0] / n,
            y: d[1] / n,
            z: d[2] / n,
        },
        sun_intensity: 2.9,
        sun_color: rgb(1.0, 0.95, 0.88),
        sky_intensity: 0.35,
        sky_color: rgb(0.95, 0.97, 1.0),
        ground_color: rgb(0.45, 0.4, 0.38),
        env_intensity: 0.7,
        exposure: 1.15,
        night: 0.0,
        sun_up: 1.0,
        lamps: 0.0,
        ..Lighting::default()
    }
}

/// The residents out for a build (`Studio::want_build`), and what they are built into.
pub struct Build {
    pub chars: Characters<View>,
    pub sims: Vec<SimInfo>,
    /// The rows drawn with the close-up body, and each row's outfit id.
    pub close_up: Vec<f64>,
    pub outfit_ids: Vec<(f64, f64)>,
    key: String,
}

impl Build {
    /// The rows built (`Characters::build`, the rows that stay keeping their state).
    pub async fn run(mut self, files: &mut impl CharacterFiles) -> Build {
        let world = World {
            sims: &self.sims,
            close_up: &self.close_up,
            outfit_ids: &self.outfit_ids,
            ..World::default()
        };
        self.chars.build(files, world, Keep::Rows).await;
        self
    }
}

pub struct Studio {
    pub lot: Lot,
    coverage: super::coverage::Coverage,
    chars: Option<Characters<View>>,
    pub rows: Vec<Option<Row>>,
    directions: Vec<Option<Rc<StageDirection>>>,
    layout: SnapshotLayout,
    snap: Vec<f32>,
    shadows: Vec<f32>,
    built_key: String,
    pub shading: Shading,
    /// The sky the lot has (`set_sky`).
    sky: Option<Rc<SkyFile>>,
    /// The camera the residents see (`Studio.viewer`: the creator stage's, `CreatorStage::viewer`), their idle eyes
    /// on it; None for the portraits, whose directions say where to look.
    pub viewer: Option<[f32; 5]>,
}

impl Studio {
    /// The studio on `gpu` with the session's `set`, its sun's map `sun` (kept by the owner between studios: its
    /// budget jobs are made once), and `chars` with their set loaded (`Characters::init`). `content`: the
    /// snapshot's actions.
    pub fn new(
        gpu: &Gpu,
        layouts: &Layouts,
        set: &Set,
        sun: SunShadow,
        chars: Characters<View>,
        content: &Content,
    ) -> Result<Studio, String> {
        let mut scene = Scene::default();
        let plain = scene.surface(Surface::plain(0.8, 0.0));
        // (The portrait rows stand from x 40 m to 136 m.)
        let mut lot = Lot::new(gpu, layouts, set, &scene, &[], [70.0, 1.0, 0.0], 80.0, sun)?;
        lot.stage = Some(studio_lighting());
        lot.studio = Some(studio_lights());
        lot.clear = Some([0.0; 3]);
        lot.keep_depth = true;
        lot.residents = Some(Residents::new(gpu, set, &mut lot.core, plain));
        let layout = layout(content);
        let cap = layout.capacity as usize;
        Ok(Studio {
            coverage: super::coverage::Coverage::new(gpu, set.key.samples),
            lot,
            chars: Some(chars),
            rows: Vec::new(),
            directions: Vec::new(),
            layout,
            snap: vec![0.0; cap],
            shadows: vec![0.0; MAX_CHARACTERS * 16],
            built_key: String::new(),
            shading: Shading::Soft,
            sky: None,
            viewer: None,
        })
    }

    /// The sky's reflections and ambient light (`environment.sky`, as today's `loadEnvironment`; until it comes: the
    /// lit core's harmonics and no reflections).
    pub fn set_sky(&mut self, gpu: &Gpu, sky: &Rc<SkyFile>) {
        if !self.sky.as_ref().is_some_and(|s| Rc::ptr_eq(s, sky)) {
            self.lot.set_sky(gpu, sky);
            self.sky = Some(sky.clone());
        }
    }

    /// The residents (not while they are out for a build).
    pub fn characters(&self) -> Option<&Characters<View>> {
        self.chars.as_ref()
    }

    fn structure_key(&self) -> String {
        let key: Vec<_> = self
            .rows
            .iter()
            .map(|r| {
                r.as_ref().map(|r| {
                    (
                        &r.look.gender,
                        serde_json::to_string(&r.look.appearance).unwrap_or_default(),
                        r.look.id,
                        r.close_up,
                    )
                })
            })
            .collect();
        format!("{key:?}")
    }

    /// The residents out for a build of the rows as they are now, if they changed and are not out already.
    pub fn want_build(&mut self) -> Option<Build> {
        let key = self.structure_key();
        if key == self.built_key {
            return None;
        }
        let chars = self.chars.take()?;
        let mut b = Build {
            chars,
            sims: Vec::new(),
            close_up: Vec::new(),
            outfit_ids: Vec::new(),
            key,
        };
        for (i, row) in self.rows.iter().enumerate() {
            let Some(r) = row else { continue };
            let id = i as f64;
            b.sims.push(SimInfo {
                id,
                name: String::new(),
                household: 0.0,
                gender: r.look.gender.clone(),
                attracted_to: Vec::new(),
                appearance: SimLook::Look(Box::new(r.look.appearance.clone())),
                traits: Vec::new(),
                perks: Vec::new(),
                gone: None,
                generation: None,
                stage: None,
                outfit: None,
            });
            if r.close_up {
                b.close_up.push(id);
            }
            b.outfit_ids.push((id, r.look.id.unwrap_or(0.0)));
        }
        Some(b)
    }

    /// The residents back from their build.
    pub fn built(&mut self, b: Build) {
        self.built_key = b.key;
        self.chars = Some(b.chars);
    }

    /// Every row posed for this frame (the game's code path) and brought to the studio's lot. Whether anything
    /// drawn changed.
    pub fn pose(&mut self, gpu: &Gpu, now: f64) -> bool {
        let Some(chars) = &mut self.chars else {
            return false;
        };
        let (h, k) = (&self.layout.header, &self.layout.sim);
        let s = &mut self.snap;
        s[h.speed as usize] = 1.0;
        s[h.sim_count as usize] = self.rows.len() as f32;
        for (i, row) in self.rows.iter().enumerate() {
            let o = HEADER_LEN + i * FIELDS.len();
            let mut put = |f: f64, v: f64| s[o + f as usize] = v as f32;
            put(k.id, i as f64);
            put(k.x, row.as_ref().map_or(0.0, |r| r.x));
            put(k.z, row.as_ref().map_or(0.0, |r| r.z));
            put(k.yaw, row.as_ref().map_or(0.0, |r| r.yaw));
            for f in [k.pose, k.moving, k.social, k.outcome, k.anim, k.role] {
                put(f, 0.0);
            }
            for f in [k.partner, k.object, k.action] {
                put(f, -1.0);
            }
            put(k.emotion, row.as_ref().map_or(0.0, |r| r.emotion));
            put(k.away, if row.is_some() { 0.0 } else { 1.0 });
            put(
                k.mood.expect("a field"),
                row.as_ref().map_or(0.8, |r| r.mood),
            );
        }
        chars.directions.clone_from(&self.directions);
        chars.directions.resize(self.rows.len(), None);
        chars.view_mut().camera = self.viewer;
        chars.set_clock_ms(now);
        let frame = ResidentFrame {
            prev: &self.snap,
            curr: &self.snap,
            alpha: 0.0,
            steps: 1.0,
            layout: &self.layout,
            now,
        };
        chars.update(
            &frame,
            &|_, _, _| true,
            &mut self.shadows,
            f64::INFINITY,
            None,
        );
        residents::sync(&mut self.lot, gpu, chars, &self.shadows, self.rows.len())
    }

    /// The studio seen from `camera` into `into` (`size` its pixels), over transparent black (premultiplied).
    pub fn draw(
        &mut self,
        frame: &mut Frame,
        into: &wgpu::TextureView,
        camera: &Camera,
        size: (u32, u32),
    ) {
        let light = Light {
            minute: 12.0 * 60.0,
            shading: self.shading,
            diag: Diag::from_names(["noshadows"]),
            fog: None,
            walls: WallMode::Up,
            page: true,
        };
        self.lot.draw_into(frame, into, camera, &light, size, |_| 0);
    }

    /// The picture `draw` just made in `into` given its coverage as alpha.
    pub fn cover(&self, frame: &mut Frame, into: &wgpu::TextureView) {
        self.cover_with(frame, into, &[]);
    }

    /// `cover`, with `shades` on the floor under what was drawn (the creator stage's).
    pub fn cover_with(
        &self,
        frame: &mut Frame,
        into: &wgpu::TextureView,
        shades: &[super::coverage::Shade],
    ) {
        if let Some((depth, _)) = self.lot.depth() {
            self.coverage
                .draw(frame.gpu, &mut frame.encoder, depth, into, shades);
        }
    }

    /// The studio gives way (released): its sun's map back for the next.
    pub fn into_sun(self) -> SunShadow {
        self.lot.into_parts().0
    }
}

impl Stand for Studio {
    fn set_rows(&mut self, rows: Vec<(usize, Option<Row>)>) {
        for (i, row) in rows {
            if i >= self.rows.len() {
                if row.is_none() {
                    continue;
                }
                self.rows.resize(i + 1, None);
            }
            self.rows[i] = row;
        }
        while self.rows.last().is_some_and(Option::is_none) {
            self.rows.pop();
        }
    }

    fn head_top(&self, row: usize) -> Option<f64> {
        let c = self.chars.as_ref()?;
        (c.visible.get(row) == Some(&1)).then(|| f64::from(c.heads[row * 3 + 1]))
    }

    fn direct(&mut self, row: usize, dir: Option<Rc<StageDirection>>) {
        if row >= self.directions.len() {
            self.directions.resize(row + 1, None);
        }
        self.directions[row] = dir;
    }

    fn ready(&self) -> bool {
        self.chars.is_some() && self.built_key == self.structure_key()
    }
}

/// The studio's snapshot layout: `FIELDS` a row, the header's six.
fn layout(content: &Content) -> SnapshotLayout {
    SnapshotLayout {
        capacity: (HEADER_LEN + FIELDS.len() * MAX_CHARACTERS) as f64,
        header_len: HEADER_LEN as f64,
        sim_stride: FIELDS.len() as f64,
        max_sims: MAX_CHARACTERS as f64,
        ticks_per_second: 60.0,
        ticks_per_minute: 75.0,
        drive_scale: 4.0,
        header: HeaderLayout {
            tick: 0.0,
            day: 1.0,
            minute: 2.0,
            speed: 3.0,
            sim_count: 4.0,
            structure_version: 5.0,
            ..HeaderLayout::default()
        },
        sim: sim_fields(&FIELDS),
        actions: content.animations.clone(),
        ..SnapshotLayout::default()
    }
}
