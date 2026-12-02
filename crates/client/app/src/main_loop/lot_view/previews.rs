//! The previews in the client (R-20): the studio's residents loaded and built off the frame, the portraits', the
//! catalog pictures' and the save picture's jobs drawn in the game's frames before the game's view
//! (`client_render::preview`). Until the screens that ask for them come (U-04, U-07, G-10), a bench build asks
//! through the URL and reports in the page's title (`previews`):
//!
//! - `?previews=<n>`: n portraits of varied looks, asked at once; the time until the last is in, the job's most
//!   thread time a frame, the longest step between two frames meanwhile;
//! - `&items=<model,…>`: catalog pictures of those models;
//! - `&thumb=<w>x<h>`: a save picture of the game's view, encoded as today's (JPEG at 0.8), its bytes;
//! - `&show=portraits|items|thumb`: the atlas (or the picture) shown over the game's view, for a screenshot.

use super::{Assets, bytes, maps, template};
use client_base::content_index::Content;
use client_base::render_types::Shading;
use client_render::device::wgpu;
use client_render::frame::{Diag, Frame, Renderer};
use client_render::lot::{Camera, Light, Lot, Scene};
use client_render::pipelines::{Layouts, Set};
use client_render::preview::PortraitWork;
use client_render::preview::items::{ItemStudio, ItemWork, thumb_key};
use client_render::preview::portraits::{Look, Priority, look_key};
use client_render::preview::studio::{Build, Studio};
use client_render::preview::thumbnail::Thumbnails;
use client_render::residents::View;
use client_render::sun_shadow::SunShadow;
use client_scene::characters::residents::{CharacterFiles, Characters};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::rc::Rc;

struct Fetch;
impl CharacterFiles for Fetch {
    async fn fetch(&mut self, url: &str) -> Option<Vec<u8>> {
        bytes(url).await.ok()
    }
}

/// A model built for its picture, off the frame: its key, scene, template, maps and footprint.
type Loaded = (
    String,
    Scene,
    Option<usize>,
    Vec<(String, Rc<client_render::assets::ktx2::Ktx2>)>,
    [f64; 2],
);

/// What the URL asks for (a bench build).
#[derive(Default)]
struct Ask {
    /// The window (ms from the first ask) the steps between frames are measured over.
    window: f64,
    /// The asks wait this long (ms) after the first frame.
    delay: f64,
    portraits: usize,
    items: Vec<String>,
    thumb: Option<(u32, u32)>,
    show: Option<String>,
    /// The previews dev page (`?dev=previews`, D-03): its flags, and once asked its looks and things (model, footprint).
    #[cfg(feature = "dev")]
    page: Option<crate::dev::previews::Spec>,
    looks: Vec<Look>,
    things: Vec<(String, [f64; 2])>,
}

pub struct Previews {
    ask: Ask,
    /// The studio's residents while their set loads, then the studio.
    chars: Rc<RefCell<Option<Characters<View>>>>,
    loading: bool,
    studio: Option<Studio>,
    built: Rc<RefCell<Option<Build>>>,
    building: bool,
    portraits: Option<PortraitWork>,
    items: Option<(ItemWork, ItemStudio)>,
    loaded: Rc<RefCell<Option<Loaded>>>,
    item_out: bool,
    thumbs: Option<Thumbnails>,
    /// The save picture: its JPEG's length and the ms from asking to encoded.
    jpeg: Rc<RefCell<Option<(usize, f64)>>>,
    thumb_asked: Option<f64>,
    /// The bench's run: asked at, answered, the last answer's time, the longest step between frames meanwhile.
    first: Option<f64>,
    asked_at: Option<f64>,
    answered: usize,
    items_answered: usize,
    done_at: Option<f64>,
    items_done_at: Option<f64>,
    last_frame: Option<f64>,
    longest_step: f64,
    /// Steps between frames over 25 and over 50 ms in the window.
    slow_steps: [u32; 2],
    /// The thread's time (ms) the studio took to make, and the longest build of its rows (a task of its own).
    studio_ms: f64,
    build_ms: Rc<RefCell<f64>>,
    jpeg_ms: Option<f64>,
    show: Option<Show>,
    /// The canvas' size (pixels), as last drawn.
    size: (u32, u32),
    /// The studio's residents' assets (the previews page's looks read its palettes).
    registry: Option<Rc<client_base::assets_registry::AssetRegistry>>,
    /// The previews page's creator stage (`stage=`), when its row is set: the stage, whether it draws this frame,
    /// when it first drew.
    stage: Option<(
        client_render::preview::stage::CreatorStage,
        bool,
        Option<f64>,
    )>,
    /// The shading the pictures are drawn in (the page's: `?look=`, else the setting, as `shadingFromSettings`).
    shading: Shading,
    /// The sky's file once it came (the studios take it).
    pub sky: Option<Rc<client_render::assets::sky::SkyFile>>,
}

