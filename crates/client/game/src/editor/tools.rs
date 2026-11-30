//! The town editor's tools (`ui/townedit/tools.ts`): what each one registers so the editor can offer it, and what the
//! editor gives a tool. Step 2 (Streets & zones) offers `LAYOUT_TOOLS`, step 3 (Build) `BUILD_TOOLS`. A tool gives the
//! town stage the pointer while it is in hand (`StageTool`). One tool is in hand at a time.
//!
//! Where the TS tool is a closure over the editor, a Rust tool is a value the editor calls, passing itself: the
//! pointer's calls carry `&mut dyn TownEditor`.

use std::sync::Arc;

use client_base::content_index::Content;
use client_base::protocol_town::RoadKind;
use client_base::render_types::{LandCursor, UseKind};
use client_worldgen::edit::Edited;
use client_worldgen::housegen_types::GardenSize;
use client_worldgen::roads::Pt;
use client_worldgen::town_types::{LotSize, NeighbourhoodDraft, Templates};

use super::ghosts::PartialGhosts;
use super::pick::{PickWhat, Picked};

/// Which step the editor is in: step 2's layout (streets and zones, no lots yet) or step 3's built town.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditStep {
    Layout,
    Build,
}

/// The tools' ids.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ToolId {
    Select,
    Street,
    Lot,
    Village,
    Remove,
    Zones,
}

/// A tool as the palette lists it.
#[derive(Clone, Copy, Debug)]
pub struct ToolInfo {
    pub id: ToolId,
    pub label: &'static str,
    /// Its icon's asset key.
    pub icon: &'static str,
    /// What it does, in a line (the palette's title).
    pub does: &'static str,
}

/// Every tool.
pub const TOWN_TOOLS: [ToolInfo; 6] = [
    ToolInfo {
        id: ToolId::Select,
        label: "Select",
        icon: "icon.ui.search",
        does: "Click a lot, a street or a village to see what can be done to it.",
    },
    ToolInfo {
        id: ToolId::Street,
        label: "Street",
        icon: "icon.ui.blueprint",
        does: "Draw a street, a lane, an avenue, a country road or a footpath: click points or drag, and end it on a road.",
    },
    ToolInfo {
        id: ToolId::Zones,
        label: "Zones",
        icon: "icon.ui.floor",
        does: "Paint where homes, shops, parks and public places go.",
    },
    ToolInfo {
        id: ToolId::Lot,
        label: "Lot",
        icon: "icon.ui.home",
        does: "Put a home, a farm, a building of flats or a public place down along a road; drag a lot to move it.",
    },
    ToolInfo {
        id: ToolId::Village,
        label: "Village",
        icon: "icon.ui.town",
        does: "Put a village down where the land lets one stand; drag a village to move it.",
    },
    ToolInfo {
        id: ToolId::Remove,
        label: "Remove",
        icon: "icon.ui.trash",
        does: "Click a lot or a street to remove it (a street with what stands on it).",
    },
];

/// The steps' tools, by id, in the order their palettes show them: the streets and zones step's, with the zone brush
/// where the Lot tool is, and the Build step's.
pub const LAYOUT_TOOLS: [ToolId; 5] = [
    ToolId::Select,
    ToolId::Street,
    ToolId::Zones,
    ToolId::Village,
    ToolId::Remove,
];
pub const BUILD_TOOLS: [ToolId; 5] = [
    ToolId::Select,
    ToolId::Street,
    ToolId::Lot,
    ToolId::Village,
    ToolId::Remove,
];

/// Step `step`'s tools, in its palette's order.
pub fn tools_for(step: EditStep) -> Vec<ToolInfo> {
    let ids: &[ToolId] = match step {
        EditStep::Layout => &LAYOUT_TOOLS,
        EditStep::Build => &BUILD_TOOLS,
    };
    ids.iter()
        .map(|id| *TOWN_TOOLS.iter().find(|t| t.id == *id).expect("a tool"))
        .collect()
}

// ---- what the cards set -----------------------------------------------------------------------------

/// The kind asked for; `Auto`: as `draw_street` chooses by where it runs (a street of the town or village it runs in,
/// else a country road). A street or a lane asked for stays one out of town too (`StreetStroke::asked`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StreetKindChoice {
    Auto,
    Kind(RoadKind),
}

/// What goes along a new street: homes from the area's lot mix, the town's other buildings, both, or nothing; `Auto`:
/// by where it runs (`along_for`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Along {
    Auto,
    Homes,
    Buildings,
    Both,
    None,
}

