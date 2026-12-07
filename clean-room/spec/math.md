# math: matrices, quaternions, points (crates/client/scene/src/math.rs)

Rewrite from textbook linear algebra. Every item below is a free function on plain `f64` arrays; keep the
signatures exactly (hundreds of call sites in client-scene, client-render, client-app, client-game, client-ui,
client-worldgen use them through `client_scene::math` / `crate::math`). `Mat4`, `Quat`, `LinearColor`,
`linear_hex` and the tests module are ours and stay.

## Conventions (must match the rest of the game)

- `Mat4` = 16 `f64`, **row-vector** convention: a point is a row vector multiplied on the left, `p' = p · M`.
  Element `m[r*4 + c]` is row r, column c. The translation sits in the bottom row: `m[12], m[13], m[14]`
  (the same memory layout as a column-major matrix used with column vectors, e.g. PlayCanvas `Mat4.data`,
  WGSL `mat4x4f` uploaded as is).
- So the basis images are the rows: row 0 is where +x goes, row 1 +y, row 2 +z.
- Game space is **left-handed, y up**. A positive angle about an axis turns, when you look along the axis
  from its positive end towards the origin, **clockwise** (e.g. `rotation_y(+a)` turns +x towards -z, so seen
  from above it is clockwise). This is the left-handed rule.
- `Quat` = `[x, y, z, w]`, unit for rotations, same handedness as the matrices: `compose` of a quaternion
  about an axis gives the same matrix as the `rotation_*` of the same angle about that axis.
- Angles in radians. Use `libm` (`libm::sin`, `libm::cos`, `libm::pow`, `libm::hypot`) not `f64::sin` etc.:
  the game needs identical results on native and wasm.

## Items to write

