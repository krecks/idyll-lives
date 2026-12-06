# Critique: GPU and renderer performance of RUST-PLAN.md

Lens: GPU/renderer performance only. Sources: RUST-PLAN.md §2, §3, §7, §8; inventory `lighting.md`, `objects.md`,
`materials.md`, `interface.md`; `bench-results/three-before/timing/results.json` (WebGPU rows, per-pass `gpu.passes`).
Most important first.

## 1. The draw-count target cannot be met by the design in §2.2 (§2.2 "Draws", §7 draws rows, R-02)

**Wrong.** A batch is one (pipeline, mesh) pair and one `drawIndexedIndirect`. A GPU cull cannot remove a batch. It can
only set its `instanceCount` to 0, and without `drawIndexedIndirectCount` the CPU still issues every batch in every
view. Today's 782 draws (Medium orbit) are already one instanced draw per mesh *after* CPU culling. The new design
issues every loaded (pipeline, mesh) pair, empty or not, in each of about 10 views (main, still, movers, 4 lamp tiles,
2 mirrors, thumbnail). Batches will go up from today's 782, not down to the target of "≤ 160 batches" (≤ 250 for the
town at 783 m). R-02's test, "100,000 instances of 50 meshes", hides this: the village has hundreds of distinct meshes.
On top of that, Chrome validates every indirect draw (Dawn adds a validation compute pass per render pass), so the
cost grows with batches, not with visible work.

Multi-draw-indirect is still `chromium-experimental-multi-draw-indirect` behind "Unsafe WebGPU Support" (Chrome
131 onward, not standardised as of the 2026 release notes). Players do not have it. **Trap:** `tools/bench/lib/browser.mjs`
starts Chrome with `--enable-unsafe-webgpu`. If R-02 "uses MDI when the adapter offers it", the bench gets MDI and
players do not, so the before/after numbers would lie.

**Fix.**
- Merge a template's meshes into one mesh with per-vertex material slots (the plan already allows this in §3, "Plain
  finish"). That gives one batch per template per pipeline.
- For the views with many meshes (town view, sun still, lamp tiles), use cluster vertex pulling. Split static meshes
  into fixed 64- or 128-triangle clusters. The cull writes (instance, cluster) pairs. There is **one non-indexed
  `drawIndirect` per pipeline per view**, with `vertexCount = 3 × cluster size`, and the vertex shader reads index and
  vertex from storage buffers. This is the standard workaround for having no MDI, and it also gives cluster-level
  frustum and cone culling. Cost: about 3× vertex invocations (no post-transform reuse), so keep indexed batches for
  heavy near meshes. R-02 measures both.
- R-02 acceptance: the village save's real mesh set, batches issued per view, and GPU time. Not 50 synthetic meshes.
- The rs client never requests a `chromium-experimental-*` feature unless `?exp=` is set. `--client rs` runs drop
  `--enable-unsafe-webgpu` and keep `--enable-webgpu-developer-features`, which is enough for full-precision
  timestamps (check this at T-01).

## 2. A second scene pass for the over-layer throws away on-tile MSAA (§2.1 pass 11)

**Wrong.** "Then the over-layer in a second pass on the same colour with depth cleared." A second render pass on the
4× `rgba16float` attachment forces a store and a reload of the multisampled colour. At 1080p that is about 66 MB each
way, every frame. On the M3 (TBDR) this is the difference between MSAA kept on tile and MSAA in memory. Today's
"MSAA costs 3.0 ms of M's 10.6 ms, about 100 MB/frame of traffic" is exactly this traffic.

**Fix.**
- Keep one scene render pass. To clear depth for the held thing, draw a scissored full-screen triangle in the same
  pass: depth compare `always`, depth written as 0 (far, in reversed-Z), colour write mask none.
- Handles use depth compare `always` pipelines in the same pass.
- MSAA colour and depth use `storeOp: discard` with a `resolveTarget`. Do the same in mirror passes.
- R-10 acceptance: no MSAA attachment is ever stored.

## 3. Contact shading is the biggest GPU line, and the plan keeps it "as today" (§2.1 passes 9–10, §3 "Contact shading", R-10)

