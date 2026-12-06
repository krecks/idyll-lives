//! The town editor's panel (RUST-PLAN.md 4.3 "Town editor and land", U-07D; today's `TownEditor`, `SelectCard`,
//! `StreetCard`, `LotCard`, `VillageCard`, `ZoneCard`, `RenameField`): in step 2's and step 3's side panel, under the
//! town's options. The step's tools (one in hand at a time), undo, redo and reset, the card of the tool in hand and of
//! what is picked, a line on what the tool would do where the pointer is, and the Problems list (those that block the
//! way on first; a press goes to where one is).
//!
//! The panel is a function of `Editor`, already in words; what the player asked goes to `Editor::asks` for the app
//! (`client_game::editor::cards`) to do. The mirror's classes, roles and names are today's, so `create.mjs`'s
//! selectors (`[data-tool]`, `.card button`, `.lot-card [role="radio"]`, `.street-card [role="switch"]`,
//! `input.rename`...) find the same elements. `land`: the land brushes' palette (U-07E).

pub mod land;
#[cfg(test)]
mod tests;

use crate::a11y::Kind;
use crate::kit::theme::*;
use crate::kit::widgets::FOCUSABLE;
use crate::kit::{Build, El, Field};
use crate::layout::Look;
use crate::layout::taffy::{AlignItems, JustifyContent};
use crate::paint::{Color, rgb};
use crate::text::Style;

/// A tool as the palette lists it: its id (`data-tool`), words, icon and what it does (its title).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tool {
    pub id: &'static str,
    pub label: &'static str,
    pub icon: &'static str,
    pub does: &'static str,
}

/// A row of choices: their words, the one chosen (None: none).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Chips {
    pub words: Vec<String>,
    pub on: Option<usize>,
}

/// The Street tool's card (`StreetCard`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StreetCard {
    /// The street just drawn, a stretch at a time: each one's words, whether it is a bridge's deck, its road.
    pub stretches: Vec<(String, bool, usize)>,
    pub picked: Option<usize>,
    /// The kind chosen (`STREET_KINDS`) and its line.
    pub kind: usize,
    pub kind_hint: String,
    pub oneway: bool,
    pub flip: bool,
    pub clear: bool,
    /// What goes along it (`ALONG`) as shown, whether chosen by hand (else by where it runs), its line. None: step 2
    /// (its zones decide).
    pub along: Option<(usize, bool, String)>,
}

/// The Lot tool's card (`LotCard`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LotCard {
    pub group: usize,
    pub home: usize,
    pub size: usize,
    pub garden: usize,
    pub places: Chips,
    pub outdoors: Chips,
    pub civics: Chips,
    /// Where the civic places are offered for (the town's or the village's name under the pointer).
    pub civic_where: String,
}

/// The Village tool's card (`VillageCard`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VillageCard {
    /// The village being moved, by name.
    pub moving: Option<String>,
    pub across: bool,
}

/// The zone brush's card (`ZoneCard`): the use (`USES`, 5: Erase), the brush's size (`BRUSHES`), beside streets only.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ZoneCard {
    pub kind: usize,
    pub size: usize,
    pub beside: bool,
}

/// The card of the tool in hand.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum ToolCard {
    #[default]
    None,
    Street(StreetCard),
    Lot(LotCard),
    Village(VillageCard),
    Zone(ZoneCard),
}

/// What removing something takes (its line), or why it can't be (the line in red); the button's words.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Removal {
    pub line: String,
    pub refused: bool,
    pub button: String,
}

/// A lot picked.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LotPicked {
    pub kind: String,
    pub name: String,
    pub flats: Option<String>,
    /// A generated home: another house, and its garden (`GARDENS`).
    pub garden: Option<usize>,
    /// The public places it may become (`Make it`), and the civic places.
    pub swaps: Chips,
    pub civics: Chips,
    /// What removing it takes besides (its title).
    pub remove_tip: String,
}

/// A road picked.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RoadPicked {
    pub eyebrow: String,
    pub name_label: &'static str,
    pub name: String,
    /// The motorway: its carriageways in a line.
    pub motorway: Option<String>,
    /// Its kind (`ROAD_KINDS`), shown unless a footpath; whether as a segmented (not on a bridge).
    pub kind: Option<(usize, bool)>,
    pub oneway: bool,
    pub clear: bool,
    pub removal: Removal,
    /// Step 2's line instead of "Along it".
    pub layout: bool,
    /// What may be built along it: why not (red), the mode chosen (`BUILD`), its buildings, what fronts it.
    pub build_no: Option<String>,
    pub build_mode: usize,
    pub built: usize,
    pub along: String,
}

/// A village picked.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VillagePicked {
    pub eyebrow: String,
    pub name: String,
    pub removal: Removal,
}

/// What is picked, as its card shows it (`SelectCard`).
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Picked {
    #[default]
    None,
    Lot(LotPicked),
    Road(RoadPicked),
    Village(VillagePicked),
    Town(String),
}

/// A problem: its words, and whether it has a place to go to.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Problem {
    pub text: String,
    pub at: bool,
}

/// The editor as its panel shows it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Editor {
    /// Step 2's layout (else step 3's built town).
    pub layout: bool,
    /// Off: no town to edit yet, or one being made.
    pub off: bool,
    /// The panel's width inside its padding (interface px): the palette's columns.
    pub width: f32,
    /// A settle under way (the town brought up to date).
    pub settling: bool,
    pub tools: Vec<Tool>,
    pub tool: Option<usize>,
    pub can_undo: bool,
    pub can_redo: bool,
    pub edits: usize,
    /// "Reset all?" asked.
    pub resetting: bool,
    pub hint: Option<String>,
    pub note: Option<String>,
    pub refusal: Option<String>,
    pub card: ToolCard,
    pub picked: Picked,
    /// What the rename field holds while it is typed in (the key of what it renames, the words): the panel's own.
    pub typed: Option<(String, String)>,
    /// What is picked, as a key, and the one whose card was last brought into the panel's view (the panel's own: a
    /// narrow screen's panel scrolls, `SelectCard`'s `shown`).
    pub picked_key: String,
    pub revealed: String,
    /// Step 2's plan has zones (Clear zones may clear them).
    pub zoned: bool,
    pub checked: bool,
    pub blocking: Vec<Problem>,
    pub warnings: Vec<Problem>,
    pub asks: Vec<EditAsk>,
}

