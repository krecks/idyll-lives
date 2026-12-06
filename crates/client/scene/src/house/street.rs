//! A house's far versions and the street's neighbours (house.ts `topOver`, `farRoof`, `stacks`, `roofTop`,
//! `storeyBoxes`, `exteriorCover`, `exterior`, `farHouse`, `farLook`, `silhouettes`, `neighbourPanes`, `porch`,
//! `porchPiece`).

use std::collections::{HashMap, HashSet};

use client_base::content_types_b::RoofShape;
use client_base::lens::WALL_HEIGHT;
use client_base::noise::hash;
use client_base::protocol_build::{Axis, DoorOrWindow, Opening, WallEdge};
use client_base::protocol_world::{PorchPieceInfo, PorchPieceKind};
use client_base::storeys::{StoreyLayout, storey_of_row, storey_row};

use super::boards::{board, lay_on, span, span_box};
use super::planner::key3;
use super::roof::{GUTTER, Gutters, add_roof, add_roof_shaped, indoor_rects};
use super::*;
use crate::geometry::{Cut, EASE, Geo, LOOK, V3, facing};

/// How far a flat roof's fascia reaches past the walls (m); a garage's eaves' overhang (m).
const FLAT_FASCIA: f64 = 0.1;
const GARAGE_OVERHANG: f64 = 0.3;

/// The top of a roof of `s`'s over `box` on walls `h` m high.
fn top_over(s: &Scheme, [x0, z0, x1, z1]: WallBox, h: f64) -> f64 {
    if s.shape == RoofShape::Flat {
        return h + 0.2;
    }
    h + ((x1 - x0).min(z1 - z0) / 2.0 + T) * s.pitch + ROOF_THICKNESS + 0.07
}

/// A far version's roof of `s`'s over `box` on walls `h` m high, in the plain finish.
fn far_roof(
    geo: &mut Geo,
    s: &Scheme,
    b: WallBox,
    h: f64,
    overhang: f64,
    gutter: f64,
    gable: &str,
) {
    let finish = 0.4;
    let (a0, b0, a1, b1) = (b[0] - T, b[1] - T, b[2] + T, b[3] + T);
    geo.color(&as_drawn(&s.roof, m::ROOF, None), finish);
    if s.shape == RoofShape::Flat {
        geo.r#box(
            a0 - FLAT_FASCIA,
            h,
            b0 - FLAT_FASCIA,
            a1 + FLAT_FASCIA,
            h + 0.2,
            b1 + FLAT_FASCIA,
            "ny",
            false,
        );
        return;
    }
    let top = top_over(s, b, h);
    let e = overhang + gutter;
    let eaves = h - overhang * s.pitch + ROOF_THICKNESS;
    let along_x = a1 - a0 >= b1 - b0;
    let (u0, u1, v0, v1) = if along_x {
        (a0, a1, b0, b1)
    } else {
        (b0, b1, a0, a1)
    };
    let p = |u: f64, y: f64, v: f64| -> V3 { if along_x { [u, y, v] } else { [v, y, u] } };
    let n = |u: f64, v: f64| -> V3 { if along_x { [u, 1.0, v] } else { [v, 1.0, u] } };
    let (mu, mv) = ((u0 + u1) / 2.0, (v0 + v1) / 2.0);
    let run = if s.hip { (v1 - v0) / 2.0 + e } else { 0.0 };
    let (r0, r1) = ((u0 - e + run).min(mu), (u1 + e - run).max(mu));
    for side in [-1.0, 1.0] {
        let v = if side < 0.0 { v0 - e } else { v1 + e };
        let mut pts = vec![p(u0 - e, eaves, v), p(u1 + e, eaves, v), p(r1, top, mv)];
        if r1 > r0 + 1e-6 {
            pts.push(p(r0, top, mv));
        }
        let nn = facing(pts[0], pts[1], pts[2], n(0.0, side));
        geo.poly(&pts, nn, None, None, None);
    }
    if s.hip {
        for side in [-1.0, 1.0] {
            let u = if side < 0.0 { u0 - e } else { u1 + e };
            let pts = [
                p(u, eaves, v0 - e),
                p(u, eaves, v1 + e),
                p(if side < 0.0 { r0 } else { r1 }, top, mv),
            ];
            geo.poly(
                &pts,
                facing(pts[0], pts[1], pts[2], n(side, 0.0)),
                None,
                None,
                None,
            );
        }
        return;
    }
    geo.color(gable, finish);
    for side in [-1.0, 1.0] {
        let u = if side < 0.0 { u0 } else { u1 };
        geo.poly(
            &[p(u, h, v0), p(u, h, v1), p(u, top, mv)],
            if along_x {
                [side, 0.0, 0.0]
            } else {
                [0.0, 0.0, side]
            },
            None,
            None,
            None,
        );
    }
}

