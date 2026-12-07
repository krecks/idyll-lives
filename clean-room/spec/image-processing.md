# Image processing: colour curves, vignette, tone mapping, contrast

Files: `crates/client/scene/src/image_processing.rs` (the uniforms, CPU) and
`crates/client/render/src/wgsl/post.wgsl` (the per-pixel steps), plus the CPU mirror in the test
`crates/client/render/tests/lit.rs` (the "image processing ... worked out here too" block, stubbed).

Ours and staying: `ColorCurveSettings`, `NEUTRAL_CURVES`, `CurveUniforms`, `VignetteSettings` (types, fields,
docs), the local `clamp` helper (JS min/max semantics), `PostBlock` in `crates/client/render/src/units.rs`, the
`Post` uniform block and `night_grade` in `post/block.wgsl`, `fs` in `post.wgsl` (bloom add, plain view, grade).

## Uniform layout (must stay: `units.rs` `PostBlock` = WGSL `Post`)

`tone` (x exposure, y contrast, z night grade, w plain), `vignette1`, `vignette2`, `curve_neutral`,
`curve_positive`, `curve_negative`, `night_tint`, `bloom`; each `vec4f`. You may redefine what goes into
`vignette1/2` and the three curve vectors, as long as the Rust producer and the WGSL consumer agree and the
pictures match (below).

## 1. `vignette_uniforms(width, height, v: &VignetteSettings, out1: &mut [f32; 4], out2: &mut [f32; 4])`

Caller: `PostBlock::set_size` (weight = the look's `vignette` 0.8, stretch 0.5, colour (0.02, 0.02, 0.04),
fov/centre `None`).

Behaviour (what the pair of uniforms plus the shader must do together): a **natural (cos^4-law) vignette**
of a virtual pinhole camera. Take a virtual camera with vertical field of view `camera_fov` (default 0.5 rad,
not the game camera's), aspect `width / max(height, 1)`; a pixel at `uv` corresponds to a view direction at
angle θ off the axis. The darkening factor is `k = cos(θ)^(4·weight)` (weight 0: k = 1 everywhere), and the
pixel colour is multiplied per channel by `mix(colour, 1, k)` (so the corners go towards `colour`, not black).
`stretch` 0 keeps the picture's proportions (an ellipse), 1 makes the falloff round (a circle with the same
area, i.e. both half-extents replaced by their geometric mean), linear in between. `center_x/y` (default 0)
shift the centre in normalised view units (−1..1 across the picture, before the scale). The vignette is applied
**before** tone mapping, after exposure.

Current uniform contents (one valid encoding: `out1 = (sx, sy, ox, oy)` maps `uv*2-1` to the tangent-plane
position `(x, y)`; `out2 = (colour, -2·weight)`; the shader then uses `(x²+y²+1)^(out2.w)`):

```
1920x1080, weight 0.8, stretch 0.5, colour (0.02,0.02,0.04): out1 = [0.39719856, 0.29789892, 0, 0]  out2 = [0.02, 0.02, 0.04, -1.6]
1000x1000, stretch 0:   out1 = [0.25534192, 0.25534192, 0, 0]
1920x1080, stretch 1:   out1 = [0.3404559, 0.3404559, 0, 0]
1920x0 (height clamps to 1), stretch 0.5: out1 = [250.7225, 5.721932, 0, 0]
800x600, weight 1.5, stretch 0, colour 0, fov 1.0, centre (0.2, -0.1): out1 = [0.72840333, 0.5463025, -0.14568067, 0.05463025]  out2 = [0, 0, 0, -3]
```
(f32, 1e-6 relative.)

## 2. `curve_uniforms(c: &ColorCurveSettings, out: &mut CurveUniforms) -> &mut CurveUniforms`

Caller: `PostBlock::new` (the look: global saturation 14, highlights hue 38 density 18, shadows hue 222
density 26, the rest neutral). Returns `out`.

Behaviour, as the shader uses the three vectors: a 3-band colour grade. Each band (global, highlights,
midtones, shadows) has hue (degrees, clamped 0..360), density, saturation and exposure (each clamped
−100..100). A band becomes an RGB **filter colour** and a **saturation factor**:

- the filter is a colour of that hue from the standard HSV/HSB→RGB conversion, scaled so that a band with
  density 0 and exposure 0 is exactly (1, 1, 1): saturation of the filter grows with |density| (a finer
  response near 0, at most a half-strength tint at ±100), brightness with exposure; a negative density tints
  with the opposite hue (hue + 180°);
- the saturation factor is `1 + saturation/100`.
- The global band multiplies (component-wise, RGB and the factor) into each of the other three.
- The uniforms: `neutral` = the midtones band (with global), `positive` = highlights − midtones,
  `negative` = midtones − shadows. Alpha = the saturation factors in the same way.

The full input→output table is the recorded oracle
`crates/client/scene/tests/golden/babylon/imageProcessing.json` (the look, neutral, many random settings,
vignette cases), checked by the existing tests in `image_processing.rs` at 1e-6: they must still pass
(the look must keep its exact grade, as the owner tuned the look on it). More vectors from the current code:

