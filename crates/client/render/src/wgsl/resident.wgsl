// The residents' surfaces (RUST-PLAN.md 3 "Residents"; today's shaders/character.ts fragment stage and
// characterMaterial.ts's materials): each part read from the skinned arena (`lib/skinned.wgsl`; the skin pass,
// `skin.wgsl`, did the vertex stage: morphs, the cloth's ease, the seated corrective, the lag, the casters' inset) and
// lit by the lit core in the resident's own colours: its row's appearance texels and the part's fields and tone.
//
// - The body: skin (blushed, lips, the lids' crease, age folds, the scalp under the hair), the top, the bottom and the
//   shoes painted where its fields lie inside their cuts (edges a pixel wide), an open jacket's or an apron's shirt,
//   fabric bands and stitches along the cuts, the baked occlusion, the shade under a loose garment's edge and inside a
//   worn shell (not on the low-detail body, which is the cloth far off). Skin's light wraps round the terminator and
//   what came round turns red, its highlight and reflection weaker in a crease, its soft-look saturation lower.
// - Shells: their garment's colour with a hem band, soles darker, a light midsole, the collar's lining, laces; a cut
//   shell (the trousers, a long top) ends at the resident's own cut, its inside darker.
// - Hair: clumps, darker deep in, a sheen band round the crown in the colour; each light's highlight a band across the
//   strands (Kajiya-Kay) in place of Blinn's spot. Its wisps: strands cut out of their quads, blended.
// - Brows, lashes, the eyes (sclera, iris with its ring, pupil, the lid's shade, a catchlight as bright as the light on
//   the eye, a clear coat), the mouth (tongue, teeth with the lines between them, the dark plate).
//
// Derivatives (`fwidth`) are taken in uniform control flow only: branches are `select`s and `mix`es.
//@ pipeline resident_body passes=main,mirror,prepass vertex=none defines=BODY,OWN_LIGHT
//@ pipeline resident_cloth passes=main,mirror,prepass vertex=none cull=none defines=CLOTH,OWN_LIGHT
//@ pipeline resident_shell passes=main,mirror,prepass vertex=none cutout cull=none defines=CLOTH,CUT,OWN_LIGHT
//@ pipeline resident_hair passes=main,mirror,prepass vertex=none cull=none defines=HAIR,OWN_LIGHT
//@ pipeline resident_wisps passes=main,mirror vertex=none blend=alpha cull=none depth=test defines=HAIR,WISP,OWN_LIGHT
//@ pipeline resident_brow passes=main,mirror vertex=none cull=none defines=BROW,OWN_LIGHT
//@ pipeline resident_lash passes=main,mirror vertex=none cull=none defines=LASH,OWN_LIGHT
//@ pipeline resident_eye passes=main,mirror vertex=none defines=EYE,OWN_LIGHT
//@ pipeline resident_mouth passes=main,mirror vertex=none defines=MOUTH,OWN_LIGHT
//@ pipeline resident_depth passes=sun,lamp vertex=none cull=none
//@ pipeline resident_depth_cutout passes=sun,lamp vertex=none cutout cull=none defines=CLOTH,CUT
#include "lib/skinned.wgsl"
#if PASS_COLOR
#include "rooms.wgsl"
#include "lamps.wgsl"
#endif

#if CUTOUT && PASS_COLOR
/// Off where MSAA takes the cover as a sample mask (a preset value: one compile each, RUST-PLAN.md 2.2).
override ALPHA_TEST: bool = true;
#endif

struct VsOut {
    @builtin(position) clip: vec4f,
    @location(0) world: vec3f,
    @location(1) normal: vec3f,
    @location(2) fields: vec4f,
    @location(3) tone: vec4f,
    @location(4) @interpolate(flat) row: u32,
    @location(5) @interpolate(flat) far: u32,
}

@vertex
fn vs(@builtin(vertex_index) vertex: u32, @builtin(instance_index) instance: u32) -> VsOut {
    let i = instance_at(instance);
    let v = skinned_vertex(i, vertex);
    var o: VsOut;
    o.world = v.pos;
    o.normal = v.normal;
    o.fields = v.fields;
    o.tone = v.tone;
    o.row = v.row;
    o.far = u32(v.far);
#if PASS_SHADOW
    o.clip = frame.sun_proj * vec4f(v.pos, 1.0);
#else
    o.clip = frame.view_proj * vec4f(v.pos, 1.0);
#endif
    if ((i.flags & FLAG_HIDDEN) != 0u) {
        o.clip = vec4f(0.0, 0.0, -2.0, 1.0);
    }
    return o;
}

