//! Build and Buy mode in the lot view: the pointer picks (the hover
//! tile follows the floor under it, the thing under it is said in a bench build's title), and `?build=<scene>` shows
//! one of Build mode's pictures, set by the same setter calls as the panels (the
//! page's title carries them), so it draws the same preview at the same pose each time.
//!
//! Scenes: `grid` (the tile grid, the hover tile), `walls` (a garden wall's run built for real), `door` (a door
//! into a wall of the house: the run raised, the wall hole), `invalid` (walls and a window that cannot go, a removal),
//! `paint` / `floor` (the automatic look's films), `paint-cover` / `floor-cover` (a covering laid for real),
//! `rooms` (the room overlay), `garage`, `porch`, `ghost` / `ghost-red` (a thing in hand where it fits and where
//! it cannot go), `handles`, `cursor` (the land brush), `fx` (a placed thing's ring, sparkles and pop), `marker`.

use super::house;
use client_base::assets_types::MaterialEntry;
use client_base::lens::WALL_HEIGHT;
use client_base::protocol_build::Axis;
use client_base::render_types::{
    BuildEffect, BuildEffectKind, EdgeAxis, EdgeKind, EdgePreview, GaragePreview, GhostFront,
    LandCursor, LandCursorTone, PaintPreviewFace, PlacementGhost, PorchPreview, ResizeHandle,
    RoomOverlayTile, ViewRect, WallMode,
};
use client_base::storeys::{storey_of_row, storey_row};
use client_game::bridge::World;
use client_render::assets::model;
use client_render::contents::{PatchedScene, PlotView};
use client_render::device::Gpu;
use client_render::gpu::instances::flags;
use client_render::interact::fx::PopTarget;
use client_render::interact::pick::{Ground, PickBox, Storeys};
use client_render::interact::{Interact, Overlay, previews};
use client_render::lot::{Added, Camera, Kind, Lot, Part, Scene, Surface};
use client_render::pipelines::{Layouts, Set};
use client_scene::environment::{Lighting, lighting_at};
use client_scene::geometry::Geo;
use client_scene::house::{
    HouseLooks, HousePart, HousePlanner, HouseSurface, Standing, StoreyBuild, materials,
};
use client_scene::look::LOOK;
use client_scene::model_entry::ModelEntryX;
use client_web::events::{Input, PointerKind};
use serde_json::{Value, json};
use std::rc::Rc;

/// A thing on the plot as the lot placed it: its body and moving-part placements, its model templates (still
/// body first, then moving parts), its box.
#[derive(Clone)]
pub struct Thing {
    pub id: f64,
    pub model: String,
    pub placements: Vec<usize>,
    pub templates: Vec<usize>,
    pub rect: [f64; 4],
    /// Its storey (and whether it is a flight of stairs down, shown from the ground up too: `contents::shown`), that
    /// storey's floor, its bottom above it (a wall's or the ceiling's things) and its top.
    pub storey: f64,
    pub down: bool,
    pub y0: f64,
    pub bottom: f64,
    pub height: f64,
    pub matrix: [f64; 16],
}

/// A material entry by key (the manifests').
pub type Materials = Box<dyn Fn(&str) -> Option<MaterialEntry>>;

/// What the lot was made of, kept for Build mode: the world, the plot, the looks, the materials, the scene.
pub struct Made {
    /// The manifests (and the model files read so far, which a thing in hand's file joins) and the frame asked for
    /// when it comes.
    pub files: (Rc<super::Assets>, Rc<dyn Fn()>),
    pub world: Rc<World>,
    pub plot: [f64; 4],
    /// The plot's view as built: its storeys' rows and the storey in view.
    pub view: PlotView,
    pub looks: HouseLooks,
    pub material: Materials,
    pub layers: bool,
    pub scene: Scene,
    pub things: Vec<Thing>,
    /// The selection marker's star (`model.marker`'s template), if its file came.
    pub star: Option<usize>,
}

impl Made {
    /// The plot on the storey in view's rows.
    fn storey_rect(&self) -> ViewRect {
        let [x, z, w, d] = self.plot;
        let z = z + storey_row(&self.view.layout, self.view.storey);
        ViewRect { x, z, w, d }
    }
}

#[derive(Default)]
pub struct BuildMode {
    pub interact: Interact,
    /// The land under the Land tab's cursor (its heights as drawn; None: flat at 0).
    pub cursor_ground: Option<Box<dyn Fn(f64, f64) -> f64>>,
    /// The thing hidden where it stood (in hand, or moved until the world that moves it), and fallback instances
    /// when `Contents` is absent.
    held_id: Option<f64>,
    held_fallback: Vec<u32>,
    overlay: Option<Overlay>,
    scene_name: Option<String>,
    made: Option<Made>,
    /// What was added to the lot for real (built previews, laid coverings), and the thing in hand.
    built: Vec<Added>,
    ghost: Option<Added>,
    boxes: Vec<PickBox>,
    /// The canvas in CSS pixels (pointers are in these).
    css: (f64, f64),
    /// The setter calls that set the same picture (`[method, ...args]`), for the bench's report.
    pub calls: Vec<Value>,
    /// The thing under the pointer (bench builds say it).
    pub picked: Option<f64>,
    /// New game's town editor's ghosts over the stage's town, added to the overlays' veil.
    pub stage_ghosts: Option<client_render::interact::mesh::Mesh>,
    /// New game's stage's lots lit while they fade, added to the overlays' veil too; those lit steadily, in the
    /// overlay's list of their own, and whether it is to be written.
    pub stage_lit: Option<client_render::interact::mesh::Mesh>,
    stage_lit_steady: Option<client_render::interact::mesh::Mesh>,
    steady_due: bool,
    /// The thing in hand as last shown, the model files asked for in play, and whether one came since.
    last_ghost: Option<PlacementGhost>,
    asked: std::collections::HashSet<String>,
    file_came: Rc<std::cell::Cell<bool>>,
    /// The things placed whose pop waits for the lot that has them (the simulation's effect comes first).
    pops_due: Vec<f64>,
}

