//! The frame (RUST-PLAN.md 2.1 passes 0 and 0b, 6.4 rows 2.1, 4, 5, 7 and 16, R-01): the pacer (a cap in whole
//! refreshes), the hold gate, the budgeter, the resolution, the stats, GPU timing and the `?diag=` switches,
//! around the passes the other packages record.
//!
//! **Hold gate.** A scene dirty counter and an interface dirty counter. Neither changed, nobody waits for a frame,
//! no budgeted job is wanted and no water flows in view: the refresh submits nothing, does not call
//! `getCurrentTexture` (the canvas keeps its last picture), and asks for no next refresh. Only the interface
//! changed: an interface-only frame (pass 14 alone). Behind a full-screen menu (`cover`) the scene draws
//! `HOLD_FRAMES` more, then only for waiters; the interface still draws.

use crate::budget::{Budget, Due};
use crate::device::Gpu;
use crate::stats::{Counts, Stats, Vram};
use crate::timing::Timing;
use client_base::quality::{GraphicsPreset, RenderQuality};
use client_base::render_types::{RenderStats, RenderVram};
use client_base::resolution::render_scale;
use client_scene::pacing::FramePacer;

/// Frames the scene still draws once a full-screen menu covers it (its frosted glass shows the last).
pub const HOLD_FRAMES: u32 = 2;
/// A longer step between frames is a stall, not a jump (ms).
pub const MAX_FRAME_MS: f64 = 100.0;
/// The first frame's step (ms).
const FIRST_FRAME_MS: f64 = 1000.0 / 60.0;

/// The `?diag=` switches kept (RUST-PLAN.md 3.2; `debug/benchFlags.ts`'s, without `nowarm`, which is accepted and
/// ignored so old command lines run). Each package reads its own.
pub const DIAGS: [&str; 31] = [
    "noshadows",
    "noaa",
    "nonature",
    "nowoods",
    "nofarwoods",
    "noflowers",
    "nograss",
    "nolamps",
    "nomirrors",
    "noglass",
    "nonight",
    "noao",
    "noclouds",
    "nolayers",
    "noflow",
    "freeze",
    "albedo",
    "normals",
    "nosims",
    "linear",
    "shaders",
    "notown",
    "notownwoods",
    "noimpostors",
    "notownground",
    "notownbuildings",
    "wholeshadows",
    "nobloom",
    "nocars",
    "nosignals",
    "nobirds",
];

/// The `?diag=` switches on, a bit each (`DIAGS`' order).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Diag(u32);

impl Diag {
    /// From the names asked for (`client_logic::bench_flags::bench_diag`); unknown names (and `nowarm`) are ignored.
    pub fn from_names<'a>(names: impl IntoIterator<Item = &'a str>) -> Diag {
        Diag(names.into_iter().fold(0, |bits, name| {
            bits | DIAGS.iter().position(|d| *d == name).map_or(0, |i| 1 << i)
        }))
    }

    /// Whether the switch `name` (one of `DIAGS`) is on.
    pub fn has(self, name: &str) -> bool {
        DIAGS
            .iter()
            .position(|d| *d == name)
            .is_some_and(|i| self.0 & (1 << i) != 0)
    }

    /// The switches on, by name.
    pub fn names(self) -> impl Iterator<Item = &'static str> {
        DIAGS
            .into_iter()
            .enumerate()
            .filter(move |(i, _)| self.0 & (1 << i) != 0)
            .map(|(_, d)| d)
    }
}

/// What a drawn frame redraws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// The scene and the interface.
    Scene,
    /// The interface alone, composed again from the kept picture (pass 14).
    Interface,
}

/// Pass 0: whether a refresh draws.
#[derive(Clone, Debug)]
pub struct Gate {
    scene: u64,
    drawn_scene: u64,
    interface: u64,
    drawn_interface: u64,
    /// A full-screen menu covers the view; the scene frames it still draws.
    covered: bool,
    covered_frames: u32,
    /// Frames someone waits for (drawn whatever else holds).
    forced: u32,
    /// Water flows in view: the scene at this interval (ms) even when nothing else changed.
    flow: Option<f64>,
    last_flow: f64,
    /// `holdStillFrames` (off: every refresh draws the scene, `?snapshot=0`).
    hold_still: bool,
}

