//! The menus' scene (`menuScene.ts`, RUST-PLAN.md 6.2 row "menuScene.ts", G-14): the live town behind New game's
//! screens, its camera shots, the lots lit up, the tags pinned to lots, what is under a point, and the main menu's
//! picture of it (`still_size`, `MenuScene::begin_still`). The TS's object reaches the renderer through the host; here
//! the scene is the state and the rules, and its owner (the town stage, U-07) hands what they give to the renderer's
//! overview (`set_town_shot`, the highlight) and lays the tags as overlay quads (RUST-PLAN.md 6.2: "Labels become
//! overlay quads").
//!
//! What is the page's in the TS is an argument here: the screen's size (`window.innerWidth`/`innerHeight`), the clock
//! (`performance.now()`), reduced motion, a tag's size (its `ResizeObserver`), the UI over the town (`avoid`'s
//! elements' rectangles) and the renderer's `project`.

use client_base::pmath;
use client_base::protocol_town::{PlotInfo, WorldMeta};
use client_base::protocol_world::WorldStructure;
use client_base::render_types::{LotHighlight, ShotFrame, TownShot, ViewRect};
use client_base::storeys::{StoreyLayout, ground_depth};
use client_logic::tag_layout::{Box, TagSpot, layout_tags};
use client_scene::overview_camera::{AreaMeta, AreaPlot, AreaWorld, area_focus};
use client_worldgen::roads_index::road_index;
use std::collections::BTreeMap;
use std::f64::consts::PI;

/// Golden hour on the title screen: low warm sun, long shadows, no lamps yet.
pub const MENU_MINUTE: f64 = 18.0 * 60.0 + 20.0;
/// Late afternoon while building the household: warm but brighter (faces, the town's detail).
pub const CREATE_MINUTE: f64 = 17.0 * 60.0 + 30.0;
/// The overview while choosing: clear afternoon light, houses read best from above.
pub const OVERVIEW_MINUTE: f64 = 16.0 * 60.0 + 40.0;
/// How far either side of a point (CSS px) `scale` measures the land.
pub const SCALE_SPAN: f64 = 4.0;
/// The menu's picture at most this wide (pixels); as the screen is, if smaller.
pub const STILL_WIDTH: f64 = 1920.0;
/// The whole land's and an area's way round (as the camera's alpha): looking north, as a map.
const MAP_ALPHA: f64 = -PI / 2.0;
/// The tilt of the whole land's shot (from straight down): steep, so the far side is not lost in the distance.
const WORLD_BETA: f64 = 0.62;
/// The tilt of an area's shot: the overview's, a little steeper (a village's houses stand clear of each other).
const AREA_BETA: f64 = 0.74;
/// A road narrower than twice this (a trail) is picked within this (m) of its middle (`road_at`).
const ROAD_PICK: f64 = 1.5;
/// Height of a tag's stem below its body.
pub const STEM: f64 = 10.0;
/// How far (m) outside the town a shot frames a lot may be and still have its tag (a lot or two around it).
const REACH: f64 = 60.0;
/// A tag's size before it is measured (CSS px).
const TAG_SIZE: (f64, f64) = (150.0, 40.0);

/// A camera shot of the menus' town (`menuScene.ts` `Shot`).
#[derive(Clone, Debug, PartialEq)]
pub enum Shot {
    /// The main menu: a slow, low orbit, the town to the right of the menu panel.
    Menu,
    /// Behind the household's creation: closer, slower.
    Create,
    /// The whole neighbourhood from above, framed into the frame.
    Overview(ShotFrame),
    /// One lot as the game will first show it.
    Lot { plot: usize, frame: ShotFrame },
    /// The whole land from above (the new game's land, town and home steps), with or without a town on it.
    World(ShotFrame),
    /// One area (0 the main town, then the villages) from above: its lots, or its box while it has none.
    Area { area: usize, frame: ShotFrame },
}

