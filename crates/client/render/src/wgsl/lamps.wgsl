// The interior lamps (RUST-PLAN.md 3 "Room lights", "Lamp falloff and cones", "Lamps by room"; R-07; today's
// shaders/roomLights.ts and the clustered loop's patches): a fragment loops only its room's list (`rooms[here]`,
// written by `lamps.rs` when a lamp or its fade changes), so a lamp lights only its room. Row 0 is every lamp (a
// fragment of no known room, as today a fragment the mask does not know is lit by every lamp); a room past the
// table takes row 0 and skips the lamps of other known rooms (the light record's room, `cone.z`).
//
// The falloff as the lamps were tuned: 1 / d² with PlayCanvas's window to zero at the range; a shade's cone a
// spherical Gaussian (a hundredth at its edge) when its inner cone is its outer one, else the glTF cone squared; a
// lamp whose inner cosine is under -0.5 lights all round. Each lamp's light goes in as direct light (`light_from`):
// the soft ramp and contact shading take it as they take the sun.
#include "lit.wgsl"

/// `-log2(1 / 100)`: the physical spot falloff, a hundredth of the light at the cone's edge.
const LAMP_CONE_EDGE: f32 = 6.64385618977;
/// An inner cone wider than this (its cosine) lights all round.
const LAMP_ALL_ROUND: f32 = -0.5;
/// How far out along its normal a fragment is classed (m): off a wall's face, into the room it faces.
const LAMP_ROOM_OUT: f32 = 0.1;
/// The storey's height (m, `lens.rs` `WALL_HEIGHT`).
const LAMP_STOREY: f32 = 2.8;

/// A lamp's distance falloff at `to` (from the fragment to the lamp) with its `range`: 1 / d², windowed to 0 there.
fn lamp_falloff(range: f32, to: vec3f) -> f32 {
    let d2 = dot(to, to);
    let w = saturate(1.0 - pow(d2 / (range * range), 2.0));
    return w * w / max(d2, 1e-4);
}

/// A lamp's cone (`spot`: its way; `inner`, `outer`: the cones' cosines; `l`: from the lamp to the fragment, unit).
fn lamp_spot(spot: vec3f, inner: f32, outer: f32, l: vec3f) -> f32 {
    if (inner < LAMP_ALL_ROUND) {
        return 1.0;
    }
    let c = dot(l, spot);
    if (inner <= outer + 1e-4) {
        return exp2(LAMP_CONE_EDGE / max(1.0 - outer, 1e-4) * (c - 1.0));
    }
    let cone = saturate((c - outer) / (inner - outer));
    return cone * cone;
}

// shortcut: the room mask's lookup is a stand-in for H-03's `rooms.wgsl` `room_of`/`room_here` (the same numbers,
// split and classing), with the mask's place in the texture's header row (`lamps.rs` `LampRooms::texels`); once H-03
// merges, `light_lamps`' callers pass its `room_here` and this goes.
fn lamp_room_of(at: vec3f) -> u32 {
    let head = textureLoad(room_mask, vec2i(2, 0), 0).rg;
    if (head.y == 0u) {
        return 0u;
    }
    let corner = vec2f(textureLoad(room_mask, vec2i(0, 0), 0).rg);
    let size = vec2f(textureLoad(room_mask, vec2i(1, 0), 0).rg);
    let k = floor(at.y / LAMP_STOREY) - (f32(head.x) - 32768.0);
    let u = at.xz - corner;
    let t = floor(u);
    if (k < 0.0 || k >= f32(head.y) || t.x < 0.0 || t.y < 0.0 || t.x >= size.x || t.y >= size.y) {
        return 0u;
    }
    let v = textureLoad(room_mask, vec2i(i32(t.x), 1 + i32(k * size.y + t.y)), 0).rg;
    if ((v.g & 0x8000u) != 0u) {
        let f = u - t;
        if (select(f.y > f.x, f.x + f.y > 1.0, (v.g & 0x4000u) != 0u)) {
            return v.g & 0x3fffu;
        }
    }
    return v.r;
}

/// The fragment's own room (stand-in, see above).
fn lamp_room_here(s: Surface) -> u32 {
    return lamp_room_of(s.world + s.n * LAMP_ROOM_OUT);
}

/// Adds the lamps of the room `here` (the fragment's, from the mask) to `l`.
fn light_lamps(l: ptr<function, Light>, s: Surface, here: u32) {
    let row = select(0u, here, here < arrayLength(&rooms));
    let n = rooms[row].lamps[0];
    for (var k = 0u; k < n; k++) {
        let lamp = lamps[rooms[row].lamps[k + 1u]];
        let there = u32(lamp.cone.z);
        // (Only past the table: a room's own row holds only what lights it.)
        if (row != here && here > 0u && there > 0u && here != there) {
            continue;
        }
        let to = lamp.pos.xyz - s.world;
        let fall = lamp_falloff(lamp.pos.w, to);
        if (fall <= 0.0) {
            continue;
        }
        let d = normalize(to);
        light_from(l, s, d, lamp.colour.rgb * (fall * lamp_spot(lamp.dir.xyz, lamp.cone.x, lamp.cone.y, -d)));
    }
}