/// What the player asked of the editor.
#[derive(Clone, Debug, PartialEq)]
pub enum EditAsk {
    /// A tool taken (its index in `tools`; the one in hand again puts it down).
    Take(usize),
    Undo,
    Redo,
    /// "Reset the layout" pressed (asked first), answered (yes: reset).
    Reset,
    ResetAnswer(bool),
    /// A problem pressed: blocking (true) or a warning, its index.
    Go(bool, usize),
    /// The card's close: nothing picked.
    Close,
    // The Street tool's card.
    StreetKind(usize),
    OneWay(bool),
    Flip,
    Clear(bool),
    Along(usize),
    AlongAuto,
    Stretch(usize),
    // The Lot tool's card.
    Group(usize),
    HomeKind(usize),
    Size(usize),
    Garden(usize),
    Place(usize),
    Outdoor(usize),
    Civic(usize),
    // The Village tool's card.
    Across(bool),
    StopMoving,
    // The zone brush's card.
    Use(usize),
    Brush(usize),
    Beside(bool),
    // What is picked.
    Another,
    LotGarden(usize),
    SwapPlace(usize),
    SwapCivic(usize),
    RemoveLot,
    Rename(String),
    RoadKind(usize),
    Way(bool),
    FlipRoad,
    ClearWay(bool),
    RemoveRoad,
    BuildMode(usize),
    BuildUp,
    ClearBuildings,
    MoveVillage,
    RemoveVillage,
    /// Step 2's own (`CreateLayout`): every road, village and zone gone; every zone gone.
    ClearAll,
    ClearZones,
}

const WARN_INK: Color = rgb(0xa3552c, 1.0);
const SUB: Style = Style::new(10.5, 650);
const HINT: Style = SMALL;
const CHIP: Style = Style::new(12.0, 600);
/// The kinds a road may be made (`CHANGE_KINDS` and a footpath), the Street tool's kinds, what goes along a new
/// street, what a build-up puts, the Lot tool's choices, a lot's gardens, the zone brush's uses and sizes.
pub const ROAD_KINDS: [&str; 5] = ["Street", "Lane", "Avenue", "Country", "Footpath"];
pub const STREET_KINDS: [&str; 6] = ["Auto", "Street", "Lane", "Avenue", "Country", "Footpath"];
pub const ALONG: [&str; 4] = ["Homes", "Town buildings", "Both", "Nothing"];
pub const BUILD: [&str; 3] = ["Homes", "Town buildings", "Both"];
pub const GROUPS: [&str; 5] = ["Home", "Farm", "Public", "Outdoor", "Civic"];
pub const HOME_KINDS: [&str; 2] = ["House", "Flats"];
pub const SIZES: [&str; 3] = ["Small", "Medium", "Large"];
pub const LOT_GARDENS: [&str; 4] = ["Any", "Snug", "Roomy", "Big"];
pub const GARDENS: [&str; 4] = ["Tight", "Snug", "Roomy", "Big"];
pub const USES: [(&str, &str, Color); 5] = [
    ("homes", "Homes", rgb(0xf2c94c, 1.0)),
    ("rows", "Terraces & flats", rgb(0xf2994a, 1.0)),
    ("shops", "Shops & work", rgb(0x9b6bdf, 1.0)),
    ("green", "Parks & green", rgb(0x5dbb63, 1.0)),
    ("public", "Public places", rgb(0xe05c9a, 1.0)),
];
pub const BRUSHES: [&str; 4] = ["8 m", "16 m", "32 m", "64 m"];

/// A label over a choice (`.eyebrow.sub`).
fn sub(b: &mut Build, words: &str) {
    b.add(
        El::text(&words.to_uppercase(), SUB, TEXT_MUTED)
            .key(("sub", words))
            .access(Kind::Box, words)
            .class("eyebrow sub"),
    );
}

/// A line of words (`.hint`, `.hint.warn`...).
fn hint(b: &mut Build, words: &str, ink: Color, class: &str) {
    b.add(
        El::text(words, HINT, ink)
            .key(("hint", class, words))
            .wrapped()
            .leading(1.4)
            .access(Kind::Box, words)
            .class(class),
    );
}

/// A small button (`.btn.small`, 30 px high; `ghost`: no surface; `danger`: red words). Whether it was pressed.
fn small(
    b: &mut Build,
    words: &str,
    icon: Option<&str>,
    (class, live): (&str, bool),
    tip: &str,
) -> bool {
    let ghost = class.contains("ghost");
    let ink = if class.contains("danger") { BAD } else { TEXT };
    let id = b.id_of(("small", words));
    let over = b.held(id).0 && live;
    let look = if ghost {
        Look::fill(if over { HAIRLINE } else { CLEAR }, RADIUS_MD)
    } else {
        Look::fill(SURFACE, RADIUS_MD)
            .border(1.0, HAIRLINE)
            .shadow(if over { SHADOW_MD } else { SHADOW_SM })
    };
    let icon = icon.and_then(|n| b.ui.drawings.named(n));
    let mut el = El::row()
        .key(("small", words))
        .gap(8.0)
        .h(30.0)
        .pad_xy(11.0, 0.0)
        .align(AlignItems::CENTER)
        .justify(JustifyContent::CENTER)
        .fixed()
        .look(look)
        .access(Kind::Button, words)
        .class(class);
    if !tip.is_empty() {
        el = el.tip(tip);
    }
    el = if live {
        el.sense(FOCUSABLE)
    } else {
        el.attr("disabled", "").opacity(0.45)
    };
    b.with(el, |b| {
        if let Some(id) = icon {
            b.add(El::icon(id, 14.0, ink).key("icon"));
        }
        b.add(El::text(words, Style::new(12.5, 600), ink).key("label"));
    })
    .clicked
        && live
}

