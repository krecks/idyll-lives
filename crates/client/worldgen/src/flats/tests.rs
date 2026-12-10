// Buildings of flats round a stair hall, the flats over a shop and the real storeys
// above an office, each laid out the same whoever lives there, every flat behind its own door off the hall, a
// shell nobody has moved into, and flats the cheapest homes.
use super::*;
use crate::housegen::generate_house;
use crate::housegen::tests::{content, residents, templates};
use crate::housegen_types::GardenSize;
use crate::price::{FLAT_FLOOR, flat_price_parts, price_of};
use client_base::content_types_a::Layer;

fn inside(r: &Rect, x: f64, z: f64) -> bool {
    x >= r.x && z >= r.z && x < r.x + r.w && z < r.z + r.d
}
/// The tiles a thing stands on.
fn tiles(o: &Placement) -> Vec<[f64; 2]> {
    let (fw, fd) = content()
        .object(&o.def)
        .and_then(|d| d.footprint)
        .unwrap_or((1.0, 1.0));
    let (w, d) = if o.rot % 2.0 == 0.0 {
        (fw, fd)
    } else {
        (fd, fw)
    };
    (0..(w * d) as i64)
        .map(|i| [o.x + (i % w as i64) as f64, o.z + (i / w as i64) as f64])
        .collect()
}
fn is_bed(def: &str) -> bool {
    content().object(def).and_then(|o| o.group.as_deref()) == Some("beds")
}
fn slots(def: &str) -> f64 {
    content().object(def).and_then(|o| o.slots).unwrap_or(1.0)
}
/// A flat's layout alone (walls, doors, windows, rooms).
fn layout_of(l: &FlatLayout) -> String {
    js::stringify(&(&l.walls, &l.doors, &l.windows, &l.rooms))
}
fn stairs(t: &Templates) -> String {
    t.r#gen.as_ref().unwrap().stairs.clone()
}

#[test]
fn ids_say_what_they_are() {
    assert_eq!(flats_id(42.0, 3.0, true, true), "flats:42:3:1:p");
    assert_eq!(flats_id(42.0, 2.0, false, false), "flats:42:2:0");
    assert_eq!(storeys_of_id("flats:42:3:1"), 3.0);
    assert_eq!(storeys_of_id(&over_id("shopSmall", 7.0, 2.0)), 2.0);
    assert_eq!(storeys_of_id("gen:small:1"), 1.0);
    assert_eq!(flat_name("Mill Court", 2), "Flat 3, Mill Court");
}

#[test]
fn a_lot_for_a_building_of_flats_as_a_slot_takes_it() {
    let t = templates();
    let mut m = mulberry32(5.0);
    let rand: &mut Rng = &mut || m.next();
    for zone in [FlatsZone::Centre, FlatsZone::Town] {
        for _ in 0..10 {
            let s = flats_for(&t, zone, rand).unwrap();
            let p: Vec<&str> = s.template.split(':').collect();
            assert!(
                p[0] == "flats"
                    && p[1].bytes().all(|b| b.is_ascii_digit())
                    && ["2", "3"].contains(&p[2])
                    && ["0", "1"].contains(&p[3])
                    && (p.len() == 4 || (p.len() == 5 && p[4] == "p")),
                "{}",
                s.template
            );
            let b = flats_template(&t, &s.template, &[]).unwrap();
            assert_eq!([s.w, s.d], [b.lot.width, b.lot.depth]);
            assert_eq!(s.dress, b.look);
            assert_eq!(s.dress.use_, BuildingUse::Flats);
            assert_eq!(s.dress.storeys, storeys_of_id(&s.template));
            // A small house's lot or so: room for its flats, a front strip and a yard.
            assert!(
                (11.0..=23.0).contains(&s.w) && (16.0..=23.0).contains(&s.d),
                "{} × {}",
                s.w,
                s.d
            );
        }
    }
}

#[test]
fn the_same_id_gives_the_same_building() {
    let t = templates();
    let a = js::stringify(&flats_template(&t, "flats:1234:3:1:p", &[]));
    // (Another furnishing, then the first again: generated, not only kept.)
    flats_template(&t, "flats:1234:3:1:p", &[residents("couple")]);
    assert_eq!(
        js::stringify(&flats_template(&t, "flats:1234:3:1:p", &[])),
        a
    );
    assert_eq!(
        js::stringify(&flats_template(&templates(), "flats:1234:3:1:p", &[])),
        a
    );
}

