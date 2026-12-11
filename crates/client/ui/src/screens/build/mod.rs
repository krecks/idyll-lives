//! Build mode's screens: the dock at the foot of the screen with its four tabs (Furnish: the catalog; Construct: the
//! tools and their looks, blueprints; Home: the rooms and the family; Land: its brushes, `LandTools`), the cards
//! over the lot (the item pointed at, the thing in hand or picked), the colour studio, and the tag by the pointer
//! that says what a click does and costs, with the money each edit moves.
//!
//! The screen reads the game (`View`) and asks for what it wants done as closures on a `Host` (the session:
//! `GameControls` and the state its panels write), run after the build (`BuildUi::run`). What the app does for it:
//! the catalog's pictures (`BuildUi::pictures`: the renderer's atlas, `View::picture`), the item on its stage
//! (`BuildUi::stage`: the renderer's `ItemStage` drawn into image `STAGE_IMAGE`), the first-use tips seen and the blueprints
//! deleted (`BuildUi::tips`, `removed`: the settings and `Prefs`).

mod construct;
mod detail;
mod furnish;
mod home;
mod studio;
mod tiles;
pub mod words;

#[cfg(test)]
pub(crate) mod tests;

use crate::a11y::Kind;
use crate::kit::theme::*;
use crate::kit::widgets::FOCUSABLE;
use crate::kit::{Build, Button, El, Move, Response, Tone};
use crate::layout::taffy::AlignItems;
use crate::layout::{Look, sense};
use crate::paint::{Color, rgb};
use crate::text::Style;
use client_base::assets_types::PaintSlot;
use client_base::content_index::Content;
use client_base::protocol_build::PartColors;
use client_logic::buy_catalog::{ItemSummary, Resident, summarize};
use client_logic::format::money;
use client_logic::game_controls::GameControls;
use client_logic::game_state::{BuildTab, BuyFilter, Game, GameMode, MoneyFloats};
use std::collections::HashMap;
use std::rc::Rc;

/// The painter's images of the catalog's pictures (the renderer's atlas) and of the item's stage.
pub const PICTURES_IMAGE: u32 = 0x4000_0001;
pub const STAGE_IMAGE: u32 = 0x4000_0002;

const LOVE: Color = rgb(0xe0607e, 1.0);
/// The dock's body under its head, the same on every tab (Furnish's category chips and two rows of tiles).
const DOCK_BODY: f32 = 240.0;
/// The room the top bar takes (`--top`).
const TOP: f32 = 80.0;

/// What the screen asks of the game: the controls, the state its panels write (the look in hand, the item picked,
/// the catalog's filter, the colour studio's item) and an interface sound.
pub trait Host: GameControls {
    fn game_mut(&mut self) -> &mut Game;
    fn sound(&mut self, name: &'static str);
}

type Ask = Box<dyn FnOnce(&mut dyn Host)>;

/// A saved house (`persist::SavedBlueprint` as its card shows it).
#[derive(Clone, Debug, PartialEq)]
pub struct Blueprint {
    pub id: String,
    pub name: String,
    pub w: f64,
    pub d: f64,
    pub walls: f64,
    pub things: f64,
    /// "5 Mar" (the browser's short date).
    pub date: String,
}

/// What the screen shows.
pub struct View<'a> {
    pub game: &'a Game,
    pub content: &'a Content,
    /// The settings' `tipsSeen`, `clock24h`, `reducedMotion`.
    pub tips_seen: &'a [String],
    pub clock24h: bool,
    pub reduced_motion: bool,
    /// A model's parts the player may colour (`paintSlots` of its entry; none: not paintable).
    pub paint: &'a dyn Fn(&str) -> Vec<PaintSlot>,
    /// Where a model's catalog picture is in `PICTURES_IMAGE` (left, top, right, bottom), once drawn.
    pub picture: &'a dyn Fn(&str) -> Option<[f32; 4]>,
    /// The stage asked for last frame is drawn in `STAGE_IMAGE`.
    pub staged: bool,
    pub blueprints: &'a [Blueprint],
}

