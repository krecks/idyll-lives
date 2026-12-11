//! The HUD over a game in Live mode: the top bar, the place pill, the household strip, the resident's panel and its tabs, the pie and social
//! menus, the feed and the journal, walk mode's chat, the town map and the job board. The town view's tags, side
//! cards and pin are `screens::town`.
//!
//! The panels are functions of the game's state (`View`: `client_logic::game_state::Game` with the content and
//! what the picture says); what a press does is queued as a `Cmd` and run on the game (`Play`: the session) by the
//! app between builds, so the build after a press already shows it. What the HUD keeps of its own (a tab, a filter,
//! the map's zoom, the polls and their counts) is `Hud`.
//!
//! The HUD's cost rules are kept here and counted (`Counts`, `__gameStats().hud`):
//! the place pill is looked up every 300 ms, the town map's dots twice a second while it is open, its camera marker
//! moves only past 0.25 m; the town tags lay out only when something they read changed and measure a tag's words
//! only when they change; the quiet HUD builds nothing while it is quiet.

mod feed;
mod job_board;
mod menus;
mod sim_panel;
mod strip;
mod tabs;
mod top_bar;
mod town_map;
mod walk;

#[cfg(test)]
mod tests;

pub use feed::{story_icon, story_text};
pub use job_board::JobBoard;
pub use town_map::{MAP_IMAGE, MapState};

/// The painter's image of the residents' portraits (the renderer's atlas).
pub const PORTRAITS_IMAGE: u32 = 0x4000_0003;

use crate::a11y::Kind;
use crate::kit::theme::*;
use crate::kit::{Build, El, Response};
use crate::layout::sense;
use crate::layout::taffy::{Dimension, LengthPercentageAuto};
use crate::paint::{Color, faded, rgb};
use crate::text::Style;
use client_base::content_index::Content;
use client_base::protocol_ui::SimView;
use client_base::settings::{Settings, VoiceWriter};
use client_logic::format::{clock, money};
use client_logic::game_controls::GameControls;
use client_logic::game_state::{Game, GameMode, MoneyFloats, TownHud, TownMap};
use client_logic::place::{Lots, PlaceArea, PlaceHousehold, place_at};
use std::sync::Arc;

/// What the HUD asks of the game: its controls, and its state where a panel writes it. The session implements it.
pub trait Play: GameControls {
    fn game_mut(&mut self) -> &mut Game;
    fn town_hud_mut(&mut self) -> &mut TownHud;
    fn town_map_mut(&mut self) -> &mut TownMap;
    /// The camera glides to (x, z), to `radius` m out, landing on resident `select` (`townView.goTo`).
    fn glide(&mut self, x: f64, z: f64, radius: Option<f64>, select: Option<f64>);
}

/// A press's work on the game, run by the app before the next build.
pub type Cmd = Box<dyn FnOnce(&mut dyn Play)>;

/// A resident on the town map (the session's `MapDot`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dot {
    pub x: f64,
    pub z: f64,
    pub mine: bool,
}

/// What the picture says this frame: where the camera looks, how far into the town view, and where a world point
/// is drawn.
pub struct Picture<'a> {
    /// The camera's target (x, z) and its distance (m).
    pub target: [f64; 2],
    pub radius: f64,
    /// The town view's blend (0: the play view).
    pub blend: f64,
    /// A world point on the canvas (CSS pixels; None: behind the camera).
    pub project: &'a dyn Fn(f64, f64, f64) -> Option<[f64; 2]>,
    /// Where resident `id` is drawn (x, y, z; None: nowhere to be seen).
    pub spot: &'a dyn Fn(f64) -> Option<[f64; 3]>,
    /// The ground's height at (x, z).
    pub ground: &'a dyn Fn(f64, f64) -> f64,
    /// Where resident `id`'s portrait is in `PORTRAITS_IMAGE` (left, top, right, bottom), once drawn; asking for
    /// one that is not asks for it to be drawn.
    pub portrait: &'a dyn Fn(f64) -> Option<[f32; 4]>,
    /// CSS pixels an interface pixel (the Interface setting), and the canvas in interface pixels.
    pub scale: f32,
    pub canvas: [f32; 2],
}

