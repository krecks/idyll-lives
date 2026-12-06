// A tree's card (RUST-PLAN.md 2.2 "Impostors", 3; H-06; today's `pc/impostors.ts` `IMPOSTOR_SHADER`, `nature.ts`
// `windCode`'s `GAME_IMPOSTOR` parts, `chunks.ts`'s `uv0VS`): far woods drawn as pictures of their trees, two
// triangles a tree, instanced by the trees' own rows (the cull chooses card or tree, R-15).
//
// The card is a quad from -1 to 1 (from the vertex index: no vertex buffer), turned to face the eye from the tree's
// middle, `half` m across, in the copy's frame (its scale kept, its turn undone). It shows the pictures of the side
// and height the eye sees the tree from, blended with the next side and the higher height so a card never jumps,
// lit by the tree's own normals (read at the finest level: the mipmaps' averages faced the sky and made far crowns
// bluer by night), its occlusion and glossiness (Toksvig-like `pow(length, 8)`), and coloured by the day's or the
// night's picture as the daylight goes, in its tree's own leaf tint (`lib/plants.wgsl` `plant_tint`, the same hash
// as the trees) where the leaf takes it, over the tint the pictures were baked in (the hash's 0). Cut at an alpha of
// 0.4, sunk in the land's veil, no contact shading, no lamps, casts no shadow (today's cards cast none).
//
// The card's material row is `materials[extra >> 16]` (the tree's row's `extra`, high 16 bits): `layers.x` the first of
// its four pictures' layers in `card_maps` (the colour by day, by night, the normals: x across the picture to the
// right, y up it, z towards the eye that drew it, as `n * 0.5 + 0.5`; the surface: r occlusion, g glossiness, b how
// much of its tree's tint the leaf there takes); `uv` = (half the card (m), its middle's height (m), the low and the
// high height the pictures were taken from (rad above the horizon)). The layers are `rgba8unorm-srgb`, every one
// stored encoded (`plants/cards.rs`): read linear, filtered after decoding as today's colour pictures are. A picture
// is `CARD_COLUMNS` sides by `CARD_ROWS` heights: column k drawn from the eye at angle 2πk / `CARD_COLUMNS` round the
// tree (atan2 of the eye's way along the copy's z and x), row 0 the low height; in a tile v = 0 is the tree's top.
// Baked on the GPU by the plants' own rows (`plants/bake.rs`).
//@ pipeline impostor passes=main vertex=none cull=none
#include "lib/plants.wgsl"
#include "lib/pack.wgsl"
#include "lit.wgsl"

// The cards' pictures (`plants/bake.rs`): four layers a tree model, `rgba8unorm-srgb`, and their sampler (linear, the
// nearer mipmap, clamped: today's `impostors.ts` pictures'). Declared here alone: no other module reads them.
@group(2) @binding(10) var card_maps: texture_2d_array<f32>;
@group(2) @binding(11) var card_smp: sampler;

const CARD_COLUMNS: f32 = 8.0;
const CARD_ROWS: f32 = 2.0;
/// A card's texels drawn from this opacity (its leaves' edges thinning in the far mipmaps).
const CARD_ALPHA_TEST: f32 = 0.4;
/// How fast a card's glossiness falls as the blended normals disagree (the power of their average's length).
const CARD_TOKSVIG: f32 = 8.0;
/// The tint the pictures are baked in: `plant_tint` at hash 0.
const LEAF_BAKED: vec3f = LEAF_WARM * LEAF_VALUE.x;

struct CardOut {
    @builtin(position) clip: vec4f,
    @location(0) world: vec3f,
    @location(1) normal: vec3f,
    // The picture of the side before the eye's at the low height.
    @location(2) uv: vec2f,
    // x: the share of the way to the next side's picture (whole 256ths, as today's); y: of the way to the higher
    // height's.
    @location(3) blend: vec2f,
    // The tree's own leaf tint (sRGB factors).
    @location(4) tint: vec3f,
    @location(5) @interpolate(flat) layer: u32,
}

/// The tree's way from its middle to the eye, and the copy's frame (x and z, unit).
struct Facing {
    f: vec3f,
    ax: vec3f,
    az: vec3f,
}

fn facing(i: Instance, middle: f32) -> Facing {
    var o: Facing;
    o.ax = normalize(column(i, 0u));
    o.az = normalize(column(i, 2u));
    let centre = column(i, 3u) + vec3f(0.0, middle * length(column(i, 1u)), 0.0);
    o.f = normalize(frame.eye.xyz - centre);
    return o;
}

/// The card's corner of vertex `vertex`: two triangles over the corners (-1, -1), (1, -1), (1, 1), (-1, 1).
fn corner(vertex: u32) -> vec2f {
    let q = vertex % 6u;
    // (0, 1, 2, 0, 2, 3)
    let k = select(select(q - 2u, 0u, q == 3u), q, q < 3u);
    return vec2f(select(-1.0, 1.0, k == 1u || k == 2u), select(-1.0, 1.0, k >= 2u));
}

