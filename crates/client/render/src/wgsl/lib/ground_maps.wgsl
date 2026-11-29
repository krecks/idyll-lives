// The ground's colour maps (RUST-PLAN.md 6.7 row 19; H-08; today's pc/shaders/{fieldGround,townGround}.ts), for the
// ground's shader (`ground.wgsl`, H-05) to lay over its colour:
//
// - the farmland map: a big world's fields, their crops in rows inside their margins and hedges (the ground's points
//   are 2 m apart and cannot draw them), always on;
// - the town map: what the town lays on its land (streets, pavements, junction pads, paving, water, fields), laid over
//   by the town view's blend as it comes in (0 in play: R-13 may leave its read out there).
//
// Both are premultiplied sRGB with alpha the coverage (true mips at an edge), over a rectangle of the world (`area`:
// x0, z0 in m, 1 / its width, 1 / its depth), read with a filtering, mipmapped sampler. Farmland first, then the town.
// The caller samples (in uniform flow) at `ground_map_uv` and passes the texel.

fn ground_map_uv(world: vec3f, area: vec4f) -> vec2f {
    return (world.xz - area.xy) * area.zw;
}

/// `albedo` (linear) with the map's texel `m` read at `uv` laid over it by `blend` (1: the farmland's).
fn ground_map_over(albedo: vec3f, m: vec4f, uv: vec2f, blend: f32) -> vec3f {
    let inside = step(0.0, uv.x) * step(0.0, uv.y) * step(uv.x, 1.0) * step(uv.y, 1.0);
    let c = pow(m.rgb / max(m.a, 0.001), vec3f(2.2));
    return mix(albedo, c, clamp(m.a, 0.0, 1.0) * inside * blend);
}
