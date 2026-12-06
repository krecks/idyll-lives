// Unpacking the vertex and instance formats; colours as the look was tuned (non-sRGB maps decoded by pow 2.2).

fn decode_colour(c: vec3f) -> vec3f {
    return pow(max(c, vec3f(0.0)), vec3f(2.2));
}

fn unpack_colour(c: u32) -> vec4f {
    return unpack4x8unorm(c);
}

/// A normal stored as snorm16 in the first three lanes of a `sint16x4` attribute.
fn unpack_normal(n: vec4i) -> vec3f {
    return normalize(max(vec3f(n.xyz) / 32767.0, vec3f(-1.0)));
}

/// The material slot in the fourth lane.
fn unpack_slot(n: vec4i) -> u32 {
    return u32(n.w) & 0xffffu;
}
