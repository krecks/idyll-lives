//! Town buildings: a lot's building closed and a far lot's house fitted to the
//! unit meshes, their lights by the hour, and the unit meshes' faces facing out.

use crate::geometry::{Indices, MeshOptions};
use crate::house::FarPart;
use crate::street::town_buildings::*;
use client_base::protocol_town::{BuildingUse, Hours, LotLook, RoofShape};

fn flat(_: f64, _: f64) -> f64 {
    0.0
}
fn look(u: BuildingUse, roof: RoofShape, n: f64) -> LotLook {
    LotLook {
        use_: u,
        storeys: 2.0,
        roof,
        look: n,
    }
}
fn part(b: [f64; 4], to: f64, rise: f64) -> FarPart {
    FarPart {
        r#box: b,
        from: 0.0,
        to,
        rise,
        wall: None,
    }
}
fn close(a: f64, b: f64, digits: i32) {
    assert!((a - b).abs() < 10f64.powi(-digits) / 2.0, "{a} vs {b}");
}
fn house(shape: RoofKind, parts: Vec<FarPart>, pad: f64, storeys: f64) -> TownLotHouse {
    TownLotHouse {
        id: 3.0,
        chunk: 0.0,
        r#box: [10.0, 20.0, 18.0, 30.0],
        storeys,
        wall: "#ECE6D8".into(),
        roof: "#5C626A".into(),
        shape,
        parts,
        pad,
        look: None,
        hours: None,
        flats: false,
        tower_end: None,
    }
}
fn hours() -> Hours {
    Hours {
        open: 540.0,
        close: 1080.0,
        days: 127.0,
    }
}

#[test]
fn its_walls_box_exactly_along_its_longer_side_from_under_the_ground_to_its_real_storeys() {
    let t = lot_look_building(
        [94.0, 46.0, 106.0, 54.0],
        &look(BuildingUse::House, RoofShape::Gable, 3.0),
        2.0,
        2.0,
        &|_, _| 1.5,
        None,
        false,
    );
    assert_eq!(
        [t.cx, t.cz, t.w, t.d, t.ux, t.uz],
        [100.0, 50.0, 12.0, 8.0, 1.0, 0.0]
    );
    assert_eq!(t.floor, 2.0);
    assert!(t.base < 1.5);
    assert_eq!(t.top, 8.0);
    close(
        t.rise,
        4.0 * (34f64 * std::f64::consts::PI / 180.0).tan(),
        6,
    );
    let hip = lot_look_building(
        [0.0, 0.0, 6.0, 14.0],
        &look(
            BuildingUse::Flats,
            RoofShape::Hip,
            PALETTE.len() as f64 * 2.0 + 1.0,
        ),
        3.0,
        0.0,
        &flat,
        None,
        false,
    );
    assert_eq!([hip.w, hip.d, hip.ux, hip.uz], [14.0, 6.0, 0.0, 1.0]);
    let roof = lot_look_building(
        [0.0, 0.0, 6.0, 14.0],
        &look(BuildingUse::Flats, RoofShape::Flat, 3.0),
        3.0,
        0.0,
        &flat,
        None,
        false,
    );
    assert!(roof.rise < 1.0);
    assert_eq!(roof.top, 9.0);
}

#[test]
fn never_taller_than_its_real_storeys_whatever_its_look_says_and_at_most_the_worlds_three() {
    assert_eq!(
        lot_look_building(
            [0.0, 0.0, 10.0, 8.0],
            &LotLook {
                storeys: 3.0,
                ..look(BuildingUse::Shop, RoofShape::Gable, 3.0)
            },
            1.0,
            0.0,
            &flat,
            None,
            false
        )
        .top,
        3.0
    );
    assert_eq!(
        lot_look_building(
            [0.0, 0.0, 10.0, 8.0],
            &look(BuildingUse::Office, RoofShape::Flat, 3.0),
            4.0,
            0.0,
            &flat,
            None,
            false
        )
        .top,
        MOST_STOREYS * 3.0
    );
    assert_eq!(
        lot_look_building(
            [0.0, 0.0, 10.0, 8.0],
            &look(BuildingUse::Office, RoofShape::Flat, 3.0),
            0.0,
            0.0,
            &flat,
            None,
            false
        )
        .top,
        3.0
    );
}

