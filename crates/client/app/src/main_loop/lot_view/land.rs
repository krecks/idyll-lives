//! Build mode's Land tab in the game (U-07E: `LandHost` in the lot view; today's `game/landMode.ts` over the game's
//! renderer and bridge). The session's Land tab (`client_game::session::LandMode`) only says what the player did
//! (`Adapter`: the tab up or put away, the pointer, undo, redo, reset); the lot view does it in its frame with
//! `client_game::land_mode::LandMode` over a host of its own (`Host`): the land in view surveyed with the
//! simulation's water mask, each stroke drawn on the ground as it goes and sent as a `shapeLand` command, the
//! command's answer taken in, the brush's cursor on the land.

use super::LotView;
use super::play::Play;
use client_base::protocol_world::WorldStructure;
use client_base::render_types::LandCursor;
use client_game::bridge::WaterMask;
use client_game::land_mode::{LandHost, LandMode};
use client_logic::game_state::{BuildTab, Game, GameMode};
use client_logic::land_tools::{LandState, brush_of};
use client_render::frame::Renderer;
use client_scene::camera::game::GameCamera;
use client_scene::environment::RGB;
use client_scene::nature::LandscapeLayout;
use client_scene::nature::grass::GrassLand;
use client_scene::roads::land_surface::surface_of;
use client_worldgen::built_surface::{BuiltSurface, SETTLE_PASSES, SurfaceChange};
use client_worldgen::land::{Land, LandRect};
use client_worldgen::land_brush::Brush;
use client_worldgen::land_edit::{BuiltLand, LandPrices, SettleFn};
use std::cell::RefCell;
use std::rc::Rc;

/// What the player did on the tab, in order (the session's calls).
#[derive(Clone, Copy, Debug)]
pub enum Ev {
    Ready,
    PutAway,
    Cancel,
    Undo,
    Redo,
    Reset,
    Hover(f64, f64),
    Leave,
    Press(f64, f64),
    Release,
}

/// The session's side and the lot view's: the calls not done yet, and whether a stroke is held.
#[derive(Default)]
pub struct Queue {
    pub events: Vec<Ev>,
    pub stroking: bool,
    /// The left button pressed on the tab (a press to its release or cancel): the brush's, not the camera's.
    pub held: bool,
}

/// The session's Land tab: what the player did, queued for the lot view's frame.
pub struct Adapter(pub Rc<RefCell<Queue>>);

impl Adapter {
    fn push(&self, e: Ev) {
        self.0.borrow_mut().events.push(e);
    }
}

type Effects = Vec<client_game::session::Effect>;

impl client_game::session::LandMode for Adapter {
    fn put_away(&mut self, _: &mut Game, _: &mut Effects) {
        self.push(Ev::PutAway);
        // (A press held as the tab goes: Build mode's left-drag camera is not left off.)
        self.0.borrow_mut().held = false;
    }
    fn ready(&mut self, _: &mut Game, _: &mut Effects) {
        self.push(Ev::Ready);
    }
    fn cancel(&mut self, _: &mut Game, _: &mut Effects) -> bool {
        self.push(Ev::Cancel);
        let mut q = self.0.borrow_mut();
        q.held = false;
        q.stroking
    }
    fn undo(&mut self, _: &mut Game, _: &mut Effects) {
        self.push(Ev::Undo);
    }
    fn redo(&mut self, _: &mut Game, _: &mut Effects) {
        self.push(Ev::Redo);
    }
    fn reset(&mut self, _: &mut Game, _: &mut Effects) {
        self.push(Ev::Reset);
    }
    fn hover(&mut self, x: f64, y: f64, _: &mut Game, _: &mut Effects) {
        self.push(Ev::Hover(x, y));
    }
    fn leave(&mut self, _: &mut Game, _: &mut Effects) {
        self.push(Ev::Leave);
    }
    fn press(&mut self, x: f64, y: f64, _: &mut Game, _: &mut Effects) -> bool {
        self.push(Ev::Press(x, y));
        self.0.borrow_mut().held = true;
        true
    }
    fn release(&mut self, _: &mut Game, _: &mut Effects) {
        self.push(Ev::Release);
        self.0.borrow_mut().held = false;
    }
}

/// The Land tab's hooks in the game (bench builds): `__land` (`landHook.ts`), `__landDebug.settled`, and the street's
/// reads `land.mjs` takes after a stroke.
#[cfg(feature = "bench")]
pub const HOOKS: [&str; 20] = [
    "__land.stroke",
    "__land.undo",
    "__land.redo",
    "__land.stats",
    "__land.pick",
    "__land.free",
    "__land.heightAt",
    "__land.refusal",
    "__land.nearestRoad",
    "__land.wet",
    "__land.findFree",
    "__land.findWater",
    "__land.pan",
    "__land.zoom",
    "__land.simWet",
    "__land.sample",
    "__landDebug.settled",
    "__streetBridges",
    "__streetGap",
    "__groundDrawn",
];

