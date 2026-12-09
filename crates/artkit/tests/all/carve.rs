//! `kit::cut` carving a cutter's outline out of the body's faces: a recess into a sloped top, a hole through a hollow
//! box's lid. The cut body stays one closed surface and what the cut makes lies on the cutter.

use crate::common::closed;
use artkit::kit::{Cut, cut};
use artkit::math::V3;
use artkit::mesh::{Mesh, edge};
use artkit::scene;
use artkit::shapes::{Cube, cube};

/// A box `lo`..`hi` (its top raised `tilt` per metre of x), its faces looking out, or in for a hollow.
fn block(lo: [f32; 3], hi: [f32; 3], tilt: f32, inward: bool) -> (Vec<V3>, Vec<Vec<u32>>) {
    let mut verts = Vec::new();
    for x in [lo[0], hi[0]] {
        for y in [lo[1], hi[1]] {
            for z in [lo[2], hi[2]] {
                let top = if y == hi[1] { tilt * x } else { 0.0 };
                verts.push(V3::new(x, y + top, z));
            }
        }
    }
    let faces = [
        [0, 1, 3, 2],
        [2, 3, 7, 6],
        [6, 7, 5, 4],
        [4, 5, 1, 0],
        [2, 6, 4, 0],
        [7, 3, 1, 5],
    ]
    .map(|f: [u32; 4]| {
        let mut f = f.to_vec();
        if inward {
            f.reverse();
        }
        f
    });
    (verts, faces.to_vec())
}

/// A body of `shells` (each a `block`), with its faces' normals as its corners' own and every edge sharp.
fn body(shells: &[(Vec<V3>, Vec<Vec<u32>>)]) -> Mesh {
    let (mut verts, mut faces) = (Vec::new(), Vec::new());
    for (v, f) in shells {
        let n = verts.len() as u32;
        verts.extend(v);
        faces.extend(
            f.iter()
                .map(|f| f.iter().map(|i| i + n).collect::<Vec<_>>()),
        );
    }
    let mut mesh = Mesh::from_pydata(verts, &faces);
    for f in 0..mesh.faces.len() {
        let c = mesh.corners(f).to_vec();
        for i in 0..c.len() {
            mesh.sharp.insert(edge(c[i], c[(i + 1) % c.len()]));
        }
    }
    mesh.normals = Some(
        (0..mesh.faces.len())
            .flat_map(|f| vec![mesh.face_normal(f); mesh.faces[f].len as usize])
            .collect(),
    );
    mesh
}

/// The mesh is closed, validates unchanged, keeps the body's sharp edges (the cut leaves them whole), and every point
/// it has that `before` had not is within `inside`.
fn check(cut: &Mesh, before: &Mesh, inside: impl Fn(V3) -> bool) {
    assert!(closed(cut));
    let sharp = |m: &Mesh, (a, b): (u32, u32)| [m.verts[a as usize], m.verts[b as usize]];
    for &e in &before.sharp {
        let want = sharp(before, e);
        assert!(cut.sharp.iter().any(|&f| {
            let got = sharp(cut, f);
            got == want || got == [want[1], want[0]]
        }));
    }
    assert!(!artkit::validate::validate(&mut cut.clone()));
    assert_eq!(cut.normals.as_ref().map(Vec::len), Some(cut.loops.len()));
    for &p in &cut.verts {
        assert!((0..3).all(|i| p[i].is_finite()));
        if !before.verts.contains(&p) {
            assert!(inside(p), "{p:?} is off the cutter");
        }
    }
}

#[test]
fn a_bevelled_cutter_pushed_into_a_sloped_top_leaves_a_closed_recess_lined_by_the_cutter() {
    scene::reset();
    // the top climbs from 0.4 to 0.6 m; the cutter, 0.4 m square with chamfered edges, reaches down to 0.3
    let mesh = body(&[block([-0.5, 0.0, -0.5], [0.5, 0.5, 0.5], 0.2, false)]);
    let obj = scene::add("body", mesh.clone());
    let tool = cube(
        "tool",
        (0.4, 0.6, 0.4),
        Cube {
            at: (0.0, 0.6, 0.0).into(),
            bevel: 0.02,
            bevel_segments: 1,
            ..Cube::default()
        },
    );
    let done = cut(obj, tool, Cut::default()).read(|o| o.mesh.clone());
    check(&done, &mesh, |p| {
        p.x.abs() <= 0.2 + 1e-5 && p.z.abs() <= 0.2 + 1e-5 && p.y >= 0.3 - 1e-5
    });
    // its floor is the cutter's end, inside the body
    assert!(done.verts.iter().any(|p| (p.y - 0.3).abs() < 1e-5));
}

#[test]
fn a_cutter_through_a_hollow_boxs_lid_opens_it_onto_the_hollow_its_rim_on_the_cutters_sides() {
    scene::reset();
    // a lid from 0.4 to 0.5 m over a hollow; the cutter, 0.2 m square, ends in the hollow at 0.3
    let mut mesh = body(&[
        block([-0.5, 0.0, -0.5], [0.5, 0.5, 0.5], 0.0, false),
        block([-0.4, 0.1, -0.4], [0.4, 0.4, 0.4], 0.0, true),
    ]);
    mesh.stored = Some(vec![Some([0, 0]); mesh.loops.len()]);
    let obj = scene::add("body", mesh.clone());
    let tool = cube(
        "tool",
        (0.2, 0.4, 0.2),
        Cube {
            at: (0.0, 0.5, 0.0).into(),
            ..Cube::default()
        },
    );
    let done = cut(obj, tool, Cut::default()).read(|o| o.mesh.clone());
    let on = |a: f32, at: f32| (a.abs() - at).abs() < 1e-5;
    check(&done, &mesh, |p| {
        (on(p.x, 0.1) && p.z.abs() <= 0.1 + 1e-5 || on(p.z, 0.1) && p.x.abs() <= 0.1 + 1e-5)
            && (on(p.y, 0.4) || on(p.y, 0.5))
    });
    assert_eq!(done.stored.as_ref().map(Vec::len), Some(done.loops.len()));
    // nothing of the cutter is left in the body: the hole goes through
    assert!(
        done.verts
            .iter()
            .all(|p| p.y > 0.3 + 1e-5 || p.y < 0.3 - 1e-5)
    );
}
