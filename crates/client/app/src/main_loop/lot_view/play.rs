//! The game played in the lot view (G-10): `client_game::session::Session` fed with the simulation's deliveries, the
//! player's keys and clicks and the frames, and what it asks for (`Effect`) performed on the bridge, the camera, the
//! lot and the saves. The picture's read-backs the session wants in the same frame (`Seen`) are the lot view's:
//! the camera's rays and projections, the residents' heads, the things' boxes.
//!
//! In a bench build the session's hooks are put up too (`HOOKS`: `__osw`, `__send`, `__world`, `__controls`...,
//! `render-plan/hooks.md`), answered with the session's own JSON.

use super::{LotView, residents};
use crate::main_loop::sound;
use client_base::content_index::Content;
use client_base::lens::WALL_HEIGHT;
use client_base::protocol_town::PlotKind;
use client_base::protocol_ui::{Lifespan, SocialEvent, SocialOption};
use client_base::render_types::WallMode;
use client_base::saves_rules::{SaveMeta, SaveRecord};
use client_base::settings::Settings;
use client_base::snapshot_layout::SnapshotLayout;
use client_base::storeys::{StoreyLayout, storey_of_row, storey_row};
use client_game::bridge::{Delivery, SimBridge, Status, World};
use client_game::director::{Director, Snap};
use client_game::input::{Handlers, PointerInput};
use client_game::overlays::{Bubbles, RoomTags};
use client_game::persist::Saves;
use client_game::session::keys::Key;
use client_game::session::{Effect, Pick, Seen, Session, Start};
use client_game::walk::WalkMode;
use client_logic::keys::KeyPress;
use client_render::contents::PlotView;
use client_render::frame::Renderer;
use client_render::interact::marker::emotion_mood;
use client_render::interact::pick::{
    Building, Ground, PickBox, Picker, Storeys, building_at, lot_walls_height, rect_footprint,
};
use client_scene::camera::{CameraWorld, PlayCamera};
use client_scene::nature::LandscapeLayout;
use client_scene::street::town_buildings::STOREY as TOWN_STOREY;
use client_web::events::{ALT, CTRL, Input, META, PointerKind, SHIFT};
use client_web::worker::{self, Link};
use std::cell::RefCell;
use std::rc::Rc;

/// The save a game was opened from (None: a bench save, a game of its own).
#[derive(Clone)]
pub struct Opened {
    pub meta: SaveMeta,
    pub game: String,
}

/// What a session is made with, kept from the lot view's start.
pub struct Setup {
    /// The page's address (the voices' files are fetched against it).
    pub page: String,
    pub settings: Settings,
    pub saves: Saves,
    pub link: Link,
    pub wake: Rc<dyn Fn()>,
}

/// An answer that came off the frame.
enum Done {
    Events(Vec<SocialEvent>),
    Social(f64, Result<Vec<SocialOption>, String>),
    /// A save written (or not): an autosave; the hook call waiting for it and the slot.
    Saved(bool, Option<u32>, Result<String, String>),
    Text(Result<String, String>),
    /// A debug report kept (where), or why not.
    Report(Result<String, String>),
}

/// The pointer's gestures given to the session (`input.ts`' handlers in `session.ts`).
struct Hands<'a> {
    s: &'a mut Session,
    seen: &'a dyn Seen,
}

impl Handlers for Hands<'_> {
    fn click(&mut self, x: f64, y: f64) {
        self.s.click(x, y, self.seen);
    }
    fn hover(&mut self, x: f64, y: f64) {
        self.s.hover(x, y, self.seen);
    }
    fn leave(&mut self) {
        self.s.leave();
    }
    fn press(&mut self, x: f64, y: f64) -> bool {
        self.s.press(x, y, self.seen)
    }
    fn release(&mut self, x: f64, y: f64, moved: bool) {
        self.s.release(x, y, moved, self.seen);
    }
    fn cancel(&mut self) -> bool {
        self.s.cancel()
    }
    fn abort(&mut self) {
        self.s.abort();
    }
}

pub struct Play {
    pub session: Session,
    /// The newest snapshot's header and residents' rows, copied each frame (the director and walk mode read them).
    pub snap: Rc<Snap>,
    pointer: PointerInput,
    /// The speech and thought bubbles and Build mode's room tags over the picture (G-12), and the content they name.
    pub bubbles: Bubbles,
    pub rooms: RoomTags,
    content: Rc<Content>,
    inbox: Rc<RefCell<Vec<Done>>>,
    wake: Rc<dyn Fn()>,
    saves: Saves,
    pub link: Link,
    /// Build mode's Land tab (U-07E): the land mode, what the session asked of it.
    pub land: super::land::Tab,
    /// The walls and the storey the session has in view, the resident under the marker, the thing in hand.
    pub walls: WallMode,
    pub storey: f64,
    selected: Option<f64>,
    held: Option<f64>,
    /// A glide under way lands on this resident.
    glide: Option<f64>,
    /// The town's stream was told quiet once.
    settled: bool,
    /// The bench held the game still.
    frozen: bool,
    /// The newest frame's time (ms on the frame callback's clock): when an event or a hook's call happened.
    pub clock: f64,
    /// The session's share of a frame (ms): a running mean, and the most.
    pub ms: [f64; 2],
    /// Interface sounds asked for so far.
    sounds: u32,
    /// The world the sound last took in (`sound::Hub::set_world`), and the lot in view then.
    sound_world: Option<(Rc<World>, Option<[f64; 4]>)>,
    /// The director's shots, walk mode's views and steers performed (G-12's counts in `__gameStats`).
    shots: u32,
    walk_views: u32,
    steers: u32,
    /// Build mode's previews as last shown (`BuildPreview::rev`), and a thing moved, kept hidden where it stood until
    /// the next world (its id, and the worlds taken in by then).
    build_rev: u64,
    kept: Option<(f64, u32)>,
    /// Build mode's previews put on the lot: how many times, the mean and the most (ms).
    shows: (u32, f64, f64),
    /// The residents' voices (ML-05).
    pub voices: super::voices::Voices,
    /// The blueprints the session asked for, for Build mode's screens to keep or build (U-04, `pictures.rs`).
    pub blueprint_asks: Rc<RefCell<Vec<BlueprintAsk>>>,
    /// A debug report asked for off the frame (its note), taken at the next frame.
    report_asked: Option<String>,
}

/// A blueprint asked for: the simulation's answer for one to keep under its name, or one kept to build (its id).
pub enum BlueprintAsk {
    Saved(String, Result<String, String>),
    Build(String),
}

/// A roof's height (m) over a house's top storey, at most, for a click on it (`buildingAt`).
const PICK_ROOF: f64 = 4.0;

/// What the lot view shows the session of the picture.
struct SeenLot<'a> {
    snap: &'a [f32],
    layout: &'a SnapshotLayout,
    camera: &'a PlayCamera,
    folk: Folk<'a>,
    boxes: &'a [PickBox],
    /// The food and dishes' boxes (`ItemLayer.placed`).
    items: &'a [PickBox],
    /// The plot's view as drawn (None: no lot yet): the storey a pick meets.
    view: Option<PlotView>,
    css: (f64, f64),
    town: f64,
    /// The world drawn: its lots' houses for `building_at`.
    world: Option<&'a World>,
}

impl Seen for SeenLot<'_> {
    fn snapshot(&self) -> Option<(&[f32], &SnapshotLayout)> {
        (!self.snap.is_empty()).then_some((self.snap, self.layout))
    }

    fn pick(&self, x: f64, y: f64) -> Pick {
        let (o, d) = self.camera.camera.ray(x, y, self.css.0, self.css.1);
        let storeys: &dyn Storeys = match &self.view {
            Some(v) => v,
            None => &Ground,
        };
        let hit = Picker::default().pick(o, d, storeys, self.boxes, self.items);
        Pick {
            ground: hit.ground.map(|g| [g.x, g.z]),
            object_id: hit.object_id,
            item_id: hit.item_id.flatten(),
        }
    }

    fn sim_head(&self, row: usize) -> Option<[f64; 3]> {
        self.folk.0?.head(row)
    }

    fn project(&self, x: f64, y: f64, z: f64) -> Option<[f64; 2]> {
        self.camera.camera.project(x, y, z, self.css.0, self.css.1)
    }

    fn sim_spot(&self, id: f64) -> Option<[f64; 2]> {
        let row = id as usize;
        let head = self.folk.0.and_then(|l| l.head(row));
        head.map(|h| [h[0], h[2]]).or_else(|| self.folk.stands(row))
    }

    fn camera_target(&self) -> [f64; 3] {
        let t = &self.camera.orbit.target;
        [t.x, t.y, t.z]
    }

    fn town_blend(&self) -> f64 {
        self.town
    }

    fn ray(&self, x: f64, y: f64) -> Option<([f64; 3], [f64; 3])> {
        (self.css.0 > 0.0).then(|| self.camera.camera.ray(x, y, self.css.0, self.css.1))
    }

    /// `PCR.buildingAt`: each other lot's house a prism from its lowest corner's ground to its walls and a roof
    /// over the highest; None where the viewed lot's own ground is nearer.
    fn building_at(&self, x: f64, y: f64) -> Option<f64> {
        let world = self.world?;
        let (o, d) = self.ray(x, y)?;
        let view = self.view.as_ref().map(|v| v.plot);
        let looks = world.meta.as_ref().and_then(|m| m.lot_looks.as_ref());
        let ground = |x: f64, z: f64| self.folk.land(x, z).unwrap_or(0.0);
        let houses: Vec<_> = world
            .plots
            .iter()
            .enumerate()
            .filter(|(_, p)| view.is_none_or(|v| v[0] != p.x || v[1] != p.z))
            .filter_map(|(i, p)| {
                let [x0, z0, x1, z1] = p.house?;
                let g = [
                    ground(x0, z0),
                    ground(x1, z0),
                    ground(x1, z1),
                    ground(x0, z1),
                ];
                let look = (p.public || p.kind == Some(PlotKind::Flats))
                    && looks.is_some_and(|l| l.contains_key(&(i as u32)));
                let tall = lot_walls_height(p.storeys, look, WALL_HEIGHT, TOWN_STOREY);
                let (low, high) = g
                    .iter()
                    .fold((f64::MAX, f64::MIN), |(a, b), &h| (a.min(h), b.max(h)));
                Some((
                    p.id,
                    rect_footprint(x0, z0, x1, z1),
                    low - 0.5,
                    high + tall + PICK_ROOF,
                ))
            })
            .collect();
        let buildings: Vec<Building> = houses
            .iter()
            .map(|(plot, f, y0, y1)| Building {
                plot: *plot,
                footprint: f,
                y0: *y0,
                y1: *y1,
            })
            .collect();
        // (The viewed lot's own ground, nearer than a building: what was meant is there.)
        let near = view.filter(|_| d[1] < -1e-6).and_then(|[vx, vz, w, dd]| {
            let t = -o[1] / d[1];
            let (gx, gz) = (o[0] + d[0] * t, o[2] + d[2] * t);
            (gx >= vx && gx <= vx + w && gz >= vz && gz <= vz + dd).then_some(t)
        });
        building_at(o, d, &buildings, near)
    }
}

