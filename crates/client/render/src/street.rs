//! The street drawn (R-17, RUST-PLAN.md 8.3; today's `render/pc/street.ts`): the town outside the viewed lot as S-06's
//! `client_scene::street` plans it, chunk by chunk (64 m), drawn per draw group (a 128 m superchunk): each group one
//! region of the lot's GPU core (`Lot::add_region`), so the cull leaves out every group off the screen or out of the
//! sun's square, and a chunk planned again (the focus lot moved beside it) builds only its group's meshes again.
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
//!   (`FAR_MODELS`; Low's `streetLod` 1: the far version everywhere). Streaming uploads a new group's meshes hidden
//!   within a byte budget a frame, then shows every new group and drops the old ones in one frame (the group swap).
//!   The far LOD (the houses of the chunks not streamed in) is one mesh a group, left out past `far_cull`.
//! - **Night** (`set_light`): the street lamps' glass and pools by the lamp level (pools hidden by day), the neighbours'
//!   lit window glass by its slot's emissive, and which panes are lit as a **bit a set of panes**: each set is a range of
//!   one pane mesh a group, taken into the lit or the dark glass slot by writing its vertices again (`Lot::rewrite`), at
//!   most once a second: no mesh, batch or bundle is made again.
//! - **The viewed lot's own** (its garage, porch, their lamps): a region of its own; the porch lamps go with their wall
//!   in the cutaway (`cut_lot`).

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
/// model's far version where it has one (today's `FAR_MODELS`).
pub const FAR_MODELS: f64 = 100.0;
/// The viewed lot's hedges' model where it differs from the street's: on Low (`lod` 1) the street draws the hedge's
/// far version, the lot its full one (today's lot places its hedges with the garden's decor, at full detail).
pub const LOT_HEDGE: &str = "model.hedge|lot";
/// The far LOD's houses past this (m) from the camera's target are not drawn (`OpenWorldQuality.farCull`'s default).
pub const FAR_CULL: f64 = 650.0;
/// Out of the town view a copy further than this (m) from the eye draws its far version too, where its model is drawn
/// group by group: not the TS's rule, which asks the target alone and so draws every copy within 100 m of the target
/// in full from an eye 80 m off (FIX-P2-D: the wide view's main pass and pre-pass). From the play camera a far
/// version is then never larger on screen than the TS already shows one (its nearest are about 76 m from the eye).
/// In the town view (from 120 m) the TS's rule alone holds: there every copy is past this, and the far versions
/// differ enough from the full ones to show in the pictures compared from 150 m.
pub const FAR_EYE: f64 = 100.0;
/// The far choices are made again once the camera's target has moved this far (m).
const REFRAME: f64 = 1.0;
/// And the eye's once it has moved this far (m).
const REFRAME_EYE: f64 = 4.0;
/// A model no bigger than this (m: its height, width and depth) is a small thing (a garden chair, a grill, a bin):
/// from the full town view it is a pixel or two, and not drawn (`pc/street.ts` `SMALL_PROP`).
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
    /// `streetLod`: 1 the models' far versions everywhere, 0 full detail with far versions past `FAR_MODELS`.
    pub lod: u8,
    /// `streetShadows`: the street casts the sun's shadows.
    pub shadows: bool,
    /// `openWorld.farCull` (m).
    pub far_cull: f64,
    /// The finishes' layers (`finishLayers`), as the lot's scene makes its surfaces.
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

/// The town laid out, with what it borrows. `TownStreet` borrows its planner, source, base and world; they are boxed
/// here (their addresses never move) and `town` is declared first, so it is dropped before them.
struct Layout {
    town: TownStreet<'static>,
    // (Borrowed by `town` through `'static` references: never moved out, dropped after it.)
    _base: Box<StreetBase<'static>>,
    _source: Box<StreetSource<'static>>,
    _owned: Box<Source>,
    /// The world the layout was made of (the base borrows it) and the world now (`set_world`).
    _first: Rc<WorldStructure>,
    now: Rc<WorldStructure>,
    key: String,
}

impl Layout {
    /// `previous`: the layout before, of another town on the same land, whose plans this one takes over where it
    /// plans just as it did (`TownStreet::new`'s `previous`).
    fn new(
        world: Rc<WorldStructure>,
        owned: Source,
        previous: Option<Layout>,
        surface: Option<client_worldgen::built_surface::BuiltSurface<'static>>,
    ) -> Layout {
        let key = TownStreet::layout_key(&world, Mode::Game);
        let owned = Box::new(owned);
        // SAFETY: each reference points into a box or an `Rc` this layout holds and never moves or frees before
        // `town` (fields drop in declaration order); `set_world` keeps the world it hands on in `now`.
        let w: &'static WorldStructure = unsafe { &*Rc::as_ptr(&world) };
        let o: *const Source = &*owned;
        let o: &'static Source = unsafe { &*o };
        let base = Box::new(StreetBase::new(w));
        let b: *const StreetBase<'static> = &*base;
        let b: &'static StreetBase<'static> = unsafe { &*b };
        let source = Box::new(StreetSource {
            has: &*o.has,
            vary: &*o.vary,
            lived: true,
            look: Some(&*o.look),
            ground: true,
            fence_styles: &o.fence_styles,
        });
        let s: *const StreetSource<'static> = &*source;
        let s: &'static StreetSource<'static> = unsafe { &*s };
        // (What the town before borrows stays till it has handed on.)
        let (before, _held) = match previous {
            Some(Layout {
                town,
                _base,
                _source,
                _owned,
                _first,
                now,
                ..
            }) => (Some(town), Some((_base, _source, _owned, _first, now))),
            None => (None, None),
        };
        let town = TownStreet::new_on(&o.planner, w, b, s, Mode::Game, before, surface);
        Layout {
            town,
            _base: base,
            _source: source,
            _owned: owned,
            _first: world.clone(),
            now: world,
            key,
        }
    }

    fn set_world(&mut self, world: Rc<WorldStructure>) {
        if Rc::ptr_eq(&world, &self.now) {
            return;
        }
        // SAFETY: as in `new`: `now` keeps the world alive while `town` holds it.
        let w: &'static WorldStructure = unsafe { &*Rc::as_ptr(&world) };
        self.town.set_world(w);
        self.now = world;
    }
}

/// A set of panes: its vertices (in the dark glass slot to start with) and its triangles.
type Panes = (Vec<Vertex>, Vec<u32>);

/// A chunk as planned for a focus: its parts by draw name (None: let go while it was not drawn), its window glass,
/// the focus lot's own and its instances.
struct Planned {
    key: String,
    parts: Option<Vec<(String, Part)>>,
    bytes: usize,
    drawn_at: u64,
    /// The neighbours' houses' wall boxes (x0, z0, x1, z1) and panes (lit while someone is up: `set_up`), and the
    /// buildings drawn closed with theirs.
    homes: Vec<([f64; 4], Panes)>,
    buildings: Vec<(TownBuilding, Vec<Panes>)>,
    batches: Vec<(String, Vec<Inst>)>,
    lot: Option<LotShare>,
}

/// The viewed lot's own share: its parts, and its porches' lamps by the look bits of the wall each goes with.
#[derive(Default)]
struct LotShare {
    parts: Vec<Part>,
    porches: Vec<(u32, Vec<Part>)>,
    /// Its ground in the chunk (its paths, the town's paving on it), in the street's frame: hidden with the rest while
    /// its basement is in view, as the TS's lot ground.
    ground: Vec<(Part, u32)>,
}

/// A pane set: where its vertices are in its group's pane mesh, and whether they are in the lit glass now.
struct PaneSet {
    first: u32,
    vertices: Vec<Vertex>,
    lit: bool,
}

/// A building drawn closed, its sets of panes (their indices in the group's `sets`).
struct Lights {
    building: TownBuilding,
    sets: Vec<usize>,
}

/// A draw group as planned: its chunks' parts merged by draw name, its panes, its models' copies.
struct GroupPlan {
    /// The member chunks' keys: the group is made again when they change.
    key: String,
    /// Its chunks and the keys of their plans (whose parts `upload` merges by draw name), the draw names in order
    /// (what each part is drawn with).
    members: Vec<(i64, String)>,
    names: Vec<String>,
    /// The pane mesh: every set after another (homes, then the buildings' sets).
    pane_indices: Vec<u32>,
    sets: Vec<PaneSet>,
    /// The homes' sets and their wall boxes.
    homes: Vec<(usize, [f64; 4])>,
    lights: Vec<Lights>,
    /// (model key, its copies' matrices, it casts).
    models: Vec<(String, Vec<[f32; 16]>, bool)>,
    centre: [f64; 2],
    bytes: usize,
}

/// A group on the lot's GPU core: its region, meshes and instances.
struct OnGpu {
    region: u32,
    key: String,
    added: Added,
    glows: Vec<u32>,
    pools: Vec<u32>,
    panes: Option<u32>,
    /// Per model its near and far copies' instances (far empty without a far version).
    models: Vec<(Vec<u32>, Vec<u32>)>,
    /// The same copies in the town's region (`Street::town_models`), drawn in their stead in the full town view.
    twins: Vec<(Vec<u32>, Vec<u32>)>,
    /// Per model, whether it is drawn group by group (`Street::regroup`): its far copies far off, else never.
    grouped: Vec<bool>,
    /// Per model, where each copy stands as drawn (`FAR_EYE`).
    at: Vec<Vec<[f32; 3]>>,
    /// The small things' copies (`SMALL_PROP`), near and far, and their twins: hidden from the full town view.
    small: Vec<u32>,
    small_twins: Vec<u32>,
    far_now: bool,
    shown: bool,
    /// Its cut meshes, whole or square by square (`Street::join`).
    cut: Cut,
    /// Its opaque meshes as the town's parts take them.
    kept: Vec<Kept>,
}

/// Meshes drawn whole or a square at a time (`cut`): the instances of each, the squares' spheres as drawn, and which
/// is shown now. Out of whole, a column of a mesh's squares (the same x, one run of its indices) is drawn as one where
/// every square of it is in view: the same triangles in the same order, a draw where there were up to four.
#[derive(Default)]
struct Cut {
    wholes: Vec<u32>,
    squares: Vec<u32>,
    spheres: Vec<[f32; 4]>,
    joined: bool,
    /// Each column's instance and its squares (a range of `squares`), and which are drawn now.
    columns: Vec<(u32, std::ops::Range<usize>)>,
    col_on: Vec<bool>,
}

/// Whether sphere `s` is in the view with `planes` (None: none drawn yet), or less than `slack` out of it.
fn in_view(planes: Option<&[[f32; 4]; 6]>, slack: f32, s: &[f32; 4]) -> bool {
    let at = |p: &[f32; 4]| p[0] * s[0] + p[1] * s[1] + p[2] * s[2] + p[3] + s[3];
    planes.is_some_and(|planes| planes.iter().all(|p| at(p) >= -slack))
}

impl Cut {
    /// Whether to draw whole in the view with `planes` (None: none drawn yet): `share` of the squares (1: every one)
    /// are in it, counting, once whole, those less than `JOIN_SLACK` out of it too.
    fn whole(&self, planes: Option<&[[f32; 4]; 6]>, share: f32) -> bool {
        let slack = if self.joined { JOIN_SLACK } else { 0.0 };
        let seen = self
            .spheres
            .iter()
            .filter(|s| in_view(planes, slack, s))
            .count();
        seen > 0 && seen as f32 >= self.spheres.len() as f32 * share
    }

    /// Whole, or column by column and square by square, for the view with `planes`. Whether that changed.
    fn choose(&mut self, planes: Option<&[[f32; 4]; 6]>, share: f32) -> bool {
        let joined = self.whole(planes, share);
        let cols: Vec<bool> = if joined {
            self.col_on.clone()
        } else {
            (self.columns.iter().zip(&self.col_on))
                .map(|((_, r), on)| {
                    let slack = if *on { JOIN_SLACK } else { 0.0 };
                    self.spheres[r.clone()]
                        .iter()
                        .all(|s| in_view(planes, slack, s))
                })
                .collect()
        };
        let changed = joined != self.joined || cols != self.col_on;
        (self.joined, self.col_on) = (joined, cols);
        changed
    }

    /// The instances hidden and those shown as chosen, and each square's `flags::IN_RUN` (its column drawn for the
    /// cameras: the square, shown, only casts, and the column casts nothing).
    fn split(&self) -> (Vec<u32>, Vec<u32>, Vec<(u32, bool)>) {
        let mut runs: Vec<(u32, bool)> = self.squares.iter().map(|id| (*id, false)).collect();
        if self.joined {
            let cols = self.columns.iter().map(|c| c.0);
            let hidden = self.squares.iter().copied().chain(cols).collect();
            return (hidden, self.wholes.clone(), runs);
        }
        let (mut hidden, mut shown) = (self.wholes.clone(), self.squares.clone());
        for ((id, r), on) in self.columns.iter().zip(&self.col_on) {
            if *on {
                shown.push(*id);
                runs[r.clone()].iter_mut().for_each(|s| s.1 = true);
            } else {
                hidden.push(*id);
            }
        }
        (hidden, shown, runs)
    }

    /// As chosen (the same triangles: `Lot::side_swap`).
    fn set(&self, lot: &mut Lot) {
        let (hidden, shown, runs) = self.split();
        lot.side_swap(&hidden, &shown);
        lot.side_flags(runs, flags::IN_RUN);
    }

    fn all(&self) -> impl Iterator<Item = &u32> {
        self.wholes
            .iter()
            .chain(&self.squares)
            .chain(self.columns.iter().map(|c| &c.0))
    }
}

