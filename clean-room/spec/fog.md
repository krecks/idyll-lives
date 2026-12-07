# Fog: the haze factor (crates/client/render/src/wgsl/fog.wgsl)

Derived item: **`fn fog_left(world: vec3f) -> f32`** only (stubbed to return 1.0, i.e. no haze).
Ours and staying: `dome_colour`, `veiled`, `fogged` (it mixes `frame.fog.rgb` → colour by `fog_left`, then
the veil), `shown`, the constants, and every caller (`lit.wgsl`, `surface.wgsl`, `grass.wgsl` via `fogged`).

## Inputs (FrameBlock, `crates/client/render/src/units.rs`; layout must stay)

- `frame.eye.xyz`: the eye, game space (m).
- `frame.haze.x`: the haze starts this many metres from the eye (nothing in front of it is hazed).
- `frame.fog.w`: the density (the look's `fog`, 0.0032 per m; 0 = no haze).
- `frame.fog.rgb`: the haze colour (used by `fogged`, not here).

## Behaviour

The **exponential-squared (EXP2) fog** of fixed-function OpenGL (`GL_EXP2`: `f = exp(-(density·d)²)`), with:

- `d` = the **Euclidean distance** from the eye to `world` (not the view depth: as thick at the picture's sides
  as in its middle), less `frame.haze.x`, floored at 0;
- the factor then taken into linear space by raising it to the power 2.2 (the look was tuned on a factor
  computed for gamma space), so the result is `f^2.2`.

Returns what the haze leaves of the surface: 1 at (or before) the haze start, falling to 0 far off; never
outside 0..1; density 0 gives 1.

## Vectors (f64 evaluation of the current shader; 1e-6)

| distance (m) | haze start (m) | density | fog_left |
|---|---|---|---|
| 0 | 0 | 0.0032 | 1.000000 |
| 100 | 0 | 0.0032 | 0.798293 |
| 300 | 0 | 0.0032 | 0.131662 |
| 300 | 50 | 0.0032 | 0.244632 |
| 40 | 50 | 0.0032 | 1.000000 |
| 1000 | 0 | 0.0032 | 0.000000 (≈ 1.7e-10) |

## Checks; must stay identical

`crates/client/render/tests/lit.rs` `the_stand_in_lot_is_lit` models the hazed colour on the CPU (its
`left = exp(-2.2 · gone²)` line is the test's own model of this spec; keep it) and compares within 2/255;
`crates/client/render/tests/outdoor.rs`. The haze must look the same: pictures within 2/255, no re-take.

```
cargo nextest run -p client-render --test lit --test outdoor
```