/// The item the app is asked to draw live (the renderer's `ItemStage`): the detail card's turntable or the colour studio's
/// stage.
#[derive(Clone, Debug, PartialEq)]
pub struct Stage {
    pub model: String,
    pub footprint: [f64; 2],
    pub colors: Option<PartColors>,
    /// Where it shows (interface pixels: left, top, width, height).
    pub rect: [f32; 4],
    /// While it is dragged: how far (interface pixels) from where the drag began.
    pub drag: Option<[f32; 2]>,
    /// A turntable (turned in 24 steps, no tilt), else the studio's stage (turned and tilted freely).
    pub turntable: bool,
}

/// The colour studio's working state (`CustomiseColours`): the colours as they were and as the player has them.
struct Studio {
    def: String,
    object: Option<f64>,
    before: Option<PartColors>,
    draft: Option<PartColors>,
    part: Option<String>,
}

/// How the Furnish catalog orders its items.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum SortOrder {
    #[default]
    Default,
    PriceAsc,
    PriceDesc,
}

impl SortOrder {
    fn next(self) -> SortOrder {
        match self {
            SortOrder::Default => SortOrder::PriceAsc,
            SortOrder::PriceAsc => SortOrder::PriceDesc,
            SortOrder::PriceDesc => SortOrder::Default,
        }
    }

    fn label(self) -> &'static str {
        match self {
            SortOrder::Default => "Order",
            SortOrder::PriceAsc => "Price ↑",
            SortOrder::PriceDesc => "Price ↓",
        }
    }
}

/// Key for the cached filtered/sorted Furnish catalog list (`BuildUi::items_cache`).
#[derive(Clone)]
struct ItemsKey {
    shop_len: usize,
    category: String,
    query: String,
    filter: Option<BuyFilter>,
    sort: SortOrder,
    only_affordable: bool,
    only_loved: bool,
    funds_key: Option<i64>,
    residents: Option<Rc<Vec<Resident>>>,
}

type CategoryList = Rc<Vec<(String, String, Option<String>)>>;

/// Build mode's screen state between frames.
pub struct BuildUi {
    category: String,
    query: String,
    sort: SortOrder,
    only_affordable: bool,
    only_loved: bool,
    cant_afford: Option<(String, f64)>,
    /// The Land tab's "Reset the land" asked (its yes and no shown).
    land_confirming: bool,
    /// The tile pointed at, and where it is along the dock (0..1) for its hover card.
    hovered: Option<(String, f32)>,
    /// The pointer came back to the dock: its body is open while something is in hand.
    over: bool,
    blueprint_name: String,
    studio: Option<Studio>,
    summaries: HashMap<String, Rc<ItemSummary>>,
    /// The detail card's turntable was turned by the player (its model): the hint goes.
    turned: Option<String>,
    /// The tag's shake (a refused placing): the count seen and until when it shakes.
    refused: (f64, f64),
    floats: MoneyFloats,
    asks: Vec<Ask>,
    tips: Vec<String>,
    removed: Vec<String>,
    pictures: Vec<(String, [f64; 2])>,
    stage: Option<Stage>,
    /// The cards' little drawings are made (once).
    drawn: bool,
    /// The dock's rectangle at the last layout.
    dock_rect: Option<[f32; 4]>,
    /// The pointer is over the scene, not the interface (`before`).
    on_canvas: bool,
    /// How many of each item stand at home, counted at the place group's generation.
    owned: (Option<u64>, HashMap<String, usize>),
    /// Cached catalog category tabs, keyed by `(shop.len(), buy_categories.len())`.
    categories_cache: Option<((usize, usize), CategoryList)>,
    /// Cached filtered and sorted indices into `Content::shop`.
    items_cache: Option<(ItemsKey, Rc<Vec<usize>>)>,
    /// Cached household residents for quick catalog builds.
    residents_cache: Rc<Vec<Resident>>,
}

impl Default for BuildUi {
    fn default() -> BuildUi {
        BuildUi {
            category: String::new(),
            query: String::new(),
            sort: SortOrder::Default,
            only_affordable: false,
            only_loved: false,
            cant_afford: None,
            land_confirming: false,
            hovered: None,
            over: false,
            blueprint_name: String::new(),
            studio: None,
            summaries: HashMap::new(),
            turned: None,
            refused: (0.0, 0.0),
            floats: MoneyFloats::new(1400.0, 6),
            asks: Vec::new(),
            tips: Vec::new(),
            removed: Vec::new(),
            pictures: Vec::new(),
            stage: None,
            drawn: false,
            dock_rect: None,
            on_canvas: false,
            owned: (None, HashMap::new()),
            categories_cache: None,
            items_cache: None,
            residents_cache: Rc::new(Vec::new()),
        }
    }
}

