//! New game's land on the stage in steps 1 and 2 (U-07E; today's `menuScene.show(draft)` with no town built): a land
//! with nothing on it but what the land itself grows, or step 2's layout on it, drawn without a game. The renderer's
//! landscape alone: the ground's tiles (R-13), the water (R-16), the woods and flowers (R-15), the sky and the haze at
//! the land's edge, lit at the menus' hour, framed by the overview's rig (`menuScene`'s camera), and the land
//! brushes' cursor (R-11). The brushes change the field it draws in place: `set_land`, `stamped`, `stroke_done`.
//! Step 2's layout has its streets as the overview's road meshes (`townRoadMesh`), and the town editor's zones
//! (`useOverlay.ts`) and ghosts over it (U-07G: `set_uses`, `set_ghosts`).

use super::super::lot_view::{self, Assets};
use client_base::lens::LENS;
use client_base::protocol_world::WorldStructure;
use client_base::render_types::{LandCursor, Shading, TownGhosts, WallMode};
use client_render::assets::ktx2::Ktx2;
use client_render::assets::sky::SkyFile;
use client_render::frame::{Frame, Renderer};
use client_render::ground::paths::Painter;
use client_render::ground::{Ground, Looks};
use client_render::haze::LandHaze;
use client_render::interact::mesh::{Mesh, shape};
use client_render::interact::{Interact, Overlay};
use client_render::lot::{Camera, Light, Lot, Scene, Surface};
use client_render::overview::UseOverlay;
use client_render::pipelines::{Layouts, Set};
use client_render::plants::Plants;
use client_render::sun_shadow::{Square, SunShadow};
use client_render::water::{WATER_HZ, Water};
use client_scene::camera::{NoWorld, PlayCamera};
use client_scene::environment::{Lighting, lighting_at};
use client_scene::land_bake::{HeightField, SampleRect};
use client_scene::look::LOOK;
use client_scene::overview_camera::{
    OverviewBounds, OverviewCamera, OverviewCameraTarget, Xy, Xyz,
};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

/// The landscape's ring round a world with a look (`landscapeRing`).
const RING: f64 = 260.0;

/// A model's template in the land's scene, by key and level (0 near, 1 far).
type Templates = HashMap<(String, u8), usize>;

/// Step 2's zones as set: a use code a cell, the columns and rows, the cells too far from a street.
type Uses = (Vec<u8>, i64, i64, Option<Vec<u8>>);

/// The land laid out off the frame (its ground shaded, its woods grown, their models read), to be put on the GPU.
/// (The world it lays out is last: the rest borrows it, and goes first.)
struct Laid {
    ground: Ground<'static>,
    lawn: client_render::lawn::LawnParts,
    water: Water,
    plants: Plants,
    scene: Scene,
    maps: Vec<(String, Rc<Ktx2>)>,
    templates: Templates,
    world: Box<WorldStructure>,
}

/// The land on the GPU. (The world last, as `Laid`'s.)
struct Drawn {
    lot: Lot,
    ground: Ground<'static>,
    water: Water,
    plants: Plants,
    overlay: Option<Overlay>,
    /// Step 2's zones and the editor's ghosts over them, under the cursor (each drawn again only when it changes).
    uses: Option<Overlay>,
    ghosts: Option<Overlay>,
    scene: Scene,
    templates: Templates,
    world: Box<WorldStructure>,
}

/// What comes in off the frame: the manifests, the sky file, a land laid out (with the serial it was asked under).
#[derive(Default)]
struct Loading {
    assets: Option<Rc<Assets>>,
    sky: Option<SkyFile>,
    sky_due: bool,
    laid: Option<(u32, Result<Laid, String>)>,
}

/// The land stage's renderer (see the file's comment).
pub struct LandView {
    loading: Rc<RefCell<Loading>>,
    wake: Rc<dyn Fn()>,
    assets: Option<Rc<Assets>>,
    sky: Option<Rc<SkyFile>>,
    /// The land asked for (its key and world), the serial of the one being laid out, whether one is.
    wanted: Option<(String, WorldStructure)>,
    serial: u32,
    building: bool,
    /// The key of the land laid out or being laid out, and the one drawn.
    laying: Option<String>,
    drawn_key: Option<String>,
    drawn: Option<Drawn>,
    /// Reduce motion (`LotView::reduced_motion`'s): the wind, the clouds and the water held still.
    pub reduced_motion: bool,
    /// The overview's rig (made with the first land drawn; kept from land to land) and the camera it poses.
    pub rig: Option<OverviewCamera>,
    play: PlayCamera,
    haze: LandHaze,
    haze_at: [f64; 3],
    painter: Option<Painter>,
    /// The brush's cursor as last set, and whether it changed since drawn.
    interact: Interact,
    /// The camera, light and size as last drawn.
    now: Option<(Camera, Light, (u32, u32))>,
    last: f64,
    /// The woods are grown again once the stroke's land is drawn (`stroke_done`).
    regrow: bool,
    /// Step 2's zones as set (the cells, columns, rows, the hatched cells), drawn by `uses`; the editor's ghosts; the
    /// scale (m a CSS px, in `town_ghosts::stepped`'s steps) they are drawn at; whether any of them changed since drawn.
    uses_in: Option<Uses>,
    uses: UseOverlay,
    ghosts: Option<TownGhosts>,
    scale: f64,
    uses_changed: bool,
    ghosts_changed: bool,
    /// Step 2's zones and ghosts kept but not drawn (step 3's town being made over the layout's land).
    editor_hidden: bool,
}

impl Default for LandView {
    /// A view that fetches nothing and draws nothing (the town editor's host holds one while it has none lent).
    fn default() -> Self {
        LandView::bare(Rc::new(|| {}))
    }
}

