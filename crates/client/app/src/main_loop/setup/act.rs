//! What the screens asked of New game: each press and key of the steps, done.

use super::*;

impl NewGame {
    /// What the player asked for, done.
    pub fn act(&mut self, now: f64, link: &client_web::worker::Link) -> Option<NewGameRequest> {
        self.editor_act();
        // (An editor tool taken up puts "Move the town" down.)
        if self.ui.moving && self.te.tool_in_hand() {
            self.put_down();
        }
        let mut request = None;
        let asks = std::mem::take(&mut self.ui.asks);
        if asks.is_empty() {
            return None;
        }
        // (A tag or a row of step 5's list under the pointer changes only the stage's hover: nothing to fill.)
        let fill = asks
            .iter()
            .any(|a| !matches!(a, Ask::TagHover(_) | Ask::HomeHover(_)));
        for ask in asks {
            #[cfg(feature = "bench")]
            self.heard.push(format!("{ask:?}"));
            match ask {
                Ask::Menu => {}
                Ask::Place(i) => {
                    if let Some(kind) = WORLD_KINDS.get(i) {
                        self.code = start_code(*kind, roll(), &PartialWorldOptions::default());
                        self.make_land();
                    }
                }
                Ask::Choose(key @ ("town" | "villages"), i) if self.ui.step == Step::Streets => {
                    self.choose_town(key, i, now)
                }
                Ask::Choose(key, i) => self.choose(key, i, now),
                Ask::Code(text) => match code_from(text.trim(), self.code) {
                    Some(next) if write_code(&next.code()) != write_code(&self.code.code()) => {
                        let same_land =
                            land_key(&next.code(), None) == land_key(&self.code.code(), None);
                        self.code = next;
                        if !same_land {
                            self.make_land();
                        }
                    }
                    Some(_) => {}
                    None => self.ui.bad = !text.trim().is_empty(),
                },
                Ask::Another => {
                    self.code = with_seed(self.code, roll());
                    self.make_land();
                }
                Ask::Copy => link.to_shell(&client_web::worker::ToShell::ClipboardWrite(
                    write_code(&self.code.code()),
                )),
                Ask::TownName(name) => {
                    self.town_name = Some(name.trim().to_string()).filter(|n| !n.is_empty())
                }
                Ask::RollName => {
                    if let Some(content) = &self.content {
                        let spec = spec_of(
                            self.code.kind,
                            &PartialWorldOptions::from(&options_of(&self.code)),
                        );
                        let name = world_name(content, &spec.names, &mut random);
                        self.ui.name.clone_from(&name);
                        self.town_name = Some(name);
                    }
                }
                Ask::ProposeAgain => self.unless_edited(
                    "Another layout",
                    "Propose again",
                    move_town::Pending::ProposeAgain,
                    now,
                ),
                Ask::MoveTown => self.toggle_move(),
                Ask::Answer(yes) => self.answer(yes, now),
                Ask::BuildAgain => {
                    self.build_seed = roll();
                    self.build();
                }
                Ask::Next => {
                    if !matches!(self.ui.step, Step::Streets | Step::Town)
                        || self.editor_may_go_on()
                    {
                        self.next();
                    }
                }
                // (Back from a household made in Creation's home: Creation again.)
                Ask::Back if self.ui.step == Step::Home && self.play.is_none() => {
                    self.ui.step = Step::Household;
                    self.create();
                }
                Ask::Back => self.back(),
                Ask::ShowOthers => {
                    if let Some((town, _)) = &self.lived {
                        self.offer_page += 1;
                        let streams = people_streams(f64::from(people_seed_of(&self.code.code())));
                        self.offer = offer_page(town, &streams, self.offer_page);
                        self.ui.focus = None;
                    }
                }
                Ask::NewNeighbours => {
                    self.code.people_seed = Some(roll());
                    self.populate(None);
                }
                Ask::Neighbours(n) => self.populate(Some(n as f64)),
                Ask::Look(key) => {
                    self.ui.focus = if self.ui.focus.as_ref() == Some(&key) {
                        None
                    } else {
                        Some(key)
                    }
                }
                Ask::Play(key) => {
                    self.play = self.offer.iter().copied().find(|h| home_key(*h) == key);
                    self.chosen = None;
                    self.empty_lot = false;
                    if self.play.is_some() {
                        self.open_home();
                    }
                }
                Ask::Home(key) => {
                    self.choose_home(&key);
                    self.home_close = true;
                }
                Ask::Shot(area) => {
                    (self.home_area, self.home_close) = (area, false);
                    self.stage.reframe();
                }
                Ask::LitAll(all) => self.lit_all = all,
                Ask::EmptyLot(empty) => self.empty_lot = empty,
                Ask::Garden(i) => self.garden(i),
                Ask::HomesOpen(open) => self.ui.homes_open = Some(open),
                Ask::HomeHover(plot) => self.stage.tag_hover(plot),
                Ask::Tag(plot) => self.stage.clicked = Some(Some(plot)),
                Ask::TagHover(plot) => self.stage.tag_hover(plot),
                Ask::Mode(i) => {
                    self.mode = if i == 1 {
                        GameKind::Creative
                    } else {
                        GameKind::Living
                    }
                }
                Ask::Lifespan(i) => {
                    self.lifespan = [
                        Lifespan::Off,
                        Lifespan::Short,
                        Lifespan::Normal,
                        Lifespan::Long,
                    ][i.min(3)];
                }
                Ask::MoveIn => request = self.request(),
                Ask::Shape(on) => {
                    self.ui.shape.on = on;
                    if !on {
                        self.land_stage.cancel();
                        self.land_stage.view.cursor(None);
                    }
                }
                Ask::Brush(brush) => self.land_stage.brush = brush,
                Ask::LandUndo => self.land_stage.undo(),
                Ask::LandRedo => self.land_stage.redo(),
                Ask::LandReset => self.land_stage.reset(),
                Ask::Create => self.create(),
                Ask::ChooseOwn => self.choose_own(),
                Ask::Edit(edit) => {
                    if let (Some(c), Some(data)) = (&mut self.creation, &self.data) {
                        let said = c.apply(edit, &data.0.content, &data.0.palettes, &mut random);
                        if said.face {
                            self.creator.zoom_to(1.0);
                        }
                        if said.hear {
                            self.hear_sample();
                        }
                    }
                }
                Ask::CreatorBack => {
                    if let Some(c) = self.creation.take() {
                        self.own = Some(c.household);
                    }
                    self.stage.create = false;
                }
                Ask::CreatorNext => {
                    if let (Some(c), Some(data)) = (&mut self.creation, &self.data)
                        && c.next(&data.0.content)
                    {
                        self.own = self.creation.take().map(|c| c.household);
                        self.stage.create = false;
                        self.choose_own();
                    }
                }
                Ask::Zoom(z) => self.creator.zoom_to(z),
                Ask::Hear => self.hear_sample(),
            }
        }
        if fill {
            self.fill();
        }
        request
    }
}
