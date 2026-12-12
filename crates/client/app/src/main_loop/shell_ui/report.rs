//! The bench's and the performance overlay's reports.

use super::*;

impl ShellUi {
    /// A `__land` call while New game's steps are up, answered by step 1's land (bench builds). Whether it was.
    #[cfg(feature = "bench")]
    pub fn land_hook(&mut self, id: u32, name: &str, args: &[serde_json::Value]) -> bool {
        let link = self.link.clone();
        self.setup
            .as_mut()
            .is_some_and(|ng| ng.land_stage.hook(id, name, args, &link))
    }

    /// The HUD's cost rules, counted (`__gameStats().session.hud`).
    #[cfg(feature = "bench")]
    pub fn hud_stats(&self) -> serde_json::Value {
        let c = &self.hud.counts;
        serde_json::json!({
            "placePolls": c.place_polls, "mapDots": c.map_dots, "cameraMoves": c.camera_moves,
            "cameraStill": c.camera_still, "tagLayouts": c.tag_layouts, "tagSkips": c.tag_skips,
            "tagMeasures": c.tag_measures, "builds": c.builds, "quietBuilds": c.quiet_builds,
            "tags": self.hud.tags.shown().0, "tagsShown": self.hud.tags.shown().1, "tagsNear": self.hud.tags.near,
        })
    }

    /// A debug report off the game (F8 on the menu, New game's steps, the loading screen): a
    /// picture of New game's stage when it is drawn, at the canvas' CSS size times the pixel ratio (at most 2).
    #[inline(never)]
    pub(super) fn basic_report(&mut self, now: f64, size: &Size, renderer: &mut Renderer) {
        self.reporting = true;
        let scale = size.pixel_ratio.min(2.0);
        let shot = (
            (size.width * scale).round().max(1.0) as u32,
            (size.height * scale).round().max(1.0) as u32,
        );
        let ng = self.setup.as_mut();
        let step = ng
            .as_ref()
            .map(|ng| format!("{:?}", ng.ui.step).to_lowercase());
        let new_game = ng.as_ref().and_then(|ng| ng.report_part());
        let picture = ng
            .and_then(|ng| ng.stage_view())
            .and_then(|l| l.request_picture_sized(renderer, shot, now));
        let ui = serde_json::json!({ "screen": step.unwrap_or_else(|| format!("{:?}", self.shell.screen).to_lowercase()),
            "overlay": self.shell.overlay.map(|o| format!("{o:?}")), "crash": null, "fatal": null });
        let report = crate::debug::report::basic(
            self.link.clone(),
            self.url.clone(),
            (size.width, size.height, size.pixel_ratio),
            crate::debug::report::renderer_json(renderer),
            serde_json::to_value(&self.shell.settings).unwrap_or_default(),
            ui,
            picture,
            new_game,
        );
        self.errand(async move { Done::Reported(report.await) });
    }

    /// The bench's report (the screen, the saves, the game), for the tools.
    #[cfg(feature = "bench")]
    pub(super) fn report(&self) -> serde_json::Value {
        let s = &self.shell;
        serde_json::json!({
            "screen": format!("{:?}", s.screen), "overlay": s.overlay.map(|o| format!("{o:?}")),
            "pause": s.pause.map(|p| format!("{p:?}")), "saves": s.saves.as_ref().map(Vec::len),
            "latest": s.latest.as_ref().map(|l| l.id.clone()), "progress": s.progress, "failed": s.failed,
            "day": s.game.day, "minute": s.game.minute, "household": s.game.household,
            "slot": self.playing.as_ref().and_then(|p| p.slot.as_ref().map(|s| s.0.clone())),
            "quads": self.ui.list.len(), "still": s.still_name,
        })
    }
}

/// The performance overlay's rows from the renderer's numbers (the main-thread part; the sim's, the voice's
/// and the threads' rows come with the session). `seen`: the frames drawn and drawn for the water alone at the
/// last read, so FPS says when the view is held (a still view is drawn only when something in it moves).
pub(super) fn perf_rows(
    renderer: &Renderer,
    ui: &Ui,
    seen: &mut [u64; 2],
) -> Vec<(String, String)> {
    let s = renderer.stats();
    let row = |a: &str, b: String| (a.to_string(), b);
    let now = [renderer.stats.frames, renderer.stats.water];
    let (drawn, water) = (now[0] - seen[0], now[1] - seen[1]);
    *seen = now;
    let fps = if drawn == 0 {
        "0 · held".to_string()
    } else if water == drawn {
        format!("{:.0} · held: water", s.fps)
    } else {
        format!("{:.0}", s.fps)
    };
    vec![
        row("Client thread", String::new()),
        row("Backend", s.backend.to_string()),
        row("Preset", s.preset.to_string()),
        row(
            "Resolution",
            format!(
                "{}×{} · {:.0}%",
                s.render_width,
                s.render_height,
                s.render_scale * 100.0
            ),
        ),
        row("Display", format!("{:.0} Hz", s.refresh_hz)),
        row("FPS", fps),
        row("Frame", format!("{:.1} ms", s.frame_ms)),
        row("Frame work", format!("{:.1} ms", s.cpu_ms)),
        row(
            "GPU",
            s.gpu_ms.map_or("n/a".into(), |ms| format!("{ms:.1} ms")),
        ),
        row("Draw calls", renderer.stats.last.draws.to_string()),
        row("Held frames", renderer.stats.held.to_string()),
        row(
            "Interface",
            format!(
                "{} quads · {:.2} ms",
                ui.list.len(),
                ui.work[0] + ui.work[1] + ui.work[2]
            ),
        ),
    ]
}
