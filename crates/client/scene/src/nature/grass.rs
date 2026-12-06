//! The engine-neutral half of the lawn's grass: where it grows, how dense it is drawn with distance, and the gusts that
//! roll across it. A port of web/src/render/shared/grass.ts (S-07).
//!
//! The blades themselves are built on the GPU, each from a hash of its patch and its number, so nothing here places a
//! blade. What the GPU reads is made here: `GrassField` (the land's colour and grassiness a texel a metre, the town's
//! lawn mask `GRASS.town_texels` a metre, which 2 m patches have any grass, each one's height and slope), `gust_noise`
//! and its CPU twin `gust_at`. All of it is deterministic: the same town grows the same lawn and the same gusts.

use super::{
    LawnChange, LawnMask, Painter, WIND, bare_tiles_of_mask, ground_depth, lawn_mask, split_half,
};
use crate::environment::RGB;
use crate::ground_shade::{TexelRect, rect_bounds, tile_texels, update_ground_shade};
use crate::lawn::lawn_map;
use client_base::js;
use client_base::noise::{fbm, smoothstep};
use client_base::protocol_build::{Axis, DiagonalAxis};
use client_base::protocol_world::WorldStructure;
use std::collections::HashMap;

/// Blades a patch at full density, and the draws: each a step of √2 sparser.
const PER_PATCH: f64 = 448.0;
const LOD_COUNT: usize = 7;

/// The gusts' numbers (`GRASS.gust`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GustLook {
    pub size: usize,
    pub span: f64,
    pub span2: f64,
    pub weight2: f64,
    pub turn: f64,
    pub speed: f64,
    pub calm: f64,
    pub strong: f64,
}

/// A draw of the grass: its share of `per_patch` and its blades' segments.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GrassLod {
    pub blades: f64,
    pub segments: u32,
}

/// The grass's numbers (see the TS's `GRASS`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GrassLook {
    /// How far the grass grows round the town (m) unless told.
    pub margin: f64,
    /// Past the margin, the lawn's tone on the ground fades into the land's own colour over this far (m).
    pub tone_fade: f64,
    /// The town mask's texels a metre.
    pub town_texels: f64,
    /// Patches (m square): the grass is drawn a patch at a time.
    pub patch: f64,
    /// No grass this close to a wall (m): it would poke through.
    pub wall_clear: f64,
    /// Blades a patch at full density (112 a square metre).
    pub per_patch: f64,
    /// Full density within this distance of the eye (m).
    pub near: f64,
    pub gust: GustLook,
    /// The ground texture's mean linear albedo: the blades take the ground's colour times it.
    pub ground_albedo: f64,
}

pub const GRASS: GrassLook = GrassLook {
    margin: 40.0,
    tone_fade: 90.0,
    town_texels: 4.0,
    patch: 2.0,
    wall_clear: 0.22,
    per_patch: PER_PATCH,
    near: 20.0,
    gust: GustLook {
        size: 64,
        span: 56.0,
        span2: 19.0,
        weight2: 0.35,
        turn: 0.6,
        speed: 4.5,
        calm: 0.3,
        strong: 0.75,
    },
    ground_albedo: 0.7,
};

/// The draws (`GRASS.lods`): each with a share of `per_patch` (√2 apart) and its blades' segments: curved (3) up close,
/// then 2, then a single triangle.
pub fn grass_lods() -> [GrassLod; LOD_COUNT] {
    std::array::from_fn(|k| GrassLod {
        blades: js::round(PER_PATCH / libm::pow(std::f64::consts::SQRT_2, k as f64)),
        segments: 1.max(3 - k as i32) as u32,
    })
}

/// How the grass is drawn (`QualitySettings.grass`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GrassQuality {
    /// Drawn within this distance of the eye (m); the ground carries the lawn past it.
    pub radius: f64,
    /// The share of the blades drawn (1 as made).
    pub density: f64,
    /// The nearest draw used: 1 leaves out the curved, 3-segment blades.
    pub nearest: usize,
}

/// What the grass needs to know of the land (`LandscapeLayout`'s `Painter`): its height, and its colour and how grassy it is.
pub trait GrassLand {
    fn height_at(&self, x: f64, z: f64) -> f64;
    /// The terrain's colour at a point of height `h` (sRGB, into `out`), and how much of it is lawn (0..1).
    fn terrain_colour(&self, x: f64, z: f64, h: f64, out: &mut RGB) -> f64;
    fn distance_to_town(&self, x: f64, z: f64) -> f64;
    /// On a land the town follows (lots' pads), true; then `pad_at` says the pad of the lot a point is in.
    fn has_pads(&self) -> bool {
        false
    }
    fn pad_at(&self, _x: f64, _z: f64) -> Option<f64> {
        None
    }
}