impl BuildUi {
    /// Before the interface's frame: whether the pointer is over the scene (the last layout's places; a build may
    /// remove nodes they name).
    pub fn before(&mut self, ui: &crate::kit::Ui) {
        let p = ui.pointer;
        self.on_canvas = !ui.tree.covers(p[0], p[1]);
    }

    /// What the last builds asked of the game, done.
    pub fn run(&mut self, host: &mut dyn Host) {
        for ask in std::mem::take(&mut self.asks) {
            ask(host);
        }
    }

    /// Whether something waits to be done or is still moving (another frame is wanted).
    pub fn pending(&self, now: f64) -> bool {
        !self.asks.is_empty()
            || !self.floats.shown.is_empty()
            || now < self.refused.1
            || self.cant_afford.as_ref().is_some_and(|(_, u)| now < *u)
    }

    /// The first-use tips dismissed since last asked (for the settings' `tipsSeen`).
    pub fn tips(&mut self) -> Vec<String> {
        std::mem::take(&mut self.tips)
    }

    /// The blueprints the player deleted since last asked.
    pub fn removed(&mut self) -> Vec<String> {
        std::mem::take(&mut self.removed)
    }

    /// The catalog pictures on screen (model and footprint) the last build wanted and did not have.
    pub fn pictures(&self) -> &[(String, [f64; 2])] {
        &self.pictures
    }

    /// The item to draw live, if one shows.
    pub fn stage(&self) -> Option<&Stage> {
        self.stage.as_ref()
    }

    /// The asset keys of the icons the screens show (fetched once by the app).
    pub fn icons(content: &Content) -> Vec<String> {
        let mut out: Vec<String> = [
            "icon.ui.undo",
            "icon.ui.eyedropper",
            "icon.ui.buy",
            "icon.ui.build",
            "icon.ui.home",
            "icon.ui.search",
            "icon.ui.close",
            "icon.ui.info",
            "icon.ui.upgrade",
            "icon.ui.save",
            "icon.ui.trash",
            "icon.ui.blueprint",
            "icon.ui.room",
            "icon.category.garden",
        ]
        .map(String::from)
        .to_vec();
        out.extend(
            construct::TOOLS
                .iter()
                .flat_map(|t| t.1.iter())
                .map(|t| t.icon.to_string()),
        );
        out.extend(content.buy_categories.iter().filter_map(|c| c.icon.clone()));
        out.extend(content.needs.iter().map(|n| n.icon.clone()));
        out.extend(content.skills.iter().map(|s| s.icon.clone()));
        out.extend(content.traits.iter().map(|t| t.icon.clone()));
        out.extend(content.room_kinds.iter().filter_map(|r| r.icon.clone()));
        out.extend(content.emotions.iter().map(|e| e.icon.clone()));
        out.sort();
        out.dedup();
        out
    }

    fn ask(&mut self, f: impl FnOnce(&mut dyn Host) + 'static) {
        self.asks.push(Box::new(f));
    }

    /// An interface sound.
    fn play(&mut self, name: &'static str) {
        self.ask(move |h| h.sound(name));
    }

    /// What an item is worth (`summarize`, kept: the search reads every item's on each build).
    fn summary(&mut self, content: &Content, id: &str) -> Option<Rc<ItemSummary>> {
        if let Some(s) = self.summaries.get(id) {
            return Some(s.clone());
        }
        let s = Rc::new(summarize(content, content.object(id)?));
        self.summaries.insert(id.to_string(), s.clone());
        Some(s)
    }
}