/// The far LOD's mesh of a group (the houses of its chunks not streamed in).
struct FarGroup {
    key: String,
    region: u32,
    added: Added,
    centre: [f64; 2],
    shown: bool,
}

/// The viewed lot's share on the GPU: its region, what was added, its glows and pools, its porches' lamps.
struct LotOnGpu {
    region: u32,
    added: Added,
    /// The other lots' gates, in a region the whole town's size: what was added, and their mesh whole or square by
    /// square.
    gates: Option<(u32, Added, Cut)>,
    glows: Vec<u32>,
    pools: Vec<u32>,
    porches: Vec<(u32, Vec<u32>)>,
    /// The gates' leaves, the lot's own and the other lots', that swing (`swing_gates`).
    swings: Vec<Swing>,
}

/// A gate's leaf that swings open for someone going through it (`swingGate`): its plan, the side mesh it is in and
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
    /// `step` with nobody (`swingDoors`); their hands out to it into `hand` (per resident row). Whether it moved,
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
    /// The focus lot's pad (m; None on flat land): the street is drawn that much lower, the lot at 0 (today's
    /// lowered world). shortcut: R-19's frame draws the world at its game height and lifts the lot by the datum
    /// (`world::datum`), which the lot does not do yet (no land, R-13); once it does, `lifted` goes.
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
    /// Who is up in the neighbours' houses (`set_up`), by house (its box's corner: a group planned again keeps them,
    /// as `gatherHomes`' `wasUp`); a house not in it is up.
    up: HashMap<(u64, u64), bool>,
    cut: (u32, bool),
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
    /// The town view draws the far lots' houses (`set_town_view`, R-18): the far LOD is hidden meanwhile.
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
/// The window glass a pane is in: lit (today's `material.window`, glowing at night) and dark (its `dark` variant).
const LIT_GLASS: &str = "|windowLit";
const DARK_GLASS: &str = "|windowDark";

const IDENTITY: [f32; 16] = [
    1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
];

fn snorm(v: f64) -> i16 {
    (v.clamp(-1.0, 1.0) * 32767.0).round() as i16
}

/// `geo`'s vertices in slot `slot`: its vertex colours (or white with `colors` off), their alpha times `alpha`.
pub fn vertices(geo: &Geo, slot: u16, colors: bool, alpha: f64) -> Vec<Vertex> {
    let (p, n, t, c) = (geo.pos(), geo.nor(), geo.uv(), geo.col());
    (0..geo.vertex_count())
        .map(|i| Vertex {
            position: [p[i * 3] as f32, p[i * 3 + 1] as f32, p[i * 3 + 2] as f32],
            normal: [snorm(n[i * 3]), snorm(n[i * 3 + 1]), snorm(n[i * 3 + 2])],
            slot,
            colour: if colors {
                [
                    c[i * 4],
                    c[i * 4 + 1],
                    c[i * 4 + 2],
                    (f64::from(c[i * 4 + 3]) * alpha).round().clamp(0.0, 255.0) as u8,
                ]
            } else {
                [255; 4]
            },
            uv: [t[i * 2] as f32, t[i * 2 + 1] as f32],
        })
        .collect()
}

/// A part of `geo` drawn by `kind` (with its wall-cut stream for the house kinds); None when empty.
fn part_of(geo: &Geo, kind: Kind, slot: u16, colors: bool, alpha: f64) -> Option<Part> {
    if geo.empty() {
        return None;
    }
    let vertices = vertices(geo, slot, colors, alpha);
    let mut indices = geo.idx().to_vec();
    crate::lot::wound(&vertices, &mut indices);
    let house = matches!(kind, Kind::House | Kind::HouseGlass | Kind::HouseContact);
    let cuts = if house {
        geo.cut()
            .chunks(4)
            .map(|k| [k[0], k[1], k[2], k[3]])
            .collect()
    } else {
        Vec::new()
    };
    Some(Part {
        kind,
        cuts,
        vertices,
        indices,
    })
}

fn part_bytes(p: &Part) -> usize {
    p.vertices.len() * size_of::<Vertex>() + p.indices.len() * 4 + p.cuts.len() * 4
}

/// Parts of one draw name, one after another as one (None: none).
fn merge(parts: &[&Part]) -> Option<Part> {
    let first = parts.first()?;
    let mut out = Part {
        kind: first.kind,
        vertices: Vec::with_capacity(parts.iter().map(|p| p.vertices.len()).sum()),
        indices: Vec::with_capacity(parts.iter().map(|p| p.indices.len()).sum()),
        cuts: Vec::new(),
    };
    let cut = parts.iter().any(|p| !p.cuts.is_empty());
    for p in parts {
        let base = out.vertices.len() as u32;
        out.vertices.extend_from_slice(&p.vertices);
        out.indices.extend(p.indices.iter().map(|i| base + i));
        if cut {
            if p.cuts.is_empty() {
                out.cuts
                    .extend(std::iter::repeat_n([0; 4], p.vertices.len()));
            } else {
                out.cuts.extend_from_slice(&p.cuts);
            }
        }
    }
    Some(out)
}

/// `part`'s triangles put in the order of the `CULL_CELL` squares they stand in (a triangle goes where its first
/// corner stands), and each square's run of its indices: none when it is small or all in one square. The cull takes
/// an instance by its mesh's sphere: a group's sidewalks, fences and props as one mesh were drawn whole from anywhere
/// near (P2-PARITY: 0.5 ms of the play view's frame), so a run is a mesh too (`Lot::side_runs`), drawn in the whole
/// one's place from near.
fn cut(part: &mut Part) -> Vec<(i32, std::ops::Range<u32>)> {
    if part.vertices.len() < SPLIT_FROM {
        return Vec::new();
    }
    let cell = |v: &Vertex| {
        let at = |c: f32| (c / CULL_CELL).floor() as i32;
        (at(v.position[0]), at(v.position[2]))
    };
    let mut cells: std::collections::BTreeMap<(i32, i32), Vec<u32>> =
        std::collections::BTreeMap::new();
    for t in part.indices.as_chunks::<3>().0 {
        cells
            .entry(cell(&part.vertices[t[0] as usize]))
            .or_default()
            .extend(t);
    }
    if cells.len() < 2 {
        return Vec::new();
    }
    part.indices.clear();
    cells
        .into_iter()
        .map(|((x, _), list)| {
            let first = part.indices.len() as u32;
            part.indices.extend(list);
            (x, first..part.indices.len() as u32)
        })
        .collect()
}

/// The instance flags a draw name asks for.
fn name_flags(name: &str) -> u32 {
    let mut f = flags::NO_LAMPS;
    if !name.contains("|shadow") {
        f |= flags::SHOWN;
    }
    if name.contains("|cast") {
        f |= flags::CASTS_SUN;
    }
    if name.starts_with("ground|") {
        // (The ground layers as the lot's own: in its lamps' light.)
        f &= !flags::NO_LAMPS;
    }
    if name.ends_with("|menus") {
        f |= flags::MENUS;
    } else if name.ends_with("|game") {
        f |= flags::GAME;
    }
    f
}

/// An sRGB colour (0..1 a channel, clamped) as an instance's RGBA8.
fn rgba8([r, g, b]: [f64; 3]) -> u32 {
    let byte = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
    byte(r) | (byte(g) << 8) | (byte(b) << 16) | (255 << 24)
}

/// What `add_parts` put up: all of it, its glows' and pools' instances, and the cut meshes' (`Cut`).
#[derive(Default)]
struct Up {
    added: Added,
    glows: Vec<u32>,
    pools: Vec<u32>,
    cut: Cut,
    kept: Vec<Kept>,
}

/// A group's opaque mesh as the town's parts take it (`Street::town_parts`): its kind and flags, the mesh and its
/// instances (whole, columns and squares).
struct Kept {
    kind: Kind,
    flags: u32,
    mesh: u32,
    instances: Vec<u32>,
}

/// The kept meshes' indices on their way back from the GPU, for the town's parts (no copy kept on the CPU): one
/// buffer, each mesh's indices one after another as (kind, flags, base vertex, count, sphere); the instances they
/// stand in for.
struct Fetch {
    buffer: crate::device::wgpu::Buffer,
    ready: std::sync::Arc<std::sync::atomic::AtomicBool>,
    runs: Vec<(Kind, u32, u32, u32, [f32; 4])>,
    covered: Vec<u32>,
}

/// The town's parts on the side core (`Street::town_parts`): a mesh a kind and set of flags over every shown group's
/// opaque meshes' indices (each moved by its mesh's base vertex), their instances (casting nothing), and the groups'
/// instances they stand in for: while they are drawn those only cast (`flags::IN_TOWN`), so the sun's map stands.
struct TownParts {
    added: Added,
    covered: Vec<u32>,
    drawn: bool,
}

/// `parts` added to `region` one by one, each with its flags; with `squares` a big one also square by square (`cut`;
/// the caller shows one or the other: `Cut::set`). None when the buffers are full.
fn add_parts(
    lot: &mut Lot,
    gpu: &Gpu,
    region: u32,
    parts: Vec<(Part, u32)>,
    squares: bool,
    hidden: bool,
    m: &[f32; 16],
) -> Option<Up> {
    let mut up = Up::default();
    for (mut part, mut f) in parts {
        if hidden {
            f |= flags::HIDDEN;
        }
        // (The pools are hidden by the hour: never cut.)
        let runs = if squares && part.kind != Kind::Pool {
            cut(&mut part)
        } else {
            Vec::new()
        };
        let Some(a) = lot.side_add(gpu, region, std::slice::from_ref(&part), m, f) else {
            lot.side_remove(region, up.added);
            return None;
        };
        let mut instances = a.instances.clone();
        up.added.meshes.extend(&a.meshes);
        if let (Some(&whole), false) = (a.instances.first(), runs.is_empty()) {
            let ranges: Vec<_> = runs.iter().map(|r| r.1.clone()).collect();
            let r = lot.side_runs(gpu, region, whole, &part, &ranges);
            // The columns: runs of squares of the same x, one after another in the indices.
            let first = up.cut.squares.len();
            let mut columns = Vec::new();
            let mut at = first;
            for col in runs.chunk_by(|a, b| a.0 == b.0) {
                if col.len() > 1 {
                    columns.push((col[0].1.start..col[col.len() - 1].1.end, at..at + col.len()));
                }
                at += col.len();
            }
            let ranges: Vec<_> = columns.iter().map(|c| c.0.clone()).collect();
            let c = lot.side_runs(gpu, region, whole, &part, &ranges);
            let side = lot.side(gpu);
            for (id, (_, squares)) in c.instances.iter().zip(columns) {
                // (A column casts nothing: its squares do, the sun's map as it was.)
                side.instances.set_flag(*id, flags::CASTS_SUN, false);
                up.cut.columns.push((*id, squares));
                up.cut.col_on.push(false);
            }
            instances.extend(&c.instances);
            up.added.meshes.extend(c.meshes);
            up.cut.wholes.extend(&a.instances);
            up.cut.squares.extend(&r.instances);
            // (The squares' spheres as drawn: `m` only moves them.)
            let side = lot.side(gpu);
            up.cut.spheres.extend(r.meshes.iter().map(|id| {
                let [x, y, z, radius] = side.meshes.row(*id).sphere;
                [x + m[12], y + m[13], z + m[14], radius]
            }));
            instances.extend(&r.instances);
            up.added.meshes.extend(r.meshes);
        }
        match part.kind {
            Kind::Glow => up.glows.extend(&instances),
            Kind::Pool => up.pools.extend(&instances),
            // (Drawn in order, unlit or tinted by the hour: kept group by group.)
            k if k.blended() => {}
            kind if squares => up.kept.push(Kept {
                kind,
                flags: f & !flags::HIDDEN,
                mesh: a.meshes[0],
                instances: instances.clone(),
            }),
            _ => {}
        }
        up.added.instances.extend(instances);
    }
    Some(up)
}

/// Sets of panes one after another as one mesh: each set's place in it, and the mesh's triangles.
fn pane_mesh<'p>(list: impl Iterator<Item = &'p Panes>) -> (Vec<PaneSet>, Vec<u32>) {
    let (mut sets, mut indices) = (Vec::new(), Vec::new());
    let mut first = 0u32;
    for (v, i) in list {
        indices.extend(i.iter().map(|x| first + x));
        sets.push(PaneSet {
            first,
            vertices: v.clone(),
            lit: false,
        });
        first += v.len() as u32;
    }
    (sets, indices)
}

/// A neighbours' house by its wall box's corner (`set_up`).
fn house_key(b: &[f64; 4]) -> (u64, u64) {
    (b[0].to_bits(), b[1].to_bits())
}

/// A set of panes as the street draws it: in the glass's one colour (`pc/street.ts` `paneData`), slot `slot`.
fn panes_of(g: &Geo, slot: u16) -> Panes {
    let v = vertices(g, slot, false, 1.0);
    let mut i = g.idx().to_vec();
    crate::lot::wound(&v, &mut i);
    (v, i)
}

/// A drawn chunk's parts (kept while it is drawn: `evict` lets go only of the others).
fn parts_of(p: &Planned) -> &[(String, Part)] {
    p.parts.as_deref().expect("a drawn chunk keeps its parts")
}