impl Gate {
    pub fn new(hold_still: bool) -> Gate {
        Gate {
            // (The first refresh draws.)
            scene: 1,
            drawn_scene: 0,
            interface: 0,
            drawn_interface: 0,
            covered: false,
            covered_frames: 0,
            forced: 0,
            flow: None,
            last_flow: f64::NEG_INFINITY,
            hold_still,
        }
    }

    pub fn scene_changed(&mut self) {
        self.scene += 1;
    }

    pub fn interface_changed(&mut self) {
        self.interface += 1;
    }

    /// A full-screen menu covers the view (`hold`): the scene draws `HOLD_FRAMES` more, then only for waiters.
    pub fn cover(&mut self, on: bool) {
        if on && !self.covered {
            self.covered_frames = HOLD_FRAMES;
        }
        self.covered = on;
    }

    /// `n` more frames drawn in full, whatever holds (`framesRendered`).
    pub fn force(&mut self, n: u32) {
        self.forced = self.forced.max(n);
    }

    /// Water flows in view at `hz` (None: it does not).
    pub fn flow(&mut self, hz: Option<f64>) {
        self.flow = hz.filter(|hz| *hz > 0.0).map(|hz| 1000.0 / hz);
    }

    fn scene_wanted(&self) -> bool {
        self.scene != self.drawn_scene && (!self.covered || self.covered_frames > 0)
    }

    /// What the refresh at `now` draws; `jobs`: a budgeted job would run.
    pub fn decide(&self, now: f64, jobs: bool) -> Option<Kind> {
        let flows = !self.covered && self.flow.is_some_and(|every| now - self.last_flow >= every);
        if self.forced > 0 || !self.hold_still || self.scene_wanted() || flows || jobs {
            Some(Kind::Scene)
        } else if self.interface != self.drawn_interface {
            Some(Kind::Interface)
        } else {
            None
        }
    }

    /// A refresh must be asked for (`jobs`: a budgeted job is wanted).
    pub fn wants(&self, jobs: bool) -> bool {
        self.forced > 0
            || !self.hold_still
            || self.scene_wanted()
            || (!self.covered && self.flow.is_some())
            || jobs
            || self.interface != self.drawn_interface
    }

    fn drawn(&mut self, kind: Kind, now: f64) {
        self.drawn_interface = self.interface;
        if kind == Kind::Scene {
            self.drawn_scene = self.scene;
            self.forced = self.forced.saturating_sub(1);
            self.last_flow = now;
            if self.covered {
                self.covered_frames = self.covered_frames.saturating_sub(1);
            }
        }
    }
}

/// A frame being recorded: its kind, its clocks, the jobs that run in it, the canvas' texture, the encoder; the
/// passes are begun through it so each is timed and counted.
pub struct Frame<'r> {
    pub kind: Kind,
    /// Milliseconds since the last drawn frame (0 while frozen; at most `MAX_FRAME_MS`).
    pub step: f64,
    /// The shown clock (ms): it runs only on drawn scene frames, so wind and clouds stop while held.
    pub shown_ms: f64,
    /// The wind's clock (s): the shown clock's, or `Renderer::held_wind`.
    pub wind_s: f64,
    /// The frame time (ms, the frame callback's clock).
    pub now: f64,
    /// The budgeted jobs that run in this frame.
    pub jobs: Due,
    pub diag: Diag,
    pub gpu: &'r Gpu,
    /// The canvas' texture (native pixels).
    pub view: &'r wgpu::TextureView,
    pub encoder: wgpu::CommandEncoder,
    timing: &'r mut Timing,
    counts: &'r mut Counts,
}

