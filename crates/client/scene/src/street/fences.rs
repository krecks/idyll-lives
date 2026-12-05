//! Fences and gates (`render/shared/fences.ts`): one baked mesh of every fence edge in its style (picket, ranch rails,
//! slats, wrought iron, a low stone wall), posts on the grid corners they share, a gate a framed leaf between two stout
//! posts. A hedge is the street's hedge model, one instance per edge. The street writes other lots' fences into its own
//! meshes with `write_fences`; `plan_fences` writes a lot's with its gates' leaves (`GateLeaf`), which swing
//! (`swung_gate`).

use super::Inst;
use super::painter::Painter;
use crate::cars::hash;
use crate::geometry::{EASE, Geo};
use client_base::content_types_b::{FenceKind as Style, FenceStyleDef};
use client_base::js;
use client_base::pmath;
use client_base::protocol_build::{Axis, FenceEdge, FenceKind};
use std::collections::{HashMap, HashSet};

fn fallback() -> FenceStyleDef {
    FenceStyleDef {
        id: "picket".into(),
        label: "Picket".into(),
        kind: Style::Picket,
        color: "#F2F0EA".into(),
        height: Some(1.0),
        price: None,
    }
}
const IRON: &str = "#2B2D30";
fn hedge_gate() -> FenceStyleDef {
    FenceStyleDef {
        id: "hedgeGate".into(),
        label: "Gate".into(),
        kind: Style::Rails,
        color: "#7C6146".into(),
        height: Some(1.05),
        price: None,
    }
}
/// The hedge model's length along its run at scale 1.
const HEDGE_LENGTH: f64 = 1.05;
/// How far out from its post a gate leaf's hinge stands, along the fence.
const GATE_HINGE: f64 = 0.08;

/// A gate's leaf in the fences' mesh: its vertices, and where it turns.
#[derive(Clone, Debug)]
pub struct GateLeaf {
    pub axis: Axis,
    pub centre: [f64; 2],
    pub hinge: [f64; 2],
    pub along: [f64; 2],
    pub first: usize,
    pub rest: Vec<f32>,
    pub rest_normals: Vec<f32>,
    pub y: f64,
    pub posts: Vec<GatePost>,
}

/// A gate's post in the fences' mesh: its corner, the ground it stands on (m), its vertices (`count` from `first`).
#[derive(Clone, Debug, PartialEq)]
pub struct GatePost {
    pub x: f64,
    pub z: f64,
    pub y: f64,
    pub first: usize,
    pub count: usize,
}

/// The fences' geometry, their gates' leaves in it, and the hedges' instances.
pub struct FencePlan {
    pub geo: Geo,
    pub gates: Vec<GateLeaf>,
    pub hedges: Vec<Inst>,
}

/// What `write_fences` writes besides the geometry, and what it asks (see the TS's `writeFences`).
#[derive(Default)]
pub struct FenceOut<'a> {
    /// The gates' leaves (None: drawn shut, not kept).
    pub gates: Option<&'a mut Vec<GateLeaf>>,
    pub hedges: Option<&'a mut Vec<Inst>>,
    pub hedge_boxes: bool,
    pub posts_from: Option<&'a [FenceEdge]>,
    pub post_here: Option<&'a dyn Fn(f64, f64) -> bool>,
    pub wall_at: Option<&'a dyn Fn(f64, f64) -> bool>,
    pub ground: Option<&'a dyn Fn(f64, f64) -> f64>,
}

/// Writes all fences and gates (None when there are none).
pub fn plan_fences(
    fences: &[FenceEdge],
    styles: &[FenceStyleDef],
    hedge_boxes: bool,
    wall_at: Option<&dyn Fn(f64, f64) -> bool>,
    ground: Option<&dyn Fn(f64, f64) -> f64>,
) -> Option<FencePlan> {
    if fences.is_empty() {
        return None;
    }
    let mut p = Painter::new(Geo::new());
    let mut gates = Vec::new();
    let mut hedges = Vec::new();
    write_fences(
        &mut p,
        fences,
        styles,
        FenceOut {
            gates: Some(&mut gates),
            hedges: Some(&mut hedges),
            hedge_boxes,
            wall_at,
            ground,
            ..Default::default()
        },
    );
    Some(FencePlan {
        geo: p.geo,
        gates,
        hedges,
    })
}