/// What a build reads.
pub struct View<'a> {
    pub game: &'a Game,
    pub content: &'a Content,
    pub town_hud: &'a TownHud,
    pub town_map: &'a TownMap,
    pub settings: &'a Settings,
    pub picture: &'a Picture<'a>,
    /// The tag menu's filters (`TAG_ORDER`), as the player's prefs keep them.
    pub filters: [bool; 5],
}

impl View<'_> {
    pub fn time(&self, minute: f64) -> String {
        clock(minute, self.settings.clock24h)
    }

    pub fn money(&self, amount: f64) -> String {
        money(amount, &self.content.economy.currency)
    }

    pub fn lots(&self) -> Lots<'_> {
        Lots {
            plots: &self.game.place.plots,
            flats: Some(&self.game.place.flats),
        }
    }

    pub fn households(&self) -> Vec<PlaceHousehold> {
        self.game
            .people
            .households
            .iter()
            .map(|h| PlaceHousehold {
                name: h.name.clone(),
                plot: h.plot,
            })
            .collect()
    }

    /// The resident's name as the roster has it.
    pub fn name_of(&self, id: f64) -> Option<&str> {
        self.game
            .people
            .roster
            .iter()
            .find(|r| r.id == id)
            .map(|r| r.name.as_str())
    }

    /// Whether `household` is the player's.
    pub fn players(&self, household: f64) -> bool {
        household >= 0.0
            && self
                .game
                .people
                .households
                .get(household as usize)
                .is_some_and(|h| h.player)
    }

    /// The home's plot.
    pub fn home(&self) -> Option<f64> {
        self.game.people.home_plot()
    }

    /// Typed talk is answered by the language model (Settings: voices, lines by the model).
    pub fn llm_chosen(&self) -> bool {
        self.settings.voices && self.settings.voice_writer == VoiceWriter::Llm
    }

    /// The household's residents in town (`game.sims` of the player's household).
    pub fn members(&self) -> Vec<&Arc<SimView>> {
        self.game
            .people
            .sims
            .iter()
            .filter(|s| self.players(s.household))
            .collect()
    }

    /// The town's areas (a big world's hamlets).
    pub fn areas(&self) -> Vec<PlaceArea> {
        self.town_map
            .world
            .as_ref()
            .and_then(|w| w.meta.as_ref())
            .and_then(|m| m.areas.as_ref())
            .map(|areas| {
                areas
                    .iter()
                    .map(|a| PlaceArea {
                        name: a.name.clone(),
                        x: a.x,
                        z: a.z,
                        w: a.w,
                        d: a.d,
                    })
                    .collect()
            })
            .unwrap_or_default()
    }
}

/// The HUD's cost rules, counted (`__gameStats().hud`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Counts {
    /// The place pill looked up (every 300 ms in Live).
    pub place_polls: u32,
    /// The town map's dots asked for (twice a second while it is open).
    pub map_dots: u32,
    /// The map's camera marker moved (past 0.25 m), and the frames it stayed.
    pub camera_moves: u32,
    pub camera_still: u32,
    /// The town tags laid out, the frames they kept the last layout, and their words measured.
    pub tag_layouts: u32,
    pub tag_skips: u32,
    pub tag_measures: u32,
    /// Builds of the HUD, and those while it was quiet (it builds nothing inside then).
    pub builds: u32,
    pub quiet_builds: u32,
}

/// The place pill is looked up this often (ms), the map's dots this often while it is open, and the camera marker
/// moves past this much (m).
pub const PLACE_POLL_MS: f64 = 300.0;
pub const DOTS_MS: f64 = 500.0;
pub const CAMERA_STEP: f64 = 0.25;

/// Where the panels under the top bar start (`--top`: the edge, the bar's 44 px, the gap).
pub const TOP: f32 = EDGE + 44.0 + GAP;

