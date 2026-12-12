//! Build mode's screens over the game: what they read of it (`LotView::build_view`), what they asked done
//! (`LotView::build_after`), and their pictures drawn on the game's device: the catalog's pictures into the
//! item atlas (one a frame, a budgeted heavy job) and the item on its stage (the detail card's turntable, the colour
//! studio) into a texture of its host's size, drawn only while it moves.

use super::play::BlueprintAsk;
use super::{Assets, LotView, bytes, maps, template};
use client_base::assets_types::{ModelEntry, PaintSlot, paint_slots};
use client_base::content_types_b::FenceStyleDef;
use client_base::protocol_build::PartColors;
use client_base::render_types::Shading;
use client_game::persist::{Prefs, new_blueprint};
use client_render::assets::{ktx2, model};
use client_render::frame::{Diag, Frame, Renderer};
use client_render::lot::Scene;
use client_render::pipelines::{Layouts, Set};
use client_render::preview::items::YAW;
use client_render::preview::items::{ItemStudio, ItemWork, Wanted, patch, patch_of, thumb_key};
use client_render::preview::stage::{ItemStage, Target};
use client_render::sun_shadow::SunShadow;
use client_scene::house::shot::{Piece, WALL_MIDDLE, fence_piece, piece_of, piece_plan};
use client_scene::house::{HouseLooks, HousePlan, HouseSurface, materials as house_materials};
use client_scene::model_entry::{ModelEntryX, painted};
use client_ui::screens::build::{BuildUi, Stage, View};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// A house piece (`client_scene::house::shot`) as one mesh, as the lot draws the house (`house::vertices`):
/// every part on its own surface, the door leaves shut as built, glass as the window's own surface, without the
/// contact shadows and what only the sun's map sees; a door's or a window's wall turned most of the way to the camera,
/// which sees items from aside (`YAW`): from there a doorway is a slit (`face_the_camera`). None: nothing built.
fn piece_mesh(
    scene: &mut Scene,
    built: &Built,
    piece: Piece,
    material: &dyn Fn(&str) -> Option<client_base::assets_types::MaterialEntry>,
) -> Option<usize> {
    let plan = match built {
        // A fence as the lot draws its fences: plain, in its vertices' colours, turned as `face_the_camera` turns.
        Built::Fence(geo) => {
            let slot = scene.surface(client_render::lot::Surface::plain(1.0, 0.0));
            let turn = Some((WALL_MIDDLE, 0.8 * YAW));
            let vertices = super::house::vertices(geo, slot, [1.0; 4], turn);
            let indices = geo.idx().to_vec();
            return scene.mesh(client_render::lot::Kind::Opaque, vertices, indices);
        }
        Built::House(plan) => plan,
    };
    let (mut vertices, mut indices) = (Vec::new(), Vec::new());
    // The house's parts as they stand, and each leaf turned shut about its pivot as the lot places it.
    let house = plan.parts.iter().map(|p| (p, None));
    let leaves =
        (plan.doors.iter()).flat_map(|d| d.parts.iter().map(|p| (p, Some((d.pivot, d.close)))));
    for (part, turn) in house
        .chain(leaves)
        .filter(|(p, _)| !p.shadow_only && !p.geo.empty())
    {
        let key = match &part.surface {
            HouseSurface::Surface { key, .. } => key.as_str(),
            HouseSurface::Glass { .. } | HouseSurface::NeighbourGlass { .. } => {
                house_materials::CLEAR_GLASS
            }
            HouseSurface::ContactShadow => continue,
        };
        let surface = material(key).map_or(client_render::lot::Surface::plain(1.0, 0.0), |e| {
            client_render::lot::Surface::of(&e, scene.layers)
        });
        let slot = scene.surface(surface);
        let base = vertices.len() as u32;
        vertices.extend(super::house::vertices(&part.geo, slot, [1.0; 4], turn));
        indices.extend(part.geo.idx().iter().map(|i| i + base));
    }
    if matches!(piece, Piece::Door(_) | Piece::Window(_)) {
        face_the_camera(&mut vertices);
    }
    scene.mesh(client_render::lot::Kind::Opaque, vertices, indices)
}

