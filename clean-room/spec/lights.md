# Light falloffs: the spot cone and the sun map's edge fade

## 1. `crates/client/render/src/wgsl/rooms.wgsl`: the physical spot cone

Derived item: inside **`fn lamp_spot(spot: vec3f, inner: f32, outer: f32, l: vec3f) -> f32`**, the branch for a
lamp with **no inner cone** (`inner <= outer + 1e-4`), and its constant `CONE_EDGE` (removed). Stubbed to return
1.0 there. Ours and staying: the rest of `lamp_spot` (all round when `inner < ALL_ROUND_COS` (−0.5): 1; with an
inner cone, the glTF/KHR_lights_punctual smooth cone `saturate((c − outer)/(inner − outer))²`),
`lamp_falloff`, `lamp_shadow_cone`, everything else in the file. Caller: `lamps.wgsl` `lamp(...)`:
`lamp_spot(lamp.dir.xyz, lamp.cone.x, lamp.cone.y, -d)`.

Inputs: `spot` the lamp's axis (unit), `outer` the cosine of the cone's half-angle, `l` from the lamp to the
fragment (unit); `c = dot(l, spot)`.

Behaviour: a **spherical Gaussian lobe** about the axis: `exp2(κ·(c − 1))` (equivalently `exp(κ'·(c − 1))`), 1 on
the axis (c = 1), its sharpness κ chosen so that the lobe is exactly **1/100 at the cone's edge** (c = outer);
`1 − outer` floored at 1e-4 (a zero-width cone stays finite). Smooth and never zero; outside the cone it keeps
falling.

Vectors (1e-6 absolute, or 1e-4 relative below 0.01):

| inner | outer | c | lamp_spot |
|---|---|---|---|
| −0.9 | −0.95 | 0.3 | 1 (all round, ours) |
| 0.5 | 0.5 | 1.0 | 1.000000 |
| 0.5 | 0.5 | 0.75 | 0.100000 |
| 0.5 | 0.5 | 0.5 | 0.010000 |
| 0.5 | 0.5 | 0.0 | 0.000100 |
| 0.7 | 0.7 | 0.7 | 0.010000 |
| 0.9 | 0.9 | 0.95 | 0.100000 |
| 0.9 | 0.5 | 0.8 | 0.562500 (inner cone, ours) |
| 0.9 | 0.5 | 0.4 | 0 (inner cone, ours) |

Test: `crates/client/render/tests/rooms.rs` `the_lamps_fall_off_and_keep_to_their_rooms_as_tuned` runs the WGSL on
the GPU and compares with a CPU model; that model's no-inner-cone branch is stubbed (`todo!`): rewrite it from
this spec. Its last assert (a hundredth at the edge) stays. Must stay identical (the lamps were tuned on it): no
re-take.

## 2. `crates/client/render/src/wgsl/lit.wgsl`: the sun map's edge fade

Derived item: the **`fade`** value in **`fn sun_shadow(world: vec3f, ng: vec3f) -> f32`** (one expression;
stubbed to `0.0`, i.e. no fade). Ours and staying: the rest of `sun_shadow` (the normal offset `lift`, the
projection `c = frame.sun_proj · (world + ng·lift, 1)`, the early-out when there is no map or `fade >= 1`, the
3×3 PCF read `shadow_pcf3`, and `mix(1, mix(lit, 1, fade), frame.sun_dir.w)`).
Callers: `lit.wgsl` (sun light), `surface.wgsl`, `lib/standin.wgsl`.

Behaviour: `c.xy` is the point in the sun map's clip space (−1..1 across the square map). Let
`r² = saturate(dot(c.xy, c.xy))` (squared distance from the map's centre, clamped to 1). The fade is 0 inside
`r² ≤ 1 − w` with `w = frame.sun_map.z` (`units.rs` `SHADOW_EDGE_FADE` = 0.15), rises **smoothly (cubic
Hermite smoothstep)** to 1 at `r² = 1`, and must be **exactly 1 at and past r² = 1** (so the `fade >= 1.0`
early-out skips the map reads there; mind that a smoothstep whose upper edge is exactly 1 reaches 1 there in
f32; a hair above 1 for the upper edge is fine too). A shadow therefore fades to lit near the circle inscribed
in the map, never cuts off at the square's edge.

Vectors (w = 0.15; 1e-5):

| r² | fade |
|---|---|
| 0, 0.5, 0.85 | 0 |
| 0.9 | 0.259259 |
| 0.925 | 0.5 |
| 0.95 | 0.740740 |
| 0.99 | 0.987259 |
| 0.999 | 0.99987 |
| 1.0 and beyond | 1 (exactly) |

Checks (must stay identical; shots within 2/255, no re-take):
```
cargo nextest run -p client-render --test lit --test rooms
cargo nextest run -p client-render      # sun_shadow.rs tests
```
