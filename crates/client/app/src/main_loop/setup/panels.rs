//! The screens' state filled from the steps': each step's choices in words.

use super::*;

impl NewGame {
    /// The screens' state from the steps': what each shows, in words. (Called when something it reads changed, not
    /// every frame: step 5 reads every home's offer.)
    pub(super) fn fill(&mut self) {
        #[cfg(feature = "bench")]
        let began = client_web::worker::now();
        self.fill_now();
        self.fill_creator();
        self.shown += 1;
        self.faces_filled = (self.faces.answered, self.faces.shading);
        #[cfg(feature = "bench")]
        {
            self.fills.0 += 1;
            self.fills.1 += client_web::worker::now() - began;
        }
    }

    fn fill_now(&mut self) {
        let u = &mut self.ui;
        let c = self.code;
        u.code = write_code(&c.code());
        u.place = WORLD_KINDS.iter().position(|k| *k == c.kind).unwrap_or(0);
        let row = |key: &'static str,
                   label: &'static str,
                   choices: &[client_worldgen::world_options::Choice],
                   now: String,
                   out: &dyn Fn(&str) -> bool| Choices {
            key,
            label,
            options: choices.iter().map(|o| (o.label, out(o.value))).collect(),
            chosen: choices.iter().position(|o| o.value == now).unwrap_or(0),
        };
        let field = |i: usize| &OPTION_FIELDS[i];
        u.land = vec![
            row(
                "size",
                SIZE_FIELD.label,
                SIZE_FIELD.choices,
                word(c.size),
                &|_| false,
            ),
            row(
                "hills",
                field(2).label,
                field(2).choices,
                word(c.hills),
                &|_| false,
            ),
            row(
                "woods",
                field(3).label,
                field(3).choices,
                word(c.woods),
                &|_| false,
            ),
        ];
        let fits_town =
            |v: &str| value::<TownSize>(v).is_some_and(|t| !town_fits(c.size, t, Villages::None));
        let fits_villages =
            |v: &str| value::<Villages>(v).is_some_and(|vs| !town_fits(c.size, c.town, vs));
        u.town = vec![
            row(
                "town",
                field(0).label,
                field(0).choices,
                word(c.town),
                &fits_town,
            ),
            row(
                "villages",
                field(1).label,
                field(1).choices,
                word(c.villages),
                &fits_villages,
            ),
        ];
        let ruled: Vec<String> = field(0)
            .choices
            .iter()
            .filter(|o| fits_town(o.value))
            .map(|o| format!("a {}", o.label.to_lowercase()))
            .chain(
                field(1)
                    .choices
                    .iter()
                    .filter(|o| fits_villages(o.value))
                    .map(|o| format!("{} villages", o.label.to_lowercase())),
            )
            .collect();
        let size_label = SIZE_FIELD
            .choices
            .iter()
            .find(|o| o.value == word(c.size))
            .map_or("", |o| o.label);
        u.ruled_out = if ruled.is_empty() {
            String::new()
        } else {
            format!(
                "A {} land has no room for {}: choose a larger one in step 1.",
                size_label.to_lowercase(),
                ruled.join(" or ")
            )
        };
        let bold = |n: f64, one: &str, many: &str| {
            (
                client_base::js::number_to_string(n),
                if n == 1.0 { one } else { many }.to_string(),
            )
        };
        let roads = |d: &NeighbourhoodDraft| {
            d.roads
                .iter()
                .filter(|r| r.kind != Some(RoadKind::Trail))
                .count() as f64
        };
        let villages = |d: &NeighbourhoodDraft| {
            d.open
                .as_ref()
                .map_or(0.0, |o| o.areas.len().saturating_sub(1) as f64)
        };
        let tagline = |d: &NeighbourhoodDraft| {
            d.world
                .as_ref()
                .map(|w| w.tagline.clone())
                .unwrap_or_default()
        };
        u.figures.clear();
        u.summary.clear();
        match u.step {
            Step::Land => {
                u.ready = self.land.is_some() && u.making.is_none();
                u.tagline = self
                    .land
                    .as_ref()
                    .map(|(d, _)| tagline(d))
                    .unwrap_or_default();
                let shaping = &self.land_stage;
                let editor = shaping
                    .editor
                    .as_ref()
                    .filter(|_| self.land.as_ref().map(|l| &l.1) == shaping.editor_of.as_ref());
                let sh = &mut u.shape;
                sh.ready = editor.is_some() && u.making.is_none();
                sh.brush = shaping.brush;
                if let Some(e) = editor {
                    let c = e.changed();
                    (sh.can_undo, sh.can_redo) = (e.can_undo(), e.can_redo());
                    sh.can_reset = c.heights || c.water || c.cover;
                    sh.hint.clone_from(&e.hint);
                }
                self.land_tick = shaping.tick;
                if let Some((d, _)) = &self.land {
                    let s = land_stats(d, editor.map(|e| &e.land));
                    let pct = |share: f64| {
                        if share > 0.0 && share < 0.005 {
                            "<1%".to_string()
                        } else {
                            format!("{}%", (share * 100.0).round())
                        }
                    };
                    u.figures = vec![
                        (format!("{} × {}", s.width, s.depth), "m".into()),
                        (pct(s.water), "water".into()),
                        (pct(s.woods), "woods".into()),
                    ];
                }
            }
            Step::Streets => {
                u.ready = self.layout.is_some() && u.making.is_none();
                if let Some(l) = &self.layout {
                    let plan = layout_plan(&l.like());
                    let z = l.summary();
                    u.summary = client_game::editor::layout_api::summary_line(&z);
                    u.tagline = tagline(&l.draft);
                    u.figures = vec![
                        bold(roads(plan), "road", "roads"),
                        (
                            format!("≈ {}", client_base::js::number_to_string(z.homes)),
                            "homes".into(),
                        ),
                        (
                            format!("≈ {}", client_base::js::number_to_string(z.shops)),
                            if z.shops == 1.0 { "shop" } else { "shops" }.into(),
                        ),
                        bold(z.parks, "park", "parks"),
                        (client_base::js::number_to_string(z.public), "public".into()),
                    ];
                    let v = villages(plan);
                    if v > 0.0 {
                        u.figures.push(bold(v, "village", "villages"));
                    }
                }
            }
            Step::Town => {
                u.ready = self.world.is_some() && u.making.is_none();
                self.labels.clear();
                if let Some((d, _)) = &self.world {
                    // Public places and farms have their names on them (plain houses none); a name a village repeats
                    // says which village.
                    let shown: Vec<_> = d
                        .slots
                        .iter()
                        .filter(|s| {
                            s.kind != SlotKind::House
                                || s.lot == Some(client_worldgen::town_types::LotSize::Farm)
                        })
                        .collect();
                    for s in &shown {
                        let area = s.area.unwrap_or(0.0) as usize;
                        let twice = shown.iter().filter(|o| o.name == s.name).count() > 1;
                        let sub = (area > 0 && twice)
                            .then(|| {
                                d.open
                                    .as_ref()
                                    .and_then(|o| o.areas.get(area))
                                    .map(|a| a.name.clone())
                            })
                            .flatten()
                            .unwrap_or_default();
                        self.labels.push(Label {
                            plot: s.index as usize,
                            title: s.name.clone(),
                            sub,
                            kind: if s.kind == SlotKind::House {
                                "sale"
                            } else {
                                "park"
                            },
                        });
                    }
                    let homes: f64 = d.slots.iter().map(|s| homes_on(s, false)).sum();
                    let count = |f: &dyn Fn(&client_worldgen::town_types::PlotSlot) -> bool| {
                        d.slots.iter().filter(|s| f(s)).count() as f64
                    };
                    let farms =
                        count(&|s| s.lot == Some(client_worldgen::town_types::LotSize::Farm));
                    let flats = count(&|s| s.kind == SlotKind::Flats);
                    let places = count(&|s| s.kind != SlotKind::House && s.kind != SlotKind::Flats);
                    let car_parks = d
                        .open
                        .as_ref()
                        .and_then(|o| o.car_parks.as_ref())
                        .map_or(0.0, |c| c.len() as f64);
                    u.tagline = tagline(d);
                    u.figures = vec![
                        bold(roads(d), "road", "roads"),
                        bold(homes, "homes", "homes"),
                    ];
                    if flats > 0.0 {
                        u.figures
                            .push(bold(flats, "building of flats", "buildings of flats"));
                    }
                    if farms > 0.0 {
                        u.figures.push(bold(farms, "farm", "farms"));
                    }
                    u.figures.push(bold(places, "place to go", "places to go"));
                    if car_parks > 0.0 {
                        u.figures.push(bold(car_parks, "car park", "car parks"));
                    }
                    if villages(d) > 0.0 {
                        u.figures.push(bold(villages(d), "village", "villages"));
                    }
                    u.summary = world_line(&WorldLineInput {
                        homes,
                        villages: villages(d),
                        width: d.width,
                        depth: d.depth,
                        town: Some(c.town),
                        cap: NEIGHBOUR_CAP,
                    });
                }
            }
            Step::Household | Step::Home => {
                u.ready = self.lived.is_some();
            }
        }
        // (Lots lit and the tags of a lot looked at only in steps 4 and 5: `fill_people` sets them.)
        self.stage.marked.clear();
        self.stage.dear.clear();
        self.stage.outlines = false;
        self.lot_labels.clear();
        if matches!(self.ui.step, Step::Household | Step::Home) {
            self.fill_people();
        }
    }

