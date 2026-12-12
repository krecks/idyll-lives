//! The street drawn: the town outside the viewed lot as `client_scene::street` plans it, chunk by chunk (64 m), drawn
//! per draw group (a 128 m superchunk): each group one region of the lot's GPU core (`Lot::add_region`), so the cull
//! leaves out every group off the screen or out of the sun's square, and a chunk planned again (the focus lot moved
//! beside it) builds only its group's meshes again.
//!
//! - **Planning** (`Street::plan`, CPU, sliced by the caller between frames): the town laid out once (`TownStreet`, kept
//!   while its layout key holds; another world only `set_world`), every chunk drawn planned for the focus lot when its
//!   key changed, its plan kept as GPU-ready parts (`Part`s by draw name, in the street's own material slots); the last
//!   `PLANS_KEPT` plans of a chunk kept, their parts within `DATA_KEPT` bytes for the chunks not drawn.
//! - **Material slots**: the street's surfaces take a lot scene's first slots (`register`, before anything else), so a
//!   group's vertices are the same in every lot: a lot built again (a focus switch) takes the groups' parts as they are.
//! - **Drawn** (`attach` in the frame a lot is made; `stream` between builds): a group's parts in its region, one mesh
//!   a kind and set of flags (a surface is a slot a vertex), a big one drawn a 32 m square at a time, or whole while
//!   every square of it is in view (`cut`, `join`: the squares are runs of the whole mesh's triangles, no vertex or
//!   index twice); the instanced models (`model.street.*`, the foliage, other lots' things) as copies of the lot's
//!   templates in the group's region, near or far version by the group's distance from the camera's target
//!   (`FAR_MODELS`; Low's `street_lod` 1: the far version everywhere). Streaming uploads a new group's meshes hidden
//!   within a byte budget a frame, then shows every new group and drops the old ones in one frame (the group swap).
//!   The far LOD (the houses of the chunks not streamed in) is one mesh a group, left out past `far_cull`.
//! - **Night** (`set_light`): the street lamps' glass and pools by the lamp level (pools hidden by day), the neighbours'
//!   lit window glass by its slot's emissive, and which panes are lit as a **bit a set of panes**: each set is a range of
//!   one pane mesh a group, taken into the lit or the dark glass slot by writing its vertices again (`Lot::rewrite`), at
//!   most once a second: no mesh, batch or bundle is made again.
//! - **The viewed lot's own** (its garage, porch, their lamps): a region of its own; the porch lamps go with their wall
//!   in the cutaway (`cut_lot`).

mod cutting;
mod layout;
mod models;
mod near_lot;
mod parts;
mod planning;
mod upload;
mod view;
mod world;

use cutting::Cut;
use layout::{
    FarGroup, GroupPlan, Layout, Lights, LotOnGpu, LotShare, OnGpu, PaneSet, Panes, Planned,
};
pub use parts::vertices;
use parts::{
    Fetch, Kept, TownParts, Up, add_parts, house_key, merge, name_flags, pane_mesh, panes_of,
    part_bytes, part_of, parts_of, rgba8, snorm,
};

