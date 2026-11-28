# Critique: platform performance of RUST-PLAN.md

Lens: how fast the platform lets the pure-Rust client run: wgpu on wasm, threads and isolation, wasm size, load and
compile, the interface's redraw, the audio worklet, and model speed. Most important first. Each point gives the section,
what is wrong, and the fix. "Checked" means I read it in the wgpu 30.0.1 source (`~/.cargo/registry/src/*/wgpu-30.0.1`).
"Verify" means a fact that should be measured before anyone builds on it.

---

## 1. GATE-3 can still keep onnxruntime-web, which the owner's final scope forbids (§5 GATE-3 table and the "No-go" line, §8.2 GATE-3, §9.1 risk 5, §9.2 OD-4)

**Wrong.** The plan says "No-go: onnxruntime-web stays in its workers as a named exception (OD-4)". The final owner
scope says the gate "measures speed to steer kernel work, it never keeps a JS library".

**Fix.** Make GATE-3 a steering gate. If ML-01 falls short, do more kernel work, in this order: points 3 and 2 below,
then fusion, then `dot4I8Packed`. It never sends anyone back to ORT. ORT lives on only inside the TS client until the
switch (X). Delete OD-4 and risk 5's "keep ORT" answer. Delete the §6.11 row 4.4 note "kept only on a GATE-3 no-go".
Change the ML-02/ML-03 dependency from "ML-01 go" to "ML-01 done".

## 2. wgpu 30 on the web cannot ask for `subgroups` and builds pipelines only synchronously (§2.2 "Pipelines", §5 runtime row, OD-3)

**Checked.**
- `wgpu-types` `features.rs:1134-1141`: `SUBGROUP` "remains a native-only feature in wgpu for now".
- The web backend's `FEATURES_MAPPING` (`backend/webgpu.rs` ~760-835) has no `subgroups` entry, and `request_device`
  asks only for mapped features (`:1785-1800`). The browser offers subgroups, but a wgpu device can never get them.
- `create_render_pipeline` calls the synchronous `createRenderPipeline` (`:2394`). There is no async pipeline call.
  There is also no way to wrap a raw `GPURenderPipeline` back into wgpu: only textures have `create_*_from_webgpu_handle`.

**Why it matters.**
- ORT's WebGPU MatMulNBits can use subgroups, and Apple's `chromium-experimental-subgroup-matrix` for prefill. Our
  GEMV and GEMM kernels without subgroups fall back to shared-memory reductions, which are slower. That handicaps GATE-3
  from the start.
- OD-3 already plans a wgpu patch for async pipelines. The 7× cold-start win and the ≤ 3 s warm-up target depend on it.

**Fix.** Decide OD-3 now, as one small vendored patch of wgpu 30.0.1 (`[patch.crates-io]`, a git rev, upstream PRs
opened). It adds:
- (a) `create_render_pipeline_async` and `create_compute_pipeline_async` on the web backend;
- (b) `SUBGROUP` → `"subgroups"` in `FEATURES_MAPPING`;
- (c) optionally `chromium-experimental-subgroup-matrix`, for the LLM prefill and TTS GEMMs only.

The WGSL passes straight through on the web (`:2046`, no naga in the wasm), so the shaders only need the feature
granted. Native naga still validates them in `cargo test`. Put the patch in A-01 so R-03 and ML-01 both start on it.

## 3. The language model's real limit is the token round trip, and the plan keeps it (§5 runtime row, media.md §4.3)

**Wrong.** Today a token costs ~1.9 ms of readback, of which ~1.45 ms is waiting on the GPU. The 350M q4 weights (about
175 MB a token) read at M3 Pro bandwidth take about 1.2 ms. So today's 160 to 205 tokens/s is mostly overhead. The plan
moves sampling to the GPU but still "read[s] back one u32" a token. On the web, `map_async` resolves only on an
event-loop turn: that is one round trip a token, at best.