impl Street {
    pub fn new(options: Options) -> Street {
        Street {
            options,
            layout: None,
            focus: NO_FOCUS,
            pad: None,
            wanted: None,
            planned: HashMap::new(),
            drawn: HashMap::new(),
            clock: 0,
            todo: Vec::new(),
            surfaces: Vec::new(),
            slot_keys: HashMap::new(),
            groups: HashMap::new(),
            dirty: HashSet::new(),
            on: HashMap::new(),
            far: HashMap::new(),
            lot_share: None,
            town_models: None,
            town_parts: None,
            fetch: None,
            town_dirty: false,
            model_parts: HashMap::new(),
            model_triangles: HashMap::new(),
            grouped: HashSet::new(),
            model_meshes: HashMap::new(),
            share_key: None,
            swap: Vec::new(),
            spare_regions: Vec::new(),
            near_movers: HashSet::new(),
            lamps: -1.0,
            lights_key: i64::MIN,
            windows_due: false,
            windows_drawn: f64::NEG_INFINITY,
            up: HashMap::new(),
            cut: (0, false),
            lot_hidden: false,
            framed: None,
            eye: None,
            join_view: None,
            stats: Stats::default(),
            now: || 0.0,
            far_for: None,
            town_view: false,
            small_hidden: false,
            town_houses: None,
        }
    }

    /// The thread's clock (ms) the stats' times are taken with.
    pub fn set_clock(&mut self, clock: fn() -> f64) {
        self.now = clock;
    }

    pub fn options(&self) -> Options {
        self.options
    }

    /// The town for `world` with lot `focus` in view (`NO_FOCUS`: none): laid out again only when its layout key
    /// changed (with `source()`), else it takes the world. The chunks are looked at again by `plan`.
    pub fn set_world(
        &mut self,
        world: Rc<WorldStructure>,
        focus: f64,
        source: impl FnOnce() -> Source,
    ) {
        self.set_world_keeping(world, focus, source, false, None);
    }

    /// `set_world`; with `keep`, another layout of the same land (New game's stage's edited town, U-07H) keeps the
    /// chunks planned and drawn: their keys are their contents', so only the chunks the edit changed are planned and
    /// uploaded again. `surface`: the landscape's, solved for this town already, to stand on if laid out again.
    pub fn set_world_keeping(
        &mut self,
        world: Rc<WorldStructure>,
        focus: f64,
        source: impl FnOnce() -> Source,
        keep: bool,
        surface: Option<client_worldgen::built_surface::BuiltSurface<'static>>,
    ) {
        let key = TownStreet::layout_key(&world, Mode::Game);
        match &mut self.layout {
            Some(l) if l.key == key => l.set_world(world),
            _ => {
                // (Another layout: every plan was of the old one, unless kept.)
                if !keep {
                    self.planned.clear();
                    self.drawn.clear();
                    self.dirty.extend(self.groups.keys().copied());
                }
                let previous = if keep { self.layout.take() } else { None };
                self.layout = Some(Layout::new(world, source(), previous, surface));
            }
        }
        self.focus = focus;
        // (Another town kept in place: the focus lot's share made again, the town's gates with it, `lot_share`.)
        if keep {
            self.share_key = None;
        }
        // (The focus lot's pad on the land the town follows: `BuiltSurface::pad_y`, today's datum.)
        let world = &self.layout.as_ref().expect("laid out").now;
        let index = world.plots.iter().position(|p| p.id == focus);
        let l = self.layout.as_mut().expect("laid out");
        self.pad = index.and_then(|i| Some(l.town.surface_mut()?.pad_y(i)));
        self.queue();
    }

    /// The land under the town moved (the game's land shaped, `landUnderTown`): the street stands on `surface` from now
    /// on, the landscape's (one surface for the land and what stands on it), and plans again the chunks whose heights
    /// moved. False when it is not the street's (another town's roads, or a town on flat land). The pad the street is
    /// drawn lower by stays the build's, as the ground's datum does.
    pub fn land_moved(
        &mut self,
        surface: client_worldgen::built_surface::BuiltSurface<'static>,
    ) -> bool {
        let moved = self
            .layout
            .as_mut()
            .is_some_and(|l| l.town.land_moved(Some(surface)));
        if moved {
            self.queue();
        }
        moved
    }

    /// The focus lot's pad taken again from the street's surface (the land moved under it: `landUnderTown`'s
    /// `applyDatum`): what the street draws now moved by the change, all but the lot's own share (planned at its own
    /// 0). The pad before and now when it changed.
    pub fn pad_again(&mut self, lot: &mut Lot) -> Option<(f64, f64)> {
        let l = self.layout.as_mut()?;
        let index = l.now.plots.iter().position(|p| p.id == self.focus)?;
        let now = l.town.surface_mut()?.pad_y(index);
        let was = self.pad.unwrap_or(0.0);
        if Some(now) == self.pad {
            return None;
        }
        self.pad = Some(now);
        let dy = (was - now) as f32;
        let mut ids: HashSet<u32> = HashSet::new();
        for on in self
            .on
            .values_mut()
            .chain(self.swap.iter_mut().map(|(_, on)| on))
        {
            ids.extend(&on.added.instances);
            ids.extend(
                on.models
                    .iter()
                    .chain(&on.twins)
                    .flat_map(|(n, f)| n.iter().chain(f)),
            );
            ids.extend(on.glows.iter().chain(&on.pools));
            ids.extend(on.cut.all());
            for at in on.at.iter_mut().flatten() {
                at[1] += dy;
            }
            for s in &mut on.cut.spheres {
                s[1] += dy;
            }
        }
        for far in self.far.values() {
            ids.extend(&far.added.instances);
        }
        if let Some(t) = &self.town_parts {
            ids.extend(&t.added.instances);
        }
        if let Some((_, added, cut)) = self.lot_share.as_mut().and_then(|s| s.gates.as_mut()) {
            ids.extend(&added.instances);
            ids.extend(cut.all());
            for s in &mut cut.spheres {
                s[1] += dy;
            }
        }
        let ids: Vec<u32> = ids.into_iter().collect();
        lot.lift(true, &ids, dy);
        Some((was, now))
    }

    /// Whether the street stands on `surface` (`standsOn`: solved the same, its copy being the street's own).
    pub fn stands_on(&self, surface: &client_worldgen::built_surface::BuiltSurface) -> bool {
        self.layout
            .as_ref()
            .and_then(|l| l.town.surface())
            .is_some_and(|s| s.solved_same(surface))
    }

    /// The height (m) the street stands at at (`x`, `z`), on its surface (None: flat land, or not laid out).
    pub fn level_at(&self, x: f64, z: f64) -> Option<f64> {
        self.layout.as_ref()?.town.level_at(x, z)
    }

    /// How many bridge decks the street draws (`bridgeCount`).
    pub fn bridge_count(&self) -> usize {
        self.layout.as_ref().map_or(0, |l| l.town.bridge_count())
    }

    /// The focus lot's pad (m) on the land the town follows (None: flat, or no focus): the datum the street is drawn
    /// lower by, so the lot stands at 0.
    pub fn pad(&self) -> Option<f64> {
        self.pad
    }

    /// The street's frame: the world that much lower (`pad`).
    fn lifted(&self) -> [f32; 16] {
        let mut m = IDENTITY;
        m[13] = -self.pad.unwrap_or(0.0) as f32;
        m
    }

    /// Draws only these chunks (None: all of the town's) from the next `plan` on. True when that changed them.
    pub fn set_chunks(&mut self, ids: Option<&[f64]>) -> bool {
        let ids: Option<HashSet<i64>> = ids.map(|l| l.iter().map(|&i| i as i64).collect());
        if ids == self.wanted {
            return false;
        }
        self.wanted = ids;
        self.queue();
        true
    }

    /// Whether the chunks are streamed (some are not drawn in full).
    pub fn streamed(&self) -> bool {
        self.wanted.is_some()
    }

    /// Every chunk to draw to be looked at again; those no longer drawn go.
    fn queue(&mut self) {
        let Some(l) = &mut self.layout else {
            return;
        };
        let mut all: Vec<i64> = l.town.chunk_ids().into_iter().map(|i| i as i64).collect();
        all.sort_unstable();
        let wanted = &self.wanted;
        let gone: Vec<i64> = self
            .drawn
            .keys()
            .copied()
            .filter(|id| {
                wanted.as_ref().is_some_and(|w| !w.contains(id)) || all.binary_search(id).is_err()
            })
            .collect();
        for id in gone {
            self.drawn.remove(&id);
            self.dirty.insert(group_of(id as f64) as i64);
        }
        self.todo = all
            .into_iter()
            .rev()
            .filter(|id| wanted.as_ref().is_none_or(|w| w.contains(id)))
            .collect();
    }

    /// Plans the chunks waiting for it, then makes their groups' parts, while `more()` says the slice lasts
    /// (`material`: a manifest material by key; `clock`: ms, for the stats). True when work is left: call again
    /// after a turn.
    pub fn plan(
        &mut self,
        material: &dyn Fn(&str) -> Option<MaterialEntry>,
        clock: &dyn Fn() -> f64,
        more: &mut dyn FnMut() -> bool,
    ) -> bool {
        let Some(layout) = &mut self.layout else {
            return false;
        };
        let focus = self.focus;
        while let Some(&id) = self.todo.last() {
            let key = layout.town.chunk_key(id as f64, focus);
            if self.drawn.get(&id) != Some(&key) {
                let kept = self.planned.entry(id).or_default();
                let at = kept.iter().position(|p| p.key == key);
                if at.is_none_or(|i| kept[i].parts.is_none()) {
                    let t0 = clock();
                    let plan = layout.town.chunk(id as f64, focus);
                    let made = Self::planned_of(
                        &mut self.surfaces,
                        &mut self.slot_keys,
                        self.options,
                        material,
                        plan,
                        &key,
                    );
                    self.stats.planned += 1;
                    self.stats.plan_ms = self.stats.plan_ms.max(clock() - t0);
                    match at {
                        Some(i) => kept[i] = made,
                        None => kept.insert(0, made),
                    }
                }
                let i = kept
                    .iter()
                    .position(|p| p.key == key)
                    .expect("planned above");
                let p = kept.remove(i);
                kept.insert(0, p);
                kept.truncate(PLANS_KEPT);
                self.drawn.insert(id, key);
                self.dirty.insert(group_of(id as f64) as i64);
            }
            self.clock += 1;
            if let Some(p) = self.planned.get_mut(&id).and_then(|k| k.first_mut()) {
                p.drawn_at = self.clock;
            }
            self.todo.pop();
            if !more() {
                return true;
            }
        }
        // (The plots' and fences' planned parts are kept for the chunks drawn.)
        layout.town.keep_units(self.wanted.as_ref(), focus);
        let mut dirty: Vec<i64> = self.dirty.iter().copied().collect();
        dirty.sort_unstable();
        for g in dirty {
            self.dirty.remove(&g);
            match self.group_plan(g) {
                Some(plan) => self.groups.insert(g, plan),
                None => self.groups.remove(&g),
            };
            if !self.dirty.is_empty() && !more() {
                return true;
            }
        }
        self.evict();
        false
    }

    /// Lets go of the parts of the plans not drawn past `DATA_KEPT`, least recently drawn first.
    fn evict(&mut self) {
        let mut spare: Vec<(u64, i64, usize, usize)> = Vec::new();
        for (id, list) in &self.planned {
            let drawn = self.drawn.get(id);
            for (i, p) in list.iter().enumerate() {
                if p.parts.is_some() && drawn != Some(&p.key) {
                    spare.push((p.drawn_at, *id, i, p.bytes));
                }
            }
        }
        let mut total: usize = spare.iter().map(|s| s.3).sum();
        if total <= DATA_KEPT {
            return;
        }
        spare.sort_unstable();
        for (_, id, i, bytes) in spare {
            if total <= DATA_KEPT {
                break;
            }
            total -= bytes;
            let p = &mut self.planned.get_mut(&id).expect("listed")[i];
            p.parts = None;
            p.bytes = 0;
        }
    }

    /// The street's slot for surface `key` (made with `make` the first time; equal surfaces share a slot).
    fn slot(
        surfaces: &mut Vec<Surface>,
        keys: &mut HashMap<String, u16>,
        key: &str,
        make: impl FnOnce() -> Surface,
    ) -> u16 {
        if let Some(&s) = keys.get(key) {
            return s;
        }
        let s = make();
        let at = surfaces.iter().position(|x| *x == s).unwrap_or_else(|| {
            surfaces.push(s);
            surfaces.len() - 1
        }) as u16;
        keys.insert(key.to_string(), at);
        at
    }

