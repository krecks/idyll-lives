# P2-PARITY The village against the TS client

Branch `p2/parity` (worktree `idyll-lives-worktrees/p2-parity`), on `feat/render-rs` 37d694ed4 (every merged P2
package). Not a plan row. The report with the numbers per pose, the differences per area and the GPU table is
`render-plan/p2-parity.md`; pictures and bench files (git-ignored) in `bench-results/p2-parity/`.

**Result: partial.** 18 of 27 pictures are inside the agreed difference (8 before this run); the 9 outside all
show something R-15 (woods, flowers, impostors) or R-18 (cars, signals, birds, parked rides, town view, overview)
would draw, and neither merged. The GPU budget is not met: 2.92 / 3.13 / 4.04 ms (day / night / wide) against
2.4 / 2.7 / 2.6.

## What was built

- **Cut-outs without alpha-to-coverage** (`wgsl/surface.wgsl`, `wgsl/resident.wgsl`, `pipelines.rs`):
  `feat/render-rs` drew black on Medium and High since the scene went to `rg11b10ufloat` (WebGPU refuses
  alpha-to-coverage on a target without alpha; native wgpu does not check, so every test passed). A cut-out's
  fragment entry now returns its colour and `@builtin(sample_mask)`: as many of the 4 samples as the alpha's
  share, all of them under the alpha test (1 sample). The lit body is `shade`, the entry a wrapper. The picture
  against `rgba16float` with alpha-to-coverage: mean 0.35 to 0.40 of 255.
- **The reflection occluded as PlayCanvas does it** (`wgsl/lit.wgsl` `light_pbr`): `l.reflection * (shine * s.ao
  * s.contact)`, the highlights as before. Why: `aoSpecOcc` multiplies `dReflection` (colour and weight) by the
  occlusion, the final colour is `rgb * a`, and `softLook.ts` divides the contact out of the colour only. Shared
  lit code: every lit row changes (rooms reflect their own picture a little less where an AO map or contact
  shading is). The lot's poses moved towards the TS (`ref-8` 2.35 → 1.29, `play-dusk` 2.03 → 1.04).
  Tried and dropped: the highlights occluded twice too (roofs in the sun 7 to 9 of 255 too dark).
- **`vary` kept through a pack's override** (`app/src/main_loop/lot_view.rs` `manifests`): as `registry.ts`
  `extended`. `client-base/src/assets_registry.rs` already has the rule; the lot view reads the manifests itself.
- **The bench's settle waits for the windows** (`street.rs` `settled`: `!windows_due`).
- **A group's big meshes a mesh a 32 m square** (`street.rs` `split`, `CULL_CELL`, `SPLIT_FROM` 2,048 vertices;
  test `a_groups_big_mesh_is_cut_by_square_and_a_small_one_is_not`): the cull takes an instance by its mesh's
  sphere, and a group's sidewalks, props and fences were one mesh each over 128 m.
- From the run before on this branch: the bench's `street`, `over` and `zoom` cameras (`lot_view.rs`), hidden
  batches drawn once shown (`gpu/draws.rs`), the land with and after the opaque things (`lot.rs`), the viewed
  lot's fences and hedges, the sky's reach in the town view, the lamps' glass (`street.rs`, `units.rs`).

## Shared code touched (for the merger)

`wgsl/lit.wgsl` (`light_pbr`: one line), `wgsl/surface.wgsl` and `wgsl/resident.wgsl` (the fragment entries),
`pipelines.rs` (`alpha_to_coverage_enabled: false`), `street.rs` (`upload`, `split`, `settled`), `gpu/draws.rs`,
`lot.rs`, `app/src/main_loop/lot_view.rs`, `app/src/bench/mod.rs`, `render-plan/hooks.md` (`__bench.settle`).
The merge of `feat/render-rs` conflicted once (`tests/outdoor.rs`: both sides bound the sky atlas; theirs kept).

## Measures

- **Pictures**: `p2-parity.md`'s table. Day lot poses fell by about 1 of 255 mean (the reflection), `day-north-13`
  6.26 → 1.15 (the tree's turn and size), night poses hold between runs (the settle).
- **GPU of what was added** (Medium, full clock, `gpu-5` before, `gpu-7` after): the sample mask and the
  reflection's two factors are inside the sessions' drift (not measured build against build); the split is −0.5
  ms a frame in the play view and wide (3.50 → 2.96, 4.60 → 3.98 in one session each), prepass 0.58 → 0.31, client
  thread 2.3 → 1.8 ms, draws 1,556 → 2,806. Nothing added costs GPU time.
- **Where the budget goes** (`p2-parity.md` "GPU budget"): the street 1.06 ms in the play view and 2.43 wide
  before the split; wide, its model copies alone are 0.72; blades 0.41; the land 0.37 over the stand-in.
- Tests: `cargo test -p client-render` (187 lib, the rest pass), `cargo test -p client --features bench`; clippy
  `-D warnings` on `client-render` (native, all targets) and `client-render` + `client` (wasm32, with and without
  `bench`); `cargo client-loader --bench` builds the wasm of both.
- No TS test is assigned to this package (`tests.md`).

## Different from the task

1. **R-15 and R-18 were not worked round by drawing their things**: woods, flowers, cars, signals, birds, parked
   rides, the town view's form and the overview are not drawn. Each is a package of its own (L); here they are
   listed, per area, with what in each picture is theirs.
2. **The budget is not met** and no further cut was found that is small: see the levers in `p2-parity.md`.
3. Only Medium, Soft, `nosims` was compared against the TS. High and Low were drawn once each (not black).

## Open points

- **R-15, R-18** (above), and T-04's impostor bake for the far trees.
- **Budget**: the wide view's model copies (far versions or cluster pulling for the street's models), the blades,
  the land's discard, the street in the pre-pass. `CULL_CELL` 16 was not tried.
- **Roofs close up** show less relief than the TS's (`day-east-13`, the one lot pose still outside: 2.57, 5.5 %,
  with the missing car and ride). Maps, sizes and anisotropy are the same; the cause was not found.
- **The reflection's second AO factor is in every lit row**, sheen and clear coat excepted (PlayCanvas multiplies
  `sReflection` too; the coat's not): the layers were left as they were. The gallery sets (H-04) and P1's house
  polygons were not taken again with it; the whole-picture numbers of the lot poses improved.
- `set_up` (who is up in each neighbour's home) still has no caller.
- The term shots (`terms/`) are dev-server TS pictures (sharper normal maps than players get): use them for a
  term's level, not its texture.
- `render.mjs --client rs` with the `town-*` poses needs `--scene village` (or the town scenes made by
  `scene.mjs`); without, each pose waits 246 s and fails. Not changed.

## How to check again

```
cargo test -p client-render --lib street:: pipelines::
cargo client-loader --bench      # web/: vite --port P; web/.assets/out served with CORS on port Q
bun tools/bench/render.mjs --url http://localhost:P --client rs --shots <rs> --scene village --poses <the 27 of p2-parity.md> --presets medium --headless --diags nosims --extra 'look=soft&opt=http://localhost:Q/'
bun tools/bench/render.mjs --url http://localhost:P --client rs --presets medium --scenarios orbit-day,orbit-night,wide --throughput --warmup 12 --runs 2 --extra 'thread=main&opt=http://localhost:Q/'
```
