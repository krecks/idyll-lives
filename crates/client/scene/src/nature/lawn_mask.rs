//! Where the lawn grows and where it is hidden: a port of the lawn half of web/src/render/shared/nature.ts (S-07).
//!
//! `lawn_mask` hides it indoors and under furniture, `unlawned` keeps it off streets, paths, fields and paving,
//! `BareTiles` puts the two together for the grass and the birds, `hide_lawn` hides the flowers on them, and
//! `lawn_changes` says where any of it could differ between two worlds.

use super::Matrix;
use super::ground_depth;
use crate::ground_shade::{TexelRect, rect_bounds, shade_reach};
use crate::roads::road_meshes::road_tiles;
use crate::roads::town_paving::{PavingWorld, town_paving};
use client_base::protocol_build::{Axis, DiagonalAxis, DoorOrWindow, FenceKind, ObjectPlacement};
use client_base::protocol_world::WorldStructure;
use std::collections::HashMap;
use std::hash::Hash;
use std::rc::Rc;

/// Where the lawn is hidden (`refresh_lawn`): per town tile, and the split tiles' diagonals.
#[derive(Clone, Debug, PartialEq)]
pub struct LawnMask {
    pub width: usize,
    /// 1 indoors or under furniture; on a tile split by a diagonal wall, 2 or 3: only its half 0 or 1 indoors.
    pub hidden: Vec<u8>,
    pub split_axis: HashMap<usize, DiagonalAxis>,
}

/// Lawn flowers as drawn: each instance's original matrix and town tile (-1 outside the town), its matrix as drawn
/// (`shown`) and whether it's hidden.
#[derive(Clone, Debug, PartialEq)]
pub struct LawnLayer<D> {
    /// What draws them (each engine's own).
    pub draws: Vec<D>,
    pub base: Vec<f32>,
    pub shown: Vec<f32>,
    pub tiles: Vec<i32>,
    pub hidden: Vec<u8>,
    /// They are hidden on the tiles next to a hidden one too (a house's walls, a thing in the garden): a patch of
    /// flowers is a tile wide and spills over its tile's edge, onto a doorstep or against a wall's foot.
    pub clear: bool,
}

/// Which half of a tile split by a diagonal wall (`axis`) a point (`fx`, `fz` within the tile) is in: a 'dp' wall's
/// half 0 is fz < fx, a 'dn' wall's fx + fz < 1.
pub fn split_half(axis: DiagonalAxis, fx: f64, fz: f64) -> u8 {
    match axis {
        DiagonalAxis::Dp => u8::from(fz >= fx),
        DiagonalAxis::Dn => u8::from(fx + fz >= 1.0),
    }
}

/// `bareTiles`' last answer (the TS's module variable): the world it was for, its tiles and its paving.
struct LastBare {
    world: WorldStructure,
    bare: Rc<Vec<u8>>,
    paved: Rc<Vec<u8>>,
}

/// Per tile of the town's ground, where no lawn grows now (`bare_tiles`), kept as the last answer for the next world
/// asked: `lawn_mask`'s hidden tiles (2 or 3 on a split tile: only that half), and 1 on its streets, paths and fields
/// (`unlawned`) and its patios (floor coverings outdoors). The grass's mask and the birds' lawn read it.
///
/// shortcut: the last world is kept as a copy (the TS kept a reference) and told apart by value; upgrade to shared
/// world parts when the game's bridge keeps them (P3).
#[derive(Default)]
pub struct BareTiles {
    last: Option<LastBare>,
}

impl BareTiles {
    pub fn new() -> Self {
        BareTiles { last: None }
    }