impl LandView {
    /// Its manifests and sky file fetched for the page at `url`.
    pub fn new(url: &str, wake: Rc<dyn Fn()>) -> LandView {
        let loading: Rc<RefCell<Loading>> = Rc::default();
        let (into, page, woken) = (loading.clone(), url.to_string(), wake.clone());
        wasm_bindgen_futures::spawn_local(async move {
            let got = lot_view::assets(&page).await;
            let sky = got.as_ref().ok().and_then(lot_view::sky_url);
            match got {
                Ok(a) => into.borrow_mut().assets = Some(Rc::new(a)),
                Err(why) => {
                    web_sys::console::error_1(&format!("[land] the manifests: {why}").into())
                }
            }
            woken();
            if let Some(url) = sky {
                into.borrow_mut().sky_due = true;
                let got = lot_view::sky(&url).await;
                let mut l = into.borrow_mut();
                l.sky_due = false;
                match got {
                    Ok(file) => l.sky = Some(file),
                    Err(why) => web_sys::console::warn_1(&format!("[land] {url}: {why}").into()),
                }
                drop(l);
                woken();
            }
        });
        LandView {
            loading,
            ..LandView::bare(wake)
        }
    }

    fn bare(wake: Rc<dyn Fn()>) -> LandView {
        LandView {
            loading: Rc::default(),
            wake,
            assets: None,
            sky: None,
            wanted: None,
            serial: 0,
            building: false,
            laying: None,
            drawn_key: None,
            drawn: None,
            reduced_motion: false,
            rig: None,
            play: PlayCamera::new(),
            haze: LandHaze::default(),
            haze_at: [f64::NAN; 3],
            painter: None,
            interact: Interact::default(),
            now: None,
            last: f64::NAN,
            regrow: false,
            uses_in: None,
            uses: UseOverlay::new(),
            ghosts: None,
            scale: 0.0,
            uses_changed: false,
            ghosts_changed: false,
            editor_hidden: false,
        }
    }

    /// Step 2's zones and ghosts left out of the picture (`hidden`) or drawn again; kept either way.
    pub fn hide_editor(&mut self, hidden: bool) {
        if self.editor_hidden != hidden {
            self.editor_hidden = hidden;
            self.uses_changed = true;
        }
    }

    /// Step 2's zones drawn over the land (`setUses`: `cells` a code a cell, `cols` × `rows`; `hatched` a byte a cell,
    /// too far from a street); None: none.
    pub fn set_uses(&mut self, uses: Option<(Vec<u8>, i64, i64)>, hatched: Option<Vec<u8>>) {
        self.uses_in = uses.map(|(c, cols, rows)| (c, cols, rows, hatched));
        self.uses_changed = true;
    }

    /// Neither zones nor ghosts drawn (no town editor on this land).
    pub fn clear_editor(&mut self) {
        if self.uses_in.is_some() || self.ghosts.is_some() {
            (self.uses_in, self.ghosts) = (None, None);
            (self.uses_changed, self.ghosts_changed) = (true, true);
        }
    }

    /// The town editor's ghosts over the land (None: none).
    pub fn set_ghosts(&mut self, ghosts: Option<TownGhosts>) {
        self.ghosts = ghosts;
        self.ghosts_changed = true;
    }

    /// How many m a CSS px is where the camera looks: the zones' edges and the ghosts are kept that thick on screen.
    pub fn set_scale(&mut self, metres_per_px: f64) {
        let stepped = client_render::interact::town_ghosts::stepped(metres_per_px);
        self.uses_changed |= self.uses.set_scale(metres_per_px);
        self.ghosts_changed |= stepped != self.scale && self.ghosts.is_some();
        self.scale = stepped;
    }

    /// The land of `key` (`world`: its preview, a land alone or a layout's town on it) to be shown; the same key again
    /// keeps what is shown or being laid out.
    pub fn show(&mut self, key: &str, world: &WorldStructure) {
        if self.laying.as_deref() == Some(key) {
            return;
        }
        self.laying = Some(key.to_string());
        let mut land = client_scene::nature::render_data::land_world(world);
        // (No rooms, every tile outdoors: the grass's lawn mask reads them.)
        land.rooms = vec![0; (land.width * land.depth) as usize];
        self.wanted = Some((key.to_string(), land));
    }

    /// The key of the land on screen.
    pub fn shown(&self) -> Option<&str> {
        self.drawn_key.as_deref()
    }

    /// Whether the land asked for is not on screen whole yet (laid out, drawn, its sky in, its woods grown).
    pub fn busy(&self) -> bool {
        let l = self.loading.borrow();
        self.drawn_key != self.laying
            || self.building
            || l.sky_due
            || l.sky.is_some()
            || self.regrow
    }

    /// The world on screen.
    pub fn world(&self) -> Option<&WorldStructure> {
        self.drawn.as_ref().map(|d| &*d.world)
    }

    /// The land on screen as a height field (a copy): the one it is drawn from, else surveyed from the land as drawn
    /// (`landOf`).
    pub fn survey(&self) -> Option<HeightField> {
        let d = self.drawn.as_ref()?;
        let l = &d.ground.layout;
        Some(match l.height_field() {
            Some(field) => field.clone(),
            None => client_scene::land_bake::bake_land(l, d.world.width, depth_of(&d.world)),
        })
    }

    /// The land's height (m) at ground point (`x`, `z`) as drawn.
    pub fn height_at(&self, x: f64, z: f64) -> f64 {
        self.drawn
            .as_ref()
            .map_or(0.0, |d| d.ground.layout.height_at(x, z))
    }

    /// Where the land point `p` shows on a canvas `w` × `h` CSS px as last framed: None behind the camera.
    pub fn project(&self, p: [f64; 3], w: f64, h: f64) -> Option<[f64; 2]> {
        self.now.as_ref()?;
        self.play.camera.project(p[0], p[1], p[2], w, h)
    }

