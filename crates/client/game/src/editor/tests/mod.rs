//! The editor's tests: the TS tests of `ui/townedit` ported (`townEditor`, `streetTool`, `zoneTool`) over the same
//! hand-made town, and a fake editor for the tools to work on.

mod chosen;
mod generated;
mod idea_toasts;
mod session;
mod state;
#[cfg(feature = "slow-tests")]
mod street_slow;
mod street_tool;
mod zone_tool;

use std::sync::{Arc, OnceLock};

use client_base::content_index::Content;
use client_base::protocol_town::{
    ParkingBay, RoadEnd, RoadKind, RoadPlan, TownArea, TownAreaKind, WorldZone, ZoneKind,
};
use client_base::render_types::LandCursor;
use client_worldgen::edit::{Edited, Made};
use client_worldgen::land::Land;
use client_worldgen::land_masks::rle;
use client_worldgen::open_draft::OpenWorldDraft;
use client_worldgen::roads::Pt;
use client_worldgen::town_types::{
    Facing, LotSize, NeighbourhoodDraft, PlotSlot, SlotKind, Templates,
};

use super::ghosts::PartialGhosts;
use super::pick::{PickWhat, Picked};
use super::tools::{Choices, EditStep, ToolId, TownEditor};

pub const W: f64 = 400.0;
pub const D: f64 = 400.0;
pub const MAIN_Z: f64 = 100.0;
pub const RIVER_Z: f64 = 200.0;
pub const RIVER_END: f64 = 340.0;
pub const FAR_Z: f64 = 290.0;
pub const LANE_X: f64 = 170.0;

pub fn line(x0: f64, z0: f64, x1: f64, z1: f64) -> Vec<Pt> {
    let n = (x1 - x0).hypot(z1 - z0).ceil().max(1.0) as usize;
    (0..=n)
        .map(|i| {
            [
                x0 + ((x1 - x0) * i as f64) / n as f64,
                z0 + ((z1 - z0) * i as f64) / n as f64,
            ]
        })
        .collect()
}

fn rect4(x0: f64, z0: f64, x1: f64, z1: f64) -> Vec<Pt> {
    vec![[x0, z0], [x1, z0], [x1, z1], [x0, z1]]
}

pub fn road(
    points: Vec<Pt>,
    ends: [RoadEnd; 2],
    kind: RoadKind,
    area: Option<f64>,
    name: &str,
) -> RoadPlan {
    RoadPlan {
        points,
        width: 7.0,
        ends,
        name: Some(name.into()),
        lots: None,
        island: None,
        kind: Some(kind),
        area,
        bridge: None,
        bridges: None,
        oneway: None,
        raised: None,
        crosses: None,
    }
}

fn lot(index: usize, x: f64, z: f64, facing: Facing, name: String) -> PlotSlot {
    PlotSlot {
        index: index as f64,
        kind: SlotKind::House,
        area: None,
        template: "house".into(),
        name,
        x,
        z,
        facing,
        lot: Some(LotSize::Medium),
        w: Some(14.0),
        d: Some(18.0),
        garden: None,
        anchor: None,
        farm: None,
        dress: None,
        upper: None,
    }
}