/// A house's boxes as its far versions stand them: each from the storey it starts on to the storey past the last it
/// stands on unchanged.
fn stacks(
    house: WallBox,
    storeys: Option<f64>,
    boxes: Option<&Vec<Vec<WallBox>>>,
) -> Vec<(WallBox, f64, f64)> {
    let all: Vec<Vec<WallBox>> = match boxes {
        Some(b) if b.iter().any(|l| !l.is_empty()) => b.clone(),
        _ => (0..storeys.unwrap_or(1.0) as usize)
            .map(|_| vec![house])
            .collect(),
    };
    let has = |k: i64, b: &WallBox| {
        k >= 0 && (k as usize) < all.len() && all[k as usize].iter().any(|x| x == b)
    };
    let mut out = Vec::new();
    for (k, list) in all.iter().enumerate() {
        let k = k as i64;
        for b in list {
            if has(k - 1, b) {
                continue;
            }
            let mut to = k + 1;
            while has(to, b) {
                to += 1;
            }
            out.push((*b, k as f64, to as f64));
        }
    }
    out
}

impl HousePlanner {
    /// The top of a neighbouring house's roof (m), as `silhouettes` builds it: for the birds.
    pub fn roof_top(&self, plot: &FarPlot) -> f64 {
        let s = self.scheme_with(house_scheme(plot.x, plot.z), plot.roof);
        stacks(plot.house, plot.storeys, plot.boxes.as_ref())
            .iter()
            .map(|(b, _, to)| top_over(&s, *b, WALL_HEIGHT * to))
            .fold(f64::NEG_INFINITY, f64::max)
    }

    /// Each storey's boxes of walls: its rooms inside the house's box covered with a few rectangles.
    pub fn storey_boxes(
        &self,
        rooms: &[u16],
        width: f64,
        layout: &StoreyLayout,
        house: WallBox,
        storeys: f64,
    ) -> Vec<Vec<WallBox>> {
        let [x0, z0, x1, z1] = house;
        (0..storeys as usize)
            .map(|k| {
                let dz = storey_row(layout, k as f64);
                indoor_rects(
                    &|x, z| {
                        rooms
                            .get(((z + dz) * width + x) as usize)
                            .copied()
                            .unwrap_or(0) as f64
                    },
                    x0,
                    z0,
                    x1,
                    z1,
                    1.0,
                )
            })
            .collect()
    }

    /// The wall covering most of a house's outside wears (1-based; 0: its own look), for its far versions.
    pub fn exterior_cover(
        &self,
        walls: &[WallEdge],
        layout: &StoreyLayout,
        house: WallBox,
        storeys: f64,
    ) -> f64 {
        // shortcut: the TS keeps the faced walls per wall list (a WeakMap); here they are found on every call (a town's
        // walls once a house). Upgrade to a cache the caller keeps if the street's plan shows it in a profile.
        let mut faced = HashMap::new();
        for e in walls {
            if let Some(f) = e.faces
                && (f[0] != 0.0 || f[1] != 0.0)
            {
                faced.insert(key3(e.axis, e.x, e.z), f);
            }
        }
        if faced.is_empty() {
            return 0.0;
        }
        let [x0, z0, x1, z1] = house;
        let mut counts: Ordered<i64, f64> = Ordered::default();
        let mut edges = 0.0;
        let mut count = |axis: Axis, x: f64, z: f64, side: usize| {
            edges += 1.0;
            let c = faced.get(&key3(axis, x, z)).map_or(0.0, |f| f[side]);
            *counts.entry(c as i64, || 0.0) += 1.0;
        };
        for k in 0..storeys as usize {
            let dz = storey_row(layout, k as f64);
            let mut x = x0;
            while x < x1 {
                count(Axis::H, x, z0 + dz, 0);
                count(Axis::H, x, z1 + dz, 1);
                x += 1.0;
            }
            let mut z = z0;
            while z < z1 {
                count(Axis::V, x0, z + dz, 0);
                count(Axis::V, x1, z + dz, 1);
                z += 1.0;
            }
        }
        let (mut best, mut most) = (0.0, 0.0);
        for (c, n) in &counts.items {
            if *n > most {
                (best, most) = (*c as f64, *n);
            }
        }
        if most * 2.0 > edges { best } else { 0.0 }
    }

    /// A house's walls as its far versions draw them: the surface and the colour on it.
    fn exterior(&self, s: &Scheme, cover: Option<f64>) -> (&'static str, String) {
        let c = cover
            .filter(|c| *c != 0.0)
            .and_then(|c| self.looks.coverings.get((c - 1.0) as usize));
        match c {
            Some(c) => (finish_material(c.finish), c.color.clone()),
            None => (if s.brick { m::BRICK } else { m::SIDING }, s.wall.clone()),
        }
    }