impl Shot {
    fn frame(&self) -> Option<&ShotFrame> {
        match self {
            Shot::Menu | Shot::Create => None,
            Shot::Overview(f) | Shot::World(f) => Some(f),
            Shot::Lot { frame, .. } | Shot::Area { frame, .. } => Some(frame),
        }
    }
}

/// What the scene reads of the town on screen (a `WorldStructure` the town worker previewed, or a game's world).
#[derive(Clone, Copy, Debug)]
pub struct TownLook<'a> {
    pub width: f64,
    /// The ground's rows (`groundDepth`).
    pub depth: f64,
    pub plots: &'a [PlotInfo],
    pub meta: Option<&'a WorldMeta>,
}

impl<'a> TownLook<'a> {
    pub fn of(w: &'a WorldStructure) -> TownLook<'a> {
        TownLook {
            width: w.width,
            depth: ground_depth(&StoreyLayout {
                depth: w.depth,
                storey_depth: w.storey_depth,
                ..Default::default()
            }),
            plots: &w.plots,
            meta: w.meta.as_ref(),
        }
    }

    /// A game's world as the simulation sent it.
    pub fn of_world(w: &'a crate::bridge::World) -> TownLook<'a> {
        TownLook {
            width: w.width,
            depth: ground_depth(&StoreyLayout {
                depth: w.depth,
                storey_depth: w.storey_depth,
                ..Default::default()
            }),
            plots: &w.plots,
            meta: w.meta.as_deref(),
        }
    }

    /// The main town's box (its first area), if the world has areas.
    fn main(&self) -> Option<ViewRect> {
        let a = self.meta?.areas.as_ref()?.first()?;
        Some(ViewRect {
            x: a.x,
            z: a.z,
            w: a.w,
            d: a.d,
        })
    }

    fn area_world(&self) -> AreaWorld {
        AreaWorld {
            width: self.width,
            depth: self.depth,
            storey_depth: None,
            plots: self
                .plots
                .iter()
                .map(|p| AreaPlot {
                    x: p.x,
                    z: p.z,
                    w: p.w,
                    d: p.d,
                })
                .collect(),
            meta: self.meta.map(|m| AreaMeta {
                areas: m.areas.as_ref().map(|a| {
                    a.iter()
                        .map(|a| AreaPlot {
                            x: a.x,
                            z: a.z,
                            w: a.w,
                            d: a.d,
                        })
                        .collect()
                }),
            }),
        }
    }
}

/// The built-up part of the main town (its lots and street, without the empty margin); the whole town without lots.
fn built_up(look: &TownLook) -> ViewRect {
    let town = look.main().unwrap_or(ViewRect {
        x: 0.0,
        z: 0.0,
        w: look.width,
        d: look.depth,
    });
    let main = look.main();
    let mut b = [
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    ];
    for p in look.plots {
        let (cx, cz) = (p.x + p.w / 2.0, p.z + p.d / 2.0);
        if main
            .as_ref()
            .is_some_and(|m| cx < m.x || cx > m.x + m.w || cz < m.z || cz > m.z + m.d)
        {
            continue;
        }
        b = [
            b[0].min(p.x),
            b[1].min(p.z),
            b[2].max(p.x + p.w),
            b[3].max(p.z + p.d),
        ];
    }
    if b[0] > b[2] {
        return town;
    }
    ViewRect {
        x: b[0],
        z: b[1],
        w: b[2] - b[0],
        d: b[3] - b[1],
    }
}

/// Where the game's camera first looks at a lot from (as the renderer frames a lot on arrival).
pub fn lot_alpha(p: &PlotInfo) -> f64 {
    let (dx, dz) = match p.entry {
        Some(e) => (e[0] - (p.x + p.w / 2.0), e[1] - (p.z + p.d / 2.0)),
        None => (0.0, 1.0),
    };
    pmath::atan2(dz, dx) - PI * 0.12
}

fn map_shot(
    focus: ViewRect,
    frame: Option<ShotFrame>,
    beta: f64,
    alpha: f64,
    zoom: f64,
) -> TownShot {
    TownShot {
        focus,
        frame,
        alpha: Some(alpha),
        beta: Some(beta),
        zoom: Some(zoom),
        drift: Some(0.0),
        sway: None,
        duration: None,
        minute: Some(OVERVIEW_MINUTE),
    }
}

/// The renderer's shot for `shot` of `look` on a screen `screen` (CSS px) wide and high, gliding `duration` s.
pub fn base_shot(shot: &Shot, look: &TownLook, screen: (f64, f64), duration: f64) -> TownShot {
    let plots = built_up(look);
    let (w, h) = screen;
    let framed = |l: f64, t: f64, r: f64, b: f64| ShotFrame {
        left: w * l,
        top: h * t,
        right: w * r,
        bottom: h * b,
    };
    let mut out = match shot {
        // Low, towards the evening sun: backlit roofs, glow over the hills.
        Shot::Menu => TownShot {
            frame: Some(framed(0.36, 0.12, 0.99, 0.96)),
            sway: Some(0.32),
            drift: None,
            minute: Some(MENU_MINUTE),
            ..shot_of(plots, 1.32, 0.55, 1.55)
        },
        Shot::Create => TownShot {
            frame: Some(framed(0.12, 0.1, 0.88, 0.98)),
            sway: Some(0.25),
            drift: None,
            minute: Some(CREATE_MINUTE),
            ..shot_of(plots, 1.3, 0.9, 1.8)
        },
        // The whole land, from higher up than an area's shot, looking north: the land fills the stage.
        Shot::World(f) => map_shot(
            ViewRect {
                x: 0.0,
                z: 0.0,
                w: look.width,
                d: look.depth,
            },
            Some(f.clone()),
            WORLD_BETA,
            MAP_ALPHA,
            1.0,
        ),
        Shot::Area { area, frame } => map_shot(
            area_focus(&look.area_world(), *area),
            Some(frame.clone()),
            AREA_BETA,
            MAP_ALPHA,
            1.0,
        ),
        Shot::Overview(f) => {
            let mountains = look
                .meta
                .and_then(|m| m.world.as_ref())
                .and_then(|w| w.landscape.mountains)
                .is_some_and(|m| m != 0.0);
            if mountains {
                // Among mountains, lower: the mountainside behind the town in the picture too (it looks from low z).
                let focus = ViewRect {
                    d: plots.d + 190.0,
                    ..plots
                };
                map_shot(focus, Some(f.clone()), 1.42, -PI / 2.0 + 0.32, 1.0)
            } else {
                map_shot(plots, Some(f.clone()), 0.8, -PI / 2.0 + 0.32, 1.04)
            }
        }
        // The lot with a strip of its neighbours round it, from the side the game opens on.
        Shot::Lot { plot, frame } => match look.plots.get(*plot) {
            Some(p) => {
                let (mx, mz) = (p.w * 0.45, p.d * 0.25);
                let focus = ViewRect {
                    x: p.x - mx,
                    z: p.z - mz,
                    w: p.w + mx * 2.0,
                    d: p.d + mz * 2.0,
                };
                map_shot(focus, Some(frame.clone()), 0.86, lot_alpha(p), 1.0)
            }
            None => map_shot(plots, Some(frame.clone()), 0.86, 0.0, 1.0),
        },
    };
    out.duration = Some(duration);
    out
}

fn shot_of(focus: ViewRect, beta: f64, alpha: f64, zoom: f64) -> TownShot {
    TownShot {
        focus,
        frame: None,
        alpha: Some(alpha),
        beta: Some(beta),
        zoom: Some(zoom),
        drift: None,
        sway: None,
        duration: None,
        minute: None,
    }
}

/// `base_shot`, and with less motion (the setting or the system's): no drift or sway, glides of a quarter second at most.
pub fn town_shot(
    shot: &Shot,
    look: &TownLook,
    screen: (f64, f64),
    duration: f64,
    reduced_motion: bool,
) -> TownShot {
    let t = base_shot(shot, look, screen, duration);
    if !reduced_motion {
        return t;
    }
    TownShot {
        sway: Some(0.0),
        drift: Some(0.0),
        duration: Some(t.duration.unwrap_or(0.0).min(0.25)),
        ..t
    }
}

/// The picture's size for a screen `inner` CSS px with `ratio` device pixels a CSS px: as the screen is, at most
/// `STILL_WIDTH` wide.
pub fn still_size(inner: (f64, f64), ratio: f64) -> (u32, u32) {
    let ratio = if ratio > 0.0 { ratio } else { 1.0 };
    let scale = (STILL_WIDTH / (inner.0 * ratio).max(1.0)).min(1.0) * ratio;
    ((inner.0 * scale) as u32, (inner.1 * scale) as u32)
}

/// A shot asked for: applied once a town is shown, then again only when it, the town's size or the screen changed.
#[derive(Clone, Debug, PartialEq)]
struct Wanted {
    shot: Shot,
    duration: f64,
    /// There at once, its light too (once: applied again later it glides).
    cut: bool,
}

/// A tag pinned to a lot (`menuScene.ts` `Label`), laid out every frame.
#[derive(Clone, Debug)]
struct Label {
    /// Its anchor in the world: above the middle of the house's roof, or of the lot.
    at: [f64; 3],
    /// Where it was put last (screen), NaN before.
    last: (f64, f64),
    shown: bool,
    crowded: bool,
    edge: bool,
    size: (f64, f64),
    rank: f64,
    capped: bool,
}

/// A tag's place this frame: shown (not crowded out), where its stem's foot goes (CSS px), and whether it was moved
/// off its lot (its stem hidden). `moved`: it changed since the last frame (the overlay writes only those).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    pub plot: usize,
    pub shown: bool,
    pub x: f64,
    pub y: f64,
    pub edge: bool,
    pub moved: bool,
}

/// What `begin_still` changed, for `end_still` to put back.
#[derive(Clone, Debug)]
pub struct Before {
    wanted: Option<Wanted>,
    lit: LotHighlight,
    glide: bool,
}

/// The menus' scene (`menuScene.ts` `MenuScene`): the shot wanted and applied, the lots lit, the tags.
#[derive(Debug)]
pub struct MenuScene {
    wanted: Option<Wanted>,
    shot_key: String,
    /// When the camera's glide to the current shot ends (ms on the caller's clock).
    glide_end: f64,
    /// Tags of lots outside this screen area stay at its edge.
    bounds: Option<ShotFrame>,
    /// The part of the world the shot frames (m): lots well outside it have no tag.
    framed: Option<ViewRect>,
    lit: LotHighlight,
    labels: BTreeMap<usize, Label>,
    last_scale: f64,
}

impl Default for MenuScene {
    fn default() -> Self {
        MenuScene {
            wanted: None,
            shot_key: String::new(),
            glide_end: 0.0,
            bounds: None,
            framed: None,
            lit: no_highlight(),
            labels: BTreeMap::new(),
            last_scale: 1.0,
        }
    }
}

impl MenuScene {
    /// Points the camera (applied by `apply` once a town is shown). `cut`: there at once, its light too.
    pub fn shoot(&mut self, shot: Shot, duration: f64, cut: bool) {
        self.wanted = Some(Wanted {
            shot,
            duration,
            cut,
        });
    }