/// The town (as `editStreets.test.ts` has it): the high street out both ways, Mill Lane off it (a dead end), the river
/// `river` m across, Far Lane past it (a dead end at its west end), Round Road joining the two round the river's end.
pub fn town(river: f64, land: Option<Land>) -> NeighbourhoodDraft {
    use RoadEnd::*;
    let roads = vec![
        road(
            line(0.0, MAIN_Z, W, MAIN_Z),
            [Out, Out],
            RoadKind::Street,
            Some(0.0),
            "High Street",
        ),
        road(
            line(LANE_X, MAIN_Z + 2.15, LANE_X, 130.0),
            [Join, Dead],
            RoadKind::Lane,
            Some(0.0),
            "Mill Lane",
        ),
        road(
            line(40.0, FAR_Z, 380.0, FAR_Z),
            [Dead, Join],
            RoadKind::Country,
            None,
            "Far Lane",
        ),
        road(
            line(380.0, MAIN_Z + 2.15, 380.0, FAR_Z),
            [Join, Join],
            RoadKind::Country,
            None,
            "Round Road",
        ),
    ];
    let mut slots = Vec::new();
    let mut x = 60.0;
    while x <= 320.0 {
        let n = slots.len();
        slots.push(lot(
            n,
            x,
            MAIN_Z + 6.0,
            Facing::North,
            format!("{} High Street", n * 2 + 1),
        ));
        x += 40.0;
    }
    let mut x = 60.0;
    while x <= 320.0 {
        let n = slots.len();
        slots.push(lot(
            n,
            x,
            FAR_Z - 6.0 - 18.0,
            Facing::South,
            format!("{n} Far Lane"),
        ));
        x += 40.0;
    }
    let mut water = vec![0u8; (W * D) as usize];
    for z in 200..(200 + river as usize) {
        for x in 0..RIVER_END as usize {
            water[z * W as usize + x] = 1;
        }
    }
    NeighbourhoodDraft {
        name: "Ashby".into(),
        size: None,
        width: W,
        depth: D,
        slots,
        roads,
        greens: Vec::new(),
        households: Vec::new(),
        shells: None,
        residents_most: None,
        seed: None,
        world: None,
        open: Some(OpenWorldDraft {
            areas: vec![TownArea {
                name: "Ashby".into(),
                kind: TownAreaKind::Hamlet,
                x: 50.0,
                z: 50.0,
                w: 300.0,
                d: 200.0,
            }],
            zones: vec![WorldZone {
                kind: ZoneKind::Water,
                poly: rect4(0.0, 200.0, RIVER_END, 200.0 + river),
            }],
            water: rle(&water),
            pads: Default::default(),
            parking: vec![ParkingBay {
                x: LANE_X + 7.0,
                z: 120.0,
                yaw: 0.0,
                area: 0.0,
                park: None,
            }],
            car_parks: None,
            places: Some(Vec::new()),
            centre: None,
            high_streets: None,
            squares: None,
            relief: None,
            heights: None,
            land,
            plan: None,
            site: None,
            gentle: None,
            uses: None,
        }),
        diagnostics: None,
    }
}

/// The templates of `{ plot: { width: 14, depth: 18 }, houses: [], parks: [] }`.
pub fn tt() -> Arc<Templates> {
    static T: OnceLock<Arc<Templates>> = OnceLock::new();
    T.get_or_init(|| {
        Arc::new(
            serde_json::from_value(
                serde_json::json!({ "plot": { "width": 14, "depth": 18 }, "houses": [], "parks": [] }),
            )
            .unwrap(),
        )
    })
    .clone()
}

/// The shipped content with the TS test's street names (`{ names: { streets: [...] } }`).
pub fn cc() -> Arc<Content> {
    static C: OnceLock<Arc<Content>> = OnceLock::new();
    C.get_or_init(|| {
        let mut c = Content::new(client_base::testing::merged_content()).unwrap();
        c.names.streets = Some(
            [
                "Orchard Way",
                "Church Road",
                "Kiln Lane",
                "Station Road",
                "Brook Street",
                "Elm Close",
            ]
            .map(String::from)
            .to_vec(),
        );
        c.names.worlds = None;
        c.career_categories = Vec::new();
        Arc::new(c)
    })
    .clone()
}

/// What the fake editor was told.
#[derive(Default)]
pub struct Said {
    pub hints: Vec<Option<String>>,
    pub refusals: Vec<String>,
    pub ghosts: Option<PartialGhosts>,
    pub selected: Option<Picked>,
    pub brush: Option<LandCursor>,
    pub uses: Option<Arc<NeighbourhoodDraft>>,
    pub toasts: Vec<String>,
}

