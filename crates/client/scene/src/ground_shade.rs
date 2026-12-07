//! Shade on the ground round things: a port of web/src/render/shared/groundShade.ts (W0-077).

use std::sync::LazyLock;

use client_base::js;
use client_base::protocol_build::{Axis, FenceKind};
use client_base::protocol_world::WorldStructure;
use client_base::storeys::{StoreyLayout, ground_depth};
use serde_json::json;

use crate::tune::tuned;

// The shade on the ground round what stands on it: a house's walls, fences and hedges, the things in a garden,
// a tree's trunk. Less of the sky reaches the ground at their foot, so it is darker there, most where they
// touch it and fading out over a distance that goes with their height. It is what makes a thing sit on the
// lawn instead of lying on a picture of one.
//
// One byte a texel over the town's ground, as fine as the lawn's mask (`GRASS.townTexels` a metre), which it
// shares a texture with (`pc/grass.ts`: the mask's second channel), so the blades and the ground under them
// read it with the read they already make (`pc/shaders/grass.ts`): no draw, no pass, the same on every preset.
// Made again only round what changed (`update_ground_shade`): a big world's is millions of texels.
// Paths, patios and floors don't read it (things there have their contact shadows, `contact_shadow`,
// which the blades hide on a lawn).
//
// Drawn only: made from the world as it stands, again whenever the lot changes (`townGrass`).

/// How dark and how far, each `[the share of the light taken at the foot, the reach in metres]`: an outside
/// wall's, a fence's or hedge's, a thing's (round its footprint, drawn in by `inset` m a side: few things
/// fill their tiles) and a tree's trunk (round the middle of its footprint, `trunk_radius` m). `falloff`: how
/// fast it fades with the distance (1: evenly; more: most of it close by). A thing's and a trunk's are light: at
/// [0.4, 0.6] and [0.6, 1.5], with the soil round a bed or a trunk under them, a crate and a planter stood in a
/// brown-black smudge heavier than a shadow, and a tree on a grey bare patch.
#[derive(Clone, Debug, PartialEq)]
pub struct GroundShade {
    pub wall: [f64; 2],
    pub fence: [f64; 2],
    pub thing: [f64; 2],
    pub trunk: [f64; 2],
    pub inset: f64,
    pub trunk_radius: f64,
    pub falloff: f64,
}

/// `GROUND_SHADE`, `tuned('shade', ...)`.
// pin:GROUND_SHADE begin
pub static GROUND_SHADE: LazyLock<GroundShade> = LazyLock::new(|| {
    let base = json!({
        "wall": [0.65, 1.8],
        "fence": [0.5, 0.9],
        "thing": [0.3, 0.5],
        "trunk": [0.4, 1.3],
        "inset": 0.14,
        "trunkRadius": 0.2,
        "falloff": 1.3,
    });
    let v = tuned("shade", &base);
    let n = |k: &str| v[k].as_f64().unwrap_or(f64::NAN);
    let p = |k: &str| {
        [
            v[k][0].as_f64().unwrap_or(f64::NAN),
            v[k][1].as_f64().unwrap_or(f64::NAN),
        ]
    };
    GroundShade {
        wall: p("wall"),
        fence: p("fence"),
        thing: p("thing"),
        trunk: p("trunk"),
        inset: n("inset"),
        trunk_radius: n("trunkRadius"),
        falloff: n("falloff"),
    }
});
// pin:GROUND_SHADE end

/// Half a wall's and a fence's thickness (m).
const HALF_WALL: f64 = 0.1;
const HALF_FENCE: f64 = 0.06;

/// How far (m) the shade lies at most past the tiles of what casts it, as `GROUND_SHADE` is now (`?tune=shade.…` may reach further).
pub fn shade_reach() -> f64 {
    let s = &*GROUND_SHADE;
    (s.wall[1] + HALF_WALL)
        .max(s.fence[1] + HALF_FENCE)
        .max(s.thing[1])
        .max(s.trunk[1] + s.trunk_radius)
}

