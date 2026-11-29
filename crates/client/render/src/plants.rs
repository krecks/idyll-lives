//! The landscape's plants (RUST-PLAN.md R-15): a big world's woods, orchards, hedgerows and rocks, and the lawn's
//! flowers, drawn through the lot's core with the plants' rows (`wgsl/wind.wgsl`, H-06). The port of `pc/nature.ts`'s
//! `forests`, `plantLawns`, `instanced`, `findSquares` and `frameLevels`; the layout is S-07's (`LandscapeLayout`).
//!
//! `Plants::new` lays them out (`woods`, `lawns`; the flowers under a roof or a thing hidden as `refreshLawn` hides
//! them) and says which model files to make templates of (`models`: a model's full version near the town, its far
//! version further out, as the TS's `lod` 0 and 1). `attach` places every copy as instances of those templates' meshes
//! in a region of its own; `frame` hides the squares past the preset's reach from the camera's target.
//!
//! What the GPU-driven core changes against the TS: one region for all of it and one batch a (model, kind), the cull
//! choosing copy by copy (the TS split a model's heavy meshes into a draw per square so the frustum could leave squares
//! out); the squares past `woodsFar` / `flowersFar` are hidden copy by copy, all of a copy's meshes (the TS left a
//! model's unsplit meshes, bark mostly, drawn whole). The near woods cast the sun's shadow (`landscapeShadows`), the
//! far ones do not, as today.
//!
//! The trees' impostors (`pc/impostors.ts`, `frameImpostors`): `bake_cards` bakes each tree model's pictures on the CPU
//! (`cards`) into a layer of the maps' big array with a material row of its own; `attach` gives every tree copy a
//! card instance beside its meshes, and the LOD chain chooses: the tree's meshes give way to an empty mesh and the
//! card's empty first level to the card from `SWITCH` m from the eye, in the town view only (out of it the chain's
//! distance is never reached, as the TS shows no card there).

pub mod cards;

use crate::assets::ktx2::Ktx2;
use crate::device::{Gpu, wgpu};
use crate::frame::Diag;
use crate::gpu::instances::{InstanceRow, flags};
use crate::lot::{self, Kind, Lot, Scene, Surface};
use std::rc::Rc;
use client_base::protocol_world::WorldStructure;
use client_base::quality::QualitySettings;
use client_scene::nature::{LandscapeLayout, LawnMask, Matrix, hide_lawn, lawn_layer};
use std::collections::HashMap;

/// What a model's copies are (`pc/nature.ts` `NaturePart`, less the grass: R-14's).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// The woods near the town: full models, casting.
    Woods,
    /// The woods further out: far versions, casting nothing.
    FarWoods,
    /// The lawn's flowers.
    Flowers,
}

/// One model's copies at one level (the TS's `Batch`).
#[derive(Clone, Debug)]
pub struct Batch {
    pub key: String,
    /// 0: the full model; 1: its far version (the full one where it has none).
    pub lod: u8,
    pub part: Part,
    pub matrices: Vec<Matrix>,
    /// Each copy's square (`Plants::squares`).
    pub square: Vec<u32>,
    /// Each copy hidden by the lawn's mask (indoors, under a thing).
    pub hidden: Vec<bool>,
    /// The scene's template it is drawn by (`set_template`); None: not made (no file), drawn by nothing.
    pub template: Option<usize>,
}

/// A square of copies (a woods square or a flowers' one): where its middle is, its part, whether it is shown.
#[derive(Clone, Debug)]
pub struct Square {
    pub x: f64,
    pub z: f64,
    pub part: Part,
    pub shown: bool,
    /// The instances of its copies (`attach`), less those the lawn hides.
    pub ids: Vec<u32>,
    /// Some copy of it casts the sun's shadow.
    pub casts: bool,
    /// Drawn at any distance (flowers drawn in one draw in the TS: no `cell`).
    pub always: bool,
}