impl Frame<'_> {
    /// A render pass, timed as `name` while GPU times are measured (its `timestamp_writes` are the wrapper's).
    pub fn pass<'p>(
        &'p mut self,
        name: &'static str,
        desc: wgpu::RenderPassDescriptor<'_>,
    ) -> wgpu::RenderPass<'p> {
        self.counts.passes += 1;
        let timestamp_writes = self.timing.render(name);
        self.encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some(name),
            timestamp_writes,
            ..desc
        })
    }

    /// A compute pass, timed as `name`.
    pub fn compute<'p>(&'p mut self, name: &'static str) -> wgpu::ComputePass<'p> {
        self.counts.passes += 1;
        let timestamp_writes = self.timing.compute(name);
        self.encoder
            .begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some(name),
                timestamp_writes,
            })
    }

    /// `n` draw commands issued (`RenderStats.draw_calls`).
    pub fn drew(&mut self, n: u32) {
        self.counts.draws += n;
    }

    /// The sun's map was drawn again with `draws` draw commands (`drew` counts them too): over the kept picture of
    /// the still casters, or (`why`) that picture too.
    pub fn sun_drew(&mut self, draws: u32, why: Option<crate::policy::sun::Still>) {
        self.counts.shadow_draws += draws;
        self.counts.sun = why.map_or(1, |w| 2 + w as u8);
    }

    /// Of the draw commands `drew` counted: those into the lamps' layers, the depth pre-pass and the mirrors.
    pub fn views_drew(&mut self, lamp: u32, pre: u32, mirror: u32) {
        self.counts.lamp_draws += lamp;
        self.counts.pre_draws += pre;
        self.counts.mirror_draws += mirror;
    }

    /// A buffer upload, counted.
    pub fn write(&mut self, buffer: &wgpu::Buffer, offset: u64, data: &[u8]) {
        self.counts.writes += 1;
        self.gpu.queue.write_buffer(buffer, offset, data);
    }

    /// What is recorded so far submitted now, and a new encoder for the rest: the uploads written after it apply to
    /// the rest only (R-20: one studio drawn from several cameras in a frame, its frame block written for each).
    pub fn flush(&mut self) {
        let next = self.gpu.device.create_command_encoder(&Default::default());
        let done = std::mem::replace(&mut self.encoder, next);
        self.gpu.queue.submit([done.finish()]);
        self.counts.submits += 1;
    }

    /// A render bundle recorded again, counted.
    pub fn rerecorded(&mut self) {
        self.counts.bundles += 1;
    }
}

/// The renderer's frame loop: the device and everything that decides when and how a frame is drawn.
pub struct Renderer {
    pub gpu: Gpu,
    pub gate: Gate,
    pub pacer: FramePacer,
    pub budget: Budget,
    pub timing: Timing,
    pub stats: Stats,
    pub diag: Diag,
    pub quality: RenderQuality,
    /// The resolution setting: lines drawn (720 to 2160), at most the canvas' own.
    resolution: f64,
    /// `?diag=freeze` or `set_frozen`: the clocks stand (each frame's step is 0).
    frozen: bool,
    /// Fixed-step playback (the bench's `run`): the frame's clock, set for each frame (None: the refresh's time). The
    /// pacer keeps the refresh's.
    pub fixed: Option<f64>,
    /// The last drawn frame's time (ms).
    last: Option<f64>,
    shown_ms: f64,
    /// The bench's `?wind=<s>`: the wind's clock held there (the grass's gusts and the plants' sway stand in the same
    /// places on every page, the TS's too: the picture tools' pairs). None: the shown clock's.
    pub held_wind: Option<f64>,
}

