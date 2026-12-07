// Holds code ported from Babylon.js 9.30: the spot falloff (`computeDirectionalLightFalloff_Physical`).
// Copyright 2023 The Babylon.js team, Apache License 2.0; its licence and notice are in
// crates/tools/texts/Babylon.js-LICENSE and Babylon.js-NOTICE, and in a build's THIRD-PARTY-LICENSES.txt.
//
// Rooms (RUST-PLAN.md 3 "Room lights", "Per-room bounce and sky share", "Lamp falloff and cones"; today's
// shaders/roomLights.ts and the room parts of chunks.ts' patches; H-03): every lit fragment knows its room from the
// lot's room mask (`room_mask`, a texel a tile on every storey shown, rg16uint: the tile's room, and a split tile's
// half 1's with `ROOM_SPLIT` and `ROOM_SPLIT_DN`). 0 is unknown (off the lot in view, storeys not shown), 1 outdoors,
// 2 and up a room. A fragment is classed by a point `ROOM_OUT` m out along its normal, so a wall's two faces belong to
// the rooms they face.
//
// - The room's own light (`rooms[id].bounce`: x its lamps' bounce, 0..1 of `frame.rooms.room_bounce`; w the share of
//   the sky's and the moon's light left in it): what is outdoors by the mask but inside an outside wall (a window's
//   reveal, a door's edge, a cut wall's outer half) has the wall's room's (`room_lit_at`), not the garden's blue.
// - By day a room's shares of the ambient and of the fill are `room_day_ambient` and `room_day_fill`, in its tint.
// - Lamps keep to the mask's own rooms (`room_skips`, for R-07's loop over a room's lamps): letting them through at a
//   wall's edge made orange specks at the corner seams of outside walls.
// - The lamps' falloff as they were tuned: 1 / d² with PlayCanvas's window to zero at the range; a shade without an
//   inner cone a spherical Gaussian (1 / 100 at its edge), one with an inner cone the glTF cone squared, a lamp whose
//   inner cosine is under -0.5 all round; a lamp's shadow faded out past its map's cone (`lamp_shadow_cone`).
// `lit_room` is a surface's whole light under the sky and the sun in a room, underground or out of doors.
#include "lit.wgsl"
#include "under.wgsl"

/// A split tile's half 1 (`rooms.rs` `ROOM_SPLIT`), and a split by a 'dn' wall.
const ROOM_SPLIT: u32 = 0x8000u;
const ROOM_SPLIT_DN: u32 = 0x4000u;
/// How far out along its normal a fragment is classed (m).
const ROOM_OUT: f32 = 0.1;
/// Half a wall's thickness (m, `lens.rs` `WALL_HALF`): nearer a tile's edge than this, a point is inside the wall.
const IN_WALL: f32 = 0.07;
/// `-log2(1 / 100)`: the physical spot falloff, a hundredth of the light at the cone's edge.
const CONE_EDGE: f32 = 6.64385618977;
/// An inner cone wider than this (its cosine: 120°) lights all round.
const ALL_ROUND_COS: f32 = -0.5;

/// The room at `at` (game space) as the mask has it: 0 unknown, 1 outdoors, 2 and up a room.
fn room_of(at: vec3f) -> u32 {
    let band = frame.rooms.room_band;
    if (band.w < 0.5) {
        return 0u;
    }
    let area = frame.rooms.room_area;
    let k = floor(at.y / band.z) - band.x;
    let u = at.xz - area.xy;
    let t = floor(u);
    if (k < 0.0 || k >= band.y || t.x < 0.0 || t.y < 0.0 || t.x >= area.z || t.y >= area.w) {
        return 0u;
    }
    let v = textureLoad(room_mask, vec2i(i32(t.x), i32(k * area.w + t.y)), 0).rg;
    if ((v.g & ROOM_SPLIT) != 0u) {
        let f = u - t;
        if (select(f.y > f.x, f.x + f.y > 1.0, (v.g & ROOM_SPLIT_DN) != 0u)) {
            return v.g & 0x3fffu;
        }
    }
    return v.r;
}

/// The fragment's own room (at `pos`, normal `n`): the one its lamps are of.
fn room_here(pos: vec3f, n: vec3f) -> u32 {
    return room_of(pos + n * ROOM_OUT);
}