/// The landscape's plants (see the file's comment).
pub struct Plants {
    pub batches: Vec<Batch>,
    pub squares: Vec<Square>,
    /// The preset's reach (m) from the camera's target: woods' squares past the first and flowers' past the second
    /// are not drawn (`OpenWorldQuality.woodsFar`, `flowersFar`); the town view draws all the woods.
    pub far: [f64; 2],
    /// The near woods cast the sun's shadow (`landscapeShadows`).
    pub casts: bool,
    /// Heights are drawn relative to this (the viewed lot's pad: the ground's `Looks::datum`).
    pub datum: f64,
    region: Option<u32>,
    /// Where the squares were last chosen from (the target's x, z; in the town view).
    framed: Option<(f64, f64, bool)>,
    /// The tree models' cards (`bake_cards`), and once attached the meshes their LOD chains link.
    pub cards: Vec<CardModel>,
    links: Vec<(u32, u32)>,
    /// The chains' distance as last set: the town view's `SWITCH`, else never.
    switch: f32,
    /// Instances placed (`attach`): a copy's meshes and its card.
    pub instances: usize,
}

/// A tree model's card: its key, its material slot, its sphere in the model's space (round the card).
#[derive(Clone, Debug)]
pub struct CardModel {
    pub key: String,
    pub slot: u16,
    pub sphere: [f32; 4],
}

/// The woods' rocks: no impostor (`pc/nature.ts` `ROCK`).
pub const ROCK: &str = "model.rock";

/// From this far from the eye (m) a tree is drawn as its card in the town view (`IMPOSTOR.switchDistance`).
pub const SWITCH: f32 = 250.0;
/// The chains' distance out of the town view: never reached.
const NEVER: f32 = f32::MAX;

/// The mean RGBA (0..1) of a BC7 map: its smallest level's texel.
fn map_mean(file: &Ktx2) -> Option<[f32; 4]> {
    let t = cards::bc7_texel(file.levels.last()?)?;
    Some(t.map(|c| f32::from(c) / 255.0))
}

/// The square of flowers laid out without squares.
const ALWAYS: &str = "*";

impl Plants {
    /// The plants `layout` grows on its land for `world` (whose lawn's flowers `mask` hides), with the preset
    /// `quality`, drawn lowered by `datum`; `?diag=` `nonature`, `nowoods`, `nofarwoods`, `noflowers` leave their
    /// parts out.
    pub fn new(
        layout: &mut LandscapeLayout,
        world: &WorldStructure,
        mask: Option<&LawnMask>,
        quality: &QualitySettings,
        diag: Diag,
        datum: f64,
    ) -> Plants {
        let off = |part: Part| {
            diag.has("nonature")
                || diag.has(match part {
                    Part::Woods => "nowoods",
                    Part::FarWoods => "nofarwoods",
                    Part::Flowers => "noflowers",
                })
        };
        let mut plants = Plants {
            batches: Vec::new(),
            squares: Vec::new(),
            far: [
                quality.open_world.woods_far,
                quality.open_world.flowers_far,
            ],
            casts: quality.landscape_shadows,
            datum,
            region: None,
            framed: None,
            cards: Vec::new(),
            links: Vec::new(),
            switch: NEVER,
            instances: 0,
        };
        let mut squares: HashMap<(String, u8), u32> = HashMap::new();
        let woods = layout.woods();
        for (bucket, part) in [(&woods.near, Part::Woods), (&woods.far, Part::FarWoods)] {
            if off(part) {
                continue;
            }
            for (key, list) in bucket {
                let square =
                    |m: &Matrix| woods.sectors.sector(f64::from(m[12]), f64::from(m[14]));
                let lod = u8::from(part == Part::FarWoods);
                plants.add(key, lod, part, list.clone(), &mut squares, square);
            }
        }
        if !off(Part::Flowers) {
            let lod = layout.growth.lawn_lod;
            for lawn in layout.lawns(world) {
                let first = plants.batches.len();
                // (No cell: one square drawn at any distance, `ALWAYS`.)
                let square = |m: &Matrix| {
                    lawn.cell_of(f64::from(m[12]), f64::from(m[14]))
                        .unwrap_or_else(|| ALWAYS.to_string())
                };
                plants.add(
                    &lawn.key,
                    lod,
                    Part::Flowers,
                    lawn.matrices.clone(),
                    &mut squares,
                    square,
                );
                if let (Some(mask), Some(b)) = (mask, plants.batches.get_mut(first)) {
                    // (`refreshLawn`'s hide on the copies as laid: one layer of all of them.)
                    let all: Vec<usize> = (0..lawn.matrices.len()).collect();
                    let mut layers = [lawn_layer(
                        Vec::<()>::new(),
                        &lawn.matrices,
                        &lawn.tiles,
                        &all,
                        lawn.clear,
                    )];
                    hide_lawn(&mut layers, mask, |_| {});
                    b.hidden = layers[0].hidden.iter().map(|&h| h != 0).collect();
                }
            }
        }
        plants
    }