impl Renderer {
    /// The renderer on `gpu`, with the preset's knobs, the resolution setting (lines), the frame rate cap (0: none)
    /// and the `?diag=` switches.
    pub fn new(
        gpu: Gpu,
        quality: RenderQuality,
        resolution: f64,
        fps_cap: f64,
        diag: Diag,
    ) -> Renderer {
        let timing = Timing::new(&gpu.device, &gpu.queue, gpu.features);
        let mut pacer = FramePacer::new();
        pacer.set_cap(fps_cap);
        let mut renderer = Renderer {
            gate: Gate::new(quality.settings.hold_still_frames),
            pacer,
            budget: Budget::default(),
            stats: Stats::default(),
            frozen: diag.has("freeze"),
            fixed: None,
            diag,
            quality,
            resolution,
            last: None,
            shown_ms: 0.0,
            held_wind: None,
            timing,
            gpu,
        };
        // The timing's query set (8 B a slot) and its resolve and read buffers.
        if renderer
            .gpu
            .features
            .contains(wgpu::Features::TIMESTAMP_QUERY)
        {
            renderer.stats.vram.other += f64::from(crate::timing::MAX_PASSES) * 16.0 * 5.0;
        }
        renderer.count_canvas(1.0);
        renderer
    }

    fn count_canvas(&mut self, sign: f64) {
        let (w, h) = self.gpu.size();
        let texel = self.gpu.format.block_copy_size(None).unwrap_or(4);
        self.stats.vram.textures += sign * f64::from(w) * f64::from(h) * f64::from(texel);
    }

    /// The canvas is `width` × `height` device pixels now.
    pub fn resize(&mut self, width: u32, height: u32) {
        self.count_canvas(-1.0);
        if self.gpu.resize(width, height) {
            self.gate.scene_changed();
        }
        self.count_canvas(1.0);
    }

    /// The resolution setting (lines).
    pub fn set_resolution(&mut self, lines: f64) {
        if lines != self.resolution {
            self.resolution = lines;
            self.gate.scene_changed();
        }
    }

    /// Another preset's knobs (the Graphics setting, as the next game opens): the lot built after it takes them, the
    /// caller starts their pipeline set (`pipelines::Set::start`). Whether they changed.
    pub fn set_quality(&mut self, quality: RenderQuality) -> bool {
        if quality == self.quality {
            return false;
        }
        self.gate.hold_still = quality.settings.hold_still_frames;
        self.quality = quality;
        self.gate.scene_changed();
        true
    }

    pub fn set_fps_cap(&mut self, fps: f64) {
        self.pacer.set_cap(fps);
    }

    /// The scene's size in pixels and its share of the canvas along each side: the resolution's lines, never more
    /// than the canvas has. The canvas and the interface stay at native pixels.
    pub fn render_size(&self) -> (u32, u32, f64) {
        let (w, h) = self.gpu.size();
        let scale = render_scale(f64::from(h), self.resolution);
        let side = |n: u32| ((f64::from(n) * scale).round() as u32).max(1);
        (side(w), side(h), scale)
    }

    /// The shown clock (ms): drawn scene frames' steps summed.
    pub fn shown_ms(&self) -> f64 {
        self.shown_ms
    }

    /// The shown clock from 0 again (fixed-step playback's start, the TS's `restartClocks`): what moves by it only
    /// for the eye (the wind, the clouds' shadows, the water) starts as on a page just opened.
    pub fn restart_shown(&mut self) {
        self.shown_ms = 0.0;
    }

    /// The clocks stand (`setFrozen`; `?diag=freeze` from the start).
    pub fn set_frozen(&mut self, on: bool) {
        self.frozen = on;
    }

    /// The clocks stand (`?diag=freeze`, `set_frozen`).
    pub fn frozen(&self) -> bool {
        self.frozen
    }

    /// `n` frames drawn in full whatever holds; the number of drawn frames at which they are done
    /// (`framesRendered`: the caller waits for `stats.frames` to reach it).
    pub fn want_frames(&mut self, n: u32) -> u64 {
        self.gate.force(n);
        self.stats.frames + u64::from(n)
    }

    /// GPU times wanted by one more asker (`measureGpu`), or one fewer.
    pub fn measure_gpu(&mut self, on: bool) {
        self.timing.measure(on);
    }

    /// A refresh must be asked for.
    pub fn wants_frame(&self) -> bool {
        self.gate.wants(self.budget.pending())
    }