**Fix.** Chain tokens on the GPU:
- The sampling kernel writes the chosen id into the buffer the next step's embedding gather reads.
- It also bumps a position counter in a storage buffer (no CPU uniform write between steps).
- Encode N = 8 decode steps in one submit and read back 8 ids at once.
- Run the stop rules after the readback: newline, closing quote, sentence count, maximum tokens, deadline. The barred
  token mask and the sentence counter are a per-token class table and a few bytes of state on the GPU. At most N − 1
  tokens are wasted; replies are ≤ 32 tokens.

Two more rules:
- Build every bind group at load. A token's ~100 dispatches are `setPipeline` + `setBindGroup` + `dispatchWorkgroups`
  only, in one compute pass.
- Prefill uses the tiled GEMM. With point 2(c) it uses subgroup-matrix where offered.

Raise the GATE-3 bar to "≥ 205 tokens/s, measured" (the warm number today). The headroom is there.

## 4. The CPU model fallback needs threads, and the plan has none (§1.1 "Not chosen: one shared wasm memory", media.md §8.2 "wasm-bindgen-rayon")

**Wrong.**
- `wasm-bindgen-rayon` needs `+atomics` and a std rebuilt with `-Z build-std`, which is nightly. The plan rejects
  that, rightly, because of the 1.100.0 pin.
- So the CPU path is single-threaded. Today ORT runs it on 2 threads at 2.1 to 2.5× real time. One thread lands near
  1×, and the voice director's GPU → CPU step-down then has nothing usable to step down to.

**Fix.** Pick one at ML-01 and write it into §5:
- (a) **Sharded workers without shared wasm memory.** Each of 2 to 3 ML CPU workers holds its row slice of every
  weight matrix in its own memory. Activations (≤ 4 KB a layer) go through one plain `SharedArrayBuffer` mailbox with
  `Atomics.wait`/`notify` from js-sys. This works on stable and holds no duplicate weights. One wait and notify a layer
  costs tens of µs.
- (b) Drop the CPU path: step down from GPU straight to "paused". Measure how often the step-down fires today first.

Either way, add `relaxed-simd` dot products as a second build of `client-ml.wasm`, chosen by `WebAssembly.validate` on
a probe. Verify that Safari has relaxed SIMD before counting on it.

## 5. wasm memory never shrinks: transient peaks become the resident size (§1.1, §1.6, §7 "Big world's overview: heap ≤ 300 MB", §5 model files)

**Wrong.** Every byte that passes through a worker's linear memory raises its high-water mark for good:
- Models: `write_buffer` takes `&[u8]` from wasm memory. Loading the 228 MB LLM or the voice graphs through a whole
  `Vec` pins about that much in the ML worker. Today the voice worker is ~221 MB after optimisation.
- World data, texture decode and town JSON in the client worker do the same.

**Fix.**
- Stream weights: fetch → `DecompressionStream` → read 8 MB chunks into one reused buffer → hash with `sha2`
  incrementally → `queue.write_buffer` per chunk. Target: ML worker memory ≤ 40 MB plus the KV cache.
- In the client worker, run large one-off parses and decodes (world generation, the first world structure, texture
  transcodes) in job workers. Those workers end, so their memory is freed.
- `__memCensus` reports `memory.buffer.byteLength` per worker as the measure for the 300 MB target, not live bytes.
- Avoid `mapped_at_creation` and `get_mapped_range` for uploads. On the web they copy the whole range into a wasm
  `Vec` and back (`backend/webgpu.rs:1524-1533`, checked).

## 6. Timestamp queries: what the web backend really gives (§2.2 "Counters", §7 GPU rows, media.md §8.3 option B)

**Checked.** Only pass-level `timestampWrites` exist (`:3204-3213`, `:3322-3331`). `write_timestamp` inside an
encoder or pass panics (`:3400-3403`, `:3516`, `:3811`). That is a panic, then an abort under `panic = "abort"`: a
crash, not a missing number.