    /// `bareTiles(world, mask?)`: with a mask, made from it (not kept); without, the last answer if `world`'s lawn is
    /// as that one's (the birds' after a focus lot shown: the same tiles), else made and kept.
    pub fn bare_tiles(&mut self, world: &WorldStructure, mask: Option<&LawnMask>) -> Rc<Vec<u8>> {
        if let Some(mask) = mask {
            return Rc::new(bare_tiles_of(world, mask, None));
        }
        if let Some(last) = &self.last {
            if last.world == *world
                || lawn_changes(&last.world, world).is_some_and(|r| r.is_empty())
            {
                return last.bare.clone();
            }
        }
        let mask = lawn_mask(world, None, None);
        self.keep(world, &mask, None)
    }

    /// `keepBareTiles`: `bare_tiles` for a world whose mask the caller has made already (the landscape's
    /// `refreshLawn`), kept as the answer for it. `change`: since the world kept last, made again only within its
    /// rectangles.
    pub fn keep(
        &mut self,
        world: &WorldStructure,
        mask: &LawnMask,
        change: Option<&LawnChange>,
    ) -> Rc<Vec<u8>> {
        let size = world.width as usize * ground_depth(world) as usize;
        let before = match (change, self.last.take()) {
            (Some(c), Some(last)) if last.world == *c.was && last.bare.len() == size => {
                Some((last, &c.rects))
            }
            _ => None,
        };
        let paved = match &before {
            Some((last, _)) => last.paved.clone(),
            None => Rc::new(unlawned(world, true)),
        };
        let bare = match before {
            Some((last, rects)) => {
                let mut bare = Rc::try_unwrap(last.bare).unwrap_or_else(|rc| (*rc).clone());
                fill_bare(world, mask, &paved, &mut bare, rects);
                bare
            }
            None => bare_tiles_of(world, mask, Some(&paved)),
        };
        let bare = Rc::new(bare);
        self.last = Some(LastBare {
            world: world.clone(),
            bare: bare.clone(),
            paved,
        });
        bare
    }
}

/// The bare tiles of `world` by `mask` alone (`bareTiles(world, mask)`: its streets and paving made again).
pub fn bare_tiles_of_mask(world: &WorldStructure, mask: &LawnMask) -> Vec<u8> {
    bare_tiles_of(world, mask, None)
}

/// `bareTilesOf`: the bare tiles of `world` by `mask`, its streets and paving `paved` (`unlawned`) if known.
fn bare_tiles_of(world: &WorldStructure, mask: &LawnMask, paved: Option<&[u8]>) -> Vec<u8> {
    let (w, d) = (world.width, ground_depth(world));
    let own;
    let paved = match paved {
        Some(p) => p,
        None => {
            own = unlawned(world, true);
            &own
        }
    };
    let mut bare = vec![0u8; w as usize * d as usize];
    fill_bare(
        world,
        mask,
        paved,
        &mut bare,
        &[[0.0, 0.0, w - 1.0, d - 1.0]],
    );
    bare
}

/// `bare` made again (in place) within `rects`, and every floor covering outdoors bare.
fn fill_bare(
    world: &WorldStructure,
    mask: &LawnMask,
    paved: &[u8],
    bare: &mut [u8],
    rects: &[TexelRect],
) {
    let (w, d) = (world.width, ground_depth(world));
    for &[x0, z0, x1, z1] in rects {
        let mut z = z0;
        while z <= z1.min(d - 1.0) {
            for i in (z * w + x0) as usize..=(z * w + x1) as usize {
                bare[i] = if paved[i] != 0 { 1 } else { mask.hidden[i] };
            }
            z += 1.0;
        }
    }
    // (Outside the rectangles, a floor is where it was: already 1.)
    for f in world.floors.as_deref().unwrap_or(&[]) {
        if f[0] >= 0.0 && f[1] >= 0.0 && f[0] < w && f[1] < d {
            bare[(f[1] * w + f[0]) as usize] = 1;
        }
    }
}