/// Trees among the world's things (their kinds' ids): a trunk in the middle, not a footprint.
/// (`^(tree|pine|appleTree|lemonTree|garden\.(maple|cherry|birch|willow|spruce|japaneseMaple|palm|apple|lemon|oak))$`)
fn is_tree(def: &str) -> bool {
    if matches!(def, "tree" | "pine" | "appleTree" | "lemonTree") {
        return true;
    }
    matches!(
        def.strip_prefix("garden."),
        Some(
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
    )
}

/// The rectangles that shade the ground (m), `STAMP` numbers each: `x0, z0, x1, z1, strength, reach, over` (see `stamp`; `over` 1 or 0).
const STAMP: usize = 7;

/// A rectangle of texels, `[i0, j0, i1, j1]`, its last column and row included.
pub type TexelRect = [f64; 4];

/// The rectangle round all of `rects` (last ones included; none: `[Infinity, Infinity, -Infinity, -Infinity]`).
pub fn rect_bounds(rects: &[TexelRect]) -> TexelRect {
    let mut out: TexelRect = [
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    ];
    for [i0, j0, i1, j1] in rects {
        out[0] = out[0].min(*i0);
        out[1] = out[1].min(*j0);
        out[2] = out[2].max(*i1);
        out[3] = out[3].max(*j1);
    }
    out
}

/// Tiles `r` (last ones included) as the texels they cover, `n` a tile's side.
pub fn tile_texels(r: TexelRect, n: f64) -> TexelRect {
    [
        r[0] * n,
        r[1] * n,
        (r[2] + 1.0) * n - 1.0,
        (r[3] + 1.0) * n - 1.0,
    ]
}

/// `from`'s bytes within `tiles` (rectangles of `row` bytes a row, 4 a tile, last ones included; rows past `to`'s end left out) into `to`.
pub fn copy_rows(from: &[u8], to: &mut [u8], tiles: &[TexelRect], row: usize) {
    for [x0, z0, x1, z1] in tiles {
        let last = z1.min(to.len() as f64 / row as f64 - 1.0);
        let mut z = *z0;
        while z <= last {
            let a = (z * row as f64 + x0 * 4.0) as usize;
            let b = (z * row as f64 + (x1 + 1.0) * 4.0) as usize;
            // `subarray` clamps to `from`'s end.
            let src = &from[a.min(from.len())..b.min(from.len())];
            to[a..a + src.len()].copy_from_slice(src);
            z += 1.0;
        }
    }
}

/// The map's size in texels, `[W, D]`.
fn size(world: &WorldStructure, n: f64) -> [f64; 2] {
    [world.width * n, depth_of(world) * n]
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

/// `groundShade(world, n, into)`: `into` made again when it is the right size.
fn fill_into(world: &WorldStructure, n: f64, out: &mut Vec<u8>) {
    let [w, d] = size(world, n);
    if out.len() as f64 == w * d {
        out.fill(0);
    } else {
        *out = vec![0; (w * d) as usize];
    }
    let stamps = shade_stamps(world, None);
    for k in (0..stamps.len()).step_by(STAMP) {
        stamp(out, w, d, n, &stamps, k, None);
    }
}

/// The ground's shade for `world` now: `world.width * n` × its ground's depth `* n` bytes, rows along x, 0 none
/// and 255 all the light taken. Into `into` when it is that size.
pub fn ground_shade(world: &WorldStructure, n: f64, into: Option<Vec<u8>>) -> Vec<u8> {
    let mut out = into.unwrap_or_default();
    fill_into(world, n, &mut out);
    out
}

/// `out` (a map `ground_shade` made for this world's size) made the ground's shade for `world` now again only within
/// `rects` (texels, last ones included: round what changed since, a thing bought, a fence built, `lawnChanges`): the
/// same bytes as `ground_shade` makes, as long as nothing changed outside them and the things that stayed kept their
/// order (as `lawnChanges` makes sure). `rects` None, or `out` of another size: all of it. The texels made again (None: all).
/// (`out` is changed in place; the TS returns it as `shade`.)
pub fn update_ground_shade(
    world: &WorldStructure,
    n: f64,
    out: &mut Vec<u8>,
    rects: Option<&[TexelRect]>,
) -> Option<Vec<TexelRect>> {
    let [w, d] = size(world, n);
    let rects = match rects {
        Some(r) if out.len() as f64 == w * d => r,
        _ => {
            fill_into(world, n, out);
            return None;
        }
    };
    let changed: Vec<TexelRect> = rects
        .iter()
        .map(|r| {
            [
                r[0].max(0.0),
                r[1].max(0.0),
                r[2].min(w - 1.0),
                r[3].min(d - 1.0),
            ]
        })
        .filter(|r| r[0] <= r[2] && r[1] <= r[3])
        .collect();
    if changed.is_empty() {
        return Some(changed);
    }
    // (Only the stamps reaching them: most of a big world's are nowhere near.)
    let b = rect_bounds(&changed);
    let stamps = shade_stamps(
        world,
        Some([b[0] / n, b[1] / n, (b[2] + 1.0) / n, (b[3] + 1.0) / n]),
    );
    // Each cleared, and every stamp over it laid again in order.
    for r in &changed {
        let mut j = r[1];
        while j <= r[3] {
            let a = (j * w + r[0]) as usize;
            let e = (j * w + r[2] + 1.0) as usize;
            out[a..e].fill(0);
            j += 1.0;
        }
        for k in (0..stamps.len()).step_by(STAMP) {
            stamp(out, w, d, n, &stamps, k, Some(*r));
        }
    }
    Some(changed)
}

/// The texels stamp `k` of `stamps` reaches (`[i0, j0, i1, j1]`, empty where `i0 > i1` or `j0 > j1`).
fn reach_of(stamps: &[f64], k: usize, w: f64, d: f64, n: f64) -> TexelRect {
    let [x0, z0, x1, z1, reach] = [
        stamps[k],
        stamps[k + 1],
        stamps[k + 2],
        stamps[k + 3],
        stamps[k + 5],
    ];
    [
        ((x0 - reach) * n).floor().max(0.0),
        ((z0 - reach) * n).floor().max(0.0),
        (((x1 + reach) * n).ceil() - 1.0).min(w - 1.0),
        (((z1 + reach) * n).ceil() - 1.0).min(d - 1.0),
    ]
}

/// A rectangle's shade (m) into `out`: `strength` on it, fading out over `reach` round it. `over`: laid over what
/// is there (two things side by side shade more than one); else the darker of the two (a wall's segments, end to
/// end, are one wall). Only within `clip` if given.
fn stamp(
    out: &mut [u8],
    w: f64,
    d: f64,
    n: f64,
    stamps: &[f64],
    k: usize,
    clip: Option<TexelRect>,
) {
    let [x0, z0, x1, z1, strength, reach, over] = [
        stamps[k],
        stamps[k + 1],
        stamps[k + 2],
        stamps[k + 3],
        stamps[k + 4],
        stamps[k + 5],
        stamps[k + 6],
    ];
    if strength <= 0.0 || reach <= 0.0 {
        return;
    }
    // (Clipped: most stamps are nowhere near `clip`.)
    if let Some(c) = clip
        && (((x1 + reach) * n).ceil() - 1.0 < c[0]
            || ((x0 - reach) * n).floor() > c[2]
            || ((z1 + reach) * n).ceil() - 1.0 < c[1]
            || ((z0 - reach) * n).floor() > c[3])
    {
        return;
    }
    let [mut i0, mut j0, mut i1, mut j1] = reach_of(stamps, k, w, d, n);
    if let Some(c) = clip {
        i0 = i0.max(c[0]);
        j0 = j0.max(c[1]);
        i1 = i1.min(c[2]);
        j1 = j1.min(c[3]);
    }
    let falloff = GROUND_SHADE.falloff;
    let mut j = j0;
    while j <= j1 {
        let z = (j + 0.5) / n;
        let dz = (z0 - z).max(0.0).max(z - z1);
        let mut i = i0;
        while i <= i1 {
            let x = (i + 0.5) / n;
            let dx = (x0 - x).max(0.0).max(x - x1);
            let dist = (dx * dx + dz * dz).sqrt();
            if dist < reach {
                let t = 1.0 - dist / reach;
                let v = strength * libm::pow(t, falloff);
                let o = (j * w + i) as usize;
                let was = out[o] as f64 / 255.0;
                let laid = if over != 0.0 {
                    1.0 - (1.0 - was) * (1.0 - v)
                } else {
                    was.max(v)
                };
                // A `Uint8Array` store wraps.
                out[o] = js::to_int32(js::round(255.0 * laid)) as u8;
            }
            i += 1.0;
        }
        j += 1.0;
    }
}

/// What shades the ground in `world`, in the order it is laid: outside walls, diagonals, fences, things and trunks;
/// only those reaching `box_` (m, `[x0, z0, x1, z1]`) if given.
fn shade_stamps(world: &WorldStructure, box_: Option<[f64; 4]>) -> Vec<f64> {
    let s = &*GROUND_SHADE;
    let (tw, td) = (world.width, depth_of(world));
    let mut list: Vec<f64> = Vec::new();
    // (Whether a rectangle, with `reach` round it, misses the box: checked before anything else of a wall or a thing.)
    let far = |x0: f64, z0: f64, x1: f64, z1: f64, reach: f64| -> bool {
        box_.is_some_and(|b| {
            x1 + reach < b[0] || x0 - reach > b[2] || z1 + reach < b[1] || z0 - reach > b[3]
        })
    };
    let mut push = |x0: f64, z0: f64, x1: f64, z1: f64, strength: f64, reach: f64, over: f64| {
        if !far(x0, z0, x1, z1, reach) {
            list.extend_from_slice(&[x0, z0, x1, z1, strength, reach, over]);
        }
    };
    let rooms = &world.rooms;
    let outdoors = |x: f64, z: f64| {
        x < 0.0
            || z < 0.0
            || x >= tw
            || z >= td
            || rooms.get((z * world.width + x) as usize) == Some(&0)
    };
    // Outside walls (one with a room on both its sides shades no ground).
    let [ws, wr] = s.wall;
    for e in &world.walls {
        if far(e.x - 1.0, e.z - 1.0, e.x + 1.0, e.z + 1.0, wr) {
            continue;
        }
        if e.axis == Axis::H {
            if e.z > td || !(outdoors(e.x, e.z - 1.0) || outdoors(e.x, e.z)) {
                continue;
            }
            push(
                e.x,
                e.z - HALF_WALL,
                e.x + 1.0,
                e.z + HALF_WALL,
                ws,
                wr,
                0.0,
            );
        } else {
            if e.z >= td || !(outdoors(e.x - 1.0, e.z) || outdoors(e.x, e.z)) {
                continue;
            }
            push(
                e.x - HALF_WALL,
                e.z,
                e.x + HALF_WALL,
                e.z + 1.0,
                ws,
                wr,
                0.0,
            );
        }
    }
    for d in world.diagonals.iter().flatten() {
        // (A diagonal wall: its tile's middle, as far as its corners.)
        if d.z < td && (d.rooms[0] == 0.0 || d.rooms[1] == 0.0) {
            push(d.x + 0.3, d.z + 0.3, d.x + 0.7, d.z + 0.7, ws, wr, 0.0);
        }
    }
    let [fs, fr] = s.fence;
    for e in world.fences.iter().flatten() {
        if e.kind == FenceKind::Gate || far(e.x - 1.0, e.z - 1.0, e.x + 1.0, e.z + 1.0, fr) {
            continue;
        }
        if e.axis == Axis::H {
            if e.z <= td {
                push(
                    e.x,
                    e.z - HALF_FENCE,
                    e.x + 1.0,
                    e.z + HALF_FENCE,
                    fs,
                    fr,
                    0.0,
                );
            }
        } else if e.z < td {
            push(
                e.x - HALF_FENCE,
                e.z,
                e.x + HALF_FENCE,
                e.z + 1.0,
                fs,
                fr,
                0.0,
            );
        }
    }
    // Things outdoors on the ground, and trunks.
    let [os, or] = s.thing;
    let [ts, tr] = s.trunk;
    for o in &world.objects {
        if o.z >= td || o.lift.is_some() {
            continue;
        }
        let off = o.offset.unwrap_or([0.0, 0.0]);
        let cx = o.x + o.w / 2.0 + off[0] / 100.0;
        let cz = o.z + o.d / 2.0 + off[1] / 100.0;
        // (Its stamp lies within its tiles, as moved by its offset.)
        if far(
            cx - o.w / 2.0,
            cz - o.d / 2.0,
            cx + o.w / 2.0,
            cz + o.d / 2.0,
            or.max(tr),
        ) || !outdoors(o.x, o.z)
        {
            continue;
        }
        if is_tree(&o.def) {
            push(
                cx - s.trunk_radius,
                cz - s.trunk_radius,
                cx + s.trunk_radius,
                cz + s.trunk_radius,
                ts,
                tr,
                1.0,
            );
            continue;
        }
        // (A resized thing's own size, turned as its footprint is.)
        let turned = o.rot % 2.0 == 1.0;
        let (sw, sd) = match o.size {
            Some(z) => (
                z[if turned { 1 } else { 0 }] / 100.0,
                z[if turned { 0 } else { 1 }] / 100.0,
            ),
            None => (o.w, o.d),
        };
        let hw = 0.1_f64.max(sw.min(o.w) / 2.0 - s.inset);
        let hd = 0.1_f64.max(sd.min(o.d) / 2.0 - s.inset);
        push(cx - hw, cz - hd, cx + hw, cz + hd, os, or, 1.0);
    }
    list
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    const W: usize = 16;
    const D: usize = 14;
    const N: f64 = 4.0;

    /// A 16 × 14 town with a 3 × 3 room at (5, 5) and a fence along x = 12 from z = 9 to 11.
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
            "objects": objects, "sims": [], "households": [], "plots": [], "exits": [],
            "rooms": rooms, "walls": walls, "openings": [],
            "fences": [
                {"axis": "v", "x": 12, "z": 9, "kind": "fence"},
                {"axis": "v", "x": 12, "z": 10, "kind": "fence"},
            ],
            "meta": null,
            "meshes": {"walls": empty, "wallsLow": empty, "floors": empty},
        }))
        .unwrap()
    }

    fn thing(id: u32, def: &str, x: u32, z: u32, w: u32, d: u32) -> Value {
        json!({"id": id, "def": def, "x": x, "z": z, "w": w, "d": d, "rot": 0, "quality": 0, "sellValue": null})
    }

    /// The shade at a point (m).
    fn at(map: &[u8], x: f64, z: f64) -> f64 {
        map[(z * N).floor() as usize * W * N as usize + (x * N).floor() as usize] as f64 / 255.0
    }

    #[test]
    fn darkest_at_the_foot_of_an_outside_wall_fading_out_none_in_the_open() {
        let map = ground_shade(&town(&[]), N, None);
        assert_eq!(map.len(), W * N as usize * D * N as usize);
        let [strength, reach] = GROUND_SHADE.wall;
        assert!(at(&map, 6.5, 8.3) > strength * 0.7);
        assert!(at(&map, 6.5, 8.3) <= strength + 0.01);
        assert!(at(&map, 6.5, 8.9) < at(&map, 6.5, 8.3));
        assert!(at(&map, 6.5, 8.9) > 0.0);
        assert_eq!(at(&map, 6.5, 8.0 + reach + 0.5), 0.0);
        assert_eq!(at(&map, 2.0, 2.0), 0.0);
    }

    #[test]
    fn a_fence_shades_less_far_than_a_wall() {
        let map = ground_shade(&town(&[]), N, None);
        assert!(at(&map, 12.2, 10.0) > 0.2);
        assert_eq!(at(&map, 12.0 + GROUND_SHADE.fence[1] + 0.3, 10.0), 0.0);
        assert!(GROUND_SHADE.fence[1] < GROUND_SHADE.wall[1]);
    }

    #[test]
    fn a_thing_shades_the_ground_round_its_footprint_a_tree_round_its_trunk() {
        let chair = thing(1, "chairGarden", 2, 11, 1, 1);
        let tree = thing(2, "garden.maple", 13, 2, 2, 2);
        let map = ground_shade(&town(&[chair, tree]), N, None);
        assert!(at(&map, 2.5, 11.5) > GROUND_SHADE.thing[0] * 0.9);
        assert!(at(&map, 3.1, 11.5) > 0.0);
        assert_eq!(at(&map, 2.5 + 0.5 + GROUND_SHADE.thing[1] + 0.2, 11.5), 0.0);
        // The tree: its trunk in the middle of its two tiles.
        assert!(at(&map, 14.0, 3.0) > GROUND_SHADE.trunk[0] * 0.9);
        assert_eq!(
            at(
                &map,
                14.0 + GROUND_SHADE.trunk_radius + GROUND_SHADE.trunk[1] + 0.3,
                3.0
            ),
            0.0
        );
    }

    #[test]
    fn nothing_from_a_thing_indoors_or_standing_on_a_top() {
        let bare = ground_shade(&town(&[]), N, None);
        let indoors = thing(1, "sofa", 6, 6, 1, 1);
        let mut on_top = thing(2, "vase", 2, 11, 1, 1);
        on_top["lift"] = json!(0.8);
        assert_eq!(ground_shade(&town(&[indoors, on_top]), N, None), bare);
    }

    #[test]
    fn made_again_only_within_rectangles_round_what_changed() {
        let chair = thing(1, "chairGarden", 2, 11, 1, 1);
        let tree = thing(2, "garden.maple", 13, 2, 2, 2);
        let mut map = ground_shade(&town(std::slice::from_ref(&chair)), N, None);
        // (A thing's tiles, 3 round them: its shade's reach and more, in texels.)
        let round = |o: &Value| -> TexelRect {
            let g = |k: &str| o[k].as_f64().unwrap();
            [
                (g("x") - 3.0) * N,
                (g("z") - 3.0) * N,
                (g("x") + g("w") + 3.0) * N - 1.0,
                (g("z") + g("d") + 3.0) * N - 1.0,
            ]
        };
        // A tree bought beside it, then the chair moved next to the tree (their shades laid over each other), then sold.
        let mut moved = chair.clone();
        moved["x"] = json!(12);
        moved["z"] = json!(3);
        let cases: [(Vec<Value>, Vec<TexelRect>); 3] = [
            (vec![chair.clone(), tree.clone()], vec![round(&tree)]),
            (
                vec![moved.clone(), tree.clone()],
                vec![round(&chair), round(&moved)],
            ),
            (vec![tree.clone()], vec![round(&moved)]),
        ];
        for (objects, rects) in &cases {
            let changed = update_ground_shade(&town(objects), N, &mut map, Some(rects));
            assert_eq!(changed.map(|c| c.len()), Some(rects.len()));
            assert_eq!(map, ground_shade(&town(objects), N, None));
        }
        // Nothing changed: no texel made again; no rectangles: all of them.
        let tree_town = town(std::slice::from_ref(&tree));
        assert_eq!(
            update_ground_shade(&tree_town, N, &mut map, Some(&[])),
            Some(vec![])
        );
        assert_eq!(update_ground_shade(&tree_town, N, &mut map, None), None);
    }

    #[test]
    fn made_again_into_the_same_bytes() {
        let first = ground_shade(&town(&[]), N, None);
        let copy = first.clone();
        assert_eq!(ground_shade(&town(&[]), N, Some(first)), copy);
    }
}
