// The stand-in surface (build.rs `PLANNED`): what a planned surface file's pipelines compile until the file is
// written. Its weight is a lit surface's: material and texture reads, a normal map, GGX and Lambert, 3 × 3 PCF of
// the sun map, the room's lamps with their shadow layers, fog and the soft ramp. Never drawn.
#include "lib/vertex.wgsl"

#if STANDIN
const SALT: f32 = STANDIN_SALT;
#else
const SALT: f32 = 0.0;
#endif

#if CUTOUT
/// Off where MSAA does alpha-to-coverage (a preset value: one compile each, RUST-PLAN.md 2.2).
override ALPHA_TEST: bool = true;
#endif

struct VsOut {
    @builtin(position) clip: vec4f,
    @location(0) world: vec3f,
    @location(1) normal: vec3f,
    @location(2) colour: vec4f,
    @location(3) uv: vec2f,
    @location(4) @interpolate(flat) slot: u32,
}

@vertex
fn vs(v: VertexIn) -> VsOut {
    let i = instance_at(v.instance);
    let l = local_vertex(v);
    var o: VsOut;
    o.world = transform_point(i, l.pos);
    o.normal = transform_normal(i, l.normal);
    o.colour = l.colour * unpack_colour(i.colour);
    o.uv = l.uv;
    o.slot = l.slot + (i.extra & 0xffu);
#if PASS_SHADOW
    o.clip = frame.sun_proj * vec4f(o.world, 1.0);
#else
    o.clip = frame.view_proj * vec4f(o.world, 1.0);
#endif
    if ((i.flags & FLAG_HIDDEN) != 0u) {
        o.clip = vec4f(0.0, 0.0, -2.0, 1.0);
    }
    return o;
}

fn ggx(n: vec3f, v: vec3f, l: vec3f, rough: f32) -> f32 {
    let h = normalize(v + l);
    let a = rough * rough;
    let a2 = a * a;
    let nh = max(dot(n, h), 0.0);
    let d = nh * nh * (a2 - 1.0) + 1.0;
    let nv = max(dot(n, v), 1e-4);
    let nl = max(dot(n, l), 1e-4);
    let k = a * 0.5;
    let g = (nv / (nv * (1.0 - k) + k)) * (nl / (nl * (1.0 - k) + k));
    return a2 / max(3.14159265 * d * d, 1e-6) * g / (4.0 * nv * nl);
}

fn sun_shadow(world: vec3f, n: vec3f) -> f32 {
    let p = frame.sun_proj * vec4f(world + n * 0.05, 1.0);
    let uv = p.xy / p.w * vec2f(0.5, -0.5) + 0.5;
    let texel = 1.0 / vec2f(textureDimensions(sun_map));
    var sum = 0.0;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            sum += textureSampleCompareLevel(sun_map, cmp_smp, uv + vec2f(f32(x), f32(y)) * texel, p.z / p.w);
        }
    }
    let r2 = dot(uv - 0.5, uv - 0.5) * 4.0;
    return mix(1.0, sum / 9.0, 1.0 - smoothstep(0.85, 1.0, r2));
}

fn lamp_light(lamp: Lamp, world: vec3f, n: vec3f, v: vec3f, rough: f32) -> vec3f {
    let to = lamp.pos.xyz - world;
    let d2 = max(dot(to, to), 1e-4);
    let l = to * inverseSqrt(d2);
    let window = saturate(1.0 - pow(d2 / (lamp.pos.w * lamp.pos.w), 2.0));
    var fall = window * window / d2;
    let cone = dot(-l, lamp.dir.xyz);
    if (lamp.dir.w > -0.5) {
        fall *= smoothstep(lamp.dir.w, lamp.dir.w + 0.1, cone);
    }
    var lit = 1.0;
    if (lamp.colour.w > 0.0) {
        let p = frame.sun_proj * vec4f(world, 1.0);
        let uv = p.xy / p.w * vec2f(0.5, -0.5) + 0.5;
        lit = mix(1.0, textureSampleCompareLevel(lamp_maps, cmp_smp, uv, i32(lamp.colour.w) - 1, p.z / p.w), 0.8);
    }
    let nl = max(dot(n, l), 0.0);
    return lamp.colour.rgb * fall * lit * nl * (1.0 + ggx(n, v, l, rough));
}