/// Per tile of the town's ground (1), where no lawn grows at all: its roads (or streets), paths and fields, and its
/// paving as near and far draw it (`town_paving`: the centre, courts and yards, car parks). `any`: the tiles any of
/// them reaches into; else only those whose middle they cover.
pub fn unlawned(world: &WorldStructure, any: bool) -> Vec<u8> {
    let w = world.width;
    let d = ground_depth(world);
    let (wu, du) = (w as usize, d as usize);
    let meta = world.meta.as_ref();
    let mut out = match meta.and_then(|m| m.roads.as_ref()) {
        Some(roads) => road_tiles(roads, wu, du),
        None => vec![0u8; wu * du],
    };
    let span = |a: f64, len: f64, n: f64| -> [f64; 2] {
        if any {
            [a.floor().max(0.0), n.min((a + len).ceil())]
        } else {
            [(a - 0.5).ceil().max(0.0), n.min((a + len - 0.5).ceil())]
        }
    };
    let mut rects: Vec<[f64; 4]> = Vec::new();
    if let Some(m) = meta {
        rects.extend(m.streets.iter().flatten().map(|r| [r.x, r.z, r.w, r.d]));
        rects.extend(m.paths.iter().flatten().map(|r| [r.x, r.z, r.w, r.d]));
        rects.extend(
            m.world
                .as_ref()
                .and_then(|l| l.fields.as_ref())
                .into_iter()
                .flatten()
                .map(|r| [r.x, r.z, r.w, r.d]),
        );
    }
    for [x, z, rw, rd] in rects {
        let ([x0, x1], [z0, z1]) = (span(x, rw, w), span(z, rd, d));
        let mut zz = z0;
        while zz < z1 {
            let (a, b) = ((zz * w + x0) as usize, (zz * w + x0.max(x1)) as usize);
            out[a..b].fill(1);
            zz += 1.0;
        }
    }
    // The town's paving (`town_paving`: the centre, courts and yards, car parks).
    let paved = town_paving(&PavingWorld::from(world)).mask(wu, du, any);
    for (o, p) in out.iter_mut().zip(paved.iter()) {
        if *p != 0 {
            *o = 1;
        }
    }
    out
}

/// Where the lawn that grows is hidden now: the tiles indoors (or the half of a split tile that is) and under
/// furniture. `before`: the mask of the world `lawn_changes` compared with, made again only within its `rects`.
pub fn lawn_mask(
    world: &WorldStructure,
    before: Option<LawnMask>,
    rects: Option<&[TexelRect]>,
) -> LawnMask {
    let (width, depth) = (world.width, world.depth);
    let size = width as usize * depth as usize;
    let (again, mut hidden) = match (before, rects) {
        // (Changed in place: a big world's is megabytes.)
        (Some(b), Some(_)) if b.hidden.len() == size => (true, b.hidden),
        _ => (false, vec![0u8; size]),
    };
    // Split tiles: 2 = half 0 indoors, 3 = half 1 indoors, 4 = both (bit 1 marks "per half").
    let mut split_axis = HashMap::new();
    let diagonals = world.diagonals.as_deref().unwrap_or(&[]);
    for d in diagonals {
        split_axis.insert((d.z * width + d.x) as usize, d.axis);
    }
    let all = [[0.0, 0.0, width - 1.0, depth - 1.0]];
    let rects: &[TexelRect] = if again { rects.unwrap_or(&all) } else { &all };
    for &[x0, z0, x1, z1] in rects {
        let mut z = z0;
        while z <= z1 {
            for i in (z * width + x0) as usize..=(z * width + x1) as usize {
                hidden[i] = u8::from(world.rooms[i] != 0);
            }
            z += 1.0;
        }
        for d in diagonals {
            if d.x < x0 || d.x > x1 || d.z < z0 || d.z > z1 {
                continue;
            }
            let (a, b) = (d.rooms[0] != 0.0, d.rooms[1] != 0.0);
            hidden[(d.z * width + d.x) as usize] = if a && b {
                1
            } else if a {
                2
            } else if b {
                3
            } else {
                0
            };
        }
        for o in &world.objects {
            if o.x > x1 || o.z > z1 || o.x + o.w <= x0 || o.z + o.d <= z0 {
                continue;
            }
            let mut z = o.z.max(z0);
            while z < (o.z + o.d).min(z1 + 1.0) {
                let mut x = o.x.max(x0);
                while x < (o.x + o.w).min(x1 + 1.0) {
                    hidden[(z * width + x) as usize] = 1;
                    x += 1.0;
                }
                z += 1.0;
            }
        }
    }
    LawnMask {
        width: width as usize,
        hidden,
        split_axis,
    }
}