/// What the Street tool draws, as its card sets it: the kind of road, whether it is one-way (and which way), whether
/// what is in its way is cleared, and what is put along it.
#[derive(Clone, Debug, PartialEq)]
pub struct StreetChoice {
    pub kind: StreetKindChoice,
    /// One-way, cars going the way it is drawn (or against it, `flip`); a footpath is never.
    pub oneway: bool,
    pub flip: bool,
    pub clear: bool,
    pub along: Along,
    /// What the street under the pointer would be (the card shows `Auto` as it), and the area it is a street of (-1: none).
    pub shown: RoadKind,
    pub shown_area: i64,
    /// The roads the last street drawn was made as (split at its bridges) and their names: the card lists them while the
    /// draft has them (`street_live::drawn_stretches`).
    pub drawn: Vec<(usize, String)>,
}

impl Default for StreetChoice {
    fn default() -> Self {
        StreetChoice {
            kind: StreetKindChoice::Auto,
            oneway: false,
            flip: false,
            clear: true,
            along: Along::Auto,
            shown: RoadKind::Street,
            shown_area: -1,
            drawn: Vec::new(),
        }
    }
}

impl StreetChoice {
    /// The kind `draw_street` is asked for (`street` for `Auto`: it makes a street a country road outside the town and
    /// villages).
    pub fn stroke_kind(&self) -> RoadKind {
        match self.kind {
            StreetKindChoice::Auto => RoadKind::Street,
            StreetKindChoice::Kind(k) => k,
        }
    }

    /// The one way asked for (`StreetStroke::oneway`): +1 the way it is drawn, -1 against it; none for a two-way
    /// street or a footpath.
    pub fn stroke_way(&self) -> Option<i8> {
        if self.oneway && self.kind != StreetKindChoice::Kind(RoadKind::Trail) {
            Some(if self.flip { -1 } else { 1 })
        } else {
            None
        }
    }
}

/// What goes along a street of area `area` (-1: none): `Auto` is both homes and the town's buildings in the main town,
/// homes elsewhere.
pub fn along_for(a: Along, area: i64) -> Along {
    match a {
        Along::Auto => {
            if area == 0 {
                Along::Both
            } else {
                Along::Homes
            }
        }
        other => other,
    }
}

/// Whether homes are put along it by `draw_street` itself (its `fill`): homes alone (with the town's buildings,
/// build-up lays both: `buildup::built_along`).
pub fn fills_homes(a: Along) -> bool {
    a == Along::Homes
}

/// What the Lot tool puts down, as its card sets it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LotGroup {
    Home,
    Farm,
    Public,
    Outdoor,
    Civic,
}

/// A home is a house on its lot, or a building of flats.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HomeKind {
    House,
    Flats,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LotPick {
    pub group: LotGroup,
    pub home: HomeKind,
    pub size: LotSize,
    /// A home's garden; None: as the world's homes have theirs.
    pub garden: Option<GardenSize>,
    /// The public place's template and the outdoor spot's (empty: the first).
    pub place: String,
    pub outdoor: String,
    /// The civic place (an index into `CIVIC`; -1: none chosen, the first offered), and the area the pointer was last
    /// over (its choices: `civic_lacking`).
    pub civic: i64,
    pub civic_area: i64,
}

impl Default for LotPick {
    fn default() -> Self {
        LotPick {
            group: LotGroup::Home,
            home: HomeKind::House,
            size: LotSize::Medium,
            garden: None,
            place: String::new(),
            outdoor: String::new(),
            civic: -1,
            civic_area: 0,
        }
    }
}

/// The brush's sizes (m across).
pub const ZONE_SIZES: [f64; 4] = [8.0, 16.0, 32.0, 64.0];

/// What the zone brush paints, as its card sets it: a use or Erase, the brush's size, and whether it paints only beside
/// the streets.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ZoneChoice {
    /// The use painted; None: Erase.
    pub kind: Option<UseKind>,
    pub size: f64,
    /// Paints only within `layout_api::BESIDE_STREETS` m of a road (erasing goes anywhere).
    pub beside: bool,
}

impl Default for ZoneChoice {
    fn default() -> Self {
        ZoneChoice {
            kind: Some(UseKind::Homes),
            size: 16.0,
            beside: true,
        }
    }
}

/// What the Village tool does: a new village laid along or turned across, or a village being moved.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct VillageChoice {
    /// A new village's shape turned across (its box `d` x `w`, as the generator turns one).
    pub swap: bool,
    /// The village being moved (its area), or none: the tool places a new one.
    pub moving: Option<usize>,
}

/// What the cards set, kept while a tool is put down and taken up again.
#[derive(Clone, Debug, Default)]
pub struct Choices {
    pub street: StreetChoice,
    pub lot: LotPick,
    pub zone: ZoneChoice,
    pub village: VillageChoice,
}