/// Build mode over the game (nothing in Live). `now`: the frame's clock (ms).
pub fn build_mode(b: &mut Build, ui: &mut BuildUi, v: &View, now: f64) {
    ui.pictures.clear();
    ui.stage = None;
    let g = v.game;
    let pointer = b.pointer();
    let on_canvas = ui.on_canvas;
    let at = if on_canvas {
        [f64::from(pointer[0]), f64::from(pointer[1])]
    } else {
        let c = b.canvas();
        [f64::from(c[0]) / 2.0, f64::from(c[1]) / 2.0]
    };
    // (The funds are noted in every mode; what an edit moved floats up in Build mode only.)
    let build = g.live.mode == GameMode::Build;
    ui.floats.note(g.people.funds, build, Some(at), now);
    ui.floats.tick(now);
    if !build {
        ui.studio = None;
        ui.hovered = None;
        ui.over = false;
        return;
    }
    if !ui.drawn {
        ui.drawn = true;
        construct::drawings(b);
    }
    match g.build.build_tab {
        BuildTab::Furnish => furnish::panel(b, ui, v),
        BuildTab::Build => construct::panel(b, ui, v),
        BuildTab::Home => home::panel(b, ui, v),
        BuildTab::Land => {
            // (A mountain's ghost while it is dragged out: `LandTools`' `svg.ghost`.)
            crate::kit::ghost::ghost(b, &g.build.land_ghost);
            // (`LandTools`' tip and head: free in Creative, else paid by the stroke.)
            let tip = if g.place.creative {
                "Shape the land. Pick a brush and drag over the world to raise hills, dig ponds and rivers, plant woods or raise mountains. Lots and roads are left as they are. In Creative it is free. Middle-drag turns the camera and right-drag moves it; Esc or right-click cancels a stroke."
            } else {
                "Shape the land. Pick a brush and drag over the world to raise hills, dig ponds and rivers, plant woods or raise mountains. Lots and roads are left as they are. Each stroke is paid for; undo gives the money back. Middle-drag turns the camera and right-drag moves it; Esc or right-click cancels a stroke."
            };
            let paid = if g.place.creative {
                "Free in Creative"
            } else {
                "Paid by the stroke · undo refunds it"
            };
            let head = |b: &mut Build, _: &mut BuildUi| {
                let row = El::row()
                    .key("land-hint")
                    .gap(4.0)
                    .min_w(0.0)
                    .align(AlignItems::CENTER)
                    .class("hint");
                b.with(row, |b| {
                    b.add(El::text("Land", Style::new(12.0, 700), LAND).fixed());
                    b.add(El::text(paid, SMALL, TEXT).fixed());
                    b.add(
                        El::text(
                            " · built land is left as it is · Esc or right-click cancels",
                            SMALL,
                            TEXT_MUTED,
                        )
                        .cut(),
                    );
                });
            };
            dock(b, ui, v, "Land", Some(("land", tip)), head, |b, ui| {
                land_body(b, ui, g)
            });
        }
    }
    studio::panel(b, ui, v);
    if on_canvas && g.build.customising.is_none() {
        tag(b, ui, v, pointer, now);
    }
    if let Some((words, until)) = ui.cant_afford.clone() {
        if now < until {
            if let Some(dock) = ui.dock_rect {
                let canvas = b.canvas();
                let el = El::text(&words, Style::new(12.5, 650), TEXT_INVERSE)
                    .key("cant-afford")
                    .pad_xy(14.0, 7.0)
                    .absolute(Some(dock[0]), None, None, Some(canvas[1] - dock[1] + 8.0))
                    .bg(BAD, RADIUS_PILL)
                    .shadow(SHADOW_SM)
                    .access(Kind::Box, &words)
                    .role("status")
                    .through()
                    .enter(Move::RISE.over(FAST));
                b.add(el);
            }
        } else {
            ui.cant_afford = None;
        }
    }
    floats(b, ui, v, now);
}

/// The Land tab's body (`LandTools`): the brushes' palette across the dock (`screens::editor::land`), its Undo and
/// Redo the dock's own; "Surveying the land…" until the land is.
fn land_body(b: &mut Build, ui: &mut BuildUi, g: &Game) {
    use crate::screens::editor::land::{Palette, PaletteAsk, palette};
    let l = &g.build.land;
    if !l.ready {
        let status = El::row()
            .key("surveying")
            .gap(10.0)
            .pad_xy(4.0, 10.0)
            .align(AlignItems::CENTER)
            .role("status");
        b.with(status, |b| {
            b.spinner(16.0);
            b.add(El::text(
                "Surveying the land…",
                Style::new(13.0, 600),
                TEXT_STRONG,
            ));
        });
        return;
    }
    let mut p = Palette {
        brush: g.build.land_brush,
        can_undo: false,
        can_redo: false,
        can_reset: l.changed && !l.busy,
        hint: l.hint.as_deref(),
        confirming: ui.land_confirming,
        row: true,
        undo_redo: false,
    };
    let asked = palette(b, &mut p);
    ui.land_confirming = p.confirming;
    for a in asked {
        match a {
            PaletteAsk::Brush(brush) => ui.ask(move |h| h.game_mut().build.land_brush = brush),
            PaletteAsk::Reset => ui.ask(|h| h.land_reset()),
            PaletteAsk::Undo => ui.ask(|h| h.undo()),
            PaletteAsk::Redo => ui.ask(|h| h.redo()),
        }
    }
}