/// Hides the flowers of `layers` on the tiles `mask` hides them on (`refreshLawn`), and shows the rest; `upload` is
/// called with each layer whose matrices changed. On a tile split by a diagonal wall, each follows the half it stands in.
pub fn hide_lawn<D>(
    layers: &mut [LawnLayer<D>],
    mask: &LawnMask,
    mut upload: impl FnMut(&LawnLayer<D>),
) {
    let LawnMask {
        width,
        hidden,
        split_axis,
    } = mask;
    let width = *width;
    // (For the layers that keep clear: whether a tile or one of the eight round it is hidden, at all.)
    let depth = hidden.len() / width;
    let near_hidden = |t: usize| -> u8 {
        let (x, z) = ((t % width) as i64, (t / width) as i64);
        for dz in -1..=1 {
            for dx in -1..=1 {
                let (nx, nz) = (x + dx, z + dz);
                if nx >= 0
                    && nx < width as i64
                    && nz >= 0
                    && nz < depth as i64
                    && hidden[nz as usize * width + nx as usize] != 0
                {
                    return 1;
                }
            }
        }
        0
    };
    for layer in layers.iter_mut() {
        let mut changed = false;
        for k in 0..layer.tiles.len() {
            let t = layer.tiles[k];
            let mut hide = if t >= 0 {
                if layer.clear {
                    near_hidden(t as usize)
                } else {
                    hidden[t as usize]
                }
            } else {
                0
            };
            if hide > 1 {
                let t = t as usize;
                // The flower's position within its tile decides its half.
                let fx = layer.base[k * 16 + 12] as f64 - (t % width) as f64;
                let fz = layer.base[k * 16 + 14] as f64 - (t / width) as f64;
                let axis = split_axis.get(&t).copied().unwrap_or(DiagonalAxis::Dp);
                let half = split_half(axis, fx, fz);
                // Flowers right at the wall would poke through it.
                let near_wall = (if axis == DiagonalAxis::Dp {
                    (fx - fz).abs()
                } else {
                    (fx + fz - 1.0).abs()
                }) < 0.17;
                hide = u8::from(half == hide - 2 || near_wall);
            }
            if layer.hidden[k] == hide {
                continue;
            }
            layer.hidden[k] = hide;
            changed = true;
            // An all-zero matrix hides an instance; `base` brings it back once the tile is outdoors again.
            if hide != 0 {
                layer.shown[k * 16..k * 16 + 16].fill(0.0);
            } else {
                let (a, b) = (
                    &layer.base[k * 16..k * 16 + 16],
                    &mut layer.shown[k * 16..k * 16 + 16],
                );
                b.copy_from_slice(a);
            }
        }
        if changed {
            upload(layer);
        }
    }
}

/// A lawn layer of `indices` into `matrices` (and their tiles), drawn by `draws`.
pub fn lawn_layer<D>(
    draws: Vec<D>,
    matrices: &[Matrix],
    tiles: &[i32],
    indices: &[usize],
    clear: bool,
) -> LawnLayer<D> {
    let mut base = Vec::with_capacity(indices.len() * 16);
    for &k in indices {
        base.extend_from_slice(&matrices[k]);
    }
    LawnLayer {
        draws,
        shown: base.clone(),
        base,
        tiles: indices.iter().map(|&k| tiles[k]).collect(),
        hidden: vec![0; indices.len()],
        clear,
    }
}