    /// A model's copies as a batch, each in the square `square` names (squares by part and name).
    fn add(
        &mut self,
        key: &str,
        lod: u8,
        part: Part,
        matrices: Vec<Matrix>,
        squares: &mut HashMap<(String, u8), u32>,
        square: impl Fn(&Matrix) -> String,
    ) {
        if matrices.is_empty() {
            return;
        }
        let ids = matrices
            .iter()
            .map(|m| {
                let at = self.squares.len() as u32;
                let name = square(m);
                *squares.entry((name.clone(), part as u8)).or_insert_with(|| {
                    self.squares.push(Square {
                        x: 0.0,
                        z: 0.0,
                        part,
                        shown: true,
                        ids: Vec::new(),
                        casts: false,
                        always: name == ALWAYS,
                    });
                    at
                })
            })
            .collect();
        self.batches.push(Batch {
            key: key.to_string(),
            lod,
            part,
            hidden: vec![false; matrices.len()],
            matrices,
            square: ids,
            template: None,
        });
    }

    /// The (model key, level) pairs to make templates of, each once, in the order first wanted.
    pub fn models(&self) -> Vec<(String, u8)> {
        let mut out: Vec<(String, u8)> = Vec::new();
        for b in &self.batches {
            if !out.iter().any(|(k, l)| *k == b.key && *l == b.lod) {
                out.push((b.key.clone(), b.lod));
            }
        }
        out
    }

    /// The template (the lot's `Scene`'s) model `key` at level `lod` is drawn by.
    pub fn set_template(&mut self, key: &str, lod: u8, template: usize) {
        for b in self
            .batches
            .iter_mut()
            .filter(|b| b.key == key && b.lod == lod)
        {
            b.template = Some(template);
        }
    }

    /// Copies laid out, and of them drawn (their template made).
    pub fn counts(&self) -> (usize, usize) {
        let all = self.batches.iter().map(|b| b.matrices.len()).sum();
        let drawn = self
            .batches
            .iter()
            .filter(|b| b.template.is_some())
            .map(|b| b.matrices.len())
            .sum();
        (all, drawn)
    }

    /// The tree models a card is baked for (`bake_card`): every woods model but the rocks, once.
    pub fn card_keys(&self) -> Vec<String> {
        let mut keys: Vec<String> = self
            .batches
            .iter()
            .filter(|b| b.part != Part::Flowers && b.key != ROCK && b.template.is_some())
            .map(|b| b.key.clone())
            .collect();
        keys.sort_unstable();
        keys.dedup();
        keys
    }

    /// What `scene`'s material slots show a bake, their maps' means from the maps' files (`maps`).
    pub fn finishes(scene: &Scene, maps: &[(String, Rc<Ktx2>)]) -> Vec<cards::Finish> {
        let mean = |name: &str| {
            maps.iter()
                .find(|(n, _)| n == name)
                .and_then(|(_, f)| map_mean(f))
        };
        scene.surfaces.iter().map(|s| cards::Finish::of(s, &mean)).collect()
    }

