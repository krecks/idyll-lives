//! New game (RUST-PLAN.md 4.3 "New game", U-07; today's `SetupShell`, `CreateLand`, `CreateLayout`, `CreateTown`,
//! `ChooseHousehold`, `ChooseHome`): the five steps in one frame. A slim panel down the left (a head with the way
//! back, the step and what names the world, then its choices, scrolling when they do not fit), the world in the rest
//! of the screen, the way on at its top right, the world in figures at its top left, the making panel over it while
//! a world is made, and in step 4 the households to play down its right.
//!
//! The screens are functions of `Setup`, the state they show. The worlds themselves (the drafts, the town worker's
//! jobs, the people) are the app's (`client/app/src/main_loop/setup.rs`): it fills `Setup` with what each step shows,
//! already in words, and does what the player asked (`Setup::asks`). The mirror's classes are today's, so the tools'
//! selectors (`create.mjs`, `land.mjs`) find the same elements.

mod create;
#[cfg(test)]
mod tests;

pub use create::{CREATOR_IMAGE, Creator};

use crate::a11y::Kind;
use crate::kit::path::{self, Drawing, Ink, Shape};
use crate::kit::theme::*;
use crate::kit::widgets::FOCUSABLE;
use crate::kit::{Build, Button, El, Field, Move, Tone};
use crate::layout::taffy::{AlignItems, AlignSelf, Dimension, JustifyContent};
use crate::layout::{Look, Paint, sense};
use crate::paint::{Color, rgb};
use crate::text::{Flow, Style, Text};

/// The step on screen (`app.screen`'s five New game screens).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Step {
    #[default]
    Land,
    Streets,
    Town,
    Household,
    Home,
}

impl Step {
    /// Its number, from 1.
    pub fn number(self) -> usize {
        self as usize + 1
    }
}

/// A world being made (`SetupShell`'s `Making`): the panel's title, its parts in order (key, label), the keys of
/// those done so far (they may tick off in any order).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Making {
    pub title: String,
    pub steps: Vec<(&'static str, &'static str)>,
    pub done: Vec<&'static str>,
}

/// A row of choices (`Segmented`): its key and label, each choice's words and whether it is ruled out, the one chosen.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Choices {
    pub key: &'static str,
    pub label: &'static str,
    pub options: Vec<(&'static str, bool)>,
    pub chosen: usize,
}

/// A resident on a card: their name, "Ben, 34", their first two traits, their face in `PORTRAITS_IMAGE` once drawn.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Member {
    pub name: String,
    pub who: String,
    pub traits: String,
    pub face: Option<[f32; 4]>,
}

/// A household offered in step 4 (`ChooseHousehold`'s card): its home's key (`homeKey`), name, street and place, its
/// price band (1 to 3 coins, in words), its members.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Offer {
    pub key: String,
    pub name: String,
    pub street: String,
    pub place: String,
    pub village: bool,
    pub band: Option<(u8, String)>,
    pub members: Vec<Member>,
}

/// Step 5 as `ChooseHome` shows it: whose, where they live, the home chosen (their own, or one for sale), the homes to
/// choose from.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Home {
    pub family: String,
    pub members: Vec<Member>,
    /// "Living at 4 Mill Lane".
    pub living: String,
    /// The home chosen: its place, its name, what it is ("A flat · Floor 1", the house's kind) and a line of words.
    pub area: String,
    pub house: String,
    pub price: String,
    pub what: String,
    /// Its figures (label, value: bedrooms, price, saved, to spend), a warning (too dear), what moving does.
    pub lines: Vec<(String, String)>,
    pub warn: String,
    pub note: String,
    /// The household stays in its own home.
    pub staying: bool,
    /// The homes to choose from (`ChooseHome`'s list), and the one chosen (its key).
    pub rows: Vec<HomeRow>,
    pub chosen: String,
}

/// A home in step 5's list: its key, the building whose flats it is among (a header over the first of them), its
/// line and the words under it, its price, whether it is beyond the household's savings, whether it is theirs.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HomeRow {
    pub key: String,
    pub building: Option<String>,
    pub title: String,
    pub sub: String,
    pub price: String,
    pub dear: bool,
    pub own: bool,
}

/// A tag over a lot of the stage's town (`TownStage`'s `LotLabel`, placed): its plot, words, kind (`home`, `sale`,
/// `park`, `mine`: its dot's colour), where its stem stands (interface px), and whether its lot is the one chosen.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StageTag {
    pub plot: usize,
    pub title: String,
    pub sub: String,
    pub kind: &'static str,
    pub at: [f32; 2],
    pub selected: bool,
}

/// Step 1's "Shape the land" (`CreateLand`'s Shape panel, `LandPalette`): whether it is up, the land surveyed for
/// the brushes yet, the brush in hand, the editor's stacks and whether the land differs from the land surveyed, why the
/// last stroke stopped (None: the tool's own line), "Reset the land" asked.
#[derive(Clone, Debug, PartialEq)]
pub struct Shaping {
    pub on: bool,
    pub ready: bool,
    pub brush: client_logic::land_tools::BrushState,
    pub can_undo: bool,
    pub can_redo: bool,
    pub can_reset: bool,
    pub hint: Option<String>,
    pub confirming: bool,
    /// A mountain's ghost while it is dragged out (SVG path data, CSS px; empty: none).
    pub ghost: String,
}

impl Default for Shaping {
    fn default() -> Shaping {
        Shaping {
            on: false,
            ready: false,
            brush: client_logic::land_tools::start_brush(client_logic::land_tools::LandTool::Raise),
            can_undo: false,
            can_redo: false,
            can_reset: false,
            hint: None,
            confirming: false,
            ghost: String::new(),
        }
    }
}

/// What the player asked for that the app does.
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    /// The way back from step 1: the main menu.
    Menu,
    /// The step before.
    Back,
    /// The way on (steps 1 to 3).
    Next,
    /// Step 1: a place (its index in `places`), an option of the land's or the town's (`Choices::key`, the index
    /// chosen), a code typed (Enter or the field left), another land, the code copied.
    Place(usize),
    Choose(&'static str, usize),
    Code(String),
    Another,
    Copy,
    /// Steps 2 and 3: the town's name typed, another name, another layout, the town built again.
    TownName(String),
    RollName,
    ProposeAgain,
    BuildAgain,
    /// Step 2: "Move the town" taken up or put down; the question asked first (`Setup::asked`) answered.
    MoveTown,
    Answer(bool),
    /// Step 4: the next households, other neighbours, how many live here, a card looked at (again: let go), a
    /// household played; the game's mode and lifespan.
    ShowOthers,
    NewNeighbours,
    Neighbours(usize),
    Look(String),
    Play(String),
    Mode(usize),
    Lifespan(usize),
    /// Steps 3 to 5: a lot's tag on the stage pressed (its plot).
    Tag(usize),
    /// Steps 3 to 5: the pointer came onto a lot's tag (its plot) or went off it (None): the tag's `mouseenter` and
    /// `mouseleave`, the lot hovered while the pointer is on its tag.
    TagHover(Option<usize>),
    /// Step 5: a home chosen (its key), Move in.
    Home(String),
    MoveIn,
    /// Step 1: the land's choices or the brushes (Shape the land); the brush as the palette set it; undo, redo, the
    /// land put back as surveyed.
    Shape(bool),
    Brush(client_logic::land_tools::BrushState),
    LandUndo,
    LandRedo,
    LandReset,
    /// Step 4: Creation opened (or the household made there changed), the household made there played. In Creation
    /// (U-07F): a change to the household, the way back and on, the stage's framing (0 the body, 1 the face), a sample
    /// of the member's voice.
    Create,
    ChooseOwn,
    Edit(client_logic::creator::Edit),
    CreatorBack,
    CreatorNext,
    Zoom(f64),
    Hear,
}

/// What the five steps show.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Setup {
    pub step: Step,
    pub making: Option<Making>,
    /// The step's world is there (the way on can open).
    pub ready: bool,
    /// An option changed and its world is not made yet: the way on waits.
    pub waiting: bool,
    /// The world in figures (the bold part, the rest).
    pub figures: Vec<(String, String)>,
    /// The line under the name (`world.tagline`).
    pub tagline: String,
    /// Step 1: the world's code as written, as being typed (None: as written), whether what was typed is no code.
    pub code: String,
    pub typed: Option<String>,
    pub bad: bool,
    /// Step 1: each place's label and blurb, and the one chosen.
    pub places: Vec<(&'static str, &'static str)>,
    pub place: usize,
    /// Step 1's choices (size, hills, woods) and step 2's (town, villages).
    pub land: Vec<Choices>,
    pub town: Vec<Choices>,
    /// Step 2: what the land has no room for. Steps 2 and 3: the layout or the town in a line.
    pub ruled_out: String,
    pub summary: String,
    /// Steps 2 to 4: the town's name (as typed in 2 and 3).
    pub name: String,
    /// Step 4: the households on the cards, the card looked at (its key), every household shown already, the game's
    /// mode (Living, Creative) and lifespan (Off, Short, Normal, Long) with its hint, the households living here
    /// and at most, the residents.
    pub offers: Vec<Offer>,
    pub focus: Option<String>,
    pub all_shown: bool,
    pub mode: usize,
    pub lifespan: usize,
    pub lifespan_hint: String,
    pub households: (usize, usize),
    pub residents: usize,
    /// Step 1's "Shape the land".
    pub shape: Shaping,
    /// Step 5.
    pub home: Home,
    /// The stage's tags laid out, and the boxes over the town they keep clear of (interface px: left, top, right,
    /// bottom; as last laid out).
    pub tags: Vec<StageTag>,
    pub blocks: Vec<[f32; 4]>,
    /// The tag under the pointer as last told (`Ask::TagHover`).
    pub tag_hover: Option<usize>,
    pub asks: Vec<Ask>,
    /// Steps 2 and 3: the town editor (U-07D), what keeps the way on shut (said by it), the way on waiting for the
    /// town to be brought up to date.
    pub editor: Option<super::editor::Editor>,
    pub blocked: String,
    pub leaving: bool,
    /// Creation, while open (over the steps); the household made there, once made (step 4's own card).
    pub creator: Option<Creator>,
    pub own: Option<Offer>,
    /// Step 2: "Move the town" in hand (a click on the land puts the town's box there).
    pub moving: bool,
    /// A choice that would throw the player's work away, asked first (`SetupConfirm`): what goes, its yes and no.
    pub asked: Option<Asked>,
}

/// A question asked in the panel before a choice throws the player's own work away (`SetupConfirm.svelte`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Asked {
    pub text: String,
    pub yes: String,
    pub no: String,
}