/// Writes fences and gates into `p` (posts where they meet or end, once per grid corner); see `FenceOut`.
pub fn write_fences(
    p: &mut Painter,
    fences: &[FenceEdge],
    styles: &[FenceStyleDef],
    out: FenceOut,
) {
    let was = p.geo.ease;
    p.geo.easing(EASE);
    write_all(p, fences, styles, out);
    p.geo.easing(was);
}

fn key(x: f64, z: f64) -> (i64, i64) {
    ((x * 2.0) as i64, (z * 2.0) as i64)
}

fn ends_of(f: &FenceEdge) -> [(f64, f64); 2] {
    if f.axis == Axis::H {
        [(f.x, f.z), (f.x + 1.0, f.z)]
    } else {
        [(f.x, f.z), (f.x, f.z + 1.0)]
    }
}

fn height(s: &FenceStyleDef) -> f64 {
    s.height.unwrap_or(1.0)
}

fn write_all(p: &mut Painter, fences: &[FenceEdge], styles: &[FenceStyleDef], out: FenceOut) {
    let FenceOut {
        mut gates,
        mut hedges,
        hedge_boxes,
        posts_from,
        post_here,
        wall_at,
        ground,
    } = out;
    let fb = fallback();
    let style_of = |f: &FenceEdge| -> FenceStyleDef {
        styles
            .get(f.style.unwrap_or(0.0) as usize)
            .or(styles.first())
            .unwrap_or(&fb)
            .clone()
    };
    struct Post {
        x: f64,
        z: f64,
        style: FenceStyleDef,
        gate: bool,
    }
    // Posts where fences meet or end: once per grid corner (in first-seen order), in the tallest style there.
    let mut order: Vec<(i64, i64)> = Vec::new();
    let mut posts: HashMap<(i64, i64), Post> = HashMap::new();
    let from = posts_from.unwrap_or(fences);
    for f in from {
        let style = style_of(f);
        for (x, z) in ends_of(f) {
            let k = key(x, z);
            match posts.get_mut(&k) {
                Some(had) if height(&style) > height(&had.style) => {
                    let gate = f.kind == FenceKind::Gate || had.gate;
                    *had = Post {
                        x,
                        z,
                        style: style.clone(),
                        gate,
                    };
                }
                Some(had) => {
                    if f.kind == FenceKind::Gate {
                        had.gate = true;
                    }
                }
                None => {
                    order.push(k);
                    posts.insert(
                        k,
                        Post {
                            x,
                            z,
                            style: style.clone(),
                            gate: f.kind == FenceKind::Gate,
                        },
                    );
                }
            }
        }
    }
    let gate_corners = gate_corners_of(from);
    let hg = hedge_gate();
    for f in fences {
        let style = style_of(f);
        let y = ground.map_or(0.0, |g| {
            if f.axis == Axis::H {
                g(f.x + 0.5, f.z)
            } else {
                g(f.x, f.z + 0.5)
            }
        });
        p.at(
            f.x,
            f.z,
            if f.axis == Axis::H {
                0.0
            } else {
                -std::f64::consts::PI / 2.0
            },
            y,
        );
        if f.kind != FenceKind::Gate {
            if style.kind != Style::Hedge {
                panel(p, &style);
            } else {
                let h = hedge_of(f, &gate_corners, wall_at);
                if let Some(list) = hedges.as_deref_mut() {
                    list.push(if y != 0.0 { h.with_y(y) } else { h });
                }
                if hedge_boxes {
                    p.paint(&style.color, 0.9, 0.0).r#box(
                        0.0,
                        0.0,
                        -0.38,
                        1.0,
                        height(&style),
                        0.38,
                        "ny",
                    );
                }
            }
            continue;
        }
        let first = p.geo.vertex_count();
        gate(
            p,
            if style.kind == Style::Hedge {
                &hg
            } else {
                &style
            },
        );
        let Some(list) = gates.as_deref_mut() else {
            continue;
        };
        let [hx, _, hz] = p.p(GATE_HINGE, 0.0, 0.0);
        list.push(GateLeaf {
            axis: f.axis,
            centre: if f.axis == Axis::H {
                [f.x + 0.5, f.z]
            } else {
                [f.x, f.z + 0.5]
            },
            hinge: [hx, hz],
            along: if f.axis == Axis::H {
                [1.0, 0.0]
            } else {
                [0.0, 1.0]
            },
            first,
            rest: p.geo.pos()[first * 3..].iter().map(|v| *v as f32).collect(),
            rest_normals: p.geo.nor()[first * 3..].iter().map(|v| *v as f32).collect(),
            y,
            posts: Vec::new(),
        });
    }
    // Each gate's posts, by corner.
    let mut leaves_at: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    for (i, leaf) in gates
        .as_deref()
        .map_or(&[][..], |v| &v[..])
        .iter()
        .enumerate()
    {
        let [cx, cz] = leaf.centre;
        let ks = if leaf.axis == Axis::H {
            [key(cx - 0.5, cz), key(cx + 0.5, cz)]
        } else {
            [key(cx, cz - 0.5), key(cx, cz + 0.5)]
        };
        for k in ks {
            leaves_at.entry(k).or_default().push(i);
        }
    }
    let ends: HashSet<(i64, i64)> = fences
        .iter()
        .flat_map(|f| ends_of(f).map(|(x, z)| key(x, z)))
        .collect();
    for k in order {
        let post = &posts[&k];
        if !ends.contains(&k) {
            continue;
        }
        if post_here.is_some_and(|h| !h(post.x, post.z)) {
            continue;
        }
        if matches!(post.style.kind, Style::Stone | Style::Hedge) && !post.gate {
            continue;
        }
        if wall_at.is_some_and(|w| w(post.x, post.z)) {
            continue;
        }
        let y = ground.map_or(0.0, |g| g(post.x, post.z));
        let first = p.geo.vertex_count();
        p.at(post.x, post.z, 0.0, y);
        post_at(
            p,
            if post.style.kind == Style::Hedge {
                &hg
            } else {
                &post.style
            },
            post.gate,
        );
        let Some(leaves) = leaves_at.get(&k) else {
            continue;
        };
        let gate_post = GatePost {
            x: post.x,
            z: post.z,
            y,
            first,
            count: p.geo.vertex_count() - first,
        };
        if let Some(list) = gates.as_deref_mut() {
            for &i in leaves {
                list[i].posts.push(gate_post.clone());
            }
        }
    }
}