fn rect(plot: [f64; 4]) -> ViewRect {
    let [x, z, w, d] = plot;
    ViewRect { x, z, w, d }
}

impl BuildMode {
    /// The things' boxes and the canvas in CSS pixels, for the session's picks.
    pub fn boxes(&self) -> &[PickBox] {
        &self.boxes
    }

    pub fn css(&self) -> (f64, f64) {
        self.css
    }

    /// The world the lot was made of.
    pub fn world(&self) -> Option<Rc<World>> {
        self.made.as_ref().map(|m| m.world.clone())
    }

    /// The storey in view (`setStorey`): the things of the storeys not shown are not picked, and the storey layer (the previews, the
    /// grid, the hover tile, the thing in hand) is on it.
    pub fn set_view(&mut self, view: PlotView) {
        let Some(m) = &mut self.made else { return };
        for (b, t) in self.boxes.iter_mut().zip(&m.things) {
            b.hidden = !client_render::contents::shown(t.storey, t.down, view.storey);
        }
        let row = storey_row(&view.layout, view.storey);
        (self.interact.shift, self.interact.lift) = (row, view.storey * WALL_HEIGHT);
        m.view = view;
        self.interact.changed = true;
    }

    /// A staged picture is asked for (`?build=`): its lot is the ground storey's (`setStorey 0`).
    pub fn staged(&self) -> bool {
        self.scene_name.is_some()
    }

    pub fn new(url: &str) -> BuildMode {
        BuildMode {
            scene_name: super::param(url, "build").map(String::from),
            ..Default::default()
        }
    }

    /// New game's stage's lots lit steadily, written at the next frame.
    pub fn set_stage_lit_steady(&mut self, mesh: Option<client_render::interact::mesh::Mesh>) {
        self.stage_lit_steady = mesh;
        self.steady_due = true;
    }

    /// The lot is made: the overlays' pipelines and the scene asked for.
    pub fn made(&mut self, gpu: &Gpu, layouts: &Layouts, set: &Set, lot: &mut Lot, made: Made) {
        // (A lot built again: what was added to the last one went with it, and nothing of it is hidden.)
        self.built.clear();
        self.ghost = None;
        self.held_id = None;
        self.held_fallback.clear();
        self.interact.ghost_parts.clear();
        self.interact.set_ghost(None);
        self.overlay = Overlay::new(gpu, layouts, set, lot.frame_buffer());
        self.steady_due = true;
        if self.overlay.is_none() {
            web_sys::console::warn_1(&"[client] the overlays' pipelines are not in the set".into());
        }
        let view = made.view.clone();
        self.interact.star = made
            .star
            .and_then(|t| made.scene.templates.get(t).cloned())
            .unwrap_or_default();
        self.sync_things(lot, &made.things);
        self.made = Some(made);
        self.set_view(view);
        if let Some(name) = self.scene_name.clone() {
            self.stage(&name, gpu, lot);
        }
        self.interact.changed = true;
    }

    fn sync_things(&mut self, lot: &Lot, things: &[Thing]) {
        self.boxes = things
            .iter()
            .map(|t| PickBox {
                id: t.id,
                min_x: t.rect[0],
                min_z: t.rect[1],
                max_x: t.rect[0] + t.rect[2],
                max_z: t.rect[1] + t.rect[3],
                y0: t.y0,
                bottom: t.bottom,
                height: t.height,
                hidden: false,
            })
            .collect();
        // (The pops of the last lot's buffers end; the things placed since spring up in this one.)
        self.interact.fx.core.clear_pops();
        for id in std::mem::take(&mut self.pops_due) {
            if let Some(t) = things.iter().find(|t| t.id == id) {
                self.interact.fx.core.pop(PopTarget {
                    matrix: t.matrix.map(|v| v as f32),
                    instances: thing_instances(lot, t),
                });
            }
        }
    }

    /// Scene snapshot currently built on the lot (`Contents::patch_objects` aligns new slots and templates with it).
    pub fn made_scene(&self) -> Option<&Scene> {
        self.made.as_ref().map(|m| &m.scene)
    }

    /// Updates `made.world`, `made.things`, picking boxes, and pop animations after objects were patched in-place.
    pub fn patch_things(
        &mut self,
        lot: &mut Lot,
        world: Rc<World>,
        things: Vec<Thing>,
        added: PatchedScene,
    ) {
        self.held_fallback.clear();
        if let Some(made) = &mut self.made {
            made.scene.surfaces.extend(added.surfaces);
            made.scene.templates.extend(added.templates);
            made.world = world;
            made.things = things;
        }
        let boxes_things = self
            .made
            .as_ref()
            .map_or(&[][..], |m| m.things.as_slice())
            .to_vec();
        self.sync_things(lot, &boxes_things);
        self.interact.changed = true;
        lot.touch();
    }