/// The room whose own light the fragment at `pos` (normal `n`, its room `here`) has: its own, but for what is outdoors
/// by the mask and inside an outside wall, which has the wall's room's.
fn room_lit_at(pos: vec3f, n: vec3f, here: u32) -> u32 {
    if (here != 1u) {
        return here;
    }
    let at = pos + n * ROOM_OUT;
    let f = fract(at.xz - frame.rooms.room_area.xy);
    // (-1 near a tile's low edge, 1 near its high one, in x and z.)
    let side = step(vec2f(1.0 - IN_WALL), f) - step(f, vec2f(IN_WALL));
    var beyond = 0u;
    if (side.x != 0.0) {
        beyond = room_of(at + vec3f(side.x * 2.0 * IN_WALL, 0.0, 0.0));
    }
    if (beyond < 2u && side.y != 0.0) {
        beyond = room_of(at + vec3f(0.0, 0.0, side.y * 2.0 * IN_WALL));
    }
    return select(here, beyond, beyond > 1u);
}

/// Whether a lamp in room `there` is kept from a fragment in room `here` (both known and different).
fn room_skips(here: u32, there: u32) -> bool {
    return here > 0u && there > 0u && here != there;
}

/// A room's own light: x its lamps' bounce (0..1), y the sky's share (1: the open sky's; a room past the table too).
fn room_light(id: u32) -> vec2f {
    if (id < 2u || id >= arrayLength(&rooms)) {
        return vec2f(0.0, 1.0);
    }
    return rooms[id].bounce.xw;
}

/// A lamp's distance falloff at `to` (from the fragment to the lamp) with its `range`: 1 / d², windowed to 0 there.
fn lamp_falloff(range: f32, to: vec3f) -> f32 {
    let d2 = dot(to, to);
    let w = saturate(1.0 - pow(d2 / (range * range), 2.0));
    return w * w / max(d2, 1e-4);
}

/// A lamp's cone (`spot`: its way; `inner`, `outer`: the cones' cosines; `l`: from the lamp to the fragment, unit).
fn lamp_spot(spot: vec3f, inner: f32, outer: f32, l: vec3f) -> f32 {
    if (inner < ALL_ROUND_COS) {
        return 1.0;
    }
    let c = dot(l, spot);
    if (inner <= outer + 1e-4) {
        return exp2(CONE_EDGE / max(1.0 - outer, 1e-4) * (c - 1.0));
    }
    let cone = saturate((c - outer) / (inner - outer));
    return cone * cone;
}

/// A lamp's `shadow` faded out past its map's cone (`cone`: the cosines of its edge and of where the fade starts).
fn lamp_shadow_cone(shadow: f32, spot: vec3f, l: vec3f, cone: vec2f) -> f32 {
    return mix(1.0, shadow, smoothstep(cone.x, cone.y, dot(l, spot)));
}

/// The light on `s` from the sky and the sun, in its room or underground (no lamps: R-07 adds them with
/// `light_from`, a room's at a time), before `light_end`. `here`: its room, for the lamps.
/// The room's light before the sun: `sun_share` out is the share of the sun's light that reaches the surface.
fn light_room_sky(s: Surface, here: u32, sun_share: ptr<function, f32>) -> Light {
    var l = light_start(s);
    let u = under_at(s.world);
    if (u.grey) {
        l.fill = vec3f(dot(l.fill, LUM));
    }
    l.fill *= u.share.y;
    let id = room_lit_at(s.world, s.n, here);
    var sky = 1.0;
    if (id > 1u) {
        let r = room_light(id);
        sky = r.y;
        l.ambient *= sky * frame.rooms.room_day_ambient.rgb;
        l.fill = l.fill * (sky * frame.rooms.room_day_fill.rgb) + frame.rooms.room_bounce.rgb * r.x;
    }
    if (u.grey) {
        l.ambient = vec3f(dot(l.ambient, LUM));
    }
    l.ambient *= u.share.z;
    l.reflection *= u.share.z;
    *sun_share = u.share.x * sky;
    return l;
}

fn light_room(s: Surface, here: u32) -> Light {
    var share = 1.0;
    var l = light_room_sky(s, here, &share);
    light_sun(&l, s, share);
    return l;
}

/// The surface's colour under the sky and the sun, in its room or underground (`lit` out of doors).
fn lit_room(s: Surface) -> vec3f {
    return light_end(light_room(s, room_here(s.world, s.n)), s);
}
