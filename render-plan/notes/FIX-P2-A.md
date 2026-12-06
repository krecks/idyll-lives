# FIX-P2-A The white far residents, the 783 m stutter, the bigworld row

Branch `p2fix/movers-stutter` (worktree `idyll-lives-worktrees/p2fix-movers-stutter`), on `feat/render-rs` 0de50968f,
`feat/render-rs` bf55c537e (FIX-P2-C) merged in without conflict. Not a plan row. Release bench build
(`cargo client-loader --bench`), Chromium 1248, M3 Pro, 1920 × 1080; the TS pictures are P2's
(`three/bench-results/rs-p2/shots/ts`, the same TS build). Two other agents' benches ran on the machine the whole time
(load 11 to 12): every timing below is noisy, the A/B pairs were run interleaved in one session.

**Result: partial.** (1) fixed, (3) runs, (2) found and measured, not fixed (a fix was built, measured and dropped).

## 1. White specks: not the movers

The white (255, 253, 250) dots were **not** the town view's movers: `?diag=notown` (no movers at all) left every one,
`nonature` took the one by the picnic table (a plant), the others were a house's step, the fountain's rim, a bush. A
marker bisection in `surface.wgsl` (each light term, then each factor of the albedo) ended at the **vertex colour**:
with MSAA the fragment runs at the pixel's centre, which for a far sliver lies off the triangle, so the interpolated
vertex colour is extrapolated, here far past 1: albedo in the hundreds, white, and a bloomed square at night.

Fix (`surface.wgsl` `shade`): the vertex colour is `saturate`d before use (albedo, finish, alpha). Tried first and
dropped: `@interpolate(perspective, centroid)`, which also removed the specks but moved every edge pixel off the TS's
(same-session A/B: `town-centre-400-day` 1.62 → 1.69, `town-home-400-day` 1.89 → 1.95).

All 35 RS poses again (`/tmp`, against P2's TS shots; before = P2's `metric.tsv`): every pose the same or up to 0.03
better (`town-centre-150-night` 0.45 → 0.42, 0.6 → 0.4 %; `town-centre-400-day` 1.62 → 1.61). The park figure is now
(104, 127, 111) by day, the TS's (104, 127, 111); (19, 26, 41) by night, TS (19, 26, 42). No pose has a white pixel the
TS lacks but one: `wide-day-0` (35, 244), a bike's chrome highlight (open, below; there before this package too).
After the merge with FIX-P2-C: `town-centre-400-day` 0.98, 2.9 % (inside). GPU cost: one `saturate` a fragment, not
measurable.

## 2. The stutter at 783 m and in the wide throughput view

Profiled with a CDP CPU profile (client on the main thread, `thread=main`) and WebGPU calls wrapped by label
(scripts in `/tmp/p2fix/scripts`, not kept):

- **No CPU hot spot.** At 783 m, 56 % of the samples are inside `writeBuffer`, 15 % in `createView` (the canvas
  texture), 5 % `mapAsync`; no wasm function above 2 %. `residents ms` (24 to 30 at 783 m) is time blocked in the
  residents' arena `writeBuffer` (365 KB a frame, 18 calls), not posing.
- **The blocks are queueing, not uploads**: single `writeBuffer` calls of a few bytes (`cull params`, `indirect`)
  block 15 to 260 ms (wide Medium: up to 395 ms) at the same moments as the big ones. With no vsync and the GPU slower
  than the display's refresh (783 m High: 8.6 to 9.4 ms > 8.3), Chrome stops pacing the client's `requestAnimationFrame`;
  the client (1.2 ms of CPU a frame) runs ~25 frames ahead and the wire's buffer fills; a write then waits for the GPU
  to drain them. Frames: p50 1.2 ms then 200 ms.
- **With vsync (what players get) there is no stutter**: 783 m High, worker thread: 87.6 fps, frame p50 / p95 / p99
  8.3 / 17.5 / 25.0 ms, CPU 1.70 ms, residents 0.66 ms, 0 long tasks (the 17/25 ms are missed refreshes of a 9.7 ms
  GPU frame).