/// A house piece built for its picture: the house's planner's, or a fence's.
enum Built {
    House(HousePlan),
    Fence(client_scene::geometry::Geo),
}

/// A door's, window's or fence's stretch turned most of the way to the camera about its middle (as
/// `house::vertices` turns: +x towards -z).
fn face_the_camera(vertices: &mut [client_render::gpu::meshes::Vertex]) {
    let (s, c) = (0.8 * YAW).sin_cos();
    let [mx, mz] = WALL_MIDDLE;
    for v in vertices {
        let (dx, dz) = (f64::from(v.position[0]) - mx, f64::from(v.position[2]) - mz);
        v.position[0] = (mx + dx * c + dz * s) as f32;
        v.position[2] = (mz + dz * c - dx * s) as f32;
        let (nx, nz) = (f64::from(v.normal[0]), f64::from(v.normal[2]));
        v.normal[0] = (nx * c + nz * s).round() as i16;
        v.normal[2] = (nz * c - nx * s).round() as i16;
    }
}

/// A model built for a picture, off the frame: its key, scene, template, maps and footprint.
type Loaded = (
    String,
    Scene,
    Option<usize>,
    Vec<(String, Rc<ktx2::Ktx2>)>,
    [f64; 2],
);

/// The item on its stage: what the screen asked, its controller, its own studio (one model at a time).
struct Staged {
    /// The model and its colours (the stage's key).
    key: String,
    want: Stage,
    stage: ItemStage,
    studio: ItemStudio,
    loaded: Rc<RefCell<Option<Loaded>>>,
    loading: bool,
    ready: bool,
    /// The drag being passed on (its last offset), and whether this frame draws.
    dragging: Option<[f32; 2]>,
    draws: bool,
    drawn: bool,
}

/// The pictures Build mode's screens show.
#[derive(Default)]
pub struct Pictures {
    items: Option<(ItemWork, ItemStudio)>,
    /// The next picture's model built (Err: its key, nothing to draw).
    loaded: Rc<RefCell<Option<Result<Loaded, String>>>>,
    out: bool,
    asked: HashSet<String>,
    /// Pictures answered so far (the screen is built again when one comes).
    pub answered: u32,
    staged: Option<Staged>,
    /// What the screen last asked to stage (taken in by `tick`).
    stage_ask: Option<Stage>,
    /// The stage's texture was made this many times (the painter takes the new one).
    pub stage_made: u32,
    /// The thread's time the stage last drew in (ms).
    pub stage_ms: f64,
    paints: HashMap<String, Vec<PaintSlot>>,
    /// The catalog pictures the screen wants (model, footprint), the interface's scale and the canvas' pixel ratio.
    wants: Vec<(String, [f64; 2])>,
    /// The catalog pictures the last build showed (their cells are not given to the ones it wants).
    shown: usize,
    scale: f64,
    ratio: f64,
    /// The shading the pictures are drawn in (the lot's: `tick`; a picture's key has it).
    shading: Shading,
    /// The sky's file once it came (the studios take it).
    pub sky: Option<Rc<client_render::assets::sky::SkyFile>>,
}

/// A model's template, painted in `colors` (`template`'s with the paint).
async fn painted_template(
    scene: &mut Scene,
    assets: &Assets,
    key: &str,
    colors: Option<&PartColors>,
) -> Option<usize> {
    let material = |key: &str| serde_json::from_value(assets.entries.get(key)?.clone()).ok();
    let entry: ModelEntryX = serde_json::from_value(assets.entries.get(key)?.clone()).ok()?;
    let entry = painted(Some(&entry), colors)?;
    let url = entry.entry.url.clone()?;
    let copy = assets.copies.get(&url).cloned().unwrap_or(url);
    match bytes(&copy).await.and_then(|b| model::read(&b)) {
        Ok(file) => Some(scene.template(&entry, &file, &material)),
        Err(why) => {
            web_sys::console::warn_1(&format!("[client] {key}: {why}").into());
            None
        }
    }
}

fn sun(renderer: &mut Renderer) -> SunShadow {
    SunShadow::new(
        &renderer.gpu,
        &mut renderer.budget,
        &renderer.quality.settings,
        Diag::from_names(["noshadows"]),
    )
}

