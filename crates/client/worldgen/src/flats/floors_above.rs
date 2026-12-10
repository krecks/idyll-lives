//! The floors above a place, laid over its walls.

use super::*;

/// Place `place` with real storeys above it: stairs along the side wall where they cost the ground floor least
/// (climbing away from the street from a foot at the front wall; a second flight beside them from storey 1 in a
/// building of three), a hall two tiles wide over them the whole depth on every storey above, and rooms off it
/// furnished as a `use`'s.
pub(super) fn floors_above(
    t: &Templates,
    id: &str,
    place: &str,
    seed: f64,
    storeys: f64,
    use_: &str,
) -> Option<PlaceFloors> {
    let (cfg, info) = (t.r#gen.as_ref()?, t.info.as_ref()?);
    let (p, bx) = place_layout(t, place)?;
    if !(2.0..=3.0).contains(&storeys) {
        return None;
    }
    let len = stair_len(cfg, info);
    if bx.w < 7.0 || bx.d < len + 3.0 {
        return None;
    }
    let walls = unit_edges(p.walls.iter().flatten());
    struct Choice {
        left: bool,
        inner: f64,
        flight: Placement,
        ground: PublicTemplate,
        lost: f64,
    }
    let mut options: Vec<Choice> = Vec::new();
    for left in [true, false] {
        let outer = if left { bx.x } else { bx.x + bx.w - 1.0 };
        let inner = if left { bx.x + 1.0 } else { bx.x + bx.w - 2.0 };
        // The flight from row `a` (its foot before it), climbing away from the street, in one room.
        let mut a = bx.z + 1.0;
        while a + len < bx.z + bx.d {
            let row = a;
            a += 1.0;
            if (0..len as i64).any(|i| walls.contains(&Edge::h(outer, row + i as f64))) {
                continue;
            }
            let flight = Placement {
                def: cfg.stairs.clone(),
                x: outer,
                z: row,
                rot: 2.0,
                turn: None,
                offset: None,
                plot: None,
            };
            let Some((ground, lost)) =
                cut_out(p, &bx, None, std::slice::from_ref(&flight), info, &[])
            else {
                continue;
            };
            // (Nor anything on its foot.)
            let last = ground.objects.len() - 1;
            let on_foot = ground.objects.iter().enumerate().any(|(i, o)| {
                i != last
                    && info
                        .get(&o.def)
                        .and_then(|i| i.shape.layer)
                        .is_none_or(|l| l == Layer::Floor)
                    && thing_tiles(o, info)
                        .iter()
                        .any(|&(x, z)| x as f64 == outer && z as f64 == row - 1.0)
            });
            if !on_foot {
                options.push(Choice {
                    left,
                    inner,
                    flight,
                    ground,
                    lost,
                });
            }
        }
    }
    if options.is_empty() {
        return None;
    }
    // The cheapest for the ground floor, nearest the front if no dearer.
    options.sort_by(|a, b| {
        let c = a.lost - b.lost;
        let c = if c != 0.0 { c } else { a.flight.z - b.flight.z };
        let c = if c != 0.0 {
            c
        } else {
            b.left as i32 as f64 - a.left as i32 as f64
        };
        c.partial_cmp(&0.0).unwrap()
    });
    for best in options.iter().take(4) {
        let hall = housegen::Rect::new(
            if best.left { bx.x } else { bx.x + bx.w - 2.0 },
            bx.z,
            2.0,
            bx.d,
        );
        let second = Placement {
            def: cfg.stairs.clone(),
            x: best.inner,
            z: best.flight.z,
            rot: 0.0,
            turn: None,
            offset: None,
            plot: None,
        };
        let mut floors = Vec::new();
        let mut k = 1.0;
        while k < storeys {
            let here = if k + 1.0 < storeys {
                Some(&second)
            } else {
                None
            };
            let below = if k == 1.0 { &best.flight } else { &second };
            let Some(f) = place_floor(
                cfg,
                info,
                &hrect(&bx),
                &hall,
                here,
                below,
                use_,
                js::to_uint32(seed * 7.0 + k) as f64,
                t.lamp_tiles.unwrap_or(10.0),
                t.window_tiles.unwrap_or(6.0),
            ) else {
                break;
            };
            floors.push(f);
            k += 1.0;
        }
        if floors.len() as f64 == storeys - 1.0 {
            return Some(PlaceFloors {
                id: id.to_string(),
                place: place.to_string(),
                storeys,
                ground: best.ground.clone(),
                floors,
            });
        }
    }
    None
}