use crate::device::Gpu;
use crate::gpu::instances::flags;
use crate::gpu::meshes::Vertex;
use crate::lot::{Added, Kind, Lot, Part, Scene, Surface, glow_extra, mat};
use client_base::assets_types::MaterialEntry;
use client_base::chunks::{CHUNK, SUPERCHUNK, chunk_coords, distance_to_rect, group_of};
use client_base::content_types_b::FenceStyleDef;
use client_base::noise::smooth;
use client_base::protocol_build::{Axis, FenceEdge, FenceKind};
use client_base::protocol_world::WorldStructure;
use client_scene::geometry::Geo;
use client_scene::house::{HousePart, HousePlanner, HouseSurface, materials};
use client_scene::street::building_dress::{PANE_SETS, pane_set_lit};
use client_scene::street::fences::{
    GateLeaf, fence_hedges, has_corner, plan_fences, swung_gate, wall_corners,
};
use client_scene::street::plan::Mode;
use client_scene::street::shown_fences::shown_fences;
use client_scene::street::town_buildings::{LitPart, RoofKind, TownLotHouse, lit_at};
use client_scene::street::{
    ChunkPlan, FOLIAGE, HEDGE, Inst, NO_FOCUS, ObjectLook, StreetBase, StreetSource, TownBuilding,
    TownStreet, casts_shadow, instance_matrix,
};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// A model's draw group further than this (m, from the camera's target to the group's nearest point) draws the
/// model's far version where it has one.
pub const FAR_MODELS: f64 = 100.0;
/// The viewed lot's hedges' model where it differs from the street's: on Low (`lod` 1) the street draws the hedge's
/// far version, the lot its full one (the lot places its hedges with the garden's decor, at full detail).
pub const LOT_HEDGE: &str = "model.hedge|lot";
/// The far LOD's houses past this (m) from the camera's target are not drawn (`OpenWorldQuality::far_cull`'s default).
pub const FAR_CULL: f64 = 650.0;
/// Out of the town view a copy further than this (m) from the eye draws its far version too, where its model is drawn
/// group by group: the target's rule alone would draw every copy within 100 m of the target in full from an eye 80 m
/// off (the wide view's main pass and pre-pass). From the play camera a far version is then never larger on screen
/// than the target's rule already shows one (its nearest are about 76 m from the eye). In the town view (from 120 m)
/// the target's rule alone holds: there every copy is past this, and the far versions differ enough from the full
/// ones to show in the pictures compared from 150 m.
pub const FAR_EYE: f64 = 100.0;
/// The far choices are made again once the camera's target has moved this far (m).
const REFRAME: f64 = 1.0;
/// And the eye's once it has moved this far (m).
const REFRAME_EYE: f64 = 4.0;
/// A model no bigger than this (m: its height, width and depth) is a small thing (a garden chair, a grill, a bin):
/// from the full town view it is a pixel or two, and not drawn.
const SMALL_PROP: f64 = 2.5;
/// Plans kept per chunk: the focus lot's chunks with it and without it, and one more.
const PLANS_KEPT: usize = 3;
/// Parts kept for the chunks not drawn (bytes): a chunk back in view costs only its group's meshes while they last.
const DATA_KEPT: usize = 24 << 20;
/// How often (ms) at most the window glass is drawn again as lights go on and off.
const WINDOWS_EVERY_MS: f64 = 1000.0;
/// A group's mesh of `SPLIT_FROM` vertices or more is drawn a square of this many metres at a time (`cut`).
const CULL_CELL: f32 = 32.0;
const SPLIT_FROM: usize = 2048;
/// A cut mesh whose squares are all in the main view is drawn whole again: every square would be a draw (P2-FAR: the
/// town view from 783 m issued 2,100 of them) and none is left out. By square again once one of them is this far
/// (m) out of the view: a view that sways does not flip it. (Whole from 160 m off, in view or not, was tried: fewer
/// draws still, but the squares out of view are then drawn too, 0.5 ms of the menus' town's 8.5 ms main pass.)
const JOIN_SLACK: f32 = 8.0;
/// The other lots' gates are one mesh for the town, a few hundred triangles a square: whole once this share of its
/// squares is in view (a draw a square costs more than the few squares out of view do, drawn).
const JOIN_GATES: f32 = 0.25;
/// A group's region: the superchunk's circle and what stands in it (the tallest tree, a church's spire).
const GROUP_REACH: f32 = (SUPERCHUNK * 0.71) as f32 + 40.0;

/// The street's preset knobs (`QualitySettings`).
#[derive(Clone, Copy, Debug)]
pub struct Options {
    /// `street_lod`: 1 the models' far versions everywhere, 0 full detail with far versions past `FAR_MODELS`.
    pub lod: u8,
    /// `street_shadows`: the street casts the sun's shadows.
    pub shadows: bool,
    /// `open_world.far_cull` (m).
    pub far_cull: f64,
    /// The finishes' layers (`finish_layers`), as the lot's scene makes its surfaces.
    pub layers: bool,
}

impl Default for Options {
    fn default() -> Options {
        Options {
            lod: 0,
            shadows: true,
            far_cull: FAR_CULL,
            layers: true,
        }
    }
}

/// What the street asks of the game: the manifests and the content (`StreetSource`'s closures, owned), the planner
/// with the content's looks.
pub struct Source {
    pub has: Box<dyn Fn(&str) -> bool>,
    pub vary: Box<dyn Fn(&str) -> f64>,
    pub look: Box<LookOf>,
    pub fence_styles: Vec<FenceStyleDef>,
    pub planner: HousePlanner,
}

