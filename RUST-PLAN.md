# Rust client plan

The whole client becomes Rust compiled to wasm: renderer (wgpu, WebGPU only, GPU-driven), interface, game layer, audio,
voice and language model, saves, settings, debug and bench hooks. The TypeScript/PlayCanvas client stays playable until
the Rust client is at parity. Best possible performance comes first; the look and every feature and optimisation stay.

**All source is Rust.** The only JavaScript in the end state is what the browser forces, and a tool generates it
(section 1.5): wasm-bindgen's glue and the entries of the page, the workers, the worklet and the service worker. No JS
library stays: onnxruntime-web, `@huggingface/tokenizers`, the Basis transcoder, `meshoptimizer` and `@fontsource` go.

Inputs: `render-plan/inventory/*.md` (11 files, the map of today's client), `bench-results/three-before/` (the before
numbers), `render-plan/wave0.md` (the first 120 units), `render-plan/critique-*.md` (four reviews, folded in; what was
not taken is in section 11). Numbers marked "today" are measured (inventory or baseline);
numbers marked "target" are goals, not measured.

Words: **client worker** = the dedicated worker that runs the Rust client; **shell** = the small main-thread part;
**batch** = one (pipeline, mesh) pair drawn by one indirect command; **OD-n** = owner decision n (section 9);
**GATE-n** = a measured gate (section 8); **F-n** = a follow-up (section 10).

---

## 1. Architecture

### 1.1 Threads

| Thread | Runs | Why there |
|---|---|---|
| Main (shell) | `client-shell.wasm`. At start: the isolation check and reload, the loading bar, the fetches of `bundle.json` and the sky file, the sim worker (the shell keeps a port to it, so "save now" works after a client crash). Then: forwards pointer, key, wheel, resize, pixel-ratio, visibility and focus events, and decides at once what must be decided inside the DOM handler (1.2a); holds the one real text field (typing, IME, clipboard) and the invisible ARIA mirror with its real form elements (screen readers, Playwright); owns what only the main thread has: `localStorage` and its `storage` event, clipboard, `matchMedia` (reduced motion), user activation, `storage.persist()`, `pagehide`, the `AudioContext`, file and colour pickers, downloads; the crash screen (plain DOM) | Only the main thread gets DOM events and may own DOM. It does nothing per frame. |
| Client worker | `client.wasm`: game layer, interface, renderer on an `OffscreenCanvas`, its own `requestAnimationFrame` | Game, interface and renderer share one thread, so today's ~20 synchronous queries (`pick`, `project`, `simHead`, `heightAt`...) stay plain calls and overlays match the picture of the same frame. The ARIA mirror's style and layout work, and any main-thread task, can no longer delay a frame. With nothing dirty and nothing waiting it asks for no `requestAnimationFrame` and wakes on a message (input, snapshot, timer): no wake-ups while paused. |
| Sim worker | `sim-worker.wasm` (sim-core, as today) at 60 steps/s | Unchanged: fixed rate whatever the frame rate. |
| Job workers (0 to 2, started on need, stopped when idle) | `client.wasm` again with the entry `job_main`: world and town generation, town checks, land and street plans, sound synthesis | Seconds of work must not sit in the frame. One compiled module, posted to each worker. Large one-off parses and decodes (world generation, the first world structure, mesh and texture decode) also run here: wasm memory never shrinks, but a worker that ends gives its memory back. Content reaches a job worker as one binary blob made once by the client (no second parse of `bundle.json`); one worker stays alive while New game or the editor is open and stops 30 s after. |
| Audio worklet | `audio-engine.wasm`: the mixer. Built without wasm-bindgen (plain `extern "C"` exports: the worklet scope has no `TextDecoder`, so the generated glue cannot start there); memory fixed at start (initial = maximum, 64 MB: a grow on the audio thread glitches and detaches every view) | Sample-exact, no main-thread jank in the sound. |
| ML worker (0 or 1) | `client-ml.wasm` with its own GPU device: speech and language model | A model's dispatches must not sit in the renderer's queue (GATE-3 steers the kernel work). A CPU path, if OD-19 keeps one, is 2 to 3 more workers without shared wasm memory. |
| Service worker | Until the switch: today's `isolation-sw.js` (the TS client's, serving both). At the switch: `client-sw.wasm` with the entry `sw_main` (A-08, OD-17; its own crate since SW-CRATE, owner 2026-11-30) | The isolation headers and the data cache. |

Decision: **client worker by default, the same client able to run on the main thread** (`?thread=main`). The client takes
its events from a queue and its canvas from a handle, so the thread is a start-up choice, not a design fork. GATE-1 at M0
measures both with `tools/bench`; the worker stays the default unless it is slower or Safari cannot run it.

Not chosen: one shared wasm memory across threads (needs `+atomics` and a rebuilt std on nightly; the project pins
stable 1.100.0). Each thread has its own memory; what crosses is listed below.

### 1.2 What crosses, and how

| From → to | What | How | Size / rate |
|---|---|---|---|
| Sim → client | Snapshot (residents, cars, signals, trails) | The existing triple buffer in a `SharedArrayBuffer` (16 B header + 3 slots), `Atomics.exchange` with the fresh bit. The client is the one reader. The reader copies only the used rows (counts in the header) into its memory. | 706,768 B shared; up to 235 KB a frame, usually tens of KB |
| Sim → client | World structure, HUD update, items, lamps, curtains | UTF-8 JSON bytes in a transferred `ArrayBuffer`, parsed by serde into the wave-0 wire types. Later a binary encoding (A-07, measured first). | 10 Hz HUD; world at most every 100 ms |
| Sim → client | Wall, low-wall and floor meshes, rooms | Transferred typed arrays, copied once into the mega buffers | megabytes, on change only |
| Client → sim | Commands, view and watch rectangles, save and other requests | JSON bytes; requests answered by id | on input |
| Shell → client | Input events (packed numbers: `key`, `code`, `repeat`, modifiers, `buttons`, `pointerType`, click count, `deltaMode`; `pointercancel` and window blur cancel gestures), canvas size and pixel ratio, visibility, focus, text-field and form-element values and composition, file bytes, audio clock offset | `postMessage`; pointer moves kept to the newest per frame in the worker | per event |
| Shell → client | Main-thread state the worker cannot read: `localStorage` snapshot at start and `storage` events, reduced-motion changes, clipboard read results, user activation, `pagehide` | `postMessage` | at start, then on change |
| Client → shell | ARIA mirror changes (at most 10 Hz) and form-element values; the text field's rectangle and style on every change (it must follow a scrolling field, so never on the mirror's tick); cursor, title; `localStorage` writes, clipboard writes, download and persist requests; the game-key set and the "text field focused" flag (1.2a); fatal error | `postMessage`, batched | small |
| Shell → sim | "Save now" on `pagehide` and after a client crash | The shell's own `MessagePort` to the sim worker | rare |
| Client → audio worklet | Play, stop, set-target, voice-start commands | A single-producer single-consumer ring of fixed 16-byte records in a `SharedArrayBuffer`. Each quantum the generated processor copies the new records into wasm memory with one `set` and Rust parses them: no JS call per command, no allocation or GC on the audio thread | 64 KB ring |
| Client or job → audio worklet | Sound buffers, room responses, voice clips | One `SharedArrayBuffer` per buffer, registered by id, copied into the engine's arena in slices across quanta under a byte budget; views made once | ~200 sounds, made lazily |
| Audio worklet → client | Frames rendered, output latency (heel strikes are timed on them) | Two atomics in the ring's header; the two clocks are aligned on `performance.timeOrigin + now()` | per quantum |
| Client ↔ job workers | Jobs and results (drafts, plans, mesh data) | Transferred `ArrayBuffer`s; newest-wins and a cancel flag checked between passes | on demand |
| Client ↔ ML worker | Line requests, clips (f32 samples), viseme tracks, tokens | Transferred buffers; one GPU job at a time (`inferenceSlot`), holds while a scene builds. Weights never pass whole through wasm memory (section 5) | per spoken line |
| Shell ↔ client (bench builds only) | `window.__*` hooks | Every hook returns a Promise: one request to the client worker, answered by id (the tools act and then read, so a mirror would race). Frame, CPU and GPU times are taken in the client worker. A 10 Hz mirror stays only for argument-free polls in `waitForFunction` (`__benchReady`) | per call |

### 1.2a What the shell decides inside the DOM handler

The worker would answer too late for these, so the shell applies rules the client pushed beforehand (A-02).

| Duty | Rule |
|---|---|
| `preventDefault` on keys | For the pushed game-key set (Space, Tab, F3, F8, Ctrl+Z, Ctrl+Y, PgUp, PgDn...), never while a text field has focus |
| Wheel | Listener with `passive: false` (zoom to the cursor); Ctrl+wheel never zooms the page |
| Context menu | Suppressed everywhere but on text fields |
| Pointer capture | `setPointerCapture` on every pointerdown over the canvas |
| Audio | Unlock on the first gesture, or at once when `userActivation.hasBeenActive`; resume after Safari's `interrupted` |
| Files | Picker results and (dev) dropped `.glb` files are read here and their bytes posted |
### 1.3 Isolation on GitHub Pages

| Fact | Plan |
|---|---|
| Pages sends no COOP/COEP headers | Same-origin responses are re-wrapped with COOP `same-origin`, COEP `require-corp`, CORP `same-origin`, and the page reloads once. Until the switch by today's `web/public/isolation-sw.js` (136 lines, the TS client's); at the switch by the same rules in Rust (`sw_main`, A-08, OD-17). |
| The Rust client needs `SharedArrayBuffer` (snapshot, audio ring) | No second code path (OD-5). The shell refuses, with a plain screen that says why, only when `navigator.serviceWorker` is missing or registration fails. Otherwise it reloads while the page is not isolated and has no controller, at most 2 tries counted in the URL (a hard reload bypasses the service worker, so one `sessionStorage` flag would refuse wrongly). Every worker and the worklet module load through the service worker; each thread checks `crossOriginIsolated` at start (M0 acceptance). |
| The service worker is also the data cache | Its `HASHED` rule matches only names directly under `/assets/`, and its sweep deletes what `bundle.json` `built` does not list. So the Rust client's hashed files (`<name>-<8 hex>.wasm`, `.js`) are written into `dist/assets/` after Vite's bundle step and added to `built` (A-01). Never into `web/public/assets/`: Vite's `isolationWorker` plugin throws on hashed names there. |
| Compression on Pages | Size budgets below are gzip. Not verified for `.wasm`: A-01 checks a deployed file once (`curl -sI -H 'Accept-Encoding: gzip'`). If Pages does not compress it: `client-<hash>.wasmz` through `DecompressionStream` into `compileStreaming` (the compile still overlaps the download). A-01 also checks that V8's wasm code cache is hit on a second boot through the service worker's cache; if not, every boot compiles 9 MB again. |

### 1.4 Crates

| Crate (path under `crates/`) | Kind | Holds | Depends on |
|---|---|---|---|
| `client-base` (`client/base`) | lib, native tests | Exact maths (`pmath`, `noise`, `js`), wire types, content shapes and index, settings and save rules, presets, chunks, lens | serde |
| `client-worldgen` (`client/worldgen`) | lib | `web/src/game` generator and editor rules, land, roads, junctions | client-base |
| `client-scene` (`client/scene`) | lib | `web/src/render/shared`: geometry, house, street, nature, residents' posing, cameras, light by the hour. No GPU. | client-base, client-worldgen |
| `client-media` (`client/media`) | lib | Sound, voice, language-model and talk rules | client-base, sound |
| `client-logic` (`client/logic`) | lib | Small game and interface logic | the three above |
| `client-render` (`client/render`) | lib | The wgpu renderer: buffers, culling, passes, WGSL. Runs natively too (tests, offline bakes). | wgpu (patched, OD-3), client-scene |
| `client-ui` (`client/ui`) | lib | The interface toolkit and the screens | taffy, cosmic-text (no system fonts), client-render, client-logic |
| `client-game` (`client/game`) | lib | Session, Build mode, menus' scene, walk, town jobs | all libs above |
| `client-audio` (`client/audio`) | lib | The sound directors; commands to the mixer | client-media |
| `audio-engine` (`client/audio-engine`) | cdylib, no wasm-bindgen | The mixer in the worklet (no allocation while running, fixed memory) | sound (filter maths) |
| `client-ml` (`client/ml`) | cdylib + lib | Model runtime, tokenizer, model files | wgpu, voice, client-media |
| `client-web` (`client/web`) | lib | Every browser API: storage, IndexedDB, fetch, workers, events, `window.__*` hooks | web-sys, js-sys |
| `client` (`client/app`) | cdylib | Entries: `client_main`, `job_main`. Features `bench`, `dev`. | everything |
| `client-shell` (`client/shell`) | cdylib | The main-thread part (entry `shell_main`) | client-web |
| `client-sw` (`client/sw`) | cdylib | The service worker (entry `sw_main`, A-08; split out of the shell by SW-CRATE, owner 2026-11-30, so the shell keeps its budget) | - |
| `sim-worker` (`sim-worker`) | cdylib | The sim worker's loop (today `core/sim.worker.ts`) on sim-core | sim-core |
| `tools` (existing) | bins | New: `client-loader` (writes the generated entries of 1.5), `cargo site` (what the Vite plugins did), `cargo serve` (dev server), offline bakes, the TS tools as bins | client libs |

The first five exist now as a skeleton (wave 0). A-01 creates all the others the same way: every planned module as a
`//!` stub, every planned dependency. After that no package edits a `lib.rs`, a `Cargo.toml` or the workspace `members`;
a dependency added later goes through one owner (T-05), and `Cargo.lock` is regenerated at merges. `sim-wasm`,
`sound-wasm`, `voice-wasm` go at the switch.

### 1.5 Build and loader