    /// A house far off: its boxes of walls each with its roof, and its garage, in the plain finish, in the colours its
    /// textured walls and roof show from far off. 14 triangles a box (a flat one 18).
    pub fn far_house(&self, geo: &mut Geo, plot: &FarPlot) {
        let s = self.scheme_with(house_scheme(plot.x, plot.z), plot.roof);
        let finish = 0.4;
        let (key, colour) = self.exterior(&s, plot.cover);
        let wall = as_drawn(&colour, key, None);
        let gable = as_drawn(&s.wall, if s.brick { m::BRICK } else { m::SIDING }, None);
        for (b, from, to) in stacks(plot.house, plot.storeys, plot.boxes.as_ref()) {
            let [x0, z0, x1, z1] = b;
            geo.color(&wall, finish).r#box(
                x0 - T,
                from * WALL_HEIGHT,
                z0 - T,
                x1 + T,
                to * WALL_HEIGHT,
                z1 + T,
                "ny py",
                false,
            );
            far_roof(geo, &s, b, to * WALL_HEIGHT, OVERHANG, GUTTER.wide, &gable);
        }
        if let Some(g) = plot.garage {
            geo.color(&gable, finish).r#box(
                g.x0 - T,
                0.0,
                g.z0 - T,
                g.x1 + T,
                GARAGE_HEIGHT,
                g.z1 + T,
                "ny py",
                false,
            );
            far_roof(
                geo,
                &s,
                [g.x0, g.z0, g.x1, g.z1],
                GARAGE_HEIGHT,
                GARAGE_OVERHANG,
                0.0,
                &gable,
            );
        }
    }

    /// How a house far off looks (the town view's far lots): colours, roof shape, outer box and parts.
    pub fn far_look(&self, plot: &FarPlot) -> FarLook {
        let s = self.scheme_with(house_scheme(plot.x, plot.z), plot.roof);
        let (key, colour) = self.exterior(&s, plot.cover);
        let g = if s.shape == RoofShape::Flat {
            FLAT_FASCIA
        } else {
            GUTTER.wide
        };
        let outer = |[x0, z0, x1, z1]: WallBox, out: f64| {
            [x0 - T - out, z0 - T - out, x1 + T + out, z1 + T + out]
        };
        let mut parts: Vec<FarPart> = stacks(plot.house, plot.storeys, plot.boxes.as_ref())
            .into_iter()
            .map(|(b, from, to)| FarPart {
                r#box: outer(b, g),
                from: from * WALL_HEIGHT,
                to: to * WALL_HEIGHT,
                rise: 0.2f64.max(top_over(&s, b, 0.0)),
                wall: None,
            })
            .collect();
        if let Some(gar) = plot.garage {
            let b = [gar.x0, gar.z0, gar.x1, gar.z1];
            parts.push(FarPart {
                r#box: outer(
                    b,
                    if s.shape == RoofShape::Flat {
                        FLAT_FASCIA
                    } else {
                        0.0
                    },
                ),
                from: 0.0,
                to: GARAGE_HEIGHT,
                rise: 0.2f64.max(top_over(&s, b, 0.0)),
                wall: Some(as_drawn(
                    &s.wall,
                    if s.brick { m::BRICK } else { m::SIDING },
                    None,
                )),
            });
        }
        FarLook {
            r#box: outer(plot.house, g),
            wall: as_drawn(&colour, key, None),
            roof: as_drawn(&s.roof, m::ROOF, None),
            shape: s.shape,
            parts,
        }
    }

    /// Neighbouring houses as dressed boxes, each under its roof: their doors and windows on a box's outline with the
    /// open air outside, corner boards, porches (`porch_doors`), garages (the viewed lot's: only garage and porch).
    /// `layout`: where each storey's rows of the lot are.
    pub fn silhouettes<'a>(
        &self,
        houses: &[SilhouetteSpec<'a>],
        openings: &[Opening],
        layout: Option<&StoreyLayout>,
    ) -> SilhouettePlan<'a> {
        let mut siding = Geo::new();
        let mut brick = Geo::new();
        let mut stone = Geo::new();
        stone.color("#D8D2C8", 1.0).easing(EASE);
        let mut roof = Geo::new();
        let mut trim = Geo::new();
        trim.color(TRIM, 1.0).easing(EASE);
        let mut glass = Geo::new();
        let mut lamps: Vec<Lamp> = Vec::new();
        let opened: HashSet<(u8, i64, i64)> = openings
            .iter()
            .map(|o| key3(o.edge.axis, o.edge.x, o.edge.z))
            .collect();
        let h = WALL_HEIGHT;
        let mut homes: Vec<(SilhouetteSpec<'a>, Geo)> = Vec::new();
        for b in houses {
            let s = self.scheme_with(house_scheme(b.lot[0], b.lot[1]), b.roof);
            let walls = if s.brick { &mut brick } else { &mut siding };
            // (The other, for a covering drawn on the other.)
            if b.dressing_only {
                if let Some(g) = b.garage {
                    garage(
                        b, g, &s, walls, &mut stone, &mut roof, &mut trim, &mut lamps,
                    );
                }
                self.porches(b, &s, walls, &mut roof, &mut trim, &mut lamps);
                continue;
            }
            let mut own_panes = Geo::new();
            let curtain = pick(&CURTAINS, b.x0, b.z0, 7.0);
            let boxes = stacks([b.x0, b.z0, b.x1, b.z1], b.storeys, b.boxes.as_ref());
            let (key, colour) = self.exterior(&s, b.cover);
            let clad_brick = key == m::BRICK;
            {
                let clad = if clad_brick { &mut brick } else { &mut siding };
                let c = if key == m::BRICK || key == m::SIDING {
                    colour.clone()
                } else {
                    as_drawn(&colour, key, Some(m::SIDING))
                };
                clad.color(&c, 1.0);
                for (bx, from, to) in &boxes {
                    shell(
                        clad,
                        &mut stone,
                        &mut trim,
                        bx[0],
                        bx[1],
                        bx[2],
                        bx[3],
                        to * h,
                        from * h,
                    );
                }
            }
            let walls = if s.brick { &mut brick } else { &mut siding };
            walls.color(&s.wall, 1.0);
            let panes = if b.lived { &mut own_panes } else { &mut glass };
            for lot in openings {
                let k = layout.map_or(0.0, |l| storey_of_row(l, lot.edge.z));
                if k < 0.0
                    || k >= b.storeys.unwrap_or(1.0)
                    || (k > 0.0 && lot.kind != DoorOrWindow::Window)
                {
                    continue;
                }
                let oz = match layout {
                    Some(l) if k != 0.0 => lot.edge.z - storey_row(l, k),
                    _ => lot.edge.z,
                };
                let (ox, oaxis) = (lot.edge.x, lot.edge.axis);
                let sill = SILL + k * h;
                let head = HEAD + k * h;
                let standing: Vec<WallBox> = boxes
                    .iter()
                    .filter(|(_, from, to)| *from <= k && k < *to)
                    .map(|(bx, _, _)| *bx)
                    .collect();
                let indoors = |tx: f64, tz: f64| {
                    standing
                        .iter()
                        .any(|[x0, z0, x1, z1]| tx >= *x0 && tx < *x1 && tz >= *z0 && tz < *z1)
                };
                let mut side: Option<(f64, V3, f64, WallBox)> = None;
                for bx in &standing {
                    let [bx0, bz0, bx1, bz1] = *bx;
                    if oaxis == Axis::H
                        && ox >= bx0
                        && ox < bx1
                        && (oz == bz0 || oz == bz1)
                        && !indoors(ox, if oz == bz0 { oz - 1.0 } else { oz })
                    {
                        side = Some((
                            if oz == bz0 { bz0 - T } else { bz1 + T },
                            [0.0, 0.0, if oz == bz0 { -1.0 } else { 1.0 }],
                            ox,
                            *bx,
                        ));
                    }
                    if oaxis == Axis::V
                        && oz >= bz0
                        && oz < bz1
                        && (ox == bx0 || ox == bx1)
                        && !indoors(if ox == bx0 { ox - 1.0 } else { ox }, oz)
                    {
                        side = Some((
                            if ox == bx0 { bx0 - T } else { bx1 + T },
                            [if ox == bx0 { -1.0 } else { 1.0 }, 0.0, 0.0],
                            oz,
                            *bx,
                        ));
                    }
                }
                let Some((plane, n, a, bx)) = side else {
                    continue;
                };
                let p = |u: f64, y: f64, d: f64| -> V3 {
                    if oaxis == Axis::H {
                        [u, y, plane + n[2] * d]
                    } else {
                        [plane + n[0] * d, y, u]
                    }
                };
                let back = if oaxis == Axis::H {
                    if n[2] > 0.0 { "nz" } else { "pz" }
                } else if n[0] > 0.0 {
                    "nx"
                } else {
                    "px"
                };
                let bd =
                    |trim: &mut Geo, u0: f64, u1: f64, y0: f64, y1: f64, out: f64, skip: &str| {
                        span_box(
                            trim,
                            span(oaxis, plane, n, u0, u1, y0, y1, out),
                            &format!("{back} {skip}"),
                        )
                    };
                let flat = |trim: &mut Geo, u0: f64, u1: f64, y0: f64, y1: f64, out: f64| {
                    trim.poly(
                        &[
                            p(u0, y0, out),
                            p(u1, y0, out),
                            p(u1, y1, out),
                            p(u0, y1, out),
                        ],
                        n,
                        None,
                        None,
                        None,
                    );
                };
                if lot.kind == DoorOrWindow::Window {
                    let (g0, g1) = (a + WIN_INSET, a + 1.0 - WIN_INSET);
                    let f = 0.07;
                    panes.poly(
                        &[
                            p(g0, sill, 0.006),
                            p(g1, sill, 0.006),
                            p(g1, head, 0.006),
                            p(g0, head, 0.006),
                        ],
                        n,
                        None,
                        None,
                        None,
                    );
                    trim.color(curtain, 1.0);
                    flat(&mut trim, g0, g0 + 0.17, sill + 0.04, head, 0.012);
                    flat(&mut trim, g1 - 0.17, g1, sill + 0.04, head, 0.012);
                    flat(&mut trim, g0, g1, head - 0.16, head, 0.014);
                    trim.color(TRIM, 1.0);
                    bd(&mut trim, g0 - f, g0, sill, head, 0.04, "ny py");
                    bd(&mut trim, g1, g1 + f, sill, head, 0.04, "ny py");
                    bd(&mut trim, g0 - f, g1 + f, head, head + f, 0.04, "ny");
                    bd(
                        &mut trim,
                        g0 - f - 0.04,
                        g1 + f + 0.04,
                        sill - 0.06,
                        sill,
                        0.07,
                        "ny",
                    );
                    let mid = (g0 + g1) / 2.0;
                    flat(
                        &mut trim,
                        mid - 0.016,
                        mid + 0.016,
                        sill,
                        head - 0.16,
                        0.024,
                    );
                    flat(
                        &mut trim,
                        g0,
                        g1,
                        (sill + head) / 2.0 + 0.1,
                        (sill + head) / 2.0 + 0.13,
                        0.024,
                    );
                    if s.shutters {
                        let step = |dd: f64| {
                            if oaxis == Axis::H {
                                key3(Axis::H, ox + dd, oz)
                            } else {
                                key3(Axis::V, ox, oz + dd)
                            }
                        };
                        trim.color(&s.accent, 1.0);
                        if !opened.contains(&step(-1.0))
                            && a - 1.0 >= if oaxis == Axis::H { bx[0] } else { bx[1] }
                        {
                            bd(
                                &mut trim,
                                g0 - f - 0.36,
                                g0 - f - 0.02,
                                sill - 0.02,
                                head + 0.04,
                                0.035,
                                "",
                            );
                        }
                        if !opened.contains(&step(1.0))
                            && a + 1.0 < if oaxis == Axis::H { bx[2] } else { bx[3] }
                        {
                            bd(
                                &mut trim,
                                g1 + f + 0.02,
                                g1 + f + 0.36,
                                sill - 0.02,
                                head + 0.04,
                                0.035,
                                "",
                            );
                        }
                        trim.color(TRIM, 1.0);
                    }
                } else {
                    bd(
                        &mut trim,
                        a + T - 0.06,
                        a + T + 0.02,
                        0.0,
                        DOOR_HEIGHT + 0.1,
                        0.05,
                        "ny py",
                    );
                    bd(
                        &mut trim,
                        a + 1.0 - T - 0.02,
                        a + 1.0 - T + 0.06,
                        0.0,
                        DOOR_HEIGHT + 0.1,
                        0.05,
                        "ny py",
                    );
                    bd(
                        &mut trim,
                        a + T - 0.08,
                        a + 1.0 - T + 0.08,
                        DOOR_HEIGHT,
                        DOOR_HEIGHT + 0.14,
                        0.06,
                        "ny",
                    );
                    trim.color(&s.accent, 1.0);
                    bd(
                        &mut trim,
                        a + T + 0.02,
                        a + 1.0 - T - 0.02,
                        0.0,
                        DOOR_HEIGHT,
                        0.03,
                        "ny",
                    );
                    trim.color(&shade(&s.accent, 1.12), 1.0);
                    bd(&mut trim, a + T + 0.1, a + 0.5 - 0.04, 1.15, 1.95, 0.04, "");
                    bd(
                        &mut trim,
                        a + 0.5 + 0.04,
                        a + 1.0 - T - 0.1,
                        1.15,
                        1.95,
                        0.04,
                        "",
                    );
                    bd(&mut trim, a + T + 0.1, a + 0.5 - 0.04, 0.15, 0.95, 0.04, "");
                    bd(
                        &mut trim,
                        a + 0.5 + 0.04,
                        a + 1.0 - T - 0.1,
                        0.15,
                        0.95,
                        0.04,
                        "",
                    );
                    trim.color("#C8A64A", 1.0);
                    span_box(
                        &mut trim,
                        span(
                            oaxis,
                            plane,
                            n,
                            a + 1.0 - T - 0.16,
                            a + 1.0 - T - 0.1,
                            1.0,
                            1.06,
                            0.07,
                        ),
                        "",
                    );
                    trim.color(TRIM, 1.0);
                }
            }
            let walls = if s.brick { &mut brick } else { &mut siding };
            self.porches(b, &s, walls, &mut roof, &mut trim, &mut lamps);
            roof.color(&s.roof, 1.0);
            walls.color(&s.wall, 1.0);
            let storeys = b.storeys.unwrap_or(1.0);
            let foot = |axis: Axis, x: f64, z: f64, _out: f64| -> Option<f64> {
                let mut k = 0.0;
                while k < storeys {
                    let dz = match layout {
                        Some(l) if k != 0.0 => storey_row(l, k),
                        _ => 0.0,
                    };
                    if opened.contains(&key3(axis, x, z + dz)) {
                        return None;
                    }
                    k += 1.0;
                }
                Some(0.1)
            };
            let none = |_: Axis, _: f64, _: f64, _: f64| -> Option<f64> { None };
            for (bx, from, to) in &boxes {
                let g = Gutters {
                    open: None,
                    foot: if *from != 0.0 { &none } else { &foot },
                };
                trim.color(TRIM, 1.0);
                add_roof_shaped(
                    *bx,
                    s.shape,
                    s.pitch,
                    &mut roof,
                    &mut trim,
                    walls,
                    to * h,
                    OVERHANG,
                    Some(&g),
                );
            }
            if let Some(g) = b.garage {
                garage(
                    b, g, &s, walls, &mut stone, &mut roof, &mut trim, &mut lamps,
                );
            }
            if b.lived {
                homes.push((b.clone(), own_panes));
            }
        }
        let sp = |geo: Geo, name: &str, key: &str, cast: bool| HousePart {
            geo,
            name: name.into(),
            surface: HouseSurface::of(key, None),
            cut: true,
            cast,
            roof: false,
            shadow_only: false,
            glass: false,
        };
        let parts = vec![
            sp(siding, "silhouetteWalls", m::SIDING, true),
            sp(brick, "silhouetteBrick", m::BRICK, true),
            sp(stone, "silhouettePlinth", m::STONE, false),
            sp(roof, "silhouetteRoofs", m::ROOF, true),
            sp(trim, "silhouetteTrim", m::TRIM, true),
            sp(glass, "silhouetteWindows", m::GLASS, false),
        ];
        SilhouettePlan {
            parts,
            homes,
            lamps,
        }
    }

    /// The part neighbours' window glass is drawn as, its mesh empty: lit at night, or dark.
    pub fn neighbour_panes(&self, lit: bool) -> HousePart {
        HousePart {
            geo: Geo::new(),
            name: if lit {
                "silhouetteWindowsLit"
            } else {
                "silhouetteWindowsDark"
            }
            .into(),
            surface: HouseSurface::NeighbourGlass { lit },
            cut: true,
            cast: false,
            roof: false,
            shadow_only: false,
            glass: false,
        }
    }

    /// The porches over a house's doors, and its porch pieces; on the viewed lot's house they go with their wall.
    fn porches(
        &self,
        b: &SilhouetteSpec,
        s: &Scheme,
        walls: &mut Geo,
        roof: &mut Geo,
        trim: &mut Geo,
        lamps: &mut Vec<Lamp>,
    ) {
        for d in porch_doors(b) {
            porch(
                &d,
                s,
                walls,
                roof,
                trim,
                lamps,
                if b.dressing_only { look_at(d.n) } else { 0 },
            );
        }
        for p in b.pieces.as_deref().unwrap_or(&[]) {
            let against = b.dressing_only
                && p.kind == PorchPieceKind::Canopy
                && b.walled
                    .is_some_and(|w| canopy_back(p).iter().any(|(axis, x, z)| w(*axis, *x, *z)));
            let [fx, fz] = piece_facing(p.rot);
            porch_piece(
                p,
                s,
                walls,
                roof,
                trim,
                lamps,
                if against { look_at([fx, 0.0, fz]) } else { 0 },
            );
        }
    }
}

