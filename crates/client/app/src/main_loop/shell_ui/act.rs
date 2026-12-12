//! What the player asked of the shell's screens, and the answers of the errands that came back.

use super::*;

impl ShellUi {
    /// The asks of the last build, done.
    pub(super) fn act(
        &mut self,
        now: f64,
        lot: &mut Option<LotView>,
        renderer: &mut Renderer,
        prefs: &mut client_game::persist::Prefs,
    ) {
        for ask in std::mem::take(&mut self.shell.asks) {
            match ask {
                Ask::Open(id) => {
                    self.playing = None;
                    self.tell_playing(None);
                    self.shell.start_loading(now);
                    // (Opened from a game: its first picture's count starts again.)
                    (self.since_shown, self.shown_at) = (0, None);
                    // The game prepared behind the menus, if it is this save's: shown as it is.
                    let ready = match (self.prepared_save(), self.prepared.take()) {
                        (Some((p, at)), Some(opened))
                            if p == id && lot.as_ref().is_some_and(|l| l.hidden) =>
                        {
                            Some((opened, at))
                        }
                        _ => None,
                    };
                    match ready {
                        Some((opened, at)) => {
                            self.host.start(
                                &StartRequest::Load {
                                    save_id: id,
                                    saved_at: at,
                                },
                                true,
                            );
                            if let Some(l) = lot.as_mut() {
                                l.hidden = false;
                            }
                            self.playing_from(*opened);
                        }
                        None => {
                            self.host.release();
                            *lot = None;
                            let saves = self.saves.clone();
                            self.errand(async move {
                                Done::Opened(saves.open(&id).await.map(Box::new))
                            });
                        }
                    }
                }
                Ask::Delete(id) => {
                    self.unprepare(lot);
                    let saves = self.saves.clone();
                    self.errand(async move {
                        match saves.delete(&id).await {
                            Ok(()) => Done::Saves(saves.list().await),
                            Err(e) => Done::Failed(format!("Deleting failed: {e}")),
                        }
                    });
                }
                Ask::Export(id) => {
                    let saves = self.saves.clone();
                    self.errand(async move {
                        match saves.export(&id).await {
                            Ok(()) => Done::Saves(saves.list().await),
                            Err(e) => Done::Failed(format!("Exporting failed: {e}")),
                        }
                    });
                }
                Ask::Import => {
                    let id = (now as u32) | 1;
                    self.picking = Some(id);
                    self.shell.importing = true;
                    self.link.to_shell(&ToShell::PickFile {
                        id,
                        accept: ".json,application/json".into(),
                    });
                }
                Ask::Save { name, quit } => match lot {
                    Some(l) => {
                        let picture = l.request_picture(renderer, now);
                        self.save(l, picture, name, quit, false)
                    }
                    None => self.shell.busy = false,
                },
                Ask::Quit | Ask::Back => self.quit(lot),
                Ask::NewGame if param(&self.url, "newgame").is_some() => self.new_game(now, lot),
                Ask::NewGame => {
                    // (The stage's town plays on the one simulation: the game prepared behind the menu goes.)
                    self.unprepare(lot);
                    let (url, files, assets, kept) = (
                        self.url.clone(),
                        self.files.clone(),
                        self.assets.clone(),
                        self.new_data.clone(),
                    );
                    let data = async move { kept_data(&kept, &url, &files, &assets).await };
                    self.creator_seen = 0;
                    self.setup = Some(super::super::setup::NewGame::open(
                        &self.url,
                        data,
                        self.wake.clone(),
                    ));
                    self.ui.invalidate();
                }
                Ask::VoiceSample => lot_view::hear_sample(&self.shell.settings, self.wake.clone()),
                Ask::VoiceSpeedTest => {
                    lot_view::speed_test(&self.shell.settings, self.wake.clone())
                }
                Ask::LlmTest => lot_view::test_devices(
                    &self.shell.settings,
                    true,
                    &self.url,
                    self.link.clone(),
                    self.wake.clone(),
                ),
                Ask::LlmStop => lot_view::stop_device_test(),
                Ask::Lifespan(l) => {
                    if let Some(lot) = lot.as_mut() {
                        lot.play_set_this_game(Some(l), None);
                    }
                }
                Ask::PlayerMoves(m) => {
                    if let Some(lot) = lot.as_mut() {
                        lot.play_set_this_game(None, Some(m));
                    }
                }
                Ask::LoadState(text) => {
                    let saves = self.saves.clone();
                    self.errand(async move {
                        let record = client_base::saves_rules::pasted_state(
                            &text,
                            "Pasted state",
                            js_sys::Date::now(),
                        );
                        Done::Pasted(match record {
                            Ok(r) => saves.write(&r).await.map(|()| r.meta.id),
                            Err(e) => Err(e),
                        })
                    });
                }
                Ask::CopyState => {
                    if let Some(answer) = lot.as_ref().and_then(LotView::request_save) {
                        let link = self.link.clone();
                        self.errand(async move {
                            Done::Copied(answer.await.map(|text| {
                                link.to_shell(&client_web::worker::ToShell::ClipboardWrite(text));
                            }))
                        });
                    }
                }
                Ask::LlmSample => {
                    lot_view::write_sample(&self.shell.settings, &self.url, self.wake.clone())
                }
                // (In the game the session's report, as its F8; off it the shell's.)
                Ask::Report => match lot.as_mut().filter(|_| self.shell.screen == Screen::Game) {
                    Some(l) => l.report(),
                    None => {
                        self.report_asked = true;
                        (self.wake)();
                    }
                },
                Ask::Settings => {
                    // (A game prepared with the settings before is prepared again with these.)
                    self.unprepare(lot);
                    self.apply(renderer, prefs);
                    // The game being played takes them too: free will, super speed, the camera's
                    // watching; the sound, the voices and the HUD read the session's. (The screens autosave on their
                    // own timer: the session's stays off, as at the game's start.)
                    if let Some(l) = lot.as_mut()
                        && l.play_settings(client_base::settings::Settings {
                            autosave_minutes: 0.0,
                            ..self.shell.settings.clone()
                        })
                    {
                        renderer.gate.scene_changed();
                    }
                }
            }
        }
    }