/// A model's copies grouped by `group` (each group's indices into `items`, in their order; the groups in the order
/// they first come): the woods' and the street's draw groups.
pub fn group_instances<T, K: Eq + Hash + Clone>(
    items: &[T],
    group: impl Fn(&T) -> K,
) -> Vec<(K, Vec<usize>)> {
    let mut out: Vec<(K, Vec<usize>)> = Vec::new();
    let mut at: HashMap<K, usize> = HashMap::new();
    for (i, it) in items.iter().enumerate() {
        let k = group(it);
        match at.get(&k) {
            Some(&g) => out[g].1.push(i),
            None => {
                at.insert(k.clone(), out.len());
                out.push((k, vec![i]));
            }
        }
    }
    out
}

/// What changed on the lawn since a world (`lawn_changes`): that world, and the town tiles round what changed.
#[derive(Clone, Copy, Debug)]
pub struct LawnChange<'a> {
    pub was: &'a WorldStructure,
    pub rects: &'a [TexelRect],
}

/// How far (tiles) a change reaches on the lawn: a door's worn earth and a tree's darker grass (`lawn.rs`) lie up to
/// 2 tiles past what made them, the ground's shade as far as its reaches take it (2 as made, more if tuned), the
/// grass's clearance from a wall 1: 3 as made.
fn lawn_reach() -> f64 {
    2f64.max(shade_reach().ceil()) + 1.0
}

/// More rectangles than this and the one round them all is made again (a town edited at once).
const MOST_RECTS: usize = 64;

/// Where what the lawn grows round (`lawn_mask`, `bare_tiles`, the grass's walls, the lawn's map, the ground's
/// shade: rooms, things, walls, diagonals, floors, fences, doors) changed from `was` to `world`: the town's tiles (rows
/// of every storey, `[x0, z0, x1, z1]`, last ones included) whose lawn could differ, `lawn_reach` round each change;
/// empty when none. None: all of it (another size, or its plots, streets, paths, fields or paving changed).
///
/// The TS compares by object identity (what didn't change is the same object, `bridge.ts` `mergeWorld`); here parts
/// are compared by value, so a part made again the same is unchanged.
pub fn lawn_changes(was: &WorldStructure, world: &WorldStructure) -> Option<Vec<TexelRect>> {
    let (w, depth) = (world.width, world.depth);
    if was.width != w
        || was.depth != depth
        || was.storey_depth != world.storey_depth
        || was.meta != world.meta
        || was.parking != world.parking
        || was.car_parks != world.car_parks
    {
        return None;
    }
    if was.plots.len() != world.plots.len()
        || was
            .plots
            .iter()
            .zip(&world.plots)
            .any(|(p, q)| p.x != q.x || p.z != q.z || p.w != q.w || p.d != q.d)
    {
        return None;
    }
    let (mut rects, most) = (Vec::new(), lawn_reach());
    let mut add = adder(&mut rects, w, depth);
    built_changes(was, world, &mut add, most, false);
    // Things: matched by id past the lists' unchanged ends; one moved, resized, or now before one it was after, both
    // where it was and where it is (the shade of two things over each other is laid in their order).
    let (a, b) = (&was.objects, &world.objects);
    let (s, ea, eb) = changed_middle(a, b);
    let mut old: HashMap<u64, usize> = HashMap::new();
    let mut order: Vec<u64> = Vec::new();
    for (i, o) in a.iter().enumerate().take(ea).skip(s) {
        let id = o.id.to_bits();
        if old.insert(id, i).is_none() {
            order.push(id);
        }
    }
    let mut last: i64 = -1;
    for o in &b[s..eb] {
        let j = old.remove(&o.id.to_bits());
        if let Some(j) = j {
            if j as i64 > last && same_place(&a[j], o) {
                last = j as i64;
                continue;
            }
        }
        thing(&mut add, o, most);
        if let Some(j) = j {
            thing(&mut add, &a[j], most);
        }
    }
    for id in order {
        if let Some(&j) = old.get(&id) {
            thing(&mut add, &a[j], most);
        }
    }
    drop(add);
    if rects.len() <= MOST_RECTS {
        return Some(merge_rects(rects));
    }
    Some(vec![rect_bounds(&rects)])
}

