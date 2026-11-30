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
use client_base::protocol_ui::{SocialEvent, SocialOption};
use client_base::render_types::WallMode;
use client_base::saves_rules::{SaveMeta, SaveRecord};
use client_base::settings::Settings;
use client_base::snapshot_layout::SnapshotLayout;
use client_base::storeys::{StoreyLayout, storey_of_row, storey_row};
use client_game::bridge::{Delivery, SimBridge, Status, World};
use client_game::persist::Saves;
use client_game::session::keys::Key;
use client_game::session::{Effect, Pick, Seen, Session, Start};
use client_logic::keys::KeyPress;
use client_render::frame::Renderer;
use client_render::interact::marker::emotion_mood;
use client_render::interact::pick::{Ground, PickBox, Picker};
use client_scene::camera::{CameraWorld, PlayCamera};
use client_web::events::{ALT, CTRL, Input, META, PointerKind, SHIFT};
use client_web::worker::{self, Link};
use std::cell::RefCell;
use std::rc::Rc;

/// Movement (CSS px) after which a press counts as a camera drag, not a click (`input.ts`).
const DRAG_THRESHOLD: f64 = 6.0;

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
}

/// The pointer on the picture: clicks apart from camera drags (`PointerInput`).
/// shortcut: the input pump is G-12's (`client-game/src/input.rs`); this is its split of clicks and drags only
/// (no touch, no pointer capture), until that lands.
#[derive(Default)]
struct Pointer {
    down: [f64; 2],
    dragging: bool,
    taken: bool,
    dropped: bool,
    /// Where the pointer moved to since the last frame (hover is once a frame).
    hover: Option<[f64; 2]>,
}

pub struct Play {
    pub session: Session,
    layout: SnapshotLayout,
    /// The newest snapshot's header and residents' rows, copied each frame.
    pub snap: Vec<f32>,
    pointer: Pointer,
    inbox: Rc<RefCell<Vec<Done>>>,
    wake: Rc<dyn Fn()>,
    saves: Saves,
    link: Link,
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
    clock: f64,
    /// The session's share of a frame (ms): a running mean, and the most.
    pub ms: [f64; 2],
    /// Interface sounds asked for so far.
    sounds: u32,
    /// The world the sound last took in (`sound::Hub::set_world`).
    sound_world: Option<Rc<World>>,
    /// The residents' voices (ML-05).
    pub voices: super::voices::Voices,
}

/// What the lot view shows the session of the picture.
struct SeenLot<'a> {
    snap: &'a [f32],
    layout: &'a SnapshotLayout,
    camera: &'a PlayCamera,
    folk: Folk<'a>,
    boxes: &'a [PickBox],
    css: (f64, f64),
    town: f64,
}

impl Seen for SeenLot<'_> {
    fn snapshot(&self) -> Option<(&[f32], &SnapshotLayout)> {
        (!self.snap.is_empty()).then_some((self.snap, self.layout))
    }

    fn pick(&self, x: f64, y: f64) -> Pick {
        let (o, d) = self.camera.camera.ray(x, y, self.css.0, self.css.1);
        // shortcut: the ground storey's floor and no food or dishes, as R-11's picking has them; the storey in
        // view and the items' boxes come with the lot view's storeys (S-01, R-21).
        let hit = Picker::default().pick(o, d, &Ground, self.boxes, &[]);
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

    fn building_at(&self, _: f64, _: f64) -> Option<f64> {
        // shortcut: the street's houses keep no pick boxes in the lot view yet (R-18's `pick::building_at` has no
        // caller): a click past the lot chooses no building until they do.
        None
    }
}

/// What the lot shows the world's sound (`client_audio::feed::View`): the camera's projection, the residents' heads and
/// strides, the garden birds, the gust at the camera's target (worked out beforehand), the doors (the renderer keeps
/// none yet).
struct HearLot<'a> {
    camera: &'a PlayCamera,
    folk: Folk<'a>,
    css: (f64, f64),
    birds: Option<&'a mut super::BirdLife>,
    gust: f64,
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
        // shortcut: the renderer keeps no list of doors that opened or shut (the leaves' moves are the scene's:
        // R-xx), so no door or gate sounds yet; the director plays them as soon as this gives them.
        Vec::new()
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
/// ground whatever storey's rows the simulation has them on.
pub(super) struct Folk<'a>(pub Option<&'a residents::Life>, pub Option<StoreyLayout>);

