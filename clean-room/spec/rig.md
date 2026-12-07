# Clean-room spec: the rig's matrix maths (`characters/rig.rs`)

Crate `client-scene`, file `crates/client/scene/src/characters/rig.rs`. Only three items near the end of the file
(after `along_way`) are derived; the rest of `rig.rs` (`SimRig`, `along_way`, `speaking`, `wrap_angle`, `split_key`,
`clamp_height`, `clamp_build`, ...) is the game's own and stays. `compose` and `multiply`, which the callers use
before `rotation_of`, are in `math.rs` (`math.md`).

## Conventions

- A matrix is 16 `f32`, row vectors (a point times the matrix), rows 0, 1, 2 the images of the x, y, z axes (elements
  0..2, 4..6, 8..10), translation at 12, 13, 14. Game space left-handed, y up.
- Quaternions are `[x, y, z, w]`, unit, Hamilton convention, in the same sense as `math::quat_from_euler` /
  `math::compose`: `compose(1,1,1, q, 0,0,0)` then `rotation_of` gives back ±q.
- Arithmetic in `f64` on the `f32` inputs. The current results are checked **exactly** (`assert_eq!`) against frozen
  numbers, so where a step below says "rounded to f32", that rounding is part of the behaviour.

## Derived items to rewrite

### `cofactors(m: &[f32]) -> [f64; 4]` (private helper)

The four signed cofactors of the first row of a 4×4 matrix (so `det = Σ m[k]·c[k]`, k = 0..3). Only a helper of the
two functions below; a rewrite may drop or rename it.

### `pub fn rotation_of(m: &[f32; 16]) -> [f64; 4]`

The rotation part of an affine matrix, as a quaternion (decompose into scale × rotation × translation, keep the
rotation). Callers: `characters/residents/frame.rs` `riding` (a seat's move carried onto a resident's placement),
`characters/residents/tests/blend.rs`, `characters/residents/tests.rs`.

Behaviour:
1. Scale per axis = the length of rows 0, 1, 2 (`sx`, `sy`, `sz`).
2. If the 4×4 determinant (first-row cofactor expansion of the f32 values, in f64) is ≤ 0, the matrix mirrors: `sy`
   is negated (the mirror is put on y).
3. If any scale is 0 → `[0, 0, 0, 1]`.
4. Rows divided by their scales, each value **rounded to f32**, give the rotation matrix R.
5. Quaternion of R by the standard robust method (Shepperd 1978 / Shoemake 1985: if the trace is positive use it,
   else branch on the largest diagonal element, x then y then z, ties to the later one), in this matrix layout:
   the quaternion that turns +x onto row 0, +y onto row 1, +z onto row 2. The sign is whatever that method gives
   (w > 0 in the trace branch; see the vectors for the other branches).

Vectors (current code; inputs are the 12 first entries, rest `0,0,0,1` except where a translation is shown):

| matrix rows 0..3 | result |
|---|---|
| identity, translation (3,4,5) | [0, 0, 0, 1] |
| (0.8,0.6,0) (-0.6,0.8,0) (0,0,1) | [0, 0, 0.31622777753545345, 0.9486833011919544] |
| (0,0,1) (0,1,0) (-1,0,0), translation (1,2,3) | [0, -0.7071067811865475, 0, 0.7071067811865476] |
| (-2,0,0) (0,2,0) (0,0,2) (mirrored) | [0, 0, 1, 0] |
| (0.36,0.48,-0.8) (-0.8,0.6,0) (0.48,0.64,0.6) | [-0.19999999310821304, 0.3999999955296517, 0.3999999955296517, 0.8000000096857548] |
| (0,-1,0) (1,0,0) (0,0,1) | [0, 0, -0.7071067811865475, 0.7071067811865476] |
| (0,0,0) (0,1,0) (0,0,1) (zero scale) | [0, 0, 0, 1] |

(The odd last digits of row 5 come from the f32 rounding in step 4.)

### `pub fn bind_y(m: &[f32], b: usize) -> f64`

The height at rest of bone `b`'s joint: element 13 (translation y) of the inverse of the 4×4 matrix at `m[16b..16b+16]`
(a body's inverse bind matrices). Callers: `characters/measure.rs` `outfit_fit` (chest/hip/knee/neck heights),
`characters/residents/tests.rs`.

- Inverse by the adjugate (Cramer's rule) in f64 on the f32 values: element 13 of the inverse is the matching cofactor
  times `1/det` (multiply by the reciprocal, not divide), the result **rounded to f32** then returned as f64.
- `det == 0` exactly → the matrix is treated as not invertible and its own element 13 is returned unchanged.

Vectors: identity with translation y -1.25 → 1.25; rows (0,0,1)(0,2,0)(-1,0,0) translation (0.3,-0.9,0.2) →
0.44999998807907104; rows (1,0,0)(0,0,0)(0,0,1) translation (0,7,0) (singular) → 7.

## Tests that check this area

```
M1_RUN=local cargo nextest run -p client-scene -E 'test(/rig_helpers_equal_the_ts|babylon_matrix_maths_the_residents_code_uses|blend/)'
M1_RUN=local cargo nextest run -p client-scene    # all residents tests: poses, rides, outfits use these
```

- `rig::tests::rig_helpers_equal_the_ts`: 6 rotations and every bone's `bind_y` of the shipped male, female and child
  bodies against `tests/golden/misc.json` `rig` (frozen numbers), tolerance 1e-12.
- `residents::tests::babylon_matrix_maths_the_residents_code_uses`: 200 random cases of compose → multiply →
  `rotation_of` and 200 `bind_y`, against `tests/golden/babylon/residents.json`, **exact** equality.

## What must stay identical vs may change

- The textbook methods above with the stated f32 roundings reproduce the frozen numbers exactly on the current code's
  inputs (they are the standard methods; nothing else is involved). Aim for the exact pass first.
- If a clean implementation lands a last-bit different (e.g. another but equivalent cofactor grouping), relax the two
  exact checks to 1e-6 absolute (positions in metres, quaternion components): nothing saved depends on these numbers,
  only where a riding resident and an outfit's cut lines are drawn this frame. Do not re-take `misc.json` /
  `residents.json`; loosen the comparison instead and note it.
- Must stay: the quaternion convention (same as `math.rs`), the mirror-on-y rule, the identity result for a zero
  scale, and the "singular → own translation y" rule.