/// `lawn_changes` for another town on the same land taken on in place (New game's stage's edited town, U-07J), as the
/// grass reads it (the ground's rows): what that gives up on is compared too: the streets, paths, fields and paving
/// tile by tile (`unlawned`), the lots one by one, and things by where they stand (a new game numbers them afresh).
/// None: another size.
pub fn relaid_changes(was: &WorldStructure, world: &WorldStructure) -> Option<Vec<TexelRect>> {
    let (w, depth) = (world.width, world.depth);
    if was.width != w || was.depth != depth || was.storey_depth != world.storey_depth {
        return None;
    }
    let (mut rects, most) = (Vec::new(), lawn_reach());
    let mut add = adder(&mut rects, w, depth);
    built_changes(was, world, &mut add, most, true);
    let (a, b) = (unlawned(was, true), unlawned(world, true));
    for (z, (ra, rb)) in a.chunks(w as usize).zip(b.chunks(w as usize)).enumerate() {
        let mut x = 0;
        while x < ra.len() {
            let start = x;
            while x < ra.len() && ra[x] != rb[x] {
                x += 1;
            }
            if x > start {
                add(start as f64, z as f64, (x - 1) as f64, z as f64, most);
            }
            x += 1;
        }
    }
    let lot = |p: &client_base::protocol_town::PlotInfo| {
        (
            p.x, p.z, p.w, p.d, p.public, p.entry, p.house, p.roof, p.storeys, p.kind,
        )
    };
    for (one, other) in [(was, world), (world, was)] {
        for p in &one.plots {
            if !other.plots.iter().any(|q| lot(q) == lot(p)) {
                add(p.x, p.z, p.x + p.w - 1.0, p.z + p.d - 1.0, most);
            }
        }
    }
    let place = |o: &ObjectPlacement| {
        let bits = |v: Option<f64>| v.map(f64::to_bits);
        let off = o.offset.map(|[x, z]| (x.to_bits(), z.to_bits()));
        let size = o.size.map(|v| v.map(f64::to_bits));
        (
            o.def.clone(),
            [o.x, o.z, o.w, o.d, o.rot].map(f64::to_bits),
            bits(o.lift),
            off,
            size,
        )
    };
    // (A thing wholly indoors, as most are, the lawn never sees: another household's furniture changes nothing.)
    let indoors = |t: &WorldStructure, o: &ObjectPlacement| {
        let wu = t.width as usize;
        o.offset.is_none_or(|v| v == [0.0, 0.0])
            && o.x >= 0.0
            && o.z >= 0.0
            && (o.z as usize..(o.z + o.d) as usize).all(|z| {
                (o.x as usize..(o.x + o.w) as usize)
                    .all(|x| t.rooms.get(z * wu + x).is_some_and(|&r| r != 0))
            })
    };
    let mut count: HashMap<_, (i32, &ObjectPlacement)> = HashMap::new();
    for (t, by) in [(was, 1), (world, -1)] {
        for o in t.objects.iter().filter(|o| !indoors(t, o)) {
            count.entry(place(o)).or_insert((0, o)).0 += by;
        }
    }
    for (n, o) in count.values() {
        if *n != 0 {
            thing(&mut add, o, most);
        }
    }
    drop(add);
    // (The ground's rows only: all the grass reads, `town_grass`. In one order whatever the things' were hashed in.)
    let ground = ground_depth(world);
    rects.retain_mut(|r| {
        r[3] = r[3].min(ground - 1.0);
        r[1] <= r[3]
    });
    rects.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let rects = merge_rects(rects);
    Some(if rects.len() <= MOST_RECTS {
        rects
    } else {
        vec![rect_bounds(&rects)]
    })
}

