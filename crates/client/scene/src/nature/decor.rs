//! The garden dressing split into species, and the wind's numbers as the plant shaders sway them: a port of the
//! dressing and wind half of web/src/render/shared/nature.ts (S-07).

use super::PlantPlacement;
use crate::roads::road_meshes::town_roads;
use client_base::noise::hash;
use client_base::protocol_world::WorldStructure;
use client_worldgen::roads_index::road_index;
use std::f64::consts::PI;

/// A dressing's items: `[x, z, scale, yaw]` each.
pub type Decor = Vec<[f64; 4]>;

/// Clear distances for lot trees (trunk to edge, metres).
const TREE_CLEAR_STREET: f64 = 3.0;
const TREE_CLEAR_PATH: f64 = 1.3;
const TREE_CLEAR_HOUSE: f64 = 2.2;
const TREE_CLEAR_OBJECT: f64 = 1.0;

/// A rectangle (the viewed lot).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub x: f64,
    pub z: f64,
    pub w: f64,
    pub d: f64,
}

/// The distance from (px, pz) to a rectangle (0 inside).
fn gap(x: f64, z: f64, w: f64, d: f64, px: f64, pz: f64) -> f64 {
    libm::hypot(
        (x - px).max(0.0).max(px - (x + w)),
        (z - pz).max(0.0).max(pz - (z + d)),
    )
}

/// Moves a lot tree (by up to 2.5 m, staying on the viewed lot) until its trunk is clear of the roads (road,
/// sidewalk, kerb furniture and streetlights all stand within their width), garden paths and driveways, the house and
/// placed objects; None when no spot is.
fn clear_tree_spot(x: f64, z: f64, world: &WorldStructure, view: Option<View>) -> Option<[f64; 2]> {
    let roads = town_roads(world);
    let roads = road_index(&roads);
    let paths = world
        .meta
        .as_ref()
        .and_then(|m| m.paths.as_deref())
        .unwrap_or(&[]);
    let indoor_near = |px: f64, pz: f64, r: f64| -> bool {
        let mut tz = (pz - r).floor();
        while tz <= (pz + r).floor() {
            let mut tx = (px - r).floor();
            while tx <= (px + r).floor() {
                if !(tx < 0.0
                    || tz < 0.0
                    || tx >= world.width
                    || tz >= world.depth
                    || world.rooms[(tz * world.width + tx) as usize] == 0)
                    && gap(tx, tz, 1.0, 1.0, px, pz) < r
                {
                    return true;
                }
                tx += 1.0;
            }
            tz += 1.0;
        }
        false
    };
    let ok = |px: f64, pz: f64| {
        view.is_none_or(|v| {
            px > v.x + 0.8 && px < v.x + v.w - 0.8 && pz > v.z + 0.8 && pz < v.z + v.d - 0.8
        }) && !roads.on_road(px, pz, TREE_CLEAR_STREET, None)
            && paths
                .iter()
                .all(|r| gap(r.x, r.z, r.w, r.d, px, pz) >= TREE_CLEAR_PATH)
            && world
                .objects
                .iter()
                .all(|o| gap(o.x, o.z, o.w, o.d, px, pz) >= TREE_CLEAR_OBJECT)
            && !indoor_near(px, pz, TREE_CLEAR_HOUSE)
    };
    let mut r = 0.0;
    while r <= 2.5 {
        let steps = if r == 0.0 { 1 } else { 12 };
        for k in 0..steps {
            let a = (k as f64 / steps as f64) * PI * 2.0;
            let px = x + libm::cos(a) * r;
            let pz = z + libm::sin(a) * r;
            if ok(px, pz) {
                return Some([px, pz]);
            }
        }
        r += 0.5;
    }
    None
}

/// Fallen petals under a lot's tree in blossom (`nature_decor`): no plant (no bird lives in it, and it casts no shadow).
pub const PETALS: &str = "model.flowers.petals";
/// How far they lie, of the model's 2.3 m at a tree's scale 1.
const PETALS_SPREAD: f64 = 1.05;