/// What the HUD keeps between frames.
pub struct Hud {
    cmds: Vec<Cmd>,
    pub counts: Counts,
    /// The funds' changes floating off (`MoneyFloats`, 1.6 s, three at once).
    floats: MoneyFloats,
    /// The place pill's words and when it is next looked up.
    place: String,
    place_at: f64,
    /// The resident's panel's tab, people filter, phone filter, the journal's filter (milestones only).
    sim_tab: &'static str,
    people_query: String,
    phone_query: String,
    journal_milestones: bool,
    /// The phone tab's action under the pointer (action, contact).
    phone_hover: Option<(usize, f64)>,
    /// Walk mode's chat: its lines (who, words), what is being typed, the answer awaited (its number), with whom.
    chat: Vec<(String, String)>,
    words: String,
    waiting: Option<u32>,
    chat_with: Option<f64>,
    pub job_board: JobBoard,
    pub map: MapState,
    /// The town view's tags (`screens::town`), and the tag menu's filters toggled (the app keeps them).
    pub tags: crate::screens::town::Tags,
    tag_toggles: Vec<&'static str>,
    /// The funds changed in Live: money came (true) or went, for its sound.
    coin: Option<bool>,
    /// The frame's clock (ms).
    now: f64,
}

impl Default for Hud {
    fn default() -> Hud {
        Hud {
            cmds: Vec::new(),
            counts: Counts::default(),
            floats: MoneyFloats::new(1600.0, 3),
            place: String::new(),
            place_at: f64::NEG_INFINITY,
            sim_tab: "Now",
            people_query: String::new(),
            phone_query: String::new(),
            journal_milestones: false,
            phone_hover: None,
            chat: Vec::new(),
            words: String::new(),
            waiting: None,
            chat_with: None,
            job_board: JobBoard::default(),
            map: MapState::default(),
            tags: Default::default(),
            tag_toggles: Vec::new(),
            coin: None,
            now: 0.0,
        }
    }
}

impl Hud {
    /// Queues a press's work on the game.
    pub fn act(&mut self, cmd: impl FnOnce(&mut dyn Play) + 'static) {
        self.cmds.push(Box::new(cmd));
    }

    /// Whether presses wait to be run on the game.
    pub fn acted(&self) -> bool {
        !self.cmds.is_empty()
    }

    /// Runs the queued work on the game.
    pub fn run(&mut self, play: &mut dyn Play) {
        for cmd in std::mem::take(&mut self.cmds) {
            cmd(play);
        }
    }

    /// A filter of the tag menu toggled.
    pub(crate) fn toggle_tag(&mut self, kind: &'static str) {
        self.tag_toggles.push(kind);
    }

    /// The tag menu's filters toggled since the last call (the app writes them to the prefs).
    pub fn take_tag_toggles(&mut self) -> Vec<&'static str> {
        std::mem::take(&mut self.tag_toggles)
    }

    /// Money came (true) or went since the last call: the app plays `moneyIn` or `moneyOut`.
    pub fn take_coin(&mut self) -> Option<bool> {
        self.coin.take()
    }

    /// The HUD's frame before it is built: the polls, the floats, the chat's answer, the town tags. Whether what
    /// it shows changed (build again). `measure`: words' width (px) at a size and weight.
    pub fn tick(
        &mut self,
        now: f64,
        v: &View,
        measure: &mut dyn FnMut(&str, f32, u16) -> f32,
    ) -> bool {
        self.now = now;
        let g = v.game;
        let live = g.live.mode == GameMode::Live;
        let mut changed = false;
        // (A change of the funds floats off in Live, not in a Creative game.)
        let amount = self
            .floats
            .note(g.people.funds, live && !g.place.creative, None, now);
        if amount != 0.0 {
            self.coin = Some(amount > 0.0);
            changed = true;
        }
        changed |= self.floats.tick(now) || !self.floats.shown.is_empty();
        if live && now >= self.place_at {
            self.place_at = now + PLACE_POLL_MS;
            self.counts.place_polls += 1;
            let [x, z] = v.picture.target;
            let text = place_at(x, z, &g.place.plots, &v.households(), &v.areas());
            if text != self.place {
                self.place = text;
                changed = true;
            }
        }
        changed |= self.map.tick(v, &mut self.counts);
        changed |= self.tags.frame(v, &mut self.counts, v.filters, measure);
        // (The chat's answer came: a line of theirs.)
        if let (Some(asked), (n, Some(reply))) = (self.waiting, &g.live.talk_reply)
            && *n == asked
        {
            self.waiting = None;
            let them = first_name(v, g.people.talk_with);
            let line = reply
                .clone()
                .unwrap_or_else(|| format!("({them} says nothing.)"));
            self.chat.push((them, line));
            changed = true;
        }
        // (Each chat starts afresh.)
        if g.people.talk_with != self.chat_with {
            self.chat_with = g.people.talk_with;
            self.chat.clear();
            self.words.clear();
            self.waiting = None;
            changed = true;
        }
        changed
    }

    /// Whether frames must keep coming: a float rising, the town tags following the picture.
    pub fn pending(&self) -> bool {
        !self.floats.shown.is_empty() || self.tags.live()
    }

    /// Whether the town map wants its dots now (twice a second while it is open): the app then hands them in.
    pub fn dots_due(&self, now: f64, game: &Game) -> bool {
        self.map.dots_due(now, game)
    }

    pub fn set_dots(&mut self, now: f64, dots: Vec<Dot>) {
        self.counts.map_dots += 1;
        self.map.set_dots(now, dots);
    }
}