// ---- the editor a tool works on ---------------------------------------------------------------------

/// What the editor gives a tool and a card (`TownEditor` in `tools.ts`). Everything works on the plan draft (`draft`),
/// the town as the edits left it: the town on screen may lag it until edits pause and it is built again, so what is
/// under the pointer is found on the plan (`pick`, `ground`), never by the town on screen's indices.
pub trait TownEditor {
    /// Which step it edits (a tool may do otherwise in each: a village put down in step 2 is streets and zones).
    fn step(&self) -> EditStep;
    /// The town's plan draft as it stands.
    fn draft(&self) -> Arc<NeighbourhoodDraft>;
    /// The house templates and the game's content, for the edits.
    fn t(&self) -> Arc<Templates>;
    fn content(&self) -> Arc<Content>;
    /// Bumped whenever the plan, what is picked or the town on screen changes (a card reads it to follow along).
    fn version(&self) -> u64;
    /// Makes an edit: a draft taken on (true), or a refusal shown with its reason (false). `run`: one of a run of edits.
    fn apply(&mut self, edited: Edited, run: bool) -> bool;
    /// A refusal shown: under the tools for a while, and as a toast. Written as the edits write them.
    fn refuse(&mut self, why: &str);
    /// A fresh seed for an edit's dice (a new house, a name): the same seed, the same result.
    fn seed(&mut self) -> f64;
    /// The point on the ground under a screen point (CSS pixels, as the stage gives them), if the town is there.
    fn ground(&self, x: f64, y: f64) -> Option<Pt>;
    /// What is under a screen point on the plan, of what `what` allows.
    fn pick(&self, x: f64, y: f64, what: PickWhat) -> Option<Picked>;
    /// What is picked (its card shows), and picking something (None: nothing).
    fn selected(&self) -> Option<Picked>;
    fn select(&mut self, p: Option<Picked>);
    /// What the pointer is over, lit on the town (None: nothing).
    fn hover(&mut self, p: Option<Picked>);
    /// The tool's own ghosts over the town, drawn over the edits'; None: none.
    fn preview(&mut self, g: Option<PartialGhosts>);
    /// A line under the tools about what the tool would do where the pointer is; None: none.
    fn hint(&mut self, text: Option<&str>);
    /// How many m a CSS px is on the land at a screen point; none: the tool measures the ground itself.
    fn scale(&self, _x: f64, _y: f64) -> Option<f64> {
        None
    }
    /// A brush's ring over the land (the zone brush's); None: none.
    fn brush(&mut self, cursor: Option<LandCursor>);
    /// Step 2's zones as `plan` has them drawn over the town (a stroke not yet taken); None: the plan's own again.
    fn show_uses(&mut self, plan: Option<Arc<NeighbourhoodDraft>>);
    /// The tool in hand, and a tool taken in hand (the same one again puts it down; None: none).
    fn tool_id(&self) -> Option<ToolId>;
    fn take(&mut self, id: Option<ToolId>);
    /// What the cards set.
    fn choices(&mut self) -> &mut Choices;
    /// A line shown for a while (a toast).
    fn toast(&mut self, text: &str, ms: f64);
    /// The host's clock (ms): the Street tool's double click and rest.
    fn now(&self) -> f64;
}

/// What the town stage does with the pointer while a tool is in hand (`StageTool`), and a key pressed meanwhile (not in
/// a text field): true if the tool took it (the editor then does nothing else with it: Esc, say, drops what the tool is
/// drawing rather than putting the tool down).
pub trait StageTool {
    /// Pressed at (`x`, `y`): true if it took the press (a stroke began).
    fn down(&mut self, ed: &mut dyn TownEditor, x: f64, y: f64) -> bool;
    fn move_(&mut self, ed: &mut dyn TownEditor, x: f64, y: f64);
    fn up(&mut self, ed: &mut dyn TownEditor);
    /// The pointer over the town with no button down (the cursor follows it).
    fn hover(&mut self, ed: &mut dyn TownEditor, x: f64, y: f64);
    fn leave(&mut self, ed: &mut dyn TownEditor);
    /// The stroke under way dropped (right-click, Escape).
    fn cancel(&mut self, ed: &mut dyn TownEditor);
    fn key(&mut self, _ed: &mut dyn TownEditor, _key: &str) -> bool {
        false
    }
    /// A timer the tool asked for is due (the Street tool's rest): called by the host each frame with the clock.
    fn tick(&mut self, _ed: &mut dyn TownEditor) {}
}