impl Pictures {
    /// A model's paintable parts (of its manifest entry), read once.
    fn paint(&mut self, assets: Option<&Rc<Assets>>, model: &str) -> Vec<PaintSlot> {
        if let Some(p) = self.paints.get(model) {
            return p.clone();
        }
        let entry: Option<ModelEntry> =
            assets.and_then(|a| serde_json::from_value(a.entries.get(model)?.clone()).ok());
        let slots = paint_slots(entry.as_ref());
        self.paints.insert(model.to_string(), slots.clone());
        slots
    }

    /// Where model `model`'s picture is in the atlas, once drawn.
    /// (Until it is drawn again with the sky's reflections, the one drawn before the sky came.)
    fn uv(&mut self, model: &str) -> Option<[f32; 4]> {
        let key = thumb_key(model, self.shading);
        let lit = self.sky.is_some();
        let (work, _) = self.items.as_mut()?;
        let cell = work
            .atlas
            .get(&super::faces::sky_key(key.clone(), lit))
            .or_else(|| work.atlas.get(&super::faces::sky_key(key, false)))?;
        self.shown += 1;
        Some(work.atlas.uv(cell))
    }

    /// The atlas' view (the painter's `PICTURES_IMAGE`), once made.
    pub fn atlas(&self) -> Option<&client_render::device::wgpu::TextureView> {
        self.items.as_ref().map(|(w, _)| &w.atlas.view)
    }

    /// The stage's picture (the painter's `STAGE_IMAGE`), once drawn.
    pub fn stage_view(&self) -> Option<&client_render::device::wgpu::TextureView> {
        self.staged
            .as_ref()
            .filter(|s| s.drawn)
            .and_then(|s| s.stage.picture.as_ref())
            .map(|t| &t.view)
    }