    /// Tree model `key`'s card baked from its template in `scene` (the full model where the woods have one, else its
    /// far version, as `nature.ts`'s `bakeFrom`) with the slots' `finishes`: a material slot of `scene` whose albedo is the map
    /// named `card:<key>`, returned with its file for `Lot::new` (None: nothing to bake).
    pub fn bake_card(
        &mut self,
        scene: &mut Scene,
        finishes: &[cards::Finish],
        key: &str,
    ) -> Option<(String, Rc<Ktx2>)> {
        let of = |lod: u8| {
            self.batches
                .iter()
                .find(|b| b.key == key && b.lod == lod)
                .and_then(|b| b.template)
        };
        let template = of(0).or_else(|| of(1))?;
        let card = cards::bake(&scene.templates[template], finishes)?;
        let name = format!("card:{key}");
        let slot = scene.surface(Surface {
            albedo: Some(name.clone()),
            ..Surface::plain(0.9, 0.0)
        });
        let [e0, e1] = cards::ELEVATIONS;
        scene.cards.push((slot, [card.half, card.middle, e0, e1]));
        self.cards.push(CardModel {
            key: key.to_string(),
            slot,
            sphere: [0.0, card.middle, 0.0, card.half * std::f32::consts::SQRT_2],
        });
        let side = cards::SIDE as u32;
        let file = Ktx2 {
            format: wgpu::TextureFormat::Bc7RgbaUnorm,
            width: side,
            height: side,
            levels: card.levels,
        };
        Some((name, Rc::new(file)))
    }