/// Chips (`.choices` of `.chip`s): a radio group when `radio`, each `aria-checked`. The one pressed.
fn chips(
    b: &mut Build,
    label: &str,
    c: &Chips,
    radio: bool,
    deck: &dyn Fn(usize) -> bool,
) -> Option<usize> {
    let mut group = El::row()
        .key(("chips", label))
        .wrap()
        .gap(4.0)
        .access(Kind::Box, "")
        .named(label)
        .class("choices");
    if radio {
        group = group.role("radiogroup");
    }
    let mut picked = None;
    b.with(group, |b| {
        for (i, words) in c.words.iter().enumerate() {
            let on = c.on == Some(i);
            let class = format!(
                "chip{}{}",
                if on { " on" } else { "" },
                if deck(i) { " deck" } else { "" }
            );
            let mut el = El::text(words, CHIP, if on { TEXT_INVERSE } else { TEXT })
                .key(i)
                .h(28.0)
                .pad_ltrb(10.0, 6.0, 10.0, 0.0)
                .fixed()
                .bg(if on { ACCENT } else { HAIRLINE }, RADIUS_PILL)
                .access(Kind::Button, words)
                .class(&class)
                .sense(FOCUSABLE);
            if radio {
                el = el.role("radio").attr("aria-checked", on.to_string());
            }
            if b.add(el).clicked {
                picked = Some(i);
            }
        }
    });
    picked
}

/// A labelled column (`.option`).
fn option(b: &mut Build, key: &str, inside: impl FnOnce(&mut Build)) {
    b.with(
        El::column().key(("option", key)).gap(4.0).class("option"),
        inside,
    );
}

/// A row (`.row`).
fn row(b: &mut Build, key: &str, inside: impl FnOnce(&mut Build)) {
    b.with(
        El::row()
            .key(("row", key))
            .wrap()
            .gap(6.0)
            .align(AlignItems::CENTER)
            .class("row"),
        inside,
    );
}

/// A segmented choice across the card; the index picked.
/// (The setup screens' segmented in a group: 13 px words, 8 px either side, `.setup .group .segmented`.)
fn seg(b: &mut Build, label: &str, words: &[&str], on: usize) -> Option<usize> {
    let group = El::row()
        .key(("seg", label))
        .gap(2.0)
        .pad(3.0)
        .w_full()
        .bg(HAIRLINE, RADIUS_MD)
        .access(Kind::Box, "")
        .role("radiogroup")
        .named(label)
        .class("segmented");
    let mut picked = None;
    b.with(group, |b| {
        for (i, w) in words.iter().enumerate() {
            let active = i == on;
            let mut look = Look::fill(if active { SURFACE } else { CLEAR }, RADIUS_SM);
            if active {
                look = look.shadow(SHADOW_SM);
            }
            let el = El::text(
                w,
                Style::new(13.0, 600),
                if active { ACCENT } else { TEXT_MUTED },
            )
            .key(i)
            .h(30.0)
            .pad_ltrb(8.0, 6.0, 8.0, 0.0)
            .grow()
            .centered()
            .look(look)
            .access(Kind::Button, w)
            .role("radio")
            .attr("aria-checked", active.to_string())
            .attr("tabindex", if active { "0" } else { "-1" })
            .class(if active { "active" } else { "" })
            .sense(FOCUSABLE);
            if b.add(el).clicked && !active {
                picked = Some(i);
            }
        }
    });
    picked
}

/// A switch with its words before it (`.toggle-row`); its new state when flipped.
fn switch(b: &mut Build, words: &str, note: Option<&str>, label: &str, on: bool) -> Option<bool> {
    let mut checked = on;
    let mut flipped = false;
    b.with(
        El::row()
            .key(("switch", label))
            .gap(8.0)
            .align(AlignItems::CENTER)
            .justify(JustifyContent::SPACE_BETWEEN)
            .w_full()
            .class("toggle-row"),
        |b| {
            b.with(El::row().key("words").wrap().grow().min_w(0.0), |b| {
                b.add(El::text(words, Style::new(12.5, 600), TEXT).key("words"));
                if let Some(n) = note {
                    b.add(
                        El::text(n, Style::new(12.5, 500), TEXT_MUTED)
                            .key("note")
                            .class("sub-note"),
                    );
                }
            });
            flipped = b.toggle(label, &mut checked);
        },
    );
    flipped.then_some(checked)
}

/// A name typed in a card (`RenameField`): taken when Enter is pressed or the field is left; Escape puts it back.
fn rename(b: &mut Build, e: &mut Editor, label: &str, value: &str, key: &str) {
    // (Keyed by what is picked too: words typed for one street are not taken as another's name once another is picked.)
    let key = &format!("{key}:{}", e.picked_key);
    if e.typed.as_ref().is_some_and(|(k, _)| k != key) {
        e.typed = None;
    }
    let mut typed = match &e.typed {
        Some((_, t)) => t.clone(),
        _ => value.to_string(),
    };
    let field = Field {
        max: 40,
        class: "rename",
        ..Field::new(label)
    };
    let r = b.field(field, &mut typed);
    if r.cancelled {
        e.typed = None;
        return;
    }
    // (Only words typed are kept: a field merely focused shows the name as it is, which an edit may change under it.)
    let left = !r.focused && e.typed.is_some();
    if r.submitted || left {
        e.typed = None;
        if typed.trim() != value {
            e.asks.push(EditAsk::Rename(typed));
        }
    } else if r.changed {
        e.typed = Some((key.clone(), typed));
    }
}