    /// The land under canvas point (`sx`, `sy`) of a canvas `w` × `h` CSS px: the ray marched against the land's
    /// heights, the crossing narrowed down; None over the sky or past `REACH` m.
    pub fn pick(&self, sx: f64, sy: f64, w: f64, h: f64) -> Option<[f64; 3]> {
        const REACH: f64 = 8000.0;
        self.now.as_ref()?;
        self.drawn.as_ref()?;
        let (o, d) = self.play.camera.ray(sx, sy, w, h);
        let at = |t: f64| [o[0] + d[0] * t, o[1] + d[1] * t, o[2] + d[2] * t];
        let under = |t: f64| {
            let p = at(t);
            p[1] <= self.height_at(p[0], p[2])
        };
        let (mut a, mut t) = (0.0, 0.5);
        while t < REACH && !under(t) {
            a = t;
            t += (t * 0.01).max(0.5);
        }
        if t >= REACH {
            return None;
        }
        for _ in 0..24 {
            let m = (a + t) / 2.0;
            if under(m) { t = m } else { a = m }
        }
        let p = at(t);
        Some([p[0], self.height_at(p[0], p[2]), p[2]])
    }

    /// Where the ray through canvas point (`sx`, `sy`) meets the level `level` m (x, z), no further than `reach` m
    /// along it; None if it rises (`rayToLevel`).
    pub fn level(
        &self,
        sx: f64,
        sy: f64,
        (w, h): (f64, f64),
        level: f64,
        reach: f64,
    ) -> Option<[f64; 2]> {
        self.now.as_ref()?;
        let (o, d) = self.play.camera.ray(sx, sy, w, h);
        if d[1] > -1e-3 {
            return None;
        }
        let t = reach.min((level - o[1]) / d[1]);
        (t > 0.0).then(|| [o[0] + d[0] * t, o[2] + d[2] * t])
    }

    /// The brush's cursor (None: none shown).
    pub fn cursor(&mut self, cursor: Option<LandCursor>) {
        if self.interact.cursor != cursor {
            self.interact.cursor = cursor;
            self.interact.changed = true;
        }
    }

    /// The land drawn from `land` from now on (the brushes' field, surveyed): every tile shaded again, the water and
    /// the woods made again on it.
    pub fn set_land(&mut self, renderer: &mut Renderer, land: &HeightField) {
        let Some(d) = &mut self.drawn else { return };
        d.ground
            .set_land(&mut d.lot, &renderer.gpu, Some(land.clone()));
        d.water.set_land(&d.ground.layout);
        let (ring, w, h) = (d.ground.layout.ring, d.world.width, depth_of(&d.world));
        grass_again(d, renderer, [-ring, -ring, w + ring, h + ring], true);
        self.regrow = true;
        renderer.gate.scene_changed();
    }

    /// The field's samples in `rect` changed under a stroke still going (`land`: the brushes' field, `rect`'s samples
    /// copied into the one drawn): the tiles there drawn again, their ponds and the water's flow.
    pub fn stamped(&mut self, renderer: &mut Renderer, land: &HeightField, rect: SampleRect) {
        let Some(d) = &mut self.drawn else { return };
        if !copy_rect(&mut d.ground, land, &rect) {
            return self.set_land(renderer, land);
        }
        let tiles = d.ground.stamp(&mut d.lot, &renderer.gpu, rect);
        d.water.tiles_changed(&d.ground.layout, &tiles);
        d.water.flow_changed(&d.ground.layout, rect, false);
        let bx = client_render::ground::tiles::Tiles::land_box(
            &d.ground.layout,
            &rect,
            client_scene::land_bake::CELL,
            0.0,
        );
        grass_again(d, renderer, bx, false);
        renderer.gate.scene_changed();
    }

    /// A stroke done over `rect` (the field's samples copied in): the tiles there shaded again, the water worked out
    /// again, the woods grown again (next frame).
    pub fn stroke_done(&mut self, renderer: &mut Renderer, land: &HeightField, rect: SampleRect) {
        let Some(d) = &mut self.drawn else { return };
        if !copy_rect(&mut d.ground, land, &rect) {
            return self.set_land(renderer, land);
        }
        if let Some(bx) = d.ground.stroke_done(&mut d.lot, &renderer.gpu, rect, false) {
            let tiles = d
                .ground
                .tiles
                .frame
                .map(|f| f.tiles_in(bx))
                .unwrap_or_default();
            d.water.tiles_changed(&d.ground.layout, &tiles);
            grass_again(d, renderer, bx, true);
        }
        d.water.flow_changed(&d.ground.layout, rect, true);
        self.regrow = true;
        renderer.gate.scene_changed();
    }

