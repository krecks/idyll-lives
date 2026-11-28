// The residents' surfaces, R-06's stand-in until H-02 writes them (RUST-PLAN.md 3 "Residents"; today's
// shaders/character.ts fragment stage): each part drawn from the skinned arena (`lib/skinned.wgsl`) in the lit core's
// light, in the resident's own colours by the simplest rule: skin, with the top, the bottom and the shoes painted
// where the body's fields lie inside the garments' cuts; a shell in its garment's colour; hair, brows and lashes in
// the hair's; the eyes' whites and irises; the mouth. A cut shell ends at the resident's own cut. Not here (H-02):
// hems, bands and stitches, laces, shirts in a jacket's V, the skin's wrap light and scatter, lips and creases, the
// hair's band highlight, the wisps (drawn as nothing), the eyes' catchlight, the baked occlusion, the insides' shade.
//@ pipeline resident_body passes=main,mirror,prepass vertex=none defines=BODY
//@ pipeline resident_cloth passes=main,mirror,prepass vertex=none cull=none defines=CLOTH
//@ pipeline resident_shell passes=main,mirror,prepass vertex=none cutout cull=none defines=CLOTH,CUT
//@ pipeline resident_hair passes=main,mirror,prepass vertex=none cull=none defines=HAIR
//@ pipeline resident_wisps passes=main,mirror vertex=none blend=alpha cull=none depth=test defines=HAIR,WISP
//@ pipeline resident_brow passes=main,mirror vertex=none cull=none defines=BROW
//@ pipeline resident_lash passes=main,mirror vertex=none cull=none defines=LASH
//@ pipeline resident_eye passes=main,mirror vertex=none defines=EYE
//@ pipeline resident_mouth passes=main,mirror vertex=none defines=MOUTH
//@ pipeline resident_depth passes=sun,lamp vertex=none cull=none
//@ pipeline resident_depth_cutout passes=sun,lamp vertex=none cutout cull=none defines=CLOTH,CUT
#include "lib/skinned.wgsl"
#if PASS_COLOR
#include "lamps.wgsl"
#endif

#if CUTOUT && PASS_COLOR
/// Off where MSAA does alpha-to-coverage (a preset value: one compile each, RUST-PLAN.md 2.2).
override ALPHA_TEST: bool = true;
#endif

struct VsOut {
    @builtin(position) clip: vec4f,
    @location(0) world: vec3f,
    @location(1) normal: vec3f,
    @location(2) fields: vec4f,
    @location(3) tone: vec4f,
    @location(4) @interpolate(flat) row: u32,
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

#if CUT
/// A cut shell's cut (m, > 0 kept): the top's by the body's fields under it, the bottom's by the height.
fn cut_of(in: VsOut) -> f32 {
    let t4 = resident_texel(in.row, 4u);
    let tuck = select(in.fields.w - t4.w + 0.02, 1.0, t4.x > 0.5);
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
/// The part's base colour (linear) and roughness.
fn colour_of(in: VsOut) -> vec4f {
    let skin = resident_texel(in.row, 0u);
    let hair = resident_texel(in.row, 3u).rgb;
#if BODY
    let f = in.fields;
    let t4 = resident_texel(in.row, 4u);
    let g_top = min(
        min((skin.w - f.x) * 0.55, f.y - resident_texel(in.row, 1u).w),
        min(f.z - resident_texel(in.row, 2u).w, f.w - resident_texel(in.row, 3u).w),
    );
    let g_bottom = min(min(t4.w - f.y, f.y - resident_texel(in.row, 5u).w), (-0.5 - f.x) * 0.55);
    let shoe = resident_texel(in.row, 6u);
    let scalp = clamp(-f.z - 1.0, 0.0, 1.0) * resident_texel(in.row, 7u).w;
    var c = mix(skin.rgb, hair * 0.7, scalp);
    let top = resident_texel(in.row, 1u).rgb;
    let bottom = resident_texel(in.row, 2u).rgb;
    // (The top painted over the bottom, or under it.)
    if (t4.x > 0.5) {
        c = mix(mix(c, bottom, step(0.0, g_bottom)), top, step(0.0, g_top));
    } else {
        c = mix(mix(c, top, step(0.0, g_top)), bottom, step(0.0, g_bottom));
    }
    c = mix(c, shoe.rgb, step(0.0, shoe.w - f.y));
    let cloth = max(max(step(0.0, g_top), step(0.0, g_bottom)), step(0.0, shoe.w - f.y));
    return vec4f(c, mix(0.55, 0.85, cloth));
#elif CUT
    return vec4f(select(resident_texel(in.row, 2u).rgb, resident_texel(in.row, 1u).rgb, in.fields.z < 0.5), 0.85);
#elif CLOTH
    let c = select(
        select(resident_texel(in.row, 6u).rgb, resident_texel(in.row, 2u).rgb, in.fields.z < 1.5),
        resident_texel(in.row, 1u).rgb,
        in.fields.z < 0.5,
    );
    return vec4f(c, 0.85);
#elif HAIR
    return vec4f(hair, 0.62);
#elif BROW
    return vec4f(hair, 0.6);
#elif LASH
    return vec4f(0.16, 0.12, 0.1, 0.6);
#elif EYE
    return vec4f(mix(vec3f(0.8, 0.775, 0.75), resident_texel(in.row, 7u).rgb, clamp(in.fields.x, 0.0, 1.0)), 0.25);
#elif MOUTH
    return vec4f(0.85, 0.8, 0.8, 0.5);
#else
    return vec4f(skin.rgb, 0.55);
#endif
}

@fragment
fn fs(in: VsOut, @builtin(front_facing) front: bool) -> @location(0) vec4f {
    var alpha = 1.0;
#if CUT
    alpha = step(0.0, cut_of(in));
#if CUTOUT
    if (ALPHA_TEST && alpha < 0.5) {
        discard;
    }
#endif
#endif
#if WISP
    // (The strands are H-02's: nothing drawn until then.)
    alpha = 0.0;
#endif
    let normal = normalize(in.normal) * select(-1.0, 1.0, front);
    var s = surface_at(in.world, normal);
    let c = colour_of(in);
    s.albedo = c.rgb;
    s.gloss = 1.0 - c.a;
    s.contact = contact_at(in.clip);
    let here = room_here(s.world, s.n);
    var sun_share = 1.0;
    var l = light_room_sky(s, here, &sun_share);
    light_lamps(&l, s, here);
    light_from(&l, s, frame.sun_dir.xyz, frame.sun_colour.rgb * (sun_share * sun_shadow(s.world, s.ng)));
    return vec4f(light_look(light_pbr(l, s), l, s), alpha);
}
#elif CUT
@fragment
fn fs(in: VsOut) {
    if (cut_of(in) < 0.0) {
        discard;
    }
}
#endif