    /// Every copy placed in `lot` (whose scene made the templates): a region of its own, an instance a mesh of a
    /// copy, square by square (a square is a run of rows); the squares' middles.
    pub fn attach(&mut self, lot: &mut Lot, gpu: &Gpu) {
        let mut order: Vec<(u32, usize, usize)> = Vec::new();
        for (b, batch) in self.batches.iter().enumerate() {
            if batch.template.is_some() {
                order.extend(batch.square.iter().enumerate().map(|(i, &s)| (s, b, i)));
            }
        }
        if order.is_empty() {
            return;
        }
        order.sort_unstable();
        let datum = self.datum as f32;
        let rows = |m: &Matrix| {
            let mut r = InstanceRow::rows_of(m);
            r[1][3] -= datum;
            r
        };
        // The region holds them all: the box of their meshes' middles, out to the largest reach.
        let (mut lo, mut hi, mut reach) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3], 0f32);
        let mut boxes = vec![[f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY]; self.squares.len()];
        for &(s, b, i) in &order {
            let batch = &self.batches[b];
            let m = &batch.matrices[i];
            let row = InstanceRow::new(rows(m), 0, 0);
            for &(mesh, _) in &lot.meshes[batch.template.expect("placed")] {
                let sphere = lot.core.meshes.row(mesh).sphere;
                let p = row.point([sphere[0], sphere[1], sphere[2]]);
                for k in 0..3 {
                    lo[k] = lo[k].min(p[k]);
                    hi[k] = hi[k].max(p[k]);
                }
                reach = reach.max(sphere[3] * row.scale2().sqrt());
            }
            let (x, z) = (f64::from(m[12]), f64::from(m[14]));
            let bx = &mut boxes[s as usize];
            *bx = [bx[0].min(x), bx[1].min(z), bx[2].max(x), bx[3].max(z)];
        }
        // The cards' two levels, shared by every model (a card's picture is its material row's): an empty first one
        // whose sphere holds every model's card, and the card (no vertices of its own: `impostor.wgsl` makes the quad
        // from the vertex index); and the empty mesh the trees give way to. The empty ones have no indices: their
        // draws run no vertex (the trees past the switch cost nothing). One batch each.
        let mid = self.cards.iter().map(|c| c.sphere[1]).sum::<f32>() / self.cards.len().max(1) as f32;
        let reach = self.cards.iter().fold(0f32, |r, c| r.max((c.sphere[1] - mid).abs() + c.sphere[3]));
        let sphere = [0.0, mid, 0.0, reach];
        let meshes = &mut lot.core.meshes;
        let end = meshes.add_pulled(gpu, &[], 0, [0.0; 4], true);
        let lead = meshes.add_pulled(gpu, &[], 0, sphere, true);
        let card = meshes.add_pulled(gpu, &[0, 1, 2, 3, 4, 5], 0, sphere, true);
        self.links.clear();
        let mut card_of: HashMap<&str, (u16, u32)> = HashMap::new();
        if let (Some(end), Some(lead), Some(card)) = (end, lead, card) {
            card_of.extend(self.cards.iter().map(|c| (c.key.as_str(), (c.slot, lead))));
            for b in self.batches.iter().filter(|b| card_of.contains_key(b.key.as_str())) {
                for &(mesh, _) in &lot.meshes[b.template.expect("placed")] {
                    if !self.links.contains(&(mesh, end)) {
                        self.links.push((mesh, end));
                    }
                }
            }
            self.links.push((lead, card));
        }
        self.switch = NEVER;
        for &(near, far) in &self.links {
            lot.core.meshes.link(near, far, NEVER);
        }
        let centre: [f32; 3] = std::array::from_fn(|k| (lo[k] + hi[k]) / 2.0);
        let half = (0..3).map(|k| (hi[k] - lo[k]).powi(2)).sum::<f32>().sqrt() / 2.0;
        let region = lot
            .core
            .draws
            .add_region([centre[0], centre[1], centre[2], half + reach]);
        for (sq, bx) in self.squares.iter_mut().zip(&boxes) {
            (sq.x, sq.z) = ((bx[0] + bx[2]) / 2.0, (bx[1] + bx[3]) / 2.0);
        }
        let mut casting = false;
        for &(s, b, i) in &order {
            let batch = &self.batches[b];
            let casts = self.casts && batch.part == Part::Woods;
            let f = flags::SHOWN
                | flags::NO_LAMPS
                | if casts { flags::CASTS_SUN } else { 0 }
                | if batch.hidden[i] { flags::HIDDEN } else { 0 };
            let mut ids = lot::place(
                &mut lot.core,
                region,
                &lot.meshes[batch.template.expect("placed")],
                rows(&batch.matrices[i]),
                f,
                (u32::MAX, 0),
            );
            // Its card, beside it (casting nothing; its material row in `extra`'s high bits).
            if let Some(&(slot, lead)) = card_of.get(batch.key.as_str()) {
                let f = f & !flags::CASTS_SUN;
                let extra = u32::from(slot) << 16;
                let row = rows(&batch.matrices[i]);
                ids.extend(lot::place(&mut lot.core, region, &[(lead, Kind::Impostor)], row, f, (u32::MAX, extra)));
            }
            self.instances += ids.len();
            let sq = &mut self.squares[s as usize];
            sq.casts |= casts;
            casting |= casts;
            // (A copy the lawn hides stays hidden whatever its square does.)
            if !batch.hidden[i] {
                sq.ids.extend(ids);
            }
        }
        self.region = Some(region);
        self.framed = None;
        if casting {
            lot.sun.moved(false);
        }
        lot.touch();
    }

    /// Each frame: the squares shown by their distance from the camera's target (`x`, `z`, game space): a woods
    /// square within `far[0]` (every one in the town view, `town`), a flowers' one within `far[1]`; chosen again once
    /// the target moved half a metre or the town view came or went (`frameLevels`). Whether anything changed.
    pub fn frame(&mut self, lot: &mut Lot, (x, z): (f64, f64), town: bool) -> bool {
        if self.region.is_none() {
            return false;
        }
        if let Some((fx, fz, ft)) = self.framed
            && ft == town
            && (fx - x).hypot(fz - z) < 0.5
        {
            return false;
        }
        self.framed = Some((x, z, town));
        // The trees' cards from `SWITCH` m on in the town view; out of it, never.
        let switch = if town { SWITCH } else { NEVER };
        let switch_changed = switch != self.switch;
        if switch_changed {
            self.switch = switch;
            for &(near, far) in &self.links {
                lot.core.meshes.link(near, far, switch);
            }
            lot.touch();
        }
        let (mut changed, mut casters) = (false, false);
        for sq in self.squares.iter_mut().filter(|s| !s.always) {
            let d = (sq.x - x).hypot(sq.z - z);
            let shown = match sq.part {
                Part::Flowers => d < self.far[1],
                _ => town || d < self.far[0],
            };
            if shown == sq.shown {
                continue;
            }
            sq.shown = shown;
            lot.set_hidden(&sq.ids, !shown);
            changed = true;
            casters |= sq.casts;
        }
        if casters {
            lot.sun.moved(false);
        }
        changed || switch_changed
    }
}

#[cfg(test)]
mod tests;