/// The panel's padding (`--pad`).
const PAD: f32 = 18.0;
const EYEBROW_INK: Color = rgb(0x4a5163, 1.0);
const LEDE_INK: Color = rgb(0x3b4254, 1.0);
const SUB: Style = Style::new(10.5, 650);

/// The frame's padding (left, top, right, bottom) and the gap between the side panel and the view.
const FRAME_PAD: [f32; 4] = [28.0, 20.0, 28.0, 24.0];
const FRAME_GAP: f32 = 24.0;

/// At this canvas width (interface pixels) and under, steps 1–3 stack their parts (`SetupShell`'s `@container setup
/// (max-width: 760px)`): the head on top, the way on under it, the world, then the choices in a panel of their own.
const STACKED: f32 = 760.0;
/// The stacked frame's padding (left, top, right, bottom: a strip of world under the panel for the stream pill) and
/// the gap between its parts.
const STACKED_PAD: [f32; 4] = [20.0, 16.0, 20.0, 96.0];
const STACKED_GAP: f32 = 12.0;

/// Whether step `step` stacks its parts on a canvas `canvas` wide (`STACKED`; every step shares the frame).
fn stacked(canvas: f32, _step: Step) -> bool {
    canvas <= STACKED
}

/// At this canvas width (interface pixels) and under the figures are left out (`.stats`), and at `CLOSE` and under
/// the side panel stops short of the stream pill and step 4's cards take 46 % of the view (`clamp(280px, 46%,
/// 420px)`).
const NO_FIGURES: f32 = 1120.0;
const CLOSE: f32 = 1000.0;

thread_local! {
    /// Where the last layout put the stacked world (`stage_box`; set by the screen as it is built).
    static STACKED_STAGE: std::cell::Cell<Option<[f32; 4]>> = const { std::cell::Cell::new(None) };
}

/// The side panel's width on a canvas `width` wide (`clamp(300px, 24%, 340px)`).
fn side_width(width: f32) -> f32 {
    (width * 0.24).clamp(300.0, 340.0)
}

/// The view beside the side panel (left, top, right, bottom; interface px) on a canvas of `canvas`: what the stage's
/// shots frame the town into (`TownStage`'s `.stage`, which fills `.view`; in step 4 its column beside the cards,
/// `ChooseHousehold`'s `.split`, unless the window is narrow).
pub fn stage_box(canvas: [f32; 2], step: Step) -> [f32; 4] {
    if stacked(canvas[0], step) {
        // (Between the head and the panel, under the way on, as the last layout put it; before one, the head's usual
        // height.)
        let [l, t, r, b] = STACKED_PAD;
        let top = t + 132.0 + STACKED_GAP;
        let share = (canvas[1] - top - b - STACKED_GAP) / 2.0;
        return STACKED_STAGE.get().map_or(
            [l, top + 50.0, canvas[0] - r, top + share],
            |[x, y, w, h]| [x, y, x + w, y + h],
        );
    }
    let [l, t, r, b] = FRAME_PAD;
    let beside = if step == Step::Household {
        offer_width(canvas[0]) + 20.0
    } else {
        0.0
    };
    [
        l + side_width(canvas[0]) + FRAME_GAP,
        t,
        canvas[0] - r - beside,
        canvas[1] - b,
    ]
}

/// Step 4's cards' width on a canvas `canvas` wide (`.split`'s second column: `clamp(340px, 38%, 700px)` of the view
/// beside the side panel, `clamp(280px, 46%, 420px)` at `CLOSE` and under).
fn offer_width(canvas: f32) -> f32 {
    let [l, _, r, _] = FRAME_PAD;
    let view = canvas - l - r - side_width(canvas) - FRAME_GAP;
    if canvas <= CLOSE {
        (view * 0.46).clamp(280.0, 420.0)
    } else {
        (view * 0.38).clamp(340.0, 700.0)
    }
}

/// The New game screens for this frame (over the menu's backdrop or the stage's town, which the caller draws).
pub fn screen(b: &mut Build, s: &mut Setup) {
    s.blocks.clear();
    if s.creator.is_some() {
        create::screen(b, s);
        return;
    }
    ghost(b, s);
    if stacked(b.canvas()[0], s.step) {
        tags(b, s);
        stacked_screen(b, s);
        return;
    }
    let side_w = side_width(b.canvas()[0]);
    let [l, t, r, bottom] = FRAME_PAD;
    let frame = El::row()
        .key(("setup", s.step as u8))
        .cover()
        .pad_ltrb(l, t, r, bottom)
        .gap(FRAME_GAP)
        .class("screen scaled setup");
    tags(b, s);
    b.with(frame, |b| {
        side(b, s, side_w);
        view(b, s);
    });
}

/// A mountain's ghost while it is dragged out: drawn over the land (`LandView::mountain`), and in the page as the TS's
/// `svg.ghost path` (`Kind::Path`: the tools wait for it).
fn ghost(b: &mut Build, s: &Setup) {
    if !s.shape.ghost.is_empty() {
        b.add(
            El::new()
                .key("ghost")
                .cover()
                .through()
                .access(Kind::Path, &s.shape.ghost)
                .attr("aria-hidden", "true"),
        );
    }
}

/// A tag's pill: its padding (left, top, right, bottom), its dot and the gap after it, its title's and line's styles
/// and the gap between them.
const TAG_PAD: [f32; 4] = [9.0, 6.0, 12.0, 6.0];
const TAG_DOT: f32 = 8.0;
const TAG_GAP: f32 = 8.0;
const TAG_TITLE: Style = Style::new(12.0, 650);
const TAG_SUB: Style = Style::new(11.0, 500);
const TAG_LINES: f32 = 1.0;

/// The size (interface px, its stem not in it) of the tag saying `title` over `sub`, as `tags` lays it out: what the
/// stage's tags are laid out at (`menuScene`'s `ResizeObserver` measures the TS's).
pub fn tag_size(text: &mut Text, title: &str, sub: &str) -> [f32; 2] {
    let [l, t, r, bottom] = TAG_PAD;
    let line = |text: &mut Text, words: &str, style: Style| {
        let shaped = text.shape(words, style, None, Flow::Line);
        (shaped.width, shaped.height)
    };
    let (mut w, mut h) = line(text, title, TAG_TITLE);
    if !sub.is_empty() {
        let (sw, sh) = line(text, sub, TAG_SUB);
        (w, h) = (w.max(sw), h + TAG_LINES + sh);
    }
    [l + TAG_DOT + TAG_GAP + w + r, t + h.max(TAG_DOT) + bottom]
}

/// The stage's tags (`TownStage`'s `.tags`): each a pill standing on its stem's foot, centred across it, under the
/// panels; a press asks for its lot.
fn tags(b: &mut Build, s: &mut Setup) {
    if s.tags.is_empty() {
        if s.tag_hover.take().is_some() {
            s.asks.push(Ask::TagHover(None));
        }
        return;
    }
    let (mut asked, mut hovered) = (None, None);
    b.with(El::new().key("tags").cover().class("tags"), |b| {
        for t in &s.tags {
            let anchor = El::column()
                .key(t.plot)
                .absolute(Some(t.at[0]), Some(t.at[1] - 10.0), None, None)
                .size(0.0, 0.0)
                .align(AlignItems::CENTER)
                .justify(JustifyContent::FLEX_END);
            b.with(anchor, |b| {
                // (`--tag-home`, `--tag-sale`, `--tag-park`, a ring of it round the dot; white on the player's own.)
                let (dot, ring) = match t.kind {
                    _ if t.selected => (0xffffff, 0.35),
                    "home" => (0x5b7cfa, 0.25),
                    "mine" => (0xffffff, 0.35),
                    "sale" => (0xe9a23b, 0.3),
                    _ => (0x43a96b, 0.3),
                };
                let name = if t.sub.is_empty() {
                    t.title.clone()
                } else {
                    format!("{} · {}", t.title, t.sub)
                };
                let tag = El::row()
                    .key("tag")
                    .fixed()
                    .gap(TAG_GAP)
                    .align(AlignItems::CENTER)
                    .pad_ltrb(TAG_PAD[0], TAG_PAD[1], TAG_PAD[2], TAG_PAD[3])
                    .look(
                        Look::fill(
                            rgb(0xffffff, if t.selected { 0.98 } else { 0.88 }),
                            RADIUS_PILL,
                        )
                        .border(
                            1.0,
                            if t.selected {
                                ACCENT
                            } else {
                                GLASS_MENU_BORDER
                            },
                        ),
                    )
                    .access(Kind::Button, "")
                    .named(&name)
                    .class(&format!(
                        "tag {}{}",
                        t.kind,
                        if t.selected { " selected" } else { "" }
                    ))
                    .sense(FOCUSABLE);
                let r = b.with(tag, |b| {
                    // (The ring is the dot's shadow in the TS: round it, not in the layout.)
                    let w = TAG_DOT * 0.3;
                    let ringed = El::new()
                        .key("dot")
                        .size(TAG_DOT + 2.0 * w, TAG_DOT + 2.0 * w)
                        .margin(-w, -w, -w, -w)
                        .fixed()
                        .center()
                        .bg(rgb(dot, ring), TAG_DOT / 2.0 + w);
                    b.with(ringed, |b| {
                        b.add(
                            El::new()
                                .size(TAG_DOT, TAG_DOT)
                                .bg(rgb(dot, 1.0), TAG_DOT / 2.0),
                        );
                    });
                    b.with(El::column().key("text").gap(TAG_LINES), |b| {
                        b.add(El::text(&t.title, TAG_TITLE, TEXT_STRONG).key("title"));
                        if !t.sub.is_empty() {
                            b.add(El::text(&t.sub, TAG_SUB, TEXT_MUTED).key("sub"));
                        }
                    });
                });
                if r.clicked {
                    asked = Some(Ask::Tag(t.plot));
                }
                if r.hovered {
                    hovered = Some(t.plot);
                }
            });
        }
    });
    if hovered != s.tag_hover {
        s.tag_hover = hovered;
        s.asks.push(Ask::TagHover(hovered));
    }
    s.asks.extend(asked);
}

/// The panel down the left: the head (the way back, the step, the step's own head), then the choices.
/// The side panel's name for assistive technology and the way back's words.
fn side_words(step: Step) -> (&'static str, &'static str) {
    match step {
        Step::Land => ("A new land", "Menu"),
        Step::Streets => ("The streets and zones", "Land"),
        Step::Town => ("The town", "Streets & zones"),
        Step::Household => ("Your household", "Build"),
        Step::Home => ("The home", "Household"),
    }
}