    pub fn event(&mut self, event: &Input, camera: &client_scene::camera::GameCamera) {
        match event {
            Input::Resize { width, height, .. } => self.css = (*width, *height),
            Input::Pointer {
                kind: PointerKind::Move,
                x,
                y,
                ..
            } if self.css.0 > 0.0 && self.scene_name.is_none() => {
                // The pointer picks: the hover tile over the floor under it, the thing under it.
                let (o, d) = camera.ray(*x, *y, self.css.0, self.css.1);
                let storeys: &dyn Storeys = match &self.made {
                    Some(m) => &m.view,
                    None => &Ground,
                };
                let r = self.interact.picker.pick(o, d, storeys, &self.boxes, &[]);
                // (The floor's point is in the storey's lot rows.)
                let shift = self.interact.shift;
                let inside = |g: &client_base::render_types::GroundPoint| {
                    self.made.as_ref().is_some_and(|m| {
                        let [px, pz, w, dd] = m.plot;
                        g.x >= px && g.x < px + w && g.z - shift >= pz && g.z - shift < pz + dd
                    })
                };
                let hover = r
                    .ground
                    .as_ref()
                    .filter(|g| inside(g))
                    .map(|g| [g.x.floor(), g.z.floor()]);
                if hover != self.interact.hover || r.object_id != self.picked {
                    self.interact.hover = hover;
                    self.picked = r.object_id;
                    self.interact.changed = true;
                }
            }
            _ => {}
        }
    }

    /// The frame: the overlays move and are written again when something changed or moves; the lot's copies follow
    /// (the thing in hand, pops). Whether frames must keep coming.
    pub fn frame(
        &mut self,
        gpu: &Gpu,
        lot: &mut Lot,
        camera: &Camera,
        minute: f64,
        dt: f64,
        now: f64,
    ) -> bool {
        if self.file_came.take()
            && let Some(g) = self.last_ghost.clone()
        {
            // (A thing in hand's file came: its model in place of the box.)
            if let Some(old) = self.ghost.take() {
                lot.remove(old);
            }
            let templates = (self.made.as_ref())
                .and_then(|m| m.things.iter().find(|t| t.model == g.model))
                .map(|t| t.templates.clone());
            self.set_ghost_of(gpu, lot, &g, templates.as_deref());
            self.interact.changed = true;
        }
        let Some(overlay) = &mut self.overlay else {
            return false;
        };
        if std::mem::take(&mut self.steady_due) {
            overlay.upload_still(gpu, self.stage_lit_steady.as_ref());
            lot.touch();
        }
        let animating = self.interact.animating();
        if !animating && !self.interact.changed {
            return false;
        }
        // (`?build=fx` holds its effect where it was staged, for its picture.)
        self.interact
            .frame(if self.scene_name.as_deref() == Some("fx") {
                0.0
            } else {
                dt
            });
        for (ids, m) in self.interact.fx.core.host.written.drain(..) {
            lot.set_matrix(&ids, &m);
        }
        if let Some(g) = &self.ghost {
            let shown = self.interact.ghost.shown && self.interact.ghost.valid;
            lot.set_hidden(&g.instances, !shown);
            lot.set_matrix(&g.instances, &self.interact.ghost.matrix.map(|x| x as f32));
        }
        let mut lit = Lighting::default();
        lighting_at(minute, &LOOK, &mut lit);
        let mut lists = self
            .interact
            .meshes(camera.eye, camera.target, &lit, now, &|x, z| {
                self.cursor_ground.as_ref().map_or(0.0, |f| f(x, z))
            });
        for g in [&self.stage_lit, &self.stage_ghosts].into_iter().flatten() {
            let base = lists[1].vertices.len() as u32;
            lists[1].vertices.extend_from_slice(&g.vertices);
            lists[1].indices.extend(g.indices.iter().map(|i| i + base));
        }
        overlay.upload(gpu, &lists);
        lot.touch();
        animating
    }

    pub fn draw(&self, pass: &mut client_render::device::wgpu::RenderPass) -> u32 {
        self.overlay.as_ref().map_or(0, |o| o.draw(pass))
    }

    /// The lot's part of `p` (a house part) in the lot's material slots, turned shut about a door's pivot; None
    /// where its material has no slot in the lot (only slots made with the lot can be drawn).
    fn part(&self, p: &HousePart, turn: Option<([f64; 2], f64)>) -> Option<Part> {
        let m = self.made.as_ref()?;
        if p.geo.empty() || p.roof || p.shadow_only {
            return None;
        }
        let (key, kind) = match &p.surface {
            HouseSurface::Surface { key, .. } => (Some(key.as_str()), Kind::Opaque),
            HouseSurface::Glass { .. } | HouseSurface::NeighbourGlass { .. } => {
                (Some(materials::CLEAR_GLASS), Kind::Glass)
            }
            HouseSurface::ContactShadow => (None, Kind::Glass),
        };
        let entry = key.and_then(|k| (m.material)(k));
        let surface = entry
            .as_ref()
            .map_or(Surface::plain(1.0, 0.0), |e| Surface::of(e, m.layers));
        let slot = m.scene.surfaces.iter().position(|s| *s == surface)? as u16;
        let tint = [
            1.0,
            1.0,
            1.0,
            entry.as_ref().map_or(1.0, |e| e.alpha.unwrap_or(1.0)),
        ];
        Some(Part {
            kind,
            vertices: house::vertices(&p.geo, slot, tint, turn),
            indices: p.geo.idx().to_vec(),
            cuts: Vec::new(),
        })
    }