    /// The refresh at `now` (ms, the frame callback's time; `cpu_start` the client's frame start on the hooks'
    /// clock). Draws when the gate and the pacer say so, through `draw`. Whether another refresh must be asked for.
    pub fn frame(&mut self, now: f64, cpu_start: f64, draw: impl FnOnce(&mut Frame)) -> bool {
        // (Natively mapped readbacks and the device's callbacks need a poll; on the web it does nothing.)
        let _ = self.gpu.device.poll(wgpu::PollType::Poll);
        self.timing.collect();
        if !self.wants_frame() {
            self.stats.held += 1;
            return false;
        }
        self.pacer.request_animation_frame();
        // (Fixed-step playback draws as fast as the frames come: no cap.)
        if self.fixed.is_none() && !self.pacer.on_refresh(now) {
            // Not this refresh (the cap).
            return true;
        }
        let now = self.fixed.unwrap_or(now);
        let Some(kind) = self.gate.decide(now, self.budget.any_due(now)) else {
            // Waiting for a job's slot or the water's next frame: nothing to draw yet.
            self.stats.held += 1;
            return self.wants_frame();
        };
        let Some(target) = self.gpu.target() else {
            return true;
        };
        let since = self
            .last
            .map_or(FIRST_FRAME_MS, |last| (now - last).min(MAX_FRAME_MS));
        self.last = Some(now);
        let step = if self.frozen { 0.0 } else { since };
        if kind == Kind::Scene {
            self.shown_ms += step;
        }
        let jobs = if kind == Kind::Scene {
            self.budget.plan(now)
        } else {
            Due::default()
        };
        self.timing.begin();
        let mut frame = Frame {
            kind,
            step,
            shown_ms: self.shown_ms,
            wind_s: self.held_wind.unwrap_or(self.shown_ms / 1000.0),
            now,
            jobs,
            diag: self.diag,
            gpu: &self.gpu,
            view: &target.view,
            encoder: self.gpu.device.create_command_encoder(&Default::default()),
            timing: &mut self.timing,
            counts: &mut self.stats.now,
        };
        draw(&mut frame);
        let Frame { mut encoder, .. } = frame;
        self.timing.end(&mut encoder);
        let submitted = (self.gpu.hooks.now)();
        self.gpu.queue.submit([encoder.finish()]);
        self.stats.now.submits += 1;
        if let Some(texture) = target.surface {
            self.gpu.queue.present(texture);
        }
        self.timing
            .submitted(&self.gpu.queue, submitted, self.gpu.hooks.now);
        self.gate.drawn(kind, now);
        self.stats.drawn(since, (self.gpu.hooks.now)() - cpu_start);
        self.wants_frame()
    }