/// The way back (`.back`), and the step's eyebrow.
fn back_and_step(b: &mut Build, s: &mut Setup, back: &str) {
    // (`.back`: 32 px high, 10 either side, pulled 10 left so its arrow lines up with the panel's words; stacked, 6.)
    let pull = if stacked(b.canvas()[0], s.step) {
        6.0
    } else {
        10.0
    };
    let icon = b.ui.drawings.named("icon.ui.back");
    let el = El::row()
        .key(("back", back))
        .gap(6.0)
        .h(32.0)
        .pad_xy(10.0, 0.0)
        .margin(-pull, 0.0, 0.0, if pull == 10.0 { 2.0 } else { 0.0 })
        .fixed()
        .align(AlignItems::CENTER)
        .access(Kind::Button, back)
        .class("btn ghost back")
        .sense(FOCUSABLE);
    let pressed = b.with(el, |b| {
        if let Some(icon) = icon {
            b.add(El::icon(icon, 16.0, TEXT_STRONG).key("icon"));
        }
        b.add(El::text(back, Style::new(13.0, 600), TEXT_STRONG).key("label"));
    });
    if pressed.clicked {
        s.asks.push(if s.step == Step::Land {
            Ask::Menu
        } else {
            Ask::Back
        });
    }
    let step = client_logic::new_game::step_label(s.step.number());
    b.add(
        // (`.eyebrow`'s `text-transform: uppercase`; the mirror keeps the words as written, as the tools read them.)
        El::text(&step.to_uppercase(), EYEBROW, EYEBROW_INK)
            .key("eyebrow")
            .access(Kind::Box, &step)
            .class("eyebrow"),
    );
}

/// What names the step's world, under the way back (the code, the town's name, the title).
fn head_of_step(b: &mut Build, s: &mut Setup) {
    match s.step {
        Step::Land => land_head(b, s),
        Step::Streets | Step::Town => name_head(b, s),
        Step::Household => {
            b.add(
                El::text(&s.name, HEADING, TEXT_STRONG)
                    .leading(1.2)
                    .key("town-name")
                    .class("town-name"),
            );
            lede(
                b,
                "Play one of the households who live here, or make your own.",
            );
        }
        Step::Home => {
            let title = format!("Where will the {}s live?", s.home.family);
            b.add(
                El::text(&title, HEADING, TEXT_STRONG)
                    .leading(1.2)
                    .key("title")
                    .wrapped()
                    .class("title"),
            );
        }
    }
}

/// The step's choices.
fn panel_of_step(b: &mut Build, s: &mut Setup) {
    match s.step {
        Step::Land => land_panel(b, s),
        Step::Streets => streets_panel(b, s),
        Step::Town => town_panel(b, s),
        Step::Household => household_panel(b, s),
        Step::Home => home_panel(b, s),
    }
}

/// Steps 1–3 on a narrow canvas (`STACKED`): the head in a card on top (the way back and the step in a row, then
/// what names the world), the way on under it, the world, then the choices in a card of their own as tall as the
/// world; no figures (`SetupShell`'s narrow frame: `.side` is `display: contents` there).
fn stacked_screen(b: &mut Build, s: &mut Setup) {
    let (label, back) = side_words(s.step);
    let [l, t, r, bottom] = STACKED_PAD;
    let frame = El::column()
        .key(("setup", s.step as u8))
        .cover()
        .pad_ltrb(l, t, r, bottom)
        .class("screen scaled setup");
    let share = |el: El| el.grow().style(|st| st.flex_basis = Dimension::length(0.0));
    // (Step 4's cards are what it is for: its world and cards get 1.8 shares of the height to the choices' 1.)
    let household = s.step == Step::Household;
    let weigh = |el: El, w: f32| share(el).style(move |st| st.flex_grow = w);
    b.with(frame, |b| {
        let side = El::column()
            .key("side")
            .grow()
            .gap(STACKED_GAP)
            .class("side")
            .named(label);
        b.with(side, |b| {
            // (`padding: 10px 14px 12px` inside a 1 px border.)
            let head = El::column()
                .key("head")
                .gap(6.0)
                .pad_ltrb(15.0, 11.0, 15.0, 13.0)
                .fixed()
                .look(glass_menu())
                .class("head")
                .enter(Move::RISE);
            b.with(head, |b| {
                b.with(
                    El::row().key("top").gap(12.0).align(AlignItems::CENTER),
                    |b| back_and_step(b, s, back),
                );
                head_of_step(b, s);
            });
            // (The panel's 1 px border each side is in its flex basis: the view's basis holds as much per share, so
            // the two share the height as the TS's grid rows do.)
            let w = if household { 1.8 } else { 1.0 };
            let view = weigh(El::column().key("view"), w)
                .style(|st| st.flex_basis = Dimension::length(2.0 * w))
                .gap(10.0)
                .class("view");
            b.with(view, |b| {
                actions(b, s);
                if household {
                    // (`.split` stacked: the world, at least 110 px, over the cards, 0.7 to 1.3.)
                    let split = share(El::column().key("split")).gap(10.0).class("split");
                    b.with(split, |b| {
                        let id = b.id_of("stage");
                        STACKED_STAGE.set(b.rect(id));
                        b.add(weigh(El::new().key("stage"), 0.7).min_h(110.0).through());
                        offer(b, s, None);
                    });
                } else {
                    let id = b.id_of("stage");
                    STACKED_STAGE.set(b.rect(id));
                    b.add(share(El::new().key("stage")).through());
                }
                if let Some(m) = &s.making {
                    making(b, m);
                }
            });
            b.scroll(
                share(El::column().key("panel"))
                    .pad(1.0)
                    .look(glass_menu())
                    .class("panel"),
                |b| panel_of_step(b, s),
            );
        });
    });
}

fn side(b: &mut Build, s: &mut Setup, width: f32) {
    let (label, back) = side_words(s.step);
    let el = El::column()
        .key("side")
        .w(width)
        .fixed()
        // (At `CLOSE` and under it stops short of the stream pill, centred at the window's bottom edge.)
        .max_h(b.canvas()[1] - 44.0 - if b.canvas()[0] <= CLOSE { 72.0 } else { 0.0 })
        .align_self(AlignSelf::FLEX_START)
        .look(glass_menu())
        .clip()
        .class("side menu-glass")
        .named(label)
        .enter(Move::RISE);
    b.with(el, |b| {
        let head = El::column()
            .key("head")
            .gap(5.0)
            .pad_ltrb(PAD, 10.0, PAD, 14.0)
            .align(AlignItems::FLEX_START)
            .class("head");
        b.with(head, |b| {
            back_and_step(b, s, back);
            head_of_step(b, s);
        });
        b.add(
            El::new()
                .key("rule")
                .h(1.0)
                .w_full()
                .fixed()
                .bg(HAIRLINE, 0.0),
        );
        b.scroll(El::column().key("panel").min_h(0.0).class("panel"), |b| {
            panel_of_step(b, s)
        });
    });
}

fn lede(b: &mut Build, words: &str) {
    if !words.is_empty() {
        let el = El::text(words, Style::new(13.0, 550).italic(), LEDE_INK)
            .key(("lede", words))
            .wrapped()
            .leading(1.4)
            // (Two lines kept for it, `min-height: 2lh`; none on a narrow canvas.)
            .min_h(if b.canvas()[0] <= STACKED {
                0.0
            } else {
                2.0 * 13.0 * 1.4
            })
            .margin(0.0, 2.0, 0.0, 0.0)
            .class("lede");
        b.add(el);
    }
}

fn hint(b: &mut Build, words: &str) {
    b.add(
        El::text(words, SMALL, TEXT_MUTED)
            .key(("hint", words))
            .wrapped()
            .leading(1.4)
            .access(Kind::Box, words)
            .class("hint"),
    );
}

/// A label over a choice (`.eyebrow.sub`).
fn sub(b: &mut Build, words: &str) {
    b.add(
        El::text(&words.to_uppercase(), SUB, TEXT_MUTED)
            .key(("sub", words))
            .class("eyebrow sub"),
    );
}

/// A section of the panel (`.group`) headed by `title`.
fn group(b: &mut Build, title: &str, first: bool, inside: impl FnOnce(&mut Build)) {
    if !first {
        b.add(
            El::new()
                .key(("rule", title))
                .h(1.0)
                .w_full()
                .fixed()
                .bg(HAIRLINE, 0.0),
        );
    }
    let el = El::column()
        .key(("group", title))
        .gap(8.0)
        .pad_ltrb(PAD, 12.0, PAD, 14.0)
        .class("group")
        .named(title);
    b.with(el, |b| {
        b.add(
            El::text(&title.to_uppercase(), EYEBROW, EYEBROW_INK)
                .key("eyebrow")
                .class("eyebrow"),
        );
        inside(b);
    });
}

/// Rows of choices: each its label over a segmented control. What was chosen goes to `asks`.
/// On a narrow canvas two to a row (one under 560 px: `.options`' columns there).
fn options(b: &mut Build, rows: &[Choices], asks: &mut Vec<Ask>) {
    let width = b.canvas()[0];
    let (across, gap) = if width <= 560.0 || width > STACKED {
        (1, 8.0)
    } else {
        (2, 10.0)
    };
    let option = |b: &mut Build, c: &Choices, asks: &mut Vec<Ask>, el: El| {
        b.with(el.key(c.key).gap(5.0).class("option"), |b| {
            sub(b, c.label);
            let mut chosen = c.chosen;
            if b.segmented(c.label, &c.options, &mut chosen, true) {
                asks.push(Ask::Choose(c.key, chosen));
            }
        });
    };
    let half = || {
        El::column()
            .grow()
            .style(|st| st.flex_basis = Dimension::length(0.0))
    };
    b.with(El::column().key("options").gap(gap).class("options"), |b| {
        if across == 1 {
            for c in rows {
                option(b, c, asks, El::column());
            }
            return;
        }
        for (i, line) in rows.chunks(2).enumerate() {
            b.with(El::row().key(("line", i)).gap(16.0), |b| {
                for c in line {
                    option(b, c, asks, half());
                }
                // (A row's last cell kept as wide as the others.)
                if line.len() < 2 {
                    b.add(half().key("pad"));
                }
            });
        }
    });
}

/// A field with a button at its end (`.name-field`).
fn name_field(key: &'static str, bad: bool, class: &str) -> El {
    El::row()
        .key(key)
        .gap(2.0)
        // (Its hairline is in the box, as the browser's `border` is: a pixel each side.)
        .pad_ltrb(4.0, 1.0, 4.0, 1.0)
        .align(AlignItems::CENTER)
        .w_full()
        .look(
            Look::fill(rgb(0xffffff, 0.62), RADIUS_MD)
                .border(1.0, if bad { BAD } else { HAIRLINE }),
        )
        .class(class)
}