    /// The frame's share: what came in taken, a land laid out or put on the GPU, the camera posed into the canvas
    /// (`render`: the picture's pixels), the ground's levels, the water, the woods and the haze by it. Whether another
    /// frame is wanted.
    pub fn frame(
        &mut self,
        now: f64,
        renderer: &mut Renderer,
        pipelines: Option<&(Layouts, Set)>,
        shading: Shading,
    ) -> bool {
        let mut more = false;
        if let Some(d) = &mut self.drawn {
            d.lot.wind = if self.reduced_motion { 0.0 } else { 1.0 };
            d.lot.outdoor_draws.calm = self.reduced_motion;
        }
        {
            let mut l = self.loading.borrow_mut();
            if let Some(a) = l.assets.take() {
                self.assets = Some(a);
            }
            if let Some(sky) = l.sky.take() {
                if let Some(d) = &mut self.drawn {
                    d.lot.set_sky(&renderer.gpu, &sky);
                }
                self.sky = Some(Rc::new(sky));
                renderer.gate.scene_changed();
            }
        }
        if self.painter.is_none() {
            // The ground maps' path renderer (`LotView`'s, made the same way).
            let (painter, fill) = Painter::start(&renderer.gpu);
            wasm_bindgen_futures::spawn_local(fill);
            self.painter = Some(painter);
        }
        // A land asked for: laid out off the frame (the newest wins).
        if !self.building
            && let (Some(assets), Some((key, world))) = (&self.assets, self.wanted.take())
        {
            self.serial += 1;
            self.building = true;
            let (into, wake, assets, serial) = (
                self.loading.clone(),
                self.wake.clone(),
                assets.clone(),
                self.serial,
            );
            let quality = renderer.quality.settings;
            let diag = renderer.diag;
            let layers = quality.finish_layers && !diag.has("nolayers");
            // (The same land with other streets, step 2's layout edited: its grass taken on, made again round them.)
            let was = self.drawn.as_ref().and_then(|d| {
                let field = &d.lot.lawn.as_ref()?.field;
                Some(Was {
                    near: changed_streets(&d.world, &world, NEAR)?,
                    far: changed_streets(&d.world, &world, field.margin)?,
                    field: field.clone(),
                    built: d.ground.layout.built().cloned(),
                    tiles: d.ground.tiles.shaded(),
                })
            });
            wasm_bindgen_futures::spawn_local(async move {
                let laid = lay(world, assets, quality, diag, layers, was).await;
                into.borrow_mut().laid = Some((serial, laid.map_err(|e| format!("{key}: {e}"))));
                wake();
            });
        }
        // A land laid out: on the GPU once the session's pipelines are (an older ask's dropped).
        let laid = self.loading.borrow_mut().laid.take();
        if let Some((serial, laid)) = laid {
            self.building = false;
            match laid {
                Ok(laid) if serial == self.serial && self.wanted.is_none() => {
                    match pipelines.filter(|(_, set)| set.ready()) {
                        Some((layouts, set)) => self.put_on(renderer, layouts, set, laid),
                        // (Looked at again next frame.)
                        None => self.loading.borrow_mut().laid = Some((serial, Ok(laid))),
                    }
                    self.building = self.loading.borrow().laid.is_some();
                }
                Ok(_) => {}
                Err(why) => {
                    web_sys::console::error_1(&format!("[land] laying out the land: {why}").into())
                }
            }
            more = true;
        }
        more |= self.building || self.wanted.is_some();
        let Some(d) = &mut self.drawn else {
            return more;
        };
        // The woods grown again on the land as shaped (a stroke done, a field taken on).
        if std::mem::take(&mut self.regrow) {
            let q = renderer.quality.settings;
            d.plants.detach(&mut d.lot);
            let mut plants =
                Plants::new(&mut d.ground.layout, &d.world, None, &q, renderer.diag, 0.0);
            plants.whole = true;
            for (key, lod) in plants.models() {
                if let Some(&t) = d.templates.get(&(key.clone(), lod)) {
                    plants.set_template(&key, lod, t, &d.scene);
                }
            }
            plants.attach(&mut d.lot, &renderer.gpu);
            d.plants = plants;
            renderer.gate.scene_changed();
        }
        let (w, h, _) = renderer.render_size();
        let (fw, fh) = (f64::from(w), f64::from(h.max(1)));
        let dt = if self.last.is_finite() {
            (now - self.last).clamp(0.0, 250.0)
        } else {
            0.0
        };
        self.last = now;
        // The camera: the overview's rig, posed as the menus' town is (`apply_menus`: the town view's planes, sky and
        // haze at any distance).
        let world = &*d.world;
        let depth = depth_of(world);
        let reach = [-RING, -RING, world.width + RING, depth + RING];
        let rig = self.rig.get_or_insert_with(|| {
            let mut rig = OverviewCamera::new(OverviewCameraTarget {
                alpha: 0.0,
                beta: 0.9,
                radius: 60.0,
                target: Xyz::default(),
                target_screen_offset: Xy::default(),
                fov: LENS.fov,
            });
            rig.set_bounds(
                Some(OverviewBounds {
                    x0: 0.0,
                    z0: 0.0,
                    x1: world.width,
                    z1: depth,
                }),
                Some(OverviewBounds {
                    x0: reach[0],
                    z0: reach[1],
                    x1: reach[2],
                    z1: reach[3],
                }),
            );
            rig
        });
        rig.set_viewport(fw, fh);
        // (Over the land's own heights, as the TS's `showTown` gives its rig the landscape's `heightAt`: a close shot's
        // target on the land under it, the camera clear of the hills.)
        let land = &d.ground.layout;
        rig.frame_on(
            (dt / 1000.0).min(0.1),
            fw / fh,
            Some(&|x, z| land.height_at(x, z)),
        );
        let pose = rig.camera.clone();
        let f = self.play.apply_menus(&pose, reach, fw, fh, &NoWorld);
        let cam = &self.play.camera;
        let (eye, target) = cam.drawn();
        let camera = Camera {
            eye: eye.map(|x| x as f32),
            target: target.map(|x| x as f32),
            fov: cam.lens().fov as f32,
            near: cam.near() as f32,
            far: cam.far() as f32,
        };
        let light = Light {
            minute: client_game::menu::OVERVIEW_MINUTE,
            shading,
            diag: renderer.diag,
            fog: Some([f.fog as f32, f.fog_from as f32]),
            walls: WallMode::Cutaway,
            page: false,
        };
        let lot = &mut d.lot;
        lot.sky_reach = client_render::units::sky_reach(camera.far, f.blend as f32);
        // (As the town view's: the contact shading faded out with its blend.)
        lot.post.contact_share = 1.0 - f.blend;
        let at = (f64::from(camera.target[0]), f64::from(camera.target[2]));
        let radius = (0..3)
            .map(|k| (eye[k] - target[k]).powi(2))
            .sum::<f64>()
            .sqrt();
        if d.ground
            .frame(lot, &renderer.gpu, at, (f.blend, radius), 0.0)
        {
            renderer.gate.scene_changed();
        }
        if d.water.sync(lot, &renderer.gpu) {
            renderer.gate.scene_changed();
        }
        let flows = lot.outdoor_draws.flowing && d.water.in_view(&lot.main_view());
        renderer.gate.flow(flows.then_some(WATER_HZ));
        // The haze: the veil by the camera's distance and the curtain always (`landHaze.show`), as the menus' town's.
        let l = &d.ground.layout;
        let (lw, ld) = client_render::ground::tiles::world_size(l);
        let veil = client_scene::land_veil::VeilBox {
            x0: -l.ring,
            z0: -l.ring,
            x1: lw + l.ring,
            z1: ld + l.ring,
        };
        let haze_now = [radius, eye[0], eye[2]];
        if std::mem::replace(&mut self.haze_at, haze_now) != haze_now {
            self.haze.set(veil, &|x, z| l.height_at(x, z), "world");
            self.haze
                .show(Some(radius), eye[0], eye[2], lot.outdoor_block());
            renderer.gate.scene_changed();
        }
        if let Some((_, set)) = pipelines {
            self.haze.upload(lot, &renderer.gpu, set, 0.0);
        }
        if d.plants.frame(lot, at, eye, f.blend > 0.0) {
            renderer.gate.scene_changed();
        }
        // The brush's cursor on the land.
        if let Some(overlay) = &mut d.overlay
            && self.interact.changed
        {
            let mut lit = Lighting::default();
            lighting_at(light.minute, &LOOK, &mut lit);
            let ground = &d.ground.layout;
            let lists = self
                .interact
                .meshes(camera.eye, camera.target, &lit, now, &|x, z| {
                    ground.height_at(x, z)
                });
            overlay.upload(&renderer.gpu, &lists);
            renderer.gate.scene_changed();
        }
        // Step 2's zones and the editor's ghosts, under it.
        let ground = &d.ground.layout;
        let height = |x: f64, z: f64| ground.height_at(x, z);
        if let Some(under) = &mut d.uses
            && std::mem::take(&mut self.uses_changed)
        {
            match &self.uses_in {
                Some((codes, cols, rows, hatched)) => self.uses.set(
                    Some((codes, *cols, *rows)),
                    hatched.as_deref(),
                    &height,
                    0,
                    self.drawn_key.as_deref().unwrap_or(""),
                ),
                None => self.uses.clear(),
            }
            let mut veil = Mesh::default();
            for t in self.uses.tiles.values().filter(|t| t.shown) {
                let base = veil.vertices.len() as u32;
                for (p, c) in t.positions.iter().zip(&t.colours) {
                    veil.vertex(
                        p.map(f64::from),
                        *c,
                        [0.0, 0.0],
                        shape::PLAIN | shape::NO_FOG,
                    );
                }
                veil.indices.extend(t.indices.iter().map(|i| i + base));
            }
            under.upload(&renderer.gpu, &[Mesh::default(), veil, Mesh::default()]);
            renderer.gate.scene_changed();
        }
        if let Some(over) = &mut d.ghosts
            && std::mem::take(&mut self.ghosts_changed)
        {
            let mut veil = Mesh::default();
            if let Some(g) = &self.ghosts {
                let none = |_: f64, _: f64| None;
                let drape = client_render::interact::town_ghosts::Drape {
                    height: &height,
                    house: &none,
                    scale: self.scale,
                };
                client_render::interact::town_ghosts::town_ghosts(&mut veil, g, &drape);
            }
            over.upload(&renderer.gpu, &[Mesh::default(), veil, Mesh::default()]);
            renderer.gate.scene_changed();
        }
        if !lot.same(&camera, &light, (w, h)) {
            renderer.gate.scene_changed();
            more = true;
        }
        lot.plan(&mut renderer.budget, &light);
        self.now = Some((camera, light, (w, h)));
        more
    }