    /// A chunk's plan as kept: its parts in the street's slots (`pc/street.ts` `draws`: how each mesh is drawn).
    fn planned_of(
        surfaces: &mut Vec<Surface>,
        keys: &mut HashMap<String, u16>,
        options: Options,
        material: &dyn Fn(&str) -> Option<MaterialEntry>,
        plan: ChunkPlan,
        key: &str,
    ) -> Planned {
        let layers = options.layers;
        let of = |e: Option<&MaterialEntry>| {
            e.map_or(Surface::plain(1.0, 0.0), |e| Surface::of(e, layers))
        };
        // (The slots made of no manifest entry first: the plain finish, unlit, the window glass lit and dark.)
        let plain = Self::slot(surfaces, keys, PLAIN, || {
            let mut s = Surface::plain(1.0, 0.0);
            s.flags = mat::PLAIN | mat::FINISH_IN_ALPHA;
            s
        });
        let unlit = Self::slot(surfaces, keys, UNLIT, || Surface::plain(1.0, 0.0));
        let glass = material(materials::GLASS);
        let dark = Self::slot(surfaces, keys, DARK_GLASS, || of(glass.as_ref()));
        Self::slot(surfaces, keys, LIT_GLASS, || {
            let mut s = of(glass.as_ref());
            s.flags |= mat::EMISSIVE;
            s
        });
        let mut slot_of = |key: &str| -> (u16, f64) {
            let entry = material(key);
            let alpha = entry.as_ref().and_then(|e| e.alpha).unwrap_or(1.0);
            (
                Self::slot(surfaces, keys, key, || of(entry.as_ref())),
                alpha,
            )
        };
        // A house part as the viewed house's are drawn, roofs too (a neighbour's walls are always up).
        let house_part =
            |part: &HousePart, slot_of: &mut dyn FnMut(&str) -> (u16, f64)| -> Option<Part> {
                let (slot, alpha, kind) = match &part.surface {
                    HouseSurface::Surface { key, .. } => {
                        let (s, a) = slot_of(key);
                        (s, a, Kind::Opaque)
                    }
                    HouseSurface::Glass { .. } => {
                        let (s, a) = slot_of(materials::CLEAR_GLASS);
                        (s, a, Kind::Glass)
                    }
                    HouseSurface::ContactShadow => (unlit, 1.0, Kind::Contact),
                    HouseSurface::NeighbourGlass { .. } => (dark, 1.0, Kind::Opaque),
                };
                let kind = match (part.cut, kind) {
                    (true, Kind::Glass) => Kind::HouseGlass,
                    (true, Kind::Contact) => Kind::HouseContact,
                    (true, _) => Kind::House,
                    (false, k) => k,
                };
                part_of(&part.geo, kind, slot, true, alpha)
            };
        let cast = if options.shadows { "|cast" } else { "" };
        let mut parts: Vec<(String, Part)> = Vec::new();
        for p in &plan.silhouettes.parts {
            let name = format!(
                "{}{}{}",
                p.name,
                if p.shadow_only { "|shadow" } else { "" },
                if p.cast { cast } else { "" }
            );
            if let Some(part) = house_part(p, &mut slot_of) {
                parts.push((name, part));
            }
        }
        let walk = slot_of("material.sidewalk").0;
        let own = [
            (
                WALK.to_string(),
                part_of(&plan.walk, Kind::Opaque, walk, true, 1.0),
            ),
            (
                format!("{PROPS}{cast}"),
                part_of(&plan.props, Kind::Opaque, plain, true, 1.0),
            ),
            (
                LAMPS.into(),
                part_of(&plan.glow, Kind::Glow, unlit, false, 1.0),
            ),
            (
                POOLS.into(),
                part_of(&plan.pools, Kind::Pool, unlit, false, 1.0),
            ),
            (
                SHADOWS.into(),
                part_of(&plan.shadows, Kind::Contact, unlit, true, 1.0),
            ),
        ];
        parts.extend(own.into_iter().filter_map(|(n, p)| Some((n, p?))));
        // The ground layers as the lot draws its own; road paint in the plain finish over the road.
        let mut ground_part = |g: &client_scene::street::GroundLayer| {
            let (kind, slot) = if g.paint {
                (Kind::Decal, plain)
            } else {
                (Kind::Opaque, slot_of(&g.material).0)
            };
            part_of(&g.geo, kind, slot, g.paint || g.toned, 1.0)
        };
        // (A layer the menus' town lays flat is drawn on the land out of it only; its flat twin in it only.)
        let flat: std::collections::HashSet<&str> = (plan.menus_ground.iter())
            .chain(&plan.menus_lot_ground)
            .map(|g| g.name.as_str())
            .collect();
        let mode = |g: &client_scene::street::GroundLayer| {
            if flat.contains(g.name.as_str()) {
                "|game"
            } else {
                ""
            }
        };
        for g in &plan.ground {
            if let Some(p) = ground_part(g) {
                parts.push((format!("ground|{}|{}{}", g.name, g.material, mode(g)), p));
            }
        }
        for g in &plan.menus_ground {
            if let Some(p) = ground_part(g) {
                parts.push((format!("ground|{}|{}|menus", g.name, g.material), p));
            }
        }
        // (The viewed lot's own goes with its share, as the TS's lot draws its paths and the town's paving on it.)
        let lot_flags = |suffix: &str| name_flags(&format!("ground|{suffix}"));
        let mut lot_ground: Vec<(Part, u32)> = Vec::new();
        for g in &plan.lot_ground {
            if let Some(p) = ground_part(g) {
                lot_ground.push((p, lot_flags(mode(g))));
            }
        }
        for g in &plan.menus_lot_ground {
            if let Some(p) = ground_part(g) {
                lot_ground.push((p, lot_flags("|menus")));
            }
        }
        let panes = |g: &Geo| panes_of(g, dark);
        let homes = plan
            .silhouettes
            .homes
            .iter()
            .map(|(s, g)| ([s.x0, s.z0, s.x1, s.z1], panes(g)))
            .collect();
        let buildings = plan
            .buildings
            .iter()
            .map(|(t, sets)| (t.clone(), sets.iter().map(panes).collect()))
            .collect();
        let mut lot = plan.lot.map(|lot| {
            let mut parts: Vec<Part> = lot
                .silhouettes
                .parts
                .iter()
                .filter_map(|p| house_part(p, &mut slot_of))
                .collect();
            parts.extend(part_of(&lot.props, Kind::Opaque, plain, true, 1.0));
            parts.extend(part_of(&lot.glow, Kind::Glow, unlit, false, 1.0));
            parts.extend(part_of(&lot.pools, Kind::Pool, unlit, false, 1.0));
            let porches = lot
                .porches
                .iter()
                .map(|p| {
                    let mut l = Vec::new();
                    l.extend(part_of(&p.props, Kind::Opaque, plain, true, 1.0));
                    l.extend(part_of(&p.glow, Kind::Glow, unlit, false, 1.0));
                    l.extend(part_of(&p.pools, Kind::Pool, unlit, false, 1.0));
                    (p.look, l)
                })
                .collect();
            LotShare {
                parts,
                porches,
                ground: Vec::new(),
            }
        });
        if !lot_ground.is_empty() {
            lot.get_or_insert_default().ground = lot_ground;
        }
        let bytes = parts.iter().map(|(_, p)| part_bytes(p)).sum();
        Planned {
            key: key.to_string(),
            parts: Some(parts),
            bytes,
            drawn_at: 0,
            homes,
            buildings,
            batches: plan.batches,
            lot,
        }
    }

    /// Group `g`'s plan from its drawn chunks, or the one it has if they are the same (None: none drawn).
    fn group_plan(&mut self, g: i64) -> Option<GroupPlan> {
        let mut members: Vec<i64> = self
            .drawn
            .keys()
            .copied()
            .filter(|&id| group_of(id as f64) as i64 == g)
            .collect();
        if members.is_empty() {
            return None;
        }
        members.sort_unstable();
        let plans: Vec<&Planned> = members
            .iter()
            .map(|id| {
                let key = &self.drawn[id];
                self.planned[id]
                    .iter()
                    .find(|p| &p.key == key)
                    .expect("a drawn chunk's plan is kept")
            })
            .collect();
        let key = plans
            .iter()
            .map(|p| p.key.as_str())
            .collect::<Vec<_>>()
            .join("|");
        if self.groups.get(&g).is_some_and(|p| p.key == key) {
            return self.groups.remove(&g);
        }
        // The parts by draw name, in the first chunk's order, then what the others add.
        let mut names: Vec<String> = Vec::new();
        for p in &plans {
            for (n, _) in parts_of(p) {
                if !names.contains(n) {
                    names.push(n.clone());
                }
            }
        }
        let members: Vec<(i64, String)> = members
            .iter()
            .zip(&plans)
            .map(|(id, p)| (*id, p.key.clone()))
            .collect();
        // The panes: the homes', then each building's sets, each a range of one mesh.
        let home_sets: Vec<&([f64; 4], Panes)> = plans.iter().flat_map(|p| &p.homes).collect();
        let building_sets: Vec<&Panes> = plans
            .iter()
            .flat_map(|p| p.buildings.iter().flat_map(|(_, l)| l))
            .collect();
        let (sets, pane_indices) = pane_mesh(
            home_sets
                .iter()
                .map(|(_, p)| p)
                .chain(building_sets.iter().copied()),
        );
        let homes: Vec<(usize, [f64; 4])> = home_sets
            .iter()
            .enumerate()
            .map(|(i, (b, _))| (i, *b))
            .collect();
        let mut next = home_sets.len();
        let mut lights = Vec::new();
        for (t, list) in plans.iter().flat_map(|p| &p.buildings) {
            lights.push(Lights {
                building: t.clone(),
                sets: (next..next + list.len()).collect(),
            });
            next += list.len();
        }
        // The models' copies, by model in the chunks' order.
        let mut models: Vec<(String, Vec<[f32; 16]>, bool)> = Vec::new();
        for p in &plans {
            for (k, list) in &p.batches {
                if list.is_empty() {
                    continue;
                }
                let at = match models.iter().position(|m| &m.0 == k) {
                    Some(i) => i,
                    None => {
                        models.push((
                            k.clone(),
                            Vec::new(),
                            casts_shadow(k) && self.options.shadows,
                        ));
                        models.len() - 1
                    }
                };
                let flat = k == FOLIAGE[HEDGE];
                for it in list {
                    let mut m = [0.0f32; 16];
                    instance_matrix(it, flat, &mut m);
                    models[at].1.push(m);
                }
            }
        }
        let pane_vertices: usize = sets.iter().map(|s| s.vertices.len()).sum();
        let bytes = plans.iter().map(|p| p.bytes).sum::<usize>()
            + pane_vertices * (size_of::<Vertex>() + 4)
            + pane_indices.len() * 4;
        let (cx, cz) = chunk_coords(g as f64);
        Some(GroupPlan {
            key,
            members,
            names,
            pane_indices,
            sets,
            homes,
            lights,
            models,
            centre: [(cx + 0.5) * SUPERCHUNK, (cz + 0.5) * SUPERCHUNK],
            bytes,
        })
    }

    /// Every surface the street draws with (a lot's scene takes them first: `register`).
    pub fn surfaces(&self) -> &[Surface] {
        &self.surfaces
    }

    /// The street's surfaces as `scene`'s first slots (the scene has none yet).
    pub fn register(&self, scene: &mut Scene) {
        assert!(scene.surfaces.is_empty(), "the street's slots come first");
        for (i, s) in self.surfaces.iter().enumerate() {
            let at = scene.surface(s.clone());
            assert_eq!(usize::from(at), i, "the street's slots are all different");
        }
    }

    /// The model keys the planned groups place.
    pub fn models(&self) -> Vec<String> {
        let mut out: Vec<String> = self
            .groups
            .values()
            .flat_map(|g| g.models.iter().map(|m| m.0.clone()))
            .collect();
        // (The viewed lot's hedges: `lot_fences`.)
        out.push(FOLIAGE[HEDGE].to_string());
        out.sort();
        out.dedup();
        out
    }

    /// Every model copy the planned groups place, by key (game space, before the pad's lowering): where the garden
    /// birds may live (`pc/street.ts` `plants`).
    pub fn model_copies(&self) -> impl Iterator<Item = (&str, &[f32; 16])> {
        self.groups
            .values()
            .flat_map(|g| &g.models)
            .flat_map(|(k, copies, _)| copies.iter().map(move |c| (k.as_str(), c)))
    }

    /// Whether model `key`'s parts are in (`set_model`).
    pub fn has_model(&self, key: &str) -> bool {
        self.model_parts.contains_key(key)
    }

    /// Model `key`'s parts (near, and far where the street draws a far version), made in a lot's scene whose first
    /// slots are the street's (`register`); `adopt` takes the slots its finishes added.
    pub fn set_model(&mut self, key: &str, near: Vec<Part>, far: Option<Vec<Part>>) {
        self.model_triangles
            .insert(key.to_string(), crate::lot::mesh_triangles(&near));
        self.model_parts.insert(key.to_string(), (near, far));
    }

    /// Which models are drawn group by group now (`pc/street.ts` `instances`, each time the chunks drawn change: a
    /// model's copies in more than one group, and a mesh of it `SPLIT_TRIANGLES` or more over them all): only those
    /// draw their far version far off, a model of few copies its full one everywhere. The groups up are shown again
    /// where that changed.
    fn regroup(&mut self, lot: &mut Lot) {
        let mut count: HashMap<&str, (usize, usize)> = HashMap::new();
        for m in self.groups.values().flat_map(|g| &g.models) {
            let c = count.entry(&m.0).or_default();
            *c = (c.0 + m.1.len(), c.1 + 1);
        }
        let triangles = &self.model_triangles;
        let grouped: HashSet<String> = count
            .into_iter()
            .filter(|(k, (copies, groups))| {
                *groups > 1
                    && triangles.get(*k).copied().unwrap_or(0) * copies
                        >= crate::plants::SPLIT_TRIANGLES
            })
            .map(|(k, _)| k.to_string())
            .collect();
        if grouped == self.grouped {
            return;
        }
        self.grouped = grouped;
        for (g, on) in &mut self.on {
            let Some(plan) = self
                .groups
                .get(g)
                .filter(|p| p.models.len() == on.models.len())
            else {
                continue;
            };
            let now: Vec<bool> = plan
                .models
                .iter()
                .map(|m| self.grouped.contains(&m.0))
                .collect();
            if now != on.grouped {
                on.grouped = now;
                let shown = on.shown;
                Self::show(lot, on, shown, self.small_hidden, self.eye);
            }
        }
    }