**Wrong.** Medium orbit by day, per-pass GPU: prepass 1.01 ms, SSAO 1.05 ms, blur 0.55 ms, scene 4.15 ms. The
prepass, the SSAO and its blur are about 2.6 ms of pass time against a 5.3 ms frame. The passes overlap, so this is an
upper bound, but it is the largest share after the scene pass. The plan's 1× prepass cannot be the depth attachment of
the 4× MSAA scene pass (sample counts must match). So it is pure extra vertex work, which is also bad on
immediate-mode GPUs (Intel). The GPU target (5.26 → ≤ 4.2 ms) names no mechanism that reaches it.

**Fix.**
- AO becomes one compute pass at half size, with a bilateral blur in workgroup shared memory (one pass in place of
  AO plus 2 blurs).
- Prepass: position-only, reading the interleaved 32 B stream with only the position attribute declared (no
  duplicate position buffer). Residents read the skinned arena, so the prepass no longer skins.
- Measure a 4× depth prepass that the scene pass loads (compare `equal`, no depth write). AO then reads sample 0
  through `texture_depth_multisampled_2d`. Keep it on immediate-mode GPUs if it wins; on Apple, hidden-surface removal
  already does the work.
- R-10 acceptance: the contact-shading delta (`?diag=noao` against default) is ≤ 1.0 ms on Medium orbit.

## 4. Pipelines: about 60 is undercounted, and `override` is not free (§3 intro and last line, §2.2 "Pipelines", OD-3, R-03)

**Wrong.**
- Reflected views flip winding, so every surface drawn in a mirror needs a `frontFace: cw` variant.
- Sun and lamp shadows need different depth bias, so different pipelines.
- Every target with its own sample count needs its own set: mirror on Low, thumbnail, impostor bake.
- Residents alone have about 12 surfaces × (main, prepass, sun, lamp, mirror).
- A preset switch changes MSAA, which means a new set of every pipeline.

A realistic count is 120 to 180, near today's 160. Measured today: 160 cold pipelines took 9.9 s in parallel against
69.6 s serial, so about 62 ms each serial. The ≤ 3 s warm-up target holds only with async creation *and* about 60
pipelines. wgpu exposes no async pipeline creation on the web (its `create_render_pipeline` maps to the synchronous
call). §3 also says switches are "uniforms or `override` constants": override constants are pipeline-creation time,
so each value is a separate compile.

**Fix.**
- R-03 generates the pipeline table from the pass × surface × state matrix and prints the count in `cargo test`.
  The ≤ 3 s target is set from that real number.
- Mirror variants only for the surfaces mirrors show (house, objects, residents), not ground, grass, water or town.
- `override` only for values fixed for a session (preset). Every live toggle is a uniform.
- On a preset change, the new set is built async while the old one keeps drawing.
- OD-3: decide at M0 day 1. If patching wgpu is costly, create pipelines through web-sys
  `createRenderPipelineAsync` behind a thin trait.