#[test]
fn the_same_footprint_the_same_colours_wherever_its_lot_is_listed_a_pitched_roof_toned_down() {
    let a = lot_look_building(
        [0.0, 0.0, 10.0, 6.0],
        &look(BuildingUse::House, RoofShape::Gable, 0.0),
        1.0,
        0.0,
        &flat,
        None,
        false,
    );
    assert_eq!(
        lot_look_building(
            [0.0, 0.0, 10.0, 6.0],
            &look(BuildingUse::House, RoofShape::Gable, 0.0),
            1.0,
            0.0,
            &flat,
            None,
            false
        ),
        a
    );
    assert_ne!(
        lot_look_building(
            [20.0, 0.0, 30.0, 6.0],
            &look(BuildingUse::House, RoofShape::Gable, 0.0),
            1.0,
            0.0,
            &flat,
            None,
            false
        )
        .wall,
        a.wall
    );
    let palette = i64::from_str_radix(&PALETTE[0].1[1..3], 16).unwrap() as f64 / 255.0;
    let paint = a.paint.unwrap();
    assert!(paint.1[0] < palette * 0.85);
    assert!(paint.1[0] > palette * 0.6);
    assert!(a.roof_color[0] < paint.1[0]);
}

#[test]
fn a_far_lots_house_keeps_its_own_look_and_box() {
    let t = &lot_building(
        &house(
            RoofKind::Hip,
            vec![part([10.0, 20.0, 18.0, 30.0], 6.0, 2.4)],
            0.0,
            2.0,
        ),
        &flat,
        true,
    )[0];
    assert_eq!(
        [t.cx, t.cz, t.w, t.d, t.top, t.rise],
        [14.0, 25.0, 10.0, 8.0, 6.0, 2.4]
    );
    assert_eq!(t.roof, RoofKind::Hip);
    assert_eq!(t.uz, 1.0);
}

#[test]
fn lit_in_place_as_someone_gets_up_or_goes_to_bed_as_built_so_its_garage_never() {
    let h = house(
        RoofKind::Gable,
        vec![
            part([10.0, 20.0, 16.0, 30.0], 6.0, 2.4),
            FarPart {
                wall: Some("#808080".into()),
                ..part([16.0, 20.0, 18.0, 26.0], 3.0, 0.5)
            },
        ],
        0.0,
        2.0,
    );
    let mut parts = lot_building(&h, &flat, false);
    lot_up(&mut parts, true);
    assert_eq!(parts, lot_building(&h, &flat, true));
    assert_eq!(parts[1].lit, 0.0);
    lot_up(&mut parts, false);
    assert_eq!(parts, lot_building(&h, &flat, false));
}

#[test]
fn on_a_hill_stands_on_its_pad_its_walls_from_under_its_lowest_corner() {
    let slope = |x: f64, _z: f64| x * 0.5;
    let t = &lot_building(
        &house(
            RoofKind::Hip,
            vec![part([10.0, 20.0, 18.0, 30.0], 6.0, 2.4)],
            7.2,
            2.0,
        ),
        &slope,
        true,
    )[0];
    assert_eq!(t.floor, 7.2);
    close(t.top, 13.2, 6);
    close(t.base, 5.0 - 0.4, 6);
    let cut = &lot_building(
        &house(
            RoofKind::Gable,
            vec![part([10.0, 20.0, 18.0, 30.0], 3.0, 2.0)],
            4.0,
            1.0,
        ),
        &slope,
        true,
    )[0];
    assert_eq!([cut.floor, cut.top], [4.0, 7.0]);
    close(cut.base, 4.0 - 0.4, 6);
}

