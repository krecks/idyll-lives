// The interior lamps: a fragment loops only its room's list (`rooms[here]`, written by `lamps.rs` when a lamp or its
// fade changes), so a lamp lights only its room. Row 0 is every lamp (a fragment of no known room); a room past the
// table takes row 0 and skips the lamps of other known rooms (the light record's room, `cone.z`).
//
// The falloff, the cone and the room tests are `rooms.wgsl`'s (`lamp_falloff`, `lamp_spot`, `room_skips`).
// Each lamp's light goes in as direct light (`light_from`): the soft ramp and contact shading take it as they take the
// sun.
#include "rooms.wgsl"

/// A shadow layer's texels a side (`lamp_shadow.rs` `TEXELS`).
const LAMP_TEXELS: f32 = 1024.0;
/// How far a receiver is read out along its normal (m), at most.
const LAMP_NORMAL_BIAS: f32 = 0.03;
/// The cosines of a layer's cone's edge and of where its shadows start fading out (`lamp_shadow.rs` `cone()`:
/// 156° across, the last 5°).
const LAMP_SHADOW_CONE: vec2f = vec2f(0.22495106, 0.30901700);

/// `lit.wgsl`'s 3 × 3 filter (four linear compare reads) on layer `layer` of the lamps' maps.
fn lamp_pcf3(uv_in: vec2f, z: f32, layer: i32) -> f32 {
    let inv = 1.0 / LAMP_TEXELS;
    let uv = uv_in * LAMP_TEXELS;
    let base_temp = floor(uv + 0.5);
    let s = uv.x + 0.5 - base_temp.x;
    let t = uv.y + 0.5 - base_temp.y;
    let base = (base_temp - vec2f(0.5)) * inv;
    let uw0 = 3.0 - 2.0 * s;
    let uw1 = 1.0 + 2.0 * s;
    let vw0 = 3.0 - 2.0 * t;
    let vw1 = 1.0 + 2.0 * t;
    let u0 = ((2.0 - s) / uw0 - 1.0) * inv + base.x;
    let u1 = (s / uw1 + 1.0) * inv + base.x;
    let v0 = ((2.0 - t) / vw0 - 1.0) * inv + base.y;
    let v1 = (t / vw1 + 1.0) * inv + base.y;
    var sum = uw0 * vw0 * textureSampleCompareLevel(lamp_maps, cmp_smp, vec2f(u0, v0), layer, z);
    sum += uw1 * vw0 * textureSampleCompareLevel(lamp_maps, cmp_smp, vec2f(u1, v0), layer, z);
    sum += uw0 * vw1 * textureSampleCompareLevel(lamp_maps, cmp_smp, vec2f(u0, v1), layer, z);
    sum += uw1 * vw1 * textureSampleCompareLevel(lamp_maps, cmp_smp, vec2f(u1, v1), layer, z);
    return sum / 16.0;
}

/// The share of `lamp`'s light that reaches `s` past what casts in its layer (1 without a layer): read a little out
/// along the mesh's normal, unshadowed past the layer's cone (fading over its last degrees), at the shadows'
/// strength (`cone.w`, under 1: some light stays, as light off the walls would leave it). `l`: towards the lamp.
fn lamp_shadow(lamp: Lamp, s: Surface, l: vec3f) -> f32 {
    if (lamp.colour.w <= 0.0) {
        return 1.0;
    }
    let lift = LAMP_NORMAL_BIAS * saturate(1.0 - dot(s.ng, l));
    let c = lamp.shadow * vec4f(s.world + s.ng * lift, 1.0);
    if (c.w <= 0.0) {
        return 1.0;
    }
    let p = c.xyz / c.w;
    let lit = lamp_pcf3(p.xy * vec2f(0.5, -0.5) + 0.5, saturate(p.z) + 0.0001, i32(lamp.colour.w) - 1);
    // (A lamp without a shade casts straight down.)
    let way = select(lamp.dir.xyz, vec3f(0.0, -1.0, 0.0), all(lamp.dir.xyz == vec3f(0.0)));
    return mix(1.0, lamp_shadow_cone(lit, way, -l, LAMP_SHADOW_CONE), lamp.cone.w);
}

/// Adds the lamps of the room `here` (the fragment's, from the mask) to `l`.
fn light_lamps(l: ptr<function, Light>, s: Surface, here: u32) {
    let row = select(0u, here, here < arrayLength(&rooms));
    let n = rooms[row].lamps[0];
    for (var k = 0u; k < n; k++) {
        let lamp = lamps[rooms[row].lamps[k + 1u]];
        let there = u32(lamp.cone.z);
        // (Only past the table: a room's own row holds only what lights it.)
        if (row != here && room_skips(here, there)) {
            continue;
        }
        let to = lamp.pos.xyz - s.world;
        let fall = lamp_falloff(lamp.pos.w, to);
        if (fall <= 0.0) {
            continue;
        }
        let d = normalize(to);
        var lamp_col = lamp.colour.rgb;
        if (lamp.dir.w > 0.0) {
            let t = frame.eye.w;
            let ph = lamp.dir.w;
            let wave = 0.075 * sin(t * 7.3 + ph) + 0.045 * sin(t * 13.7 + ph * 1.9) + 0.025 * sin(t * 23.1 + ph * 3.1);
            let flick = 1.0 + wave;
            lamp_col *= vec3f(flick, flick * (1.0 + wave * 0.25), flick * (1.0 + wave * 0.55));
        }
        light_from(l, s, d, lamp_col * (fall * lamp_spot(lamp.dir.xyz, lamp.cone.x, lamp.cone.y, -d) * lamp_shadow(lamp, s, d)));
    }
}