/// The dock at the foot of the screen (`BuildDock`): the tabs, the tab's head, Undo, Redo and the eyedropper, then
/// its body, which folds away while something is in hand unless the pointer comes back to the dock. `tip`: the
/// first-use tip's id and words. Gives the dock's rectangle (of the last layout).
fn dock(
    b: &mut Build,
    ui: &mut BuildUi,
    v: &View,
    label: &str,
    tip: Option<(&str, &str)>,
    head: impl FnOnce(&mut Build, &mut BuildUi),
    body: impl FnOnce(&mut Build, &mut BuildUi),
) -> Option<[f32; 4]> {
    let g = v.game;
    let canvas = b.canvas();
    let width = 1400f32.min(canvas[0] - 2.0 * EDGE);
    let folded = g.build.placing.is_some() && !ui.over;
    let land = g.build.build_tab == BuildTab::Land;
    let (can_undo, can_redo) = if land {
        let l = &g.build.land;
        (l.can_undo && !l.busy, l.can_redo && !l.busy)
    } else {
        (g.build.undo_steps > 0.0, g.build.redo_steps > 0.0)
    };
    let el = El::column()
        .key("dock")
        .absolute(Some((canvas[0] - width) / 2.0), None, None, Some(EDGE))
        .w(width)
        .max_h(canvas[1] - EDGE - TOP)
        .pad_ltrb(12.0, 10.0, 12.0, 10.0)
        .gap(if folded { 0.0 } else { 8.0 })
        .look(glass())
        .role("region")
        .named(label)
        .attr("data-dock", "")
        .sense(sense::CLICK | sense::HOVER)
        .enter(Move::RISE);
    let response = b.with(el, |b| {
        // (As high as Furnish's search field, so every tab's head is.)
        b.with(El::row().key("header").gap(10.0).min_h(40.0).align(AlignItems::CENTER), |b| {
            // (Land is a mode of its own, reached from the top bar: Build's tabs aren't its.)
            if !land {
                tabs(b, ui, g);
            }
            b.with(El::row().key("head").gap(8.0).grow().min_w(0.0).align(AlignItems::CENTER), |b| {
                head(b, ui)
            });
            b.with(El::row().key("actions").gap(2.0).fixed(), |b| {
                let undo_tip = match (land, can_undo) {
                    (true, true) => "Undo the last stroke (Ctrl+Z / Cmd+Z)",
                    (false, true) => "Undo the last change (Ctrl+Z / Cmd+Z)",
                    (true, false) => "Nothing to undo",
                    (false, false) => "Nothing to undo. Changes can be undone until time moves on.",
                };
                if action(b, "icon.ui.undo", "Undo", undo_tip, !can_undo, None).clicked {
                    ui.ask(|h| h.undo());
                }
                let redo_tip = if can_redo { "Redo what you undid (Ctrl+Shift+Z / Cmd+Shift+Z)" } else { "Nothing to redo" };
                if action(b, "build.redo", "Redo", redo_tip, !can_redo, None).clicked {
                    ui.ask(|h| h.redo());
                }
                if !land {
                    let tip = "Eyedropper (E, or hold Alt): click a wall, floor, door, window or object to build or buy more of the same";
                    let on = g.build.eyedropper;
                    if action(b, "icon.ui.eyedropper", "Eyedropper", tip, false, Some(on)).clicked {
                        ui.ask(|h| h.toggle_eyedropper());
                    }
                }
            });
        });
        if !folded {
            if land {
                // (Land's brushes as tall as they are: no Build tab to switch to, so no room to keep.)
                b.with(El::column().key("drawer").w_full(), |b| body(b, ui));
            } else {
                // Every tab's body in the same room, so switching tabs doesn't move the dock: more scrolls, less leaves space.
                b.scroll(El::column().key("drawer").w_full().h(DOCK_BODY), |b| body(b, ui));
            }
        }
    });
    // A first-use tip, above the dock until it is dismissed.
    if let (Some((id, words)), Some(rect)) = (tip, response.rect)
        && !v.tips_seen.iter().any(|s| s == id)
        && !ui.tips.iter().any(|s| s == id)
    {
        first_tip(b, ui, id, words, rect);
    }
    ui.dock_rect = response.rect;
    // Coming onto the dock (or below it) opens it while something is in hand; leaving it folds it again.
    if let Some(rect) = response.rect {
        let p = b.pointer();
        let inside =
            p[0] >= rect[0] && p[0] <= rect[0] + rect[2] && p[1] >= rect[1] && p[1] <= canvas[1];
        if inside != ui.over {
            ui.over = inside;
            b.ui.invalidate();
        }
    }
    response.rect
}