    /// `parts` (the storey in view's, in its own rows) added to the lot for real (a preview: casts nothing).
    fn add(&mut self, gpu: &Gpu, lot: &mut Lot, parts: Vec<Part>) {
        let (y, z) = (self.interact.lift as f32, -self.interact.shift as f32);
        let at = [
            1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, y, z, 1.0,
        ];
        if let Some(a) = lot.add(gpu, &parts, &at, flags::SHOWN) {
            self.built.push(a);
        }
    }

    /// The wall tools' edges (`setEdgePreview`): where they can go, built for real with the wall hole; else films.
    fn edges(&mut self, gpu: &Gpu, lot: &mut Lot, edges: Vec<EdgePreview>, valid: bool) {
        let Some(m) = &self.made else { return };
        let mut built = false;
        if valid
            && let Some((next, standing)) =
                previews::edge_world(&house::structure(&m.world), &edges, WallMode::Cutaway)
        {
            let world = house::structure(&m.world);
            let mut planner = HousePlanner::new();
            planner.set_looks(m.looks.clone());
            let diagonals = world.diagonals.clone().unwrap_or_default();
            let plan = planner.build(
                &next,
                Some(&m.storey_rect()),
                &StoreyBuild {
                    upper: m.view.storey != 0.0,
                    basement: m.view.storey < 0.0,
                    preview: true,
                    standing: Some(Standing {
                        walls: &world.walls,
                        openings: &world.openings,
                        diagonals: &diagonals,
                    }),
                    ..Default::default()
                },
            );
            if let Some(plan) = plan {
                let mut parts: Vec<Part> = plan
                    .parts
                    .iter()
                    .filter_map(|p| self.part(p, None))
                    .collect();
                for d in &plan.doors {
                    parts.extend(
                        d.parts
                            .iter()
                            .filter_map(|p| self.part(p, Some((d.pivot, d.close)))),
                    );
                }
                let (storey, shift) = (m.view.storey, self.interact.shift);
                self.add(gpu, lot, parts);
                lot.set_hole(previews::wall_hole_for(&standing, storey, shift));
                built = true;
            }
        }
        if self.scene_name.is_some() {
            self.calls.push(json!([
                "setEdgePreview",
                edges.iter().map(edge_json).collect::<Vec<_>>(),
                valid
            ]));
        }
        self.interact.edges = edges;
        self.interact.edges_valid = valid;
        self.interact.edges_built = built;
    }

    /// A covering laid for real on the house's surfaces (`keys` of its faces or floors) where its material has a
    /// slot in the lot: the keys it was laid on (none where it cannot; a garden tile not paved yet has no surface).
    fn laid(
        &mut self,
        gpu: &Gpu,
        lot: &mut Lot,
        floors: bool,
        keys: &[String],
        cover: f64,
    ) -> Vec<String> {
        let Some(m) = &self.made else {
            return Vec::new();
        };
        let mut planner = HousePlanner::new();
        planner.set_looks(m.looks.clone());
        let Some(plan) = planner.build(
            &house::structure(&m.world),
            Some(&m.storey_rect()),
            &StoreyBuild {
                upper: m.view.storey != 0.0,
                basement: m.view.storey < 0.0,
                ..Default::default()
            },
        ) else {
            return Vec::new();
        };
        let list = if floors {
            &plan.surfaces.floors
        } else {
            &plan.surfaces.faces
        };
        let (on, geos): (Vec<String>, Vec<&Geo>) = list
            .iter()
            .filter(|(k, _)| keys.contains(k))
            .map(|(k, g)| (k.clone(), g))
            .unzip();
        let laid = if floors {
            planner.floor_preview(&geos, cover)
        } else {
            planner.cover_preview(&geos, cover)
        };
        let Some(part) = laid.and_then(|p| self.part(&p, None)) else {
            return Vec::new();
        };
        self.add(gpu, lot, vec![part]);
        on
    }

