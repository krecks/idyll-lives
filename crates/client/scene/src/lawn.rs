//! The lawn map: a port of web/src/render/shared/lawn.ts (W0-078).

use std::sync::LazyLock;

use client_base::js;
use client_base::noise::{hash, smooth, value_noise};
use client_base::protocol_build::{Axis, DoorOrWindow, FenceKind};
use client_base::protocol_world::WorldStructure;
use client_base::storeys::{StoreyLayout, ground_depth};
use client_worldgen::footprints::fill_poly;
use serde_json::json;

use crate::tune::tuned;

// The lawn's map: what the grass is like tile by tile over the town's ground, so that a lawn is not one
// green from fence to fence. One RGBA texel a tile (a metre), which the blades and the ground under them
// both read, smoothly between tiles (`pc/shaders/grass.ts`, `game_grassLawn`):
//
// - red, the tone: 128 as the land's colour has it, lighter above, darker below. Patches a few metres
//   across (`patch`), a mown lot's stripes (`stripes`), and the damp, darker grass at the foot of walls,
//   fences and hedges and where their shade lies most of the day (the sun stands in the south: the low z
//   side, so shade falls towards high z).
// - green, how dry: 128 neither; above, paler and yellower (the open middle of a lawn in summer); below,
//   lusher and deeper (by a wall, under a tree).
// - blue, bare earth: where feet wear the grass away (outside a door, at a gate, at a path's ends, under a
//   swing, by a bench) and the soil round beds and trunks. The blades thin out over it and the ground
//   takes the earth's colour.
// - alpha, how rough: 0 on a plot, mown short and even, and in a town's centre (`meta.centre`: its greens and
//   the grass round its paving are kept); 255 on the land between and beyond the plots, where the grass
//   grows long and in clumps; part of the way along a fence's foot, where no mower reaches.
//
// Drawn only: made from the world as it stands (plots, walls, doors, fences, paths, things), the same
// town always the same lawn. (The TS keeps the patches and stripes between calls (`bases`); here every call
// makes the whole map.)

/// What goes into the map, each as a share of its channel's whole range (tone and dryness: of the way from
/// neither to full either way).
///
/// `patch`, `patch_tone`: the tone patches' two sizes (m across) and strengths; `dry_span`, `dry`: the dry
/// patches' size and strength, and `dry_tone` how much lighter a dry patch is (darker a lush one). `rough_patch`: how much stronger both are on rough land. `stripes`: a mown
/// lot's stripes, `stripe_width` tiles wide each, coming in over `stripe_edge` tiles from the plot's edge. `wall`, `shade`, `fence`: the darker foot of a wall,
/// more on its shaded side (and half of it a tile further out), and of a fence or hedge; `lush`: how much lusher
/// the grass is there, as a share of how much darker. `fence_rough`: how rough the grass at a fence's foot.
/// `door`, `gate`, `path`: bare earth outside a door, at a gate and past a path's ends; `play`, `seat`,
/// `bed`, `trunk`: under play things, seats, beds and trunks (`THINGS`), and a share of it a tile round
/// them (`RING`, times `ring`). `crown`: the darker grass under a tree.
///
/// A patch differs by its colour (`LAWN.dryTint`) and hardly by its lightness (`patch_tone`, `dry_tone`): lighter
/// and darker patches metres across read as stains or as the shade of clouds that never moved, and blurred
/// the hour the real shadows tell. The ring of soil round a bed is half what its kind says (`ring`): with the
/// shade round the bed on top of it, a full one read as a scorch mark. The mower's stripes are a hint (`stripes`
/// 0.06, 3 % lighter and darker): at twice that, over a large empty lawn a dozen soft bands were the first thing the
/// eye saw, uneven where patches and the clouds' shade lay over them, and stronger still on Low, whose thinner grass
/// hides less of the ground.
#[derive(Clone, Debug, PartialEq)]
pub struct LawnMap {
    pub patch: [f64; 2],
    pub patch_tone: [f64; 2],
    pub dry_span: f64,
    pub dry: f64,
    pub dry_tone: f64,
    pub rough_patch: f64,
    pub stripes: f64,
    pub stripe_width: f64,
    pub stripe_edge: f64,
    pub wall: f64,
    pub shade: f64,
    pub fence: f64,
    pub lush: f64,
    pub fence_rough: f64,
    pub door: f64,
    pub gate: f64,
    pub path: f64,
    pub play: f64,
    pub seat: f64,
    pub bed: f64,
    pub trunk: f64,
    pub ring: f64,
    pub crown: f64,
}