/// A cut shell (`CUT`): its edge's alpha test, how dark its inside is, how far in a worn shell's inside starts (m),
/// how far under the waistband a top tucked in ends.
const CUT_TEST: f32 = 0.5;
const CUT_LINING: f32 = 0.5;
const CUT_WITHIN: vec2f = vec2f(0.02, 0.05);
const CUT_TUCK: f32 = 0.02;

#if CUT
/// A cut shell's cut (m, > 0 kept): the top's by all four of the body's fields (the sleeve's in the tone), the
/// bottom's by the height.
fn cut_of(in: VsOut) -> f32 {
    let t4 = resident_texel(in.row, 4u);
    let tuck = select(in.fields.w - t4.w + CUT_TUCK, 1.0, t4.x > 0.5);
    let top = min(
        min(
            min((resident_texel(in.row, 0u).w - in.tone.x) * 0.55, in.fields.w - resident_texel(in.row, 1u).w),
            min(in.tone.y - resident_texel(in.row, 2u).w, in.tone.z - resident_texel(in.row, 3u).w),
        ),
        tuck,
    );
    let bottom = min(in.fields.w - resident_texel(in.row, 5u).w, t4.w - in.fields.w);
    return select(bottom, top, in.fields.z < 0.5);
}
#endif

#if PASS_COLOR
/// Microsurface (1 - roughness): each surface's own (`characterMaterial` `rough`), then painted clothes, matte hair,
/// polished shoes, the lips.
const GLOSS_BODY: f32 = 0.45;
const GLOSS_CLOTH: f32 = 0.15;
const GLOSS_HAIR: f32 = 0.5;
const GLOSS_BROW: f32 = 0.4;
const GLOSS_EYE: f32 = 0.75;
const GLOSS_MOUTH: f32 = 0.5;
const CLOTH_MICRO: f32 = 0.15;
const HAIR_MICRO: f32 = 0.38;
const POLISH_MICRO: f32 = 0.55;
/// The lips: how much of the lip's colour over the skin's, the shade under them, their gloss.
const LIP_MIX: f32 = 0.9;
const LIP_SHADE: f32 = 0.3;
const LIP_MICRO: f32 = 0.25;
/// The baked occlusion (tone.w): down to (1 - AO_DARK) at most, AO_GAIN a unit; the body's deeper with age.
const AO_DARK: f32 = 0.8;
const AO_GAIN: f32 = 1.5;
const AO_AGE: f32 = 0.6;
/// How dark an elder's age folds are.
const FOLD: f32 = 0.3;
/// The shade just under a loose garment's edge, and how far.
const EDGE_SHADE: f32 = 0.3;
const EDGE_REACH: f32 = 0.018;
/// The eye's catchlight (linear, emissive), as bright as the light on the eye.
const CATCHLIGHT: f32 = 0.85;
/// Skin: how far its light wraps past the terminator, what came round's colour, its highlight's share, its saturation.
const SKIN_WRAP: f32 = 0.3;
const SKIN_SCATTER: vec3f = vec3f(1.0, 0.52, 0.4);
const SKIN_SPECULAR: f32 = 0.55;
const SKIN_SATURATION: f32 = 0.88;
/// The white of the eye (linear), the upper lid's shade, the ball darker towards its corners.
const SCLERA: vec3f = vec3f(0.8, 0.775, 0.75);
const LID_SHADE: f32 = 0.45;
const EYE_ROUND: f32 = 0.3;
/// The line between two teeth: its half-width (of a tooth's), how dark.
const TOOTH_HALF: f32 = 0.05;
const TOOTH_DARK: f32 = 0.55;
/// The shirts (texel 4 r = 1 + n + its neck line / 4; `char_layout::SHIRT` n: 1 white, 2 charcoal, 3 grey, 4 apron).
const SHIRT_WHITE: vec3f = vec3f(0.78, 0.78, 0.74);
const SHIRT_CHARCOAL: vec3f = vec3f(0.036, 0.039, 0.046);
const SHIRT_GREY: vec3f = vec3f(0.357, 0.376, 0.406);
/// Fabric bands along the cuts: (width, the stitch line's distance from the edge), m on the fields.
const BAND_CUFF: vec2f = vec2f(0.022, 0.012);
const BAND_HEM: vec2f = vec2f(0.024, 0.013);
const BAND_RIB: vec2f = vec2f(0.016, 0.015);
const BAND_BINDING: vec2f = vec2f(0.011, 0.007);
const BAND_WAISTBAND: vec2f = vec2f(0.034, 0.03);
const BAND_WELT: vec2f = vec2f(0.012, 0.008);
/// Hair's highlight from the lights: strength, narrowness, how far a lock's middle shifts it; the sky's share of the
/// band painted for a light overhead.
const HAIR_GAIN: f32 = 5.0;
const HAIR_POWER: f32 = 40.0;
const HAIR_SHIFT: f32 = 0.35;
const HAIR_SKY: f32 = 0.4;
/// The mouth's share of the sky (PlayCanvas's `reflectivity` and `ambient`).
const MOUTH_SKY: f32 = 0.35;
/// The eye's clear coat's gloss (`clearCoatGloss`).
const COAT_GLOSS: f32 = 0.97;