- Report cold and warm starts separately (Chrome's pipeline disk cache makes the second start much faster).

## 5. naga is not the browser's compiler (§3 "validated with naga in `cargo test`", R-03)

**Wrong.** On the web, wgpu hands WGSL straight to Tint. naga accepting a shader does not mean Chrome does.
Uniformity analysis is the usual break: a `textureSample`, `fwidth` or `dpdx` under a branch on a per-vertex material
slot or flag is an error in Tint. The plan has exactly such branches: material flags, finish layers, patterns,
material slots per vertex. Each failure shows up first in the browser, at pipeline creation.

**Fix.**
- Branches on varyings use `textureSampleLevel` or `textureSampleGrad` with derivatives taken before the branch, or
  sample unconditionally.
- R-03 acceptance adds a headless-Chrome step (the shots tool already drives Chrome): create every pipeline, and fail
  on any `getCompilationInfo` message or validation error.

## 6. GPU cull: atomic order breaks the shot compare; per-view dispatches serialise (§2.2 "Culling", §2.1 pass 3)

**Wrong.**
- `atomicAdd` per kept instance gives a different instance order every frame. Coplanar or equal-depth instances in
  one batch then flicker, and `render.mjs --shots --compare` pixel parity becomes noisy. That comparison is the
  acceptance gate of most H and R packages.
- One global atomic per instance onto a few hot counters (grass patches, woods) is contention.
- "One dispatch per view": each dispatch that writes storage is a barrier, so 10 views mean 10 serialised small
  dispatches. On TBDR, compute before render also stalls the vertex stage.
- Resetting `instanceCount` before the cull is not designed at all.

**Fix.**
- Order-preserving compaction: per-workgroup count, a prefix sum, then scatter (the `subgroups` feature where
  present, workgroup memory otherwise). It is deterministic, and there is one global atomic per workgroup.
- One dispatch over (instance × view) for all views, and skinning in the same compute pass before it.
- Reset the counts with one `copyBufferToBuffer` from a template args buffer.

## 7. Clustered lighting is not needed (§2.1 pass 4, §3 "Clustered lamps", R-07)

**Wrong.** A lamp lights only its room, there are at most 32 lamps, and the fragment already fetches its room id from
the `r16uint` room mask. A cluster grid plus a compute pass is machinery for an unbounded light set this game does
not have. Garden and street lights are pools, not lights.

**Fix.** Use a per-room light list: a storage array indexed by room id (≤ 256) holding up to N light indices, written
on the CPU when a lamp or its fade changes. The fragment loops only its own room's lamps. This drops pass 4 and the
grid, and covers Low with the same code. R-07 checks first that no lit light crosses rooms. Reveals take the room's
light, which matches this.

## 8. Shadow cache invalidation has holes (§2.2 "Shadow caching", §2.1 passes 5–6, R-08, R-09)

**Wrong.**
- (a) The cull picks LOD by distance, and the tree or card choice too. If the shadow views use eye distance, moving
  the camera changes still casters without any instance write: the still map is stale, or it must redraw every frame.
- (b) "Written while its sphere touches the square": the *old* sphere must also count (a thing moved out of the
  square).
- (c) Cutaway is per camera side. If shadow passes read the wall-cut stream, orbiting changes the still map.
- (d) Lamp atlas tiles in one 2048² texture cannot be cleared one by one with `loadOp`.
- (e) The still → map copy is the whole depth texture: 64 MB at 4096² (High) per mover redraw, at about 23 a second.

**Fix.**
- Shadow views choose LOD from the shadow square's centre, with fixed thresholds and no eye.
- Version bump when either the old or the new sphere touches the square + 8 m.
- Shadow pipelines ignore the cut stream (the whole house casts, as today's lid layer does).
- Lamp shadows go in a 4-layer `depth32float` 2D array (same memory as the atlas). Each tile is its own pass with
  `clear`, sampled through `texture_depth_2d_array`.
- Measure the copy against movers in their own small map, sampled with `min()` of the two compare results. Keep the
  copy on Medium (2048², 16 MB) if it is cheaper.

## 9. Residents' skin arena: "skinned once, read by all passes" is only half true (§2.2 "Residents", §3, R-06)

**Wrong.**
- Shadows use `lod.body` and lod shells, not the main mesh, and far residents use `lod.body`. So the sun and lamp
  passes need their own (cheap) skin of different meshes. The arena holds per resident whatever LOD each view draws.
- 16 B a vertex (position plus packed normal) has no room for the hair tangent that Kajiya-Kay needs.
- Residents are "never culled" today (identity matrix, bones carry placement). The new cull has no bounds for them
  unless the CPU writes one.
- LOD hysteresis needs history, which a stateless cull does not have.

**Fix.**
- Arena slots by (resident, LOD mesh); 20 to 24 B with the tangent for hair.
- The CPU writes a root-based bounds sphere into each part's instance row, so the cull removes residents per view
  (the mirror's row mask becomes a plane test).
- Resident LOD stays on the CPU (it is computed for pose LOD anyway); the cull only consumes the chosen mesh.
- One skin dispatch over a flat list of (row, mesh, vertex range) jobs, skipping rows whose pose did not change.
- R-06 measures at 60 *and* 300 drawn residents.

## 10. The p95 target needs frame spreading, not just lower averages (§7 p95/p99 rows, §2.1)

**Wrong.**
- CPU frame p95 is 11.4 ms in a Medium run where the average is 7.7 ms, so the missed refreshes are spikes.
- The periodic GPU work comes in lumps: a mirror at about 1.9 ms GPU, 9 to 17 times a second; the still sun map at
  0.9 to 2.7 ms; movers 23 times a second; lamp tiles at 15 Hz; pose LOD on every 2nd or 4th frame.
- The plan targets averages and has no rule that stops these from landing in the same frame.
- Per-pass timestamps on the M3 are not additive. The 9 bloom levels each read about 2.9 ms in a 5.7 ms frame, and
  the passes sum to more than the frame. "Same pass names as today" will mislead the H and R packages.

**Fix.**
- A frame budgeter in R-01: each rate-driven redraw (mirrors, still, movers, lamp tiles, thumbnail, impostor and
  portrait work) gets a phase. At most one "heavy" extra goes into a frame, and an urgent change takes the next free
  frame.
- §7 adds CPU p99 ≤ 3 ms and GPU p99 ≤ 7 ms on Medium orbit.
- Per-feature cost is measured by toggles (`?diag=noao`, `nobloom`, mirrors off) on the frame GPU time. Per-pass
  timestamps are reported but never used as an acceptance number on Apple.

## 11. Compose and present: two full-screen passes on every scene frame (§2.1 passes 13–14)

**Wrong.** Pass 13 writes a kept `rgba8unorm` picture and pass 14 reads it again, on every scene frame, so that
interface-only frames can skip the scene. Today's compose ("canvas") already shows 1.8 ms (inflated by overlap, but
not free).

**Fix.** Compose inside pass 14, straight from the resolved HDR scene, and drop pass 13's target (8 MB). An
interface-only frame composes again from the kept HDR resolve, which costs about the same as the copy it replaces.
The glass panels' quarter-size blur source is the downsample of that same compose (compose maths in the downsample
shader).

## 12. Buffer and texture pools: growth re-records everything (§2.2 "Mega buffers", "Materials", "Draws")

**Wrong.** Growing a mega buffer or a texture array means a new buffer or texture, so new bind groups, so every render
bundle has to be recorded again, and streaming will grow them. WebGPU's defaults are `maxStorageBufferBindingSize`
128 MiB and `maxBufferSize` 256 MiB unless the device requests the adapter's limits. Cluster pulling (finding 1)
binds the vertex data as storage, so that limit matters. Texture arrays have a fixed layer count
(`maxTextureArrayLayers` 256).

**Fix.**
- R-01 requests the adapter's buffer, binding and layer limits.
- R-02 reserves capacity per region at world build and grows (by doubling) only behind the loading cover or the
  streaming swap.
- Each texture array is created at its final layer count per size class.
- A counter for bundle re-records sits in `__memCensus`.

## 13. Format and limit facts to fix in the text (§2.1 pass 11, pass 14; §3)

- `rg11b10ufloat` as a render target needs the optional feature `rg11b10ufloat-renderable`. Request it and fall back
  to `rgba16float`.
- The canvas format comes from `navigator.gpu.getPreferredCanvasFormat()` (it is `rgba8unorm` on Android), not a
  fixed `bgra8unorm`.
- Core WebGPU MSAA is 1 or 4 samples only.
- `indirect-first-instance` is optional, as the plan says. Keep the dynamic-offset fallback inside the bundles.
- Timestamps: pass-level `timestampWrites` only. Inside-pass timestamps are native-only in wgpu.

## 14. Smaller points

- **Impostors** (§2.2, R-15): a hard card/tree switch in the cull pops. Add a dither crossfade band, with the fade
  factor in the visible-list entry. Town at 783 m: draw the woods through the cluster path of finding 1.
- **No occlusion culling** (§2.2): Medium wide is 10.5 M triangles. Two-phase HZB occlusion against the last frame's
  depth is the next lever after finding 1. Make it a measured R-02 follow-up, not M0.
- **Static vertex 32 B** (§2.2): positions can stay quantised (14-bit per `KHR_mesh_quantization`) relative to the
  mesh bounds, which gives 24 B. Measure it against the vertex-fetch share before deciding.
- **Thumbnail through "the same post chain"** (§2.1 pass 8): its target size and sample count must match a pipeline
  set, or it adds variants (finding 4). Render it at 1× with FXAA, or at the scene's own sample count.

Sources: Chrome "What's New in WebGPU" 131 (experimental multi-draw indirect behind the unsafe flag) and 144–145;
webgl-dev-list thread on the MDI flag (Nov 2025); MDN `createRenderPipelineAsync`; WebKit bug 253404.