/// What came back off the frame: the water mask the survey asked for, a command's answer, `simWet`'s mask.
enum Got {
    Water(Result<WaterMask, String>),
    Sent(Result<(), String>),
    #[cfg(feature = "bench")]
    SimWet(u32, f64, f64, Result<WaterMask, String>),
}

/// A stroke scripted by `__land.stroke` in the game (bench builds): its call, brush, points, the frames' and stamps'
/// times, and the patch it ended with once sent.
#[cfg(feature = "bench")]
struct Script {
    id: u32,
    brush: Brush,
    points: Vec<[f64; 2]>,
    next: usize,
    frames: Vec<f64>,
    stamps: Vec<f64>,
    last: f64,
    /// Seconds between the points, if the call gave them (else each frame's own, as the player's brush).
    dt: Option<f64>,
    sent: Option<(bool, Option<LandRect>)>,
}

/// The tab's state in the game (`Play::land`).
#[derive(Default)]
pub struct Tab {
    pub mode: LandMode,
    pub queue: Rc<RefCell<Queue>>,
    inbox: Rc<RefCell<Vec<Got>>>,
    /// The land surveyed, waiting for the water mask.
    surveyed: Option<Land>,
    /// What a hook's undo or redo asked of the host, done in the next frame (with the renderer).
    pending: Vec<Asked>,
    /// The settler's surface for the stroke it settled last (`settler`).
    settled: Settled,
    /// The town the land is drawn under now, for the settler (`Town`).
    town: Town,
    #[cfg(feature = "bench")]
    script: Option<Script>,
}

/// What the host was asked for, done once the land mode's call returns (it holds the editor meanwhile).
enum Asked {
    Survey,
    Send(client_base::protocol_command::ShapeLandCommand),
    Changed(LandRect, bool),
    SetLand(Land),
    Cursor(Option<LandCursor>),
    Toast(String),
}

/// The land mode's host (`LandHost`): the game's state, the camera and the land as drawn; what it is asked to do kept
/// in `asked`.
struct Host<'a> {
    game: &'a mut Game,
    camera: &'a GameCamera,
    css: (f64, f64),
    land: Option<&'a LandscapeLayout<'static>>,
    /// How much lower than its own heights the land is drawn (the focus lot's pad).
    lower: f64,
    asked: Vec<Asked>,
}

impl Host<'_> {
    fn height(&self, x: f64, z: f64) -> f64 {
        self.land.map_or(0.0, |l| l.height_at(x, z))
    }
}

impl LandHost for Host<'_> {
    fn survey(&mut self) {
        self.asked.push(Asked::Survey);
    }
    fn shape_land(&mut self, command: client_base::protocol_command::ShapeLandCommand) {
        self.asked.push(Asked::Send(command));
    }
    fn household(&self) -> f64 {
        self.game.people.home
    }
    fn prices(&self) -> Option<LandPrices> {
        let p = self.game.place.catalog.as_ref()?.build.land.clone()?;
        Some(LandPrices {
            earth: p.earth,
            mountain: p.mountain,
            water: p.water,
            woods: p.woods,
            meadow: p.meadow,
            fields: p.fields,
            clear: p.clear,
        })
    }
    fn creative(&self) -> bool {
        self.game.place.creative
    }
    fn funds(&self) -> f64 {
        self.game.people.funds
    }
    fn brush(&self) -> Brush {
        brush_of(&self.game.build.land_brush)
    }
    fn changed(&mut self, state: &LandState) {
        if self.game.build.land != *state {
            self.game.build.land = state.clone();
        }
    }
    fn refused(&mut self, why: &str) {
        self.asked.push(Asked::Toast(why.to_string()));
    }
    /// (`game.landGhost`: the Land tab shows it over the canvas.)
    fn ghost(&mut self, path: &str) {
        if self.game.build.land_ghost != path {
            self.game.build.land_ghost = path.to_string();
        }
    }
    /// The land under canvas CSS point (`x`, `y`): the ray marched against the land's heights, narrowed down.
    fn pick(&self, x: f64, y: f64) -> Option<[f64; 2]> {
        const REACH: f64 = 4000.0;
        let (o, d) = self.camera.ray(x, y, self.css.0, self.css.1);
        let at = |t: f64| {
            [
                o[0] + d[0] * t,
                o[1] + d[1] * t + self.lower,
                o[2] + d[2] * t,
            ]
        };
        let under = |t: f64| {
            let p = at(t);
            p[1] <= self.height(p[0], p[2])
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
        Some([p[0], p[2]])
    }
    fn land_changed(&mut self, rect: &LandRect, done: bool) {
        self.asked.push(Asked::Changed(*rect, done));
    }
    fn cursor(&mut self, cursor: Option<LandCursor>) {
        self.asked.push(Asked::Cursor(cursor));
    }
    fn project(&self, x: f64, y: f64, z: f64) -> Option<[f64; 2]> {
        self.camera
            .project(x, y - self.lower, z, self.css.0, self.css.1)
    }
    fn set_land(&mut self, land: &Land) {
        self.asked.push(Asked::SetLand(land.clone()));
    }
}

