//! Step 4's household creator: its panel filled from the creator's view, and its stage frame.

use super::*;

impl NewGame {
    /// Creation as the screen shows it, and the household made there as step 4's own card shows it.
    pub(super) fn fill_creator(&mut self) {
        let Some(data) = &self.data else { return };
        let (content, palettes) = (&data.0.content, &data.0.palettes);
        let faces = &mut self.faces;
        let mut face_of = |m: &client_base::household_types::SimDraft| {
            let appearance =
                client_worldgen::household::look_at_age(content, palettes, &m.appearance, m.age);
            faces.uv(client_render::preview::portraits::Look {
                gender: m.gender.clone(),
                appearance,
                id: None,
            })
        };
        self.ui.own = self.own.as_ref().map(|h| Offer {
            key: "own".into(),
            name: h.name.clone(),
            members: h
                .members
                .iter()
                .map(|m| Member {
                    name: m.name.clone(),
                    who: format!("{}, {}", m.name, m.age),
                    face: face_of(m),
                    ..Member::default()
                })
                .collect(),
            ..Offer::default()
        });
        let Some(c) = &self.creation else {
            self.ui.creator = None;
            return;
        };
        let sim = c.sim();
        let wardrobe = self.faces.wardrobe(&sim.gender);
        let (bottoms, shoes) = (
            self.faces.palette("palette.bottoms"),
            self.faces.palette("palette.shoes"),
        );
        let view = c.view(
            content,
            palettes,
            wardrobe.as_ref(),
            [&bottoms, &shoes],
            &content.economy.currency,
        );
        let mut face_of = |m: &client_base::household_types::SimDraft| {
            let appearance =
                client_worldgen::household::look_at_age(content, palettes, &m.appearance, m.age);
            self.faces.uv(client_render::preview::portraits::Look {
                gender: m.gender.clone(),
                appearance,
                id: None,
            })
        };
        let faces = c.household.members.iter().map(&mut face_of).collect();
        let (hearing, state, progress, error) = super::super::lot_view::saying();
        let name = sim.name.trim();
        let voices_on = self.voices_on;
        let kept = self.ui.creator.take().unwrap_or_default();
        self.ui.creator = Some(Creator {
            hear: if hearing {
                if state == "ready" {
                    "One moment…".into()
                } else {
                    "Loading the voice…".into()
                }
            } else {
                format!("Hear {}", if name.is_empty() { "it" } else { name })
            },
            hearing,
            voice_note: client_logic::creator::voice_note(
                state,
                progress,
                &error,
                voices_on,
                super::super::lot_view::voice_download_mb(),
                view.grown_voice,
            ),
            view,
            faces,
            staged: self.creator_made > 0,
            face_framed: self.creator.zoom_target() >= 0.5,
            ..kept
        });
    }

    /// Creation's stage before the frame: the member edited on row 0 of the faces' studio, the drag across the stage
    /// turning them, framed for the box the screen laid out (interface px times `scale`, `ratio` device px each).
    /// Whether another frame is wanted.
    pub fn creator_frame(
        &mut self,
        now: f64,
        renderer: &mut Renderer,
        scale: f64,
        ratio: f64,
    ) -> bool {
        let Some(c) = &self.creation else {
            self.faces.keep = false;
            return false;
        };
        self.faces.keep = true;
        let Some(data) = &self.data else { return false };
        let sim = c.sim();
        let appearance = client_worldgen::household::look_at_age(
            &data.0.content,
            &data.0.palettes,
            &sim.appearance,
            sim.age,
        );
        let look = client_render::preview::portraits::Look {
            gender: sim.gender.clone(),
            appearance,
            id: None,
        };
        let key = client_render::preview::portraits::look_key(&look, self.faces.shading);
        let ui = self.ui.creator.as_ref();
        let (rect, drag, double) = (
            ui.and_then(|u| u.stage),
            ui.and_then(|u| u.drag),
            ui.is_some_and(|u| u.double),
        );
        let Some(studio) = self.faces.studio() else {
            return true;
        };
        use client_render::preview::portraits::{Row, Stand};
        if key != self.creator_look {
            self.creator_look = key;
            studio.set_rows(vec![(
                CreatorStage::ROW,
                Some(Row {
                    close_up: true,
                    ..Row::standing(look, 0.0)
                }),
            )]);
            self.creator.touch();
        }
        let stage = &mut self.creator;
        // (The screen's drag, as the stage's pointer: down, moves, up.)
        match (self.creator_drag, drag) {
            (None, Some(d)) => {
                stage.pointer_down(1, 0.0, now);
                stage.pointer_move(1, f64::from(d[0]), now);
            }
            (Some(_), Some(d)) => stage.pointer_move(1, f64::from(d[0]), now),
            (Some(_), None) => stage.pointer_up(1, now),
            (None, None) => {}
        }
        self.creator_drag = drag;
        if double {
            stage.double();
        }
        if let Some([_, _, w, h]) = rect {
            stage.resize(f64::from(w) * scale, f64::from(h) * scale, ratio);
        }
        // (The member built on the row and posed once: drawn again, framed for their height.)
        let built = studio.head_top(CreatorStage::ROW).is_some();
        if built != self.creator_built {
            self.creator_built = built;
            stage.touch();
        }
        let (yaw, draws) = stage.direct(now, studio.head_top(CreatorStage::ROW));
        studio.viewer = Some(stage.viewer());
        if let Some(Some(r)) = studio.rows.get_mut(CreatorStage::ROW) {
            r.yaw = yaw;
        }
        // (Posed while the row is built, so it stands there; drawn only once it does.)
        if !built {
            self.creator_draws = true;
            return true;
        }
        if draws && rect.is_some() {
            let made = stage.picture.as_ref().map(|p| p.texture.size());
            client_render::preview::stage::Target::sized(
                &mut stage.picture,
                &renderer.gpu,
                stage.size,
            );
            if stage.picture.as_ref().map(|p| p.texture.size()) != made {
                self.creator_made += 1;
                self.fill();
            }
            self.creator_draws = true;
            renderer.gate.interface_changed();
        }
        // (The stage's hint fading: the screens built again each frame until it is gone.)
        let hint = self
            .ui
            .creator
            .as_ref()
            .and_then(|c| c.shown_at)
            .is_some_and(|at| now - at < 5100.0);
        if hint {
            self.shown += 1;
        }
        draws || hint
    }

    /// The stage's picture (the painter's `CREATOR_IMAGE`), once made.
    pub fn creator_view(&self) -> Option<&client_render::device::wgpu::TextureView> {
        self.creator.picture.as_ref().map(|p| &p.view)
    }
}