/// The hedge model's instances for the hedge-style fences among `fences` (not their gates); `wall_at` as
/// `FenceOut`'s.
pub fn fence_hedges(
    fences: &[FenceEdge],
    styles: &[FenceStyleDef],
    wall_at: Option<&dyn Fn(f64, f64) -> bool>,
) -> Vec<Inst> {
    let gate_corners = gate_corners_of(fences);
    fences
        .iter()
        .filter(|f| {
            f.kind == FenceKind::Fence
                && styles
                    .get(f.style.unwrap_or(0.0) as usize)
                    .or(styles.first())
                    .is_some_and(|s| s.kind == Style::Hedge)
        })
        .map(|f| hedge_of(f, &gate_corners, wall_at))
        .collect()
}

fn gate_corners_of(fences: &[FenceEdge]) -> HashSet<(i64, i64)> {
    let mut corners = HashSet::new();
    for f in fences {
        if f.kind != FenceKind::Gate {
            continue;
        }
        for (x, z) in ends_of(f) {
            corners.insert(key(x, z));
        }
    }
    corners
}

const HEDGE_GATE_GAP: f64 = 0.12;

/// A hedge edge's stretch (`hedge_at`), but clear of a gate's post or a wall's corner (`wall_at`) at either end: one
/// as planted runs past its corners, through a house's corner into its room.
fn hedge_of(
    f: &FenceEdge,
    gate_corners: &HashSet<(i64, i64)>,
    wall_at: Option<&dyn Fn(f64, f64) -> bool>,
) -> Inst {
    let (x, z) = if f.axis == Axis::H {
        (f.x + 0.5, f.z)
    } else {
        (f.x, f.z + 0.5)
    };
    let plain = hedge_at(x, z, f.axis);
    let [(sx, sz), (ex, ez)] = ends_of(f);
    let stop =
        |x: f64, z: f64| gate_corners.contains(&key(x, z)) || wall_at.is_some_and(|w| w(x, z));
    let (at_start, at_end) = (stop(sx, sz), stop(ex, ez));
    if !at_start && !at_end {
        return plain;
    }
    let length = plain.s * HEDGE_LENGTH;
    let (from, scale) = if at_start && at_end {
        (HEDGE_GATE_GAP, (1.0 - 2.0 * HEDGE_GATE_GAP) / HEDGE_LENGTH)
    } else if at_start {
        (HEDGE_GATE_GAP, plain.s)
    } else {
        (1.0 - HEDGE_GATE_GAP - length, plain.s)
    };
    let mid = from + (scale * HEDGE_LENGTH) / 2.0 - 0.5;
    let (cx, cz) = if f.axis == Axis::H {
        (x + mid, z)
    } else {
        (x, z + mid)
    };
    Inst::new(
        cx,
        cz,
        scale,
        if at_start && at_end { scale } else { plain.sy },
        plain.yaw,
    )
}