    /// One of Build mode's pictures (the module's list).
    fn stage(&mut self, name: &str, gpu: &Gpu, lot: &mut Lot) {
        let Some(m) = &self.made else { return };
        let [px, pz, pw, pd] = m.plot;
        let world = m.world.clone();
        let things = m.things.clone();
        // (A thing to hold, resize or pop: the first that is not the stairs.)
        let thing = things
            .iter()
            .find(|t| !t.model.contains("stair"))
            .or(things.first());
        let width = world.width;
        let outdoors = |x: f64, z: f64| {
            x >= px
                && x < px + pw
                && z >= pz
                && z < pz + pd
                && world
                    .rooms
                    .get((z * width + x) as usize)
                    .is_none_or(|r| *r == 0)
        };
        let wall_at = |x: f64, z: f64| {
            world
                .walls
                .iter()
                .any(|w| w.axis == Axis::H && w.x == x && w.z == z)
        };
        // A garden run: three edges with the garden on both sides and no wall.
        let garden = (pz as i64 + 1..(pz + pd) as i64 - 2)
            .flat_map(|z| (px as i64 + 1..(px + pw) as i64 - 4).map(move |x| (x as f64, z as f64)))
            .find(|&(x, z)| {
                (0..4).all(|k| {
                    outdoors(x + k as f64, z)
                        && outdoors(x + k as f64, z - 1.0)
                        && !wall_at(x + k as f64, z)
                })
            })
            .unwrap_or((px + 1.0, pz + 1.0));
        // The first wall of the house on the plot not a door or a window, facing z (`h`).
        let first = world
            .walls
            .iter()
            .find(|w| {
                w.axis == Axis::H
                    && w.x >= px
                    && w.x < px + pw - 1.0
                    && w.z > pz
                    && w.z < pz + pd
                    && !world
                        .openings
                        .iter()
                        .any(|o| o.edge.axis == Axis::H && o.edge.x == w.x && o.edge.z == w.z)
            })
            .map_or((px + 2.0, pz + 2.0), |w| (w.x, w.z));
        let edge = |axis, x, z, kind| EdgePreview {
            axis,
            x,
            z,
            kind,
            form: None,
            style: None,
            cover: None,
            sill: None,
            head: None,
        };
        let run = |kind| {
            (0..3)
                .map(|k| edge(EdgeAxis::H, garden.0 + k as f64, garden.1, kind))
                .collect::<Vec<_>>()
        };
        self.calls.push(json!(["setStorey", 0]));
        let centre = [(px + pw / 2.0).floor(), (pz + pd / 2.0).floor()];
        match name {
            "grid" => {
                self.interact.grid = Some(rect(m.plot));
                self.interact.hover = Some(centre);
                self.calls
                    .push(json!(["setBuildGrid", { "x": px, "z": pz, "w": pw, "d": pd }]));
                self.calls
                    .push(json!(["setHoverTile", { "x": centre[0], "z": centre[1] }]));
            }
            "walls" => self.edges(gpu, lot, run(EdgeKind::Wall), true),
            "door" => self.edges(
                gpu,
                lot,
                vec![edge(EdgeAxis::H, first.0, first.1, EdgeKind::Door)],
                true,
            ),
            "invalid" => {
                let mut e = run(EdgeKind::Wall);
                e[1].kind = EdgeKind::Window;
                e.push(edge(EdgeAxis::H, first.0, first.1, EdgeKind::Open));
                self.edges(gpu, lot, e, false);
            }
            "paint" | "paint-cover" => {
                let faces: Vec<PaintPreviewFace> = (0..2)
                    .flat_map(|side| {
                        (0..2).map(move |k| PaintPreviewFace {
                            axis: EdgeAxis::H,
                            x: first.0 + k as f64,
                            z: first.1,
                            side,
                            half: false,
                        })
                    })
                    .filter(|f| wall_at(f.x, f.z))
                    .collect();
                let cover = if name == "paint" { 0.0 } else { 1.0 };
                let keys: Vec<String> = faces
                    .iter()
                    .map(|f| format!("h:{}:{}:{}", f.x, f.z, f.side))
                    .collect();
                if cover == 0.0 || self.laid(gpu, lot, false, &keys, cover).is_empty() {
                    let colour = self
                        .made
                        .as_ref()
                        .and_then(|m| {
                            m.looks
                                .coverings
                                .get(cover as usize - 1)
                                .map(|c| c.color.clone())
                        })
                        .filter(|_| cover > 0.0);
                    self.interact.paint =
                        Some((faces.clone(), colour.unwrap_or_else(|| "#FFFFFF".into())));
                }
                let f: Vec<Value> = faces.iter().map(|f| json!({ "axis": "h", "x": f.x, "z": f.z, "side": f.side, "half": false })).collect();
                self.calls.push(json!(["setPaintPreview", f, cover]));
            }
            "floor" | "floor-cover" => {
                let room = (pz as i64..(pz + pd) as i64)
                    .flat_map(|z| (px as i64..(px + pw) as i64).map(move |x| (x as f64, z as f64)))
                    .map(|(x, z)| {
                        world
                            .rooms
                            .get((z * width + x) as usize)
                            .copied()
                            .unwrap_or(0)
                    })
                    .find(|r| *r != 0)
                    .unwrap_or(0);
                let tiles: Vec<[f64; 2]> = (pz as i64..(pz + pd) as i64)
                    .flat_map(|z| (px as i64..(px + pw) as i64).map(move |x| [x as f64, z as f64]))
                    .filter(|[x, z]| world.rooms.get((z * width + x) as usize) == Some(&room))
                    .collect();
                let floor = if name == "floor" { 0.0 } else { 1.0 };
                let keys: Vec<String> = tiles.iter().map(|[x, z]| format!("{x}:{z}")).collect();
                if floor == 0.0 || self.laid(gpu, lot, true, &keys, floor).is_empty() {
                    let colour = self
                        .made
                        .as_ref()
                        .and_then(|m| {
                            m.looks
                                .floors
                                .get(floor as usize - 1)
                                .map(|c| c.color.clone())
                        })
                        .filter(|_| floor > 0.0);
                    self.interact.floor =
                        Some((tiles.clone(), colour.unwrap_or_else(|| "#FFFFFF".into())));
                }
                let t: Vec<Value> = tiles
                    .iter()
                    .map(|[x, z]| json!({ "x": x, "z": z }))
                    .collect();
                self.calls.push(json!(["setFloorPreview", t, floor]));
            }
            "rooms" => {
                const TONES: [[f64; 3]; 4] = [
                    [0.36, 0.8, 0.42],
                    [0.95, 0.77, 0.3],
                    [0.88, 0.36, 0.33],
                    [0.45, 0.6, 0.95],
                ];
                let tiles: Vec<RoomOverlayTile> = (pz as i64..(pz + pd) as i64)
                    .flat_map(|z| (px as i64..(px + pw) as i64).map(move |x| (x as f64, z as f64)))
                    .filter_map(|(x, z)| {
                        let r = *world.rooms.get((z * width + x) as usize)?;
                        (r != 0).then(|| RoomOverlayTile {
                            x,
                            z,
                            rgb: TONES[r as usize % 4],
                        })
                    })
                    .collect();
                let t: Vec<Value> = tiles
                    .iter()
                    .map(|t| json!({ "x": t.x, "z": t.z, "rgb": t.rgb }))
                    .collect();
                self.interact.rooms = tiles;
                self.calls.push(json!(["setRoomOverlay", t]));
            }
            "garage" => {
                let g = GaragePreview {
                    x0: garden.0,
                    z0: garden.1,
                    x1: garden.0 + 3.0,
                    z1: garden.1 + 3.0,
                    rot: 0.0,
                    valid: true,
                    sell: None,
                };
                self.calls.push(json!(["setGaragePreview", { "x0": g.x0, "z0": g.z0, "x1": g.x1, "z1": g.z1, "rot": 0, "valid": true }]));
                self.interact.garage = Some(g);
            }
            "porch" => {
                let b = [garden.0, 0.0, garden.1, garden.0 + 3.0, 0.3, garden.1 + 2.0];
                self.calls
                    .push(json!(["setPorchPreview", { "boxes": [b], "valid": false }]));
                self.interact.porch = Some(PorchPreview {
                    boxes: vec![b],
                    valid: false,
                });
            }
            "ghost" | "ghost-red" => {
                let Some(t) = thing else { return };
                let valid = name == "ghost";
                let g = PlacementGhost {
                    model: t.model.clone(),
                    def: None,
                    colors: None,
                    x: garden.0 + 1.0,
                    z: garden.1,
                    rot: 1.0,
                    turn: None,
                    offset: None,
                    lift: None,
                    w: 1.0,
                    d: 1.0,
                    resize: None,
                    front: Some(GhostFront {
                        x: garden.0 + 2.0,
                        z: garden.1,
                        out: 1.0,
                    }),
                    valid,
                    wall: None,
                };
                let templates = t.templates.clone();
                self.set_ghost(gpu, lot, &g, &templates);
                self.calls.push(json!(["setPlacementGhost", {
                    "model": g.model, "x": g.x, "z": g.z, "rot": g.rot, "w": 1, "d": 1,
                    "front": { "x": garden.0 + 2.0, "z": garden.1, "out": 1 }, "valid": valid }]));
            }
            "handles" => {
                let Some(t) = thing else { return };
                let [x, z, w, d] = t.rect;
                let (cx, cz) = (x + w / 2.0, z + d / 2.0);
                let h = |id: &str, x: f64, y: f64, z: f64, dir: [f64; 3]| ResizeHandle {
                    id: id.into(),
                    x,
                    y,
                    z,
                    dir,
                    wall: None,
                };
                let hs = vec![
                    h("e", x + w + 0.3, 0.05, cz, [1.0, 0.0, 0.0]),
                    h("w", x - 0.3, 0.05, cz, [-1.0, 0.0, 0.0]),
                    h("s", cx, 0.05, z + d + 0.3, [0.0, 0.0, 1.0]),
                    h("n", cx, 0.05, z - 0.3, [0.0, 0.0, -1.0]),
                    h("up", cx, t.height + 0.3, cz, [0.0, 1.0, 0.0]),
                ];
                let j: Vec<Value> = hs
                    .iter()
                    .map(|h| json!({ "id": h.id, "x": h.x, "y": h.y, "z": h.z, "dir": h.dir }))
                    .collect();
                self.calls.push(json!(["setResizeHandles", j, "e"]));
                self.interact.handles = hs;
                self.interact.hot = Some("e".into());
            }
            "cursor" => {
                let c = LandCursor {
                    x: px + pw / 2.0,
                    z: pz + pd / 2.0,
                    radius: 6.0,
                    inner: 3.0,
                    tone: LandCursorTone::Up,
                };
                self.calls.push(json!(["setLandBrush", { "x": c.x, "z": c.z, "radius": 6, "inner": 3, "tone": "up" }]));
                self.interact.cursor = Some(c);
            }
            "fx" => {
                let Some(t) = thing else { return };
                let [x, z, w, d] = t.rect;
                self.interact.fx.core.play(&BuildEffect {
                    kind: BuildEffectKind::Place,
                    x,
                    z,
                    w,
                    d,
                    object_id: Some(t.id),
                    y: None,
                });
                self.interact.fx.core.pop(PopTarget {
                    matrix: t.matrix.map(|v| v as f32),
                    instances: thing_instances(lot, t),
                });
                // (Held a quarter of a second in: the ring spreading, the sparkles up.)
                for _ in 0..15 {
                    self.interact.fx.frame(16.0);
                }
            }
            "marker" => {
                self.interact.marker =
                    Some(([centre[0] + 0.5, WALL_HEIGHT * 0.6, centre[1] + 0.5], 0))
            }
            other => {
                web_sys::console::warn_1(&format!("[client] ?build={other}: no such scene").into())
            }
        }
    }