    /// A new town on screen (or a new renderer): the next `apply` gives the shot again, cut.
    pub fn attach(&mut self, look: &TownLook) {
        self.shot_key.clear();
        self.relabel(look);
    }

    /// Another town of the same size in place of the one on screen (an edit): the tags on its lots, the shot as it is.
    pub fn relabel(&mut self, look: &TownLook) {
        let plots: Vec<usize> = self.labels.keys().copied().collect();
        for plot in plots {
            let at = anchor(look, plot);
            if let (Some(l), Some(at)) = (self.labels.get_mut(&plot), at) {
                l.at = at;
                l.last = (f64::NAN, f64::NAN);
            }
        }
    }

    /// The shot for the renderer, if it is new (another shot, a town of another size, an area's box moved, another
    /// screen size; the same shot again is ignored), and whether it cuts (the first, or one asked to). `now`: ms.
    pub fn apply(
        &mut self,
        look: &TownLook,
        screen: (f64, f64),
        now: f64,
        reduced_motion: bool,
    ) -> Option<(TownShot, bool)> {
        let Wanted {
            shot,
            duration,
            cut,
        } = self.wanted.clone()?;
        self.bounds = shot.frame().cloned();
        let t = town_shot(&shot, look, screen, duration, reduced_motion);
        // (What the camera frames is the town as far as the tags go; before the key, since a new world of the same
        // size and shot leaves the key as it was.)
        self.framed = shot.frame().map(|_| t.focus.clone());
        // (An area's shot is framed again when its box changes, not for a lot more or less in it, which would take the
        // player's pan away at every edit.)
        let area = match &shot {
            Shot::Area { area, .. } => look
                .meta
                .and_then(|m| m.areas.as_ref()?.get(*area))
                .map_or(String::new(), |b| {
                    format!("|{},{},{},{}", b.x, b.z, b.w, b.d)
                }),
            _ => String::new(),
        };
        let key = format!(
            "{shot:?}|{}x{}{area}|{}x{}",
            look.width, look.depth, screen.0, screen.1
        );
        if key == self.shot_key {
            return None;
        }
        let first = self.shot_key.is_empty() || cut;
        self.shot_key = key;
        if cut {
            self.wanted = Some(Wanted {
                shot,
                duration,
                cut: false,
            });
        }
        self.glide_end = now
            + if first {
                0.0
            } else {
                t.duration.unwrap_or(0.0) * 1000.0
            };
        Some((t, first))
    }