```
NEUTRAL_CURVES                        -> neutral [1,1,1,1]           positive [0,0,0,0]                 negative [0,0,0,0]
the game look (above)                 -> neutral [1,1,1,1.14]        positive [0,-0.00594,-0.0162,0]    negative [0.0338,0.02366,0,0]
midtones hue 100 density -40 exposure 50, global saturation -30
                                      -> neutral [1.095,1.035,1.125,0.7]  positive [-0.095,-0.035,-0.125,0]  negative [0.095,0.035,0.125,0]
global hue 400 density 150, highlights exposure -100 (clamping)
                                      -> neutral [1,0.5,1,1]         positive [-0.5,-0.25,-0.5,0]       negative [0,0,0,0]
```

## 3. `post.wgsl`: `aces_fitted(colour: vec3f) -> vec3f`

**Stephen Hill's ACES fit** ("ACESFitted", BakingLab `ACES.hlsl`, MIT licence, 2016): the sRGB→ACES input
matrix (with the RRT saturation folded in), Hill's rational RRT+ODT curve fit per channel, the output matrix
back to sRGB (ODT saturation folded in), clamped to 0..1. Use Hill's published matrices and coefficients.
(Note: `crates/client/render/src/lot.rs` `page_clear` inverts this same published fit on the CPU for the pages'
clear colour; it is ours and stays; keep the two in agreement.)

Vectors (linear in, display-linear out, 1e-5):
```
(0,0,0) -> (0,0,0)          (0.18,0.18,0.18) -> (0.105591,0.105591,0.105590)
(1,1,1) -> (0.619115,0.619115,0.619109)    (4,4,4) -> (0.909014,0.909014,0.909005)
(1,0.5,0.1) -> (0.638871,0.383867,0.082200)  (0.05,0.2,0.8) -> (0.014101,0.124177,0.523354)
```

## 4. `post.wgsl`: `image_processing(colour: vec3f, uv: vec2f) -> vec3f`

`uv` 0..1 across the picture from the top left; `colour` linear, bloom already added. In this order:

1. exposure: × `post.tone.x`;
2. the vignette (section 1), per channel;
3. `aces_fitted`;
4. to gamma space by `pow(x, 1/2.2)` (not the sRGB curve), clamped 0..1;
5. contrast `c = post.tone.y`: c < 1 pulls every channel linearly towards mid grey 0.5 (c = 0: all 0.5);
   c ≥ 1 blends each channel from itself towards the cubic smoothstep S-curve `3x² − 2x³` of itself by
   `c − 1` (c = 1: unchanged; c = 2: the full S-curve); then max with 0;
6. the colour curves: `luma` = Rec. 709 luma of the result (0.2126, 0.7152, 0.0722), clamped 0..1. A
   highlights weight rises linearly 0→1 as luma goes 1/2→5/6; a shadows weight falls 1→0 as luma goes
   1/6→1/2. The curve vector is `neutral + w_high·positive − w_shadow·negative`; the output is the colour
   multiplied by its rgb, then pushed away from / towards grey (the luma) by its alpha (alpha 1: unchanged,
   0: grey, > 1: more saturated).

Vectors (f64 evaluation of the current shader, 1e-4; display values 0..1):
```
neutral curves, no vignette (vignette2 = (1,1,1,0)), exposure 1, contrast 1:
  (0.18,0.18,0.18) -> (0.359910,0.359910,0.359909)
  (0.5,0.3,0.1)    -> (0.634506,0.498611,0.275766)
  (2,2,2)          -> (0.905372,0.905372,0.905368)
contrast 0.5: 0.18 grey -> 0.429955 ;  0.6 grey -> 0.594181
contrast 1.5: 0.18 grey -> 0.327637 ;  0.6 grey -> 0.728769
the game look at 1920x1080 (vignette1/2 and curves as above), exposure 1.05, contrast 1.1:
  (0.18,0.18,0.18) uv (0.5,0.5) -> (0.360169,0.361871,0.365840)
  (0.18,0.18,0.18) uv (0,0)     -> (0.277854,0.279978,0.286744)
  (0.5,0.3,0.1)    uv (0.9,0.2) -> (0.611285,0.452246,0.205831)
  (0.02,0.03,0.05) uv (0.5,0.5) -> (0.065267,0.092447,0.140145)
  (1.5,1.4,1.2)    uv (0.5,0.5) -> (0.886038,0.870475,0.838288)
```

## The test mirror

`crates/client/render/tests/lit.rs` (test `the_stand_in_lot_is_lit`, the "The same colour through
the image processing" block) computes the expected Classic pixel on the CPU; that block is stubbed. Rewrite it
from this spec (it checks the GPU result within 2/255).

## Checks; what may change

```
cargo nextest run -p client-scene -E 'test(/image_processing/)'   # the oracle, 1e-6: must pass
cargo nextest run -p client-render --test lit                       # the GPU compose vs the CPU model (2/255)
cargo nextest run -p client-render                                  # units.rs PostBlock tests
```
The pictures must stay the same: shots/pins of the lot within 2/255 per channel. If an f32 detail differs by
more, re-take the render pins only with the owner's look check (the look was tuned on this grade).
