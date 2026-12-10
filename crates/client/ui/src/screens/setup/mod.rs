//! New game: the five steps in one frame. A slim panel down the left (a head with the way
//! back, the step and what names the world, then its choices, scrolling when they do not fit), the world in the rest
//! of the screen, the way on at its top right, the world in figures at its top left, the making panel over it while
//! a world is made, and in step 4 the households to play down its right.
//!
//! The screens are functions of `Setup`, the state they show. The worlds themselves (the drafts, the town worker's
//! jobs, the people) are the app's (`client/app/src/main_loop/setup.rs`): it fills `Setup` with what each step shows,
//! already in words, and does what the player asked (`Setup::asks`).

mod create;
mod home_panel;
mod homes_list;
mod household_panel;
mod land_panel;
mod shape_panel;
#[cfg(test)]
mod tests;
mod town_panel;

pub use create::{CREATOR_IMAGE, Creator};
use home_panel::*;
use homes_list::*;
use household_panel::*;
pub use land_panel::place_key;
use land_panel::*;
use shape_panel::*;
use town_panel::*;

use crate::a11y::Kind;
use crate::kit::path::{self, Drawing, Ink, Shape};
use crate::kit::theme::*;
use crate::kit::widgets::FOCUSABLE;
use crate::kit::{Build, Button, El, Field, Move, Tone};
use crate::layout::taffy::{AlignItems, AlignSelf, Dimension, JustifyContent};
use crate::layout::{Look, Paint, Shadow, sense};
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
    /// Their skin (`--skin`, 0xrrggbb), a tint of it under their face (`.face`).
    pub skin: Option<u32>,
    /// Step 5 (`ChooseHome`'s `.person`): "59 · Estate Gardens Manager", their bonds in the household ("Partner of
    /// Quentin"), their traits and then their perks (true) as chips.
    pub about: String,
    pub bonds: String,
    pub chips: Vec<(String, bool)>,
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

/// Step 5 as `ChooseHome` shows it: whose, where they live, the home chosen (their own, or one for sale) with its
/// choices and figures, the homes to choose from, and under the stage the shots and which homes are lit.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Home {
    pub family: String,
    pub members: Vec<Member>,
    /// "Living at 4 Mill Lane", or "Moving in".
    pub living: String,
    /// The home group's eyebrow ("The home chosen", "Their home", "A home"), and its hint with none chosen.
    pub heading: String,
    pub hint: String,
    /// "Start with" (0 the house, 1 an empty lot), when it can be chosen; the garden's size (its index) and its sizes
    /// (each disabled when it does not fit), when it can be changed.
    pub start_with: Option<usize>,
    pub garden: Option<(usize, Vec<(&'static str, bool)>)>,
    /// The home chosen's card: its place, its name, what it is (`.house`: "A flat · Floor 1", the house's name, "An
    /// empty lot") and its words.
    pub area: String,
    pub name: String,
    pub kind: String,
    pub what: String,
    /// The chosen flat's building's flats to choose from (two or more).
    pub flats: Vec<FlatPick>,
    /// Its figures (`dl`: label, value, the small line under the value).
    pub lines: Vec<(String, String, String)>,
    /// Too dear; not enough beds.
    pub warn: Vec<String>,
    pub note: String,
    /// The closest neighbours ("The Nwosus", "3 Cedarwood Way").
    pub neighbours: Vec<(String, String)>,
    /// The household stays in its own home.
    pub staying: bool,
    /// Move in is shut: why (its title), and whether it is (too dear, none chosen).
    pub shut: Option<String>,
    /// Fewer bed places than sleepers: what Move in asks first ("Not enough beds"), and whether it is asking.
    pub beds: Option<String>,
    pub asking_beds: bool,
    /// The homes to choose from (`ChooseHome`'s list) with its title, and the one chosen (its key).
    pub list: String,
    pub rows: Vec<HomeRow>,
    pub chosen: String,
    /// Under the stage: each area's name and its homes lit, the chip on (0 "Whole world", 1 + an area; None: the camera
    /// on the home chosen); whether "Within savings" / "All for sale" is offered, all shown, and their counts.
    pub areas: Vec<(String, usize)>,
    pub chip: Option<usize>,
    pub lit_choice: bool,
    pub lit_all: bool,
    pub within: usize,
    pub for_sale: usize,
}

/// A flat of the chosen flat's building (`.flats` radio): its key, "Flat 2", "Floor 1 · 2 beds · $90,000", whether it
/// is the one chosen and whether it is too dear.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FlatPick {
    pub key: String,
    pub title: String,
    pub sub: String,
    pub on: bool,
    pub dear: bool,
}

