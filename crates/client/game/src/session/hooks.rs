//! What the bench and debug hooks read of a session, as the JSON the TS hooks answer (`session.ts:2456`
//! `window.__osw`, `__world`, `__gameStats`; `render-plan/hooks.md`). Putting them on the page is the app's (D-02).

use super::Session;
use client_base::protocol_town::{LotsAndFlats, flat_of};
use client_logic::place::{Lots, plot_info};
use serde_json::{Value, json};

impl Session {
    /// The session's cost rules, each with its count (`__gameStats().session`).
    pub fn stats(&self) -> Value {
        let c = &self.counts;
        json!({
            "revealed": self.revealed,
            // A timer of the session's is running: it asks for frames (false: none of the frames are its).
            "timers": self.timers(),
            "storeyFollows": c.storey_follows,
            "storeyUnseen": c.storey_unseen,
            "townStreams": c.town_streams,
            "catalogAheads": c.catalog_aheads,
            "catalogWaits": c.catalog_waits,
            "uiResyncs": c.ui_resyncs,
            "heldFrames": c.held_frames,
            "heldChanges": c.held_changes,
            "flatsAsks": c.flats_asks,
            "mapDots": c.map_dots,
            "hudWakes": c.hud_wakes,
            "uiUpdates": c.ui_updates,
            "uiUnchanged": c.ui_unchanged,
            "worlds": c.worlds,
            "generations": {
                "clock": self.game.clock.generation(),
                "people": self.game.people.generation(),
                "place": self.game.place.generation(),
                "live": self.game.live.generation(),
                "build": self.game.build.generation(),
                "toasts": self.game.toasts.generation(),
            },
        })
    }

    /// `__world()`: what the tools read of the world's structure (the things, each lamp's `off` with it, the lots,
    /// the households, who lives in town).
    pub fn world_json(&self) -> Value {
        let Some(w) = &self.world else {
            return Value::Null;
        };
        let objects: Vec<Value> = w
            .objects
            .iter()
            .map(|o| {
                let mut v = serde_json::to_value(&**o).unwrap_or(Value::Null);
                if self
                    .content
                    .object(&o.def)
                    .is_some_and(|d| d.light.is_some())
                {
                    v["off"] = json!(self.lamps_off.contains(&(o.id as i64)));
                }
                v
            })
            .collect();
        json!({
            "width": w.width, "depth": w.depth, "storeys": w.storeys, "storeyDepth": w.storey_depth,
            "basement": w.basement, "objects": objects,
            "plots": &*w.plots, "households": &*w.households, "flats": w.flats.as_deref(),
            "sims": w.sims.iter().map(|s| json!({ "id": s.id, "name": s.name, "household": s.household,
                "gender": s.gender, "stage": s.stage })).collect::<Vec<_>>(),
        })
    }

    /// `__items()`: the food and dishes about, as last delivered.
    pub fn items_json(&self) -> Value {
        json!(&*self.items)
    }

    /// `__osw.view()`.
    pub fn osw_view(&self) -> Value {
        json!(self.game.place.view_plot)
    }

    /// `__osw.home()`: the player's home as the views have it on its storey, whatever storey is in view.
    pub fn osw_home(&self) -> Value {
        let place = &self.game.place;
        let plot = self.game.people.home_plot();
        let lots = Lots {
            plots: &place.plots,
            flats: Some(&place.flats),
        };
        let Some(home) = plot_info(&lots, plot) else {
            return Value::Null;
        };
        let both = LotsAndFlats {
            plots: &place.plots,
            flats: Some(&place.flats),
        };
        let storey = plot
            .and_then(|p| flat_of(&both, p))
            .map_or(0.0, |f| f.storey);
        let mut out = serde_json::to_value(&home).unwrap_or(Value::Null);
        out["storey"] = json!(storey);
        out
    }