| Topic | Decision | Reason |
|---|---|---|
| Tool | `cargo build --target wasm32-unknown-unknown` + the pinned `wasm-bindgen` CLI 0.2.130 + native `wasm-opt` (binaryen.js is today's slow step; never `-tnh`/`-iit` with `panic = "abort"`), through `tools/wasm-cache.sh` (new entries `client`, `shell`, `audio`, `ml`, `simworker`). Not trunk. | One toolchain that exists already; the cache gives 0.2 s hits; trunk would add a second wasm-bindgen pin and still not do hashes, bundle, service-worker stamp or the debug endpoints. |
| wgpu version | 30.0.1 (in the local registry), or the newest whose `web-sys`/`js-sys` resolve under `wasm-bindgen = "=0.2.130"`; if none does, bump the project's pin everywhere at once (owner's rule: bump the project, not the CLI). `default-features = false`, features `webgpu` + `wgsl` only on wasm (no WebGL, no GLSL, no SPIR-V); `cargo tree -e features` must show no naga and no wgpu-core in the client wasm (on the web WGSL goes straight to the browser). | Size and the WebGPU-only rule. |
| wgpu patch (OD-3) | One small carried patch, `[patch.crates-io]` at a git rev, upstream PRs opened, made in A-01 so R-03 and ML-01 start on it: (a) async render and compute pipeline creation on the web backend, (b) `SUBGROUP` → `"subgroups"` in the web feature map. | Checked in 30.0.1's source: the generated binding for `createRenderPipelineAsync` is there but unused, the web backend creates pipelines only synchronously (62 ms each today: 69.6 s serial against 9.9 s parallel for 160), never asks for `subgroups`, and a raw `GPURenderPipeline` cannot be handed back to wgpu, so there is no way round a patch. |
| Dev profile | `[profile.client-dev]`: `inherits = "release"`, `lto = false`, `codegen-units = 16`, `incremental = true`, `panic = "abort"`. `bun run rs:dev` builds with it and skips `wasm-opt`. Gate and bench numbers are never taken on it. | Fat LTO was 113 s against 22 s for one sim edit; the client is much larger. |
| Release profile | The existing `release` (fat LTO, 1 unit, abort). `[profile.release.package.client-ui]` and `client-web` at `opt-level = "s"`; layout and text go back to 3 if GATE-2's pass-14 number needs it. `simd128` on; `reference-types` kept (never `target-cpu=mvp`: wasm-bindgen's externref table needs it). | The interface is mostly not hot; size matters there. |
| Bench build | `client --features bench` on the release profile, into the bench dist when `VITE_BENCH=1` (A-01; `tools/bench/lib/build.mjs` calls it, T-01). | M0 needs `render.mjs --client rs` on a build with hooks; today only Vite's bench build keeps them. |
| Loader | `rs/index.html` is static HTML and CSS (the loading bar paints at once) plus one generated line that imports the shell's glue and calls `init`. Everything else is the shell's Rust: isolation check, service-worker registration, the fetches of `bundle.json` and the sky file, `compileStreaming` of `client.wasm` while it downloads, the `WebAssembly.Module` posted to the workers. `client_main` starts `requestAdapter`/`requestDevice`, pipeline creation and the bundle's fetches together. | First paint at once; one download and one compile of the big module; no hand-written script. |
| Served beside the TS client | Build output in `web/.rs/` (git-ignored, so Vite's `public` copy never sweeps a stale build into `dist`). Dev: Vite serves it at `/rs/`. Build: the page into `dist/rs/`, hashed files into `dist/assets/` and `built` (1.3). `?client=rs` on `/` redirects there. | Both clients playable from one deploy with the same headers, service worker and data; the benches open either. |

**JavaScript in the end state.** Every piece is generated; none is written by hand and none is a library.

| Piece | Why the browser forces it | Generated by |
|---|---|---|
| wasm-bindgen glue, one per module | wasm reaches Web APIs only through JS imports | the pinned wasm-bindgen CLI |
| The page's `import` + `init` line | A page starts wasm only from a script | `client-loader` (a `tools` bin, A-01; part of `cargo site` from T-02) |
| Worker entries (import the glue, call `client_main`, `job_main`, the sim's or the ML entry) | `new Worker` takes a script | `client-loader` |
| The `AudioWorkletProcessor` class (instantiate the module from `processorOptions`, copy ring records in, call the exported `process`) | `registerProcessor` takes a JS class, and the worklet scope cannot run wasm-bindgen glue | `client-loader`, from a template of about 25 lines |
| The service worker script: classic-script glue with the module's bytes inlined | A service worker is a script, and its `install`/`fetch` handlers must register in the first evaluation, so the module is compiled synchronously | `client-loader` (A-08) |

Not client source: the Playwright harnesses under `tools/` stay JS by the owner's rule (they drive both clients). Until
the switch: `isolation-sw.js`, Vite and the TS client.
### 1.6 Size budget (target, gzip; not measured)

| Module | Today | Budget | Split rule |
|---|---|---|---|
| `client.wasm` | PlayCanvas ~2 MB JS + app JS chunks | ≤ 10 MB gzip, ≤ 30 MB raw (owner, 2026-11-30, raised from 6.0 / 18 once G-09 linked the whole world generator in: 24.5 MB raw, about 6.2 MB gzip; after P3 it was 4.97 MB gzip, 14.5 MB raw; all Rust code with the voices 7.2 MB against the TS's 10.8) | One module per thread role, never lazy chunks. Dev pages and bench hooks are cargo features left out of the release. The CI `sizes` step holds the budget; a PR that grows it more than 2 % carries a `twiggy top` diff. |
| `client-shell.wasm` | - | ≤ 120 KB gzip (owner, 2026-12-01, raised from 90 KB; 84.0 KB after D-02C) | Must show the loading bar and the crash screen alone. |
| `client-sw.wasm` | - | ≤ 25 KB gzip (SW-CRATE: 19.4 KB) | Inlined in the generated service-worker script (32 KB gzip). |
| `sim-worker.wasm` | 1.17 MB brotli (4.43 MB raw) | ≤ 6 MB raw, ≤ 2.3 MB gzip (owner, 2026-12-01, raised from 4.43 MB raw) | - |
| `audio-engine.wasm` | sound 380 KB raw | ≤ 150 KB gzip | - |
| `client-ml.wasm` | ORT wasm 28.7 MB; voice worker about 221 MB of memory | ≤ 700 KB gzip; worker memory ≤ 40 MB + the KV cache | Loaded only when voices or the model are on. Weights stream to the GPU (section 5). |
| Font | `@fontsource-variable/inter` woff2 subsets | one Inter Variable TTF, gzip size measured by U-01 | The same file feeds the glyph atlas and, through `@font-face`, the shell's text field. Coverage as today (latin, latin-ext, cyrillic, greek, vietnamese); italic only if U-01 finds a use. |
| Each worker's `WebAssembly.Memory` | - | reported by `__memCensus`; summed for section 7's heap target | wasm memory never shrinks: the high-water mark is the resident size. No `mapped_at_creation`/`get_mapped_range` uploads (on the web they copy the range through a wasm `Vec`). |
| First interaction | boot 10.8 s (M3 Pro, measured 2026-11) | ≤ 6 s | `perf` spans, `tools/bench/loading.mjs`. The first seconds run baseline-compiled code (2 to 3× slower) until tier-up. |

Levers if over: `opt-level = "s"` on more crates, no `serde_json` in hot crates (it is 28 % of the sim's code today),
serde derives only in the direction used and `regex-lite` in `talk_clean` (F-6), the tokenizer as a binary table
(section 5), `wasm-opt -O3`.

---

## 2. The renderer's frame

Game space is used as it is (left-handed, y up, z south): no mirrored root, no `-z` flips. Depth is reversed-Z `depth32float`.
Heights handed out stay relative to the datum (the viewed lot's pad), as today's contract says.

### 2.1 Passes in order

| # | Pass | Target | Drawn when | Notes |
|---|---|---|---|---|
| 0 | Hold gate | - | Every refresh the pacer allows | Scene dirty counter and interface dirty counter. Neither changed and no waiter: nothing is submitted, `getCurrentTexture` is not called and no `requestAnimationFrame` is asked for (0 draws, as today's held frames). Flowing water in view keeps 30 Hz. The interface is idle only with no running animation; loops (spinners, floats) are capped at 60 Hz. |
| 0b | Frame budgeter | - | Every drawn frame | Every rate-driven redraw (mirrors, still sun map, movers, lamp layers, thumbnail, portrait and picture work, pose LOD bands) has a phase; at most one heavy extra goes into a frame; an urgent change takes the next free frame. Today's missed refreshes are such lumps landing together (CPU p95 11.4 ms in a run averaging 7.7 ms). |
| 1 | CPU update | - | Scene dirty | Snapshot read and interpolation, lighting step (≥ 0.5 game min, ≥ 100 ms), residents' posing (rate by size on screen), object motion, camera. Writes only dirty ranges: instance rows, pose rows, the frame uniform block; ranges with gaps under 4 KB are merged, at most about 8 `write_buffer` calls a buffer a frame (each is a glue call and a staging copy), counted in `RenderStats`. No allocation. |
| 2 | Skin (compute) | Skinned vertex arena (storage buffer) | A resident posed | One dispatch over a flat list of (pose row, LOD mesh, vertex range) jobs, with morphs, cloth ease and sway; rows whose pose did not change are skipped. Arena slots are per (resident, LOD mesh): the main view reads the full mesh, shadow and far views their cheaper `lod.body` and shells. No pass skins again (today each does). |
| 3 | Cull (compute, in the same compute pass as 2) | Visible lists + indirect arguments | Scene dirty | **One dispatch over (instance × view)** for all views (main, sun still, sun movers, lamp layers, mirrors, thumbnail): a dispatch per view would be 10 small serialised ones. Hidden bit, sphere against the view's planes, distance LOD, per-view masks. Counts are reset by one `copyBufferToBuffer` from a template. Compaction keeps order (per-workgroup count, prefix sum, scatter; `subgroups` where granted): the instance order is the same every frame, so equal-depth instances do not flicker and shot compares stay exact. |
| 4 | Room light lists (CPU, no pass) | Storage array by room id (≤ 256), each with up to N lamp indices | A lamp or its fade changed | A lamp lights only its room and there are ≤ 32, so a cluster grid is not needed: the fragment already knows its room and loops that room's lamps. R-07 first checks that no lit lamp crosses rooms; one that does is listed in each room it lights. |
| 5a | Sun shadow, still casters | `depth32float` 1024/2048/4096 | A still caster in the square changed, or the sun turned ≥ 0.25° | Fixed square round the viewed lot, texel-snapped, depth range with hysteresis. Shadow views choose LOD and tree-or-card from the square's centre with fixed thresholds, never from the eye, and ignore the wall-cut stream (the whole house casts): orbiting changes nothing in the still map. |
| 5b | Copy still → sun map, then movers | Sun map (`LoadOp::Load`) | A mover posed in the square, at `shadowRate` 15/30/30 Hz; urgent changes at once | `copy_texture_to_texture` of depth, then residents, moving parts, driving cars. The copy is the whole map (64 MB at 4096², about 23 times a second): R-08 measures it against movers in their own small map sampled with `min()` of the two compares, and keeps the cheaper per preset. |
| 6 | Lamp shadows | `depth32float` 2D array, four 1024² layers (an atlas's memory) | A lamp takes a layer, a caster moved, a resident moved in its room (15/15/30 Hz) | Preset 0/2/4 lamps. Each layer is its own pass with `clear` (tiles of one atlas texture cannot be cleared one by one). |
| 7 | Mirrors (0 to 2) | `rgba16float` + depth, MSAA by preset, scissored to the glass | On screen and dirty, at `mirrorRate` and by size (≤ 12 Hz for small glass) | Reflected view, oblique near plane derived for reversed-Z 0..1 depth; five-plane cull, residents by their bounds. Winding flips, so the surfaces mirrors show (house, objects, residents; not ground, grass, water, town) have `frontFace: cw` pipeline variants. MSAA attachments are discarded with a resolve target. Target freed 10 s after last use. |
| 8 | Thumbnail camera | Its own target through the same post chain | On save, report, menu still | In the same frame, before the main view, at the scene's sample count (no extra pipeline set). |
| 9 | Depth pre-pass (Medium, High) | 1× depth | Contact shading > 0 (off in the town view) | Position-only: the interleaved 32 B stream with only the position attribute declared (no second buffer); residents read the skinned arena, so the pre-pass skins nothing. Lawn and plants left out. |
| 10 | Contact shading | Half-size AO | With pass 9 | One compute pass with the bilateral blur in workgroup memory, measured against today's AO + two blurs; the cheaper stays (R-10). Passes 9 and 10 are the largest GPU share after the scene today (about 2.6 ms of pass time in a 5.3 ms frame). Read inside lighting, not multiplied on the picture. |
| 11 | Scene | Medium/High `rgba16float` MSAA 4; Low `rg11b10ufloat` 1× (needs `rg11b10ufloat-renderable`, else `rgba16float`) | Scene dirty | **One render pass.** Order: house → objects → residents → street → ground → sky; then build effects; then blended in a fixed order (contact shadows, light pools, water, glass, glows, films); then the over-layer (thing in hand) after a scissored full-screen triangle that writes far depth (compare `always`, no colour); then handles with compare-`always` pipelines. MSAA colour and depth end in `discard` with a `resolveTarget`: no multisampled attachment is ever stored (a second pass on the same colour would store and reload about 66 MB each way at 1080p). |
| 12 | Bloom | Half-size down/up chain | Night only (targets kept, passes off by day) | Threshold follows exposure. |
| 13 | Compose (Low; Medium/High see 14) | Scene-size `rgba8unorm` (kept) | Scene dirty | Exposure, vignette, ACES, gamma 1/2.2, contrast, curves, night grade. Low keeps this pass: FXAA 3.11 needs the tone-mapped picture at scene size, grade after it. |
| 14 | Present + interface | The canvas at native pixels, format from `getPreferredCanvasFormat()` | Scene or interface dirty | Medium/High: compose and upscale in one step, straight from the kept HDR resolve (pass 13 and its 8 MB target go), if R-10's shots match: filtering before tone-mapping can change edges when the scene (720 to 2160 lines) is upscaled; else pass 13 stays. Then the interface on top; glass panels read a blurred quarter-size copy whose downsample carries the compose maths. **Interface-only changes redraw this pass alone**, composing again from the kept picture. There are no damage regions (the canvas texture is not kept after present), so it is always one full-canvas pass. |
| 15 | Readbacks | Staging buffers | Requested | Save thumbnail only (JPEG through `OffscreenCanvas.convertToBlob`). Portraits and catalog pictures stay GPU textures the interface samples: no readback, no encoding. |

Timing: one wgpu pass per named timing, by pass-level `timestampWrites` only (`write_timestamp` panics on the web, so
the renderer's wrapper does not offer it). Without Chrome's developer flag timestamps are rounded to 100 µs and F3 says
"GPU ms (coarse)"; without `timestamp-query`, a timer from `on_submitted_work_done` deltas. On Apple GPUs pass times
overlap and do not add up (nine bloom levels each read about 2.9 ms in a 5.7 ms frame): they are reported, but a
feature's cost is accepted only by toggle (`?diag=noao`, `nobloom`, `nomirrors`) on the frame's GPU time. Core WebGPU
MSAA is 1 or 4 samples.
### 2.2 GPU-driven drawing

| Piece | Design | WebGPU fact it rests on |
|---|---|---|
| Mega buffers | One vertex buffer per format and one `u32` index buffer, sub-allocated (offset allocator with free list). Formats: static 32 B (position f32×3, normal snorm16×3 + material slot u16, colour unorm8×4, uv f32×2); wall-cut u8×4 as a second stream for house meshes only; terrain 20 B; resident source (as `cargo characters` packs it); skinned arena 20 to 24 B (position, packed normal, the tangent Kajiya-Kay hair needs). Capacity is reserved per region at world build and grows (doubling) only behind the loading cover or a streaming swap: a new buffer means new bind groups and every bundle recorded again (re-records counted in `__memCensus`). Which meshes keep a CPU copy is a flag per use (table tuck, held parts, birds' ridge, contact shapes, `objectPoints`, town ghosts), held to today's 43 MB (R-04). | `drawIndexedIndirect` takes `firstIndex` and `baseVertex`. R-01 requests the adapter's `maxBufferSize`, `maxStorageBufferBindingSize` (defaults 256 and 128 MiB) and `maxTextureArrayLayers`. |
| Mesh table | Storage buffer: per mesh bounds sphere, index range, base vertex, LOD chain (near, far, card), flags. | - |
| Instances | One storage buffer of 64-byte rows: 3×4 transform, colour u32, extra u32 (atlas tile, resident row, pane set, gate angle), mesh u32, flags u32 (hidden, casts sun, casts lamp, mover, dig, no-lamps, storey, cut bits). CPU keeps the copy and uploads dirty ranges. "Hidden" is a bit, not a zeroed matrix. | `queue.writeBuffer` with an offset. |
| Culling | Pass 3. Each batch owns a fixed slice of the visible list (its instance count); kept instances are compacted into it in order and the count lands in the batch's indirect arguments. Blended draws are few: CPU-sorted lists. Residents: the CPU chooses each one's LOD (it does for pose LOD already, with a hysteresis a stateless cull cannot have) and writes a root-based bounds sphere into each part's instance row, so the cull removes residents per view. | Storage buffers and compute are core. |
| Draws | A GPU cull can empty a batch, not remove it: the CPU still issues every batch in every view, and Chrome validates each indirect draw. Today's 782 draws are already one instanced draw per mesh after CPU culling, so batches are kept few by construction: **(1)** a template's meshes merge into one mesh with per-vertex material slots: one batch per template per pipeline; **(2)** views with many meshes (town view, sun still, lamp layers, woods) use **cluster vertex pulling**: static meshes split into 64- or 128-triangle clusters, the cull writes (instance, cluster) pairs, and one non-indexed `drawIndirect` per pipeline per view pulls index and vertex from storage buffers (cluster frustum and cone culling come with it; about 3× the vertex invocations, so heavy near meshes stay indexed batches); **(3)** render bundles are per region (lot, street group, land ring) and the CPU executes only those that touch the view. A bundle is recorded again only when its batch list changes; all of a pass's indirect arguments sit in one buffer. R-02 measures (1) and (2) on the village's real mesh set. | No multi-draw-indirect in core WebGPU; Chrome's is experimental behind the unsafe flag, which players do not have. The client never requests a `chromium-experimental-*` feature unless `?exp=` is set, and `--client rs` bench runs drop `--enable-unsafe-webgpu` (they keep `--enable-webgpu-developer-features` for full-precision timestamps; T-01). |
| First instance | The vertex shader reads `visible[firstInstance + instance_index]`. Needs the optional feature `indirect-first-instance`; without it, a 16-byte uniform per batch with a dynamic offset, set inside the bundles (never in a per-draw CPU loop). | Checked at device creation. |
| Materials | Storage buffer of material rows (texture layers, uv scale, roughness, metal, sheen, clearcoat, emissive). Textures in `texture_2d_array`s by size class and role, block-compressed (`texture-compression-bc`, else ASTC, else ETC2). Colour maps stay non-sRGB formats decoded with `pow 2.2` (the look was tuned so; sRGB formats were 3 to 10 % brighter). Each array is created at its final layer count per size class (≤ 256 layers). Block format and container: OD-10. | 16 sampled textures a stage is the default limit: arrays keep the ground far under it. |
| Residents | Pose rows (130 `vec4f` each) in a storage buffer, only changed row bands uploaded; pass 2 skins into the arena per (resident, LOD mesh); each part stays one instanced draw for everyone wearing it; the vertex shader reads the skinned vertex. R-06 measures the arena against skinning in the vertex stage at 60 and 300 drawn residents and keeps the faster. | - |
| Impostors | Baked offline by a native wgpu tool with the same WGSL (day, night, normal, surface; 8 sides × 2 heights) and shipped as KTX2 (OD-8). The cull chooses card or tree per instance, with a dither crossfade band (the fade factor rides in the visible-list entry) so the switch does not pop. Fallback: bake at run time with compute for compose and bleed, no readback. | wgpu runs natively. |
| Streaming | Chunk plans come from a job worker; uploads go through a per-frame byte budget into reserved regions; a group shows by one flag flip (the old group stays until the new one is whole). CPU plan data kept within 24 MB, least recently used first. | - |
| Shadow caching | A still instance that is written while its old or its new sphere touches the sun square (+ 8 m) bumps `still_version` on the CPU at write time: no walk over draws. Movers set `movers_dirty`. Same rule per lamp layer and per mirror. | - |
| Pipelines | A table generated from the pass × surface × blend/depth/cull state × sample-count matrix; R-03 prints its count in `cargo test`. Estimate 120 to 180, near today's 160 (mirror winding, separate sun and lamp depth bias, each sample count, about 12 resident surfaces × 5 passes). Created async (the wgpu patch): the first view's set first, the rest behind the loading cover; zero made in a drawn frame (`ShaderWatch` counter stays). `override` constants only for values fixed for a session (the preset): each value is a compile. Every live toggle is a uniform. A preset change builds the new set while the old one draws. Keyed by state and layout shape only, never by buffer offsets. Line-list debug pipelines under the `dev` feature. | `createRenderPipelineAsync` through the patch (OD-3). |
| Counters | CPU: batches issued per pass and view, glue calls a frame (target ≤ 300 on Medium orbit), `write_buffer` calls, bundle re-records. GPU: instance and triangle sums written by the cull, read back a few frames late (probe installed only while a bench asks). Timings as under 2.1. | `timestamp-query` is an optional feature. |
| Per-frame objects | Views and bind groups of every persistent target are made at load or resize; only the canvas view is made per frame. | Each descriptor built is several glue calls and JS objects. |
| Occlusion | None at first. Two-phase HZB against the last frame's depth is the next lever after the batch work (Medium wide is 10.5 M triangles): F-8. | - |

---

## 3. Shading

One WGSL source tree in `client-render/src/wgsl/`, assembled at build time by a small include and `#if` step in `build.rs`
and validated twice: by naga in `cargo test`, and by Chrome in R-03's headless step that creates every pipeline and
fails on any compilation message. naga is not the browser's compiler: on the web WGSL goes straight to Tint, whose
uniformity analysis rejects `textureSample`, `fwidth` or `dpdx` under a branch on a varying (a per-vertex material slot
or flag). Rule: under such a branch use `textureSampleLevel` or `textureSampleGrad` with derivatives taken before it, or
sample unconditionally. Structural differences are pipeline variants; live switches are uniforms; `override` constants
only for per-session values. Tuned constants (`WATER`, `LAWN`, `CONTACT_DIRECT`...) sit in a "look constants" uniform block, so
`?tune=` does not recompile. The reference for every row is a picture from the PlayCanvas build (`?diag=linear`,
`albedo`, `normals`, `?lightmix=`), compared by `tools/bench/render.mjs --shots --compare`.

| Feature today | WGSL approach | Kind | Cost (today → expected) |
|---|---|---|---|
| Standard lit core (GGX and Blinn as PlayCanvas picks them, Lambert without 1/π, SH ambient, env atlas reflections, AO, `SUN_UNITS` 1/π, `SPECULAR_UNITS` 2.8, `ENV_UNITS` 1.05) | Our own lit core that reproduces the intermediate terms (`diffuse`, `specular`, `reflection`, `ao`) the look hooks into. Env pre-filtered offline (`cargo envconv`), Babylon-calibrated SH kept. | core | same ALU; no chunk patching |
| Soft look / Classic | The soft ramp after the lit core (ramp 0..1.3, shade colours, rim 0.35, saturation 1.15, metals in base colour). Soft/Classic is a uniform branch: the live switch costs no compile. | uniform | ~40 flops a fragment, as today |
| Light split, hemi fill | In the core: ambient kept apart from direct; `mix(ground, sky, n·hemi)`. | core | - |
| Room lights (a lamp lights only its room; reveals take the room's light) | Room mask as an `r16uint` texture; the lamp's room id rides in its light record (no fetch per lamp); one fetch per fragment, up to 2 more at wall edges. Meshes with the no-lamps flag skip the cluster loop. | core, flag | cheaper: 1 fetch instead of 1 + lamps |
| Per-room bounce and sky share | Storage array by room id (256). | core | 1 read |
| Lamp falloff and cones | 1/d² with the range window; spherical-Gaussian cone; glTF cone; all-round below −0.5. | core | same |
| Lamps by room (today clustered) | The per-room light list of pass 4, ≤ 32 lamps; Low uses the same path with a cap of 4 lamps a room. | core | today 4.3 ms at night (WebGPU, CPU clustering + texture upload) → no pass and no per-frame CPU |
| Sun shadow (PCF 3×3, normal offset 0.75 texel, edge fade over the last 15 % of r²) | Comparison sampler on the depth texture; edge fade in the core. | core | same |
| Lamp shadows (spot tiles, 156° cone, 5° fade, strength 0.8) | Array layer in the light record (`texture_depth_2d_array`); PCF 3×3. | core | +0.26 ms for 2, +0.72 ms for 4 today |
| Cloud shadows | One read of a 256² noise map in the sun term; strength in the frame block; Low: strength 0 (no variant). | uniform | within noise |
| Contact shading | AO texture read in lighting: full on fill and ambient, × 0.35 on direct, un-applied on specular. | uniform | pre-pass + half-size pass, as today |
| Underground and windowless rooms | Rectangle test + one mask fetch; greys and scales sun, fill, ambient. Skipped on ground meshes. | flag | ≤ 1 fetch |
| Cutaway (walls drop by camera side) and wall hole | `u32` bit masks in the wall-cut stream; cut vertices collapse to a point; hole by `discard` only in the preview variant. | variant (house) | zero CPU; discard kept off the main opaque pipeline |
| Dig (land over a basement) | Per-instance flag + rectangle; `discard` in a ground variant used only while a basement is in view. | variant | early-Z kept otherwise |
| Env BRDF: full Schlick for lights, Lagarde for sky, room picture indoors | Written directly (no divide); `textureSampleLevel` so the sky read is skipped indoors. | core | one read less indoors |
| Normal-map strength `normalize(n * (b, b, 1))` | Same. | core | - |
| Instance normal fix (non-uniform scale) | Same formula from the instance row. | core | - |
| UV: planar xz, atlas tile | Flags in the material or instance row. | flag | - |
| Instance colour, tint-white (car paint), glow tint | Fields of the instance row; float colours (no clamp workarounds). | flag | - |
| Patterns (stripes, whitewash) | Material flags; anti-alias by fade (`fwidth`). | flag | - |
| Plain finish (roughness and metal in vertex alpha: one draw for all untextured finishes) | Kept as it is. With material slots per vertex, textured finishes of one model also join one draw. | core | fewer batches |
| Finish layers (sheen, clearcoat) | Second lobe behind a material flag; Low: off by uniform. | flag | within noise |
| Cut-outs (leaf cards) | Mip-compensated alpha, sharpened one-pixel edge, alpha-to-coverage with MSAA, alpha test without; a depth-only variant with the test for shadows. Never blended. | variant | same |
| Fog, land veil, sky colour behind, veil sink | Exp² by eye distance, `pow 2.2`; the dome colour from a small look-up texture written per lighting step (the dome is drawn from the same texture, so they match); veil block behind a uniform branch; trees scale `(1-veil)²` in the vertex stage. | core, uniform | cheaper than 4 analytic dome evaluations |
| Residents: 9 surfaces (body, cloth, cut shell, hair, wisps, brow, lash, eye, mouth), wrap light and scatter on skin, Kajiya-Kay hair, procedural wisps, laces, bands | Variants of one resident shader over the skinned arena; per-resident data from the pose row. Shadow variants without surface code. | variants (~12) | vertex cost falls: skinning leaves every pass |
| Blankets | Fold and stretch in the vertex stage, in shadows too; quilting texture made in Rust (no canvas). | variant | - |
| Grass blades and the lawn ground | Blades built in the vertex stage from (t, side, number) and the same hash; patches chosen by compute, so blades past the share are never emitted; ground tone, gusts, lawn map, pad mask in the ground variant. | variants (2) + compute | fewer vertex invocations; today 448 blades a patch near the eye |
| Water | Two-phase flow map, ripple texture made in Rust, foam taps, held-down glint; 11 reads a pixel as today. | variant | same |
| Town-view buildings (procedural windows, dither fade) | Kept: 5 unit meshes, per-instance wall, roof, info. | variant | 5 batches for the world |
| Town ground map and farmland map | Blend by a uniform (no define switch at run time). Maps drawn on the GPU by the interface's path renderer (R-13), not Canvas2D. | uniform | no runtime variant switch |
| Ghost, arrow, build effects, films, grid, handles, marker, highlights, ghosts, use overlay, land cursor | Small unlit shaders; analytic rings, sparkles and gradients (no canvas textures). | variants (~8) | trivial |
| Image processing, night grade, FXAA, bloom, SSAO | Section 2.1 passes 10, 12, 13; ordering and `pow 2.2` gamma as today. | post | MSAA is 3.0 of 10.6 ms today; unchanged |
| Diag views (`albedo`, `normals`, `linear`), impostor bake outputs | An output-mode uniform; a bake variant used by the offline tool. | uniform | - |

Pipeline count: printed by R-03 (estimate 120 to 180; today about 160 are warmed). GLSL, the chunk system, `tools/render/chunks.json`,
`check-chunks` and every WebGL2 workaround go.

### 3.1 Preset knobs (`quality.ts`): Low / Medium / High

| Knob | Values | Applied by | Status |
|---|---|---|---|
| `shadowMapSize` | 1024 / 2048 / 4096 | pass 5 (R-08) | kept |
| `shadowRate`, `?shadowrate=` | 15 / 30 / 30 Hz | budgeter (R-01, R-08) | kept |
| `msaaSamples`, `?msaa=1\|4` | 1 / 4 / 4 | R-10 | kept; `webglMsaaSamples` and `?msaa=2` dropped (WebGL2) |
| `anisotropy` | 4 / 8 / 8 | samplers (R-04) | kept |
| `clusteredLamps` | off / on / on | - | dropped: one room-list path, Low capped at 4 lamps a room (OD-12) |
| `lampShadows`, `lampShadowRate`, `?lampshadows=` | 0 / 2 / 4 at 15 / 15 / 30 Hz | R-09 | kept |
| `mirrors`, `mirrorScale`, `mirrorRate` | 1 / 1 / 2; 0.4 / 0.5 / 0.75; 10 / 10 / 0 | R-12 | kept |
| `lightingStep` | 10 / 0.5 / 0.5 game min | pass 1 (R-07) | kept |
| `lawnDensity`; `grass` radius, density, `nearest` | 0.5 / 1 / 1; 45 / 60 / 90 m; 0.5 / 1 / 1; 1 / 0 / 0 | R-14 | kept |
| `woodsCell` (also in `openWorld`), `?woodscell=` | 100 / 0 / 0 | - | dropped: the per-instance cull replaces merged cells; T-06 checks the woods' cost on Low |
| `landscapeShadows`, `streetShadows`, `characterShadows` | off / on / on | per-view cull masks (R-02, R-08) | kept |
| `mergedObjectShadows` | on / off / off | - | dropped (6.6 §11) |
| `streetLod` | 1 / 0 / 0 | R-17 | kept |
| `holdStillFrames` | on | pass 0 (R-01) | kept |
| `ambientRange` (things' idle clips) | 0 / 40 / 60 m | S-02 | kept |
| `birds` count and range | 6·18 / 24·35 / 40·50 | S-09, R-18 | kept |
| `residentRadius` | 90 / 140 / 200 m | R-06 | kept |
| `openWorld`: `stream`, `farCull`, `woodsFar`, `flowersFar`, `tiles`, `far` | Low 0.7, 450, 400, 120, 150–350, 1800; else 1, 650, 560, 170, 200–460, 2600 | R-13, R-15, R-17, lens | kept |
| `leanTargets`, `contactShading`, `cloudShadows`, `finishLayers` | Low lean and off; else on | R-10, R-16, H-04 | kept |
| `?snapshot=0` | - | - | dropped with the path without `SharedArrayBuffer` (OD-5) |
| `cameraSensitivity` (a setting) | - | S-10 | kept |

### 3.2 `?diag=` switches (29, meanings as `debug/benchFlags.ts`)

| Switches | Package | Status |
|---|---|---|
| `noshadows`, `wholeshadows` | R-08 | kept (`wholeshadows` = no still/mover cache) |
| `noaa`, `noao`, `nobloom`, `nonight`, `linear` | R-10 | kept |
| `albedo`, `normals` | H-01 | kept (an output-mode uniform) |
| `nolamps`; `nomirrors`; `nolayers`; `noclouds`, `noflow` | R-07; R-12; H-04; R-16 | kept |
| `noglass` | U-02 | kept: glass panels drawn without their blur (today it turns `backdrop-filter` off) |
| `nonature`, `nowoods`, `nofarwoods`, `noflowers`, `noimpostors`; `nograss` | R-15; R-14 | kept (a cull mask bit each) |
| `notown`, `notownwoods`, `notownground`, `notownbuildings` | R-18, R-13 | kept |
| `nosims`; `freeze`; `shaders` | R-06; R-01; R-03 | kept (`shaders` logs each pipeline made, with its phase) |
| `nowarm` | - | dropped: no lots are warm-drawn any more; accepted and ignored so old command lines run |

---

## 4. The interface

### 4.1 Choice

| Option | For | Against | Verdict |
|---|---|---|---|
| **Own retained interface drawn by the renderer** (taffy for layout, cosmic-text for shaping with our glyph atlas, our quad and path renderer, an ARIA mirror in the shell) | Same device and pass as the scene: glass blur is one blurred copy a frame instead of 43 `backdrop-filter`s; portraits and pictures are textures (no blob URLs); world-anchored tags, pins and bubbles are quads in the same draw; an idle interface costs nothing; interface-only changes do not redraw the scene (pass 14). | The most work: about 25 widgets, text quality at 10 to 13 px, scrolling feel. | **Chosen**, confirmed or dropped at GATE-2. |
| egui | Quick to start; wgpu backend. | Immediate mode lays the visible interface out again on every change; no flex/grid/container queries to carry 22k lines of layouts; no variable font weights (550/650/750 are used); weak accessibility on the web. | Rejected. |
| DOM driven from Rust (Leptos-style) | Layout, text, IME, accessibility, scrolling and today's Playwright selectors for free; least work. | Needs the client on the main thread or a second state copy; the compositor blurs the WebGPU canvas under glass every frame; per-frame DOM writes for tags; not drawn by the renderer. | The fallback if GATE-2 fails (OD-2). |
| glyphon, AccessKit adapters | - | glyphon ties us to its wgpu version; AccessKit has no web adapter. | Not used. cosmic-text directly; AccessKit's tree shape may be copied for the mirror. |

### 4.2 How the hard parts are met

| Need | Answer |
|---|---|
| Text input, IME, clipboard, mobile keyboards (20 fields + chat) | One real `<input>`/`<textarea>` in the shell, placed and styled over the focused field (same Inter font, loaded by CSS too). While focused it *is* the field: caret, selection, composition window, paste and the right-click menu are the browser's. On blur the Rust interface draws the text. Its rectangle is sent on every change, so it follows a scrolling or animating field. |
| Accessibility and Playwright (`getByRole`, about 40 selectors) | The shell keeps an invisible mirror: one transparent element per widget with role, name, state, value, classes and data attributes (`.speeds button`, `input.code`, `[data-home]`), placed over the widget. A pointer event on a mirror element is forwarded by its coordinates like any other; a keyboard or assistive `click` is forwarded as "activate node". Live regions map to `aria-live`. Updated at most 10 Hz. Text fields, ranges (17), checkboxes, search and number fields and selects (about 12) are real `<input>`/`<select>` elements in the mirror, because the tools `fill` them, read `.value` and move ranges with arrow keys: `value` is kept live from the client, and `input`/`change`/`keydown` go back to it. |
| Selects, colour picker, file picker | Select and tooltip are ours. Colour and file pickers are the browser's, opened by the shell. |
| Reactivity | Each panel is a function of state; state lists carry generation numbers (the sim's HUD update is change-only at 10 Hz). A panel is rebuilt only when a generation it read changed; nodes are kept by key (animations, exit transitions, mirror ids); layout only for dirty subtrees; paint lists cached per panel. |
| Layout | taffy flex and grid; container-width breakpoints (780 px top bar, 9 files) as style functions of the parent's width; a global scale (0.5 to 2) in the root transform. |
| Text | Inter Variable with the weight and optical-size axes; tabular numerals; half-pixel sizes; a subpixel-positioned glyph atlas; shaping and measurement cached by (text, style). cosmic-text without system fonts or font scanning, one embedded face (1.6). Latin-1 is rasterised at load for the theme's fixed sizes and weights; after that at most about 32 new glyphs a frame, so a panel's first show does not spike p99. |
| Drawing | Rounded rectangles with borders, layered shadows, linear and radial gradients (analytic in the shader), tinted icons from an atlas rasterised at build time (resvg in `cargo site`), textures, tessellated paths with even-odd fill and dashes (town map, land ghost, look drawings, menu backdrop). |
| Animation | Transitions on opacity and transform with the theme's curve (140/320/420 ms), keyframe loops, exit transitions, staggers; all off with reduced motion (the shell reports it); loops capped at 60 Hz. |
| Scrolling | Wheel and trackpad deltas with momentum as given by the browser's events; scroll-into-view; rows built only when within 160 px of view (catalog, job board). |
| Crash screen | Plain DOM in the shell, so "drawing broke" and "GPU lost" can be shown and the game saved: the shell made the sim worker and keeps a port to it, so "Save and reload" works after the client worker died (`panic = "abort"`). A panic is reported through the panic hook before the abort. Kinds: client panic, GPU lost, frames failing (today's `interface` kind cannot be told apart inside one wasm and goes). |

### 4.3 The 80 components

| Group (today) | Components | Becomes | Package |
|---|---|---|---|
| Kit | Modal, MenuItem, Busy, Segmented, Toggle, Icon, popup, menuKeys, contextMenu, SetupConfirm, RenameField | `client-ui::kit` (about 25 widgets, section 8 U-02) | U-01, U-02 |
| Shell screens | MainMenu, MenuBackdrop, LoadingScreen, PauseMenu, LoadGame, SettingsPanel, SettingRow, Credits, CrashScreen (shell DOM), GameView, StreamIndicator, PerfOverlay, Toasts | `client-ui::screens::shell` | U-06 |
| New game | SetupShell, TownStage, CreateLand, CreateLayout, CreateTown, ChooseHousehold, CreateHousehold, Creation, ChooseHome, SimStage, SimPreview | `client-ui::screens::setup` | U-07 |
| Town editor and land | TownEditor, SelectCard, StreetCard, LotCard, VillageCard, ZoneCard, LandPalette, LandTools | `client-ui::screens::editor` | U-07 |
| HUD, Live | Hud, TopBar, HouseholdStrip, SimPanel, CareerTab, SkillsTab, PhoneTab, TodayTimeline, PieMenu, SocialMenu, WalkView, EventFeed, Journal, PlacePill, TownPanel, JobBoard, MoneyFloats | `client-ui::screens::live` | U-03 |
| Town view | TownTags, TownSide, ChosenPin | `client-ui::screens::town` (tags and pins as overlay quads) | U-03 |
| Build mode | BuildDock, BuildTabs, FurnishPanel, ItemCard, Thumb, ItemHoverCard, ItemDetail, Turntable, CustomiseColours, ColorSwatches, BuildTools, LookPicker, Blueprints, BuyFx, FirstTip, HomePanel, BuildPanel | `client-ui::screens::build` | U-04 |
| Planner | Planner, WeekGrid, GoalsPanel | `client-ui::screens::planner` | U-05 |
| World overlays (DOM today) | Speech and thought bubbles, subtitles, room tags, menu lot pins | Overlay quads laid out with `tag_layout` against the panels' own rectangles | G-12 |
| Stores | `app.svelte.ts`, `state.svelte.ts`, `services.ts`, choice stores, `townHud`, `townMap`, `moneyFloats` | Plain structs with generation numbers; `GameControls` as a trait | G-10 |

---

## 5. Game layer, audio, saves, models

| Area | Decision | Notes |
|---|---|---|
| Pure game code (about 30.6k lines) | Ported 1:1 with its tests: wave 0 for the leaves, wave 1 (G-02 to G-09) for the generator's core. Bit-exact: `pmath`, JS rounding, stable sorts, insertion order. | The world pins (`classicWorlds.slow`) must hash the same: a JS-compatible JSON writer in `client-base::js` (G-01). Re-pinning only by OD-6. |
| Mirrors of sim rules (`surfaces`, `garage`, `porch`, parking constants, `townPreview`, `mergeContent`, `protocol.ts`, `roadKinds`, `relationship`) | Ported as they are first (their tests carry over), then replaced by calls into sim-core and deleted (G-01). | A net deletion. |
| Identity caches (about 20 `WeakMap`s) | Left out in wave 0; brought back as generation ids on drafts and road sets (G-09), measured: `canPlaceVillage` < 5 ms a pointer move, a city's settle 0.5 s. | Silently slow is the risk, not wrong. |
| `session.ts` (one 1,900-line closure) | Redesigned: events → state → render. `client-game::session::{controls, world, picking, keys, autosave, frame, hooks}`. Frame order of interface.md §4 kept. | No unit tests exist: the `__osw`/`__bench` checks are its tests. |
| `buildmode.ts` | Logic ported; store writes and preview calls become a `BuildPreview` value the renderer reads. | The sim stays the authority. |
| Town jobs | Job workers running the client module; newest edit wins; cancel flag between passes; houses kept warm while the editor is open. | Today's page fallback goes (workers are required anyway). Content as one binary blob, one worker kept warm (1.1). |
| Audio output | **AudioWorklet with a Rust mixer** (`audio-engine`: no wasm-bindgen, fixed memory, `latencyHint: "interactive"`): per voice resample, gain, biquad (the `sound` crate's exact Web Audio maths), equal-power pan, sends; per bus three partitioned FFT convolvers, distance filter, duck (80 ms down, 500 ms up), limiter, master. | GATE-4, taken with the real impulse-response lengths (estimate 0.1 to 0.3 ms a quantum with simd128; non-uniform partitions are the lever). Chrome's compressor is not matched bit for bit; the mix tests measure at catalog level. |
| Audio lifecycle | Unlock on the first gesture, or at once when already activated; suspend when hidden, after voices end their clips; "Mute in background" as a 150 ms fade on blur; resume after Safari's `interrupted`; nothing queued while not running. | AU-03; the shell's part in A-02. |
| Audio decisions | `audio/world.ts`, `footsteps`, `outside`, `sfx` ported onto mixer commands; seeded generator for offsets and drift; heel strikes timed on the worklet's frame clock. | - |
| Sound synthesis | `crates/sound` linked directly, run in a job worker, cached per (kind, rate). | `sound-wasm` goes. |
| Saves | IndexedDB through web-sys in `client-web` (own glue, no new crate): database `open-sims-wasm` version 2, stores `saves` and `meta`, key path `id`, resolve only on `complete`, the blocked and version-change handling as today. Rules from wave 0 (`saves_rules`). | Both clients read the same saves while they live side by side. |
| Settings, blueprints, other keys | Same keys byte for byte (`open-sims-wasm.settings`, `littlelives.*`, `idyll.townTags`, first tips, device-test results). `localStorage` is main-thread only: the shell posts a snapshot at start and each `storage` event, and performs the client's writes. | Both clients write them until the switch: unknown fields are kept on write (the TS client's `renderer: 'webgl'` is ignored and kept). |
| Speech and language model | Our own fixed-architecture runtime on wgpu with hand-written WGSL kernels (4-bit and 8-bit block GEMV/GEMM, RMSNorm, attention with a KV cache, short causal convolutions, depthwise 1-D convolutions, LayerNorm, GELU, on-GPU sampling), `subgroups` reductions where granted; weights converted by `crates/tools` into a flat aligned file; CPU kernels with simd128 (OD-19). **Tokens are chained on the GPU**: the sampler writes the chosen id where the next step's embedding gather reads it and bumps a position counter; 8 decode steps go in one submit and 8 ids come back at once; stop rules run after the readback (at most 7 tokens wasted of ≤ 32). Every bind group is built at load: a token is `setPipeline` + `setBindGroup` + `dispatchWorkgroups` in one compute pass. | Removes the 28.7 MB ORT wasm and about 3,000 plumbing nodes. Today a token costs about 1.9 ms of readback, 1.45 ms of it waiting: most of 160 to 205 tokens/s is the round trip, not the maths. Steered by GATE-3. |
| Tokenizer | Our own byte-level BPE in the wasm, reading a binary rank table written by `crates/tools` (parsing the 3.3 MB `tokenizer.json`, 63,683 merges, at run time costs time and memory). The `tokenizers` crate is a native dev-dependency: the oracle in `cargo test` on the prompt corpus. ML-03 also builds `tokenizers` for wasm once and records its size (OD-20). | Replaces `@huggingface/tokenizers`. |
| Rejected runtimes | burn (its ONNX import lacks `MatMulNBits`, `GroupQueryAttention`, `GatherBlockQuantized`; custom kernels needed anyway), candle (no WebGPU), wonnx (unmaintained). | - |
| Model files, schedule, device tests | Cache API and fetch with progress through web-sys. Weights stream: fetch → `DecompressionStream` → 8 MB chunks in one reused buffer → incremental SHA-256 (sha2 0.10, already in the lock) → `write_buffer` per chunk, so the 228 MB model never sits in wasm memory. One GPU job at a time; holds while a scene builds; the frame-time watch that steps voices down, budgeted in dispatch counts calibrated in the bench (players' timestamps are 100 µs coarse). | `MODEL_ID` changes: stored benches and clip-cache keys reset. |
| Mesh and texture decoders | Meshes: a pure-Rust meshopt decoder (`meshopt-pure` 1.3.0 is in the local registry; licence under OD-11), run in a job worker. Textures: OD-10, decided before R-04 writes the loader. The Rust client never loads `basis.wasm` or the npm `meshoptimizer`. | Both are JS libraries today. |
| Session and HUD cost rules | Kept, each with a count in `__gameStats`: the cutaway's 20 to 60 ms rebuild only when seen; the full-town stream deferred to the reveal; catalog pictures wait for a quiet stream and are prefetched in idle moments of New game; the HUD restarts from a full update after a hidden tab; template builds yield a frame between templates; `setHeldObject` is a no-op when unchanged; the 250 ms flats poll, the 300 ms PlacePill poll, 2 Hz town dots, the camera marker only past 0.25 m; town tags skip layout when nothing changed and measure text only on change; the quiet HUD. | G-10, U-03, R-19. |

**GATE-3 (models), measured on the same machine and tools (`tools/llm/bench.mjs`, `tools/voice/bench.mjs`, device test)
against Rust bench pages with today's hook names and JSON shapes (`__llmPerf`, `__voicePerf`; ML-01 owns them):**

| Measure | Today (onnxruntime-web, WebGPU, M3 Pro) | Target |
|---|---|---|
| Language model decode | 160 to 205 tokens/s | ≥ 205 tokens/s (today's warm number; chaining removes the round trip) |
| A written line (device test) | within 3.5 s | within 3.5 s |
| Speech | 25 to 27× real time | ≥ 20× real time |
| Voice GPU memory loaded | 131 MB | ≤ 131 MB |
| Frames while speaking | the director's 50 ms rule holds | no worse, both clients at 120 Hz (Chrome gives no priority between devices) |

GATE-3 steers the kernel work; it never keeps a JS library. Short of a target: ML-01b, in this order: token chaining,
`subgroups` reductions, fused dequantise + GEMV, `dot4I8Packed`, f16; then measured again. onnxruntime-web lives only
inside the TS client and goes with it (X-02). Still short when everything else is at parity: OD-4.

---

## 6. Coverage: every inventory entry → new home → package

"§" is the section in the named inventory file. Home is a crate (short: base, worldgen, scene, media, logic, render, ui,
game, audio, ml, web, app, shell). Package ids are in section 8. **Dropped** rows say why; **OD** rows wait on the owner.

### 6.1 `platform.md`

| § | Entry | New home | Package | Note |
|---|---|---|---|---|
| 1 | Sim worker loop (60 steps/s, super-speed fill, backlog cap, publish rates, fixed-step playback, failure model) | `sim-worker` | A-03 | 1:1 port of `sim.worker.ts`; the `MessageChannel` self-post stays. |
| 2 | Snapshot format and triple buffer | base `snapshot_layout` (W0-010), web (the buffer) | W0, A-03 | Layout unchanged; reader copies used rows only. |
| 2 | Fallback without SAB (posted snapshots) | - | - | Dropped (OD-5): isolation is required. |
| 3 | SimBridge: delivery order, frame clock, interpolation one step behind, `mergeWorld`, requests by id, watchdogs | game `bridge` | A-03 | Runs in the client worker, where frames are drawn. |
| 4 | sim-wasm API (JSON strings, mesh takes) | `sim-worker` | A-03, A-07 | JSON first, binary when measured. |
| 5 | Workspace, profiles, toolchain, wasm-bindgen pin | `Cargo.toml` | A-01 | `client-dev` profile added; pin kept. |
| 6 | wasm package cache | `tools/wasm-cache.sh` | A-01 | New entries. |
| 7 | Vite build (assets, release wasm, early sky file, manifests, hashes, bundle, SW stamp, bench build, licences) | `tools` `cargo site` | T-02 | Vite stays until the switch (it builds the TS client). |
| 8 | Service worker and hosting | today's script until the switch, then `client-sw` `sw_main` | A-01, A-08 | rs files in `dist/assets/` and `built` (1.3). |
| 9 | Asset outputs: models (meshopt, quantised), textures (KTX2 ETC1S), characters, sky file, manifest, lot meshes, land data | render loaders | R-04, T-04 | Sky file re-targeted (pre-filtered, game space); textures: OD-10; meshopt decoded in Rust. |
| 10 | Graphics presets and URL overrides | base `quality`, `settings` (W0-020, W0-022) | W0, R-01 | Knob by knob in 3.1. `renderer` dropped (WebGL2). |
| 11 | Device creation; several devices a page | render | R-01, R-20 | One device for game and previews; "WebGPU required" screen in the shell. |
| 11 | WebGL2 fallback | - | - | Dropped (owner: WebGPU only). |
| 12 | Voice and model on the GPU, contention control | ml, media | ML-01 to ML-05 | Own device in the ML worker; slot and holds kept. |
| 13 | CI and local checks | workflows, `tools/ci-*.sh` | T-05 | `check-chunks` dropped with PlayCanvas; Pages size, `wasm-opt` rules and the path map in T-05; a GPU smoke job is OD-15. |
| 14 | WebGL2-only branches | - | - | Dropped. |
| 15 | Hard list (12 points) | - | A-01 to A-03, R-04, R-20, T-04, T-05, ML-01 | Each answered: second reader (not needed), shared memory (not used), sync queries (same thread), JSON twice (once), decoders (R-04), sky file (T-04), pin (A-01), canvases (R-20), GPU co-tenancy (ML worker), isolation (OD-5), CI GPU (OD-15), LTO (profile). |

### 6.2 `game.md`

| § | Entry | New home | Package | Note |
|---|---|---|---|---|
| 0 | Bit-exact determinism, pins, identity caches, data shapes, threading | base `js`, `pmath`; worldgen | W0, G-01, G-09 | - |
| 1.1 | `pmath`, `noise`, `landMasks`, `footprints` | base, worldgen | W0-001, 002, 031, 036 | - |
| 1.1 | `centre` | worldgen | G-02 | Needs `Ground`. |
| 1.2 | `roads` | worldgen `roads_*` | W0-026 to 029 | Four slices; a `roads` facade in W0-M. |
| 1.2 | `oneway`, `landPieces` | worldgen | W0-037, 038, 039 | - |
| 1.2 | `countryRouter`, `motorway`, `bridges`, `landBridges` | worldgen | G-04 | The A* heap's tie order must match. |
| 1.2 | `parking` | worldgen | G-02 | Constants shared with sim-core in G-01. |
| 1.3 | `world`, `places`, `placeLots` | worldgen | G-02 | - |
| 1.3 | `worldOptions`, `worldCode` | worldgen | W0-048, 049 | - |
| 1.3 | `macro` | worldgen | G-07 | Largest port; pins reproduced. |
| 1.3 | `town`, `dense`, `price` | worldgen | G-06 | Types in W0-035. |
| 1.3 | `housegen`, `flats`, `gardenFences`, `townRides` | worldgen | G-05 | Types in W0-034. |
| 1.3 | `floorings`, `pathLooks`, `surfaces`, `uses` | worldgen | W0-047, 046, 041 | - |
| 1.3 | `proposal`, `build`, `townPreview`, `townCheck` | worldgen | G-08 | `townPreview` becomes sim-core's view in G-01. |
| 1.4 | `land`, `landBrush` | worldgen | W0-032, 033 | - |
| 1.4 | `landEdit`, `landFollow` | worldgen | G-03 | With `builtSurface`. |
| 1.5 | `edit/history`, `edit/edited` | worldgen | W0-042 | - |
| 1.5 | `edit/ground`, `streets`, `lots`, `buildup`, `uses`, `villages`, `checked` | worldgen | G-08 | - |
| 1.5 | Editor drivers `ui/townedit/*.ts`, `ui/newGame.ts` | game `editor` | G-13 | - |
| 1.6 | `household` (types), `wealth` | base, worldgen | W0-012, 043 | - |
| 1.6 | `household` (code), `people`, `staff`, `price` | worldgen | G-06 | - |
| 1.6 | `openLots` | logic | W0-109 | - |
| 1.7 | `garage`, `porch`, `flatBuild` | worldgen, logic | W0-045, 044, 110 | Replaced by sim-core calls in G-01. |
| 1.8 | `speed`, `uiUpdates`, `tagLayout`, `streamPlan` | logic | W0-104, 105, 106, 111 | - |
| 1.8 | `director` | game | G-12 | No tests today: golden tests first. |
| 1.8 | Pure helpers inside impure files (`routeKey`, `menuKey`, `moveDir`, `inFront`) | logic | W0-107, 108 | The rest (`scoreColor`, `addedObjects`..., `runTownJob`) with their files. |
| 2 | `host.ts` | game `host` | G-14 | No lazy chunk: one module. |
| 2 | `session.ts` (controls, world updates, story, picking, keys, autosave, frame loop, hooks) | game `session` | G-10, D-02 | - |
| 2 | `buildmode.ts` | game `build` | G-11 | - |
| 2 | `menuScene.ts`, `menuStill.ts` | game `menu`, web | G-14, A-06 | Labels become overlay quads. |
| 2 | `walk.ts`, `input.ts`, `bubbles.ts`, `roomOverlay.ts`, `landMode.ts` | game | G-12 | - |
| 2 | `gameData.ts` | app | A-05 | - |
| 2 | `townJobs.ts`, `town.worker.ts` | game `jobs`, app `job_main` | A-04, G-09 | - |
| 3 | Hard list (7 points) | - | G-01, G-07, G-09, G-10, A-04, web | - |

### 6.3 `app.md`

| § | Entry | New home | Package | Note |
|---|---|---|---|---|
| 1 | Saves: rules; IndexedDB; export and import; persist request | base `saves_rules` (W0-023), web | W0, A-06 | Names and versions unchanged. |
| 2 | Blueprints | web, game | A-06 | Counts from sim-core's type. |
| 3 | Other storage keys | web | A-06 | Same keys. |
| 4 | Settings | base `settings` (W0-022), web | W0, A-06 | - |
| 5 | Content: shapes, index, rules | base (W0-013 to 015) | W0 | - |
| 5 | `mergeContent` | sim-core `pack::merge_named` | G-01 | Mirror deleted; deep merge of `voice`/`talk` kept (`merge_deep`). |
| 6 | `assets/build`, `registry`, `types` | base (W0-016 to 018) | W0 | - |
| 6 | `assets/bundle`, `stream`, `streamState`, gunzip | web, app | A-05 | `DecompressionStream` through web-sys. |
| 7 | `protocol.ts` | base `protocol_*`, `storeys` (W0-003 to 008) | W0, G-01 | Later merged with sim-core's own types. |
| 7 | `roadKinds.ts`, `snapshot.ts` | base | W0-009, 010 | - |
| 7 | `bridge.ts`, `sim.worker.ts` | game, `sim-worker` | A-03 | - |
| 7 | `lazyWorker.ts` | web `workers` | A-04 | Page fallback dropped. |
| 7 | `async.ts`, `sameContent.ts` | - | - | Dropped: `futures` and `PartialEq` do it. |
| 7 | The 7 workers | section 1.1 | A-02 to A-04, AU, ML | - |
| 8 | Boot order, progress steps, "new version" banner | app, shell | A-01, U-06 | New-version check against `bundle.json`'s build id. |
| 9 | Engine-free render code and its browser bits (`pacing`, `resolution`, `orbit`, `modelFiles`, `renderData`, `characters/data`, `farmland` painter, `idle`, `frameClock`, `modelRefresh`, `templateCache`) | scene, render, web | W0, S-02, S-07, S-12, R-13 | `gpu.ts` dropped (WebGL2). Clip and model hot reload: OD-18. `requestIdleCallback` becomes a frame-slack timer (S-12). |
| 9 | `look.ts`, `quality.ts`, `tune.ts`, fixtures, `types.ts` | scene, base, worldgen | W0-057, 056, 020, 019, 030 | `landFixture.ts` with S-07. |
| 10 | Debug pages | app feature `dev` | D-03 | `pcload`, `pcmaterials` dropped (PlayCanvas checks); a loader check and a material check page replace them. Each page's flags and overlays: D-03. |
| 10 | Game-page debug modules (bench, flags, time, big town, tile world, road fixture, scene recipe, hooks, perf, threads, devlog, report, log, capture, gameplay stats, places, sims, clip bench) | app features `bench`, `dev`; logic `bench_flags` (W0-119) | D-01, D-02 | - |
| 10 | `memtrace` | render and web allocator counters | D-02 | Typed-array wrapping has no meaning in wasm: replaced by buffer and allocation counters; `gameplay.mjs` reads the new ones (T-01). |
| 10 | `window.__*` contract (about 45 hooks; `__osw` alone has 25 methods) | shell + app | D-01, D-02 | Same names and JSON shapes, each returning a Promise. Name, arguments, return shape, consumer and package of every hook: `render-plan/hooks.md` (D-01 writes it first). `__scene`, `__app` dropped (engine objects); `__samplers` dropped (WebGL2; `land.mjs` edited in T-01). |
| 10 | Dev server endpoints `/__debug/*` | `cargo serve` | T-02 | Vite's stay until the switch. |
| 11 | Tests: 205 files | each crate's tests | W0, S, G, R | File by file (port, rewrite or drop with the reason, and the package): `render-plan/tests.md`, written by T-00. Of the 26 PlayCanvas-bound tests, 19 are engine tests rewritten against the renderer's CPU rules (S-11 and the R package named in 8.3) and 7 only import a helper (ported). `snapshotLayout.ts` dropped (the client reads sim-core's constants); `llmCpuGraph` dropped with ORT. |
| 11 | TS tools that import client code; `tools/pins/pins.json` | `tools` bins | T-03, T-05 | Pins re-taken on the Rust files. |
| 12 | Vite pieces | `cargo site`, `cargo serve` | T-02 | - |
| 13, 14 | Service worker; `web/public` | Rust at the switch; the rest unchanged | A-08 | `decoders/basis` removed (OD-10). |
| 15 | Loading and serving a Rust client | section 1.5, 1.6 | A-01 | - |
| 16 | Hard list (7 points) | - | A-06, D-01, A-01, A-04, R-13, W0, G-01 | - |

### 6.4 `interface.md` (the renderer's boundary)

| § | Entry | New home | Package | Note |
|---|---|---|---|---|
| 1 | Threading and ownership today | section 1.1 | A-02 | - |
| 2.1 | Lifecycle and loop (`init`, `run`, `update`, `setActive`, `hold`, `framesRendered`, on-demand frames, `onFailure`, `clear`, `dispose`) | render `Renderer` | R-01 | Same meanings; plain Rust API. |
| 2.2 | World content (`setWorld`, items, lamps, curtains, flats, storey, wall mode, model refresh, parse-ahead, settle waits, cover, load steps, warm-up) | render | R-19, R-21 | Warm-up becomes "pipelines ready". |
| 2.3 | Camera (focus, fly, glide, pose, game shot, follow, walk view, drag buttons, focus lot, watch) | scene cameras, render | W0-063 to 067, S-10 | - |
| 2.4 | Synchronous read-backs | render (CPU side) | R-11, S-10 | Plain calls: same thread. |
| 2.5 | Build and buy previews (14 setters) | render | R-11 | - |
| 2.6 | Menus' town overview | render, game | R-18, G-14 | - |
| 2.7 | Land editing | render, worldgen | R-13 | Stamp fast path kept. |
| 2.8 | Bench and diagnostics | render, app | D-01, R-01 | - |
| 3 | Data contracts | base `render_types` (W0-019) | W0 | `backend` dropped. |
| 4 | Frame loop order (21 steps) | render, game | R-01, G-10 | Kept in order. |
| 5 | `FramePacer`, `frameClock`, fixed-step playback | scene `pacing` (W0-068), render | W0, S-12, R-01 | Bench determinism kept. |
| 6 | `update(frame)` order, `updateSims`, `simInView` | render, scene | R-19, R-06 | Visibility moves into the cull. |
| 7 | Held frames and `pictureChanged` | render | R-01 | Explicit dirty counters. |
| 8 | Camera: orbit, lens, town blend, haze, rigs, walk, flight, roam | scene | W0-025, 064 to 067, S-10 | - |
| 9 | Space and datum | render | R-19 | Mirror removed; datum kept as the contract's offset. |
| 10 | World build pipeline, patch ladder, time slicing | render | R-19 | A job queue with the same budgets (4/8/32/40 ms). |
| 11 | Streaming, roaming, watch rectangle, shadow square follow | scene `focus` (W0-065), render | W0, R-17, R-19 | - |
| 12 | Menus' overview mode, fly-in, release after 1 s | render, game | R-18, G-14 | - |
| 13 | Lighting update policy and colour quirks | scene `environment` (W0-058), render | W0, R-07, H-01 | Resulting values reproduced, not the API. |
| 14 | Pipeline warm-up | render | R-03 | All pipelines made in parallel up front; the "draw hidden things" trick goes. |
| 15 | Device, engine, app, layers, pass order | render | R-01, R-02 | Layers become an explicit draw order. |
| 16 | Resolution, stats, GPU timing, bench info, memory census | render | R-01, D-01 | Field meanings kept; draws are redefined (OD-7). |
| 17 | Screenshots and thumbnails | render | R-20 | - |
| 18 | Settings and quality knobs, URL and diag flags | base, logic `bench_flags`, render | W0, R-01 | Knobs in 3.1, `?diag=` switches in 3.2. |
| 19 | WebGL2-only | - | - | Dropped. |
| 20 | Hard list (10 points) | - | sections 1, 2 | - |
| 21 | Constants | with their modules | - | Verbatim. |

### 6.5 `world.md`

| § | Entry | New home | Package | Note |
|---|---|---|---|---|
| 1 | Landscape orchestrator and layout, edit paths (`relay`, `reground`, `landDone`, `redrawLand`, `regrow`) | scene `nature`, render `ground` | S-07, R-13 | Incremental paths kept. |
| 2 | Ground tiles (3 LODs, skirts, shared indices), ground material | render | R-13, H-05 | Dummy uv stream dropped. |
| 2 | Town ground colour map, farmland map (Canvas2D today) | render (GPU-drawn with the path renderer) | R-13 | No canvas. |
| 3 | Pads and retaining edges | scene `pads`, render | S-05, R-13 | - |
| 4 | Grass | scene `grass`, render | S-07, R-14, H-05 | Compute-culled patches. |
| 5 | Lawn mask, lawn map, flowers, ground shade | scene (W0-078 `lawn`, W0-077 `ground_shade`, W0-076 `zones`), render | W0, S-07, R-15 | Hidden flowers by a bit. |
| 6 | Woods, orchards, hedgerows, rocks | scene, render | S-07, R-15 | Per-instance cull replaces sectors and squares; near/far and shadow rules kept. |
| 7 | Wind and foliage tint | render | H-06 | Same hash. |
| 8 | Tree impostors | tools (bake), render (cards) | T-04, R-15, H-06 | Offline bake: OD-8. |
| 9 | Water | scene `water_flow` (W0-080), `land_bake` (W0-079), render | W0, R-16, H-07 | Flow map uploaded by rectangle. |
| 10 | Sky dome and cloud band | render | R-16, H-07 | Per-pixel sky; the double linearising kept. |
| 11 | Country roads, welcome sign | scene, render | S-05, R-17 | Sign lettering by the interface's text renderer. |
| 12 | The street (planning, drawing, streaming, far LOD, windows at night) | scene `street`, render | S-06, R-17 | Lit windows as a bit per pane set. |
| 13 | Roads, junctions, markings, paving, motorway (engine-free) | worldgen `junctions` (W0-040), scene | W0, S-05 | - |
| 14 | Fences and gates | scene `fences`, render | S-06, R-21 | Gate angle per instance. |
| 15 | Garden light pools | scene, render | S-06, R-21 | Kept as pools. |
| 16 | Traffic lights | scene `signals`, render | S-06, R-18 | Lamp state per instance. |
| 17 | Town view (buildings, movers) | scene, render | S-06, R-18, H-08 | - |
| 18 | Menus' overview, lot highlights | render | R-18 | Float colours. |
| 19, 20 | Step-2 ghosts, use overlay | render | R-18 | - |
| 21 | Render-data worker | job worker | A-04, S-07 | - |
| 22 | Chunks, `Roam` | base `chunks` (W0-024), scene `focus` (W0-065) | W0 | - |
| - | Redraw policy table; WebGL2 branches | render; dropped | R-13 to R-18 | - |

### 6.6 `lighting.md`

| § | Entry | New home | Package | Note |
|---|---|---|---|---|
| 0 | The frame's passes | section 2.1 | R-01, R-10 | - |
| 1 | Time-of-day lighting, `sunTurned` | scene `environment` (W0-058) | W0 | - |
| 2 | Light units | render `units` | H-01 | Calibrated against reference pictures; `?lightmix` kept. |
| 3 | Interior lamps (pool, fades, units, room flux, room mask) | scene (rules), render | S-11, R-07, H-03 | sRGB intensity hack dropped. `?lights=forward` dropped. |
| 4 | Room light | scene `room_light` (W0-059), render | W0, R-07 | - |
| 5 | Daylight uniform | render frame block | H-01 | - |
| 6 | Cloud shadows | render | R-16, H-01 | - |
| 7 | Land haze: veil, curtain, fog, sky map | scene (W0-061, 062), render | W0, R-16, H-07 | - |
| 8 | Sun shadows (placement, filter, edge, casters, redraw policy, still/mover split, invalidation, fit) | render | R-08, S-11 | - |
| 9 | Mirrors | render | R-12, S-11 | - |
| 10 | Lamp shadows | scene `lamp_shadows` (W0-055), render | W0, R-09 | - |
| 11 | Merged object shadows (Low) | - | R-08 | Dropped as a mechanism: indirect instanced shadow draws give the same few draws. Checked on Low in T-06. |
| 12 | Post chain (targets, image processing, night grade, FXAA, bloom, contact shading, diag, thumbnail) | scene `image_processing` (W0-060), render | W0, R-10, H-01 | `MALI` variant dropped. |
| 13 | Sky IBL | tools `envconv`, render | T-04, R-04 | Pre-filtered offline. |
| 14 | Contact shadow blobs | scene `contact_shadow` (W0-074), render | W0, R-21 | - |
| 15 | GPU timing and counters | render | R-01 | Same names. |
| 16 | Lens constants | base `lens` (W0-025) | W0 | Reversed-Z. |

### 6.7 `materials.md`

| § | Entry | New home | Package | Note |
|---|---|---|---|---|
| 0 | Chunk-override system, engine patches, per-frame state | render WGSL tree, frame block | R-03, H-01 | Replaced whole. |
| 1 | Base PBR surface, textures, stand-ins, emissive on change | render `materials` | R-04, H-01 | No sRGB formats. |
| 2, 3 | Instance normal fix; UV generators | render | H-04 | Nine-slice dropped (unused). |
| 4 | Soft look and light split | render | H-01 | - |
| 5 | Room lights, per-room light, falloff, shadow cone | render | H-03, R-07 | - |
| 6, 7 | Cutaway, hole, dig; underground and windowless | render | H-03 | - |
| 8, 9, 10 | Cloud shadows; env BRDF; normal-map strength | render | H-01 | - |
| 11 | Vertex tweaks, patterns, plain finish, finish layers | render | H-04 | - |
| 12 | Cut-outs | render | H-04 | - |
| 13 | Fog, veil, sky colour, veil sink | render | H-07, H-06 | - |
| 14 | Residents' shader | render | H-02 | - |
| 15 | Blankets | render | H-02 | - |
| 16 | Grass and lawn ground, pad mask | render | H-05 | - |
| 17 | Water | render | H-07 | - |
| 18, 19 | Town buildings; ground colour maps | render | H-08 | - |
| 20, 21 | Ghost, arrow; build effects | render | H-08 | - |
| 22 | Post shaders | render | H-01, R-10 | - |
| 23 | Diag views | render | H-01 | - |
| 24 | Look data and tuning | scene `look`, `tune` (W0-057, 056) | W0 | Shader constants in a uniform block. |
| 25 | Pipeline and shader-key hygiene | render | R-03 | - |
| 26, 27 | `samplerCheck`, WebGL2 workarounds | - | - | Dropped. |

### 6.8 `objects.md`

| § | Entry | New home | Package | Note |
|---|---|---|---|---|
| 1 | Asset formats and decoders | render loaders | R-04 | Waits for all buffer views. |
| 2 | Model file cache and loading policy (3 at once, 96 idle, retries, arrival) | scene `model_files`, web | S-02, R-04 | - |
| 3 | Template build (placement, overrides, paint, primitives, merges, resize, moving parts, mirrors, glows, contact shape, stand-ins, far versions, clips) | scene (W0-070 to 074), render | W0, S-02 | - |
| 4 | Instanced drawing | render | R-02 | - |
| 5 | Lot contents | scene `lot_contents`, render | S-02, R-21 | - |
| 6 | Object motion | scene | S-02 | - |
| 7 | Items | scene, render | S-02, R-21 | - |
| 8 | Residents (pose rows, morphs, meshes, surfaces, LOD, shadows, blobs, quilts, ring, props, mirrors, CPU posing) | scene `characters`, render | W0-083 to 086, S-03, S-04, R-06, H-02 | - |
| 9 | Cars and taxis | scene, render | S-08, R-18 | - |
| 10 | Parked bikes and scooters | scene `parked` (W0-075), render | W0, R-18 | - |
| 11 | Garden birds | scene, render | S-09, R-18 | - |
| 12 | House | scene `house`, render | S-01, R-05, R-21 | - |
| 13 | Template caches | scene | S-12 | Invalidate-then-dispose order kept. |
| 14 | Frame policies (held frames, parallel pipelines, pacing, no allocations, staging buffers) | render | R-01, R-03 | - |
| 15 | Draw counts | section 7 | T-06 | - |
| 16, 17 | WebGL2 branches; PlayCanvas internals poked | - | - | Dropped. |

### 6.9 `tools.md` (interaction, previews, debug, bench)

| § | Entry | New home | Package | Note |
|---|---|---|---|---|
| 1 | Picking | render (CPU) | R-11 | - |
| 2, 3 | Placing coordinator; placement ghost | render | R-11 | Hide by bit. |
| 4, 5 | Resize handles, hover tile; selection marker and ring | render | R-11, R-06 | - |
| 6 | Build effects | scene `build_fx` (W0-069), render | W0, R-11 | - |
| 7 | Build-mode previews and overlays | render | R-11 | Uses the house and fence builders (S-01, S-06). |
| 8 | Land cursor; land debug | render, app | R-11, D-02 | - |
| 9 | Save thumbnail and debug screenshot | render | R-20 | - |
| 10 | Sim previews: studio, stage, portraits | render | R-20 | Same device; portraits as an atlas. |
| 11 | Catalog pictures, turntables, colour studio | render | R-20 | Budgeted per frame; `holdAhead` rule kept. |
| 12 | Bench page (flags, camera paths, measurement, `__bench`, fixed-step run) | app `bench`, logic `bench_flags` | D-01 | - |
| 13 | Dev pages | app `dev` | D-03 | 37 shot configs kept; inspect's overlays need the line-list pipelines (R-03). |
| 14 | Other debug hooks | app, shell | D-02 | - |
| 15 | Adjacent interaction draws | render | R-18 | - |
| 16 | Tests touching `render/pc` | scene and render tests | S-11 | - |

### 6.10 `ui.md`

| § | Entry | New home | Package | Note |
|---|---|---|---|---|
| 0 | Data rate, per-frame work, HUD over canvas, benches drive the DOM, no component tests | sections 4.1, 4.2 | U-01 | Selectors kept through the mirror. |
| 1 | `main.ts`, `App.svelte`, `app.svelte.ts`, `state.svelte.ts`, `services.ts` | app, game, ui | A-01, G-10, U-06 | - |
| 2 | Main menu and shell screens, kit | ui | U-02, U-06 | Table 4.3. |
| 3 | New game steps 1 to 5, town editor, land brushes | ui, game | U-07, G-13 | - |
| 4 | HUD, Live mode | ui | U-03 | - |
| 5 | Build mode | ui | U-04 | - |
| 6 | Planner and goals | ui, logic `planner` (W0-117) | U-05 | - |
| 7 | Pure helpers | logic (W0-112 to 118), game | W0, G-13 | - |
| 8 | Keyboard map | logic `keys` (W0-107), game, ui focus model | G-10, U-02 | - |
| 9 | Styles, fonts, animation | ui `theme` | U-01, U-02 | - |
| 10 | Accessibility in place | shell mirror | U-01, U-02 | Focus trap in modals added. |
| 11 | Browser APIs the interface touches | web, shell | U-01, A-06 | - |
| 12 | Tests | logic and game tests | W0, G-13 | - |
| 13 | Requirements (12) | section 4.2 | U-01, U-02 | - |

### 6.11 `media.md`

| § | Entry | New home | Package | Note |
|---|---|---|---|---|
| 1.1 | Mixer | `audio-engine`, audio | AU-02 | - |
| 1.2 | Space and acoustics | media `acoustics` (W0-090), `audio-engine` | W0, AU-02 | - |
| 1.3 | Synthesis bridge, sound worker | job worker | AU-03 | Bridge dropped (direct calls). |
| 1.4 | Catalogue and names | media (W0-087, 088) | W0 | - |
| 1.5 | World sound director | media `world_sound_of` (W0-095), audio | W0, AU-03 | - |
| 1.6 | Footsteps, surfaces | media `footstep_rules` (W0-094), audio | W0, AU-03 | `surfaces.ts` after S-01 and S-05. |
| 1.7 | Street and weather | media `outside_rules` (W0-093), audio | W0, AU-03 | - |
| 1.8 | Event rules | media (W0-089) | W0 | - |
| 1.9 | Loudness and offline maths | media (W0-091, 092) | W0 | - |
| 1.10, 1.11 | Interface blips; `random` | audio; media (W0-089) | AU-03 | - |
| 2 | `crates/sound`, `sound-wasm` | linked directly | AU-03, X-02 | `sound-wasm` removed at the switch. |
| 3.1 | Voice director | audio `voices` | ML-05 | State machine per line. |
| 3.2, 3.3 | Lines, writer; voices | media (W0-098), base (W0-011) | W0 | - |
| 3.4, 3.5 | Voice service; speech worker | ml | ML-04 | - |
| 3.6 | Supertonic pipeline | ml; media `supertonic_noise` (W0-099) | W0, ML-02 | - |
| 3.7 | Player | audio | AU-03 | - |
| 3.8, 3.9 | Visemes; BusyShare | media (W0-096, 097) | W0 | - |
| 3.10 | `crates/voice`, `voice-wasm` | linked directly | ML-02, X-02 | - |
| 4.1, 4.2 | Model spec; chat format | media `llm_chat` (W0-100) | W0 | - |
| 4.3 | Generation loop, prefix cache, sampling | media `llm_sample` (W0-101), ml | W0, ML-03 | Sampling on the GPU. |
| 4.4 | CPU graph patch | - | - | Dropped with ORT. |
| 4.5, 4.6 | Worker and service; tokenizer | ml | ML-03, ML-04 | Own byte-level BPE over a binary rank table; the `tokenizers` crate is the test oracle. |
| 5.1 to 5.4 | ORT setup; model files; GPU memory count; schedule | ml, web | ML-04 | ORT setup dropped; weights streamed. |
| 6.1 to 6.4 | Talk: writer, prompt, context, clean, device tests | media (W0-102, 103), ml, game | W0, ML-05 | - |
| 7 | Model graphs: ops | ml kernels | ML-02, ML-03 | - |
| 8 | What a pure-Rust version needs | section 5 | AU, ML | - |

---

## 7. Performance targets

Before numbers: `bench-results/three-before/timing/results.md` (village, 1920×1080, WebGPU rows, M3 Pro, vsync at 120 Hz,
median of 2 runs). After numbers come from the same tools on the same machine. Targets are goals, not measurements.

| Measure | Today | Target | Tool |
|---|---|---|---|
| Medium, orbit by day: frame p50 / p95 / p99 | 8.3 / 17.2 / 25.0 ms | 8.3 / ≤ 8.8 / ≤ 10 ms (no missed refresh) | `render.mjs` |
| Medium, orbit by day: CPU a frame (update + draw) | 6.11 ms (1.96 + 4.15) | ≤ 1.5 ms | `render.mjs` (`FrameProbe`) |
| Medium, orbit by day: CPU p99 / GPU p99 | CPU p95 11.4 ms in a run averaging 7.7 ms | ≤ 3 ms / ≤ 7 ms (the budgeter, pass 0b) | `render.mjs` |
| Medium, orbit by day: GPU average / p95 | 5.26 / 6.66 ms | ≤ 4.2 / ≤ 5.5 ms | `render.mjs` (timestamps) |
| Medium, orbit by day: draw commands | 782 draws | ≤ 160 in the main view, set again from R-02's measure on the real mesh set; all views reported | `render.mjs` |
| Glue calls a frame (Medium orbit) | - | ≤ 300 | `RenderStats` |
| Contact shading (`?diag=noao` against default) | about 2.6 ms of pass time | ≤ 1.0 ms of the frame's GPU time | `render.mjs` |
| Multisampled attachments stored | about 100 MB a frame of traffic | none | pass list in `benchInfo()` |
| Medium, orbit by night: p95 / GPU | 20.8 ms / 5.48 ms | ≤ 8.8 ms / ≤ 4.5 ms | `render.mjs` |
| Medium, wide: p95 / CPU / GPU / draws | 21.1 ms / 7.31 ms / 6.56 ms / 1,064 | ≤ 8.8 ms / ≤ 1.8 ms / ≤ 5.2 ms / ≤ 220 | `render.mjs` |
| High, orbit by night: p95 / GPU p95 | 25.0 ms / 13.05 ms | ≤ 8.8 ms / ≤ 8 ms | `render.mjs` |
| High, wide: fps | 79.9 | 120 (the display's rate) | `render.mjs` |
| Low, orbit by day: CPU / GPU | 3.24 ms / 4.40 ms | ≤ 1.0 ms / ≤ 3.5 ms | `render.mjs` |
| Throughput, Medium orbit (no vsync) | to be taken before M0 (`render.mjs --throughput`) | ≥ 1.8× the frames a second | `render.mjs --throughput` |
| Residents' posing | 1.31 ms (Medium) | ≤ 0.5 ms | `residentsMs` |
| Whole town at 783 m, High | 17.1 ms a frame, about 1,050 draws | ≤ 9 ms, ≤ 250 batches | `render.mjs` cam `over` |
| Paused, still view | 0 draws, 0.4 to 0.5 ms main thread | 0 draws, ≤ 0.1 ms client thread | `render.mjs` cam `mirror-still`, `gameplay.mjs` |
| Interface-only change (a tooltip, a bar) | whole compositor frame over the canvas | pass 14 only, scene not redrawn; at most 0.2 ms over the empty pass 14 at 2160p, pixel ratio 2, with glass (owner, 2026-11-28, after GATE-2) | the frame's GPU time |
| Pipelines made in play | 0 | 0 | `ShaderWatch` counter |
| Cold pipeline warm-up | 9.9 s (about 160 pipelines in parallel; 69.6 s serial) | ≤ 3 s with the GPU shader cache cleared, set again from R-03's count; a warm start reported apart | `loading.mjs`, `perf` spans |
| Boot to menu | 10.8 s | ≤ 6 s | `loading.mjs` |
| Render targets (Medium) | 158 MB | ≤ 170 MB (native-size canvas added) | `benchInfo().passes` |
| Big world's overview: heap / buffers / GPU | about 800 / 230 / 130 MB | ≤ 300 / ≤ 200 / ≤ 130 MB; heap = the sum of every worker's `WebAssembly.Memory` size plus JS heaps | `gameplay.mjs`, `__memCensus` |
| Model copies held (village) | 43 MB | ≤ 43 MB | `__memCensus` |
| Sim | 60 steps/s, busy share as today | unchanged | `gameplay.mjs`, `simtick.mjs` |
| Input to picture (pointer drag while orbiting) | to be taken (T-00, with D-01's probe) | no worse in worker mode | `render.mjs` |
| Language model / speech / voice GPU memory / ML worker memory | 160 to 205 tok/s / 25 to 27× / 131 MB / about 221 MB | ≥ 205 tok/s / ≥ 20× / ≤ 131 MB / ≤ 40 MB + KV cache (GATE-3 steers) | `tools/llm`, `tools/voice` |
| Fixed-step counts | same counts for the same state, pose, frames | same rule, new baseline | `steps.mjs` |
| Look | reference shots of the TS client | every set within the agreed pixel difference | `render.mjs --shots --compare` |

How compared: `tools/bench` gets a `--client ts|rs` switch (T-01) in place of the `backend` axis; a result row carries the
client and a schema version. T-01 writes the schema note column by column, because more than "draws" (OD-7) changes
meaning once the client sits in a worker: long tasks become frames over budget in the client worker plus main-thread
long tasks; the CPU-throttle axis is checked against the worker or dropped for rs; heap is the sum of wasm memories
plus JS heaps; the scene fingerprint and the `steps.mjs` hash get a version 2. Both clients warm at least 5 s of frames
before a measure (wasm tier-up). The baseline holds only `render.mjs` timing and 12 Medium shots today: T-00 takes the
rest before M0, and the TS client is measured again at each parity wave's commit (it keeps getting fixes, OD-9). The
first after-table is taken at M0 on the one-lot scene to prove the tools, the real one at the end of each parity wave.

---

## 8. Milestones and work packages

### 8.1 Milestones

| Milestone | Done when | Runs beside |
|---|---|---|
| **W0** Sonnet ports | DONE 2026-11-28: the 120 units of `render-plan/wave0.md` ported by Sonnet (30 at once), integrated per crate by Opus with `bun -e` goldens; 626 tests pass in the five crates. W0-M (clippy at zero, review) still open | T-00, A-01, then M0 and the spikes |
| **M0** it boots | `/rs/` starts in the client worker and plays the village save's home lot lit by day in the Soft look, judged by eye (walls, floors, placed things, sun shadow); `render.mjs --client rs` and `steps.mjs --client rs` return rows from a release-profile bench build; every thread reports isolated; GATE-1 is answered. Packages: T-00, A-01 to A-03, A-05, R-01 to R-03, R-05, D-01, T-01, and R-04 and H-01 at their M0 stage. | W0's last layers, wave-1 ports, the spikes |
| **Spikes** | GATE-2 (U-01), GATE-3 (ML-01), GATE-4 (AU-01) answered, each in its own `render-plan/gate-n.md`. Due before P3 starts. They do not hold M0, which proves threads, sim link, GPU-driven core and bench parity. | M0 |
| **P1** the lot | The viewed lot is at parity against the reference shots (H-01's P1 stage): house, objects, residents, lamps, shadows, post, cutaway, picking, Build previews, mirrors | P3, P4 ports and screens |
| **P2** the town | Street, land, grass, woods, water, sky, cars, signals, birds, streaming, town view, overview | P3, P4 |
| **P3** the game | A saved game plays from Continue: session, HUD, Build mode, saves, settings, sound, voices | P2, P4 |
| **P4** new game | Menus, the five New game steps, editor, creator, previews; world pins reproduced | P2, P3 |
| **P5** tools | Every hook, dev page and tool runs on the Rust client; shots and timings compared | - |
| **X** the switch | Rust client at `/` on the Rust service worker; then the TS client, Vite and every JS dependency removed | - |

### 8.2 Gates

| Gate | Question | Measured by | If no |
|---|---|---|---|
| GATE-1 | Client worker or main thread? | M0 scene, both modes: frame p95/p99, input-to-picture delay (pointer drag while orbiting; D-01's probe), `crossOriginIsolated` in every thread, Safari and Firefox start | Main thread default; worker kept as an option |
| GATE-2 | Own interface: good enough and small enough? | U-01, on the release profile: text at 11 to 13 px beside Chrome's (screenshots); typing with an IME; Playwright `getByRole` click, `fill` on a text field, `.value` read, a range moved by arrow keys; wasm size of text + layout; pass 14 under 0.3 ms at 2160p, pixel ratio 2, with glass | OD-2: DOM driven from Rust |
| GATE-3 | How far is our model runtime from its targets? | Table in section 5 | ML-01b: more kernel work, measured again. Never onnxruntime-web. |
| GATE-4 | Worklet mixer without glitches? | AU-01: 64 voices + 3 convolvers at the real impulse-response lengths under 20 % of a 128-frame quantum; no underrun in a 10-minute run; latency no worse | Web Audio nodes driven from Rust through web-sys |

### 8.3 Work packages

Model: **fable** = design and the hardest parts, **opus** = hard implementation, **sonnet** = large mechanical work,
**haiku** = wave 0 (run on Sonnet by the owner's choice). Size: S under a day of agent work, M a few days, L a week, XL more (split by the owner of the package
into sub-streams of disjoint files). Every package: its own worktree `../idyll-lives-worktrees/<branch name>` on a branch
from `feat/render-rs`; only the files it owns; touched tests only (`cargo test -p <crate>`, `bun run test <file>`);
markdown it touches updated in the same commits; no Claude attribution; never `git stash`; at most 4 background tasks.
A package records changed decisions in `render-plan/notes/<id>.md`; this file is edited only at milestone merges (it
would otherwise be edited in parallel). The crate `client` lives at `crates/client/app`. A package with stages is merged
twice: its M0 stage first, the rest in the named phase. Test names in acceptances are assigned by name; T-00's
`tests.md` confirms each.

| Id | Title | Model | Depends on | Files owned | Accepted when | Size | Branch |
|---|---|---|---|---|---|---|---|
| W0-001..120 | Wave-0 units (done) | sonnet | each unit's `depends_on` | one `.rs` file each | `wave0.md` "Check" row | S to L | `w0/a` to `w0/d` |
| W0-M | Merge and review wave 0: clippy at zero, unused dependencies removed, the allowed copies noted, a `roads` facade module, units a Haiku could not finish | sonnet | all W0 | the five wave-0 crates | `cargo test` and `cargo clippy -D warnings` on the five crates; a list of every difference from the TS | M | `w0/merge` |
| T-00 | The missing before-numbers on the TS client at a pinned commit, WebGPU only, one tool at a time: `gameplay.mjs`, `profile.mjs`, `steps.mjs`, `loading.mjs`, `land.mjs`, `room.mjs`, `render.mjs --throughput`, the mirror and roam cameras, portraits, Low/High and Classic shots, the 37 dev-page shot sets (the input probe once D-01 has it). Also `render-plan/tests.md` (205 test files → port, rewrite or drop, and the package) and the native texture size measure for OD-10. | sonnet | - | `bench-results/three-before/*` (new folders), `render-plan/tests.md` | Every "today" of section 7 has a file behind it | M | `m0/baseline` |
| A-01 | Build and loader: every crate of 1.4 not yet there, with stub modules and planned dependencies; the wgpu patch (OD-3); `client-dev` profile; `wasm-cache.sh` entries with native `wasm-opt`; `client-loader` (generated entries); `rs/index.html`; `/rs/` served by Vite dev; rs files into `dist/assets/` and `built`; the `bench` feature build; `releaseWasm` and `pages.yml` lists; the Pages compression and code-cache checks | opus | - | `Cargo.toml` (members, profiles, patch), every new crate's `Cargo.toml` and `lib.rs`, `crates/tools/src/bin/client_loader.rs`, `web/rs/`, `tools/wasm-cache.sh`, the Vite plugin and its `isolationWorker` test case, the two workflow lists, `.gitignore` | `/rs/` shows the loading bar, then the shell logs that it is alive and isolated; the second load comes from the service worker's cache; a one-line client edit rebuilds in ≤ 30 s; cache hit ≤ 1 s | L | `m0/build` |
| A-02 | Client worker, shell, channels: event forwarding with the fields of 1.2, the shell's rules of 1.2a, resize, visibility, focus, main-thread state (storage snapshot, reduced motion, clipboard, activation, `pagehide`), the sim worker made by the shell, the thread switch (`?thread=main`) | fable | A-01 | `client-shell/src/{events,channel,rules}.rs`, `client-web/src/{events,worker}.rs`, `crates/client/app/src/main_loop.rs` | Pointer, key and wheel events reach the client in both thread modes; resize and pixel-ratio changes resize the canvas; in worker mode TownStage's key-held camera works and a right-click cancels a drag; every thread reports `crossOriginIsolated` | M | `m0/threads` |
| A-03 | Sim link: first a review of W0-003 to W0-010 against `protocol.ts` and `snapshot.ts` (A-03 is their first user, before W0-M); then `sim-worker` (port of `sim.worker.ts`), the triple-buffer reader, the bridge (clock, interpolation, `mergeWorld`, requests) with `workerProtocol` and `tickRates` tests ported | opus | A-02, W0 layer 5 | `crates/sim-worker`, `client-game/src/bridge.rs`, `client-web/src/sab.rs` | The village save steps at 60/s; the client reads snapshots and the world; ported tests pass | L | `m0/sim` |
| A-04 | Job workers: start on need, answers by id, newest wins, cancel; content as one binary blob; one worker kept while New game or the editor is open, stopped 30 s after; job start in `perf` spans | opus | A-02 | `client-web/src/jobs.rs`, `crates/client/app/src/job_main.rs` | `lazyWorker` tests ported and passing; a job is cancelled within one pass | M | `p3/jobs` |
| A-05 | Data plumbing: `bundle.json`, download scheduler (8 foreground, 2 background, 20 s stall, 2 tries), registry load, gunzip, new-version check, streamed-% state | sonnet | A-01, W0-016 to 018 | `client-web/src/{fetch,stream,bundle}.rs` | `streamOrder` and `buildQuery` cases pass; the M0 scene loads from `bundle.json` | M | `m0/data` |
| A-06 | Persistence: saves (IndexedDB), settings and the other keys through the shell's `localStorage` channel, blueprints, menu still (Cache API) | opus | A-02, W0-022, W0-023 | `client-web/src/{idb,storage,cache}.rs`, `client-game/src/persist.rs` | A save written by the TS client loads in the Rust client and back; settings, blueprints and the tag filter survive TS → RS → TS with unknown fields kept; two tabs keep the blocked/version-change behaviour | M | `p3/persist` |
| A-07 | Binary wire between sim and client, only if measured to pay | opus | P3 | `sim-worker`, `client-game/src/bridge.rs` | World update time and wasm size before and after, in the PR | M | `p5/wire` |
| A-08 | Service worker in Rust: `sw_main` with today's header, cache and sweep rules; the generated script with the module inlined | opus | T-02 | `client-shell/src/sw.rs` (now `crates/client/sw`, SW-CRATE), `client-loader`'s service-worker template | The `isolationWorker` test's cases pass against it; the second load comes from its cache; a hard reload recovers; Chrome, Safari and Firefox register it (OD-17) | M | `p5/sw` |
| R-01 | Device (adapter limits requested, optional features probed), surface in the preferred canvas format, pacer, hold gate without idle frames, frame budgeter, resolution, stats, pass-level GPU timing behind a wrapper, `?diag=` plumbing (3.2), device loss | opus | A-02 | `client-render/src/{device,frame,budget,stats,timing}.rs` | A held view submits nothing and asks for no frame; `stats()` fills `RenderStats`; `render.mjs` runs with every kept `?diag=` switch; a lost device shows the shell's crash screen | M | `m0/device` |
| R-02 | GPU-driven core: mega buffers with reserved regions, mesh table, instance buffer with merged dirty ranges, skin + cull as one ordered compute dispatch over all views, indirect buffers, merged template meshes, cluster vertex pulling, per-region render bundles, counters | fable | R-01 | `client-render/src/gpu/*`, `wgsl/cull.wgsl` | On the village save's real mesh set: draw commands per view, GPU time and glue calls (≤ 300 a frame) recorded for indexed batches and for cluster pulling, and the split chosen from them; counts and order equal a CPU reference cull (`instancesBox` counterpart); no experimental feature requested | L | `m0/gpu` |
| R-03 | WGSL build (include, `#if`, naga check in tests), the generated pipeline table with its count printed, async creation through the patch (first view's set first), zero-in-play counter, the headless-Chrome step that creates every pipeline, line-list debug pipelines (`dev`) | opus | R-01 | `client-render/build.rs`, `src/pipelines.rs`, `wgsl/lib/*`, `tools/render/check-pipelines.mjs` | Every WGSL file validates in `cargo test` and compiles in Chrome without a message; the count and the cold and warm creation times are recorded, and section 7's warm-up target is set from them | M | `m0/pipelines` |
| R-04 | Loaders: glTF subset, meshopt decode in Rust, dequantise, textures per OD-10, texture arrays at their final layer counts, characters' files, the sky file; model file policy; the CPU-copy flag per use | opus | R-02, W0-052, W0-070 to 073 | `client-render/src/assets/*`, `client-scene/src/model_files.rs` | M0 stage: the M0 lot's models and textures load. P1 stage: every shipped model and texture loads; vertices equal the TS loader's on 20 sampled models; `modelFiles`, `meshCpuCopy`, `containerReload` counterparts pass; model copies held ≤ 43 MB | L | `m0/assets` |
| R-05 | First lot: sim meshes, placed things from templates, one sun map | opus | R-02 to R-04, A-03, H-01 | `client-render/src/lot.rs` | M0's picture | M | `m0/lot` |
| H-01 | Lit core, frame block, fog, compose and image processing; the reference-capture recipe | fable | R-03 | `wgsl/{frame,lit,soft,fog,post}.wgsl`, `client-render/src/units.rs`, `render-plan/reference.md` | M0 stage: the lot is lit in the Soft look, judged by eye. P1 stage: one lot without residents matches the reference shots at 8 hours within the agreed difference, Soft and Classic | L | `m0/lit` |
| D-01 | Bench bridge: `render-plan/hooks.md` first (every hook: name, arguments, return shape, consumer, package); then `__bench` (pose, hour, freeze, settle, counts, walls, view, idle, load, step, run, state), `__benchReady`, `__benchResult`, `__ready`, `__gameStats`, `__memCensus`, `__perfReport`, `__camera` as Promise-returning hooks; times taken in the client worker; the input-to-picture probe | opus | A-02, R-01 | `crates/client/app/src/bench/*`, `client-shell/src/hooks.rs`, `render-plan/hooks.md` | `render.mjs --client rs` and `steps.mjs --client rs` finish on the M0 scene | M | `m0/bench` |
| T-01 | `tools/bench`: `--client ts\|rs`; `await` at every hook call site of every tool (`check`, `create`, `gameplay`, `land`, `room`, `keep`, `loading`, `looks`, `menu-still`, `play`, `profile`, `quiet`, `roadShots`, `scene`, `sheet`, `state`, `steps`, `townShots`, `worldFlags`, `zoneShots`; harmless on the TS client); `lib/build.mjs` builds the rs bench build; rs runs without `--enable-unsafe-webgpu`; at least 5 s of warm-up; the readers of the dropped `__memtrace` and `__samplers` edited; the schema note; `backend` axis removed from new runs | sonnet | D-01 | `tools/bench/*.mjs`, `tools/bench/lib/*.mjs`, `tools/bench/README.md` | The same command line runs both clients; old results still read; full-precision timestamps confirmed without the unsafe flag | M | `m0/benchtools` |
| U-01 | Interface spike: quads, text (the one Inter TTF, its coverage and size), layout, glass, button, ARIA mirror with a real text field and a real range, text-field bridge, F3 overlay (GATE-2) | fable | R-01 | `crates/client/ui/src/{paint,text,layout,a11y}`, `client-shell/src/{mirror,textfield}.rs`, the font file | GATE-2's measures written into `render-plan/gate-2.md` | L | `m0/ui` |
| ML-01 | Model spike: 4-bit GEMV, attention with cache, chained sampling (8 tokens a submit), streamed weights, one Supertonic block, natively and in the browser; Rust `llm-bench` and `voice-bench` pages with today's hook names; the single-thread CPU speed for OD-19 (GATE-3) | opus | A-01 | `crates/client/ml/src/spike/*`, `crates/tools` weight converter | GATE-3's table filled in `render-plan/gate-3.md` | L | `m0/ml` |
| ML-01b | Kernel work until GATE-3's targets hold: `subgroups` reductions, fused dequantise + GEMV, `dot4I8Packed`, f16 | opus | ML-01 | `crates/client/ml/src/kernels/*` | Each step measured in `gate-3.md`; targets met, or OD-4 raised | M | `p3/ml-kernels` |
| AU-01 | Worklet spike: a Rust mixer without wasm-bindgen and with fixed memory plays a loop and a blip through the ring (GATE-4) | opus | A-01 | `crates/client/audio-engine`, `client-web/src/audio.rs`, `client-loader`'s worklet template | GATE-4's measures in `render-plan/gate-4.md` | M | `m0/audio` |
| S-01 | House: `house.ts`, `slanted.ts`, `windowless.ts`, wall and door use | opus | W0 (geometry, doors, lens), S-05 for roads' tiles | `client-scene/src/house/*` | The house tests (`chamfers`, `gutters`, `roofArea`, `roofShapes`, `shutDoors`, `porch`, `wallCut`, `lightPoles`, `streetFacing`...) ported and passing | XL | `p1/house` |
| S-02 | Objects: object motion, table tuck, lot contents and items logic (model files are R-04's, the template cache S-12's) | opus | W0-070 to 074, R-04 | `client-scene/src/{objects,items,object_motion}.rs` | `objectMotion`, `clipBench` tests pass | XL | `p1/objects` |
| S-03 | Characters' data, rig, pose, clips, face, stride, outfit, seats, props, the rest of `characters/` but `residents.ts` | sonnet | W0-083 to 086 | `client-scene/src/characters/*` (not `residents.rs`) | `blend`, `gait`, `faces`, `closeUp` tests pass | XL | `p1/characters` |
| S-04 | `residents.ts` | opus | S-03 | `client-scene/src/characters/residents.rs` | `residents` (snapshot and Babylon fixture), `residentsCost`, `residentsGround`, ride tests pass; no allocation per frame | XL | `p1/residents` |
| S-10 | Camera glue: game camera, rays, projection, follow, walk eye, town camera use, datum | opus | W0-063 to 067 | `client-scene/src/camera/*` | `cameraFollow`, `townCamera`, `overviewCamera`, `roam` cases that needed the engine pass | M | `p1/camera` |
| S-11 | Renderer policies as CPU rules with their tests: lamps (fades, choice), mirrors (pick, period, dirty), sun shadow (reach, still/mover, why counters), held frames, lamp shadows, gate swing, instance bounds | opus | R-02 | `client-render/src/policy/*` | The 19 engine-bound tests have Rust counterparts and the 7 helper imports are ported, listed one for one in `tests.md` | L | `p1/policy` |
| S-12 | Small leftovers: frame clock, idle moments on a frame-slack timer (a worker has no `requestIdleCallback`), model refresh, town view state, template cache | sonnet | W0 | `client-scene/src/{frame_clock,idle,refresh,town_view,template_cache}.rs` | Fixed-step playback is repeatable | S | `p1/small` |
| R-06 | Residents on the GPU: pose rows, skin jobs per (resident, LOD mesh), CPU LOD and bounds per part, surfaces, blobs, ring, quilts, props, mirror mask | fable | R-02, S-04 | `client-render/src/residents.rs`, `wgsl/skin.wgsl` | 60 and 300 drawn residents: the skin pass measured against vertex-stage skinning, the faster kept; `residentProps` counterpart passes | L | `p1/residents-gpu` |
| H-02 | Residents' and blankets' WGSL | opus | H-01, R-06 | `wgsl/resident*.wgsl`, `wgsl/blanket.wgsl` | The 19 characters shot sets match | XL | `p1/residents-wgsl` |
| R-07 | Lamps: light records, per-room light lists, room mask and room light data, glows | opus | H-01, S-11 | `client-render/src/lamps.rs` | No lit lamp crosses rooms unlisted; night shots match; lamp cost measured against today's 4.3 ms | M | `p1/lamps` |
| H-03 | Rooms, underground, cutaway, hole, dig in WGSL | opus | H-01 | `wgsl/{rooms,cutaway,under}.wgsl` | `wallCut` and `landVeil` shader cases ported; wall-mode shots match | M | `p1/rooms-wgsl` |
| H-04 | Surface features: instance colour, tint-white, glow tint, patterns, plain finish, finish layers, cut-outs, decals, glass, room reflection | opus | H-01 | `wgsl/surface*.wgsl` | Gallery shot sets match; `finishes` test ported | L | `p1/surface-wgsl` |
| R-08 | Sun shadows: fit, still/mover cache (the copy measured against a movers' map), invalidation by old and new sphere, eye-free LOD, no wall cut, edge fade | fable | R-02, S-11 | `client-render/src/sun_shadow.rs` | Still redraws per second no higher than today's 3.1 on Medium orbit; pixels equal a full redraw while orbiting; `carShadowMap` counterpart passes | M | `p1/sun` |
| R-09 | Lamp shadows in a 4-layer depth array | opus | R-07, R-08 | `client-render/src/lamp_shadow.rs` | Night shots with 2 and 4 lamps match | M | `p1/lamp-shadow` |
| R-10 | Post chain: one scene pass with no stored MSAA, depth pre-pass, contact shading as one compute pass, bloom, FXAA, night grade, compose folded into present on Medium/High if the shots match | opus | H-01 | `client-render/src/post/*`, `wgsl/post/*` | Day, dusk, night shots match on all presets; passes idle by day; no multisampled attachment stored; contact shading ≤ 1.0 ms by toggle on Medium orbit | L | `p1/post` |
| R-11 | Interaction: picking, placing, ghost, handles, hover tile, marker, build effects, previews, wall hole, land cursor | opus | R-05, S-01 | `client-render/src/interact/*` | `buildingPick`, `buildFx` cases pass; Build-mode shots match | L | `p1/interact` |
| R-12 | Mirrors | opus | R-10, S-11 | `client-render/src/mirrors.rs` | Mirror bench: draws per reflection ≤ today's 67-draw scene; shots match | L | `p1/mirrors` |
| R-21 | Lot contents drawn: objects, items, contact atlas, rest props, chairs, gates, fences, garden pools | opus | R-05, S-02 | `client-render/src/contents.rs` | Play shots of the lot match | L | `p1/contents` |
| G-01 | One set of rules: the client calls sim-core for content merge, surfaces, garage, porch, parking constants, preview world, relationship thresholds; wire types shared with sim-core; a JS-compatible JSON writer | opus | W0-M | `crates/sim-core` public API (additions only), `client-base`, `client-worldgen` mirrors removed | Mirror tests still pass against sim-core; a `classicWorlds` hash input prints byte-equal to `JSON.stringify` | L | `p4/one-rules` |
| G-02 | `world`, `centre` (golden values from the TS first: it has no tests), `parking`, `places`, `placeLots`, the `roads` facade's users | opus | W0-M | `client-worldgen/src/{world,centre,parking,places,place_lots}.rs` | `worldCode`, `placeLots`, `parkingRules`, `landPlan` cases pass | L | `p4/world` |
| G-03 | `builtSurface`, `landEdit`, `landFollow` | opus | G-02 | `client-worldgen/src/{built_surface,land_edit,land_follow}.rs` | `builtSurface`, `landSurface`, `profileOf`, `landBrush` (rest), `landMode` cases pass | XL | `p4/land` |
| G-04 | `countryRouter`, `motorway`, `bridges`, `landBridges` | opus | G-02 | `client-worldgen/src/{country_router,motorway,bridges,land_bridges}.rs` | `motorway`, `bridgeSpans`, `landBridges`, `overpass` and the slow `motorwayFit`, `countryBends`, `countryCorridors` pass | XL | `p4/routes` |
| G-05 | `housegen`, `flats`, `gardenFences`, `townRides` | opus | W0-M | `client-worldgen/src/{housegen,flats,garden_fences,town_rides}.rs` | `flats`, `householdBeds` pass; `tools/housegen/sample` output equal for 20 seeds | XL | `p4/houses` |
| G-06 | `town`, `dense`, `price`, `people`, `household` (code), `staff` | opus | G-02, G-05 | `client-worldgen/src/{town,dense,price,people,household,staff}.rs` | `seededPeople`, `householdOffer`, `moveIn`, `homes`, `price`, `staffUniform`, `realTown` and the slow `relaidTown`, `driveways` pass; golden values for `dense` from the TS first | XL | `p4/town` |
| G-07 | `macro` and the pins | opus | G-03, G-04, G-06 | `client-worldgen/src/macro_/*` | Every `classicWorlds.slow` hash equal to today's; the slow `connectedStreets`, `continuedPorts`, `treeCrowns`, `landFirst`, `sampleWorlds` and `roadHierarchy`, `pullOverStreets` pass | XL | `p4/macro` |
| G-08 | `uses` users, `proposal`, `build`, `edit/*`, `townCheck`, `townPreview` | opus | G-07 | `client-worldgen/src/{proposal,build,town_check,edit/*}.rs` | `editStreets`, `editLots`, `editBuildup`, `useBrush`, `townEditor` and the slow `buildFromUses`, `editSettle`, `editVillages` pass | XL | `p4/editor-rules` |
| G-09 | Identity caches as generation ids; town jobs | opus | G-08, A-04 | cache sites in `client-worldgen`, `client-game/src/jobs.rs` | `canPlaceVillage` < 5 ms a move; a city's settle ≤ 0.5 s (M3 Pro), `townJobs.slow` passes | L | `p4/caches` |
| G-10 | Session: golden traces from the TS first (it has no unit tests); state structs, `GameControls`, world updates, story and feed, picking and menus, keys and the Escape ladder, autosave, frame loop; the cost rules of section 5 | fable (design), opus | A-03, R-05, U-02 | `client-game/src/session/*`, `client-game/src/state.rs` | The village save plays; `tools/bench/check.mjs` passes on `/rs/`; each cost rule has its count in `__gameStats` | XL | `p3/session` |
| G-11 | Build mode (golden values for its pure helpers from the TS first) | opus | G-10, R-11 | `client-game/src/build/*` | Buy, move, resize, walls, rooms, openings, paint, floors, stairs, garage, porch, eyedropper work; `room.mjs` passes | XL | `p3/build` |
| G-12 | Input pump, director (golden tests first), walk mode, bubbles, room overlay, tags as overlays, Land tab | opus | G-10 | `client-game/src/{input,walk,overlays,land_mode}.rs` | `walk`, `keys`, `landMode` cases pass; `land.mjs` passes | M | `p3/overlays` |
| G-13 | Editor tools logic (`ui/townedit/*.ts`), `newGame.ts`, `homes.ts`, land stroke, the pure `ui/*.ts` that wave 0 does not hold (story, tags, places, chosen, idea toasts, home wishes, words) | sonnet | G-08 | `client-game/src/editor/*`, `client-logic/src/*` (new files) | `newGameFlow`, `streetTool`, `zoneTool`, `townTags`, `chosenBuilding`, `flatHome` pass | L | `p4/editor-tools` |
| G-14 | Menus' scene and host flows (prepare, start, fly-in, veil, release, cover) | opus | R-18, G-10 | `client-game/src/{menu,host}.rs` | Menu → New game → play and Continue work; the save prepares behind the menu | L | `p4/menu` |
| S-05 | Road meshes: `shared/roads`, `markings`, `motorway`, `paving`, `townPaving`, `streetGround`, `countryRoads`, `landSurface`, `pads`, `overviewKeys` | sonnet | G-03 | `client-scene/src/roads/*` | `roads`, `markings`, `overpass`, `paving`, `countryRoads`, `roadHierarchySurface` pass | L | `p2/roads` |
| S-06 | Street: `street.ts`, `buildingDress`, `townBuildings`, `buildingPick`, `fences`, `shownFences`, `signals`, `gardenPools` | opus | S-01, S-05 | `client-scene/src/street/*` | `streetChunks`, `buildingDress`, `townBuildings`, `fencePosts`, `fenceWalls`, `signals`, `windowPools`, `farNear` pass | XL | `p2/street` |
| S-07 | Nature: `nature.ts`, `grass.ts`, render-data jobs, `landFixture` | opus | G-03, S-05 | `client-scene/src/nature/*` | `grass`, `landRelief`, `landBake` (rest), `farmland` (rest), `renderData.slow` pass | XL | `p2/nature` |
| S-08 | Cars: `cars.ts`, `carWay` | sonnet | S-03 | `client-scene/src/cars.rs` | `carBodies`, `carDoors`, `carPaint`, `carRide`, `carRows`, `houseCar`, `builtDump`, `rightHand` pass | L | `p2/cars` |
| S-09 | Birds | sonnet | S-07 | `client-scene/src/birds.rs` | `birds` (snapshot and fixture) passes | L | `p2/birds` |
| R-13 | Ground: tiles, LODs, skirts, pads, pad mask, land edit paths, town ground map and farmland map drawn on the GPU | opus | R-02, S-07 | `client-render/src/ground/*` | `terrainTiles` counterpart passes; a brush stamp touches only its tiles; `land.mjs` stamp times no worse | L | `p2/ground` |
| R-14 | Grass | fable | R-13 | `client-render/src/grass.rs`, `wgsl/grass_cull.wgsl` | Lawn sheet shots match; fewer vertex invocations measured; `grassUpload` counterpart passes | M | `p2/grass` |
| H-05 | Grass and ground WGSL | opus | H-01 | `wgsl/{grass,ground}.wgsl` | Lawn and ground shots match | L | `p2/grass-wgsl` |
| R-15 | Woods (the cluster path in the town view), flowers, impostor cards with their crossfade | opus | R-02, S-07, T-04 | `client-render/src/plants.rs` | Town view at 783 m: target of section 7 | L | `p2/plants` |
| H-06 | Wind, tint, impostor, veil sink WGSL | opus | H-01 | `wgsl/{wind,impostor}.wgsl` | Tree shots by day and night match | M | `p2/plants-wgsl` |
| R-16 | Water, sky, clouds, haze and curtain | opus | R-13 | `client-render/src/{water,sky,haze}.rs` | Water in view keeps 30 Hz when held; shots match | M | `p2/water-sky` |
| H-07 | Water, sky, fog WGSL | opus | H-01 | `wgsl/{water,sky}.wgsl` | Same shots | M | `p2/water-wgsl` |
| R-17 | Street drawn: group regions, group swap, far versions, lit windows, light pools, streaming budget | opus | R-02, S-06 | `client-render/src/street.rs` | Roam bench: no frame over 33 ms from streaming; `neighbourGlass` counterpart passes | L | `p2/street-draw` |
| R-18 | Movers and far views: cars, signals, birds, parked rides, town view, overview, highlights, ghosts, use overlay | opus | R-17, S-08, S-09 | `client-render/src/{movers,town_view,overview}.rs` | `over`, `zoom`, `town` bench cameras run; shots match; `useOverlay`, `signalHeads` counterparts pass | L | `p2/far` |
| H-08 | Town buildings, ground maps, overlays, small unlit shaders | opus | H-01 | `wgsl/{town,overlay,unlit}.wgsl` | Town shots match | M | `p2/town-wgsl` |
| R-19 | World build pipeline: job queue with frame budgets, patch ladder, supersede, datum, roam and watch rectangle, lighting policy | fable | R-05, S-10 | `client-render/src/world/*` | A door opening patches without a rebuild; focus switches no slower than today's recorded latencies (the TS's 468 ms; `rs-world.mjs`, M3 Pro, 2026-12-07: 2.5 to 2.9 s, then 370 to 411 ms with the land, ground, plants and grass kept across lots of the same land, 538 to 552 ms for the first switch to a lot (its things', plants' and street's model files fetched at once and read in the job workers, `model-read`); left: that first switch's new templates, street chunk plan and maps, about 160 ms of the thread, and the install frame's street attach of about 65 ms) | L | `p2/world-build` |
| R-20 | Previews and thumbnails on the one device: portraits atlas, creator stage, item pictures, turntables, colour stage, save picture | opus | R-06, R-21 | `client-render/src/preview/*` | 118 portraits ≤ 2.6 s; no game frame held by a picture; `portraitQueue` counterpart passes | L | `p4/previews` |
| U-02 | The kit: about 25 widgets, focus model, popups, scroll areas, virtual lists, drag reorder, paths, icons atlas, animations, container queries | fable (design), opus | U-01 | `crates/client/ui/src/kit/*` | A kit page (dev) shows every widget; each has role, name and keyboard path in the mirror | XL | `p3/kit` |
| U-03 | Live HUD and town view screens (four sub-streams of disjoint files) | sonnet | U-02, G-10 | `crates/client/ui/src/screens/{live,town}/*` | `gameplay.mjs` steady-play steps pass with unchanged selectors; the HUD cost rules of section 5 hold | XL | `p3/hud-a` to `-d` |
| U-04 | Build mode screens | sonnet | U-02, G-11, R-20 | `crates/client/ui/src/screens/build/*` | Catalog, look picker, colour studio work; `create.mjs` Build steps pass | XL | `p3/build-ui` |
| U-05 | Planner and goals | sonnet | U-02 | `crates/client/ui/src/screens/planner/*` | Drag, resize and reorder work with pointer and keys | L | `p3/planner` |
| U-06 | Shell screens: menu, backdrop, loading, pause, load, settings, credits, game view, stream pill, toasts; the crash screen in the shell | sonnet | U-02, A-06 | `crates/client/ui/src/screens/shell/*`, `client-shell/src/crash.rs` | `loading.mjs` passes; export and import of a save work; with the client worker killed, "Save and reload" keeps the game | L | `p3/shell-ui` |
| U-07 | New game screens, town stage, editor cards, land palette, creator | sonnet | U-02, G-13, G-14, R-20 | `crates/client/ui/src/screens/{setup,editor}/*` | `create.mjs` and `land.mjs` run the five steps with unchanged selectors | XL | `p4/setup-ui` |
| AU-02 | The mixer | opus | AU-01 | `crates/client/audio-engine/src/*` | `space` cases pass against `offline`; GATE-4 measures hold with the full graph | L | `p3/mixer` |
| AU-03 | Sound directors: world, footsteps, outside, birds, blips, voice player; synthesis in a job worker | sonnet | AU-02, G-10 | `crates/client/audio/src/*` | `__bench.sound()`, `.mix()`, `.soundOf()` answer as today; `sounds`, `footsteps`, `outside` cases pass; the lifecycle rules of section 5 hold; `__bench.mix()` reports speaking count, duck level, limiter reduction and bus levels | L | `p3/sound` |
| ML-02 | Speech runtime (Supertonic's four graphs as hand-written layers) | opus | ML-01 | `crates/client/ml/src/tts/*` | `check:voice` as a cargo test: every style speaks, goldens re-blessed once | L | `p3/tts` |
| ML-03 | Language model runtime with chained tokens, the tokenizer over its binary rank table (and the `tokenizers` wasm size for OD-20), prefix cache | opus | ML-01 | `crates/client/ml/src/llm/*` | `check:llm` as a cargo test; tokenizer equal to the `tokenizers` crate's on the prompt corpus | L | `p3/llm` |
| ML-04 | Model files and cache, schedule, services, device tests | sonnet | ML-02, ML-03 | `crates/client/ml/src/{files,schedule,service,devices}.rs` | `inferenceSchedule`, `llmRestart`, `talkClean` "fetchCached" cases pass | M | `p3/ml-service` |
| ML-05 | Voice director, talk writer and context | opus | ML-04, G-10, AU-03 | `crates/client/audio/src/voices/*` | Lines are spoken with lip-sync and subtitles; the frame-time step-down works | L | `p3/voices` |
| D-02 | Every other hook of `hooks.md` (`__osw`, `__sims`, `__send`, `__world`, `__controls`, `__land`, `__landDebug`, `__renderer`, `__places`, `__lookInside`, `__birds`, `__townEditor`, `__voices`, `__llmBench`, `__addFunds`, `__content`, `__items`, `__cars`, `__lights`, `__groundDrawn`, `__streetBridges`, `__streetGap`, `__crash`, `__wasmPanic` and the dev pages' own), reports, dev log, perf spans, threads, allocation counters | sonnet | G-10, D-01 | `crates/client/app/src/hooks/*`, `crates/client/app/src/debug/*` | Every `tools/bench/*.mjs` runs on `/rs/` with T-01's edits; `newGameReport` counterpart passes | L | `p5/hooks` |
| D-03 | Dev pages with their flags and overlays as tools.md §13 lists them (inspect: wireframe, boxes, footprint, axes, figure, far LOD, lawn, hover-isolate, `.glb` drop, the `check-glb` report; gallery's and characters' flags; clips' clock and growth stages), the menu's dev "Inspect models", the voice and model bench pages (from ML-01), a loader page, a material page; hot reload per OD-18 | sonnet | P1, P2 | `crates/client/app/src/dev/*` | `render.mjs --shots --pages` produces the 37 sets | L | `p5/devpages` |
| T-02 | `cargo site` (takes over `client-loader`'s generated entries) and `cargo serve` | opus | A-01 | `crates/tools/src/{site,serve}.rs` | A site built without Vite serves the Rust client with bundle, hashes and stamped service worker; `/__debug/*` answer | L | `p5/site` |
| T-03 | The TS tools as bins (world samples and maps, built samples, house samples, clip checks, sound listening, model and voice checks, bench state makers) | sonnet | G-07, S-04 | `crates/tools/src/bin/*` | Each bin's output equal to its TS tool's on the recorded inputs | L | `p5/tools` |
| T-04 | Offline bakes: sky file re-targeted and pre-filtered; tree impostors | opus | R-03, H-06 | `crates/tools/src/{envconv,impostors}.rs` | Reflections and far trees match the reference shots | M | `p2/bakes` |
| T-05 | CI: the `ci-changes.sh` path map for `crates/client/*`, `cargo test -p client-*` in the rust job, wasm lists, the `sizes` budget with its `twiggy` diff, the pages build with both clients ≤ 900 MB of the 1 GB cap, native `wasm-opt` under the `wasmopt.rs` rule, `check:clips` kept until T-03, pins re-taken, `check-chunks` removed at the switch; owner of any dependency added after A-01 | sonnet | A-01 | `.github/workflows/*`, `tools/ci-*.sh`, `tools/pins/pins.json` | `tools/ci-local.sh` steps for the new crates pass | M | `p5/ci` |
| T-06 | Parity and performance review: all shot sets compared, section 7's table filled, every knob of 3.1 checked on Low, a list of every difference | fable | P1 to P5 | `render-plan/parity.md`, `bench-results/three-after/` | The owner signs the table | M | `p5/review` |
| X-01 | The switch: Rust client at `/` on the Rust service worker, TS client at `/ts/` for one release | opus | T-06, A-08 | `web/index.html`, loaders, README, Credits, CHANGELOG | Pages deploy plays the Rust client by default. **Done 2026-12-05, released in v0.10.0** | S | `x/switch` |
| X-02 | Removal, without conditions: `web/src`, Svelte, Vite, PlayCanvas, onnxruntime-web, `@huggingface/tokenizers`, `@fontsource-variable/inter`, `meshoptimizer`, the Basis decoder, `isolation-sw.js`, `sim-wasm`, `sound-wasm`, `voice-wasm`, every npm dependency of the client, their CI steps and docs | opus | X-01 + one release | deletions | `git grep` finds no TypeScript client and no hand-written client JS; `web/package.json` holds only what the Playwright harnesses need; CI green. **Done 2026-12-07** (`web/package.json` keeps `gltf-validator` for `check-glb --validate`; the TS goldens stay as frozen fixtures in the crates) | M | `x/remove` |
| X-03 | Clean-room rewrite of everything ported from Babylon.js (the files in `BABYLON_PORTED`: math, image processing, particles, mesh parts, rig, birds, sky lighting, the fog/post/FXAA/spot/shadow-fade WGSL, orbit camera last), written from the textbook method without reading Babylon's; then the headers, `BABYLON_PORTED`, its test and the Credits line go. Queued by the owner 2026-12-07 | opus | X-02 | the listed files, `crates/tools/src/licenses.rs`, Credits | `git grep -i babylon` finds no ported code; goldens and pins re-taken where the output changed; the camera judged in play by the owner. **Done 2026-12-07** (every area written from its spec and the textbook method; the orbit camera's feel awaits the owner's judgment in play) | L | `x/clean-room` |
| X-04 | `feat/missing-items` (17 new things, content `how` manners, walk mode freer, the 75 mm kerb, the art rework, the review's use ratchets) merged into the Rust client: the TS client's share of it ported (client-scene clips and `MANNERS`, client-media sounds, client-game walk mode, the kerb), its web/ changes dropped | opus | X-03 | client-scene, client-media, client-audio, client-game, ll-tools review, CHANGELOG | the new things bought, placed, drawn and used in the Rust game; `tools/ci-local.sh` green. **Done 2026-12-07** | M | `x/clean-room` |

### 8.4 What runs in parallel

| Phase | Parallel streams (disjoint files) |
|---|---|
| W0 | Four worktrees `w0/a` to `w0/d`, one Haiku agent at a time in each, a layer at a time (layers 0 to 9 in `wave0.md`); the four branches are merged after each layer (no conflicts: one file a unit). Beside them: A-01, ML-01. |
| M0 | T-00 and A-01 first; A-01 → {A-02, A-05}; A-02 → {A-03, R-01}; R-01 → {R-02, R-03, D-01}; R-03 → H-01 (M0 stage); R-02 → R-04 (M0 stage) → R-05; T-01 with D-01. Spikes beside: ML-01 and AU-01 after A-01, U-01 after R-01. |
| P1 | Ports S-01, S-02, S-03 → S-04, S-10, S-12 beside renderer R-06 to R-12, R-21 and shaders H-02 to H-04; at most one agent per file set. |
| P2 | S-05 → {S-06, S-07} → S-09; S-08; R-13 to R-19; H-05 to H-08; T-04. |
| P3 | G-10 → {G-11, G-12}; U-02 → {U-03, U-04, U-05, U-06}; A-04, A-06; AU-02 → AU-03; ML-02, ML-03 → ML-04 → ML-05. Can start as soon as GATE-2 and GATE-4 are answered; ML-01b beside ML-02 and ML-03. |
| P4 | G-01; G-02 → {G-03, G-04}; G-05 → G-06 → G-07 → G-08 → G-09; G-13, G-14; U-07; R-20. The generator ports (G-02 to G-08) need nothing from the renderer and can start right after W0-M. |
| P5 | D-02, D-03, T-02 → A-08, T-03, T-05 in parallel; T-06 last. |

Wave-0 note: the five skeleton crates warn about unused dependencies until their modules are filled (cargo's manifest
lint); W0-M removes what stays unused.

---

## 9. Risks and owner decisions

### 9.1 Risks

| # | Risk | Sign | Answer |
|---|---|---|---|
| 1 | The look drifts: PlayCanvas's lit model has quirks the tuning leans on (1/π, double (1−F0), gamma-space mips, twice-linearised sky and fog) | Shot differences that are not noise | Reference shots first (H-01), per-feature diag views, an agreed pixel difference per set, the owner's eye on sheets before a wave closes. |
| 2 | wgpu on the web lacks async pipeline creation and `subgroups` (checked in 30.0.1), and `write_timestamp` panics there | R-03 and ML-01 at their start | One carried patch (OD-3), re-based at each wgpu bump, upstream PRs opened; timings only through the wrapper; nothing in the design needs multi-draw. |
| 3 | WebGPU on an `OffscreenCanvas` in a worker misbehaves in Safari or Firefox | GATE-1 | The same client runs on the main thread. |
| 4 | The interface is the largest piece (22.2k lines of components) and text quality at small sizes may not match | GATE-2 | Spike before any screen is ported; DOM fallback (OD-2). |
| 5 | Own model runtime slower than onnxruntime-web | GATE-3 | ML-01b's kernel order; never a JS runtime. At the switch the owner chooses between waiting and switching slower (OD-4). |
| 6 | World pins do not reproduce (a rounding, a sort, a map order, number text) | `classicWorlds` hashes differ | Wave-0 rules, `js` helpers, per-module golden tests before the big ports, hashes compared pass by pass (each pass has its own stream). |
| 7 | Haiku ports look right and are subtly wrong | Tests pass but goldens were made from the port, not the TS | Golden values only from `bun -e` on the TS with the command in a comment; W0-M reviews every unit; an L unit that fails twice goes to Sonnet. |
| 8 | One big wasm compiles slowly; first interaction suffers | `loading.mjs` | Shell shows at once; streaming compile; one compile shared by workers; compression and code cache checked in A-01; size levers in 1.6. |
| 9 | Two clients for months: a feature added to the TS client must be ported twice | Diverging behaviour | OD-9: features land in the TS client only as fixes once their area's package has started. |
| 10 | Bench numbers stop being comparable (draws become batches, a thread moves) | Reviewers compare unlike things | Schema version and a client column (T-01); frame time, GPU time and memory keep their meaning. |
| 11 | Disk fills with worktrees and target folders (it reached 95 % once) | `df` | One target folder per active worktree (a shared one makes parallel agents wait on cargo's lock), removed with the worktree at its merge; `df` checked before a phase starts. |
| 12 | Audio worklet: a memory grow or a JS call per command glitches; autoplay rules | AU-01 | No wasm-bindgen, fixed memory, one copy a quantum (1.2); GATE-4, with Web Audio nodes driven from Rust as the fallback. |
| 13 | The machine is busy (benches run on it) | Slow builds, skewed timings | Agents at `nice -n 19`, at most 4 background tasks each, no benches while another runs. |
| 14 | Draw commands do not fall: hundreds of distinct meshes × about 10 views, and Chrome validates each indirect draw | R-02's counts on the real mesh set at M0 | Merged templates, cluster pulling, per-region bundles; the target is set again from the measure. |
| 15 | Tint rejects WGSL that naga accepts (uniformity analysis) | A pipeline fails only in the browser | R-03's headless-Chrome step on every pipeline; the sampling rule of section 3. |
| 16 | The Rust service worker must register its handlers in the first evaluation, in three browsers | A-08 | Module inlined and compiled synchronously; today's script serves until A-08 passes (OD-17). |
| 17 | wasm memory only grows: one large parse sets a worker's size for good | `__memCensus` per worker | Streamed weights, one-off work in job workers, no mapped uploads. |
| 18 | M0 too large to prove anything soon | M0 slips | M0 cut to threads, sim link, GPU core and bench parity; the spikes and the shot matching run beside or after it (8.1). |

### 9.2 Owner decisions

| # | Decision | Recommended | Needed by |
|---|---|---|---|
| OD-1 | Default thread of the client | Worker, by GATE-1's numbers | end of M0 |
| OD-2 | If GATE-2 fails: DOM interface driven from Rust instead of our own | **Decided 2026-11-28: not needed.** GATE-2 accepted by the owner: own interface kept, its size (786 KB gzip + 303 KB font) accepted, 4K target changed to ≤ 0.2 ms over the empty pass | end of M0 |
| OD-3 | Carry a small wgpu patch (async pipeline creation, `subgroups` in the web feature map), re-based at each bump. There is no other way: a raw pipeline cannot be handed back to wgpu | **Decided 2026-11-28: yes** (the 7× cold-start win and the model kernels rest on it) | A-01 |
| OD-4 | Our model runtime still short of GATE-3's targets when the rest is at parity: switch with slower voices and model, or hold the switch. onnxruntime-web is not an option | Switch unless speech falls under real time; ML-01b goes on | X-01 |
| OD-5 | Require cross-origin isolation (no path without `SharedArrayBuffer`) | Yes | A-02 |
| OD-6 | World pins: reproduce to the bit, or re-pin once | Reproduce (it proves the port); re-pin only for a named cause | G-07 |
| OD-7 | "Draws" in bench results become indirect commands (batches); old rows stay as they are | Yes, with a schema version | T-01 |
| OD-8 | Tree impostors and the sky's pre-filter baked offline and shipped | Yes | T-04 |
| OD-9 | Feature policy on the TS client during the port | Fixes only in areas already being ported | W0 |
| OD-10 | Textures without a JS or C++ transcoder: (a) GPU-ready BC7/BC5 in KTX2 with zstd (`ruzstd`): no transcoder, fastest load, a larger download than today's 18 MB; (b) a Rust ETC1S → BC7 transcoder: same download, more code and load time | (a) if T-00's size measure fits the Pages budget and Safari exposes `texture-compression-bc`; else (b) | before R-04 |
| OD-11 | New dependencies and their licences against GPL-3.0-or-later: wgpu, bytemuck, taffy, cosmic-text, web-sys, js-sys, wasm-bindgen-futures, a path tessellator, an FFT, `meshopt-pure`, `ruzstd`, `regex-lite`, `tokenizers` (dev only), the wgpu fork; `indexmap` if many ports hand-roll ordered maps | Review each at its package's PR | each package |
| OD-12 | What Low means without WebGL2 (FXAA, lean targets, room-list lamps capped at 4 a room, no merged shadow meshes) | As written | R-10 |
| OD-13 | Browser promise in README and Credits: WebGPU required; which browsers are named | **Decided 2026-12-05: desktop Chrome, Edge, Brave and Firefox.** Safari and iOS are refused at start (Safari's WebGPU hung the Mac's GPU three times) | X-01 |
| OD-14 | How long the TS client stays at `/ts/` after the switch | One release | X-01 |
| OD-15 | A GPU on the self-hosted runner for a headless WebGPU smoke job | Yes if the runner has one (it would also be the first immediate-mode GPU to measure on); else local shots stay the guard | T-05 |
| OD-16 | Parallel Haiku agents in wave 0 | **Decided: Sonnet, 30 at once** (dependency-driven, one file a unit, no worktrees needed) | W0 |
| OD-17 | The service worker in Rust (`sw_main`, a generated script with the module inlined) in place of the 136 hand-written lines of `isolation-sw.js` | Yes: the final scope leaves no hand-written JS. If a browser refuses it, the owner grants the exception by name | A-08 |
| OD-18 | Clip and model hot reload on dev pages (today it follows `cargo art`) | Keep: `cargo serve` watches the files and posts a reload message | D-03 |
| OD-19 | A CPU path for the models. Shared wasm memory needs nightly, so it is either 2 to 3 sharded workers (each holds its rows of every weight matrix; activations through a `SharedArrayBuffer` mailbox with `Atomics.wait`) or none (GPU → paused; the "Runs on: CPU" setting goes) | By ML-01's single-thread number and how often the step-down fires today: sharded workers only if one thread is under 2× real time for speech and the step-down is in use | ML-02 |
| OD-20 | The tokenizer in the wasm: the `tokenizers` crate the owner named, or our own BPE over a binary table with `tokenizers` as the test oracle | Our own, unless the crate's wasm build is within 150 KB gzip of it and loads as fast | ML-03 |

---

## 10. Follow-ups for wave 1

Critique points that need a change to wave 0 or to the skeleton, which this plan does not touch (the reviser of
`wave0.md` may have taken them already; W0-M checks each), and measures put off on purpose.

| # | Follow-up | Owner |
|---|---|---|
| F-1 | Type cycles hidden from `depends_on`: `Routine`/`PlanView` (W0-006 ↔ W0-007), `FlooringSpec`/`PavingSpec` (W0-034 ↔ W0-047), `UseKind` (client-base needs it from client-worldgen: a crate cycle), `GenParams` (W0-100 needs W0-101). Declare each in the lower unit and re-export. | `wave0.md`, else W0-M |
| F-2 | Missing or impossible dependencies: W0-005 and W0-008 → W0-010; W0-043 → W0-015; `RendererDeps` out of W0-019; `OpenWorldDraft` for W0-035; `where_is` on the snapshot in W0-108; W0-094's range; `toLocaleString` in W0-116. | `wave0.md`, else W0-M |
| F-3 | Tests that need the merged content outside client-base: `sim-core` as a dev-dependency of worldgen, scene, media and logic, and `merged_content_for_tests()` behind a `test-content` feature. | skeleton |
| F-4 | `client_base::js`: `to_fixed` (ties as JS), `group_en_us`, `stringify` (`layoutHash` needs it), base 36; one helper for `SimPatch`'s `Option<Option<T>>` (null = cleared, missing = unchanged). | skeleton |
| F-5 | Goldens and orchestration: bit-exact only on pmath and plain arithmetic, within ulps elsewhere (Bun is JavaScriptCore, the `libm` crate is musl); the settings module needs a preload to import; "Done" pastes the `bun -e` command and its output hash. Units assigned to `w0/a` to `w0/d` by crate; `git add <own file>` only; a failed unit stays a stub; `clippy --lib --tests`; `rustfmt <own file>`; a target folder per worktree; W0-001 and the L units to Sonnet. The note under 8.4 on a "manifest lint" is wrong (cargo has no such default lint). | `wave0.md`, W0-M |
| F-6 | Size: derive only the serde direction used and parse with `from_slice`; `regex-lite` or a hand scanner in `talk_clean` (W0-102). | W0-M |
| F-7 | `MeshArrays` (W0-003) marked "replaced by transferred buffers in A-03". | W0-M |
| F-8 | Two-phase HZB occlusion against the last frame's depth, measured on Medium wide. | after R-02 |
| F-9 | Static vertex at 24 B (positions quantised to the mesh bounds), measured against the vertex-fetch share. | after R-04 |
| F-10 | A `relaxed-simd` build of `client-ml.wasm` chosen by `WebAssembly.validate`, only if OD-19 keeps a CPU path. | ML-01b |

## 11. Rejected critique points

| Point | Why not |
|---|---|
| `chromium-experimental-subgroup-matrix` in the wgpu patch (platform 2c) | Experimental: players do not have it. Same rule as multi-draw. |
| `basis.wasm` as a crutch from M0 to P2 (coverage 1, executability 1) | The texture loader would be written twice; OD-10 needs only a native size measure. |
| Pipelines made through raw web-sys behind a trait (GPU 4) | A raw pipeline cannot be handed back to wgpu. |
| A 4× depth pre-pass that the scene pass loads (GPU 3) | It stores a multisampled attachment, against GPU 2; no immediate-mode GPU is on hand to show a win (OD-15). |
| Compose folded into present on Low too (GPU 11) | FXAA needs the tone-mapped picture at scene size. |
| A 205-row tests table in this file (coverage 11) | It is `render-plan/tests.md` (T-00); the named gaps are in the acceptances. |
| Settings moved to IndexedDB (coverage 3) | Both clients share today's `localStorage` keys until the switch. |
| "Ship with voices off" as GATE-3's standing answer (coverage 1) | Not parity; the owner decides at the switch (OD-4). |
| An extra review package W0-M1 (executability 10) | A-03 does that review as its first step: it is those units' first user. |
| Package ids on every "Hard list" row (coverage 23) | Done for 6.1; the other rows restate rows above them. |