/// `LAWN_MAP`, `tuned('ground', ...)`.
// pin:LAWN_MAP begin
pub static LAWN_MAP: LazyLock<LawnMap> = LazyLock::new(|| {
    let base = json!({
        "patch": [10, 3.7],
        "patchTone": [0.08, 0.06],
        "drySpan": 13,
        "dry": 0.9,
        "dryTone": 0.05,
        "roughPatch": 1.3,
        "stripes": 0.06,
        "stripeWidth": 1,
        "stripeEdge": 3,
        "wall": 0.8,
        "shade": 0.3,
        "fence": 0.5,
        "lush": 0.8,
        "fenceRough": 0.6,
        "door": 0.9,
        "gate": 0.7,
        "path": 0.6,
        "play": 0.8,
        "seat": 0.6,
        "bed": 0.65,
        "trunk": 0.4,
        "ring": 0.45,
        "crown": 0.6,
    });
    let v = tuned("ground", &base);
    let n = |k: &str| v[k].as_f64().unwrap_or(f64::NAN);
    let p = |k: &str| {
        [
            v[k][0].as_f64().unwrap_or(f64::NAN),
            v[k][1].as_f64().unwrap_or(f64::NAN),
        ]
    };
    LawnMap {
        patch: p("patch"),
        patch_tone: p("patchTone"),
        dry_span: n("drySpan"),
        dry: n("dry"),
        dry_tone: n("dryTone"),
        rough_patch: n("roughPatch"),
        stripes: n("stripes"),
        stripe_width: n("stripeWidth"),
        stripe_edge: n("stripeEdge"),
        wall: n("wall"),
        shade: n("shade"),
        fence: n("fence"),
        lush: n("lush"),
        fence_rough: n("fenceRough"),
        door: n("door"),
        gate: n("gate"),
        path: n("path"),
        play: n("play"),
        seat: n("seat"),
        bed: n("bed"),
        trunk: n("trunk"),
        ring: n("ring"),
        crown: n("crown"),
    }
});
// pin:LAWN_MAP end

/// What a thing does to the lawn: its `THINGS` kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Wear {
    Play,
    Seat,
    Bed,
    Trunk,
}

/// Things that wear or cover the lawn, by their kind's id (the TS's four patterns, matched by hand): bare earth under them (a share of `LAWN_MAP`'s), and whether a tree.
fn thing_kind(def: &str) -> Option<Wear> {
    let garden = def.strip_prefix("garden.");
    if matches!(
        def,
        "swingSet"
            | "seesaw"
            | "springRider"
            | "merryGoRound"
            | "slide"
            | "climbingFrame"
            | "basketballHoop"
            | "sandbox"
    ) {
        return Some(Wear::Play);
    }
    if matches!(def, "parkBench" | "bench" | "picnicTable")
        || def
            .strip_prefix("benchGarden")
            .is_some_and(|r| r.bytes().all(|b| b.is_ascii_digit()))
    {
        return Some(Wear::Seat);
    }
    if matches!(
        def,
        "raisedBed" | "planterBox" | "flowerbed" | "compostBin" | "natureLover.veggieBed" | "bush"
    ) || garden.is_some_and(|g| {
        matches!(
            g,
            "vegPatch"
                | "tomatoes"
                | "pumpkins"
                | "strawberries"
                | "roses"
                | "lavender"
                | "geraniums"
                | "hydrangea"
                | "boxwood"
        )
    }) {
        return Some(Wear::Bed);
    }
    if matches!(def, "tree" | "pine" | "appleTree" | "lemonTree")
        || garden.is_some_and(|g| {
            matches!(
                g,
                "maple"
                    | "cherry"
                    | "birch"
                    | "willow"
                    | "spruce"
                    | "japaneseMaple"
                    | "palm"
                    | "apple"
                    | "lemon"
                    | "oak"
            )
        })
    {
        return Some(Wear::Trunk);
    }
    None
}

