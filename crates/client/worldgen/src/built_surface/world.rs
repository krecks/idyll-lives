//! What a world gives the surface: its plots, a surface made from it, and a road's profile as the surface solves it.

use super::*;

// ---- what a world gives it ----------------------------------------------------------------

/// What `surface_plots` and `built_surface_of` read of a world (a `WorldStructure`, a town file, a menu's preview).
#[derive(Clone, Debug, Default)]
pub struct SurfaceWorld<'a> {
    /// The plots' rectangles: x, z, w, d.
    pub plots: Vec<[f64; 4]>,
    pub roads: &'a [RoadPlan],
    pub paths: &'a [PathRect],
    pub facing: Option<&'a [f64]>,
    /// `meta.world.landscape.slope`.
    pub slope: Option<f64>,
    pub junctions: &'a [JunctionInfo],
}

impl<'a> SurfaceWorld<'a> {
    /// What a world structure gives the surface.
    pub fn of(world: &'a WorldStructure) -> Self {
        let meta = world.meta.as_ref();
        SurfaceWorld {
            plots: world.plots.iter().map(|p| [p.x, p.z, p.w, p.d]).collect(),
            roads: meta.and_then(|m| m.roads.as_deref()).unwrap_or(&[]),
            paths: meta.and_then(|m| m.paths.as_deref()).unwrap_or(&[]),
            facing: meta.and_then(|m| m.facing.as_deref()),
            slope: meta
                .and_then(|m| m.world.as_ref())
                .and_then(|w| w.landscape.slope),
            junctions: world.junctions.as_deref().unwrap_or(&[]),
        }
    }
}

/// How far out from a lot's front (m) its way in is looked for, without a path to show it.
const ENTRY_REACH: f64 = 16.0;
/// How steeply the land may rise from what is built, in a world that doesn't say.
const DEFAULT_BANK: f64 = 0.5;

/// Out from a lot's front, by `Facing`.
const OUT: [[f64; 2]; 4] = [[0.0, -1.0], [-1.0, 0.0], [0.0, 1.0], [1.0, 0.0]];

