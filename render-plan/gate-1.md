# GATE-1: client worker or main thread?

Measured 2026-11-28 at M0 on `feat/render-rs` f24e3e6ef (all M0 packages merged), M3 Pro, macOS 27.2, Chromium 1248
through Playwright 1.64.1 without `--enable-unsafe-webgpu`. Release bench build (`cargo client-loader --bench`: fat
LTO, native `wasm-opt`) served by the Vite dev server; the M0 scene is the village save's home lot (R-05), its maps
from `cargo assets` (`?opt=`). Both thread modes: the client in its worker (default) and `?thread=main`.

## Answer

**The client worker stays the default (OD-1: worker), as far as Chromium shows.** The two modes measure the same within
noise on every row below; the worker is not slower, so section 3's rule keeps it. The one open row is the Safari and
Firefox start: not run here (below). If Safari cannot run WebGPU on an `OffscreenCanvas` in a worker, the main thread
becomes the default as risk 3 says; nothing else in these numbers argues for it.

## The table (RUST-PLAN.md 8.2)

| Measure | Worker | Main thread |
|---|---|---|
| Frame p95 / p99, ms (`render.mjs --client rs`, 9 cells: low/medium/high × orbit-day/orbit-night/wide, 120 Hz headed, 20 s, median of 2) | p95 8.6 to 9.5, p99 9.6 to 10.2 | p95 8.8 to 9.4, p99 9.3 to 9.8 |
| fps, long tasks, worst interval | 120.0 in all 9, none, 10.3 ms | 120.0 in all 9, none, 10.4 ms |
| Client thread per frame (update + draw) | 0.35 to 0.38 ms | 0.30 to 0.33 ms |
| GPU per frame (timestamps), avg / p95 | 2.49 to 3.13 / 2.57 to 3.34 ms | 2.45 to 3.08 / 2.75 to 3.34 ms |
| Input → the frame that drew it, a left drag orbiting the lot (`__bench.input`, 240 moves 4 ms apart, 3 runs), headed 120 Hz | mean 2.1 to 2.5, p95 7.1 to 8.6, max 10.9 ms | mean 2.5 to 2.6, p95 7.5 to 8.9, max 10.3 ms |
| Input → the GPU done with that frame, headed | mean 5.5 to 5.9, p95 10.4 to 11.3, max 14.5 ms | mean 5.8 to 6.0, p95 10.5 to 12.0, max 14.0 ms |
| The same two, headless 60 Hz | frame mean 8.7 to 9.5, p95 10.1 to 10.3; GPU done mean 12.4 to 13.0, p95 13.6 to 14.1 | frame mean 9.6 to 9.7, p95 10.5 to 10.7; GPU done mean 12.4 to 13.4, p95 13.3 to 14.5 |
| `crossOriginIsolated` in every thread (`rs-threads.mjs`: shell, client, sim worker say `isolated: true`; the drag probe's page too) | yes (50/50 checks) | yes (50/50 checks) |
| Safari and Firefox start | **not run** | **not run** |

The client thread is 0.05 ms cheaper on the main thread (no message hop for events and frames); at M0's 0.4 ms
that is noise, and the worker keeps the page's own work (DOM, the browser's input) off the client's frame once the
game is heavy. The input probe ends at "GPU done", not the display (D-01's note 5); a present adds up to one refresh
in either mode. The drag really turned the camera (`gate-1/drag-*-headed-before.png` / `-after.png`).

## Not measured

- **Safari and Firefox.** Playwright 1.64.1 wants WebKit build 2370 (not in the cache; 2336 is) and its Firefox 1555
  did not launch; the installed Safari 27.2 needs "Allow Remote Automation" for `safaridriver`, and Firefox 161's
  headless `--screenshot` fires at the load event (`bench-results/rs-m0/gate-1/firefox-161-headless.png`: the loading
  bar). A person opening `/rs/` and `/rs/?thread=main` in each, and reading the console's `isolated:` lines, closes it.
- The orbit is R-05's stand-in (left drag turns, wheel zooms), not the game's camera controls.
- Load average 4 during the runs (other sessions); the frame rows are vsync-bound at 120 Hz in both modes, so they
  cannot separate the modes further. `render.mjs --throughput` would.

## How to check again

```
cargo assets && cargo client-loader --bench
cd web && node_modules/.bin/vite --port 5397 --strictPort --host 127.0.0.1   # and serve web/.assets/out on :5399 with CORS + CORP
PLAYWRIGHT=<playwright/index.mjs> bun tools/bench/render.mjs --url http://127.0.0.1:5397 --client rs \
  --presets low,medium,high --scenarios orbit-day,orbit-night,wide --secs 20 --warmup 5 --runs 2 \
  --extra 'opt=http://localhost:5399/[&thread=main]'
PLAYWRIGHT=… bun tools/bench/rs-threads.mjs --url http://127.0.0.1:5397
PLAYWRIGHT=… bun render-plan/gate-1/drag-probe.mjs http://127.0.0.1:5397 http://localhost:5399/ <out dir> [--headed]
```