impl GrassLand for Painter<'_, '_> {
    fn height_at(&self, x: f64, z: f64) -> f64 {
        self.layout().height_at(x, z)
    }
    fn terrain_colour(&self, x: f64, z: f64, h: f64, out: &mut RGB) -> f64 {
        Painter::terrain_colour(self, x, z, h, out)
    }
    fn distance_to_town(&self, x: f64, z: f64) -> f64 {
        self.layout().distance_to_town(x, z)
    }
    fn has_pads(&self) -> bool {
        self.layout().has_pads()
    }
    fn pad_at(&self, x: f64, z: f64) -> Option<f64> {
        self.layout().pad_at(x, z)
    }
}

/// The grass of a town (see the file's comment). Game space; `x0`, `z0`: the corner of the colour texture and of the patches.
#[derive(Clone, Debug, PartialEq)]
pub struct GrassField {
    pub x0: f64,
    pub z0: f64,
    /// How far it reaches round the town (m).
    pub margin: f64,
    /// The colour texture's texels (1 a metre) across and deep.
    pub w: usize,
    pub d: usize,
    /// RGBA bytes, rows along x: sRGB ground colour, alpha the land's grassiness.
    pub colour: Vec<u8>,
    /// The town mask: `town_w` × `town_d` bytes over the town's ground from (0, 0), `GRASS.town_texels` a metre.
    pub town_w: usize,
    pub town_d: usize,
    pub town: Vec<u8>,
    /// The ground's shade round what stands on it: a byte a texel, as the town mask's.
    pub shade: Vec<u8>,
    /// The lawn's map (`lawn.rs`): RGBA bytes, a texel a tile over the town's ground.
    pub lawn: Vec<u8>,
    /// Patches across and deep from (x0, z0), and per patch: 1 where any grass grows.
    pub pw: usize,
    pub pd: usize,
    pub patches: Vec<u8>,
    /// Per patch: the ground's height at its corner (x0, z0 side) and its slope along x and z (3 floats).
    pub ground: Vec<f32>,
    /// On a land the town follows, per patch: 1 where it lies over a step its blades can't follow.
    pub uneven: Option<Vec<u8>>,
    /// The world its town mask was last made for (`town_grass`; the TS's `madeFor`).
    /// shortcut: a copy, told apart by value; upgrade with the bridge's shared world parts (P3).
    pub(crate) made_for: Option<WorldStructure>,
}

impl GrassField {
    /// The world its town mask was last made for (`town_grass`).
    pub fn made_for(&self) -> Option<&WorldStructure> {
        self.made_for.as_ref()
    }
}

/// 0..1 as a byte.
fn byte(v: f64) -> u8 {
    0f64.max(255f64.min(js::round(v * 255.0))) as u8
}

/// The land's colour and grassiness at texel (i, j) of a field `w` wide at (x0, z0), `m` m round the town, into `colour`.
fn colour_texel(
    land: &dyn GrassLand,
    colour: &mut [u8],
    x0: f64,
    z0: f64,
    w: usize,
    m: f64,
    i: usize,
    j: usize,
    tmp: &mut RGB,
    clear: bool,
) {
    // (Texel centres: the GPU filters between them.)
    let x = x0 + i as f64 + 0.5;
    let z = z0 + j as f64 + 0.5;
    let o = (j * w + i) * 4;
    // Fading out towards the margin's edge, where the blades stop.
    let edge = 1.0 - smoothstep(m * 0.7, m * 0.95, land.distance_to_town(x, z));
    if edge <= 0.0 {
        if clear {
            colour[o..o + 4].fill(0);
        }
        return;
    }
    let lawn = land.terrain_colour(x, z, land.height_at(x, z), tmp);
    colour[o] = byte(tmp.r);
    colour[o + 1] = byte(tmp.g);
    colour[o + 2] = byte(tmp.b);
    colour[o + 3] = byte(lawn * edge);
}

