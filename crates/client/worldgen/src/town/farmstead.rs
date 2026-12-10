//! A farm's yard: its barn, farmyard things and the fields round them.

use super::*;

/// What a farm's fields grow: two or three of these, a pair of rows each in turn.
const CROPS: [&str; 5] = [
    "garden.vegPatch",
    "garden.pumpkins",
    "garden.sunflowers",
    "garden.strawberries",
    "garden.tomatoes",
];
/// The farmyard behind a farmhouse round its barn, biggest first: [object, fewest, most, turned (rot) or None: any way].
const FARMYARD: [(&str, f64, f64, Option<f64>); 6] = [
    ("farm.silo", 1.0, 1.0, Some(2.0)),
    ("farm.tractor", 0.0, 1.0, None),
    ("farm.coop", 1.0, 1.0, Some(2.0)),
    ("farm.trough", 1.0, 1.0, None),
    ("farm.hayStack", 1.0, 2.0, None),
    ("farm.hayBale", 2.0, 4.0, None),
];
/// A farm's barn (m inside its walls).
const BARN: Dims = Dims {
    width: 8.0,
    depth: 7.0,
};

/// A farm lot's fields and farmyard (plot coordinates, street at z = 0), round a farmhouse that stands as on a large
/// lot: a field of crops in rows beside the house, a fallow field with hay behind it, and a yard behind the house
/// with its barn at the back and the silo, coop and the rest round it.
pub(super) fn farmstead(
    content: &Content,
    t: &Templates,
    slot: &PlotSlot,
    rand: &mut Rand,
) -> Farm {
    let footprint = footprint_in(content);
    let has = |def: &str| content.object(def).is_some();
    let Dims {
        width: pw,
        depth: pd,
    } = slot_dims(t, slot);
    let template = house_template(t, &slot.template, None);
    // The farmhouse's own lot (a fixed layout's: a large one).
    let large = template
        .as_ref()
        .and_then(|h| h.lot)
        .unwrap_or_else(|| lot_dims(t, Some(LotSize::Large)));
    let drive = template
        .as_ref()
        .and_then(|h| driveway(&on_lot(t, h, slot, &footprint), pw, pd, &footprint));
    let east = large
        .width
        .max(drive.as_ref().map_or(0.0, |d| d.x + d.w))
        .ceil()
        + 1.0;
    let mut objects: Vec<Placement> = Vec::new();
    let mut taken: Vec<Rect> = Vec::new();
    let free = |taken: &[Rect], r: &Rect| {
        !taken.iter().any(|o| {
            r.x < o.x + o.w + 1.0
                && r.x + r.w + 1.0 > o.x
                && r.z < o.z + o.d + 1.0
                && r.z + r.d + 1.0 > o.z
        })
    };
    let put = |objects: &mut Vec<Placement>,
               taken: &mut Vec<Rect>,
               def: &str,
               x: f64,
               z: f64,
               rot: f64| {
        let [fw, fd] = footprint(def);
        let (w, d) = if rot % 2.0 == 0.0 { (fw, fd) } else { (fd, fw) };
        objects.push(Placement {
            def: def.to_string(),
            x,
            z,
            rot,
            turn: None,
            offset: None,
            plot: None,
        });
        taken.push(rect(x, z, w, d));
    };

    // Crops beside the house.
    let have: Vec<&str> = CROPS.iter().copied().filter(|d| has(d)).collect();
    let mut crops = shuffled(&have, rand);
    crops.truncate(2 + (rand() * 2.0).floor() as usize);
    // An odd number of tiles across, so its rows of crops line up with the furrows the renderer draws.
    let across = pw - 1.0 - east;
    let crop_field = rect(
        east + 1.0 - across % 2.0,
        2.0,
        across - 1.0 + across % 2.0,
        22f64.min((pd * 0.5).floor()),
    );
    let fallow_z = crop_field.z + crop_field.d + 2.0;
    let fallow = rect(east, fallow_z, crop_field.w, pd - 2.0 - fallow_z);
    if !crops.is_empty() && crop_field.w >= 3.0 {
        // A scarecrow in one of the rows, halfway back.
        let rows = ((crop_field.w - 1.0) / 2.0).floor();
        let scarecrow = has("farm.scarecrow").then(|| {
            (
                crop_field.x + 1.0 + 2.0 * (rand() * rows).floor(),
                crop_field.z + (crop_field.d / 2.0).floor(),
            )
        });
        let (mut i, mut x) = (0usize, crop_field.x + 1.0);
        while x < crop_field.x + crop_field.w - 1.0 {
            let crop = crops[(i / 2) % crops.len()];
            let mut z = crop_field.z + 1.0;
            while z < crop_field.z + crop_field.d - 1.0 {
                if scarecrow == Some((x, z)) {
                    put(&mut objects, &mut taken, "farm.scarecrow", x, z, 2.0);
                } else {
                    put(
                        &mut objects,
                        &mut taken,
                        crop,
                        x,
                        z,
                        if i % 2 == 0 { 1.0 } else { 3.0 },
                    );
                }
                z += 1.0;
            }
            i += 1;
            x += 2.0;
        }
    }
    // Hay on the fallow field.
    let [bw, bd] = footprint("farm.hayBale");
    if has("farm.hayBale") && fallow.d >= bd + 2.0 {
        let n = 3.0 + (rand() * 4.0).floor();
        let mut k = 0.0;
        while k < n {
            let x = fallow.x + 1.0 + (rand() * 1f64.max(fallow.w - 1.0 - bw)).floor();
            let z = fallow.z + 1.0 + (rand() * 1f64.max(fallow.d - 1.0 - bd)).floor();
            if free(&taken, &rect(x, z, bw, bd)) {
                let rot = (rand() * 4.0).floor();
                put(&mut objects, &mut taken, "farm.hayBale", x, z, rot);
            }
            k += 1.0;
        }
    }

    // The farmyard behind the house: its barn at the back, in the middle, its door to the yard.
    let yard = rect(1.0, large.depth + 1.0, east - 2.0, pd - large.depth - 2.0);
    let mut barn = None;
    if yard.w >= BARN.width + 2.0 && yard.d >= BARN.depth + 3.0 {
        let (bx, bz) = (
            yard.x + ((yard.w - BARN.width) / 2.0).floor(),
            yard.z + yard.d - BARN.depth,
        );
        let (x1, z1) = (bx + BARN.width, bz + BARN.depth);
        let door = bx + (BARN.width / 2.0).floor() - 1.0;
        let edge = |x: f64, z: f64, axis: Axis| Door { x, z, axis };
        barn = Some(Barn {
            walls: vec![
                [bx, bz, x1, bz],
                [bx, z1, x1, z1],
                [bx, bz, bx, z1],
                [x1, bz, x1, z1],
            ],
            doors: vec![edge(door, bz, Axis::X), edge(door + 1.0, bz, Axis::X)],
            windows: vec![
                edge(bx, bz + (BARN.depth / 2.0).floor(), Axis::Z),
                edge(x1, bz + (BARN.depth / 2.0).floor(), Axis::Z),
            ],
        });
        taken.push(rect(bx - 1.0, bz - 2.0, BARN.width + 2.0, BARN.depth + 2.0));
    }
    for (def, fewest, most, turned) in FARMYARD {
        if !has(def) {
            continue;
        }
        let n = fewest + (rand() * (most - fewest + 1.0)).floor();
        let mut k = 0.0;
        while k < n {
            for _ in 0..40 {
                let rot = turned.unwrap_or_else(|| (rand() * 4.0).floor());
                let [fw, fd] = footprint(def);
                let (w, d) = if rot % 2.0 == 0.0 { (fw, fd) } else { (fd, fw) };
                if w > yard.w || d > yard.d {
                    break;
                }
                let x = yard.x + (rand() * (yard.w - w + 1.0)).floor();
                // Big buildings stand at the back of the yard, facing the house.
                let z = if turned == Some(2.0) {
                    yard.z + yard.d - d
                } else {
                    yard.z + (rand() * (yard.d - d + 1.0)).floor()
                };
                if !free(&taken, &rect(x, z, w, d)) {
                    continue;
                }
                put(&mut objects, &mut taken, def, x, z, rot);
                break;
            }
            k += 1.0;
        }
    }
    let mut fields = vec![crop_field];
    if fallow.d >= 3.0 {
        fields.push(fallow);
    }
    Farm {
        objects,
        fields,
        barn,
    }
}
