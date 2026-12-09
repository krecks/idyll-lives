//! Bevels: flat faces stay flat, a turned part keeps its normals, a plain part joined first leaves the others their
//! texture.

use artkit::bevel::{EdgeOrder, Kind, apply, bevelled};
use artkit::math::V3;
use artkit::mesh::Mesh;
use artkit::scene;
use artkit::shapes::{Cube, cube};

fn apart(a: V3, b: V3) -> f32 {
    (0..3).map(|i| (a[i] - b[i]).abs()).fold(0.0, f32::max)
}

#[test]
fn a_bevel_keeps_flat_faces_flat_and_rounds_between_them() {
    // a box, one segment: each of its six faces keeps its normal at all its corners, each strip's corners take
    // the normal of the face they touch, each corner triangle's the three faces'
    scene::reset();
    let obj = cube(
        "box",
        (0.4, 0.3, 0.2),
        Cube {
            bevel: 0.01,
            bevel_segments: 1,
            ..Cube::default()
        },
    );
    // (asked for, the bevel is still to be given: the part keeps its mesh until it is joined or written)
    assert_eq!(obj.read(|o| o.mesh.verts.len()), 8);
    let mesh = apply(obj).read(|o| o.mesh.clone());
    assert_eq!((mesh.verts.len(), mesh.faces.len()), (24, 26));
    let made = bevelled(
        &artkit::shapes::primitive::cube(),
        0.1,
        1,
        40.0,
        &EdgeOrder::Faces,
    )
    .unwrap();
    assert_eq!(made.kinds.iter().filter(|k| **k == Kind::Corner).count(), 8);
    assert_eq!(made.kinds.iter().filter(|k| **k == Kind::Strip).count(), 12);
    assert_eq!(made.kinds.iter().filter(|k| **k == Kind::Cut).count(), 6);
    let normals = made.mesh.normals.as_ref().unwrap();
    for (f, kind) in made.kinds.iter().enumerate() {
        let face = made.mesh.faces[f];
        for l in face.start..face.start + face.len {
            let n = normals[l as usize];
            // every corner's normal is one of the six faces'
            let axis = (0..3).filter(|&i| n[i].abs() > 0.999).count();
            assert_eq!(axis, 1, "{kind:?} {n:?}");
        }
    }
    // two segments on a box: 54 quads, a quarter turn round each edge
    let made = bevelled(
        &artkit::shapes::primitive::cube(),
        0.1,
        2,
        40.0,
        &EdgeOrder::Faces,
    )
    .unwrap();
    assert_eq!((made.mesh.verts.len(), made.mesh.faces.len()), (56, 54));
    assert!(made.mesh.faces.iter().all(|f| f.len == 4));
    // nothing to bevel on a flat sheet; an open edge isn't bevelled
    let sheet = Mesh::from_pydata(
        vec![
            V3::ZERO,
            V3::new(1.0, 0.0, 0.0),
            V3::new(1.0, 1.0, 0.0),
            V3::new(0.0, 1.0, 0.0),
        ],
        &[vec![0, 1, 2, 3]],
    );
    assert_eq!(
        bevelled(&sheet, 0.1, 1, 40.0, &EdgeOrder::Corners)
            .unwrap()
            .mesh
            .verts
            .len(),
        4
    );
}

#[test]
fn a_turned_bevelled_part_keeps_its_normals_on_its_faces() {
    // joined into another part's frame, a turned box's hardened normals turn with it
    scene::reset();
    let a = cube("a", 0.2, Cube::default());
    let b = cube(
        "b",
        (0.2, 0.1, 0.1),
        Cube {
            at: (0.5, 0.0, 0.0).into(),
            rot: (0.0, 0.0, 90.0).into(),
            bevel: 0.01,
            bevel_segments: 1,
            ..Cube::default()
        },
    );
    let joined = artkit::parts::join(&[a, b], "joined", None);
    let mesh = joined.read(|o| o.mesh.clone());
    let normals = mesh.normals.as_ref().unwrap();
    let face_normals = mesh.face_normals();
    // b's six cut faces are the ones of four corners whose normals agree: each normal is the face's own
    let mut checked = 0;
    for f in 6..mesh.faces.len() {
        let face = mesh.faces[f];
        let own: Vec<V3> = (face.start..face.start + face.len)
            .map(|l| normals[l as usize])
            .collect();
        if face.len == 4 && own.iter().all(|n| apart(*n, own[0]) < 1e-5) {
            assert!(
                apart(own[0], face_normals[f]) < 1e-5,
                "{:?} {:?}",
                own[0],
                face_normals[f]
            );
            checked += 1;
        }
    }
    assert_eq!(checked, 6);
}