/// Step 1's head: the world's code (typed, copied, rolled) and the land's line.
fn land_head(b: &mut Build, s: &mut Setup) {
    sub(b, "World code");
    let class = if s.bad {
        "name-field code-field bad"
    } else {
        "name-field code-field"
    };
    // (Today's `.name-field`: a surface at 62 % and a hairline, the field bare in it, its buttons at its end.)
    let field = name_field("code-field", s.bad, class).pad_ltrb(12.0, 1.0, 4.0, 1.0);
    b.with(field, |b| {
        let mut value = s.typed.clone().unwrap_or_else(|| s.code.clone());
        b.with(El::new().key("code").grow().min_w(0.0), |b| {
            let typed = b.field(
                Field::new("World code")
                    .class("code")
                    .style(Style::new(16.0, 650).mono())
                    .bare(),
                &mut value,
            );
            if typed.changed {
                s.typed = Some(value.clone());
                s.bad = false;
            }
            if typed.cancelled {
                s.typed = None;
                s.bad = false;
            } else if (typed.submitted || !typed.focused)
                && let Some(text) = s.typed.take()
            {
                // (Enter, or the field left with something typed: `change`.)
                s.asks.push(Ask::Code(text));
            }
        });
        // (`.copy`: 34 px high, 8 px either side, 12.5 px words.)
        let copy = El::row()
            .key("copy")
            .h(34.0)
            .pad_xy(8.0, 0.0)
            .fixed()
            .align(AlignItems::CENTER)
            .access(Kind::Button, "Copy")
            .tip("Copy the code")
            .class("btn ghost copy")
            .sense(FOCUSABLE);
        let copied = b.with(copy, |b| {
            b.add(El::text("Copy", Style::new(12.5, 650), EYEBROW_INK).key("words"));
        });
        if copied.clicked {
            s.asks.push(Ask::Copy);
        }
        let dice = b.ui.drawings.named("icon.ui.dice").unwrap_or(0);
        if b.button(
            Button::icon(dice, "Another land")
                .tip("Another land")
                .class("btn ghost roll"),
        )
        .clicked
        {
            s.asks.push(Ask::Another);
        }
    });
    hint(
        b,
        if s.bad {
            "Not a code: type a number, or paste a code such as river-mhs-k2x9q."
        } else {
            "A number or a code makes the world as generated, and its people. Your own changes to the land and the town are not in it."
        },
    );
    let tagline = s.tagline.clone();
    lede(b, &tagline);
}

/// Steps 2 and 3's head: the town's name (typed or rolled) and its line.
fn name_head(b: &mut Build, s: &mut Setup) {
    // (`.name-field input`: 22 px, 750, bare in the field's surface.)
    let field = name_field("name-field", false, "name-field").pad_ltrb(12.0, 1.0, 4.0, 1.0);
    b.with(field, |b| {
        let placeholder = if s.ready { "" } else { "Naming the town…" };
        b.with(El::new().key("name").grow().min_w(0.0), |b| {
            if b.field(
                Field::new("Town name")
                    .placeholder(placeholder)
                    .max(24)
                    .style(Style::new(22.0, 750))
                    .bare(),
                &mut s.name,
            )
            .changed
            {
                s.asks.push(Ask::TownName(s.name.clone()));
            }
        });
        let dice = b.ui.drawings.named("icon.ui.dice").unwrap_or(0);
        if b.button(
            Button::icon(dice, "Another name")
                .tip("Another name")
                .class("btn ghost roll"),
        )
        .clicked
        {
            s.asks.push(Ask::RollName);
        }
    });
    let tagline = s.tagline.clone();
    lede(b, &tagline);
}

/// The place grid's columns beside the world: arrows go across by one (wrapping round), up and down by a row.
const ROW: usize = 3;

/// The place grid's columns on a canvas `canvas` wide: `ROW`, else (stacked) as many as `repeat(auto-fill,
/// minmax(68px, 1fr))` with 4 px gaps fits across the stacked panel (all nine at the narrow layout's widest).
fn place_columns(canvas: f32, step: Step) -> usize {
    if !stacked(canvas, step) {
        return ROW;
    }
    let inner = canvas - STACKED_PAD[0] - STACKED_PAD[2] - 2.0 - 2.0 * PAD;
    (((inner + 4.0) / 72.0).floor() as usize).max(1)
}

/// Where an arrow key goes from place `at` of `n` in a grid `row` across (None: off the grid, or not an arrow).
pub fn place_key(key: &str, at: usize, n: usize, row: usize) -> Option<usize> {
    let step: i64 = match key {
        "ArrowRight" => 1,
        "ArrowLeft" => -1,
        "ArrowDown" => row as i64,
        "ArrowUp" => -(row as i64),
        _ => return None,
    };
    if step.abs() == 1 {
        return Some((at as i64 + step).rem_euclid(n as i64) as usize);
    }
    usize::try_from(at as i64 + step).ok().filter(|t| *t < n)
}

/// Step 1's choices: the place, the land's size, hills and woods; or (Shape the land) the brushes. A switch between
/// the two first.
fn land_panel(b: &mut Build, s: &mut Setup) {
    let switch = El::column()
        .key("switch")
        .pad_ltrb(PAD, 12.0, PAD, 10.0)
        .class("switch");
    b.with(switch, |b| {
        let mut chosen = usize::from(s.shape.on);
        let shapeless = s.figures.is_empty();
        if b.segmented(
            "Panel",
            &[("Land", false), ("Shape the land", shapeless)],
            &mut chosen,
            true,
        ) {
            s.asks.push(Ask::Shape(chosen == 1));
        }
    });
    if s.shape.on {
        return shape_panel(b, s);
    }
    let row = place_columns(b.canvas()[0], s.step);
    let narrow = row != ROW;
    group(b, "Place", true, |b| {
        let grid = El::new()
            .key("places")
            .grid(row as u16)
            .gap(if narrow { 4.0 } else { 6.0 })
            .role("radiogroup")
            .named("Place")
            .attr("data-columns", row.to_string())
            .class("places");
        let mut picked = None;
        b.with(grid, |b| {
            for (i, (label, _)) in s.places.iter().enumerate() {
                let on = i == s.place;
                // (Today's: white and ringed in the accent when chosen, else the surface at 40 %.)
                let look = if on {
                    Look::fill(SURFACE, RADIUS_MD).border(1.5, rgb(0x5b7cfa, 0.55))
                } else {
                    Look::fill(rgb(0xffffff, 0.4), RADIUS_MD)
                };
                let item = El::column()
                    .key(i)
                    .gap(4.0)
                    .pad_xy(if narrow { 0.0 } else { 4.0 }, 6.0)
                    .align(AlignItems::CENTER)
                    .look(look)
                    .access(Kind::Button, label)
                    .role("radio")
                    .attr("aria-checked", on.to_string())
                    .attr("tabindex", if on { "0" } else { "-1" })
                    .class(if on { "place on" } else { "place" })
                    .sense(FOCUSABLE | sense::KEYS);
                let glyph = place_glyph(b, i);
                let ink = if on { ACCENT } else { EYEBROW_INK };
                let r = b.with(item, |b| {
                    let well = El::new()
                        .key("glyph")
                        .size(50.0, 30.0)
                        .fixed()
                        .center()
                        .bg(if on { ACCENT_SOFT } else { SURFACE_MUTED }, RADIUS_SM)
                        .class("glyph");
                    b.with(well, |b| {
                        if let Some(d) = glyph {
                            b.add(El::icon(d, 38.0, ink).h(25.0));
                        }
                    });
                    let words = El::text(
                        label,
                        Style::new(if narrow { 11.0 } else { 12.0 }, 600),
                        if on { ACCENT } else { TEXT_STRONG },
                    );
                    b.add(words.key("label").cut().class("label"));
                });
                if r.clicked {
                    picked = Some(i);
                }
                if let Some(to) = r
                    .key
                    .as_deref()
                    .and_then(|k| place_key(k, i, s.places.len(), row))
                {
                    picked = Some(to);
                    let id = b.id_of(to);
                    b.focus(Some(id));
                }
            }
        });
        if let Some(i) = picked.filter(|i| *i != s.place) {
            s.asks.push(Ask::Place(i));
        }
        let blurb = s.places.get(s.place).map_or("", |p| p.1);
        b.add(
            El::text(blurb, SMALL, TEXT_MUTED)
                .key("blurb")
                // (Two lines kept for it, `min-height: 2lh`: the options under it don't jump as places change.)
                .min_h(2.0 * 12.5 * 1.4)
                .wrapped()
                .leading(1.4)
                .class("blurb"),
        );
    });
    group(b, "Your land", false, |b| {
        options(b, &s.land, &mut s.asks);
        hint(
            b,
            "The town and its villages are laid on it in the next step.",
        );
    });
}

/// The nine places' glyphs (`CreateLand.svelte`'s), in `WORLD_KINDS`' order as `Setup::places` lists them: SVG path
/// data in a 48 × 32 box, stroked 2 wide with round ends.
const PLACE_GLYPHS: [&str; 9] = [
    // Countryside: rolling hills, a church and a tree on them, a lane winding up. (Each arc with its own letter: the
    // rasteriser stops at one that repeats the last's.)
    "M2 18c6-5 13-6 20-3M22 15c7-4 16-4 24 0M9 15v-4h4v4M9 11l2-5 2 5M38 13V11M35 8a3 3 0 1 1 6 0a3 3 0 1 1-6 0M2 27h44M22 27c-1-2 0-4 3-5s3-3 1-4",
    // Farmland.
    "M6 27V15l9-7 9 7v12M11 27v-6h8v6M30 27V9a4 4 0 0 1 8 0v18M2 27h44M38 18h6M41 15v12",
    // Seaside.
    "M14 17V9l6-5 6 5v8M4 21c3-2 5-2 8 0s5 2 8 0 5-2 8 0 5 2 8 0 5-2 8 0M4 27c3-2 5-2 8 0s5 2 8 0 5-2 8 0 5 2 8 0 5-2 8 0",
    // Lakeside.
    "M8 23c0-4 7-6 16-6s16 2 16 6-7 5-16 5-16-1-16-5zM14 23h8M28 25h4M38 15V7M38 7l-4 6h8z",
    // River valley: a humpbacked bridge over the water.
    "M2 17c10-7 34-7 44 0M2 21c10-5 34-5 44 0M15 27c0-4 4-6 9-6s9 2 9 6M2 27c2 0 3-1 5-1s3 1 5 1M36 27c2 0 3-1 5-1s3 1 5 1",
    // Mountains.
    "M2 27 16 7l8 11 6-7 16 16zM12 13l4 3 3-3M27 15l3 2 3-2",
    // Forest.
    "M10 27V21M10 21l-6 0 6-9 6 9zM10 14l-4 0 4-7 4 7zM24 27V19M24 19h-7l7-12 7 12zM38 27V21M38 21h-6l6-9 6 9zM38 14h-4l4-7 4 7zM2 27h44",
    // Heath: a tor on the moor's brow, tufts of heather.
    "M2 21c5-4 11-6 17-7M28 14c7 1 13 3 18 7M19 14v-3h3V8h5v3h2v3zM6 27l-1-4M8 27v-5M10 27l1-4M22 27l-1-3M24 27v-4M26 27l1-3M38 27l-1-4M40 27v-5M42 27l1-4",
    // Island: a lighthouse, the sea all round.
    "M8 23c2-6 8-9 16-9s14 3 16 9M2 27c3-2 5-2 8 0s5 2 8 0 5-2 8 0 5 2 8 0 5-2 8 0M2 23h3M43 23h3M21 14l1-8h4l1 8M21 6h6M24 6V3",
];