#[test]
fn with_a_look_drawn_from_it_as_tall_as_its_real_storeys_lit_by_its_hours() {
    let b = [42.93, 4.93, 53.07, 14.07];
    let h = TownLotHouse {
        id: 2.0,
        chunk: 0.0,
        r#box: b,
        storeys: 1.0,
        wall: "#ffffff".into(),
        roof: "#000000".into(),
        shape: RoofKind::Gable,
        parts: vec![part(b, 3.0, 2.0)],
        pad: 0.0,
        look: None,
        hours: None,
        flats: false,
        tower_end: None,
    };
    let plain = &lot_building(&h, &flat, true)[0];
    close(plain.top, 3.0, 6);
    let church = lot_building(
        &TownLotHouse {
            storeys: 2.0,
            look: Some(LotLook {
                use_: BuildingUse::Church,
                storeys: 2.0,
                roof: RoofShape::Gable,
                look: 0.0,
            }),
            hours: Some(hours()),
            ..h.clone()
        },
        &flat,
        true,
    );
    let (t, tower) = (&church[0], &church[1]);
    close(t.top, 6.0, 6);
    assert_eq!(
        (t.roof, t.style),
        (RoofKind::Gable, style(BuildingUse::Church).0)
    );
    assert_eq!(tower.roof, RoofKind::Spire);
    assert!(tower.top > t.top + t.rise);
    assert_eq!(lit_at(t, 600.0, 0.0, None), t.lit);
    assert!(lit_at(t, 1200.0, 0.0, None) < t.lit);
    assert_ne!(t.wall, plain.wall);
    let flats = &lot_building(
        &TownLotHouse {
            storeys: 2.0,
            look: Some(LotLook {
                use_: BuildingUse::Flats,
                storeys: 2.0,
                roof: RoofShape::Flat,
                look: 1.0,
            }),
            ..h.clone()
        },
        &flat,
        true,
    )[0];
    assert_eq!(
        (flats.home, flats.style),
        (true, style(BuildingUse::Flats).0)
    );
    let mixed = &lot_building(
        &TownLotHouse {
            storeys: 2.0,
            look: Some(LotLook {
                use_: BuildingUse::Shop,
                storeys: 2.0,
                roof: RoofShape::Flat,
                look: 1.0,
            }),
            hours: Some(hours()),
            flats: true,
            ..h.clone()
        },
        &flat,
        true,
    )[0];
    assert!(mixed.flats);
    close(
        lit_at(mixed, 20.0 * 60.0, 0.0, None),
        style(BuildingUse::Flats).1,
        2,
    );
    assert!(lit_at(mixed, 3.0 * 60.0, 0.0, None) < style(BuildingUse::Flats).1 * 0.2);
    assert!(
        !lot_building(
            &TownLotHouse {
                look: Some(LotLook {
                    use_: BuildingUse::Shop,
                    storeys: 1.0,
                    roof: RoofShape::Flat,
                    look: 1.0
                }),
                flats: true,
                ..h
            },
            &flat,
            true
        )[0]
        .flats
    );
}