/// Whether the URL asks for previews (a bench build).
fn ask(url: &str) -> Option<Ask> {
    let param = |k| {
        super::param(url, k)
            .map(|v| js_sys::decode_uri_component(v).map_or(v.to_string(), String::from))
    };
    let portraits = param("previews")?.parse().unwrap_or(0);
    let window = param("window")
        .and_then(|w| w.parse().ok())
        .unwrap_or(4000.0);
    let delay = param("delay").and_then(|w| w.parse().ok()).unwrap_or(0.0);
    let items = param("items")
        .filter(|m| !m.is_empty())
        .map_or(Vec::new(), |m| {
            m.split(',').map(|k| format!("model.{k}")).collect()
        });
    let thumb = param("thumb").and_then(|t| {
        let (w, h) = t.split_once('x')?;
        Some((w.parse().ok()?, h.parse().ok()?))
    });
    Some(Ask {
        window,
        delay,
        portraits,
        items,
        thumb,
        show: param("show"),
        ..Ask::default()
    })
}

/// The previews dev page's asks (`?dev=previews`): its portraits and pictures, laid out as the TS page (`show`).
#[cfg(feature = "dev")]
fn page_ask(url: &str) -> Option<Ask> {
    let Some(Ok(crate::dev::Page::Previews(spec))) = crate::dev::Page::of(url) else {
        return None;
    };
    Some(Ask {
        window: 4000.0,
        show: Some("page".into()),
        page: Some(*spec),
        ..Ask::default()
    })
}

/// Look `i` of a varied town (the same as `client_render`'s test's).
fn look(i: usize) -> Look {
    const HAIR: [&str; 8] = [
        "short", "long", "bob", "afro", "crop", "ponytail", "tousled", "braid",
    ];
    const TOPS: [&str; 6] = [
        "top.tee",
        "top.jacket",
        "top.polo",
        "top.shirt",
        "top.blouse",
        "top.vneck",
    ];
    const BOTTOMS: [&str; 3] = ["bottom.trousers", "bottom.skirt", "bottom.shorts"];
    const SHOES: [&str; 3] = ["shoes.sneakers", "shoes.boots", "shoes.trainers"];
    const SKINS: [&str; 6] = [
        "#F1C6A8", "#E0AC8A", "#C08A64", "#9C6B4A", "#7A4E33", "#5A3825",
    ];
    const HAIRS: [&str; 5] = ["#2B2320", "#6B4A2E", "#B08850", "#D8C090", "#8A2E1E"];
    let a = json!({
        "body": format!("#{:06X}", (i * 0x2F4A7B) & 0xFFFFFF),
        "skin": SKINS[i % SKINS.len()],
        "hair": HAIRS[(i / 2) % HAIRS.len()],
        "hairStyle": HAIR[(i / 3) % HAIR.len()],
        "height": 0.92 + (i % 5) as f64 * 0.04,
        "top": TOPS[i % TOPS.len()],
        "bottom": BOTTOMS[(i / 6) % BOTTOMS.len()],
        "shoes": SHOES[(i / 2) % SHOES.len()],
        "face": { "jaw": ((i % 7) as f64 - 3.0) / 3.0 },
    });
    Look {
        gender: if i.is_multiple_of(2) {
            "female"
        } else {
            "male"
        }
        .into(),
        appearance: serde_json::from_value(a).expect("a look"),
        id: Some(i as f64),
    }
}

