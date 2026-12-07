# Spec: the sky's cube and ambient (`crates/tools/src/envconv.rs`)

Offline tool (`cargo envconv`): Poly Haven's HDRI "Belfast Open Field" (equirectangular, Radiance `.hdr`) → a cube
(reflections) and nine spherical-harmonic ambient coefficients, written to `web/public/assets/env/belfast_open_field.pcenv`
(and from it `belfast_open_field.sky` by `envconv/atlas.rs`, which is NOT part of this rewrite). Three functions
(plus two private helpers) are to be written anew; everything else in the file and in `atlas.rs` stays.

## What to write

| Item | Signature (keep) | Callers |
|---|---|---|
| `panorama_to_cube` | `pub fn panorama_to_cube(pano: &Panorama, size: usize) -> Cube` | `babylon_sky` (size `BABYLON_SIZE` = 256) |
| `cube_polynomial` | `pub fn cube_polynomial(cube: &Cube) -> [[f64; 3]; 9]` | `babylon_sky` |
| `babylon_irradiance` | `pub fn babylon_irradiance(p: &[[f64; 3]; 9]) -> [[f64; 3]; 9]` | `convert` (then `sh_from_polynomial`), tests |
| `basis_constants`, `js_round` | private helpers of the above; write whatever helpers you need | — |

The names may be renamed (e.g. `sky_polynomial`, `irradiance_polynomial`, `BabylonSky` → `SourceSky`) if every caller
and test follows; `git grep -i babylon` should end with no hits in this file. The existing doc comments on these
three functions are replaced by your own.

Types (ours, unchanged): `Panorama { width, height, texels: Vec<[f32;3]> }` row 0 = top of the image, linear RGB;
`Cube { size, faces: [Vec<[f32;3]>; 6] }` faces in GPU order +x, −x, +y, −y, +z, −z, row-major, row 0 at t = −1.
`face_dir(face, s, t)` (ours, keep) is the GPU cube convention: face 0 `(1, −t, −s)`, 1 `(−1, −t, s)`, 2 `(s, 1, t)`,
3 `(s, −1, −t)`, 4 `(s, −t, 1)`, 5 `(−s, −t, −1)`, normalised.

The "polynomial" layout (ours, used by `eval_polynomial`, `sh_from_polynomial`): per colour channel 9 coefficients
of `x, y, z, xx, yy, zz, yz, zx, xy`, i.e. the function `E(d) = p0·x + p1·y + p2·z + p3·x² + p4·y² + p5·z² + p6·yz
+ p7·zx + p8·xy` on unit directions `d`. A constant c is written `p3 = p4 = p5 = c` (since x²+y²+z² = 1), not as a
separate term. Every L2 spherical-harmonic function has exactly one such representation.

## 1. `panorama_to_cube`: nearest-texel equirect → cube

For each face `f` and texel `(x, y)` (x along the row, y down the rows, both 0..size):

- sample at the texel's **corner**, not its centre: `s = 2x/size − 1`, `t = 2y/size − 1`, `g = face_dir(f, s, t)`;
- the panorama direction looked up is `v = (g.z, −g.y, g.x)` (this fixes the cube's orientation relative to the
  image; `babylon_dir_for_cube` and the committed look depend on it);
- standard equirectangular mapping of `v`: longitude `θ = atan2(v.z, v.x)` wrapped into [−π, π], polar angle
  `φ = acos(clamp(v.y, −1, 1))`; column `px = round_half_up((θ/(2π) + 0.5)·width)`, row index
  `py = round_half_up(φ/π · height)`, both clamped to the image; the texel read is row `height − 1 − py` (the image
  is read bottom-up), column `px`. `round_half_up(a) = floor(a + 0.5)`.
- no filtering: the panorama's nearest texel is copied (f32 as it is).

Test vector (exact; run 2026-12-07 on the current code): an 8 × 4 panorama whose texel `i` (row-major from the top)
has red = i, `panorama_to_cube(&pano, 4)` gives red per face (row-major):

```
face 0: 5 5 6 7 13 5 6 7 13 13 14 15 13 21 22 23
face 1: 1 1 2 3 9 1 2 3 9 9 10 11 9 17 18 19
face 2: 1 1 7 7 1 1 7 7 2 2 4 6 3 3 4 5
face 3: 19 19 20 21 19 19 20 21 18 18 28 22 17 17 23 23
face 4: 3 3 4 5 11 3 4 5 11 11 12 13 11 19 20 21
face 5: 7 7 7 1 15 7 7 1 15 15 15 9 15 23 23 17
```