/// The icons the HUD shows (asset keys), its own and those the content names: the app fetches them.
pub fn icons(content: &Content) -> Vec<String> {
    let mut all: Vec<String> = [
        "icon.ui.pause",
        "icon.ui.speed1",
        "icon.ui.speed2",
        "icon.ui.speed3",
        "icon.ui.speed4",
        "icon.ui.live",
        "icon.ui.build",
        "icon.ui.calendar",
        "icon.ui.journal",
        "icon.ui.town",
        "icon.ui.funds",
        "icon.ui.back",
        "icon.ui.wallsUp",
        "icon.ui.wallsDown",
        "icon.ui.menu",
        "icon.ui.close",
        "icon.ui.plus",
        "icon.ui.follow",
        "icon.ui.move",
        "icon.ui.voice",
        "icon.ui.home",
        "icon.ui.phone",
        "icon.ui.career",
        "icon.ui.skills",
        "icon.need.social",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    all.extend(feed::story_icons(content));
    all.extend(content.needs.iter().map(|n| n.icon.clone()));
    all.extend(content.traits.iter().map(|n| n.icon.clone()));
    all.extend(content.perks.iter().map(|n| n.icon.clone()));
    all.extend(content.emotions.iter().map(|n| n.icon.clone()));
    all.extend(content.socials.iter().map(|n| n.icon.clone()));
    all.extend(content.career_categories.iter().map(|n| n.icon.clone()));
    all.extend(content.phone_actions.iter().filter_map(|n| n.icon.clone()));
    all.retain(|i| !i.is_empty());
    all.sort();
    all.dedup();
    all
}

/// A resident's first name.
fn first_name(v: &View, id: Option<f64>) -> String {
    id.and_then(|id| v.name_of(id))
        .and_then(|n| n.split_whitespace().next())
        .unwrap_or("")
        .to_string()
}

/// The HUD for this frame: the town view's tags under everything, then the panels.
pub fn hud(b: &mut Build, h: &mut Hud, v: &View) {
    let g = v.game;
    let quiet = g.live.watching && v.settings.hide_hud_while_watching && !g.live.hud_awake;
    let live = g.live.mode == GameMode::Live;
    h.counts.builds += 1;
    if quiet {
        h.counts.quiet_builds += 1;
    }
    // (The root the tools wait for, `.hud-root`: the game's interface is up. Quiet, it holds nothing.)
    let root = El::new()
        .key("hud")
        .cover()
        .access(Kind::Box, "")
        .class(if quiet { "hud-root quiet" } else { "hud-root" });
    b.with(root, |b| {
        if quiet {
            return;
        }
        crate::screens::town::tags(b, h, v);
        if live {
            crate::screens::town::chosen_pin(b, h, v);
        }
        top_bar::top_bar(b, h, v);
        if live {
            crate::screens::town::side(b, h, v);
            place_pill(b, h, v);
            strip::strip(b, h, v);
            sim_panel::panel(b, h, v);
            feed::journal(b, h, v);
            feed::feed(b, h, v);
        }
        menus::pie(b, h, v);
        menus::social(b, h, v);
        walk::walk(b, h, v);
        town_map::town(b, h, v);
        job_board::board(b, h, v);
    });
}

/// Live: where the camera is, under the top bar — only shown when looking away from home so the home viewport stays
/// unobstructed (the top-left island already names your household).
fn place_pill(b: &mut Build, h: &Hud, v: &View) {
    if h.place.is_empty() {
        return;
    }
    let [x, z] = v.picture.target;
    // (By the home's plot, where the camera is: a flat's `home_area` is in lot tiles, its storey's rows down the lot.)
    let g = v.game;
    let home = g
        .people
        .home_plot()
        .and_then(|p| g.place.plots.iter().find(|i| i.id == p))
        .map(|p| client_logic::game_state::Area {
            x: p.x,
            z: p.z,
            w: p.w,
            d: p.d,
        })
        .or(g.place.home_area);
    if home.is_some_and(|home| home.contains(x, z, 6.0)) {
        return;
    }
    let canvas = b.canvas();
    let width = b.rect(b.id_of("place")).map_or(160.0, |r| r[2]);
    let mut look = glass();
    look.radius = RADIUS_PILL;
    let pill = El::text(&h.place, Style::new(12.0, 600), TEXT)
        .key("place")
        .pad_xy(12.0, 5.0)
        .absolute(Some((canvas[0] - width) / 2.0), Some(TOP), None, None)
        .look(look)
        .through()
        .access(Kind::Box, "")
        .class("place");
    b.add(pill);
}

/// `needColor`'s three colours.
pub fn need_ink(value: f64) -> Color {
    match client_logic::format::need_color(value) {
        "var(--good)" => GOOD,
        "var(--warn)" => WARN,
        _ => BAD,
    }
}

/// A square icon button of the HUD (`.tool`, `.icon-btn`): its drawing, its accessible name, its tooltip, lit when
/// `active`, `aria-pressed` when `pressed` is given.
#[allow(clippy::too_many_arguments)]
pub(crate) fn tool(
    b: &mut Build,
    icon: &str,
    name: &str,
    tip: &str,
    active: bool,
    pressed: Option<bool>,
    disabled: bool,
    size: f32,
) -> Response {
    let id = b.id_of(("tool", name));
    let (hovered, _) = b.held(id);
    let lit = b.tween_of(
        id,
        "lit",
        f32::from(u8::from(active || (hovered && !disabled))),
        FAST,
    );
    let ink = mix(TEXT_MUTED, ACCENT, lit);
    let mut el = El::new()
        .key(("tool", name))
        .size(size, size)
        .fixed()
        .center()
        .bg(faded(ACCENT_SOFT, lit), RADIUS_SM)
        .access(Kind::Button, "")
        .named(name);
    if !tip.is_empty() {
        el = el.tip(tip);
    }
    if let Some(p) = pressed {
        el = el.attr("aria-pressed", p.to_string());
    }
    el = if disabled {
        el.attr("disabled", "").opacity(0.4)
    } else {
        el.sense(sense::CLICK | sense::HOVER | sense::FOCUS)
    };
    let drawing = b.ui.drawings.named(icon);
    b.with(el, |b| {
        if let Some(d) = drawing {
            b.add(El::icon(d, (size * 0.56).round(), ink));
        }
    })
}

/// A resident's face: their portrait from the renderer's atlas (`PORTRAITS_IMAGE`), ringed in `ring`; their
/// initials until it is drawn, or when their look is not known.
pub(crate) fn face(b: &mut Build, v: &View, id: f64, name: &str, ring: Option<Color>, size: f32) {
    portrait(b, (v.picture.portrait)(id), name, ring, size);
}

/// A face: the portrait at `uv` in `PORTRAITS_IMAGE`, else the initials of `name`.
pub(crate) fn portrait(
    b: &mut Build,
    portrait: Option<[f32; 4]>,
    name: &str,
    ring: Option<Color>,
    size: f32,
) {
    portrait_on(b, portrait, name, ring, size, SURFACE_MUTED);
}

/// `portrait` over `under` (what shows round the drawn face).
pub(crate) fn portrait_on(
    b: &mut Build,
    portrait: Option<[f32; 4]>,
    name: &str,
    ring: Option<Color>,
    size: f32,
    under: Color,
) {
    let mut el = El::new().size(size, size).fixed().center().bg(
        if portrait.is_some() {
            under
        } else {
            rgb(0x8b95ad, 1.0)
        },
        size / 2.0,
    );
    if let Some(ring) = ring {
        el = el.border(2.0, ring);
    }
    b.with(el, |b| match portrait {
        Some(uv) => {
            // A face drawn while this one is shown fades in; one built again (a panel, card or list it is in made
            // anew) with its picture already drawn shows it at once.
            let shown = b.rect(b.id()).is_some();
            // (Inside the ring.)
            let side = if ring.is_some() { size - 4.0 } else { size };
            // (Keyed apart from the initials, so a picture that comes is a new element and fades in.)
            let mut img = El::new().key("face").size(side, side).fixed();
            img.look = crate::layout::Look {
                paint: crate::layout::Paint::Image {
                    id: PORTRAITS_IMAGE,
                    uv,
                },
                color: [1.0; 4],
                radius: side / 2.0,
                ..crate::layout::Look::NONE
            };
            b.add(if shown {
                img.enter(crate::kit::Move::FADE.over(260.0))
            } else {
                img
            });
        }
        None => {
            let initials: String = name
                .split_whitespace()
                .filter_map(|w| w.chars().next())
                .take(2)
                .collect();
            b.add(El::text(
                &initials,
                Style::new((size * 0.36).round(), 700),
                TEXT_INVERSE,
            ));
        }
    });
}

/// A thin bar (a meter): `value` 0 to 1 filled in `color`.
pub(crate) fn bar(b: &mut Build, value: f64, color: Color, height: f32) {
    b.with(
        El::new()
            .h(height)
            .w_full()
            .bg(HAIRLINE, height / 2.0)
            .clip(),
        |b| {
            let share = value.clamp(0.0, 1.0) as f32;
            b.add(
                El::new()
                    .h(height)
                    .style(|s| s.size.width = Dimension::percent(share))
                    .bg(color, height / 2.0),
            );
        },
    );
}

/// A friendship's track from −100 to 100 round its middle, or a romance's from 0 (`.track .fill`).
pub(crate) fn rel_track(b: &mut Build, v: f64, love: bool) {
    let (from, share, color) = if love {
        (0.0, (v / 100.0).clamp(0.0, 1.0), rgb(0xe8749a, 1.0))
    } else if v >= 0.0 {
        (0.5, (v / 200.0).clamp(0.0, 0.5), GOOD)
    } else {
        (
            0.5 + (v / 200.0).max(-0.5),
            (-v / 200.0).clamp(0.0, 0.5),
            BAD,
        )
    };
    b.with(El::new().h(5.0).w_full().bg(HAIRLINE, 3.0).clip(), |b| {
        b.add(
            El::new()
                .h(5.0)
                .absolute(None, Some(0.0), None, None)
                .style(|s| {
                    s.inset.left = LengthPercentageAuto::percent(from as f32);
                    s.size.width = Dimension::percent(share as f32);
                })
                .bg(color, 3.0),
        );
    });
}

/// Words in the muted colour.
pub(crate) fn muted(b: &mut Build, words: &str, size: f32) {
    b.add(El::text(words, Style::new(size, 400), TEXT_MUTED).wrapped());
}

/// Words in the muted colour at 500 (the career tab's `.muted`).
pub(crate) fn muted_500(b: &mut Build, words: &str, size: f32) {
    b.add(El::text(words, Style::new(size, 500), TEXT_MUTED).wrapped());
}

/// What `way_text` reads of a resident.
pub(crate) fn sim_way(s: &SimView) -> client_logic::place::SimWay {
    use client_base::protocol_ui::RideTo;
    use client_logic::place::{SimRide, SimRideTo, SimTrip, SimWay};
    SimWay {
        trip: s.trip.as_ref().map(|t| SimTrip { to: t.to, at: t.at }),
        ride: s.ride.as_ref().map(|r| SimRide {
            kind: r.kind,
            to: match r.to {
                RideTo::Work => SimRideTo::Work,
                RideTo::School => SimRideTo::School,
                RideTo::Out => SimRideTo::Out,
                RideTo::Home => SimRideTo::Home,
            },
        }),
        taxi: sim_taxi(s),
        job: s.job.is_some(),
    }
}

/// The resident's work taxi as the words read it.
pub(crate) fn sim_taxi(s: &SimView) -> Option<client_logic::place::SimTaxi> {
    use client_base::protocol_ui::TaxiState;
    use client_logic::place::{SimTaxi, SimTaxiState};
    s.taxi.as_ref().map(|t| SimTaxi {
        state: match t.state {
            TaxiState::Wait => SimTaxiState::Wait,
            TaxiState::Work => SimTaxiState::Work,
            TaxiState::Home => SimTaxiState::Home,
        },
        at: t.at,
    })
}