impl Previews {
    /// The previews the URL asks for (a bench build), or None.
    pub fn asked(url: &str, shading: Shading) -> Option<Previews> {
        #[cfg(feature = "dev")]
        let ask = ask(url).or_else(|| page_ask(url))?;
        #[cfg(not(feature = "dev"))]
        let ask = ask(url)?;
        Some(Previews {
            ask,
            chars: Rc::default(),
            loading: false,
            studio: None,
            built: Rc::default(),
            building: false,
            portraits: None,
            items: None,
            loaded: Rc::default(),
            item_out: false,
            thumbs: None,
            jpeg: Rc::default(),
            thumb_asked: None,
            first: None,
            asked_at: None,
            answered: 0,
            items_answered: 0,
            done_at: None,
            items_done_at: None,
            last_frame: None,
            longest_step: 0.0,
            slow_steps: [0; 2],
            studio_ms: 0.0,
            build_ms: Rc::default(),
            jpeg_ms: None,
            show: None,
            size: (0, 0),
            stage: None,
            registry: None,
            shading,
            sky: None,
        })
    }

    /// Before the renderer's frame at `now`: the studio's residents loaded (once), its rows built, the jobs
    /// planned, the next model built off the frame, the answers taken.
    pub fn tick(
        &mut self,
        now: f64,
        renderer: &mut Renderer,
        pipelines: Option<&(Layouts, Set)>,
        assets: Option<&Rc<Assets>>,
        content: Option<&Rc<Content>>,
        wake: &Rc<dyn Fn()>,
    ) {
        let (Some((layouts, set)), Some(assets), Some(content)) = (pipelines, assets, content)
        else {
            return;
        };
        self.size = renderer.gpu.size();
        let mut more = false;
        let gpu = &renderer.gpu;
        if let (Some(last), Some(at)) = (self.last_frame, self.asked_at)
            && now - at <= self.ask.window
        {
            let step = now - last;
            self.longest_step = self.longest_step.max(step);
            self.slow_steps[0] += u32::from(step > 25.0);
            self.slow_steps[1] += u32::from(step > 50.0);
        }
        self.last_frame = Some(now);
        // The studio's residents: their set loaded once, off the frame.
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
            if let Some((page, _)) = manifests.first() {
                let registry =
                    Rc::new(client_base::assets_registry::AssetRegistry::from_manifests(
                        &client_base::assets_build::BuildQuery::new(None, page.clone()),
                        &manifests,
                    ));
                self.registry = Some(registry.clone());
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
        }
        let noshadows = Diag::from_names(["noshadows"]);
        if self.studio.is_none()
            && let Some(chars) = self.chars.borrow_mut().take()
        {
            let t0 = client_web::worker::now();
            let sun = SunShadow::new(
                gpu,
                &mut renderer.budget,
                &renderer.quality.settings,
                noshadows,
            );
            match Studio::new(gpu, layouts, set, sun, chars, content) {
                Ok(mut studio) => {
                    studio.shading = self.shading;
                    self.studio = Some(studio);
                }
                Err(why) => web_sys::console::warn_1(&format!("[client] the studio: {why}").into()),
            }
            self.portraits = Some(PortraitWork::new(gpu, &mut renderer.budget));
            let sun = SunShadow::new(
                gpu,
                &mut renderer.budget,
                &renderer.quality.settings,
                noshadows,
            );
            let mut items = ItemStudio::new(gpu, set, sun);
            items.shading = self.shading;
            self.items = Some((ItemWork::new(gpu, &mut renderer.budget), items));
            self.thumbs = Some(Thumbnails::new(&mut renderer.budget));
            self.studio_ms = client_web::worker::now() - t0;
        }
        if let Some(sky) = &self.sky {
            if let Some(s) = &mut self.studio {
                s.set_sky(&renderer.gpu, sky);
            }
            if let Some((_, items)) = &mut self.items {
                items.set_sky(&renderer.gpu, sky);
            }
        }
        // The asks, `delay` ms after the first frame (the scene settled).
        let first = *self.first.get_or_insert(now);
        if self.asked_at.is_none()
            && now - first >= self.ask.delay
            && let Some(work) = &mut self.portraits
        {
            self.asked_at = Some(now);
            #[cfg(feature = "dev")]
            if let (Some(spec), Some(registry)) = (
                self.ask.page.as_ref().filter(|p| p.stage.is_none()),
                &self.registry,
            ) {
                // The TS page's: looks from fixed seeds, the shop's things in id order with a model.
                let palettes = client_worldgen::household::Palettes::of(registry);
                self.ask.looks = (crate::dev::previews::Spec::looks().into_iter())
                    .map(|(gender, seed)| Look {
                        gender: gender.into(),
                        appearance: client_worldgen::household::look_from_seed(
                            &palettes,
                            gender,
                            seed,
                            &[],
                        ),
                        id: None,
                    })
                    .collect();
                let mut things: Vec<_> = (content.shop.iter())
                    .filter(|o| assets.entries.contains_key(&o.model))
                    .filter(|o| spec.ids.as_ref().is_none_or(|ids| ids.contains(&o.id)))
                    .collect();
                things.sort_by(|a, b| a.id.cmp(&b.id));
                things.truncate(spec.ids.as_ref().map_or(spec.count, Vec::len));
                self.ask.things = things
                    .iter()
                    .map(|o| {
                        (
                            o.model.clone(),
                            o.footprint.map_or([1.0, 1.0], |(w, d)| [w, d]),
                        )
                    })
                    .collect();
                self.ask.portraits = self.ask.looks.len();
                self.ask.items = self.ask.things.iter().map(|t| t.0.clone()).collect();
            }
            #[cfg(feature = "dev")]
            if self.ask.page.as_ref().is_some_and(|p| p.stage.is_some()) {
                // (The stage page asks no picture: `answered` says the stage has had its time.)
                self.ask.portraits = 1;
            }
            // (The page's own looks, or the bench's varied ones.)
            let looks: Vec<Look> = if self.ask.show.as_deref() == Some("page") {
                self.ask.looks.clone()
            } else {
                (0..self.ask.portraits).map(look).collect()
            };
            for l in looks {
                work.queue
                    .request(&look_key(&l, self.shading), &l, Priority::Now, None);
            }
            let (items, _) = self.items.as_mut().expect("made");
            for (i, m) in self.ask.items.iter().enumerate() {
                let footprint = self.ask.things.get(i).map_or([1.0, 1.0], |t| t.1);
                items.queue.request(
                    &thumb_key(m, self.shading),
                    m,
                    footprint,
                    Priority::Now,
                    None,
                );
            }
            if let (Some((w, h)), Some(t)) = (self.ask.thumb, &mut self.thumbs) {
                t.request(&mut renderer.budget, w, h, now);
                self.thumb_asked = Some(now);
            }
        }
        let Some(studio) = &mut self.studio else {
            return;
        };
        // Its rows built off the frame.
        if let Some(b) = self.built.borrow_mut().take() {
            studio.built(b);
            self.building = false;
        }
        if !self.building
            && let Some(b) = studio.want_build()
        {
            self.building = true;
            let (into, wake, most) = (self.built.clone(), wake.clone(), self.build_ms.clone());
            wasm_bindgen_futures::spawn_local(async move {
                let t0 = client_web::worker::now();
                let b = b.run(&mut Fetch).await;
                let ms = client_web::worker::now() - t0;
                most.replace_with(|m| m.max(ms));
                *into.borrow_mut() = Some(b);
                wake();
            });
        }
        #[cfg(feature = "dev")]
        if let (Some(spec), Some(registry)) = (
            self.ask.page.as_ref().filter(|p| p.stage.is_some()),
            self.registry.as_ref(),
        ) {
            use client_render::preview::portraits::{Row, Stand};
            use client_render::preview::stage::CreatorStage;
            let (stage, draws, first) = self.stage.get_or_insert_with(|| {
                let gender = spec.stage.unwrap_or("male");
                let palettes = client_worldgen::household::Palettes::of(registry);
                let mut appearance =
                    client_worldgen::household::look_from_seed(&palettes, gender, 7919.0, &[]);
                if spec.bald {
                    appearance.hair_style = client_base::household_types::HairStyle::None;
                }
                let look = Look {
                    gender: gender.into(),
                    appearance,
                    id: None,
                };
                studio.set_rows(vec![(
                    CreatorStage::ROW,
                    Some(Row {
                        close_up: spec.close_up,
                        ..Row::standing(look, 0.0)
                    }),
                )]);
                let mut stage = CreatorStage::default();
                stage.resize(f64::from(self.size.0), f64::from(self.size.1), 1.0);
                stage.zoom_to(spec.zoom);
                (stage, false, None)
            });
            let (yaw, d) = stage.direct(now, studio.head_top(CreatorStage::ROW));
            studio.viewer = Some(stage.viewer());
            if let Some(Some(r)) = studio.rows.get_mut(CreatorStage::ROW) {
                r.yaw = yaw;
            }
            *draws = d;
            let since = first.map_or(0.0, |f| now - f);
            if d && first.is_none() && studio.head_top(CreatorStage::ROW).is_some() {
                *first = Some(now);
            }
            // (The page is ready once the framing has had the TS page's four seconds.)
            if first.is_some() && since >= crate::dev::previews::STAGE_WAIT && self.answered == 0 {
                self.answered = 1;
            }
            more |= self.answered == 0;
        }
        if let Some(work) = &mut self.portraits {
            work.plan(&mut renderer.budget);
            self.answered += work.queue.answers().len();
            if self.asked_at.is_some()
                && self.answered >= self.ask.portraits
                && self.done_at.is_none()
            {
                self.done_at = Some(now);
            }
        }
        if let Some((work, item_studio)) = &mut self.items {
            if let Some((key, scene, t, maps, footprint)) = self.loaded.borrow_mut().take() {
                let ok = item_studio
                    .load(gpu, layouts, set, scene, t, &maps, footprint)
                    .inspect_err(|why| {
                        web_sys::console::warn_1(&format!("[client] {key}: {why}").into())
                    })
                    .is_ok();
                work.loaded(&key, ok);
                self.item_out = false;
            }
            if !self.item_out
                && let Some(w) = work.queue.take_next()
            {
                self.item_out = true;
                let (into, wake, assets) = (self.loaded.clone(), wake.clone(), assets.clone());
                wasm_bindgen_futures::spawn_local(async move {
                    let mut scene = Scene::default();
                    let t = template(&mut scene, &assets, &w.model).await;
                    let maps = maps(&scene, &assets, None).await;
                    *into.borrow_mut() = Some((w.key, scene, t, maps, w.footprint));
                    wake();
                });
            }
            work.plan(&mut renderer.budget);
            self.items_answered += work.queue.answers().len();
            if self.asked_at.is_some()
                && self.items_answered >= self.ask.items.len()
                && self.items_done_at.is_none()
            {
                self.items_done_at = Some(now);
            }
            // (A still page draws nothing of itself: frames asked for while pictures are due.)
            more |= work.queue.busy() || self.item_out;
        }
        more |= self.portraits.as_ref().is_some_and(|w| w.queue.busy()) || self.building;
        if self.jpeg_ms.is_none() && self.jpeg.borrow().is_some() {
            self.jpeg_ms = self.thumb_asked.map(|a| now - a);
        }
        if let Some(t) = &mut self.thumbs {
            t.plan(&mut renderer.budget, now);
            for (_, shot) in t.answers(gpu) {
                let Some(shot) = shot else { continue };
                let (into, wake) = (self.jpeg.clone(), wake.clone());
                wasm_bindgen_futures::spawn_local(async move {
                    let url =
                        client_web::image::jpeg_data_url(&shot.rgba, shot.width, shot.height, 0.8)
                            .await;
                    *into.borrow_mut() = url.ok().map(|u| (u.len(), 0.0));
                    wake();
                });
            }
            // (The read-back's callback comes between frames: one more frame to take it.)
            if t.busy() {
                renderer.want_frames(1);
            }
        }
        // (Two: this refresh's frame takes the first, and the next refresh must come to tick again.)
        if more {
            renderer.want_frames(2);
        }
    }