fn soft_ramp(c: vec3f, nl: f32) -> vec3f {
    let ramp = smoothstep(0.0, 1.3, nl);
    let shade = mix(vec3f(0.42, 0.45, 0.6), vec3f(1.0), ramp);
    let grey = dot(c, vec3f(0.2126, 0.7152, 0.0722));
    return mix(vec3f(grey), c * shade, 1.15);
}

#if PASS_COLOR
@fragment
fn fs(in: VsOut, @builtin(front_facing) front: bool) -> @location(0) vec4f {
    let mat = materials[in.slot];
    let uv = in.uv * mat.uv.xy + mat.uv.zw;
    // Sampled before any branch on a varying (Tint's uniformity rule, RUST-PLAN.md 3).
    let base = textureSample(albedo_maps, smp, uv, mat.layers.x);
    let bump = textureSample(normal_maps, smp, uv, mat.layers.y).xyz * 2.0 - 1.0;
    let ao = textureLoad(ao_map, vec2u(in.clip.xy * 0.5), 0).r;
    let colour = decode_colour(base.rgb) * in.colour.rgb;
    let alpha = base.a * in.colour.a;
#if CUTOUT
    if (ALPHA_TEST && alpha < 0.5) {
        discard;
    }
#endif
    var n = normalize(in.normal);
    if (!front) {
        n = -n;
    }
    let t = normalize(cross(n, vec3f(0.0, 1.0, 0.0)) + vec3f(1e-4, 0.0, 0.0));
    n = normalize(n + (t * bump.x + cross(n, t) * bump.y) * mat.rough_metal.z);
    let v = normalize(frame.eye.xyz - in.world);
    let l = frame.sun_dir.xyz;
    let rough = clamp(mat.rough_metal.x, 0.04, 1.0);
    let metal = mat.rough_metal.y;
    let nl = max(dot(n, l), 0.0);
    let sun = sun_shadow(in.world, n) * frame.sun_dir.w;
    let f0 = mix(vec3f(0.04), colour, metal);
    let fres = f0 + (1.0 - f0) * pow(1.0 - max(dot(n, v), 0.0), 5.0);
    var light = frame.sun_colour.rgb * sun * nl * (colour * (1.0 - metal) + fres * ggx(n, v, l, rough));
    let hemi = mix(frame.ground.rgb, frame.sky.rgb, n.y * 0.5 + 0.5);
    let dims = textureDimensions(room_mask);
    let room_id = textureLoad(room_mask, min(vec2u(in.clip.xy), dims - 1u), 0).r;
    let room = rooms[room_id];
    light += hemi * colour * ao + room.bounce.rgb * colour * ao;
    let count = min(room.lamps[0], 7u);
    for (var k = 0u; k < count; k++) {
        light += lamp_light(lamps[room.lamps[k + 1u]], in.world, n, v, rough) * colour;
    }
    light += mat.emissive.rgb;
    if (frame.look.x > 0.5) {
        light = soft_ramp(light, nl * sun);
    }
    let dist = length(frame.eye.xyz - in.world);
    let fog = 1.0 - exp(-pow(dist * frame.fog.w, 2.0));
    light = mix(light, decode_colour(frame.fog.rgb), fog);
    switch (u32(frame.look.z)) {
        case 1u: { light = colour; }
        case 2u: { light = n * 0.5 + 0.5; }
        default: {}
    }
    return vec4f(light * frame.look.y + SALT * 1e-9, alpha);
}
#elif CUTOUT
@fragment
fn fs(in: VsOut) {
    let mat = materials[in.slot];
    let a = textureSample(albedo_maps, smp, in.uv * mat.uv.xy + mat.uv.zw, mat.layers.x).a * in.colour.a;
    if (a < 0.5 + SALT * 1e-9) {
        discard;
    }
}
#endif