    /// The scene's slots so far are the street's from now on (its models' finishes added after `register`): every
    /// later lot takes them first too.
    pub fn adopt(&mut self, scene: &Scene) {
        if scene.surfaces.len() > self.surfaces.len() {
            self.surfaces = scene.surfaces.clone();
        }
    }

    /// Draws the street into `lot` (made in this frame): its side core as the last lot handed it on (or a new one:
    /// everything goes up again), the groups planned since swapped in, the far LOD, the viewed lot's own.
    pub fn attach(&mut self, lot: &mut Lot, gpu: &Gpu) {
        if !lot.has_side() {
            // (Room for every group planned and as much again: what streams in later and the swaps' old and new
            // groups side by side seldom grow the buffers.)
            let (mut v, mut i, mut n) = (0u64, 0u64, 0u64);
            for g in self.groups.values() {
                for (id, key) in &g.members {
                    let parts = self
                        .planned
                        .get(id)
                        .and_then(|l| l.iter().find(|p| &p.key == key)?.parts.as_ref());
                    for (_, p) in parts.into_iter().flatten() {
                        v += p.vertices.len() as u64;
                        i += p.indices.len() as u64;
                        n += 1;
                    }
                }
                v += g.sets.iter().map(|s| s.vertices.len() as u64).sum::<u64>();
                i += g.pane_indices.len() as u64;
                // (Each copy twice: its group's and its twin in the town's region.)
                n += g.models.iter().map(|m| m.1.len() as u64 * 8).sum::<u64>();
            }
            let room = |x: u64, least: u64| (x * 2).max(least).min(u64::from(u32::MAX / 2)) as u32;
            lot.side_with(gpu, [room(v, 1 << 20), room(i, 3 << 20), room(n, 4096)]);
            self.far_for = None;
            self.on.clear();
            self.far.clear();
            self.lot_share = None;
            self.share_key = None;
            self.swap.clear();
            self.spare_regions.clear();
            self.town_models = None;
            self.town_parts = None;
            self.fetch = None;
            self.model_meshes.clear();
        }
        self.stream(lot, gpu, usize::MAX);
        self.far_lod(lot, gpu);
        self.lot_share(lot, gpu);
        self.gather_up();
        self.lamps = -1.0;
        self.lights_key = i64::MIN;
        self.framed = None;
    }

    fn note_upload(&mut self, bytes: usize) {
        if bytes > 0 {
            self.stats.upload_last = bytes;
            self.stats.upload_most = self.stats.upload_most.max(bytes);
        }
    }

    /// A region of the side core for what stands round `centre`: a spare one, or a new one.
    fn region(&mut self, lot: &mut Lot, gpu: &Gpu, centre: [f64; 2]) -> u32 {
        let sphere = [centre[0] as f32, 0.0, centre[1] as f32, GROUP_REACH];
        let side = lot.side(gpu);
        match self.spare_regions.pop() {
            Some(r) => {
                side.draws.set_sphere(r, sphere);
                r
            }
            None => side.draws.add_region(sphere),
        }
    }

    /// Model `key`'s meshes on the side core (near, far), put up the first time.
    pub fn model_meshes(&mut self, lot: &mut Lot, gpu: &Gpu, key: &str) -> Option<ModelMeshes> {
        if let Some(m) = self.model_meshes.get(key) {
            return Some(m.clone());
        }
        let (near, far) = self.model_parts.get(key)?;
        let side = lot.side(gpu);
        let mut up = |parts: &[Part]| -> Vec<(u32, Kind)> {
            parts
                .iter()
                .filter(|p| !p.indices.is_empty())
                .filter_map(|p| {
                    let mesh = side
                        .meshes
                        .add(gpu, None, &p.vertices, &p.indices, false, true)?;
                    if !p.cuts.is_empty() {
                        side.meshes.set_cuts(gpu, mesh, &p.cuts);
                    }
                    Some((mesh, p.kind))
                })
                .collect()
        };
        let made = (up(near), far.as_deref().map(&mut up).unwrap_or_default());
        self.model_meshes.insert(key.to_string(), made.clone());
        Some(made)
    }

    /// Group `g`'s parts (its chunks' merged by draw name), panes and copies into a region of the side core
    /// (`hidden`: shown by `show`). None when a member's parts went (planned again since: the next `plan` makes the
    /// group again).
    fn upload(&mut self, lot: &mut Lot, gpu: &Gpu, g: i64, hidden: bool) -> Option<(OnGpu, usize)> {
        let plan = self.groups.get(&g)?;
        let mut members = Vec::with_capacity(plan.members.len());
        for (id, key) in &plan.members {
            let p = self.planned.get(id)?.iter().find(|p| &p.key == key)?;
            members.push(p.parts.as_deref()?);
        }
        // One mesh a kind and set of flags, the draw names' parts one after another in their order: a surface is a
        // slot a vertex, so the names need no draw each.
        let mut lists: Vec<((u32, u32), Vec<&Part>)> = Vec::new();
        for n in &plan.names {
            let f = name_flags(n);
            let named = members
                .iter()
                .flat_map(|m| m.iter().filter(|(k, _)| k == n).map(|(_, x)| x));
            for p in named {
                let key = (p.kind as u32, f);
                match lists.iter_mut().find(|l| l.0 == key) {
                    Some(l) => l.1.push(p),
                    None => lists.push((key, vec![p])),
                }
            }
        }
        let parts: Vec<(Part, u32)> = lists
            .iter()
            .filter_map(|((_, f), list)| Some((merge(list)?, *f)))
            .collect();
        let centre = plan.centre;
        let m = self.lifted();
        let lift = m[13];
        let region = self.region(lot, gpu, centre);
        let mut bytes = parts.iter().map(|(p, _)| part_bytes(p)).sum::<usize>();
        let Up {
            mut added,
            glows,
            pools,
            mut cut,
            mut kept,
        } = add_parts(lot, gpu, region, parts, true, hidden, &m)?;
        cut.choose(self.join_view.as_ref(), 1.0);
        let plan = &self.groups[&g];
        let mut on = OnGpu {
            region,
            key: plan.key.clone(),
            added: Added::default(),
            glows,
            pools,
            panes: None,
            models: Vec::new(),
            grouped: Vec::new(),
            at: Vec::new(),
            small: Vec::new(),
            twins: Vec::new(),
            small_twins: Vec::new(),
            far_now: false,
            shown: !hidden,
            cut,
            kept: Vec::new(),
        };
        if !plan.sets.is_empty() {
            let panes = Part {
                kind: Kind::House,
                vertices: plan
                    .sets
                    .iter()
                    .flat_map(|s| s.vertices.iter().copied())
                    .collect(),
                indices: plan.pane_indices.clone(),
                cuts: vec![[0; 4]; plan.sets.iter().map(|s| s.vertices.len()).sum()],
            };
            bytes += part_bytes(&panes);
            let hide = if hidden { flags::HIDDEN } else { 0 };
            if let Some(a) = lot.side_add(
                gpu,
                region,
                &[panes],
                &m,
                hide | flags::SHOWN | flags::NO_LAMPS,
            ) {
                on.panes = a.meshes.first().copied();
                kept.push(Kept {
                    kind: Kind::House,
                    flags: flags::SHOWN | flags::NO_LAMPS,
                    mesh: a.meshes[0],
                    instances: a.instances.clone(),
                });
                added.meshes.extend(a.meshes);
                added.instances.extend(a.instances);
            }
        }
        on.added = added;
        on.kept = kept;
        let models: Vec<(String, Vec<[f32; 16]>, bool)> = plan.models.clone();
        let town = *self
            .town_models
            .get_or_insert_with(|| lot.side(gpu).draws.add_region([0.0, 0.0, 0.0, 1e6]));
        for (key, copies, cast) in &models {
            on.grouped.push(self.grouped.contains(key));
            let Some((near, far)) = self.model_meshes(lot, gpu, key) else {
                on.models.push((Vec::new(), Vec::new()));
                on.twins.push((Vec::new(), Vec::new()));
                on.at.push(Vec::new());
                continue;
            };
            let copies: Vec<[f32; 16]> = copies
                .iter()
                .map(|c| {
                    let mut c = *c;
                    c[13] += lift;
                    c
                })
                .collect();
            let f = flags::HIDDEN
                | flags::SHOWN
                | flags::NO_LAMPS
                | if *cast { flags::CASTS_SUN } else { 0 };
            // (Low's far version stands in for the near one already: `set_model`. Full detail: both, one hidden by
            // the group's distance.)
            let n = lot.side_place(gpu, region, &near, &copies, f);
            let fv = if far.is_empty() {
                Vec::new()
            } else {
                lot.side_place(gpu, region, &far, &copies, f)
            };
            let twins = (
                lot.side_place(gpu, town, &near, &copies, f),
                lot.side_place(gpu, town, &far, &copies, f),
            );
            bytes += copies.len() * 128 * (near.len() + far.len());
            if self.small_model(key) {
                on.small.extend(n.iter().chain(&fv));
                on.small_twins.extend(twins.0.iter().chain(&twins.1));
            }
            on.models.push((n, fv));
            on.twins.push(twins);
            on.at
                .push(copies.iter().map(|c| [c[12], c[13], c[14]]).collect());
        }
        if !hidden {
            Self::show(lot, &mut on, true, self.small_hidden, self.eye);
        }
        Some((on, bytes))
    }

    /// A group's instances shown (or hidden): its near or far copies by `far_now`, and copy by copy by `FAR_EYE` from
    /// `eye`; the pools as the night has them.
    fn show(lot: &mut Lot, on: &mut OnGpu, shown: bool, small_hidden: bool, eye: Option<[f64; 3]>) {
        on.shown = shown;
        let skip: HashSet<u32> = on
            .models
            .iter()
            .chain(&on.twins)
            .flat_map(|(n, f)| n.iter().chain(f))
            .chain(&on.pools)
            .chain(on.cut.all())
            .copied()
            .collect();
        let base: Vec<u32> = on
            .added
            .instances
            .iter()
            .copied()
            .filter(|i| !skip.contains(i))
            .collect();
        lot.side_hidden(&base, !shown);
        let (hidden, drawn, runs) = on.cut.split();
        lot.side_hidden(&hidden, true);
        lot.side_hidden(&drawn, !shown);
        lot.side_flags(runs, flags::IN_RUN);
        Self::show_models(lot, on, eye, small_hidden);
        if !shown {
            lot.side_hidden(&on.pools, true);
        }
        if shown && small_hidden {
            lot.side_hidden(&on.small, true);
            lot.side_hidden(&on.small_twins, true);
        }
    }

    /// A group's model copies as it is shown: near or far (`show`); from the town's region in the full town view
    /// (`town`), else from the group's.
    fn show_models(lot: &mut Lot, on: &OnGpu, eye: Option<[f64; 3]>, town: bool) {
        let shown = on.shown;
        let models = on.models.iter().zip(&on.twins).zip(&on.grouped).zip(&on.at);
        for ((((near, far), (near_t, far_t)), grouped), at) in models {
            // (Copies `r` of `ids` hidden or not, their twins hidden; or the other way round in the town view.)
            let set = |lot: &mut Lot,
                       ids: &[u32],
                       twins: &[u32],
                       r: std::ops::Range<usize>,
                       hidden: bool| {
                let (ids, twins) = (&ids[r.clone()], twins.get(r).unwrap_or_default());
                let (drawn, other) = if town { (twins, ids) } else { (ids, twins) };
                lot.side_hidden(other, true);
                lot.side_hidden(drawn, hidden);
            };
            let has_far = *grouped && !far.is_empty();
            let by_copy = eye.filter(|_| shown && has_far && !on.far_now && !at.is_empty());
            let Some(eye) = by_copy else {
                let far_now = on.far_now && has_far;
                set(lot, near, near_t, 0..near.len(), !shown || far_now);
                set(lot, far, far_t, 0..far.len(), !shown || !far_now);
                continue;
            };
            let (n, f) = (near.len() / at.len(), far.len() / at.len());
            for (i, p) in at.iter().enumerate() {
                let d2: f64 = (0..3).map(|k| (f64::from(p[k]) - eye[k]).powi(2)).sum();
                let far_now = d2 > FAR_EYE * FAR_EYE;
                set(lot, near, near_t, i * n..(i + 1) * n, far_now);
                set(lot, far, far_t, i * f..(i + 1) * f, !far_now);
            }
        }
    }

    /// Whether `key`'s model is a small thing (`pc/street.ts` `propSize` ≤ `SMALL_PROP`, hedges never): its near
    /// parts' height and width and depth, as made.
    fn small_model(&self, key: &str) -> bool {
        if key == FOLIAGE[HEDGE] {
            return false;
        }
        let Some((near, _)) = self.model_parts.get(key) else {
            return false;
        };
        let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
        for v in near.iter().flat_map(|p| &p.vertices) {
            for k in 0..3 {
                lo[k] = lo[k].min(v.position[k]);
                hi[k] = hi[k].max(v.position[k]);
            }
        }
        // (`t.height` is the template's top over its base at 0.)
        let size = hi[1].max(hi[0] - lo[0]).max(hi[2] - lo[2]);
        lo[0] <= hi[0] && f64::from(size) <= SMALL_PROP
    }

