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

#[cfg(test)]
mod tests;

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
    pub asks: Vec<Ask>,
}

/// The panel's padding (`--pad`).
const PAD: f32 = 18.0;
const EYEBROW_INK: Color = rgb(0x4a5163, 1.0);
const LEDE_INK: Color = rgb(0x3b4254, 1.0);
const SUB: Style = Style::new(10.5, 650);
/// Under this canvas width (interface pixels) the view stacks its parts.
const NARROW: f32 = 900.0;

/// The frame's padding (left, top, right, bottom) and the gap between the side panel and the view.
const FRAME_PAD: [f32; 4] = [28.0, 20.0, 28.0, 24.0];
const FRAME_GAP: f32 = 24.0;

/// The side panel's width on a canvas `width` wide (`clamp(300px, 24%, 340px)`).
fn side_width(width: f32) -> f32 {
    (width * 0.24).clamp(300.0, 340.0)
}

/// The view beside the side panel (left, top, right, bottom; interface px) on a canvas of `canvas`: what the stage's
/// shots frame the town into (`TownStage`'s `.stage`, which fills `.view`; in step 4 its column beside the cards,
/// `ChooseHousehold`'s `.split`, unless the window is narrow).
pub fn stage_box(canvas: [f32; 2], step: Step) -> [f32; 4] {
    let [l, t, r, b] = FRAME_PAD;
    let beside = if step == Step::Household && canvas[0] >= NARROW {
        offer_width(canvas[0], false) + 20.0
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

/// Step 4's cards' width on a canvas `canvas` wide (`clamp(340px, 38%, 700px)` of the view beside the side panel; a
/// narrow window keeps the column it had).
fn offer_width(canvas: f32, narrow: bool) -> f32 {
    let [l, _, r, _] = FRAME_PAD;
    let view = canvas - l - r - side_width(canvas) - FRAME_GAP;
    if narrow {
        (canvas * 0.3).clamp(300.0, 400.0)
    } else {
        (view * 0.38).clamp(340.0, 700.0)
    }
}

/// The New game screens for this frame (over the menu's backdrop or the stage's town, which the caller draws).
pub fn screen(b: &mut Build, s: &mut Setup) {
    s.blocks.clear();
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
        return;
    }
    let mut asked = None;
    b.with(El::new().key("tags").cover().class("tags"), |b| {
        for t in &s.tags {
            let anchor = El::column()
                .key(t.plot)
                .absolute(Some(t.at[0]), Some(t.at[1] - 10.0), None, None)
                .size(0.0, 0.0)
                .align(AlignItems::CENTER)
                .justify(JustifyContent::FLEX_END);
            b.with(anchor, |b| {
                let dot = match t.kind {
                    "home" => rgb(0x5b7cfa, 1.0),
                    "mine" => rgb(0xe0a526, 1.0),
                    "sale" => rgb(0x2f8a5b, 1.0),
                    _ => rgb(0x8a6fd1, 1.0),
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
                    b.add(
                        El::new()
                            .key("dot")
                            .size(TAG_DOT, TAG_DOT)
                            .fixed()
                            .bg(dot, TAG_DOT / 2.0),
                    );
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
            });
        }
    });
    s.asks.extend(asked);
}

/// The panel down the left: the head (the way back, the step, the step's own head), then the choices.
fn side(b: &mut Build, s: &mut Setup, width: f32) {
    let (label, back) = match s.step {
        Step::Land => ("A new land", "Menu"),
        Step::Streets => ("The streets and zones", "Land"),
        Step::Town => ("The town", "Streets & zones"),
        Step::Household => ("Your household", "Build"),
        Step::Home => ("The home", "Household"),
    };
    let el = El::column()
        .key("side")
        .w(width)
        .fixed()
        .max_h(b.canvas()[1] - 44.0)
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
            let icon = b.ui.drawings.named("icon.ui.back");
            let back = Button::new(back)
                .tone(Tone::Ghost)
                .with_icon(icon)
                .class("btn ghost back");
            if b.button(back).clicked {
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
        });
        b.add(
            El::new()
                .key("rule")
                .h(1.0)
                .w_full()
                .fixed()
                .bg(HAIRLINE, 0.0),
        );
        b.scroll(
            El::column().key("panel").min_h(0.0).class("panel"),
            |b| match s.step {
                Step::Land => land_panel(b, s),
                Step::Streets => streets_panel(b, s),
                Step::Town => town_panel(b, s),
                Step::Household => household_panel(b, s),
                Step::Home => home_panel(b, s),
            },
        );
    });
}