/// The town editor's two sections, each after a rule: "Change it" (the tools, the history, the cards) and Problems.
pub fn panel(b: &mut Build, e: &mut Editor, rule: impl Fn(&mut Build, &str)) {
    rule(b, "editor");
    let el = El::column()
        .key("editor")
        .gap(8.0)
        .pad_ltrb(18.0, 12.0, 18.0, 14.0)
        .access(Kind::Box, "")
        .role("region")
        .named("Change it")
        .class(if e.off {
            "group editor off"
        } else {
            "group editor"
        });
    b.with(el, |b| {
        top(
            b,
            "Change it",
            e.settling && !e.off,
            "Bringing the town up to date",
            "editor-head",
        );
        tools(b, e);
        history(b, e);
        if !e.off {
            match e.tool.and_then(|i| e.tools.get(i)).cloned() {
                Some(t) => {
                    let words = format!("{} {} Esc puts it down.", t.label, t.does);
                    // (The TS's line runs inline: its bold label, its words, an `Esc` key cap: here a word an element
                    // in a row that wraps, a space's width apart.)
                    let space =
                        b.ui.text
                            .shape(" ", HINT, None, crate::text::Flow::Line)
                            .width;
                    let el = El::row()
                        .key("does")
                        .wrap()
                        .align(AlignItems::CENTER)
                        .style(|s| {
                            s.gap.width = crate::layout::taffy::LengthPercentage::length(space)
                        })
                        .access(Kind::Box, &words)
                        .class("hint does");
                    b.with(el, |b| {
                        b.add(
                            El::text(t.label, Style::new(12.0, 700), TEXT_STRONG)
                                .key("b")
                                .leading(1.4)
                                .margin(0.0, 0.0, 3.0, 0.0),
                        );
                        for (k, w) in t.does.split_whitespace().enumerate() {
                            b.add(El::text(w, HINT, TEXT_MUTED).key(("w", k)).leading(1.4));
                        }
                        let cap = El::row()
                            .key("kbd")
                            .pad_xy(5.0, 0.0)
                            .look(Look::fill(HAIRLINE, 4.0));
                        b.with(cap, |b| {
                            b.add(El::text("Esc", Style::new(11.0, 400), TEXT_MUTED).key("k"));
                        });
                        for (k, w) in ["puts", "it", "down."].into_iter().enumerate() {
                            b.add(El::text(w, HINT, TEXT_MUTED).key(("e", k)).leading(1.4));
                        }
                    });
                }
                None => {
                    let line = if e.layout {
                        "Take a tool, or click a street to see what can be done to it."
                    } else {
                        "Take a tool, or click a lot to see what can be done to it."
                    };
                    hint(b, line, TEXT_MUTED, "hint does");
                }
            }
            if let Some(h) = e.hint.clone() {
                b.add(
                    El::text(&h, Style::new(12.0, 550), TEXT)
                        .key("pointer")
                        .wrapped()
                        .leading(1.4)
                        .access(Kind::Box, &h)
                        .attr("aria-live", "polite")
                        .class("hint pointer"),
                );
            }
            let card = std::mem::take(&mut e.card);
            match &card {
                ToolCard::Street(c) => street_card(b, e, c),
                ToolCard::Lot(c) => lot_card(b, e, c),
                ToolCard::Village(c) => village_card(b, e, c),
                ToolCard::Zone(c) => zone_card(b, e, c),
                ToolCard::None => {}
            }
            e.card = card;
            if let Some(n) = e.note.clone() {
                hint(b, &n, WARN_INK, "hint warn");
            }
            if let Some(n) = e.refusal.clone() {
                hint(b, &n, WARN_INK, "hint warn refusal");
            }
            select_card(b, e);
        }
    });
    rule(b, "problems");
    problems(b, e);
}

/// A section's head: its eyebrow, and a spinner with words while `busy`.
fn top(b: &mut Build, title: &str, busy: bool, words: &str, id: &str) {
    let el = El::row()
        .key(("top", id))
        .gap(8.0)
        .align(AlignItems::CENTER)
        .justify(JustifyContent::SPACE_BETWEEN)
        .class("top");
    b.with(el, |b| {
        b.add(
            El::text(&title.to_uppercase(), EYEBROW, rgb(0x4a5163, 1.0))
                .key("eyebrow")
                .access(Kind::Box, title)
                .attr("id", id)
                .class("eyebrow"),
        );
        if busy {
            let el = El::row()
                .key("busy")
                .gap(6.0)
                .align(AlignItems::CENTER)
                .access(Kind::Box, words)
                .role("status")
                .class("busy");
            b.with(el, |b| {
                b.spinner(10.0);
                b.add(El::text(words, Style::new(11.5, 400), TEXT_MUTED).key("words"));
            });
        }
    });
}

/// The palette: a radio group of the step's tools (`.tools`, each `.tool[data-tool]`).
fn tools(b: &mut Build, e: &mut Editor) {
    // (`repeat(auto-fill, minmax(64px, 1fr))` across the panel's width.)
    let columns = ((e.width + 4.0) / 68.0).floor().max(1.0) as u16;
    let el = El::new()
        .key("tools")
        .grid(columns)
        .gap(4.0)
        .w_full()
        .access(Kind::Box, "")
        .role("radiogroup")
        .named("Town tools")
        .class("tools")
        .opacity(if e.off { 0.55 } else { 1.0 });
    let mut taken = None;
    b.with(el, |b| {
        for (i, t) in e.tools.iter().enumerate() {
            let on = e.tool == Some(i);
            let id = b.id_of(t.id);
            let over = b.held(id).0 && !e.off;
            let ink = if on {
                ACCENT
            } else if over {
                TEXT
            } else {
                TEXT_MUTED
            };
            let look = if on {
                // (`box-shadow: 0 0 0 3px var(--accent-soft)`: a ring outside the border.)
                Look::fill(SURFACE, RADIUS_SM).border(1.0, rgb(0x5b7cfa, 0.35))
            } else {
                Look::fill(if over { rgb(0xffffff, 0.7) } else { CLEAR }, RADIUS_SM)
            };
            let mut el = El::column()
                .key(t.id)
                .gap(3.0)
                .min_w(0.0)
                .pad_ltrb(2.0, 6.0, 2.0, 5.0)
                .align(AlignItems::CENTER)
                .look(look)
                .access(Kind::Button, t.label)
                .role("radio")
                .attr("aria-checked", on.to_string())
                .attr("data-tool", t.id)
                .tip(t.does)
                .class(if on { "tool on" } else { "tool" });
            el = if e.off {
                el.attr("disabled", "")
            } else {
                el.sense(FOCUSABLE)
            };
            let icon = b.ui.drawings.named(t.icon);
            let r = b.with(el, |b| {
                if on {
                    b.add(
                        El::new()
                            .key("ring")
                            .absolute(Some(-4.0), Some(-4.0), Some(-4.0), Some(-4.0))
                            .look(Look::fill(CLEAR, RADIUS_SM + 3.0).border(3.0, ACCENT_SOFT)),
                    );
                }
                if let Some(icon) = icon {
                    b.add(El::icon(icon, 16.0, ink).key("icon"));
                }
                b.add(El::text(t.label, Style::new(11.5, 650), ink).key("label"));
            });
            if r.clicked && !e.off {
                taken = Some(i);
            }
        }
    });
    e.asks.extend(taken.map(EditAsk::Take));
}