    /// In the frame, before the game's view: the portraits and pictures the budgeter gave a slot.
    pub fn draw(&mut self, frame: &mut Frame) {
        if let (Some((stage, true, _)), Some(studio)) = (&mut self.stage, &mut self.studio) {
            studio.pose(frame.gpu, frame.now);
            stage.draw(frame, studio);
        }
        if let (Some(work), Some(studio)) = (&mut self.portraits, &mut self.studio) {
            work.frame(frame, studio);
        }
        if let Some((work, studio)) = &mut self.items {
            work.frame(frame, studio);
        }
    }

    /// In the frame, before the game's view: the save picture of `lot` from `camera`.
    pub fn picture(&mut self, frame: &mut Frame, lot: &mut Lot, camera: &Camera, light: &Light) {
        if let Some(t) = &mut self.thumbs {
            t.frame(frame, lot, camera, light);
        }
    }

    /// After the game's view: the atlas asked for (`show=`), over it; the dev page's pictures over its background.
    pub fn show(&mut self, frame: &mut Frame) {
        #[cfg(feature = "dev")]
        if self.ask.show.as_deref() == Some("page") {
            self.show_page(frame);
            return;
        }
        let texture = match self.ask.show.as_deref() {
            Some("portraits") => self.portraits.as_ref().map(|w| &w.atlas.view),
            Some("items") => self.items.as_ref().map(|(w, _)| &w.atlas.view),
            _ => None,
        };
        let Some(texture) = texture else {
            return;
        };
        let show = self.show.get_or_insert_with(|| Show::new(frame.gpu));
        show.draw(frame, texture);
    }