/// The ground's height at each patch's middle, then its slope from its neighbours' (one-sided at the edges): the
/// patches' `ground`.
fn patch_ground(land: &dyn GrassLand, x0: f64, z0: f64, pw: usize, pd: usize) -> Vec<f32> {
    let p = GRASS.patch;
    let mut mid = vec![0f32; pw * pd];
    for j in 0..pd {
        for i in 0..pw {
            mid[j * pw + i] =
                land.height_at(x0 + (i as f64 + 0.5) * p, z0 + (j as f64 + 0.5) * p) as f32;
        }
    }
    let mut ground = vec![0f32; pw * pd * 3];
    let at = |a: i64, b: i64| {
        f64::from(mid[b.clamp(0, pd as i64 - 1) as usize * pw + a.clamp(0, pw as i64 - 1) as usize])
    };
    for j in 0..pd as i64 {
        for i in 0..pw as i64 {
            let sx = (at(i + 1, j) - at(i - 1, j))
                / (p * ((pw as i64 - 1).min(i + 1) - 0.max(i - 1)) as f64);
            let sz = (at(i, j + 1) - at(i, j - 1))
                / (p * ((pd as i64 - 1).min(j + 1) - 0.max(j - 1)) as f64);
            let k = (j as usize * pw + i as usize) * 3;
            ground[k] = (at(i, j) - (sx + sz) * (p / 2.0)) as f32;
            ground[k + 1] = sx as f32;
            ground[k + 2] = sz as f32;
        }
    }
    ground
}

/// The grass of a town as the land grows it, `margin` m round it (the town's mask comes with `town_grass`).
pub fn grass_field(world: &WorldStructure, land: &dyn GrassLand, margin: f64) -> GrassField {
    let mut field = land_grass(world, land, margin);
    town_grass(&mut field, world, None, None, None);
    field
}

/// `grass_field` without the town's mask (the job worker's part: `render_data`): the colours, patches and heights.
pub fn land_grass(world: &WorldStructure, land: &dyn GrassLand, margin: f64) -> GrassField {
    let m = margin;
    let (tw, td) = (world.width, ground_depth(world));
    let (x0, z0) = (-m, -m);
    let w = (tw + m * 2.0).ceil() as usize;
    let d = (td + m * 2.0).ceil() as usize;
    let mut colour = vec![0u8; w * d * 4];
    let mut tmp = RGB::default();
    for j in 0..d {
        for i in 0..w {
            colour_texel(land, &mut colour, x0, z0, w, m, i, j, &mut tmp, false);
        }
    }
    let p = GRASS.patch;
    let pw = (w as f64 / p).ceil() as usize;
    let pd = (d as f64 / p).ceil() as usize;
    let ground = patch_ground(land, x0, z0, pw, pd);
    let mut field = GrassField {
        x0,
        z0,
        margin: m,
        w,
        d,
        colour,
        town_w: 0,
        town_d: 0,
        town: Vec::new(),
        shade: Vec::new(),
        lawn: Vec::new(),
        pw,
        pd,
        patches: vec![0; pw * pd],
        ground,
        uneven: None,
        made_for: None,
    };
    if land.has_pads() {
        settle_pads(&mut field, land, 0, 0, pw as i64 - 1, pd as i64 - 1);
    }
    field
}

/// A patch over a step lies off the ground by more than this (m) somewhere: no blades grow on it.
pub const UNEVEN: f64 = 0.06;

/// On a land the town follows, the patches (i0..i1, j0..j1, inclusive): one whose middle is on a lot's pad level at the
/// pad; one reaching over a lot's edge marked uneven where its plane lies more than `UNEVEN` off the ground at any of
/// nine points over it.
pub fn settle_pads(
    field: &mut GrassField,
    land: &dyn GrassLand,
    i0: i64,
    j0: i64,
    i1: i64,
    j1: i64,
) {
    if !land.has_pads() {
        return;
    }
    let p = GRASS.patch;
    let pw = field.pw;
    let uneven = field.uneven.get_or_insert_with(|| vec![0; pw * field.pd]);
    let ground = &mut field.ground;
    let spots = [0.1, p / 2.0, p - 0.1];
    for j in j0..=j1 {
        for i in i0..=i1 {
            let k = j as usize * pw + i as usize;
            let (px, pz) = (field.x0 + i as f64 * p, field.z0 + j as f64 * p);
            let mid = land.pad_at(px + p / 2.0, pz + p / 2.0);
            if let Some(mid) = mid {
                ground[k * 3] = mid as f32;
                ground[k * 3 + 1] = 0.0;
                ground[k * 3 + 2] = 0.0;
            }
            uneven[k] = 0;
            let same = |x: f64, z: f64| land.pad_at(x, z) == mid;
            if same(px, pz) && same(px + p, pz) && same(px, pz + p) && same(px + p, pz + p) {
                continue;
            }
            let (y0, sx, sz) = (
                f64::from(ground[k * 3]),
                f64::from(ground[k * 3 + 1]),
                f64::from(ground[k * 3 + 2]),
            );
            'spots: for u in spots {
                for v in spots {
                    if (land.height_at(px + u, pz + v) - (y0 + sx * u + sz * v)).abs() > UNEVEN {
                        uneven[k] = 1;
                        break 'spots;
                    }
                }
            }
        }
    }
}