/// How much of the earth under a thing lies a tile round it: feet wear the grass round a swing and before a bench, a bed has a narrow edge of soil.
fn ring(kind: Wear) -> f64 {
    match kind {
        Wear::Play => 0.6,
        Wear::Seat => 0.55,
        Wear::Bed => 0.3,
        Wear::Trunk => 0.45,
    }
}

const TONE: usize = 0;
const DRY: usize = 1;
const EARTH: usize = 2;
const ROUGH: usize = 3;

/// The patches, the stripes and where the plots are: the map with nothing standing on it. (The TS's partial update from an earlier town, `was`, is left out.)
fn base_map(world: &WorldStructure, tw: usize, td: usize) -> Vec<u8> {
    let m = &*LAWN_MAP;
    let seed = world.meta.as_ref().and_then(|m| m.seed).unwrap_or(1.0);
    let mut base = vec![0u8; tw * td * 4];
    let (twf, tdf) = (tw as f64, td as f64);
    // Which plot a tile is on (0: none), and each plot's stripes: along x (1), along z (2) or none.
    let mut plot = vec![0u16; tw * td];
    let mut stripes = vec![0.0_f64];
    // (The stripes come in over `stripeEdge` tiles from a plot's edge: a plot beside open grass or another plot
    // began them on a ruled line.)
    let in_from_edge = |x: f64, z: f64, k: usize| -> f64 {
        let p = &world.plots[k - 1];
        // (Never below 0: the tile is on the plot.)
        smooth(
            ((x - p.x)
                .min(p.x + p.w - 1.0 - x)
                .min(z - p.z)
                .min(p.z + p.d - 1.0 - z)
                + 0.5)
                / 0.5_f64.max(m.stripe_edge),
        )
    };
    for (k, p) in world.plots.iter().enumerate() {
        let h = hash(p.x, p.z, seed + 411.0);
        stripes.push(if h < 0.42 {
            1.0
        } else if h < 0.84 {
            2.0
        } else {
            0.0
        });
        let mut z = 0.0_f64.max(p.z);
        while z < tdf.min(p.z + p.d) {
            let a = (z * twf + 0.0_f64.max(p.x)).trunc() as usize;
            let b = (z * twf + twf.min(p.x + p.w)).trunc() as usize;
            let b = b.min(plot.len());
            if a < b {
                plot[a..b].fill((k + 1) as u16);
            }
            z += 1.0;
        }
    }
    // The centres' grass, kept as a plot's is (no stripes: nobody's).
    let mut kept = vec![0u8; tw * td];
    for c in world
        .meta
        .as_ref()
        .and_then(|m| m.centre.as_deref())
        .unwrap_or(&[])
    {
        fill_poly(&c.poly, tw, td, &mut |i| kept[i] = 1);
    }
    let stripe_width = 1.0_f64.max(js::round(m.stripe_width));
    let noise = patch_noise(tw, td, seed);
    for z in 0..td {
        for x in 0..tw {
            let o = (z * tw + x) * 4;
            // (The outermost tiles stay as the land beyond the town is: the texture's edge is read on past it.)
            let edge = x == 0 || z == 0 || x == tw - 1 || z == td - 1;
            let on = if edge { 0 } else { plot[z * tw + x] as usize };
            let mown = !edge && (on > 0 || kept[z * tw + x] > 0);
            let more = if mown { 1.0 } else { m.rough_patch };
            let (xf, zf) = (x as f64, z as f64);
            let [patches, dry] = noise[z * tw + x];
            let mut tone = patches * more;
            let dry = dry * more;
            // (Dry grass is paler: a patch then reads as grass of another kind, not as a shadow on it.)
            tone += dry * m.dry_tone;
            let way = stripes[on];
            if way != 0.0 {
                let along = if way == 1.0 { zf } else { xf };
                tone += (if (along / stripe_width).floor() % 2.0 != 0.0 {
                    1.0
                } else {
                    -1.0
                }) * m.stripes
                    * in_from_edge(xf, zf, on);
            }
            base[o + TONE] = if edge { 128 } else { signed(tone) };
            base[o + DRY] = if edge { 128 } else { signed(dry) };
            base[o + ROUGH] = if mown { 0 } else { 255 };
        }
    }
    base
}

