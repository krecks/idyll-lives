//! What is written of a mesh with faces Blender's validate takes out: a whole mesh is left as it is, and what stays
//! keeps what its corners carry.

use artkit::botany::{self, fiddle};
use artkit::materials::{Finish, Finishes, Mat};
use artkit::math::{V3, v3};
use artkit::mesh::Mesh;
use artkit::parts::join_all;
use artkit::rand::Random;
use artkit::scene::{self, Obj};
use artkit::{cut_leaf, outline, pinnate, slits, validate};

/// The finishes of the base manifest the plants' palette wears.
fn finishes() -> Finishes {
    let f = |roughness, textured| Finish {
        roughness,
        metallic: 0.0,
        textured,
    };
    [
        ("bark", f(0.6, true)),
        ("foliage", f(0.9, true)),
        ("wood", f(0.6, true)),
        ("satin", f(0.42, false)),
        ("matte", f(0.75, false)),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), v))
    .collect()
}

/// A mesh as given, not validated: `from_pydata`, its materials, each face's.
fn raw(name: &str, verts: &[[f64; 3]], faces: &[&[u32]], mats: &[Mat], face_mats: &[u16]) -> Obj {
    let verts: Vec<V3> = verts.iter().map(|p| v3(p[0], p[1], p[2])).collect();
    let faces: Vec<Vec<u32>> = faces.iter().map(|f| f.to_vec()).collect();
    let mut mesh = Mesh::from_pydata(verts, &faces);
    for &m in mats {
        mesh.set_material(Some(m));
    }
    for (face, &k) in mesh.faces.iter_mut().zip(face_mats) {
        face.mat = k;
    }
    scene::add(name, mesh)
}