/// Place `i`'s glyph among the interface's drawings (named the first time it is asked for).
fn place_glyph(b: &mut Build, i: usize) -> Option<u32> {
    let d = PLACE_GLYPHS.get(i)?;
    let name = format!("setup.place.{i}");
    Some(b.ui.drawings.named(&name).unwrap_or_else(|| {
        let mut drawing = crate::kit::path::Drawing::new([0.0, 0.0, 48.0, 32.0]);
        drawing.stroke(*d, TEXT, 2.0);
        b.ui.drawings.name(&name, drawing)
    }))
}

/// The layout or the town in a line (`.hint.summary`).
fn summary(b: &mut Build, s: &Setup) {
    let words = if s.summary.is_empty() {
        " "
    } else {
        s.summary.as_str()
    };
    b.add(
        El::text(words, SMALL, TEXT_MUTED)
            .key("summary")
            .wrapped()
            .leading(1.4)
            .attr("data-summary", "")
            .class("hint summary"),
    );
}

/// The question asked before a choice throws the player's work away (`SetupConfirm`, in `.asked` over the panel's
/// choices): what goes, then its no and its yes (`.btn.small`, the yes in red).
fn asked(b: &mut Build, s: &mut Setup) {
    let Some(q) = s.asked.clone() else { return };
    let el = El::column()
        .key("confirm")
        .gap(8.0)
        .pad_xy(12.0, 10.0)
        .margin(PAD, 12.0, PAD, 10.0)
        .look(glass_menu())
        .role("alertdialog")
        .named("Your changes to the town")
        .class("confirm menu-glass")
        .enter(Move::RISE);
    let mut answer = None;
    b.with(el, |b| {
        b.add(
            El::text(&q.text, Style::new(12.5, 550), TEXT_STRONG)
                .key("text")
                .wrapped()
                .leading(1.4)
                .access(Kind::Box, &q.text),
        );
        let row = El::row()
            .key("row")
            .gap(6.0)
            .justify(JustifyContent::FLEX_END)
            .class("row");
        b.with(row, |b| {
            if b.button(Button::new(&q.no).small().class("btn small"))
                .clicked
            {
                answer = Some(false);
            }
            let yes = Button::new(&q.yes)
                .small()
                .tone(Tone::DangerSolid)
                .class("btn small danger");
            if b.button(yes).clicked {
                answer = Some(true);
            }
        });
    });
    if let Some(a) = answer {
        s.asks.push(Ask::Answer(a));
    }
}

/// Step 2's choices: the town and the villages, another layout, the town moved.
fn streets_panel(b: &mut Build, s: &mut Setup) {
    asked(b, s);
    group(b, "Your town's layout", true, |b| {
        summary(b, s);
        options(b, &s.town, &mut s.asks);
        if !s.ruled_out.is_empty() {
            let words = s.ruled_out.clone();
            hint(b, &words);
        }
        let dice = b.ui.drawings.named("icon.ui.dice");
        b.with(button_row("row"), |b| {
            let again = Button::new("Propose again")
                .with_icon(dice)
                .disabled(s.making.is_some())
                .class("btn");
            if row_button(b, again) {
                s.asks.push(Ask::ProposeAgain);
            }
            let icon = b.ui.drawings.named("icon.ui.move");
            let class = if s.moving { "btn on" } else { "btn" };
            let mover = Button::new("Move the town")
                .with_icon(icon)
                .pressed(s.moving)
                .on(s.moving)
                .disabled(s.making.is_some() || s.figures.is_empty())
                .class(class);
            if row_button(b, mover) {
                s.asks.push(Ask::MoveTown);
            }
        });
        // (Clear all and Clear zones are the editor's edits.)
        if let Some(e) = &mut s.editor {
            let off = e.off || s.making.is_some();
            let trash = b.ui.drawings.named("icon.ui.trash");
            let eraser = b.ui.drawings.named("icon.ui.eraser");
            b.with(button_row("clear"), |b| {
                let all = Button::new("Clear all")
                    .with_icon(trash)
                    .disabled(off)
                    .tip("Every road, village and zone gone: bare land")
                    .class("btn");
                if row_button(b, all) {
                    e.asks.push(super::editor::EditAsk::ClearAll);
                }
                let zones = Button::new("Clear zones")
                    .with_icon(eraser)
                    .disabled(off || !e.zoned)
                    .tip("Every zone gone, the streets kept")
                    .class("btn");
                if row_button(b, zones) {
                    e.asks.push(super::editor::EditAsk::ClearZones);
                }
            });
        }
        if s.moving {
            let words = "Click the land where the town should go. Esc leaves it where it is.";
            b.add(
                El::text(words, SMALL, TEXT_MUTED)
                    .key("moving")
                    .wrapped()
                    .leading(1.4)
                    .access(Kind::Box, words)
                    .role("status")
                    .class("hint"),
            );
        }
    });
    editor_slot(b, s);
}

/// A row of a panel's buttons (`.row`: wrapping, 8 px apart, 4 px under what is above).
fn button_row(key: &'static str) -> El {
    El::row()
        .key(key)
        .gap(8.0)
        .wrap()
        .margin(0.0, 4.0, 0.0, 0.0)
        .class("row")
}

/// A button of a panel's row (`.row .btn`: 36 px high, 13 px words, the row's room shared out, `flex: 1 1 auto`).
/// Whether it was pressed.
fn row_button(b: &mut Build, button: Button) -> bool {
    let cell = El::row().key(("cell", button.label)).grow().min_w(0.0);
    let mut clicked = false;
    b.with(cell, |b| {
        clicked = b.button(button.compact().wide()).clicked
    });
    clicked
}

/// The town editor's slot (`.editor-slot`): its tools, the card of the tool in hand, undo and the Problems list.
fn editor_slot(b: &mut Build, s: &mut Setup) {
    let canvas = b.canvas()[0];
    let width = if stacked(canvas, s.step) {
        canvas - STACKED_PAD[0] - STACKED_PAD[2] - 2.0 * PAD
    } else {
        side_width(canvas) - 2.0 * PAD
    };
    if let Some(e) = &mut s.editor {
        e.width = width;
        let rule = |b: &mut Build, key: &str| {
            b.add(
                El::new()
                    .key(("rule", key))
                    .h(1.0)
                    .w_full()
                    .fixed()
                    .bg(HAIRLINE, 0.0),
            );
        };
        // (Its tools are off while "Move the town" is in hand.)
        let off = e.off;
        e.off |= s.moving;
        super::editor::panel(b, e, rule);
        e.off = off;
    }
}

/// Step 3's choices: the town built again.
fn town_panel(b: &mut Build, s: &mut Setup) {
    group(b, "Your town", true, |b| {
        summary(b, s);
        let dice = b.ui.drawings.named("icon.ui.dice");
        b.with(button_row("row"), |b| {
            let again = Button::new("Build again")
                .with_icon(dice)
                .disabled(s.making.is_some())
                .tip("The same layout built with other houses and places")
                .class("btn");
            if row_button(b, again) {
                s.asks.push(Ask::BuildAgain);
            }
        });
        hint(
            b,
            "Built from your streets and zones. Change the layout in step 2; tweak the town here.",
        );
    });
    editor_slot(b, s);
}

/// Step 4's choices: the game's mode and lifespan, how many neighbours live here.
fn household_panel(b: &mut Build, s: &mut Setup) {
    // (Two to a row on a narrow canvas, as `options`.)
    let width = b.canvas()[0];
    let two = width > 560.0 && width <= STACKED;
    let option = |key: &'static str| {
        let el = El::column().key(key).gap(5.0).class("option");
        if two {
            el.grow().style(|st| st.flex_basis = Dimension::length(0.0))
        } else {
            el
        }
    };
    group(b, "Your game", true, |b| {
        let options = if two {
            El::row().gap(16.0)
        } else {
            El::column().gap(8.0)
        };
        b.with(options.key("options").class("options"), |b| {
            b.with(option("game"), |b| {
                sub(b, "Game");
                let mut mode = s.mode;
                if b.segmented(
                    "Game",
                    &[("Living", false), ("Creative", false)],
                    &mut mode,
                    true,
                ) {
                    s.asks.push(Ask::Mode(mode));
                }
                hint(
                    b,
                    if s.mode == 1 {
                        "Building is free. No rates or bills at home."
                    } else {
                        "Your residents earn the money to build with."
                    },
                );
            });
            b.with(option("lifespan"), |b| {
                sub(b, "Lifespan");
                let mut life = s.lifespan;
                let choices = [
                    ("Off", false),
                    ("Short", false),
                    ("Normal", false),
                    ("Long", false),
                ];
                if b.segmented("Lifespan", &choices, &mut life, true) {
                    s.asks.push(Ask::Lifespan(life));
                }
                let words = s.lifespan_hint.clone();
                hint(b, &words);
            });
        });
    });
    group(b, "Neighbours", false, |b| {
        let (living, most) = s.households;
        sub(b, &format!("Households living here · {living}"));
        let mut count = living as f64;
        if b.slider("Households living here", &mut count, 0.0, most as f64, 1.0) {
            s.asks.push(Ask::Neighbours(count as usize));
        }
        hint(
            b,
            &format!(
                "{} residents in {living} households. More move into the homes left once you have chosen yours.",
                s.residents
            ),
        );
        let dice = b.ui.drawings.named("icon.ui.dice");
        if b.button(Button::new("New neighbours").with_icon(dice).class("btn"))
            .clicked
        {
            s.asks.push(Ask::NewNeighbours);
        }
    });
}