Tolerance: on a 1024 × 512 index panorama at size 256, the description above (computed directly via `face_dir`)
matches the current output on 393 216 − 257 texels: the 257 others are ties broken differently by float rounding of
the direction. So: ≥ 99.9 % of texels identical, the rest a neighbouring panorama texel. On the 8 × 4 vector allow
at most 2 differing texels, each a neighbour. A one-colour panorama gives one-colour faces exactly.

## 2. `cube_polynomial`: the sky's (double-smoothed) irradiance as a polynomial

Textbook method: project the cube's radiance onto the real L2 spherical harmonics (Ramamoorthi & Hanrahan 2001,
"An Efficient Representation for Irradiance Environment Maps"; standard real SH with the Condon–Shortley sign, z the
polar axis), then scale each band and re-express as the polynomial above.

- Integration: every texel of every face at its **centre** (`s = (2x+1)/size − 1`, same t), direction
  `face_dir(f, s, t)`, weighted by its exact solid angle (the standard cube-texel solid angle from the
  `atan2(st, sqrt(s²+t²+1))` corner formula, e.g. Driscoll 2012 "Cubemap texel solid angle"). Then the sum is
  rescaled so that the weights total exactly 4π.
- Input sanitising, per colour channel: NaN → 0, then clamp to [0, 4096].
- Per band gains applied to the radiance projection (the function `E` the polynomial represents is
  `Σ_l g_l · (band-l part of the radiance)`), measured from the current code:

  | band | gain g_l | in closed form |
  |---|---|---|
  | 0 (constant) | 1.0000565 | 1 |
  | 1 (linear) | 0.4444459 | (2/3)² |
  | 2 (quadratic) | 0.06250029 (at 256²) | (1/4)² |

  i.e. the cosine-lobe convolution divided by π (Lambert irradiance as outgoing radiance of a white surface: band
  factors 1, 2/3, 1/4) applied **twice**. That double smoothing is deliberate: section 3 undoes one of them. The
  current constants are rounded to 6 digits, hence the 1.0000565; an exact implementation (gain exactly 1) is
  preferred.

Test vectors (red channel, the 9 coefficients x, y, z, xx, yy, zz, yz, zx, xy; a synthetic cube filled at texel
centres by `f(face_dir(...))`, grey; current code, size 256; tolerance 1e-4 absolute, or the band gains above
replaced by the exact fractions):

```
f = 1            : 0, 0, 0, 1.0000565, 1.0000565, 1.0000565, 0, 0, 0
f = 2 + x        : 0.4444459, 0, 0, 2.0001130, 2.0001130, 2.0001130, 0, 0, 0
f = 2 + y        : 0, 0.4444459, 0, 2.0001130 ×3, 0, 0, 0
f = 2 + z        : 0, 0, 0.4444459, 2.0001130 ×3, 0, 0, 0
f = 2 + x²−y²    : 0, 0, 0, 2.0626127, 1.9376134, 2.0001130, 0, 0, 0
f = 2 + 3z²−1    : 0, 0, 0, 1.9376134, 1.9376134, 2.1251125, 0, 0, 0
f = 2 + xy       : 0 ×8 except xx=yy=zz=2.0001130, xy = 0.0625003
f = 2 + yz       : … yz = 0.0625003      f = 2 + zx : … zx = 0.0625003
f = max(y, 0)    : 0, 0.2222229, 0, 0.2402499, 0.2695464, 0.2402499, 0, 0, 0
f = 5000         : xx = yy = zz = 4096.2314 (clamped to 4096 first), the rest 0
```

At size 16 the same within 2e-4 (e.g. `2 + xy` → 0.0625660). The existing test
`babylon_cube_and_polynomial` (ours, keep) checks the one-colour sky (1e-4 relative) and the orientation.

## 3. `babylon_irradiance`: undo one smoothing

Input and output are polynomials in the layout above (per channel independently, linear). Output = the same
function with its bands rescaled by:

| band | measured gain | closed form |
|---|---|---|
| 0 | 0.9999988 (xx, yy) … 1.0000047 (zz) | 1 |
| 1 | 1.4999984 | 3/2 |
| 2 | 3.9999829 | 4 |

So `babylon_irradiance(cube_polynomial(cube))` is the textbook L2 irradiance / π of the sky (bands × 1, 2/3, 1/4),
while `cube_polynomial` alone is that convolved once more. The look was calibrated on this result (the module doc's
"a quarter brighter straight up and half as bright straight down" compares it with the double-smoothed polynomial).

Note the band-0/band-2 split of a squared term: `xx` alone is `1/3` constant + `(xx − 1/3)` band 2, so `xx` maps to
`3·xx − yy − zz` in polynomial form (band 0 kept, band 2 × 4). Measured (red channel, 9 outputs):