/// The grid corners where a wall ends or turns (`x:z`).
pub fn wall_corners<'a>(
    walls: impl IntoIterator<Item = (Axis, f64, f64)> + 'a,
) -> HashSet<(i64, i64)> {
    let mut corners = HashSet::new();
    for (axis, x, z) in walls {
        corners.insert(key(x, z));
        corners.insert(if axis == Axis::H {
            key(x + 1.0, z)
        } else {
            key(x, z + 1.0)
        });
    }
    corners
}

/// Whether `corners` (`wall_corners`) has the corner (x, z).
pub fn has_corner(corners: &HashSet<(i64, i64)>, x: f64, z: f64) -> bool {
    corners.contains(&key(x, z))
}

/// One edge's stretch of clipped hedge, centred on (x, z) along its edge.
pub fn hedge_at(x: f64, z: f64, axis: Axis) -> Inst {
    let s = (1.0 / HEDGE_LENGTH) * (1.04 + hash(x, z, 60.0) * 0.05);
    Inst::new(
        x,
        z,
        s,
        s,
        (if axis == Axis::H {
            0.0
        } else {
            std::f64::consts::PI / 2.0
        }) + (if hash(x, z, 62.0) < 0.5 {
            0.0
        } else {
            std::f64::consts::PI
        }),
    )
}

/// A gate's leaf `open` of the way about its hinge, its latch end towards `towards`: its positions and normals.
pub fn swung_gate(gate: &GateLeaf, open: f64, towards: f64) -> (Vec<f32>, Vec<f32>) {
    let (rest, nrest, hinge, along) = (&gate.rest, &gate.rest_normals, gate.hinge, gate.along);
    let across = if gate.axis == Axis::H {
        [0.0, towards]
    } else {
        [towards, 0.0]
    };
    let turn = (if along[1] * across[0] - along[0] * across[1] >= 0.0 {
        1.0
    } else {
        -1.0
    }) * (std::f64::consts::PI / 2.0)
        * open;
    let (c, s) = (pmath::cos(turn), pmath::sin(turn));
    let mut pos = vec![0f32; rest.len()];
    let mut nor = vec![0f32; rest.len()];
    let mut i = 0;
    while i < rest.len() {
        let dx = rest[i] as f64 - hinge[0];
        let dz = rest[i + 2] as f64 - hinge[1];
        pos[i] = (hinge[0] + dx * c + dz * s) as f32;
        pos[i + 1] = rest[i + 1];
        pos[i + 2] = (hinge[1] - dx * s + dz * c) as f32;
        let (nx, nz) = (nrest[i] as f64, nrest[i + 2] as f64);
        nor[i] = (nx * c + nz * s) as f32;
        nor[i + 1] = nrest[i + 1];
        nor[i + 2] = (-nx * s + nz * c) as f32;
        i += 3;
    }
    (pos, nor)
}

