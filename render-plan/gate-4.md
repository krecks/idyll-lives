# GATE-4: a worklet mixer without glitches?

AU-01's spike (`crates/client/audio-engine`, `client-web/src/audio.rs`, `cargo client-loader`'s worklet template,
`crates/client/app/src/dev/audio_spike.rs`), measured 2026-11-28 on `m0/audio-measure` (from `feat/render-rs`
60dba6313), M3 Pro, macOS 27.2, Chromium 1248 through Playwright 1.64.1, **headed, on the real output device**
(CoreAudio, 48 kHz). The engine is the release build (simd128, native wasm-opt); the client module that drives it
is the client-dev build with the `dev` feature (it only produces records, a frame at a time). Load average 3.4 to
7.6 during the runs (other sessions).

## Answer

**Yes.** 64 voices and the three rooms at their real lengths take **118 µs a quantum on average, 150 µs at p99 and
at most 320 µs (475 µs with the page blocked)**, against a budget of 533 µs (20 % of a 128-frame quantum at
48 kHz, 2,667 µs): about 4.4 % of a quantum, a quarter of the budget. **No underrun in 10 minutes** (and none in
5 more with the page's thread blocked 40 % of the time), no quantum over budget. **Latency is the same as today's**:
the same context, the same reported latencies. The fallback (Web Audio nodes driven from Rust through web-sys) is not
needed. P3 may start on AU-02.

## The table (RUST-PLAN.md 8.2)

| Measure | Today (TS: `new AudioContext()`, nodes) | Rust worklet mixer | Target | Holds? |
|---|---|---|---|---|
| Time a quantum, 64 voices (loop, rate 0.97 on 2 in 3, low-pass, pan, 3 sends, all moved every frame) + 3 rooms (17,664 / 23,184 / 33,120-frame responses, 579 partitions), the whole `process()` | (no per-quantum measure in Chrome's graph) | mean **117.7 µs**; p50 ≤ 125, p99 ≤ 150, p99.9 ≤ 175, p99.99 ≤ 200; most **320 µs** (225,000 quanta after a 5 s warm-up, 25 µs buckets) | < 533 µs (20 %) | **Yes** (4.4 % mean, 12 % worst) |
| Quanta over budget, 10 min | | **0** of 226,935 | 0 | **Yes** |
| Underruns, 10 min (`AudioContext.playbackStats`) | 0 (3 s sample) | **0** events, 0 s, over 604.4 s played | 0 | **Yes** |
| Same, the page's thread blocked 200 ms of every 500 (`--busy`), 5 min | | 0 underruns, 0 over budget; mean 117.7, p99.99 ≤ 200, most 475 µs; the producer ticked 40 Hz instead of 60 | (beside the gate) | **Yes** |
| Latency (`baseLatency` / `outputLatency` / `playbackStats.averageLatency`) | 5.33 / 32.0 / 27.97 ms | 5.33 / 32.0 / 28.05 ms | no worse | **Yes** (the same; 0.08 ms is the stat's noise) |
| Offline check: one second at 48 kHz through the worklet, a loop and a panned blip, against the same sums in Rust | | maximum error **0** | | bit exact |
| The same load natively (`cargo test -p audio-engine --release -- --ignored --nocapture`) | | 118.4 µs a quantum | | |
| Engine wasm | | 37.7 KB raw; memory fixed at 64 MB | | |

What the 10 minutes did: 7.26 M records through the ring (192 a frame: pan, cutoff and gain of every voice, eased),
1,182 blips started on their frame, 0 bad records, 64 to 65 voices playing throughout.

## Not measured

- **Safari and Firefox** (as GATE-1: no working Playwright WebKit or Firefox here). Safari's worklet and its
  `SharedArrayBuffer` under isolation are the ones to check by hand.
- **The full graph.** AU-01 has voices, sends, rooms and master; AU-02 adds the buses, distance filter, duck and
  limiter, and its row re-takes these measures. With 75 % of the budget free that is not expected to be close; if it
  were, non-uniform partitions for the long rooms are the lever (the rooms are most of the work: 579 partitions of
  complex multiply-adds a quantum).
- **Latency as a round trip** through the device: both columns are Chrome's reported numbers for the same
  `latencyHint: "interactive"` context, which is the part the mixer could change; the worklet adds no buffering of its
  own (a record pushed is mixed in the next quantum; a blip is scheduled two quanta ahead on the frame clock).
- **The producer in the client worker** (AU-03): here it ran on the page's thread. The ring and stage are
  SharedArrayBuffers, so the worker changes only who writes them.
- The timing reads a clock worker spinning on `performance.now()` (the worklet scope has none): one core busy while
  measuring. Resolution is Chrome's isolated 5 µs.

## How to check again

```
LL_RS_PROFILE=client-dev LL_RS_FEATURES=dev tools/wasm-cache.sh client && tools/wasm-cache.sh shell &&
  tools/wasm-cache.sh audio && tools/wasm-cache.sh simworker && tools/wasm-cache.sh ml && cargo client-loader --no-build
PLAYWRIGHT=<playwright/index.mjs> bun tools/bench/audio.mjs --minutes 10 --out <file.json>
PLAYWRIGHT=… bun tools/bench/audio.mjs --minutes 5 --busy --out <file.json>
cargo test -p audio-engine --release -- --ignored --nocapture
```

The runs' output is in `gate-4/` (`run-10min.*`, `run-busy-5min.*`).