/// The patches (indices, inclusive) whose corner lies within a box (m) or a patch from it.
pub fn patch_span(field: &GrassField, x0: f64, z0: f64, x1: f64, z1: f64) -> [i64; 4] {
    let p = GRASS.patch;
    [
        0.max(((x0 - field.x0) / p).floor() as i64 - 1),
        0.max(((z0 - field.z0) / p).floor() as i64 - 1),
        (field.pw as i64 - 1).min(((x1 - field.x0) / p).floor() as i64 + 1),
        (field.pd as i64 - 1).min(((z1 - field.z0) / p).floor() as i64 + 1),
    ]
}

/// The land's height changed within a box (m; the brushes): the patches' heights and slopes there again, and their
/// neighbours' slopes, which lean on them.
pub fn reground_grass(
    field: &mut GrassField,
    land: &dyn GrassLand,
    x0: f64,
    z0: f64,
    x1: f64,
    z1: f64,
) {
    let p = GRASS.patch;
    let (pw, pd) = (field.pw as i64, field.pd as i64);
    let [i0, j0, i1, j1] = patch_span(field, x0, z0, x1, z1);
    if i1 < i0 || j1 < j0 {
        return;
    }
    // (The middles of the patches round the box too: each slope reads its two neighbours.)
    let (a0, b0, a1, b1) = (
        0.max(i0 - 1),
        0.max(j0 - 1),
        (pw - 1).min(i1 + 1),
        (pd - 1).min(j1 + 1),
    );
    let w = (a1 - a0 + 1) as usize;
    let mut mid = vec![0f32; w * (b1 - b0 + 1) as usize];
    for j in b0..=b1 {
        for i in a0..=a1 {
            mid[(j - b0) as usize * w + (i - a0) as usize] = land.height_at(
                field.x0 + (i as f64 + 0.5) * p,
                field.z0 + (j as f64 + 0.5) * p,
            ) as f32;
        }
    }
    let mut out: Vec<(usize, [f32; 3])> = Vec::new();
    {
        let ground = &field.ground;
        // (A patch past the box's ring: its height as the field has it, its corner less its slopes.)
        let at = |i: i64, j: i64| -> f64 {
            let (ci, cj) = (i.clamp(0, pw - 1), j.clamp(0, pd - 1));
            if ci >= a0 && ci <= a1 && cj >= b0 && cj <= b1 {
                return f64::from(mid[(cj - b0) as usize * w + (ci - a0) as usize]);
            }
            let k = (cj * pw + ci) as usize * 3;
            f64::from(ground[k]) + (f64::from(ground[k + 1]) + f64::from(ground[k + 2])) * (p / 2.0)
        };
        for j in j0..=j1 {
            for i in i0..=i1 {
                let sx = (at(i + 1, j) - at(i - 1, j))
                    / (p * ((pw - 1).min(i + 1) - 0.max(i - 1)) as f64);
                let sz = (at(i, j + 1) - at(i, j - 1))
                    / (p * ((pd - 1).min(j + 1) - 0.max(j - 1)) as f64);
                out.push((
                    (j * pw + i) as usize * 3,
                    [
                        (at(i, j) - (sx + sz) * (p / 2.0)) as f32,
                        sx as f32,
                        sz as f32,
                    ],
                ));
            }
        }
    }
    for (k, v) in out {
        field.ground[k..k + 3].copy_from_slice(&v);
    }
    if land.has_pads() {
        settle_pads(field, land, i0, j0, i1, j1);
    }
}