/// Undo, redo, and reset (asked first).
fn history(b: &mut Build, e: &mut Editor) {
    let el = El::row()
        .key("history")
        .wrap()
        .gap(4.0)
        .align(AlignItems::CENTER)
        .class("history");
    b.with(el, |b| {
        let off = e.off;
        if small(
            b,
            "Undo",
            Some("icon.ui.undo"),
            ("btn ghost small", !off && e.can_undo),
            "Undo the last change (Ctrl+Z / ⌘Z)",
        ) {
            e.asks.push(EditAsk::Undo);
        }
        // (Redo's icon is Undo's mirrored, as the TS's.)
        let redo = "icon.ui.undo|mirrored";
        if b.ui.drawings.named(redo).is_none()
            && let Some(undo) = (b.ui.drawings.named("icon.ui.undo"))
                .and_then(|id| b.ui.drawings.get(id))
                .cloned()
        {
            b.ui.drawings.name(
                redo,
                crate::kit::path::Drawing {
                    mirrored: true,
                    ..undo
                },
            );
        }
        if small(
            b,
            "Redo",
            Some(redo),
            ("btn ghost small", !off && e.can_redo),
            "Redo (Ctrl+Shift+Z / ⌘⇧Z)",
        ) {
            e.asks.push(EditAsk::Redo);
        }
        b.add(El::new().key("push").grow());
        if e.resetting {
            let q = if e.layout {
                "Put the layout back as it was proposed?"
            } else {
                "Put the town back as it was built?"
            };
            let el = El::row()
                .key("confirm")
                .gap(4.0)
                .access(Kind::Box, "")
                .role("group")
                .named(q)
                .class("confirm");
            b.with(el, |b| {
                if small(b, "Reset all", None, ("btn small danger", true), "") {
                    e.asks.push(EditAsk::ResetAnswer(true));
                }
                if small(b, "Keep", None, ("btn ghost small", true), "") {
                    e.asks.push(EditAsk::ResetAnswer(false));
                }
            });
        } else {
            let (words, tip) = if e.layout {
                ("Reset the layout", "Put the layout back as it was proposed")
            } else {
                ("Reset the town", "Put the town back as it was built")
            };
            if small(
                b,
                words,
                None,
                ("btn ghost small reset", !off && e.edits > 0),
                tip,
            ) {
                e.asks.push(EditAsk::Reset);
            }
        }
    });
}

/// The Problems list: those that block the way on in red first, then the warnings.
fn problems(b: &mut Build, e: &mut Editor) {
    let el = El::column()
        .key("problems")
        .gap(8.0)
        .pad_ltrb(18.0, 12.0, 18.0, 14.0)
        .access(Kind::Box, "")
        .role("region")
        .named("Problems")
        .class("group problems");
    b.with(el, |b| {
        top(b, "Problems", !e.checked, "Checking", "problems-head");
        if e.blocking.is_empty() && e.warnings.is_empty() {
            let words = if e.layout {
                "None: the streets are ready for the town to be built."
            } else {
                "None: the town is ready for its households."
            };
            hint(b, words, TEXT_MUTED, "hint");
            return;
        }
        let mut went = None;
        b.with(El::column().key("list").gap(2.0), |b| {
            for (blocking, list) in [(true, &e.blocking), (false, &e.warnings)] {
                for (k, p) in list.iter().enumerate() {
                    let id = b.id_of((blocking, k));
                    let over = b.held(id).0 && p.at;
                    let mut el = El::row()
                        .key((blocking, k))
                        .gap(8.0)
                        .align(AlignItems::FLEX_START)
                        .w_full()
                        .pad_xy(6.0, 4.0)
                        .bg(if over { rgb(0xffffff, 0.7) } else { CLEAR }, RADIUS_SM)
                        .access(Kind::Button, &p.text)
                        .class(if blocking { "blocking" } else { "warning" });
                    el = if p.at {
                        el.sense(FOCUSABLE)
                    } else {
                        el.attr("disabled", "")
                    };
                    let r = b.with(el, |b| {
                        b.add(
                            El::new()
                                .key("dot")
                                .size(8.0, 8.0)
                                .fixed()
                                .margin(0.0, 5.0, 0.0, 0.0)
                                .bg(if blocking { BAD } else { WARN }, 4.0),
                        );
                        b.add(
                            El::text(&p.text, Style::new(12.5, 400), TEXT)
                                .key("text")
                                .wrapped()
                                .leading(1.35)
                                .grow(),
                        );
                    });
                    if r.clicked && p.at {
                        went = Some(EditAsk::Go(blocking, k));
                    }
                }
            }
        });
        e.asks.extend(went);
        if !e.blocking.is_empty() {
            hint(
                b,
                "Mend the problems in red (or undo what made them) to go on.",
                WARN_INK,
                "hint warn",
            );
        }
    });
}