/// Plinth (on the ground), siding/brick, frieze and corner boards of a box of wall centre lines from `y0` up to `h`.
fn shell(
    walls: &mut Geo,
    stone: &mut Geo,
    trim: &mut Geo,
    x0: f64,
    z0: f64,
    x1: f64,
    z1: f64,
    h: f64,
    y0: f64,
) {
    let (a0, b0, a1, b1) = (x0 - T, z0 - T, x1 + T, z1 + T);
    let foot = if y0 > 0.0 { y0 } else { PLINTH };
    walls.r#box(a0, foot, b0, a1, h, b1, "ny py", false);
    if y0 <= 0.0 {
        stone.r#box(
            a0 - 0.03,
            0.0,
            b0 - 0.03,
            a1 + 0.03,
            PLINTH,
            b1 + 0.03,
            "ny",
            false,
        );
    }
    trim.r#box(
        a0 - 0.02,
        h - 0.2,
        b0 - 0.02,
        a1 + 0.02,
        h,
        b1 + 0.02,
        "ny",
        false,
    );
    for [cx, cz, sx, sz] in [
        [a0, b0, -1.0, -1.0],
        [a1, b0, 1.0, -1.0],
        [a0, b1, -1.0, 1.0],
        [a1, b1, 1.0, 1.0],
    ] {
        trim.r#box(
            cx.min(cx - sx * 0.13),
            foot,
            cz.min(cz + sz * 0.025),
            cx.max(cx - sx * 0.13),
            h - 0.2,
            cz.max(cz + sz * 0.025),
            "ny",
            false,
        );
        trim.r#box(
            cx.min(cx + sx * 0.025),
            foot,
            cz.min(cz - sz * 0.13),
            cx.max(cx + sx * 0.025),
            h - 0.2,
            cz.max(cz - sz * 0.13),
            "ny",
            false,
        );
    }
}

