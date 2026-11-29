# PERF-1 GPU time by pass: timing, measures, cuts, the budget

Branch `perf/gpu-passes` (worktree `idyll-lives-worktrees/perf-gpu-passes`), on `feat/render-rs` at 540c3295a (P1
merged). Not a plan row: the owner's request after P1 ("the lot alone costs 5.2 to 5.6 ms GPU on Medium, as much as
the whole TS village"). The numbers, the tables and the P2 budget are in **`render-plan/gpu-budget.md`**; this note
is what was built and what is open.

## The finding

**The 5.6 ms was not the lot's cost.** The Rust bench kept a new player's 60 fps cap (the TS bench sets `cap=0`), so
every `--client rs` timing row so far drew 60 frames a second on the 120 Hz display and reported 120 (callbacks);
and at that light load Apple's GPU runs at about a quarter of its clock, which stretches the time between a frame's
first and last timestamp. The same Medium orbit-day frame: 5.55 ms at vsync with 60 drawn, 3.9 to 4.6 ms with 120
drawn, **1.42 ms alone at the full clock** (no vsync, main thread). The TS village is 5.0 ms at the full clock
(5.0 to 5.3 at vsync: it is already there). The lot is 28 % of the TS village, not 100 %.

## What was built

- **`client-render/src/timing.rs`**: per pass name since the measure began (`restart`, `sums`): passes, the frames
  they were in, their stamps summed, and their **own** time (the passes of a frame in the order they end, each from
  the last end before it, or from where the passes still running began: own times add up to the frame's busy time
  and count no overlap twice; on this GPU `present`'s stamp is 3 to 4 ms and its own time 0.4). `MAX_PASSES`
  32 → 64 (a night frame on High with two mirrors is 31 passes: one more and the frame's last pass goes untimed
  and the frame reads short), the readback ring 3 → 8.
- **Bench rows** (`app/src/bench/report.rs`, `measure.rs`; D-01's files, the smallest change): `gpu.passes` and
  `__gameStats().gpuPasses` are per name over the measured stretch: `ms` (mean stamp of one pass, as before),
  `frames`, and new `own`, `count` (passes a frame), `share` (of the timed frames). Three faults of the measure
  fixed there: the frame cap is the page's `cap` (0: every refresh, as `bench.ts`); `fps` counts frames drawn, not
  callbacks; the warm-up starts at the scene's first drawn frame and the bench does not mark the scene dirty
  before it (without vsync the page cleared the canvas thousands of times a second while the lot was being built,
  which starved the loading and put `canvas` frames into the measure).
- **`tools/bench/render.mjs`**: a `--client rs` run's `results.md` gets a second table, one column a pass name
  (own time, the stamp, `×n`, the share of frames); `tools/bench/README.md` says how to read it and how to take a
  full-clock run.
- **`post/mod.rs`** (R-10's): the bloom's passes are named `bloom half`, `bloom first`, `bloom down`, `bloom up`
  (were all `bloom`), so the table splits them.
- **The cuts** (`wgsl/lit.wgsl`, `pipelines.rs`, `lot.rs`): `sun_shadow` returns lit without its four reads where
  there is no map or the point is past its edge; the maps' sampler takes the preset's anisotropy (`Key.anisotropy`:
  Low 4 as the TS, was 8 on every preset).

## Measures

Full clock, Medium, final build (ms a frame; `gpu-budget.md` has Low, High, vsync, before and after):

| | frame | compute | prepass | contact | main | bloom | present |
|---|---|---|---|---|---|---|---|
| orbit-day | 1.47 | 0.13 | 0.11 | 0.31 | 0.78 | – | 0.13 |
| orbit-night | 1.70 | 0.15 | 0.12 | 0.31 | 0.79 | 0.22 | 0.13 |
| wide | 1.24 | 0.15 | 0.11 | 0.29 | 0.57 | – | 0.12 |

By toggle (Medium orbit-day, one session, 1.42 ms): contact shading 0.28, MSAA 4 0.07 to 0.09, the residents
0.04 to 0.05, the sun map 0.02 to 0.04, the finish layers 0; by night the bloom 0.20.

- **What the cut won**: the wide view's main pass 6 to 10 % (0.63 → 0.57 to 0.59 ms), its frame 2 to 7 %; the
  orbit views nothing (same-session pair: 679 / 596 / 761 fps → 689 / 599 / 784). The frame was already lean:
  there was no large waste to remove.
- **What this package adds to a frame**: nothing on the GPU (timestamps were taken before; the sums are a sort of
  at most 64 numbers on the client thread when a readback arrives, only while someone measures).
- **Pictures**: Medium before against after, 8 poses (`ref-8`, `ref-8-b`, `ref-8-up`, `play-day`, `play-night`,
  `up-night`, `wide-day-0`, `close-night`; `nosims`, Soft): identical but for 0.001 % of the pixels of `ref-8-b`
  (about 20; in the session the cut was tried in, all 8 pictures were the same to 1 of 255 in one pixel). Low
  (anisotropy 8 → 4): at most 0.09 % of pixels over 2 of 255, mean under 0.01. Looked at beside the TS picture of the pose (`bench-results/perf1/shots`).
- **Tests**: `cargo test -p client-render` 132 + 17 pass (new: `timing::tests::own_times_add_up_to_the_busy_frame`);
  `cargo test -p client --features bench` 2 pass; clippy `-D warnings` clean on `client-render` (all targets,
  native and wasm32) and `client` (wasm32, with and without `bench`); `cargo build --target
  wasm32-unknown-unknown -p client-render -p client`; `cargo fmt --check`. `rs-hooks.mjs`: the same 3 checks fail
  as on the P1 build without this package (`run(60)` twice gives two hashes in both threads, and the main thread's
  `__benchResult` has under 61 frames in 2 s headless); the rest pass.

## Different from the request

1. **"Cut the worst costs": little was there to cut.** Of the suspects, only contact shading is large (0.28 ms,
   20 %), and nothing that keeps its picture makes it cheaper. Five pixel-identical skips of texture reads in the
   scene's fragment stage were written and measured; four were slower or equal built against the shader without
   them and were not kept (`gpu-budget.md` "What was tried": a first trial inside one shader had said 2 to 12 %).
2. **The scene in `rg11b10ufloat` on Medium and High** is measured (0.04 to 0.07 ms and 45 MB less, mean 0.1 to
   0.5 of 255 against `rgba16float`) and **not switched on**: the lot is already at the agreed line against the
   TS, and the owner has not seen night pictures in it. One line to switch.
3. **The budget is in full-clock milliseconds**, not vsync ones: a vsync number moves by a factor of 3 with the
   GPU's clock and cannot say "well under 5.3 ms". At the full clock the target is the full town on Medium at
   most 2.4 ms by day (the TS village: 5.0).
4. The F3 overlay (`ui_spike.rs`, U-01's) still prints the last frame's stamps; the own times are in
   `__gameStats().gpuPasses` and the bench rows.

## Open points

- Everything under "Open" in `gpu-budget.md`: contact shading against a fragment version; the bloom's 16 small
  passes (0.10 ms a night frame); the cull's dispatches over views that are off; lamp layers with lit lamps (the
  `village-night` state is not in the tree); other GPUs, Firefox, Safari; `RUST-PLAN.md` 7's GPU targets are vsync
  numbers.
- **`bench-results/rs-p1/compare.md` and `rs-m0`'s rs rows are 60 fps runs.** The 120 fps rows are
  `bench-results/perf1/after` (p50 / p95 / p99 8.3 / 8.6 to 8.8 / 9.8 to 10.0 ms, client thread 0.65 to
  0.76 ms).
- A full-clock run sometimes goes `overlapped` (thousands of frames a second; the row says so): run it again.
  `--throughput` in the worker is always so: a worker's frame callbacks have nothing holding them back, which is a
  question for the client's loop, not only for the bench.
- A bench page whose scene never draws anything now times out (it measured its cleared canvas before).
- The machine ran other agents' builds and browsers throughout (load 10 to 45): the full-clock pairs were taken
  in one session each and agree within 1 %; the vsync tables are medians of 2 or 3 runs and move by 0.3 ms.

## How to check again

```
cargo test -p client-render --lib timing
cargo assets && cargo client-loader --bench       # a dev server (web/: vite --port P), cargo assets' output on port Q
bun tools/bench/render.mjs --url http://localhost:P --client rs --presets low,medium,high --scenarios orbit-day,orbit-night,wide --runs 2 --extra 'opt=http://localhost:Q/'
bun tools/bench/render.mjs --url http://localhost:P --client rs --presets medium --scenarios orbit-day --diags none,noao,noaa,nosims,noshadows --throughput --warmup 12 --extra 'thread=main&opt=http://localhost:Q/'
```