/// Builds a case in the empty scene: its parts, whether it is shaded (and written by the families' export), and
/// whether it stands on the ground.
fn build(name: &str) -> (Vec<Obj>, bool, bool) {
    let p = botany::palette(&[]);
    let m = |k: &str| p.get(k);
    const NAN: f64 = f64::NAN;
    match name {
        "frond" => {
            let o = cut_leaf!(
                "frond",
                (0, 0, 0.8),
                10.0,
                50.0,
                0.45,
                &pinnate!(8, 0.14, "lance", lean = 0.5, fill = 0.75),
                m("leaf"),
                droop = 1.0,
                fold = 0.12,
                ribs = 4
            );
            (vec![o], true, false)
        }
        "monstera" => {
            let o = cut_leaf!(
                "leaf",
                v3(0.21, 0.13, 0.52),
                57.0,
                31.0,
                0.36,
                &slits!("heart", 0.34, 5, depth = 0.62, gap = 0.22),
                m("leaf_dark"),
                droop = 0.5,
                fold = 0.1,
                ribs = 5,
                thick = 0.006
            );
            (vec![o], true, false)
        }
        "fiddle" => {
            let o = cut_leaf!(
                "leaf",
                v3(0.1, -0.05, 1.1),
                211.0,
                24.0,
                0.3,
                &outline!(fiddle, 0.21, n = 7, wave = 0.05, waves = 5),
                m("leaf_light"),
                droop = 0.22,
                fold = 0.16,
                ribs = 5,
                thick = 0.008
            );
            (vec![o], true, false)
        }
        "fern" => {
            // the Boston fern's first three fronds and a crown, joined as it joins them
            let mut rng = Random::new(96);
            let cols = [m("leaf"), m("leaf_dark"), m("leaf_light")];
            for i in 0..3 {
                let yaw = i as f64 * 40.0 + rng.uniform(-10.0, 10.0);
                let (tilt, length, droop) = (
                    rng.uniform(40.0, 62.0),
                    rng.uniform(0.43, 0.49),
                    rng.uniform(0.92, 1.04),
                );
                cut_leaf!(
                    format!("frond{i}"),
                    (0, 0, 0.26),
                    yaw,
                    tilt,
                    length,
                    &pinnate!(8, 0.14, "lance", lean = 0.5, fill = 0.75),
                    cols[i % 3],
                    droop = droop,
                    fold = 0.12,
                    ribs = 4
                );
            }
            cut_leaf!(
                "crown0",
                (0, 0, 0.26),
                30.0,
                68.0,
                0.28,
                &pinnate!(6, 0.1, "lance", lean = 0.5, fill = 0.75),
                m("leaf_light"),
                droop = 0.5,
                fold = 0.12,
                ribs = 3
            );
            (vec![join_all("fern")], true, true)
        }
        // a face again the other way round, from another corner, the same way; a quad's bow tie, which stays
        "reversed" => {
            let v = [
                [0.0, 0.0, 0.0],
                [0.1, 0.0, 0.0],
                [0.0, 0.1, 0.0],
                [0.2, 0.0, 0.0],
                [0.3, 0.0, 0.0],
                [0.3, 0.1, 0.02],
                [0.2, 0.1, 0.0],
                [0.0, 0.0, 0.1],
                [0.1, 0.0, 0.1],
                [0.0, 0.1, 0.1],
            ];
            let f: [&[u32]; 9] = [
                &[0, 1, 2],
                &[2, 1, 0],
                &[3, 4, 5, 6],
                &[5, 4, 3, 6],
                &[3, 5, 4, 6],
                &[1, 2, 0],
                &[7, 8, 9],
                &[6, 5, 4, 3],
                &[4, 3, 6, 5],
            ];
            (
                vec![raw("reversed", &v, &f, &[m("stalk")], &[])],
                true,
                false,
            )
        }
        // the doubled faces on two materials: the first stays, and a material left with no face has no primitive
        "materials" => {
            let v = [
                [0.0, 0.0, 0.0],
                [0.1, 0.0, 0.0],
                [0.0, 0.1, 0.0],
                [0.2, 0.0, 0.05],
                [0.3, 0.0, 0.05],
                [0.2, 0.1, 0.05],
                [0.0, 0.0, 0.2],
                [0.1, 0.0, 0.2],
                [0.0, 0.1, 0.2],
            ];
            let f: [&[u32]; 6] = [
                &[0, 1, 2],
                &[0, 2, 1],
                &[3, 4, 5],
                &[5, 4, 3],
                &[2, 0, 1],
                &[6, 7, 8],
            ];
            let mats = [m("stalk"), m("body"), m("soil")];
            (
                vec![raw("materials", &v, &f, &mats, &[0, 1, 1, 0, 2, 1])],
                true,
                false,
            )
        }
        "plain" => {
            let v = [
                [-0.1, -0.1, 0.0],
                [0.1, -0.1, 0.0],
                [0.1, 0.1, 0.0],
                [-0.1, 0.1, 0.0],
                [0.0, 0.0, 0.15],
            ];
            let f: [&[u32]; 5] = [
                &[3, 2, 1, 0],
                &[0, 1, 4],
                &[1, 2, 4],
                &[2, 3, 4],
                &[3, 0, 4],
            ];
            (vec![raw("plain", &v, &f, &[m("stalk")], &[])], true, true)
        }
        // a face with a vertex twice (next to itself, or not) and one of two corners go; two points in one place
        // and the triangle of no area on them stay
        "bad" => {
            let v = [
                [0.0, 0.0, 0.0],
                [0.1, 0.0, 0.0],
                [0.0, 0.1, 0.0],
                [0.2, 0.0, 0.0],
                [0.3, 0.0, 0.0],
                [0.3, 0.1, 0.0],
                [0.2, 0.1, 0.0],
                [0.0, 0.0, 0.1],
                [0.1, 0.0, 0.1],
                [0.1, 0.0, 0.1],
                [0.0, 0.1, 0.1],
                [0.4, 0.0, 0.0],
                [0.5, 0.0, 0.0],
                [0.4, 0.1, 0.0],
            ];
            let f: [&[u32]; 8] = [
                &[0, 1, 2],
                &[3, 4, 4, 5],
                &[3, 4, 5, 4],
                &[7, 8, 9, 10],
                &[11, 12, 13],
                &[12, 11, 13],
                &[3, 5, 6],
                &[11, 12],
            ];
            (vec![raw("bad", &v, &f, &[m("stalk")], &[])], false, false)
        }
        // a point with a coordinate that is no number, or endless, is put at the origin
        "nan" => {
            let v = [
                [0.0, 0.0, 0.0],
                [0.1, 0.0, 0.0],
                [0.0, 0.1, 0.0],
                [0.2, 0.0, 0.0],
                [0.3, NAN, 0.0],
                [0.2, 0.1, 0.0],
                [0.4, 0.0, 0.0],
                [0.5, 0.0, 0.0],
                [f64::INFINITY, 0.1, 0.3],
            ];
            let f: [&[u32]; 3] = [&[0, 1, 2], &[3, 4, 5], &[6, 7, 8]];
            (vec![raw("nan", &v, &f, &[m("stalk")], &[])], false, false)
        }
        _ => panic!("{name}: no such case"),
    }
}

