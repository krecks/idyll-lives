//! How the street's and the garden's hard ground is toned, by vertex: a port of web/src/render/shared/paving.ts (S-05).
//!
//! No texture, no read: the same on every preset. Garden paths and drives darker and mossy along their sides, a little
//! lighter and darker along their length; the road's asphalt worn pale where wheels run and dark between them and along
//! the kerb. The tones are shares of the light reflected (linear), written into the vertex colour (sRGB) the surface's
//! texture is multiplied by.

use super::town_paving::terrain_pieces;
use crate::geometry::{Geo, V3};
use crate::tune::tuned;
use client_base::noise::{hash, smoothstep, value_noise};
use client_base::pmath;
use client_base::protocol_town::PathRect;
use client_worldgen::floorings::PathLook;
use serde_json::{Value, json};
use std::sync::LazyLock;

/// A rectangle a garden path or drive is laid in, with what it is laid in (`look`; none: hexagonal pavers).
pub trait Paved: Clone {
    fn rect(&self) -> [f64; 4];
    fn with_rect(&self, x: f64, z: f64, w: f64, d: f64) -> Self;
    fn look(&self) -> Option<&str>;
}

impl Paved for PathRect {
    fn rect(&self) -> [f64; 4] {
        [self.x, self.z, self.w, self.d]
    }
    fn with_rect(&self, x: f64, z: f64, w: f64, d: f64) -> Self {
        PathRect {
            x,
            z,
            w,
            d,
            look: self.look.clone(),
        }
    }
    fn look(&self) -> Option<&str> {
        self.look.as_deref()
    }
}

/// How each look of a garden path or drive is drawn: its material, and its colour on the town view's map (sRGB).
pub fn path_look_of(look: PathLook) -> (&'static str, &'static str) {
    match look {
        PathLook::Hex => ("material.path", "#A99C86"),
        PathLook::Concrete => ("material.path.concrete", "#97938A"),
        PathLook::Brick => ("material.path.brick", "#834D3D"),
        PathLook::Flagstone => ("material.path.flagstone", "#938D80"),
        PathLook::Gravel => ("material.path.gravel", "#A89B88"),
        PathLook::Asphalt => ("material.road", "#55544F"),
    }
}

/// The look a path is drawn in: its own, or (none, or one this game doesn't know) the hexagonal pavers.
pub fn path_look(look: Option<&str>) -> PathLook {
    match look {
        Some("concrete") => PathLook::Concrete,
        Some("brick") => PathLook::Brick,
        Some("flagstone") => PathLook::Flagstone,
        Some("gravel") => PathLook::Gravel,
        Some("asphalt") => PathLook::Asphalt,
        _ => PathLook::Hex,
    }
}

fn look_name(look: PathLook) -> &'static str {
    match look {
        PathLook::Hex => "hex",
        PathLook::Concrete => "concrete",
        PathLook::Brick => "brick",
        PathLook::Flagstone => "flagstone",
        PathLook::Gravel => "gravel",
        PathLook::Asphalt => "asphalt",
    }
}

/// How high garden paths lie over the ground (m).
const PATH_Y: f64 = 0.014;

/// Ground layer `n`'s mesh name, after `prefix` (`town`: `townPaths`; none: `n`).
pub fn layer_name(prefix: &str, n: &str) -> String {
    if prefix.is_empty() {
        return n.to_string();
    }
    let mut c = n.chars();
    let first: String = c
        .next()
        .map(|f| f.to_uppercase().collect())
        .unwrap_or_default();
    format!("{prefix}{first}{}", c.as_str())
}