/// The land's colours and grassiness changed within a box (m; a stroke done): the colour texels there again and which
/// patches have any grass. Says the texels (inclusive), or None if none.
pub fn recolour_grass(
    field: &mut GrassField,
    land: &dyn GrassLand,
    x0: f64,
    z0: f64,
    x1: f64,
    z1: f64,
) -> Option<[usize; 4]> {
    let (w, d, m) = (field.w as f64, field.d as f64, field.margin);
    let (t0, s0, t1, s1) = (
        0f64.max((x0 - field.x0).floor()),
        0f64.max((z0 - field.z0).floor()),
        (w - 1.0).min((x1 - field.x0).ceil()),
        (d - 1.0).min((z1 - field.z0).ceil()),
    );
    if t1 < t0 || s1 < s0 {
        return None;
    }
    let mut tmp = RGB::default();
    for j in s0 as usize..=s1 as usize {
        for i in t0 as usize..=t1 as usize {
            colour_texel(
                land,
                &mut field.colour,
                field.x0,
                field.z0,
                field.w,
                m,
                i,
                j,
                &mut tmp,
                true,
            );
        }
    }
    let [i0, j0, i1, j1] = patch_span(field, x0, z0, x1, z1);
    for j in j0..=j1 {
        for i in i0..=i1 {
            mark_patch(field, i as usize, j as usize);
        }
    }
    Some([t0 as usize, s0 as usize, t1 as usize, s1 as usize])
}

/// What `town_grass` changed: the town tiles whose mask it made again and the shade's texels (None: all of them).
#[derive(Clone, Debug, PartialEq)]
pub struct TownGrassChange {
    pub tiles: Option<Vec<TexelRect>>,
    pub shade: Option<Vec<TexelRect>>,
}

/// The lawn as it grows on the town's ground now, into `field.town` (and the patches with any grass again): none
/// indoors (on a split tile, on its indoor half), under furniture, on patios, streets, paths and fields, nor within
/// `GRASS.wall_clear` of a wall. And the lawn's map and the ground's shade. `mask`, `bare`: the world's `lawn_mask` and
/// bare tiles, if the caller has them. `change`: what changed since the world the field was last made for: only its
/// tiles are made again; else all of them. Says what it changed.
pub fn town_grass(
    field: &mut GrassField,
    world: &WorldStructure,
    mask: Option<&LawnMask>,
    bare: Option<&[u8]>,
    change: Option<&LawnChange>,
) -> TownGrassChange {
    let own_mask;
    let mask = match mask {
        Some(m) => m,
        None => {
            own_mask = lawn_mask(world, None, None);
            &own_mask
        }
    };
    let own_bare;
    let bare = match bare {
        Some(b) => b,
        None => {
            own_bare = bare_tiles_of_mask(world, mask);
            &own_bare
        }
    };
    let n = GRASS.town_texels;
    let (tw, td) = (world.width, ground_depth(world));
    let ww = (tw * n) as usize;
    let dd = (td * n) as usize;
    let sized = field.town.len() == ww * dd;
    if !sized {
        field.town = vec![0; ww * dd];
    }
    // (The ground's rows of the change's rectangles.)
    let rects: Option<Vec<TexelRect>> = match change {
        Some(c) if sized && field.made_for.as_ref() == Some(c.was) => Some(
            c.rects
                .iter()
                .filter(|r| r[1] < td)
                .map(|r| [r[0], r[1], r[2], (td - 1.0).min(r[3])])
                .collect(),
        ),
        _ => None,
    };
    field.made_for = Some(world.clone());
    field.town_w = ww;
    field.town_d = dd;
    // What the grass is like, tile by tile (its tone, worn earth, mown or rough).
    field.lawn = lawn_map(world, bare, Some(std::mem::take(&mut field.lawn)));
    // The shade on the ground round what stands on it.
    let texels = rects
        .as_ref()
        .map(|r| r.iter().map(|&t| tile_texels(t, n)).collect::<Vec<_>>());
    let shade = update_ground_shade(world, n, &mut field.shade, texels.as_deref());
    if rects.as_ref().is_some_and(|r| r.is_empty()) {
        return TownGrassChange {
            tiles: Some(Vec::new()),
            shade,
        };
    }
    let all = [[0.0, 0.0, tw - 1.0, td - 1.0]];
    let tiles: &[TexelRect] = rects.as_deref().unwrap_or(&all);
    let walls = wall_segments(world, tw, td, tiles);
    let nn = n as usize;
    let twu = tw as usize;
    for &[x0, z0, x1, z1] in tiles {
        for tz in z0 as usize..=z1 as usize {
            for tx in x0 as usize..=x1 as usize {
                let t = tz * twu + tx;
                let segs = walls.get(&t);
                for j in tz * nn..(tz + 1) * nn {
                    for i in tx * nn..(tx + 1) * nn {
                        let fx = (i as f64 + 0.5) / n;
                        let fz = (j as f64 + 0.5) / n;
                        let mut grows = bare[t] == 0;
                        if bare[t] > 1 {
                            // A split tile: grass on its outdoor half only.
                            grows = split_half(
                                mask.split_axis.get(&t).copied().unwrap_or(DiagonalAxis::Dp),
                                fx - tx as f64,
                                fz - tz as f64,
                            ) != bare[t] - 2;
                        }
                        if grows && near_wall(segs, fx, fz) {
                            grows = false;
                        }
                        field.town[j * ww + i] = if grows { 255 } else { 0 };
                    }
                }
            }
        }
    }
    mark_patches(field, rects.as_deref());
    TownGrassChange {
        tiles: rects,
        shade,
    }
}