/// A garage of house `b`'s look: its roof, a sectional door on the street side, a coach lamp beside it.
fn garage(
    b: &SilhouetteSpec,
    g: GarageSpec,
    s: &Scheme,
    walls: &mut Geo,
    stone: &mut Geo,
    roof: &mut Geo,
    trim: &mut Geo,
    lamps: &mut Vec<Lamp>,
) {
    walls.color(&s.wall, 1.0);
    shell(
        walls,
        stone,
        trim,
        g.x0,
        g.z0,
        g.x1,
        g.z1,
        GARAGE_HEIGHT,
        0.0,
    );
    roof.color(&s.roof, 1.0);
    add_roof_shaped(
        [g.x0, g.z0, g.x1, g.z1],
        s.shape,
        s.pitch,
        roof,
        trim,
        walls,
        GARAGE_HEIGHT,
        GARAGE_OVERHANG,
        None,
    );
    let [fx, fz] = g.door.unwrap_or(b.front);
    let axis = if fz != 0.0 { Axis::H } else { Axis::V };
    let plane = if fz != 0.0 {
        if fz > 0.0 { g.z1 + T } else { g.z0 - T }
    } else if fx > 0.0 {
        g.x1 + T
    } else {
        g.x0 - T
    };
    let n: V3 = [fx, 0.0, fz];
    let (g0, g1) = if fz != 0.0 {
        (g.x0, g.x1)
    } else {
        (g.z0, g.z1)
    };
    let half = (g1 - g0 - 0.7).min(2.5) / 2.0;
    let (d0, d1) = ((g0 + g1) / 2.0 - half, (g0 + g1) / 2.0 + half);
    let lay = lay_on(axis, plane, n);
    trim.color(TRIM, 1.0);
    board(
        trim,
        &lay,
        d0 - 0.1,
        d1 + 0.1,
        0.0,
        2.25,
        0.03,
        "a0 a1 y1",
        "y0",
        None,
        None,
    );
    let door = if hash(b.x0, b.z0, 9.0) < 0.5 {
        "#F2F0EA".to_string()
    } else {
        s.accent.clone()
    };
    trim.color(&door, 1.0);
    board(
        trim,
        &|a, y, o| lay(a, y, 0.03 + o),
        d0,
        d1,
        0.0,
        2.12,
        0.015,
        "a0 a1 y1",
        "y0",
        None,
        None,
    );
    trim.color(&shade(&door, 0.82), 1.0);
    for y in [0.53, 1.06, 1.59] {
        span_box(
            trim,
            span(
                axis,
                plane,
                n,
                d0 + 0.04,
                d1 - 0.04,
                y - 0.015,
                y + 0.015,
                0.05,
            ),
            "",
        );
    }
    trim.color(TRIM, 1.0);
    let la = if b.door.is_some_and(|d| d < (g0 + g1) / 2.0) {
        d0 - 0.3
    } else {
        d1 + 0.3
    };
    lamps.push((
        if fz != 0.0 {
            [la, 1.9, plane + fz * 0.08, 0.0, fz]
        } else {
            [plane + fx * 0.08, 1.9, la, fx, 0.0]
        },
        None,
    ));
}