/// The Street tool's card.
fn street_card(b: &mut Build, e: &mut Editor, c: &StreetCard) {
    b.with(El::column().key("street-card").gap(8.0).class("street-card"), |b| {
        if !c.stretches.is_empty() {
            option(b, "drawn", |b| {
                sub(b, "The street drawn");
                let words = Chips {
                    words: c
                        .stretches
                        .iter()
                        .map(|(n, deck, _)| match (n.is_empty(), deck) {
                            (false, _) => n.clone(),
                            (true, true) => "The bridge".into(),
                            (true, false) => "A stretch".into(),
                        })
                        .collect(),
                    on: c.stretches.iter().position(|s| Some(s.2) == c.picked),
                };
                if let Some(i) = chips(b, "The street drawn, a stretch at a time", &words, true, &|i| c.stretches[i].1) {
                    e.asks.push(EditAsk::Stretch(c.stretches[i].2));
                }
                let decks = c.stretches.iter().filter(|s| s.1).count();
                let line = format!(
                    "Split at its {}: each stretch is a road of its own, with its own card.",
                    if decks == 1 { "bridge" } else { "bridges" }
                );
                hint(b, &line, TEXT_MUTED, "hint");
            });
        }
        option(b, "kind", |b| {
            sub(b, "Kind");
            if let Some(i) = seg(b, "Kind of road", &STREET_KINDS, c.kind) {
                e.asks.push(EditAsk::StreetKind(i));
            }
            hint(b, &c.kind_hint, TEXT_MUTED, "hint");
        });
        let trail = c.kind == 5;
        if !trail {
            if let Some(on) = switch(b, "One-way", None, "One-way", c.oneway) {
                e.asks.push(EditAsk::OneWay(on));
            }
            if c.oneway {
                row(b, "way", |b| {
                    let words = if c.flip { "Against the way you draw it" } else { "The way you draw it" };
                    b.add(El::text(words, Style::new(12.5, 500), TEXT_MUTED).key("note").class("sub-note").grow());
                    if small(b, "Flip new streets", Some("icon.ui.rotate"), ("btn small ghost", true), "Flip which way cars go on the streets you draw") {
                        e.asks.push(EditAsk::Flip);
                    }
                });
            }
        }
        let note = (!c.clear).then_some(" (else it is refused there)");
        if let Some(on) = switch(b, "Clear what's in the way", note, "Clear what's in the way", c.clear) {
            e.asks.push(EditAsk::Clear(on));
        }
        if let Some((along, chosen, line)) = &c.along {
            let el = El::column()
                .key(("option", "along"))
                .gap(4.0)
                .opacity(if trail { 0.5 } else { 1.0 })
                .class(if trail { "option off" } else { "option" });
            b.with(el, |b| {
                sub(b, "Along it");
                if let Some(i) = seg(b, "Along it", &ALONG, *along) {
                    e.asks.push(EditAsk::Along(i));
                }
                b.with(El::column().key("line").gap(2.0).class("hint"), |b| {
                    b.add(El::text(line, HINT, TEXT_MUTED).key("line").wrapped().leading(1.4));
                    if *chosen {
                        let el = El::text("By where it runs", Style::new(12.0, 600), ACCENT)
                            .key("link")
                            .access(Kind::Button, "By where it runs")
                            .class("link")
                            .sense(FOCUSABLE);
                        if b.add(el).clicked {
                            e.asks.push(EditAsk::AlongAuto);
                        }
                    }
                });
            });
        }
        let keys = "Enter or a double click ends it (on a road just ahead, else as a dead end), Backspace takes a point back, Esc drops it.";
        hint(b, keys, TEXT_MUTED, "hint keys");
    });
}

/// The Lot tool's card.
fn lot_card(b: &mut Build, e: &mut Editor, c: &LotCard) {
    b.with(El::column().key("lot-card").gap(8.0).class("lot-card"), |b| {
        if let Some(i) = seg(b, "What to put down", &GROUPS, c.group) {
            e.asks.push(EditAsk::Group(i));
        }
        if c.group == 0
            && let Some(i) = seg(b, "Home", &HOME_KINDS, c.home)
        {
            e.asks.push(EditAsk::HomeKind(i));
        }
        let none = |_: usize| false;
        match c.group {
            0 if c.home == 1 => hint(
                b,
                "A building of flats round a stair hall, two or three storeys high (mostly three in a town centre), each flat a home of its own. What it is is said as you point.",
                TEXT_MUTED,
                "hint",
            ),
            0 => {
                option(b, "size", |b| {
                    sub(b, "Size");
                    if let Some(i) = seg(b, "Home size", &SIZES, c.size) {
                        e.asks.push(EditAsk::Size(i));
                    }
                });
                option(b, "garden", |b| {
                    sub(b, "Garden");
                    if let Some(i) = seg(b, "Garden", &LOT_GARDENS, c.garden) {
                        e.asks.push(EditAsk::Garden(i));
                    }
                });
            }
            1 => hint(
                b,
                "A farmhouse with its fields and farmyard. It needs a wide stretch of road, out of the town centre.",
                TEXT_MUTED,
                "hint",
            ),
            2 => {
                if let Some(i) = chips(b, "Public place", &c.places, true, &none) {
                    e.asks.push(EditAsk::Place(i));
                }
            }
            3 => {
                if let Some(i) = chips(b, "Outdoor spot", &c.outdoors, true, &none) {
                    e.asks.push(EditAsk::Outdoor(i));
                }
                hint(b, "A short footpath is laid to it from the road.", TEXT_MUTED, "hint");
            }
            _ if c.civics.words.is_empty() => {
                let line = format!("{} has every civic place already.", c.civic_where);
                hint(b, &line, TEXT_MUTED, "hint");
            }
            _ => {
                sub(b, &format!("What {} hasn't got", c.civic_where));
                let label = format!("Civic places {} has not got", c.civic_where);
                if let Some(i) = chips(b, &label, &c.civics, true, &none) {
                    e.asks.push(EditAsk::Civic(i));
                }
                hint(
                    b,
                    "Put down along a street, facing it. The list follows the town or village under the pointer.",
                    TEXT_MUTED,
                    "hint",
                );
            }
        }
    });
}

