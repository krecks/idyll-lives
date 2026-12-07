# FXAA (crates/client/render/src/wgsl/post/fxaa.wgsl)

Derived item: the whole fragment shader body **`fn fs(in: VsOut) -> @location(0) vec4f`** and the three quality
constants (stubbed: `fs` returns the source pixel through `gameFxaaOut`, no anti-aliasing).

Ours and staying: the file's pipeline line `//@ pipeline fxaa passes=post vertex=none target=canvas`, the include of
`post/block.wgsl` (bindings `source`, `smp` (clamping linear), `post`, the vertex `vs`, `VsOut.uv` 0..1 from the
top left), `gameFxaaTex(c)` (one `textureSampleLevel` at mip 0) and `gameFxaaOut(c)` (clamps and applies the
night grade `night_grade(rgb, post.tone.z)`, alpha 1). The pass's place: Low only (R-10), reading the 8-bit
`compose` output (already tone-mapped, gamma space, grade not yet applied), writing the canvas.

## What to write

**NVIDIA FXAA 3.11 by Timothy Lottes, "PC Quality" path, quality preset 12** (the published FXAA 3.11 source /
whitepaper; preset 12 is the 5-step search: offsets 1.0, 1.5, 2.0, 4.0, 12.0 texels), with:

- luma = Rec. 709 luma of the gamma-space rgb, `dot(rgb, (0.2126, 0.7152, 0.0722))` (computed per sample, no
  luma in alpha);
- `fxaaQualitySubpix` = 1.0 (full sub-pixel aliasing removal; FXAA's documented range 0..1, default 0.75),
  `fxaaQualityEdgeThreshold` = 0.166, `fxaaQualityEdgeThresholdMin` = 0.0833 (FXAA's documented defaults);
- the texel size from `textureDimensions(source)`; samples by `gameFxaaTex` (bilinear at mip 0); the early exit
  (local contrast under the threshold) returns the centre pixel through `gameFxaaOut`, every other path's
  result goes through `gameFxaaOut` too;
- WGSL needs uniform control flow only for derivatives; none are used (all reads are `textureSampleLevel`).

No `MALI`/console variants. Exact equality with any other FXAA port is not required.

## Checks; what may change

No CPU test covers FXAA; it is checked by eye/screenshot on Low. Acceptance:
- a flat picture passes through unchanged (bit-equal, early exit);
- on edges the result is a standard FXAA 3.11 Q12 look: re-take the Low-preset screenshots/pins (the
  `?preset=low` shots of R-10) and compare by eye against the current ones (expected: tiny per-pixel
  differences on edges only, nothing elsewhere).

```
cargo nextest run -p client-render      # the pipeline table still builds the fxaa pipeline (naga validation)
```