/// What the colour sets for the light (the painted clothes' share, the lips', the catchlight, the occlusion, a lock's
/// middle) and what the lights add up (the skin's wrapped share and what of it came round the terminator; the clear
/// coat's highlights).
var<private> cloth: f32 = 0.0;
var<private> lip: f32 = 0.0;
var<private> catchlight: f32 = 0.0;
var<private> occ: f32 = 1.0;
var<private> lock: f32 = 0.5;
var<private> wrapped: f32 = 0.0;
var<private> wrap: f32 = 0.0;
var<private> coat_light: vec3f = vec3f(0.0);

/// A light's diffuse share (`lit.wgsl` `light_from`): Lambert, wrapped round the terminator on the skin.
fn own_diffuse(s: Surface, to: vec3f) -> f32 {
    let nl = dot(s.n, to);
    let lambert = max(nl, 0.0);
#if BODY
    let w = mix(lambert, max((nl + SKIN_WRAP) / (1.0 + SKIN_WRAP), 0.0), 1.0 - cloth);
    wrapped += w;
    wrap += w - lambert;
    return w;
#else
    return lambert;
#endif
}

/// A light's highlight: on hair a band across the strands where it lies across the half vector, else Blinn's (and
/// the eye's clear coat's beside it).
fn own_shine(s: Surface, to: vec3f, h: vec3f, c: vec3f) -> f32 {
#if HAIR
    let strand = normalize(normalize(vec3f(0.0, 1.0001, 0.0) - s.n * s.n.y) + s.n * (HAIR_SHIFT * (lock - 0.5)));
    let across = dot(strand, h);
    let lit = smoothstep(-0.1, 0.4, dot(s.n, to));
    return HAIR_GAIN * pow(sqrt(max(1.0 - across * across, 0.0)), HAIR_POWER) * lit;
#else
#if EYE
    coat_light += c * blinn(COAT_GLOSS, s.ng, h) * (0.04 + 0.96 * pow5(1.0 - saturate(dot(s.v, h))));
#endif
    return blinn(s.gloss, s.n, h);
#endif
}

/// Appearance texel `k` of the fragment's resident.
fn tx(in: VsOut, k: u32) -> vec4f {
    return resident_texel(in.row, k);
}

/// The baked occlusion's darkening, at `gain` a unit of `w` (tone.w).
fn ao(gain: f32, w: f32) -> f32 {
    return 1.0 - AO_DARK * clamp(gain * w, 0.0, 1.0);
}

/// Fabric: a band turned along a cut edge, `ws.x` m wide, with a stitch line `ws.y` m in, from `d` (m inside the
/// edge); x the band, y the stitch. Both fade out as they come under a few pixels rather than alias.
fn hem(d: f32, ws: vec2f) -> vec2f {
    let fw = max(fwidth(d), 1e-6);
    let band = (1.0 - smoothstep(ws.x - fw, ws.x + fw, d)) * smoothstep(1.5, 4.0, ws.x / fw);
    return vec2f(band, band * (1.0 - smoothstep(0.0, fw, abs(d - ws.y) - 0.001)) * min(0.002 / fw, 1.0));
}

/// The cloth's colour with its bands `h`: a little darker, or lighter on dark cloth; the stitch more so.
fn fabric(c: vec3f, h: vec2f) -> vec3f {
    let dark = 1.0 - smoothstep(0.015, 0.06, dot(c, LUM));
    let band = mix(c * 0.82, c * 1.4 + vec3f(0.006), dark);
    let stitch = mix(c * 0.6, c * 1.9 + vec3f(0.02), dark);
    return mix(mix(c, band, h.x), stitch, h.y);
}
#endif