@vertex
fn vs(@builtin(vertex_index) vertex: u32, @builtin(instance_index) instance: u32) -> CardOut {
    let i = instance_at(instance);
    let mat = materials[i.extra >> 16u];
    let half = mat.uv.x;
    let middle = mat.uv.y;
    let c = corner(vertex);
    let t = facing(i, middle);
    // Right and up across the eye's view, in game space as it is.
    let right = normalize(cross(t.f, vec3f(0.0, 1.0, 0.0)));
    let up = cross(right, t.f);
    let o = (right * c.x + up * c.y) * half + vec3f(0.0, middle, 0.0);
    let local = veil_sunk(i, vec3f(dot(o, t.ax), o.y, dot(o, t.az)));
    var out: CardOut;
    out.world = transform_point(i, local);
    // (Lit as a crown facing up and a little towards the eye where no picture says otherwise: the sun map's offset.)
    let n = normalize(t.f * 0.35 + vec3f(0.0, 1.0, 0.0));
    out.normal = transform_normal(i, vec3f(dot(n, t.ax), n.y, dot(n, t.az)));
    let p = atan2(dot(t.f, t.az), dot(t.f, t.ax)) / 6.2831853 * CARD_COLUMNS;
    let k = floor(p) + CARD_COLUMNS;
    let col = k - floor(k / CARD_COLUMNS) * CARD_COLUMNS;
    out.uv = vec2f((col + (c.x + 1.0) * 0.5) / CARD_COLUMNS, (1.0 - c.y) * 0.5 / CARD_ROWS);
    let height = clamp((asin(clamp(t.f.y, -1.0, 1.0)) - mat.uv.z) / (mat.uv.w - mat.uv.z), 0.0, 1.0);
    out.blend = vec2f(floor(fract(p) * 256.0) / 256.0, height);
    out.tint = plant_tint(i);
    out.layer = mat.layers.x;
    out.clip = frame.view_proj * vec4f(out.world, 1.0);
    if ((i.flags & FLAG_HIDDEN) != 0u) {
        out.clip = vec4f(0.0, 0.0, -2.0, 1.0);
    }
    return out;
}

/// Picture `band` (0 the colour by day, 1 by night, 2 the normals, 3 the surface) of the card: the side before the
/// eye's and the next, at the low height and the high, blended; `fine`: at the finest level, else by the derivatives
/// (`dx`, `dy`), the nearer mipmap (`card_smp`).
fn card_read(in: CardOut, band: u32, dx: vec2f, dy: vec2f, fine: bool) -> vec4f {
    let col = floor(in.uv.x * CARD_COLUMNS);
    let next = vec2f(in.uv.x + select(1.0, 1.0 - CARD_COLUMNS, col >= CARD_COLUMNS - 1.0) / CARD_COLUMNS, in.uv.y);
    let up = vec2f(0.0, 1.0 / CARD_ROWS);
    let layer = in.layer + band;
    if (fine) {
        let a = textureSampleLevel(card_maps, card_smp, in.uv, layer, 0.0);
        let b = textureSampleLevel(card_maps, card_smp, next, layer, 0.0);
        let c = textureSampleLevel(card_maps, card_smp, in.uv + up, layer, 0.0);
        let d = textureSampleLevel(card_maps, card_smp, next + up, layer, 0.0);
        return mix(mix(a, b, in.blend.x), mix(c, d, in.blend.x), in.blend.y);
    }
    let a = textureSampleGrad(card_maps, card_smp, in.uv, layer, dx, dy);
    let b = textureSampleGrad(card_maps, card_smp, next, layer, dx, dy);
    let c = textureSampleGrad(card_maps, card_smp, in.uv + up, layer, dx, dy);
    let d = textureSampleGrad(card_maps, card_smp, next + up, layer, dx, dy);
    return mix(mix(a, b, in.blend.x), mix(c, d, in.blend.x), in.blend.y);
}

@fragment
fn fs(in: CardOut) -> @location(0) vec4f {
    // (The derivatives before any branch on a varying: Tint's uniformity rule, RUST-PLAN.md 3.)
    let dx = dpdx(in.uv);
    let dy = dpdy(in.uv);
    // Wholly by day or by night one colour picture is read, not both (a branch on a uniform: four reads of sixteen
    // less; the two pictures' opacity is the same, the tree's outline). Between, the two blended as the daylight goes.
    let daylight = frame.sky.w;
    let first = card_read(in, select(0u, 1u, daylight <= 0.0), dx, dy, false);
    if (first.a < CARD_ALPHA_TEST) {
        discard;
    }
    var colour = first.rgb;
    if (daylight > 0.0 && daylight < 1.0) {
        colour = mix(card_read(in, 1u, dx, dy, false).rgb, colour, daylight);
    }
    let packed = card_read(in, 2u, dx, dy, true).rgb * 2.0 - 1.0;
    let surface = card_read(in, 3u, dx, dy, false);
    // The tree's own normals across the eye's view (`vs`'s frame, from this pixel's way to the eye).
    let f = normalize(frame.eye.xyz - in.world);
    let right = normalize(cross(f, vec3f(0.0, 1.0, 0.0)));
    let up = cross(right, f);
    var s = surface_at(in.world, normalize(right * packed.x + up * packed.y + f * packed.z));
    s.ng = normalize(in.normal);
    let now = mix(vec3f(1.0), in.tint, surface.b);
    let was = mix(vec3f(1.0), LEAF_BAKED, surface.b);
    s.albedo = colour * pow(now / was, vec3f(2.2));
    s.gloss = surface.g * pow(clamp(length(packed), 0.0, 1.0), CARD_TOKSVIG) + 0.0000001;
    s.ao = surface.r;
    return vec4f(lit(s), 1.0);
}