/// A home in step 5's list: its key and lot, the building whose flats it is among (a header over the first of them),
/// its line and the words under it, its price, whether it is beyond the household's savings, theirs, a flat.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HomeRow {
    pub key: String,
    pub slot: usize,
    pub building: Option<String>,
    pub title: String,
    pub sub: String,
    pub price: String,
    pub dear: bool,
    pub own: bool,
    pub unit: bool,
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
    /// Its lot is the one under the pointer (`.tag.hover`).
    pub hover: bool,
    /// Moved off its lot to find room (`.pin.edge`): smaller, faded, no stem.
    pub edge: bool,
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
    /// Step 5: a home chosen (its key), Move in; the camera to the whole world (None) or an area; every home for sale
    /// lit or only those within their savings; "Start with" an empty lot or the house; the garden's size (its index);
    /// the list opened or closed; a home of the list looked at (its lot; None: none).
    Home(String),
    MoveIn,
    Shot(Option<usize>),
    LitAll(bool),
    EmptyLot(bool),
    Garden(usize),
    HomesOpen(bool),
    HomeHover(Option<usize>),
    /// Step 1: the land's choices or the brushes (Shape the land); the brush as the palette set it; undo, redo, the
    /// land put back as surveyed.
    Shape(bool),
    Brush(client_logic::land_tools::BrushState),
    LandUndo,
    LandRedo,
    LandReset,
    /// Step 4: Creation opened (or the household made there changed), the household made there played. In Creation:
    /// a change to the household, the way back and on, the stage's framing (0 the body, 1 the face), a sample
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
    /// Step 5, and its list opened or closed by the player (None: as the canvas has it, open when narrow).
    pub home: Home,
    pub homes_open: Option<bool>,
    /// The list's row under the pointer as last told (`Ask::HomeHover`).
    pub row_hover: Option<usize>,
    /// The stage's tags laid out, and the boxes over the town they keep clear of (interface px: left, top, right,
    /// bottom; as last laid out).
    pub tags: Vec<StageTag>,
    pub blocks: Vec<[f32; 4]>,
    /// The tag under the pointer as last told (`Ask::TagHover`).
    pub tag_hover: Option<usize>,
    pub asks: Vec<Ask>,
    /// Steps 2 and 3: the town editor, what keeps the way on shut (said by it), the way on waiting for the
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

/// A question asked in the panel before a choice throws the player's own work away.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Asked {
    pub text: String,
    pub yes: String,
    pub no: String,
}

/// Steps 4 and 5's titles (`.town-name`, `.title`: 22 px at 750).
const STEP_TITLE: Style = Style::new(22.0, 750).spaced(-0.02);
/// The panel's padding (`--pad`).
const PAD: f32 = 18.0;
const EYEBROW_INK: Color = rgb(0x4a5163, 1.0);
const LEDE_INK: Color = rgb(0x3b4254, 1.0);
const SUB: Style = Style::new(10.5, 650).spaced(0.08);
/// `.eyebrow`: the kit's small capitals, `letter-spacing: 0.08em`.
const EYEBROW: Style = crate::kit::theme::EYEBROW.spaced(0.08);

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
    /// The lot of step 5's list's row under the pointer, as this frame's list found it (`homes_list`).
    static ROW_HOVER: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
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
    let from = s.asks.len();
    if s.creator.is_some() {
        create::screen(b, s);
        return;
    }
    ghost(b, s);
    if stacked(b.canvas()[0], s.step) {
        let tag = tags(b, s);
        stacked_screen(b, s);
        hovers(s, from, tag, ROW_HOVER.take());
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
    let tag = tags(b, s);
    b.with(frame, |b| {
        side(b, s, side_w);
        view(b, s);
    });
    hovers(s, from, tag, ROW_HOVER.take());
}