#[test]
fn its_flats_round_the_stair_hall() {
    let t = templates();
    let cfg = t.r#gen.as_ref().unwrap();
    let spec = cfg.flats.as_ref().unwrap();
    let len = content().object(&cfg.stairs).unwrap().footprint.unwrap().1;
    for id in [
        "flats:104729:3:1",
        "flats:209458:2:1:p",
        "flats:314187:3:0",
        "flats:418916:2:0:p",
    ] {
        let b = flats_template(&t, id, &[]).unwrap();
        let parts: Vec<&str> = id.split(':').collect();
        let (storeys, wide, bays) = (js::to_number(parts[2]), parts[3] == "1", parts.len() > 4);
        assert_eq!(b.storeys, storeys);
        assert_eq!(b.shell.len() as f64, b.storeys);
        assert_eq!(
            b.units.len() as f64,
            b.storeys * if wide { 2.0 } else { 1.0 }
        );
        // The lot: the building, a metre each side, a front strip (deep enough for bays with them) and a yard.
        assert_eq!(b.lot.width, b.bx.w + 2.0 * spec.side);
        assert_eq!(b.bx.z, if bays { spec.front_bays } else { spec.front });
        assert!(b.lot.depth - b.bx.z - b.bx.d >= spec.yard[0]);
        // The hall: its street door first on the ground, stairs on every storey but the top.
        assert_eq!(b.front, b.shell[0].doors[0]);
        assert_eq!(b.front.z, b.bx.z);
        assert!(inside(&b.hall, b.front.x, b.front.z));
        for (k, s) in b.shell.iter().enumerate() {
            assert_eq!(
                s.objects.iter().filter(|o| o.def == cfg.stairs).count(),
                if (k as f64) + 1.0 < b.storeys { 1 } else { 0 }
            );
        }
        let sides = if wide { 2 } else { 1 };
        for (i, u) in b.units.iter().enumerate() {
            assert_eq!(u.storey, (i / sides) as f64);
            // Beside the hall, the whole depth of the building.
            assert_eq!((u.rect.z, u.rect.d), (b.hall.z, b.hall.d));
            assert!(u.rect.x + u.rect.w == b.hall.x || u.rect.x == b.hall.x + b.hall.w);
            assert!(u.rect.w >= cfg.classes.get("flat").unwrap().width[0]);
            // Its door off the hall's floor past the flights; one at home behind it.
            assert!(inside(&b.hall, u.door[0], u.door[1]));
            assert!(u.door[1] >= b.hall.z + len + 1.0);
            assert!(inside(&u.rect, u.inside[0].floor(), u.inside[1].floor()));
            assert_eq!(
                (u.inside[0].floor() - u.door[0]).abs() + (u.inside[1].floor() - u.door[1]).abs(),
                1.0
            );
            // Everything in it inside it; a toilet in a bathroom, a sink and a stove in the kitchen.
            for o in &u.layout.objects {
                for [x, z] in tiles(o) {
                    assert!(inside(&u.rect, x, z), "{id}: {} at {x},{z}", o.def);
                }
            }
            let room_of = |def: &str| {
                u.layout
                    .rooms
                    .iter()
                    .find(|r| {
                        u.layout.objects.iter().any(|o| {
                            o.def == def
                                && o.x >= r.x
                                && o.z >= r.z
                                && o.x < r.x + r.w
                                && o.z < r.z + r.d
                        })
                    })
                    .map(|r| r.kind.as_str())
            };
            let toilet = &u
                .layout
                .objects
                .iter()
                .find(|o| o.def.starts_with("toilet"))
                .unwrap()
                .def;
            assert_eq!(room_of(toilet), Some("bathroom"));
            assert!(u.layout.rooms.iter().any(|r| r.kind == "kitchen"));
            // No window to the hall: the wall the flat shares with it.
            let hall_side = if u.rect.x == b.hall.x + b.hall.w {
                u.rect.x
            } else {
                u.rect.x + u.rect.w
            };
            assert!(
                !u.layout
                    .windows
                    .iter()
                    .any(|w| w.axis == Axis::Z && w.x == hall_side)
            );
        }
        // The same plan on every storey (furnished for nobody, the same things too).
        for i in sides..b.units.len() {
            assert_eq!(
                js::stringify(&b.units[i].layout),
                js::stringify(&b.units[i - sides].layout)
            );
        }
        // A letterbox each, kept by its flat, by the street door; the yard's things behind.
        let boxes: Vec<&KeptPlacement> = b.outside.iter().filter(|o| o.unit.is_some()).collect();
        let mut units: Vec<f64> = boxes.iter().map(|o| o.unit.unwrap()).collect();
        units.sort_by(|a, b| a.partial_cmp(b).unwrap());
        assert_eq!(
            units,
            (0..b.units.len()).map(|i| i as f64).collect::<Vec<_>>()
        );
        for o in &boxes {
            assert_eq!(o.p.def, spec.letterbox);
            assert_eq!(o.p.z, b.bx.z - 1.0);
            assert_ne!(o.p.x, b.front.x);
        }
        for o in b.outside.iter().filter(|o| o.unit.is_none()) {
            assert!(o.p.z >= b.bx.z + b.bx.d);
        }
        // Bays for at most half its flats, in the front strip, clear of the path and the letterboxes.
        assert!(b.bays.len() <= b.units.len() / 2);
        if !bays {
            assert!(b.bays.is_empty());
        }
        for bay in &b.bays {
            assert!(bay.unit < b.units.len() as f64);
            assert!(bay.rect.z + bay.rect.d <= b.bx.z);
            assert!(bay.rect.x >= 0.0 && bay.rect.x + bay.rect.w <= b.lot.width);
            assert!(!inside(&bay.rect, b.front.x, b.bx.z - 1.0));
            for o in &boxes {
                assert!(!inside(&bay.rect, o.p.x, o.p.z));
            }
        }
        assert_eq!(b.paths, vec![rect(b.front.x, 0.0, 1.0, b.bx.z)]);
    }
}