/// What a thing on another lot looks like (`StreetSource::look`).
pub type LookOf = dyn Fn(&str) -> Option<ObjectLook>;
/// A model's meshes on the side core, each with its kind: near, and far (empty without).
pub type ModelMeshes = (Vec<(u32, Kind)>, Vec<(u32, Kind)>);

/// A gate's leaf that swings open for someone going through it: its plan, the side mesh it is in and
/// its vertices there as made (its rest), how far open (0 shut, 1 a quarter turn) and towards which side.
/// A fences' mesh with its gates' leaves.
type Gated = (Part, Vec<GateLeaf>);

struct Swing {
    leaf: GateLeaf,
    mesh: u32,
    made: Vec<Vertex>,
    open: f64,
    towards: f64,
}

impl Swing {
    /// The leaves of `part` (`plan_fences`' gates), to be in side mesh `mesh` once it is made.
    fn of(leaves: Vec<GateLeaf>, part: &Part) -> Vec<Swing> {
        leaves
            .into_iter()
            .filter_map(|leaf| {
                let made = (part.vertices)
                    .get(leaf.first..leaf.first + leaf.rest.len() / 3)?
                    .to_vec();
                Some(Swing {
                    leaf,
                    mesh: u32::MAX,
                    made,
                    open: 0.0,
                    towards: 1.0,
                })
            })
            .collect()
    }

    /// A frame's swing: open by `step` more towards whoever of `movers` goes through it within `lead` m, or shut by
    /// `step` with nobody; their hands out to it into `hand` (per resident row). Whether it moved,
    /// kept in `heard` as it leaves its frame or comes back to it.
    fn step(
        &mut self,
        movers: &[f64],
        lead: f64,
        step: f64,
        hand: &mut [f32],
        heard: &mut Vec<client_base::render_types::DoorSound>,
    ) -> bool {
        use client_scene::doors::{self, door_heard, going_through};
        let axis = match self.leaf.axis {
            Axis::H => doors::Axis::H,
            Axis::V => doors::Axis::V,
        };
        let way = going_through(
            movers,
            axis,
            self.leaf.centre,
            self.open == 1.0,
            lead,
            Some(hand),
        );
        // It opens away from the one coming through, and shuts the way it opened.
        if way != 0.0 && self.open == 0.0 {
            self.towards = way;
        }
        let target = if way != 0.0 { 1.0 } else { 0.0 };
        let open = if target > self.open {
            (self.open + step).min(target)
        } else {
            (self.open - step).max(target)
        };
        door_heard(heard, self.open, open, self.leaf.centre, true);
        std::mem::replace(&mut self.open, open) != open
    }
}

/// What the street draws now, for the bench.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stats {
    pub chunks: usize,
    pub groups: usize,
    /// The groups whose cut meshes are drawn whole now (`Street::join`).
    pub joined: usize,
    pub far: usize,
    pub streamed: bool,
    /// Parts kept on the CPU (MB): every group's, and the plans kept.
    pub data_mb: f64,
    /// Chunks planned since `new_build`, and the longest one took (ms).
    pub planned: usize,
    pub plan_ms: f64,
    /// Bytes uploaded by the last frame that uploaded any, and the most one frame took.
    pub upload_last: usize,
    pub upload_most: usize,
    /// Groups swapped in by streaming so far; pane sets written again so far.
    pub swaps: u32,
    pub panes_written: u32,
    /// The most ms one call took: a group's upload, the far LOD made again, the lot's share made again.
    pub upload_ms: f64,
    pub far_ms: f64,
    pub share_ms: f64,
}