/// Landing, posts and a small gabled canopy over a front door, and a lamp beside it. `look` (the viewed lot's porch):
/// the look bits that drop the door's wall: the posts drop with it and the canopy and the lamp go.
fn porch(
    d: &PorchDoor,
    s: &Scheme,
    walls: &mut Geo,
    roof: &mut Geo,
    trim: &mut Geo,
    lamps: &mut Vec<Lamp>,
    look: u32,
) {
    let (axis, plane, n, mid) = (d.axis, d.plane, d.n, d.mid);
    let out = if axis == Axis::H { n[2] } else { n[0] };
    let bx = |trim: &mut Geo, u0: f64, y0: f64, v0: f64, u1: f64, y1: f64, v1: f64| {
        let (va, vb) = (v0.min(v1), v0.max(v1));
        if axis == Axis::H {
            trim.r#box(u0, y0, va, u1, y1, vb, "", false);
        } else {
            trim.r#box(va, y0, u0, vb, y1, u1, "", false);
        }
    };
    let cut = |trim: &mut Geo, roof: &mut Geo, walls: &mut Geo, kind: u32| {
        let (k, mk) = if look != 0 {
            (kind, look)
        } else {
            (Cut::Keep, LOOK::All)
        };
        for g in [trim, roof, walls] {
            g.cutting(k, mk, mk);
        }
    };
    let depth = 1.3;
    let half = 0.95;
    let z0 = plane;
    let z1 = plane + out * depth;
    trim.color("#C9C4BA", 1.0);
    let flat_lay = |a: f64, v: f64, dd: f64| -> V3 {
        if axis == Axis::H {
            [a, dd, v]
        } else {
            [v, dd, a]
        }
    };
    let slab = |trim: &mut Geo, u0: f64, u1: f64, v0: f64, v1: f64, high: f64| {
        board(
            trim,
            &flat_lay,
            u0,
            u1,
            v0.min(v1),
            v0.max(v1),
            high,
            "a0 a1 y0 y1",
            "",
            None,
            None,
        )
    };
    slab(trim, mid - half, mid + half, z0, z1, 0.05);
    slab(
        trim,
        mid - half + 0.15,
        mid + half - 0.15,
        z1,
        z1 + out * 0.3,
        0.025,
    );
    let top = PORCH_TOP;
    trim.color(TRIM, 1.0);
    cut(trim, roof, walls, Cut::Clamp);
    for x in [mid - half + 0.08, mid + half - 0.08] {
        let zc = z1 - out * 0.08;
        for side in [1.0, -1.0] {
            let l = |a: f64, y: f64, dd: f64| -> V3 {
                if axis == Axis::H {
                    [a, y, zc + side * dd]
                } else {
                    [zc + side * dd, y, a]
                }
            };
            board(
                trim,
                &l,
                x - 0.055,
                x + 0.055,
                0.05,
                top,
                0.055,
                "a0 a1",
                "y0 y1",
                None,
                None,
            );
        }
        bx(trim, x - 0.08, 0.05, zc - 0.08, x + 0.08, 0.22, zc + 0.08);
    }
    cut(trim, roof, walls, Cut::Hide);
    walls.color(&s.wall, 1.0);
    roof.color(&s.roof, 1.0);
    let (ca, cb) = (z1.min(z0 - out * 0.01) + T, z1.max(z0 - out * 0.01) - T);
    let canopy = if axis == Axis::H {
        [mid - half + T, ca, mid + half - T, cb]
    } else {
        [ca, mid - half + T, cb, mid + half - T]
    };
    add_roof(
        canopy,
        false,
        roof,
        trim,
        walls,
        top,
        0.12,
        pitch(),
        Some(axis == Axis::V),
        None,
    );
    let lamp = if axis == Axis::H {
        [mid + 0.72, 1.75, plane + out * 0.08, 0.0, out]
    } else {
        [plane + out * 0.08, 1.75, mid + 0.72, out, 0.0]
    };
    lamps.push((lamp, (look != 0).then_some(look)));
    trim.color("#2E2E30", 1.0);
    bx(
        trim,
        mid + 0.66,
        1.62,
        plane,
        mid + 0.78,
        1.66,
        plane + out * 0.05,
    );
    trim.color(TRIM, 1.0);
    for g in [trim, roof, walls] {
        g.cutting(Cut::Keep, LOOK::All, LOOK::All);
    }
}

