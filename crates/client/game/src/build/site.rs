//! The Garage and Porch tools (`hoverGarage`, `porchAction`).

use super::{BuildBuy, Edge, Point, key, rc_id, send, tile_of};
use crate::session::Effect;
use crate::state::{Game, GarageHover, PorchHover, PorchMode};
use client_base::protocol_build::{Axis, EdgeAxis, EdgeKind};
use client_base::protocol_command::Command;
use client_base::protocol_world::{
    GameKind, GarageInfo, PorchInfo, PorchPieceInfo, PorchPieceKind, WorldMeshes, WorldStructure,
};
use client_base::render_types::{GaragePreview, PorchPreview};
use client_worldgen::garage::{self as garage_rules, GaragePlan, GarageSite};
use client_worldgen::porch::{self as porch_rules, PorchSite, PreviewBox};

/// The home's driveway and the garage that fits at its end.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Drive {
    pub drive: garage_rules::Rect,
    pub garage: Option<GaragePlan>,
}

/// A click with the Porch tool where the pointer is: build or take down, what, its price, why not, the preview.
pub(super) struct PorchAction {
    pub build: bool,
    what: String,
    price: f64,
    valid: bool,
    reason: Option<String>,
    boxes: Vec<PreviewBox>,
    pub command: Option<Command>,
}

pub fn porch_of(p: &PorchInfo) -> porch_rules::Porch {
    porch_rules::Porch {
        axis: p.axis,
        x: p.x,
        z: p.z,
        out: p.out,
    }
}

pub fn piece_of(p: &PorchPieceInfo) -> porch_rules::PorchPiece {
    porch_rules::PorchPiece {
        kind: p.kind,
        x: p.x,
        z: p.z,
        w: p.w,
        d: p.d,
        rot: p.rot,
    }
}

pub fn plan_of(g: &GarageInfo) -> GaragePlan {
    GaragePlan {
        x0: g.x0,
        z0: g.z0,
        x1: g.x1,
        z1: g.z1,
        rot: g.rot.unwrap_or(0.0),
    }
}

pub fn garage_axis(a: EdgeAxis) -> garage_rules::EdgeAxis {
    match a {
        EdgeAxis::H => garage_rules::EdgeAxis::H,
        EdgeAxis::V => garage_rules::EdgeAxis::V,
        EdgeAxis::Dp => garage_rules::EdgeAxis::Dp,
        EdgeAxis::Dn => garage_rules::EdgeAxis::Dn,
    }
}

fn piece_kind(mode: PorchMode) -> Option<PorchPieceKind> {
    match mode {
        PorchMode::Door => None,
        PorchMode::Post => Some(PorchPieceKind::Post),
        PorchMode::Canopy => Some(PorchPieceKind::Canopy),
        PorchMode::Step => Some(PorchPieceKind::Step),
    }
}

/// Whether a wall or a fence stands on an edge, or a diagonal across a tile: the closure a site is given.
fn walled_of(b: &BuildBuy) -> impl Fn(u8, f64, f64) -> bool + 'static {
    let edges: std::collections::HashSet<super::Key> = b
        .edges
        .list
        .iter()
        .filter(|(_, s)| *s != EdgeKind::Open)
        .map(|(k, _)| *k)
        .collect();
    let diagonals: std::collections::HashSet<(i32, i32)> = b.diagonals.keys().copied().collect();
    move |axis: u8, x: f64, z: f64| match axis {
        0 => edges.contains(&key(EdgeAxis::H, x, z)),
        1 => edges.contains(&key(EdgeAxis::V, x, z)),
        _ => diagonals.contains(&(x as i32, z as i32)),
    }
}

impl BuildBuy {
    fn home_plot(game: &Game) -> Option<f64> {
        game.people.home_plot()
    }

    /// The home's garage (a home has one at most), if it has one.
    pub(super) fn home_garage(&self, game: &Game) -> Option<GarageInfo> {
        let plot = Self::home_plot(game)?;
        self.world
            .as_ref()?
            .garages
            .as_ref()?
            .iter()
            .find(|g| g.plot == plot)
            .cloned()
    }

    pub(super) fn home_porches(&self, game: &Game) -> Vec<PorchInfo> {
        let plot = Self::home_plot(game);
        let all = self.world.as_ref().and_then(|w| w.porches.clone());
        all.iter()
            .flat_map(|p| p.iter())
            .filter(|p| Some(p.plot) == plot)
            .cloned()
            .collect()
    }