    /// The land on the GPU: the lot of its scene, the ground, the water, the woods, the cursor's overlay.
    fn put_on(&mut self, renderer: &mut Renderer, layouts: &Layouts, set: &Set, laid: Laid) {
        let Laid {
            mut ground,
            lawn,
            mut water,
            mut plants,
            scene,
            maps,
            templates,
            world,
        } = laid;
        let (w, d) = (world.width, depth_of(&world));
        let centre = [(w / 2.0) as f32, 0.0, (d / 2.0) as f32];
        let reach = ((w * w + d * d).sqrt() / 2.0 + RING) as f32;
        let mut sun = SunShadow::new(
            &renderer.gpu,
            &mut renderer.budget,
            &renderer.quality.settings,
            renderer.diag,
        );
        sun.set_square(Square {
            centre,
            radius: reach,
            relief: 0.0,
        });
        let mut lot = match Lot::new(
            &renderer.gpu,
            layouts,
            set,
            &scene,
            &maps,
            centre,
            reach,
            sun,
        ) {
            Ok(lot) => lot,
            Err(why) => {
                web_sys::console::error_1(&format!("[land] the land's lot: {why}").into());
                return;
            }
        };
        if let Some(sky) = &self.sky {
            lot.set_sky(&renderer.gpu, sky);
        }
        lot.lawn = Some(client_render::lawn::Lawn::new(
            &renderer.gpu,
            layouts,
            set,
            lawn,
            renderer.quality.settings.grass,
        ));
        if let Some(painter) = &self.painter {
            ground.attach(&mut lot, &renderer.gpu, layouts, painter);
        }
        water.attach(
            &mut lot,
            &renderer.gpu,
            layouts,
            &client_render::sky::clouds_rgba(),
        );
        plants.attach(&mut lot, &renderer.gpu);
        let q = &renderer.quality.settings;
        lot.outdoor_draws.shadows = q.cloud_shadows && !renderer.diag.has("noclouds");
        lot.outdoor_draws.flowing = !renderer.diag.has("noflow");
        let overlay = Overlay::new(&renderer.gpu, layouts, set, lot.frame_buffer());
        let (uses, ghosts) = (
            Overlay::new(&renderer.gpu, layouts, set, lot.frame_buffer()),
            Overlay::new(&renderer.gpu, layouts, set, lot.frame_buffer()),
        );
        self.interact.changed = true;
        (self.uses_changed, self.ghosts_changed) = (true, true);
        self.haze = LandHaze::default();
        self.haze_at = [f64::NAN; 3];
        // (Another land's bounds: the rig made again with its first frame; the shot glides from where it was.)
        if self
            .drawn
            .as_ref()
            .is_some_and(|d| (d.world.width, d.world.depth) != (world.width, world.depth))
        {
            self.rig = None;
        }
        self.drawn = Some(Drawn {
            lot,
            ground,
            water,
            plants,
            overlay,
            uses,
            ghosts,
            scene,
            templates,
            world,
        });
        self.drawn_key.clone_from(&self.laying);
        renderer.gate.scene_changed();
    }