| fn | what it computes |
|---|---|
| `identity(out: &mut [f64])` | writes the 4x4 identity into `out[..16]` |
| `translation(x, y, z, out)` | identity with the move in `out[12..15]` |
| `scaling(x, y, z, out)` | diagonal (x, y, z, 1) |
| `rotation_x(angle, out)` | rotation about +x by `angle`, conventions above |
| `rotation_y(angle, out)` | about +y |
| `rotation_z(angle, out)` | about +z |
| `quat_yaw_pitch_roll(yaw, pitch, roll) -> Quat` | the rotation "roll about z first, then pitch about x, then yaw about y" (intrinsic Y-X-Z Tait-Bryan: `q = q_yaw(y) * q_pitch(x) * q_roll(z)` in Hamilton product order, i.e. as matrices with row vectors `R = Rz(roll) · Rx(pitch) · Ry(yaw)`) |
| `quat_from_euler(x, y, z) -> Quat` | Euler angles about x, y, z as above: exactly `quat_yaw_pitch_roll(y, x, z)` |
| `quat_axis_angle(ax, ay, az, angle) -> Quat` | the standard axis-angle quaternion `(axis/|axis| · sin(angle/2), cos(angle/2))`; the axis need not be unit; a zero (or NaN-length) axis gives `(0, 0, 0, cos(angle/2))` (length taken as 1); length by nested `libm::hypot` |
| `compose(sx, sy, sz, q, tx, ty, tz, out)` | the TRS matrix: scale first, then the quaternion's rotation, then the move: `M = S · R(q) · T` with row vectors. `R(q)` is the standard unit-quaternion rotation matrix written for row vectors in this handedness. Last column (3, 7, 11, 15) = (0, 0, 0, 1). |
| `multiply(a, b, out)` | the matrix product `a · b` (row vectors: applies `a` first, then `b`). `out` must not alias (Rust borrow rules already forbid it; callers copy first). Write the result through a local buffer then copy. |
| `invert(m, out)` | the general 4x4 inverse (cofactor / adjugate over the determinant is fine). If the determinant is exactly `0.0`, write the identity. Must invert any matrix, not only affine ones. |
| `transform_point(m, x, y, z) -> [f64; 3]` | `(x, y, z, 1) · m`, then divide x, y, z by the resulting w; if w is exactly 0, no divide |
| `transform_normal(m, x, y, z) -> [f64; 3]` | `(x, y, z, 0) · m` (rotation and scale only, no translation, no divide, not the inverse-transpose) |
| `to_linear(c) -> f64` | `c^2.2` (a plain power, the game's sRGB decode; not the piecewise sRGB curve) |

## Invariants

- `compose(1,1,1, quat_yaw_pitch_roll(y, 0, 0), 0,0,0)` equals `rotation_y(y)`; likewise pitch alone equals
  `rotation_x`, roll alone `rotation_z` (1e-12).
- `multiply(compose(...), invert(compose(...)))` is the identity (1e-9).
- `transform_point(translation(a,b,c), p) = p + (a,b,c)`; `transform_normal` of the same is `p`.
- Results are deterministic and the same on native and wasm (libm only).

## Test vectors (produced by running the current code; tolerance 1e-9 unless noted)

```
rotation_x(0.5) = [1,0,0,0, 0,0.877582562,0.479425539,0, 0,-0.479425539,0.877582562,0, 0,0,0,1]
rotation_y(0.5) = [0.877582562,0,-0.479425539,0, 0,1,0,0, 0.479425539,0,0.877582562,0, 0,0,0,1]
rotation_z(0.5) = [0.877582562,0.479425539,0,0, -0.479425539,0.877582562,0,0, 0,0,1,0, 0,0,0,1]
quat_yaw_pitch_roll(0.3, 0.2, 0.1) = [0.106020511, 0.143572175, 0.034270799, 0.983347443]
quat_from_euler(0.2, 0.3, 0.1)     = [0.106020511, 0.143572175, 0.034270799, 0.983347443]
quat_axis_angle(1, 2, 2, 0.7)      = [0.114299269, 0.228598538, 0.228598538, 0.939372713]
quat_axis_angle(0, 0, 0, 0.7)      = [0, 0, 0, 0.939372713]
C := compose(2, 3, 0.5, quat_yaw_pitch_roll(0.3, 0.2, 0.1), 1, -2, 4)
   = [1.912850172,0.195686790,-0.550191695,0, -0.110871041,2.925510982,0.655051989,0,
      0.144814739,-0.099334665,0.468146682,0, 1,-2,4,1]
multiply(C, rotation_y(0.5)) = [1.414908005,0.195686790,-1.399907861,0, 0.216750161,2.925510982,0.628016611,0,
                                0.351528365,-0.099334665,0.341409480,0, 2.795284716,-2,3.030904709,1]
invert(C) = [0.478212543,-0.012319005,0.579258955,0, 0.048921698,0.325056776,-0.397338662,0,
             -0.137547924,0.072783554,1.872586727,0, 0.169822547,0.371298338,-8.864283187,1]
invert(all zeros) = identity
transform_point(C, 1,1,1)  = [2.946793870, 1.021863106, 4.573006977]
transform_normal(C, 1,1,1) = [1.946793870, 3.021863106, 0.573006977]
P := identity with P[11]=1, P[15]=0 (w = z)
transform_point(P, 2,4,2) = [1, 2, 1];  transform_point(P, 2,4,0) = [2, 4, 0]  (w = 0: no divide)
to_linear(0.5) = 0.217637641
```

The test module's oracle `crates/client/scene/tests/golden/babylon/math.json` (50 rotations, quaternions,
compose, multiply, invert, transform, toLinear: recorded outputs only) must pass with the tolerances already in
`math.rs` tests (1e-5, 1e-4 invert, 1e-3 multiply/transform); `as_the_cars_use_it` (a hand-written matrix) too.

## Must stay identical vs may change

Everything downstream (models, birds, residents, cars, roads, worldgen goldens) is built on these numbers, and
several downstream tests compare to recorded numbers at f32 bit level (birds' `r32`, residents' fixture,
modelParts). Aim for the textbook formulas; f64 round-off differences of ~1e-15 are fine. If such a last-bit
difference flips an f32 rounding in a bit-exact downstream compare, relax that compare to 1 ulp of f32 (or 1e-6
relative), do not re-tune the maths. No golden or pin should otherwise change. Checks:

```
cargo nextest run -p client-scene -E 'test(/math::/)'
cargo nextest run -p client-scene            # everything built on it
cargo nextest run -p client-worldgen -p client-render -p client-game -p client-app
```
