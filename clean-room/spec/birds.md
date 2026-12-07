# birds: clean-room spec (X-03)

File: `crates/client/scene/src/birds.rs` (garden birds). Almost all of it is the game's own behaviour (a port of the
game's former `birds.ts`) and stays. The single Babylon-derived item is one private helper.

## Derived item

### `fn rotation_yaw_pitch_roll(yaw: f64, pitch: f64, roll: f64, out: &mut Mat4)` (private)

Caller: `Birds::write` (the head part's pose: head yaw `hy`, pitch `hp`, roll `hr`), only there.

What it computes: the pure rotation matrix (no scale, no translation) of the quaternion that
`crate::math::quat_yaw_pitch_roll(yaw, pitch, roll)` returns, laid out in `math.rs`'s convention (16 floats, row
vectors: a point times the matrix, translation at 12, 13, 14; see `clean-room/spec/math.md`), every element then
rounded to f32 and stored back as f64 (the file's existing `r32` helper).

Equivalently, and the recommended implementation: `math::compose(1, 1, 1, &q, 0, 0, 0, out)` followed by `r32(out)`.
Measured on the current code: that equivalence holds bit for bit on every vector below (so the rewrite of
`compose` in `math.md` is what decides the numbers; this helper adds nothing of its own).

Conventions: angles in radians; the rotation is the one `quat_yaw_pitch_roll` defines (roll about z first, then pitch
about x, then yaw about y, in the game's left-handed, y-up space; see math.md). `out[3] = out[7] = out[11] = 0`,
`out[12..15] = 0`, `out[15] = 1`. The upper 3x3 is orthonormal (to f32 rounding).

## Test vectors (current code, f32-rounded values printed as f64)

Input (yaw, pitch, roll) → `out[0..11]` (out[12..15] = 0, 0, 0, 1):

| yaw, pitch, roll | row 0 (0..3) | row 1 (4..7) | row 2 (8..11) |
|---|---|---|---|
| 0, 0, 0 | 1, 0, 0, 0 | 0, 1, 0, 0 | 0, 0, 1, 0 |
| 0.5, 0, 0 | 0.8775825500488281, 0, -0.4794255495071411, 0 | 0, 1, 0, 0 | 0.4794255495071411, 0, 0.8775825500488281, 0 |
| 0, 0.5, 0 | 1, 0, 0, 0 | 0, 0.8775825500488281, 0.4794255495071411, 0 | 0, -0.4794255495071411, 0.8775825500488281, 0 |
| 0, 0, 0.5 | 0.8775825500488281, 0.4794255495071411, 0, 0 | -0.4794255495071411, 0.8775825500488281, 0, 0 | 0, 0, 1, 0 |
| 0.3, -0.2, 0.1 | 0.9447025060653687, 0.09784339368343353, -0.31299182772636414, 0 | -0.15379199385643005, 0.9751703143119812, -0.15934507548809052, 0 | 0.2896294891834259, 0.19866932928562164, 0.936293363571167, 0 |
| 2, 1, -0.7 | -0.8112081289291382, -0.3480722904205322, -0.46987977623939514, 0 | 0.31712785363197327, 0.4132460057735443, -0.8536144495010376, 0 | 0.4912954866886139, -0.8414709568023682, -0.22484509646892548, 0 |

(Pure yaw equals `math::rotation_y(yaw)`, pure pitch `rotation_x`, pure roll `rotation_z`, all f32-rounded.)

Tolerance: bit-exact is expected if built through `compose`; any other route must agree within 1 ulp of f32
(about 1e-7 absolute) per element, else the bird fixture test below fails.

## Tests that check it

- `cargo nextest run -p client-scene -E 'test(/birds/)'` — in `crates/client/scene/src/birds/tests.rs`:
  - `a_birds_parts_drawn_as_the_babylon_renderer_computed_them_number_for_number`: 300 recorded bird poses →
    every part's instance matrix compared BIT FOR BIT (`f32::to_bits`) against
    `crates/client/scene/tests/golden/babylon/birds.json` (pure output numbers, kept as the oracle). This exercises
    this helper (head part) and `math::{quat_yaw_pitch_roll, compose, multiply, scaling, rotation_x, rotation_z,
    transform_normal, translation}`.
  - `a_day_and_a_night_of_birds_as_recorded` against `tests/golden/birds.snap` (behaviour snapshot; uses the
    same matrices).
- Must stay identical: both. If the rewritten math only agrees to within an ulp, the fixture test's
  bit comparison may need a tolerance (|Δ| ≤ 2e-7 per element) rather than a re-take; prefer exact.

## Nothing else derived

`bezier` (textbook cubic Bézier in Bernstein form), `arc` (12-chord length), `ease`, `about`, `put`, `write`,
`r32`, the behaviour, the tests in `birds/tests.rs`: the game's own, untouched. The tests hold no re-implementation
of the derived maths, only the fixture as an oracle. No web/ TS copy remains.