/// The Village tool's card.
fn village_card(b: &mut Build, e: &mut Editor, c: &VillageCard) {
    b.with(El::column().key("village-card").gap(8.0).class("village-card"), |b| {
        if let Some(name) = &c.moving {
            let what = if e.layout { "zones" } else { "homes and buildings" };
            let line =
                format!("Moving {name}. Click where it goes; its streets, {what} go with it, and a road to the town is laid again.");
            hint(b, &line, TEXT_MUTED, "hint");
            row(b, "stop", |b| {
                if small(b, "Stop moving it", None, ("btn small ghost", true), "") {
                    e.asks.push(EditAsk::StopMoving);
                }
            });
            return;
        }
        option(b, "shape", |b| {
            sub(b, "Its streets");
            if let Some(i) = seg(b, "How the village lies", &["Along", "Across"], usize::from(c.across)) {
                e.asks.push(EditAsk::Across(i == 1));
            }
        });
        let line = if e.layout {
            "A village of this place's own kind: its streets, a road to the town and its zones, built in the next step. The main town moves with Move the town."
        } else {
            "A village of this place's own kind: its streets, a road to the town and its homes. A village put down by hand has no town buildings. The main town moves with Move the town."
        };
        hint(b, line, TEXT_MUTED, "hint");
    });
}

/// The zone brush's card.
fn zone_card(b: &mut Build, e: &mut Editor, c: &ZoneCard) {
    b.with(El::column().key("zone-card").gap(8.0).class("zone-card"), |b| {
        let group = El::row()
            .key("uses")
            .wrap()
            .gap(4.0)
            .access(Kind::Box, "")
            .role("radiogroup")
            .named("What to zone the land for")
            .class("choices");
        b.with(group, |b| {
            let all = USES.iter().map(|u| (u.0, u.1, Some(u.2))).chain([("erase", "Erase", None)]);
            for (i, (id, words, color)) in all.enumerate() {
                let on = c.kind == i;
                let el = El::row()
                    .key(id)
                    .gap(6.0)
                    .h(28.0)
                    .pad_xy(10.0, 0.0)
                    .align(AlignItems::CENTER)
                    .fixed()
                    .bg(if on { ACCENT } else { HAIRLINE }, RADIUS_PILL)
                    .access(Kind::Button, words)
                    .role("radio")
                    .attr("aria-checked", on.to_string())
                    .attr("data-use", id)
                    .class(if id == "erase" { "chip erase" } else { "chip" })
                    .sense(FOCUSABLE);
                let r = b.with(el, |b| {
                    if let Some(c) = color {
                        b.add(El::new().key("swatch").size(10.0, 10.0).fixed().bg(c, 3.0));
                    }
                    b.add(El::text(words, CHIP, if on { TEXT_INVERSE } else { TEXT }).key("w"));
                });
                if r.clicked {
                    e.asks.push(EditAsk::Use(i));
                }
            }
        });
        option(b, "brush", |b| {
            sub(b, "Brush size");
            if let Some(i) = seg(b, "Brush size", &BRUSHES, c.size) {
                e.asks.push(EditAsk::Brush(i));
            }
        });
        b.with(El::row().key("beside").gap(6.0).class("beside"), |b| {
            let mut on = c.beside;
            if b.checkbox("Beside streets only (within 40 m of a road)", &mut on) {
                e.asks.push(EditAsk::Beside(on));
            }
        });
        hint(
            b,
            "Paint where homes, shops, parks and public places go; Build puts them along the streets. Zones far from a street are hatched: nothing is built there until a street reaches them.",
            TEXT_MUTED,
            "hint",
        );
    });
}

/// What can be done to what is picked (`SelectCard`).
fn select_card(b: &mut Build, e: &mut Editor) {
    let picked = std::mem::take(&mut e.picked);
    if picked != Picked::None {
        let kind = match &picked {
            Picked::Lot(_) => "lot",
            Picked::Road(_) => "road",
            Picked::Village(_) => "village",
            _ => "town",
        };
        let id = b.id_of(("card", kind));
        let el = El::column()
            .key(("card", kind))
            .gap(8.0)
            .pad(12.0)
            .look(Look::fill(rgb(0xffffff, 0.7), RADIUS_MD).border(1.0, HAIRLINE))
            .access(Kind::Box, "")
            .attr("aria-live", "polite")
            .class("card");
        b.with(el, |b| {
            let close = b.ui.drawings.named("icon.ui.close");
            let over = b.held(b.id_of("close")).0;
            let x = El::row()
                .key("close")
                .absolute(None, Some(6.0), Some(6.0), None)
                .size(28.0, 28.0)
                .justify(JustifyContent::CENTER)
                .align(AlignItems::CENTER)
                .bg(if over { HAIRLINE } else { CLEAR }, RADIUS_MD)
                .access(Kind::Button, "")
                .named("Put it down")
                .tip("Put it down (Esc)")
                .class("close btn ghost")
                .sense(FOCUSABLE);
            let shut = b.with(x, |b| {
                if let Some(c) = close {
                    b.add(El::icon(c, 14.0, TEXT));
                }
            });
            if shut.clicked {
                e.asks.push(EditAsk::Close);
            }
            match &picked {
                Picked::Lot(l) => lot_picked(b, e, l),
                Picked::Road(r) => road_picked(b, e, r),
                Picked::Village(v) => village_picked(b, e, v),
                Picked::Town(name) => {
                    sub(b, "The town");
                    rename(b, e, "Town name", name, "town");
                    hint(b, "Also its name at the top.", TEXT_MUTED, "hint");
                }
                Picked::None => {}
            }
        });
        // (Brought into view once laid out, when something else is picked.)
        if e.revealed != e.picked_key && b.ui.rect(id).is_some() {
            b.ui.show(id);
            e.revealed.clone_from(&e.picked_key);
        }
    }
    e.picked = picked;
}

fn title(b: &mut Build, words: &str) {
    b.add(
        El::text(words, Style::new(16.0, 750), TEXT_STRONG)
            .key("title")
            .wrapped()
            .margin(0.0, 0.0, 28.0, 0.0)
            .access(Kind::Box, words)
            .class("title"),
    );
}