/// `patch_noise`'s kept noise: its town's size and seed bits, and the noise.
type KeptNoise = ((usize, usize, u64), std::rc::Rc<Vec<[f64; 2]>>);

thread_local! {
    /// `patch_noise`'s last: its town's size and seed.
    static NOISE: std::cell::RefCell<Option<KeptNoise>> =
        const { std::cell::RefCell::new(None) };
}

/// `base_map`'s noise by tile, before a tile's mown or rough share: its patches' tone and its dry grass. Kept for the
/// last town's size and seed, as the edits of a town (steps 2 and 3) make its map again over the same tiles.
fn patch_noise(tw: usize, td: usize, seed: f64) -> std::rc::Rc<Vec<[f64; 2]>> {
    let key = (tw, td, seed.to_bits());
    if let Some(kept) = NOISE.with_borrow(|n| {
        n.as_ref()
            .filter(|(k, _)| *k == key)
            .map(|(_, v)| v.clone())
    }) {
        return kept;
    }
    let m = &*LAWN_MAP;
    let [a, b] = m.patch;
    let mut out = Vec::with_capacity(tw * td);
    for z in 0..td {
        for x in 0..tw {
            // (Each noise turned its own way off the tiles' rows: a patch that lined up with the mown stripes read as a wider stripe.)
            let (px, pz) = (x as f64 + 0.5, z as f64 + 0.5);
            let (ax, az) = (px * 0.848 - pz * 0.53, px * 0.53 + pz * 0.848);
            let (bx, bz) = (px * 0.469 + pz * 0.883, -px * 0.883 + pz * 0.469);
            let patches =
                (value_noise(ax / a, az / a, seed + 401.0, 0.0) - 0.5) * 2.0 * m.patch_tone[0]
                    + (value_noise(bx / b + 7.3, bz / b - 2.1, seed + 402.0, 0.0) - 0.5)
                        * 2.0
                        * m.patch_tone[1];
            let dry = (value_noise(
                bx / m.dry_span - 3.7,
                az / m.dry_span + 9.2,
                seed + 403.0,
                0.0,
            ) - 0.5)
                * 2.0
                * m.dry;
            out.push([patches, dry]);
        }
    }
    let out = std::rc::Rc::new(out);
    NOISE.set(Some((key, out.clone())));
    out
}

/// -1..1 as a byte about 128.
fn signed(v: f64) -> u8 {
    0.0_f64.max(255.0_f64.min(js::round(128.0 + v * 127.0))) as u8
}

/// `groundDepth(world)`.
fn depth_of(world: &WorldStructure) -> f64 {
    ground_depth(&StoreyLayout {
        depth: world.depth,
        storey_depth: world.storey_depth,
        storeys: world.storeys,
        basement: world.basement,
    })
}