fn rough(k: Style) -> f64 {
    match k {
        Style::Picket => 0.6,
        Style::Rails => 0.8,
        Style::Slats => 0.55,
        Style::Iron => 0.45,
        Style::Stone => 0.95,
        Style::Hedge => 0.9,
    }
}

/// A grid-corner post (stouter beside a gate).
fn post_at(p: &mut Painter, s: &FenceStyleDef, gate: bool) {
    let h = height(s) + if gate { 0.08 } else { 0.04 };
    let r = match s.kind {
        Style::Iron => {
            if gate {
                0.06
            } else {
                0.035
            }
        }
        Style::Stone => 0.2,
        _ => {
            if gate {
                0.07
            } else {
                0.05
            }
        }
    };
    let colour = &s.color;
    p.paint(
        colour,
        rough(s.kind),
        if s.kind == Style::Iron { 0.4 } else { 0.0 },
    );
    p.r#box(-r, 0.0, -r, r, h, r, "ny");
    if matches!(s.kind, Style::Picket | Style::Rails) {
        p.paint(&shade(colour, 0.92), rough(s.kind), 0.0).r#box(
            -r - 0.015,
            h,
            -r - 0.015,
            r + 0.015,
            h + 0.035,
            r + 0.015,
            "ny",
        );
    }
    if s.kind == Style::Iron {
        p.r#box(-0.03, h, -0.03, 0.03, h + 0.07, 0.03, "ny");
    }
}

const ENDS: &str = "nx px";

/// One metre of fence between two posts.
fn panel(p: &mut Painter, s: &FenceStyleDef) {
    let h = height(s);
    p.paint(
        &s.color,
        rough(s.kind),
        if s.kind == Style::Iron { 0.4 } else { 0.0 },
    );
    match s.kind {
        Style::Picket => {
            for y in [0.25 * h, 0.7 * h] {
                p.r#box(0.0, y, -0.03, 1.0, y + 0.06, -0.01, &format!("ny {ENDS}"));
            }
            let mut x = 0.12;
            while x < 0.95 {
                for (z, n) in [(0.01, 1.0), (-0.01, -1.0)] {
                    p.poly(
                        &[
                            [x - 0.036, 0.05, z],
                            [x + 0.036, 0.05, z],
                            [x + 0.036, h * 0.86, z],
                            [x, h * 0.94, z],
                            [x - 0.036, h * 0.86, z],
                        ],
                        [0.0, 0.0, n],
                    );
                }
                x += 0.15;
            }
        }
        Style::Rails => {
            for y in [0.22, 0.52, 0.82] {
                p.r#box(
                    0.0,
                    y * h,
                    -0.025,
                    1.0,
                    y * h + 0.09,
                    0.025,
                    &format!("ny {ENDS}"),
                );
            }
        }
        Style::Slats => {
            let mut y = 0.06;
            while y + 0.09 <= h {
                p.r#box(0.0, y, -0.02, 1.0, y + 0.09, 0.02, ENDS);
                y += 0.12;
            }
        }
        Style::Iron => {
            p.r#box(0.0, 0.1, -0.012, 1.0, 0.13, 0.012, ENDS);
            p.r#box(0.0, h - 0.12, -0.012, 1.0, h - 0.09, 0.012, ENDS);
            let mut x = 0.1;
            while x < 0.95 {
                p.r#box(x - 0.01, 0.02, -0.01, x + 0.01, h - 0.02, 0.01, "ny py");
                p.r#box(x - 0.02, h - 0.02, -0.02, x + 0.02, h + 0.02, 0.02, "ny");
                x += 0.1;
            }
        }
        Style::Stone => {
            p.r#box(-0.16, 0.0, -0.16, 1.16, h - 0.06, 0.16, "ny");
            p.paint(&shade(&s.color, 1.12), 0.9, 0.0).r#box(
                -0.19,
                h - 0.06,
                -0.19,
                1.19,
                h,
                0.19,
                "ny",
            );
        }
        Style::Hedge => {}
    }
}