/// A rectangle of tiles `reach` round `[x0, z0, x1, z1]`, kept within a town `w` × `depth`, into `rects`.
fn adder(
    rects: &mut Vec<TexelRect>,
    w: f64,
    depth: f64,
) -> impl FnMut(f64, f64, f64, f64, f64) + '_ {
    move |x0: f64, z0: f64, x1: f64, z1: f64, reach: f64| {
        let r: TexelRect = [
            (x0 - reach).max(0.0),
            (z0 - reach).max(0.0),
            (w - 1.0).min(x1 + reach),
            (depth - 1.0).min(z1 + reach),
        ];
        if r[0] <= r[2] && r[1] <= r[3] {
            rects.push(r);
        }
    }
}

/// A thing's footprint, and as far again as it is moved off its tiles.
fn thing(add: &mut dyn FnMut(f64, f64, f64, f64, f64), o: &ObjectPlacement, most: f64) {
    let off = o.offset.unwrap_or([0.0, 0.0]);
    add(
        o.x,
        o.z,
        o.x + o.w - 1.0,
        o.z + o.d - 1.0,
        most + (off[0].abs().max(off[1].abs()) / 100.0).ceil(),
    );
}

/// `lawn_changes`' rooms, lot edges and floors (each told apart by where it is).
/// `indoors`: rooms told apart only by whether a tile is in one (another town's rooms are numbered afresh; the lawn
/// reads no more).
fn built_changes(
    was: &WorldStructure,
    world: &WorldStructure,
    add: &mut dyn FnMut(f64, f64, f64, f64, f64),
    most: f64,
    indoors: bool,
) {
    let (w, depth) = (world.width, world.depth);
    let same = |a: u16, b: u16| {
        if indoors {
            (a != 0) == (b != 0)
        } else {
            a == b
        }
    };
    // Rooms: the box round the tiles changed, storey by storey, and the things standing in it (outdoors or not now).
    if was.rooms != world.rooms {
        let sd = ground_depth(world);
        let mut boxes: Vec<(i64, TexelRect)> = Vec::new();
        let wu = w as usize;
        for i in 0..wu * depth as usize {
            if same(was.rooms[i], world.rooms[i]) {
                continue;
            }
            let (x, z) = ((i % wu) as f64, (i / wu) as f64);
            let s = (z / sd).floor() as i64;
            match boxes.iter_mut().find(|(k, _)| *k == s) {
                Some((_, b)) => {
                    b[0] = b[0].min(x);
                    b[2] = b[2].max(x);
                    b[3] = z;
                }
                None => boxes.push((s, [x, z, x, z])),
            }
        }
        for (_, [x0, z0, x1, z1]) in boxes {
            add(x0, z0, x1, z1, most);
            for o in &world.objects {
                if o.x >= x0 && o.x <= x1 && o.z >= z0 && o.z <= z1 {
                    thing(add, o, most);
                }
            }
        }
    }
    // The lot's edges and floors, by what the lawn reads of them (the lists' unchanged ends skipped).
    let ww = w + 1.0;
    let edge = |axis: Axis, x: f64, z: f64| {
        ((z * ww + x) * 2.0 + if axis == Axis::H { 1.0 } else { 0.0 }) as i64
    };
    changed_keys(
        &was.walls,
        &world.walls,
        |e| edge(e.axis, e.x, e.z),
        |e| add(e.x - 1.0, e.z - 1.0, e.x, e.z, most),
    );
    let none = Vec::new();
    changed_keys(
        was.diagonals.as_ref().unwrap_or(&none),
        world.diagonals.as_ref().unwrap_or(&none),
        |d| {
            ((((d.z * ww + d.x) * 2.0 + if d.axis == DiagonalAxis::Dp { 1.0 } else { 0.0 }) * 2.0
                + if d.rooms[0] != 0.0 { 1.0 } else { 0.0 })
                * 2.0
                + if d.rooms[1] != 0.0 { 1.0 } else { 0.0 }) as i64
        },
        |d| add(d.x, d.z, d.x, d.z, most),
    );
    let none = Vec::new();
    changed_keys(
        was.fences.as_ref().unwrap_or(&none),
        world.fences.as_ref().unwrap_or(&none),
        |e| edge(e.axis, e.x, e.z) * 2 + i64::from(e.kind == FenceKind::Gate),
        |e| add(e.x - 1.0, e.z - 1.0, e.x, e.z, most),
    );
    changed_keys(
        &was.openings,
        &world.openings,
        |o| {
            if o.kind == DoorOrWindow::Door {
                edge(o.edge.axis, o.edge.x, o.edge.z)
            } else {
                -1
            }
        },
        |o| {
            if o.kind == DoorOrWindow::Door {
                add(o.edge.x - 1.0, o.edge.z - 1.0, o.edge.x, o.edge.z, most)
            }
        },
    );
    let none = Vec::new();
    changed_keys(
        was.floors.as_ref().unwrap_or(&none),
        world.floors.as_ref().unwrap_or(&none),
        |f| (f[1] * ww + f[0]) as i64,
        |f| add(f[0], f[1], f[0], f[1], most),
    );
}