```
in xx+yy+zz (=1) : 0, 0, 0, 0.9999988, 0.9999988, 1.0000047, 0, 0, 0
in x / y / z     : 1.4999984 on the same term, 0 elsewhere
in xx            : 0, 0, 0, 2.9999906, −0.9999922, −0.9999968, 0, 0, 0
in yy            : 0, 0, 0, −0.9999922, 2.9999906, −0.9999968, 0, 0, 0
in zz            : 0, 0, 0, −0.9999997, −0.9999997, 2.9999983, 0, 0, 0
in yz / zx / xy  : 3.9999829 on the same term
in xx − yy       : 0, 0, 0, 3.9999829, −3.9999829, 0, 0, 0, 0
in 2zz − xx − yy : 0, 0, 0, −3.9999978, −3.9999978, 7.9999902, 0, 0, 0
```

Tolerance: exact fractions (1, 3/2, 4) are the target; the current output is within 2e-5 relative of them.

## 4. The real sky (end-to-end vectors)

HDRI `web/.assets/env/belfast_open_field_1k.hdr` (SHA-256 pinned in `HDRI_SHA256`), current code:

- `babylon_sky(...).polynomial` (rows x, y, z, xx, yy, zz, yz, zx, xy; RGB):
  x 0.0603174 0.0633959 0.0650886 · y 0.3772488 0.4150812 0.4954918 · z 0.0309239 0.0321222 0.0382523 ·
  xx 0.6357376 0.6478851 0.6629646 · yy 0.6735347 0.6883337 0.7120653 · zz 0.6476212 0.6597757 0.6771473 ·
  yz 0.0024912 0.0038986 0.0056163 · zx 0.0014109 0.0010764 0.0008905 · xy 0.0209026 0.0190380 0.0173605
- `babylon_irradiance` of it evaluated (`eval_polynomial`): up (0,1,0) 1.3031 1.3800 1.5393; down 0.1714 0.1347
  0.0528; +x 0.6765 0.6906 0.6973; +z 0.6800 0.6913 0.7138; −x 0.4956 0.5005 0.5020; −z 0.5872 0.5949 0.5990.
  (The double-smoothed polynomial there: up 1.0508 1.1034 1.2076, down 0.2963 0.2733 0.2166.)
- the cube (256²): face +y texel 0 = (1.2734375, 1.359375, 1.5234375), texel (128,128) = (1.1328125, 1.265625,
  1.484375); face +z texel (128,128) = (0.32617188, 0.2578125, 0.1015625); the sum of all texels over six faces
  (269415.10, 275169.75, 285031.01) (identical within 0.1 % if a few tie texels differ).
- the committed `.pcenv` harmonics (`sh`, PlayCanvas order, 27 values, 7 decimals) are
  `[[0.6522983, 0.665332, 0.6840596], [-0.0002548, 0.00024, -0.0068002], [0.5658726, 0.6226212, 0.7432369],
  [-0.1016735, -0.106604, -0.1130406], [0.041776, 0.0410124, 0.0479926], [-0.0790208, -0.0749312, -0.072072],
  [0.0290796, 0.0206775, 0.0115093], [-0.0270805, -0.0291206, -0.0356223], [-0.0578652, -0.0628866, -0.0764008]]`.

## Outputs: re-take or identical

- `belfast_open_field.pcenv` and `.sky` are committed. With exact band gains the harmonics move by about 5e-5
  relative (the current gains are off by that), which trips `committed_sky_is_the_hdri` (1e-6 on `sh`). So: run
  `cargo envconv` (needs the HDRI; it downloads it) and commit both files again. Acceptance: every new `sh` value
  within 2e-4 absolute of the list above; the faces equal except at tie texels (the test's 1/128 tolerance per
  texel holds for > 99.9 %; the stale test compares fresh vs committed, so after re-generating it passes exactly).
  If you only change `cube_polynomial`/`babylon_irradiance` and not the faces, the `.pcenv` faces stay bit-identical.
- No look change expected beyond 1e-4 of the ambient: no screenshot re-take needed for this area.

## Tests that check it

`M1_RUN=local cargo nextest run -p ll-tools envconv` (all of `envconv/tests.rs`):
`babylon_cube_and_polynomial`, `faces_are_the_sky_seen_from_playcanvas`, `committed_sky_faces_and_harmonics_agree`,
`committed_sky_is_the_hdri` (skipped without `web/.assets/env/belfast_open_field_1k.hdr`; copy it from the main
checkout's `web/.assets/env/` or let `cargo envconv` download it), `harmonics_are_the_polynomial_seen_from_playcanvas`.

The test `babylon_irradiance_is_its_harmonics` (tests.rs ~262–300) hard-codes the old implementation's constants: it
is removed with the stub; replace it with a test of section 3's band gains (e.g. the vectors above with exact
fractions, 1e-9).