/// What the lot shows the world's sound (`client_audio::feed::View`): the camera's projection, the residents' heads and
/// strides, the garden birds, the gust at the camera's target (worked out beforehand), the doors and gates heard.
struct HearLot<'a> {
    camera: &'a PlayCamera,
    folk: Folk<'a>,
    css: (f64, f64),
    birds: Option<&'a mut super::BirdLife>,
    gust: f64,
    doors: &'a mut Vec<client_base::render_types::DoorSound>,
}

impl client_audio::feed::View for HearLot<'_> {
    fn project(&self, x: f64, y: f64, z: f64) -> Option<[f64; 2]> {
        self.camera.camera.project(x, y, z, self.css.0, self.css.1)
    }

    fn sim_head(&self, row: usize) -> Option<[f64; 3]> {
        self.folk.0?.head(row)
    }

    fn sim_stride(&self, row: usize) -> Option<client_base::render_types::SimStride> {
        let (phase, rate, gear, bare) = self.folk.0?.stride(row)?;
        Some(client_base::render_types::SimStride {
            phase,
            rate,
            gear: gear as f64,
            bare,
        })
    }

    fn door_sounds(&mut self) -> Vec<client_base::render_types::DoorSound> {
        std::mem::take(self.doors)
    }

    fn birds(&mut self) -> Vec<client_base::render_types::SeenBird> {
        self.birds
            .as_mut()
            .map_or_else(Vec::new, |b| b.heard().to_vec())
    }

    fn bird_sings(&mut self, id: u32, seconds: f64) {
        if let Some(b) = self.birds.as_mut() {
            b.sings(id, seconds);
        }
    }

    fn gust(&self, _x: f64, _z: f64) -> f64 {
        self.gust
    }

    fn screen(&self) -> (f64, f64) {
        self.css
    }

    fn camera(&self) -> ([f64; 3], f64) {
        let o = &self.camera.orbit;
        ([o.target.x, o.target.y, o.target.z], o.radius)
    }
}

/// The residents as the camera follows them (`CameraWorld`): a head while drawn, else where they stand, on the
/// ground whatever storey's rows the simulation has them on; and the landscape's ground (`groundY`), drawn that much
/// lower (the focus lot's pad: the datum the land and the street are drawn lower by).
pub(super) struct Folk<'a>(
    pub Option<&'a residents::Life>,
    pub Option<StoreyLayout>,
    pub Option<(&'a LandscapeLayout<'static>, f64)>,
);

impl Folk<'_> {
    pub(super) fn of<'a>(
        life: Option<&'a residents::Life>,
        world: Option<&World>,
        land: Option<(&'a LandscapeLayout<'static>, f64)>,
    ) -> Folk<'a> {
        Folk(
            life,
            world.map(|w| StoreyLayout {
                depth: w.depth,
                storey_depth: w.storey_depth,
                storeys: w.storeys,
                basement: w.basement,
            }),
            land,
        )
    }

    /// Where resident row `index` stands (x, z on the ground's rows).
    fn stands(&self, index: usize) -> Option<[f64; 2]> {
        let (x, z) = self.0?.spot(index)?;
        let rows = self.1.as_ref()?;
        Some([x, z - storey_row(rows, storey_of_row(rows, z))])
    }
}

impl LotView {
    /// The landscape as the camera reads it (`Folk`): its layout and how much lower it is drawn.
    fn land_seen(&self) -> Option<(&LandscapeLayout<'static>, f64)> {
        let lower = self.drawn_lower();
        self.ground.as_ref().map(|g| (&g.layout, lower))
    }
}

impl CameraWorld for Folk<'_> {
    fn head(&self, index: usize, out: &mut [f64; 3]) -> bool {
        self.0
            .and_then(|l| l.head(index))
            .map(|h| *out = h)
            .is_some()
    }

    fn spot(&self, index: usize, out: &mut [f64; 3]) -> bool {
        self.stands(index)
            .map(|[x, z]| *out = [x, 0.0, z])
            .is_some()
    }

    fn land(&self, x: f64, z: f64) -> Option<f64> {
        self.2.map(|(l, lower)| l.height_at(x, z) - lower)
    }

    fn height_field(&self) -> bool {
        self.2.is_some_and(|(l, _)| l.height_field().is_some())
    }
}

/// The frame's delivery handed to the session; the session is made once the simulation is ready and the content is
/// in, and hears what came before it (`early`) first.
#[allow(clippy::too_many_arguments)]
pub(super) fn deliver(
    game: &mut Option<Play>,
    early: &mut Vec<Delivery>,
    content: &Option<Rc<Content>>,
    bridge: &SimBridge,
    d: &Delivery,
    setup: &Setup,
    opened: Option<&Opened>,
    now: f64,
) {
    if let Some(shut) = &d.curtains {
        // (Those drawn or opened since the last are heard on the world's next update.)
        let shut = shut.iter().map(|id| *id as i32).collect();
        sound::with(|h| h.curtains(&shut));
    }
    let Some(g) = game else {
        // (Kept until the session is there to hear it.)
        early.push(Delivery {
            lamps: d.lamps.clone(),
            curtains: d.curtains.clone(),
            items: d.items.clone(),
            world: d.world.clone(),
            ui: d.ui.clone(),
            errors: d.errors.clone(),
            fatal: d.fatal.clone(),
        });
        let (Some(content), Status::Running) = (content, bridge.status()) else {
            return;
        };
        let Some((layout, catalog, saved_speed)) =
            bridge.ready(|r| (r.layout.clone(), r.catalog.clone(), r.saved_speed))
        else {
            return;
        };
        let Setup {
            page,
            settings,
            saves,
            link,
            wake,
        } = setup;
        let household = opened.map(|o| o.meta.household.clone());
        let mut session = Session::new(
            Start {
                content: content.clone(),
                catalog,
                saved_speed,
                household: household.unwrap_or_default(),
                game_id: opened.map_or_else(client_game::persist::uuid, |o| o.game.clone()),
                // (A bench save is a state the tests wrote: it keeps its own free will as it opens.)
                state_page: opened.is_none(),
            },
            settings,
            now,
        );
        session.autosave_thumbnail(opened.and_then(|o| o.meta.thumbnail.clone()));
        // The director and walk mode (G-12), on the snapshot's rows the frame keeps.
        let snap = Snap::new(layout);
        let mut director = Director::new(snap.clone(), &content.socials, Box::new(super::dice));
        director.set_pace(settings.director_pace, settings.reduced_motion);
        session.director = Box::new(director);
        session.walk = Box::new(WalkMode::new(snap.clone()));
        let land = super::land::Tab::default();
        session.land = Box::new(super::land::Adapter(land.queue.clone()));
        for d in early.drain(..) {
            session.deliver(&d);
        }
        #[cfg(feature = "bench")]
        link.to_shell(&worker::ToShell::Hooks(HOOKS.map(String::from).to_vec()));
        // (The Land tab's `__land` and the street's reads, `land.rs`.)
        #[cfg(feature = "bench")]
        link.to_shell(&worker::ToShell::Hooks(
            super::land::HOOKS.map(String::from).to_vec(),
        ));
        *game = Some(Play {
            land,
            walls: session.game.place.wall_mode,
            storey: session.game.place.storey,
            session,
            snap,
            pointer: PointerInput::default(),
            bubbles: Bubbles::default(),
            rooms: RoomTags::default(),
            content: content.clone(),
            inbox: Rc::default(),
            wake: wake.clone(),
            saves: saves.clone(),
            link: link.clone(),
            selected: None,
            held: None,
            glide: None,
            settled: false,
            frozen: false,
            clock: now,
            ms: [0.0; 2],
            sounds: 0,
            blueprint_asks: Rc::default(),
            report_asked: None,
            sound_world: None,
            shots: 0,
            walk_views: 0,
            steers: 0,
            build_rev: 0,
            kept: None,
            shows: (0, 0.0, 0.0),
            voices: super::voices::Voices::new(content.clone(), page, wake.clone()),
        });
        return;
    };
    g.clock = now;
    g.session.at(now);
    g.session.deliver(d);
}