#[test]
fn lights_go_by_the_life_there() {
    assert_eq!(home_lights(20.0 * 60.0), 1.0);
    assert!(home_lights(23.0 * 60.0) < 0.8);
    close(home_lights(24.0 * 60.0 + 30.0), 0.15, 2);
    close(home_lights(3.0 * 60.0), 0.15, 2);
    close(home_lights(8.0 * 60.0), 0.7, 2);
    let mut last = 1.0;
    let mut m = 22.0 * 60.0;
    while m <= 24.0 * 60.0 + 30.0 {
        assert!(home_lights(m) <= last);
        last = home_lights(m);
        m += 10.0;
    }
    let shop_hours = Hours {
        open: 540.0,
        close: 1080.0,
        days: 0b0111111 as f64,
    };
    let s = lot_look_building(
        [0.0, 0.0, 10.0, 6.0],
        &look(BuildingUse::Shop, RoofShape::Gable, 3.0),
        2.0,
        0.0,
        &flat,
        Some(&shop_hours),
        false,
    );
    assert_eq!(s.hours, Some(shop_hours));
    assert_eq!(lit_at(&s, 17.0 * 60.0, 0.0, None), s.lit);
    assert!(lit_at(&s, 20.0 * 60.0, 0.0, None) < s.lit * 0.1);
    assert!(lit_at(&s, 12.0 * 60.0, 6.0, None) < s.lit * 0.1);
    let mut pub_ = s.clone();
    (pub_.lit, pub_.home, pub_.flats, pub_.hours) = (
        0.9,
        false,
        false,
        Some(Hours {
            open: 1020.0,
            close: 60.0,
            days: 0b0010000 as f64,
        }),
    );
    assert_eq!(lit_at(&pub_, 23.0 * 60.0, 4.0, None), 0.9);
    assert_eq!(lit_at(&pub_, 30.0, 5.0, None), 0.9);
    assert!(lit_at(&pub_, 120.0, 5.0, None) < 0.1);
    assert!(lit_at(&pub_, 23.0 * 60.0, 5.0, None) < 0.1);
    let home = lot_look_building(
        [0.0, 0.0, 10.0, 6.0],
        &look(BuildingUse::Flats, RoofShape::Gable, 3.0),
        2.0,
        0.0,
        &flat,
        None,
        false,
    );
    assert!(home.home);
    assert_eq!(lit_at(&home, 20.0 * 60.0, 0.0, None), home.lit);
    close(lit_at(&home, 2.0 * 60.0, 0.0, None), home.lit * 0.15, 2);
    let hall = lot_look_building(
        [0.0, 0.0, 10.0, 6.0],
        &look(BuildingUse::Hall, RoofShape::Gable, 3.0),
        2.0,
        0.0,
        &flat,
        None,
        false,
    );
    assert_eq!(lit_at(&hall, 2.0 * 60.0, 0.0, None), hall.lit);
    let lot = house(
        RoofKind::Hip,
        vec![part([10.0, 20.0, 18.0, 30.0], 6.0, 2.4)],
        0.0,
        2.0,
    );
    assert!(lot_building(&lot, &flat, true)[0].lit > 0.3);
    assert_eq!(lot_building(&lot, &flat, false)[0].lit, 0.0);
}

#[test]
fn every_unit_meshs_faces_face_out_from_its_middle() {
    let u = unit_meshes();
    for g in [&u.walls, &u.gable, &u.hip, &u.flat, &u.mansard, &u.spire] {
        let d = g.mesh_data(MeshOptions::default());
        let idx: Vec<usize> = match &d.indices {
            Indices::U16(i) => i.iter().map(|v| *v as usize).collect(),
            Indices::U32(i) => i.iter().map(|v| *v as usize).collect(),
        };
        let p = &d.positions;
        for t in idx.chunks(3) {
            let (a, b, c) = (t[0], t[1], t[2]);
            let e1 = [
                p[a * 3] - p[b * 3],
                p[a * 3 + 1] - p[b * 3 + 1],
                p[a * 3 + 2] - p[b * 3 + 2],
            ];
            let e2 = [
                p[c * 3] - p[b * 3],
                p[c * 3 + 1] - p[b * 3 + 1],
                p[c * 3 + 2] - p[b * 3 + 2],
            ];
            let n = [
                e1[1] * e2[2] - e1[2] * e2[1],
                e1[2] * e2[0] - e1[0] * e2[2],
                e1[0] * e2[1] - e1[1] * e2[0],
            ];
            let vn = [d.normals[a * 3], d.normals[a * 3 + 1], d.normals[a * 3 + 2]];
            assert!(n[0] * vn[0] + n[1] * vn[1] + n[2] * vn[2] >= 0.0);
        }
        assert!(idx.len() / 3 < 80);
    }
}
