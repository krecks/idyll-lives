// The soft look (RUST-PLAN.md 3 "Soft look / Classic"; today's shaders/softLook.ts): the light that falls on a
// surface (the sun and the lamps with their cast shadows, the sky's fill) keeps its amount and colour but is drawn
// again as a wide ramp; what is around it (the sky's ambient, the reflections) stays at a fraction, so shadows are
// cool and readable instead of dark. A soft rim and a little more saturation finish it. Soft or Classic is a
// uniform (`frame.look.x`): the switch compiles nothing.

const LUM: vec3f = vec3f(0.2126, 0.7152, 0.0722);

/// `pbr`: the whole lit colour. `direct`: the part of it that is the diffuse colour times the light falling on the
/// surface. `base`: the colour the ramp draws (metals in their own). `nv`: normal · the eye's way.
fn soft_look(pbr: vec3f, direct: vec3f, base: vec3f, nv: f32, saturation: f32) -> vec3f {
    let ambient = max(pbr - direct, vec3f(0.0));
    let light = direct / max(dot(base, LUM), 0.06);
    let amount = dot(light, LUM);
    let colour = light / max(amount, 1e-3);
    let shade = mix(vec3f(0.72, 0.8, 1.15), vec3f(2.3, 2.15, 1.85), smoothstep(0.0, 1.3, amount));
    var soft = ambient * 0.6 + base * shade * colour * clamp(amount * 0.42, 0.0, 1.0);
    soft *= 1.0 + 0.35 * pow(1.0 - max(nv, 0.0), 3.0);
    soft = mix(vec3f(dot(soft, LUM)), soft, saturation);
    return max(soft, vec3f(0.0));
}
