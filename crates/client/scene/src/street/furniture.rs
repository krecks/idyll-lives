//! The street's own furniture and decorations in the plain finish (`render/shared/street.ts`): streetlights, mailboxes,
//! hydrants, bins, porch lamps, shop awnings, parked cars, contact-shadow blobs, pools of lamplight, farm fields.

use super::Parts;
use super::painter::Painter;
use crate::cars::{CarAge, CarBody, paint_car};
use crate::geometry::{Geo, V3};
use crate::house::Lamp;
use crate::roads::paving::layer_name;
use client_base::pmath;
use client_base::protocol_town::PathRect;
use std::f64::consts::PI;

/// Cast-iron lantern post; the glass goes into `glow`.
pub fn streetlight(p: &mut Painter, glow: &mut Painter) {
    p.paint("#2B302E", 0.45, 0.0);
    p.tube('y', 0.0, 0.12, 0.0, 0.0, 0.17, 0.16, 8, true);
    p.tube('y', 0.12, 0.55, 0.0, 0.0, 0.12, 0.075, 8, true);
    p.tube('y', 0.55, 3.3, 0.0, 0.0, 0.05, 0.045, 8, false);
    p.tube('y', 3.3, 3.4, 0.0, 0.0, 0.075, 0.075, 8, true);
    p.tube('y', 3.4, 3.5, 0.0, 0.0, 0.08, 0.13, 6, true);
    glow.tube('y', 3.5, 3.86, 0.0, 0.0, 0.13, 0.19, 6, true);
    for i in 0..6 {
        let t = (i as f64 / 6.0) * PI * 2.0;
        let (x, z) = (pmath::cos(t), pmath::sin(t));
        p.poly(
            &[
                [x * 0.135, 3.5, z * 0.135],
                [x * 0.195, 3.86, z * 0.195],
                [x * 0.205, 3.86, z * 0.205],
                [x * 0.145, 3.5, z * 0.145],
            ],
            [pmath::cos(t + PI / 2.0), 0.0, pmath::sin(t + PI / 2.0)],
        );
    }
    p.tube('y', 3.86, 4.06, 0.0, 0.0, 0.26, 0.05, 6, true);
    p.tube('y', 4.06, 4.16, 0.0, 0.0, 0.03, 0.01, 6, true);
}

/// Kerbside mailbox on a post, its door towards +z (the road).
pub fn mailbox(p: &mut Painter, colour: &str) {
    p.paint("#6E5A44", 0.8, 0.0)
        .r#box(-0.04, 0.0, -0.04, 0.04, 1.0, 0.04, "");
    p.r#box(-0.07, 0.95, -0.2, 0.07, 1.0, 0.2, "");
    p.paint(colour, 0.35, 0.0)
        .r#box(-0.1, 1.0, -0.24, 0.1, 1.12, 0.24, "py");
    p.tube_part('z', -0.24, 0.24, 0.0, 1.12, 0.1, 0.1, 8, true, 0.0, PI);
    p.paint("#C0302A", 0.4, 0.0)
        .r#box(0.1, 1.06, 0.02, 0.115, 1.3, 0.05, "");
    p.r#box(0.1, 1.22, 0.05, 0.115, 1.3, 0.18, "");
}

pub fn hydrant(p: &mut Painter, colour: &str) {
    p.paint(colour, 0.35, 0.0);
    p.tube('y', 0.0, 0.06, 0.0, 0.0, 0.14, 0.13, 10, true);
    p.tube('y', 0.06, 0.52, 0.0, 0.0, 0.1, 0.095, 10, false);
    p.tube('y', 0.52, 0.56, 0.0, 0.0, 0.12, 0.12, 10, true);
    p.tube('y', 0.56, 0.66, 0.0, 0.0, 0.1, 0.04, 10, true);
    p.tube('y', 0.66, 0.71, 0.0, 0.0, 0.025, 0.025, 6, true);
    p.tube('x', 0.09, 0.19, 0.38, 0.0, 0.045, 0.045, 8, true);
    p.tube('x', -0.09, -0.19, 0.38, 0.0, 0.045, 0.045, 8, true);
    p.paint("#D9D6CE", 0.3, 1.0)
        .tube('z', 0.08, 0.18, 0.0, 0.33, 0.06, 0.06, 8, true);
}

/// Wheelie bin, lid hinge at the back (-z).
pub fn bin(p: &mut Painter, colour: &str) {
    p.paint(colour, 0.55, 0.0);
    p.r#box(-0.27, 0.06, -0.31, 0.27, 0.98, 0.31, "");
    p.r#box(-0.29, 0.98, -0.35, 0.29, 1.03, 0.34, "");
    p.r#box(-0.2, 0.86, 0.31, 0.2, 0.94, 0.34, "");
    p.paint("#232426", 0.7, 0.0)
        .r#box(-0.22, 0.92, -0.4, 0.22, 0.96, -0.36, "");
    for s in [-1.0, 1.0] {
        p.tube('x', s * 0.22, s * 0.3, 0.1, -0.26, 0.1, 0.1, 10, true);
    }
}