/// What the settler solved for the last stroke it settled, for the ground to take on (`LandscapeLayout::take_settled`)
/// instead of solving again: the world it was made on, its surface, what moved.
type Settled = Rc<
    RefCell<
        Option<(
            &'static WorldStructure,
            BuiltSurface<'static>,
            SurfaceChange,
        )>,
    >,
>;

/// The town the land is drawn under now (`LandscapeLayout::laid_out`) and how many other layouts came before it: laid
/// again on the same lots and roads, the count stays (`same_layout`); with others (a road the land's water bridged), it
/// goes up and the settler makes its surface again.
type Town = Rc<std::cell::Cell<(Option<&'static WorldStructure>, u32)>>;

/// The renderer's `settleLand` for the editor on a land the town follows (`SettleFn`): the land settled under what
/// the town now in `town` builds on it (`BuiltSurface::settle_cuts`), on a surface of its own made at the first earth
/// stroke on built land (and again when the town is laid out otherwise) and given the editor's land each time (it
/// solves itself whole again first); a copy of the surface as solved left in `out` for the ground, which takes it on
/// once the stroke is drawn (`stroke_done`) instead of solving again.
fn settler(town: Town, out: Settled) -> SettleFn {
    let mut surface: Option<(u32, BuiltSurface<'static>)> = None;
    Box::new(move |land, rect, before| {
        let (Some(world), laid) = town.get() else {
            return None;
        };
        match &mut surface {
            Some((n, s)) if *n == laid => {
                s.land.h.copy_from_slice(&land.h);
                s.land.wl.copy_from_slice(&land.wl);
            }
            _ => surface = surface_of(world, Some(land.clone())).map(|s| (laid, s)),
        }
        let (_, s) = surface.as_mut()?;
        let began = client_web::worker::now();
        let (more, change) = s.settle_cuts(rect, SETTLE_PASSES, Some(before));
        land.h.copy_from_slice(&s.land.h);
        *out.borrow_mut() = Some((world, s.clone(), change));
        crate::debug::span("land: settle", began, || None);
        more
    })
}

/// The lawn's grass in box `bx` (m) put on the land as it is now (`regroundGrass`; `colour`: a stroke done, its colours
/// too, `recolourGrass`), at the datum it is drawn lower by (`Lowered`).
fn grass_again(
    lot: &mut client_render::lot::Lot,
    ground: &client_render::ground::Ground<'static>,
    gpu: &client_render::device::Gpu,
    [x0, z0, x1, z1]: [f64; 4],
    colour: bool,
) {
    use client_scene::nature::grass::{recolour_grass, reground_grass};
    let Some(lawn) = &mut lot.lawn else { return };
    let painter = ground.layout.painter();
    let recoloured = colour
        .then(|| recolour_grass(&mut lawn.field, &painter, x0, z0, x1, z1))
        .flatten();
    let lowered = Lowered {
        land: &painter,
        by: ground.looks.datum,
    };
    reground_grass(&mut lawn.field, &lowered, x0, z0, x1, z1);
    match recoloured {
        // (Only the stroke's texels up to the GPU, not the whole field's colour and its mips.)
        Some(rect) => lawn.recoloured_in(gpu, rect),
        None => lawn.land_changed(gpu, false),
    }
}

/// A land's heights and pads `by` m lower (the game's grass is drawn at the datum, `lawn_parts`).
struct Lowered<'a> {
    land: &'a dyn GrassLand,
    by: f64,
}

impl GrassLand for Lowered<'_> {
    fn height_at(&self, x: f64, z: f64) -> f64 {
        self.land.height_at(x, z) - self.by
    }
    fn terrain_colour(&self, x: f64, z: f64, h: f64, out: &mut RGB) -> f64 {
        self.land.terrain_colour(x, z, h + self.by, out)
    }
    fn distance_to_town(&self, x: f64, z: f64) -> f64 {
        self.land.distance_to_town(x, z)
    }
    fn has_pads(&self) -> bool {
        self.land.has_pads()
    }
    fn pad_at(&self, x: f64, z: f64) -> Option<f64> {
        self.land.pad_at(x, z).map(|p| p - self.by)
    }
}