**Platform facts.**
- Without `--enable-webgpu-developer-features`, Chrome rounds timestamps to 100 µs. The bench sets the flag; the F3
  overlay and players do not.
- `timestamp-query` is optional. Verify Safari's support.

**Fix.**
- One wgpu pass per named timing. Pass 11's over-layer second pass is timed as its own row.
- A lint or wrapper so nobody calls `write_timestamp`.
- Show "GPU ms (coarse)" in F3 when the developer flag is absent.
- A fallback timer from `on_submitted_work_done` deltas when the feature is missing.
- Do not build ML option B's "per-frame GPU time budget" on 100 µs ticks. Budget by dispatch counts, calibrated in the
  bench.

## 7. Per-call glue: where the CPU target can still be lost (§2.1 pass 1, §2.2 "Instances", "Draws")

Each WebGPU call is wasm → wasm-bindgen import → JS → Dawn wire: about 0.05 to 0.2 µs. Building descriptors (a
render pass's attachments, a bind group's entries) is many such calls plus JS object allocation, a few µs each.
Render bundles cover draws well. What remains:
- **Dirty-range uploads.** Every `writeBuffer` is a call plus a staging copy in the GPU process. Instance rows and pose
  bands written as separate small ranges can mean hundreds of calls a frame. Fix: merge dirty ranges with gaps under
  4 KB, cap at about 8 `write_buffer` calls a buffer a frame, and count calls in `RenderStats`.
- **Views and bind groups.** Make every persistent target's views and bind groups at load or resize. Only the canvas
  view is made per frame. Dynamic offsets (the no-`indirect-first-instance` fallback) pass a `Uint32Array` per call,
  which is fine inside bundles and not in a per-draw CPU loop.
- **Dawn's indirect-draw validation.** Chrome validates `drawIndexedIndirect` arguments with an injected compute
  step, and the developer flag does not turn it off. Keep all of a pass's indirect arguments in one buffer. Expect it
  to appear as GPU time before each pass; R-02 records it.
- **Keep `reference-types`.** Rust ≥ 1.82 enables it on wasm32 by default and wasm-bindgen then uses an externref
  table. Never build with `target-cpu=mvp`.
- **Measure, do not guess.** Add a "glue calls a frame" counter to the R-02 acceptance: ≤ 300 calls on Medium orbit.

## 8. Textures and meshes: the decoders named are not Rust (§6.1 §9 row, OD-10, platform.md §9)

**Wrong.**
- OD-10 recommends keeping `basis.wasm`. That is C++ built with Emscripten JS glue: a JS library in the end state.
- The meshopt decoder today is the npm `meshoptimizer/decoder`.

**Fix.**
- Meshes: a pure-Rust decoder. `meshopt-pure` 1.3.0 is already in the local registry; review its licence under OD-11.
  Decode in the job worker.
- Textures, preferred: ship GPU-ready BC7 (colour, `arm`) and BC5 (normals) in KTX2 with zstd supercompression,
  decoded by `ruzstd` (pure Rust), with no transcoder at all. The target is desktop, where `texture-compression-bc` is
  near universal, Apple silicon included. Verify Safari exposes it. If downloads grow too much against today's 18 MB
  and the Pages 1 GB cap, a Rust ETC1S → BC7 transcoder is the second choice.
- Decide this at R-04, not P2. It sets the texture loader's shape.

## 9. Audio worklet: wasm-bindgen glue cannot run there, and memory growth can glitch (§1.1, §1.2 audio rows, §5 audio, GATE-4)

**Wrong.**
- wasm-bindgen's generated glue uses `TextDecoder`/`TextEncoder`, which `AudioWorkletGlobalScope` lacks. `audio-engine`
  as a wasm-bindgen cdylib fails to start.
- "Copied into the worklet's memory once" for new sounds and voice clips grows that memory on the audio thread. The
  grow can take milliseconds and detaches every cached `Float32Array` view.