    /// The previews dev page (`?dev=previews`): over its background, each picture's white box and in it the picture,
    /// where the TS page's HTML puts them. shortcut: a CSS pixel is a canvas pixel (the dev pages' screenshots are at
    /// a pixel ratio of 1); `size` is the canvas'.
    #[cfg(feature = "dev")]
    fn show_page(&mut self, frame: &mut Frame) {
        let (w, h) = self.size;
        if let Some(picture) = self.stage.as_ref().and_then(|s| s.0.picture.as_ref()) {
            // The creator's stage over the whole page, on its host's blue.
            let rgb = crate::dev::previews::STAGE.map(|c| f32::from(c) / 255.0);
            let mut quads = Vec::new();
            for (x, y) in [
                (-1.0f32, 1.0f32),
                (1.0, 1.0),
                (1.0, -1.0),
                (-1.0, 1.0),
                (1.0, -1.0),
                (-1.0, -1.0),
            ] {
                quads.extend_from_slice(&[
                    x,
                    y,
                    (x + 1.0) / 2.0,
                    (1.0 - y) / 2.0,
                    rgb[0],
                    rgb[1],
                    rgb[2],
                    1.0,
                    1.0,
                ]);
            }
            let show = self.show.get_or_insert_with(|| Show::new(frame.gpu));
            show.draw_quads(frame, &[(&quads, &picture.view)]);
            return;
        }
        let (Some(portraits), Some((items, _))) = (&mut self.portraits, &mut self.items) else {
            return;
        };
        if w == 0 || h == 0 {
            return;
        }
        let looks = self.ask.looks.len();
        let cells = crate::dev::previews::cells(looks, self.ask.items.len(), w as f32);
        let ndc = |x: f32, y: f32| [x / w as f32 * 2.0 - 1.0, 1.0 - y / h as f32 * 2.0];
        let quad = |out: &mut Vec<f32>,
                    [x, y, s, t]: [f32; 4],
                    uv: [f32; 4],
                    colour: [f32; 4],
                    textured: f32| {
            for (i, j) in [(0, 0), (1, 0), (1, 1), (0, 0), (1, 1), (0, 1)] {
                let p = ndc(x + s * i as f32, y + t * j as f32);
                let u = [
                    uv[if i == 0 { 0 } else { 2 }],
                    uv[if j == 0 { 1 } else { 3 }],
                ];
                out.extend_from_slice(&[
                    p[0], p[1], u[0], u[1], colour[0], colour[1], colour[2], colour[3], textured,
                ]);
            }
        };
        let rgb = crate::dev::previews::PAGE.map(|c| f32::from(c) / 255.0);
        let (mut plain, mut faces, mut things) = (Vec::new(), Vec::new(), Vec::new());
        quad(
            &mut plain,
            [0.0, 0.0, w as f32, h as f32],
            [0.0; 4],
            [rgb[0], rgb[1], rgb[2], 1.0],
            0.0,
        );
        for (i, c) in cells.iter().enumerate() {
            let rect = [c[0], c[1], c[2], c[2]];
            quad(&mut plain, rect, [0.0; 4], [1.0; 4], 0.0);
            if i < looks {
                let key = look_key(&self.ask.looks[i], self.shading);
                if let Some(cell) = portraits.atlas.get(&key) {
                    quad(&mut faces, rect, portraits.atlas.uv(cell), [1.0; 4], 1.0);
                }
            } else {
                let key = thumb_key(&self.ask.items[i - looks], self.shading);
                if let Some(cell) = items.atlas.get(&key) {
                    quad(&mut things, rect, items.atlas.uv(cell), [1.0; 4], 1.0);
                }
            }
        }
        let show = self.show.get_or_insert_with(|| Show::new(frame.gpu));
        show.draw_quads(
            frame,
            &[
                (&plain, &portraits.atlas.view),
                (&faces, &portraits.atlas.view),
                (&things, &items.atlas.view),
            ],
        );
    }

