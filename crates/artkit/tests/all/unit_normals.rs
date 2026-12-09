//! No file is written with a normal that isn't a unit vector: the gate's validator fails one
//! (ACCESSOR_VECTOR3_NON_UNIT). Held over a joined model mirrored and smoothed, and over a mesh whose own normals
//! are no vectors to write.

use artkit::materials::{Finish, Finishes, Mat};
use artkit::math::{M4, P3, V3};
use artkit::mesh::Mesh;
use artkit::scene::{self, Obj};
use artkit::shapes::{Cube, Round, cone, cube, cylinder};

fn finishes() -> Finishes {
    let mut finishes = Finishes::new();
    finishes.insert(
        "satin".into(),
        Finish {
            roughness: 0.5,
            metallic: 0.0,
            textured: false,
        },
    );
    finishes
}

fn body() -> Option<Mat> {
    Some(Mat::new("body", "#C0683F", "satin"))
}

/// The normals of the file `objs` are written as, read back.
fn written(objs: &[Obj]) -> Vec<[f32; 3]> {
    let file = artkit::glb::read(&artkit::glb::write(objs, false, &finishes())).unwrap();
    file.meshes
        .iter()
        .flat_map(|m| &m.primitives)
        .flat_map(|p| p.normals.iter().copied())
        .collect()
}

/// What a part's file holds: (its normals, those that aren't unit vectors, those written straight up).
fn tally(objs: &[Obj]) -> (usize, usize, usize) {
    let normals = written(objs);
    let off = normals
        .iter()
        .filter(|n| {
            let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
            len.is_nan() || (len - 1.0).abs() >= 1e-4
        })
        .count();
    let up = normals
        .iter()
        .filter(|n| n[0] == 0.0 && n[1] == 1.0 && n[2] == 0.0)
        .count();
    (normals.len(), off, up)
}

/// A part to build: at a place, with a material.
type Build = Box<dyn Fn(P3) -> Obj>;

fn a_box(size: (f64, f64, f64), bevel: f64, bevel_segments: usize) -> Build {
    Box::new(move |at| {
        cube(
            "part",
            size,
            Cube {
                at,
                material: body(),
                bevel,
                bevel_segments,
                ..Cube::default()
            },
        )
    })
}

#[test]
fn a_joined_model_mirrored_and_smoothed_is_written_with_unit_normals() {
    // a bevelled box joined with plain parts, then as a script goes on with it: mirrored and its faces turned
    // back, smoothed by angle
    for step in 0..4 {
        scene::reset();
        a_box((0.1, 0.06, 0.04), 0.01, 2)(P3::from((0.1, 0.02, 0.0)));
        a_box((0.3, 0.006, 0.012), 0.003, 1)(P3::from((0.0, -0.174, 0.715)));
        let round = Round {
            at: (-0.1, 0.0, 0.05).into(),
            material: body(),
            verts: 10,
            ..Round::default()
        };
        cylinder("b", 0.03, 0.2, round.clone());
        cone("c", 0.05, 0.01, 0.2, Round { verts: 7, ..round });
        let obj = artkit::parts::join_all("m");
        obj.edit(|o| {
            if step >= 1 {
                o.mesh.transform(&M4::diagonal(V3::new(-1.0, 1.0, 1.0)));
            }
            if step >= 2 {
                o.mesh.flip_normals();
            }
            if step >= 3 {
                o.mesh.shade_smooth_by_angle(25.0);
            }
        });
        let (count, off, _) = tally(&[obj]);
        assert!(count > 0 && off == 0, "step {step}: {off} of {count}");
    }
}

#[test]
fn the_writer_makes_a_unit_vector_of_whatever_normal_it_is_given() {
    // a mesh whose own normals are no unit vectors: none at all, too short to tell once rounded to the file's
    // four decimals, long, not numbers
    let given = [
        V3::new(0.0, 0.0, 0.0),
        V3::new(-0.0, 0.0, -0.0),
        V3::new(0.000_04, -0.000_04, 0.000_04),
        V3::new(1e-30, 0.0, 0.0),
        V3::new(f32::MIN_POSITIVE, f32::MIN_POSITIVE, 0.0),
        V3::new(3.0, 4.0, 0.0),
        V3::new(0.3, 0.2, 0.1),
        V3::new(1e30, 0.0, 1e30),
        V3::new(f32::NAN, 0.0, 1.0),
        V3::new(f32::INFINITY, 0.0, 0.0),
        V3::new(0.0, f32::NEG_INFINITY, f32::NAN),
        V3::new(0.0, 0.000_06, 0.0),
    ];
    scene::reset();
    let mut mesh = Mesh::default();
    for (i, _) in given.chunks(4).enumerate() {
        let (x, v0) = (i as f32, mesh.verts.len() as u32);
        mesh.verts.extend([
            V3::new(x, 0.0, 0.0),
            V3::new(x + 0.5, 0.0, 0.0),
            V3::new(x + 0.5, 0.5, 0.0),
            V3::new(x, 0.5, 0.0),
        ]);
        mesh.push_face(&[v0, v0 + 1, v0 + 2, v0 + 3], 0, false);
    }
    mesh.set_material(body());
    mesh.normals = Some(given.to_vec());
    let obj = scene::add("odd", mesh);
    let (count, off, up) = tally(&[obj]);
    assert_eq!(off, 0, "{:?}", written(&[obj]));
    // (the three with a length that can be told are themselves; the others, straight up)
    assert!(count >= 4 && up >= 1, "{count} written, {up} straight up");
    let file = written(&[obj]);
    assert!(file.contains(&[0.6, 0.0, -0.8]), "{file:?}");
}