/// The garden dressing (`nature_decor`'s) as placed, for the birds: its plants (not the petals fallen from them).
pub fn decor_plants(decor: &[(String, Decor)]) -> Vec<PlantPlacement> {
    decor
        .iter()
        .filter(|(key, _)| key != PETALS)
        .flat_map(|(key, items)| {
            items.iter().map(move |&[x, z, s, yaw]| PlantPlacement {
                key: key.clone(),
                x,
                y: 0.0,
                z,
                sx: s,
                sy: s,
                sz: s,
                yaw,
            })
        })
        .collect()
}

/// Splits the house builder's garden dressing (`model.tree` lot trees, `model.bush` foundation shrubs; items are
/// [x, z, scale, yaw]) into species. Lot trees mix oaks, maples, blossom, fruit, birch, magnolia and Japanese maple,
/// with fallen petals under the two in blossom; each house gets either a clipped hedge along its walls or a mixed
/// border of shrubs, hydrangeas, roses, lavender, clipped balls and beds of lupins and marigolds. Deterministic per
/// position. The species in the order they first come.
pub fn nature_decor(
    key: &str,
    items: &[[f64; 4]],
    world: Option<&WorldStructure>,
    view: Option<View>,
) -> Vec<(String, Decor)> {
    let mut out: Vec<(String, Decor)> = Vec::new();
    let mut put = |k: &str, item: [f64; 4]| match out.iter_mut().find(|(o, _)| o == k) {
        Some((_, list)) => list.push(item),
        None => out.push((k.to_string(), vec![item])),
    };
    if key == "model.tree" {
        for item in items {
            let h = hash((item[0] * 7.0).floor(), (item[1] * 7.0).floor(), 91.0);
            // Crowns are ~2 m in radius: keep trunks well off the sidewalk, its streetlights and props.
            let spot = match world {
                Some(w) => clear_tree_spot(item[0], item[1], w, view),
                None => Some([item[0], item[1]]),
            };
            let Some(spot) = spot else { continue };
            let species = if h < 0.24 {
                "model.tree"
            } else if h < 0.4 {
                "model.tree.maple"
            } else if h < 0.55 {
                "model.tree.blossom"
            } else if h < 0.68 {
                "model.tree.fruit"
            } else if h < 0.8 {
                "model.tree.birch"
            } else if h < 0.9 {
                "model.tree.magnolia"
            } else {
                "model.tree.japaneseMaple"
            };
            put(species, [spot[0], spot[1], item[2], item[3]]);
            // A tree in blossom has shed some of it: petals on the lawn under its crown.
            if species == "model.tree.blossom" || species == "model.tree.magnolia" {
                put(PETALS, [spot[0], spot[1], item[2] * PETALS_SPREAD, item[3]]);
            }
        }
    } else if key == "model.bush" && !items.is_empty() {
        // One border style per house (the first shrub's position stands in for the lot).
        let style = hash(
            (items[0][0] / 8.0).floor(),
            (items[0][1] / 8.0).floor(),
            92.0,
        );
        for item in items {
            let [x, z, s, _] = *item;
            let h = hash((x * 5.0).floor(), (z * 5.0).floor(), 93.0);
            if style < 0.4 {
                // Hedge segments run along the wall: shrubs sit at x + 0.5 (wall along x) or z + 0.5.
                let along_x = (x - x.floor() - 0.5).abs() < 0.05;
                put(
                    "model.hedge",
                    [
                        x,
                        z,
                        0.95 + (s - 0.55) * 0.2,
                        if along_x { 0.0 } else { PI / 2.0 },
                    ],
                );
            } else {
                // A mixed border: green shrubs with hydrangeas, roses, lavender and clipped balls among them, and a
                // bed of lupins or marigolds here and there.
                let kind = if h < 0.18 {
                    "model.bush"
                } else if h < 0.31 {
                    "model.bush.flowering"
                } else if h < 0.4 {
                    "model.bush.small"
                } else if h < 0.52 {
                    "model.garden.hydrangea"
                } else if h < 0.63 {
                    "model.garden.rosebush"
                } else if h < 0.73 {
                    "model.garden.lavender"
                } else if h < 0.81 {
                    "model.garden.boxwood"
                } else if h < 0.91 {
                    "model.garden.lupins"
                } else {
                    "model.garden.marigolds"
                };
                put(
                    kind,
                    [
                        x,
                        z,
                        s * if kind.starts_with("model.garden") {
                            1.25
                        } else {
                            1.1
                        },
                        item[3],
                    ],
                );
            }
        }
    } else if !items.is_empty() {
        out.push((key.to_string(), items.to_vec()));
    }
    out
}