    /// The bench's report.
    pub fn report(&self) -> Value {
        let since = |t: Option<f64>| t.zip(self.asked_at).map(|(t, a)| t - a);
        json!({
            "asked": self.asked_at.map_or(0, |_| self.ask.portraits), "answered": self.answered, "ms": since(self.done_at),
            "drawn": self.portraits.as_ref().map(|w| w.drawn),
            "jobMs": self.portraits.as_ref().map(|w| [w.ms, w.worst, w.worst_pose]),
            "items": [self.ask.items.len(), self.items_answered],
            "itemsMs": since(self.items_done_at),
            "itemJobMs": self.items.as_ref().map(|(w, _)| w.worst),
            "thumbJobMs": self.thumbs.as_ref().map(|t| t.last_ms),
            "jpeg": self.jpeg.borrow().map(|j| j.0), "jpegMs": self.jpeg_ms,
            "longestStep": self.longest_step, "slowSteps": self.slow_steps, "window": self.ask.window,
            "studioMs": self.studio_ms, "buildMs": *self.build_ms.borrow(),
            "studio": self.studio.is_some(),
            "atlasBytes": self.portraits.as_ref().map(|w| w.atlas.bytes()),
        })
    }
}

/// An atlas shown over the canvas (a bench's screenshot): its cells over grey, premultiplied.
struct Show {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    /// The dev page's quads: a position (clip space), a uv, a colour and whether the picture is read (9 floats).
    #[cfg_attr(not(feature = "dev"), allow(dead_code))]
    quads: wgpu::RenderPipeline,
}