**Fix.**
- Build `audio-engine` without wasm-bindgen: plain `extern "C"` exports, instantiated in the ~20-line processor from
  the `WebAssembly.Module` sent in `processorOptions`.
- Fix the memory at start (initial = maximum, for example 64 MB). Sounds and clips go into a Rust arena. Copy-in is
  sliced across quanta under a byte budget. Views are made once.
- Each quantum, copy the ring's new records into wasm memory with one `set` and let Rust parse them. Make no JS call
  per command.
- Clock: worker and worklet clocks have different time origins. Align on `performance.timeOrigin + now()`, and post
  frames rendered and `outputLatency` back for the footsteps.
- `latencyHint: "interactive"`.
- The convolver budget is fine: 3 convolvers (world bus only, media.md §1.2) × ≤ 48k taps in 128-frame partitions is
  about 1.2 M flops a quantum, ~0.1 to 0.3 ms with simd128. GATE-4 should record the real IR lengths. Non-uniform
  partitions are the lever if it fails.

## 10. Download, streaming compile and tier-up (§1.3 "Pages serves gzip", §1.5 Loader, §1.6, §7 boot rows, risk 8)

**Unverified.** "Pages serves gzip" for `.wasm`. If Pages does not compress `application/wasm`, the 9 MB raw is
what downloads.

**Fix.**
- Check it once with `curl -sI -H 'Accept-Encoding: gzip'` on a deployed wasm.
- If it is not compressed, ship `client-<hash>.wasmz` (the `*z` rule the model files already use). Stream it through
  `DecompressionStream` into `compileStreaming(new Response(stream, {headers: {"content-type": "application/wasm"}}))`.
  The compile still overlaps the download.

Further points:
- **Code cache.** Verify that V8's wasm code cache is hit on the second boot when the module comes from the isolation
  service worker's Cache Storage (DevTools "wasm cached module" trace event). If it is not, every boot pays the Liftoff
  and TurboFan compile of 9 MB.
- **Tier-up.** The first seconds run Liftoff code, 2 to 3× slower. `render.mjs` must warm up long enough on both
  clients (≥ 5 s of frames before measuring) or the "before and after" rows compare JIT warm-ups.
- **Start-up order.** In `client_main`, start `requestAdapter` and `requestDevice`, all async pipeline creation (point
  2) and the `bundle.json` fetches together.
- **Cold warm-up.** The "Cold pipeline warm-up 9.9 s → ≤ 3 s" row must clear Chrome's GPU shader cache to mean cold;
  warm boots hit Dawn's blob cache.

## 11. Bench hooks: a 10 Hz mirror makes synchronous getters stale (§1.2 last row, D-01, D-02, owner rule "same tools")

**Wrong.**
- `window.__bench` and `__gameStats` on the main thread answer from a mirror that is up to 100 ms plus a message hop
  old. Tools that act and then read (`steps.mjs` counts, settle waits) will race.
- Frame times taken from the main thread's rAF would measure the shell, not the client.

**Fix.**
- Hooks return promises that ask the client worker and await its answer.
- In T-01, change the tools to `await page.evaluate(async () => ...)`. That is harmless on the TS client (awaiting a
  plain value), so one tool still runs both.
- Frame, CPU and GPU times are taken in the client worker and posted with the result.
- The mirror stays only for cheap polls (`__benchReady`).

## 12. The interface's redraw policy, as the platform shapes it (§2.1 passes 0 and 14, §4.2, GATE-2)

- **No damage regions.** A WebGPU canvas texture is not kept after present. Every interface-only frame is a
  full-canvas upscale of the kept picture plus every visible panel's quads. GATE-2's "pass 14 under 0.3 ms" must be
  measured at the largest canvas (2160p, device pixel ratio 2) with the glass blur.
- **Continuous redraws.** Spinners (Busy, loading), keyframe loops, toasts and money floats keep pass 14 at the
  display rate. Cap loop animations at 60 Hz. The interface counts as idle only with no running animation.