/// A mountain's ghost while it is dragged out: drawn over the picture and in the page (`kit::ghost`; `Kind::Path`:
/// the tools wait for it).
fn ghost(b: &mut Build, s: &Setup) {
    crate::kit::ghost::ghost(b, &s.shape.ghost);
}

/// A tag's pill (`TownStage`'s `.tag`): its padding (left, top, right, bottom), its dot and the ring round it (the dot's
/// shadow), the gap after it, its title's and line's styles (`line-height: 1.15`), and the stem under it.
const TAG_PAD: [f32; 4] = [9.0, 6.0, 12.0, 6.0];
const TAG_DOT: f32 = 10.0;
const TAG_RING: f32 = 3.0;
const TAG_GAP: f32 = 8.0;
const TAG_TITLE: Style = Style {
    line: 1.15,
    ..Style::new(13.0, 700).spaced(-0.01)
};
const TAG_SUB: Style = Style {
    line: 1.15,
    ..Style::new(11.0, 550)
};
const TAG_STEM: [f32; 2] = [2.0, 9.0];
/// `--tag-shadow`, `--tag-shadow-hover` and the selected tag's (CSS `0 6px 18px` at 28 %, `0 10px 26px` at 34 %,
/// `0 10px 28px` of the accent at 45 %: ours has no colour, so a dark one a little fainter).
const TAG_SHADOW: Shadow = Shadow {
    blur: 9.0,
    drop: 6.0,
    alpha: 0.28,
};
const TAG_SHADOW_HOVER: Shadow = Shadow {
    blur: 13.0,
    drop: 10.0,
    alpha: 0.34,
};
const TAG_SHADOW_SELECTED: Shadow = Shadow {
    blur: 14.0,
    drop: 10.0,
    alpha: 0.3,
};

/// The size (interface px, its stem not in it) of the tag saying `title` over `sub`, as `tags` lays it out: what the
/// stage's tags are laid out at.
pub fn tag_size(text: &mut Text, title: &str, sub: &str) -> [f32; 2] {
    let [l, t, r, bottom] = TAG_PAD;
    let line = |text: &mut Text, words: &str, style: Style| {
        let shaped = text.shape(words, style, None, Flow::Line);
        (shaped.width, shaped.height)
    };
    let (mut w, mut h) = line(text, title, TAG_TITLE);
    if !sub.is_empty() {
        let (sw, sh) = line(text, sub, TAG_SUB);
        (w, h) = (w.max(sw), h + sh);
    }
    [l + TAG_DOT + TAG_GAP + w + r, t + h.max(TAG_DOT) + bottom]
}