const QUADS: &str = r"
@group(0) @binding(0) var picture: texture_2d<f32>;
@group(0) @binding(1) var smp: sampler;
struct Out { @builtin(position) p: vec4f, @location(0) uv: vec2f, @location(1) colour: vec4f, @location(2) t: f32 }
@vertex fn vs(@location(0) p: vec2f, @location(1) uv: vec2f, @location(2) colour: vec4f, @location(3) t: f32) -> Out {
    return Out(vec4f(p, 0.0, 1.0), uv, colour, t);
}
@fragment fn fs(in: Out) -> @location(0) vec4f {
    // (A picture is premultiplied: over its box's colour.)
    let c = textureSampleLevel(picture, smp, in.uv, 0.0);
    return select(in.colour, vec4f(c.rgb + in.colour.rgb * (1.0 - c.a), 1.0), in.t > 0.5);
}
";

const SHOW: &str = r"
@group(0) @binding(0) var picture: texture_2d<f32>;
@group(0) @binding(1) var smp: sampler;
struct Out { @builtin(position) p: vec4f, @location(0) uv: vec2f }
@vertex fn vs(@builtin(vertex_index) i: u32) -> Out {
    let uv = vec2f(f32((i << 1u) & 2u), f32(i & 2u));
    var o: Out;
    o.p = vec4f(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0);
    o.uv = uv;
    return o;
}
@fragment fn fs(in: Out) -> @location(0) vec4f {
    // (Over the whole canvas: a square canvas shows it as it is.)
    let c = textureSampleLevel(picture, smp, in.uv, 0.0);
    return vec4f(c.rgb + vec3f(0.5) * (1.0 - c.a), 1.0);
}
";