impl Play {
    /// The newest snapshot's rows the session reads (the header and the residents'), kept for the frame.
    pub fn keep(&mut self, curr: &[f32]) {
        self.snap.keep(curr);
    }

    /// The game saved (`store`): the simulation's state asked for, the record written; an autosave into the older
    /// of the game's two slots. (The picture is the opened save's: capturing one is R-20's.)
    fn save(
        &mut self,
        bridge: &SimBridge,
        name: String,
        id: String,
        auto: bool,
        hook: Option<u32>,
    ) {
        let data = bridge.request_save();
        let began = worker::now();
        let meta = self
            .session
            .save_meta(&name, &id, auto, None, js_sys::Date::now());
        let (saves, inbox, wake) = (self.saves.clone(), self.inbox.clone(), self.wake.clone());
        wasm_bindgen_futures::spawn_local(async move {
            let written = async {
                let mut meta = meta;
                if auto {
                    let game = meta.game.clone().unwrap_or_default();
                    (meta.id, meta.name) = saves.autosave_slot(&game, &meta.household).await?;
                }
                let id = meta.id.clone();
                let data = data.await?;
                saves.write(&SaveRecord { meta, data }).await?;
                crate::debug::span("save", began, || Some(id.clone()));
                Ok(id)
            }
            .await;
            inbox.borrow_mut().push(Done::Saved(auto, hook, written));
            wake();
        });
    }
}

impl LotView {
    /// The world's sound (AU-03): the structure when it changed, then the frame's look at the lot, the residents and
    /// the street.
    fn hear(&mut self, g: &mut Play, now: f64) {
        use client_audio::feed::{Game, WorldView};
        // (New game's town stage is silent: the world's sound starts in the game, as the TS's menu scene had none.)
        if !sound::ready() || self.stage.is_some() {
            // (Not kept for when sound comes up: they would all play at once.)
            self.doors_heard.clear();
            return;
        }
        // (A world that changed only in what the sound does not read, the cars or the residents, is not taken in
        // again: the same parts make the same sounds.)
        if let Some(world) = &self.world
            && let Some((w, v)) = &mut g.sound_world
            && !Rc::ptr_eq(w, world)
            && *v == self.viewing
            && sounds_alike(w, world)
        {
            *w = world.clone();
        }
        if let (Some(world), Some(content)) = (&self.world, &self.content)
            && g.sound_world
                .as_ref()
                .is_none_or(|(w, _)| !Rc::ptr_eq(w, world))
        {
            let view = self
                .viewing
                .map(|[x, z, w, d]| client_base::render_types::ViewRect { x, z, w, d });
            let layout = StoreyLayout {
                depth: world.depth,
                storey_depth: world.storey_depth,
                storeys: world.storeys,
                basement: world.basement,
            };
            let rooms: &[u16] = &world.rooms;
            let view_of = WorldView {
                version: world.version,
                width: world.width,
                depth: world.depth,
                layout,
                rooms,
                objects: &world.objects,
                floors: world.floors.as_ref().map(|f| f.as_slice()),
                meta: world.meta.as_deref(),
            };
            if sound::with(|h| h.set_world(content, &view_of, view)).is_some() {
                g.sound_world = Some((world.clone(), self.viewing));
            }
        }
        let (target, _) = {
            let o = &self.play.orbit;
            ([o.target.x, o.target.z], o.radius)
        };
        let gust = sound::with(|h| h.gust(now, target[0], target[1])).unwrap_or(0.0);
        let lower = self.drawn_lower();
        let mut view = HearLot {
            camera: &self.play,
            folk: Folk::of(
                self.life.as_ref(),
                self.world.as_deref(),
                self.ground.as_ref().map(|g| (&g.layout, lower)),
            ),
            css: self.build.css(),
            birds: self.birds.as_mut(),
            gust,
            doors: &mut self.doors_heard,
        };
        let game = Game {
            speed: g.session.game.clock.speed,
            town_open: g.session.game.live.town_open,
            storey: g.session.game.place.storey,
        };
        let rows = g.snap.rows.borrow();
        sound::with(|h| {
            h.frame(
                &g.session.settings,
                &rows,
                &g.snap.layout,
                now,
                game,
                &mut view,
            )
        });
    }

