// The lawn on the ground under and past the blades (RUST-PLAN.md 3 "Grass blades and the lawn ground"; H-05, R-14;
// today's shaders/grass.ts `GAME_GRASS_GROUND`): the fragment stage's part, for the landscape's tiles and slabs
// (`ground.wgsl`) and the stand-in's mesh (`lawn_ground.wgsl`).
#include "lib/lawn.wgsl"
#include "lib/pack.wgsl"

/// The lawn map's change across a pixel at `q` (xy along the picture's x, zw along its y). Before any branch.
fn lawn_derivatives(q: vec3f) -> vec4f {
    let town = max(lawn.town.xy, vec2f(1.0));
    return vec4f(dpdx(q.xz) / town, dpdy(q.xz) / town);
}

/// The field's grassiness at `q` (mipped: its texels don't shimmer far off). Before any branch.
fn lawn_cover(q: vec3f) -> f32 {
    return textureSample(lawn_colour, lawn_clamp, (q.xz - lawn.area.xy) * lawn.area.zw).a;
}

/// The ground's base colour `albedo` (linear) as the lawn has it at `q`; `vertex` the land's colour as stored, `cover`
/// the field's grassiness there (read before any branch), `dx`, `dy` the lawn map's change across a pixel.
fn lawn_ground(albedo_in: vec3f, q: vec3f, vertex: vec4f, cover_in: f32, dx: vec2f, dy: vec2f) -> vec3f {
    var albedo = albedo_in;
    var cover = cover_in;
    // The lawn's tone: wherever the land is lawn (the terrain's alpha), fading out past the field's margin.
    var share = vertex.a;
    let out = max(max(-q.xz, q.xz - lawn.town.xy), vec2f(0.0));
    share = share * (1.0 - smoothstep(lawn.town.z, lawn.town.w, length(out)));
    // (The lawn as the land has it, whatever stands on it: the map's tone and its earth go on under a bench.)
    let land = share;
    var shade = 0.0;
    // In town, as much as the blades grow there (none by a wall, under furniture or on a patio).
    if (cover + share > 0.0 && lawn.town.x > 0.0) {
        let tu = q.xz / lawn.town.xy;
        if (in_town(tu)) {
            let town = textureSampleLevel(lawn_town, lawn_clamp, tu, 0.0);
            cover = min(cover, town.r);
            share = min(share, town.r);
            shade = town.g;
        }
    }
    // (Only where the land has lawn: roads, fields and the rest of the landscape skip the gusts.)
    if (cover + land > 0.0) {
        let g = gust(q.xz - lawn.wind.zw * GUST_SPEED * lawn.wind.x) * lawn.wind.y;
        // As dark as the blades and the shade between them average, darker under the blades near the eye.
        let near = 1.0 - smoothstep(lawn.eye.w * LAWN_BLEND.x, lawn.eye.w * LAWN_BLEND.y, length(q - lawn.eye.xyz));
        let map = textureSampleGrad(lawn_map, lawn_clamp, lawn_uv(q.xz), dx, dy);
        let earth = earth_at(map.b, q.xz) * land;
        // The ground texture's own light and dark (about 1), and less of it under the lawn. (PlayCanvas's vertex colour
        // is decoded in its vertex stage, `vertexColorGamma`.)
        let flat = decode_colour(vertex.rgb) * GROUND_ALBEDO;
        let speck = dot(albedo, LAWN_LUM) / max(dot(flat, LAWN_LUM), 0.0001);
        albedo = mix(albedo, flat, LAWN_SOFTEN * land);
        albedo = mapped(albedo, map, land);
        albedo = graded(albedo, land);
        albedo = albedo * (1.0 - land * (1.0 - LAWN_FAR) - cover * (1.0 - earth) * near * (LAWN_FAR - LAWN_UNDER))
            * (1.0 + (g - GUST_CALM) * (0.65 * LAWN_GUST) * share);
        // Bare earth where the lawn is worn away.
        albedo = mix(albedo, LAWN_EARTH * speck, earth);
    }
    // The shade round what stands on the ground (walls, fences, things, trunks), as the blades have it.
    return albedo * shaded(shade);
}