/// The street (see the file's comment).
pub struct Street {
    options: Options,
    layout: Option<Layout>,
    focus: f64,
    /// The focus lot's pad (m; None on flat land): the street is drawn that much lower, the lot at 0.
    /// shortcut: the world could be drawn at its game height and the lot lifted by the datum (`world::datum`), which
    /// the lot does not do yet; once it does, `lifted` goes.
    pad: Option<f64>,
    /// The chunks to draw (None: every one the town has).
    wanted: Option<HashSet<i64>>,
    /// Every chunk planned, its last plans, newest first; and the key of the plan each drawn chunk has.
    planned: HashMap<i64, Vec<Planned>>,
    drawn: HashMap<i64, String>,
    clock: u64,
    /// The planning work left: the chunks whose key is to be looked at (the last first).
    todo: Vec<i64>,
    /// The street's material slots (a lot's first), by what made them.
    surfaces: Vec<Surface>,
    slot_keys: HashMap<String, u16>,
    /// The groups as planned, and those waiting for a new plan.
    groups: HashMap<i64, GroupPlan>,
    dirty: HashSet<i64>,
    /// The lot the street is drawn into now: its groups, the far LOD, the lot's share, the templates by model key
    /// (near, far), and those of the lot being built (`set_templates`, taken by `attach`).
    on: HashMap<i64, OnGpu>,
    far: HashMap<i64, FarGroup>,
    lot_share: Option<LotOnGpu>,
    /// The street's models (their parts in the street's slots: near, and far where drawn), and their meshes on the
    /// side core (near, far).
    model_parts: HashMap<String, (Vec<Part>, Option<Vec<Part>>)>,
    /// Each model's heaviest mesh (triangles), and the models drawn group by group now: only those draw their far
    /// version far off (`regroup`).
    model_triangles: HashMap<String, usize>,
    grouped: HashSet<String>,
    model_meshes: HashMap<String, ModelMeshes>,
    /// The plan the lot's share was drawn from.
    share_key: Option<String>,
    /// Groups uploaded hidden, waiting to be shown with the rest of the swap.
    swap: Vec<(i64, OnGpu)>,
    spare_regions: Vec<u32>,
    /// One region for every group's model copies, drawn in the full town view (`small_hidden`) in place of the
    /// groups' own: a model's copies one batch for the whole town there, where every group is in view. A batch's
    /// bounds are a box round its copies, so nearer in the groups' own regions keep the views' commands few.
    town_models: Option<u32>,
    /// The groups' opaque meshes as one mesh a kind and set of flags for the full town view, in the same region
    /// (`town_parts`); made again when the groups shown change (`town_dirty`).
    town_parts: Option<TownParts>,
    fetch: Option<Fetch>,
    town_dirty: bool,
    /// The cells the residents on the move are in (`swing_gates`' scratch).
    near_movers: HashSet<u64>,
    /// The lamp level last applied, the hour the buildings were lit for.
    lamps: f64,
    lights_key: i64,
    windows_due: bool,
    windows_drawn: f64,
    /// Who is up in the neighbours' houses (`set_up`), by house (its box's corner: a group planned again keeps them);
    /// a house not in it is up.
    up: HashMap<(u64, u64), bool>,
    /// `cut_lot`'s bits, down and whole.
    cut: (u32, bool, bool),
    /// The viewed lot's share hidden: its basement is in view (`show_lot`).
    lot_hidden: bool,
    framed: Option<[f64; 2]>,
    /// The eye the copies' far versions were last chosen from (`FAR_EYE`).
    eye: Option<[f64; 3]>,
    /// The main view's planes the cut meshes were last joined or cut for (`join`): what goes up meanwhile is put up
    /// so.
    join_view: Option<[[f32; 4]; 6]>,
    stats: Stats,
    /// The thread's clock (ms), for the stats (`set_clock`).
    now: fn() -> f64,
    /// What the far LOD was last made for (the chunks drawn, the focus, the world): made again only when it changes.
    far_for: Option<(Vec<i64>, f64, usize)>,
    /// The town view draws the far lots' houses (`set_town_view`): the far LOD is hidden meanwhile.
    town_view: bool,
    /// The small things are hidden (`set_small_hidden`: the full town view).
    small_hidden: bool,
    /// The far lots' houses as the town view draws them (`town_houses`) and the key they were made for.
    town_houses: Option<(String, Rc<Vec<TownLotHouse>>)>,
}

/// The draw names of a chunk's own parts.
const PROPS: &str = "streetProps";
const LAMPS: &str = "streetLamps";
const POOLS: &str = "streetLightPools";
const SHADOWS: &str = "streetShadows";
const WALK: &str = "streetSidewalks";
/// The slots made of no manifest entry: the plain finishes (roughness and metal in the vertex alpha), and unlit.
const PLAIN: &str = "|plain";
const UNLIT: &str = "|unlit";
/// The window glass a pane is in: lit (glowing at night) and dark.
const LIT_GLASS: &str = "|windowLit";
const DARK_GLASS: &str = "|windowDark";

const IDENTITY: [f32; 16] = [
    1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
];

impl Street {}

#[cfg(test)]
mod tests;