    /// Before the renderer's frame: the studios made (once the pipelines are in), the next model built off the
    /// frame, the jobs planned, the stage stepped. Whether another frame is wanted.
    pub(super) fn tick(
        &mut self,
        now: f64,
        renderer: &mut Renderer,
        pipelines: Option<&(Layouts, Set)>,
        // The assets, and the house's looks and the fence styles for its pieces' pictures.
        (assets, looks, fences): (Option<&Rc<Assets>>, Option<&HouseLooks>, &[FenceStyleDef]),
        shading: Shading,
        wake: &Rc<dyn Fn()>,
    ) -> bool {
        self.shading = shading;
        let (Some((layouts, set)), Some(assets)) = (pipelines, assets) else {
            return false;
        };
        let mut more = false;
        // The catalog's pictures: the studio made once a screen asks for one; each picture asked once.
        if !self.wants.is_empty() && self.items.is_none() {
            let sun = sun(renderer);
            let studio = ItemStudio::new(&renderer.gpu, set, sun);
            self.items = Some((ItemWork::new(&renderer.gpu, &mut renderer.budget), studio));
        }
        if let Some((work, studio)) = &mut self.items {
            studio.shading = shading;
            if let Some(sky) = &self.sky {
                studio.set_sky(&renderer.gpu, sky);
            }
            // What the screen shows without a picture, as many as the atlas holds besides the ones it shows (so they
            // never take each other's cells); asked again whenever it comes back without one.
            let room = (work.atlas.cols * work.atlas.rows) as usize;
            let wanted: Vec<Wanted> = (self.wants.iter().take(room.saturating_sub(self.shown)))
                .map(|(model, footprint)| Wanted {
                    key: super::faces::sky_key(thumb_key(model, shading), self.sky.is_some()),
                    model: model.clone(),
                    footprint: *footprint,
                })
                .collect();
            self.asked.extend(wanted.iter().map(|w| w.key.clone()));
            work.queue.show(&wanted, |k| work.atlas.has(k));
            match self.loaded.borrow_mut().take() {
                Some(Ok((key, scene, t, maps, footprint))) => {
                    let ok = studio
                        .load(&renderer.gpu, layouts, set, scene, t, &maps, footprint)
                        .inspect_err(|why| {
                            web_sys::console::warn_1(&format!("[client] {key}: {why}").into())
                        })
                        .is_ok();
                    work.loaded(&key, ok);
                    self.out = false;
                }
                Some(Err(key)) => {
                    work.loaded(&key, false);
                    self.out = false;
                }
                None => {}
            }
            if !self.out
                && let Some(w) = work.queue.take_next()
            {
                self.out = true;
                let (into, wake, assets) = (self.loaded.clone(), wake.clone(), assets.clone());
                // A house piece's plan, built here (the looks stay with the view).
                let piece = piece_of(&w.model).map(|p| {
                    let built = match fence_piece(p, fences) {
                        Some(geo) => Some(Built::Fence(geo)),
                        None => looks.and_then(|l| piece_plan(p, l)).map(Built::House),
                    };
                    (p, built)
                });
                wasm_bindgen_futures::spawn_local(async move {
                    let mut scene = Scene::default();
                    let covering = patch_of(&w.model);
                    let material =
                        |k: &str| serde_json::from_value(assets.entries.get(k)?.clone()).ok();
                    let t = match (covering, &piece) {
                        (Some((surface, color)), _) => patch(&mut scene, surface, color, material),
                        (None, Some((p, built))) => built
                            .as_ref()
                            .and_then(|built| piece_mesh(&mut scene, built, *p, &material)),
                        (None, None) => template(&mut scene, &assets, &w.model).await,
                    };
                    let maps = maps(&scene, &assets, None).await;
                    // A covering's picture is its maps: one that did not come leaves the swatch, not a white picture
                    // kept for good.
                    let whole = t.is_some() && maps.len() == scene.maps().len();
                    *into.borrow_mut() =
                        Some(if (covering.is_none() && piece.is_none()) || whole {
                            Ok((w.key, scene, t, maps, w.footprint))
                        } else {
                            Err(w.key)
                        });
                    wake();
                });
            }
            work.plan(&mut renderer.budget);
            let answers = work.queue.answers().len() as u32;
            self.answered += answers;
            more |= work.queue.busy() || self.out;
        }
        // The stage: a new model (or new colours) is built off the frame; the drag passed on; stepped.
        match self.stage_ask.take() {
            None => self.staged = None,
            Some(want) => {
                let key = format!("{}|{:?}", want.model, want.colors);
                let same_model = self.staged.as_ref().is_some_and(|s| {
                    s.want.model == want.model && s.want.turntable == want.turntable
                });
                if same_model {
                    // New colours: the model built again, the stage (its turn, its picture) kept meanwhile.
                    let s = self.staged.as_mut().expect("kept");
                    if s.key != key {
                        s.key = key;
                        s.ready = false;
                        s.loading = false;
                        s.loaded = Rc::default();
                    }
                } else {
                    let studio = match self.staged.take() {
                        Some(k) => k.studio,
                        None => {
                            let sun = sun(renderer);
                            ItemStudio::new(&renderer.gpu, set, sun)
                        }
                    };
                    self.staged = Some(Staged {
                        key,
                        want: want.clone(),
                        stage: ItemStage::new(want.turntable),
                        studio,
                        loaded: Rc::default(),
                        loading: false,
                        ready: false,
                        dragging: None,
                        draws: false,
                        drawn: false,
                    });
                }
                let s = self.staged.as_mut().expect("made");
                s.want = want;
                s.studio.shading = shading;
                if let Some(sky) = &self.sky {
                    s.studio.set_sky(&renderer.gpu, sky);
                }
                if !s.loading && !s.ready {
                    s.loading = true;
                    let (into, wake, assets) = (s.loaded.clone(), wake.clone(), assets.clone());
                    let (model, colors, footprint) = (
                        s.want.model.clone(),
                        s.want.colors.clone(),
                        s.want.footprint,
                    );
                    wasm_bindgen_futures::spawn_local(async move {
                        let mut scene = Scene::default();
                        let t =
                            painted_template(&mut scene, &assets, &model, colors.as_ref()).await;
                        let maps = maps(&scene, &assets, None).await;
                        *into.borrow_mut() = Some((model, scene, t, maps, footprint));
                        wake();
                    });
                }
                if let Some((_, scene, t, maps, footprint)) = s.loaded.borrow_mut().take() {
                    s.ready = s
                        .studio
                        .load(&renderer.gpu, layouts, set, scene, t, &maps, footprint)
                        .is_ok();
                    s.stage.frame_model(s.studio.corners());
                    s.stage.touch();
                }
                // The interface's drag, as the stage's pointer: down, moves, up.
                let t = now;
                match (s.dragging, s.want.drag) {
                    (None, Some(d)) => {
                        s.stage.pointer_down(1, 0.0, 0.0, t);
                        s.stage.pointer_move(1, f64::from(d[0]), f64::from(d[1]), t);
                    }
                    (Some(_), Some(d)) => {
                        s.stage.pointer_move(1, f64::from(d[0]), f64::from(d[1]), t)
                    }
                    (Some(_), None) => s.stage.pointer_up(1, t),
                    (None, None) => {}
                }
                s.dragging = s.want.drag;
                let [_, _, w, h] = s.want.rect;
                s.stage.resize(
                    f64::from(w) * self.scale,
                    f64::from(h) * self.scale,
                    self.ratio,
                );
                if s.ready {
                    s.draws = s.stage.step(now);
                    if s.draws {
                        let made = s.stage.picture.as_ref().map(|p| p.texture.size());
                        Target::sized(&mut s.stage.picture, &renderer.gpu, s.stage.size);
                        if s.stage.picture.as_ref().map(|p| p.texture.size()) != made {
                            self.stage_made += 1;
                        }
                        renderer.gate.interface_changed();
                        more = true;
                    }
                } else {
                    more |= s.loading;
                }
            }
        }
        more
    }

