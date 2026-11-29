// The lawn's blades (RUST-PLAN.md 3 "Grass blades and the lawn ground"; H-05; today's shaders/grass.ts `GAME_GRASS`),
// built in the vertex stage from nothing but the vertex and instance numbers: no mesh. An instance is a 2 m patch
// (`lawn_patches`: its corner on the ground, its draw and its ground's slope); a vertex is (blade, t along it, side)
// from `vertex_index`, its blade `6 · segments − 3` vertices (a quad a segment, the last a triangle to the tip; the
// segments are its draw's, `GRASS.lods`: 3, 2, then 1). From a hash of the patch and the blade's number come its root,
// turn, height, width and shade; then, as today:
//
// - a blade is drawn only while its number is within the share drawn at its distance (`grass_share`), shrinking to
//   nothing over the last fifth of it and widened by the share's inverse; towards the reach every blade shrinks away;
// - its height follows where the lawn grows (the colour texture's alpha, the town's mask) and what the lawn is like
//   (its map: mown short and even, rough land in patches of long grass, thinned over worn earth);
// - its tip leans its own way, is carried by the gust rolling over it, flutters, and is pushed aside by residents;
// - its shape is a quadratic curve; its normal the curve's, turned to the eye, rounded across, bent to the sky with
//   distance; its colour the ground's under it, dark at the root, paler and yellower at the tip, lighter in a gust,
//   graded as the lawn is, and far off the lawn's plain colour.
//
// Lit matte (no highlight, no reflection: PlayCanvas's specular 0), both faces alike, the sun's shadow received, no
// contact shading, no lamps (the landscape is kept out of them). Casts nothing. A blade with nothing to show is a
// point under the ground: R-14's compute pass leaves out the patches and blades past the share before they are drawn.
//@ pipeline grass passes=main vertex=none cull=none layout=ground
#include "lib/lawn.wgsl"
#include "lit.wgsl"

struct VsOut {
    @builtin(position) clip: vec4f,
    @location(0) world: vec3f,
    @location(1) normal: vec3f,
    // rgb: the blade's colour (linear); a: t along it.
    @location(2) colour: vec4f,
}

/// PCG-like, as `gameGrassHash` (the blades stand where they stood).
fn grass_hash(vin: vec3u) -> vec3u {
    var v = vin * 1664525u + vec3u(1013904223u);
    v.x += v.y * v.z;
    v.y += v.z * v.x;
    v.z += v.x * v.y;
    v = v ^ (v >> vec3u(16u));
    v.x += v.y * v.z;
    v.y += v.z * v.x;
    v.z += v.x * v.y;
    return v;
}

/// A blade's segments in draw `lod` (`GRASS.lods`).
fn segments(lod: u32) -> u32 {
    return u32(max(1, 3 - i32(lod)));
}

/// (t, side, blade) of vertex `vertex` of a patch drawn with `segs` segments a blade, as today's patch mesh has them:
/// per blade the two sides of each segment's foot, then the tip; a quad a segment, the last a triangle to the tip.
fn blade_vertex(vertex: u32, segs: u32) -> vec3f {
    let per = 6u * segs - 3u;
    let blade = vertex / per;
    let r = vertex % per;
    let tri = r / 3u;
    let corner = r % 3u;
    var v: u32;
    if (tri < 2u * (segs - 1u)) {
        let a = (tri / 2u) * 2u;
        var quad = array<u32, 6>(a, a + 1u, a + 3u, a, a + 3u, a + 2u);
        v = quad[(tri % 2u) * 3u + corner];
    } else {
        let top = 2u * (segs - 1u);
        var last = array<u32, 3>(top, top + 1u, 2u * segs);
        v = last[corner];
    }
    if (v == 2u * segs) {
        return vec3f(1.0, 0.0, f32(blade));
    }
    return vec3f(f32(v / 2u) / f32(segs), select(-1.0, 1.0, (v % 2u) == 1u), f32(blade));
}