    /// The camera has finished gliding (`settled`) at `now` (ms).
    pub fn settled(&self, now: f64) -> bool {
        now >= self.glide_end
    }

    /// Lots lit up. The selected and hovered lots' tags win when tags compete for room.
    pub fn highlight(&mut self, h: LotHighlight) {
        self.lit = h;
    }

    /// The highlight asked for last (the renderer's `setLotHighlight`).
    pub fn lit(&self) -> &LotHighlight {
        &self.lit
    }

    /// The main menu's picture is to be taken: its shot (gliding there and staying, `glide`; else a cut there and back
    /// behind a loading screen) with no lot lit. Give what this returns to `end_still` once the picture is drawn.
    pub fn begin_still(&mut self, glide: bool) -> Before {
        let before = Before {
            wanted: self.wanted.clone(),
            lit: std::mem::replace(&mut self.lit, no_highlight()),
            glide,
        };
        self.shoot(Shot::Menu, if glide { 2.4 } else { 0.0 }, !glide);
        before
    }

    /// The picture taken: a cut's shot and highlight put back (a glide stays on the menu's shot).
    pub fn end_still(&mut self, before: Before) {
        if before.glide {
            return;
        }
        if let Some(w) = before.wanted {
            self.shoot(w.shot, 0.0, true);
        }
        self.lit = before.lit;
    }

