//! New game's stage: the land or the town drawn behind the steps, its input and frame.

use super::*;

impl NewGame {
    /// The stage is drawn: a town on it, in steps 3 to 5; the land, in steps 1 and 2.
    pub fn stage_up(&self) -> bool {
        self.town_up() || self.land_up()
    }

    fn town_up(&self) -> bool {
        // (While an edited town is made, the one before stays drawn.)
        self.stage.drawn().is_some()
            && matches!(self.ui.step, Step::Town | Step::Household | Step::Home)
    }

    fn land_up(&self) -> bool {
        // (Step 3's town still being made: the layout's land stays drawn under the making panel till the
        // town is built.)
        let making = self.ui.step == Step::Town && self.stage.drawn().is_none();
        (making || matches!(self.ui.step, Step::Land | Step::Streets)) && self.land_stage.up()
    }

    /// Input the screens did not take, to the stage up. Whether it took it.
    pub fn stage_event(&mut self, event: &client_web::events::Input) -> bool {
        if self.land_up() {
            // (Step 2's: "Move the town" in hand first, else the town editor's tool in hand.)
            if self.ui.step == Step::Streets {
                let now = client_web::worker::now();
                return self
                    .move_input(event, now)
                    .unwrap_or_else(|| self.stage_input(event));
            }
            self.land_stage.event(event)
        } else {
            // (The town editor's tool in hand first.)
            self.town_up() && self.stage_input(event)
        }
    }

    /// The stage up drawn under the interface (`top`); false when none is.
    pub fn draw_stage(
        &mut self,
        frame: &mut Frame,
        top: Option<&mut dyn client_render::post::Top>,
    ) -> bool {
        if self.land_up() {
            return self.land_stage.draw_top(frame, top);
        }
        self.stage_view().is_some_and(|v| v.draw_top(frame, top))
    }

    /// The land stage's share of the frame (steps 1 and 2): the step's land asked for (step 1's, else step 2's layout
    /// on it), Shape's editor surveyed, framed whole into the view beside the side panel.
    #[allow(clippy::too_many_arguments)]
    fn land_frame(
        &mut self,
        now: f64,
        renderer: &mut Renderer,
        pipelines: Option<&(Layouts, Set)>,
        canvas: (f64, f64),
        frame: client_base::render_types::ShotFrame,
        reduced: bool,
        back: bool,
    ) -> bool {
        let shown = match self.ui.step {
            Step::Land => self
                .land
                .as_ref()
                .zip(self.land_preview.as_ref())
                .map(|((_, k), w)| (k.clone(), w)),
            _ => self
                .layout
                .as_ref()
                .and_then(|l| Some((l.stage_key(), l.preview.as_ref()?))),
        };
        if let Some((key, world)) = shown {
            self.land_stage.view.show(&key, world);
        }
        let shaping = self.ui.step == Step::Land && self.ui.shape.on;
        if self.ui.step == Step::Land {
            // (The brush put down: its cursor goes with it. No town editor's zones on step 1's land.)
            if !shaping {
                self.land_stage.view.cursor(None);
            }
            self.land_stage.view.clear_editor();
        }
        self.land_stage.shaping = shaping;
        // (Under step 3's town being made, the layout's land without step 2's zones and ghosts, kept for a way back.)
        self.land_stage.view.hide_editor(self.ui.step == Step::Town);
        if shaping
            && self.ui.making.is_none()
            && let Some((draft, key)) = &self.land
        {
            self.land_stage.survey(key, draft);
        }
        let shading = self.faces.shading;
        let town = self.stage.rig().filter(|_| back).map(|r| &*r);
        let more = self.land_stage.frame(
            now, renderer, pipelines, canvas, frame, reduced, shading, town,
        );
        #[cfg(feature = "bench")]
        {
            self.stage_said = serde_json::json!({ "up": self.land_up(), "land": self.land_stage.view.shown(),
                "distance": self.land_stage.distance(), "busy": self.land_stage.view.busy() });
        }
        more
    }

    /// The stage's game, while it is drawn.
    pub fn stage_view(&mut self) -> Option<&mut super::super::lot_view::LotView> {
        if self.town_up() {
            self.stage.view()
        } else {
            None
        }
    }