/// Step 5's panel: who moves in, and the home.
fn home_panel(b: &mut Build, s: &mut Setup) {
    let h = &s.home;
    group(b, &h.living, true, |b| {
        b.add(
            El::text(&format!("The {}s", h.family), TITLE, TEXT_STRONG)
                .key("family")
                .class("family"),
        );
        b.with(
            El::column()
                .key("members")
                .gap(6.0)
                .role("list")
                .class("members"),
            |b| {
                for m in &h.members {
                    b.with(
                        El::row()
                            .key(m.name.as_str())
                            .gap(10.0)
                            .align(AlignItems::CENTER)
                            .role("listitem"),
                        |b| {
                            face(b, m, 44.0);
                            b.with(
                                El::column()
                                    .key("person")
                                    .gap(2.0)
                                    .grow()
                                    .min_w(0.0)
                                    .class("person"),
                                |b| {
                                    b.add(El::text(&m.who, STRONG, TEXT_STRONG).key("who").cut());
                                    if !m.traits.is_empty() {
                                        b.add(
                                            El::text(&m.traits, SMALL, TEXT_MUTED)
                                                .key("traits")
                                                .cut(),
                                        );
                                    }
                                },
                            );
                        },
                    );
                }
            },
        );
        // (A household of the town's, not one made in Creation.)
        if h.rows.iter().any(|r| r.own) {
            hint(
                b,
                "Settled residents: most already have a job and know a few of the neighbours. They can stay, or move to a home for sale.",
            );
        }
    });
    let title = if h.staying { "Their home" } else { "A home" };
    group(b, title, false, |b| {
        b.with(
            El::column()
                .key(("card", h.chosen.as_str()))
                .gap(4.0)
                .pad(12.0)
                .look(surface())
                .class("card"),
            |b| {
                sub(b, &h.area);
                b.add(
                    El::text(&h.house, STRONG, TEXT_STRONG)
                        .key("house")
                        .wrapped()
                        .class("house"),
                );
                if !h.what.is_empty() {
                    b.add(
                        El::text(&h.what, SMALL, TEXT)
                            .key("what")
                            .wrapped()
                            .class("what"),
                    );
                }
                if !h.price.is_empty() {
                    b.add(El::text(&h.price, SMALL, TEXT).key("price").class("price"));
                }
                for (label, value) in &h.lines {
                    let row = El::row()
                        .key(("line", label.as_str()))
                        .gap(8.0)
                        .justify(JustifyContent::SPACE_BETWEEN)
                        .access(Kind::Box, &format!("{label} {value}"))
                        .class("line");
                    b.with(row, |b| {
                        b.add(El::text(label, SMALL, TEXT_MUTED).key("dt"));
                        b.add(El::text(value, Style::new(12.5, 650), TEXT_STRONG).key("dd"));
                    });
                }
                if !h.warn.is_empty() {
                    b.add(
                        El::text(&h.warn, SMALL, BAD)
                            .key("warn")
                            .wrapped()
                            .role("status")
                            .access(Kind::Box, &h.warn)
                            .class("warn"),
                    );
                }
            },
        );
        if !h.note.is_empty() {
            hint(b, &h.note);
        }
        hint(
            b,
            "Once you move in, the other homes for sale find households too, but for a few.",
        );
    });
    if !h.rows.is_empty() {
        homes_list(b, s);
    }
}

/// Step 5's homes as a list (`ChooseHome`'s `.homes` listbox): a building's flats under its name, each home a row to
/// choose, its price and whether it is too dear.
fn homes_list(b: &mut Build, s: &mut Setup) {
    let h = &s.home;
    let mut asked = None;
    group(b, "Homes to choose from", false, |b| {
        let list = El::column()
            .key("homes")
            .gap(2.0)
            .role("listbox")
            .named("Homes to choose from")
            .class("homes");
        b.with(list, |b| {
            for r in &h.rows {
                if let Some(building) = &r.building {
                    b.add(
                        El::text(building, SUB, TEXT_MUTED)
                            .key(("building", r.key.as_str()))
                            .margin(0.0, 6.0, 0.0, 2.0)
                            .class("building"),
                    );
                }
                let on = r.key == h.chosen;
                let class = format!(
                    "option{}{}{}",
                    if on { " on" } else { "" },
                    if r.dear { " dear" } else { "" },
                    if r.own { " own" } else { "" }
                );
                let row = El::row()
                    .key(r.key.as_str())
                    .gap(8.0)
                    .pad_xy(8.0, 6.0)
                    .align(AlignItems::CENTER)
                    .look(if on {
                        Look::fill(rgb(0xffffff, 0.9), RADIUS_MD).border(1.0, ACCENT)
                    } else {
                        Look::fill(rgb(0xffffff, 0.0), RADIUS_MD)
                    })
                    .access(Kind::Button, "")
                    .role("option")
                    .named(format!("{} {}", r.title, r.price).trim())
                    .attr("aria-selected", on.to_string())
                    .attr("data-home", r.key.clone())
                    .class(&class)
                    .sense(FOCUSABLE);
                let pressed = b.with(row, |b| {
                    b.with(
                        El::column()
                            .key("addr")
                            .gap(1.0)
                            .grow()
                            .min_w(0.0)
                            .class("addr"),
                        |b| {
                            b.add(El::text(&r.title, STRONG, TEXT_STRONG).key("t").cut());
                            b.add(El::text(&r.sub, SMALL, TEXT_MUTED).key("s").cut());
                        },
                    );
                    b.with(
                        El::column()
                            .key("price")
                            .align(AlignItems::FLEX_END)
                            .class("price"),
                        |b| {
                            if !r.price.is_empty() {
                                b.add(
                                    El::text(&r.price, Style::new(12.5, 650), TEXT_STRONG).key("p"),
                                );
                            }
                            if r.dear {
                                b.add(El::text("too dear", SMALL, BAD).key("d"));
                            }
                        },
                    );
                });
                if pressed.clicked && !on {
                    asked = Some(Ask::Home(r.key.clone()));
                }
            }
        });
    });
    s.asks.extend(asked);
}

/// A resident's face (`.face`): their portrait once drawn (an `img` in the mirror), else their initials.
/// Round and ringed in white over a small shadow, as today's (`size` with the ring).
fn face(b: &mut Build, m: &Member, size: f32) {
    let el = El::new()
        .key(("face", m.name.as_str()))
        .size(size, size)
        .fixed()
        .bg(SURFACE, size / 2.0)
        .shadow(SHADOW_SM)
        .attr("title", m.name.clone())
        .class("face");
    b.with(el, |b| {
        crate::screens::live::portrait(b, m.face, &m.name, Some(SURFACE), size);
        if m.face.is_some() {
            // (The tools wait for each face's `img`: one over the drawn picture, drawing nothing.)
            b.add(
                El::new()
                    .key("img")
                    .cover()
                    .through()
                    .role("img")
                    .named(&m.name),
            );
        }
    });
}

/// The world beside the panel: its figures, the way on, step 4's cards, the making panel.
fn view(b: &mut Build, s: &mut Setup) {
    // (The figures make way for the buttons at `NO_FIGURES` and under.)
    let figures = b.canvas()[0] > NO_FIGURES;
    b.with(
        El::new()
            .key("view")
            .grow()
            .min_w(0.0)
            .h_full()
            .class("view"),
        |b| {
            if figures && !s.figures.is_empty() {
                let stats = El::row()
                    .key("stats")
                    .absolute(Some(0.0), Some(0.0), None, None)
                    .gap(6.0)
                    .wrap()
                    .max_w(b.canvas()[0] * 0.45)
                    .class("stats")
                    .named("In figures");
                b.with(stats, |b| {
                    for (i, (bold, words)) in s.figures.iter().enumerate() {
                        let chip = El::row()
                            .key(i)
                            .gap(4.0)
                            .pad_xy(10.0, 5.0)
                            .look(
                                Look::fill(rgb(0xfafbfd, 0.8), RADIUS_PILL)
                                    .border(1.0, GLASS_MENU_BORDER),
                            )
                            .access(Kind::Box, &format!("{bold} {words}"));
                        b.with(chip, |b| {
                            b.add(El::text(bold, Style::new(12.5, 700), TEXT_STRONG).key("b"));
                            b.add(El::text(words, Style::new(12.5, 550), TEXT).key("w"));
                        });
                    }
                });
            }
            actions(b, s);
            if s.step == Step::Household {
                offer(b, s, Some(56.0));
            }
            if let Some(m) = &s.making {
                making(b, m);
            }
        },
    );
}

/// The way on, at the view's top right.
fn actions(b: &mut Build, s: &mut Setup) {
    // (Stacked: first in the view, over the world, at its left.)
    let el = El::row().key("actions");
    let stacked = stacked(b.canvas()[0], s.step);
    let el = if stacked {
        el.fixed().wrap()
    } else {
        el.absolute(None, Some(0.0), Some(0.0), None)
    };
    let el = el.gap(10.0).align(AlignItems::CENTER).class("actions");
    let busy = s.making.is_some() || s.waiting || !s.ready;
    b.with(el, |b| {
        // Its glow behind it, the world lighter round it (`.actions::before`; none stacked).
        if !stacked {
            let paper = |a| rgb(0xfcf9f3, a);
            b.add(
                El::new()
                    .key("glow")
                    .absolute(Some(-90.0), Some(-60.0), Some(-60.0), Some(-50.0))
                    .look(Look {
                        paint: Paint::RadialSides {
                            to: paper(0.0),
                            mid: 0.55,
                        },
                        color: paper(0.7),
                        ..Look::NONE
                    }),
            );
        }
        let chosen = s
            .focus
            .as_ref()
            .and_then(|k| s.offers.iter().find(|o| &o.key == k));
        let (words, class, live, ask) = match s.step {
            Step::Land | Step::Streets | Step::Town => {
                let next = client_logic::new_game::STEPS[s.step as usize]
                    .next
                    .unwrap_or("");
                let next = match (s.leaving, s.step) {
                    (true, Step::Streets) => "Bringing the streets up to date…",
                    (true, _) => "Bringing the town up to date…",
                    _ => next,
                };
                (
                    next.to_string(),
                    "btn primary",
                    !busy && !s.leaving && s.blocked.is_empty(),
                    Ask::Next,
                )
            }
            Step::Household => match chosen {
                Some(o) => (
                    format!("Play the {}s →", o.name),
                    "btn primary",
                    true,
                    Ask::Play(o.key.clone()),
                ),
                None => match &s.own {
                    Some(own) => (
                        format!("The {}s: choose a home →", own.name),
                        "btn primary",
                        true,
                        Ask::ChooseOwn,
                    ),
                    None => (
                        "Create your own →".to_string(),
                        "btn primary",
                        s.ready,
                        Ask::Create,
                    ),
                },
            },
            // (A home chosen and within their savings; "Move in" unless they stay in their own.)
            Step::Home => (
                if s.home.staying {
                    format!("Play the {}s →", s.home.family)
                } else {
                    "Move in →".to_string()
                },
                "btn primary move-in",
                s.ready && !s.home.chosen.is_empty() && s.home.warn.is_empty(),
                Ask::MoveIn,
            ),
        };
        if !s.blocked.is_empty() && matches!(s.step, Step::Streets | Step::Town) {
            let words = s.blocked.clone();
            b.add(
                El::text(&words, Style::new(12.5, 600), rgb(0xa3552c, 1.0))
                    .key("blocked")
                    .pad_xy(12.0, 6.0)
                    .bg(rgb(0xffffff, 0.8), RADIUS_PILL)
                    .access(Kind::Box, &words)
                    .role("status")
                    .class("blocked"),
            );
        }
        if way_on(b, &words, "", class, live, true, false) && live {
            s.asks.push(ask);
        }
    });
}

