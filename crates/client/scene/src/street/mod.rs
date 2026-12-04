//! The street (S-06, RUST-PLAN.md 8.3): the town outside the viewed lot as the game and the menus draw it, engine-free, a
//! port of `render/shared/{street,buildingDress,townBuildings,fences,shownFences,signals,gardenPools}.ts` and of
//! `game/gardenFences.ts`'s `townFences` (`garden_fences`). `TownStreet` lays the town out once and plans it per 64 m
//! chunk for a focus lot (`ChunkPlan`); the renderer (R-17) draws the plans. No GPU code.

// The TS's own literals (`6.28`, not TAU: the turns it gives), its nested ifs and its tuple-shaped caches, kept.
#![allow(
    clippy::approx_constant,
    clippy::collapsible_if,
    clippy::type_complexity
)]

pub mod building_dress;
pub mod decks;
pub mod fences;
pub mod furniture;
pub mod garden_fences;
pub mod garden_pools;
pub mod painter;
pub mod panes;
pub mod plan;
pub mod shown_fences;
pub mod signals;
pub mod town_buildings;

#[cfg(test)]
mod tests;

use crate::geometry::{EASE, Geo};
use crate::house::{SilhouettePlan, SilhouetteSpec};
use crate::model_entry::StandIn;
use client_base::chunks::{FNV_OFFSET, hash_numbers, hash_string};
use client_base::protocol_world::WorldStructure;
use client_base::storeys::StoreyLayout;
use painter::Painter;

pub use crate::roads::street_ground::GroundLayer;
pub use plan::{NO_FOCUS, StreetBase, TownStreet, lot_dresses};
pub use town_buildings::TownBuilding;

/// A thin instance: x, z, scale across, scale up, yaw, and how high it stands (a thing on a top; None: left out, as the
/// TS's five-number instance).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Inst {
    pub x: f64,
    pub z: f64,
    pub s: f64,
    pub sy: f64,
    pub yaw: f64,
    pub y: Option<f64>,
}

impl Inst {
    pub fn new(x: f64, z: f64, s: f64, sy: f64, yaw: f64) -> Inst {
        Inst {
            x,
            z,
            s,
            sy,
            yaw,
            y: None,
        }
    }
    pub fn with_y(self, y: f64) -> Inst {
        Inst { y: Some(y), ..self }
    }
    /// How high it stands (0 if left out).
    pub fn height(&self) -> f64 {
        self.y.unwrap_or(0.0)
    }
    /// `dy` m higher (the TS's `lifted`).
    pub fn lifted(self, dy: f64) -> Inst {
        if dy != 0.0 {
            self.with_y(self.height() + dy)
        } else {
            self
        }
    }
    /// Its numbers as the TS's array has them (five, or six with a height).
    pub fn values(&self) -> Vec<f64> {
        let mut v = vec![self.x, self.z, self.s, self.sy, self.yaw];
        if let Some(y) = self.y {
            v.push(y);
        }
        v
    }
}

/// Model keys of the thin-instanced foliage, in the batches' order.
pub const FOLIAGE: [&str; 3] = ["model.bush", "model.street.flowers", "model.hedge"];
pub const BUSH: usize = 0;
pub const FLOWERS: usize = 1;
pub const HEDGE: usize = 2;

/// Whether a model the street instances casts the sun's shadows.
pub fn casts_shadow(key: &str) -> bool {
    key != FOLIAGE[BUSH] && key != FOLIAGE[FLOWERS]
}

/// What a placed object looks like and how big it is (the game's content), for the things on other lots.
#[derive(Clone, Debug, PartialEq)]
pub struct ObjectLook {
    pub model: String,
    pub footprint: [f64; 2],
    pub stand_in: StandIn,
}

/// What `TownStreet` needs to know of the game (see the TS's `StreetSource`).
pub struct StreetSource<'a> {
    /// Whether the manifests have model `key` (a missing one is left out).
    pub has: &'a dyn Fn(&str) -> bool,
    /// Model `key`'s manifest `vary` (0: none).
    pub vary: &'a dyn Fn(&str) -> f64,
    /// Neighbours' windows glow only while someone is up in there.
    pub lived: bool,
    /// The outdoor things of the lots outside the viewed one.
    pub look: Option<&'a dyn Fn(&str) -> Option<ObjectLook>>,
    /// Also the ground layers (the road, garden paths, fields; the game's street).
    pub ground: bool,
    /// The content's fence styles.
    pub fence_styles: &'a [client_base::content_types_b::FenceStyleDef],
}

/// An ordered map of instanced models (a JS `Map<string, Inst[]>`: insertion order is the draw order).
pub type Batches = Vec<(String, Vec<Inst>)>;

/// The list of model `key` in `batches`, added (at the end) if it isn't there.
pub fn batch<'b>(batches: &'b mut Batches, key: &str) -> &'b mut Vec<Inst> {
    let i = match batches.iter().position(|(k, _)| k == key) {
        Some(i) => i,
        None => {
            batches.push((key.to_string(), Vec::new()));
            batches.len() - 1
        }
    };
    &mut batches[i].1
}

/// The list of model `key` in `batches`, if there is one.
pub fn batch_of<'b>(batches: &'b Batches, key: &str) -> Option<&'b Vec<Inst>> {
    batches.iter().find(|(k, _)| k == key).map(|(_, l)| l)
}

/// What a part of the street writes: the plain-finish props, lamp glass, pools, contact shadows, sidewalks, instances.
#[derive(Clone)]
pub struct Parts {
    pub props: Painter,
    pub glow: Painter,
    pub pools: Geo,
    pub shadows: Geo,
    pub walk: Geo,
    pub plants: [Vec<Inst>; 3],
    pub things: Batches,
}