#[test]
fn a_flat_is_laid_out_the_same_whoever_lives_there_and_furnished_for_them() {
    let t = templates();
    let id = "flats:523645:2:1";
    let bare = flats_template(&t, id, &[]).unwrap();
    let lived = flats_template(
        &t,
        id,
        &[
            residents("family"),
            residents("couple"),
            residents("shell"),
            None,
        ],
    )
    .unwrap();
    for (i, u) in lived.units.iter().enumerate() {
        assert_eq!(layout_of(&u.layout), layout_of(&bare.units[i].layout));
    }
    // A family's: beds for all four (two to a room if short of bedrooms), a bed for two among them.
    let beds: Vec<&Placement> = lived.units[0]
        .layout
        .objects
        .iter()
        .filter(|o| is_bed(&o.def))
        .collect();
    let places = beds.iter().fold(0.0, |n, o| n + slots(&o.def));
    assert!(places >= 4f64.min(2.0 * lived.units[0].bedrooms));
    assert!(beds.iter().any(|o| slots(&o.def) >= 2.0));
    // A shell: its fittings and lights, nothing loose.
    let shell = &lived.units[2].layout.objects;
    assert!(!shell.iter().any(|o| is_bed(&o.def)));
    assert!(shell.iter().any(|o| o.def.starts_with("toilet")));
    assert!(shell.iter().any(|o| {
        content()
            .object(&o.def)
            .and_then(|d| d.stations.as_ref())
            .is_some_and(|s| s.iter().any(|s| s == "stove"))
    }));
    let loose: Vec<&Placement> = shell
        .iter()
        .filter(|o| {
            ["sofa", "tv", "tableDining4", "fridge"].contains(&o.def.as_str())
                || content().object(&o.def).and_then(|d| d.layer) == Some(Layer::Surface)
        })
        .collect();
    assert!(loose.is_empty(), "{loose:?}");
    assert!(shell.len() < bare.units[2].layout.objects.len());
}