    /// The stage's share of the frame: its town's game made and framed (the household looked at in step 4 in the
    /// shot, else the whole land), into the view beside the side panel; a lot clicked in step 4 looks at its
    /// household's card. The canvas (CSS px and the interface's scale) and the picture's size; reduced motion, and the
    /// interface's text (the tags measured). Whether another frame is wanted.
    pub fn stage_frame(
        &mut self,
        now: f64,
        renderer: &mut Renderer,
        pipelines: Option<&(Layouts, Set)>,
        link: &client_web::worker::Link,
        ((width, height, scale), render): ((f64, f64, f32), (u32, u32)),
        (reduced, text): (bool, &mut client_ui::text::Text),
    ) -> bool {
        if self.stage.failed() {
            web_sys::console::error_1(&"[setup] the stage's town could not start".into());
            self.stage.clear();
        }
        let s = f64::from(scale);
        (self.te.canvas, self.te.scale) = ((width, height), scale);
        let [l, t, r, b] = client_ui::screens::setup::stage_box(
            [(width / s) as f32, (height / s) as f32],
            self.ui.step,
        );
        // (In the picture's pixels, as the menus' rig frames its shots: the canvas may be drawn smaller, `Resolution`.)
        let k = f64::from(render.0) / width.max(1.0);
        let frame = client_base::render_types::ShotFrame {
            left: f64::from(l) * s * k,
            top: f64::from(t) * s * k,
            right: f64::from(r) * s * k,
            bottom: f64::from(b) * s * k,
        };
        let focus = match self.ui.step {
            Step::Household => self
                .ui
                .focus
                .as_ref()
                .and_then(|k| self.offer.iter().find(|h| home_key(**h) == *k))
                .map(|h| h.slot),
            // (A home chosen on the map or the list: the camera goes to it; a chip takes it back out.)
            Step::Home => self
                .chosen
                .or(self.play)
                .map(|h| h.slot)
                .filter(|_| self.home_close),
            // (A problem pressed in the editor's list: its lot.)
            Step::Town => self.te.glide,
            _ => None,
        };
        // (One camera across the steps: the town's takes the land's pose and the
        // player's moves while the land is up and as the town comes up, step 3's town framed where step 2 left it.)
        let land_up = self.land_up();
        let (back, carry) =
            camera_carry(std::mem::replace(&mut self.land_was_up, land_up), land_up);
        // (How near the zoom comes in: `OVERVIEW_CLOSE` in steps 1 to 3, else `OVERVIEW_NEAREST`. At a step's change a
        // zoom nearer than `OVERVIEW_NEAREST` is pulled back out to it.)
        let step = self.ui.step;
        let changed = self.camera_step.replace(step) != Some(step);
        let nearest = if matches!(step, Step::Land | Step::Streets | Step::Town) {
            OVERVIEW_CLOSE
        } else {
            OVERVIEW_NEAREST
        };
        let rig = if land_up {
            self.land_stage.view.rig.as_mut()
        } else {
            self.stage.view().and_then(|v| v.stage_rig())
        };
        if let Some(rig) = rig {
            if changed {
                rig.set_nearest(OVERVIEW_NEAREST);
            }
            if rig.nearest() != nearest {
                rig.set_nearest(nearest);
            }
        }
        if matches!(self.ui.step, Step::Land | Step::Streets) {
            if !self.ui.tags.is_empty() {
                self.ui.tags.clear();
                self.shown += 1;
            }
            return self.land_frame(
                now,
                renderer,
                pipelines,
                (width, height),
                frame,
                reduced,
                back,
            );
        }
        // (The layout's land under the town being made: `land_up`.)
        let mut more = self.ui.step == Step::Town
            && self.stage.drawn().is_none()
            && self.land_frame(
                now,
                renderer,
                pipelines,
                (width, height),
                frame.clone(),
                reduced,
                back,
            );
        #[cfg(feature = "bench")]
        let shot_box = [frame.left, frame.top, frame.right, frame.bottom].map(|v| v / k);
        let area = self.home_area.filter(|_| self.ui.step == Step::Home);
        let carry = self.land_stage.view.rig.as_ref().filter(|_| carry);
        more |= self
            .stage
            .frame(now, (width, height), frame, (focus, area), reduced, carry);
        #[cfg(feature = "bench")]
        {
            let centre = self.centre_target().and_then(|[x, z]| {
                let y = self.stage.game().map_or(0.0, |v| v.land_height(x, z));
                self.stage.project([x, y, z])
            });
            self.stage_said = serde_json::json!({
                "up": self.stage_up(), "box": shot_box, "distance": self.stage.distance(),
                "camera": self.stage.camera(),
                "centre": centre, "hover": self.stage.hover,
                "remade": self.stage.drawn().map(|v| v.remade()),
                "handed": self.stage.drawn().map(|v| v.lot_handed()),
                "drawn": self.stage.drawn().map(|v| v.stage_drawn().0),
                "drawnAt": self.stage.drawn().map(|v| v.stage_drawn().1),
            });
        }
        let lots = self.stage_lots();
        if let Some(view) = self.stage.view() {
            view.stage_lots(lots);
        }
        if let Some(view) = self.stage.game() {
            more |= view.frame(now, renderer, pipelines, (None, None), link);
        }
        // The tags laid out over the town as now framed (in interface px for the screens).
        let tags = if self.stage_up() {
            let order = |kind: &str| TAG_ORDER.iter().position(|k| *k == kind).unwrap_or(3) as f64;
            // (None while a tool of the editor's is in hand.)
            let hand = self.te.tool_in_hand();
            let selected = match self.ui.step {
                Step::Home => self.chosen.or(self.play).map(|h| h.slot),
                _ => focus,
            };
            // (The step's own tags, and the hovered and chosen lots' if they have one of their own.)
            let hover = self.stage.hover;
            let mut shown: Vec<&Label> = self.labels.iter().collect();
            for plot in [selected, hover].into_iter().flatten() {
                if !shown.iter().any(|l| l.plot == plot)
                    && let Some(l) = self.lot_labels.get(&plot)
                {
                    shown.push(l);
                }
            }
            let labels: Vec<(usize, f64, bool, &str, &str)> = shown
                .iter()
                .filter(|_| !hand)
                .map(|l| {
                    let (title, sub) = (l.title.as_str(), l.sub.as_str());
                    (l.plot, order(l.kind), l.kind == "home", title, sub)
                })
                .collect();
            let blocks: Vec<[f64; 4]> = self
                .ui
                .blocks
                .iter()
                .map(|b| b.map(|v| f64::from(v) * s))
                .collect();
            // (Measured in interface px; the scene lays out in CSS px times `k`.)
            let mut measure = |title: &str, sub: &str| {
                client_ui::screens::setup::tag_size(text, title, sub).map(|v| f64::from(v) * s)
            };
            self.stage
                .tags(&labels, selected, &blocks, k, &mut measure)
                .into_iter()
                .filter_map(|(plot, at, edge)| {
                    let l = shown.iter().find(|l| l.plot == plot)?;
                    Some(client_ui::screens::setup::StageTag {
                        plot,
                        title: l.title.clone(),
                        sub: l.sub.clone(),
                        kind: l.kind,
                        at: [(at[0] / s) as f32, (at[1] / s) as f32],
                        selected: Some(plot) == selected,
                        hover: Some(plot) == hover,
                        edge,
                    })
                })
                .collect()
        } else {
            Vec::new()
        };
        if tags != self.ui.tags {
            self.ui.tags = tags;
            self.shown += 1;
            more = true;
        }
        if let Some(clicked) = self.stage.clicked.take() {
            match self.ui.step {
                Step::Household => {
                    let offered = |p: usize| {
                        self.offer
                            .iter()
                            .find(|h| h.slot == p)
                            .map(|h| home_key(*h))
                    };
                    self.ui.focus = clicked.and_then(offered);
                }
                // (A home on the lot chosen and the camera in to it; empty ground, or a lot with none: back out.)
                Step::Home => {
                    let was = self.chosen;
                    self.home_close = match clicked {
                        Some(slot) => {
                            self.click_home(slot);
                            self.chosen.or(self.play).is_some_and(|h| h.slot == slot)
                                || self.chosen != was
                        }
                        None => false,
                    };
                }
                Step::Town => {
                    self.te.glide = None;
                    self.editor_clicked(clicked);
                }
                _ => {}
            }
            self.fill();
            more = true;
        }
        more
    }
}