    /// Draws the land into `frame`, `top` (the interface) over it; false when there is nothing to draw yet.
    pub fn draw_top(
        &mut self,
        frame: &mut Frame,
        top: Option<&mut dyn client_render::post::Top>,
    ) -> bool {
        match (&mut self.drawn, &self.now) {
            (Some(d), Some((camera, light, size))) => {
                let editor = !self.editor_hidden;
                let lists = [(&d.uses, editor), (&d.ghosts, editor), (&d.overlay, true)];
                d.lot.draw_top(
                    frame,
                    camera,
                    light,
                    *size,
                    |pass| {
                        lists
                            .iter()
                            .filter(|(_, on)| *on)
                            .flat_map(|(o, _)| o.as_ref())
                            .map(|o| o.draw(pass))
                            .sum()
                    },
                    top,
                );
                true
            }
            _ => false,
        }
    }
}

/// The grass's ground (and with `colour` its colour) over `bx` (m) laid on the land as it is now (`regroundGrass`,
/// `recolourGrass`), and up to the GPU.
fn grass_again(d: &mut Drawn, renderer: &Renderer, bx: [f64; 4], colour: bool) {
    use client_scene::nature::grass::{recolour_grass, reground_grass};
    let Some(lawn) = &mut d.lot.lawn else { return };
    let painter = d.ground.layout.painter();
    let [x0, z0, x1, z1] = bx;
    let recoloured = colour
        .then(|| recolour_grass(&mut lawn.field, &painter, x0, z0, x1, z1))
        .flatten();
    reground_grass(&mut lawn.field, &painter, x0, z0, x1, z1);
    match recoloured {
        Some(rect) => lawn.recoloured_in(&renderer.gpu, rect),
        None => lawn.land_changed(&renderer.gpu, false),
    }
}

/// The brushes' field's samples in `rect` copied into the field `ground` draws (false: it draws none, or another
/// size: take the field whole, `set_land`).
pub fn copy_rect(ground: &mut Ground, land: &HeightField, rect: &SampleRect) -> bool {
    let Some(to) = ground.layout.height_field_mut() else {
        return false;
    };
    if (to.cols, to.rows) != (land.cols, land.rows) {
        return false;
    }
    let cols = land.cols as usize;
    let (i0, i1) = (rect.i0.max(0.0) as usize, (rect.i1 as usize).min(cols));
    for j in rect.j0.max(0.0) as usize..(rect.j1 as usize).min(land.rows as usize) {
        let row = j * cols;
        to.h[row + i0..row + i1].copy_from_slice(&land.h[row + i0..row + i1]);
        to.wl[row + i0..row + i1].copy_from_slice(&land.wl[row + i0..row + i1]);
        if let (Some(t), Some(f)) = (&mut to.flow, &land.flow) {
            t[row + i0..row + i1].copy_from_slice(&f[row + i0..row + i1]);
        }
    }
    // (The cover is on a coarser grid of its own, and small: taken whole.)
    to.cover.clone_from(&land.cover);
    if to.flow.is_none() != land.flow.is_none() {
        to.flow.clone_from(&land.flow);
    }
    to.edited = land.edited;
    true
}