/// Whether a thing stands as it did, as far as the lawn goes (its kind, tiles, turn, size, offset, lift).
fn same_place(a: &ObjectPlacement, b: &ObjectPlacement) -> bool {
    a.def == b.def
        && a.x == b.x
        && a.z == b.z
        && a.w == b.w
        && a.d == b.d
        && a.rot == b.rot
        && a.lift == b.lift
        && a.offset == b.offset
        && a.size == b.size
}

/// The items of `a` and `b` that one has and the other hasn't, by `key` (-1: not counted), each given to `at`. Only the
/// middle of the lists, past their ends that are the same, is compared.
fn changed_keys<T: PartialEq>(a: &[T], b: &[T], key: impl Fn(&T) -> i64, mut at: impl FnMut(&T)) {
    let (s, ea, eb) = changed_middle(a, b);
    let mut count: Vec<(&T, i64)> = Vec::new();
    let mut index: HashMap<i64, usize> = HashMap::new();
    for (t, by) in a[s..ea]
        .iter()
        .map(|t| (t, 1))
        .chain(b[s..eb].iter().map(|t| (t, -1)))
    {
        let k = key(t);
        if k < 0 {
            continue;
        }
        match index.get(&k) {
            Some(&c) => count[c].1 += by,
            None => {
                index.insert(k, count.len());
                count.push((t, by));
            }
        }
    }
    for (item, n) in count {
        if n != 0 {
            at(item);
        }
    }
}

/// Where `a` and `b` differ, past their ends that are the same: `a[s..ea]` and `b[s..eb]` (the ends not in).
fn changed_middle<T: PartialEq>(a: &[T], b: &[T]) -> (usize, usize, usize) {
    let mut s = 0;
    while s < a.len() && s < b.len() && a[s] == b[s] {
        s += 1;
    }
    let (mut ea, mut eb) = (a.len(), b.len());
    while ea > s && eb > s && a[ea - 1] == b[eb - 1] {
        ea -= 1;
        eb -= 1;
    }
    (s, ea, eb)
}

/// `rects` with those touching or overlapping merged into the rectangle round them.
fn merge_rects(rects: Vec<TexelRect>) -> Vec<TexelRect> {
    let mut out = rects;
    let mut again = true;
    while again {
        again = false;
        let mut a = 0;
        while a < out.len() {
            let mut b = out.len() - 1;
            while b > a {
                let (p, q) = (out[a], out[b]);
                if !(p[0] > q[2] + 1.0
                    || q[0] > p[2] + 1.0
                    || p[1] > q[3] + 1.0
                    || q[1] > p[3] + 1.0)
                {
                    out[a] = [
                        p[0].min(q[0]),
                        p[1].min(q[1]),
                        p[2].max(q[2]),
                        p[3].max(q[3]),
                    ];
                    out.remove(b);
                    again = true;
                }
                b -= 1;
            }
            a += 1;
        }
    }
    out
}