/// A button on (`.btn.primary`, or a card's small `.go`): its words, the arrow they end in drawn (the shipped face has
/// no "→"; the mirror's text keeps it, as the tools read it). `lit`: a `.go` in the accent (its card chosen; under the
/// pointer too), else in the accent's tint. Whether it was pressed.
fn way_on(
    b: &mut Build,
    words: &str,
    name: &str,
    class: &str,
    live: bool,
    primary: bool,
    lit: bool,
) -> bool {
    let label = words.strip_suffix(" →").unwrap_or(words);
    let arrow = (label.len() != words.len())
        .then(|| b.ui.drawings.named("setup.arrow"))
        .flatten();
    let lit = lit || b.held(b.id_of(("way-on", words))).0;
    let (ink, look, height) = if primary {
        (
            TEXT_INVERSE,
            Look::fill(ACCENT, RADIUS_MD).shadow(SHADOW_SM),
            40.0,
        )
    } else if lit {
        (TEXT_INVERSE, Look::fill(ACCENT, RADIUS_MD), 30.0)
    } else {
        (ACCENT, Look::fill(ACCENT_SOFT, RADIUS_MD), 30.0)
    };
    let mut el = El::row()
        .key(("way-on", words))
        .gap(6.0)
        .h(height)
        .pad_xy(if primary { 18.0 } else { 11.0 }, 0.0)
        .align(AlignItems::CENTER)
        .fixed()
        .look(look)
        .access(Kind::Button, words)
        .class(class);
    if !name.is_empty() {
        el = el.named(name);
    }
    el = if live {
        el.sense(FOCUSABLE)
    } else {
        el.attr("disabled", "").opacity(0.45)
    };
    let style = if primary {
        STRONG
    } else {
        Style::new(12.5, 700)
    };
    b.with(el, |b| {
        b.add(El::text(label, style, ink).key("label"));
        if let Some(id) = arrow {
            b.add(El::icon(id, if primary { 16.0 } else { 14.0 }, ink).key("arrow"));
        }
    })
    .clicked
}

/// Step 4's households to play, down the view's right `top` px under its top (None: stacked, under the world, across
/// the frame).
fn offer(b: &mut Build, s: &mut Setup, top: Option<f32>) {
    // (The cards `repeat(auto-fill, minmax(240px, 1fr))`; stacked, `minmax(210px, 1fr)` across the frame.)
    let (el, width, least) = match top {
        Some(top) => {
            let width = offer_width(b.canvas()[0]);
            let el = El::column()
                .absolute(None, Some(top), Some(0.0), Some(0.0))
                .w(width);
            (el, width, 240.0)
        }
        None => {
            let width = b.canvas()[0] - STACKED_PAD[0] - STACKED_PAD[2];
            let el = El::column()
                .grow()
                .style(|st| (st.flex_basis, st.flex_grow) = (Dimension::length(0.0), 1.3));
            (el, width, 210.0)
        }
    };
    let columns = (((width - 30.0 + 8.0) / (least + 8.0)).floor() as u16).max(1);
    let el = el
        .key("offer")
        .look(glass_menu())
        .clip()
        .class("offer menu-glass")
        .named("Households to play");
    let offer = b.with(el, |b| {
        let head = El::row()
            .key("offer-head")
            // (`.offer`'s `padding: 12px 8px 8px 14px` round `.offer-head`'s `0 6px 10px 2px`.)
            .pad_ltrb(16.0, 12.0, 14.0, 10.0)
            .gap(8.0)
            .align(AlignItems::CENTER)
            .justify(JustifyContent::SPACE_BETWEEN)
            .class("offer-head");
        b.with(head, |b| {
            b.add(
                El::text("WHO YOU COULD PLAY", EYEBROW, EYEBROW_INK)
                    .key("eyebrow")
                    .class("eyebrow"),
            );
            let dice = b.ui.drawings.named("icon.ui.dice");
            let tip = if s.all_shown {
                "Every household here is shown"
            } else {
                ""
            };
            let others = Button::new("Show others")
                .tone(Tone::Ghost)
                .with_icon(dice)
                .disabled(s.all_shown)
                .tip(tip)
                .class("btn ghost small");
            if b.button(others).clicked && !s.all_shown {
                s.asks.push(Ask::ShowOthers);
            }
        });
        // (Keyed by the page shown: another page starts at the top, as `showOthers` scrolls up.)
        let page = s.offers.first().map(|o| o.key.clone());
        let cards = El::column()
            .key(("cards", page))
            .gap(8.0)
            // (`.offer`'s padding round `.cards`' `2px 6px 6px 2px`.)
            .pad_ltrb(16.0, 2.0, 14.0, 14.0)
            .class("cards");
        b.scroll(cards, |b| {
            own_card(b, s.own.as_ref(), &mut s.asks);
            if s.offers.is_empty() {
                let words = "Nobody lives here yet: you will be the first to move in.";
                b.add(
                    El::text(words, SMALL, TEXT_MUTED)
                        .key("empty")
                        .wrapped()
                        .class("empty"),
                );
            }
            b.with(El::new().key("grid").grid(columns).gap(8.0), |b| {
                for i in 0..s.offers.len() {
                    card(b, s, i);
                }
            });
        });
    });
    // (The tags keep clear of it: where the last layout put it.)
    if let Some([x, y, w, h]) = b.rect(offer.id) {
        s.blocks.push([x, y, x + w, y + h]);
    }
}

/// The player's own household (`.card.own`): "Create your own" (first and across the columns, a dashed accent border
/// round the accent's tint, a plus in an accent disc) until one is made in Creation, then the household made, to change
/// or to choose (`.made`).
fn own_card(b: &mut Build, own: Option<&Offer>, asks: &mut Vec<Ask>) {
    // (The dashed border: a drawing the card's size, laid out last time; made again when that changes.)
    let id = b.id_of("own");
    let dashes = b.rect(id).filter(|_| own.is_none()).map(|[_, _, w, h]| {
        let view = [0.0, 0.0, w, h];
        match b.ui.drawings.named("setup.own") {
            Some(d) if b.ui.drawings.get(d).is_some_and(|d| d.view == view) => d,
            _ => {
                let mut d = Drawing::new(view);
                d.shapes.push(Shape {
                    d: path::rect(0.5, 0.5, w - 1.0, h - 1.0, RADIUS_MD - 0.5),
                    ink: Ink::Stroke {
                        width: 1.0,
                        dash: [3.0, 3.0],
                        round: false,
                    },
                    color: [1.0; 4],
                });
                b.ui.drawings.name("setup.own", d)
            }
        }
    });
    let mut card = El::row()
        .key("own")
        .gap(14.0)
        .align(AlignItems::CENTER)
        .bg(rgb(0x5b7cfa, 0.084), RADIUS_MD);
    card = match own {
        Some(_) => card
            .look(Look::fill(rgb(0x5b7cfa, 0.084), RADIUS_MD).border(1.0, rgb(0x5b7cfa, 0.45)))
            .class("card own made"),
        None => card
            .pad(12.0)
            .access(Kind::Button, "")
            .named("Create your own")
            .class("card own pick create")
            .sense(FOCUSABLE),
    };
    let r = b.with(card, |b| {
        if let Some(id) = dashes {
            b.add(El::new().key("dashes").cover().look(Look {
                paint: Paint::Mask(id),
                color: rgb(0x5b7cfa, 0.45),
                ..Look::NONE
            }));
        }
        let Some(o) = own else {
            let plus = El::new()
                .key("plus")
                .size(40.0, 40.0)
                .fixed()
                .center()
                .bg(ACCENT, 20.0)
                .class("plus");
            b.with(plus, |b| b.icon("icon.ui.plus", 22.0, TEXT_INVERSE));
            b.with(El::column().key("info").gap(2.0).grow().min_w(0.0), |b| {
                b.add(El::text("Create your own", STRONG, TEXT_STRONG).key("b"));
                let words = "Make a household in Creation, then choose its home.";
                b.add(
                    El::text(words, Style::new(12.0, 550), TEXT_MUTED)
                        .key("w")
                        .wrapped()
                        .class("where"),
                );
            });
            return;
        };
        let name = format!("Choose your own household, the {}s", o.name);
        let pick = El::row()
            .key("pick")
            .grow()
            .min_w(0.0)
            .gap(14.0)
            .pad(12.0)
            .align(AlignItems::CENTER)
            .access(Kind::Button, "")
            .named(&name)
            .class("pick")
            .sense(FOCUSABLE);
        let chose = b.with(pick, |b| {
            b.with(El::row().key("faces").class("faces"), |b| {
                for (k, m) in o.members.iter().enumerate() {
                    let over =
                        El::new()
                            .key(k)
                            .margin(if k == 0 { 0.0 } else { -12.0 }, 0.0, 0.0, 0.0);
                    b.with(over, |b| face(b, m, 36.0));
                }
            });
            b.with(El::column().key("info").gap(2.0).grow().min_w(0.0), |b| {
                b.add(El::text(&format!("The {}s", o.name), STRONG, TEXT_STRONG).key("b"));
                b.add(
                    El::text("Your own household", Style::new(12.0, 550), TEXT_MUTED)
                        .key("w")
                        .class("where"),
                );
                let names: Vec<&str> = o.members.iter().map(|m| m.name.as_str()).collect();
                b.add(
                    El::text(&names.join(", "), Style::new(12.0, 550), TEXT_MUTED)
                        .key("m")
                        .cut()
                        .class("members"),
                );
            });
        });
        if chose.clicked {
            asks.push(Ask::ChooseOwn);
        }
        let acts = El::row()
            .key("card-actions")
            .gap(6.0)
            .pad_ltrb(0.0, 0.0, 10.0, 0.0)
            .align(AlignItems::CENTER)
            .class("card-actions");
        b.with(acts, |b| {
            let change = Button::new("Change")
                .tone(Tone::Ghost)
                .class("btn ghost small");
            if b.button(change).clicked {
                asks.push(Ask::Create);
            }
            if way_on(b, "Choose →", "", "btn small go", true, false, false) {
                asks.push(Ask::ChooseOwn);
            }
        });
    });
    if own.is_none() && r.clicked {
        asks.push(Ask::Create);
    }
}

