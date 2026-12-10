//! A lot view's start: the fetches and the game asked for.

use super::*;

impl LotView {
    /// Starts the fetches and the game; `wake` asks for a frame when something arrives.
    pub fn start(
        url: &str,
        port: &web_sys::MessagePort,
        wake: Rc<dyn Fn()>,
        setup: (client_base::settings::Settings, client_game::persist::Saves),
        link: &client_web::worker::Link,
    ) -> LotView {
        Self::start_with(url, port, wake, setup, link, None)
    }

    /// `start`, with `save` (a stored save's text and where it is from: Continue's, Load game's; or a New game's town
    /// file) in the bench save's place.
    pub fn start_with(
        url: &str,
        port: &web_sys::MessagePort,
        wake: Rc<dyn Fn()>,
        setup: (client_base::settings::Settings, client_game::persist::Saves),
        link: &client_web::worker::Link,
        save: Option<(Begin, Option<Opened>)>,
    ) -> LotView {
        let loading = Rc::new(RefCell::new(Loading::default()));
        let stored = setup.1.clone();
        let (into, page, port, woken) =
            (loading.clone(), url.to_string(), port.clone(), wake.clone());
        let gallery = Gallery::of(url);
        let only_assets = gallery.is_some();
        let previews_page = cfg!(feature = "dev") && param(url, "dev") == Some("previews");
        let look = look(url);
        // Every game page, the bench's too, draws the Shading setting (owner, 2026-11-30); `?look=` still wins.
        let shading = match look {
            Some(look) => look,
            None if gallery.is_some() => Shading::Classic,
            None => setup.0.shading,
        };
        wasm_bindgen_futures::spawn_local(async move {
            let got = match save {
                // (A previews page reads the content alone: no game.)
                _ if previews_page => {
                    let got = content(&page).await;
                    let mut l = into.borrow_mut();
                    match got {
                        Ok(c) => {
                            l.content = Content::new(&c)
                                .map_err(|e| l.error = Some(e.to_string()))
                                .ok()
                        }
                        Err(why) => l.error = Some(why),
                    }
                    Err(String::new())
                }
                _ if only_assets => Err(String::new()),
                Some((save, from)) => content(&page).await.map(|c| (c, save, from)),
                None => game(&page, &stored)
                    .await
                    .map(|(c, save, from)| (c, Begin::Save(save), from)),
            };
            {
                let mut l = into.borrow_mut();
                match got {
                    Ok((content, save, opened)) => {
                        l.opened = opened;
                        l.content = Content::new(&content)
                            .map_err(|e| l.error = Some(e.to_string()))
                            .ok();
                        l.windows = serde_json::from_str::<Value>(&content)
                            .ok()
                            .and_then(|v| serde_json::from_value(v["windowStyles"].clone()).ok())
                            .unwrap_or_default();
                        let source = match &save {
                            Begin::Save(save) => Source::Save(save),
                            Begin::Lot { lot, seed } => Source::Lot { lot, seed: *seed },
                        };
                        l.content_text = Some(content.as_str().into());
                        l.bridge = Some(SimBridge::start(
                            port,
                            &content,
                            source,
                            // (Paused until the session shows the game: `Session::reveal`.)
                            Some(0.0),
                            woken.clone(),
                        ));
                    }
                    Err(why) if !why.is_empty() => l.error = Some(why),
                    Err(_) => {}
                }
            }
            woken();
            let got = assets(&page).await;
            let sky_url = got.as_ref().ok().and_then(sky_url);
            {
                let mut l = into.borrow_mut();
                match got {
                    Ok(a) => l.assets = Some(a),
                    Err(why) => l.error = Some(why),
                }
            }
            woken();
            // (After the manifests: the lot's own fetches go first; it draws without reflections until this.)
            if let Some(url) = sky_url {
                into.borrow_mut().sky_due = true;
                let got = sky(&url).await;
                let mut l = into.borrow_mut();
                l.sky_due = false;
                match got {
                    Ok(file) => l.sky = Some(file),
                    Err(why) => l.error = Some(format!("{url}: {why}")),
                }
                drop(l);
                woken();
            }
        });
        let frames = Frames::asking(wake.clone());
        LotView {
            story: Story::default(),
            loading,
            wake: wake.clone(),
            viewed: false,
            viewing: None,
            started_viewing: None,
            world: None,
            storeys: Vec::new(),
            storey_shown: None,
            gates_at: 0.0,
            doors: Vec::new(),
            ridge: (Vec::new(), None),
            lids: Vec::new(),
            lids_at: None,
            roofs: Vec::new(),
            roof_up: false,
            doors_heard: Vec::new(),
            whole: false,
            garden: Rc::default(),
            builds: Builds::default(),
            frames,
            pacing: Rc::default(),
            next: None,
            sims_due: None,
            sims_running: false,
            assets: None,
            looks: None,
            roam: Roam::new(),
            finder: PlotFinder::default(),
            watch: Watch::default(),
            shadow: ShadowFollow::default(),
            stream: false,
            focus_asked: None,
            focus_switches: Vec::new(),
            datum: Datum::default(),
            light: LightSteps::default(),
            speed: 1.0,
            sim_frozen: false,
            town_people: Vec::new(),
            build_ms: (0.0, 0, 0.0, 0.0),
            patched_things: 0,
            building: false,
            street: None,
            street_cut: None,
            weekday: 0.0,
            stream_flag: param(url, "stream") == Some("1"),
            stream_rank: stream_rank::StreamRank::default(),
            no_street: cfg!(feature = "bench") && param(url, "street") == Some("0"),
            street_ms: (0.0, 0),
            lot: None,
            ground: None,
            plants: None,
            water: None,
            haze: LandHaze::default(),
            painter: None,
            town: (0.0, 0.0),
            town_lots: None,
            cars: Default::default(),
            signals: Default::default(),
            signal_draw: Default::default(),
            signals_written: false,
            signals_of: None,
            birds: None,
            birds_for: None,
            cars_of: None,
            stand_due: false,
            standin: cfg!(feature = "bench") && param(url, "standin") == Some("1"),
            nowater: cfg!(feature = "bench") && param(url, "nowater") == Some("1"),
            lamps: None,
            lamps_off: None,
            contents: None,
            life: None,
            items: None,
            #[cfg(feature = "bench")]
            previews: previews::Previews::asked(url, shading),
            sky: None,
            pictures: RefCell::default(),
            faces: RefCell::default(),
            save_picture: save_picture::SavePicture::default(),
            content: None,
            view: None,
            centre: [0.0; 3],
            street_eye: None,
            town_centre: [0.0; 3],
            play: PlayCamera::new(),
            menus: None,
            still: false,
            stage: None,
            settling: false,
            last: f64::NAN,
            minute: 12.0 * 60.0,
            now: None,
            reported: false,
            begun: client_web::worker::now(),
            streaming: None,
            shading,
            hidden: false,
            build: build_mode::BuildMode::new(url),
            game: None,
            early: Vec::new(),
            remade: 0,
            relay: false,
            relaying: None,
            lot_handed: false,
            stage_lots: Vec::new(),
            stage_base: None,
            relot: false,
            stage_draft: None,
            drafted: false,
            stage_sim: None,
            stage_last: None,
            drawn_again: (false, 0, 0.0),
            setup: play::Setup {
                page: url.to_string(),
                settings: setup.0,
                saves: setup.1,
                link: link.clone(),
                wake,
            },
            // (Only a bench build has bench pages: the flags' reader stays out of the release.)
            #[cfg(feature = "bench")]
            bench_speed: client_logic::bench_flags::bench(
                url.split_once('?').map_or("", |(_, q)| q),
            )
            .filter(|_| param(url, "bench").is_some())
            .map(|b| b.speed),
            #[cfg(not(feature = "bench"))]
            bench_speed: None,
            bench_build: cfg!(feature = "bench")
                && param(url, "bench").is_some()
                && param(url, "cam") == Some("build"),
            glided: false,
            cut: None,
            mix: if cfg!(feature = "bench") {
                param(url, "lightmix").and_then(client_render::units::light_mix)
            } else {
                None
            },
            reduced_motion: false,
            wind: if url.split(['?', '&', '#']).any(|p| p == "still") {
                0.0
            } else {
                1.0
            },
            daylight: param(url, "daylight").and_then(|d| d.parse().ok()),
            gallery,
            #[cfg(feature = "dev")]
            running: None,
            #[cfg(feature = "dev")]
            words: None,
            pose: None,
            lit: (0, 0),
            #[cfg(feature = "bench")]
            said: String::new(),
            #[cfg(feature = "bench")]
            sun_draws: 0,
            #[cfg(feature = "bench")]
            grass: None,
        }
    }
}