@vertex
fn vs(@builtin(vertex_index) vertex: u32, @builtin(instance_index) instance: u32) -> VsOut {
    let head = lawn_patches[instance * 2u];
    let slope = lawn_patches[instance * 2u + 1u].xy;
    let local = blade_vertex(vertex, segments(u32(head.w)));
    let t = local.x;
    let side = local.y;
    let b = local.z;
    let o = head.xyz;
    let h = grass_hash(vec3u(vec2u(vec2i(floor(o.xz / PATCH + 0.5)) + vec2i(32768)), u32(b)));
    let r = vec3f(h) / 4294967295.0;
    let r2 = vec3f(grass_hash(h ^ vec3u(0x9e3779b9u, 0x85ebca6bu, 0xc2b2ae35u))) / 4294967295.0;
    let root = r.xy * PATCH;
    let w = o.xz + root;
    let y = dot(slope, root);
    let eye = lawn.eye.xyz;
    let d = length(vec3f(w.x, o.y + y, w.y) - eye);
    let reach = lawn.eye.w;
    let share = min(1.0, NEAR / max(d, 0.001)) * lawn.look.x;
    // (And towards the reach, they all shrink away: the ground carries the lawn past it.)
    let keep = (1.0 - smoothstep(share * 0.8, share, (b + 0.5) / PER_PATCH)) * (1.0 - smoothstep(reach * 0.75, reach, d));
    var out: VsOut;
    if (keep <= 0.0) {
        // (Past the share or the reach: a point under the ground, before any of the reads below.)
        out.world = o + vec3f(root.x, y - 0.05, root.y);
        out.clip = frame.view_proj * vec4f(out.world, 1.0);
        return out;
    }
    // Where it grows: the land's grassiness, and in town the lawn's mask.
    let field = textureSampleLevel(lawn_colour, lawn_clamp, (w - lawn.area.xy) * lawn.area.zw, 0.0);
    var cover = field.a;
    let tu = w / lawn.town.xy;
    // What the lawn is like here (past the town, the land as it is: rough).
    var map = vec4f(0.5, 0.5, 0.0, 1.0);
    // The shade round what stands on the ground here.
    var shade = 0.0;
    if (in_town(tu)) {
        let town = textureSampleLevel(lawn_town, lawn_clamp, tu, 0.0);
        cover = min(cover, town.r);
        shade = town.g;
        map = textureSampleLevel(lawn_map, lawn_clamp, lawn_uv(w), 0.0);
    }
    let rough = max(map.a, 1.0 - LAWN_MOWN);
    let earth = earth_at(map.b, w);
    // Patches of longer grass on rough land (the gust noise, standing still); a mown lot short and even.
    let long = gust_texel(w / 23.0 + vec2f(0.37, 0.61));
    let wild = mix(0.09, 0.26, smoothstep(0.2, 0.8, long)) * (0.65 + 0.7 * r.z);
    // (Over worn earth they thin out, one by one, and those left are shorter.)
    let worn = step(earth * 1.1, fract(r.z * 61.7 + r2.x * 17.3)) * (1.0 - 0.45 * earth);
    let ht = mix(0.085 * (0.8 + 0.4 * r.z), wild, rough) * smoothstep(0.15, 0.7, cover) * keep * worn;
    let width = mix(0.016, 0.027, r2.x) * min(1.0 / share, 6.0);
    let yaw = r2.y * 6.2831853;
    let f = vec2f(cos(yaw), sin(yaw));
    let across = vec3f(-f.y, 0.0, f.x);
    // The wind: the gust rolling over it, and a flutter of its own.
    let time = lawn.wind.x;
    let dir = lawn.wind.zw;
    let gusted = gust(w - dir * GUST_SPEED * time) * lawn.wind.y;
    let flutter = sin(time * (2.1 + r2.z * 1.8) + r.x * 40.0 + gusted * 2.5);
    let bend = (0.1 + 0.62 * gusted + 0.07 * flutter * (0.35 + gusted)) * lawn.wind.y;
    var tip = f * ht * mix(0.12, 0.42, r2.z) + dir * ht * bend;
    // Pushed aside by the residents walking through it (the strongest first: the rest push nothing).
    for (var i = 0; i < 16; i++) {
        let p = lawn.push[i];
        if (p.z <= 0.0) {
            break;
        }
        let dv = w - p.xy;
        if (dot(dv, dv) < 0.25) {
            let dl = length(dv);
            let pf = p.z * (1.0 - smoothstep(0.175, 0.5, dl));
            tip = tip + select(f, dv / max(dl, 0.0001), dl > 0.0001) * pf * ht * 1.2;
        }
    }
    let l = length(tip);
    if (l > ht * 0.94) {
        tip = tip * (ht * 0.94 / max(l, 0.0001));
    }
    let up = sqrt(max(ht * ht - dot(tip, tip), 0.0));
    let p1 = vec3f(tip.x * 0.12, up * 0.8, tip.y * 0.12);
    let p2 = vec3f(tip.x, up, tip.y);
    let pos = 2.0 * t * (1.0 - t) * p1 + t * t * p2;
    let tangent = 2.0 * (1.0 - t) * p1 + 2.0 * t * (p2 - p1) + vec3f(0.0, 0.0001, 0.0);
    let half = 0.5 * width * pow(max(1.0 - t, 0.0), 0.7);
    var at = vec3f(root.x, y, root.y) + pos + across * (side * half);
    // Its normal: the curve's, to the eye, rounded across it, bent to the sky with distance.
    var n = normalize(cross(across, tangent));
    if (dot(n, eye - (o + at)) < 0.0) {
        n = -n;
    }
    n = normalize(n + across * (side * 0.45));
    n = normalize(mix(n, vec3f(0.0, 1.0, 0.0), LAWN_SKY.x + (LAWN_SKY.y - LAWN_SKY.x) * smoothstep(8.0, 50.0, d)));
    // Its colour: the ground's, dark at the root, paler and yellower at the tip, lighter in a gust.
    var lin = pow(field.rgb, vec3f(2.2)) * GROUND_ALBEDO;
    lin = mapped(lin, map, 1.0);
    lin = lin * shaded(shade);
    lin = graded(lin, smoothstep(0.15, 0.7, cover));
    let base = mix(vec3f(dot(lin, LAWN_LUM)), lin, LAWN_SATURATION);
    let tint = mix(vec3f(1.0), vec3f(1.1, 1.06, 0.8), t * t * (0.5 * LAWN_YELLOW)) * (1.0 - LAWN_VARY + 2.0 * LAWN_VARY * r.z);
    let near_colour = base * tint * mix(LAWN_ROOT, LAWN_TIP, pow(t, 0.8)) * (1.0 + gusted * t * LAWN_GUST);
    // Far off, a blade is a pixel or two: it takes the lawn's plain colour, as the ground under it does.
    let far = smoothstep(reach * LAWN_BLEND.x, reach * LAWN_BLEND.y, d);
    // (A blade with nothing to show is a point.)
    if (ht < 0.004) {
        at = vec3f(root.x, y - 0.05, root.y);
    }
    out.world = o + at;
    out.normal = n;
    out.colour = vec4f(mix(near_colour, lin * LAWN_FAR, far), t);
    out.clip = frame.view_proj * vec4f(out.world, 1.0);
    return out;
}

@fragment
fn fs(in: VsOut) -> @location(0) vec4f {
    var s = surface_at(in.world, normalize(in.normal));
    // Matte: specularity 0, so the whole colour is diffuse (no 0.96 taken off), and the ambient whole.
    s.albedo = in.colour.rgb;
    s.gloss = 0.0;
    var l = light_start(s);
    l.ambient = ambient_sky(s.n);
    l.reflection = vec3f(0.0);
    light_sun(&l, s, 1.0);
    l.specular = vec3f(0.0);
    let falling = s.albedo * light_falling(l, s);
    let pbr = falling + s.albedo * l.ambient;
    let mode = u32(frame.look.z) & 3u;
    if (mode == 1u) {
        return vec4f(shown(base_colour(s)), 1.0);
    }
    if (mode == 2u) {
        return vec4f(shown(pow(s.n * 0.5 + 0.5, vec3f(2.2))), 1.0);
    }
    var colour = pbr;
    if (frame.look.x > 0.5) {
        colour = soft_look(pbr, falling, base_colour(s), dot(s.n, s.v), s.saturation);
    }
    return vec4f(shown(fogged(colour, s.world)), 1.0);
}