type Segment = [f64; 4];

/// Wall edges and diagonals as segments, by the town tiles they pass through or touch; only those of the tiles in `rects`.
fn wall_segments(
    world: &WorldStructure,
    tw: f64,
    td: f64,
    rects: &[TexelRect],
) -> HashMap<usize, Vec<Segment>> {
    let mut by_tile: HashMap<usize, Vec<Segment>> = HashMap::new();
    let mut add = |ax: f64, az: f64, bx: f64, bz: f64| {
        let seg = [ax, az, bx, bz];
        for &[x0, z0, x1, z1] in rects {
            let mut z = z0.max(az.min(bz) - 1.0);
            while z <= z1.min(td - 1.0).min(az.max(bz)) {
                let mut x = x0.max(ax.min(bx) - 1.0);
                while x <= x1.min(tw - 1.0).min(ax.max(bx)) {
                    by_tile.entry((z * tw + x) as usize).or_default().push(seg);
                    x += 1.0;
                }
                z += 1.0;
            }
        }
    };
    let [bx0, bz0, bx1, bz1] = rect_bounds(rects);
    // (The ground storey's only.)
    for e in &world.walls {
        if e.x < bx0 - 1.0 || e.x > bx1 + 1.0 || e.z < bz0 - 1.0 || e.z > bz1 + 1.0 {
            continue;
        }
        if e.axis == Axis::H {
            if e.z <= td {
                add(e.x, e.z, e.x + 1.0, e.z);
            }
        } else if e.z < td {
            add(e.x, e.z, e.x, e.z + 1.0);
        }
    }
    for d in world.diagonals.as_deref().unwrap_or(&[]) {
        if d.z >= td {
            continue;
        }
        if d.axis == DiagonalAxis::Dp {
            add(d.x, d.z, d.x + 1.0, d.z + 1.0);
        } else {
            add(d.x, d.z + 1.0, d.x + 1.0, d.z);
        }
    }
    by_tile
}

/// Whether (px, pz) is within `GRASS.wall_clear` of one of `segs`.
fn near_wall(segs: Option<&Vec<Segment>>, px: f64, pz: f64) -> bool {
    let Some(segs) = segs else { return false };
    segs.iter().any(|&[ax, az, bx, bz]| {
        let (vx, vz) = (bx - ax, bz - az);
        let t = 0f64.max(1f64.min(((px - ax) * vx + (pz - az) * vz) / (vx * vx + vz * vz)));
        libm::hypot(px - (ax + vx * t), pz - (az + vz * t)) < GRASS.wall_clear
    })
}

/// How much grass grows at (x, z): the town's mask over the town, the land's grassiness everywhere (0..1, unfiltered).
pub fn grass_at(field: &GrassField, x: f64, z: f64) -> f64 {
    let i = (x - field.x0).floor();
    let j = (z - field.z0).floor();
    if i < 0.0 || j < 0.0 || i >= field.w as f64 || j >= field.d as f64 {
        return 0.0;
    }
    let mut g = f64::from(field.colour[(j as usize * field.w + i as usize) * 4 + 3]) / 255.0;
    let n = GRASS.town_texels;
    let (ti, tj) = ((x * n).floor(), (z * n).floor());
    if ti >= 0.0 && tj >= 0.0 && ti < field.town_w as f64 && tj < field.town_d as f64 {
        g = g.min(f64::from(field.town[tj as usize * field.town_w + ti as usize]) / 255.0);
    }
    g
}

/// Which patches have any grass, all of them again.
pub fn mark_grass_patches(field: &mut GrassField) {
    mark_patches(field, None);
}

