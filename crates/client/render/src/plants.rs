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
//! The trees' impostors (`pc/impostors.ts`, `frameImpostors`): `reserve_cards` gives each tree model a material row
//! and four layers of the lot's cards' array; `attach` gives every tree copy a card instance beside its meshes,
//! hidden; `start_bake` and `bake` draw each model's pictures on the GPU with the plants' own rows, a step a frame
//! (`bake.rs`, `cards.rs`). In the town view `frame` shows a model's cards in a square and hides its trees there once
//! the square, less its reach, is `SWITCH` m from the eye (a `Cell`: the TS's `woodsCells`, a model's draws a
//! square) and the model's card is baked; out of it no card is shown, as the TS shows none there.

pub mod bake;
pub mod cards;

use crate::device::Gpu;
use crate::frame::Diag;
use crate::gpu::instances::{InstanceRow, flags};
use crate::lot::{self, Kind, Lot, Scene, Surface};
use crate::pipelines::{Layouts, Set};
use client_base::protocol_world::WorldStructure;
use client_base::quality::QualitySettings;
use client_scene::nature::{LandscapeLayout, LawnMask, Matrix, Woods, hide_lawn, lawn_layer};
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
    /// The template's box (the model's space) and the triangles of its heaviest mesh (`lot::mesh_triangles`).
    pub bounds: ([f32; 3], [f32; 3]),
    pub triangles: usize,
}

/// A tree model's copies in one square (`pc/nature.ts` `WoodsCell`): the middle of the box round them and its reach
/// across (as drawn), their trees' instances and their cards'.
#[derive(Clone, Debug)]
pub struct Cell {
    pub square: u32,
    pub centre: [f64; 3],
    pub reach: f64,
    pub trees: Vec<u32>,
    pub cards: Vec<u32>,
    /// Its model's card (`Plants::cards`).
    pub card: usize,
    /// Whether its trees and its cards are hidden, as the instances were last told.
    pub hidden: (bool, bool),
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
    /// The tree models' cards (`reserve_cards`), and once attached their copies by square.
    pub cards: Vec<CardModel>,
    pub cells: Vec<Cell>,
    /// What bakes the cards (`start_bake`), until every one is in.
    baker: Option<bake::Baker>,
    /// Instances placed (`attach`): a copy's meshes and its card.
    pub instances: usize,
    /// The instances kept out of sight where the ground is dug away (`dig`).
    dug: Vec<u32>,
    /// The instances the lawn's mask hides for good (in no square: taken off with the rest, `take_off`).
    lawn_hidden: Vec<u32>,
    /// The menus' town: every tree whole, no cards (`nature.ts` frames its impostors in the game's town view alone,
    /// `frameImpostors`; the overview draws the plants whole).
    pub whole: bool,
}

/// A tree model's card: its key, its material slot, its place among the scene's cards, the template it is baked
/// from and that template's box, its sphere in the model's space (round the card, however the bake frames it), and
/// whether its pictures are in (`bake`): until then its trees are drawn.
#[derive(Clone, Debug)]
pub struct CardModel {
    pub key: String,
    pub slot: u16,
    pub place: usize,
    pub template: usize,
    pub bounds: ([f32; 3], [f32; 3]),
    pub sphere: [f32; 4],
    pub baked: bool,
}

/// The woods' rocks: no impostor (`pc/nature.ts` `ROCK`).
pub const ROCK: &str = "model.rock";

