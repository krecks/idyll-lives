//! What a street plans and keeps: its groups' layout, planned parts, what each has on the GPU.

use super::*;

/// The town laid out, with what it borrows. `TownStreet` borrows its planner, source, base and world; they are boxed
/// here (their addresses never move) and `town` is declared first, so it is dropped before them.
pub(super) struct Layout {
    pub(super) town: TownStreet<'static>,
    // (Borrowed by `town` through `'static` references: never moved out, dropped after it.)
    _base: Box<StreetBase<'static>>,
    _source: Box<StreetSource<'static>>,
    pub(super) _owned: Box<Source>,
    /// The world the layout was made of (the base borrows it) and the world now (`set_world`).
    _first: Rc<WorldStructure>,
    pub(super) now: Rc<WorldStructure>,
    pub(super) key: String,
}

impl Layout {
    /// `previous`: the layout before, of another town on the same land, whose plans this one takes over where it
    /// plans just as it did (`TownStreet::new`'s `previous`).
    pub(super) fn new(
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

    pub(super) fn set_world(&mut self, world: Rc<WorldStructure>) {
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
pub(super) type Panes = (Vec<Vertex>, Vec<u32>);

/// A chunk as planned for a focus: its parts by draw name (None: let go while it was not drawn), its window glass,
/// the focus lot's own and its instances.
pub(super) struct Planned {
    pub(super) key: String,
    pub(super) parts: Option<Vec<(String, Part)>>,
    pub(super) bytes: usize,
    pub(super) drawn_at: u64,
    /// The neighbours' houses' wall boxes (x0, z0, x1, z1) and panes (lit while someone is up: `set_up`), and the
    /// buildings drawn closed with theirs.
    pub(super) homes: Vec<([f64; 4], Panes)>,
    pub(super) buildings: Vec<(TownBuilding, Vec<Panes>)>,
    pub(super) batches: Vec<(String, Vec<Inst>)>,
    pub(super) lot: Option<LotShare>,
}

/// The viewed lot's own share: its parts, and its porches' lamps by the look bits of the wall each goes with.
#[derive(Default)]
pub(super) struct LotShare {
    pub(super) parts: Vec<Part>,
    pub(super) porches: Vec<(u32, Vec<Part>)>,
    /// Its ground in the chunk (its paths, the town's paving on it), in the street's frame: hidden with the rest while
    /// its basement is in view, as the lot's own ground.
    pub(super) ground: Vec<(Part, u32)>,
}

/// A pane set: where its vertices are in its group's pane mesh, and whether they are in the lit glass now.
pub(super) struct PaneSet {
    pub(super) first: u32,
    pub(super) vertices: Vec<Vertex>,
    pub(super) lit: bool,
}

/// A building drawn closed, its sets of panes (their indices in the group's `sets`).
pub(super) struct Lights {
    pub(super) building: TownBuilding,
    pub(super) sets: Vec<usize>,
}

/// A draw group as planned: its chunks' parts merged by draw name, its panes, its models' copies.
pub(super) struct GroupPlan {
    /// The member chunks' keys: the group is made again when they change.
    pub(super) key: String,
    /// Its chunks and the keys of their plans (whose parts `upload` merges by draw name), the draw names in order
    /// (what each part is drawn with).
    pub(super) members: Vec<(i64, String)>,
    pub(super) names: Vec<String>,
    /// The pane mesh: every set after another (homes, then the buildings' sets).
    pub(super) pane_indices: Vec<u32>,
    pub(super) sets: Vec<PaneSet>,
    /// The homes' sets and their wall boxes.
    pub(super) homes: Vec<(usize, [f64; 4])>,
    pub(super) lights: Vec<Lights>,
    /// (model key, its copies' matrices, it casts).
    pub(super) models: Vec<(String, Vec<[f32; 16]>, bool)>,
    pub(super) centre: [f64; 2],
    pub(super) bytes: usize,
}

/// A group on the lot's GPU core: its region, meshes and instances.
pub(super) struct OnGpu {
    pub(super) region: u32,
    pub(super) key: String,
    pub(super) added: Added,
    pub(super) glows: Vec<u32>,
    pub(super) pools: Vec<u32>,
    pub(super) panes: Option<u32>,
    /// Per model its near and far copies' instances (far empty without a far version).
    pub(super) models: Vec<(Vec<u32>, Vec<u32>)>,
    /// The same copies in the town's region (`Street::town_models`), drawn in their stead in the full town view.
    pub(super) twins: Vec<(Vec<u32>, Vec<u32>)>,
    /// Per model, whether it is drawn group by group (`Street::regroup`): its far copies far off, else never.
    pub(super) grouped: Vec<bool>,
    /// Per model, where each copy stands as drawn (`FAR_EYE`).
    pub(super) at: Vec<Vec<[f32; 3]>>,
    /// The small things' copies (`SMALL_PROP`), near and far, and their twins: hidden from the full town view.
    pub(super) small: Vec<u32>,
    pub(super) small_twins: Vec<u32>,
    pub(super) far_now: bool,
    pub(super) shown: bool,
    /// Its cut meshes, whole or square by square (`Street::join`).
    pub(super) cut: Cut,
    /// Its opaque meshes as the town's parts take them.
    pub(super) kept: Vec<Kept>,
}

/// The far LOD's mesh of a group (the houses of its chunks not streamed in).
pub(super) struct FarGroup {
    pub(super) key: String,
    pub(super) region: u32,
    pub(super) added: Added,
    pub(super) centre: [f64; 2],
    pub(super) shown: bool,
}

/// The viewed lot's share on the GPU: its region, what was added, its glows and pools, its porches' lamps.
pub(super) struct LotOnGpu {
    pub(super) region: u32,
    pub(super) added: Added,
    /// The other lots' gates, in a region the whole town's size: what was added, and their mesh whole or square by
    /// square.
    pub(super) gates: Option<(u32, Added, Cut)>,
    pub(super) glows: Vec<u32>,
    pub(super) pools: Vec<u32>,
    pub(super) porches: Vec<(u32, Vec<u32>)>,
    /// The gates' leaves, the lot's own and the other lots', that swing (`swing_gates`).
    pub(super) swings: Vec<Swing>,
}
