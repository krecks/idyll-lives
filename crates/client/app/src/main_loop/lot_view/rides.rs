//! The town's bikes and e-scooters for the lot (`pc/parkedRides.ts`'s `build`): the street leaves them out (they go off
//! with their riders); `Contents` draws a copy of each where it stands at home off the viewed lot, hides those ridden
//! (`Contents::hide_ridden`) and draws those left out by a place where they are (`Contents::set_away`).

use super::World;
use client_base::content_index::Content;
use client_base::storeys::object_centre;
use client_render::contents::RideAt;
use client_render::street::Street;
use client_scene::math::{compose, quat_yaw_pitch_roll};
use client_scene::model_entry::placement_variation;
use client_scene::objects::object_model;
use std::f64::consts::PI;

/// Whether the street leaves `def` to the rides (a thing to ride: content `vehicle`).
pub(super) fn rides(content: &Content, def: &str) -> bool {
    content.object(def).is_some_and(|d| d.vehicle.is_some())
}

/// `world`'s rides outdoors on the ground storey (`plot`: the viewed lot, whose own stand as its things), each at
/// home on the street's ground there (`street`: its levels, less the pad it is drawn lower by); `vary` a model's
/// `vary`.
pub(super) fn town_rides(
    world: &World,
    content: &Content,
    vary: &dyn Fn(&str) -> f64,
    [px, pz, pw, pd]: [f64; 4],
    street: Option<&Street>,
) -> Vec<RideAt> {
    let ground = world.storey_depth.unwrap_or(world.depth);
    let pad = street.and_then(Street::pad).unwrap_or(0.0);
    let level = |x: f64, z: f64| {
        street
            .and_then(|s| s.level_at(x, z))
            .map_or(0.0, |y| y - pad)
    };
    world
        .objects
        .iter()
        .filter(|o| rides(content, &o.def) && o.z + o.d <= ground)
        .map(|o| {
            let key = object_model(content, o);
            let (cx, cz) = object_centre(o.x, o.z, o.w, o.d, o.offset);
            let v = placement_variation(vary(&key), o.x, o.z);
            let (mx, mz) = (o.x + o.w / 2.0, o.z + o.d / 2.0);
            let viewed = mx >= px && mx <= px + pw && mz >= pz && mz <= pz + pd;
            let home = (!viewed).then(|| {
                let yaw = o.rot * PI / 2.0 + o.turn.unwrap_or(0.0) * PI / 180.0 + v.turn;
                let mut m = [0.0; 16];
                let q = quat_yaw_pitch_roll(yaw, 0.0, 0.0);
                compose(v.size, v.size, v.size, &q, cx, level(cx, cz), cz, &mut m);
                m
            });
            RideAt {
                id: o.id as i64,
                key,
                size: v.size,
                turn: v.turn,
                home,
            }
        })
        .collect()
}