#[test]
fn a_house_nobody_has_moved_into_may_be_a_shell() {
    let t = templates();
    let (cfg, info) = (t.r#gen.as_ref().unwrap(), t.info.as_ref().unwrap());
    let lot = *t.lot_sizes.as_ref().unwrap().get("medium").unwrap();
    let mut seen = 0;
    for seed in 1..=12 {
        let make = |who: Option<&Furnishing>| {
            generate_house(
                cfg,
                info,
                lot,
                t.plot.width,
                "medium",
                seed as f64 * 7919.0,
                t.lamp_tiles.unwrap(),
                t.window_tiles.unwrap(),
                who,
                Some(GardenSize::Roomy),
            )
        };
        let (Some(empty), Some(shell)) = (make(None), make(Some(&Furnishing::Shell))) else {
            continue;
        };
        seen += 1;
        let plan = |h: &crate::town_types::HouseTemplate| {
            js::stringify(&(
                &h.walls,
                &h.doors,
                &h.windows,
                &h.rooms,
                h.upper.as_ref().map(|u| &u.walls),
                h.upper.as_ref().map(|u| &u.doors),
                h.basement.as_ref().map(|b| &b.walls),
                &h.lot,
            ))
        };
        assert_eq!(plan(&shell), plan(&empty));
        let all: Vec<&Placement> = shell
            .objects
            .iter()
            .chain(shell.upper.iter().flat_map(|u| &u.objects))
            .chain(shell.basement.iter().flat_map(|b| &b.objects))
            .collect();
        assert!(!all.iter().any(|o| is_bed(&o.def)));
        assert!(all.iter().any(|o| o.def.starts_with("toilet")));
        // Nothing in the garden: everything indoors (within the walls' box).
        let xs = shell.walls.iter().flat_map(|w| [w[0], w[2]]);
        let zs = shell.walls.iter().flat_map(|w| [w[1], w[3]]);
        let (x0, x1) = (
            xs.clone().fold(f64::INFINITY, f64::min),
            xs.fold(f64::NEG_INFINITY, f64::max),
        );
        let (z0, z1) = (
            zs.clone().fold(f64::INFINITY, f64::min),
            zs.fold(f64::NEG_INFINITY, f64::max),
        );
        for o in &shell.objects {
            assert!(
                o.x >= x0 && o.z >= z0 && o.x < x1 && o.z < z1,
                "{} at {},{}",
                o.def,
                o.x,
                o.z
            );
        }
    }
    assert!(seen > 8);
}

#[test]
fn flats_over_a_shop_a_stair_hall_of_their_own_cut_from_its_ground_floor() {
    let t = templates();
    for place in ["shopSmall", "cafeSmall", "boutique"] {
        for storeys in [2.0, 3.0] {
            let b = flats_template(&t, &over_id(place, 77.0 + storeys, storeys), &[]).unwrap();
            assert_eq!(b.place.as_deref(), Some(place));
            let p = t.parks.iter().find(|q| q.id == place).unwrap();
            let ground = b.ground.as_ref().unwrap();
            // The place keeps its front door; nothing of it stands in the hall.
            assert_eq!(
                ground.doors.as_ref().unwrap()[0],
                p.doors.as_ref().unwrap()[0]
            );
            assert!(inside(&b.hall, b.front.x, b.front.z));
            assert_ne!(b.front.x, p.doors.as_ref().unwrap()[0].x);
            for o in &ground.objects {
                for [x, z] in tiles(o) {
                    assert!(!inside(&b.hall, x, z));
                }
            }
            // A wall between the shop and the hall, the whole depth.
            let side = if b.hall.x == b.bx.x {
                b.hall.x + b.hall.w
            } else {
                b.hall.x
            };
            assert!(
                ground
                    .walls
                    .as_ref()
                    .unwrap()
                    .iter()
                    .any(|&[x0, z0, x1, z1]| x0 == side
                        && x1 == side
                        && z0.min(z1) <= b.bx.z
                        && z0.max(z1) >= b.bx.z + b.bx.d)
            );
            // A flat on every storey above, none on the ground.
            assert_eq!(
                b.units.iter().map(|u| u.storey).collect::<Vec<_>>(),
                (1..storeys as usize).map(|k| k as f64).collect::<Vec<_>>()
            );
            for u in &b.units {
                assert!(inside(&b.hall, u.door[0], u.door[1]));
                assert!(inside(&b.bx, u.rect.x, u.rect.z));
                assert!(inside(
                    &b.bx,
                    u.rect.x + u.rect.w - 1.0,
                    u.rect.z + u.rect.d - 1.0
                ));
            }
            assert_eq!(
                b.outside.iter().filter(|o| o.unit.is_some()).count(),
                b.units.len()
            );
        }
    }
}

#[test]
fn real_storeys_above_an_office_up_stairs_along_a_side_wall() {
    let t = templates();
    let mut m = mulberry32(3.0);
    let id = floors_for(&t, "officeSuite", "office", 3.0, &mut || m.next()).unwrap();
    let p: Vec<&str> = id.split(':').collect();
    assert!(
        p.len() == 5
            && p[0] == "floors"
            && p[1] == "officeSuite"
            && p[2].bytes().all(|b| b.is_ascii_digit())
            && p[3] == "3"
            && p[4] == "office",
        "{id}"
    );
    let f = place_floors(&t, &id).unwrap();
    let stairs = stairs(&t);
    assert_eq!(f.storeys, 3.0);
    assert_eq!(f.floors.len(), 2);
    // The ground's flight, the second on storey 1, none on the top storey.
    assert_eq!(
        f.ground.objects.iter().filter(|o| o.def == stairs).count(),
        1
    );
    assert_eq!(
        f.floors[0]
            .objects
            .iter()
            .filter(|o| o.def == stairs)
            .count(),
        1
    );
    assert_eq!(
        f.floors[1]
            .objects
            .iter()
            .filter(|o| o.def == stairs)
            .count(),
        0
    );
    for floor in &f.floors {
        let kinds: Vec<&str> = floor.rooms.iter().map(|r| r.kind.as_str()).collect();
        assert!(kinds.contains(&"hall") && kinds.contains(&"office"));
        // Desks and chairs at them; a toilet somewhere up there in all.
        assert!(floor.objects.iter().any(|o| o.def == "deskSimple"));
    }
    assert!(
        f.floors
            .iter()
            .any(|floor| floor.objects.iter().any(|o| o.def.starts_with("toilet")))
    );
    // A place with a storey of its own above (the hotel) gets none.
    assert!(place_floors(&t, &floors_id("hotel", 1.0, 2.0, "office")).is_none());
}

#[test]
fn flats_are_the_cheapest_homes() {
    let t = templates();
    let c = content();
    let rates = c.economy.home_price.as_ref().unwrap();
    let price = |def: &str| c.object(def).and_then(|o| o.price).unwrap_or(0.0);
    let mut flats: Vec<f64> = Vec::new();
    for seed in 1..=6 {
        let id = flats_id(
            seed as f64 * 1009.0,
            2.0 + (seed % 2) as f64,
            seed % 3 != 0,
            false,
        );
        let b = flats_template(&t, &id, &[]).unwrap();
        for i in 0..b.units.len() {
            let parts = flat_price_parts(c, &t, &id, i).unwrap();
            assert_eq!(
                parts.land,
                js::round((rates.per_tile * b.lot.width * b.lot.depth) / b.units.len() as f64)
            );
            let floor = b.units[i]
                .layout
                .rooms
                .iter()
                .fold(0.0, |n, r| n + r.w * r.d);
            assert_eq!(
                parts.house,
                js::round(
                    FLAT_FLOOR
                        * rates.per_floor_tile
                        * floor
                        * client_base::pmath::pow(
                            floor / rates.size_ref.unwrap_or(100.0),
                            rates.size_premium.unwrap_or(0.0)
                        )
                )
            );
            flats.push(parts.total);
        }
    }
    assert!(flat_price_parts(c, &t, "flats:1009:3:1", 99).is_none());
    // Cottages on snug lots, the cheapest houses.
    let (cfg, info) = (t.r#gen.as_ref().unwrap(), t.info.as_ref().unwrap());
    let mut cottages: Vec<f64> = Vec::new();
    let mut seed = 1;
    while cottages.len() < 12 && seed < 200 {
        let h = generate_house(
            cfg,
            info,
            *t.lot_sizes.as_ref().unwrap().get("small").unwrap(),
            t.plot.width,
            "small",
            seed as f64 * 31.0,
            t.lamp_tiles.unwrap(),
            t.window_tiles.unwrap(),
            None,
            Some(GardenSize::Snug),
        );
        if let Some(h) = h.filter(|h| h.class.as_deref() == Some("cottage")) {
            let lot = h.lot.unwrap();
            cottages.push(price_of(&price, Some(rates), Some(&h), lot.width, lot.depth).total);
        }
        seed += 1;
    }
    let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len() as f64;
    assert!(mean(&flats) < mean(&cottages));
}

// ---- the sample town file for 20 houses per lot size and 20 buildings of flats, byte for byte ----

/// `{"k":v,...}` from fields already written as JSON, in the golden's key order.
fn obj(fields: &[(&str, String)]) -> String {
    format!(
        "{{{}}}",
        fields
            .iter()
            .map(|(k, v)| format!("{}:{v}", js::stringify(k)))
            .collect::<Vec<_>>()
            .join(",")
    )
}
fn arr(items: impl IntoIterator<Item = String>) -> String {
    format!("[{}]", items.into_iter().collect::<Vec<_>>().join(","))
}
fn j<T: Serialize + ?Sized>(v: &T) -> String {
    js::stringify(v)
}
/// The places to sleep a home of `bedrooms` must have for `who` (short of bedrooms, two share one).
fn sleepers(who: &Furnishing, bedrooms: f64) -> f64 {
    match who {
        Furnishing::Residents(r) => (2.0 * r.couples + r.adults + r.children).min(2.0 * bedrooms),
        Furnishing::Shell => 0.0,
    }
}
/// A floor as the sample stamps it.
struct Stamp<'a> {
    walls: &'a [Wall],
    doors: &'a [Door],
    windows: Option<&'a [Door]>,
    objects: Vec<KeptPlacement>,
    rooms: Option<&'a [PlannedRoom]>,
}
fn stamp<'a>(
    walls: &'a [Wall],
    doors: &'a [Door],
    windows: Option<&'a [Door]>,
    objects: &[Placement],
    rooms: Option<&'a [PlannedRoom]>,
) -> Stamp<'a> {
    Stamp {
        walls,
        doors,
        windows,
        objects: objects
            .iter()
            .map(|p| KeptPlacement {
                p: p.clone(),
                unit: None,
            })
            .collect(),
        rooms,
    }
}
fn room_on(turn: &Turner, r: &PlannedRoom, lift: f64) -> String {
    let at = turn.rect(&rect(r.x, r.z, r.w, r.d));
    obj(&[
        ("kind", j(&r.kind)),
        ("x", j(&at.x)),
        ("z", j(&(at.z + lift))),
        ("w", j(&at.w)),
        ("d", j(&at.d)),
    ])
}
fn kept_on(
    turn: &Turner,
    o: &KeptPlacement,
    lift: f64,
    footprint: &dyn Fn(&str) -> [f64; 2],
) -> String {
    let mut p = turn.place(&o.p, footprint, lift);
    p.plot = o.unit.map(|u| 1.0 + u);
    j(&p)
}
/// One flat of a building, as `buildingTown` takes it.
struct Flat<'a> {
    rect: &'a Rect,
    storey: f64,
    door: [f64; 2],
    inside: [f64; 2],
    entry: [f64; 2],
}
/// A building as a town of its own (`buildingTown`).
#[allow(clippy::too_many_arguments)]
fn building_town(
    lot: Dims,
    facing: u8,
    floors: &[Vec<Stamp>],
    outside: &[KeptPlacement],
    name: &str,
    entry: [f64; 2],
    public: bool,
    kind: &str,
    flats: &[Flat],
    who: &[Option<Furnishing>],
) -> Vec<(&'static str, String)> {
    let turn = turner(0.0, 0.0, lot.width, lot.depth, facing);
    let (w, d) = if facing % 2 == 1 {
        (lot.depth, lot.width)
    } else {
        (lot.width, lot.depth)
    };
    let footprint = |def: &str| {
        content()
            .object(def)
            .and_then(|o| o.footprint)
            .map_or([1.0, 1.0], |(a, b)| [a, b])
    };
    let all: Vec<(&Stamp, f64)> = floors
        .iter()
        .enumerate()
        .flat_map(|(k, list)| list.iter().map(move |f| (f, k as f64 * d)))
        .collect();
    let tile_on = |[x, z]: [f64; 2], lift: f64| {
        let [cx, cz] = turn.point([x + 0.5, z + 0.5]);
        [cx.floor(), cz.floor() + lift]
    };
    let rooms = arr(all.iter().flat_map(|(f, lift)| {
        f.rooms
            .unwrap_or(&[])
            .iter()
            .map(|r| room_on(&turn, r, *lift))
    }));
    let mut objects: Vec<String> = all
        .iter()
        .flat_map(|(f, lift)| {
            f.objects
                .iter()
                .map(|o| kept_on(&turn, o, *lift, &footprint))
        })
        .collect();
    objects.extend(outside.iter().map(|o| kept_on(&turn, o, 0.0, &footprint)));
    let mut plots = vec![obj(&[
        ("name", j(name)),
        ("x", "0".into()),
        ("z", "0".into()),
        ("w", j(&w)),
        ("d", j(&d)),
        ("public", j(&public)),
        ("kind", j(kind)),
        ("entry", j(&turn.point(entry))),
    ])];
    for (i, f) in flats.iter().enumerate() {
        let r = turn.rect(f.rect);
        let [ix, iz] = turn.point(f.inside);
        plots.push(obj(&[
            ("name", j(&flat_name(name, i))),
            ("x", j(&r.x)),
            ("z", j(&r.z)),
            ("w", j(&r.w)),
            ("d", j(&r.d)),
            ("public", "false".into()),
            ("kind", j("flat")),
            ("of", "0".into()),
            ("storey", j(&f.storey)),
            ("entry", j(&turn.point(f.entry))),
            ("door", j(&tile_on(f.door, f.storey * d))),
            ("inside", j(&[ix, iz + f.storey * d])),
        ]));
    }
    let households = who
        .iter()
        .enumerate()
        .filter(|(_, w)| matches!(w, Some(Furnishing::Residents(_))))
        .map(|(i, _)| {
            let mut f = vec![
                ("name", j(&format!("Flat {}", i + 1))),
                ("plot", j(&(1.0 + i as f64))),
            ];
            if i == 0 {
                f.push(("player", "true".into()));
            }
            obj(&f)
        });
    let town = obj(&[
        ("width", j(&w)),
        ("depth", j(&d)),
        ("storeys", j(&(floors.len() as f64))),
        (
            "walls",
            arr(all
                .iter()
                .flat_map(|(f, lift)| f.walls.iter().map(|x| j(&turn.wall(x, *lift))))),
        ),
        (
            "doors",
            arr(all
                .iter()
                .flat_map(|(f, lift)| f.doors.iter().map(|x| j(&turn.edge(x, *lift))))),
        ),
        (
            "windows",
            arr(all.iter().flat_map(|(f, lift)| {
                f.windows
                    .unwrap_or(&[])
                    .iter()
                    .map(|x| j(&turn.edge(x, *lift)))
            })),
        ),
        ("objects", arr(objects)),
        ("plots", arr(plots)),
        ("households", arr(households)),
        ("sims", "[]".into()),
    ]);
    vec![("rooms", rooms), ("town", town)]
}