fn lede(b: &mut Build, words: &str) {
    if !words.is_empty() {
        let el = El::text(words, Style::new(13.0, 550).italic(), LEDE_INK)
            .key(("lede", words))
            .wrapped()
            .leading(1.4)
            // (Two lines kept for it, `min-height: 2lh`.)
            .min_h(2.0 * 13.0 * 1.4)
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
fn options(b: &mut Build, rows: &[Choices], asks: &mut Vec<Ask>) {
    b.with(El::column().key("options").gap(8.0).class("options"), |b| {
        for c in rows {
            b.with(El::column().key(c.key).gap(5.0).class("option"), |b| {
                sub(b, c.label);
                let mut chosen = c.chosen;
                if b.segmented(c.label, &c.options, &mut chosen, true) {
                    asks.push(Ask::Choose(c.key, chosen));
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
        .pad_ltrb(4.0, 0.0, 4.0, 0.0)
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
    let field = name_field("code-field", s.bad, class).pad_ltrb(12.0, 0.0, 4.0, 0.0);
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
    b.with(name_field("name-field", false, "name-field"), |b| {
        let placeholder = if s.ready { "" } else { "Naming the town…" };
        b.with(El::new().key("name").grow().min_w(0.0), |b| {
            if b.field(
                Field::new("Town name").placeholder(placeholder).max(24),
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

/// The place grid's columns: arrows go across by one (wrapping round), up and down by a row.
const ROW: usize = 3;

/// Where an arrow key goes from place `at` of `n` (None: off the grid, or not an arrow).
pub fn place_key(key: &str, at: usize, n: usize) -> Option<usize> {
    let step: i64 = match key {
        "ArrowRight" => 1,
        "ArrowLeft" => -1,
        "ArrowDown" => ROW as i64,
        "ArrowUp" => -(ROW as i64),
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
    group(b, "Place", true, |b| {
        let grid = El::new()
            .key("places")
            .grid(ROW as u16)
            .gap(6.0)
            .role("radiogroup")
            .named("Place")
            .attr("data-columns", ROW.to_string())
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
                    .pad_xy(4.0, 6.0)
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
                        Style::new(12.0, 600),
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
                    .and_then(|k| place_key(k, i, s.places.len()))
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

/// Step 2's choices: the town and the villages, another layout.
fn streets_panel(b: &mut Build, s: &mut Setup) {
    group(b, "Your town's layout", true, |b| {
        summary(b, s);
        options(b, &s.town, &mut s.asks);
        if !s.ruled_out.is_empty() {
            let words = s.ruled_out.clone();
            hint(b, &words);
        }
        let dice = b.ui.drawings.named("icon.ui.dice");
        b.with(El::row().key("row").gap(8.0).class("row"), |b| {
            let again = Button::new("Propose again")
                .with_icon(dice)
                .disabled(s.making.is_some())
                .class("btn");
            if b.button(again).clicked {
                s.asks.push(Ask::ProposeAgain);
            }
        });
    });
}

/// Step 3's choices: the town built again.
fn town_panel(b: &mut Build, s: &mut Setup) {
    group(b, "Your town", true, |b| {
        summary(b, s);
        let dice = b.ui.drawings.named("icon.ui.dice");
        b.with(El::row().key("row").gap(8.0).class("row"), |b| {
            let again = Button::new("Build again")
                .with_icon(dice)
                .disabled(s.making.is_some())
                .tip("The same layout built with other houses and places")
                .class("btn");
            if b.button(again).clicked {
                s.asks.push(Ask::BuildAgain);
            }
        });
        hint(
            b,
            "Built from your streets and zones. Change the layout in step 2; tweak the town here.",
        );
    });
}

/// Step 4's choices: the game's mode and lifespan, how many neighbours live here.
fn household_panel(b: &mut Build, s: &mut Setup) {
    group(b, "Your game", true, |b| {
        b.with(El::column().key("options").gap(8.0).class("options"), |b| {
            b.with(El::column().key("game").gap(5.0).class("option"), |b| {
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
            b.with(El::column().key("lifespan").gap(5.0).class("option"), |b| {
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
        hint(
            b,
            "Settled residents: most already have a job and know a few of the neighbours. They can stay, or move to a home for sale.",
        );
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
    // (A narrow window: the figures under the way on, not beside it, and step 4's cards under both.)
    let narrow = b.canvas()[0] < NARROW;
    b.with(
        El::new()
            .key("view")
            .grow()
            .min_w(0.0)
            .h_full()
            .class("view"),
        |b| {
            if !s.figures.is_empty() {
                let stats = El::row()
                    .key("stats")
                    .absolute(
                        Some(0.0),
                        Some(if narrow { 52.0 } else { 0.0 }),
                        if narrow { Some(0.0) } else { None },
                        None,
                    )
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
                offer(b, s, if narrow { 124.0 } else { 56.0 }, narrow);
            }
            if let Some(m) = &s.making {
                making(b, m);
            }
        },
    );
}

/// The way on, at the view's top right.
fn actions(b: &mut Build, s: &mut Setup) {
    let el = El::row()
        .key("actions")
        .absolute(None, Some(0.0), Some(0.0), None)
        .gap(10.0)
        .align(AlignItems::CENTER)
        .class("actions");
    let busy = s.making.is_some() || s.waiting || !s.ready;
    b.with(el, |b| {
        let chosen = s
            .focus
            .as_ref()
            .and_then(|k| s.offers.iter().find(|o| &o.key == k));
        let (words, class, live, ask) = match s.step {
            Step::Land | Step::Streets | Step::Town => {
                let next = client_logic::new_game::STEPS[s.step as usize]
                    .next
                    .unwrap_or("");
                (next.to_string(), "btn primary", !busy, Ask::Next)
            }
            Step::Household => match chosen {
                Some(o) => (
                    format!("Play the {}s →", o.name),
                    "btn primary",
                    true,
                    Ask::Play(o.key.clone()),
                ),
                // shortcut: Creation (`CreateHousehold`) is not in this client yet: without a card chosen the way on
                // is shown, not to be taken; add Creation, then this opens it.
                None => (
                    "Create your own →".to_string(),
                    "btn primary",
                    false,
                    Ask::Next,
                ),
            },
            Step::Home => (
                format!("Play the {}s →", s.home.family),
                "btn primary move-in",
                s.ready,
                Ask::MoveIn,
            ),
        };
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

/// Step 4's households to play, down the view's right.
fn offer(b: &mut Build, s: &mut Setup, top: f32, narrow: bool) {
    // (The cards `repeat(auto-fill, minmax(240px, 1fr))`.)
    let width = offer_width(b.canvas()[0], narrow);
    let columns = (((width - 20.0 + 8.0) / 248.0).floor() as u16).max(1);
    let el = El::column()
        .key("offer")
        .absolute(None, Some(top), Some(0.0), Some(0.0))
        .w(width)
        .look(glass_menu())
        .clip()
        .class("offer menu-glass")
        .named("Households to play");
    let offer = b.with(el, |b| {
        let head = El::row()
            .key("offer-head")
            .pad_ltrb(16.0, 10.0, 10.0, 10.0)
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
            .pad_ltrb(10.0, 0.0, 10.0, 10.0)
            .class("cards");
        b.scroll(cards, |b| {
            own_card(b);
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

/// "Create your own" (`.card.own`, as today's draws it before a household is made: first and across the columns, a
/// dashed accent border round the accent's tint, a plus in an accent disc). Creation is not built, so it is not
/// pressable: the mirror says it is disabled.
fn own_card(b: &mut Build) {
    // (The dashed border: a drawing the card's size, laid out last time; made again when that changes.)
    let id = b.id_of("own");
    let dashes = b.rect(id).map(|[_, _, w, h]| {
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
    let card = El::row()
        .key("own")
        .pad(12.0)
        .gap(14.0)
        .align(AlignItems::CENTER)
        .bg(rgb(0x5b7cfa, 0.084), RADIUS_MD)
        .access(Kind::Button, "")
        .named("Create your own")
        .attr("disabled", "")
        .class("card own");
    b.with(card, |b| {
        if let Some(id) = dashes {
            b.add(El::new().key("dashes").cover().look(Look {
                paint: Paint::Mask(id),
                color: rgb(0x5b7cfa, 0.45),
                ..Look::NONE
            }));
        }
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
    });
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
    let el = El::column()
        .key(o.key.as_str())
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

/// The land brushes' groups' tones (`LandPalette`'s `--tone`, `--tone-soft`): Shape, Water, Cover, Mountains.
const TONES: [(u32, f32); 4] = [
    (0xb07a2e, 0.14),
    (0x2f86c4, 0.13),
    (0x4f9a3a, 0.14),
    (0x6c6fa8, 0.15),
];
/// The sliders' fill (`--land`).
const LAND: Color = rgb(0x3f8f5a, 1.0);

/// A land tool's glyph (`LandPalette`'s, in a 24 × 24 box, stroked 1.8 wide with round ends).
fn tool_glyph(t: client_logic::land_tools::LandTool) -> &'static str {
    use client_logic::land_tools::LandTool as T;
    match t {
        T::Raise => "M2.5 20h19M4 20c2.5-6 13.5-6 16 0M12 13V4M8.8 7.2 12 4l3.2 3.2",
        T::Lower => "M2.5 11H6c1.5 7 10.5 7 12 0h3.5M12 3v8M8.8 7.8 12 11l3.2-3.2",
        T::Smooth => {
            "M2.5 9c2-3 4-3 6 0s4 3 6 0 4-3 7 0M2.5 17c2-1.2 4-1.2 6 0s4 1.2 6 0 4-1.2 7 0"
        }
        T::Flatten => "M2.5 18h19M8 4v8M5 9l3 3 3-3M16 4v8M13 9l3 3 3-3",
        T::Lake => {
            "M3 14c0-3.5 4-5.5 9-5.5s9 2 9 5.5-4 5.5-9 5.5-9-2-9-5.5zM8.5 14h4M13.5 16.5h2.5M12 2.5c1.6 2 2.5 3.3 2.5 4.4a2.5 2.5 0 0 1-5 0c0-1.1.9-2.4 2.5-4.4z"
        }
        T::River => "M6 2.5c4 4-3 7 1 11s1 8 1 8M15 2.5c4 4-3 7 1 11s1 8 1 8",
        T::Dry => "M12 3.5c3.2 4 5 6.8 5 9.5a5 5 0 0 1-10 0c0-2.7 1.8-5.5 5-9.5zM4 21 20 5",
        T::Woods => "M8 21v-4M8 17H3.5L8 8l4.5 9zM16.5 21v-3M16.5 18h-4l4-8.5 4 8.5zM2.5 21h19",
        T::Meadow => {
            "M4 21c0-3 .8-5 2-6.5M7 21c0-2.4-.3-4.4-1.4-6M12 21v-6.5M12 11.5a2 2 0 1 0 0-4a2 2 0 0 0 0 4zM17 21c0-3 1-4.6 2.5-5.6M20 21c-.3-2-1-3.3-2.2-4.2M2.5 21h19"
        }
        T::Fields => "M2.5 20 6.5 7h15l-4 13zM7.5 20l3.5-13M12.5 20 16 7M4.6 13.5h14.8",
        T::Clear => "M7.5 19.5h13M5 16l7.5-10 6 4.5-6.5 9H8zM9.2 10.4l6 4.5",
        T::Peak => "M2.5 20 10 7l3.5 6 2-3L21.5 20zM7.6 11.2l2.4 1.4 2.2-1.6",
        T::Range => "M1.5 20 6 12l2.5 3.5L13 6l3 5.5 1.5-2.5 5 11zM10.6 10.6 13 12l2-1.4",
        T::Level => "M2.5 20h19M4.5 20c2.5-4 5-6 7.5-6s5 2 7.5 6M12 3v7M8.8 6.8 12 10l3.2-3.2",
    }
}

/// A land tool's glyph among the interface's drawings (named the first time it is asked for).
fn tool_icon(b: &mut Build, t: client_logic::land_tools::LandTool) -> u32 {
    let name = format!("setup.land.{}", t.name());
    b.ui.drawings.named(&name).unwrap_or_else(|| {
        let mut drawing = Drawing::new([0.0, 0.0, 24.0, 24.0]);
        drawing.stroke(tool_glyph(t), TEXT, 1.8);
        b.ui.drawings.name(&name, drawing)
    })
}

/// An arrow drawn the first time it is asked for (`name`: its drawing's, `d`: SVG path data in a 24 × 24 box).
fn arrow(b: &mut Build, name: &str, d: &str) -> u32 {
    b.ui.drawings.named(name).unwrap_or_else(|| {
        let mut drawing = Drawing::new([0.0, 0.0, 24.0, 24.0]);
        drawing.stroke(d, TEXT, 1.8);
        b.ui.drawings.name(name, drawing)
    })
}

/// A small ghost button (`.btn.ghost.small`): 30 px high, its icon (mirrored for Redo) and words at 12.5 px.
fn small_button(
    b: &mut Build,
    label: &str,
    icon: Option<u32>,
    disabled: bool,
    tip: &str,
    class: &str,
    danger: bool,
) -> bool {
    let (ink, look) = if danger {
        (TEXT_INVERSE, Look::fill(BAD, RADIUS_MD))
    } else {
        (TEXT, Look::NONE)
    };
    let mut el = El::row()
        .key(("small", label))
        .gap(5.0)
        .h(30.0)
        .pad_xy(10.0, 0.0)
        .fixed()
        .align(AlignItems::CENTER)
        .look(look)
        .access(Kind::Button, label)
        .class(class);
    if !tip.is_empty() {
        el = el.tip(tip);
    }
    el = if disabled {
        el.attr("disabled", "").opacity(0.45)
    } else {
        el.sense(FOCUSABLE)
    };
    b.with(el, |b| {
        if let Some(icon) = icon {
            b.add(El::icon(icon, 14.0, ink).key("icon"));
        }
        b.add(El::text(label, Style::new(12.5, 600), ink).key("label"));
    })
    .clicked
        && !disabled
}

/// Step 1's Shape panel: the brushes (`LandPalette`) and the keys' line; "Surveying the land…" until the land is.
fn shape_panel(b: &mut Build, s: &mut Setup) {
    use client_logic::land_tools::{
        HEIGHTS, LAND_GROUPS, has_height, has_strength, size_at, size_of, size_range, size_text,
        slider_at, tool_info,
    };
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
        let mut brush = s.shape.brush;
        let palette = El::column()
            .key("palette")
            .gap(12.0)
            .class("palette column");
        b.with(palette, |b| {
            b.with(El::column().key("groups").gap(10.0).class("groups"), |b| {
                for (g, group) in LAND_GROUPS.iter().enumerate() {
                    let (tone, soft) = TONES[g];
                    let ink = rgb(tone, 1.0);
                    // (The panel's `.group`: 12 px over, the pad either side, 14 under; a hairline over all but the first.)
                    let section = El::column()
                        .key(group.label)
                        .gap(8.0)
                        .pad_ltrb(PAD, 12.0, PAD, 14.0)
                        .named(group.label)
                        .class(&format!("group {}", group.label.to_lowercase()));
                    b.with(section, |b| {
                        if g > 0 {
                            b.add(
                                El::new()
                                    .key("rule")
                                    .absolute(Some(0.0), Some(0.0), Some(0.0), None)
                                    .h(1.0)
                                    .bg(HAIRLINE, 0.0),
                            );
                        }
                        b.add(
                            El::text(
                                &group.label.to_uppercase(),
                                Style::new(10.5, 650),
                                EYEBROW_INK,
                            )
                            .key("eyebrow")
                            .access(Kind::Box, group.label)
                            .class("eyebrow"),
                        );
                        let tools = El::new()
                            .key("tools")
                            .grid(4)
                            .gap(3.0)
                            .role("radiogroup")
                            .named(&format!("{} tools", group.label))
                            .class("tools");
                        b.with(tools, |b| {
                            for t in group.tools {
                                let on = brush.tool == t.id;
                                let icon = tool_icon(b, t.id);
                                let item = El::column()
                                    .key(t.label)
                                    .gap(3.0)
                                    .pad_ltrb(2.0, 5.0, 2.0, 4.0)
                                    .min_w(0.0)
                                    .align(AlignItems::CENTER)
                                    .access(Kind::Button, t.label)
                                    .role("radio")
                                    .attr("aria-checked", on.to_string())
                                    .tip(&format!("{}: {}", t.label, t.does))
                                    .class(if on { "tool on" } else { "tool" })
                                    .sense(FOCUSABLE);
                                let r = b.with(item, |b| {
                                    if on {
                                        // (White, ringed in its tone 3 px out: `box-shadow: 0 0 0 3px`.)
                                        let ring = |key, inset: f32, look| {
                                            El::new()
                                                .key(key)
                                                .absolute(
                                                    Some(inset),
                                                    Some(inset),
                                                    Some(inset),
                                                    Some(inset),
                                                )
                                                .look(look)
                                        };
                                        b.add(ring(
                                            "ring",
                                            -3.0,
                                            Look::fill(rgb(tone, soft), RADIUS_SM + 3.0),
                                        ));
                                        b.add(ring(
                                            "fill",
                                            0.0,
                                            Look::fill(SURFACE, RADIUS_SM)
                                                .border(1.0, rgb(tone, 0.35)),
                                        ));
                                    }
                                    let badge = El::new()
                                        .key("badge")
                                        .size(36.0, 30.0)
                                        .fixed()
                                        .center()
                                        .bg(if on { ink } else { rgb(tone, soft) }, 9.0)
                                        .class("badge");
                                    b.with(badge, |b| {
                                        b.add(El::icon(icon, 22.0, if on { SURFACE } else { ink }));
                                    });
                                    b.add(
                                        El::text(
                                            t.label,
                                            Style::new(11.0, 650),
                                            if on { ink } else { TEXT_MUTED },
                                        )
                                        .key("label")
                                        .cut()
                                        .class("label"),
                                    );
                                });
                                if r.clicked {
                                    brush.tool = t.id;
                                }
                            }
                        });
                    });
                }
            });
            let side = El::column().key("side").gap(9.0).min_w(0.0).class("side");
            b.with(side, |b| {
                let range = size_range(brush.tool);
                let size = size_of(&brush);
                b.with(El::column().key("sliders").gap(6.0).class("sliders"), |b| {
                    let row = |key: &'static str, off: bool| {
                        El::row()
                            .key(key)
                            .gap(8.0)
                            .align(AlignItems::CENTER)
                            .opacity(if off { 0.5 } else { 1.0 })
                            .class(if off { "slider off" } else { "slider" })
                    };
                    let name = |b: &mut Build, words: &str| {
                        b.add(
                            El::text(words, Style::new(12.0, 600), TEXT)
                                .key("name")
                                .w(62.0)
                                .fixed()
                                .class("name"),
                        );
                    };
                    let value = |b: &mut Build, words: &str| {
                        let el = El::row()
                            .key("value")
                            .w(58.0)
                            .fixed()
                            .justify(JustifyContent::FLEX_END)
                            .access(Kind::Box, words)
                            .class("value tabular");
                        b.with(el, |b| {
                            b.add(
                                El::text(words, Style::new(11.5, 600).tabular(), TEXT_MUTED)
                                    .key(words),
                            );
                        });
                    };
                    b.with(row("size", false), |b| {
                        name(b, "Size");
                        let mut at = slider_at(size, range);
                        b.with(El::new().key("input").grow().min_w(0.0), |b| {
                            if b.slider_in("Size", &mut at, [0.0, 1.0, 0.001], LAND) {
                                let g = client_logic::land_tools::group_of(brush.tool) as usize;
                                brush.sizes[g] = size_at(at, range);
                            }
                        });
                        value(b, &size_text(size));
                    });
                    if has_height(brush.tool) {
                        b.with(row("height", false), |b| {
                            name(b, "Height");
                            b.with(El::new().key("input").grow().min_w(0.0), |b| {
                                b.slider_in(
                                    "Height",
                                    &mut brush.height,
                                    [HEIGHTS.min, HEIGHTS.max, 1.0],
                                    LAND,
                                );
                            });
                            value(b, &format!("{} m", brush.height));
                        });
                    } else {
                        let on = has_strength(brush.tool);
                        b.with(row("strength", !on), |b| {
                            name(b, "Strength");
                            b.with(El::new().key("input").grow().min_w(0.0), |b| {
                                b.slider_in(
                                    "Strength",
                                    &mut brush.strength,
                                    [0.05, 1.0, 0.05],
                                    LAND,
                                );
                            });
                            let words = if on {
                                format!("{}%", (brush.strength * 100.0).round())
                            } else {
                                "—".into()
                            };
                            value(b, &words);
                        });
                    }
                });
                // One line of what the tool does, or why the last stroke stopped (two lines kept for it).
                let (info, _) = tool_info(brush.tool);
                let (words, ink) = match &s.shape.hint {
                    Some(h) => (h.as_str(), rgb(0xa3552c, 1.0)),
                    None => (info.does, TEXT_MUTED),
                };
                let line = format!("{} {words}", info.label);
                let hint = El::row()
                    .key(("hint", s.shape.hint.is_some()))
                    .gap(3.0)
                    .min_h(2.0 * 12.0 * 1.4)
                    .align(AlignItems::FLEX_START)
                    .access(Kind::Box, &line)
                    .class(if s.shape.hint.is_some() {
                        "hint warn"
                    } else {
                        "hint"
                    });
                b.with(hint, |b| {
                    b.add(
                        El::text(info.label, Style::new(12.0, 650), TEXT_STRONG)
                            .key("b")
                            .leading(1.4)
                            .fixed(),
                    );
                    b.add(
                        El::text(words, Style::new(12.0, 500), ink)
                            .key("words")
                            .wrapped()
                            .leading(1.4)
                            .grow()
                            .min_w(0.0),
                    );
                });
                let actions = El::row()
                    .key("actions")
                    .gap(4.0)
                    .align(AlignItems::CENTER)
                    .class("actions");
                b.with(actions, |b| {
                    let undo = Some(arrow(
                        b,
                        "setup.land.undo",
                        "M9 14 4 9l5-5M4 9h10.5a5.5 5.5 0 0 1 0 11H11",
                    ));
                    if small_button(
                        b,
                        "Undo",
                        undo,
                        !s.shape.can_undo,
                        "Undo the last stroke (Ctrl+Z / ⌘Z)",
                        "btn ghost small",
                        false,
                    ) {
                        s.asks.push(Ask::LandUndo);
                    }
                    // (Today's undo arrow turned about, `.mirror`.)
                    let redo = Some(arrow(
                        b,
                        "setup.land.redo",
                        "M15 14 20 9l-5-5M20 9H9.5a5.5 5.5 0 0 0 0 11H13",
                    ));
                    if small_button(
                        b,
                        "Redo",
                        redo,
                        !s.shape.can_redo,
                        "Redo (Ctrl+Shift+Z / ⌘⇧Z)",
                        "btn ghost small",
                        false,
                    ) {
                        s.asks.push(Ask::LandRedo);
                    }
                    b.add(El::new().key("gap").grow());
                    if s.shape.confirming {
                        let ask = El::row()
                            .key("confirm")
                            .gap(4.0)
                            .role("group")
                            .named("Reset the land?")
                            .class("confirm");
                        b.with(ask, |b| {
                            if small_button(
                                b,
                                "Reset all",
                                None,
                                false,
                                "",
                                "btn small danger",
                                true,
                            ) {
                                s.shape.confirming = false;
                                s.asks.push(Ask::LandReset);
                            }
                            if small_button(b, "Keep", None, false, "", "btn ghost small", false) {
                                s.shape.confirming = false;
                            }
                        });
                    } else if small_button(
                        b,
                        "Reset the land",
                        None,
                        !s.shape.can_reset,
                        "Put the land back as it was",
                        "btn ghost small reset",
                        false,
                    ) {
                        s.shape.confirming = true;
                    }
                });
            });
        });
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
        if brush != s.shape.brush {
            s.shape.brush = brush;
            s.asks.push(Ask::Brush(brush));
        }
    });
}
