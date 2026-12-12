//! The shell's frame: its screens built and drawn, and pass 14's part of it over the game's picture.

use super::*;

/// Pass 14's part of the interface over the game's picture: its glass from the composed picture on a scene frame,
/// its uploads, its quads.
struct Over<'a> {
    painter: &'a mut Painter,
    ui: &'a mut Ui,
    render: (u32, u32),
    blur: f32,
}

impl Top for Over<'_> {
    fn before(&mut self, frame: &mut Frame, post: &Post) {
        let wanted = self.ui.list.glass;
        self.painter
            .glass(frame, self.render, self.blur, wanted, |frame, target| {
                post.compose_into(frame, target);
            });
        self.painter
            .upload(frame, &self.ui.list, &mut self.ui.atlas);
    }

    fn draw(&mut self, pass: &mut wgpu::RenderPass<'_>, canvas: (u32, u32)) -> u32 {
        self.painter.quads(pass, &self.ui.list, canvas)
    }
}

impl ShellUi {
    /// The interface's frame at `now`, before the renderer's; the game's start, hold and saves. Whether another
    /// frame is wanted without waiting for a message.
    #[allow(clippy::too_many_arguments)]
    pub fn frame(
        &mut self,
        now: f64,
        size: &Size,
        renderer: &mut Renderer,
        lot: &mut Option<LotView>,
        sim: &web_sys::MessagePort,
        prefs: &mut client_game::persist::Prefs,
        pipelines: Option<&(
            client_render::pipelines::Layouts,
            client_render::pipelines::Set,
        )>,
    ) -> bool {
        let mut more = false;
        let (rw, rh, _) = renderer.render_size();
        self.render_ratio = ((rw, rh), size.pixel_ratio);
        // The saves: read again whenever they changed (and at first).
        let changed = self.saves.changed.get();
        if self.saves_seen != Some(changed) {
            self.saves_seen = Some(changed);
            self.list();
        }
        self.take(now, &renderer.gpu, lot, sim);
        self.act(now, lot, renderer, prefs);
        // `?debugReport=<name>` of a New game step's report: the steps just opened set as it had them (in place: a
        // `NewGame` is ~37 kB with its stage's `LotView` boxed, ~157 kB before; this frame's stack is the client's).
        if let (Some(text), Some(ng)) = (self.restore_due.as_deref(), self.setup.as_mut()) {
            if let Err(why) = ng.restore(text) {
                self.setup = None;
                self.shell
                    .toast(&format!("That debug report's New game: {why}"), now, 6000.0);
            }
            self.restore_due = None;
        }
        self.prepare(now, lot);
        // New game's steps: what they asked done (Move in starts the game), the town worker's answers taken in.
        if self.shell.screen != Screen::Menu {
            self.setup = None;
            // (`soundtrack_mood` reads this before the frame: back on the menu after a game, the menu's music.)
            if self.shell.screen == Screen::Game {
                self.menu_mood = client_audio::soundtrack::Mood::Menu;
            }
        } else {
            self.menu_mood = if self.setup.is_some() {
                client_audio::soundtrack::Mood::Neighbourhood
            } else {
                client_audio::soundtrack::Mood::Menu
            };
        }
        let mut setup_icons = Vec::new();
        if let Some(ng) = &mut self.setup {
            let before = ng.shown;
            let menu = ng.ui.asks.contains(&client_ui::screens::setup::Ask::Menu);
            let request = ng.act(now, &self.link);
            for t in std::mem::take(&mut ng.te.toasts) {
                self.shell.toast(&t, now, 4000.0);
            }
            ng.faces.shading = self.shell.settings.shading;
            more |= ng.tick(now, renderer, pipelines, &self.assets);
            let canvas = (size.width, size.height, self.ui.scale());
            let render = self.render_ratio.0;
            more |= ng.stage_frame(
                now,
                renderer,
                pipelines,
                &self.link,
                (canvas, render),
                (
                    self.system_still || self.shell.settings.reduced_motion,
                    &mut self.ui.text,
                ),
            );
            // Creation: its stage, its picture to the painter, a voice's sample, its icons.
            more |= ng.creator_frame(
                now,
                renderer,
                f64::from(self.ui.scale()),
                f64::from(render.0) / size.width.max(1.0),
            );
            if ng.creator_made != self.creator_seen
                && let Some(view) = ng.creator_view()
            {
                self.painter.set_image(
                    &renderer.gpu,
                    client_ui::screens::setup::CREATOR_IMAGE,
                    view,
                );
                self.creator_seen = ng.creator_made;
            }
            ng.voices_on = self.shell.settings.voices;
            if let Some((text, voice)) = ng.hear.take() {
                super::lot_view::say(&self.shell.settings, text, voice, self.wake.clone());
            }
            setup_icons = std::mem::take(&mut ng.icons);
            if let (false, Some(view)) = (
                ng.faces_shown,
                ng.faces.work.as_ref().map(|w| &w.atlas.view),
            ) {
                self.painter
                    .set_image(&renderer.gpu, live::PORTRAITS_IMAGE, view);
                ng.faces_shown = true;
                self.faces_seen.0 = false;
            }
            if ng.shown != before || ng.faces.answered != self.faces_seen.1 {
                self.faces_seen.1 = ng.faces.answered;
                self.ui.invalidate();
            }
            if menu {
                self.setup = None;
                self.ui.invalidate();
            } else if let Some(request) = request {
                self.setup = None;
                self.start_new(now, lot, request);
            }
        }
        setup_icons.retain(|k| self.icons_asked.insert(k.clone()));
        if !setup_icons.is_empty() {
            self.icons(setup_icons);
        }
        // (The stage's town file the steps asked for.)
        if let Some((key, request)) = self.setup.as_mut().and_then(|ng| ng.stage_ask.take()) {
            self.stage_lot(key, request);
        }
        if std::mem::take(&mut self.report_asked)
            && !self.reporting
            && self.shell.screen != Screen::Game
        {
            self.basic_report(now, size, renderer);
        }
        // The game: its loading, the screen's step and the bar, then its state as the screens say it.
        if let (Some(l), false) = (lot.as_mut(), self.lot_sized) {
            self.lot_sized = true;
            l.event(&Input::Resize {
                width: size.width,
                height: size.height,
                device_width: size.device_width,
                device_height: size.device_height,
                pixel_ratio: size.pixel_ratio,
            });
        }
        // (A game prepared behind the menus is not the game's until Continue shows it.)
        if let Some(l) = lot.as_mut().filter(|l| !l.hidden) {
            match l.status() {
                Some(Status::Refused { problem, message }) if self.shell.failed.is_none() => {
                    self.shell.failed = Some(("Couldn't open this save".into(), message.clone()));
                    if let (Some(problem), Some(p)) = (problem, &self.playing) {
                        let (saves, meta) = (self.saves.clone(), p.opened.record.meta.clone());
                        self.errand(
                            async move { Done::Refused(saves.refuse(&meta, problem).await) },
                        );
                    }
                }
                Some(Status::Gone(why))
                    if self.shell.screen == Screen::Loading && self.shell.failed.is_none() =>
                {
                    self.shell.failed = Some(("Couldn't start the game".into(), why));
                }
                _ => {}
            }
            if self.shell.screen == Screen::Loading && self.shell.failed.is_none() {
                // The sounds the game wants first, made while it loads (asked for from its first frame).
                let since = self.shell.loading_since;
                let sounds = crate::main_loop::sound::with(|h| h.warm(&self.shell.settings, since))
                    .unwrap_or(true);
                let (value, label) = match l.progress() {
                    (_, "Ready") if !sounds => (0.95, "Making the sounds"),
                    p => p,
                };
                let value = value.max(self.shell.progress);
                if value != self.shell.progress || label != self.shell.progress_label {
                    self.shell.progress = value;
                    self.shell.progress_label = label.into();
                    self.ui.invalidate();
                }
                // A New game's town pictured for the main menu behind the loading screen.
                if l.shown()
                    && self.still_wanted.is_some()
                    && !self.new_marks.is_empty()
                    && self
                        .new_marks
                        .last()
                        .is_some_and(|m| m.0 != "first picture")
                {
                    self.new_marks.push(("first picture", now));
                }
                if l.shown()
                    && let Some((_, first)) = &mut self.still_wanted
                {
                    let first = *first.get_or_insert(now);
                    if !l.busy() || now - first >= STILL_SETTLE_MAX_MS {
                        let (name, _) = self.still_wanted.take().expect("checked");
                        if let Some(picture) = l.begin_still(
                            renderer,
                            (size.width, size.height),
                            size.pixel_ratio,
                            now,
                        ) {
                            self.still_taking = true;
                            let url = self.url.clone();
                            self.errand(async move {
                                let taken = JsFuture::from(picture)
                                    .await
                                    .ok()
                                    .and_then(|u| u.as_string());
                                if let Some(bytes) = match taken {
                                    Some(u) => client_web::fetch::fetch_bytes(&u).await.ok(),
                                    None => None,
                                } {
                                    persist::keep_still(&url, &bytes, "image/jpeg", &name).await;
                                }
                                Done::StillKept
                            });
                        } else {
                            l.end_still();
                        }
                    }
                }
                if l.shown() && self.still_wanted.is_none() && !self.still_taking {
                    self.since_shown += 1;
                    let shown_at = *self.shown_at.get_or_insert(now);
                    // (A couple of frames of the lot under the screen before it goes: nothing seen half-built; and
                    // its first sounds in, unless they take longer than `SOUNDS_WAIT_MS`.)
                    if self.since_shown > 2 && (sounds || now - shown_at >= SOUNDS_WAIT_MS) {
                        self.shell.screen = Screen::Game;
                        if let Some(pose) = self.pose_due.take() {
                            l.set_pose(&pose);
                        }
                        self.autosave_at = now + self.shell.settings.autosave_minutes * 60_000.0;
                        self.autosaved_at = js_sys::Date::now();
                        if let Some(p) = self
                            .playing
                            .as_ref()
                            .filter(|p| !p.opened.record.meta.id.is_empty())
                        {
                            let (saves, meta) = (self.saves.clone(), p.opened.record.meta.clone());
                            wasm_bindgen_futures::spawn_local(
                                async move { saves.opened(&meta).await },
                            );
                        }
                        self.host.ready();
                        if let Some(&(_, from)) = self.new_marks.first() {
                            self.new_marks.push(("game up", now));
                            let told: Vec<String> = self.new_marks[1..]
                                .iter()
                                .map(|(k, at)| format!("{k} {:.0}", at - from))
                                .collect();
                            web_sys::console::info_1(
                                &format!("[host] new game (ms from the ask): {}", told.join(", "))
                                    .into(),
                            );
                            self.new_marks.clear();
                        }
                        self.ui.invalidate();
                    }
                }
                more = true;
            }
            let g = &mut self.shell.game;
            // This game's lifespan and moving, as Settings opens with them (it keeps a pick while open).
            if self.shell.overlay != Some(screens::Overlay::Settings)
                && let Some(this) = l.play_this_game()
            {
                (g.lifespan, g.player_moves) = this;
            }
            let story = &l.story;
            if (g.day, g.minute) != (story.day, story.minute) && self.shell.pause.is_some() {
                (g.day, g.minute) = (story.day, story.minute);
                if !story.household.is_empty() {
                    g.household.clone_from(&story.household);
                }
                self.ui.invalidate();
            } else if self.shell.pause.is_none() {
                (g.day, g.minute) = (story.day, story.minute);
                if !story.household.is_empty() {
                    g.household.clone_from(&story.household);
                }
            }
            // A menu holds the game.
            let hold = self.shell.holds_game();
            if hold != self.held && self.shell.screen == Screen::Game {
                self.held = hold;
                l.set_paused(hold);
            }
            if self.shell.screen == Screen::Game {
                // The game's autosave (`autosaveMinutes`; never while a menu holds it).
                if self.shell.settings.autosave_minutes > 0.0 && now >= self.autosave_at && !hold {
                    self.autosave_at = now + self.shell.settings.autosave_minutes * 60_000.0;
                    if self.playing.as_ref().is_some_and(|p| p.slot.is_some()) {
                        let picture = l.request_picture(renderer, now);
                        self.save(l, picture, String::new(), false, true);
                    }
                }
                if now - self.told_at >= PLAYING_MS {
                    self.told_at = now;
                    self.tell_playing(Some(l));
                }
            }
        }
        // The backdrop, drawn for the canvas once its size has settled for a moment (a window being dragged
        // stretches the last one meanwhile); only while it shows.
        let device = (size.device_width, size.device_height);
        if device.0 > 0 && device != self.backdrop_for && self.shell.screen != Screen::Game {
            if device != self.resized.0 {
                self.resized = (device, now);
            }
            if now - self.resized.1 >= BACKDROP_SETTLE_MS || self.backdrop_for == (0, 0) {
                self.backdrop_for = device;
                let began = worker::now();
                for (id, w, h, pixels) in screens::backdrop_images(device.0, device.1) {
                    self.painter.set_pixels(&renderer.gpu, id, w, h, &pixels);
                }
                crate::debug::span("menu: backdrop", began, || {
                    Some(format!("{}x{}", device.0, device.1))
                });
                self.shell.backdrop = true;
                self.ui.invalidate();
            } else {
                more = true;
            }
        }
        // The stream pill (shown 4 s more once the plan is in) and the overlay's rows.
        let st = self.stream.snapshot();
        let pill = &mut self.shell.stream;
        let (done, total) = (st.done as u32, st.total as u32);
        if (done, total, st.active, st.label.as_str())
            != (pill.done, pill.total, pill.active, pill.label.as_str())
        {
            if pill.active && !st.active {
                pill.hide_at = Some(now + STREAM_HIDE_MS);
            }
            (pill.done, pill.total, pill.active, pill.label) = (done, total, st.active, st.label);
            self.ui.invalidate();
        }
        if pill.hide_at.is_some_and(|at| now < at) {
            more = true;
        } else if pill.hide_at.take().is_some() {
            self.ui.invalidate();
        }
        if self.shell.settings.show_fps {
            // (Read every `PERF_EVERY_MS`: numbers that change each frame can't be read.)
            if now - self.perf_at >= PERF_EVERY_MS || self.shell.perf.is_empty() {
                self.perf_at = now;
                let rows = perf_rows(renderer, &self.ui, &mut self.perf_seen);
                if rows != self.shell.perf {
                    self.shell.perf = rows;
                    self.ui.invalidate();
                }
            }
            more = true;
        }
        // (A toast goes when its time is up: one more build then.)
        if !self.shell.toasts.is_empty() {
            self.ui.invalidate();
            more = true;
        }
        // Settings > Voices: the voice model and its speed test, read while the page is open or the test runs (its
        // frames are these, so they keep coming).
        if self.shell.overlay == Some(screens::Overlay::Settings) || self.shell.voice.testing {
            let v = lot_view::voice_tryout(&mut prefs.local, worker::now());
            more |= v.testing || v.sampling || v.state == screens::VoiceState::Loading;
            if v != self.shell.voice {
                self.shell.voice = v;
                self.ui.invalidate();
            }
            let l = lot_view::llm_tryout(&self.shell.settings);
            more |= l.testing || l.writing || l.state == screens::VoiceState::Loading;
            if l != self.shell.llm {
                self.shell.llm = l;
                self.ui.invalidate();
            }
        }
        // The model's device test, run on its own when its lines are chosen; what it found applied to the settings.
        if let Some((text, ms)) =
            lot_view::llm_follow(&mut self.shell.settings, &self.url, &self.link, &self.wake)
        {
            self.shell.toast(&text, now, f64::from(ms));
            self.shell.asks.push(Ask::Settings);
        }
        self.shell.wall = js_sys::Date::now();
        self.ui.set_reduced_motion(self.reduced());
        // Glass over the game's picture or New game's stage; on the menu its tint alone (no picture is composed under it).
        let staged = self.setup.as_ref().is_some_and(|ng| ng.stage_up());
        self.ui.set_glass(
            (lot.as_ref().is_some_and(LotView::shown) || staged) && !renderer.diag.has("noglass"),
        );
        let canvas = Canvas {
            width: size.width as f32,
            height: size.height as f32,
            ratio: size.pixel_ratio as f32,
        };
        // The bubbles and room tags over the game, under the screens; their icons fetched as they are named.
        let over = (self.shell.screen == Screen::Game)
            .then(|| lot.as_ref().and_then(LotView::overlays))
            .flatten();
        let mut icon_ids = std::collections::HashMap::new();
        if let Some((bubbles, tags)) = over {
            let mut missing = Vec::new();
            for key in bubbles.shown().map(|b| &b.key).filter(|k| !k.is_empty()) {
                match self.ui.drawings.named(key) {
                    Some(id) => {
                        icon_ids.insert(key.clone(), id);
                    }
                    None if self.icons_asked.insert(key.clone()) => missing.push(key.clone()),
                    None => {}
                }
            }
            if !missing.is_empty() {
                self.icons(missing);
            }
            let seen = (bubbles.generation, tags.generation, icon_ids.len());
            if seen != self.overlays_seen {
                self.overlays_seen = seen;
                self.ui.invalidate();
            }
        }
        // Build mode's screens: their icons once, a build when what they show changed.
        let playing = lot
            .as_ref()
            .filter(|l| self.shell.screen == Screen::Game && l.shown());
        if let Some(l) = playing {
            if !self.build_icons
                && let Some(content) = l.content()
            {
                self.build_icons = true;
                let missing: Vec<String> = BuildUi::icons(content)
                    .into_iter()
                    .filter(|k| self.icons_asked.insert(k.clone()))
                    .collect();
                self.icons(missing);
            }
            if let Some(seen) = l.build_state()
                && seen != self.build_seen
            {
                self.build_seen = seen;
                self.ui.invalidate();
            }
            match l.build_tab() {
                Some(client_logic::game_state::BuildTab::Furnish) => {
                    self.build_mood = client_audio::soundtrack::Mood::Buy;
                }
                Some(
                    client_logic::game_state::BuildTab::Build
                    | client_logic::game_state::BuildTab::Land,
                ) => {
                    self.build_mood = client_audio::soundtrack::Mood::Build;
                }
                Some(client_logic::game_state::BuildTab::Home) | None => {}
            }
            if self.build.pending(now) {
                self.ui.invalidate();
            }
            // (A face come in: the HUD shows it.)
            let answered = l.faces.borrow().answered;
            if answered != self.faces_seen.1 {
                self.faces_seen.1 = answered;
                self.ui.invalidate();
            }
        } else {
            (self.build_seen.0, self.build_seen.1) = (false, false);
        }
        let blueprints = match playing {
            Some(_) if self.build_seen.0 => blueprints_of(prefs),
            _ => Vec::new(),
        };
        self.build.before(&self.ui);
        let (tips, clock24h, reduced) = (
            self.shell.settings.tips_seen.clone(),
            self.shell.settings.clock24h,
            self.reduced(),
        );
        let build = &mut self.build;
        let shell = &mut self.shell;
        let icon = |key: &str| icon_ids.get(key).copied();
        let build_on = playing.is_some() && self.build_seen.0;
        let ui = &mut self.ui;
        let hud = &mut self.hud;
        let planner = &mut self.planner;
        let mut planner_seen = self.planner_seen;
        let mut planner_icons = Vec::new();
        let in_game = shell.screen == Screen::Game;
        let filters = TAG_KINDS.map(|k| prefs.tag_shown(k));
        let mut hud_more = false;
        let mut hud_from = self.hud_from;
        let mut pause_seen = self.pause_seen;
        let mut toast_seen = self.toast_seen;
        let mut want_icons = None;
        let shown = lot.as_ref().is_some_and(LotView::shown);
        let size = [canvas.width / ui.scale(), canvas.height / ui.scale()];
        let scale = ui.scale();
        // (`?hud=0`: the game without its HUD: the measures' baseline.)
        let hud_on = param(&self.url, "hud") != Some("0");
        let played = lot
            .as_mut()
            .filter(|_| in_game && shown && hud_on)
            .and_then(|l| {
                l.hud(size, scale, |session, picture, seen, over, host| {
                    // The session's pause menu is the shell's: opened by the Escape ladder or the bar's button, closed by
                    // the shell's screens.
                    let asked = session.game.live.pause_menu;
                    if asked != pause_seen {
                        pause_seen = asked;
                        shell.pause = asked.then_some(screens::Pause::Main);
                    } else if shell.pause.is_some() != asked {
                        session.game.live.pause_menu = shell.pause.is_some();
                        pause_seen = shell.pause.is_some();
                    }
                    // The session's toasts (what the simulation refused, a blueprint kept, the voices stepping down) are
                    // the screens': each shown once, the same words afresh rather than twice.
                    for t in session
                        .game
                        .toasts
                        .list
                        .iter()
                        .filter(|t| t.id > toast_seen && t.actions.is_empty())
                    {
                        shell.toasts.retain(|shown| shown.text != t.text);
                        shell.toast(&t.text, now, (t.until - now).max(0.0));
                        ui.invalidate();
                    }
                    toast_seen = session
                        .game
                        .toasts
                        .list
                        .iter()
                        .map(|t| t.id)
                        .fold(toast_seen, u32::max);
                    if !self.hud_icons {
                        want_icons = Some(live::icons(session.content()));
                    }
                    if hud.dots_due(now, &session.game) {
                        let dots = session
                            .map_dots(seen)
                            .into_iter()
                            .map(|d| live::Dot {
                                x: d.x,
                                z: d.z,
                                mine: d.mine,
                            })
                            .collect();
                        hud.set_dots(now, dots);
                    }
                    hud.run(session);
                    // The planner: the session opens it (the bar, a card, P) and shuts it (Escape's ladder, Build mode).
                    let live_now = &session.game.live;
                    let want = (
                        live_now.planner_open
                            && live_now.mode == client_game::state::GameMode::Live,
                        live_now.planner_for,
                    );
                    if want != planner_seen {
                        planner_seen = want;
                        if want.0 {
                            planner.show(want.1);
                        } else if planner.open {
                            // (An edit not yet sent goes first.)
                            planner.close(now);
                        }
                        ui.invalidate();
                    }
                    if planner.due(now) {
                        ui.invalidate();
                    }
                    let view = live::View {
                        game: &session.game,
                        content: session.content(),
                        town_hud: &session.town_hud,
                        town_map: &session.town_map,
                        settings: &session.settings,
                        picture,
                        filters,
                    };
                    let mut measure = |text: &str, size: f32, weight: u16| {
                        ui.text
                            .shape(
                                text,
                                client_ui::text::Style::new(size, weight),
                                None,
                                client_ui::text::Flow::Line,
                            )
                            .width
                    };
                    let ticked = hud.tick(now, &view, &mut measure);
                    // (A coin's sound for money in, a falling one for money out.)
                    if let Some(gain) = hud.take_coin() {
                        build_screens::Host::sound(
                            session,
                            if gain { "moneyIn" } else { "moneyOut" },
                        );
                    }
                    // (Built again when the game's state it reads changed: a group's generation, the town's choice.)
                    let g = &session.game;
                    let from = [
                        g.clock.generation(),
                        g.people.generation(),
                        g.place.generation(),
                        g.live.generation(),
                        g.build.generation(),
                        g.debug.generation(),
                        g.toasts.generation(),
                    ]
                    .iter()
                    .fold(0u64, |h, x| h.wrapping_mul(31).wrapping_add(*x))
                    .wrapping_add(
                        session
                            .town_hud
                            .chosen
                            .as_ref()
                            .map_or(0, |c| c.title.len() as u64 + 1),
                    )
                    .wrapping_add(session.town_map.pick.map_or(0, |p| p as u64 + 7) << 20)
                    .wrapping_add(
                        u64::from(filters.iter().fold(0u8, |m, f| m * 2 + u8::from(*f))) << 40,
                    );
                    if ticked || from != hud_from {
                        hud_from = from;
                        ui.invalidate();
                    }
                    let out = ui.frame(now, canvas, worker::now, &mut |b| {
                        // (What a press of the last build asked is done on the game before this one is built.)
                        client_game::overlays::build(
                            b,
                            over.0,
                            over.1,
                            icon_ids.len() as u64,
                            &icon,
                        );
                        hud.run(session);
                        let view = live::View {
                            game: &session.game,
                            content: session.content(),
                            town_hud: &session.town_hud,
                            town_map: &session.town_map,
                            settings: &session.settings,
                            picture,
                            filters,
                        };
                        live::hud(b, hud, &view);
                        if planner.open {
                            planner_view(
                                b,
                                planner,
                                session,
                                clock24h,
                                &mut planner_icons,
                                &|id| host.faces.borrow_mut().uv(id),
                            );
                        }
                        if build_on {
                            host.build_view(
                                &session.game,
                                &tips,
                                clock24h,
                                reduced,
                                &blueprints,
                                |v| build_screens::build_mode(b, build, v, now),
                            );
                        }
                        screens::screen(b, shell);
                    });
                    hud.run(session);
                    for cmd in planner.take() {
                        planner_do(session, cmd);
                    }
                    hud_more =
                        hud.pending() || hud.map.settling() || planner.pending() || session.asked();
                    out
                })
            });
        self.hud_from = hud_from;
        self.pause_seen = pause_seen;
        self.toast_seen = toast_seen;
        self.planner_seen = planner_seen;
        planner_icons.retain(|k| self.icons_asked.insert(k.clone()));
        if !planner_icons.is_empty() {
            self.icons(planner_icons);
        }
        if let Some(names) = want_icons {
            self.hud_icons = true;
            self.icons(names);
        }
        for kind in self.hud.take_tag_toggles() {
            prefs.toggle_tag(kind);
            self.ui.invalidate();
        }
        // The town map's land, drawn for the view it settled on.
        if let Some((drawing, w, h, view)) = self.hud.map.land() {
            let pixels = drawing.pixels(w, h);
            self.painter
                .set_pixels(&renderer.gpu, live::MAP_IMAGE, w, h, &pixels);
            self.hud.map.shown(view);
            self.ui.invalidate();
            hud_more = true;
        }
        let shell = &mut self.shell;
        let setup = &mut self.setup;
        let out = match played {
            Some(out) => out,
            None => self.ui.frame(now, canvas, worker::now, &mut |b| {
                if let Some((bubbles, tags)) =
                    lot.as_ref().and_then(LotView::overlays).filter(|_| in_game)
                {
                    client_game::overlays::build(b, bubbles, tags, icon_ids.len() as u64, &icon);
                }
                match setup.as_mut() {
                    Some(ng) => {
                        // (Without the menu's picture of another town.)
                        // (The stage's town, once up, instead of the backdrop.)
                        if !ng.stage_up() {
                            let still = shell.still.take();
                            screens::backdrop(b, shell);
                            shell.still = still;
                        }
                        client_ui::screens::setup::screen(b, &mut ng.ui);
                        screens::over_all(b, shell);
                    }
                    None => screens::screen(b, shell),
                }
            }),
        };
        more |= hud_more;
        // What Build mode's screens asked: done on the game; tips seen kept; the pictures' textures to the painter.
        if let Some(l) = lot.as_mut().filter(|_| self.shell.screen == Screen::Game) {
            more |= l.build_after(
                &mut self.build,
                prefs,
                now,
                f64::from(self.ui.scale()),
                f64::from(canvas.ratio),
            );
            let p = l.pictures.borrow();
            if let (false, Some(view)) = (self.build_images.0, p.atlas()) {
                self.painter.set_image(&renderer.gpu, PICTURES_IMAGE, view);
                self.build_images.0 = true;
            }
            if let (false, Some(view)) = (self.faces_seen.0, l.faces.borrow().atlas()) {
                self.painter
                    .set_image(&renderer.gpu, live::PORTRAITS_IMAGE, view);
                self.faces_seen.0 = true;
            }
            if p.stage_made != self.build_images.1
                && let Some(view) = p.stage_view()
            {
                self.painter.set_image(&renderer.gpu, STAGE_IMAGE, view);
                self.build_images.1 = p.stage_made;
            }
        } else {
            self.build_images = (false, 0);
            if self.setup.is_none() {
                self.faces_seen.0 = false;
            }
        }
        for tip in self.build.tips() {
            self.shell.settings.tips_seen.push(tip);
            self.shell.asks.push(Ask::Settings);
        }
        if out.changed {
            renderer.gate.interface_changed();
        }
        if !out.ops.is_empty() {
            self.link.to_shell(&ToShell::Aria(encode(&out.ops)));
        }
        let focused = self.ui.text_focused();
        if focused != self.text_focused {
            self.text_focused = focused;
            self.link.to_shell(&ToShell::Rules {
                keys: self.keys.clone(),
                text_focused: focused,
            });
        }
        // (Bench builds: the screens' state as `window.__shell`, for the tools; a measure's at most twice a second.)
        #[cfg(feature = "bench")]
        {
            if out.changed
                && let Some(m) = &mut self.measure
            {
                m.built += 1;
                for (sum, ms) in m.work.iter_mut().zip(self.ui.work) {
                    *sum += ms;
                }
            }
            let mut report = self.report();
            if let Some(l) = lot.as_ref() {
                report["build"] = l.build_report();
            }
            // (Whether the world's sound is made, and the mixer's voices playing: none in New game's steps.)
            report["sound"] = super::super::sound::with(
                |h| serde_json::json!({ "world": h.world().is_some(), "playing": h.mixer.stat(2) }),
            )
            .unwrap_or_default();
            if let Some(ng) = &self.setup {
                report["setup"] = ng.report();
            }
            if let Some(m) = &mut self.measure {
                let s = &self.shell;
                let key = format!(
                    "{:?} {:?} {:?} {}",
                    s.screen, s.pause, s.overlay, s.settings.show_fps
                );
                if key != m.key {
                    renderer.timing.restart();
                    *m = Measure {
                        key,
                        since: now,
                        frames: renderer.stats.frames,
                        held: renderer.stats.held,
                        ..Measure::default()
                    };
                }
                let built = f64::from(m.built.max(1));
                report["measure"] = serde_json::json!({
                    "key": m.key, "secs": (now - m.since) / 1000.0,
                    "frames": renderer.stats.frames - m.frames, "held": renderer.stats.held - m.held,
                    "gpu": crate::bench::report::gpu_passes(renderer), "cpuMs": renderer.stats().cpu_ms,
                    "built": m.built, "build": m.work[0] / built, "layout": m.work[1] / built, "paint": m.work[2] / built,
                    "quads": self.ui.list.len(),
                });
                more = true;
            }
            let report = report.to_string();
            let due = self.measure.is_none() || now - self.reported.1 >= 500.0;
            if report != self.reported.0 && due {
                self.link.to_shell(&ToShell::Mirror {
                    name: "__shell".into(),
                    json: report.clone(),
                });
                self.reported = (report, now);
            }
        }
        // Asks of this build are done in the next frame.
        // (New game's asks too: what a press asked is done in the next frame, which nothing else may ask for.)
        let setup_asked = self.setup.as_ref().is_some_and(|ng| !ng.ui.asks.is_empty());
        more | out.more | setup_asked | !self.shell.asks.is_empty()
            || !self.done.borrow().is_empty()
    }