    /// In the frame, before the game's view: the catalog picture the budgeter gave a slot, and the stage.
    pub(super) fn draw(&mut self, frame: &mut Frame) {
        if let Some((work, studio)) = &mut self.items {
            work.frame(frame, studio);
        }
        if let Some(s) = &mut self.staged
            && s.draws
        {
            let t0 = (frame.gpu.hooks.now)();
            s.stage.draw(frame, &mut s.studio);
            s.drawn = true;
            s.draws = false;
            self.stage_ms = (frame.gpu.hooks.now)() - t0;
        }
    }
}

impl LotView {
    /// The game's content, once it came.
    pub fn content(&self) -> Option<&Rc<client_base::content_index::Content>> {
        self.content.as_ref()
    }

    /// Whether the game is in Build mode, whether Escape has something there to take back (the game's, not the
    /// pause menu's), and what Build mode's screens read of it changed when this number did (the game's groups'
    /// generations, the pictures come in).
    pub fn build_state(&self) -> Option<(bool, bool, u64)> {
        let g = &self.game.as_ref()?.session.game;
        let p = self.pictures.borrow();
        let key = [
            g.build.generation(),
            g.people.generation(),
            g.place.generation(),
            g.live.generation(),
            u64::from(p.answered),
            u64::from(p.stage_made),
            u64::from(p.stage_view().is_some()),
        ]
        .iter()
        .fold(0u64, |h, x| h.wrapping_mul(1_000_003).wrapping_add(*x));
        let b = &g.build;
        let escape = b.placing.is_some()
            || b.customising.is_some()
            || b.buy_selection.is_some()
            || b.build_start.is_some()
            || b.eyedropper;
        Some((
            g.live.mode == client_logic::game_state::GameMode::Build,
            escape,
            key,
        ))
    }

    /// The active tab in Build mode, or `None` when not in Build mode.
    pub fn build_tab(&self) -> Option<client_logic::game_state::BuildTab> {
        let g = &self.game.as_ref()?.session.game;
        (g.live.mode == client_logic::game_state::GameMode::Build).then_some(g.build.build_tab)
    }

    /// Build mode's pictures as the bench reads them (`__shell.build`).
    #[cfg(feature = "bench")]
    pub fn build_report(&self) -> serde_json::Value {
        let p = self.pictures.borrow();
        serde_json::json!({
            "mode": self.build_state().is_some_and(|s| s.0),
            "asked": p.asked.len(), "pictures": p.answered,
            "staged": p.stage_view().is_some(), "stageMade": p.stage_made, "stageMs": p.stage_ms,
            "itemMs": p.items.as_ref().map(|(w, _)| w.worst),
        })
    }