    /// `stats()`: today's fields, the same meanings.
    pub fn stats(&self) -> RenderStats {
        let (render_width, render_height, render_scale) = self.render_size();
        let Vram {
            textures, geometry, ..
        } = self.stats.vram;
        RenderStats {
            backend: match self.gpu.info.backend {
                wgpu::Backend::BrowserWebGpu => "WebGPU".into(),
                other => format!("{other:?}"),
            },
            preset: match self.quality.preset {
                GraphicsPreset::Low => "low",
                GraphicsPreset::Medium => "medium",
                GraphicsPreset::High => "high",
            }
            .into(),
            fps: self.stats.fps(),
            frame_ms: self.stats.frame_ms,
            cpu_ms: self.stats.cpu_ms,
            draw_calls: if self.wants_frame() {
                f64::from(self.stats.last.draws)
            } else {
                0.0
            },
            hold_still_frames: !self.wants_frame(),
            render_width: f64::from(render_width),
            render_height: f64::from(render_height),
            render_scale,
            refresh_hz: self.pacer.refresh_hz(),
            refresh_divisor: self.pacer.divisor,
            gpu_ms: self.timing.recent_ms(),
            residents_ms: self.stats.residents_ms,
            vram: Some(RenderVram {
                tex: textures,
                geom: geometry,
                total: self.stats.vram.total(),
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::device::Hooks;
    use client_base::quality::quality;
    use std::sync::OnceLock;
    use std::time::Instant;

    fn now() -> f64 {
        static START: OnceLock<Instant> = OnceLock::new();
        START.get_or_init(Instant::now).elapsed().as_secs_f64() * 1000.0
    }

    const HOOKS: Hooks = Hooks {
        lost: |why| panic!("{why}"),
        error: |error| panic!("{error}"),
        now,
    };

    /// A renderer on the machine's GPU with no canvas, or None where there is no adapter (a CI box).
    fn renderer(preset: GraphicsPreset, diag: Diag) -> Option<Renderer> {
        let gpu = match pollster::block_on(Gpu::new(None, 1280, 720, HOOKS)) {
            Ok(gpu) => gpu,
            Err(why) => {
                eprintln!("skipped: {why}");
                return None;
            }
        };
        let quality = RenderQuality {
            settings: quality(preset),
            preset,
        };
        Some(Renderer::new(gpu, quality, 1080.0, 0.0, diag))
    }

    /// The M0 frame: the canvas cleared in one pass.
    fn clear(frame: &mut Frame) {
        let view = frame.view;
        let _pass = frame.pass(
            "canvas",
            wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLUE),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            },
        );
    }

    #[test]
    fn diag_names() {
        let d = Diag::from_names(["noao", "freeze", "nowarm", "bogus", "nobloom"]);
        assert!(d.has("noao") && d.has("freeze") && d.has("nobloom") && !d.has("noaa"));
        assert_eq!(d.names().collect::<Vec<_>>(), ["noao", "freeze", "nobloom"]);
        assert_eq!(Diag::from_names(DIAGS).names().count(), 31);
    }

    #[test]
    fn gate_holds_a_still_view() {
        let mut g = Gate::new(true);
        assert_eq!(g.decide(0.0, false), Some(Kind::Scene));
        g.drawn(Kind::Scene, 0.0);
        assert!(!g.wants(false));
        assert_eq!(g.decide(1.0, false), None);
        g.interface_changed();
        assert_eq!(g.decide(2.0, false), Some(Kind::Interface));
        g.drawn(Kind::Interface, 2.0);
        assert!(!g.wants(false));
        // A budgeted job wanted keeps refreshes coming; one due draws the scene.
        assert!(g.wants(true));
        assert_eq!(g.decide(3.0, true), Some(Kind::Scene));
        // `?snapshot=0`: every refresh draws.
        assert!(Gate::new(false).wants(false));
    }

    #[test]
    fn gate_behind_a_menu_and_water() {
        let mut g = Gate::new(true);
        g.drawn(Kind::Scene, 0.0);
        g.cover(true);
        for f in 0..HOLD_FRAMES {
            g.scene_changed();
            assert_eq!(g.decide(f64::from(f), false), Some(Kind::Scene));
            g.drawn(Kind::Scene, f64::from(f));
        }
        g.scene_changed();
        assert!(!g.wants(false));
        // The interface still draws, alone; a waiter still gets the scene.
        g.interface_changed();
        assert_eq!(g.decide(5.0, false), Some(Kind::Interface));
        g.drawn(Kind::Interface, 5.0);
        g.force(1);
        assert_eq!(g.decide(6.0, false), Some(Kind::Scene));
        g.drawn(Kind::Scene, 6.0);
        assert!(!g.wants(false));
        // Uncovered, the change held back draws.
        g.scene_changed();
        g.cover(false);
        assert_eq!(g.decide(7.0, false), Some(Kind::Scene));
        g.drawn(Kind::Scene, 7.0);
        // Water at 30 Hz: frames keep being asked for, the scene draws every 33 ms.
        g.flow(Some(30.0));
        assert!(g.wants(false));
        assert_eq!(g.decide(20.0, false), None);
        assert_eq!(g.decide(41.0, false), Some(Kind::Scene));
    }

    #[test]
    fn a_held_view_submits_nothing_and_asks_for_no_frame() {
        let Some(mut r) = renderer(GraphicsPreset::Medium, Diag::default()) else {
            return;
        };
        let t = 1000.0;
        assert!(!r.frame(t, now(), clear), "one frame, then nothing more");
        assert_eq!((r.stats.frames, r.stats.submits), (1, 1));
        for i in 1..=10 {
            assert!(!r.frame(t + f64::from(i) * 16.7, now(), clear));
        }
        assert_eq!(
            (r.stats.frames, r.stats.submits),
            (1, 1),
            "held refreshes submit nothing"
        );
        assert!(r.stats().hold_still_frames);
        // A change draws one frame.
        r.gate.scene_changed();
        assert!(r.wants_frame());
        assert!(!r.frame(t + 200.0, now(), clear));
        assert_eq!(r.stats.submits, 2);
        // A waiter forces frames.
        let done = r.want_frames(2);
        assert!(r.frame(t + 216.7, now(), clear));
        assert!(!r.frame(t + 233.4, now(), clear));
        assert_eq!(r.stats.frames, done);
        assert!(!r.frame(t + 250.0, now(), clear));
        assert_eq!(r.stats.submits, 4);
    }

    #[test]
    fn another_preset_is_taken_without_a_new_renderer() {
        let Some(mut r) = renderer(GraphicsPreset::Medium, Diag::default()) else {
            return;
        };
        assert!(!r.frame(1000.0, now(), clear));
        let low = RenderQuality {
            settings: quality(GraphicsPreset::Low),
            preset: GraphicsPreset::Low,
        };
        assert!(r.set_quality(low));
        assert!(!r.set_quality(low), "the same knobs: nothing changes");
        assert_eq!(r.stats().preset, "low");
        assert!(r.wants_frame(), "the scene is drawn again");
    }

    #[test]
    fn stats_are_filled() {
        let Some(mut r) = renderer(GraphicsPreset::High, Diag::from_names(["freeze"])) else {
            return;
        };
        r.measure_gpu(true);
        let mut t = 0.0;
        for _ in 0..60 {
            r.gate.scene_changed();
            r.frame(t, now(), |f| {
                clear(f);
                f.drew(3);
            });
            t += 8.0;
            let _ = r.gpu.device.poll(wgpu::PollType::wait_indefinitely());
        }
        let s = r.stats();
        assert_eq!(s.preset, "high");
        assert!(!s.backend.is_empty());
        assert_eq!(
            (s.render_width, s.render_height, s.render_scale),
            (1280.0, 720.0, 1.0)
        );
        assert!((s.frame_ms - 8.0).abs() < 1.0, "{}", s.frame_ms);
        assert!(s.fps > 100.0 && s.cpu_ms >= 0.0);
        assert_eq!(s.draw_calls, 0.0, "held now: nothing drawn");
        assert_eq!(r.stats.last.draws, 3);
        assert_eq!(r.stats.last.passes, 1);
        assert!(s.hold_still_frames);
        let vram = s.vram.expect("vram");
        assert!(vram.tex >= 1280.0 * 720.0 * 4.0 && vram.total >= vram.tex);
        if r.gpu.features.contains(wgpu::Features::TIMESTAMP_QUERY) {
            r.timing.collect();
            let gpu = r.timing.recent_ms().expect("GPU times");
            assert!((0.0..100.0).contains(&gpu), "{gpu}");
            assert_eq!(r.timing.passes()[0].0, "canvas");
        }
        // Frozen: the shown clock stands.
        assert_eq!(r.shown_ms, 0.0);
        // A 2160-line canvas at the 1080 setting draws half the lines.
        r.resize(3840, 2160);
        assert_eq!(r.render_size(), (1920, 1080, 0.5));
    }

    #[test]
    fn the_cap_skips_refreshes_but_keeps_asking() {
        let Some(mut r) = renderer(GraphicsPreset::Low, Diag::default()) else {
            return;
        };
        r.set_fps_cap(30.0); // 60 Hz until measured: every 2nd refresh.
        let mut drawn = vec![];
        for i in 0..6 {
            r.gate.scene_changed();
            let before = r.stats.frames;
            assert!(r.frame(f64::from(i) * 1000.0 / 60.0, now(), clear) || r.stats.frames > before);
            if r.stats.frames > before {
                drawn.push(i);
            }
        }
        assert_eq!(drawn, [0, 2, 4]);
    }
}