/// Marks the patches with any grass: all of them, or only those near the town tiles in `rects`, whose mask changed.
fn mark_patches(field: &mut GrassField, rects: Option<&[TexelRect]>) {
    let p = GRASS.patch;
    let Some(rects) = rects else {
        field.patches.fill(0);
        for j in 0..field.pd {
            for i in 0..field.pw {
                mark_patch(field, i, j);
            }
        }
        return;
    };
    // (A patch reads the mask a texel past its edges: those a tile's change could reach, and one more each way.)
    for &[x0, z0, x1, z1] in rects {
        let (i0, j0) = (
            0.max(((x0 - field.x0) / p).floor() as i64 - 1),
            0.max(((z0 - field.z0) / p).floor() as i64 - 1),
        );
        let (i1, j1) = (
            (field.pw as i64 - 1).min(((x1 + 1.0 - field.x0) / p).floor() as i64 + 1),
            (field.pd as i64 - 1).min(((z1 + 1.0 - field.z0) / p).floor() as i64 + 1),
        );
        for j in j0..=j1 {
            for i in i0..=i1 {
                mark_patch(field, i as usize, j as usize);
            }
        }
    }
}

/// Patch (i, j): 1 where any grass grows on it.
fn mark_patch(field: &mut GrassField, i: usize, j: usize) {
    let p = GRASS.patch;
    let n = GRASS.town_texels;
    let px = field.x0 + i as f64 * p;
    let pz = field.z0 + j as f64 * p;
    let mut any = false;
    // The land's grassiness over the patch (its texels, and the filter's reach past them).
    let (bx, bz) = (
        (px - field.x0).floor() as i64,
        (pz - field.z0).floor() as i64,
    );
    'land: for z in bz - 1..=bz + p as i64 {
        for x in bx - 1..=bx + p as i64 {
            if x < 0 || z < 0 || x >= field.w as i64 || z >= field.d as i64 {
                continue;
            }
            if field.colour[(z as usize * field.w + x as usize) * 4 + 3] > 0 {
                any = true;
                break 'land;
            }
        }
    }
    // In town, the lawn's mask too: a patch all indoors, or all street, has none.
    let (town_w, town_d) = (field.town_w as f64 / n, field.town_d as f64 / n);
    if any && px + p > 0.0 && pz + p > 0.0 && px < town_w && pz < town_d {
        any = false;
        let z_end = (field.town_d as i64).min(((pz + p) * n).ceil() as i64 + 1);
        let x_end = (field.town_w as i64).min(((px + p) * n).ceil() as i64 + 1);
        'town: for z in 0.max((pz * n).floor() as i64 - 1)..z_end {
            for x in 0.max((px * n).floor() as i64 - 1)..x_end {
                if field.town[z as usize * field.town_w + x as usize] > 0 {
                    any = true;
                    break 'town;
                }
            }
        }
        // (Part of a patch at the town's edge lies outside its mask: there, the land's grassiness counts.)
        if !any && (px < 0.0 || pz < 0.0 || px + p > town_w || pz + p > town_d) {
            any = true;
        }
    }
    // (On a land the town follows, none over a lot's step: `settle_pads`.)
    if field
        .uneven
        .as_ref()
        .is_some_and(|u| u[j * field.pw + i] != 0)
    {
        any = false;
    }
    field.patches[j * field.pw + i] = u8::from(any);
}

// ---- Density with distance ------------------------------------------------------------

/// The share of a patch's blades drawn at `d` m from the eye: `density` within `GRASS.near`, falling as `near / d` past it.
pub fn grass_share(d: f64, density: f64) -> f64 {
    1f64.min(GRASS.near / d.max(1e-3)) * density
}

/// The draw for a patch whose nearest point is `d` m from the eye: the sparsest that still has every blade its share asks for.
pub fn grass_lod(d: f64, density: f64) -> usize {
    let want = grass_share(d, density) * GRASS.per_patch;
    let lods = grass_lods();
    for k in (1..lods.len()).rev() {
        if lods[k].blades >= want {
            return k;
        }
    }
    0
}

// ---- Gusts ------------------------------------------------------------------------------

/// The gusts' noise: `GRASS.gust.size` square, tileable, one byte a texel. Read with wrapping, linear filtering.
pub fn gust_noise() -> Vec<u8> {
    let n = GRASS.gust.size;
    let mut out = vec![0u8; n * n];
    // (Three octaves sum to at most 0.875.)
    for j in 0..n {
        for i in 0..n {
            out[j * n + i] = byte(
                fbm(
                    (i as f64 / n as f64) * 4.0,
                    (j as f64 / n as f64) * 4.0,
                    101.0,
                    3,
                    4.0,
                ) / 0.875,
            );
        }
    }
    out
}