fn lot_picked(b: &mut Build, e: &mut Editor, l: &LotPicked) {
    sub(b, &l.kind);
    title(b, &l.name);
    if let Some(f) = &l.flats {
        hint(b, &format!("{f}."), TEXT_MUTED, "hint");
    }
    if let Some(g) = l.garden {
        row(b, "another", |b| {
            if small(
                b,
                "Another house",
                Some("icon.ui.dice"),
                ("btn small", true),
                "",
            ) {
                e.asks.push(EditAsk::Another);
            }
        });
        option(b, "garden", |b| {
            sub(b, "Garden");
            if let Some(i) = seg(b, "Garden", &GARDENS, g) {
                e.asks.push(EditAsk::LotGarden(i));
            }
        });
    }
    let none = |_: usize| false;
    if !l.swaps.words.is_empty() {
        option(b, "swaps", |b| {
            sub(b, "Make it");
            if let Some(i) = chips(b, "Public place", &l.swaps, true, &none)
                && l.swaps.on != Some(i)
            {
                e.asks.push(EditAsk::SwapPlace(i));
            }
        });
    }
    if !l.civics.words.is_empty() {
        option(b, "civics", |b| {
            sub(b, "Make it");
            if let Some(i) = chips(b, "Another civic place", &l.civics, false, &none) {
                e.asks.push(EditAsk::SwapCivic(i));
            }
            hint(
                b,
                "The places the town hasn't got. One of another size takes a lot of its own where this one meets its road.",
                TEXT_MUTED,
                "hint",
            );
        });
    }
    row(b, "remove", |b| {
        if small(
            b,
            "Remove",
            Some("icon.ui.trash"),
            ("btn small danger-soft", true),
            &l.remove_tip,
        ) {
            e.asks.push(EditAsk::RemoveLot);
        }
    });
}

/// "Remove it": what goes, and the button.
fn removal(b: &mut Build, e: &mut Editor, r: &Removal, ask: EditAsk) {
    option(b, "remove", |b| {
        sub(b, "Remove it");
        let (ink, class) = if r.refused {
            (WARN_INK, "hint warn")
        } else {
            (TEXT_MUTED, "hint")
        };
        hint(b, &r.line, ink, class);
        row(b, "remove", |b| {
            if small(
                b,
                &r.button,
                Some("icon.ui.trash"),
                ("btn small danger-soft", !r.refused),
                "",
            ) {
                e.asks.push(ask);
            }
        });
    });
}

fn road_picked(b: &mut Build, e: &mut Editor, r: &RoadPicked) {
    sub(b, &r.eyebrow);
    rename(b, e, r.name_label, &r.name, "road");
    if let Some(line) = &r.motorway {
        if !line.is_empty() {
            hint(b, line, TEXT_MUTED, "hint");
        }
        removal(b, e, &r.removal, EditAsk::RemoveRoad);
        return;
    }
    if let Some((kind, segmented)) = r.kind {
        option(b, "kind", |b| {
            sub(b, "Change kind");
            if segmented && let Some(i) = seg(b, "Change its kind", &ROAD_KINDS[..4], kind) {
                e.asks.push(EditAsk::RoadKind(i));
            }
            row(b, "way", |b| {
                let options = [("Both ways", false), ("One-way", false)];
                let mut way = usize::from(r.oneway);
                if b.segmented("Which way cars go", &options, &mut way, false) {
                    e.asks.push(EditAsk::Way(way == 1));
                }
                if r.oneway {
                    let tip = format!(
                        "Flip which way cars go on {}",
                        if r.name.is_empty() { "it" } else { &r.name }
                    );
                    if small(
                        b,
                        "Flip this street",
                        Some("icon.ui.rotate"),
                        ("btn small ghost", true),
                        &tip,
                    ) {
                        e.asks.push(EditAsk::FlipRoad);
                    }
                }
            });
            if segmented {
                let note = (!r.clear).then_some(" (else a wider road is refused there)");
                if let Some(on) = switch(
                    b,
                    "Clear what's in the way",
                    note,
                    "Clear what's in the way of it wider",
                    r.clear,
                ) {
                    e.asks.push(EditAsk::ClearWay(on));
                }
            }
        });
    }
    removal(b, e, &r.removal, EditAsk::RemoveRoad);
    if r.layout {
        hint(
            b,
            "Zone its sides with the Zones tool: Build puts homes, shops and parks along it.",
            TEXT_MUTED,
            "hint",
        );
        return;
    }
    option(b, "along", |b| {
        sub(b, "Along it");
        match &r.build_no {
            Some(why) => hint(b, why, WARN_INK, "hint warn"),
            None => {
                if let Some(i) = seg(b, "Build it up with", &BUILD, r.build_mode) {
                    e.asks.push(EditAsk::BuildMode(i));
                }
            }
        }
        row(b, "build", |b| {
            let tip = "Fills the free frontage; press again for another go";
            if small(
                b,
                "Build up this street",
                Some("icon.ui.home"),
                ("btn small", r.build_no.is_none()),
                tip,
            ) {
                e.asks.push(EditAsk::BuildUp);
            }
            if small(
                b,
                "Clear its buildings",
                Some("icon.ui.trash"),
                ("btn small danger-soft", r.built > 0),
                "",
            ) {
                e.asks.push(EditAsk::ClearBuildings);
            }
        });
        hint(b, &r.along, TEXT_MUTED, "hint");
    });
}

fn village_picked(b: &mut Build, e: &mut Editor, v: &VillagePicked) {
    sub(b, &v.eyebrow);
    rename(b, e, "Village name", &v.name, "village");
    row(b, "move", |b| {
        let tip = "Take the Village tool to move it: click where it goes";
        if small(b, "Move", Some("icon.ui.move"), ("btn small", true), tip) {
            e.asks.push(EditAsk::MoveVillage);
        }
    });
    removal(b, e, &v.removal, EditAsk::RemoveVillage);
}