/// A world's lots as the surface takes them, in its plots' order.
pub fn surface_plots(world: &SurfaceWorld) -> Vec<SurfacePlot> {
    let roads = world.roads;
    let index = RoadIndex::new(roads);
    let paths = world.paths;
    let mut cells: HashMap<i64, Vec<usize>> = HashMap::new();
    for (n, r) in paths.iter().enumerate() {
        let mut cz = (r.z / LOT_CELL).floor();
        while cz <= ((r.z + r.d) / LOT_CELL).floor() {
            let mut cx = (r.x / LOT_CELL).floor();
            while cx <= ((r.x + r.w) / LOT_CELL).floor() {
                cells.entry(cell_key(cx, cz)).or_default().push(n);
                cx += 1.0;
            }
            cz += 1.0;
        }
    }
    let widest = roads.iter().fold(0.0, |m, r| jmax(m, r.width));
    let on_road = |x: f64, z: f64, within: f64| -> Option<Entry> {
        let mut best: Option<(usize, f64, f64)> = None;
        for (road, m) in index.around(x, z, widest / 2.0 + within) {
            if m.dist > roads[road].width / 2.0 + within || best.is_some_and(|b| b.2 <= m.dist) {
                continue;
            }
            best = Some((road, m.s, m.dist));
        }
        best.map(|b| Entry { road: b.0, s: b.1 })
    };
    world
        .plots
        .iter()
        .enumerate()
        .map(|(i, &[px, pz, pw, pd])| {
            let facing = match world.facing.and_then(|f| f.get(i)) {
                Some(&f) => f,
                None => front_of([px, pz, pw, pd], &on_road),
            };
            let [nx, nz] = OUT[(js::to_int32(facing) & 3) as usize];
            let edge = if nz < 0.0 {
                pz
            } else if nz > 0.0 {
                pz + pd
            } else if nx < 0.0 {
                px
            } else {
                px + pw
            };
            let across = nz != 0.0;
            let lo = if across { px } else { pz };
            let hi = if across { px + pw } else { pz + pd };
            let mut way: Option<(&PathRect, f64)> = None;
            let mut near: Vec<usize> = Vec::new();
            let (ex0, ez0, ex1, ez1) = if across {
                (lo, edge, hi, edge)
            } else {
                (edge, lo, edge, hi)
            };
            let mut cz = ((ez0 - 0.1) / LOT_CELL).floor();
            while cz <= ((ez1 + 0.1) / LOT_CELL).floor() {
                let mut cx = ((ex0 - 0.1) / LOT_CELL).floor();
                while cx <= ((ex1 + 0.1) / LOT_CELL).floor() {
                    near.extend(
                        cells
                            .get(&cell_key(cx, cz))
                            .map(|v| v.as_slice())
                            .unwrap_or(&[]),
                    );
                    cx += 1.0;
                }
                cz += 1.0;
            }
            near.sort_unstable();
            near.dedup();
            for r in near.into_iter().map(|n| &paths[n]) {
                let side = if nz < 0.0 {
                    r.z + r.d
                } else if nz > 0.0 {
                    r.z
                } else if nx < 0.0 {
                    r.x + r.w
                } else {
                    r.x
                };
                if (side - edge).abs() > 0.01 {
                    continue;
                }
                let (a, b) = if across {
                    (r.x, r.x + r.w)
                } else {
                    (r.z, r.z + r.d)
                };
                if a < lo - 0.01 || b > hi + 0.01 {
                    continue;
                }
                let wide = b - a;
                if way.is_none_or(|w| wide > w.1) {
                    way = Some((r, wide));
                }
            }
            let mut entry = None;
            if let Some((r, _)) = way {
                let far = if nz < 0.0 {
                    r.z
                } else if nz > 0.0 {
                    r.z + r.d
                } else if nx < 0.0 {
                    r.x
                } else {
                    r.x + r.w
                };
                let mid = if across {
                    r.x + r.w / 2.0
                } else {
                    r.z + r.d / 2.0
                };
                let (x, z) = if across { (mid, far) } else { (far, mid) };
                entry = on_road(x + nx * 0.5, z + nz * 0.5, 0.5);
            }
            if entry.is_none() {
                let mid = (lo + hi) / 2.0;
                let mut k = 0.5;
                while k <= ENTRY_REACH && entry.is_none() {
                    let (x, z) = if across {
                        (mid, edge + nz * k)
                    } else {
                        (edge + nx * k, mid)
                    };
                    entry = on_road(x, z, 0.0);
                    k += 0.5;
                }
            }
            let Some(e) = entry else {
                return SurfacePlot {
                    x: px,
                    z: pz,
                    w: pw,
                    d: pd,
                    entry: None,
                    front: None,
                };
            };
            let corners = if across {
                [[lo, edge], [hi, edge]]
            } else {
                [[edge, lo], [edge, hi]]
            };
            let ends = corners.map(|[x, z]| index.along(e.road, x, z));
            SurfacePlot {
                x: px,
                z: pz,
                w: pw,
                d: pd,
                entry: Some(e),
                front: Some([jmin(ends[0], ends[1]), jmax(ends[0], ends[1])]),
            }
        })
        .collect()
}

/// A lot's front where its world doesn't say (older saves): the side its nearest road is on.
fn front_of([x, z, w, d]: [f64; 4], on_road: &impl Fn(f64, f64, f64) -> Option<Entry>) -> f64 {
    let mids = [
        [x + w / 2.0, z - 1.0],
        [x - 1.0, z + d / 2.0],
        [x + w / 2.0, z + d + 1.0],
        [x + w + 1.0, z + d / 2.0],
    ];
    for k in 1..=ENTRY_REACH as usize {
        for f in 0..4 {
            let (px, pz) = (
                mids[f][0] + OUT[f][0] * (k - 1) as f64,
                mids[f][1] + OUT[f][1] * (k - 1) as f64,
            );
            if on_road(px, pz, 0.0).is_some() {
                return f as f64;
            }
        }
    }
    0.0
}

