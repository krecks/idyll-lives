//! The house tests (render-plan/tests.md: `chamfers`, `gutters`, `roofArea`, `roofShapes`, `porch`, `farNear`, and the
//! geometry half of `wallCut`), ported with the TS's cases and values.

mod chamfers;
mod far_near;
mod golden;
mod gutters;
mod porch;
mod roof_area;
mod roof_shapes;
mod wall_cut;

use client_base::protocol_build::{Axis, DoorOrWindow, Opening, WallEdge};
use client_base::protocol_world::WorldStructure;
use serde_json::{Value, json};

use super::*;
use crate::geometry::Geo;

/// A world from the fields a test gives (`as unknown as WorldStructure` in the TS): the rest empty.
pub(super) fn world(fields: Value) -> WorldStructure {
    let mut base = json!({
        "version": 0, "lotVersion": 0, "mode": "living", "width": 0, "depth": 0, "objects": [], "sims": [],
        "households": [], "plots": [], "exits": [], "rooms": [], "walls": [], "openings": [], "meta": null,
        "meshes": {
            "walls": { "positions": [], "normals": [], "uvs": [], "indices": [] },
            "wallsLow": { "positions": [], "normals": [], "uvs": [], "indices": [] },
            "floors": { "positions": [], "normals": [], "uvs": [], "indices": [] }
        }
    });
    for (k, v) in fields.as_object().expect("an object") {
        base[k] = v.clone();
    }
    serde_json::from_value(base).expect("a world structure")
}

pub(super) fn wall(axis: Axis, x: f64, z: f64) -> WallEdge {
    WallEdge {
        axis,
        x,
        z,
        faces: None,
        form: None,
    }
}

pub(super) fn opening(axis: Axis, x: f64, z: f64, kind: DoorOrWindow) -> Opening {
    Opening {
        edge: wall(axis, x, z),
        kind,
        style: None,
        sill: None,
        head: None,
    }
}

pub(super) fn view(x: f64, z: f64, w: f64, d: f64) -> ViewRect {
    ViewRect { x, z, w, d }
}

/// A geometry's vertex `v`.
pub(super) fn at(g: &Geo, v: u32) -> [f64; 3] {
    let p = g.pos();
    let v = v as usize;
    [p[v * 3], p[v * 3 + 1], p[v * 3 + 2]]
}

/// The vertices of a mesh, as (x, y, z).
pub(super) fn points(g: &Geo) -> Vec<[f64; 3]> {
    g.pos().chunks(3).map(|c| [c[0], c[1], c[2]]).collect()
}

/// The height of triangle (p, q, r) over (x, z), in plan; None outside its footprint or on edge (`support/geometry.ts`).
pub(super) fn height_over(p: [f64; 3], q: [f64; 3], r: [f64; 3], x: f64, z: f64) -> Option<f64> {
    let d = (q[0] - p[0]) * (r[2] - p[2]) - (r[0] - p[0]) * (q[2] - p[2]);
    if d.abs() < 1e-9 {
        return None;
    }
    let u = ((q[0] - x) * (r[2] - z) - (r[0] - x) * (q[2] - z)) / d;
    let v = ((r[0] - x) * (p[2] - z) - (p[0] - x) * (r[2] - z)) / d;
    let w = 1.0 - u - v;
    if u < -1e-9 || v < -1e-9 || w < -1e-9 {
        return None;
    }
    Some(u * p[1] + v * q[1] + w * r[1])
}

/// The sRGB colour (`#RRGGBB`) of a geometry's vertex `v`.
pub(super) fn hex(col: &[u8], v: usize) -> String {
    format!(
        "#{:02X}{:02X}{:02X}",
        col[v * 4],
        col[v * 4 + 1],
        col[v * 4 + 2]
    )
}

/// `expect(a).toBeCloseTo(b, digits)`.
pub(super) fn close(a: f64, b: f64, digits: i32) -> bool {
    (a - b).abs() < 10f64.powi(-digits) / 2.0
}

#[test]
fn the_pitches_are_the_ts_ones() {
    // Goldens: `Math.tan((d * Math.PI) / 180)` for 34, 46, 20 and 30 degrees, as `libm` (the wasm's) has
    // them: 46° and 30° one ulp over macOS's (bun there).
    assert_eq!(tan_deg(34.0), 0.6745085168424267);
    assert_eq!(tan_deg(46.0), 1.0355303137905694);
    assert_eq!(tan_deg(20.0), 0.36397023426620234);
    assert_eq!(tan_deg(30.0), 0.5773502691896257);
}
