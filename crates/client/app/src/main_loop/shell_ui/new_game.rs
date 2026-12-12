//! A New game's start from the shell: its stage lot, its view and the way back.

use super::*;

impl ShellUi {
    /// New game as its steps open (`?newgame[=<seed>]`): the world step 1 opens with
    /// for the seed (a random one without), its first household offered staying in its home, moved in
    /// (`host::default_world`, `host::default_request`), then started as Move in starts it (`start_new`).
    pub(super) fn new_game(&mut self, now: f64, lot: &mut Option<LotView>) {
        self.leave_for_new(now, lot);
        let seed = param(&self.url, "newgame")
            .and_then(|s| s.parse::<f64>().ok())
            .unwrap_or_else(|| (js_sys::Math::random() * 2147483648.0).floor());
        let (url, files, assets, kept) = (
            self.url.clone(),
            self.files.clone(),
            self.assets.clone(),
            self.new_data.clone(),
        );
        let (done, wake) = (self.done.clone(), self.wake.clone());
        wasm_bindgen_futures::spawn_local(async move {
            let say = |d: Done| {
                done.borrow_mut().push(d);
                wake();
            };
            say(Done::NewStep("Making the world", 0.02));
            let made = async {
                let kept = kept_data(&kept, &url, &files, &assets).await?;
                let (data, jobs) = (&kept.0, &kept.1);
                let (code, job) = host::default_world(seed);
                let town = match jobs.ask(&job, None).await.map_err(|e| e.to_string())? {
                    client_game::jobs::TownResult::World(laid) => laid.draft,
                    _ => return Err("the town worker made something else".to_string()),
                };
                say(Done::NewStep("Choosing a household", 0.04));
                host::default_request(data, &code, &town)
                    .ok_or_else(|| "no household to play".to_string())
            };
            say(Done::NewRequest(made.await.map(Box::new)));
        });
    }

    /// Move in (step 4 calls this with its request; `new_game` with the steps' defaults): the game prepared
    /// behind the menus let go, the town's homes still for sale filled and the town file assembled in the town
    /// worker (`host::new_lot`), then its game started behind the loading screen.
    pub fn start_new(&mut self, now: f64, lot: &mut Option<LotView>, request: NewGameRequest) {
        if self.shell.screen != Screen::Loading {
            self.leave_for_new(now, lot);
        }
        let request = Box::new(request);
        self.host.start(&StartRequest::New(request.clone()), false);
        let seed = param(&self.url, "seed").and_then(|s| s.parse::<f64>().ok());
        let (url, files, assets, kept) = (
            self.url.clone(),
            self.files.clone(),
            self.assets.clone(),
            self.new_data.clone(),
        );
        let (done, wake) = (self.done.clone(), self.wake.clone());
        wasm_bindgen_futures::spawn_local(async move {
            let say = |d: Done| {
                done.borrow_mut().push(d);
                wake();
            };
            let made = async {
                let kept = kept_data(&kept, &url, &files, &assets).await?;
                let (data, jobs) = (&kept.0, &kept.1);
                let mut random = js_sys::Math::random;
                let mut step =
                    |label: &'static str, value: f64| say(Done::NewStep(label, value as f32));
                // (Every graphics preset is the full town.)
                let tier = client_worldgen::people::tier_for(None);
                host::new_lot(jobs, data, &request, tier, seed, &mut random, &mut step).await
            };
            let made = made.await;
            say(Done::NewLot(request, made));
        });
    }

    /// New game's stage: the town file of its town (`key`) assembled for `request` (no homes filled), as Move in's.
    pub(super) fn stage_lot(&mut self, key: String, request: NewGameRequest) {
        let (url, files, assets, kept) = (
            self.url.clone(),
            self.files.clone(),
            self.assets.clone(),
            self.new_data.clone(),
        );
        self.errand(async move {
            let made = async {
                let kept = kept_data(&kept, &url, &files, &assets).await?;
                let (data, jobs) = (&kept.0, &kept.1);
                let mut random = js_sys::Math::random;
                let tier = client_worldgen::people::tier_for(None);
                host::new_lot(
                    jobs,
                    data,
                    &request,
                    tier,
                    None,
                    &mut random,
                    &mut |_, _| {},
                )
                .await
            };
            Done::StageLot(key, made.await)
        });
    }

    /// Off the menu (or a game) for a New game: the game prepared behind the menus let go, the loading screen up.
    fn leave_for_new(&mut self, now: f64, lot: &mut Option<LotView>) {
        self.still_wanted = None;
        self.still_taking = false;
        self.host.release();
        self.prepared = None;
        *lot = None;
        self.playing = None;
        self.tell_playing(None);
        self.shell.start_loading(now);
        (self.since_shown, self.shown_at) = (0, None);
        self.new_marks = vec![("asked", now)];
    }

    /// The lot view of a New game's town file: its game started (paused until the session shows it), a new game's
    /// own (its saves carry a new game id, the household's name).
    pub(super) fn new_lot_view(&mut self, made: NewLot, sim: &web_sys::MessagePort) -> LotView {
        let game = persist::uuid();
        let opened = Opened {
            record: SaveRecord {
                meta: SaveMeta {
                    id: String::new(),
                    name: String::new(),
                    household: made.household.clone(),
                    members: Vec::new(),
                    day: 0.0,
                    minute: 0.0,
                    saved_at: 0.0,
                    thumbnail: None,
                    autosave: false,
                    game: Some(game.clone()),
                    too_new_for: None,
                    failed_in: None,
                },
                data: String::new(),
            },
            game,
        };
        let settings = client_base::settings::Settings {
            autosave_minutes: 0.0,
            ..self.shell.settings.clone()
        };
        let from = super::lot_view::Opened {
            meta: opened.record.meta.clone(),
            game: opened.game.clone(),
        };
        self.lot_sized = false;
        let view = LotView::start_with(
            &self.url,
            sim,
            self.wake.clone(),
            (settings, self.saves.clone()),
            &self.link,
            Some((
                Begin::Lot {
                    lot: made.lot,
                    seed: made.seed,
                },
                Some(from),
            )),
        );
        self.playing_from(opened);
        view
    }
}