    /// Steps 4 and 5: the cards, the figures, the household played.
    fn fill_people(&mut self) {
        let (Some(data), Some((town, _))) = (&self.data, &self.lived) else {
            return;
        };
        let (content, t) = (&data.0.content, &data.0.templates);
        let u = &mut self.ui;
        let faces = &mut self.faces;
        let homes = home_offers(content, t, town);
        let currency = &content.economy.currency;
        // Each lived-in home's price band among those lived in: the cheapest third one coin, the dearest three.
        let price_of = |h: HomeRef| match h.flat {
            None => client_worldgen::price::home_price(content, t, &town.slots[h.slot], false),
            Some(f) => {
                client_worldgen::price::flat_price(content, t, flats_id_of(&town.slots[h.slot]), f)
            }
        };
        let lived: Vec<(HomeRef, f64)> = town
            .households
            .iter()
            .filter(|h| (h.slot as usize) < town.slots.len())
            .map(|h| {
                let r = HomeRef {
                    slot: h.slot as usize,
                    flat: h.flat.map(|f| f as usize),
                };
                (r, price_of(r))
            })
            .collect();
        let mut sorted: Vec<f64> = lived.iter().map(|p| p.1).collect();
        sorted.sort_by(f64::total_cmp);
        let at = |q: f64| {
            sorted
                .get(((sorted.len() as f64 * q) as usize).min(sorted.len().saturating_sub(1)))
                .copied()
                .unwrap_or(0.0)
        };
        let (low, high) = (at(1.0 / 3.0), at(2.0 / 3.0));
        let band_label = ["", "Modest home", "Family home", "Fine home"];
        let member = |m: &client_base::household_types::SimDraft, faces: &mut Faces| {
            let traits: Vec<&str> = m
                .traits
                .iter()
                .filter_map(|id| content.trait_(id).map(|t| t.label.as_str()))
                .collect();
            let appearance = client_worldgen::household::look_at_age(
                content,
                &data.0.palettes,
                &m.appearance,
                m.age,
            );
            let look = client_render::preview::portraits::Look {
                gender: m.gender.clone(),
                appearance,
                id: None,
            };
            Member {
                name: m.name.clone(),
                who: format!("{}, {}", m.name, m.age),
                traits: traits
                    .iter()
                    .take(2)
                    .copied()
                    .collect::<Vec<_>>()
                    .join(", "),
                skin: u32::from_str_radix(m.appearance.skin.trim_start_matches('#'), 16).ok(),
                face: faces.uv(look),
                ..Member::default()
            }
        };
        let where_of = |h: HomeRef| {
            let s = &town.slots[h.slot];
            let area = s.area.unwrap_or(0.0) as usize;
            let place = if area == 0 {
                town.name.clone()
            } else {
                town.open
                    .as_ref()
                    .and_then(|o| o.areas.get(area))
                    .map(|a| a.name.clone())
                    .unwrap_or_default()
            };
            let street = match h.flat {
                None => s.name.clone(),
                Some(f) => client_worldgen::flats::flat_name(&s.name, f),
            };
            (street, place, area != 0)
        };
        u.name.clone_from(&town.name);
        u.offers = self
            .offer
            .iter()
            .filter_map(|home| {
                let h = town.households.iter().find(|h| {
                    h.slot as usize == home.slot && h.flat.map(|f| f as usize) == home.flat
                })?;
                let (street, place, village) = where_of(*home);
                let price = lived.iter().find(|p| p.0 == *home).map(|p| p.1);
                Some(Offer {
                    key: home_key(*home),
                    name: h.household.name.clone(),
                    street,
                    place,
                    village,
                    band: price.map(|p| {
                        let band = if p < low {
                            1
                        } else if p < high {
                            2
                        } else {
                            3
                        };
                        (
                            band,
                            format!(
                                "{}, {}",
                                band_label[band as usize],
                                client_logic::format::money(p, currency)
                            ),
                        )
                    }),
                    members: h
                        .household
                        .members
                        .iter()
                        .map(|m| member(m, faces))
                        .collect(),
                })
            })
            .collect();
        // The tags (step 4): a lot of each household offered (the one looked at, else the first, and how many more),
        // and the main town's public places.
        let labels = &mut self.labels;
        labels.clear();
        if u.step == Step::Household {
            let focus = u.focus.clone();
            for s in &town.slots {
                let slot = s.index as usize;
                let here: Vec<&HomeRef> = self.offer.iter().filter(|h| h.slot == slot).collect();
                if let Some(first) = here.first() {
                    let h = here
                        .iter()
                        .find(|h| Some(home_key(***h)) == focus)
                        .unwrap_or(first);
                    let Some(d) = town.households.iter().find(|x| {
                        x.slot as usize == h.slot && x.flat.map(|f| f as usize) == h.flat
                    }) else {
                        continue;
                    };
                    let more = if here.len() > 1 {
                        format!(" · and {} more", here.len() - 1)
                    } else {
                        String::new()
                    };
                    labels.push(Label {
                        plot: slot,
                        title: format!("The {}s", d.household.name),
                        sub: format!("{}{more}", where_of(**h).0),
                        kind: "home",
                    });
                } else if s.kind != SlotKind::House && s.area.unwrap_or(0.0) == 0.0 {
                    labels.push(Label {
                        plot: slot,
                        title: s.name.clone(),
                        sub: String::new(),
                        kind: "park",
                    });
                } else if s.kind != SlotKind::House {
                    // (A village's place: tagged only while it is looked at.)
                    let place = where_of(HomeRef::house(slot)).1;
                    self.lot_labels.insert(
                        slot,
                        Label {
                            plot: slot,
                            title: s.name.clone(),
                            sub: place,
                            kind: "park",
                        },
                    );
                }
            }
            // The households offered lit, every lot outlined (`ChooseHousehold`'s highlight).
            self.stage.marked = self.offer.iter().map(|h| h.slot).collect();
            self.stage.outlines = true;
        }
        u.all_shown = town.households.len() <= self.offer.len();
        u.mode = usize::from(self.mode == GameKind::Creative);
        u.lifespan = match self.lifespan {
            Lifespan::Off => 0,
            Lifespan::Short => 1,
            Lifespan::Normal => 2,
            Lifespan::Long => 3,
        };
        u.lifespan_hint = client_logic::format::lifespan_hint(&word(self.lifespan)).into();
        u.households = (
            town.households.len(),
            households_at_most(homes.len() as f64) as usize,
        );
        u.residents = town
            .households
            .iter()
            .map(|h| h.household.members.len())
            .sum();
        let mut held: Vec<String> = town
            .households
            .iter()
            .map(|h| {
                home_key(HomeRef {
                    slot: h.slot as usize,
                    flat: h.flat.map(|f| f as usize),
                })
            })
            .collect();
        held.sort();
        held.dedup();
        let farms = homes
            .iter()
            .filter(|h| h.lot.lot == Some(client_worldgen::town_types::LotSize::Farm))
            .count();
        u.figures = vec![
            (
                client_base::js::number_to_string((homes.len() - farms) as f64),
                "homes".into(),
            ),
            (town.households.len().to_string(), "households".into()),
            (u.residents.to_string(), "residents".into()),
            (
                (homes.len().saturating_sub(held.len())).to_string(),
                "for sale".into(),
            ),
        ];
        // (Who moves: the household of the town played, from its home; or the one made in Creation, from nowhere.)
        let mover = match self.play {
            Some(home) => town
                .households
                .iter()
                .find(|h| h.slot as usize == home.slot && h.flat.map(|f| f as usize) == home.flat)
                .map(|h| (Some(home), &h.household)),
            None => self.own.as_ref().map(|o| (None, o)),
        };
        if u.step == Step::Home
            && let Some((from, household)) = mover
        {
            let home = home::step_five(
                (content, t),
                town,
                (from, household),
                (self.chosen, self.empty_lot, self.lit_all, self.mode),
                (&homes[..], &held[..]),
                &mut |m| member(m, faces),
            );
            u.figures = home.figures;
            (self.stage.marked, self.stage.dear) = (home.lit, home.dear);
            labels.extend(home.labels);
            self.lot_labels = home.lot_labels;
            // ("Not enough beds" stays asked while the home chosen is the same.)
            let asking =
                u.home.asking_beds && u.home.chosen == home.ui.chosen && home.ui.beds.is_some();
            u.home = home.ui;
            u.home.asking_beds = asking;
            u.home.chip = if self.home_close {
                None
            } else {
                Some(self.home_area.map_or(0, |a| a + 1))
            };
        }
    }
}