    /// The small things (`SMALL_PROP`) hidden (`hidden`: from the full town view) or drawn (`pc/street.ts`
    /// `setSmallHidden`). True when the picture changed.
    pub fn set_small_hidden(&mut self, lot: &mut Lot, gpu: &Gpu, hidden: bool) -> bool {
        if hidden == self.small_hidden {
            // (The town's parts come once their indices are back.)
            return self.town_parts(lot, gpu);
        }
        self.small_hidden = hidden;
        // (Every group: its copies go to or from the town's region.)
        for on in self.on.values_mut().filter(|on| on.shown) {
            Self::show(lot, on, true, hidden, self.eye);
        }
        self.town_parts(lot, gpu);
        true
    }

    /// The town's parts (`TownParts`) drawn in the groups' opaque meshes' stead in the full town view (a mesh a kind
    /// and set of flags for the whole town where every group had its own), and not out of it; made once the kept
    /// meshes' indices are back from the GPU (meanwhile the groups draw as before: the same picture), again when the
    /// groups shown changed. Whether what is drawn changed.
    fn town_parts(&mut self, lot: &mut Lot, gpu: &Gpu) -> bool {
        let on = self.small_hidden;
        if std::mem::take(&mut self.town_dirty) {
            self.drop_town_parts(lot);
            self.fetch = None;
        }
        if on && self.town_parts.is_none() {
            if self.fetch.is_none() {
                self.fetch = self.fetch_parts(lot, gpu);
            }
            let ready = |f: &mut Fetch| f.ready.load(std::sync::atomic::Ordering::Acquire);
            if let Some(f) = self.fetch.take_if(ready) {
                self.make_town_parts(lot, gpu, f);
            }
        }
        let Some(t) = &mut self.town_parts else {
            return false;
        };
        if t.drawn == on {
            return false;
        }
        t.drawn = on;
        lot.side_flags(t.covered.iter().map(|id| (*id, on)), flags::IN_TOWN);
        lot.side_hidden(&t.added.instances, !on);
        true
    }

    fn drop_town_parts(&mut self, lot: &mut Lot) {
        let (Some(t), Some(region)) = (self.town_parts.take(), self.town_models) else {
            return;
        };
        if t.drawn {
            lot.side_flags(t.covered.iter().map(|id| (*id, false)), flags::IN_TOWN);
        }
        lot.side_remove(region, t.added);
    }