    /// The thing in hand: its model's templates (still body and moving parts at rest) added hidden for where it
    /// fits, the red copy made of the same parts.
    fn set_ghost(&mut self, gpu: &Gpu, lot: &mut Lot, g: &PlacementGhost, templates: &[usize]) {
        let Some(m) = &self.made else { return };
        let parts: Vec<Part> = templates
            .iter()
            .flat_map(|&t| m.scene.templates.get(t).into_iter().flatten().cloned())
            .collect();
        if self.interact.set_ghost(Some(g)) {
            if let Some(old) = self.ghost.take() {
                lot.remove(old);
            }
            let m = self.interact.ghost.matrix.map(|x| x as f32);
            self.ghost = lot.add(gpu, &parts, &m, flags::SHOWN);
            self.interact.ghost_parts = parts;
        }
    }
}

impl BuildMode {
    /// What the session's Build mode shows (`BuildPreview`): the edges built for real where they can go (the
    /// wall hole with them), the films, the arrows, the grid, the thing in hand. Called when its `rev` moved.
    pub fn show(&mut self, gpu: &Gpu, lot: &mut Lot, p: &client_game::build::BuildPreview) {
        if self.made.is_none() {
            return;
        }
        for a in self.built.drain(..) {
            lot.remove(a);
        }
        lot.set_hole(None);
        (self.interact.edges, self.interact.edges_built) = (Vec::new(), false);
        if !p.edges.is_empty() {
            self.edges(gpu, lot, p.edges.clone(), p.edges_valid);
        }
        let colour = |c: Option<String>| c.unwrap_or_else(|| "#FFFFFF".into());
        // A covering is laid for real where its material has a slot in the lot; else (and the automatic look) a film.
        self.interact.paint = None;
        if let Some((faces, cover)) = &p.paint {
            let keys: Vec<String> = faces
                .iter()
                .map(|f| format!("{}:{}:{}:{}", axis_key(f.axis), f.x, f.z, f.side))
                .collect();
            if *cover == 0.0 || self.laid(gpu, lot, false, &keys, *cover).is_empty() {
                let c = self.made.as_ref().and_then(|m| {
                    let i = (*cover as usize).checked_sub(1)?;
                    m.looks.coverings.get(i).map(|c| c.color.clone())
                });
                self.interact.paint = Some((faces.clone(), colour(c)));
            }
        }
        self.interact.floor = None;
        if let Some((tiles, cover)) = &p.floor {
            let keys: Vec<String> = tiles.iter().map(|[x, z]| format!("{x}:{z}")).collect();
            let laid = if *cover == 0.0 {
                Vec::new()
            } else {
                self.laid(gpu, lot, true, &keys, *cover)
            };
            // (The film on the rest: a garden tile with no paving yet has no floor to lay it on.)
            let rest: Vec<[f64; 2]> = (tiles.iter().zip(&keys))
                .filter(|(_, k)| !laid.contains(k))
                .map(|(t, _)| *t)
                .collect();
            if !rest.is_empty() {
                let c = self.made.as_ref().and_then(|m| {
                    let i = (*cover as usize).checked_sub(1)?;
                    m.looks.floors.get(i).map(|c| c.color.clone())
                });
                self.interact.floor = Some((rest, colour(c)));
            }
        }
        self.interact.garage = p.garage.clone();
        self.interact.porch = p.porch.clone();
        (self.interact.handles, self.interact.hot) = p.handles.clone().unwrap_or_default();
        self.interact.grid = p.grid.clone();
        self.last_ghost = p.ghost.clone();
        match &p.ghost {
            Some(g) => {
                let templates = self
                    .made
                    .as_ref()
                    .and_then(|m| m.things.iter().find(|t| t.model == g.model))
                    .map(|t| t.templates.clone());
                self.set_ghost_of(gpu, lot, g, templates.as_deref());
            }
            None => {
                self.interact.set_ghost(None);
                if let Some(old) = self.ghost.take() {
                    lot.remove(old);
                }
            }
        }
        self.interact.changed = true;
    }