/// How steeply a world's land may rise from what is built: the surface's `bank`.
pub fn bank_of(world: &SurfaceWorld) -> f64 {
    world.slope.unwrap_or(DEFAULT_BANK)
}

/// The surface of a world's built land on `land`: its roads, its lots, the junctions the sim reports, its `bank`.
pub fn built_surface_of<'a>(world: &SurfaceWorld<'a>, land: Land) -> BuiltSurface<'a> {
    let roads = world.roads;
    BuiltSurface::new(
        land,
        roads,
        surface_plots(world),
        plan_junctions(world.junctions, roads),
        bank_of(world),
    )
}

/// A road's profile as `profile_of` gives it: per sample, how far along (m), where, its height and its cut or fill.
#[derive(Clone, Debug, PartialEq)]
pub struct RoadProfile {
    pub s: Vec<f64>,
    pub x: Vec<f64>,
    pub z: Vec<f64>,
    pub y: Vec<f64>,
    /// How far the road there is cut into the land or stands over it (m, positive over it); 0 over water and along a trail.
    pub cut: Vec<f64>,
}

/// The height a road of `kind` drawn along `points` would have on `land`, every `PROFILE_STEP` m along it. `ends`: the heights its first and last samples are held at, if any.
pub fn profile_of(
    points: &[[f64; 2]],
    kind: RoadKind,
    land: &Land,
    ends: (Option<f64>, Option<f64>),
) -> RoadProfile {
    let mut p = sample_line(points, &lengths(points), grade(kind));
    let n = p.y.len();
    let widen = |v: &[f32]| v.iter().map(|&x| x as f64).collect::<Vec<f64>>();
    let mut out = RoadProfile {
        s: widen(&p.s),
        x: widen(&p.x),
        z: widen(&p.z),
        y: vec![0.0; n],
        cut: vec![0.0; n],
    };
    if kind == RoadKind::Trail {
        for i in 0..n {
            out.y[i] = height_at(land, p.x[i] as f64, p.z[i] as f64);
        }
        return out;
    }
    ground_of(&mut p, land);
    let mut fixed = vec![0_u8; n];
    let mut held: Vec<(usize, f64)> = Vec::new();
    if n > 0
        && let Some(y) = ends.0
    {
        held.push((0, y));
    }
    if n > 1
        && let Some(y) = ends.1
    {
        held.push((n - 1, y));
    }
    let hold = |p: &mut Profile| {
        for &(i, y) in &held {
            p.y[i] = y as f32;
        }
    };
    for &(i, _) in &held {
        fixed[i] = 1;
        p.pin[i] = 1;
    }
    hold(&mut p);
    within_road(&mut p, &fixed);
    let mut scratch = vec![0.0_f32; n];
    for _ in 0..PASSES {
        settle_pass(&mut p, &mut scratch);
        hold(&mut p);
        lift(&mut p);
    }
    within_road(&mut p, &fixed);
    lift(&mut p);
    for i in 0..n {
        out.y[i] = p.y[i] as f64;
        let ci = jmin(
            land.cols - 1.0,
            jmax(0.0, js::round(p.x[i] as f64 / LAND_CELL)),
        );
        let cj = jmin(
            land.rows - 1.0,
            jmax(0.0, js::round(p.z[i] as f64 / LAND_CELL)),
        );
        out.cut[i] = if wet(land, (cj * land.cols + ci) as usize) {
            0.0
        } else {
            p.y[i] as f64 - height_at(land, p.x[i] as f64, p.z[i] as f64)
        };
    }
    out
}