#if WISP && PASS_COLOR
/// The wisps (character.ts `WISP`): strands on thin quads past the hair's edges, in cells `PER_M` a metre, three
/// layers each sparser and set off from the last.
const WISP_PER_M: f32 = 500.0;
const WISP_SHORT: f32 = 0.25;
const WISP_WIDE: f32 = 0.16;
const WISP_PARTED: vec2f = vec2f(0.04, 0.3);
const WISP_FINE: f32 = 0.4;
const WISP_ASIDE: f32 = 0.5;
const WISP_LEAN: f32 = 0.5;
const WISP_TUFT: vec2f = vec2f(7.0, 0.45);
const WISP_CURL: f32 = 0.35;
const WISP_BROKEN: vec2f = vec2f(5.0, 0.15);
const WISP_EVEN: vec2f = vec2f(0.5, 1.2);
const WISP_CUT: f32 = 0.1;
const WISP_FACING: f32 = 0.5;
/// `parts::WISPS_PX`: the face's size (px per 5 cm) over which the wisps thin in.
const WISPS_PX: vec2f = vec2f(4.0, 7.0);

/// Three numbers 0..1 a cell.
fn cell_hash(cell: f32) -> vec3f {
    return fract(sin(cell * vec3f(12.9898, 78.233, 37.719)) * 43758.5453);
}

/// A layer of strands at x (cells along the edge) and v (the quad's free length, 0..1): its cover of a pixel fw cells
/// by fv of that length.
fn strands(x: f32, v: f32, fw: f32, fv: f32, loose: f32) -> f32 {
    let h = cell_hash(floor(x));
    let tx = x / WISP_TUFT.x;
    let tuft = mix(cell_hash(floor(tx) + 0.5).x, cell_hash(floor(tx) + 1.5).x, smoothstep(0.0, 1.0, fract(tx)));
    let len = mix(WISP_SHORT, 1.0, mix(h.x, sqrt(h.x), loose)) * (1.0 - WISP_TUFT.y * tuft);
    let t = clamp(v / len, 0.0, 1.0);
    let parted = smoothstep(0.0, mix(WISP_PARTED.x, WISP_PARTED.y, h.y), t);
    let half_w = mix(0.5, WISP_WIDE, parted) * (1.0 - (1.0 - WISP_FINE) * t);
    let off = (h.y - 0.5) * WISP_ASIDE * parted
        + ((h.z - 0.5) * WISP_LEAN + loose * WISP_CURL * sin(t * 11.0 + h.x * 6.2832)) * t;
    let across = clamp((half_w - abs(fract(x) - 0.5 - off)) / fw + 0.5, 0.0, 1.0) * min(2.0 * half_w / fw, 1.0);
    let whole = 1.0 - loose * parted * (1.0 - WISP_BROKEN.y) * smoothstep(-0.3, 0.3, sin((v * WISP_BROKEN.x + h.z) * 6.2832));
    return mix(across * whole * clamp((len - v) / fv + 0.5, 0.0, 1.0), 1.0, step(v, 0.0));
}

/// A layer's mean cover at v: a strand of the middle length for all of them, as many as are that long.
fn wisp_mean(v: f32, loose: f32) -> f32 {
    let reach = 1.0 - 0.5 * WISP_TUFT.y;
    let t = clamp(v / (0.5 * reach), 0.0, 1.0);
    let parted = smoothstep(0.0, 0.5 * (WISP_PARTED.x + WISP_PARTED.y), t);
    let longer = 1.0 - clamp((v / reach - WISP_SHORT) / (1.0 - WISP_SHORT), 0.0, 1.0);
    let strand = 2.0 * WISP_WIDE * (1.0 - (1.0 - WISP_FINE) * t) * (1.0 - loose * (1.0 - WISP_BROKEN.y) * 0.5) * longer;
    return mix(mix(1.0, strand, parted), 1.0, step(v, 0.0));
}

/// The strands' cover of the pixel (fields: x m along the edge, y 0 at the root .. 1 at the quad's end, z how loose,
/// w the share of y over which they are still one): the layers', blurred into their mean where a pixel holds half a
/// cell or more, thinned out as the face gets small.
fn wisp_cover(f: vec4f) -> f32 {
    let x = f.x * WISP_PER_M;
    let v = (f.y - f.w) / max(1.0 - f.w, 1e-3);
    let loose = f.z;
    let fw = max(fwidth(x), 1e-5);
    let fv = max(fwidth(v), 1e-5);
    var none = 1.0;
    var scale = 1.0;
    for (var k = 0; k < 3; k++) {
        none *= 1.0 - strands(x * scale + f32(k) * 7.31, v, fw * scale, fv, loose);
        scale *= 0.71;
    }
    let mean = 1.0 - pow(1.0 - wisp_mean(v, loose), 3.0);
    return mix(1.0 - none, mean, smoothstep(WISP_EVEN.x, WISP_EVEN.y, fw))
        * smoothstep(WISPS_PX.x, WISPS_PX.y, 0.05 * WISP_PER_M / fw);
}
#endif