impl Default for Parts {
    fn default() -> Self {
        Parts::new()
    }
}

impl Parts {
    pub fn new() -> Parts {
        let mut props = Geo::new();
        props.easing(EASE);
        let mut shadows = Geo::new();
        shadows.color("#000000", 1.0);
        Parts {
            props: Painter::new(props),
            glow: Painter::new(Geo::new()),
            pools: Geo::new(),
            shadows,
            walk: Geo::new(),
            plants: [Vec::new(), Vec::new(), Vec::new()],
            things: Vec::new(),
        }
    }

    /// Model `key` at (x, z) (on `ground` there, if given), if the manifests have it.
    #[allow(clippy::too_many_arguments)]
    pub fn put(
        &mut self,
        has: &dyn Fn(&str) -> bool,
        ground: Option<&dyn Fn(f64, f64) -> f64>,
        key: &str,
        x: f64,
        z: f64,
        yaw: f64,
        s: f64,
        sy: f64,
        y: f64,
    ) {
        if !has(key) {
            return;
        }
        let y = y + ground.map_or(0.0, |g| g(x, z));
        let i = Inst::new(x, z, s, sy, yaw);
        batch(&mut self.things, key).push(if y != 0.0 { i.with_y(y) } else { i });
    }

    /// The contact shadows laid over the ground, once all are written.
    pub fn drape(&mut self, ground: Option<&dyn Fn(f64, f64) -> f64>) {
        if let Some(g) = ground {
            self.shadows.drape(g);
        }
    }

    /// A hash of what was written.
    pub fn signature(&self) -> u32 {
        let mut h = hash_numbers(self.props.geo.pos(), FNV_OFFSET);
        h = hash_numbers(self.glow.geo.pos(), h);
        h = hash_numbers(self.pools.pos(), h);
        h = hash_numbers(self.shadows.pos(), h);
        for list in &self.plants {
            h = hash_numbers(&flat(list), h);
        }
        for (k, list) in &self.things {
            h = hash_numbers(&flat(list), hash_string(k, h));
        }
        h
    }
}

/// Instances' numbers in a row (the TS's `list.flat()`).
pub fn flat(list: &[Inst]) -> Vec<f64> {
    list.iter().flat_map(|i| i.values()).collect()
}

/// The viewed lot's own share (see the TS's `StreetPlan.lot`): its garage and porch, their lamps; the porches' lamps apart.
#[derive(Clone)]
pub struct LotPlan {
    pub silhouettes: SilhouettePlan<'static>,
    pub props: Geo,
    pub glow: Geo,
    pub pools: Geo,
    pub porches: Vec<PorchLamps>,
}

/// A porch's lamps, with the cutaway's look bits of the wall they go with.
#[derive(Clone)]
pub struct PorchLamps {
    pub look: u32,
    pub props: Geo,
    pub glow: Geo,
    pub pools: Geo,
}

/// One stream chunk of the street, as planned for a focus lot (see the TS's `ChunkPlan`).
pub struct ChunkPlan {
    pub id: f64,
    pub key: String,
    pub silhouettes: SilhouettePlan<'static>,
    pub specs: Vec<SilhouetteSpec<'static>>,
    pub walk: Geo,
    pub props: Geo,
    pub glow: Geo,
    pub pools: Geo,
    pub shadows: Geo,
    pub lot: Option<LotPlan>,
    pub batches: Batches,
    pub ground: Vec<GroundLayer>,
    /// The viewed lot's own ground (its focus chunk's): its paths and fields, the town's paving on it.
    pub lot_ground: Vec<GroundLayer>,
    /// What the menus' town draws in the stead of the layers of `ground` and `lot_ground` of the same names, as the TS's
    /// overview draws them: the garden paths, fields and the town's paving laid flat at their heights over the datum
    /// (`pathLayers`, `pavingLayers(world, null)`: under the land where it stands higher), the trails in the road's
    /// material (`townRoadMesh`'s surface).
    pub menus_ground: Vec<GroundLayer>,
    pub menus_lot_ground: Vec<GroundLayer>,
    /// The lots' buildings drawn closed in it, and their window glass by set.
    pub buildings: Vec<(TownBuilding, Vec<Geo>)>,
}

/// The street as one plan (`plan_street`, `merge_plans`).
pub struct StreetPlan {
    pub silhouettes: SilhouettePlan<'static>,
    pub specs: Vec<SilhouetteSpec<'static>>,
    pub walk: Geo,
    pub props: Geo,
    pub glow: Geo,
    pub pools: Geo,
    pub shadows: Geo,
    pub lot: Option<LotPlan>,
    pub batches: Vec<(String, Vec<Inst>, bool)>,
    pub footprints: Vec<(String, [f64; 2])>,
    pub stand_ins: Vec<(String, StandIn)>,
}

/// The world's structure as the storeys read it.
pub(crate) fn layout_of(world: &WorldStructure) -> StoreyLayout {
    StoreyLayout {
        depth: world.depth,
        storey_depth: world.storey_depth,
        storeys: world.storeys,
        basement: world.basement,
    }
}

/// An instance's matrix (as `math.rs` composes it) into `out`: at (x, y, z), turned by `yaw`, scaled `s` across and `sy`
/// up (`flat`: not along z, a hedge stretched along its run).
pub fn instance_matrix(item: &Inst, flat: bool, out: &mut [f32]) {
    let q = crate::math::quat_yaw_pitch_roll(item.yaw, 0.0, 0.0);
    let mut m = [0.0; 16];
    crate::math::compose(
        item.s,
        item.sy,
        if flat { 1.0 } else { item.s },
        &q,
        item.x,
        item.height(),
        item.z,
        &mut m,
    );
    for (o, v) in out.iter_mut().zip(m.iter()) {
        *o = *v as f32;
    }
}