/// The land's heights round (`x`, `z`) out to `r` m (every 2 m), lowered by `lower`: the cursor's ground, as a
/// function that owns them (the overlays keep it).
fn patch_ground(land: &Land, x: f64, z: f64, r: f64, lower: f64) -> Box<dyn Fn(f64, f64) -> f64> {
    const STEP: f64 = 2.0;
    let n = ((r + 4.0) / STEP).ceil() as i64;
    let side = (2 * n + 1) as usize;
    let (x0, z0) = (x - n as f64 * STEP, z - n as f64 * STEP);
    let mut h = Vec::with_capacity(side * side);
    for j in 0..side {
        for i in 0..side {
            h.push(
                client_worldgen::land::height_at(land, x0 + i as f64 * STEP, z0 + j as f64 * STEP)
                    - lower,
            );
        }
    }
    Box::new(move |px, pz| {
        let fx = ((px - x0) / STEP).clamp(0.0, (side - 1) as f64);
        let fz = ((pz - z0) / STEP).clamp(0.0, (side - 1) as f64);
        let (i, j) = (fx.floor() as usize, fz.floor() as usize);
        let (i1, j1) = ((i + 1).min(side - 1), (j + 1).min(side - 1));
        let (tx, tz) = (fx - i as f64, fz - j as f64);
        let at = |a: usize, b: usize| h[b * side + a];
        (at(i, j) * (1.0 - tx) + at(i1, j) * tx) * (1.0 - tz)
            + (at(i, j1) * (1.0 - tx) + at(i1, j1) * tx) * tz
    })
}

impl LotView {
    /// The Land tab's share of the frame (in the game): what the player did and what came back done, a stroke held
    /// stamped, the land drawn as it changed. Whether frames must keep coming.
    pub(super) fn land_frame(&mut self, g: &mut Play, now: f64, renderer: &mut Renderer) -> bool {
        let up = g.session.game.live.mode == GameMode::Build
            && g.session.game.build.build_tab == BuildTab::Land;
        let events = std::mem::take(&mut g.land.queue.borrow_mut().events);
        let got = std::mem::take(&mut *g.land.inbox.borrow_mut());
        #[cfg(feature = "bench")]
        let scripted = g.land.script.is_some();
        #[cfg(not(feature = "bench"))]
        let scripted = false;
        if events.is_empty()
            && got.is_empty()
            && g.land.pending.is_empty()
            && !g.land.queue.borrow().stroking
            && !scripted
            && !up
        {
            return false;
        }
        let css = self.build.css();
        let lower = self.drawn_lower();
        // (The town the land is drawn under now, for the settler: another layout counted, `Town`.)
        if let Some(ground) = &self.ground {
            let now = ground.layout.laid_out();
            let (was, laid) = g.land.town.get();
            if !was.is_some_and(|w| std::ptr::eq(w, now)) {
                let same = was.is_some_and(|w| ground.layout.same_layout(w));
                g.land
                    .town
                    .set((Some(now), if same { laid } else { laid + 1 }));
            }
        }
        let mut asked = std::mem::take(&mut g.land.pending);
        {
            let tab = &mut g.land;
            let mut host = Host {
                game: &mut g.session.game,
                camera: &self.play.camera,
                css,
                land: self.ground.as_ref().map(|l| &l.layout),
                lower,
                asked: Vec::new(),
            };
            for got in got {
                match got {
                    Got::Water(Ok(w)) => match (tab.surveyed.take(), self.world.as_deref()) {
                        (Some(land), Some(world)) => {
                            let meta = world.meta.as_deref();
                            let built = BuiltLand {
                                width: world.width,
                                depth: world.depth,
                                plots: world.plots.iter().map(|p| [p.x, p.z, p.w, p.d]).collect(),
                                roads: meta.and_then(|m| m.roads.clone()).unwrap_or_default(),
                            };
                            let zones = meta.and_then(|m| m.zones.clone()).unwrap_or_default();
                            let has = meta.is_some_and(|m| m.land.is_some());
                            let settle = host
                                .land
                                .map(|_| settler(tab.town.clone(), tab.settled.clone()));
                            tab.mode.surveyed(
                                land,
                                (w.water, w.width, w.depth),
                                built,
                                zones,
                                has,
                                settle,
                                &mut host,
                            );
                        }
                        _ => tab.mode.survey_failed(&mut host),
                    },
                    Got::Water(Err(why)) => {
                        web_sys::console::warn_1(&format!("[land] the water mask: {why}").into());
                        tab.mode.survey_failed(&mut host);
                    }
                    Got::Sent(answer) => tab.mode.answered(answer, &mut host),
                    #[cfg(feature = "bench")]
                    Got::SimWet(id, x, z, mask) => {
                        let wet = mask.map(|m| sim_wet(&m, x, z));
                        let (ok, json) = match wet {
                            Ok(w) => (true, w.to_string()),
                            Err(why) => (false, why),
                        };
                        g.link
                            .to_shell(&client_web::worker::ToShell::Answer { id, ok, json });
                    }
                }
            }
            for e in events {
                match e {
                    Ev::Ready => {
                        tab.mode.ready(&mut host);
                    }
                    Ev::PutAway => tab.mode.put_away(&mut host),
                    Ev::Cancel => {
                        tab.mode.cancel(&mut host);
                    }
                    Ev::Undo => tab.mode.undo(&mut host),
                    Ev::Redo => tab.mode.redo(&mut host),
                    Ev::Reset => tab.mode.reset(&mut host),
                    Ev::Hover(x, y) => tab.mode.hover(x, y, &mut host),
                    Ev::Leave => tab.mode.leave(&mut host),
                    Ev::Press(x, y) => {
                        tab.mode.press(x, y, now, &mut host);
                    }
                    Ev::Release => tab.mode.release(now, &mut host),
                }
            }
            let held = tab.mode.frame(now, &mut host);
            tab.queue.borrow_mut().stroking = held;
            #[cfg(feature = "bench")]
            if let Some(s) = &mut tab.script {
                script_frame(s, &mut tab.mode, now, &mut host, &g.link);
                if s.sent.is_some_and(|(sent, _)| sent) && !host.game.build.land.busy {
                    let s = tab.script.take().expect("there");
                    let (_, rect) = s.sent.expect("ended");
                    let refused = tab.mode.last_refusal.clone();
                    let json = serde_json::json!({ "changed": rect.is_some(),
                        "rect": rect.map(|r| serde_json::json!({ "i0": r.i0, "j0": r.j0, "i1": r.i1, "j1": r.j1 })),
                        "hint": host.game.build.land.hint, "refused": refused, "frames": s.frames, "stamps": s.stamps });
                    g.link.to_shell(&client_web::worker::ToShell::Answer {
                        id: s.id,
                        ok: true,
                        json: json.to_string(),
                    });
                }
            }
            asked.append(&mut host.asked);
        }
        let more = g.land.queue.borrow().stroking || scripted;
        for a in asked {
            self.land_asked(g, a, renderer, lower);
        }
        more
    }