/// The stage's tags (`TownStage`'s `.tags`): each a pill on a stem standing on its lot, centred across it, under the
/// panels; the hovered one white and lifted (`.tag.hover`), the selected one the accent's and lifted (`.tag.selected`);
/// a press asks for its lot.
fn tags(b: &mut Build, s: &mut Setup) -> Option<usize> {
    if s.tags.is_empty() {
        return None;
    }
    let (mut asked, mut hovered) = (None, None);
    b.with(El::new().key("tags").cover().class("tags"), |b| {
        for t in &s.tags {
            // (The pin: the stem's foot 1 px over the lot's point, the tag on it; lifted together.)
            let anchor = El::column()
                .key(t.plot)
                .absolute(Some(t.at[0]), Some(t.at[1] - 1.0), None, None)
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
                let (fill, shadow, lift) = if t.selected {
                    (ACCENT, TAG_SHADOW_SELECTED, -4.0)
                } else if t.hover {
                    (SURFACE, TAG_SHADOW_HOVER, -3.0)
                } else {
                    (rgb(0xffffff, 0.93), TAG_SHADOW, 0.0)
                };
                let (title_ink, sub_ink) = if t.selected {
                    (TEXT_INVERSE, rgb(0xffffff, 0.85))
                } else {
                    (TEXT_STRONG, TEXT_MUTED)
                };
                // (Scaled about the tag's middle: the selected 1.06, one moved off its lot 0.92, at 86 % and
                // without its stem. The kit has no transform: the tag laid out at that scale, its bottom moved
                // as the middle's scaling moves it; the scene places it at its own size.)
                let edge = t.edge && !t.selected;
                let k = if t.selected {
                    1.06
                } else if edge {
                    0.92
                } else {
                    1.0
                };
                let [_, height] = tag_size(&mut b.ui.text, &t.title, &t.sub);
                // (Scaled about its middle, its bottom rises by half of what it loses: a shift up is negative.)
                let lift = lift - height * (1.0 - k) / 2.0;
                let pad = TAG_PAD.map(|v| v * k);
                let (title_style, sub_style) = (
                    Style {
                        size: TAG_TITLE.size * k,
                        ..TAG_TITLE
                    },
                    Style {
                        size: TAG_SUB.size * k,
                        ..TAG_SUB
                    },
                );
                let pin = El::column()
                    .key("pin")
                    .fixed()
                    .align(AlignItems::CENTER)
                    .shift(0.0, lift)
                    .opacity(if edge { 0.86 } else { 1.0 });
                b.with(pin, |b| {
                    let tag = El::row()
                        .key("tag")
                        .fixed()
                        .gap(TAG_GAP * k)
                        .align(AlignItems::CENTER)
                        .pad_ltrb(pad[0], pad[1], pad[2], pad[3])
                        .look(Look::fill(fill, RADIUS_PILL).shadow(shadow))
                        .access(Kind::Button, "")
                        .named(&name)
                        .class(&format!(
                            "tag {}{}{}",
                            t.kind,
                            if t.hover { " hover" } else { "" },
                            if t.selected { " selected" } else { "" }
                        ))
                        .sense(FOCUSABLE);
                    let r = b.with(tag, |b| {
                        // (The ring is the dot's shadow: round it, not in the layout.)
                        let (d, w) = (TAG_DOT * k, TAG_RING * k);
                        let ringed = El::new()
                            .key("dot")
                            .size(d + 2.0 * w, d + 2.0 * w)
                            .margin(-w, -w, -w, -w)
                            .fixed()
                            .center()
                            .bg(rgb(dot, ring), d / 2.0 + w);
                        b.with(ringed, |b| {
                            b.add(El::new().size(d, d).bg(rgb(dot, 1.0), d / 2.0));
                        });
                        b.with(El::column().key("text"), |b| {
                            b.add(El::text(&t.title, title_style, title_ink).key("title"));
                            if !t.sub.is_empty() {
                                b.add(El::text(&t.sub, sub_style, sub_ink).key("sub"));
                            }
                        });
                    });
                    // (Hidden on a tag moved off its lot; its room kept.)
                    b.add(
                        El::new()
                            .key("stem")
                            .size(TAG_STEM[0] * k, TAG_STEM[1] * k)
                            .fixed()
                            .bg(if edge { [0.0; 4] } else { fill }, 1.0)
                            .through(),
                    );
                    if r.clicked {
                        asked = Some(Ask::Tag(t.plot));
                    }
                    if r.hovered {
                        hovered = Some(t.plot);
                    }
                });
            });
        }
    });
    s.asks.extend(asked);
    hovered
}

/// The tag or list row under the pointer told when it changes (`Ask::TagHover`, `Ask::HomeHover`), before what this
/// frame's build asked from `from` on (a tag pressed tells its hover first).
fn hovers(s: &mut Setup, from: usize, tag: Option<usize>, row: Option<usize>) {
    let mut told = Vec::new();
    if tag != s.tag_hover {
        s.tag_hover = tag;
        told.push(Ask::TagHover(tag));
    }
    if row != s.row_hover {
        s.row_hover = row;
        told.push(Ask::HomeHover(row));
    }
    s.asks.splice(from..from, told);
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
                El::text(&s.name, STEP_TITLE, TEXT_STRONG)
                    .leading(1.2)
                    .margin(0.0, 2.0, 0.0, 0.0)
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
                El::text(&title, STEP_TITLE, TEXT_STRONG)
                    .leading(1.2)
                    .margin(0.0, 2.0, 0.0, 0.0)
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
            // the two share the height.)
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
                    if s.step == Step::Home {
                        below(b, s);
                    }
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
        // (The glass' 1 px border takes room as a CSS border does: a look's border is only drawn.)
        .pad(1.0)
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
            if b.segmented_at(c.label, &c.options, &mut chosen, true, 13.0) {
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