- **Text spikes.** New glyphs and a panel's first layout (catalog, job board) land in a frame and hurt p99. Rasterise
  Latin-1 for the theme's fixed sizes and weights at load. After that, a per-frame budget for new glyphs (for example
  32), with shaping cached by (text, style).
- **Text field position.** The real `<input>` must follow a scrolling or animating field every frame it moves. Send
  its rectangle on change, not on the 10 Hz mirror tick, or it visibly lags.
- **Hold gate in the worker.** When nothing is dirty and nothing waits, stop asking for rAF and wake on a message
  (input, snapshot, timer). That is zero wake-ups while paused, not 120 checks a second.

## 13. Isolation edges that turn into a refusal screen (§1.3, OD-5)

- **Hard reload.** Shift-reload bypasses the service worker, so the page loads not isolated. The reload-once
  `sessionStorage` flag then stops the second try, and the Rust client shows its refusal although isolation works.
  Fix: refuse only when `navigator.serviceWorker` is unavailable or registration fails. Otherwise reload while
  `!crossOriginIsolated && !controller`, at most 2 tries counted in the URL.
- **Workers.** Every worker and the worklet module must come through the service worker with COEP, or start from blob
  URLs made by an isolated owner. A dedicated worker whose script lacks COEP is not isolated and has no
  `SharedArrayBuffer`. Add an `isolated` check per thread to the M0 acceptance.

## 14. wasm size levers the wave-0 rules work against (§1.6, wave0.md porting rules and W0-102)

- **Serde.** Wave 0 derives `Serialize + Deserialize` on every JSON interface. Serde's code is per type: hundreds of
  types make megabytes raw. Fix: derive only the direction used. `Deserialize` for content and inbound wire.
  `Serialize` only for saves, settings, commands and hook JSON. Parse with `from_slice`, not through `Value`.
- **`regex` in `talk_clean`.** It brings Unicode tables, hundreds of KB. Fix: `regex-lite` (no lookarounds are used),
  or a hand scanner.
- **Tokenizer.** Parsing `tokenizer.json` (3.3 MB, 63,683 merges) at run time costs time and RAM. Fix: `crates/tools`
  writes a binary rank table. Our own BPE reads it. The `tokenizers` crate becomes a native dev-dependency, used only
  as the golden oracle in `cargo test` (no Bun needed).
- **wgpu and cosmic-text features.** Set wgpu `default-features = false, features = ["webgpu"]` on wasm32 and confirm
  with `cargo tree -e features` that no naga or wgpu-core is in the client wasm. cosmic-text without system fonts or
  `fontdb` scanning; one embedded Inter.
- **Gate the budget.** Put the 3.0 MB gzip limit in the existing CI `sizes` step, with a `twiggy top` diff in each
  PR that grows it more than 2 %.

## 15. Job workers re-parse everything, because each has its own memory (§1.1 job workers, A-04)

**Wrong.** "Started on need, stopped when idle" means every new job worker re-instantiates the 9 MB module, which is
cheap from the shared `Module`, and re-parses `bundle.json` and the content index, which is not.

**Fix.**
- Post content to job workers as one compact binary blob made once by the client.
- Keep one job worker alive while New game or the editor is open (the houses rule already says this). Stop it 30 s
  after leaving.
- Measure the job start in `perf` spans.

## 16. Smaller platform gaps

- **Low's scene target.** `rg11b10ufloat` (§2.1 pass 11) is renderable only with the optional
  `rg11b10ufloat-renderable` feature. Fall back to `rgba16float` when it is absent.
- **The ML device.** Option A (own device in the ML worker) is right for M0. Record in GATE-3 the frames-while-speaking
  row with both clients at 120 Hz. Chrome gives no queue priority between devices.
- **Dev profile opt-level.** `client-ui` and `client-web` at `opt-level = "s"`: layout and shaping run on every
  rebuilt panel, so check that the GATE-2 pass-14 number is taken on the release profile.