    /// The thing in hand: its model's templates where the lot has one; else its model read in play (`ghost_template`),
    /// a stand-in box of its size until its file comes.
    fn set_ghost_of(
        &mut self,
        gpu: &Gpu,
        lot: &mut Lot,
        g: &PlacementGhost,
        templates: Option<&[usize]>,
    ) {
        if let Some(t) = templates {
            return self.set_ghost(gpu, lot, g, t);
        }
        // (The same model in hand, moved: its template not made again each pointer move.)
        if !self.interact.set_ghost(Some(g)) && self.ghost.is_some() {
            return;
        }
        if let Some(parts) = self.ghost_template(&g.model) {
            if let Some(old) = self.ghost.take() {
                lot.remove(old);
            }
            let m = self.interact.ghost.matrix.map(|x| x as f32);
            self.ghost = lot.add(gpu, &parts, &m, flags::SHOWN);
            self.interact.ghost_parts = parts;
            return;
        }
        let Some(m) = &self.made else { return };
        if let Some(old) = self.ghost.take() {
            lot.remove(old);
        }
        let (w, d) = if g.rot % 2.0 == 0.0 {
            (g.w, g.d)
        } else {
            (g.d, g.w)
        };
        let mut geo = Geo::new();
        geo.r#box(
            -0.45 * w,
            0.0,
            -0.45 * d,
            0.45 * w,
            0.8,
            0.45 * d,
            "",
            false,
        );
        let slot = m
            .scene
            .surfaces
            .iter()
            .position(|s| *s == Surface::plain(1.0, 0.0))
            .unwrap_or(0) as u16;
        let parts = vec![Part {
            kind: Kind::Opaque,
            vertices: house::vertices(&geo, slot, [0.85, 0.85, 0.85, 1.0], None),
            indices: geo.idx().to_vec(),
            cuts: Vec::new(),
        }];
        let matrix = self.interact.ghost.matrix.map(|x| x as f32);
        self.ghost = lot.add(gpu, &parts, &matrix, flags::SHOWN);
        self.interact.ghost_parts = parts;
    }

    /// A model not on the lot, as the thing in hand draws it: its file's template, made with the lot's material slots
    /// (a finish the lot lacks drawn plain in its colour, the nearest the lot's slots come: its maps are the next
    /// lot's). None until its file is read (asked for here, once; its coming asks for a frame, `frame` shows it).
    fn ghost_template(&mut self, model: &str) -> Option<Vec<Part>> {
        let m = self.made.as_ref()?;
        let (assets, wake) = &m.files;
        let entry: ModelEntryX = serde_json::from_value(assets.entries.get(model)?.clone()).ok()?;
        let files = assets.files.borrow();
        let Some(file) = files.get(model) else {
            let url = entry.entry.url.clone()?;
            if self.asked.insert(model.to_string()) {
                let copy = assets.copies.get(&url).cloned().unwrap_or(url);
                let (assets, wake, came) = (assets.clone(), wake.clone(), self.file_came.clone());
                let key = model.to_string();
                wasm_bindgen_futures::spawn_local(async move {
                    match super::bytes(&copy).await.and_then(|b| model::read(&b)) {
                        Ok(file) => {
                            let mut prefetch = Scene::default();
                            let mat_lookup = |k: &str| -> Option<MaterialEntry> {
                                serde_json::from_value(assets.entries.get(k)?.clone()).ok()
                            };
                            prefetch.template(&entry, &file, &mat_lookup);
                            assets.files.borrow_mut().insert(key, file);
                            came.set(true);
                            wake();
                            // Warm the decoded BC7 textures while hovering so placing avoids a full rebuild.
                            let _ = super::maps(&prefetch, &assets, None).await;
                            wake();
                        }
                        Err(why) => {
                            web_sys::console::warn_1(&format!("[client] {key}: {why}").into())
                        }
                    }
                });
            }
            return None;
        };
        let mut scene = Scene {
            layers: m.scene.layers,
            surfaces: m.scene.surfaces.clone(),
            ..Default::default()
        };
        let t = scene.template(&entry, file, &*m.material);
        let slots = m.scene.surfaces.len();
        let plain = |s: &Surface| {
            let slot = |p: Surface| m.scene.surfaces.iter().position(|x| *x == p);
            slot(Surface::plain(f64::from(s.roughness), f64::from(s.metal)))
                .or_else(|| slot(Surface::plain(1.0, 0.0)))
                .unwrap_or(0) as u16
        };
        let mut parts = std::mem::take(scene.templates.get_mut(t)?);
        for v in parts.iter_mut().flat_map(|p| &mut p.vertices) {
            let Some(s) = scene
                .surfaces
                .get(v.slot as usize)
                .filter(|_| v.slot as usize >= slots)
            else {
                continue;
            };
            for (c, k) in v.colour.iter_mut().zip(s.colour) {
                let lin = (f32::from(*c) / 255.0).powf(2.2) * k;
                *c = (lin.powf(1.0 / 2.2) * 255.0).round().clamp(0.0, 255.0) as u8;
            }
            v.slot = plain(s);
        }
        Some(parts)
    }

    /// The thing hidden where it stands: the one in hand, or one moved until its new place shows.
    pub fn hold(
        &mut self,
        lot: &mut Lot,
        contents: Option<&mut client_render::contents::Contents>,
        id: Option<f64>,
    ) {
        if self.held_id == id {
            return;
        }
        if !self.held_fallback.is_empty() {
            lot.set_hidden(&std::mem::take(&mut self.held_fallback), false);
        }
        match contents {
            Some(c) => c.hide_held(lot, id),
            None => {
                let thing =
                    id.and_then(|id| self.made.as_ref()?.things.iter().find(|t| t.id == id));
                if let Some(t) = thing {
                    let ids = thing_instances(lot, t);
                    lot.set_hidden(&ids, true);
                    self.held_fallback = ids;
                }
            }
        }
        self.held_id = id;
        lot.touch();
    }

    /// What the simulation just accepted, played: rings, sparkles, dust; a thing's pop when the lot that has it is
    /// made (`made`: the effect comes before the world that places it).
    pub fn play(&mut self, effects: Vec<BuildEffect>) {
        self.interact.changed |= !effects.is_empty();
        let rows = self.made.as_ref().map(|m| m.view.layout);
        for mut e in effects {
            if let Some(id) = e.object_id
                && self.held_id != Some(id)
            {
                self.pops_due.push(id);
            }
            // (In lot rows: on its storey's floor, over the ground's rows.)
            if let Some(rows) = &rows {
                let k = storey_of_row(rows, e.z);
                (e.z, e.y) = (e.z - storey_row(rows, k), Some(k * WALL_HEIGHT));
            }
            self.interact.fx.core.play(&e);
        }
    }
}

fn thing_instances(lot: &Lot, t: &Thing) -> Vec<u32> {
    t.placements
        .iter()
        .flat_map(|&p| lot.placed(p).iter().copied())
        .collect()
}

fn axis_key(a: EdgeAxis) -> &'static str {
    match a {
        EdgeAxis::H => "h",
        EdgeAxis::V => "v",
        EdgeAxis::Dp => "dp",
        EdgeAxis::Dn => "dn",
    }
}

fn edge_json(e: &EdgePreview) -> Value {
    let axis = match e.axis {
        EdgeAxis::H => "h",
        EdgeAxis::V => "v",
        EdgeAxis::Dp => "dp",
        EdgeAxis::Dn => "dn",
    };
    let kind = match e.kind {
        EdgeKind::Wall => "wall",
        EdgeKind::Door => "door",
        EdgeKind::Window => "window",
        EdgeKind::Open => "open",
        EdgeKind::Fence => "fence",
        EdgeKind::Gate => "gate",
    };
    json!({ "axis": axis, "x": e.x, "z": e.z, "kind": kind })
}