/// The lawn's map of `world` now (`tw` × `td` tiles of 4 bytes, rows along x), into `into` when it is that
/// size. `bare`: the tiles no lawn grows on (`bareTiles`). The TS's `rects` (a partial update from a kept
/// map) is left out: every call makes the whole map.
pub fn lawn_map(world: &WorldStructure, bare: &[u8], into: Option<Vec<u8>>) -> Vec<u8> {
    let m = &*LAWN_MAP;
    let (twf, tdf) = (world.width, depth_of(world));
    let (tw, td) = (twf as usize, tdf as usize);
    let base = base_map(world, tw, td);
    let mut out = match into {
        Some(v) if v.len() == tw * td * 4 => v,
        _ => vec![0u8; tw * td * 4],
    };
    out.copy_from_slice(&base);
    // (Never the outermost tiles: they stay as the land beyond the town.)
    let inside = |x: f64, z: f64| x > 0.0 && z > 0.0 && x < twf - 1.0 && z < tdf - 1.0;
    let add = |out: &mut Vec<u8>, x: f64, z: f64, channel: usize, amount: f64| {
        if !inside(x, z) {
            return;
        }
        let o = (z as usize * tw + x as usize) * 4 + channel;
        let k = if channel == TONE || channel == DRY {
            127.0
        } else {
            255.0
        };
        out[o] = 0.0_f64.max(255.0_f64.min(out[o] as f64 + js::round(amount * k))) as u8;
    };
    // Damp, darker and lusher grass on a tile.
    let damp = |out: &mut Vec<u8>, x: f64, z: f64, amount: f64| {
        add(out, x, z, TONE, -amount);
        add(out, x, z, DRY, -amount * m.lush);
    };
    // The foot of walls, fences and hedges: darker on both sides, more where the shade lies (towards high z).
    let foot = |out: &mut Vec<u8>, axis: Axis, ex: f64, ez: f64, amount: f64, rough: f64| {
        if axis == Axis::H {
            if ez > tdf {
                return;
            }
            damp(out, ex, ez - 1.0, amount * 0.6);
            damp(out, ex, ez, amount + m.shade);
            damp(out, ex, ez + 1.0, m.shade * 0.5);
            if rough != 0.0 {
                for z in [ez - 1.0, ez] {
                    add(out, ex, z, ROUGH, rough);
                }
            }
        } else {
            if ez >= tdf {
                return;
            }
            for x in [ex - 1.0, ex] {
                damp(out, x, ez, amount * 0.8 + m.shade * 0.3);
                if rough != 0.0 {
                    add(out, x, ez, ROUGH, rough);
                }
            }
        }
    };
    for e in &world.walls {
        foot(&mut out, e.axis, e.x, e.z, m.wall, 0.0);
    }
    for e in world.fences.as_deref().unwrap_or(&[]) {
        if e.kind == FenceKind::Gate {
            // Feet through a gate.
            let (dx, dz) = if e.axis == Axis::H {
                (0.0, 1.0)
            } else {
                (1.0, 0.0)
            };
            if e.z < tdf {
                for s in [-1.0, 0.0] {
                    add(&mut out, e.x + dx * s, e.z + dz * s, EARTH, m.gate);
                }
            }
        } else {
            foot(&mut out, e.axis, e.x, e.z, m.fence, m.fence_rough);
        }
    }
    // Outside a door: the tile it opens onto, and a little of the next one out.
    let rooms = &world.rooms;
    let outdoors = |x: f64, z: f64| {
        x >= 0.0
            && z >= 0.0
            && x < twf
            && z < tdf
            && rooms.get(z as usize * twf as usize + x as usize) == Some(&0)
    };
    for o in &world.openings {
        let (ax, ox, oz) = (o.edge.axis, o.edge.x, o.edge.z);
        if o.kind != DoorOrWindow::Door || oz > tdf || (ax == Axis::V && oz >= tdf) {
            continue;
        }
        let (dx, dz) = if ax == Axis::H {
            (0.0, 1.0)
        } else {
            (1.0, 0.0)
        };
        let (in_x, in_z) = (ox - dx, oz - dz);
        for (x, z, s) in [(ox, oz, 1.0), (in_x, in_z, -1.0)] {
            let (px, pz) = if s > 0.0 { (in_x, in_z) } else { (ox, oz) };
            if !outdoors(x, z) || outdoors(px, pz) {
                continue;
            }
            add(&mut out, x, z, EARTH, m.door);
            add(&mut out, x + dx * s, z + dz * s, EARTH, m.door * 0.35);
        }
    }
    // Past a path's two ends, where feet leave it for the grass.
    let grows = |x: f64, z: f64| {
        x >= 0.0
            && z >= 0.0
            && x < twf
            && z < tdf
            && bare.get(z as usize * tw + x as usize) == Some(&0)
    };
    for p in world
        .meta
        .as_ref()
        .and_then(|m| m.paths.as_deref())
        .unwrap_or(&[])
    {
        let along = p.d >= p.w;
        let (c, lo, hi) = if along {
            (
                (p.x + p.w / 2.0).floor(),
                p.z.floor() - 1.0,
                (p.z + p.d).ceil(),
            )
        } else {
            (
                (p.z + p.d / 2.0).floor(),
                p.x.floor() - 1.0,
                (p.x + p.w).ceil(),
            )
        };
        for e in [lo, hi] {
            let (x, z) = if along { (c, e) } else { (e, c) };
            if grows(x, z) {
                add(&mut out, x, z, EARTH, m.path);
            }
        }
    }
    // Under and round the things that wear the lawn or stand in soil, and the darker grass under a tree.
    for o in &world.objects {
        if o.z >= tdf || !outdoors(o.x, o.z) {
            continue;
        }
        let Some(kind) = thing_kind(&o.def) else {
            continue;
        };
        let amount = match kind {
            Wear::Play => m.play,
            Wear::Seat => m.seat,
            Wear::Bed => m.bed,
            Wear::Trunk => m.trunk,
        };
        let mut z = o.z - 1.0;
        while z <= o.z + o.d {
            let mut x = o.x - 1.0;
            while x <= o.x + o.w {
                let under = x >= o.x && z >= o.z && x < o.x + o.w && z < o.z + o.d;
                add(
                    &mut out,
                    x,
                    z,
                    EARTH,
                    if under {
                        amount
                    } else {
                        amount * ring(kind) * m.ring
                    },
                );
                x += 1.0;
            }
            z += 1.0;
        }
        if kind == Wear::Trunk {
            let (cx, cz) = (o.x + (o.w - 1.0) / 2.0, o.z + (o.d - 1.0) / 2.0);
            let mut z = cz.floor() - 2.0;
            while z <= cz.ceil() + 2.0 {
                let mut x = cx.floor() - 2.0;
                while x <= cx.ceil() + 2.0 {
                    let r = libm::hypot(x - cx, z - cz);
                    if r < 2.6 {
                        damp(&mut out, x, z, m.crown * (1.0 - r / 2.6));
                    }
                    x += 1.0;
                }
                z += 1.0;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    const W: usize = 16;
    const D: usize = 14;

    /// A 16 × 14 town: a plot from (2, 2) to (14, 12) with a 3 × 3 room at (5, 5), its door in the wall towards low z, a path to it and a swing.
    fn town(objects: &[Value]) -> WorldStructure {
        let mut rooms = vec![0; W * D];
        for z in 5..8 {
            for x in 5..8 {
                rooms[z * W + x] = 1;
            }
        }
        let mut walls = Vec::new();
        for x in 5..8 {
            walls.push(json!({"axis": "h", "x": x, "z": 5}));
            walls.push(json!({"axis": "h", "x": x, "z": 8}));
        }
        for z in 5..8 {
            walls.push(json!({"axis": "v", "x": 5, "z": z}));
            walls.push(json!({"axis": "v", "x": 8, "z": z}));
        }
        let empty = json!({"positions": [], "normals": [], "uvs": [], "indices": []});
        serde_json::from_value(json!({
            "version": 1, "lotVersion": 1, "mode": "living", "width": W, "depth": D,
            "objects": objects, "sims": [], "households": [],
            "plots": [{"id": 0, "name": "Home", "x": 2, "z": 2, "w": 12, "d": 10, "public": false, "entry": null, "house": null}],
            "exits": [], "rooms": rooms, "walls": walls,
            "openings": [{"axis": "h", "x": 6, "z": 5, "kind": "door"}],
            "fences": [{"axis": "v", "x": 12, "z": 9, "kind": "gate"}],
            "meta": {"seed": 7, "paths": [{"x": 10, "z": 3, "w": 1, "d": 3}]},
            "meshes": {"walls": empty, "wallsLow": empty, "floors": empty},
        }))
        .unwrap()
    }

    fn thing(id: u32, def: &str, x: u32, z: u32, w: u32, d: u32) -> Value {
        json!({"id": id, "def": def, "x": x, "z": z, "w": w, "d": d, "rot": 0, "quality": 0, "sellValue": null})
    }

    fn at(map: &[u8], x: usize, z: usize) -> [u8; 4] {
        let o = (z * W + x) * 4;
        [map[o], map[o + 1], map[o + 2], map[o + 3]]
    }

    fn none() -> Vec<u8> {
        vec![0; W * D]
    }

    #[test]
    fn a_plot_is_mown_the_land_round_it_rough_the_towns_edge_as_the_land_beyond() {
        let map = lawn_map(&town(&[]), &none(), None);
        assert_eq!(map.len(), W * D * 4);
        assert_eq!(at(&map, 3, 3)[3], 0);
        assert_eq!(at(&map, 13, 11)[3], 0);
        assert_eq!(at(&map, 1, 3)[3], 255);
        assert_eq!(at(&map, 14, 12)[3], 255);
        for (x, z) in [(0, 0), (W - 1, 4), (5, D - 1), (0, 9)] {
            assert_eq!(at(&map, x, z), [128, 128, 0, 255]);
        }
    }

    #[test]
    fn the_foot_of_a_wall_is_darker_more_where_its_shade_lies() {
        let mut w = town(&[]);
        w.walls = vec![];
        w.openings = vec![];
        let bare = lawn_map(&w, &none(), None);
        let map = lawn_map(&town(&[]), &none(), None);
        // (The wall along z = 8: the tile past it towards high z is in its shade, the one before z = 5 in the sun.)
        let shaded = at(&bare, 7, 8)[0] as i32 - at(&map, 7, 8)[0] as i32;
        let sunny = at(&bare, 7, 4)[0] as i32 - at(&map, 7, 4)[0] as i32;
        assert!(sunny > 20);
        assert!(shaded > sunny);
        // Lusher too, and nothing two tiles off on the sunny side.
        assert!(at(&map, 7, 4)[1] < at(&bare, 7, 4)[1]);
        assert_eq!(at(&map, 7, 3), at(&bare, 7, 3));
    }

    #[test]
    fn bare_earth_outside_a_door_at_a_gate_past_a_paths_ends_and_under_a_swing() {
        let map = lawn_map(
            &town(&[
                thing(1, "swingSet", 3, 9, 2, 2),
                thing(2, "sofa", 10, 9, 2, 1),
            ]),
            &none(),
            None,
        );
        let earth = |x: usize, z: usize| at(&map, x, z)[2] as f64 / 255.0;
        let close = |a: f64, b: f64| (a - b).abs() < 0.05;
        // The door opens onto (6, 4); a little of it a tile further out, none indoors.
        assert!(close(earth(6, 4), LAWN_MAP.door));
        assert!(earth(6, 3) > 0.0);
        assert!(earth(6, 3) < earth(6, 4));
        assert_eq!(earth(6, 5), 0.0);
        // The gate between (11, 9) and (12, 9).
        assert!(earth(11, 9) > 0.5);
        assert!(earth(12, 9) > 0.5);
        // The path from z = 3 to 6 at x = 10: past both its ends.
        assert!(close(earth(10, 2), LAWN_MAP.path));
        assert!(close(earth(10, 6), LAWN_MAP.path));
        // Under the swing, and less a tile round it; a sofa wears nothing.
        assert!(close(earth(3, 9), LAWN_MAP.play));
        assert!(earth(2, 9) > 0.0);
        assert!(earth(2, 9) < earth(3, 9));
        assert_eq!(earth(10, 10), 0.0);
    }

    #[test]
    fn the_same_town_the_same_map_a_thing_moved_and_only_that_changes() {
        let bed = || town(&[thing(1, "raisedBed", 3, 9, 2, 1)]);
        let a = lawn_map(&bed(), &none(), None);
        let b = lawn_map(&bed(), &none(), None);
        assert_eq!(b, a);
        // Into the same map again with the bed gone: as a town without it.
        let again = lawn_map(&town(&[]), &none(), Some(b));
        assert_eq!(again, lawn_map(&town(&[]), &none(), None));
        assert_ne!(again, a);
    }

    #[test]
    fn into_the_same_map_with_plots_removed_added_and_moved_as_a_map_made_afresh() {
        let plots = |list: &[[f64; 4]]| -> WorldStructure {
            let mut w = town(&[]);
            w.plots = serde_json::from_value(Value::Array(
                list.iter()
                    .enumerate()
                    .map(|(id, [x, z, w, d])| {
                        json!({"id": id, "name": format!("{id}"), "x": x, "z": z, "w": w, "d": d, "public": false, "entry": null, "house": null})
                    })
                    .collect(),
            ))
            .unwrap();
            w
        };
        let first = plots(&[
            [1.0, 1.0, 6.0, 5.0],
            [8.0, 1.0, 6.0, 5.0],
            [1.0, 7.0, 6.0, 6.0],
            [8.0, 7.0, 7.0, 6.0],
        ]);
        let map = lawn_map(&first, &none(), None);
        let nexts = [
            plots(&[
                [1.0, 1.0, 6.0, 5.0],
                [1.0, 7.0, 6.0, 6.0],
                [8.0, 7.0, 7.0, 6.0],
            ]),
            plots(&[
                [1.0, 1.0, 6.0, 5.0],
                [9.0, 2.0, 5.0, 4.0],
                [1.0, 7.0, 6.0, 6.0],
                [8.0, 7.0, 7.0, 6.0],
            ]),
            plots(&[[2.0, 1.0, 8.0, 6.0], [1.0, 7.0, 6.0, 6.0]]),
            first,
        ];
        for next in &nexts {
            assert_eq!(
                lawn_map(next, &none(), Some(map.clone())),
                lawn_map(next, &none(), None)
            );
        }
    }

    #[test]
    fn a_towns_centre_is_kept_short_as_a_plot_is_the_land_round_it_stays_rough() {
        let mut world = town(&[]);
        world.meta = serde_json::from_value(json!({"seed": 7, "paths": [], "centre": [{"area": 0, "poly": [[0, 11], [0, 14], [16, 14], [16, 11]]}]})).unwrap();
        let map = lawn_map(&world, &none(), None);
        assert_eq!(at(&map, 1, 12)[3], 0);
        assert_eq!(at(&map, 1, 9)[3], 255);
        // (The town's outermost tiles are the land beyond it, centre or not.)
        assert_eq!(at(&map, 0, 12)[3], 255);
        // Into a map made for the town without the centre: made afresh.
        assert_eq!(
            lawn_map(&world, &none(), Some(lawn_map(&town(&[]), &none(), None))),
            map
        );
    }

    // not ported: lawn.test.ts "the same town ... again toBe(b)" (the identity of `into`, `bases` cache) and the partial `rects` update: the cache is left out.
}
