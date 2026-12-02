//! The residents' faces on the HUD (`SimPreview.svelte`): their portraits drawn by R-20's studio into its atlas on
//! the game's device (a budgeted job before the game's view), the painter's `PORTRAITS_IMAGE`. The studio and its
//! own residents' set are made the first time a screen shows a face; a face is asked for once (again if the atlas
//! let it go), the screens built again when one comes in.

use super::{Assets, bytes};
use client_base::content_index::Content;
use client_base::protocol_build::{SimInfo, SimLook};
use client_base::render_types::Shading;
use client_render::frame::{Diag, Frame, Renderer};
use client_render::pipelines::{Layouts, Set};
use client_render::preview::PortraitWork;
use client_render::preview::portraits::{Look, Priority, Ticket, look_key};
use client_render::preview::studio::{Build, Studio};
use client_render::residents::View;
use client_render::sun_shadow::SunShadow;
use client_scene::characters::residents::{CharacterFiles, Characters};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

struct Fetch;
impl CharacterFiles for Fetch {
    async fn fetch(&mut self, url: &str) -> Option<Vec<u8>> {
        bytes(url).await.ok()
    }
}

/// The faces the HUD shows.
#[derive(Default)]
pub struct Faces {
    /// The studio's residents while their set loads, then the studio and its rows built off the frame.
    chars: Rc<RefCell<Option<Characters<View>>>>,
    loading: bool,
    studio: Option<Studio>,
    failed: bool,
    built: Rc<RefCell<Option<Build>>>,
    building: bool,
    work: Option<PortraitWork>,
    /// Each resident's slot generation and look's key, by id (None: no look of their own to draw); looked over
    /// again when the people's generation moves (`seen`).
    keys: HashMap<i64, (i64, Option<String>)>,
    seen: u64,
    /// The residents a screen showed without their face yet (taken in by `tick`), and the faces being drawn.
    wants: Vec<f64>,
    pending: HashMap<Ticket, String>,
    /// Faces answered so far (the screens are built again when one comes).
    pub answered: u32,
    /// The shading the faces are drawn in (the lot's: `tick`; a face's key has it).
    shading: Shading,
    /// The sky's file once it came (the studio takes it).
    pub sky: Option<Rc<client_render::assets::sky::SkyFile>>,
    /// The faces' keys are the sky's (drawn with its reflections), not those of faces drawn before it came.
    lit: bool,
}

/// A picture's `key` as drawn with the sky's reflections (`lit`) or before the sky came: told apart, so the pictures
/// drawn before it are drawn again once it is in.
pub(super) fn sky_key(key: String, lit: bool) -> String {
    if lit { key } else { key + "|no sky" }
}

fn slot(info: &SimInfo) -> i64 {
    info.generation.unwrap_or(0.0) as i64
}

/// Resident `info`'s look as the studio draws it (None: a look drawn from a seed, not theirs yet: G-06).
fn look_of(info: &SimInfo) -> Option<Look> {
    let SimLook::Look(a) = &info.appearance else {
        return None;
    };
    Some(Look {
        gender: info.gender.clone(),
        appearance: (**a).clone(),
        id: Some(info.id),
    })
}

impl Faces {
    /// Where resident `id`'s face is in the atlas, once drawn; otherwise it is wanted.
    pub fn uv(&mut self, id: f64) -> Option<[f32; 4]> {
        let key = match self.keys.get(&(id as i64)) {
            Some((_, Some(key))) => key,
            Some((_, None)) => return None,
            None => {
                self.wants.push(id);
                return None;
            }
        };
        match self.work.as_mut().and_then(|w| w.atlas.get(key)) {
            Some(cell) => self.work.as_ref().map(|w| w.atlas.uv(cell)),
            None => {
                // (Not drawn yet, or the atlas let it go: asked again unless it is being drawn.)
                self.wants.push(id);
                None
            }
        }
    }

    /// The atlas' view (the painter's `PORTRAITS_IMAGE`), once made.
    pub fn atlas(&self) -> Option<&client_render::device::wgpu::TextureView> {
        self.work.as_ref().map(|w| &w.atlas.view)
    }