#[test]
fn a_whole_mesh_is_left_as_it_is() {
    scene::set_finishes(finishes());
    scene::reset();
    let (objs, _, _) = build("plain");
    let before = objs[0].read(|p| p.mesh.clone());
    let mut mesh = before.clone();
    assert!(!validate::validate(&mut mesh));
    assert_eq!(mesh.loops, before.loops);
    assert_eq!(mesh.faces, before.faces);
}

#[test]
fn what_stays_keeps_what_its_corners_carry() {
    scene::set_finishes(finishes());
    scene::reset();
    let (objs, _, _) = build("materials");
    let mut mesh = objs[0].read(|p| p.mesh.clone());
    let n = mesh.loops.len();
    mesh.faces[3].smooth = true;
    mesh.faces[5].smooth = true;
    mesh.sharp.insert((0, 1));
    mesh.uvs = Some((0..n).map(|l| [l as f32, 0.5]).collect());
    mesh.normals = Some((0..n).map(|l| v3(0, 0, l as f64)).collect());
    mesh.stored = Some((0..n).map(|l| Some([l as i16, 1])).collect());
    mesh.ao = Some(vec![0.25; mesh.verts.len()]);
    let before = mesh.clone();
    assert!(validate::validate(&mut mesh));
    // faces 0, 2 and 5 stay: corners 0..3, 6..9 and 15..18
    let corners: Vec<usize> = (0..3).chain(6..9).chain(15..18).collect();
    assert_eq!(mesh.faces.len(), 3);
    for (f, old) in [0, 2, 5].into_iter().enumerate() {
        let (face, was) = (mesh.faces[f], before.faces[old]);
        assert_eq!((face.start, face.len), (f as u32 * 3, 3));
        assert_eq!((face.mat, face.smooth), (was.mat, was.smooth));
    }
    let pick = |all: &[u32]| corners.iter().map(|&l| all[l]).collect::<Vec<_>>();
    assert_eq!(mesh.loops, pick(&before.loops));
    let uvs = before.uvs.as_ref().unwrap();
    let want: Vec<[f32; 2]> = corners.iter().map(|&l| uvs[l]).collect();
    assert_eq!(mesh.uvs.as_ref().unwrap(), &want);
    let normals = before.normals.as_ref().unwrap();
    let want: Vec<V3> = corners.iter().map(|&l| normals[l]).collect();
    assert_eq!(mesh.normals.as_ref().unwrap(), &want);
    let stored = before.stored.as_ref().unwrap();
    let want: Vec<Option<[i16; 2]>> = corners.iter().map(|&l| stored[l]).collect();
    assert_eq!(mesh.stored.as_ref().unwrap(), &want);
    assert_eq!(mesh.sharp, before.sharp);
    assert_eq!(mesh.ao, before.ao);
    assert_eq!(mesh.verts, before.verts);
    assert_eq!(mesh.mats.len(), 3);
    // a second time there is nothing to do
    assert!(!validate::validate(&mut mesh));
}