/// From this far from the eye (m) a square's trees are drawn as their cards in the town view
/// (`IMPOSTOR.switchDistance`).
pub const SWITCH: f64 = 250.0;
/// A model's copies are drawn square by square, and so have cards, from this many triangles of a mesh over them all
/// (`shared/nature.ts` `SPLIT_TRIANGLES`, `splitsByGroup`).
pub const SPLIT_TRIANGLES: usize = 36_000;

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
            far: [quality.open_world.woods_far, quality.open_world.flowers_far],
            casts: quality.landscape_shadows,
            datum,
            region: None,
            framed: None,
            cards: Vec::new(),
            cells: Vec::new(),
            baker: None,
            instances: 0,
            dug: Vec::new(),
            lawn_hidden: Vec::new(),
            whole: false,
        };
        let mut squares: HashMap<(String, u8), u32> = HashMap::new();
        plants.add_woods(&layout.woods(), &off, &mut squares);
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

    /// A copy of plants as `new` made them (no templates, cards or GPU yet), for another lot on the same land and
    /// lawn, drawn lowered by its `datum`: what `new` would make for it.
    pub fn unattached(&self, datum: f64) -> Plants {
        Plants {
            batches: self.batches.clone(),
            squares: self.squares.clone(),
            far: self.far,
            casts: self.casts,
            datum,
            region: None,
            framed: None,
            cards: Vec::new(),
            cells: Vec::new(),
            baker: None,
            instances: 0,
            dug: Vec::new(),
            lawn_hidden: Vec::new(),
            whole: self.whole,
        }
    }

    /// The woods' models as batches (those of a part `off` leaves out not).
    fn add_woods(
        &mut self,
        woods: &Woods,
        off: &dyn Fn(Part) -> bool,
        squares: &mut HashMap<(String, u8), u32>,
    ) {
        for (bucket, part) in [(&woods.near, Part::Woods), (&woods.far, Part::FarWoods)] {
            if off(part) {
                continue;
            }
            for (key, list) in bucket {
                let square = |m: &Matrix| woods.sectors.sector(f64::from(m[12]), f64::from(m[14]));
                let lod = u8::from(part == Part::FarWoods);
                self.add(key, lod, part, list.clone(), squares, square);
            }
        }
    }

    /// The woods grown again where box `bx` (m; None: everywhere) reaches, on `layout`'s land as shaped (a land stroke
    /// done in the game: `woods_again`): every copy taken off `lot`, the woods laid out again, the flowers kept as
    /// they were; each model drawn by the template it had, the cards kept (baked once); all placed again.
    /// shortcut: a model the land had no copy of before (none of its template made) is not drawn until the lot is made
    /// again; the dug-away ground's copies show until the storey is chosen again (`dig`).
    pub fn woods_again(
        &mut self,
        lot: &mut Lot,
        gpu: &Gpu,
        layout: &mut LandscapeLayout,
        bx: Option<[f64; 4]>,
        diag: Diag,
    ) {
        let region = self.take_off(lot);
        self.dug.clear();
        let old = std::mem::take(&mut self.batches);
        let old_squares = std::mem::take(&mut self.squares);
        let mut squares: HashMap<(String, u8), u32> = HashMap::new();
        let off = |part: Part| {
            diag.has("nonature")
                || diag.has(if part == Part::Woods {
                    "nowoods"
                } else {
                    "nofarwoods"
                })
        };
        self.add_woods(&layout.woods_again(bx).0, &off, &mut squares);
        for b in &mut self.batches {
            if let Some(o) = old.iter().find(|o| o.key == b.key && o.lod == b.lod) {
                (b.template, b.bounds, b.triangles) = (o.template, o.bounds, o.triangles);
            }
        }
        // (The flowers as they were, each square of theirs again.)
        let mut moved: HashMap<u32, u32> = HashMap::new();
        for mut b in old.into_iter().filter(|b| b.part == Part::Flowers) {
            for s in &mut b.square {
                *s = *moved.entry(*s).or_insert_with(|| {
                    let o = &old_squares[*s as usize];
                    self.squares.push(Square {
                        shown: true,
                        ids: Vec::new(),
                        casts: false,
                        ..o.clone()
                    });
                    (self.squares.len() - 1) as u32
                });
            }
            self.batches.push(b);
        }
        self.instances = 0;
        self.attach_in(lot, gpu, region);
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
                *squares
                    .entry((name.clone(), part as u8))
                    .or_insert_with(|| {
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
            bounds: ([0.0; 3], [0.0; 3]),
            triangles: 0,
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

    /// The template (`scene`'s) model `key` at level `lod` is drawn by.
    pub fn set_template(&mut self, key: &str, lod: u8, template: usize, scene: &Scene) {
        let bounds = scene.bounds(template);
        let triangles = lot::mesh_triangles(&scene.templates[template]);
        for b in self
            .batches
            .iter_mut()
            .filter(|b| b.key == key && b.lod == lod)
        {
            (b.template, b.bounds, b.triangles) = (Some(template), bounds, triangles);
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

    /// The tree models that have a card (`reserve_cards`): every woods model but the rocks, once.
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

    /// A card for every tree model (`card_keys`), before the lot is made of `scene`: a material slot of its own and
    /// its place among the scene's cards (four layers of the lot's cards' array), baked from the model's full
    /// version where the woods have one, else its far one (`nature.ts`'s `bakeFrom`).
    pub fn reserve_cards(&mut self, scene: &mut Scene) {
        for key in self.card_keys() {
            let of = |lod: u8| {
                self.batches
                    .iter()
                    .find(|b| b.key == key && b.lod == lod)
                    .and_then(|b| b.template)
            };
            let Some(template) = of(0).or_else(|| of(1)) else {
                continue;
            };
            let bounds = scene.bounds(template);
            let (middle, half) = cards::loose(bounds.0, bounds.1);
            scene.surfaces.push(Surface {
                flags: lot::mat::CARD,
                ..Surface::plain(0.9, 0.0)
            });
            let slot = (scene.surfaces.len() - 1) as u16;
            let [e0, e1] = cards::ELEVATIONS;
            // (Its size once baked: `bake::Baker` writes it.)
            scene.cards.push((slot, [0.0, 0.0, e0, e1]));
            self.cards.push(CardModel {
                key,
                slot,
                place: scene.cards.len() - 1,
                template,
                bounds,
                // (The first framing's card and a tenth: the bake's own framing is within it.)
                sphere: [0.0, middle, 0.0, half * std::f32::consts::SQRT_2 * 1.1],
                baked: false,
            });
        }
    }

    /// Starts baking the cards that stand somewhere (`attach`ed to `lot`, whose pipelines are `set`'s): `bake` goes on
    /// with it each frame.
    pub fn start_bake(&mut self, gpu: &Gpu, layouts: &Layouts, set: &Set, lot: &Lot) {
        let jobs: Vec<bake::Job> = self
            .cards
            .iter()
            .enumerate()
            .filter(|(i, c)| !c.baked && self.cells.iter().any(|cell| cell.card == *i))
            .map(|(_, c)| bake::Job {
                card: c.place,
                slot: c.slot,
                template: c.template,
                bounds: c.bounds,
            })
            .collect();
        self.baker = (!jobs.is_empty()).then(|| bake::Baker::new(gpu, layouts, set, lot, jobs));
    }

    /// Cards still being baked.
    pub fn baking(&self) -> usize {
        self.baker.as_ref().map_or(0, bake::Baker::left)
    }

    /// A frame's steps of the cards' bake (`bake::Baker::step`): one, then more while `more()` says so and the next
    /// does not wait on the GPU, several cards drawn at once (a town made behind a panel: U-07T). Some: the last card is in, after so many ms of this
    /// thread in all and at most in one step.
    pub fn bake(
        &mut self,
        gpu: &Gpu,
        lot: &mut Lot,
        more: &mut dyn FnMut() -> bool,
    ) -> Option<(f64, f64)> {
        let baker = self.baker.as_mut()?;
        // (Asked for more: several cards drawn at once too.)
        let wide = more();
        loop {
            if let Some(place) = baker.step(gpu, lot, wide) {
                for c in self.cards.iter_mut().filter(|c| c.place == place) {
                    c.baked = true;
                }
            }
            if baker.left() == 0 || baker.waiting(wide) || !more() {
                break;
            }
        }
        if baker.left() > 0 {
            return None;
        }
        self.baker.take().map(|b| b.busy_ms)
    }

    /// Every copy placed in `lot` (whose scene made the templates): a region of its own, an instance a mesh of a
    /// copy, square by square (a square is a run of rows); the squares' middles.
    /// The copies standing inside `rect` (x0, z0, x1, z1, game space; None: nowhere) kept out of sight, whatever the
    /// squares' and cells' own showing says meanwhile: the ground dug away over a basement in view (`applyDig`: the
    /// woods and the flowers are the landscape's).
    pub fn dig(&mut self, lot: &mut Lot, rect: Option<[f32; 4]>) {
        let was = !self.dug.is_empty();
        for id in self.dug.drain(..) {
            lot.core.instances.set_veiled(id, false);
        }
        if let Some([x0, z0, x1, z1]) = rect {
            let ids = (self.squares.iter().flat_map(|s| &s.ids))
                .chain(self.cells.iter().flat_map(|c| &c.cards));
            for &id in ids {
                let [x, _, z] = lot.core.instances.get(id).point([0.0; 3]);
                if x > x0 && x < x1 && z > z0 && z < z1 {
                    lot.core.instances.set_veiled(id, true);
                    self.dug.push(id);
                }
            }
        }
        if was || !self.dug.is_empty() {
            lot.sun.moved(false);
        }
    }

    pub fn attach(&mut self, lot: &mut Lot, gpu: &Gpu) {
        self.attach_in(lot, gpu, None);
    }

    /// `attach`, in region `kept` (emptied, `take_off`) if given, else a new one.
    fn attach_in(&mut self, lot: &mut Lot, gpu: &Gpu, kept: Option<u32>) {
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
        let mut boxes = vec![
            [
                f64::INFINITY,
                f64::INFINITY,
                f64::NEG_INFINITY,
                f64::NEG_INFINITY
            ];
            self.squares.len()
        ];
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
        // The card, shared by every model (a card's picture is its material row's; no vertices of its own:
        // `impostor.wgsl` makes the quad from the vertex index), its sphere holding every model's.
        let mid =
            self.cards.iter().map(|c| c.sphere[1]).sum::<f32>() / self.cards.len().max(1) as f32;
        let reach = self
            .cards
            .iter()
            .fold(0f32, |r, c| r.max((c.sphere[1] - mid).abs() + c.sphere[3]));
        let card =
            lot.core
                .meshes
                .add_pulled(gpu, &[0, 1, 2, 3, 4, 5], 0, [0.0, mid, 0.0, reach], true);
        // A model's copies have cards where the TS draws them square by square (`instanced`: more than one square,
        // and a mesh heavy enough over all its copies); its cells by square.
        let mut cell_of: HashMap<(usize, u32), usize> = HashMap::new();
        let carded: Vec<Option<usize>> = self
            .batches
            .iter()
            .map(|b| {
                let at = self.cards.iter().position(|c| c.key == b.key)?;
                let squares = b
                    .square
                    .iter()
                    .collect::<std::collections::HashSet<_>>()
                    .len();
                (card.is_some() && squares > 1 && b.triangles * b.matrices.len() >= SPLIT_TRIANGLES)
                    .then_some(at)
            })
            .collect();
        self.cells.clear();
        let mut highs: Vec<f64> = Vec::new();
        let centre: [f32; 3] = std::array::from_fn(|k| (lo[k] + hi[k]) / 2.0);
        let half = (0..3).map(|k| (hi[k] - lo[k]).powi(2)).sum::<f32>().sqrt() / 2.0;
        let sphere = [centre[0], centre[1], centre[2], half + reach];
        let region = match kept {
            Some(r) => {
                lot.core.draws.set_sphere(r, sphere);
                r
            }
            None => lot.core.draws.add_region(sphere),
        };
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
            let ids = lot::place(
                &mut lot.core,
                region,
                &lot.meshes[batch.template.expect("placed")],
                rows(&batch.matrices[i]),
                f,
                (u32::MAX, 0),
            );
            self.instances += ids.len();
            let sq = &mut self.squares[s as usize];
            sq.casts |= casts;
            casting |= casts;
            // (A copy the lawn hides stays hidden whatever its square does.)
            if batch.hidden[i] {
                self.lawn_hidden.extend(ids);
                continue;
            }
            let (Some(model), Some(card)) = (carded[b], card) else {
                sq.ids.extend(ids);
                continue;
            };
            // Its card, beside it, hidden (casting nothing; its material row in `extra`'s high bits), and its cell:
            // the box round the cell's copies of the model's box, as drawn (`Instances.updateBox`).
            let row = rows(&batch.matrices[i]);
            let f = (f & !flags::CASTS_SUN) | flags::HIDDEN;
            let extra = u32::from(self.cards[model].slot) << 16;
            let cards = lot::place(
                &mut lot.core,
                region,
                &[(card, Kind::Impostor)],
                row,
                f,
                (u32::MAX, extra),
            );
            self.instances += cards.len();
            let at = *cell_of.entry((b, s)).or_insert_with(|| {
                self.cells.push(Cell {
                    square: s,
                    centre: [f64::INFINITY; 3],
                    reach: f64::NEG_INFINITY,
                    trees: Vec::new(),
                    cards: Vec::new(),
                    card: model,
                    hidden: (false, true),
                });
                highs.extend([f64::NEG_INFINITY; 3]);
                self.cells.len() - 1
            });
            let cell = &mut self.cells[at];
            cell.trees.extend(ids);
            cell.cards.extend(cards);
            // (Until every copy is in: `centre` the box's low corner, `reach` and the next three its high one.)
            let placed = InstanceRow::new(row, 0, 0);
            let (lo, hi) = batch.bounds;
            for k in 0..8 {
                let p = placed.point(std::array::from_fn(|c| {
                    if k >> c & 1 == 1 { hi[c] } else { lo[c] }
                }));
                for c in 0..3 {
                    cell.centre[c] = cell.centre[c].min(f64::from(p[c]));
                    highs[at * 3 + c] = highs[at * 3 + c].max(f64::from(p[c]));
                }
            }
        }
        for (cell, hi) in self.cells.iter_mut().zip(highs.as_chunks::<3>().0) {
            let lo = cell.centre;
            cell.centre = std::array::from_fn(|c| (lo[c] + hi[c]) / 2.0);
            cell.reach = ((hi[0] - lo[0]) / 2.0).hypot((hi[2] - lo[2]) / 2.0);
        }
        self.region = Some(region);
        self.framed = None;
        if casting {
            lot.sun.moved(false);
        }
        lot.touch();
    }

    /// Every copy taken off `lot` (the woods grown again on a shaped land: a new `Plants` is attached in their place).
    /// shortcut: the region stays, empty; grow again in place (`regrow`'s box) once a stroke's cost is felt.
    pub fn detach(&mut self, lot: &mut Lot) {
        self.take_off(lot);
    }

    /// The datum taken on (`d`: the viewed lot's pad moved, `applyDatum`): the copies drawn that much lower from now on,
    /// those drawn now moved down with them.
    pub fn set_datum(&mut self, lot: &mut Lot, d: f64) {
        let dy = (self.datum - d) as f32;
        self.datum = d;
        let ids: Vec<u32> = (self.squares.iter().flat_map(|s| &s.ids))
            .chain(
                self.cells
                    .iter()
                    .flat_map(|c| c.trees.iter().chain(&c.cards)),
            )
            .chain(&self.lawn_hidden)
            .copied()
            .collect();
        lot.lift(false, &ids, dy);
        lot.touch();
    }

    /// Every copy taken off `lot`, its region emptied (and given back, for `attach_in`).
    fn take_off(&mut self, lot: &mut Lot) -> Option<u32> {
        let region = self.region.take()?;
        lot.core.draws.empty(region);
        let ids = (self.squares.iter().flat_map(|s| &s.ids))
            .chain(
                self.cells
                    .iter()
                    .flat_map(|c| c.trees.iter().chain(&c.cards)),
            )
            .chain(&self.lawn_hidden);
        for &id in ids {
            lot.core.instances.remove(id);
        }
        self.lawn_hidden.clear();
        lot.sun.moved(false);
        lot.touch();
        Some(region)
    }

    /// Each frame: the squares shown by their distance from the camera's target (`x`, `z`, game space): a woods
    /// square within `far[0]` (every one in the town view, `town`), a flowers' one within `far[1]`; chosen again once
    /// the target moved half a metre or the town view came or went (`frameLevels`). And in the town view, by the
    /// `eye` (as drawn), each cell's trees or its cards (`frameImpostors`). Whether anything changed.
    pub fn frame(&mut self, lot: &mut Lot, (x, z): (f64, f64), eye: [f64; 3], town: bool) -> bool {
        if self.region.is_none() {
            return false;
        }
        let (mut changed, mut casters) = (false, false);
        let framed =
            matches!(self.framed, Some((fx, fz, ft)) if ft == town && (fx - x).hypot(fz - z) < 0.5);
        if !framed {
            self.framed = Some((x, z, town));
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
        }
        for cell in &mut self.cells {
            let d = (0..3)
                .map(|k| (cell.centre[k] - eye[k]).powi(2))
                .sum::<f64>()
                .sqrt();
            let far = town && !self.whole && self.cards[cell.card].baked && d - cell.reach > SWITCH;
            let sq = &self.squares[cell.square as usize];
            let hidden = (!sq.shown || far, !sq.shown || !far);
            if hidden == cell.hidden {
                continue;
            }
            if hidden.0 != cell.hidden.0 {
                lot.set_hidden(&cell.trees, hidden.0);
                casters |= sq.casts;
            }
            if hidden.1 != cell.hidden.1 {
                lot.set_hidden(&cell.cards, hidden.1);
            }
            cell.hidden = hidden;
            changed = true;
        }
        if casters {
            lot.sun.moved(false);
        }
        changed
    }
}

#[cfg(test)]
mod tests;