    pub(super) fn home_pieces(&self, game: &Game) -> Vec<PorchPieceInfo> {
        let plot = Self::home_plot(game);
        let all = self.world.as_ref().and_then(|w| w.porch_pieces.clone());
        all.iter()
            .flat_map(|p| p.iter())
            .filter(|p| Some(p.plot) == plot)
            .cloned()
            .collect()
    }

    /// The home's driveway and the garage that fits at its end clear of the things on the lot (`drivewayGarage`),
    /// worked out again only when they change.
    pub(super) fn home_drive(&mut self, game: &Game) -> Option<Drive> {
        let plot = Self::home_plot(game)?;
        let p = game.place.plots.get(plot as usize)?.clone();
        let world = self.world.as_ref()?;
        let key = (
            rc_id(&world.plots),
            super::opt_id(&world.meta),
            rc_id(&game.place.objects),
            rc_id(&self.rooms),
            plot,
        );
        if let Some((k, at)) = &self.drive
            && *k == key
        {
            return *at;
        }
        // (The things outdoors: those in the house are behind its walls.)
        let things: Vec<garage_rules::Rect> = game
            .place
            .objects
            .iter()
            .filter(|o| {
                o.x >= p.x
                    && o.z >= p.z
                    && o.x < p.x + p.w
                    && o.z < p.z + p.d
                    && !self.indoors(o.x, o.z)
            })
            .map(|o| garage_rules::Rect {
                x: o.x,
                z: o.z,
                w: o.w,
                d: o.d,
            })
            .collect();
        let empty = || client_base::protocol_build::MeshArrays {
            positions: vec![],
            normals: vec![],
            uvs: vec![],
            indices: vec![],
        };
        // (What `drivewayGarage` reads of the world: its plots and its town's presentation data.)
        let structure = WorldStructure {
            version: world.version,
            lot_version: world.lot_version,
            mode: world.mode.unwrap_or(GameKind::Living),
            width: world.width,
            depth: world.depth,
            storeys: world.storeys,
            storey_depth: world.storey_depth,
            basement: world.basement,
            objects: Vec::new(),
            sims: Vec::new(),
            former: None,
            households: Vec::new(),
            plots: (*world.plots).clone(),
            exits: Vec::new(),
            rooms: Vec::new(),
            walls: Vec::new(),
            openings: Vec::new(),
            diagonals: None,
            fences: None,
            floors: None,
            meta: world.meta.as_deref().cloned(),
            meshes: WorldMeshes {
                walls: empty(),
                walls_low: empty(),
                floors: empty(),
            },
            staff: None,
            staff_sims: None,
            cars: None,
            garages: None,
            porches: None,
            porch_pieces: None,
            pull_over_streets: None,
            light_poles: None,
            taxi_bays: None,
            junctions: None,
            parking: None,
            car_parks: None,
            flats: None,
        };
        let at = client_scene::street::plan::driveway_garage(&structure, plot, &things).map(
            |(g, rot, drive)| Drive {
                drive,
                garage: Some(GaragePlan {
                    x0: g[0],
                    z0: g[1],
                    x1: g[2],
                    z1: g[3],
                    rot,
                }),
            },
        );
        self.drive = Some((key, at));
        at
    }

    /// What a garage costs in this game.
    fn garage_price(game: &Game) -> f64 {
        if game.place.creative {
            0.0
        } else {
            game.place
                .catalog
                .as_ref()
                .and_then(|c| c.build.garage)
                .unwrap_or(0.0)
        }
    }

    /// What a garage on the home lot has to keep clear of (None: not on the ground storey, or no home).
    fn garage_site(&mut self, game: &Game) -> Option<GarageSite> {
        let home = self.home(game)?;
        if game.place.storey != 0.0 {
            return None;
        }
        let walled = walled_of(self);
        let rooms = self.rooms.clone();
        let width = self.width;
        let indoors = move |x: f64, z: f64| {
            let i = z * width + x;
            i >= 0.0 && rooms.get(i as usize).is_some_and(|r| *r != 0)
        };
        let things = self.things_on(game);
        let drive = self.home_drive(game).map(|d| d.drive);
        Some(GarageSite {
            plot: garage_rules::Rect {
                x: home.x,
                z: home.z,
                w: home.w,
                d: home.d,
            },
            has_garage: self.home_garage(game).is_some(),
            indoors: Box::new(move |x, z| indoors(f64::from(x), f64::from(z))),
            walled: Box::new(move |a, x, z| {
                let k = match a {
                    garage_rules::WallAxis::H => 0,
                    garage_rules::WallAxis::V => 1,
                    garage_rules::WallAxis::D => 2,
                };
                walled(k, f64::from(x), f64::from(z))
            }),
            thing_at: Box::new(move |x, z| things(f64::from(x), f64::from(z))),
            drive,
            affords: game.affords(Self::garage_price(game)),
        })
    }