#if PASS_COLOR
/// The part's colour (linear; character.ts `gameSimAlbedo`): `n` the shading normal, `v` towards the eye.
fn colour_of(in: VsOut, n: vec3f, v: vec3f, front: bool) -> vec3f {
    let f = in.fields;
    let t = in.tone;
    let a = tx(in, 0u);
#if BODY
    let c1 = tx(in, 1u).w;
    let c2 = tx(in, 2u).w;
    let c3 = tx(in, 3u).w;
    let t4 = tx(in, 4u);
    let c5 = tx(in, 5u).w;
    let c6 = tx(in, 6u).w;
    // Painted clothes: the cover of the top, the bottom and the shoes (m, > 0 covered), edges a pixel wide.
    let g_top = min(min((a.w - f.x) * 0.55, f.y - c1), min(f.z - c2, f.w - c3));
    let g_bottom = min(min(t4.w - f.y, f.y - c5), (-0.5 - f.x) * 0.55);
    let g_shoe = c6 - f.y;
    let top = smoothstep(-1.0, 1.0, g_top / max(fwidth(g_top), 1e-5));
    let bottom = smoothstep(-1.0, 1.0, g_bottom / max(fwidth(g_bottom), 1e-5));
    let shoe = smoothstep(-1.0, 1.0, g_shoe / max(fwidth(g_shoe), 1e-5));
    cloth = max(max(top, bottom), shoe);
    // Fabric along the cuts; none on plain clothes (texel 4 r < 0: the towel, swimwear).
    let plain = select(1.0, 0.0, t4.x < -0.5);
    let hem_top = max(
        max(hem((a.w - f.x) * 0.55, BAND_CUFF), hem(f.y - c1, BAND_HEM)),
        max(hem(f.z - c2, BAND_RIB), hem(f.w - c3, BAND_BINDING)),
    ) * plain;
    let hem_bottom = max(hem(t4.w - f.y, BAND_WAISTBAND), hem(f.y - c5, BAND_HEM)) * plain;
    let hem_shoe = hem(g_shoe, BAND_WELT) * plain;
    // Skin: the resident's (against the reference: the material's albedo is white), blushed (tone.x), the lids'
    // crease and the line between the lips darker (y > 0), the lips tinted (y < 0), the age folds (z) as far as its
    // age (texel 4 g); on the lips z is how far they turn down at rest.
    var skin = a.rgb * clamp(vec3f(1.0) / max(tx(in, 5u).rgb, vec3f(0.01)), vec3f(0.0), vec3f(2.0));
    skin *= mix(vec3f(1.0), vec3f(0.98, 0.62, 0.6), clamp(t.x, 0.0, 1.0));
    lip = clamp(-t.y, 0.0, 1.0);
    let lip_down = select(0.0, t.z, t.y < 0.0);
    let fold = select(t.z, 0.0, t.y < 0.0);
    let lip_colour = mix(skin * vec3f(0.62, 0.34, 0.33), vec3f(0.42, 0.14, 0.13), 0.45);
    skin = mix(skin, lip_colour, LIP_MIX * lip) * (1.0 - 0.45 * clamp(t.y, 0.0, 1.0));
    skin *= (1.0 - LIP_SHADE * lip * clamp(lip_down, 0.0, 1.0)) * (1.0 - FOLD * clamp(fold * t4.y, 0.0, 1.0));
    let scalp = clamp(-f.z - 1.0, 0.0, 1.0) * tx(in, 7u).w;
    skin = mix(skin, tx(in, 3u).rgb * 0.7, scalp);
    // An open jacket's shirt on the torso from the waist to its neck line, and a collar above it; an apron's all over
    // the top; then the bands.
    let shirt_n = floor(t4.x) - 1.0;
    let white = shirt_n < 1.5 || shirt_n > 3.5;
    let shirt = select(select(SHIRT_GREY, SHIRT_CHARCOAL, shirt_n < 2.5), SHIRT_WHITE, white);
    let neck_y = fract(t4.x) * 4.0;
    let in_v = max(1.0 - smoothstep(neck_y - 0.008, neck_y, f.y), 1.0 - smoothstep(0.01, 0.014, f.z - c2));
    let shirt_mix = step(0.5, shirt_n)
        * max(step(3.5, shirt_n), (1.0 - smoothstep(0.1, 0.3, f.x)) * smoothstep(0.0, 0.01, f.y - t4.w) * in_v);
    let c_top = fabric(mix(tx(in, 1u).rgb, shirt, shirt_mix), hem_top);
    let c_bottom = fabric(tx(in, 2u).rgb, hem_bottom);
    let c_shoe = fabric(tx(in, 6u).rgb, hem_shoe);
    let over = mix(mix(skin, c_bottom, bottom), c_top, top);
    let under = mix(mix(skin, c_top, top), c_bottom, bottom);
    occ = ao(AO_GAIN + AO_AGE * t4.y, t.w);
    // The shade under a loose garment's edge (it stands a step off what is under it).
    let t8 = tx(in, 8u);
    let under_top = (1.0 - smoothstep(0.0, EDGE_REACH, -g_top)) * (1.0 - top) * select(1.0 - bottom, 1.0, t4.x > 0.5) * t8.x;
    let under_bottom = (1.0 - smoothstep(0.0, EDGE_REACH, -g_bottom)) * (1.0 - bottom) * (1.0 - top) * t8.y;
    let edge = 1.0 - EDGE_SHADE * max(under_top, under_bottom) * (1.0 - shoe);
    // Under a worn shell (texel 8 a: 1 the bottom, 2 the top, 3 both) what is painted is its inside: in its shade
    // (the top's from a little way in); not on the low-detail body, the cloth far off.
    let shells = t8.w;
    let inside = max(
        step(0.5, shells - 2.0 * step(1.5, shells)) * bottom * select(1.0, 1.0 - top, t4.x > 0.5),
        step(1.5, shells) * smoothstep(CUT_WITHIN.x, CUT_WITHIN.y, g_top) * select(1.0 - bottom, 1.0, t4.x > 0.5),
    ) * (1.0 - shoe) * f32(in.far == 0u);
    return mix(select(under, over, t4.x > 0.5), c_shoe, shoe) * occ * edge * (1.0 - (1.0 - CUT_LINING) * inside);
#elif CUT
    // The trousers' shell (fields.w the body's height, as the cuts are) or a long top's (the body's fields in the
    // tone): the garment's colour with its cuts' bands, its inside (the back faces) in the legs' shade.
    let t4 = tx(in, 4u);
    let plain = select(1.0, 0.0, t4.x < -0.5);
    let hem_cut = max(hem(t4.w - f.w, BAND_WAISTBAND), hem(f.w - tx(in, 5u).w, BAND_HEM)) * plain;
    let hem_tops = max(
        max(hem((a.w - t.x) * 0.55, BAND_CUFF), hem(f.w - tx(in, 1u).w, BAND_HEM)),
        max(hem(t.y - tx(in, 2u).w, BAND_RIB), hem(t.z - tx(in, 3u).w, BAND_BINDING)),
    ) * plain;
    let c = select(fabric(tx(in, 2u).rgb, hem_cut), fabric(tx(in, 1u).rgb, hem_tops), f.z < 0.5);
    return c * select(CUT_LINING, 1.0, front) * ao(AO_GAIN, t.w);
#elif CLOTH
    // Shells: the top's, the bottom's or the shoes' colour (fields.z), a skirt's or a jacket's hem (fields.x: the
    // distance from it), soles darker (flag 1); shoes' light midsole (flag 4), the collar's dark lining (a negative
    // hem distance), laces across the instep (fields.w: m off its middle; x: m from the collar).
    let hem_shell = hem(f.x, BAND_HEM) * select(0.0, 1.0, abs(f.y - 3.0) < 0.5 || f.z < 0.5);
    let c = fabric(select(select(tx(in, 6u).rgb, tx(in, 2u).rgb, f.z < 1.5), tx(in, 1u).rgb, f.z < 0.5), hem_shell);
    var col = c * select(1.0, 0.35, f.z > 1.5 && abs(f.y - 1.0) < 0.5);
    let bar = f.x / 0.012;
    let bar_aa = fwidth(bar);
    let lace_w = fwidth(f.w);
    let lace = (1.0 - smoothstep(0.009 - lace_w, 0.009 + lace_w, abs(f.w)))
        * (1.0 - smoothstep(0.06, 0.065, f.x)) * smoothstep(0.01, 0.014, f.x)
        * mix(smoothstep(0.28 - bar_aa, 0.28 + bar_aa, abs(fract(bar) - 0.5)), 0.44, smoothstep(0.25, 0.5, bar_aa));
    let lace_colour = select(c * 0.45, mix(c, vec3f(0.85), 0.7), dot(c, vec3f(0.333)) < 0.3);
    let is_shoe = f.z > 1.5;
    col = select(col, vec3f(0.8, 0.78, 0.74), is_shoe && abs(f.y - 4.0) < 0.5);
    col = mix(col, c * 0.3, select(0.0, 1.0 - smoothstep(-0.002, 0.0, f.x), is_shoe));
    return mix(col, lace_colour, select(0.0, lace, is_shoe)) * ao(AO_GAIN, t.w);
#elif HAIR
    // The hair's colour in clumps (tone.z: light in a lock's middle), darker deep in (tone.y) and where enclosed
    // (tone.w); on dark hair the clumps and a sheen band round the crown lifted towards a lighter tint.
    let hc = tx(in, 3u).rgb;
    let dark = 1.0 - smoothstep(0.015, 0.1, dot(hc, LUM));
    let tint = min(hc * 1.7 + vec3f(0.075, 0.066, 0.058), vec3f(1.0));
    let clump = mix(0.5, t.z, 1.0 - smoothstep(0.2, 0.5, fwidth(t.z)));
    let down = normalize(vec3f(0.0, 1.0001, 0.0) - n * n.y);
    let half_v = normalize(v + vec3f(0.0, 1.0, 0.0));
    let th = dot(down, half_v);
    let hs = 1.0 - th * th;
    let band = mix(pow(hs, 6.0), 0.35 * hs * hs, smoothstep(0.08, 0.25, fwidth(th)))
        * smoothstep(0.0, 0.35, dot(n, half_v)) * mix(0.6, 1.2, clump);
    var col = mix(hc * (1.0 + 0.45 * (clump - 0.5)), tint, 0.28 * dark * clump);
    col = mix(col, tint, HAIR_SKY * band * mix(0.3, 0.75, dark));
    return col * (1.0 - 0.5 * clamp(t.y, 0.0, 1.0)) * ao(AO_GAIN, t.w);
#elif BROW
    return tx(in, 3u).rgb * 0.45;
#elif LASH
    return vec3f(0.03, 0.022, 0.02);
#elif EYE
    // Sclera, the iris (a darker limbal ring at its edge) and the pupil (fields: offset from the iris centre, iris
    // radius, pupil radius); a catchlight up and to the viewer's left of the pupil.
    let r = length(f.xy);
    let aa = max(fwidth(r), 1e-5);
    let cr = length(f.xy - vec2f(0.38, 0.42) * f.z);
    catchlight = 1.0 - smoothstep(0.2 * f.z - aa, 0.2 * f.z + aa, cr);
    var eye = tx(in, 7u).rgb;
    eye = select(vec3f(0.24, 0.14, 0.07), eye, dot(eye, vec3f(1.0)) > 0.001);
    let iris = 1.0 - smoothstep(f.z - aa, f.z + aa, r);
    let pupil = 1.0 - smoothstep(f.w - aa, f.w + aa, r);
    let ring = smoothstep(f.z * 0.62, f.z, r);
    let iris_colour = eye * (1.0 - 0.55 * ring) * (0.85 + 0.3 * smoothstep(f.w, f.z * 0.7, r));
    let lid = 1.0 - LID_SHADE * smoothstep(0.1 * f.z, 1.5 * f.z, f.y);
    let round = 1.0 - EYE_ROUND * smoothstep(1.2 * f.z, 2.6 * f.z, r);
    return mix(mix(SCLERA, iris_colour, iris), vec3f(0.02), pupil) * lid * round;
#elif MOUTH
    // The tongue red (tone.x), shaded (tone.y); the mouth plate (tone.y 1) dark red; the teeth (neither) with a dark
    // line between one and the next (tone.z counts them from the middle one), evened out where too small to show.
    // (The teeth's and the tongue's materials in one row: only the teeth's albedo shows, the tongue being all red
    // (tone.x 1) and its plate all dark.)
    let albedo = vec3f(1.0, 0.96, 0.9);
    let shade = clamp(t.y, 0.0, 1.0);
    let tooth = (1.0 - clamp(t.x, 0.0, 1.0)) * (1.0 - smoothstep(0.6, 0.7, shade));
    let tw = fwidth(t.z);
    var gap = 1.0 - smoothstep(TOOTH_HALF - tw, TOOTH_HALF + tw, abs(fract(t.z + 0.5) - 0.5));
    gap = mix(gap, 2.0 * TOOTH_HALF, smoothstep(0.2, 0.45, tw));
    let c = mix(albedo, vec3f(0.6, 0.17, 0.17), clamp(t.x, 0.0, 1.0)) * (1.0 - 0.6 * shade) * (1.0 - TOOTH_DARK * tooth * gap);
    return mix(c, vec3f(0.09, 0.018, 0.022), smoothstep(0.7, 1.0, shade));
#else
    return vec3f(1.0);
#endif
}