/// The sample town file, `per_size` houses per lot size and `per_flats` buildings of flats.
fn sample(per_size: usize, per_flats: usize) -> String {
    let t = templates();
    let (cfg, info) = (t.r#gen.as_ref().unwrap(), t.info.as_ref().unwrap());
    let footprint = |def: &str| {
        content()
            .object(def)
            .and_then(|o| o.footprint)
            .map_or([1.0, 1.0], |(a, b)| [a, b])
    };
    let households = ["empty", "couple", "friends", "family", "teenager"];
    let row_class = |label: &str| {
        cfg.classes
            .entries()
            .any(|(_, c)| c.row == Some(true) && c.label == label)
    };
    let mut towns: Vec<String> = Vec::new();
    for (size, lot) in t
        .lot_sizes
        .as_ref()
        .unwrap()
        .entries()
        .filter(|(s, _)| *s != "farm")
    {
        for seed in 1..=per_size {
            let garden = crate::housegen_types::GARDEN_SIZES[seed % 3];
            let (household, who) = (households[seed % 5], residents(households[seed % 5]));
            let Some(h) = generate_house(
                cfg,
                info,
                *lot,
                t.plot.width,
                size,
                seed as f64 * 7919.0,
                content().lamp_tiles,
                content().window_tiles,
                who.as_ref(),
                Some(garden),
            ) else {
                continue;
            };
            let facing = (seed % 4) as u8;
            let Dims { width, depth } = h.lot.unwrap_or(*lot);
            let pad = if row_class(h.class.as_deref().unwrap_or("")) {
                1.0
            } else {
                0.0
            };
            let turn = turner(pad, pad, width, depth, facing);
            let (w, d) = if facing % 2 == 1 {
                (depth + 2.0 * pad, width + 2.0 * pad)
            } else {
                (width + 2.0 * pad, depth + 2.0 * pad)
            };
            let storeys = if h.upper.is_some() { 2.0 } else { 1.0 };
            let floors: Vec<(Stamp, f64)> = [
                Some(stamp(
                    &h.walls,
                    &h.doors,
                    h.windows.as_deref(),
                    &h.objects,
                    h.rooms.as_deref(),
                )),
                h.upper.as_ref().map(|u| {
                    stamp(
                        &u.walls,
                        &u.doors,
                        u.windows.as_deref(),
                        &u.objects,
                        u.rooms.as_deref(),
                    )
                }),
                h.basement.as_ref().map(|b| {
                    stamp(
                        &b.walls,
                        &b.doors,
                        b.windows.as_deref(),
                        &b.objects,
                        b.rooms.as_deref(),
                    )
                }),
            ]
            .into_iter()
            .zip([0.0, d, storeys * d])
            .filter_map(|(f, lift)| f.map(|f| (f, lift)))
            .collect();
            let mut town = vec![("width", j(&w)), ("depth", j(&d)), ("storeys", j(&storeys))];
            if h.basement.is_some() {
                town.push(("basement", "true".into()));
            }
            town.push((
                "walls",
                arr(floors
                    .iter()
                    .flat_map(|(f, lift)| f.walls.iter().map(|x| j(&turn.wall(x, *lift))))),
            ));
            town.push((
                "doors",
                arr(floors
                    .iter()
                    .flat_map(|(f, lift)| f.doors.iter().map(|x| j(&turn.edge(x, *lift))))),
            ));
            town.push((
                "windows",
                arr(floors.iter().flat_map(|(f, lift)| {
                    f.windows
                        .unwrap_or(&[])
                        .iter()
                        .map(|x| j(&turn.edge(x, *lift)))
                })),
            ));
            town.push((
                "objects",
                arr(floors.iter().flat_map(|(f, lift)| {
                    f.objects
                        .iter()
                        .map(|o| j(&turn.place(&o.p, &footprint, *lift)))
                })),
            ));
            town.push((
                "plots",
                arr([obj(&[
                    ("name", j("Home")),
                    ("x", j(&pad)),
                    ("z", j(&pad)),
                    ("w", j(&(w - 2.0 * pad))),
                    ("d", j(&(d - 2.0 * pad))),
                    ("entry", j(&turn.point(h.spawns[0]))),
                ])]),
            ));
            town.push((
                "households",
                r#"[{"name":"Test","plot":0,"player":true}]"#.into(),
            ));
            town.push(("sims", "[]".into()));
            towns.push(obj(&[
                ("size", j(size)),
                ("garden", j(&garden)),
                ("facing", j(&facing)),
                ("seed", j(&(seed as f64 * 7919.0))),
                ("household", j(household)),
                ("name", j(&h.name)),
                ("description", j(&h.description)),
                (
                    "rooms",
                    arr(floors.iter().flat_map(|(f, lift)| {
                        f.rooms
                            .unwrap_or(&[])
                            .iter()
                            .map(|r| room_on(&turn, r, *lift))
                    })),
                ),
                ("town", obj(&town)),
            ]));
        }
    }
    let cycle: Vec<Option<Furnishing>> = ["couple", "friends", "family", "teenager"]
        .iter()
        .map(|w| residents(w))
        .collect();
    let key = |w: &Option<Furnishing>| {
        if matches!(w, Some(Furnishing::Shell)) {
            "shell".to_string()
        } else {
            residents_key(w.as_ref())
        }
    };
    fn unit_floors(b: &FlatsTemplate, k: usize) -> Vec<Stamp<'_>> {
        b.units
            .iter()
            .filter(|u| u.storey == k as f64)
            .map(|u| {
                stamp(
                    &u.layout.walls,
                    &u.layout.doors,
                    Some(&u.layout.windows),
                    &u.layout.objects,
                    Some(&u.layout.rooms),
                )
            })
            .collect()
    }
    let flat_list = |b: &FlatsTemplate| -> Vec<(Rect, f64, [f64; 2], [f64; 2])> {
        b.units
            .iter()
            .map(|u| (u.rect.clone(), u.storey, u.door, u.inside))
            .collect()
    };
    for seed in 1..=per_flats {
        let id = format!(
            "flats:{}:{}:{}{}",
            seed * 104729,
            2 + seed % 2,
            (seed >> 1) % 2,
            if (seed >> 2) % 2 == 1 { ":p" } else { "" }
        );
        let bare = flats_template(&t, &id, &[]).unwrap();
        let n = bare.units.len();
        let who: Vec<Option<Furnishing>> = (0..n)
            .map(|i| {
                if seed % 3 == 0 && i == n - 1 {
                    Some(Furnishing::Shell)
                } else {
                    cycle[(seed + i) % 4].clone()
                }
            })
            .collect();
        let b = flats_template(&t, &id, &who).unwrap();
        let floors: Vec<Vec<Stamp>> = b
            .shell
            .iter()
            .enumerate()
            .map(|(k, s)| {
                std::iter::once(stamp(
                    &s.walls,
                    &s.doors,
                    Some(&s.windows),
                    &s.objects,
                    Some(&s.rooms),
                ))
                .chain(unit_floors(&b, k))
                .collect()
            })
            .collect();
        let list = flat_list(&b);
        let flats: Vec<Flat> = list
            .iter()
            .map(|(r, storey, door, inside)| Flat {
                rect: r,
                storey: *storey,
                door: *door,
                inside: *inside,
                entry: b.entry,
            })
            .collect();
        let facing = (seed % 4) as u8;
        let made = building_town(
            b.lot, facing, &floors, &b.outside, &b.name, b.entry, false, "flats", &flats, &who,
        );
        let needs = arr(b.units.iter().enumerate().map(|(i, u)| {
            obj(&[
                ("plot", j(&(1.0 + i as f64))),
                (
                    "need",
                    j(&who[i].as_ref().map_or(0.0, |w| sleepers(w, u.bedrooms))),
                ),
            ])
        }));
        let mut fields = vec![
            ("kind", j("flats")),
            ("size", j("flats")),
            ("facing", j(&facing)),
            ("seed", j(&((seed * 104729) as f64))),
            (
                "household",
                j(&who.iter().map(key).collect::<Vec<_>>().join(" ")),
            ),
            ("name", j(&b.name)),
            ("description", j(&b.description)),
            ("flats", needs),
        ];
        fields.extend(made);
        towns.push(obj(&fields));
    }
    for place in [
        "shopSmall",
        "shopGoods",
        "cafeSmall",
        "restaurant",
        "boutique",
        "villageShop",
        "farmShop",
    ] {
        for storeys in [2usize, 3] {
            for seed in 1..=2usize {
                let id = over_id(place, (seed * 7919 + storeys) as f64, storeys as f64);
                let Some(bare) = flats_template(&t, &id, &[]) else {
                    continue;
                };
                let who: Vec<Option<Furnishing>> = (0..bare.units.len())
                    .map(|i| cycle[(seed + i + storeys) % 4].clone())
                    .collect();
                let b = flats_template(&t, &id, &who).unwrap();
                let ground = b.ground.as_ref().unwrap();
                let floors: Vec<Vec<Stamp>> = b
                    .shell
                    .iter()
                    .enumerate()
                    .map(|(k, s)| {
                        let mut list = Vec::new();
                        if k == 0 {
                            list.push(stamp(
                                ground.walls.as_deref().unwrap_or(&[]),
                                ground.doors.as_deref().unwrap_or(&[]),
                                ground.windows.as_deref(),
                                &ground.objects,
                                None,
                            ));
                        }
                        list.push(stamp(
                            &s.walls,
                            &s.doors,
                            Some(&s.windows),
                            &s.objects,
                            Some(&s.rooms),
                        ));
                        list.extend(unit_floors(&b, k));
                        list
                    })
                    .collect();
                let list = flat_list(&b);
                let flats: Vec<Flat> = list
                    .iter()
                    .map(|(r, storey, door, inside)| Flat {
                        rect: r,
                        storey: *storey,
                        door: *door,
                        inside: *inside,
                        entry: b.entry,
                    })
                    .collect();
                let facing = ((seed + storeys) % 4) as u8;
                let entry = ground.entry.unwrap_or([b.lot.width / 2.0, 1.5]);
                let made = building_town(
                    b.lot,
                    facing,
                    &floors,
                    &b.outside,
                    &ground.name,
                    entry,
                    true,
                    "shop",
                    &flats,
                    &who,
                );
                let needs = arr(b.units.iter().enumerate().map(|(i, u)| {
                    obj(&[
                        ("plot", j(&(1.0 + i as f64))),
                        ("need", j(&sleepers(who[i].as_ref().unwrap(), u.bedrooms))),
                    ])
                }));
                let mut fields = vec![
                    ("kind", j("flats")),
                    ("ground", j("place")),
                    ("size", j(place)),
                    ("facing", j(&facing)),
                    ("seed", j(&((seed * 7919 + storeys) as f64))),
                    (
                        "household",
                        j(&who
                            .iter()
                            .map(|w| residents_key(w.as_ref()))
                            .collect::<Vec<_>>()
                            .join(" ")),
                    ),
                    ("name", j(&ground.name)),
                    ("description", j(&b.description)),
                    ("flats", needs),
                ];
                fields.extend(made);
                towns.push(obj(&fields));
            }
        }
    }
    let floors_list: [(&str, &str); 14] = [
        ("officeSuite", "office"),
        ("bank", "office"),
        ("newspaper", "office"),
        ("solicitors", "office"),
        ("police", "office"),
        ("medical", "office"),
        ("works", "office"),
        ("armyReserve", "office"),
        ("fireStation", "workshop"),
        ("garage", "workshop"),
        ("workshopUnit", "workshop"),
        ("studios", "workshop"),
        ("builders", "workshop"),
        ("parishHall", "hall"),
    ];
    for (place, use_) in floors_list {
        for storeys in [2usize, 3] {
            let id = floors_id(place, (7919 + storeys) as f64, storeys as f64, use_);
            let Some(b) = place_floors(&t, &id) else {
                continue;
            };
            let g = &b.ground;
            let mut floors: Vec<Vec<Stamp>> = vec![vec![stamp(
                g.walls.as_deref().unwrap_or(&[]),
                g.doors.as_deref().unwrap_or(&[]),
                g.windows.as_deref(),
                &g.objects,
                None,
            )]];
            floors.extend(b.floors.iter().map(|f| {
                vec![stamp(
                    &f.walls,
                    &f.doors,
                    Some(&f.windows),
                    &f.objects,
                    Some(&f.rooms),
                )]
            }));
            let lot = g.lot.unwrap_or(t.plot);
            let facing = (storeys % 4) as u8;
            let made = building_town(
                lot,
                facing,
                &floors,
                &[],
                &g.name,
                g.entry.unwrap_or([lot.width / 2.0, 1.5]),
                true,
                "shop",
                &[],
                &[],
            );
            let mut fields = vec![
                ("kind", j("place")),
                ("ground", j("place")),
                ("size", j(place)),
                ("facing", j(&facing)),
                ("seed", j(&((7919 + storeys) as f64))),
                ("household", j(use_)),
                ("name", j(&g.name)),
                (
                    "description",
                    j(&format!(
                        "{} with {} real storey{} above it",
                        g.name,
                        storeys - 1,
                        if storeys > 2 { "s" } else { "" }
                    )),
                ),
            ];
            fields.extend(made);
            towns.push(obj(&fields));
        }
    }
    arr(towns)
}

// The sample town file for 20 seeds (houses on every lot size, buildings of flats, flats over places, places with
// floors above), byte for byte.
#[test]
fn the_sample_towns_match_the_goldens() {
    let want = &crate::housegen::tests::goldens()["sample"];
    let got = sample(
        want["houses"].as_u64().unwrap() as usize,
        want["flats"].as_u64().unwrap() as usize,
    );
    let length = got.encode_utf16().count();
    crate::bless::check("length", length.into(), &want["length"]);
    crate::bless::check(
        "hash",
        crate::housegen::tests::fnv(&got).into(),
        &want["hash"],
    );
    crate::bless::done();
}

#[test]
fn the_cache_hands_back_the_same_floors_for_one_id() {
    let t = templates();
    let id = floors_id("officeSuite", 1.0, 3.0, "office");
    let made = cache::place_floors(&t, &id);
    assert!(made.is_some());
    assert_eq!(made, place_floors(&t, &id));
    assert!(cache::place_floors(&t, "flats:1:2:0").is_none());
}