    /// What Build mode's screens read of the game, handed to `f` (None: no game yet).
    pub fn build_view<R>(
        &self,
        game: &client_logic::game_state::Game,
        tips_seen: &[String],
        clock24h: bool,
        reduced_motion: bool,
        blueprints: &[client_ui::screens::build::Blueprint],
        f: impl FnOnce(&View) -> R,
    ) -> Option<R> {
        let content = self.content.as_ref()?;
        let assets = self.assets.as_ref();
        let pictures = &self.pictures;
        pictures.borrow_mut().shown = 0;
        let paint = |m: &str| pictures.borrow_mut().paint(assets, m);
        let picture = |m: &str| pictures.borrow_mut().uv(m);
        let staged = pictures.borrow().stage_view().is_some();
        let view = View {
            game,
            content,
            tips_seen,
            clock24h,
            reduced_motion,
            paint: &paint,
            picture: &picture,
            staged,
            blueprints,
        };
        Some(f(&view))
    }

    /// After the interface's build: what the screens asked done on the game, the pictures they want, the stage, the
    /// blueprints kept and built. Whether something waits (another frame).
    pub fn build_after(
        &mut self,
        ui: &mut BuildUi,
        prefs: &mut Prefs,
        now: f64,
        scale: f64,
        ratio: f64,
    ) -> bool {
        let Some(g) = self.game.as_mut() else {
            return false;
        };
        g.session.at(g.clock);
        ui.run(&mut g.session);
        // The blueprints the session asked for.
        for ask in std::mem::take(&mut *g.blueprint_asks.borrow_mut()) {
            match ask {
                BlueprintAsk::Saved(name, Ok(data)) => match new_blueprint(&name, &data, None) {
                    Ok(entry) => {
                        prefs.add_blueprint(&entry);
                        g.session.blueprint_saved(&name, Ok(true));
                    }
                    Err(why) => g.session.blueprint_saved(&name, Err(why)),
                },
                BlueprintAsk::Saved(name, Err(why)) => g.session.blueprint_saved(&name, Err(why)),
                BlueprintAsk::Build(id) => {
                    match prefs.blueprints().into_iter().find(|b| b.id == id) {
                        Some(b) => g.session.blueprint(&b.data),
                        None => g.session.toast("That blueprint is gone"),
                    }
                }
            }
        }
        for id in ui.removed() {
            prefs.remove_blueprint(&id);
        }
        // The catalog's pictures on screen, and the stage (taken in by `Pictures::tick`).
        let p = self.pictures.get_mut();
        p.wants = ui.pictures().to_vec();
        (p.scale, p.ratio) = (scale, ratio);
        p.stage_ask = ui.stage().cloned();
        g.session.asked() || ui.pending(now)
    }
}

impl LotView {
    /// The pictures' frame: the catalog's and faces' pictures, the save's picture and the bench's previews.
    pub(super) fn pictures_frame(
        &mut self,
        now: f64,
        renderer: &mut Renderer,
        pipelines: Option<&(Layouts, Set)>,
    ) -> bool {
        self.pictures.get_mut().sky.clone_from(&self.sky);
        self.faces.get_mut().sky.clone_from(&self.sky);
        let mut pictures = self.pictures.get_mut().tick(
            now,
            renderer,
            pipelines,
            (
                self.assets.as_ref(),
                self.looks.as_ref(),
                self.content
                    .as_ref()
                    .map_or(&[], |c| c.fence_styles.as_slice()),
            ),
            self.shading,
            &self.wake,
        );
        if let Some(g) = &self.game {
            let people = &g.session.game.people;
            let roster = (people.roster.as_slice(), people.generation());
            pictures |= self.faces.get_mut().tick(
                renderer,
                pipelines,
                self.assets.as_ref(),
                self.content.as_ref(),
                roster,
                self.shading,
                &self.wake,
            );
        }
        self.save_picture.tick(renderer, now);
        // The previews the URL asks for (a bench build): built off the frame, drawn before the game's view.
        #[cfg(feature = "bench")]
        if let Some(p) = &mut self.previews {
            p.sky.clone_from(&self.sky);
            p.tick(
                now,
                renderer,
                pipelines,
                self.assets.as_ref(),
                self.content.as_ref(),
                &self.wake,
            );
        }
        pictures
    }
}
