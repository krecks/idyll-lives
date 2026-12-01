//! New game's faces (`SimPreview` on step 4's cards and step 5's household): drafts' portraits drawn by R-20's studio
//! into its atlas on the game's device, the painter's `PORTRAITS_IMAGE`, as the game's own faces are
//! (`lot_view/faces.rs`), but keyed by the look itself: the people of a New game are drafts, not residents yet. The
//! studio and its residents' set are made the first time a face is wanted.

use client_base::assets_registry::AssetRegistry;
use client_base::assets_types::{AssetEntry, AssetType};
use client_base::content_index::Content;
use client_base::render_types::Shading;
use client_base::url::Url;
use client_render::assets::sky::SkyFile;
use client_render::frame::{Diag, Frame, Renderer};
use client_render::pipelines::{Layouts, Set};
use client_render::preview::PortraitWork;
use client_render::preview::portraits::{Look, Priority, Ticket, look_key};
use client_render::preview::studio::{Build, Studio};
use client_render::residents::View;
use client_render::sun_shadow::SunShadow;
use client_scene::characters::residents::{CharacterFiles, Characters};
use serde_json::Value;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

struct Fetch;
impl CharacterFiles for Fetch {
    async fn fetch(&mut self, url: &str) -> Option<Vec<u8>> {
        client_web::fetch::fetch_bytes(url).await.ok()
    }
}

/// The manifest at `url` and the packs it names, in order (`lot_view.rs` `manifests`' order).
async fn manifests(url: String) -> Option<Vec<(Url, client_base::assets_types::Manifest)>> {
    let mut stack = vec![url];
    let mut out = Vec::new();
    while let Some(url) = stack.pop() {
        let text = client_web::fetch::fetch_text(&url).await.ok()?;
        let manifest: Value = serde_json::from_str(&text).ok()?;
        let base = Url::parse(&url, None)?;
        let packs: Vec<String> = manifest["packs"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|p| Some(Url::parse(p.as_str()?, Some(&base))?.href()))
            .collect();
        out.push((base, serde_json::from_value(manifest).ok()?));
        stack.extend(packs.into_iter().rev());
    }
    Some(out)
}

#[derive(Default)]
pub struct Faces {
    chars: Rc<RefCell<Option<Characters<View>>>>,
    loading: bool,
    studio: Option<Studio>,
    failed: bool,
    built: Rc<RefCell<Option<Build>>>,
    building: bool,
    pub work: Option<PortraitWork>,
    /// The looks wanted (their key and look) and those being drawn.
    wants: Vec<(String, Look)>,
    pending: HashMap<Ticket, String>,
    /// Faces answered so far (the screens are built again when one comes).
    pub answered: u32,
    /// The Shading setting the faces are drawn in (the shell's; a face's key has it).
    pub shading: Shading,
    /// The sky's reflections and ambient light, read before the residents (as today's portraits wait for it).
    sky: Rc<RefCell<Option<Rc<SkyFile>>>>,
}

impl Faces {
    /// Where `look`'s face is in the atlas once drawn; otherwise it is wanted.
    pub fn uv(&mut self, look: Look) -> Option<[f32; 4]> {
        let key = look_key(&look, self.shading);
        if let Some(uv) = self
            .work
            .as_mut()
            .and_then(|w| w.atlas.get(&key).map(|cell| w.atlas.uv(cell)))
        {
            return Some(uv);
        }
        if !self.failed
            && !self.pending.values().any(|k| *k == key)
            && !self.wants.iter().any(|(k, _)| *k == key)
        {
            self.wants.push((key, look));
        }
        None
    }

    /// Before the frame: the studio made once a face is wanted (its set loaded off the frame), the faces asked, the
    /// studio's rows built off the frame, the job planned. Whether another frame is wanted.
    pub fn tick(
        &mut self,
        renderer: &mut Renderer,
        pipelines: Option<&(Layouts, Set)>,
        assets: &str,
        content: &Rc<Content>,
        wake: &Rc<dyn Fn()>,
    ) -> bool {
        let Some((layouts, set)) = pipelines else {
            return false;
        };
        if self.failed || (self.wants.is_empty() && self.work.is_none()) {
            return false;
        }
        if !self.loading {
            self.loading = true;
            let (into, content, wake, url, sky) = (
                self.chars.clone(),
                content.clone(),
                wake.clone(),
                format!("{assets}/manifest.json"),
                self.sky.clone(),
            );
            wasm_bindgen_futures::spawn_local(async move {
                if let Some(list) = manifests(url).await
                    && let Some((page, _)) = list.first()
                {
                    let query = client_base::assets_build::BuildQuery::new(None, page.clone());
                    let registry = Rc::new(AssetRegistry::from_manifests(&query, &list));
                    if let Some(AssetEntry::Image(e)) =
                        registry.get("environment.sky", AssetType::Image)
                    {
                        match super::super::lot_view::sky(&super::super::lot_view::sky_file(&e.url))
                            .await
                        {
                            Ok(file) => *sky.borrow_mut() = Some(Rc::new(file)),
                            Err(why) => {
                                web_sys::console::warn_1(&format!("[setup] the sky: {why}").into())
                            }
                        }
                    }
                    let mut chars =
                        Characters::new(View::default(), registry, Some(content), false, false);
                    if chars.init(&mut Fetch).await {
                        *into.borrow_mut() = Some(chars);
                    }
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
                        &format!("[setup] the portraits' studio: {why}").into(),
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
        studio.shading = self.shading;
        if let Some(sky) = self.sky.borrow().as_ref() {
            studio.set_sky(&renderer.gpu, sky);
        }
        for (key, look) in std::mem::take(&mut self.wants) {
            let ticket = work.queue.request(&key, &look, Priority::Now, None);
            self.pending.insert(ticket, key);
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

    /// In the frame: the portraits the budgeter gave a slot.
    pub fn draw(&mut self, frame: &mut Frame) {
        if let (Some(work), Some(studio)) = (&mut self.work, &mut self.studio) {
            work.frame(frame, studio);
        }
    }
}