#[test]
fn a_bevelled_plain_part_joined_first_leaves_the_others_their_texture() {
    use artkit::materials::{Finish, Finishes, Mat};
    // a plain, bevelled part first, a wooden one beside it: the wood's UVs are its own, in its own frame, whether
    // or not the first part has a bevel (they were made again over the whole joined mesh)
    let wood_uvs = |bevel: f64| -> Vec<[u32; 2]> {
        scene::reset();
        let f = |roughness, textured| Finish {
            roughness,
            metallic: 0.0,
            textured,
        };
        let finishes: Finishes = [("matte", f(0.75, false)), ("wood", f(0.8, true))]
            .into_iter()
            .map(|(k, v)| (k.to_string(), v))
            .collect();
        scene::set_finishes(finishes);
        let frame = artkit::place::GameFrame::new(0.0);
        let a = artkit::fbox!(
            frame,
            "a",
            0.2,
            0.2,
            0.2,
            (0, 0.1, 0),
            Mat::new("plinth", "#8C867E", "matte"),
            bevel = bevel,
            bevel_segments = 1
        );
        let b = artkit::fbox!(
            frame,
            "b",
            0.2,
            0.6,
            0.3,
            (1, 0.3, 0),
            Mat::new("body", "#B88A5A", "wood"),
            bevel = 0
        );
        let joined = artkit::parts::join(&[a, b], "j", None);
        joined.read(|o| {
            assert!(o.mesh.uv_metres, "bevel {bevel}: the joined UVs are final");
            let uvs = o.mesh.uvs.as_ref().expect("a textured model has UVs");
            let mut out: Vec<[u32; 2]> = o
                .mesh
                .faces
                .iter()
                .filter(|face| face.mat == 1)
                .flat_map(|face| &uvs[face.start as usize..(face.start + face.len) as usize])
                .map(|uv| [uv[0].to_bits(), uv[1].to_bits()])
                .collect();
            out.sort();
            out
        })
    };
    let (plain, bevelled) = (wood_uvs(0.0), wood_uvs(0.01));
    assert!(plain.iter().any(|uv| *uv != [0, 0]), "the wood has UVs");
    assert_eq!(plain, bevelled);
}

#[test]
fn a_cubes_corner_patches_keep_it_closed_inside_its_box_and_carry_its_uvs() {
    // two and three segments round every edge: each corner a patch (even, odd), the box still one closed surface
    // within its own bounds, and the UVs it had carried onto the patches within the faces' own
    scene::reset();
    let box_mesh = cube("box", 1.0, Cube::default()).read(|o| o.mesh.clone());
    // each face's UVs: its corners over the face's other two axes, 0..1 across it
    let uvs: Vec<[f32; 2]> = (0..box_mesh.faces.len())
        .flat_map(|f| {
            let n = box_mesh.face_normal(f);
            let k = (0..3).find(|&i| n[i].abs() > 0.5).unwrap();
            let p = |v: &u32| box_mesh.verts[*v as usize];
            box_mesh
                .corners(f)
                .iter()
                .map(|v| [p(v)[(k + 1) % 3] + 0.5, p(v)[(k + 2) % 3] + 0.5])
                .collect::<Vec<_>>()
        })
        .collect();
    for segments in [2, 3] {
        let made = bevelled(&box_mesh, 0.1, segments, 40.0, &EdgeOrder::Faces).unwrap();
        assert!(!artkit::validate::validate(&mut made.mesh.clone()));
        assert!(crate::common::closed(&made.mesh), "{segments} segments");
        for p in &made.mesh.verts {
            assert!(
                (0..3).all(|i| p[i].is_finite() && p[i].abs() <= 0.5 + 1e-5),
                "{p:?}"
            );
        }
        let carried = artkit::bevel::carried(&box_mesh, &uvs, &made.mesh, &made, None);
        assert_eq!(carried.len(), made.mesh.loops.len());
        for uv in &carried {
            assert!(
                uv.iter()
                    .all(|t| t.is_finite() && (-1e-4..=1.0 + 1e-4).contains(t)),
                "{segments}: {uv:?}"
            );
        }
    }
}