/// Household `i`'s card: its faces, price band, where and who; a look at their home, and Play.
fn card(b: &mut Build, s: &mut Setup, i: usize) {
    let o = &s.offers[i];
    let focus = s.focus.as_deref() == Some(o.key.as_str());
    let look = if focus {
        Look::fill(SURFACE, RADIUS_MD)
            .border(1.5, ACCENT)
            .shadow(SHADOW_SM)
    } else {
        surface()
    };
    // (`min-width: 0`: its column's own width, as the TS's `minmax(…, 1fr)` tracks, its lines cut short within it.)
    let el = El::column()
        .key(o.key.as_str())
        .min_w(0.0)
        .pad(10.0)
        .gap(6.0)
        .look(look)
        .attr("data-home", o.key.clone())
        .class(if focus { "card focus" } else { "card" });
    let mut asked = None;
    b.with(el, |b| {
        let name = format!("Look at the {}s' home", o.name);
        let pick = El::column()
            .key("pick")
            .gap(6.0)
            .access(Kind::Button, "")
            .named(&name)
            .attr("aria-pressed", focus.to_string())
            .class("pick")
            .sense(FOCUSABLE);
        let r = b.with(pick, |b| {
            let top = El::row()
                .key("top")
                .gap(6.0)
                .align(AlignItems::CENTER)
                .justify(JustifyContent::SPACE_BETWEEN);
            b.with(top, |b| {
                b.with(El::row().key("faces").class("faces"), |b| {
                    // (Each over the one before by 12 px, as today's.)
                    for (k, m) in o.members.iter().enumerate() {
                        let over = El::new().key(k).margin(
                            if k == 0 { 0.0 } else { -12.0 },
                            0.0,
                            0.0,
                            0.0,
                        );
                        b.with(over, |b| face(b, m, 40.0));
                    }
                });
                if let Some((band, words)) = &o.band {
                    // (Today's: a grey pill, the band's coins gold, the rest the muted ink at 28 %.)
                    let pill = El::row()
                        .key("band")
                        .gap(1.0)
                        .pad_xy(8.0, 3.0)
                        .bg(rgb(0x1d2230, 0.06), RADIUS_PILL)
                        .fixed()
                        .named(words)
                        .class("band");
                    b.with(pill, |b| {
                        for n in 1..=3u8 {
                            let ink = if n <= *band {
                                rgb(0x8a6a1f, 1.0)
                            } else {
                                rgb(0x5a6274, 0.28)
                            };
                            b.add(El::text("$", Style::new(12.0, 750), ink).key(n));
                        }
                    });
                }
            });
            b.add(El::text(&format!("The {}s", o.name), STRONG, TEXT_STRONG).key("name"));
            let where_ = format!("{} · {}", o.street, o.place);
            b.with(
                El::row()
                    .key("where-row")
                    .gap(6.0)
                    .align(AlignItems::CENTER),
                |b| {
                    b.add(
                        El::text(&where_, Style::new(12.0, 550), TEXT_MUTED)
                            .key("where")
                            .cut()
                            .min_w(0.0)
                            .class("where"),
                    );
                    if o.village {
                        let badge = El::text("village", Style::new(11.0, 550), rgb(0x2f6a3e, 1.0))
                            .key("village")
                            .pad_xy(6.0, 1.0)
                            .bg(rgb(0x468c5a, 0.14), RADIUS_PILL)
                            .fixed()
                            .class("village");
                        b.add(badge);
                    }
                },
            );
            b.with(El::column().key("members").gap(1.0).class("members"), |b| {
                for m in &o.members {
                    let line = if m.traits.is_empty() {
                        m.who.clone()
                    } else {
                        format!("{} · {}", m.who, m.traits)
                    };
                    b.add(
                        El::text(&line, SMALL, TEXT)
                            .key(m.name.as_str())
                            .cut()
                            .class("member"),
                    );
                }
            });
        });
        if r.clicked {
            asked = Some(Ask::Look(o.key.clone()));
        }
        b.with(
            El::row()
                .key("card-actions")
                .justify(JustifyContent::END)
                .class("card-actions"),
            |b| {
                if way_on(
                    b,
                    "Play →",
                    &format!("Play the {}s", o.name),
                    "btn small go",
                    true,
                    false,
                    focus,
                ) {
                    asked = Some(Ask::Play(o.key.clone()));
                }
            },
        );
    });
    s.asks.extend(asked);
}

/// The making panel over the view: its title, a bar, each part ticked off or under way.
fn making(b: &mut Build, m: &Making) {
    let done = m.steps.iter().filter(|(k, _)| m.done.contains(k)).count();
    let share = done as f32 / m.steps.len().max(1) as f32;
    let current = m
        .steps
        .iter()
        .find(|(k, _)| !m.done.contains(k))
        .map(|(k, _)| *k);
    let wrap = El::row()
        .key("making-wrap")
        .cover()
        .justify(JustifyContent::CENTER)
        .align(AlignItems::CENTER)
        .through();
    b.with(wrap, |b| {
        let el = El::column()
            .key("making")
            .w(300.0)
            .pad(18.0)
            .gap(10.0)
            .look(glass_menu())
            .role("status")
            .attr("aria-live", "polite")
            .named(&m.title)
            .class("making menu-glass")
            .enter(Move::FADE.over(FAST));
        b.with(el, |b| {
            b.add(
                El::text(&m.title.to_uppercase(), EYEBROW, EYEBROW_INK)
                    .key(("title", m.title.as_str()))
                    .class("eyebrow"),
            );
            b.with(
                El::new()
                    .key("bar")
                    .h(4.0)
                    .w_full()
                    .bg(HAIRLINE, 2.0)
                    .clip()
                    .class("bar"),
                |b| {
                    b.add(
                        El::new()
                            .key("fill")
                            .h(4.0)
                            .style(|st| st.size.width = Dimension::percent(share))
                            .bg(ACCENT, 2.0),
                    );
                },
            );
            b.with(El::column().key("list").gap(5.0).role("list"), |b| {
                for (k, label) in &m.steps {
                    let (is_done, now) = (m.done.contains(k), current == Some(*k));
                    let class = if is_done {
                        "done"
                    } else if now {
                        "now"
                    } else {
                        "next"
                    };
                    let row = El::row()
                        .key(*k)
                        .gap(8.0)
                        .align(AlignItems::CENTER)
                        .role("listitem")
                        .class(class);
                    b.with(row, |b| {
                        b.with(
                            El::new().key("mark").size(14.0, 14.0).fixed().center(),
                            |b| {
                                if is_done {
                                    // (A drawing: the shipped face has no "✓".)
                                    if let Some(tick) = b.ui.drawings.named("setup.tick") {
                                        b.add(El::icon(tick, 14.0, GOOD).key("tick"));
                                    }
                                } else if now {
                                    b.spinner(12.0);
                                }
                            },
                        );
                        let ink = if is_done || now { TEXT } else { TEXT_MUTED };
                        b.add(El::text(label, Style::new(13.0, 550), ink).key("label"));
                    });
                }
            });
        });
    });
}

/// Step 1's Shape panel: the brushes (`LandPalette`, `screens::editor::land`) and the keys' line; "Surveying the land…"
/// until the land is.
fn shape_panel(b: &mut Build, s: &mut Setup) {
    use crate::screens::editor::land::{Palette, PaletteAsk, palette};
    let el = El::column()
        .key("shape")
        .gap(12.0)
        .pad_ltrb(PAD, 4.0, PAD, 16.0)
        .class("shape");
    b.with(el, |b| {
        if !s.shape.ready {
            let status = El::row()
                .key("surveying")
                .gap(10.0)
                .margin(0.0, 18.0, 0.0, 18.0)
                .align(AlignItems::CENTER)
                .role("status")
                .class("surveying");
            b.with(status, |b| {
                b.spinner(16.0);
                let words = if s.making.is_some() {
                    "Making the land…"
                } else {
                    "Surveying the land…"
                };
                b.add(El::text(words, Style::new(13.0, 600), TEXT_STRONG).key("words"));
            });
            return;
        }
        let mut p = Palette {
            brush: s.shape.brush,
            can_undo: s.shape.can_undo,
            can_redo: s.shape.can_redo,
            can_reset: s.shape.can_reset,
            hint: s.shape.hint.as_deref(),
            confirming: s.shape.confirming,
            row: false,
            undo_redo: true,
        };
        let asked = palette(b, &mut p);
        s.shape.confirming = p.confirming;
        s.asks.extend(asked.into_iter().map(|a| match a {
            PaletteAsk::Brush(brush) => {
                s.shape.brush = brush;
                Ask::Brush(brush)
            }
            PaletteAsk::Undo => Ask::LandUndo,
            PaletteAsk::Redo => Ask::LandRedo,
            PaletteAsk::Reset => Ask::LandReset,
        }));
        // The keys' line (`.keys`).
        let keys = El::row()
            .key("keys")
            .wrap()
            .align(AlignItems::CENTER)
            .class("keys");
        b.with(keys, |b| {
            let style = Style::new(11.5, 500);
            let strong = Style::new(11.5, 650);
            // (Word by word, so the line wraps between words as today's paragraph does.)
            let words = [
                ("Left", true),
                ("paints", false),
                ("·", false),
                ("right", true),
                ("turns", false),
                ("·", false),
                ("middle", true),
                ("or", false),
                ("Space", false),
                ("pans", false),
                ("·", false),
                ("wheel", false),
                ("zooms", false),
            ];
            let space = b.ui.text.shape(" ", style, None, Flow::Line).width;
            for (k, (word, bold)) in words.into_iter().enumerate() {
                let gap = if k + 1 < words.len() { space } else { 0.0 };
                if word == "Space" {
                    let kbd = El::row()
                        .key(k)
                        .pad_xy(5.0, 0.0)
                        .margin(0.0, 0.0, gap, 0.0)
                        .bg(HAIRLINE, 4.0)
                        .class("kbd");
                    b.with(kbd, |b| {
                        b.add(El::text(word, Style::new(11.0, 500), TEXT_MUTED).leading(1.5));
                    });
                    continue;
                }
                let el = if bold {
                    El::text(word, strong, TEXT)
                } else {
                    El::text(word, style, TEXT_MUTED)
                };
                b.add(el.key(k).leading(1.5).margin(0.0, 0.0, gap, 0.0));
            }
        });
    });
}