/// A porch piece on its own, of the porch's parts in the house's colours: a post, a gabled canopy (its lamp hanging
/// under its ridge), a step platform. `look`: a canopy against a wall of the viewed house goes with that wall.
pub(super) fn porch_piece(
    p: &PorchPieceInfo,
    s: &Scheme,
    walls: &mut Geo,
    roof: &mut Geo,
    trim: &mut Geo,
    lamps: &mut Vec<Lamp>,
    look: u32,
) {
    for g in [&mut *trim, &mut *roof, &mut *walls] {
        g.cutting(Cut::Keep, LOOK::All, LOOK::All);
    }
    let (x0, z0, x1, z1) = (p.x, p.z, p.x + p.w, p.z + p.d);
    match p.kind {
        PorchPieceKind::Post => {
            let (cx, cz) = (p.x + 0.5, p.z + 0.5);
            trim.color(TRIM, 1.0);
            for side in [1.0, -1.0] {
                board(
                    trim,
                    &|a, y, d| [a, y, cz + side * d],
                    cx - 0.055,
                    cx + 0.055,
                    0.0,
                    PORCH_TOP,
                    0.055,
                    "a0 a1",
                    "y0",
                    None,
                    None,
                );
            }
            trim.r#box(
                cx - 0.08,
                0.0,
                cz - 0.08,
                cx + 0.08,
                0.22,
                cz + 0.08,
                "ny",
                false,
            );
        }
        PorchPieceKind::Canopy => {
            walls.color(&s.wall, 1.0);
            roof.color(&s.roof, 1.0);
            let i = 2.0 * T - 0.01;
            if look != 0 {
                for g in [&mut *trim, &mut *roof, &mut *walls] {
                    g.cutting(Cut::Hide, look, look);
                }
            }
            let overhang = 0.12;
            add_roof(
                [x0 + i, z0 + i, x1 - i, z1 - i],
                false,
                roof,
                trim,
                walls,
                PORCH_TOP,
                overhang,
                pitch(),
                Some(p.rot % 2.0 == 1.0),
                None,
            );
            let [fx, fz] = piece_facing(p.rot);
            let across = (if fz != 0.0 { x1 - x0 } else { z1 - z0 }) - 2.0 * i;
            let eaves = PORCH_TOP - overhang * pitch();
            let ridge = eaves + (across / 2.0 + T + overhang) * pitch();
            let in_front = 0.35;
            let lx = if fz != 0.0 {
                (x0 + x1) / 2.0
            } else if fx > 0.0 {
                x1 - in_front
            } else {
                x0 + in_front
            };
            let lz = if fx != 0.0 {
                (z0 + z1) / 2.0
            } else if fz > 0.0 {
                z1 - in_front
            } else {
                z0 + in_front
            };
            let y = eaves - 0.2;
            lamps.push(([lx, y, lz, 0.0, 0.0], (look != 0).then_some(look)));
            trim.color("#2E2E30", 1.0);
            trim.r#box(
                lx - 0.012,
                y + 0.12,
                lz - 0.012,
                lx + 0.012,
                ridge,
                lz + 0.012,
                "ny",
                false,
            );
            trim.color(TRIM, 1.0);
            for g in [&mut *trim, &mut *roof, &mut *walls] {
                g.cutting(Cut::Keep, LOOK::All, LOOK::All);
            }
        }
        PorchPieceKind::Step => {
            let r = ((p.rot % 4.0) + 4.0) % 4.0;
            let step = 0.3;
            let inset = 0.15;
            trim.color("#C9C4BA", 1.0);
            let [l0, m0, l1, m1] = match r as i64 {
                0 => [x0, z0, x1, z1 - step],
                1 => [x0, z0, x1 - step, z1],
                2 => [x0, z0 + step, x1, z1],
                _ => [x0 + step, z0, x1, z1],
            };
            trim.r#box(l0, 0.0, m0, l1, 0.05, m1, "ny", false);
            let [s0, t0, s1, t1] = match r as i64 {
                0 => [x0 + inset, z1 - step, x1 - inset, z1],
                1 => [x1 - step, z0 + inset, x1, z1 - inset],
                2 => [x0 + inset, z0, x1 - inset, z0 + step],
                _ => [x0, z0 + inset, x0 + step, z1 - inset],
            };
            trim.r#box(s0, 0.0, t0, s1, 0.025, t1, "ny", false);
            trim.color(TRIM, 1.0);
        }
    }
}