    /// What stands on a tile (the first thing's name, lower case): a closure that owns what it reads.
    fn things_on(&self, game: &Game) -> impl Fn(f64, f64) -> Option<String> + 'static {
        let content = self.content.clone();
        let objects = game.place.objects.clone();
        move |x, z| {
            objects.iter().find_map(|o| {
                let on = x >= o.x && z >= o.z && x < o.x + o.w && z < o.z + o.d;
                on.then(|| content.object(&o.def))
                    .flatten()
                    .map(|d| d.name.to_lowercase())
            })
        }
    }

    /// Where a click with the Garage tool builds one: at the end of the driveway while the pointer is on it or near
    /// that spot (and one fits there); else under the pointer, facing `garage_rot`, on whole tiles.
    fn garage_plan(&mut self, g: Point, game: &Game) -> (GaragePlan, bool) {
        if self.home_garage(game).is_none()
            && let Some(d) = self.home_drive(game)
            && let Some(plan) = d.garage
        {
            let near = |x: f64, z: f64, w: f64, dd: f64, m: f64| {
                g[0] >= x - m && g[0] <= x + w + m && g[1] >= z - m && g[1] <= z + dd + m
            };
            if near(d.drive.x, d.drive.z, d.drive.w, d.drive.d, 0.2)
                || near(plan.x0, plan.z0, plan.x1 - plan.x0, plan.z1 - plan.z0, 1.5)
            {
                return (plan, true);
            }
        }
        (
            garage_rules::free_garage(g[0], g[1], game.build.garage_rot),
            false,
        )
    }

    pub(super) fn hover_garage(&mut self, g: Point, game: &mut Game) {
        if let Some(own) = self.home_garage(game)
            && game.place.storey == 0.0
            && garage_rules::on_garage(&plan_of(&own), g[0], g[1])
        {
            self.set_garage(Some(GaragePreview {
                x0: own.x0,
                z0: own.z0,
                x1: own.x1,
                z1: own.z1,
                rot: own.rot.unwrap_or(0.0),
                valid: false,
                sell: Some(true),
            }));
            if game.build.garage_hover != Some(GarageHover::Sell) {
                game.build.garage_hover = Some(GarageHover::Sell);
            }
            return;
        }
        let Some(site) = self.garage_site(game) else {
            self.set_garage(None);
            if game.build.garage_hover.is_some() {
                game.build.garage_hover = None;
            }
            return;
        };
        let (plan, drive) = self.garage_plan(g, game);
        let fit = garage_rules::garage_fits(&plan, &site);
        self.set_garage(Some(GaragePreview {
            x0: plan.x0,
            z0: plan.z0,
            x1: plan.x1,
            z1: plan.z1,
            rot: plan.rot,
            valid: fit.is_ok(),
            sell: None,
        }));
        let hover = Some(GarageHover::Build {
            drive,
            valid: fit.is_ok(),
            reason: fit.err(),
        });
        if game.build.garage_hover != hover {
            game.build.garage_hover = hover;
        }
    }

    pub(super) fn click_garage(
        &mut self,
        ground: Option<Point>,
        game: &mut Game,
        out: &mut Vec<Effect>,
    ) {
        let Some(g) = ground else { return };
        if let Some(own) = self.home_garage(game)
            && game.place.storey == 0.0
            && garage_rules::on_garage(&plan_of(&own), g[0], g[1])
        {
            return self.sell_garage_now(game, out);
        }
        let Some(site) = self.garage_site(game) else {
            return;
        };
        let (plan, _) = self.garage_plan(g, game);
        // Doesn't fit: say so here rather than ask the simulation to refuse it.
        if garage_rules::garage_fits(&plan, &site).is_err() {
            game.build.place_refused += 1.0;
            return;
        }
        self.send_garage(plan, game, out);
    }

    pub(super) fn send_garage(&mut self, g: GaragePlan, game: &mut Game, out: &mut Vec<Effect>) {
        send(
            out,
            Command::BuildGarage {
                household: game.people.home,
                x0: g.x0,
                z0: g.z0,
                x1: g.x1,
                z1: g.z1,
                rot: g.rot,
            },
        );
        self.set_garage(None);
        game.build.garage_hover = None;
    }

    /// Takes down the home's garage (Delete with the Garage tool, a click on it, its panel).
    pub(super) fn sell_garage_now(&mut self, game: &mut Game, out: &mut Vec<Effect>) {
        if self.home_garage(game).is_none() {
            return;
        }
        send(
            out,
            Command::SellGarage {
                household: game.people.home,
            },
        );
        self.set_garage(None);
        game.build.garage_hover = None;
    }

    /// What the Garage tool's panel offers: the home's garage to sell, one to build at the end of the driveway.
    pub(super) fn garage_state(&mut self, game: &mut Game) {
        let own = self.home_garage(game).is_some();
        // shortcut: the driveway's garage is worked out in Build mode only (its panel's; it clones the town's
        // presentation data), where the TS does it on every world; Build mode works it out as it opens.
        let drive = !own
            && game.live.mode == crate::state::GameMode::Build
            && self.home_drive(game).is_some_and(|d| d.garage.is_some());
        if game.build.home_garage != own {
            game.build.home_garage = own;
        }
        if game.build.driveway_garage != drive {
            game.build.driveway_garage = drive;
        }
        if Self::tool(game, crate::state::BuildTool::Garage)
            && let Some(g) = self.last_hover
        {
            self.hover_garage(g, game);
        }
    }

    // ---- Porch -----------------------------------------------------------------------

    /// What a porch or a piece on the home lot has to keep clear of (None: not on the ground storey, or no home).
    fn porch_site(&mut self, game: &Game) -> Option<PorchSite<'static>> {
        let home = self.home(game)?;
        if game.place.storey != 0.0 {
            return None;
        }
        let walled = walled_of(self);
        let rooms = self.rooms.clone();
        let width = self.width;
        let garaged: std::collections::HashSet<(i32, i32)> = self
            .home_garage(game)
            .map(|g| {
                garage_rules::garage_tiles(&plan_of(&g))
                    .into_iter()
                    .collect()
            })
            .unwrap_or_default();
        let things = self.things_on(game);
        let funds = game.people.funds;
        let creative = game.place.creative;
        Some(PorchSite {
            plot: porch_rules::Rect {
                x: home.x,
                z: home.z,
                w: home.w,
                d: home.d,
            },
            indoors: Box::new(move |x, z| {
                let i = z * width + x;
                i >= 0.0 && rooms.get(i as usize).is_some_and(|r| *r != 0)
            }),
            walled: Box::new(move |a, x, z| {
                let k = match a {
                    porch_rules::WallAxis::H => 0,
                    porch_rules::WallAxis::V => 1,
                    porch_rules::WallAxis::D => 2,
                };
                walled(k, x, z)
            }),
            thing_at: Box::new(things),
            garage: Box::new(move |x, z| garaged.contains(&(x as i32, z as i32))),
            pieces: self.home_pieces(game),
            drive: self.home_drive(game).map(|d| porch_rules::Rect {
                x: d.drive.x,
                z: d.drive.z,
                w: d.drive.w,
                d: d.drive.d,
            }),
            affords: Box::new(move |price| creative || price <= funds),
        })
    }

    /// What a click with the Porch tool does where the pointer is: over a porch (its door or its ground; a piece of
    /// the kind in hand: the piece) it takes it down, else it builds a porch over the door pointed at or the piece
    /// in hand, `porch_size` tiles and facing `porch_rot`, on whole tiles round the pointer. None: nothing to do.
    pub(super) fn porch_action(&mut self, g: Point, game: &Game) -> Option<PorchAction> {
        let site = self.porch_site(game)?;
        let prices = game.place.catalog.as_ref().map(|c| c.build.clone());
        let resale = game
            .place
            .catalog
            .as_ref()
            .map_or(0.0, |c| c.object_rules.resale);
        let creative = game.place.creative;
        let cost = |p: f64| if creative { 0.0 } else { p };
        let back = |p: f64| client_base::js::round(cost(p) * resale);
        let t = tile_of(g);
        let household = game.people.home;
        let Some(kind) = piece_kind(game.build.porch_mode) else {
            let e = self.nearest_edge(g);
            let own = self.home_porches(game).into_iter().find(|p| {
                (super::wall_axis(p.axis) == e.axis && p.x == e.x && p.z == e.z)
                    || porch_rules::porch_tiles(&porch_of(p))
                        .iter()
                        .any(|q| q[0] == t[0] && q[1] == t[1])
            });
            let porch_price = prices.as_ref().and_then(|p| p.porch).unwrap_or(0.0);
            if let Some(own) = own {
                return Some(PorchAction {
                    build: false,
                    what: "Porch".into(),
                    price: back(porch_price),
                    valid: false,
                    reason: None,
                    boxes: porch_rules::porch_boxes(&porch_of(&own)),
                    command: Some(Command::RemovePorch {
                        household,
                        axis: own.axis,
                        x: own.x,
                        z: own.z,
                    }),
                });
            }
            let axis = match e.axis {
                EdgeAxis::H => Axis::H,
                EdgeAxis::V => Axis::V,
                _ => return None,
            };
            let price = cost(porch_price);
            let door = self.edge_state(Edge {
                axis: e.axis,
                x: e.x,
                z: e.z,
            }) == EdgeKind::Door;
            let at = porch_rules::porch_at(axis, e.x, e.z, door, &site, price);
            let command =
                (at.porch.is_some() && at.reason.is_none()).then_some(Command::BuildPorch {
                    household,
                    axis,
                    x: e.x,
                    z: e.z,
                });
            return Some(PorchAction {
                build: true,
                what: "Porch".into(),
                price,
                valid: at.reason.is_none(),
                boxes: at
                    .porch
                    .map(|p| porch_rules::porch_boxes(&p))
                    .unwrap_or_default(),
                reason: at.reason,
                command,
            });
        };
        let porch_prices = prices.as_ref().map(|p| porch_rules::PorchPrices {
            porch_post: p.porch_post,
            porch_canopy: p.porch_canopy,
            porch_step: p.porch_step,
        });
        let label = |w: f64, d: f64| {
            let name = porch_rules::piece_name(kind);
            let mut c = name.chars();
            let first = c
                .next()
                .map(|f| f.to_uppercase().collect::<String>())
                .unwrap_or_default();
            if kind == PorchPieceKind::Post {
                format!("{first}{}", c.as_str())
            } else {
                format!("{first}{} {w} × {d}", c.as_str())
            }
        };
        let own = self
            .home_pieces(game)
            .into_iter()
            .find(|p| p.kind == kind && porch_rules::covers([p.x, p.z, p.w, p.d], t[0], t[1]));
        if let Some(own) = own {
            return Some(PorchAction {
                build: false,
                what: label(own.w, own.d),
                price: back(porch_rules::piece_price(
                    kind,
                    own.w * own.d,
                    porch_prices.as_ref(),
                )),
                valid: false,
                reason: None,
                boxes: porch_rules::piece_boxes(&piece_of(&own)),
                command: Some(Command::RemovePorchPiece {
                    household,
                    kind,
                    x: t[0],
                    z: t[1],
                }),
            });
        }
        let [across, deep] = game.build.porch_size;
        let plan = porch_rules::piece_plan(kind, g[0], g[1], across, deep, game.build.porch_rot);
        let price = cost(porch_rules::piece_price(
            kind,
            plan.w * plan.d,
            porch_prices.as_ref(),
        ));
        let fit = porch_rules::piece_fits(&plan, &site, price);
        Some(PorchAction {
            build: true,
            what: label(plan.w, plan.d),
            price,
            valid: fit.is_ok(),
            boxes: porch_rules::piece_boxes(&plan),
            command: fit.is_ok().then_some(Command::BuildPorchPiece {
                household,
                kind,
                x: plan.x,
                z: plan.z,
                w: plan.w,
                d: plan.d,
                rot: plan.rot,
            }),
            reason: fit.err(),
        })
    }

    pub(super) fn hover_porch(&mut self, g: Point, game: &mut Game) {
        let a = self.porch_action(g, game);
        self.set_porch(
            a.as_ref()
                .filter(|a| !a.boxes.is_empty())
                .map(|a| PorchPreview {
                    boxes: a.boxes.clone(),
                    valid: a.valid,
                }),
        );
        let hover = a.map(|a| PorchHover {
            build: a.build,
            what: a.what,
            price: a.price,
            valid: a.valid,
            reason: a.reason,
        });
        if game.build.porch_hover != hover {
            game.build.porch_hover = hover;
        }
    }

    pub(super) fn click_porch(
        &mut self,
        ground: Option<Point>,
        game: &mut Game,
        out: &mut Vec<Effect>,
    ) {
        let Some(g) = ground else { return };
        let Some(a) = self.porch_action(g, game) else {
            return;
        };
        // Doesn't fit: say so here rather than ask the simulation to refuse it.
        let Some(command) = a.command else {
            game.build.place_refused += 1.0;
            return;
        };
        send(out, command);
        self.set_porch(None);
        game.build.porch_hover = None;
    }
}