/// The part's microsurface (1 - roughness).
fn gloss_of(in: VsOut) -> f32 {
#if BODY
    return mix(mix(GLOSS_BODY, CLOTH_MICRO, cloth), LIP_MICRO, lip);
#elif CLOTH
    let polish = step(1.5, in.fields.z) * step(4.5, in.fields.y) * step(in.fields.y, 5.5);
    return mix(GLOSS_CLOTH, POLISH_MICRO, polish);
#elif HAIR
    return min(GLOSS_HAIR, HAIR_MICRO);
#elif BROW || LASH
    return GLOSS_BROW;
#elif EYE
    return GLOSS_EYE;
#else
    return GLOSS_MOUTH;
#endif
}

#if CUT && CUTOUT
// The cut's cover as its sample mask (`surface.wgsl` `Cut`: the scene's format has no alpha for alpha to coverage).
struct Cut {
    @location(0) colour: vec4f,
    @builtin(sample_mask) mask: u32,
}

@fragment
fn fs(in: VsOut, @builtin(front_facing) front: bool) -> Cut {
    let colour = shade(in, front);
    return Cut(colour, select((1u << u32(colour.a * 4.0 + 0.5)) - 1u, 0xfu, ALPHA_TEST));
}
#else
@fragment
fn fs(in: VsOut, @builtin(front_facing) front: bool) -> @location(0) vec4f {
    return shade(in, front);
}
#endif