    /// Before the renderer's frame: the studio made (its residents' set loaded off the frame) once a face is
    /// wanted, the faces asked, the studio's rows built off the frame, the job planned. Whether another frame is
    /// wanted.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn tick(
        &mut self,
        renderer: &mut Renderer,
        pipelines: Option<&(Layouts, Set)>,
        assets: Option<&Rc<Assets>>,
        content: Option<&Rc<Content>>,
        (roster, people): (&[SimInfo], u64),
        shading: Shading,
        wake: &Rc<dyn Fn()>,
    ) -> bool {
        // (A slot someone new took, or someone gone: their face is looked up again.)
        if people != self.seen {
            self.seen = people;
            self.keys.retain(|id, (generation, _)| {
                roster
                    .iter()
                    .any(|s| s.id as i64 == *id && slot(s) == *generation)
            });
        }
        let (Some((layouts, set)), Some(assets), Some(content)) = (pipelines, assets, content)
        else {
            return false;
        };
        if self.failed {
            // (No studio: initials for good.)
            self.wants.clear();
            return false;
        }
        if self.wants.is_empty() && self.work.is_none() {
            return false;
        }
        if !self.loading {
            self.loading = true;
            let manifests: Vec<_> = assets
                .manifests
                .iter()
                .filter_map(|(url, m)| {
                    Some((
                        client_base::url::Url::parse(url, None)?,
                        serde_json::from_value(m.clone()).ok()?,
                    ))
                })
                .collect();
            let Some((page, _)) = manifests.first() else {
                self.failed = true;
                return false;
            };
            let registry = Rc::new(client_base::assets_registry::AssetRegistry::from_manifests(
                &client_base::assets_build::BuildQuery::new(None, page.clone()),
                &manifests,
            ));
            let (into, content, wake) = (self.chars.clone(), content.clone(), wake.clone());
            wasm_bindgen_futures::spawn_local(async move {
                let mut chars =
                    Characters::new(View::default(), registry, Some(content), false, false);
                if chars.init(&mut Fetch).await {
                    *into.borrow_mut() = Some(chars);
                }
                wake();
            });
        }
        let gpu = &renderer.gpu;
        if self.studio.is_none() {
            let Some(chars) = self.chars.borrow_mut().take() else {
                return true;
            };
            let sun = SunShadow::new(
                gpu,
                &mut renderer.budget,
                &renderer.quality.settings,
                Diag::from_names(["noshadows"]),
            );
            match Studio::new(gpu, layouts, set, sun, chars, content) {
                Ok(studio) => self.studio = Some(studio),
                Err(why) => {
                    web_sys::console::warn_1(
                        &format!("[client] the portraits' studio: {why}").into(),
                    );
                    self.failed = true;
                    return false;
                }
            }
            self.work = Some(PortraitWork::new(gpu, &mut renderer.budget));
        }
        let (Some(studio), Some(work)) = (&mut self.studio, &mut self.work) else {
            return false;
        };
        // (Another shading, or the sky come: every face is asked again under its new key, the sky's reflections in.)
        if shading != self.shading || self.sky.is_some() != self.lit {
            self.shading = shading;
            self.lit = self.sky.is_some();
            self.keys.clear();
        }
        let lit = self.lit;
        studio.shading = shading;
        if let Some(sky) = &self.sky {
            studio.set_sky(&renderer.gpu, sky);
        }
        let mut wants = std::mem::take(&mut self.wants);
        wants.sort_by(f64::total_cmp);
        wants.dedup();
        for id in wants {
            let Some(info) = roster.iter().find(|s| s.id == id) else {
                continue;
            };
            let key = self
                .keys
                .entry(id as i64)
                .or_insert_with(|| {
                    (
                        slot(info),
                        look_of(info).map(|l| sky_key(look_key(&l, shading), lit)),
                    )
                })
                .1
                .clone();
            if let (Some(key), Some(look)) = (key, look_of(info))
                && !self.pending.values().any(|k| *k == key)
            {
                let ticket = work.queue.request(&key, &look, Priority::Now, None);
                self.pending.insert(ticket, key);
            }
        }
        if let Some(b) = self.built.borrow_mut().take() {
            studio.built(b);
            self.building = false;
        }
        if !self.building
            && let Some(b) = studio.want_build()
        {
            self.building = true;
            let (into, wake) = (self.built.clone(), wake.clone());
            wasm_bindgen_futures::spawn_local(async move {
                *into.borrow_mut() = Some(b.run(&mut Fetch).await);
                wake();
            });
        }
        work.plan(&mut renderer.budget);
        for (ticket, _) in work.queue.answers() {
            self.pending.remove(&ticket);
            self.answered += 1;
        }
        work.queue.busy() || self.building
    }

    /// In the frame, before the game's view: the portraits the budgeter gave a slot.
    pub(super) fn draw(&mut self, frame: &mut Frame) {
        if let (Some(work), Some(studio)) = (&mut self.work, &mut self.studio) {
            work.frame(frame, studio);
        }
    }
}