    fn seen<'a>(&'a self, snap: &'a [f32], layout: &'a SnapshotLayout) -> SeenLot<'a> {
        SeenLot {
            snap,
            layout,
            camera: &self.play,
            folk: Folk::of(self.life.as_ref(), self.world.as_deref(), self.land_seen()),
            boxes: self.build.boxes(),
            items: self.contents.as_ref().map_or(&[], |c| &c.item_boxes),
            view: self.view.clone(),
            css: self.build.css(),
            town: self.town.0,
            world: self.world.as_deref(),
        }
    }

    /// The player's input to the game (before the camera's): keys, clicks apart from drags, being here.
    pub(super) fn play_event(&mut self, event: &Input) {
        let Some(mut g) = self.game.take() else {
            return;
        };
        // (On the frames' clock, as every time the session keeps: the newest frame's.)
        g.session.at(g.clock);
        {
            let rows = g.snap.rows.borrow();
            let seen = self.seen(&rows, &g.snap.layout);
            let s = &mut g.session;
            let (w, h) = self.build.css();
            // (Alt and Shift as the event has them: Build mode's eyedropper and free snap.)
            if let Input::Pointer { mods, .. } | Input::Key { mods, .. } = event {
                s.modifiers(mods & ALT != 0, mods & SHIFT != 0);
            }
            match event {
                Input::Pointer { kind, x, y, .. } => {
                    match kind {
                        PointerKind::Down => s.input(),
                        PointerKind::Move => s.moved(),
                        _ => {}
                    }
                    // Walk mode: a drag looks round (the camera's own orbit is off meanwhile).
                    match kind {
                        PointerKind::Down => s.walk_pointer(Some(true), *x, *y),
                        PointerKind::Up | PointerKind::Cancel => {
                            s.walk_pointer(Some(false), *x, *y)
                        }
                        PointerKind::Move => s.walk_pointer(None, *x, *y),
                        _ => {}
                    }
                    g.pointer.event(event, &mut Hands { s, seen: &seen });
                }
                Input::Wheel { .. } => s.input(),
                Input::Key {
                    down,
                    key,
                    repeat,
                    mods,
                    editable,
                    ..
                } => {
                    if *down {
                        s.input();
                        s.key(&Key {
                            press: KeyPress {
                                key: key.clone(),
                                ctrl_key: mods & CTRL != 0,
                                meta_key: mods & META != 0,
                                alt_key: mods & ALT != 0,
                                shift_key: mods & SHIFT != 0,
                            },
                            repeat: *repeat,
                            editable: *editable,
                            // (The focus is the page's until the screens' mirror has it: U-03.)
                            on_scene: true,
                            on_button: false,
                        });
                    }
                    // (Walk mode hears every key, down and up: its own move it, F uses.)
                    let typed = *repeat || mods & (CTRL | META | ALT) != 0 || *editable;
                    let shift = mods & SHIFT != 0;
                    s.walk_key(key, *down, typed, shift, [w / 2.0, h / 2.0], &seen);
                }
                Input::Focus(false) => {
                    g.pointer.event(event, &mut Hands { s, seen: &seen });
                    g.session.walk_blur();
                }
                Input::Visible(on) => {
                    s.visible(*on);
                    g.voices.hidden = !*on;
                }
                _ => {}
            }
        }
        self.perform(&mut g, None);
        // (Before the camera hears this event: a press Build mode took has taken the left button from it, as
        // `setLeftDragCamera` does in the TS's own handler. Left to the frame, the press had begun a turn already and
        // the camera went round while a wall was drawn.)
        // (Likewise a press the Land tab took: the brush strokes and the camera stays, the TS's `LandMode.press`.)
        let held = g.land.queue.borrow().held;
        if let Some(p) = g.session.build.preview()
            && (p.left_drag && !held) != (self.play.orbit.buttons.len() == 3)
        {
            self.play.set_left_drag(p.left_drag && !held);
        }
        self.game = Some(g);
    }

    /// The session's share of the frame, once the lot is on screen: the reveal, the answers that came, the hover,
    /// the frame's rules, and what they asked for performed. Whether a timer of its is running.
    pub(super) fn play_frame(&mut self, now: f64, renderer: &mut Renderer) -> bool {
        let Some(mut g) = self.game.take() else {
            return false;
        };
        let began = worker::now();
        g.clock = now;
        g.session.at(now);
        // The player's camera sensitivity, as applied (`configure`): turning, panning and the wheel.
        self.play
            .set_sensitivity(g.session.settings.camera_sensitivity);
        if !g.session.revealed() {
            // (A benchmark runs at its own speed: `BENCH.speed`.)
            g.session.reveal(self.bench_speed);
            if self.bench_build {
                client_game::state::GameControls::set_mode(
                    &mut g.session,
                    client_game::state::GameMode::Build,
                );
            }
        }
        // The bench's freeze holds the game still as a menu does.
        if renderer.frozen() != g.frozen {
            g.frozen = renderer.frozen();
            g.session.set_menu_pause(g.frozen);
        }
        let answers: Vec<Done> = g.inbox.borrow_mut().drain(..).collect();
        for done in answers {
            match done {
                Done::Events(events) => g.session.journal(events),
                Done::Social(target, options) => g.session.social_options(target, options),
                Done::Text(text) => g.session.reported(text),
                Done::Report(done) => {
                    // (`saveDebugReport`'s toasts.)
                    match &done {
                        Ok(path) => g.session.toast(&format!("Debug report saved: {path}")),
                        Err(why) => {
                            web_sys::console::error_1(
                                &format!("[debug] report failed: {why}").into(),
                            );
                            g.session
                                .toast(&format!("Couldn't save the debug report: {why}"));
                        }
                    }
                    g.session.reported(done);
                }
                Done::Saved(auto, hook, written) => {
                    if let Some(id) = hook {
                        let (ok, json) = match &written {
                            Ok(slot) => (true, format!("{slot:?}")),
                            Err(why) => (false, why.clone()),
                        };
                        g.link.to_shell(&worker::ToShell::Answer { id, ok, json });
                    }
                    g.session.saved(auto, written.map(|_| ()));
                }
            }
        }
        // (The town's files stream as the lot view builds: quiet once nothing is being built.)
        if !g.settled && !self.builds.busy() {
            g.settled = true;
            g.session.stream_settled();
        }
        let more = {
            let rows = g.snap.rows.borrow();
            let seen = self.seen(&rows, &g.snap.layout);
            let s = &mut g.session;
            g.pointer.take_hover(&mut Hands { s, seen: &seen });
            let walking = g.session.walk_frame(now);
            g.session.frame(now, &seen) | walking
        };
        self.perform(&mut g, Some(renderer));
        // (A report asked for by an event or a hook: taken now, with the renderer.)
        if let Some(note) = g.report_asked.take() {
            let l = self.loading.borrow();
            if let Some(bridge) = &l.bridge {
                let at = Report {
                    picture: &mut self.save_picture,
                    shown: self.reported,
                    css: self.build.css(),
                    pose: self.play.pose(),
                    page: &self.setup.page,
                };
                at.take(&mut g, bridge, renderer, note);
            }
        }
        self.hear(&mut g, now);
        let land = self.land_frame(&mut g, now, renderer);
        self.lay_overlays(&mut g, now);
        self.build_preview(&mut g, renderer);
        let speaking = self.speak(&mut g, now);
        // (The director's answers and toasts.)
        self.perform(&mut g, None);
        // The marker over the resident looked at (`setSelectedSim`), in their mood's colour.
        let head = g.selected.and_then(|id| {
            let head = self.life.as_ref()?.head(id as usize)?;
            let mood = g.session.game.people.sim(id)?.emotion.as_deref();
            Some((head, mood.map_or(1, emotion_mood)))
        });
        if self.build.interact.marker != head {
            self.build.interact.marker = head;
            self.build.interact.changed = true;
        }
        let took = worker::now() - began;
        g.ms = [g.ms[0] + (took - g.ms[0]) * 0.05, g.ms[1].max(took)];
        self.game = Some(g);
        more || speaking || land
    }

    /// The residents' voices for the frame (ML-05): whether a line is being made, written or played.
    fn speak(&mut self, g: &mut Play, now: f64) -> bool {
        let Some(content) = self.content.clone() else {
            return false;
        };
        let sim = self
            .loading
            .borrow()
            .bridge
            .as_ref()
            .and_then(|b| b.thread_stats());
        let css = self.build.css();
        let building = self.builds.busy();
        let Play {
            voices,
            session,
            snap,
            bubbles,
            ..
        } = g;
        let rows = snap.rows.borrow();
        let f = client_audio::feed::Frame {
            curr: &rows,
            layout: &snap.layout,
            now,
        };
        let speaking = voices.frame(
            now,
            &f,
            session,
            self.life.as_mut(),
            &self.play,
            css,
            self.world.as_deref(),
            &content,
            sim,
            building,
        );
        // The subtitles: the line in its speaker's bubble while it plays (`settings.subtitles`, the director's).
        for (id, text, ms) in voices.take_said() {
            bubbles.say(id, &text, ms, now);
        }
        speaking
    }

    /// The bubbles and the room tags where this frame draws their residents and rooms; the rooms' tinted floors
    /// handed to the overlays (`setRoomOverlay`) when they changed.
    fn lay_overlays(&mut self, g: &mut Play, now: f64) {
        let (w, h) = self.build.css();
        let camera = &self.play.camera;
        let project = |x: f64, y: f64, z: f64| camera.project(x, y, z, w, h);
        let life = self.life.as_ref();
        let head = |i: usize| life.and_then(|l| l.head(i));
        {
            let rows = g.snap.rows.borrow();
            if !rows.is_empty() {
                let roster = &g.session.game.people.roster;
                g.bubbles.update(
                    now,
                    (&rows, &g.snap.layout),
                    &g.content,
                    roster,
                    &head,
                    &project,
                );
            }
        }
        let on = g.session.room_overlay_on();
        let world = self.world.as_deref().filter(|_| on);
        let rooms = on.then(|| g.session.game.place.rooms.as_slice());
        // (The rooms of the storey drawn.)
        let storey = self.view.as_ref().map_or(0.0, |v| v.storey);
        if g.rooms.set(world, rooms, storey, &g.content) {
            self.build.interact.rooms = g.rooms.tiles.clone();
            self.build.interact.changed = true;
        }
        g.rooms.update(&project);
    }

    /// Build mode's previews (G-11) on the lot when they changed, its effects played, the left drag given to or
    /// taken from the camera, the thing in hand (or just moved) hidden where it stands.
    fn build_preview(&mut self, g: &mut Play, renderer: &mut Renderer) {
        let worlds = g.session.counts.worlds;
        if g.kept.is_some_and(|(_, at)| worlds > at) && !self.builds.busy() {
            g.kept = None;
        }
        let Some(lot) = self.lot.as_mut() else { return };
        if let Some(p) = g.session.build.preview() {
            let effects = std::mem::take(&mut p.effects);
            // (A thing put down elsewhere is hidden where it stood until the lot has the world that moves it.)
            if let Some(id) = p.keep_hidden.take() {
                g.kept = Some((id, worlds));
            }
            if p.rev != g.build_rev {
                g.build_rev = p.rev;
                self.play
                    .set_left_drag(p.left_drag && !g.land.queue.borrow().held);
                let p = p.clone();
                let began = worker::now();
                self.build.show(&renderer.gpu, lot, &p);
                let took = worker::now() - began;
                let (n, mean, most) = g.shows;
                g.shows = (
                    n + 1,
                    mean + (took - mean) / f64::from(n + 1),
                    most.max(took),
                );
                renderer.gate.scene_changed();
            }
            if !effects.is_empty() {
                self.build.play(effects);
            }
        }
        self.build.hold(lot, g.held.or(g.kept.map(|k| k.0)));
    }

    /// What the session asked for, performed in order.
    fn perform(&mut self, g: &mut Play, mut renderer: Option<&mut Renderer>) {
        if !g.session.asked() {
            return;
        }
        let l = self.loading.borrow();
        let Some(bridge) = &l.bridge else { return };
        let mut changed = false;
        for effect in g.session.take() {
            match effect {
                Effect::Send(command) => {
                    g.steers += u32::from(matches!(
                        command,
                        client_base::protocol_command::Command::Steer { .. }
                    ));
                    bridge.send(command);
                }
                Effect::Inspect(id) => bridge.inspect(id),
                Effect::View(region) => {
                    let rect = region.map(|[x0, z0, x1, z1]| [x0, z0, x1 - x0, z1 - z0]);
                    // (The lot view asked for the home's itself as the game opened.)
                    if rect != self.viewing {
                        self.viewing = rect;
                        bridge.set_view(region);
                    }
                }
                Effect::Events => {
                    let (answer, inbox, wake) =
                        (bridge.request_events(), g.inbox.clone(), g.wake.clone());
                    wasm_bindgen_futures::spawn_local(async move {
                        if let Ok(events) = answer.await {
                            inbox.borrow_mut().push(Done::Events(events));
                            wake();
                        }
                    });
                }
                Effect::SocialOptions { actor, target } => {
                    let answer = bridge.request_social_options(actor, target);
                    let (inbox, wake) = (g.inbox.clone(), g.wake.clone());
                    wasm_bindgen_futures::spawn_local(async move {
                        let options = answer.await;
                        inbox.borrow_mut().push(Done::Social(target, options));
                        wake();
                    });
                }
                Effect::ResyncUi => bridge.resync_ui(),
                Effect::Sound(name) => {
                    g.sounds += 1;
                    let (now, settings) = (g.clock, &g.session.settings);
                    sound::with(|h| h.blip(name, now, settings));
                }
                // (Shown on the lot in this frame, nothing built: `LotView::show_storey`.)
                Effect::Storey(storey) => {
                    changed |= g.storey != storey;
                    g.storey = storey;
                }
                Effect::Walls(mode) => {
                    changed |= g.walls != mode;
                    g.walls = mode;
                }
                Effect::Selected(id) => g.selected = id,
                Effect::Follow(id) => self.play.follow_sim(id.map(|id| id as usize)),
                Effect::Focus { x, z } => {
                    let lower = self.drawn_lower();
                    let land = self.ground.as_ref().map(|g| (&g.layout, lower));
                    let folk = Folk::of(self.life.as_ref(), self.world.as_deref(), land);
                    self.play.focus(x, z, &folk);
                    changed = true;
                }
                Effect::FlyTo { x, z } => {
                    self.play.fly_to(x, z);
                    changed = true;
                }
                Effect::GlideTo {
                    x,
                    z,
                    radius,
                    select,
                } => {
                    g.glide = select;
                    self.play
                        .glide_to(x, z, radius, select.map(|id| id as usize));
                    changed = true;
                }
                Effect::WalkView(row) => {
                    g.walk_views += 1;
                    let heading = self.play.set_walk_view(row);
                    if let Some(l) = self.life.as_mut() {
                        l.set_unseen(row);
                    }
                    g.session.walk.looked_from(heading);
                    changed = true;
                }
                Effect::WalkLook { heading, pitch } => {
                    self.play.set_walk_look(heading, pitch);
                    changed = true;
                }
                Effect::Shot(shot) => {
                    g.shots += u32::from(shot.is_some());
                    self.play.set_shot(shot, false, false);
                    changed = true;
                }
                Effect::DetailTight(on) => self.watch.tight = on,
                // (Hiding the thing in hand where it stood is Build mode's: G-11.)
                Effect::Held(id) => g.held = id,
                Effect::HoverTile(tile) => {
                    if self.build.interact.hover != tile {
                        self.build.interact.hover = tile;
                        self.build.interact.changed = true;
                    }
                }
                Effect::Save { name, id, autosave } => g.save(bridge, name, id, autosave, None),
                Effect::Autosave => {
                    let name = g.session.autosave_name();
                    g.save(bridge, name, String::new(), true, None);
                }
                Effect::StateText => {
                    let (answer, inbox, wake) =
                        (bridge.request_save(), g.inbox.clone(), g.wake.clone());
                    wasm_bindgen_futures::spawn_local(async move {
                        let text = answer.await;
                        inbox.borrow_mut().push(Done::Text(text));
                        wake();
                    });
                }
                Effect::Crash(crash) => {
                    let why = format!("The game stopped because of an error: {}", crash.detail);
                    super::super::fatal(&why);
                }
                Effect::Answer {
                    with,
                    from,
                    words,
                    before,
                } => g.voices.answer(with, from, words, before),
                Effect::Conversation { a, b } => g.voices.conversation(a, b, g.clock),
                // A debug report (F8): the view's picture, the state, the rest the report needs (`debug::report`); taken
                // with the frame's renderer (an event's or a hook's effects come without one).
                Effect::Report { note } => match renderer.as_deref_mut() {
                    Some(r) => {
                        let at = Report {
                            picture: &mut self.save_picture,
                            shown: self.reported,
                            css: self.build.css(),
                            pose: self.play.pose(),
                            page: &self.setup.page,
                        };
                        at.take(g, bridge, r, note);
                    }
                    None => {
                        g.report_asked = Some(note);
                        (g.wake)();
                    }
                },
                // The town's stream and the catalog's pictures are the lot view's own builds and R-20's.
                Effect::StreamTown | Effect::CatalogHold(_) | Effect::CatalogAhead => {}
                // Blueprints: the stored ones are Build mode's screens' (U-04, `pictures.rs`).
                Effect::SaveBlueprint { name } => {
                    let (answer, asks, wake) = (
                        bridge.request_blueprint(g.session.game.people.home),
                        g.blueprint_asks.clone(),
                        g.wake.clone(),
                    );
                    wasm_bindgen_futures::spawn_local(async move {
                        let data = answer.await;
                        asks.borrow_mut().push(BlueprintAsk::Saved(name, data));
                        wake();
                    });
                }
                Effect::BuildBlueprint { id } => {
                    g.blueprint_asks.borrow_mut().push(BlueprintAsk::Build(id))
                }
            }
        }
        if let (true, Some(renderer)) = (changed, renderer) {
            renderer.gate.scene_changed();
        }
        if changed || g.session.asked() {
            (g.wake)();
        }
    }

    /// The HUD's turn (U-03): the session as the HUD's game, with what the picture says (`Picture`: the camera's
    /// target and distance, the town view's blend, projections, the residents' spots, the ground's height) and the
    /// session's own read of it (`Seen`, for the town map's dots). None without a session. What the HUD asked of
    /// the session is performed with the session's frame (`play_frame`, after the interface's).
    pub fn hud<R>(
        &mut self,
        canvas: [f32; 2],
        scale: f32,
        f: impl FnOnce(
            &mut Session,
            &client_ui::screens::live::Picture,
            &dyn Seen,
            (
                &client_game::overlays::Bubbles,
                &client_game::overlays::RoomTags,
            ),
            &LotView,
        ) -> R,
    ) -> Option<R> {
        let mut g = self.game.take()?;
        g.session.at(g.clock);
        let out = {
            let rows = g.snap.rows.borrow();
            let seen = self.seen(&rows, &g.snap.layout);
            let land = self.ground.as_ref().map(|l| &l.layout);
            let ground = |x: f64, z: f64| land.map_or(0.0, |l| l.height_at(x, z));
            let project = |x: f64, y: f64, z: f64| seen.project(x, y, z);
            let folk = &seen.folk;
            let spot = |id: f64| {
                let row = id as usize;
                folk.0
                    .and_then(|l| l.head(row))
                    .or_else(|| folk.stands(row).map(|[x, z]| [x, ground(x, z), z]))
            };
            let o = &self.play.orbit;
            let portrait = |id: f64| self.faces.borrow_mut().uv(id);
            let picture = client_ui::screens::live::Picture {
                target: [o.target.x, o.target.z],
                radius: o.radius,
                blend: self.town.0,
                project: &project,
                spot: &spot,
                ground: &ground,
                portrait: &portrait,
                scale,
                canvas,
            };
            f(
                &mut g.session,
                &picture,
                &seen,
                (&g.bubbles, &g.rooms),
                self,
            )
        };
        if g.session.asked() {
            (g.wake)();
        }
        self.game = Some(g);
        Some(out)
    }

    /// The settings as the screens changed them, for the game being played (`applySettings`); the Shading setting
    /// drawn from the next frame (`?look=` wins), as the TS's `configure`. Whether the picture changed.
    pub fn play_settings(&mut self, settings: Settings) -> bool {
        let shading = super::look(&self.setup.page).unwrap_or(settings.shading);
        let changed = std::mem::replace(&mut self.shading, shading) != shading;
        if let Some(g) = &mut self.game {
            g.session.at(g.clock);
            g.session.apply_settings(settings);
            (g.wake)();
        }
        changed
    }

    /// This game's lifespan and whether its residents move on their own (Settings > Gameplay); None without a session.
    pub fn play_this_game(&self) -> Option<(Lifespan, bool)> {
        let clock = &self.game.as_ref()?.session.game.clock;
        Some((clock.lifespan, clock.player_moves))
    }

    /// Settings > Gameplay changed this game's lifespan or moving (`setLifespan`, `setPlayerMoves`).
    pub fn play_set_this_game(&mut self, lifespan: Option<Lifespan>, moves: Option<bool>) {
        use client_game::state::GameControls;
        let Some(mut g) = self.game.take() else {
            return;
        };
        g.session.at(g.clock);
        if let Some(l) = lifespan {
            g.session.set_lifespan(l);
        }
        if let Some(m) = moves {
            g.session.set_player_moves(m);
        }
        self.perform(&mut g, None);
        self.game = Some(g);
    }

    /// A menu holds the game, or lets go of it (the shell's screens, U-06); false without a session yet.
    pub(super) fn play_paused(&mut self, paused: bool) -> bool {
        let Some(mut g) = self.game.take() else {
            return false;
        };
        g.session.at(g.clock);
        g.session.set_menu_pause(paused);
        self.perform(&mut g, None);
        self.game = Some(g);
        true
    }

    /// A glide of the camera's ended: the session hears whom it landed on.
    pub(super) fn play_glided(&mut self) {
        if let Some(g) = &mut self.game {
            let who = g.glide.take();
            g.session.glided(who);
        }
    }

    /// The game's part of a dev play log sample: its day, time and speed, the residents, the simulation's thread.
    #[cfg(feature = "dev")]
    pub fn devlog_sample(&self) -> Option<serde_json::Value> {
        let g = self.game.as_ref()?;
        let c = &g.session.game.clock;
        let sim = self
            .loading
            .borrow()
            .bridge
            .as_ref()
            .and_then(SimBridge::thread_stats);
        Some(
            serde_json::json!({ "day": c.day, "minute": c.minute.floor(), "speed": c.speed,
            "residents": g.session.game.people.sims.len(), "sim": sim }),
        )
    }

    /// The session's counts and its share of a frame, for `__gameStats().session`.
    #[cfg(feature = "bench")]
    pub fn session_stats(&self) -> Option<serde_json::Value> {
        let g = self.game.as_ref()?;
        let mut stats = g.session.stats();
        stats["frameMs"] = serde_json::json!({ "mean": g.ms[0], "most": g.ms[1] });
        stats["sounds"] = g.sounds.into();
        stats["sound"] = sound::with(|h| h.stats()).unwrap_or_default();
        stats["voices"] = g.voices.json(&g.session, self.life.as_ref());
        stats["storey"] = g.storey.into();
        let (w, h) = self.build.css();
        let on_screen = |[x, y]: [f64; 2]| x >= 0.0 && y >= 0.0 && x < w && y < h;
        stats["overlays"] = serde_json::json!({
            "bubbles": g.bubbles.shown().count(),
            "bubblesOnScreen": g.bubbles.shown().filter(|b| on_screen(b.at)).count(),
            "bubbleAt": g.bubbles.shown().map(|b| b.at).find(|at| on_screen(*at)),
            "bubbleKeys": g.bubbles.shown().map(|b| b.key.clone()).collect::<Vec<_>>(),
            "bubbleTexts": g.bubbles.shown().filter(|b| !b.text.is_empty()).map(|b| b.text.clone()).collect::<Vec<_>>(),
            "bubbleGeneration": g.bubbles.generation,
            "roomTags": g.rooms.tags.len(),
            "roomTiles": g.rooms.tiles.len(),
            "roomTagsShown": g.rooms.tags.iter().filter(|t| t.at.is_some()).count(),
            "roomGeneration": g.rooms.generation,
        });
        stats["shots"] = g.shots.into();
        stats["walkViews"] = g.walk_views.into();
        stats["steers"] = g.steers.into();
        stats["walking"] = g.session.game.people.walking.into();
        stats["watching"] = g.session.game.live.watching.into();
        // (The lot's builds give the frame a turn between their pieces, R-19: the last build's.)
        stats["buildTurns"] = self.build_ms.1.into();
        // (Whether the lot, the street or the plants are still being built: what `room.mjs` waits on.)
        stats["busy"] = self.busy().into();
        let (n, mean, most) = g.shows;
        stats["buildShows"] = serde_json::json!({ "count": n, "mean": mean, "most": most });
        Some(stats)
    }

    /// The bench's run at `speed` (`benchTime.ts` `run`'s `setSpeed`): the session's, and the simulation's at once
    /// (before the run's first ticks are asked for).
    #[cfg(feature = "bench")]
    pub fn set_speed(&mut self, speed: f64) {
        if let Some(g) = &mut self.game {
            // (The bench's freeze let go at once, not at the session's next frame: the run's first ticks run.)
            g.frozen = false;
            g.session.set_menu_pause(false);
            client_game::state::GameControls::set_speed(&mut g.session, speed);
        }
        if let Some(bridge) = &self.loading.borrow().bridge {
            bridge.send(client_base::protocol_command::Command::SetSpeed { speed });
        }
    }

    /// Fixed-step playback's start (`restartClocks`): what moves by a clock of its own (the residents' and the
    /// things' clips, the birds) from 0, so the same frames from the same state move the same.
    #[cfg(feature = "bench")]
    pub fn restart_clocks(&mut self) {
        if let Some(life) = &mut self.life {
            life.restart_clock();
        }
        if let Some(c) = &mut self.contents {
            c.objects.motion.restart_clock();
        }
        if let Some(b) = &mut self.birds {
            b.restart_clock();
        }
        // (And the draws from what the held camera sees now, not from the views before it.)
        if let Some(lot) = &mut self.lot {
            lot.rerecord();
        }
    }

    /// A hook of the session's called (`ToClient::Hook`): answered here; false when the name is not one of them.
    #[cfg(feature = "bench")]
    pub fn hook(&mut self, id: u32, name: &str, args: &str) -> bool {
        use client_game::state::{BuildTab, GameControls, GameMode};
        use serde_json::{Value, json};
        #[cfg(feature = "bench")]
        if super::land::HOOKS.contains(&name) && !self.hidden {
            let Some(mut g) = self.game.take() else {
                return false;
            };
            let args: Vec<serde_json::Value> = serde_json::from_str(args).unwrap_or_default();
            if let Some(r) = self.land_hook(&mut g, id, name, &args) {
                let (ok, json) = match r {
                    Ok(v) => (true, v.to_string()),
                    Err(why) => (false, why),
                };
                g.link.to_shell(&worker::ToShell::Answer { id, ok, json });
            }
            self.game = Some(g);
            return true;
        }
        if !HOOKS.contains(&name) || self.hidden {
            return false;
        }
        let Some(mut g) = self.game.take() else {
            return false;
        };
        let args: Vec<Value> = serde_json::from_str(args).unwrap_or_default();
        let num = |i: usize| args.get(i).and_then(Value::as_f64);
        let text = |i: usize| args.get(i).and_then(Value::as_str).unwrap_or_default();
        // (On the frames' clock, as every time the session keeps: the newest frame's.)
        g.session.at(g.clock);
        let mut waits = false;
        let drawn = self.view.as_ref().map_or(0.0, |v| v.storey);
        let answer: Result<Value, String> = {
            let rows = g.snap.rows.borrow();
            let seen = self.seen(&rows, &g.snap.layout);
            let s = &mut g.session;
            match name {
                "__osw.view" => Ok(s.osw_view()),
                "__osw.home" => Ok(s.osw_home()),
                "__osw.structure" => Ok(s.osw_structure()),
                "__osw.plan" => Ok(s.osw_plan(num(0).unwrap_or(-1.0))),
                "__osw.objects" => Ok(s.osw_objects()),
                "__osw.steps" => Ok(s.osw_steps()),
                "__osw.watch" => Ok(s.osw_watch()),
                "__osw.openings" => Ok(s.osw_openings()),
                "__osw.wallLooks" => Ok(s.osw_wall_looks()),
                "__osw.floors" => Ok(s.osw_floors()),
                "__osw.build" => Ok(s.osw_build()),
                "__osw.sims" => Ok(s.osw_sims(&seen)),
                "__osw.townFile" => Ok(Value::Null),
                "__osw.snapshotMinute" => {
                    Ok(json!(seen.snapshot().and_then(|(snap, l)| {
                        snap.get(l.header.minute as usize).copied()
                    })))
                }
                // (Where a click picks them, on any storey: `Session::sim_at`. The TS's hook answers a point 0.9 m
                // over the ground under them.)
                "__osw.simScreen" => Ok(json!(
                    num(0)
                        .and_then(|id| seen.sim_head(id as usize))
                        .and_then(|h| seen.project(h[0], h[1] - 0.8, h[2]))
                        .map(|p| json!({ "x": p[0], "y": p[1] }))
                )),
                "__osw.project" => Ok(json!(
                    seen.project(
                        num(0).unwrap_or(0.0),
                        num(1).unwrap_or(0.0),
                        num(2).unwrap_or(0.0)
                    )
                    .map(|p| json!({ "x": p[0], "y": p[1] }))
                )),
                "__osw.pick" => {
                    let hit = seen.pick(num(0).unwrap_or(0.0), num(1).unwrap_or(0.0));
                    Ok(
                        json!({ "ground": hit.ground, "objectId": hit.object_id, "itemId": hit.item_id }),
                    )
                }
                "__osw.session" => {
                    let mut state = s.trace();
                    state["storeyDrawn"] = json!(drawn);
                    state["day"] = json!(s.game.clock.day);
                    state["minute"] = json!(s.game.clock.minute);
                    state["funds"] = json!(s.game.people.funds);
                    state["household"] = json!(s.household());
                    state["toasts"] = s.game.toasts.list.iter().map(|t| t.text.clone()).collect();
                    state["feed"] = s
                        .game
                        .live
                        .feed
                        .iter()
                        .map(|f| f.event.kind.clone())
                        .collect();
                    state["journal"] = json!(s.game.live.journal.len());
                    state["options"] = json!(
                        s.game
                            .live
                            .social_menu
                            .as_ref()
                            .and_then(|m| m.options.as_ref().map(Vec::len))
                    );
                    Ok(state)
                }
                "__osw.send" | "__send" => {
                    match serde_json::from_value(args.first().cloned().unwrap_or_default()) {
                        Ok(command) => {
                            s.command(command);
                            Ok(Value::Null)
                        }
                        Err(why) => Err(format!("{name}: {why}")),
                    }
                }
                "__addFunds" => {
                    let household = num(1).unwrap_or(s.game.people.home);
                    s.command(client_base::protocol_command::Command::AddFunds {
                        household,
                        amount: num(0).unwrap_or(0.0),
                    });
                    Ok(Value::Null)
                }
                "__world" => Ok(s.world_json()),
                "__items" => Ok(s.items_json()),
                "__showPlot" => {
                    s.show_plot(num(0).unwrap_or(-1.0), true);
                    Ok(Value::Null)
                }
                "__osw.save" | "__osw.autosave" => {
                    waits = true;
                    Ok(Value::Null)
                }
                "__osw.key" => Ok(json!(s.key(&Key::plain(text(0))))),
                "__osw.click" => {
                    s.input();
                    s.click(num(0).unwrap_or(0.0), num(1).unwrap_or(0.0), &seen);
                    Ok(Value::Null)
                }
                "__osw.openMenu" => {
                    s.open_menu(num(0).unwrap_or(-1.0), 0.0, 0.0);
                    Ok(Value::Null)
                }
                "__osw.sound" => Ok(sound::with(|h| h.world().map(|w| w.playing().json()))
                    .flatten()
                    .unwrap_or(Value::Null)),
                "__osw.mix" => Ok(sound::with(|h| h.mix_json(&s.settings)).unwrap_or(Value::Null)),
                "__osw.soundOf" => Ok(self.content.as_ref().map_or(Value::Null, |c| {
                    let opt = |i: usize| args.get(i).and_then(Value::as_str);
                    client_audio::hooks::sound_of_use(c, text(0), opt(1), opt(2), opt(3))
                })),
                // Build mode's looks (what its panels set) and what it shows (for `rs-buildmode.mjs`).
                "__osw.setBuildLook" => {
                    let look = &mut s.game.build.build_look;
                    if let Some(o) = args.first().and_then(Value::as_object) {
                        for (k, v) in o {
                            let v = v.as_f64().unwrap_or(0.0);
                            match k.as_str() {
                                "cover" => look.cover = v,
                                "floor" => look.floor = v,
                                "form" => look.form = v,
                                "door" => look.door = v,
                                "window" => look.window = v,
                                "fence" => look.fence = v,
                                "stair" => look.stair = v,
                                _ => {}
                            }
                        }
                    }
                    Ok(Value::Null)
                }
                // The game's camera posed (`__camera`, as `room.mjs` and `check.mjs` pose it): what it is then.
                "__camera" => {
                    if let Some(pose) = args.first().filter(|p| p.is_object()) {
                        // (The camera the player's: one watching on its own stops, as the TS's `placeCamera`.)
                        s.input();
                        let o = &self.play.orbit;
                        let t = pose["target"].as_array();
                        let at = |i: usize, was: f64| t.and_then(|t| t.get(i)?.as_f64()).unwrap_or(was);
                        let target = [
                            at(0, o.target.x),
                            pose["y"].as_f64().unwrap_or(at(1, o.target.y)),
                            at(2, o.target.z),
                        ];
                        let pose = client_base::render_types::CameraPose {
                            alpha: pose["alpha"].as_f64().unwrap_or(o.alpha),
                            beta: pose["beta"].as_f64().unwrap_or(o.beta),
                            radius: pose["radius"].as_f64().unwrap_or(o.radius),
                            target,
                        };
                        self.play.set_pose(&pose);
                    }
                    let o = &self.play.orbit;
                    Ok(json!({ "alpha": o.alpha, "beta": o.beta, "radius": o.radius,
                        "target": [o.target.x, o.target.y, o.target.z] }))
                }
                "__osw.held" => Ok(json!(g.held.or(g.kept.map(|k| k.0)))),
                "__osw.lot" => Ok(s.world().map_or(Value::Null, |w| {
                    let axis = |a: &client_base::protocol_build::Axis| format!("{a:?}").to_lowercase();
                    json!({
                        "walls": w.walls.iter().map(|e| format!("{}:{}:{}", axis(&e.axis), e.x, e.z)).collect::<Vec<_>>(),
                        "garages": w.garages.as_deref(), "porches": w.porches.as_deref(),
                        "porchPieces": w.porch_pieces.as_deref(),
                    })
                })),
                "__osw.buildPreview" => Ok(s.build.preview().map_or(Value::Null, |p| {
                    json!({
                        "rev": p.rev,
                        "ghost": p.ghost.as_ref().map(|g| json!({ "model": g.model, "x": g.x, "z": g.z, "rot": g.rot, "valid": g.valid })),
                        "edges": p.edges.len(), "edgesValid": p.edges_valid,
                        "paint": p.paint.as_ref().map(|f| f.0.len()), "floor": p.floor.as_ref().map(|f| f.0.len()),
                        "garage": p.garage.as_ref().map(|g| g.valid), "porch": p.porch.as_ref().map(|q| q.valid),
                        "handles": p.handles.as_ref().map(|h| h.0.iter().map(|h| json!({ "id": h.id, "x": h.x, "y": h.y, "z": h.z })).collect::<Vec<_>>()),
                        "hot": p.handles.as_ref().and_then(|h| h.1.clone()),
                        "grid": p.grid.is_some(), "leftDrag": p.left_drag, "keepHidden": p.keep_hidden,
                    })
                })),
                "__voices.stats" => Ok(g.voices.json(s, self.life.as_ref())),
                "__voices.say" => {
                    g.voices
                        .asked
                        .push((num(0).unwrap_or(-1.0), text(1).to_string()));
                    Ok(Value::Null)
                }
                "__voices.stall" => {
                    g.voices.stall = num(0).unwrap_or(0.0);
                    Ok(Value::Null)
                }
                "__osw.visible" => {
                    s.visible(args.first().and_then(Value::as_bool).unwrap_or(true));
                    Ok(Value::Null)
                }
                "__sims" => Ok(seen.snapshot().map_or(json!([]), |(snap, l)| {
                    crate::hooks::live::sims(snap, l, s.content(), &s.game.people.sims)
                })),
                // (The cars' and signal heads' rows lie past what the frame's copy keeps: the bridge's whole snapshot.)
                "__cars" | "__lights" => Ok(self
                    .loading
                    .borrow()
                    .bridge
                    .as_ref()
                    .and_then(|b| {
                        b.frame(g.clock, |f, l| match name {
                            "__cars" => crate::hooks::live::cars(f.curr, l),
                            _ => crate::hooks::live::lights(f.curr, l),
                        })
                    })
                    .unwrap_or(json!([]))),
                "__content" => Ok(crate::hooks::content(s.content(), &args)),
                "__places" => Ok(s.world().map_or(json!([]), |w| crate::hooks::places(w.meta.as_deref(), &w.plots))),
                "__lookInside" => Ok(match s.world().and_then(|w| crate::hooks::place_plot(w.meta.as_deref(), text(0))) {
                    Some(plot) => {
                        s.look_inside(Some(plot));
                        s.set_storey(num(1).unwrap_or(0.0));
                        json!(plot)
                    }
                    None => Value::Null,
                }),
                "__customise" => {
                    let def = num(0).and_then(|id| s.game.place.objects.iter().find(|o| o.id == id).map(|o| o.def.clone()));
                    s.game.build.customising = def.zip(num(0)).map(|(def, id)| client_logic::game_state::Customising { def, object_id: Some(id) });
                    Ok(Value::Null)
                }
                "__crash" => match text(0) {
                    "render" => {
                        crate::hooks::FAIL_FRAMES.set(true);
                        Ok(Value::Null)
                    }
                    what @ ("panic" | "throw" | "hang") => {
                        use client_base::protocol_worker::Crash;
                        if let Some(bridge) = &self.loading.borrow().bridge {
                            bridge.debug_crash(match what {
                                "panic" => Crash::Panic,
                                "throw" => Crash::Throw,
                                _ => Crash::Hang,
                            });
                        }
                        Ok(Value::Null)
                    }
                    other => Err(format!("__crash: not one of panic, throw, hang, render: {other}")),
                },
                "__osw.focusSim" => {
                    if let Some([x, z, _]) = num(0).and_then(|id| seen.sim_head(id as usize)) {
                        s.look_at(x, z);
                    }
                    Ok(Value::Null)
                }
                "__renderer.objectClips" | "__renderer.objectMotions" | "__renderer.objectBox" => {
                    let id = num(0).unwrap_or(-1.0);
                    Ok(self.contents.as_ref().map_or(Value::Null, |c| match name {
                        "__renderer.objectClips" => crate::hooks::renderer::object_clips(&c.objects, id),
                        "__renderer.objectMotions" => crate::hooks::renderer::object_motions(&c.objects, id),
                        _ => crate::hooks::renderer::object_box(&c.objects, id),
                    }))
                }
                "__renderer.cameraInfo" => Ok(crate::hooks::renderer::camera_info()),
                "__renderer.objectPoints" | "__renderer.keepRoof" => {
                    Err(format!("{name}: the Rust renderer keeps no CPU copy of a model's vertices and has no roof switch (D-02 notes)"))
                }
                "__birds" => Ok(self.birds.as_ref().map_or(json!([]), |b| crate::hooks::birds_json(&b.debug()))),
                "__birdFly" => Ok(json!(self.birds.as_mut().is_some_and(|b| {
                    use client_scene::birds::FlyWhere as F;
                    b.debug_fly(num(0).unwrap_or(-1.0) as u32, match text(1) {
                        "ground" => F::Ground,
                        "roof" => F::Roof,
                        "home" => F::Home,
                        _ => F::Plant,
                    })
                }))),
                "__birdTime" => {
                    if let Some(b) = &mut self.birds {
                        b.time_scale = num(0).unwrap_or(1.0);
                    }
                    Ok(Value::Null)
                }
                control => {
                    match control.trim_start_matches("__controls.") {
                        "follow" => s.follow(num(0)),
                        "inspect" => s.inspect(num(0)),
                        "lookAt" => s.look_at(num(0).unwrap_or(0.0), num(1).unwrap_or(0.0)),
                        "lookInside" => s.look_inside(num(0)),
                        "setStorey" => s.set_storey(num(0).unwrap_or(0.0)),
                        "setSpeed" => s.set_speed(num(0).unwrap_or(1.0)),
                        "walkTo" => s.walk_to(
                            num(0).unwrap_or(0.0),
                            num(1).unwrap_or(0.0),
                            num(2).unwrap_or(0.0),
                        ),
                        "useObject" => s.use_object(num(0).unwrap_or(-1.0), num(1).unwrap_or(0.0)),
                        "frameHouse" => s.frame_house(),
                        "enterWalk" => s.enter_walk(num(0).unwrap_or(-1.0)),
                        "exitWalk" => s.exit_walk(),
                        "setWallMode" => s.set_wall_mode(match text(0) {
                            "up" => WallMode::Up,
                            "down" => WallMode::Down,
                            _ => WallMode::Cutaway,
                        }),
                        "setMode" => s.set_mode(match text(0) {
                            "build" => GameMode::Build,
                            "create" => GameMode::Create,
                            _ => GameMode::Live,
                        }),
                        "setBuildTab" => s.set_build_tab(match text(0) {
                            "build" => BuildTab::Build,
                            "home" => BuildTab::Home,
                            "land" => BuildTab::Land,
                            _ => BuildTab::Furnish,
                        }),
                        "setBuildTool" => {
                            use client_game::state::BuildTool as T;
                            const TOOLS: [T; 15] = [
                                T::Wall, T::Room, T::Fence, T::Gate, T::Paint, T::Floor, T::Door, T::Window,
                                T::Stairs, T::Garage, T::Porch, T::Roof, T::Remove, T::Move, T::Blueprint,
                            ];
                            if let Some(t) = TOOLS.into_iter().find(|t| t.name() == text(0)) {
                                s.set_build_tool(t);
                            }
                        }
                        "startPlacing" => s.start_placing(text(0)),
                        "startMoving" => s.start_moving(num(0).unwrap_or(-1.0)),
                        "rotatePlacing" => s.rotate_placing(args.first() == Some(&json!(true))),
                        "toggleEyedropper" => s.toggle_eyedropper(),
                        "undo" => s.undo(),
                        "redo" => s.redo(),
                        "buildGarageAtDrive" => s.build_garage_at_drive(),
                        "setPorchMode" => {
                            use client_game::state::PorchMode as M;
                            let mode = match text(0) {
                                "post" => M::Post,
                                "canopy" => M::Canopy,
                                "step" => M::Step,
                                _ => M::Door,
                            };
                            s.set_porch_mode(mode, None);
                        }
                        _ => {}
                    }
                    Ok(Value::Null)
                }
            }
        };
        if waits {
            // (Answered when the save is written.)
            let l = self.loading.borrow();
            if let Some(bridge) = &l.bridge {
                let auto = name == "__osw.autosave";
                let slot = text(0).to_string();
                let name = if auto {
                    g.session.autosave_name()
                } else {
                    slot.clone()
                };
                g.save(bridge, name, slot, auto, Some(id));
            }
        } else {
            let (ok, json) = match answer {
                Ok(value) => (
                    true,
                    // (Nothing to say is `undefined`; the hooks that answer "none" say `null`, as the TS's did.)
                    if value.is_null()
                        && !matches!(
                            name,
                            "__lookInside"
                                | "__content"
                                | "__renderer.objectClips"
                                | "__renderer.objectMotions"
                                | "__renderer.objectBox"
                        )
                    {
                        String::new()
                    } else {
                        value.to_string()
                    },
                ),
                Err(why) => (false, why),
            };
            g.link.to_shell(&worker::ToShell::Answer { id, ok, json });
        }
        self.perform(&mut g, None);
        self.game = Some(g);
        (self.wake)();
        true
    }
}