impl Show {
    fn new(gpu: &client_render::device::Gpu) -> Show {
        let device = &gpu.device;
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("previews shown"),
            source: wgpu::ShaderSource::Wgsl(SHOW.into()),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("previews shown"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("previews shown"),
            layout: Some(&pl),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(gpu.format.into())],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("previews page"),
            source: wgpu::ShaderSource::Wgsl(QUADS.into()),
        });
        let attributes =
            wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x2, 2 => Float32x4, 3 => Float32];
        let quads = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("previews page"),
            layout: Some(&pl),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: 9 * 4,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &attributes,
                })],
            },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(gpu.format.into())],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        Show {
            pipeline,
            layout,
            sampler,
            quads,
        }
    }

    /// Each list of quads (`show_page`'s floats) with its picture, in order, over the canvas.
    #[cfg_attr(not(feature = "dev"), allow(dead_code))]
    fn draw_quads(&self, frame: &mut Frame, lists: &[(&Vec<f32>, &wgpu::TextureView)]) {
        use wgpu::util::DeviceExt;
        let device = &frame.gpu.device;
        let drawn: Vec<_> = lists
            .iter()
            .filter(|(v, _)| !v.is_empty())
            .map(|(v, texture)| {
                let bytes: Vec<u8> = v.iter().flat_map(|f| f.to_le_bytes()).collect();
                let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("previews page"),
                    contents: &bytes,
                    usage: wgpu::BufferUsages::VERTEX,
                });
                let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: None,
                    layout: &self.layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: wgpu::BindingResource::TextureView(texture),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::Sampler(&self.sampler),
                        },
                    ],
                });
                (buffer, group, (v.len() / 9) as u32)
            })
            .collect();
        let view = frame.view;
        let mut pass = frame.pass(
            "previews page",
            wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            },
        );
        pass.set_pipeline(&self.quads);
        for (buffer, group, n) in &drawn {
            pass.set_bind_group(0, group, &[]);
            pass.set_vertex_buffer(0, buffer.slice(..));
            pass.draw(0..*n, 0..1);
        }
    }

    fn draw(&self, frame: &mut Frame, texture: &wgpu::TextureView) {
        let group = frame
            .gpu
            .device
            .create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &self.layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(texture),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&self.sampler),
                    },
                ],
            });
        let view = frame.view;
        let mut pass = frame.pass(
            "previews shown",
            wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            },
        );
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.draw(0..3, 0..1);
    }
}