    /// Pass 14 over the game's picture.
    pub fn over<'a>(&'a mut self, render: (u32, u32), ratio: f64) -> impl Top + 'a {
        Over {
            painter: &mut self.painter,
            ui: &mut self.ui,
            render,
            blur: GLASS_BLUR * ratio as f32,
        }
    }

    /// The frame without the game's picture (the menu): the canvas cleared, the interface over it.
    pub fn draw_alone(&mut self, frame: &mut Frame) {
        let canvas = frame.gpu.size();
        if let Some(ng) = &mut self.setup {
            ng.draw(frame);
            // (New game's stage: its town under the screens, as the game's picture under the HUD.)
            let (render, ratio) = self.render_ratio;
            let mut top = Over {
                painter: &mut self.painter,
                ui: &mut self.ui,
                render,
                blur: GLASS_BLUR * ratio as f32,
            };
            if ng.draw_stage(frame, Some(&mut top)) {
                return;
            }
        }
        self.painter.fit(frame.gpu, canvas, GLASS_BLUR);
        self.painter
            .upload(frame, &self.ui.list, &mut self.ui.atlas);
        let view = frame.view;
        let mut pass = frame.pass(
            "present",
            wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 0.12,
                            g: 0.16,
                            b: 0.14,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            },
        );
        let draws = self.painter.quads(&mut pass, &self.ui.list, canvas);
        drop(pass);
        frame.drew(draws);
    }

    /// After a drawn frame: the page's loading screen goes once the interface is on the canvas.
    pub fn drawn(&mut self) {
        if !self.shown && !self.ui.list.is_empty() {
            self.shown = true;
            self.link.to_shell(&ToShell::Shown);
        }
    }
}
