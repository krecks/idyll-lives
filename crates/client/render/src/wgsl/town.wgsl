// The town view's buildings (RUST-PLAN.md 6.7 rows 18; H-08; today's pc/shaders/townBuilding.ts, drawn by
// pc/townView.ts): every far lot's house and building as copies of a few unit meshes (a box of walls; a gable, hip,
// flat, mansard roof; a spire), one draw a mesh for the whole world.
//
// The vertex colour picks the copy's colour (red 1: the wall's, 0: the roof's; a gable's ends are wall), its green a
// tone over it, its alpha the plain finish (`encodeFinish`). The windows are not geometry: they are drawn here in bands
// a storey (3 m) apart and in bays along each face, in the face's own metres (the copy's scale undone), fading to
// their average where a bay is under a pixel or two; a shop's ground floor has a shopfront on its long faces under a
// fascia in the shop's colour; at night a share of the windows glows. The draw fades in by a dither as the town view
// comes in.
//
// What a copy carries (R-18 writes it; today's three instance streams, to the bit):
// - `extra`: bit 0 the part (0 the walls' draw, 1 a roof's: windows only on the walls' sides), from bit 1 the index
//   of its look in the arena (binding 5): three `vec4f`, (wall sRGB, plinth m: walls under the floor), (roof sRGB,
//   style: 0 none, 1 house, 2 shop, 3 flats), (its number 0..1, floor to eaves m, the fascia's number 0..1, the share
//   of its windows lit at night). The walls' copy and the roof's share one look.
// - its material row (the mesh's slot): `emissive.rgb` the lit windows' glow (linear: the street's glow × the lamps'
//   level, `townView.ts` `setNight`), `emissive.w` the fade (0..1, 1: whole).
//
// Lit as the plain finish out of doors: no lamps, no contact shading (as today's `withoutContact` and
// `excludeFromLights`); the sun's map read where there is one. The sun pass draws its depth alone (the menus' town
// casts; the game's town view leaves `CASTS_SUN` off).
//@ pipeline town_building passes=main,sun
#include "lib/vertex.wgsl"
#if PASS_COLOR
#include "lit.wgsl"
#endif

struct VsOut {
    @builtin(position) clip: vec4f,
#if PASS_COLOR
    @location(0) world: vec3f,
    @location(1) normal: vec3f,
    // rgb: the picked colour (linear) × its tone; a: where windows go (1 a long side, 0.6 an end, 0 none).
    @location(2) col: vec4f,
    // x: along the face (m); y: up from the floor (m); z: floor to eaves (m); w: the style.
    @location(3) win: vec4f,
    // x: its number; y: the share lit; z: the fascia's number.
    @location(4) seed: vec3f,
    @location(5) finish: f32,
    @location(6) @interpolate(flat) slot: u32,
#endif
}

@vertex
fn vs(v: VertexIn) -> VsOut {
    let i = instance_at(v.instance);
    let l = local_vertex(v);
    var o: VsOut;
    let world = transform_point(i, l.pos);
#if PASS_COLOR
    let at = i.extra >> 1u;
    let wall = arena[at];
    let roof = arena[at + 1u];
    let info = arena[at + 2u];
    let sel = step(0.5, l.colour.r);
    // (The copy's scale: its transform's columns' lengths.)
    let sc = vec3f(length(vec3f(i.m0.x, i.m1.x, i.m2.x)), length(vec3f(i.m0.y, i.m1.y, i.m2.y)),
        length(vec3f(i.m0.z, i.m1.z, i.m2.z)));
    let along = select(l.pos.x * sc.x, l.pos.z * sc.z, abs(l.normal.x) > 0.5);
    let part = f32(i.extra & 1u);
    let windows = sel * (1.0 - part) * (1.0 - step(0.5, abs(l.normal.y))) * (0.6 + 0.4 * step(0.5, abs(l.normal.z)));
    o.world = world;
    o.normal = transform_normal(i, l.normal);
    o.col = vec4f(mix(decode_colour(roof.rgb), decode_colour(wall.rgb), sel) * l.colour.g, windows);
    o.win = vec4f(along, l.pos.y * sc.y - wall.a, info.y, roof.a);
    o.seed = vec3f(info.x, info.w, info.z);
    o.finish = l.colour.a;
    o.slot = l.slot;
    o.clip = frame.view_proj * vec4f(world, 1.0);
#else
    o.clip = frame.sun_proj * vec4f(world, 1.0);
#endif
    if ((i.flags & FLAG_HIDDEN) != 0u) {
        o.clip = vec4f(0.0, 0.0, -2.0, 1.0);
    }
    return o;
}