// ---- Wind ---------------------------------------------------------------------------

/// The wind's gusts: `base + amp · sin(t · rate + phase · ph)`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gust {
    pub base: f64,
    pub amp: f64,
    pub rate: f64,
    pub phase: f64,
}

/// One sine of the sway: `weight · sin(t · rate + phase · ph)`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sway {
    pub weight: f64,
    pub rate: f64,
    pub phase: f64,
}

/// The wind's bend, as the vertex shader draws it and `wind_sway_at` follows it for what sits on a branch.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wind {
    /// Which way it blows (x, z).
    pub dir: [f64; 2],
    /// Phase per metre (x, z), so neighbours sway out of step.
    pub phase: [f64; 2],
    pub gust: Gust,
    pub sway: [Sway; 2],
    /// Bend (m per m² of height, per unit of sway).
    pub bend: f64,
}

/// The wind: a sway of two sines along `dir`, in gusts, phased by where each plant stands, bending a point by `bend` ×
/// its height in its model squared (m).
pub const WIND: Wind = Wind {
    dir: [0.8, 0.6],
    phase: [0.21, 0.17],
    gust: Gust {
        base: 0.6,
        amp: 0.4,
        rate: 0.37,
        phase: 0.5,
    },
    sway: [
        Sway {
            weight: 0.7,
            rate: 1.1,
            phase: 1.0,
        },
        Sway {
            weight: 0.3,
            rate: 2.3,
            phase: 1.7,
        },
    ],
    bend: 0.0022,
};

/// Per finish (primitive parts' `material`): x bend (per m^2 of height), y flutter amplitude (m), z flutter speed, w
/// flutter ramp (1/m). Foliage also gets its per-instance tint. None: no wind.
pub fn wind_kind(material: &str) -> Option<[f64; 4]> {
    match material {
        "material.finish.bark" => Some([WIND.bend, 0.0, 0.0, 0.0]),
        // (A tree's leaf cards, as the leaves they are.)
        "material.finish.foliage" | "material.finish.leafcards" => {
            Some([WIND.bend, 0.012, 3.1, 1.5])
        }
        _ => None,
    }
}

/// How far the wind bends a plant standing at (`px`, `pz`) at wind time `t` and `strength`, per m² of height up its
/// model (m, along `wind_direction`).
pub fn wind_sway_at(t: f64, strength: f64, px: f64, pz: f64) -> f64 {
    let ph = px * WIND.phase[0] + pz * WIND.phase[1];
    let g = WIND.gust;
    let gust = (g.base + g.amp * libm::sin(t * g.rate + ph * g.phase)) * strength;
    let mut sway = 0.0;
    for s in WIND.sway {
        sway += libm::sin(t * s.rate + ph * s.phase) * s.weight;
    }
    sway * gust * WIND.bend
}

/// The way (x, z) the wind bends a plant instance turned `yaw` and scaled `sx` across and `sz` deep: the wind's
/// direction in the world, but for a plant scaled unevenly (a hedge), as the shader bends it in the model's own space.
pub fn wind_direction(yaw: f64, sx: f64, sz: f64) -> [f64; 2] {
    let (c, s) = (libm::cos(yaw), libm::sin(yaw));
    let [dx, dz] = WIND.dir;
    let along = dx * c - dz * s;
    let across = (dx * s + dz * c) * libm::pow(sz / sx, 2.0);
    [along * c + across * s, -along * s + across * c]
}