    /// Whether a game was opened since this was last asked.
    pub fn take_opened(&mut self) -> bool {
        std::mem::take(&mut self.opened)
    }

    /// The settings as the screens left them: written, and what applies live applied.
    fn apply(&mut self, renderer: &mut Renderer, prefs: &mut client_game::persist::Prefs) {
        let s = self.shell.settings.clone();
        self.ui.set_scale(s.ui_scale as f32);
        renderer.set_resolution(s.resolution);
        renderer.set_fps_cap(s.fps_cap);
        crate::debug::report::standing("settings", serde_json::to_value(&s).unwrap_or_default());
        prefs.set_settings(s);
        self.ui.invalidate();
    }

    /// What came back from the errands, into the screens.
    pub(super) fn take(
        &mut self,
        now: f64,
        gpu: &Gpu,
        lot: &mut Option<LotView>,
        sim: &web_sys::MessagePort,
    ) {
        let done = std::mem::take(&mut *self.done.borrow_mut());
        for d in done {
            self.ui.invalidate();
            match d {
                Done::Saves(Ok(list)) => {
                    let saves = self.saves.clone();
                    // Their pictures, each once.
                    for save in &list {
                        if let Some(url) = save.thumbnail.clone()
                            && !self.shell.thumbs.contains_key(&save.id)
                        {
                            self.shell.thumbs.insert(save.id.clone(), (0, 0.0, 0.0));
                            let id = save.id.clone();
                            self.errand(async move {
                                match decode_url(&url).await {
                                    Ok(bitmap) => Done::Image(id, bitmap),
                                    Err(_) => Done::Failed(String::new()),
                                }
                            });
                        }
                    }
                    self.shell.saves_error.clear();
                    self.shell.set_saves(list, |m| saves.playable(m));
                }
                Done::Saves(Err(e)) => {
                    self.shell.saves_error = e.clone();
                    self.shell.load_error = e;
                    self.shell.set_saves(Vec::new(), |_| false);
                }
                Done::Opened(Ok(opened)) => {
                    *lot = Some(self.lot_of(&opened, sim));
                    self.playing_from(*opened);
                }
                Done::Prepared(Ok(opened)) => {
                    let id = &opened.record.meta.id;
                    let wanted = self.prepared.is_none()
                        && self.prepared_save().is_some_and(|(p, _)| p == *id);
                    if wanted && lot.is_none() && self.shell.screen == Screen::Menu {
                        let mut prepared = self.lot_of(&opened, sim);
                        prepared.hidden = true;
                        *lot = Some(prepared);
                        self.prepared = Some(opened);
                    }
                }
                Done::Prepared(Err(_)) => {
                    self.prepare_failed = self.prepared_save();
                    self.host.release();
                }
                Done::NewStep(label, value) => {
                    if self.shell.screen == Screen::Loading && value > self.shell.progress {
                        self.shell.progress = value;
                        self.shell.progress_label = label.into();
                    }
                }
                Done::NewRequest(Ok(request)) => {
                    self.new_marks.push(("world and household", now));
                    // (Not if the player went back meanwhile, or another game was started.)
                    if self.shell.screen == Screen::Loading
                        && self.host.live().is_none()
                        && lot.is_none()
                    {
                        self.start_new(now, lot, *request);
                    }
                }
                Done::NewRequest(Err(e)) | Done::NewLot(_, Err(e)) => {
                    if self.shell.screen == Screen::Loading && self.shell.failed.is_none() {
                        self.shell.failed = Some(("Couldn't start the game".into(), e));
                    }
                }
                Done::NewLot(request, Ok(made)) => {
                    let town = request.town.name.clone();
                    let asked = StartRequest::New(request);
                    self.new_marks.push(("town file", now));
                    if self.host.live() == Some(&asked)
                        && lot.is_none()
                        && self.shell.screen == Screen::Loading
                    {
                        self.still_wanted = Some((town, None));
                        let mut view = self.new_lot_view(made, sim);
                        view.prepare_still();
                        *lot = Some(view);
                    }
                }
                Done::StageLot(key, made) => {
                    // (A town file for a town no longer asked for, one edited again meanwhile, starts no game: its
                    // game would take the simulation from the one asked for.)
                    if let Some(ng) = self.setup.as_mut().filter(|ng| ng.stage.is(&key)) {
                        match made {
                            // (An edited town: its game started in the place of the one on screen.)
                            Ok(made) if ng.stage.in_place(&key) => {
                                ng.stage.restart(&key, sim, made.lot, made.seed);
                            }
                            Ok(made) => {
                                let view = Box::new(LotView::start_with(
                                    &self.url,
                                    sim,
                                    self.wake.clone(),
                                    (self.shell.settings.clone(), self.saves.clone()),
                                    &self.link,
                                    Some((
                                        Begin::Lot {
                                            lot: made.lot,
                                            seed: made.seed,
                                        },
                                        None,
                                    )),
                                ));
                                ng.stage.start(&key, view, now);
                            }
                            Err(why) => ng.stage_failed(&key, &why),
                        }
                    }
                }
                Done::Opened(Err(e)) => {
                    self.shell.failed = Some(("Couldn't open this save".into(), e));
                }
                Done::Slot(id, name) => {
                    if let Some(p) = &mut self.playing {
                        p.slot = Some((id, name));
                    }
                    self.told_at = f64::NEG_INFINITY;
                }
                Done::Refused(notice) => {
                    self.shell.failed = Some(("Couldn't open this save".into(), notice));
                }
                Done::Saved { ok, quit, auto } => {
                    self.shell.busy = false;
                    match ok {
                        Ok(()) if auto => {
                            // (The slot's picture is a new one: the list reads it again.)
                            if let Some(Playing {
                                slot: Some((id, _)),
                                ..
                            }) = &self.playing
                            {
                                self.shell.thumbs.remove(id);
                            }
                        }
                        Ok(()) => {
                            self.shell.toast("Game saved", now, TOAST_MS);
                            if quit {
                                self.quit(lot);
                            } else {
                                self.shell.pause = Some(screens::Pause::Main);
                            }
                        }
                        Err(e) => self
                            .shell
                            .toast(&format!("Saving failed: {e}"), now, TOAST_MS),
                    }
                    self.list();
                }
                Done::Failed(e) => {
                    if !e.is_empty() {
                        self.shell.load_error = e;
                    }
                }
                Done::Pasted(Ok(id)) => {
                    self.shell.pasted.clear();
                    self.shell.asks.push(Ask::Open(id));
                }
                Done::Pasted(Err(e)) => self.shell.state_error = e,
                Done::Copied(Ok(())) => self.shell.toast("Game state copied", now, TOAST_MS),
                Done::Copied(Err(e)) => {
                    self.shell
                        .toast(&format!("Couldn't copy the game state: {e}"), now, 6000.0)
                }
                Done::Imported(got) => {
                    self.shell.importing = false;
                    match got {
                        Ok(name) => {
                            self.shell.toast(
                                &format!("Imported \u{201c}{name}\u{201d}"),
                                now,
                                TOAST_MS,
                            );
                            self.list();
                        }
                        Err(e) => self.shell.load_error = e,
                    }
                }
                Done::Image(id, bitmap) => {
                    let image = self.next_image;
                    self.next_image += 1;
                    let (w, h) = self.upload(gpu, image, &bitmap);
                    self.shell.thumbs.insert(id, (image, w, h));
                }
                Done::StillKept => {
                    self.still_taking = false;
                    if !self.new_marks.is_empty() {
                        self.new_marks.push(("menu picture", now));
                    }
                    if let Some(l) = lot.as_mut() {
                        l.end_still();
                    }
                    // (The menu shows it from now on.)
                    self.still();
                }
                Done::Still(bitmap, name) => {
                    let image = self.next_image;
                    self.next_image += 1;
                    let (w, h) = self.upload(gpu, image, &bitmap);
                    self.shell.still = Some((image, w, h));
                    self.shell.still_name = name;
                }
                Done::Icon(name, drawing) => {
                    self.ui.drawings.name(&name, drawing);
                }
                Done::Reported(done) => {
                    self.reporting = false;
                    let said = match done {
                        Ok(path) => format!("Debug report saved: {path}"),
                        Err(why) => {
                            web_sys::console::error_1(
                                &format!("[debug] report failed: {why}").into(),
                            );
                            format!("Couldn't save the debug report: {why}")
                        }
                    };
                    self.shell.toast(&said, now, 6000.0);
                }
                // (Opened as New game opens, then set as the report had it: `act`, `restore_due`.)
                Done::Reopened(Ok(crate::debug::report::Reopen::NewGame(text))) => {
                    self.restore_due = Some(text);
                    self.shell.asks.push(Ask::NewGame);
                }
                Done::Reopened(Ok(crate::debug::report::Reopen::Save(id, camera))) => {
                    let f = |k: &str| camera[k].as_f64();
                    let t = |i: usize| camera["target"][i].as_f64();
                    self.pose_due = (|| {
                        Some(client_base::render_types::CameraPose {
                            alpha: f("alpha")?,
                            beta: f("beta")?,
                            radius: f("radius")?,
                            target: [t(0)?, t(1)?, t(2)?],
                        })
                    })();
                    self.shell.asks.push(Ask::Open(id));
                }
                Done::Reopened(Err(why)) => {
                    web_sys::console::error_1(&format!("[debug] {why}").into());
                    self.shell.toast(&why, now, 6000.0);
                }
            }
        }
    }
}