/// `noise` at (u, v) in tiles, as the GPU reads it: wrapping, linear between texel centres.
pub fn sample_gust(noise: &[u8], u: f64, v: f64) -> f64 {
    let n = GRASS.gust.size as i64;
    let x = u * n as f64 - 0.5;
    let z = v * n as f64 - 0.5;
    let (xi, zi) = (x.floor(), z.floor());
    let (fx, fz) = (x - xi, z - zi);
    let (xi, zi) = (xi as i64, zi as i64);
    let at =
        |a: i64, b: i64| f64::from(noise[(b.rem_euclid(n) * n + a.rem_euclid(n)) as usize]) / 255.0;
    let top = at(xi, zi) + (at(xi + 1, zi) - at(xi, zi)) * fx;
    let bottom = at(xi, zi + 1) + (at(xi + 1, zi + 1) - at(xi, zi + 1)) * fx;
    top + (bottom - top) * fz
}

/// The second octave's turn's cosine and sine (the shader's constants).
pub fn gust_rotation() -> [f64; 2] {
    [libm::cos(GRASS.gust.turn), libm::sin(GRASS.gust.turn)]
}

/// The gust at (x, z) at wind time `t` (s), 0 (calm) .. 1 (a strong gust), as the grass shader reads it.
pub fn gust_at(noise: &[u8], t: f64, x: f64, z: f64) -> f64 {
    let GustLook {
        span,
        span2,
        weight2,
        speed,
        calm,
        strong,
        ..
    } = GRASS.gust;
    let px = x - WIND.dir[0] * speed * t;
    let pz = z - WIND.dir[1] * speed * t;
    let [c, s] = gust_rotation();
    let a = sample_gust(noise, px / span, pz / span);
    let b = sample_gust(noise, (px * c - pz * s) / span2, (px * s + pz * c) / span2);
    smoothstep(calm, strong, (a + b * weight2) / (1.0 + weight2))
}

// ---- Residents pushing it aside -------------------------------------------------------------

/// How many residents push the grass at once (the shader's `game_grassPush`).
pub const GRASS_PUSHERS: usize = 16;

/// A resident pushing the grass aside (game space), easing in and out.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GrassPusher {
    pub x: f64,
    pub z: f64,
    /// 0..1.
    pub strength: f64,
}

#[derive(Clone, Copy, Debug)]
struct Near {
    id: u32,
    x: f64,
    z: f64,
    d: f64,
}

/// The residents pushing the grass, frame by frame: of those standing on the ground (`add`), the `GRASS_PUSHERS`
/// nearest the eye push it, each easing in over a fifth of a second as it starts (and out as it stops).
#[derive(Default)]
pub struct GrassPush {
    /// Each pusher's strength, in the order they first pushed (the TS's `Map`).
    strength: Vec<(u32, GrassPusher)>,
    near: Vec<Near>,
    out: Vec<GrassPusher>,
}

impl GrassPush {
    pub fn new() -> Self {
        Self::default()
    }

    /// Starts a frame's residents.
    pub fn begin(&mut self) {
        self.near.clear();
    }

    /// Resident `id` stands on the ground at (x, z), `d` m from the eye.
    pub fn add(&mut self, id: u32, x: f64, z: f64, d: f64) {
        self.near.push(Near { id, x, z, d });
    }

    /// The pushers after `dt` s (the strongest first), easing as they come and go.
    pub fn end(&mut self, dt: f64) -> &[GrassPusher] {
        self.near.sort_by(|a, b| a.d.total_cmp(&b.d));
        let step = 1f64.min(dt * 5.0);
        let kept: Vec<u32> = self.near.iter().take(GRASS_PUSHERS).map(|r| r.id).collect();
        for r in self.near.iter().take(GRASS_PUSHERS) {
            match self.strength.iter_mut().find(|(id, _)| *id == r.id) {
                Some((_, p)) => {
                    p.x = r.x;
                    p.z = r.z;
                    p.strength = 1f64.min(p.strength + step);
                }
                None => self.strength.push((
                    r.id,
                    GrassPusher {
                        x: r.x,
                        z: r.z,
                        strength: 1f64.min(step),
                    },
                )),
            }
        }
        for (id, p) in self.strength.iter_mut() {
            if !kept.contains(id) {
                p.strength -= step;
            }
        }
        self.strength.retain(|(_, p)| p.strength > 0.0);
        self.out.clear();
        self.out.extend(self.strength.iter().map(|(_, p)| *p));
        // (Those easing out are still the nearest few, but never more than the shader takes.)
        self.out.sort_by(|a, b| b.strength.total_cmp(&a.strength));
        self.out.truncate(GRASS_PUSHERS);
        &self.out
    }
}