    /// Pins a tag above `plot` (its house's roof) of `look`: `rank`, its kind's place when tags compete for room (the
    /// lower first); `capped`, a household's, of which only so many show at once (`tag_layout`).
    pub fn pin(&mut self, look: &TownLook, plot: usize, rank: f64, capped: bool) {
        let at = anchor(look, plot).unwrap_or([0.0, -1000.0, 0.0]);
        self.labels.insert(
            plot,
            Label {
                at,
                last: (f64::NAN, f64::NAN),
                shown: false,
                crowded: false,
                edge: false,
                size: TAG_SIZE,
                rank,
                capped,
            },
        );
    }

    pub fn unpin(&mut self, plot: usize) {
        self.labels.remove(&plot);
    }

    /// A tag's measured size (CSS px), its stem not in it.
    pub fn sized(&mut self, plot: usize, w: f64, h: f64) {
        if let Some(l) = self.labels.get_mut(&plot) {
            l.size = (w, h);
        }
    }

    /// Per overview frame (`positionLabels`): the pinned tags laid out on screen, each above its lot, inside the stage
    /// and clear of the UI over the town (`blocks`, their rectangles), the selected and hovered lots' first, then
    /// households', then places'. A lot whose tag has no room above it, or that is well outside the town in view, gets
    /// none. `project`: a town point on screen (CSS px), None behind the camera.
    pub fn place_tags(
        &mut self,
        look: &TownLook,
        screen: (f64, f64),
        blocks: &[Box],
        project: &mut dyn FnMut([f64; 3]) -> Option<(f64, f64)>,
    ) -> Vec<Placed> {
        let area = match &self.bounds {
            Some(b) => Box {
                l: b.left + 8.0,
                t: b.top + 8.0,
                r: b.right - 8.0,
                b: b.bottom - 6.0,
            },
            None => Box {
                l: 8.0,
                t: 8.0,
                r: screen.0 - 8.0,
                b: screen.1 - 8.0,
            },
        };
        let blocks: Vec<Box> = blocks
            .iter()
            .filter(|o| o.r > o.l && o.b > o.t)
            .map(|o| Box {
                l: o.l - 6.0,
                t: o.t - 6.0,
                r: o.r + 6.0,
                b: o.b + 6.0,
            })
            .collect();
        // A low camera still projects a hamlet over the horizon onto the stage, over empty ground: a lot well outside
        // the town the shot frames has no tag (unless it is the one selected or pointed at).
        let framed = self.framed.clone();
        let on_town = |plot: usize| {
            let Some(f) = &framed else { return true };
            let Some(p) = look.plots.get(plot) else {
                return false;
            };
            let (x, z) = (p.x + p.w / 2.0, p.z + p.d / 2.0);
            x >= f.x - REACH && x <= f.x + f.w + REACH && z >= f.z - REACH && z <= f.z + f.d + REACH
        };
        let room =
            |x: f64, y: f64, h: f64| x >= area.l && x <= area.r && y - h >= area.t && y <= area.b;
        let focus = [self.lit.selected, self.lit.hover];
        let wins = |plot: usize| {
            let p = Some(plot as f64);
            if p == focus[0] {
                Some(0.0)
            } else if p == focus[1] {
                Some(1.0)
            } else {
                None
            }
        };
        let mut out = Vec::new();
        let mut placed: Vec<usize> = Vec::new();
        let mut spots: Vec<TagSpot> = Vec::new();
        for (&plot, label) in &mut self.labels {
            let won = wins(plot);
            let at = (label.at[1] > -100.0).then(|| project(label.at)).flatten();
            let visible = at.is_some_and(|(x, y)| {
                won.is_some() || (on_town(plot) && room(x, y, label.size.1 + STEM))
            });
            let was = label.shown && !label.crowded;
            label.shown = visible;
            let Some((sx, sy)) = at.filter(|_| visible) else {
                if was {
                    out.push(Placed {
                        plot,
                        shown: false,
                        x: label.last.0,
                        y: label.last.1,
                        edge: label.edge,
                        moved: true,
                    });
                }
                continue;
            };
            placed.push(plot);
            spots.push(TagSpot {
                sx,
                sy,
                w: label.size.0,
                h: label.size.1 + STEM,
                rank: label.rank,
                capped: label.capped,
                wins: won,
                // (Not held: `positionLabels` never sets `held`, so the menus' tags are laid out afresh each frame,
                // whatever was shown before; held, the camera's glide in left other lots' tags standing.)
                held: false,
                x: 0.0,
                y: 0.0,
                crowded: false,
            });
        }
        layout_tags(&mut spots, &area, &blocks);
        for (plot, spot) in placed.into_iter().zip(spots) {
            let label = self.labels.get_mut(&plot).expect("a pinned tag");
            let was = !label.crowded;
            label.crowded = spot.crowded;
            if spot.crowded {
                out.push(Placed {
                    plot,
                    shown: false,
                    x: label.last.0,
                    y: label.last.1,
                    edge: label.edge,
                    moved: was,
                });
                continue;
            }
            let edge = (spot.x - spot.sx).abs() > 2.0 || (spot.y - spot.sy).abs() > 2.0;
            let still = (spot.x - label.last.0).abs() < 0.3 && (spot.y - label.last.1).abs() < 0.3;
            let moved = !still || edge != label.edge || !was;
            label.edge = edge;
            if !still {
                label.last = (spot.x, spot.y);
            }
            out.push(Placed {
                plot,
                shown: true,
                x: label.last.0,
                y: label.last.1,
                edge,
                moved,
            });
        }
        out
    }