/// The session's hooks on the page (`render-plan/hooks.md`: `__osw`'s members, `__send`, `__world`, `__items`,
/// `__addFunds`, `__showPlot`, the controls the tools use), and six of this client's own for its checks:
/// `__osw.session` (the state the golden trace compares, and what the HUD will show), `__osw.pick`, `__osw.key`,
/// `__osw.click`, `__osw.openMenu`, `__osw.visible`. The renderer's (`__renderer`, `__sims`, `__content`,
/// `__places`...) are D-02's.
#[cfg(feature = "bench")]
pub const HOOKS: [&str; 82] = [
    "__sims",
    "__cars",
    "__lights",
    "__content",
    "__places",
    "__lookInside",
    "__customise",
    "__crash",
    "__osw.focusSim",
    "__renderer.objectClips",
    "__renderer.objectMotions",
    "__renderer.objectBox",
    "__renderer.objectPoints",
    "__renderer.cameraInfo",
    "__renderer.keepRoof",
    "__birds",
    "__birdFly",
    "__birdTime",
    "__osw.view",
    "__osw.home",
    "__osw.structure",
    "__osw.plan",
    "__osw.objects",
    "__osw.steps",
    "__osw.watch",
    "__osw.openings",
    "__osw.wallLooks",
    "__osw.floors",
    "__osw.build",
    "__osw.sims",
    "__osw.townFile",
    "__osw.snapshotMinute",
    "__osw.simScreen",
    "__osw.project",
    "__osw.send",
    "__osw.save",
    "__osw.autosave",
    "__osw.session",
    "__osw.pick",
    "__osw.key",
    "__osw.click",
    "__osw.openMenu",
    "__osw.visible",
    "__osw.sound",
    "__osw.mix",
    "__osw.soundOf",
    "__voices.stats",
    "__voices.say",
    "__voices.stall",
    "__send",
    "__world",
    "__items",
    "__addFunds",
    "__showPlot",
    "__controls.follow",
    "__controls.inspect",
    "__controls.lookAt",
    "__controls.lookInside",
    "__controls.setStorey",
    "__controls.setSpeed",
    "__controls.walkTo",
    "__controls.useObject",
    "__controls.frameHouse",
    "__controls.setWallMode",
    "__controls.setMode",
    "__controls.setBuildTab",
    "__controls.enterWalk",
    "__controls.exitWalk",
    "__controls.setBuildTool",
    "__controls.startPlacing",
    "__controls.startMoving",
    "__controls.rotatePlacing",
    "__controls.toggleEyedropper",
    "__controls.undo",
    "__controls.redo",
    "__controls.buildGarageAtDrive",
    "__controls.setPorchMode",
    "__osw.setBuildLook",
    "__osw.buildPreview",
    "__osw.held",
    "__osw.lot",
    "__camera",
];