/// A layer of garden paths: its name, its rectangles, its material and its height.
pub type PathLayer<R> = (String, Vec<R>, &'static str, f64);

/// Garden paths and drives as ground layers, one for each material they are laid in: its name (`paths` for the hexagonal
/// pavers, `paths.<look>` for the others, after `prefix`), its rectangles, its material and its height. Where two cross,
/// the first laid keeps the crossing and the later is cut around it (`unpaved`).
pub fn path_layers<R: Paved>(rects: &[R], prefix: &str) -> Vec<PathLayer<R>> {
    let mut by: Vec<(PathLook, Vec<R>)> = Vec::new();
    for r in unpaved(rects) {
        let look = path_look(r.look());
        match by.iter_mut().find(|(l, _)| *l == look) {
            Some((_, list)) => list.push(r),
            None => by.push((look, vec![r])),
        }
    }
    by.into_iter()
        .map(|(look, list)| {
            let n = if look == PathLook::Hex {
                "paths".to_string()
            } else {
                format!("paths.{}", look_name(look))
            };
            (layer_name(prefix, &n), list, path_look_of(look).0, PATH_Y)
        })
        .collect()
}

/// `rects`, each less what the ones before it cover: the rest of it as up to four rectangles (none: all covered).
pub fn unpaved<R: Paved>(rects: &[R]) -> Vec<R> {
    let mut out = Vec::new();
    for (i, r) in rects.iter().enumerate() {
        let mut parts = vec![r.clone()];
        for o in &rects[..i] {
            if parts.is_empty() {
                break;
            }
            if overlap(r.rect(), o.rect()) {
                parts = parts.iter().flat_map(|p| minus(p, o.rect())).collect();
            }
        }
        out.extend(parts);
    }
    out
}

/// Whether `a` and `b` share more than an edge.
fn overlap(a: [f64; 4], b: [f64; 4]) -> bool {
    f64::min(a[0] + a[2], b[0] + b[2]) - f64::max(a[0], b[0]) > 1e-6
        && f64::min(a[1] + a[3], b[1] + b[3]) - f64::max(a[1], b[1]) > 1e-6
}

/// `r` less `o`: the strips of it beside `o` (its whole length) and before and after it (`o`'s width), or `r` if they don't overlap.
fn minus<R: Paved>(r: &R, o: [f64; 4]) -> Vec<R> {
    let rr = r.rect();
    if !overlap(rr, o) {
        return vec![r.clone()];
    }
    let (x0, x1, z0, z1) = (
        f64::max(rr[0], o[0]),
        f64::min(rr[0] + rr[2], o[0] + o[2]),
        f64::max(rr[1], o[1]),
        f64::min(rr[1] + rr[3], o[1] + o[3]),
    );
    let part = |x: f64, z: f64, w: f64, d: f64| -> Vec<R> {
        if w > 1e-6 && d > 1e-6 {
            vec![r.with_rect(x, z, w, d)]
        } else {
            Vec::new()
        }
    };
    let mut out = part(rr[0], rr[1], x0 - rr[0], rr[3]);
    out.extend(part(x1, rr[1], rr[0] + rr[2] - x1, rr[3]));
    out.extend(part(x0, rr[1], x1 - x0, z0 - rr[1]));
    out.extend(part(x0, z1, x1 - x0, rr[1] + rr[3] - z1));
    out
}

/// Whether ground layer `name` is garden paths (`path_layers`, after `prefix`).
pub fn is_paths(name: &str, prefix: &str) -> bool {
    let paths = layer_name(prefix, "paths");
    name == paths || name.starts_with(&format!("{paths}."))
}

/// `?tune=street.…` on the dev server.
pub struct StreetLook {
    pub path_edge: f64,
    pub path_edge_tint: [f64; 3],
    pub path_reach: f64,
    pub path_vary: f64,
    pub drive_track: f64,
    pub wheel: f64,
    pub between: f64,
    pub crown: f64,
    pub gutter: f64,
    pub junction: f64,
    pub road_vary: f64,
    pub patch: f64,
    pub patches: f64,
    pub walk: String,
    pub kerb: String,
    pub walk_vary: f64,
    pub gutter_shade: f64,
}

/// `STREET_LOOK` as the source writes it, before `tuned`. Paving: its tone at a side (and the colour it takes there), how
/// far in that fades (m), and its patches' depth; a drive's wheels; asphalt: the tone where wheels run, between them, on the
/// crown, along the kerb, and the one tone it has where roads meet; its patches' depth; a repair's tone and how many of a
/// road's 4 m stretches have one (none); the pavement: its slabs, the kerb and the course at its back (colours), its
/// patches' depth, and the gutter's shade.
fn street_base() -> Value {
    json!({
        "pathEdge": 0.55, "pathEdgeTint": [0.9, 1, 0.78], "pathReach": 0.35, "pathVary": 0.1, "driveTrack": 0.22,
        "wheel": 1, "between": 0.68, "crown": 0.8, "gutter": 0.55, "junction": 0.8, "roadVary": 0.1, "patch": 0.45, "patches": 0,
        "walk": "#E8E4DA", "kerb": "#A9A7A2", "walkVary": 0.07, "gutterShade": 0.5
    })
}

// pin:STREET_LOOK begin
pub static STREET_LOOK: LazyLock<StreetLook> = LazyLock::new(|| {
    let base = street_base();
    let v = tuned("street", &base);
    let n = |k: &str| v[k].as_f64().unwrap_or(f64::NAN);
    let s = |k: &str| v[k].as_str().unwrap_or("").to_string();
    let t = |i: usize| v["pathEdgeTint"][i].as_f64().unwrap_or(f64::NAN);
    StreetLook {
        path_edge: n("pathEdge"),
        path_edge_tint: [t(0), t(1), t(2)],
        path_reach: n("pathReach"),
        path_vary: n("pathVary"),
        drive_track: n("driveTrack"),
        wheel: n("wheel"),
        between: n("between"),
        crown: n("crown"),
        gutter: n("gutter"),
        junction: n("junction"),
        road_vary: n("roadVary"),
        patch: n("patch"),
        patches: n("patches"),
        walk: s("walk"),
        kerb: s("kerb"),
        walk_vary: n("walkVary"),
        gutter_shade: n("gutterShade"),
    }
});
// pin:STREET_LOOK end

/// Paths at least this wide are drives (`game/town.ts` `DRIVEWAY_MIN_WIDTH`), and half the width of a wheel's track on one (m).
const DRIVE: f64 = 1.8;
const TRACK: f64 = 0.3;
/// A concrete path's slabs: about this long along it (a path's, a drive's, m), and the joint cut between two (half its
/// width, and half the width it fades over, m) and its tone.
const SLAB_PATH: f64 = 1.2;
const SLAB_DRIVE: f64 = 3.0;
const SLAB_HALF: f64 = 0.01;
const SLAB_SOFT: f64 = 0.03;
const SLAB_TONE: f64 = 0.45;

/// A tone (linear), in a colour (linear multipliers), as a vertex colour's multiplier (sRGB).
pub fn tint(lin: f64, colour: [f64; 3]) -> V3 {
    let v = |c: f64| pmath::pow(f64::min(1.0, f64::max(0.0, lin * c)), 1.0 / 2.2);
    [v(colour[0]), v(colour[1]), v(colour[2])]
}

/// `tint` in no colour.
pub fn tint1(lin: f64) -> V3 {
    tint(lin, [1.0, 1.0, 1.0])
}

/// The ground garden paths are laid on where the town follows its land: a lot's pad on a lot (None: on none), else the
/// terrain as its tiles draw it.
pub trait PathGround {
    fn pad(&self, x: f64, z: f64) -> Option<f64>;
    fn terrain(&self, x: f64, z: f64) -> f64;
}

/// Garden paths and drives (`rects`, `y` up) into `g`: each a grid of quads, darker and mossy at the sides the lawn is on
/// (not where another of `all` goes on), lighter and darker in patches along it. On `ground`: one on a lot at its pad;
/// one off it cut into the terrain's triangles and laid on each.
pub fn paved_rects<R: Paved>(
    g: &mut Geo,
    rects: &[R],
    all: &[R],
    y: f64,
    ground: Option<&dyn PathGround>,
) {
    let l = &*STREET_LOOK;
    let paved = |x: f64, z: f64| {
        all.iter().any(|r| {
            let r = r.rect();
            x > r[0] && x < r[0] + r[2] && z > r[1] && z < r[1] + r[3]
        })
    };
    let stations = |from: f64, len: f64, lo: bool, hi: bool| -> Vec<f64> {
        let mut out = vec![0.0];
        // (A narrow path's middle is as far in as its sides' tone reaches: clean down its middle.)
        let edge: Vec<f64> = [0.15, f64::min(l.path_reach, len / 2.0)]
            .into_iter()
            .filter(|e| *e <= len / 2.0)
            .collect();
        if lo {
            out.extend(&edge);
        }
        let mut s = (from + 0.45).ceil() - from;
        while s < len - 0.45 {
            if out.iter().all(|o| (o - s).abs() > 0.2) {
                out.push(s);
            }
            s += 1.0;
        }
        if hi {
            out.extend(edge.iter().map(|e| len - e));
        }
        out.push(len);
        out.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let mut kept: Vec<f64> = Vec::new();
        for (i, o) in out.iter().enumerate() {
            if i == 0 || o - out[i - 1] > 1e-6 {
                kept.push(*o);
            }
        }
        kept
    };
    for rr in rects {
        let [rx, rz, rw, rd] = rr.rect();
        // The sides the lawn is on: a side another path (or a drive) goes on from is none.
        let (x0, x1, z0, z1) = (
            !paved(rx - 0.2, rz + rd / 2.0),
            !paved(rx + rw + 0.2, rz + rd / 2.0),
            !paved(rx + rw / 2.0, rz - 0.2),
            !paved(rx + rw / 2.0, rz + rd + 0.2),
        );
        // (A path's ends meet a door or the pavement: only its long sides; a square's every side.)
        let (along_x, along_z) = (rw > rd * 1.5, rd > rw * 1.5);
        let sides = (
            x0 && !along_x,
            x1 && !along_x,
            z0 && !along_z,
            z1 && !along_z,
        );
        // A drive (a path a car fits on): darker where its wheels run, along it, 0.75 m either side of its middle.
        let drive = f64::min(rw, rd) >= DRIVE;
        let runs_z = rd >= rw;
        let (across, along) = if runs_z { (rw, rd) } else { (rd, rw) };
        let tracks: Vec<f64> = if drive {
            [-0.75, 0.75].iter().map(|t| across / 2.0 + t).collect()
        } else {
            Vec::new()
        };
        let marks: Vec<f64> = tracks
            .iter()
            .flat_map(|t| [t - TRACK, *t, t + TRACK])
            .filter(|m| *m > 0.05 && *m < across - 0.05)
            .collect();
        let merge = |list: &[f64], extra: &[f64]| -> Vec<f64> {
            let mut v = list.to_vec();
            v.extend(
                extra
                    .iter()
                    .filter(|m| list.iter().all(|o| (o - **m).abs() > 0.08)),
            );
            v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            v
        };
        // A concrete one's joints across it, its slabs alike: what the stations along it leave room for.
        let cuts = if rr.look() == Some("concrete") {
            slab_joints(along, if drive { SLAB_DRIVE } else { SLAB_PATH })
        } else {
            Vec::new()
        };
        let cut = |list: Vec<f64>| -> Vec<f64> {
            if cuts.is_empty() {
                return list;
            }
            let mut v: Vec<f64> = list
                .into_iter()
                .filter(|o| cuts.iter().all(|j| (o - j).abs() > SLAB_SOFT + 0.01))
                .collect();
            v.extend(
                cuts.iter()
                    .flat_map(|j| [j - SLAB_SOFT, j - SLAB_HALF, j + SLAB_HALF, j + SLAB_SOFT]),
            );
            v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            v
        };
        let (xs0, zs0) = (
            stations(rx, rw, sides.0, sides.1),
            stations(rz, rd, sides.2, sides.3),
        );
        let (xs, zs) = if runs_z {
            (merge(&xs0, &marks), cut(zs0))
        } else {
            (cut(xs0), merge(&zs0, &marks))
        };
        let tone = |u: f64, v: f64| -> V3 {
            let edge = f64::min(
                f64::min(
                    if sides.0 { u } else { 9.0 },
                    if sides.1 { rw - u } else { 9.0 },
                ),
                f64::min(
                    if sides.2 { v } else { 9.0 },
                    if sides.3 { rd - v } else { 9.0 },
                ),
            );
            let e = 1.0 - smoothstep(0.0, l.path_reach, edge);
            let vary =
                (value_noise((rx + u) / 2.1, (rz + v) / 2.1, 431.0, 0.0) - 0.5) * 2.0 * l.path_vary;
            let (c, a) = if runs_z { (u, v) } else { (v, u) };
            let mut wheel = 0.0_f64;
            for t in &tracks {
                wheel = wheel.max(1.0 - smoothstep(0.0, TRACK, (c - t).abs()));
            }
            let mut joint = 0.0_f64;
            for j in &cuts {
                joint = joint.max(1.0 - smoothstep(SLAB_HALF, SLAB_SOFT, (a - j).abs()));
            }
            let lin = (1.0 - l.path_vary + vary)
                * (1.0 - (1.0 - l.path_edge) * e)
                * (1.0 - l.drive_track * wheel)
                * (1.0 - (1.0 - SLAB_TONE) * joint);
            tint(lin, l.path_edge_tint.map(|c| 1.0 + (c - 1.0) * e))
        };
        let put = |g: &mut Geo, c: &[[f64; 2]], at: &dyn Fn(f64, f64) -> f64| {
            let pts: Vec<V3> = c
                .iter()
                .map(|[u, v]| [rx + u, y + at(rx + u, rz + v), rz + v])
                .collect();
            let uvs: Vec<[f64; 2]> = c.iter().map(|[u, v]| [u / rw, v / rd]).collect();
            let tints: Vec<V3> = c.iter().map(|[u, v]| tone(*u, *v)).collect();
            g.poly(&pts, [0.0, 1.0, 0.0], Some(&uvs), None, Some(&tints));
        };
        let pad = match ground {
            Some(gr) => gr.pad(rx + rw / 2.0, rz + rd / 2.0),
            None => Some(0.0),
        };
        for j in 0..zs.len().saturating_sub(1) {
            for i in 0..xs.len().saturating_sub(1) {
                let c = [
                    [xs[i], zs[j]],
                    [xs[i + 1], zs[j]],
                    [xs[i + 1], zs[j + 1]],
                    [xs[i], zs[j + 1]],
                ];
                if let Some(p) = pad {
                    put(g, &c, &|_, _| p);
                } else if let Some(gr) = ground {
                    let abs: Vec<[f64; 2]> = c.iter().map(|[u, v]| [rx + u, rz + v]).collect();
                    for part in terrain_pieces(&abs) {
                        let rel: Vec<[f64; 2]> =
                            part.iter().map(|[x, z]| [x - rx, z - rz]).collect();
                        put(g, &rel, &|x, z| gr.terrain(x, z));
                    }
                }
            }
        }
    }
}

/// Where the joints go along a concrete path `len` m long, its slabs about `slab` m and all alike (none: one slab).
fn slab_joints(len: f64, slab: f64) -> Vec<f64> {
    let n = f64::max(1.0, client_base::js::round(len / slab));
    (0..(n as usize).saturating_sub(1))
        .map(|k| ((k as f64 + 1.0) * len) / n)
        .collect()
}

/// Where a carriageway is toned across: offsets from the middle (both sides) and its tone at each.
pub struct Carriageway {
    pub at: Vec<f64>,
    kept: Vec<[f64; 2]>,
}

impl Carriageway {
    /// Its tone (linear) at `off` from the middle.
    pub fn tone(&self, off: f64) -> f64 {
        let kept = &self.kept;
        if off <= kept[0][0] {
            return kept[0][1];
        }
        for i in 0..kept.len() - 1 {
            let (a, b) = (kept[i], kept[i + 1]);
            if off <= b[0] {
                return a[1] + (b[1] - a[1]) * smoothstep(a[0], b[0], off);
            }
        }
        kept[kept.len() - 1][1]
    }
}

/// Where a carriageway `half` m wide either side of its middle is toned across, and its tone at each: pale where wheels
/// run, darker between them, on the crown and along the kerb. A lane's wheels run 0.8 m either side of its middle; a road
/// under 5.2 m between its kerbs is one lane.
pub fn carriageway(half: f64) -> Carriageway {
    let l = &*STREET_LOOK;
    let lanes: Vec<f64> = if half >= 2.6 {
        vec![-half / 2.0, half / 2.0]
    } else {
        vec![0.0]
    };
    let mut marks: Vec<[f64; 2]> = vec![
        [-half, l.gutter],
        [half, l.gutter],
        [-half + 0.45, l.between],
        [half - 0.45, l.between],
    ];
    for m in &lanes {
        marks.push([m - 0.8, l.wheel]);
        marks.push([*m, l.between]);
        marks.push([m + 0.8, l.wheel]);
    }
    if lanes.len() == 2 {
        marks.push([0.0, l.crown]);
    }
    marks.sort_by(|a, b| a[0].partial_cmp(&b[0]).unwrap_or(std::cmp::Ordering::Equal));
    // (Marks closer than 0.2 m are one: a narrow lane's wheels run by its kerbs.)
    let kept: Vec<[f64; 2]> = marks
        .iter()
        .enumerate()
        .filter(|(i, m)| *i == 0 || m[0] - marks[i - 1][0] > 0.2)
        .map(|(_, m)| *m)
        .collect();
    Carriageway {
        at: kept.iter().map(|m| m[0]).collect(),
        kept,
    }
}

/// The asphalt's patches at a point: lighter and darker a few metres across.
pub fn asphalt_vary(x: f64, z: f64) -> f64 {
    let l = &*STREET_LOOK;
    1.0 - l.road_vary + (value_noise(x / 3.7, z / 3.7, 733.0, 0.0) - 0.5) * 2.0 * l.road_vary
}

/// A repair: where across the carriageway (-1..1 of its half width), how wide (of its half width) and how long (of the
/// stretch), and its tone.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Repair {
    pub across: f64,
    pub wide: f64,
    pub from: f64,
    pub long: f64,
    pub tone: f64,
}

/// A repair in stretch `k` of road `ri` (each 4 m of it), if it has one.
pub fn repair(ri: f64, k: f64) -> Option<Repair> {
    let l = &*STREET_LOOK;
    if hash(ri * 131.0 + 7.0, k, 811.0) >= l.patches {
        return None;
    }
    let wide = 0.3 + hash(ri, k, 812.0) * 0.3;
    Some(Repair {
        across: (hash(ri, k, 813.0) * 2.0 - 1.0) * (0.92 - wide),
        wide,
        from: hash(ri, k, 814.0) * 0.3,
        long: 0.45 + hash(ri, k, 815.0) * 0.5,
        tone: l.patch * (0.85 + hash(ri, k, 816.0) * 0.3),
    })
}
