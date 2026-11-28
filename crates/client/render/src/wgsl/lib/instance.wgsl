// An instance row and its transform (RUST-PLAN.md 2.2): the vertex stage reads `visible[instance_index]`
// (instance_index counts from the draw's first instance).
#include "lib/bind.wgsl"

const FLAG_HIDDEN: u32 = 1u;
/// Kept out of the lamps (`instances.rs` `flags::NO_LAMPS`).
const FLAG_NO_LAMPS: u32 = 1u << 10u;

fn instance_at(instance_index: u32) -> Instance {
    return instances[visible[instance_index]];
}

fn transform_point(i: Instance, p: vec3f) -> vec3f {
    let h = vec4f(p, 1.0);
    return vec3f(dot(i.m0, h), dot(i.m1, h), dot(i.m2, h));
}

/// The normal through a non-uniformly scaled transform: (M⁻¹)ᵀ n, from the rows' cross products.
fn transform_normal(i: Instance, n: vec3f) -> vec3f {
    let a = i.m0.xyz;
    let b = i.m1.xyz;
    let c = i.m2.xyz;
    let det = dot(a, cross(b, c));
    return normalize(vec3f(dot(cross(b, c), n), dot(cross(c, a), n), dot(cross(a, b), n)) * sign(det));
}