#if PASS_COLOR
/// The glass by day (linear); a storey (m) and a window's sill and head in it; a shopfront's; bays along a face (a
/// house's; flats' and offices'); a window's share of its bay; a shopfront's, its glass, and the fascias over it
/// (burgundy, bottle green, navy, ochre), one by the building's number.
const GLASS: vec3f = vec3f(0.045, 0.052, 0.062);
const STOREY: f32 = 3.0;
const SILL: f32 = 0.95;
const HEAD: f32 = 2.15;
const SHOP_LO: f32 = 0.35;
const SHOP_HI: f32 = 2.45;
const BAY_HOUSE: f32 = 2.7;
const BAY_FLATS: f32 = 2.3;
const PANE: f32 = 0.4;
const SHOP_PANE: f32 = 0.8;
const SHOP_GLASS: vec3f = vec3f(0.1, 0.135, 0.16);
const FASCIA0: vec3f = vec3f(0.2, 0.03, 0.035);
const FASCIA1: vec3f = vec3f(0.03, 0.11, 0.055);
const FASCIA2: vec3f = vec3f(0.03, 0.055, 0.15);
const FASCIA3: vec3f = vec3f(0.42, 0.26, 0.06);

fn town_hash(p: vec3f) -> f32 {
    return fract(sin(dot(p, vec3f(12.9898, 78.233, 37.719))) * 43758.5453);
}

/// 1 between `lo` and `hi` with edges `w` soft, blended to its average `hi − lo` as `w` grows (no far shimmer).
fn town_pulse(x: f32, lo: f32, hi: f32, w: f32) -> f32 {
    let p = smoothstep(lo - w, lo + w, x) - smoothstep(hi - w, hi + w, x);
    return mix(p, hi - lo, smoothstep(0.12, 0.45, w));
}

/// The walls' colour with their windows, shopfront and fascia, and (in `lit`) how much of a lit window is here.
struct Town {
    albedo: vec3f,
    lit: f32,
}

/// `fw`: (`fwidth` of the bay coordinate, of the height in storeys), taken in uniform flow.
fn town_albedo(col: vec4f, tw: vec4f, seed: vec3f, fw: vec2f) -> Town {
    let style = tw.w;
    let bay = select(BAY_HOUSE, BAY_FLATS, style > 2.5);
    let u = tw.x / bay + 0.5;
    let storey = floor(tw.y / STOREY);
    let fy = tw.y / STOREY - storey;
    let fx = fract(u);
    let shop_style = step(1.5, style) * step(style, 2.5);
    let shop = shop_style * (1.0 - step(0.5, storey)) * step(0.8, col.a);
    let lo = mix(SILL / STOREY, SHOP_LO / STOREY, shop);
    let hi = mix(HEAD / STOREY, SHOP_HI / STOREY, shop);
    let pane = mix(PANE, SHOP_PANE, shop);
    var win = town_pulse(fx, 0.5 - pane * 0.5, 0.5 + pane * 0.5, fw.x) * town_pulse(fy, lo, hi, fw.y);
    // (Walls only, from the floor to under the eaves, and none on a barn.)
    let on = step(0.3, col.a) * step(0.0, tw.y) * step(tw.y, tw.z - 0.35);
    win = win * on * step(0.5, style);
    var t: Town;
    t.albedo = mix(col.rgb, mix(GLASS, SHOP_GLASS, shop), win);
    let acc = seed.z;
    let fascia = mix(mix(FASCIA0, FASCIA1, step(0.25, acc)), mix(FASCIA2, FASCIA3, step(0.75, acc)), step(0.5, acc));
    t.albedo = mix(t.albedo, fascia, shop * on * town_pulse(fy, SHOP_HI / STOREY + 0.02, 2.95 / STOREY, fw.y));
    // Lit at night: a share of the windows by building, storey and bay (a shopfront all of a piece; the windows over
    // a shop half as often).
    let bay_n = mix(floor(u), 0.0, shop);
    t.lit = win * step(town_hash(vec3f(seed.x * 97.0, storey, bay_n)), seed.y * mix(1.0, mix(0.45, 1.0, shop), shop_style));
    return t;
}

@fragment
fn fs(in: VsOut, @builtin(front_facing) front: bool) -> @location(0) vec4f {
    let mat = materials[in.slot];
    // (Derivatives first, outside any branch.)
    let bay = select(BAY_HOUSE, BAY_FLATS, in.win.w > 2.5);
    let fw = vec2f(fwidth(in.win.x / bay + 0.5), fwidth(in.win.y) / STOREY);
    // Fading in: interleaved gradient noise over the picture, whole by the time the town view is.
    let px = floor(in.clip.xy);
    if (fract(52.9829189 * fract(dot(px, vec2f(0.06711056, 0.00583715)))) >= mat.emissive.w) {
        discard;
    }
    let t = town_albedo(in.col, in.win, in.seed, fw);
    var s = surface_at(in.world, normalize(in.normal) * select(-1.0, 1.0, front));
    s.albedo = t.albedo;
    // The plain finish (`encodeFinish`; the unit meshes are all dielectric: no metal's sky rule).
    let finish = in.finish;
    s.metal = step(0.5, finish);
    s.gloss = 1.0 - clamp((finish - 0.5 * step(0.5, finish)) * 2.0, 0.03, 1.0) + 0.0000001;
    s.emissive = mat.emissive.rgb * t.lit;
    return vec4f(lit(s), 1.0);
}
#endif