/// A gate leaf: a frame with a brace, filled in the fence's style (iron in a stone wall).
fn gate(p: &mut Painter, s: &FenceStyleDef) {
    let stone = s.kind == Style::Stone;
    let h = if stone { 1.0 } else { height(s) };
    let colour = if stone { IRON } else { s.color.as_str() };
    let (x0, x1, y0, y1) = (0.09, 0.91, 0.06, h * 0.92);
    let t = if s.kind == Style::Iron || stone {
        0.012
    } else {
        0.03
    };
    let metal = if stone || s.kind == Style::Iron {
        0.4
    } else {
        0.0
    };
    let rk = rough(if stone { Style::Iron } else { s.kind });
    p.paint(&shade(colour, 0.9), rk, metal);
    p.r#box(x0, y0, -t, x1, y0 + 0.07, t, "");
    p.r#box(x0, y1 - 0.07, -t, x1, y1, t, "");
    p.r#box(x0, y0, -t, x0 + 0.06, y1, t, "");
    p.r#box(x1 - 0.06, y0, -t, x1, y1, t, "");
    p.paint(colour, rk, metal);
    if s.kind == Style::Iron || stone {
        let mut x = x0 + 0.12;
        while x < x1 - 0.06 {
            p.r#box(x - 0.01, y0, -0.01, x + 0.01, y1, 0.01, "");
            x += 0.1;
        }
        return;
    }
    let (bx0, by0, bx1, by1) = (x0 + 0.06, y0 + 0.07, x1 - 0.06, y1 - 0.07);
    let w = 0.04;
    for (z, n) in [(t + 0.01, 1.0), (-t - 0.01, -1.0)] {
        p.poly(
            &[
                [bx0, by0, z],
                [bx0 + w, by0, z],
                [bx1, by1 - w, z],
                [bx1, by1, z],
                [bx1 - w, by1, z],
                [bx0, by0 + w, z],
            ],
            [0.0, 0.0, n],
        );
    }
    if s.kind == Style::Picket {
        let mut x = x0 + 0.11;
        while x < x1 - 0.06 {
            p.r#box(x - 0.03, y0, -0.01, x + 0.03, y1 + 0.04, 0.01, "");
            x += 0.13;
        }
    } else if s.kind == Style::Slats {
        let mut y = y0 + 0.1;
        while y + 0.08 < y1 - 0.06 {
            p.r#box(x0 + 0.06, y, -0.015, x1 - 0.06, y + 0.08, 0.015, "");
            y += 0.12;
        }
    } else {
        p.r#box(
            x0,
            (y0 + y1) / 2.0 - 0.04,
            -t,
            x1,
            (y0 + y1) / 2.0 + 0.04,
            t,
            "",
        );
    }
}

/// A colour lightened (>1) or darkened (<1).
fn shade(hex: &str, k: f64) -> String {
    let n = js::to_int32(js::parse_int(hex.get(1..).unwrap_or(""), 16));
    let c = [n >> 16, (n >> 8) & 255, n & 255]
        .map(|v| f64::max(0.0, f64::min(255.0, js::round(v as f64 * k))) as u32);
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}