    /// What the land mode asked of its host, done: the survey asked (the land as drawn, the simulation's water mask),
    /// a command sent, the land drawn again, the cursor.
    fn land_asked(&mut self, g: &mut Play, asked: Asked, renderer: &mut Renderer, lower: f64) {
        let (wake, inbox) = (self.wake.clone(), g.land.inbox.clone());
        match asked {
            Asked::Survey => {
                let land = self.ground.as_ref().map(|gr| {
                    let l = &gr.layout;
                    l.height_field().cloned().unwrap_or_else(|| {
                        let (w, d) = client_render::ground::tiles::world_size(l);
                        client_scene::land_bake::bake_land(l, w, d)
                    })
                });
                let answer = self
                    .loading
                    .borrow()
                    .bridge
                    .as_ref()
                    .map(|b| b.water_mask());
                match (land, answer) {
                    (Some(land), Some(answer)) => {
                        g.land.surveyed = Some(land);
                        wasm_bindgen_futures::spawn_local(async move {
                            let got = answer.await;
                            inbox.borrow_mut().push(Got::Water(got));
                            wake();
                        });
                    }
                    _ => inbox
                        .borrow_mut()
                        .push(Got::Water(Err("no land in view".into()))),
                }
            }
            Asked::Send(command) => {
                let answer = self
                    .loading
                    .borrow()
                    .bridge
                    .as_ref()
                    .map(|b| b.shape_land(command));
                let Some(answer) = answer else {
                    inbox.borrow_mut().push(Got::Sent(Err("no game".into())));
                    return;
                };
                wasm_bindgen_futures::spawn_local(async move {
                    let got = answer.await;
                    inbox.borrow_mut().push(Got::Sent(got));
                    wake();
                });
            }
            Asked::SetLand(land) => {
                if let (Some(ground), Some(lot)) = (&mut self.ground, &mut self.lot) {
                    ground.set_land(lot, &renderer.gpu, Some(land));
                    if let Some(water) = &mut self.water {
                        water.set_land(&ground.layout);
                    }
                    renderer.gate.scene_changed();
                }
                street_on_land(self.ground.as_ref(), self.street.as_deref());
                self.datum_moved(renderer);
            }
            Asked::Changed(rect, done) => {
                let (Some(e), Some(ground), Some(lot)) =
                    (g.land.mode.current(), &mut self.ground, &mut self.lot)
                else {
                    return;
                };
                // (What the settler solved is this stroke's only: let go of whatever is done.)
                let settled = if done {
                    g.land.settled.borrow_mut().take()
                } else {
                    None
                };
                // (The woods grown again where the land changed, once a stroke, an undo or a redo is done.)
                let mut regrow = None;
                // (The lawn's grass grounded again where the land changed, its colours too once done: box, colour.)
                let mut grass = None;
                if !crate::main_loop::setup::copy_rect(ground, &e.land, &rect) {
                    ground.set_land(lot, &renderer.gpu, Some(e.land.clone()));
                    regrow = Some(None);
                } else if done {
                    // (The surface the settler solved for this stroke taken on: not solved twice.)
                    let began = client_web::worker::now();
                    // (The town may have been laid again since the settler was made, on the same lots and roads.)
                    let taken = settled.filter(|(world, ..)| {
                        std::ptr::eq(*world, ground.layout.laid_out())
                            || ground.layout.same_layout(world)
                    });
                    let one = taken.is_some();
                    if let Some((_, surface, change)) = taken {
                        ground.layout.take_settled(surface, change);
                    }
                    let drawn = ground.stroke_done(lot, &renderer.gpu, rect, false);
                    crate::debug::span("land: stroke drawn", began, || {
                        Some(
                            if one {
                                "settled surface taken"
                            } else {
                                "solved"
                            }
                            .into(),
                        )
                    });
                    if let Some(bx) = drawn {
                        if let Some(water) = &mut self.water {
                            let tiles = ground
                                .tiles
                                .frame
                                .map(|f| f.tiles_in(bx))
                                .unwrap_or_default();
                            water.tiles_changed(&ground.layout, &tiles);
                        }
                        regrow = Some(Some(bx));
                        grass = Some((bx, true));
                    }
                } else {
                    let tiles = ground.stamp(lot, &renderer.gpu, rect);
                    if let Some(water) = &mut self.water {
                        water.tiles_changed(&ground.layout, &tiles);
                    }
                    let bx = client_render::ground::tiles::Tiles::land_box(
                        &ground.layout,
                        &rect,
                        client_scene::land_bake::CELL,
                        0.0,
                    );
                    grass = Some((bx, false));
                }
                if let Some(water) = &mut self.water {
                    water.flow_changed(&ground.layout, rect, done);
                }
                if let (Some(bx), Some(plants)) = (regrow, &mut self.plants) {
                    plants.woods_again(lot, &renderer.gpu, &mut ground.layout, bx, renderer.diag);
                }
                if regrow.is_some() {
                    street_on_land(self.ground.as_ref(), self.street.as_deref());
                    self.datum_moved(renderer);
                }
                // (After the datum: the grass is drawn at the datum as it is now.)
                if let (Some((bx, colour)), Some(ground), Some(lot)) =
                    (grass, &self.ground, &mut self.lot)
                {
                    grass_again(lot, ground, &renderer.gpu, bx, colour);
                }
                renderer.gate.scene_changed();
            }
            Asked::Cursor(cursor) => {
                let i = &mut self.build.interact;
                if i.cursor != cursor {
                    self.build.cursor_ground = match (&cursor, g.land.mode.current()) {
                        (Some(c), Some(e)) => {
                            Some(patch_ground(&e.land, c.x, c.z, c.radius, lower))
                        }
                        _ => None,
                    };
                    let i = &mut self.build.interact;
                    i.cursor = cursor;
                    i.changed = true;
                }
            }
            Asked::Toast(why) => g.session.toast(&why),
        }
    }
}