/// Farm fields as ground layers (`WorldLook.fields`): tilled earth, with darker heaped rows under the crops.
pub fn field_layers(
    fields: &[PathRect],
    prefix: &str,
) -> Vec<(String, Vec<PathRect>, &'static str, f64)> {
    if fields.is_empty() {
        return Vec::new();
    }
    let mut rows = Vec::new();
    for f in fields {
        let mut x = f.x + 1.0;
        while x < f.x + f.w - 1.0 {
            rows.push(PathRect {
                x: x + 0.1,
                z: f.z + 0.5,
                w: 0.8,
                d: f.d - 1.0,
                look: None,
            });
            x += 2.0;
        }
    }
    vec![
        (
            layer_name(prefix, "fields"),
            fields.to_vec(),
            "material.soil",
            0.013,
        ),
        (
            layer_name(prefix, "furrows"),
            rows,
            "material.furrow",
            0.0135,
        ),
    ]
}

/// Soft elliptical contact shadow (alpha falls off to the rim).
#[allow(clippy::too_many_arguments)]
pub fn blob(g: &mut Geo, x: f64, z: f64, rx: f64, rz: f64, yaw: f64, alpha: f64, y: f64) {
    let (c, s) = (pmath::cos(yaw), pmath::sin(yaw));
    let seg = 14.0;
    let p = |t: f64| -> V3 {
        let (lx, lz) = (pmath::cos(t) * rx, pmath::sin(t) * rz);
        [x + lx * c + lz * s, y, z - lx * s + lz * c]
    };
    for i in 0..14 {
        let i = i as f64;
        g.poly(
            &[
                [x, y, z],
                p(((i + 1.0) / seg) * PI * 2.0),
                p((i / seg) * PI * 2.0),
            ],
            [0.0, 1.0, 0.0],
            None,
            Some(&[alpha, 0.0, 0.0]),
            None,
        );
    }
}

/// A soft pool of lamplight on the ground (on a land the town follows, `ground`: laid over it in `POOL_CELLS`² pieces).
pub fn pool(g: &mut Geo, x: f64, z: f64, r: f64, ground: Option<&dyn Fn(f64, f64) -> f64>) {
    let y = 0.055;
    let Some(ground) = ground else {
        g.poly(
            &[
                [x - r, y, z - r],
                [x + r, y, z - r],
                [x + r, y, z + r],
                [x - r, y, z + r],
            ],
            [0.0, 1.0, 0.0],
            Some(&[[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]),
            None,
            None,
        );
        return;
    };
    let n = POOL_CELLS as f64;
    let p = |i: f64, j: f64| -> V3 {
        let (px, pz) = (x - r + (2.0 * r * i) / n, z - r + (2.0 * r * j) / n);
        [px, y + ground(px, pz), pz]
    };
    for j in 0..POOL_CELLS {
        for i in 0..POOL_CELLS {
            let (i, j) = (i as f64, j as f64);
            g.poly(
                &[p(i, j), p(i + 1.0, j), p(i + 1.0, j + 1.0), p(i, j + 1.0)],
                [0.0, 1.0, 0.0],
                Some(&[
                    [i / n, j / n],
                    [(i + 1.0) / n, j / n],
                    [(i + 1.0) / n, (j + 1.0) / n],
                    [i / n, (j + 1.0) / n],
                ]),
                None,
                None,
            );
        }
    }
}
const POOL_CELLS: usize = 4;

/// A parked car on a driveway, its contact shadow.
#[allow(clippy::too_many_arguments)]
pub fn parked(
    parts: &mut Parts,
    x: f64,
    z: f64,
    yaw: f64,
    body: &CarBody,
    paint: &str,
    y: f64,
    age: CarAge,
) {
    parts.props.at(x, z, yaw, 0.015 + y);
    paint_car(&mut parts.props, body, paint, false, true, age);
    blob(
        &mut parts.shadows,
        x,
        z,
        body.wid * 0.62,
        body.len * 0.56,
        yaw,
        0.55,
        0.03 + y,
    );
}

/// Porch and coach lamps: a cap, the glass, a pool of light under it.
pub fn lamps<'l>(
    list: impl IntoIterator<Item = &'l Lamp>,
    props: &mut Painter,
    glow: &mut Painter,
    pools: &mut Geo,
) {
    for ([x, y, z, nx, nz], _) in list {
        let (x, y, z, nx, nz) = (*x, *y, *z, *nx, *nz);
        glow.at(x, z, 0.0, 0.0).r#box(
            -0.06 + nx * 0.02,
            y - 0.12,
            -0.06 + nz * 0.02,
            0.06 + nx * 0.02,
            y + 0.08,
            0.06 + nz * 0.02,
            "",
        );
        props.at(x, z, 0.0, 0.0).paint("#26282A", 0.5, 0.0).r#box(
            -0.08,
            y + 0.08,
            -0.08,
            0.08,
            y + 0.12,
            0.08,
            "",
        );
        pool(pools, x + nx * 0.9, z + nz * 0.9, 1.7, None);
    }
}