/// `world`'s land laid out off the frame: its ground shaded, its water, its woods grown and their models read, the
/// ground's and the stones' finishes, the maps the scene names.
async fn lay(
    world: WorldStructure,
    assets: Rc<Assets>,
    quality: client_base::quality::QualitySettings,
    diag: client_render::frame::Diag,
    layers: bool,
    was: Option<Was>,
) -> Result<Laid, String> {
    let world = Box::new(world);
    // SAFETY: the box's world never moves (a box's contents stay where they are as the box moves) and is not changed
    // while anything borrows it; `Laid` and `Drawn` keep it after every field that borrows it, so it is dropped last.
    let at: *const WorldStructure = &raw const *world;
    let land: &'static WorldStructure = unsafe { &*at };
    let material = |key: &str| -> Option<client_base::assets_types::MaterialEntry> {
        serde_json::from_value(assets.entries.get(key)?.clone()).ok()
    };
    let or_white = |key: &str| {
        material(key).unwrap_or_else(|| {
            serde_json::from_value(serde_json::json!({ "color": "#FFFFFF" }))
                .expect("a colour is a material")
        })
    };
    let mut scene = Scene {
        layers,
        ..Scene::default()
    };
    let slot = scene.surface(Surface::of(&or_white("material.ground"), layers));
    let stone = scene.surface(Surface::of(&or_white("material.wall.stone"), layers));
    let growth = client_scene::nature::Growth {
        lawn_density: quality.lawn_density,
        lawn_lod: quality.street_lod,
        woods_cell: quality.woods_cell,
        big_woods_cell: quality.open_world.woods_cell,
    };
    let layout = client_scene::nature::LandscapeLayout::new(land, growth);
    // (Where the land drawn before may differ: round the streets that changed, and where the distance from what is
    // built changed as far as the grass fades by it; else as far as the grass reaches round them.)
    let was = was.map(|w| {
        let bx = match layout.built_changed(w.built.as_ref(), w.field.margin) {
            Some(b) => {
                let n = w.near;
                [
                    n[0].min(b[0]),
                    n[1].min(b[1]),
                    n[2].max(b[2]),
                    n[3].max(b[3]),
                ]
            }
            None => w.far,
        };
        (w.field, bx, w.tiles)
    });
    let mut ground = Ground::shaded(
        layout,
        Looks {
            slot,
            stone,
            datum: 0.0,
            reach: quality.open_world.tiles,
        },
        was.as_ref().and_then(|w| w.2.as_deref()),
    );
    if let Some((_, [x0, z0, x1, z1], Some(_))) = &was {
        let pad = client_render::ground::tiles::LAND_DONE_PAD;
        ground
            .tiles
            .reshade(&ground.layout, [x0 - pad, z0 - pad, x1 + pad, z1 + pad]);
    }
    let water = Water::new(&ground.layout, ground.tiles.frame.expect("laid"), 0.0);
    // The grass over the whole land (R-14, `nature.ts`' grass field): its blades; the ground is the tiles'.
    let field = {
        use client_scene::nature::grass::{
            grass_field, recolour_grass, reground_grass, town_grass,
        };
        let l = &ground.layout;
        let painter = l.painter();
        match was {
            // (The grass as it was but round the streets that changed: `changed_streets`.)
            // (`reground_grass` settles the lots' pads in the box too.)
            Some((mut field, [x0, z0, x1, z1], _)) => {
                recolour_grass(&mut field, &painter, x0, z0, x1, z1);
                reground_grass(&mut field, &painter, x0, z0, x1, z1);
                // (The town's lawn made again only where it could differ, as the stage's edited towns', `Relaying`.)
                let was = field.made_for().cloned();
                let rects = was.as_ref().and_then(|was| {
                    let mut rects = client_scene::nature::relaid_changes(was, land)?;
                    rects.push([
                        x0.floor().max(0.0),
                        z0.floor().max(0.0),
                        x1.ceil().min(land.width - 1.0),
                        z1.ceil().min(land.depth - 1.0),
                    ]);
                    Some(rects)
                });
                let change = (was.as_ref().zip(rects.as_deref()))
                    .map(|(was, rects)| client_scene::nature::LawnChange { was, rects });
                town_grass(&mut field, land, None, None, change.as_ref());
                field
            }
            _ => grass_field(land, &painter, l.ring),
        }
    };
    let lawn = client_render::lawn::LawnParts {
        field,
        ground: client_render::lawn::Ground::default(),
        slot,
        pads: None,
    };
    // (No lawns' mask: a land alone has no lots' rooms to keep its flowers out of.)
    let mut plants = Plants::new(&mut ground.layout, land, None, &quality, diag, 0.0);
    // (The overview draws every tree whole: no cards.)
    plants.whole = true;
    let mut made = HashMap::new();
    let mut templates = Templates::new();
    for (key, lod) in plants.models() {
        if let Some(t) =
            lot_view::plant_template(&mut scene, &assets, &key, lod == 1, &mut made).await
        {
            plants.set_template(&key, lod, t, &scene);
            templates.insert((key, lod), t);
        }
    }
    roads_into(
        &mut scene,
        land,
        [&or_white("material.road"), &or_white("material.sidewalk")],
        layers,
    );
    let maps = lot_view::maps(&scene, &assets, None).await;
    Ok(Laid {
        ground,
        lawn,
        water,
        plants,
        scene,
        maps,
        templates,
        world,
    })
}

/// How far round a street that changed the land drawn may differ by it alone (m, past its half width): its verges and
/// the ground settled under it (`LAND_DONE_PAD`).
const NEAR: f64 = client_render::ground::tiles::LAND_DONE_PAD;

/// The land drawn before, for one with other streets (step 2's edits): its grass and ground's tiles taken on, made
/// again only where they may differ.
struct Was {
    /// Round the streets that changed, by `NEAR`, and by the grass's reach (`changed_streets`).
    near: [f64; 4],
    far: [f64; 4],
    field: client_scene::nature::grass::GrassField,
    built: Option<client_scene::nature::BuiltField>,
    /// Its tiles as shaded (`Tiles::shaded`).
    tiles: Option<Vec<u8>>,
}

/// Where `new`'s grass may differ from `old`'s (both worlds a land stage drew): None when more than the streets changed
/// (the land, its lots, its zones: the grass made whole again); else the box round the streets that differ (none: an
/// empty box), grown by `margin`, the grass's reach past the town, as a street moves the town's edge that the grass
/// fades out from.
fn changed_streets(old: &WorldStructure, new: &WorldStructure, margin: f64) -> Option<[f64; 4]> {
    let (a, b) = (old.meta.as_ref()?, new.meta.as_ref()?);
    let same = (old.width, old.depth, old.storey_depth) == (new.width, new.depth, new.storey_depth)
        && old.plots == new.plots
        && (
            &a.kind, &a.seed, &a.world, &a.zones, &a.pads, &a.relief, &a.greens,
        ) == (
            &b.kind, &b.seed, &b.world, &b.zones, &b.pads, &b.relief, &b.greens,
        )
        && (&a.areas, &a.centre, &a.paving, &a.places)
            == (&b.areas, &b.centre, &b.paving, &b.places);
    if !same {
        return None;
    }
    let mut bx = [
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    ];
    let mut grow = |[x0, z0, x1, z1]: [f64; 4]| {
        bx = [bx[0].min(x0), bx[1].min(z0), bx[2].max(x1), bx[3].max(z1)];
    };
    // The land's tiles a street settled the land under (a settle digs and fills by the streets).
    match (&a.land, &b.land) {
        (Some(la), Some(lb)) if la != lb => {
            let head = |l: &client_base::protocol_town::LandFile| {
                [
                    l.cell,
                    l.cols,
                    l.rows,
                    l.tile,
                    l.h.len() as f64,
                    l.wl.len() as f64,
                ]
            };
            if head(la) != head(lb)
                || (&la.cover, &la.seeded) != (&lb.cover, &lb.seeded)
                || la.flow.is_some() != lb.flow.is_some()
            {
                return None;
            }
            let across = (la.cols / la.tile).ceil().max(1.0) as usize;
            let side = la.tile * la.cell;
            let flows = |l: &client_base::protocol_town::LandFile, k: usize| {
                l.flow.as_ref().and_then(|f| f.get(k)).cloned()
            };
            for k in 0..la.h.len() {
                if la.h[k] != lb.h[k] || la.wl[k] != lb.wl[k] || flows(la, k) != flows(lb, k) {
                    let (x, z) = ((k % across) as f64 * side, (k / across) as f64 * side);
                    grow([
                        x - la.cell,
                        z - la.cell,
                        x + side + la.cell,
                        z + side + la.cell,
                    ]);
                }
            }
        }
        (la, lb) if la != lb => return None,
        _ => {}
    }
    let none = Vec::new();
    let (ra, rb) = (
        a.roads.as_ref().unwrap_or(&none),
        b.roads.as_ref().unwrap_or(&none),
    );
    let gone = ra.iter().filter(|r| !rb.contains(r));
    for r in gone.chain(rb.iter().filter(|r| !ra.contains(r))) {
        let reach = r.width / 2.0 + margin;
        for &[x, z] in &r.points {
            grow([x - reach, z - reach, x + reach, z + reach]);
        }
    }
    Some(bx)
}