impl LotView {
    /// The viewed lot's pad moved with the land under the town (a stroke, an undo or a redo: `landUnderTown`'s
    /// `applyDatum`): the world drawn at its new depth (the street, the ground and its pads, the water, the woods, the
    /// lawn's grass), the lot staying at 0 on its pad, and the camera's target moved with the world so nothing jumps
    /// (it then eases onto the ground under it).
    fn datum_moved(&mut self, renderer: &mut Renderer) {
        let (Some(street), Some(lot)) = (self.street.as_deref(), self.lot.as_mut()) else {
            return;
        };
        let Some((was, now)) = street.borrow_mut().pad_again(lot) else {
            return;
        };
        if let Some(ground) = &mut self.ground {
            ground.set_datum(lot, now);
        }
        if let Some(water) = &mut self.water {
            water.set_datum(lot, now);
        }
        if let Some(plants) = &mut self.plants {
            plants.set_datum(lot, now);
        }
        let dy = was - now;
        if let Some(lawn) = &mut lot.lawn {
            // (Each patch's height, then its slopes.)
            for h in lawn.field.ground.iter_mut().step_by(3) {
                *h += dy as f32;
            }
            lawn.land_changed(&renderer.gpu, false);
        }
        self.play.orbit.target.y += dy;
        renderer.gate.scene_changed();
    }
}

/// Whether the 1 m tile at (`x`, `z`) is water to the simulation (`simWet`: the mask's runs of `[length, wet]`).
#[cfg(feature = "bench")]
fn sim_wet(m: &WaterMask, x: f64, z: f64) -> bool {
    let k = (z.floor() * m.width + x.floor()) as i64;
    let mut at = 0i64;
    for run in m.water.chunks(2) {
        let n = run[0] as i64;
        if k < at + n {
            return run.get(1).is_some_and(|w| *w != 0.0);
        }
        at += n;
    }
    false
}