- **Tried: a frames-in-flight limit** (`Renderer::behind`: the game's and the drawing's work skipped while N submitted
  frames are not done, `queue.onSubmittedWorkDone`). It removes the stutter but Chrome delivers the work-done callback
  late (frames then come at 17.7 ms steps), so it costs the throughput measure. Interleaved A/B, no vsync, `thread=main`:

  | run | limit | fps | frame p50 / p95 / p99 | CPU ms | long tasks |
  |---|---|---|---|---|---|
  | 783 m High | none | 87.0 / 59.3 | 1.4 / 75.3 / 254.4; 1.7 / 56.9 / 396.9 | 11.3 / 16.6 | 91 / 61 |
  | 783 m High | 3 | 74.3 / 59.5 | 2.7 / 17.7 / 17.7; 3.7 / 17.7 / 17.7 | 2.0 / 2.2 | 0 / 0 |
  | orbit-day Medium | none | 171 / 252 | 3.2 / 11.3 / 37.7; 3.1 / 5.8 / 13.4 | 4.2 / 2.5 | 23 / 25 |
  | orbit-day Medium | 3 | 116 / 101 | 1.0 / 17.7 / 17.7; 1.6 / 17.7 / 17.7 | 0.7 / 1.0 | 0 / 0 |
  | wide Medium | none | 123 / 99 | 3.8 / 24.9 / 65.9; 2.7 / 24.5 / 97.1 | 7.8 / 9.7 | 32 / 27 |
  | wide Medium | 3 | 78 / 83 | 1.7 / 17.7 / 17.7; 1.6 / 17.7 / 17.7 | 1.1 / 1.0 | 0 / 0 |

  Limits 2 (783 m: 59 fps) and 8 (orbit-day 154 fps against P2's 329) the same way. **Dropped**: it halves the
  throughput rows the GPU budget is judged by, and with vsync there is nothing to fix. Before this package (quiet
  machine, P2): 783 m High p95 45.0, p99 186.9; wide Medium p99 57.6; this session without the limit: above.

## 3. `bench=bigworld` (the town-zoom row)

The Rust client fetched `bench/bigworld.json.gz` (absent) and waited for ever. `lot_view.rs`'s save fetch now maps
`bigworld` to the village, as the bench's own scene fetch already did (`bench/mod.rs`). The row runs:
`render.mjs --client rs --presets high --scenarios town-zoom` (bigworld, 60 s, vsync): 89.7 fps, frame p50 / p95 / p99
8.3 / 25.2 / 33.5 ms, CPU 1.63 ms, GPU 7.43 / 15.39 ms, 0 long tasks. **It is not the TS's picture**: the TS draws a
generated Big world there (`debug/bigTown.ts` `benchBigWorld`: `generateWorld` + `populate` + `previewWorld`, country,
seed 7); the Rust generator (G-06, G-07) is not ported, so rs draws the village (a `shortcut:` comment says so).

## Shared code touched (for the merger)

- `crates/client/render/src/wgsl/surface.wgsl` (`shade`: `let vertex = saturate(in.colour)`, three uses).
- `crates/client/app/src/main_loop/lot_view.rs` (the save's name: one filter).

## Tests

`cargo test -p client-render` (210 lib and the rest pass), `cargo test -p client --features bench`, `cargo clippy -p
client --target wasm32-unknown-unknown --features bench -- -D warnings`, `cargo client-loader --bench`; every picture
above in Chrome's WebGPU. No TS test is assigned (not a plan row).

## Open points

- The no-vsync stutter: a pacing signal that is not late in Chrome (the work-done callback and `mapAsync` are) would let
  the client stay ≤ 2 frames ahead without capping the throughput numbers; or the throughput rows read with that in
  mind (their GPU times are timestamps and unaffected; their p95/p99 are the queue).
- `wide-day-0`: one white pixel on a parked bike's chrome (a plain metal finish, roughness 0.03) the TS has not.
- `bigworld` draws the village until the generator is ported (G-06, G-07).
- The P2 report's "far residents white" line is wrong in its cause (they were plants, steps, the fountain); the town
  view's mover shading itself was right.