/// The dock's tabs (`BuildTabs`): a narrow dock shows the icons alone. Land is reached from the top bar's
/// mode switch instead.
fn tabs(b: &mut Build, ui: &mut BuildUi, g: &Game) {
    const TABS: [(BuildTab, &str, &str, &str); 3] = [
        (
            BuildTab::Furnish,
            "icon.ui.buy",
            "Furnish",
            "Furnish (V): buy, move, upgrade and sell furniture",
        ),
        (
            BuildTab::Build,
            "icon.ui.build",
            "Construct",
            "Construct (C): walls, rooms, fences, gates, paint, floors, doors, windows, stairs, the roof and blueprints",
        ),
        (
            BuildTab::Home,
            "icon.ui.home",
            "Home",
            "Home (O): the rooms and how they're doing, what's broken, and the family",
        ),
    ];
    let narrow = b.canvas()[0] - 2.0 * EDGE < 820.0;
    let group = El::row()
        .key("tabs")
        .gap(2.0)
        .pad(3.0)
        .fixed()
        .bg(HAIRLINE, RADIUS_MD)
        .role("tablist")
        .named("Build mode");
    b.with(group, |b| {
        for (tab, icon, label, tip) in TABS {
            let active = g.build.build_tab == tab;
            let tab_accent = if tab == BuildTab::Build {
                BUILD
            } else {
                ACCENT
            };
            let ink = if active { tab_accent } else { TEXT_MUTED };
            let mut el = El::row()
                .key(label)
                .gap(6.0)
                .h(30.0)
                .pad_xy(if narrow { 9.0 } else { 13.0 }, 0.0)
                .align(AlignItems::CENTER)
                .fixed()
                .access(Kind::Button, label)
                .role("tab")
                .attr("aria-selected", active.to_string())
                .tip(tip)
                .sense(FOCUSABLE);
            if active {
                el = el.look(Look::fill(SURFACE, RADIUS_SM).shadow(SHADOW_SM));
            }
            if narrow {
                el = el.named(label);
            }
            let r = b.with(el, |b| {
                b.icon(icon, 15.0, ink);
                if !narrow {
                    b.add(El::text(label, Style::new(13.0, 650), ink));
                }
            });
            if r.clicked && !active {
                ui.ask(move |h| h.set_build_tab(tab));
            }
        }
    });
}

/// One of the dock's small square buttons (`.action`).
fn action(
    b: &mut Build,
    icon: &str,
    name: &str,
    tip: &str,
    disabled: bool,
    pressed: Option<bool>,
) -> Response {
    let id = b.id_of(name);
    let (hovered, _) = b.held(id);
    let lit = pressed == Some(true) || (hovered && !disabled);
    let ink = if lit { ACCENT } else { TEXT_MUTED };
    let mut el = El::row()
        .key(name)
        .size(30.0, 30.0)
        .center()
        .fixed()
        .bg(if lit { ACCENT_SOFT } else { CLEAR }, RADIUS_SM)
        .access(Kind::Button, "")
        .named(name)
        .tip(tip);
    if let Some(p) = pressed {
        el = el.attr("aria-pressed", p.to_string());
    }
    el = if disabled {
        el.attr("disabled", "").opacity(0.4)
    } else {
        el.sense(FOCUSABLE)
    };
    b.with(el, |b| b.icon(icon, 15.0, ink))
}