fn shade(in: VsOut, front: bool) -> vec4f {
    // (Every derivative first, in uniform flow.)
    var alpha = 1.0;
#if CUT
    let cut = cut_of(in);
    alpha = clamp(cut / max(fwidth(cut), 1e-6) + 0.5, 0.0, 1.0);
#endif
#if WISP
    alpha = wisp_cover(in.fields);
#endif
    // (Open hems and collars, hair cards and lashes show their insides, lit from that side.)
    var normal = normalize(in.normal) * select(-1.0, 1.0, front);
    let to_eye = normalize(frame.eye.xyz - in.world);
#if WISP
    // Strands have no side to be seen edge-on: where their quad stands across the view its normal turns to the eye.
    normal = normalize(normal + to_eye * max(WISP_FACING - dot(normal, to_eye), 0.0));
#endif
    lock = in.tone.z;
    let albedo = colour_of(in, normal, to_eye, front);
#if CUT && CUTOUT
    if (ALPHA_TEST && alpha < CUT_TEST) {
        discard;
    }
#endif
#if WISP
    // (The alpha test on the cover's root, as today's; the blend draws the rest. Today's material is also its MSAA
    // coverage, each taking the root: blended alone, the cover itself gives the same picture.)
    if (sqrt(alpha) < WISP_CUT) {
        discard;
    }
#endif
    var s = surface_at(in.world, normal);
    s.albedo = albedo;
    s.gloss = gloss_of(in);
    s.contact = contact_at(in.clip);
    let skin = 1.0 - cloth;
#if BODY
    s.saturation = mix(s.saturation, SKIN_SATURATION, skin);
#endif
    let here = room_here(s.world, s.n);
    var sun_share = 1.0;
    var l = light_room_sky(s, here, &sun_share);
#if MOUTH
    l.ambient *= MOUTH_SKY;
    l.reflection *= MOUTH_SKY;
#endif
    light_lamps(&l, s, here);
    light_sun(&l, s, sun_share);
#if BODY
    // Skin: what came round the terminator turned red, the highlight weak (weaker in a crease, which reflects no sky
    // either).
    let scatter = mix(vec3f(1.0), SKIN_SCATTER, skin * wrap / max(wrapped, 1e-4));
    l.fill *= scatter;
    l.direct *= scatter;
    l.specular *= mix(1.0, SKIN_SPECULAR * occ, skin);
    l.reflection *= mix(1.0, occ, skin);
#endif
    var pbr = light_pbr(l, s);
#if EYE
    // The catchlight as bright as the light on the eye; the clear coat over the rest (PlayCanvas's combine).
    s.emissive = vec3f(CATCHLIGHT * catchlight) * clamp(dot(l.fill + l.direct + l.ambient, LUM), 0.05, 1.0);
    let coat = 0.04 + 0.96 * pow5(1.0 - saturate(dot(s.v, s.ng)));
    pbr = pbr * (1.0 - coat) + coat_light * frame.look.y + reflected_sky(reflect(-s.v, s.ng), COAT_GLOSS) * coat;
#endif
    return vec4f(light_look(pbr, l, s), alpha);
}
#elif CUT
@fragment
fn fs(in: VsOut) {
    if (cut_of(in) < 0.0) {
        discard;
    }
}
#endif