    /// `__osw.structure()`.
    pub fn osw_structure(&self) -> Value {
        let w = self.world.as_ref();
        let name = |v: &dyn std::fmt::Debug| format!("{v:?}").to_lowercase();
        let fences: Vec<String> = w
            .and_then(|w| w.fences.as_ref())
            .map(|f| {
                f.iter()
                    .map(|f| {
                        format!(
                            "{}:{}:{}:{}:{}",
                            name(&f.kind),
                            name(&f.axis),
                            f.x,
                            f.z,
                            f.style.unwrap_or(0.0)
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
        let openings: Vec<Value> = w
            .map(|w| w.openings.iter().map(|o| json!(o.kind)).collect())
            .unwrap_or_default();
        let diagonals: Vec<String> = w
            .and_then(|w| w.diagonals.as_ref())
            .map(|d| {
                d.iter()
                    .map(|d| format!("{}:{}:{}:{}", name(&d.axis), d.x, d.z, name(&d.kind)))
                    .collect()
            })
            .unwrap_or_default();
        json!({
            "fences": fences,
            "walls": w.map_or(0, |w| w.walls.len()),
            "openings": openings,
            "diagonals": diagonals,
            "funds": self.game.people.funds,
        })
    }

    /// `__osw.plan(id)`.
    pub fn osw_plan(&self, id: f64) -> Value {
        json!(self.game.people.sim(id).and_then(|s| s.plan.as_ref()))
    }

    /// `__osw.objects()`.
    pub fn osw_objects(&self) -> Value {
        self.game
            .place
            .objects
            .iter()
            .map(|o| {
                json!({ "id": o.id, "def": o.def, "x": o.x, "z": o.z, "rot": o.rot,
                    "turn": o.turn.unwrap_or(0.0), "offset": o.offset.unwrap_or([0.0, 0.0]) })
            })
            .collect()
    }

    /// `__osw.steps()`.
    pub fn osw_steps(&self) -> Value {
        json!({ "undo": self.game.build.undo_steps, "redo": self.game.build.redo_steps })
    }

    /// `__osw.watch()`.
    pub fn osw_watch(&self) -> Value {
        json!({ "mode": self.game.live.mode.name(), "watching": self.game.live.watching })
    }

    /// `__osw.openings()`, `wallLooks()`, `floors()`.
    pub fn osw_openings(&self) -> Value {
        json!(self.world.as_ref().map(|w| &*w.openings))
    }

    pub fn osw_wall_looks(&self) -> Value {
        let walls = self.world.as_ref().map(|w| {
            w.walls
                .iter()
                .filter(|w| w.faces.is_some() || w.form.is_some())
                .collect::<Vec<_>>()
        });
        json!(walls.unwrap_or_default())
    }

    pub fn osw_floors(&self) -> Value {
        json!(
            self.world
                .as_ref()
                .and_then(|w| w.floors.as_deref())
                .unwrap_or(&Vec::new())
        )
    }

    /// `__osw.build()`.
    pub fn osw_build(&self) -> Value {
        let b = &self.game.build;
        let look = &b.build_look;
        let placing = b.placing.as_ref().map(|p| {
            let mut v =
                json!({ "def": p.def, "rot": p.rot, "turn": p.turn, "objectId": p.object_id });
            if let Some(size) = p.size {
                v["size"] = json!(size);
            }
            if let Some(tall) = p.tall {
                v["tall"] = json!(tall);
            }
            if let Some(colors) = &p.colors {
                v["colors"] = json!(colors);
            }
            v
        });
        json!({
            "mode": self.game.live.mode.name(),
            "tab": b.build_tab.name(),
            "tool": b.build_tool.name(),
            "look": { "cover": look.cover, "floor": look.floor, "form": look.form, "door": look.door,
                "window": look.window, "fence": look.fence, "stair": look.stair },
            "placing": placing,
            "eyedropper": b.eyedropper,
            "hint": b.pick_hint,
        })
    }

    /// `__osw.sims()`: `snap`, the newest snapshot with its layout (positions to one decimal, as the TS's
    /// `toFixed(1)`).
    pub fn osw_sims(&self, seen: &dyn super::Seen) -> Value {
        let snap = seen.snapshot();
        self.game
            .people
            .sims
            .iter()
            .map(|s| {
                let pos = snap.map(|(snap, l)| {
                    let o = (l.header_len + s.id * l.sim_stride) as usize;
                    let at = |i: f64| f64::from(snap.get(o + i as usize).copied().unwrap_or(0.0));
                    [
                        client_base::js::to_fixed(at(l.sim.x), 1),
                        client_base::js::to_fixed(at(l.sim.z), 1),
                    ]
                });
                json!({ "id": s.id, "name": s.name, "plot": s.plot, "pos": pos, "away": s.away_until,
                    "visiting": s.visiting, "job": s.job.as_ref().map(|j| &j.title),
                    "doing": s.actions.first().map(|a| &a.label) })
            })
            .collect()
    }

    /// The game's state as the golden traces compare it (`tools/bench/session-trace.mjs` reads the same fields off
    /// the TS client's `game` store).
    pub fn trace(&self) -> Value {
        let g = &self.game;
        let menu = g.live.menu.as_ref().map(|m| {
            let items: Vec<Value> = m
                .items
                .iter()
                .map(|i| {
                    let mut v = json!({ "label": i.label, "index": i.index });
                    if i.disabled {
                        v["disabled"] = json!(true);
                    }
                    if let Some(cost) = i.cost {
                        v["cost"] = json!(cost);
                    }
                    v
                })
                .collect();
            let mut v = json!({ "objectId": m.object_id, "title": m.title, "items": items });
            if let Some(g) = m.ground {
                v["ground"] = json!({ "x": g.x, "z": g.z, "sim": g.sim });
            }
            v
        });
        let chosen = self.town_hud.chosen.as_ref().map(|c| {
            use crate::state::ChosenKind::*;
            let (kind, plot) = match c.kind {
                Person { plot, .. } => ("person", plot),
                Place { plot, .. } => ("place", plot),
                Flats { plot } => ("flats", Some(plot)),
                Home { plot } => ("home", Some(plot)),
            };
            json!({ "kind": kind, "plot": plot, "title": c.title })
        });
        json!({
            "chosen": chosen,
            "mode": g.live.mode.name(),
            "buildTab": g.build.build_tab.name(),
            "buildTool": g.build.build_tool.name(),
            "wallMode": format!("{:?}", g.place.wall_mode).to_lowercase(),
            "speed": g.clock.speed,
            "selected": g.people.selected,
            "inspected": g.people.inspected,
            "follow": g.people.follow,
            "storey": g.place.storey,
            "viewPlot": g.place.view_plot,
            "lookInside": g.place.look_inside,
            "pauseMenu": g.live.pause_menu,
            "townOpen": g.live.town_open,
            "journalOpen": g.live.journal_open,
            "plannerOpen": g.live.planner_open,
            "plannerFor": g.live.planner_for.map_or(json!("household"), |id| json!(id)),
            "perfOpen": g.debug.perf_open,
            "eyedropper": g.build.eyedropper,
            "placing": g.build.placing.as_ref().map(|p| json!({ "def": p.def, "rot": p.rot, "turn": p.turn, "objectId": p.object_id })),
            "buySelection": g.build.buy_selection,
            "undoSteps": g.build.undo_steps,
            "redoSteps": g.build.redo_steps,
            "menu": menu,
            "socialMenu": g.live.social_menu.as_ref().map(|m| json!({ "actor": m.actor, "target": m.target })),
            "watching": g.live.watching,
        })
    }
}