/// The scripted stroke's frame (`landHook.ts`'s `stroke` in the game): its next point stamped on the editor and drawn,
/// the frames' and stamps' times; after the last, the stroke ended and its patch sent as the player's is.
#[cfg(feature = "bench")]
fn script_frame(
    s: &mut Script,
    mode: &mut LandMode,
    now: f64,
    host: &mut Host,
    _link: &client_web::worker::Link,
) {
    if s.sent.is_some() {
        return;
    }
    let t = client_web::worker::now();
    let Some(e) = mode.current() else {
        s.sent = Some((true, None));
        return;
    };
    if s.next == 0 {
        if let Some(rect) = e.begin(s.brush, s.points[0][0], s.points[0][1]) {
            host.land_changed(&rect, false);
        }
    } else if s.next < s.points.len() {
        s.frames.push(now - s.last);
        let dt = s.dt.unwrap_or(((now - s.last) / 1000.0).min(0.1));
        let [x, z] = s.points[s.next];
        if let Some(rect) = e.move_to(x, z, dt) {
            host.land_changed(&rect, false);
        }
    } else {
        s.frames.push(now - s.last);
        let id = e.end();
        let rect = id.and_then(|id| e.patch(id)).map(|p| p.rect);
        if let Some(r) = rect {
            host.land_changed(&r, true);
        }
        if let Some(id) = id {
            mode.commit(id, host);
        }
        s.sent = Some((true, rect));
        return;
    }
    s.next += 1;
    s.last = now;
    s.stamps.push(client_web::worker::now() - t);
}

/// The land under the town moved or was taken on (`landUnderTown`; a stroke, an undo or a redo done, a lot built): the
/// street stands on the landscape's surface as solved now, one surface for the land and what stands on it, and plans
/// again the chunks whose heights moved. Nothing when it stands on it already or the town is on flat land.
pub(super) fn street_on_land(
    ground: Option<&client_render::ground::Ground<'static>>,
    street: Option<&RefCell<client_render::street::Street>>,
) {
    let (Some(ground), Some(street)) = (ground, street) else {
        return;
    };
    let Some(surface) = &ground.layout.surface else {
        return;
    };
    let mut s = street.borrow_mut();
    if !s.stands_on(surface) {
        s.land_moved(surface.clone());
    }
}

/// The street's reads in the game (bench builds; `PlayCanvasRenderer.ts`'s for `land.mjs`): the landscape's surface
/// (the built land the street, the pads and the paths sit on) against the street's and the terrain as drawn.
#[cfg(feature = "bench")]
impl LotView {
    fn street_read(&self, name: &str, args: &[serde_json::Value]) -> serde_json::Value {
        use serde_json::{Value, json};
        let surface = self.ground.as_ref().and_then(|g| g.layout.surface.as_ref());
        let street = self.street.as_ref().map(|s| s.borrow());
        let points = || {
            args.first()
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .map(|p| (p[0].as_f64().unwrap_or(0.0), p[1].as_f64().unwrap_or(0.0)))
        };
        match name {
            // (The decks the street draws, and whether it stands on the landscape's surface.)
            "__streetBridges" => {
                let decks = street.as_ref().map_or(0, |s| s.bridge_count());
                let on = matches!((&street, surface), (Some(st), Some(su)) if st.stands_on(su));
                json!({ "decks": decks, "onLand": on })
            }
            // (How far the street's heights stand off the landscape's surface at the points, m, the most; null with none.)
            "__streetGap" => match (&street, surface) {
                (Some(st), Some(su)) => json!(
                    points()
                        .map(|(x, z)| (st.level_at(x, z).unwrap_or(0.0) - su.at(x, z)).abs())
                        .fold(0.0, f64::max)
                ),
                _ => Value::Null,
            },
            // (The ground as drawn at each point: what is built there, the terrain, and the grass's ground where a patch
            // grows any: its plane, as the TS's `drawnAt`.)
            _ => {
                let lower = self.drawn_lower();
                let tiles = self.ground.as_ref().map(|g| &g.tiles);
                let field = self
                    .lot
                    .as_ref()
                    .and_then(|l| l.lawn.as_ref())
                    .map(|l| &l.field);
                let grass = |x: f64, z: f64| {
                    let g = field?;
                    let p = client_scene::nature::grass::GRASS.patch;
                    let (i, j) = (((x - g.x0) / p).floor(), ((z - g.z0) / p).floor());
                    if i < 0.0 || j < 0.0 || i >= g.pw as f64 || j >= g.pd as f64 {
                        return None;
                    }
                    let n = j as usize * g.pw + i as usize;
                    (g.patches[n] != 0).then(|| {
                        let k = n * 3;
                        f64::from(g.ground[k])
                            + f64::from(g.ground[k + 1]) * (x - g.x0 - i * p)
                            + f64::from(g.ground[k + 2]) * (z - g.z0 - j * p)
                    })
                };
                Value::Array(
                    points()
                        .map(|(x, z)| {
                            let terrain = tiles.and_then(|t| t.drawn_at(x, z)).map(|h| h - lower);
                            let built = surface.map(|s| s.at(x, z) - lower);
                            json!({ "built": built, "terrain": terrain, "grass": grass(x, z) })
                        })
                        .collect(),
                )
            }
        }
    }
}