impl Folk<'_> {
    pub(super) fn of<'a>(life: Option<&'a residents::Life>, world: Option<&World>) -> Folk<'a> {
        Folk(
            life,
            world.map(|w| StoreyLayout {
                depth: w.depth,
                storey_depth: w.storey_depth,
                storeys: w.storeys,
                basement: w.basement,
            }),
        )
    }

    /// Where resident row `index` stands (x, z on the ground's rows).
    fn stands(&self, index: usize) -> Option<[f64; 2]> {
        let (x, z) = self.0?.spot(index)?;
        let rows = self.1.as_ref()?;
        Some([x, z - storey_row(rows, storey_of_row(rows, z))])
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
        for d in early.drain(..) {
            session.deliver(&d);
        }
        #[cfg(feature = "bench")]
        link.to_shell(&worker::ToShell::Hooks(HOOKS.map(String::from).to_vec()));
        *game = Some(Play {
            walls: session.game.place.wall_mode,
            storey: session.game.place.storey,
            session,
            layout,
            snap: Vec::new(),
            pointer: Pointer::default(),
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
            sound_world: None,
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
        let l = &self.layout;
        let count = curr
            .get(l.header.sim_count as usize)
            .copied()
            .unwrap_or(0.0);
        let mut used = (l.header_len + f64::from(count) * l.sim_stride) as usize;
        // (The cars' rows too, for the street's sound: they start after room for every resident's.)
        if let (Some(base), Some(stride), Some(cars)) =
            (l.car_base, l.car_stride, l.header.car_count)
        {
            let cars = curr.get(cars as usize).copied().unwrap_or(0.0);
            if cars > 0.0 {
                used = used.max((base + f64::from(cars) * stride) as usize);
            }
        }
        self.snap.clear();
        self.snap.extend_from_slice(&curr[..used.min(curr.len())]);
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
        if !sound::ready() {
            return;
        }
        if let (Some(world), Some(content)) = (&self.world, &self.content)
            && g.sound_world.as_ref().is_none_or(|w| !Rc::ptr_eq(w, world))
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
                g.sound_world = Some(world.clone());
            }
        }
        let (target, _) = {
            let o = &self.play.orbit;
            ([o.target.x, o.target.z], o.radius)
        };
        let gust = sound::with(|h| h.gust(now, target[0], target[1])).unwrap_or(0.0);
        let mut view = HearLot {
            camera: &self.play,
            folk: Folk::of(self.life.as_ref(), self.world.as_deref()),
            css: self.build.css(),
            birds: self.birds.as_mut(),
            gust,
        };
        let game = Game {
            speed: g.session.game.clock.speed,
            town_open: g.session.game.live.town_open,
            storey: g.session.game.place.storey,
        };
        sound::with(|h| {
            h.frame(
                &g.session.settings,
                &g.snap,
                &g.layout,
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
            folk: Folk::of(self.life.as_ref(), self.world.as_deref()),
            boxes: self.build.boxes(),
            css: self.build.css(),
            town: self.town.0,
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
            let seen = self.seen(&g.snap, &g.layout);
            let s = &mut g.session;
            let p = &mut g.pointer;
            match event {
                Input::Pointer {
                    kind,
                    x,
                    y,
                    button,
                    buttons,
                    ..
                } => match kind {
                    PointerKind::Down => {
                        s.input();
                        if *button == 2 {
                            if p.taken && s.cancel() {
                                (p.dropped, p.taken) = (true, false);
                            }
                        } else if *button == 0 {
                            p.down = [*x, *y];
                            (p.dragging, p.dropped) = (false, false);
                            p.taken = s.press(*x, *y, &seen);
                        }
                    }
                    PointerKind::Move => {
                        s.moved();
                        if *button == 2 && p.taken && s.cancel() {
                            (p.dropped, p.taken) = (true, false);
                        }
                        if *buttons != 0 && (x - p.down[0]).hypot(y - p.down[1]) > DRAG_THRESHOLD {
                            p.dragging = true;
                        }
                        p.hover = Some([*x, *y]);
                    }
                    PointerKind::Up if *button == 0 => {
                        if p.taken || p.dropped {
                            let (moved, taken) = (p.dragging, p.taken);
                            (p.taken, p.dropped, p.dragging) = (false, false, false);
                            if taken {
                                s.release(*x, *y, moved, &seen);
                            }
                        } else if !p.dragging {
                            s.click(*x, *y, &seen);
                        }
                    }
                    PointerKind::Leave if !p.taken => s.leave(),
                    PointerKind::Cancel if p.taken => {
                        (p.taken, p.dragging, p.dropped) = (false, false, true);
                        s.abort();
                    }
                    _ => {}
                },
                Input::Wheel { .. } => s.input(),
                Input::Key {
                    down: true,
                    key,
                    repeat,
                    mods,
                    editable,
                    ..
                } => {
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
                Input::Focus(false) if p.taken => {
                    (p.taken, p.dragging, p.dropped) = (false, false, true);
                    s.abort();
                }
                Input::Visible(on) => {
                    s.visible(*on);
                    g.voices.hidden = !*on;
                }
                _ => {}
            }
        }
        self.perform(&mut g, None);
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
        if !g.session.revealed() {
            // (A benchmark runs at its own speed: `BENCH.speed`.)
            g.session.reveal(self.bench_speed);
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
            let seen = self.seen(&g.snap, &g.layout);
            if let Some([x, y]) = g.pointer.hover.take() {
                g.session.hover(x, y, &seen);
            }
            g.session.frame(now, &seen)
        };
        self.perform(&mut g, Some(renderer));
        self.hear(&mut g, now);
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
        more || speaking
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
            layout,
            ..
        } = g;
        let f = client_audio::feed::Frame {
            curr: snap,
            layout,
            now,
        };
        voices.frame(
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
        )
    }

    /// What the session asked for, performed in order.
    fn perform(&mut self, g: &mut Play, renderer: Option<&mut Renderer>) {
        if !g.session.asked() {
            return;
        }
        let l = self.loading.borrow();
        let Some(bridge) = &l.bridge else { return };
        let mut changed = false;
        for effect in g.session.take() {
            match effect {
                Effect::Send(command) => bridge.send(command),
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
                // (The lot view draws the ground storey: S-01's and R-21's open point. The session's is kept.)
                Effect::Storey(storey) => g.storey = storey,
                Effect::Walls(mode) => {
                    changed |= g.walls != mode;
                    g.walls = mode;
                }
                Effect::Selected(id) => g.selected = id,
                Effect::Follow(id) => self.play.follow_sim(id.map(|id| id as usize)),
                Effect::Focus { x, z } => {
                    let folk = Folk::of(self.life.as_ref(), self.world.as_deref());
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
                Effect::Shot(shot) => {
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
                Effect::Report { .. } => g
                    .session
                    .reported(Err("Debug reports are not in the Rust client yet.".into())),
                // The town's stream and the catalog's pictures are the lot view's own builds and R-20's;
                // blueprints are asked of whoever holds the stored ones (U-04).
                Effect::StreamTown
                | Effect::CatalogHold(_)
                | Effect::CatalogAhead
                | Effect::SaveBlueprint { .. }
                | Effect::BuildBlueprint { .. } => {}
            }
        }
        if let (true, Some(renderer)) = (changed, renderer) {
            renderer.gate.scene_changed();
        }
        if changed || g.session.asked() {
            (g.wake)();
        }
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
        // (The lot's builds give the frame a turn between their pieces, R-19: the last build's.)
        stats["buildTurns"] = self.build_ms.1.into();
        Some(stats)
    }

    /// A hook of the session's called (`ToClient::Hook`): answered here; false when the name is not one of them.
    #[cfg(feature = "bench")]
    pub fn hook(&mut self, id: u32, name: &str, args: &str) -> bool {
        use client_game::state::{BuildTab, GameControls, GameMode};
        use serde_json::{Value, json};
        if !HOOKS.contains(&name) {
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
        let answer: Result<Value, String> = {
            let seen = self.seen(&g.snap, &g.layout);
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
                "__osw.simScreen" => Ok(json!(
                    num(0)
                        .and_then(|id| seen.sim_head(id as usize))
                        .and_then(|h| seen.project(h[0], 0.9, h[2]))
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
                    state["storeyDrawn"] = json!(0);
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
                    if value.is_null() {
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
pub const HOOKS: [&str; 48] = [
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
];