/// What a debug report reads of the lot view (`Effect::Report`).
struct Report<'a> {
    picture: &'a mut super::save_picture::SavePicture,
    shown: bool,
    css: (f64, f64),
    pose: client_base::render_types::CameraPose,
    page: &'a str,
}

impl Report<'_> {
    /// The report's parts gathered and its picture asked for; kept off the frame (`debug::report::deliver`), its
    /// answer a toast (`Done::Report`).
    fn take(self, g: &mut Play, bridge: &SimBridge, renderer: &mut Renderer, note: String) {
        let (css_w, css_h) = self.css;
        let device = renderer.gpu.size();
        let ratio = if css_w > 0.0 {
            f64::from(device.0) / css_w
        } else {
            1.0
        };
        // (`captureThumbnail` at the canvas' CSS size times the pixel ratio, at most 2.)
        let scale = ratio.min(2.0);
        let size = (
            (css_w * scale).round().max(1.0) as u32,
            (css_h * scale).round().max(1.0) as u32,
        );
        let picture = self
            .shown
            .then(|| self.picture.request_sized(renderer, size, g.clock));
        let s = renderer.stats();
        let (gpu, stats) = crate::debug::report::renderer_json(renderer);
        let (voice, llm) = super::voices::thread_stats(worker::now() - worker::time_origin());
        let threads = crate::debug::threads::json(
            &crate::debug::threads::Client {
                cores: crate::debug::navigator().1,
                isolated: worker::isolated(),
                cpu_ms: s.cpu_ms,
                fps: s.fps,
                long_tasks: None,
                memory: crate::debug::threads::memory(),
            },
            bridge
                .thread_stats()
                .and_then(|t| serde_json::to_value(t).ok()),
            voice,
            llm,
        );
        let mut ui = g.session.trace();
        ui["viewPlot"] = serde_json::json!(g.session.game.place.view_plot);
        let meta = g
            .session
            .save_meta("Debug report", "debug", false, None, js_sys::Date::now());
        let p = &self.pose;
        let parts = crate::debug::report::Parts {
            note,
            url: self.page.to_string(),
            screen: (css_w, css_h, ratio),
            gpu,
            renderer: stats,
            threads,
            settings: serde_json::to_value(&g.session.settings).unwrap_or_default(),
            camera: serde_json::json!({ "alpha": p.alpha, "beta": p.beta, "radius": p.radius, "target": p.target }),
            ui,
            save_meta: serde_json::to_value(meta).unwrap_or_default(),
        };
        // (A game that stopped has no state to save: the report still has the log and the picture.)
        let save = bridge.alive().then(|| bridge.request_save());
        let (inbox, wake) = (g.inbox.clone(), g.wake.clone());
        wasm_bindgen_futures::spawn_local(async move {
            let done = crate::debug::report::deliver(parts, save, picture, None).await;
            inbox.borrow_mut().push(Done::Report(done));
            wake();
        });
    }
}