/// Step 2's streets (a layout's town on the land) as the menus' overview draws them (`townRoadMesh`): the surface in
/// the road's finish, its markings in the plain one over it; nothing for a land with no roads.
fn roads_into(
    scene: &mut Scene,
    land: &WorldStructure,
    [road, walk]: [&client_base::assets_types::MaterialEntry; 2],
    layers: bool,
) {
    use client_render::gpu::instances::flags;
    use client_render::lot::{Kind, mat};
    if land
        .meta
        .as_ref()
        .and_then(|m| m.roads.as_ref())
        .is_none_or(|r| r.is_empty())
    {
        return;
    }
    let made = client_scene::roads::road_meshes::town_road_mesh(land);
    let surface = scene.surface(Surface::of(road, layers));
    let pavement = scene.surface(Surface::of(walk, layers));
    let plain = scene.surface({
        let mut s = Surface::plain(1.0, 0.0);
        s.flags = mat::PLAIN | mat::FINISH_IN_ALPHA;
        s
    });
    let mut m = [0.0; 16];
    client_scene::math::identity(&mut m);
    for (data, kind, slot) in [
        (Some(made.surface), Kind::Opaque, surface),
        (made.marks, Kind::Decal, plain),
        (made.walk, Kind::Opaque, pavement),
    ] {
        let Some(data) = data else { continue };
        let snorm = |x: f32| (x.clamp(-1.0, 1.0) * 32767.0).round() as i16;
        let colours = data.colors.as_deref();
        let vertices = (0..data.positions.len() / 3)
            .map(|i| client_render::gpu::meshes::Vertex {
                position: [0, 1, 2].map(|k| data.positions[i * 3 + k]),
                normal: [0, 1, 2]
                    .map(|k| snorm(data.normals.get(i * 3 + k).copied().unwrap_or(0.0))),
                slot,
                colour: colours.map_or([255; 4], |c| [0, 1, 2, 3].map(|k| c[i * 4 + k])),
                uv: [0, 1].map(|k| data.uvs.get(i * 2 + k).copied().unwrap_or(0.0)),
            })
            .collect();
        let indices = match data.indices {
            client_scene::geometry::Indices::U16(i) => i.into_iter().map(u32::from).collect(),
            client_scene::geometry::Indices::U32(i) => i,
        };
        if let Some(t) = scene.mesh(kind, vertices, indices) {
            scene.place(t, &m, flags::SHOWN | flags::NO_LAMPS);
        }
    }
}

/// The ground's rows (`groundDepth`: a town with storeys above has its ground's rows first).
fn depth_of(world: &WorldStructure) -> f64 {
    client_base::storeys::ground_depth(&client_base::storeys::StoreyLayout {
        depth: world.depth,
        storey_depth: world.storey_depth,
        ..Default::default()
    })
}

#[cfg(test)]
mod tests {
    use super::changed_streets;
    use client_base::protocol_world::WorldStructure;
    use serde_json::json;

    fn world(roads: serde_json::Value, zones: serde_json::Value) -> WorldStructure {
        let m = json!({ "positions": [], "normals": [], "uvs": [], "indices": [] });
        serde_json::from_value(json!({
            "version": 0, "lotVersion": 0, "mode": "living", "width": 400, "depth": 300, "objects": [], "sims": [],
            "households": [], "plots": [], "exits": [], "rooms": [], "walls": [], "openings": [],
            "meta": { "roads": roads, "zones": zones },
            "meshes": { "walls": m, "wallsLow": m, "floors": m }
        }))
        .expect("a world")
    }

    #[test]
    fn the_grass_is_made_again_round_the_streets_that_changed_only() {
        let a = json!({ "points": [[0, 10], [100, 10]], "width": 8, "ends": ["out", "out"] });
        let b = json!({ "points": [[200, 50], [200, 150]], "width": 6, "ends": ["join", "dead"] });
        let old = world(json!([a]), json!([]));
        // A street drawn: the box round it, grown by its half width and the margin.
        let bx =
            changed_streets(&old, &world(json!([a, b]), json!([])), 10.0).expect("streets alone");
        assert_eq!(bx, [187.0, 37.0, 213.0, 163.0]);
        // Nothing changed: an empty box.
        let same = changed_streets(&old, &world(json!([a]), json!([])), 10.0).expect("the same");
        assert!(same[2] < same[0]);
        // More than the streets: made whole.
        let zone = json!([{ "kind": "woods", "poly": [[0, 0], [10, 0], [10, 10]] }]);
        assert_eq!(changed_streets(&old, &world(json!([a]), zone), 10.0), None);
    }
}