    /// How many m a CSS px is on the land at a point, from where the land is `SCALE_SPAN` px either side of it (`a`,
    /// `b`); where there is no land under them, the last scale found (1 m before any).
    pub fn scale(&mut self, a: Option<[f64; 3]>, b: Option<[f64; 3]>) -> f64 {
        if let (Some(a), Some(b)) = (a, b) {
            let m = pmath::hypot3(b[0] - a[0], b[1] - a[1], b[2] - a[2]) / (2.0 * SCALE_SPAN);
            if m > 0.0 && m.is_finite() {
                self.last_scale = m;
            }
        }
        self.last_scale
    }
}

/// No lot lit (`NO_HIGHLIGHT`).
pub fn no_highlight() -> LotHighlight {
    LotHighlight {
        hover: None,
        selected: None,
        marked: Vec::new(),
        dear: None,
        outlines: false,
    }
}

/// A tag's anchor above `plot`: the middle of its house's roof, or of the lot.
fn anchor(look: &TownLook, plot: usize) -> Option<[f64; 3]> {
    let p = look.plots.get(plot)?;
    let (cx, cz) = (p.x + p.w / 2.0, p.z + p.d / 2.0);
    let [x0, z0, x1, z1] = p.house.unwrap_or([cx, cz, cx, cz]);
    Some([
        (x0 + x1) / 2.0,
        if p.house.is_some() { 7.2 } else { 5.0 },
        (z0 + z1) / 2.0,
    ])
}

/// The plot whose lot holds the ground point (`x`, `z`), if any.
pub fn plot_at(look: &TownLook, x: f64, z: f64) -> Option<usize> {
    look.plots
        .iter()
        .find(|p| x >= p.x && x < p.x + p.w && z >= p.z && z < p.z + p.d)
        .map(|p| p.id as usize)
}

/// The road at ground point (`x`, `z`), if any: its index in the town's roads (`meta.roads`) and how far along it (m).
/// On a road's surface out to its sidewalks, or within `ROAD_PICK` m of a narrow one (a trail); of those, the one
/// whose middle is nearest.
pub fn road_at(look: &TownLook, x: f64, z: f64) -> Option<(usize, f64)> {
    let roads = look.meta?.roads.as_ref().filter(|r| !r.is_empty())?;
    let index = road_index(roads);
    let reach = roads.iter().fold(ROAD_PICK, |m, r| m.max(r.width / 2.0));
    let mut best: Option<(usize, f64, f64)> = None;
    for (road, m) in index.around(x, z, reach) {
        if m.dist > (roads[road].width / 2.0).max(ROAD_PICK) || best.is_some_and(|b| b.2 <= m.dist)
        {
            continue;
        }
        best = Some((road, m.s, m.dist));
    }
    best.map(|(r, s, _)| (r, s))
}

#[cfg(test)]
mod tests;