    /// The shown groups' kept meshes' indices (in the groups' order) copied out of the index buffer and asked back.
    fn fetch_parts(&self, lot: &mut Lot, gpu: &Gpu) -> Option<Fetch> {
        use crate::device::wgpu;
        let mut groups: Vec<i64> = self.on.keys().copied().collect();
        groups.sort_unstable();
        let (mut runs, mut covered, mut from) = (Vec::new(), Vec::new(), Vec::new());
        let side = lot.side(gpu);
        for on in groups.iter().map(|g| &self.on[g]).filter(|on| on.shown) {
            for k in &on.kept {
                let row = side.meshes.row(k.mesh);
                runs.push((
                    k.kind,
                    k.flags,
                    row.base_vertex,
                    row.index_count,
                    row.sphere,
                ));
                from.push(u64::from(row.first_index) * 4);
                covered.extend(&k.instances);
            }
        }
        let total: u64 = runs.iter().map(|r| u64::from(r.3) * 4).sum();
        if total == 0 {
            return None;
        }
        let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("town parts' indices"),
            size: total,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        let mut at = 0;
        for (r, from) in runs.iter().zip(from) {
            let bytes = u64::from(r.3) * 4;
            encoder.copy_buffer_to_buffer(&side.meshes.indices.buffer, from, &buffer, at, bytes);
            at += bytes;
        }
        gpu.queue.submit([encoder.finish()]);
        let ready = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let done = ready.clone();
        buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| {
                done.store(result.is_ok(), std::sync::atomic::Ordering::Release);
            });
        Some(Fetch {
            buffer,
            ready,
            runs,
            covered,
        })
    }

    /// The fetched indices joined by kind and flags: each mesh's moved by its base vertex into one mesh of indices
    /// alone, its sphere round theirs, hidden.
    fn make_town_parts(&mut self, lot: &mut Lot, gpu: &Gpu, f: Fetch) {
        let Some(region) = self.town_models else {
            return;
        };
        let words: Vec<u32> = f
            .buffer
            .slice(..)
            .get_mapped_range()
            .map(|bytes| bytemuck::pod_collect_to_vec(&bytes))
            .unwrap_or_default();
        f.buffer.unmap();
        if words.len() != f.runs.iter().map(|r| r.3 as usize).sum::<usize>() {
            return;
        }
        let m = self.lifted();
        type List = (Vec<u32>, Vec<[f32; 4]>);
        let mut lists: std::collections::BTreeMap<(Kind, u32), List> = Default::default();
        let mut at = 0;
        for &(kind, flags, base, count, sphere) in &f.runs {
            let (indices, spheres) = lists.entry((kind, flags)).or_default();
            indices.extend(words[at..at + count as usize].iter().map(|i| i + base));
            spheres.push(sphere);
            at += count as usize;
        }
        let mut added = Added::default();
        for ((kind, f), (indices, spheres)) in lists {
            let sphere = crate::ground::around(&spheres);
            let Some(mesh) = lot
                .side(gpu)
                .meshes
                .add_pulled(gpu, &indices, 0, sphere, true)
            else {
                continue;
            };
            added.meshes.push(mesh);
            added.instances.extend(lot.side_place(
                gpu,
                region,
                &[(mesh, kind)],
                &[m],
                (f & !flags::CASTS_SUN) | flags::HIDDEN,
            ));
        }
        self.town_parts = Some(TownParts {
            added,
            covered: f.covered,
            drawn: false,
        });
    }

    /// A group's meshes and instances taken away; its region is kept for the next.
    fn drop_group(&mut self, lot: &mut Lot, on: OnGpu) {
        // (The town's parts read its meshes: made again.)
        self.drop_town_parts(lot);
        self.town_dirty = true;
        for (near, far) in &on.models {
            lot.side_unplace(on.region, near);
            lot.side_unplace(on.region, far);
        }
        if let Some(town) = self.town_models {
            for (near, far) in &on.twins {
                lot.side_unplace(town, near);
                lot.side_unplace(town, far);
            }
        }
        lot.side_remove(on.region, on.added);
        self.spare_regions.push(on.region);
    }

    /// Between builds: the groups planned since go up hidden, `budget` bytes a frame (at least one group); once every
    /// one is up they are shown and the old ones go, in one frame (the group swap). Nothing while planning is left.
    /// True when the picture changed.
    pub fn stream(&mut self, lot: &mut Lot, gpu: &Gpu, budget: usize) -> bool {
        if !self.prepare(lot, gpu, budget) {
            return false;
        }
        // (Uploads of a plan the group no longer has go: a build given up planned them.)
        let swap: Vec<(i64, OnGpu)> = std::mem::take(&mut self.swap);
        for (g, mut on) in swap {
            if self.groups.get(&g).is_none_or(|p| p.key != on.key) {
                self.drop_group(lot, on);
                continue;
            }
            if let Some(old) = self.on.remove(&g) {
                self.drop_group(lot, old);
            }
            // (Whole or by square by the view now, not the one it went up in.)
            on.cut.choose(self.join_view.as_ref(), 1.0);
            Self::show(lot, &mut on, true, self.small_hidden, self.eye);
            self.on.insert(g, on);
            self.town_dirty = true;
            self.stats.swaps += 1;
        }
        let gone: Vec<i64> = self
            .on
            .keys()
            .copied()
            .filter(|g| !self.groups.contains_key(g))
            .collect();
        for g in gone {
            if let Some(old) = self.on.remove(&g) {
                self.drop_group(lot, old);
            }
        }
        self.regroup(lot);
        if self.small_hidden {
            self.town_parts(lot, gpu);
        }
        let t0 = (self.now)();
        self.far_lod(lot, gpu);
        let t1 = (self.now)();
        self.lot_share(lot, gpu);
        let t2 = (self.now)();
        self.stats.far_ms = self.stats.far_ms.max(t1 - t0);
        self.stats.share_ms = self.stats.share_ms.max(t2 - t1);
        self.gather_up();
        self.framed = None;
        self.lamps = -1.0;
        self.lights_key = i64::MIN;
        true
    }

    /// The groups planned since up, hidden, within `budget` bytes this frame (at least one group): what a build does
    /// meanwhile, so the lot it makes swaps them in without putting them up in its frame. True when every group is up
    /// and something is to be swapped in or taken away.
    pub fn prepare(&mut self, lot: &mut Lot, gpu: &Gpu, budget: usize) -> bool {
        if !self.is_planned() {
            return false;
        }
        let up = |g: &i64, key: &str, on: &HashMap<i64, OnGpu>, swap: &[(i64, OnGpu)]| {
            on.get(g).is_some_and(|o| o.key == key)
                || swap.iter().any(|(s, o)| s == g && o.key == key)
        };
        let mut waiting: Vec<i64> = self
            .groups
            .iter()
            .filter(|(g, p)| !up(g, &p.key, &self.on, &self.swap))
            .map(|(g, _)| *g)
            .collect();
        waiting.sort_unstable();
        let mut bytes = 0;
        for g in waiting {
            if bytes > 0 && bytes + self.groups[&g].bytes > budget {
                break;
            }
            // (An upload of the group's older plan goes first.)
            if let Some(i) = self.swap.iter().position(|(s, _)| *s == g) {
                let (_, old) = self.swap.remove(i);
                self.drop_group(lot, old);
            }
            let t0 = (self.now)();
            let up = self.upload(lot, gpu, g, true);
            self.stats.upload_ms = self.stats.upload_ms.max((self.now)() - t0);
            if let Some((on, b)) = up {
                bytes += b;
                self.swap.push((g, on));
            }
        }
        self.note_upload(bytes);
        let whole = self
            .groups
            .iter()
            .all(|(g, p)| up(g, &p.key, &self.on, &self.swap));
        let gone = self.on.keys().any(|g| !self.groups.contains_key(g));
        whole && (!self.swap.is_empty() || gone)
    }

    /// The far LOD: the houses of the chunks not drawn in full, one mesh a group, made again where that changed.
    fn far_lod(&mut self, lot: &mut Lot, gpu: &Gpu) {
        let Some(layout) = &mut self.layout else {
            return;
        };
        let mut wanted: Vec<i64> = self.wanted.iter().flatten().copied().collect();
        wanted.sort_unstable();
        let made_for = Some((wanted, self.focus, Rc::as_ptr(&layout.now) as usize));
        if made_for == self.far_for && lot.has_side() {
            return;
        }
        self.far_for = made_for;
        // The far chunks' keys by group first; a group's mesh made again only where they changed.
        let mut keys: HashMap<i64, Vec<(i64, String)>> = HashMap::new();
        if let Some(wanted) = &self.wanted {
            let mut all: Vec<i64> = layout
                .town
                .chunk_ids()
                .into_iter()
                .map(|i| i as i64)
                .collect();
            all.sort_unstable();
            for id in all.into_iter().filter(|id| !wanted.contains(id)) {
                if let Some((key, _)) = layout.town.far_chunk(id as f64, self.focus) {
                    keys.entry(group_of(id as f64) as i64)
                        .or_default()
                        .push((id, key));
                }
            }
        }
        let joined = |list: &[(i64, String)]| {
            list.iter()
                .map(|(_, k)| k.as_str())
                .collect::<Vec<_>>()
                .join("|")
        };
        let old: Vec<i64> = self.far.keys().copied().collect();
        for g in old {
            let same = keys.get(&g).is_some_and(|l| joined(l) == self.far[&g].key);
            if !same && let Some(f) = self.far.remove(&g) {
                lot.side_remove(f.region, f.added);
                self.spare_regions.push(f.region);
            }
        }
        let plain = self.slot_keys.get(PLAIN).copied().unwrap_or(0);
        for (g, list) in keys {
            if self.far.contains_key(&g) {
                continue;
            }
            let Some(layout) = &mut self.layout else {
                return;
            };
            let parts: Vec<Part> = list
                .iter()
                .filter_map(|(id, _)| {
                    part_of(
                        layout.town.far_chunk(*id as f64, self.focus)?.1,
                        Kind::Opaque,
                        plain,
                        true,
                        1.0,
                    )
                })
                .collect();
            let Some(part) = merge(&parts.iter().collect::<Vec<_>>()) else {
                continue;
            };
            let (cx, cz) = chunk_coords(g as f64);
            let centre = [(cx + 0.5) * SUPERCHUNK, (cz + 0.5) * SUPERCHUNK];
            let region = self.region(lot, gpu, centre);
            let m = self.lifted();
            if let Some(added) =
                lot.side_add(gpu, region, &[part], &m, flags::SHOWN | flags::NO_LAMPS)
            {
                let key = joined(&list);
                self.far.insert(
                    g,
                    FarGroup {
                        key,
                        region,
                        added,
                        centre,
                        shown: true,
                    },
                );
            }
        }
        // (Chosen by distance at the next `frame`.)
        self.framed = None;
    }

    /// The viewed lot's own share (its garage, porch and their lamps), drawn again when its plan changed.
    fn lot_share(&mut self, lot: &mut Lot, gpu: &Gpu) {
        let chunk = self
            .layout
            .as_ref()
            .and_then(|l| l.town.focus_chunk(self.focus));
        let key = chunk
            .and_then(|c| self.drawn.get(&(c as i64)))
            .map(|k| format!("{}|{k}", self.focus));
        if key == self.share_key && (self.lot_share.is_some() || key.is_none()) {
            return;
        }
        self.share_key = key;
        if let Some(l) = self.lot_share.take() {
            lot.side_remove(l.region, l.added);
            self.spare_regions.push(l.region);
            if let Some((region, added, ..)) = l.gates {
                lot.side_remove(region, added);
                self.spare_regions.push(region);
            }
        }
        let Some(chunk) = chunk else {
            return;
        };
        let id = chunk as i64;
        let Some(share) = self
            .drawn
            .get(&id)
            .and_then(|key| self.planned.get(&id)?.iter().find(|p| &p.key == key))
            .and_then(|p| p.lot.as_ref())
        else {
            return;
        };
        // (Each with its flags: the casting kinds cast where the street does.)
        let cast = name_flags(if self.options.shadows { "|cast" } else { "" });
        let flagged = |parts: Vec<Part>| -> Vec<(Part, u32)> {
            parts
                .into_iter()
                .map(|p| {
                    let f = if p.kind.casts() { cast } else { name_flags("") };
                    (p, f)
                })
                .collect()
        };
        let (mut parts, porches): (Vec<Part>, Vec<(u32, Vec<Part>)>) = (
            share.parts.clone(),
            share.porches.iter().map(|(l, p)| (*l, p.clone())).collect(),
        );
        let ground: Vec<(Part, u32)> = share.ground.clone();
        let (fences, hedges) = self.lot_fences();
        // (The lot's fences last of its parts: their mesh is the last made.)
        let mut ours = fences
            .as_ref()
            .map_or_else(Vec::new, |(part, leaves)| Swing::of(leaves.clone(), part));
        parts.extend(fences.map(|(part, _)| part));
        // The other lots' gates (`buildWorld`'s `townGates`: the chunks leave every gate to the game), shut, on their
        // lots' pads in the street's frame; a `CULL_CELL` square at a time from near (`cut`: the squares are runs of
        // the whole mesh's triangles, so a leaf's vertices written swing both).
        let mut swings = Vec::new();
        let gates = self.town_gates().and_then(|(part, leaves)| {
            let theirs = Swing::of(leaves, &part);
            let region = lot.side(gpu).draws.add_region([0.0, 0.0, 0.0, 1e6]);
            let m = self.lifted();
            let up = add_parts(lot, gpu, region, flagged(vec![part]), true, false, &m)?;
            let mesh = *up.added.meshes.first()?;
            swings.extend(theirs.into_iter().map(|s| Swing { mesh, ..s }));
            let mut cut = up.cut;
            cut.choose(self.join_view.as_ref(), JOIN_GATES);
            cut.set(lot);
            Some((region, up.added, cut))
        });
        let (cx, cz) = chunk_coords(chunk);
        let region = self.region(lot, gpu, [(cx + 0.5) * CHUNK, (cz + 0.5) * CHUNK]);
        // (Planned at the lot's own 0: not lowered.)
        let Some(Up {
            mut added,
            mut glows,
            mut pools,
            ..
        }) = add_parts(lot, gpu, region, flagged(parts), false, false, &IDENTITY)
        else {
            return;
        };
        if let Some(&mesh) = added.meshes.last() {
            swings.extend(ours.drain(..).map(|s| Swing { mesh, ..s }));
        }
        // (The lot's hedges: the hedge model's copies, as the groups place theirs, but in full on Low too: the garden's
        // decor, `LOT_HEDGE`.)
        if !hedges.is_empty()
            && let Some((near, _)) = (self.model_meshes(lot, gpu, LOT_HEDGE))
                .or_else(|| self.model_meshes(lot, gpu, FOLIAGE[HEDGE]))
        {
            // (They cast as the garden's decor does, on every preset: not the street's shadows.)
            let f = flags::SHOWN | flags::NO_LAMPS | flags::CASTS_SUN;
            added
                .instances
                .extend(lot.side_place(gpu, region, &near, &hedges, f));
        }
        // (Its ground in the street's frame, lowered as the chunks' ground is.)
        if let Some(up) = add_parts(lot, gpu, region, ground, false, false, &self.lifted()) {
            added.meshes.extend(up.added.meshes);
            added.instances.extend(up.added.instances);
        }
        let mut lamps = Vec::new();
        for (look, p) in porches {
            if let Some(up) = add_parts(lot, gpu, region, flagged(p), false, false, &IDENTITY) {
                lamps.push((look, up.added.instances.clone()));
                glows.extend(up.glows);
                pools.extend(up.pools);
                added.meshes.extend(up.added.meshes);
                added.instances.extend(up.added.instances);
            }
        }
        self.lot_share = Some(LotOnGpu {
            region,
            added,
            gates,
            glows,
            pools,
            porches: lamps,
            swings,
        });
        let (bits, down) = self.cut;
        self.cut_lot(lot, bits, down);
        if self.lot_hidden {
            self.show_lot(lot, false);
        }
    }

    /// Shows or hides the viewed lot's own share (`showLot`): it stands on the lot's ground, hidden while its basement
    /// is in view; shown again as the cutaway has it.
    pub fn show_lot(&mut self, lot: &mut Lot, on: bool) {
        self.lot_hidden = !on;
        let Some(l) = &self.lot_share else { return };
        if on {
            lot.side_hidden(&l.added.instances, false);
            let (bits, down) = self.cut;
            self.cut_lot(lot, bits, down);
        } else {
            lot.side_hidden(&l.added.instances, true);
        }
    }

    /// The viewed lot's own fences as today's lot layer builds them (`buildWorld`'s `lotFences`: `shownFences` inside
    /// the plot through `buildFences`, posts left out at walls, gates shut) and its hedges' copies (`lotHedges`): the
    /// street's chunks leave both to the lot (`fence_key`).
    fn lot_fences(&self) -> (Option<Gated>, Vec<[f32; 16]>) {
        let Some((list, part)) = self.fences_planned(true) else {
            return (None, Vec::new());
        };
        let l = self.layout.as_ref().expect("planned");
        let walls = wall_corners(l.now.walls.iter().map(|w| (w.axis, w.x, w.z)));
        let hedges = fence_hedges(
            &list,
            &l._owned.fence_styles,
            Some(&|x, z| has_corner(&walls, x, z)),
        )
        .iter()
        .map(|h| {
            // (`placeDecor`: the viewed lot draws a hedge at one scale every way.)
            let mut m = [0.0f32; 16];
            instance_matrix(&Inst { sy: h.s, ..*h }, false, &mut m);
            m
        })
        .collect();
        (part, hedges)
    }

    /// The other lots' gates (`buildWorld`: `shownFences` outside the plot that are gates, through `buildFences` on
    /// the pads).
    fn town_gates(&self) -> Option<Gated> {
        self.fences_planned(false)?.1
    }

    /// The shown fences inside the focus lot (`ours`), or the gates outside it, and their mesh in the plain finish:
    /// posts left out at walls, gates shut, the gates outside on the street's levels.
    fn fences_planned(&self, ours: bool) -> Option<(Vec<FenceEdge>, Option<Gated>)> {
        let l = self.layout.as_ref()?;
        let (world, styles) = (&*l.now, &l._owned.fence_styles);
        let p = world.plots.iter().find(|p| p.id == self.focus);
        if ours && p.is_none() {
            return None;
        }
        let end = |on: bool| if on { 1.0 } else { 0.0 };
        let on_lot = |f: &FenceEdge| {
            p.is_some_and(|p| {
                f.x >= p.x
                    && f.z >= p.z
                    && f.x + end(f.axis == Axis::H) <= p.x + p.w
                    && f.z + end(f.axis == Axis::V) <= p.z + p.d
            })
        };
        let list: Vec<_> = shown_fences(world, styles)
            .into_iter()
            .filter(|f| {
                if ours {
                    on_lot(f)
                } else {
                    f.kind == FenceKind::Gate && !on_lot(f)
                }
            })
            .collect();
        let walls = wall_corners(world.walls.iter().map(|w| (w.axis, w.x, w.z)));
        let wall_at = |x: f64, z: f64| has_corner(&walls, x, z);
        let level = |x: f64, z: f64| l.town.level_at(x, z).unwrap_or(0.0);
        let ground: Option<&dyn Fn(f64, f64) -> f64> =
            if ours || l.town.level_at(0.0, 0.0).is_none() {
                None
            } else {
                Some(&level)
            };
        let plain = self.slot_keys.get(PLAIN).copied().unwrap_or(0);
        let part = plan_fences(&list, styles, false, Some(&wall_at), ground)
            .and_then(|f| Some((part_of(&f.geo, Kind::Opaque, plain, true, 1.0)?, f.gates)));
        Some((list, part))
    }

    /// The gates' leaves, the lot's own and the other lots' (`swingDoors`' gates): each opens only for someone going
    /// through it (`going_through`: not for someone walking past), away from them, and swings back once they are
    /// through, `DOOR_SWING` s a swing at speed 1 (quicker with the game's `rate`, up to 10×). `movers`: the
    /// residents on the move (`doors::MOVER` floats each), `dt` the frame's seconds; the hands put out to a leaf
    /// into `hand` (per resident row, `doorHand`), a leaf opening or falling shut into `heard` (`doorHeard`). A leaf
    /// that moved has its vertices written again in its mesh. Whether any moved.
    #[allow(clippy::too_many_arguments)]
    pub fn swing_gates(
        &mut self,
        lot: &mut Lot,
        gpu: &Gpu,
        movers: &[f64],
        rate: f64,
        dt: f64,
        hand: &mut [f32],
        heard: &mut Vec<client_base::render_types::DoorSound>,
    ) -> bool {
        use client_scene::doors::{self, anyone_near, door_cell, door_lead, mover_cells};
        let Some(l) = self.lot_share.as_mut().filter(|l| !l.swings.is_empty()) else {
            return false;
        };
        let lead = door_lead(rate);
        let step = (dt / doors::DOOR_SWING * rate.clamp(1.0, 10.0)).min(1.0);
        let size = door_cell(lead);
        mover_cells(movers, size, &mut self.near_movers);
        let mut swung = false;
        for s in &mut l.swings {
            let [cx, cz] = s.leaf.centre;
            if s.open == 0.0 && !anyone_near(&self.near_movers, size, cx, cz) {
                continue;
            }
            if !s.step(movers, lead, step, hand, heard) {
                continue;
            }
            let (pos, nor) = swung_gate(&s.leaf, smooth(s.open), s.towards);
            let v: Vec<Vertex> = (s.made.iter().enumerate())
                .map(|(i, m)| Vertex {
                    position: [pos[i * 3], pos[i * 3 + 1], pos[i * 3 + 2]],
                    normal: [
                        snorm(f64::from(nor[i * 3])),
                        snorm(f64::from(nor[i * 3 + 1])),
                        snorm(f64::from(nor[i * 3 + 2])),
                    ],
                    ..*m
                })
                .collect();
            lot.side_rewrite(gpu, s.mesh, s.leaf.first as u32, &v);
            swung = true;
        }
        // (A leaf casts the sun's shadow: the still casters' picture again, at the shadow rate.)
        if swung {
            lot.sun.moved(false);
        }
        swung
    }

    /// The cutaway (the look bits it drops walls for, or all walls `down`): the viewed lot's porch lamps go with their
    /// wall, as the porch's canopy does in the shader; its pools only at night, and none while the lot's share is
    /// hidden (`show_lot`: `set_light` shows every pool at nightfall, the lot's over the basement's pit too).
    pub fn cut_lot(&mut self, lot: &mut Lot, bits: u32, down: bool) {
        self.cut = (bits, down);
        let night = self.lamps > 0.3;
        if let Some(l) = self.lot_share.as_ref().filter(|_| self.lot_hidden) {
            lot.side_hidden(&l.pools, true);
        }
        if let Some(l) = self.lot_share.as_ref().filter(|_| !self.lot_hidden) {
            lot.side_hidden(&l.pools, !night);
            for (look, ids) in &l.porches {
                let gone = down || bits & look != 0;
                let lit: Vec<u32> = ids
                    .iter()
                    .copied()
                    .filter(|i| !l.pools.contains(i))
                    .collect();
                lot.side_hidden(&lit, gone);
                let pools: Vec<u32> = ids
                    .iter()
                    .copied()
                    .filter(|i| l.pools.contains(i))
                    .collect();
                lot.side_hidden(&pools, gone || !night);
            }
        }
    }

    /// Each frame: the models' groups past `FAR_MODELS` from the camera's target (`x`, `z`) draw their far versions,
    /// and in the nearer groups the copies past `FAR_EYE` from `eye` (as drawn; None in the town view: the target's
    /// rule alone); the far LOD's groups past `far_cull` are left out. Chosen again once the target moved `REFRAME` m
    /// or the eye `REFRAME_EYE` (or the town view came or went). True when that changed what is drawn.
    pub fn frame(&mut self, lot: &mut Lot, x: f64, z: f64, eye: Option<[f64; 3]>) -> bool {
        let mut changed = false;
        let small_hidden = self.small_hidden;
        let moved = match (self.eye, eye) {
            (Some(a), Some(b)) => {
                (0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f64>() >= REFRAME_EYE * REFRAME_EYE
            }
            (a, b) => a.is_some() != b.is_some(),
        };
        if moved {
            self.eye = eye;
            let before = lot.side_flips();
            for on in self.on.values().filter(|on| on.shown && !on.far_now) {
                Self::show_models(lot, on, self.eye, small_hidden);
            }
            if small_hidden {
                for on in self.on.values().filter(|on| on.shown) {
                    lot.side_hidden(&on.small, true);
                    lot.side_hidden(&on.small_twins, true);
                }
            }
            changed = lot.side_flips() != before;
        }
        if self
            .framed
            .is_some_and(|[fx, fz]| (fx - x).hypot(fz - z) < REFRAME)
        {
            return changed;
        }
        self.framed = Some([x, z]);
        let eye = self.eye;
        for (g, on) in &mut self.on {
            let (cx, cz) = chunk_coords(*g as f64);
            let far = distance_to_rect(
                x,
                z,
                cx * SUPERCHUNK,
                cz * SUPERCHUNK,
                SUPERCHUNK,
                SUPERCHUNK,
            ) > FAR_MODELS;
            if far == on.far_now {
                continue;
            }
            on.far_now = far;
            if on.models.iter().any(|(_, f)| !f.is_empty()) {
                let shown = on.shown;
                Self::show(lot, on, shown, small_hidden, eye);
                changed = true;
            }
        }
        let reach = self.options.far_cull + SUPERCHUNK * 0.71;
        for f in self.far.values_mut() {
            let shown = !self.town_view && (f.centre[0] - x).hypot(f.centre[1] - z) <= reach;
            if shown != f.shown {
                f.shown = shown;
                lot.side_hidden(&f.added.instances, !shown);
                changed = true;
            }
        }
        changed
    }

    /// Each frame, by the main view as last drawn (the town view's too): a group whose cut meshes' squares are all
    /// in view draws them whole, any other square by square; the other lots' gates whole once `JOIN_GATES` of their
    /// squares are. The same triangles in the same order either way: one draw where up to 16 squares were. Asked
    /// again only when the view has moved. True when that changed what is drawn.
    pub fn join(&mut self, lot: &mut Lot) -> bool {
        let planes = lot.main_view().planes;
        // (A lot not drawn yet has no view: every plane takes everything in.)
        if self.join_view == Some(planes) || planes[0] == [0.0, 0.0, 0.0, 1.0] {
            return false;
        }
        self.join_view = Some(planes);
        let mut changed = false;
        let gates = self.lot_share.as_mut().and_then(|l| l.gates.as_mut());
        let cuts = self
            .on
            .values_mut()
            .map(|on| (&mut on.cut, on.shown, 1.0))
            .chain(gates.map(|(_, _, cut)| (cut, true, JOIN_GATES)));
        for (cut, shown, share) in cuts {
            if cut.choose(Some(&planes), share) && shown {
                cut.set(lot);
                changed = true;
            }
        }
        changed
    }

    /// The town view is in (R-18, `pc/street.ts` `setTownView`): it draws the far lots' houses, so the far LOD's are
    /// hidden; chosen again at the next `frame`.
    pub fn set_town_view(&mut self, on: bool) {
        if on != self.town_view {
            self.town_view = on;
            self.framed = None;
        }
    }

    /// The street's plain finish's material slot (roughness and metal in the vertex alpha): the cars' (R-18).
    pub fn plain_slot(&self) -> u16 {
        self.slot_keys.get(PLAIN).copied().unwrap_or(0)
    }

    /// Whether chunk `id` is drawn in full (streamed in, or every chunk is): the town view leaves its houses out.
    pub fn chunk_drawn(&self, id: f64) -> bool {
        self.wanted
            .as_ref()
            .is_none_or(|w| w.contains(&(id as i64)))
    }

    /// The lots' houses the far LOD draws, each with its chunk and how it looks far off (`HousePlanner::far_look`,
    /// the town view's: `pc/street.ts` `townHouses`), on its pad; the focus lot's left out. Made again only when the
    /// layout, the focus, the land under the town or the named places' looks change.
    pub fn town_houses(&mut self) -> Rc<Vec<TownLotHouse>> {
        let Some(l) = &mut self.layout else {
            return Rc::default();
        };
        let key = format!(
            "{}|{}|{}|{}",
            l.key,
            self.focus,
            l.town.surface_moves(),
            l.town.dress_key()
        );
        if let Some((k, list)) = &self.town_houses
            && *k == key
        {
            return list.clone();
        }
        let planner = &l._owned.planner;
        let list: Vec<TownLotHouse> = l
            .town
            .town_houses(self.focus)
            .into_iter()
            .map(|(chunk, plot, pad, far, dress)| {
                let look = planner.far_look(&far);
                TownLotHouse {
                    id: plot.id,
                    chunk,
                    r#box: look.r#box,
                    storeys: plot.storeys.unwrap_or(1.0),
                    wall: look.wall,
                    roof: look.roof,
                    shape: match look.shape {
                        client_base::content_types_b::RoofShape::Gable => RoofKind::Gable,
                        client_base::content_types_b::RoofShape::Hip => RoofKind::Hip,
                        client_base::content_types_b::RoofShape::Flat => RoofKind::Flat,
                    },
                    parts: look.parts,
                    pad,
                    hours: dress.as_ref().and_then(|d| d.hours.clone()),
                    flats: dress.as_ref().is_some_and(|d| d.flats),
                    look: dress.map(|d| d.look),
                }
            })
            .collect();
        let list = Rc::new(list);
        self.town_houses = Some((key, list.clone()));
        list
    }

    /// Who is up in the neighbours' houses (`house_boxes()`' order): only theirs glow at night.
    pub fn set_up(&mut self, up: &[bool]) {
        let now: HashMap<_, _> = self
            .house_boxes()
            .iter()
            .map(house_key)
            .zip(up.iter().copied())
            .collect();
        if now != self.up {
            self.up = now;
            self.windows_due = true;
        }
    }

    /// How many neighbours' houses have panes that glow while someone is up.
    pub fn houses(&self) -> usize {
        self.groups.values().map(|g| g.homes.len()).sum()
    }

    /// The neighbours' houses' wall boxes (x0, z0, x1, z1 on the ground's grid lines), in `set_up`'s order.
    pub fn house_boxes(&self) -> Vec<[f64; 4]> {
        let mut ids: Vec<i64> = self.groups.keys().copied().collect();
        ids.sort_unstable();
        ids.iter()
            .flat_map(|g| self.groups[g].homes.iter().map(|&(_, b)| b))
            .collect()
    }

    /// The groups changed: their panes lit at the next light, not after the second's wait (the TS's `gatherHomes` draws
    /// them at once).
    fn gather_up(&mut self) {
        self.windows_due = true;
        self.windows_drawn = f64::NEG_INFINITY;
    }

    /// The hour's light: `lamps` (the lighting's lamp level), `glow` (the windows' glow colour, linear), the
    /// `minute` of the day on `weekday` (0 Monday); `now`: the frame's clock (ms). Lamp glass, pools and the lit
    /// glass's glow by the level; the panes lit as the hour has them, a set at a time, at most once a second. True
    /// when the picture changed.
    #[allow(clippy::too_many_arguments)]
    pub fn set_light(
        &mut self,
        lot: &mut Lot,
        gpu: &Gpu,
        lamps: f64,
        glow: [f64; 3],
        minute: f64,
        weekday: f64,
        now: f64,
    ) -> bool {
        let mut changed = false;
        if (lamps - self.lamps).abs() >= 1e-3 {
            changed = true;
            self.lamps = lamps;
            let g = ((lamps - 0.3) / 0.45).clamp(0.0, 1.0);
            // Pale glass by day, a warm glow at night (`LAMP_GLASS` times as bright, to bloom).
            // (Half of it, in linear light, a face: today's glass is opaque and shows its front faces; the glow
            // here is added with both faces drawn, and a lantern is closed, so every pixel of it has two.)
            let glass = [0.62 + g * 1.7, 0.62 + g * 0.95, 0.58 + g * 0.2];
            let glass = rgba8(glass.map(|c| c.min(1.0) * 0.5f64.powf(1.0 / 2.2)));
            let strength = glow_extra(0, (1.0 + (crate::units::LAMP_GLASS - 1.0) * g) as f32);
            let pool = rgba8([0.62 * g, 0.46 * g, 0.26 * g]);
            let (mut glows, mut pools): (Vec<u32>, Vec<u32>) = (Vec::new(), Vec::new());
            for on in self.on.values().filter(|o| o.shown) {
                glows.extend(&on.glows);
                pools.extend(&on.pools);
            }
            if let Some(l) = &self.lot_share {
                glows.extend(&l.glows);
                pools.extend(&l.pools);
            }
            // (The glows' hidden bit stays: the porch lamps' is the cutaway's.)
            lot.side_tint(&glows, glass, strength);
            // (By day the pools add black: not drawn at all.)
            lot.side_tint(&pools, pool, 0);
            lot.side_hidden(&pools, g <= 0.0);
            let (bits, down) = self.cut;
            self.cut_lot(lot, bits, down);
            // The lit window glass: a warm sheen once the lamps are on.
            let w = ((lamps - 0.35) / 0.5).clamp(0.0, 1.0);
            let k = w * w * 1.6;
            if let Some(&slot) = self.slot_keys.get(LIT_GLASS) {
                lot.set_emissive(gpu, slot, glow.map(|c| (c * k) as f32));
            }
        }
        let night = lamps > 0.0;
        let key = if night {
            minute.floor() as i64 * 7 + weekday as i64
        } else {
            -2
        };
        if key != self.lights_key {
            self.lights_key = key;
            self.windows_due = true;
        }
        if !self.windows_due || now - self.windows_drawn < WINDOWS_EVERY_MS {
            return changed;
        }
        self.windows_drawn = now;
        self.windows_due = false;
        let (Some(&lit), Some(&dark)) = (
            self.slot_keys.get(LIT_GLASS),
            self.slot_keys.get(DARK_GLASS),
        ) else {
            return changed;
        };
        let mut ids: Vec<i64> = self.groups.keys().copied().collect();
        ids.sort_unstable();
        for g in ids {
            let plan = self.groups.get_mut(&g).expect("listed");
            let mut want = vec![false; plan.sets.len()];
            for (h, b) in &plan.homes {
                // (By day every pane is in the lit glass, which has no glow then.)
                want[*h] = !night || self.up.get(&house_key(b)).copied().unwrap_or(true);
            }
            for l in &plan.lights {
                let apart = l.sets.len() > PANE_SETS;
                let place = apart.then_some(LitPart::Place);
                let share = if night {
                    lit_at(&l.building, minute, weekday, place)
                } else {
                    1.0
                };
                let flats = if night && apart {
                    lit_at(&l.building, minute, weekday, Some(LitPart::Flats))
                } else {
                    share
                };
                for (k, &s) in l.sets.iter().enumerate() {
                    want[s] =
                        pane_set_lit(k % PANE_SETS, if k < PANE_SETS { share } else { flats });
                }
            }
            // (A group planned again stays on the GPU as it was planned before until the new one is swapped in: the
            // pane mesh shown is the old plan's. The new plan's sets written into it left its triangles hanging
            // between houses, dark glass by day and glowing by night, or ran past its end into the next mesh. They
            // go into the mesh made of this plan, shown or waiting for the swap; with none yet, the sets keep their
            // state and are uploaded with it.)
            let mesh = self
                .on
                .get(&g)
                .filter(|o| o.key == plan.key)
                .or_else(|| {
                    let new = self.swap.iter().find(|(s, o)| *s == g && o.key == plan.key);
                    new.map(|(_, o)| o)
                })
                .and_then(|o| o.panes);
            for (s, on) in plan.sets.iter_mut().zip(want) {
                if s.lit == on {
                    continue;
                }
                s.lit = on;
                let slot = if on { lit } else { dark };
                for v in &mut s.vertices {
                    v.slot = slot;
                }
                if let Some(mesh) = mesh {
                    lot.side_rewrite(gpu, mesh, s.first, &s.vertices);
                    self.stats.panes_written += 1;
                    changed = true;
                }
            }
        }
        changed
    }

    /// What is drawn now (the bench's `street`).
    pub fn stats(&self) -> Stats {
        let mut s = self.stats;
        s.chunks = self.drawn.len();
        s.groups = self.on.len();
        s.joined = self.on.values().filter(|on| on.cut.joined).count();
        s.far = self.far.values().filter(|f| f.shown).count();
        s.streamed = self.wanted.is_some();
        let groups: usize = self.groups.values().map(|g| g.bytes).sum();
        let kept: usize = self.planned.values().flatten().map(|p| p.bytes).sum();
        let models: usize = self
            .model_parts
            .values()
            .map(|(n, f)| {
                n.iter()
                    .chain(f.iter().flatten())
                    .map(part_bytes)
                    .sum::<usize>()
            })
            .sum();
        s.data_mb = (groups + kept + models) as f64 / 1_048_576.0;
        s
    }

    /// The planning counters (`Stats::planned`, `plan_ms`) start again.
    pub fn new_build(&mut self) {
        self.stats.planned = 0;
        self.stats.plan_ms = 0.0;
    }

    /// Whether every chunk to draw is planned and its group made (`plan` has nothing left).
    pub fn is_planned(&self) -> bool {
        self.todo.is_empty() && self.dirty.is_empty()
    }

    /// Whether nothing is left to plan, put up or swap in and the panes are lit as the hour has them: the street
    /// drawn is the one asked for (the bench's `settle`; a shot within a second of another hour had the last one's
    /// windows).
    pub fn settled(&self) -> bool {
        self.up() && !self.windows_due
    }

    /// Whether nothing is left to plan, put up or swap in (the windows' lights apart: they wait for their second).
    pub fn up(&self) -> bool {
        let up = |(g, p): (&i64, &GroupPlan)| self.on.get(g).is_some_and(|o| o.key == p.key);
        self.is_planned() && self.swap.is_empty() && self.groups.iter().all(up)
    }
}

#[cfg(test)]
mod tests;