/// `__land` in the game (bench builds; `landHook.ts` as the Land tab puts it up): scripted strokes sent as the
/// player's, undo and redo, the land read at a point, `simWet`.
#[cfg(feature = "bench")]
impl LotView {
    pub(super) fn land_hook(
        &mut self,
        g: &mut Play,
        id: u32,
        name: &str,
        args: &[serde_json::Value],
    ) -> Option<Result<serde_json::Value, String>> {
        use crate::main_loop::setup::land_hooks;
        use serde_json::{Value, json};
        let num = |i: usize| args.get(i).and_then(Value::as_f64);
        // The street's reads (`__streetBridges`, `__streetGap`, `__groundDrawn`): the landscape's surface (the built land
        // the street, the pads and the paths sit on) against the street's and the terrain as drawn, as the TS's.
        if name.starts_with("__street") || name == "__groundDrawn" {
            return Some(Ok(self.street_read(name, args)));
        }
        if name == "__land.refusal" {
            return Some(Ok(json!(g.land.mode.last_refusal)));
        }
        if name == "__land.simWet" {
            let (x, z) = (num(0).unwrap_or(0.0), num(1).unwrap_or(0.0));
            let answer = self
                .loading
                .borrow()
                .bridge
                .as_ref()
                .map(|b| b.water_mask())?;
            let (inbox, wake) = (g.land.inbox.clone(), self.wake.clone());
            wasm_bindgen_futures::spawn_local(async move {
                let got = answer.await;
                inbox.borrow_mut().push(Got::SimWet(id, x, z, got));
                wake();
            });
            return None;
        }
        if name == "__landDebug.settled" {
            return Some(Ok(Value::Null));
        }
        let lower = self.drawn_lower();
        let mut host = Host {
            game: &mut g.session.game,
            camera: &self.play.camera,
            css: self.build.css(),
            land: self.ground.as_ref().map(|l| &l.layout),
            lower,
            asked: Vec::new(),
        };
        let r = match name {
            "__land.undo" | "__land.redo" => {
                if name == "__land.undo" {
                    g.land.mode.undo(&mut host);
                } else {
                    g.land.mode.redo(&mut host);
                }
                Ok(stats(&mut g.land.mode))
            }
            "__land.stroke" => {
                let tool = args
                    .first()
                    .and_then(Value::as_str)
                    .and_then(crate::main_loop::setup::land_tool_named);
                let points: Vec<[f64; 2]> = args
                    .get(1)
                    .and_then(Value::as_array)
                    .map(|a| {
                        a.iter()
                            .filter_map(|p| Some([p.get(0)?.as_f64()?, p.get(1)?.as_f64()?]))
                            .collect()
                    })
                    .unwrap_or_default();
                match (tool, points.is_empty(), g.land.mode.current().is_some()) {
                    (_, _, false) => Err("no land to shape yet".into()),
                    (None, _, _) => Err("no such tool".into()),
                    (_, true, _) => Err("no points".into()),
                    (Some(tool), false, true) => {
                        g.land.script = Some(Script {
                            id,
                            brush: Brush {
                                tool,
                                radius: num(2).unwrap_or(10.0),
                                strength: num(3).unwrap_or(0.5),
                                height: num(4),
                            },
                            points,
                            next: 0,
                            frames: Vec::new(),
                            stamps: Vec::new(),
                            last: f64::NAN,
                            dt: num(5),
                            sent: None,
                        });
                        return None;
                    }
                }
            }
            _ => match g.land.mode.current() {
                None => Err("no land to shape yet".into()),
                Some(e) => match name {
                    "__land.stats" => Ok(stats_of(e)),
                    _ => land_hooks::read(e, name, args),
                },
            },
        };
        // (Undo and redo draw again in the frame: their asks are kept for it.)
        let asked = std::mem::take(&mut host.asked);
        g.land.pending.extend(asked);
        Some(r)
    }
}

#[cfg(feature = "bench")]
fn stats_of(e: &client_worldgen::land_edit::LandEditor) -> serde_json::Value {
    let s = e.stats();
    let c = e.changed();
    serde_json::json!({ "undo": s.undo, "redo": s.redo, "bytes": s.bytes, "edited": s.edited, "cols": e.land.cols,
        "rows": e.land.rows, "changed": { "heights": c.heights, "water": c.water, "cover": c.cover } })
}

#[cfg(feature = "bench")]
fn stats(mode: &mut LandMode) -> serde_json::Value {
    mode.current()
        .map_or(serde_json::Value::Null, |e| stats_of(e))
}