/// An editor over `draft` whose ground is the screen (a screen pixel a metre), recording what the tool asks of it.
pub struct FakeEditor {
    pub said: Said,
    pub step: EditStep,
    pub draft: Arc<NeighbourhoodDraft>,
    pub t: Arc<Templates>,
    pub content: Arc<Content>,
    pub version: u64,
    pub seeds: f64,
    pub scale: Option<f64>,
    pub choices: Choices,
    pub clock: f64,
    pub applied: usize,
    /// The ground is null left of and above the world's corner (the zone test's editor).
    pub clip_negative: bool,
    /// Every shown stroke (`show_uses`), in turn.
    pub shown_uses: Vec<Option<Arc<NeighbourhoodDraft>>>,
    pub rings: Vec<Option<LandCursor>>,
    pub edits: Vec<Made>,
}

impl FakeEditor {
    pub fn new(draft: NeighbourhoodDraft) -> Self {
        FakeEditor {
            said: Said::default(),
            step: EditStep::Build,
            draft: Arc::new(draft),
            t: tt(),
            content: cc(),
            version: 0,
            seeds: 1.0,
            scale: None,
            // (Nothing along the streets drawn: these templates have no houses to fill them with.)
            choices: {
                let mut c = Choices::default();
                c.street.along = super::tools::Along::None;
                c
            },
            clock: 0.0,
            applied: 0,
            clip_negative: false,
            shown_uses: Vec::new(),
            rings: Vec::new(),
            edits: Vec::new(),
        }
    }
    pub fn hint(&self) -> Option<&str> {
        self.said.hints.last().and_then(|h| h.as_deref())
    }
}

impl TownEditor for FakeEditor {
    fn step(&self) -> EditStep {
        self.step
    }
    fn draft(&self) -> Arc<NeighbourhoodDraft> {
        self.draft.clone()
    }
    fn t(&self) -> Arc<Templates> {
        self.t.clone()
    }
    fn content(&self) -> Arc<Content> {
        self.content.clone()
    }
    fn version(&self) -> u64 {
        self.version
    }
    fn apply(&mut self, edited: Edited, _run: bool) -> bool {
        match edited {
            Err(why) => {
                self.said.refusals.push(why);
                false
            }
            Ok(m) => {
                self.draft = Arc::new(m.draft.clone());
                self.version += 1;
                self.applied += 1;
                self.edits.push(m);
                true
            }
        }
    }
    fn refuse(&mut self, why: &str) {
        self.said.refusals.push(why.into());
    }
    fn seed(&mut self) -> f64 {
        self.seeds += 1.0;
        self.seeds - 1.0
    }
    fn ground(&self, x: f64, y: f64) -> Option<Pt> {
        if self.clip_negative && (x < 0.0 || y < 0.0) {
            return None;
        }
        Some([x, y])
    }
    fn pick(&self, _x: f64, _y: f64, _what: PickWhat) -> Option<Picked> {
        None
    }
    fn selected(&self) -> Option<Picked> {
        self.said.selected
    }
    fn select(&mut self, p: Option<Picked>) {
        self.said.selected = p;
    }
    fn hover(&mut self, _p: Option<Picked>) {}
    fn preview(&mut self, g: Option<PartialGhosts>) {
        self.said.ghosts = g;
    }
    fn hint(&mut self, text: Option<&str>) {
        self.said.hints.push(text.map(String::from));
    }
    fn scale(&self, _x: f64, _y: f64) -> Option<f64> {
        self.scale
    }
    fn brush(&mut self, c: Option<LandCursor>) {
        self.rings.push(c.clone());
        self.said.brush = c;
    }
    fn show_uses(&mut self, plan: Option<Arc<NeighbourhoodDraft>>) {
        self.shown_uses.push(plan.clone());
        self.said.uses = plan;
    }
    fn tool_id(&self) -> Option<ToolId> {
        None
    }
    fn take(&mut self, _id: Option<ToolId>) {}
    fn choices(&mut self) -> &mut Choices {
        &mut self.choices
    }
    fn toast(&mut self, text: &str, _ms: f64) {
        self.said.toasts.push(text.into());
    }
    fn now(&self) -> f64 {
        self.clock
    }
}