/// Whether two worlds are alike in all the sound reads of them (`WorldView`): their parts the same.
fn sounds_alike(a: &World, b: &World) -> bool {
    fn same<T>(a: &Option<Rc<T>>, b: &Option<Rc<T>>) -> bool {
        match (a, b) {
            (Some(a), Some(b)) => Rc::ptr_eq(a, b),
            (a, b) => a.is_none() && b.is_none(),
        }
    }
    a.version == b.version
        && (a.width, a.depth, a.storeys, a.storey_depth, a.basement)
            == (b.width, b.depth, b.storeys, b.storey_depth, b.basement)
        && Rc::ptr_eq(&a.rooms, &b.rooms)
        && Rc::ptr_eq(&a.objects, &b.objects)
        && same(&a.floors, &b.floors)
        && same(&a.meta, &b.meta)
}

#[cfg(test)]
mod sound_tests {
    use super::*;

    /// A world whose cars changed sounds alike; one whose things or rooms changed does not.
    #[test]
    fn only_the_parts_the_sound_reads_count() {
        let a = World::default();
        let cars = World {
            cars: Some(Rc::new(Vec::new())),
            ..a.clone()
        };
        assert!(sounds_alike(&a, &a.clone()) && sounds_alike(&a, &cars));
        let things = World {
            objects: Rc::new(Vec::new()),
            ..a.clone()
        };
        let rooms = World {
            rooms: Rc::new(vec![0]),
            ..a.clone()
        };
        let version = World {
            version: 1.0,
            ..a.clone()
        };
        assert!(
            !sounds_alike(&a, &things) && !sounds_alike(&a, &rooms) && !sounds_alike(&a, &version)
        );
    }
}