/// A tip the first time a panel opens, until it is dismissed (`FirstTip`): above the dock.
fn first_tip(b: &mut Build, ui: &mut BuildUi, id: &str, words: &str, dock: [f32; 4]) {
    let canvas = b.canvas();
    let el = El::row()
        .key(("tip", id))
        .absolute(Some(dock[0]), None, None, Some(canvas[1] - dock[1] + 8.0))
        .max_w(dock[2].min(560.0))
        .gap(10.0)
        .pad_xy(12.0, 10.0)
        .align(AlignItems::CENTER)
        .look(glass())
        .role("complementary")
        .named("Tip")
        .sense(sense::CLICK)
        .enter(Move::RISE);
    b.with(el, |b| {
        b.icon("icon.ui.info", 18.0, ACCENT);
        b.add(El::text(words, SMALL, TEXT).wrapped().grow().leading(1.45));
        if b.button(Button::new("Got it").tone(Tone::Plain)).clicked {
            ui.tips.push(id.to_string());
            b.ui.invalidate();
        }
    });
}

/// "$1,250" in the content's currency.
fn cash(v: &View, amount: f64) -> String {
    money(amount, &v.content.economy.currency)
}

/// The tag beside the pointer over the lot (`BuyFx`): what a click does and costs, red where it can't; it shakes
/// when a placing is refused.
fn tag(b: &mut Build, ui: &mut BuildUi, v: &View, at: [f32; 2], now: f64) {
    let g = v.game;
    if g.build.place_refused != ui.refused.0 {
        ui.refused = (g.build.place_refused, now + 480.0);
    }
    let Some(t) = words::tag(g, v.content) else {
        return;
    };
    let shake = if now < ui.refused.1 && !v.reduced_motion {
        (((ui.refused.1 - now) / 30.0).sin() * 4.0) as f32
    } else {
        0.0
    };
    let fill = if t.bad {
        rgb(0xfdeceb, 0.96)
    } else {
        rgb(0xffffff, 0.94)
    };
    let el = El::column()
        .key("tag")
        .absolute(Some(at[0] + 18.0 + shake), Some(at[1] + 14.0), None, None)
        .gap(1.0)
        .pad_xy(10.0, 6.0)
        .fixed()
        .look(
            Look::fill(fill, RADIUS_SM)
                .border(
                    1.0,
                    if t.bad {
                        crate::paint::faded(BAD, 0.35)
                    } else {
                        GLASS_BORDER
                    },
                )
                .shadow(SHADOW_SM),
        )
        .role("status")
        .named(
            &[Some(t.text.as_str()), t.sub.as_deref(), t.keys.as_deref()]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" · "),
        )
        .attr("data-tag", "")
        .through();
    b.with(el, |b| {
        b.add(
            El::text(
                &t.text,
                Style::new(13.0, 700),
                if t.bad { BAD } else { TEXT_STRONG },
            )
            .tabular(),
        );
        if let Some(sub) = &t.sub {
            b.add(El::text(
                sub,
                Style {
                    weight: 600,
                    ..SMALL
                },
                if t.bad { BAD } else { TEXT_MUTED },
            ));
        }
        if let Some(keys) = &t.keys {
            b.add(El::text(keys, Style::new(11.0, 500), TEXT_MUTED));
        }
    });
}

/// The money each purchase or sale moved, floating up from where it happened (staying put with reduced motion).
fn floats(b: &mut Build, ui: &BuildUi, v: &View, now: f64) {
    let still = v.reduced_motion;
    for f in &ui.floats.shown {
        let Some([x, y]) = f.at else { continue };
        let along = (1.0 - (f.until - now) / 1400.0).clamp(0.0, 1.0) as f32;
        let rise = if still { 0.0 } else { -40.0 * along };
        let ink = if f.amount > 0.0 { GOOD } else { BAD };
        let el = El::text(
            &words::money_change(f.amount, &v.content.economy.currency),
            Style::new(15.0, 750),
            ink,
        )
        .key(("float", f.id))
        .absolute(
            Some(x as f32 - 20.0),
            Some(y as f32 - 24.0 + rise),
            None,
            None,
        )
        .opacity(1.0 - along * along)
        .tabular()
        .through();
        b.add(el);
    }
}

/// A surface row for a tool's looks (`.row`).
fn row(b: &mut Build, key: &str, inside: impl FnOnce(&mut Build)) {
    let el = El::row()
        .key(key)
        .gap(10.0)
        .pad_xy(10.0, 8.0)
        .align(AlignItems::CENTER)
        .w_full()
        .min_w(0.0)
        .look(Look::fill(SURFACE, RADIUS_SM).border(1.0, HAIRLINE));
    b.with(el, inside);
}
