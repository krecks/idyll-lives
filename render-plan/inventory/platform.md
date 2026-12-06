# Platform inventory: data path, Rust side, build, hosting, presets, ML GPU, CI

Scope: everything around the renderer that a Rust/wgpu/WebGPU-only render worker has to plug into or replace.
Tree: `feat/render-rs` = origin/main v0.9.0 (6ac1d3811). Paths are repo-relative. "WGL2" = a WebGL2-only branch, to be dropped.
Numbers are as found in comments and git log (M3 Pro unless said).

---

## 1. Sim worker (`web/src/core/sim.worker.ts`, 524 lines)

**Player sees:** the town lives at a fixed rate whatever the frame rate; commands show at once; super speed.

**How**
- Owns the sim wasm (`init` + `Game`), runs `runLoop(1000 / ticksPerSecond)` (sim.worker.ts:222, 278-358): 60 steps/s at speed 1 (`tickRates` snapshot.ts:202: 60 ticks/s, 75 ticks/game-min, drive scale 4).
- A step = `start_step()` (the speed's ticks) + at super speed `advance_more()` while under `SUPER_SHARE` 0.8 of the step's time (sim.worker.ts:46, 311-315) + `end_step()` (writes snapshot), then `publish()`.
- Backlog cap `MAX_BACKLOG_MS` 50: a stall is dropped, not burst (sim.worker.ts:40, 350). `soon()` MessageChannel self-post skips the 4 ms nested-timer clamp at super speed (sim.worker.ts:52-67, 354); measured before: 45 steps/s of 17 ms, busy 0.77 (sim.worker.ts:50).
- Publishes (sim.worker.ts:1-8): snapshot every step (SAB, zero alloc); UI JSON at 10 Hz (`UI_INTERVAL_MS` 100, :22, 319-323); world structure diff at most every 100 ms (`WORLD_INTERVAL_MS`, :29) but at once after a command, a new view, or when the snapshot names an object id the main thread has not had yet (`newestObjectUsed`, `sentObject`, :85-89, 392, 400, 418; protocol.ts:1534); lamps/curtains before the world (renderer builds with them, :401-414); items (food/dishes) on `items_version` change, rate-limited 100 ms (:420-425); stats once a second (stepsPerSecond, busy, wasm memory bytes; :331-347).
- `postWorld` (sim.worker.ts:434-460): `structure_update(lotChanged)` JSON (diff: `objectSplice`, `objectChanges`, `unset`; protocol.ts:883-889); `rooms_changed()` Uint16Array only when its fingerprint changed (megabytes on big worlds; cee6854b7 hashes in place); wall/low-wall/floor meshes (`build_mesh` kinds 0/1/2) only when lot version or viewed region changed and only after the main thread sent a `view` (whole big town = 34 MB of meshes, :92-96). All typed arrays are **transferred**, not copied (:446-459).
- `view` (focus lot tile rect: which lot's walls/floors are built) vs `watch` (camera stream rect: full-detail sim LOD, `sim_core::lod`; cars outside it drive through each other) are separate (:90-98, 462-474).
- Fixed-step playback for benches (`pace`/`advance`, :107-115, 176-180, 365-381; 15672e47d): clock stops, every ask publishes everything at once, UI every 6 ticks; renderer draws frames on demand (`drawFrame`, pacing `manual`).
- Failure model: panic hook → `__wasmPanic` (:117-120), any trap stops the game (`isTrap`, :497-499); 30 s start-stall timer, 8 s silence watchdog on the main side (bridge.ts:89, 97, 371-378). `fetchWasm` streams + reports progress, keeps the response URL so the browser caches compiled code (:225-245). Page may pass a pre-compiled `WebAssembly.Module` (bridge.ts:211, 235).

**Data inputs:** content JSON + town/lot/seed or save (protocol `init`), commands (JSON strings into `game.command`), view/watch rects from the renderer's camera (`setView`/`setWatch`, bridge.ts:267-275).

**Optimizations:** zero-alloc snapshot via SAB; diffed structure; rooms/meshes only on change; transfers; rate-limits; super-speed fill loop; `hidden` car list kept to avoid per-write allocation (lib.rs:115-117, 3646d7644).

**Hard for the new renderer**
- Structure crosses as JSON → `JSON.parse` in the worker → structured clone to main (twice the work for big worlds). A render worker would want the sim worker to post straight to it (MessagePort) — but main also needs the world (UI, Build mode, game logic). Meshes (`world.meshes`) are read only by `render/` → can be transferred straight to the render worker.
- Only one transfer target per message: meshes/rooms must pick main or render worker.

## 2. Snapshot format (sim-core `crates/sim-core/src/snapshot.rs`, `snapshot/write.rs`, `snapshot/ways.rs`; web `web/src/core/snapshot.ts`)

**What:** one flat `f32` buffer per step, layout defined only in Rust and fetched as JSON (`snapshot_layout()`, lib.rs:345-348; snapshot.rs:1-4). `readLayout` fills defaults and refuses more rows than the renderer has (`MAX_CHARACTERS` 1024, snapshot.ts:164-182).

**Layout** (snapshot.rs:10-31): header 12 floats (tick, day, minute, speed, simCount, structureVersion, rate, majorEvent, itemsVersion, staffCount, carCount, lightCount; snapshot.rs:35-62) | characters `(MAX_SIMS 768 + MAX_STAFF 256) × SIM_STRIDE 36` (world/sim.rs:10, staff.rs:40) | cars `MAX_CARS 384 × 8` (cars/mod.rs:120; shown 0/1/2, x, z, yaw, door bits, kind household/taxi, trail index, trail len; snapshot.rs:88-108) | signal heads `512 × 5` (shown, x, z, yaw, state red/amber/green/walk; :69-81) | car trails `TRAIL_POINTS 4096 × 4` (t, x, z, yaw; ways.rs:1-18: poses tick by tick so cars at super speed follow bends, not chords).
`CAPACITY` = 58,892 floats = **235,568 B a slot**. Character row fields (snapshot.ts:92-153): id, x, z, yaw, pose (stand/sit/lie), moving, social, outcome, partner, anim, emotion, role, away, object, action, mood, thought, thoughtSubject, height (storeys, fractional on stairs), objectDef, interaction, held, recipe, call, wayX/Z, aheadX/Z (1.5 m look-ahead), carry, progress, plate, shuts, ride, parkX/Z/Yaw. Coordinates: `z` is in lot rows across storeys (storey k = rows `k*storeyDepth..`, basement block; protocol.ts:897-910).

**SAB channel** (snapshot.ts:222-299): triple buffer, 16 B shared header + 3 slots of (16 B step header + floats) = 706,768 B. Writer and reader each own a slot, swap with the waiting one via `Atomics.exchange` and a `FRESH` bit; seqlock rejected as unsafe on ARM (snapshot.ts:227-229). Writer copies the whole capacity every step (`slot.data.set(src)`, :270) = ~14 MB/s at 60 steps/s; reader copies the whole slot once per frame (:295).
**Fallback without SAB** (not cross-origin isolated): `view.slice()` posted + transferred every step (sim.worker.ts:395-398); main keeps the newest only (bridge.ts:571-575).
**Rust side:** snapshot is a `Box<[f32]>` that never moves (`snapshot_ptr`/`snapshot_len`, lib.rs:192-201); the JS view must be recreated after any call (memory growth detaches it; sim.worker.ts:387-391).

**Hard / design notes**
- The triple buffer is **single-reader**. Today main is the reader; main still needs snapshots after the move (voices `voice/index.ts:239`, world sound, bubbles, director, walk mode, `bridge.latest()` in game/session.ts and game/walk.ts). A render worker = a second reader → second SAB (writer writes twice), or an N-slot ring with step stamps.
- Sim wasm memory is **not shared**: plain `WebAssembly.Memory`, JS copies into the SAB. Truly shared wasm memory needs `+atomics,+bulk-memory` and std rebuilt (`-Zbuild-std`, nightly), against the stable pin `rust-toolchain.toml` 1.100.0. Cheap path that exists: `GPUQueue.writeBuffer` accepts SAB-backed views (`AllowSharedBufferSource`), so a slot can go SAB → GPU storage buffer with no wasm copy (the reader still holds its slot during the call).
- Copies could shrink to used rows only (`simCount`, `staffCount`, `carCount`, `lightCount`, trail len) instead of full capacity.

## 3. SimBridge (`web/src/core/bridge.ts`, 647 lines)

**Player sees:** smooth motion at any frame rate, no stutter when timers jitter.

**How**
- `sync(now)` once per frame (bridge.ts:466-501): `deliver()` queued world/items/lamps/curtains (once a frame, or 100 ms later with no frames: `DELIVER_LATE_MS`, :95, 541-567; lamps and curtains before the world), read newest snapshot into `scratch`, rotate `prev2/prev/curr`; a republished same-step snapshot (after a command) replaces `curr` in place (:472-478).
- Frame clock (:118-125, 494-500): snapshot of step n is due at `clockBase + n*stepMs`; follows the average arrival rhythm with gain `clockGain` (5 % per 50 ms of steps, :62-77), resets past 100 ms off. Counts steps, not snapshots, so missed snapshots don't lag it.
- `frame(now)` (:504-530) → `FrameState {prev, curr, alpha, steps, layout, now}` (:48-57): draws **one step behind** the sim; if the newest came early, interpolates `prev2→prev`; alpha may extrapolate up to `1 + 15 ms/stepMs` (`maxAlpha`, :71, 79-82). Paced mode: alpha 1, newest as is (:506-513).
- `mergeWorld` (:17-35): shown world is never mutated; unchanged parts keep identity, so consumers diff by reference. A world built for an older `view` seq waits (:137-139, 563).
- Requests by id with 15 s timeout (save, social options, events, blueprint, shapeLand, waterMask, advance; :287-352). Fatal/cleanup paths (:380-394).
- Session wiring: `renderer.run(onFrame, onView)` → `bridge.sync(now)`, `bridge.frame(now)`, `renderer.update(frame)`, then voices/worldSound/director (game/session.ts:2196-2230); `bridge.onWorld → renderer.setWorld(w, view)` (async, perf span, bench tiling; game/session.ts:1471-1581); `onItems/onLamps/onCurtains → renderer.setItems/setLampsOff/setCurtainsShut` (session.ts:1410-1418).

**Allocation-free per frame** (bridge.ts:1-4): buffers swapped, `frameState` reused.

**Hard for a render worker:** the clock and interpolation must run where frames are drawn (the render worker's rAF); main needs its own (cheaper) view for UI/sound. The Renderer interface (`render/types.ts`) has many **synchronous** queries the UI calls every frame or on input: `pick` :542, `buildingAt` :548, `pickPlane` :553, `project` :555, `simSpot` :557, `heightAt` :559, `simHead` :561, `gust` :563, `simStride` :565, `birds` :567, `doorSounds` :571, `handleAt` :602, `pickOnWall` :608, `objectBox` :610, `cameraPose` :690, `stats` :648, `objectClips/Motions/Points` :458-462. Over a worker boundary these become async or need a CPU mirror on main (camera matrices, heights, character heads, pick data).

## 4. sim-wasm (`crates/sim-wasm/src/lib.rs`, 577 lines; Cargo.toml `cdylib`, `wasm-bindgen = "=0.2.130"`)

- Thin layer, no logic (lib.rs:1). Refuses to build without SIMD (`compile_error!` if not `simd128`, lib.rs:3-8; flag from `.cargo/config.toml:4`, which an env `RUSTFLAGS` would replace).
- Panic hook passes message to `__wasmPanic` before the abort trap (lib.rs:16-40); after a panic `save()` refuses (lib.rs:151-158).
- API: `new`/`fromSave` (+ `LoadError.kind` tooNew/tooOld/corrupt/failed), `start_step/advance_more/end_step`, `snapshot_ptr/len`, `command(json)`, `ui_update`, `structure_update(lot)`, `rooms_changed() -> Option<Vec<u16>>`, `items/lamps_off/curtains_shut` + versions, `set_view/clear_view/set_watch/clear_watch`, `build_mesh(kind, rect) -> MeshBuffers` with `take_positions/normals/uvs/indices` (moves Vec out once; lib.rs:354-418), `snapshot_layout`, `catalog`, `events`, `social_options`, `blueprint`, `water_mask`, `seed`, `debugPanic`.
- Everything but the snapshot and meshes/rooms is **JSON strings** (serde); serde+serde_json = 28 % of the sim wasm's code (memory note 2026-11-25).
- `sim_core::mesh` (crates/sim-core/src/mesh.rs:1-11): plain arrays "any renderer can upload directly"; wall thickness 0.14, height 2.8, low walls 0.35, door 2.1; materials are the renderer's job. Positions/normals/uvs f32, indices u32, non-interleaved.

## 5. Cargo workspace, profiles, toolchain

- `Cargo.toml`: resolver 3, edition 2024, version 0.9.0 shared; 15 members incl. 6 art family crates.
- `[profile.release]` opt-level 3, **fat LTO**, codegen-units 1, `panic = "abort"` (Cargo.toml:19-23) — used by every wasm. `[profile.dev]` opt-level 1 (tests). `[profile.tools]` release minus LTO, cgu 16, incremental, overflow-checks, unwind (Cargo.toml:29-37); art families opt-level 1 (Cargo.toml:41-52).
- Measured (memory note 2026-11-25, M3 Pro under load): sim-wasm rebuild after one sim-core edit fat LTO 113 s, thin+cgu16 28 s, no LTO 22 s; sim wasm after wasm-opt 4.43 MB (1.17 MB brotli) fat, 4.17 MB no-LTO, 4.81 MB thin. Run speed without fat LTO not measured.
- `rust-toolchain.toml`: 1.100.0, wasm32-unknown-unknown, clippy+rustfmt; **no 1.97.0** (miscompile on x86-64). Clippy `-D warnings` gates releases.
- `.cargo/config.toml`: `+simd128` for wasm32; cargo aliases for every tool (`art`, `assets`, `characters`, `check-chunks`, `check-glb`, `envconv`, `decoders`, `wasm-opt`, `pins`, `shots`, `tex`, ...), most in the `tools` profile.
- **wasm-bindgen pin** `=0.2.130` in sim-wasm, sound-wasm, voice-wasm Cargo.toml:13-14, Cargo.lock:1073; CLI pinned to match in ci.yml:217 and pages.yml:64 ("Must match the wasm-bindgen crate version in Cargo.lock"). Policy (owner): bump the project, not the CLI. A wgpu/web-sys/js-sys stack must resolve against this exact pin (or the pin is bumped everywhere at once).

## 6. wasm package cache (`tools/wasm-cache.sh`, 93 lines)

- `bun run wasm|sound|voice:wasm` (web/package.json:8, 17, 20) → `cargo build -p <crate> --target wasm32-unknown-unknown --release --locked` + `wasm-bindgen --target web --out-dir` (wasm-cache.sh:32-35) into `web/src/core/wasm-pkg`, `web/src/audio/wasm-pkg`, `web/src/voice/wasm-pkg`.
- Key = sha256 of git trees + diffs + untracked files of the crate inputs, workspace Cargo files, `.cargo`, toolchain, `rustc -V`, `wasm-bindgen -V`, the script (wasm-cache.sh:44-55); kept in `~/.cache/idyll-lives/wasm-pkg/<pkg>/<key>`, shared by worktrees, mkdir lock with stale-pid takeover (:65-77), newest 12 kept (~5 MB each, :92-93). 0.2 s instead of 80 s for the sim on a hit (8593d11e2). CI (`$CI`) builds uncached unless `LL_WASM_CACHE=1` (:37-40).
- Package list is a hard-coded `case` (sim|sound|voice, :22-27): a render crate needs its own entry, inputs (its crate + any shared crates), a package.json script, and the dev/build chains (`dev`/`build` scripts, web/package.json:9-10).

## 7. Vite build (`web/vite.config.ts`, 591 lines)

- Dev/preview send COOP `same-origin` + COEP `require-corp` (vite.config.ts:10-16, 575, 577).
- Worktree support: linked `node_modules`, own `.vite-cache` (:18-31, 575-576).
- Build id = commit (CI) or commit+time (:35-50), injected as `__BUILD_ID__` etc. (:574).
- Dev-only endpoints: debug reports, test states, bench results, dev play log (`/__debug/*`, :111-219); model watch + `/__debug/gate` running `cargo check-glb` for the inspector (:66-109).
- `optimizedAssets` (:221-275): runs `cargo assets` at buildStart, copies `.assets/out` into `dist/assets`, deletes sources that have compressed copies. `LL_ASSETS=source` skips.
- `releaseWasm` (:287-310): after bundling, `cargo wasm-opt` on `dist/assets/(sim|voice|sound)_wasm_bg-*.wasm` (regex :305; fails if no sim). A render wasm must be added to this regex.
- `earlyEnvironment` (:312-342): inline script fetches the sky env (`.pcenv`, 0.3 MB) with the page, handed over as `self.__skyEnv` (preload avoided: under the isolation SW Chrome would download twice). Format is PlayCanvas-specific (see §9).
- `minifiedManifests` (:344-365): manifests 1.46 MB → 0.59 MB.
- `dataHashes` (:367-405): 12-hex sha256 per shipped data file → `?h=<hash>` URLs (src/assets/build.ts) for cross-release caching.
- `dataBundle` (:407-449): `bundle.json` = content/base.json + includes, houses, housegen, manifests + packs, optimized index (all minified) + `hashes` + `built` list for the SW sweep.
- `isolationWorker` (:459-487): stamps build id into `isolation-sw.js`, fails if a public file looks like a hashed build file.
- Bench build `VITE_BENCH=1` drops `llm/`, `voice/` (290 MB) (:489-515). Licences via `cargo licenses` over bundled npm packages (:517-569).
- Workers built as ES modules (`worker.format: 'es'`, :578); `optimizeDeps` pre-includes `onnxruntime-web/wasm|webgpu` (:579-581). PlayCanvas in its own chunk for cache longevity; chunk warn 2 MB (:582-590) — drop with PlayCanvas.

## 8. Service worker and hosting (`web/public/isolation-sw.js`, 136 lines; `web/index.html:8-29`)

**Question: can GitHub Pages send COOP/COEP?** No: Pages serves no custom headers (Pages also caps browser caching at 10 min, isolation-sw.js:8-9). **Workaround already in place:** a service worker re-wraps every same-origin response with COOP `same-origin`, COEP `require-corp`, CORP `same-origin` (isolation-sw.js:128-136); cross-origin requests are left alone (must be CORS: Hugging Face model downloads, isolation-sw.js:22-23, 60-62).
- Bootstrap: index.html registers the SW only when not isolated, then reloads **once** (sessionStorage flag) when it takes control; if still not isolated (private windows, SW disabled) the game runs without SAB (postMessage snapshot path, §2).
- Also a cache: hashed build files and `?h=` data in one cross-build cache `littlelives-data`, swept against each build's `bundle.json` (`built`, `hashes`) once per SW start (isolation-sw.js:30-40, 67-126); `?v=<build>` data in a per-build cache deleted on activate (:42-54). Skips range requests, `no-store`, `only-if-cached` cross-origin (:58-59, 72). ORT and voice wasm cached by their own workers (`KEPT_ELSEWHERE`, :39-40).
- `crossOriginIsolated` is needed for: SAB snapshots, ORT CPU threads (ml/ort.ts:54), `measureUserAgentSpecificMemory` (voice/bench.ts:106), finer `performance.now()`. Not needed for WebGPU or OffscreenCanvas.
- New renderer: if SAB becomes mandatory (shared render data), the non-isolated case must still run or be refused clearly; COEP `credentialless` is an alternative to `require-corp` worth checking per browser. New wasm files are cached automatically if named `<name>-<8 char hash>.wasm` (`HASHED` regex, isolation-sw.js:38).

## 9. Asset outputs for the renderer (crates/art, crates/artkit, crates/tools)

| Output | Producer | Format | Notes for wgpu |
|---|---|---|---|
| Item models `web/public/assets/models/<family>/<id>.glb` (843 files, 101 MB source) | `cargo art` on `artkit` (crates/art/README.md; deterministic bytes, `libm` software maths: artkit/Cargo.toml) | glTF binary, +Y up, a node per part (name + pivot origin), a primitive per material: POSITION, NORMAL, TEXCOORD_0 only where textured, **COLOR_0 = baked shading** (32-level grey), materials = name + base colour, clips as animations from 0 s, a key a frame (artkit/src/glb/mod.rs:1-4) | Renderer resolves materials by name via manifest finishes; parts animate as rigid nodes (moving parts); game bakes each node's place into vertices |
| Shipped models (prod) | `cargo assets` (crates/tools/src/assets.rs:1-20, assets/model/mod.rs) | `KHR_mesh_quantization` (pos 14-bit of box, normals 10, uv 12, COLOR_0 8-bit; foliage keeps float pos) + `EXT_meshopt_compression` (vertex codec v0) + extra child node holding quantisation offset/scale | Need a meshopt decoder (today npm `meshoptimizer/decoder` on JS workers, render/pc/loaders.ts:1-20) or the Rust `meshopt` crate in wasm; dequantise on GPU |
| Textures (105 files, 18 MB) | `cargo tex` sources; `cargo assets` → KTX2 Basis ETC1S + mips, wrap (assets/texture.rs:1-57); roles colour (sRGB encoded, loaded linear and decoded in shader), normal, `arm` (AO/rough/metal) | KTX2/Basis | Needs a Basis transcoder to BC7/ETC2/ASTC (today PlayCanvas's `basis.wasm` in `public/decoders/basis`, fetched by `cargo decoders`, crates/tools/src/decoders.rs:1-10); `textures/sky/clouds.png` skipped (flipped on upload, assets.rs SKIP) |
| Characters `assets/characters/*.bin` + `rig.json` v5 (11 MB, gzip in prod) | `cargo characters` (crates/tools/src/characters/write.rs:1-14; docs/characters-format.md) | per part: pos f32x3, normals i16x4, joints u8x4, weights u8x4 (sum 255), fields i16x4, tone i16x4, indices u16; sparse face morphs (u16 slots, i16x4 pos deltas, i8x4 normal deltas); per life stage i16 pos deltas + i8 normals; hd variants; no UVs | Already GPU-friendly packed ints; triangles flipped for the game's **left-handed** space (write.rs:13-14) |
| Sky IBL `assets/env/belfast_open_field.pcenv` (0.3 MB) | `cargo envconv` (crates/tools/src/envconv.rs) | PlayCanvas-specific: 256² cube faces (Babylon nearest-texel resample) + Babylon-style SH irradiance (deliberately not true SH: look calibrated on it), z-mirror and 0.35π yaw baked in; PlayCanvas builds its env atlas from the faces at run time | Must be re-targeted: prefiltered cube/atlas + SH in a format the new renderer reads; keep the Babylon-calibrated irradiance |
| Manifest `assets/manifest.json` (290 entries: 184 icons, 58 materials, 40 models, 6 palettes, env, image) + packs | hand/`cargo art` pack writer (crates/tools/src/art.rs) | JSON, minified in build | Material finishes (sheen, clearcoat, foliage, leaf cards) defined here |
| Lot meshes (runtime) | sim-core `mesh.rs` via sim-wasm | f32 pos/normal/uv + u32 idx, transferred | §4 |
| Land / roads / grass (runtime) | `render/shared/renderData.worker.ts` (LazyWorker, core/lazyWorker.ts) | typed arrays (grass field, terrain heights/colours, baked land, road mesh) | Already off-thread; could live in the render worker |

World convention: Babylon's left-handed space drawn by PlayCanvas under a z-mirrored root (`render/pc/space.ts`, envconv.rs doc). A native renderer can pick its own handedness but every baked asset (characters' winding, env cube) assumes this.

## 10. Graphics presets (`web/src/render/quality.ts`, 258 lines) and settings

Medium = intended look and default; High = Medium + sharper sun shadows, 4 shadowed lamps, 2 mirrors; Low = heavier trims (quality.ts:1-13). Table at quality.ts:249-253. Costs measured on Medium, M3 Pro 1080p WebGPU, `?bench=village`.

| Knob (line) | Low | Med | High | What it costs / does |
|---|---|---|---|---|
| shadowMapSize :26 | 1024 | 2048 | 4096 | 1.2 ms day / 1.5 ms night at 2048 (pre-0.2.0); casters culled to map |
| shadowRate :36 | 15 | 30 | 30 | Hz of sun-map redraw for poses; 0 = every change (−22 fps); with characterShadows a cached static map (+16 MB @2048, 64 MB @4096) + residents drawn over it |
| msaaSamples :43 | 1 (FXAA) | 4 | 4 | 3.0 ms of 10.6 ms; ~100 MB/frame traffic at 1080p; WebGPU has only 1 and 4 |
| webglMsaaSamples :49 | 1 | 4 | 4 | **WGL2 only**, drop |
| anisotropy :54 | 4 | 8 | 8 | floors, walls, roads, ground |
| clusteredLamps :60 | false | true | true | up to 32 lamps; 4.3 ms at night WebGPU; dark lamps left out of the cluster; false = 4 nearest the biggest rooms (forward lights on WGL2) |
| lampShadows :70 / lampShadowRate :72 | 0 / 15 | 2 / 15 | 4 / 30 | 1024² tiles of a 2048 atlas (16 MB); redraw only on caster change; none 4.00 ms/515 draws, 2 lamps 4.26/526, 4 lamps 4.72/530 |
| mirrors :79 / mirrorScale :85 / mirrorRate :95 | 1 / 0.4 / 10 | 1 / 0.5 / 10 | 2 / 0.75 / 0 | reflection draws only what's visible through glass (67 draws vs 437); target exists while reflecting + 10 s; +7/25/50 MB; ≤12 Hz for small glass |
| lightingStep :101 | 10 | 0.5 | 0.5 | game minutes between lighting updates at speed ≥3; speed 5 at 20 updates/s: CPU p95 4.7-6 ms vs 0.3-0.4 |
| lawnDensity :107 | 0.5 | 1 | 1 | flower share; <1 drops daisy drifts (0.07-0.08 ms) |
| grass :113 | r45 d0.5 nearest1 | r60 d1 0 | r90 d1 0 | blade radius, density, LOD (1 drops curved 3-seg blades) |
| woodsCell :121 | 100 | 0 | 0 | woods in squares vs 8 sectors; Low WGL2 1.79→1.21 M tris −0.3 ms; +446 meshes to cull, +0.2 ms CPU |
| landscapeShadows :127 | false | true | true | woods cast; Low: −0.29 M tris, −6 shadow draws, −0.5 ms |
| streetShadows :134 | false | true | true | neighbours/street cast |
| characterShadows :139 | false | true | true | −38 shadow draws |
| mergedObjectShadows :145 | true | false | false | furniture casts from one merged mesh (1 draw vs ~100); incompatible with lampShadows |
| streetLod :147 | 1 | 0 | 0 | far model versions on street |
| holdStillFrames :153 | true | true | true | menus' town drawn once and held (`pc/heldFrames.ts`); `?snapshot=0` |
| ambientRange :163 | 0 | 40 | 60 | m within which idle clips play; 94 at once 0.09 ms CPU |
| birds :174 | 6/18 m | 24/35 m | 40/50 m | ≤25 draws; only changed poses/parts uploaded |
| residentRadius :180 | 90 | 140 | 200 | outdoor residents drawn within; posed less past `FAR_POSE_DISTANCE` |
| openWorld :186, :221-247 | stream .7, farCull 450, woodsFar 400, woodsCell 128, flowersFar 120, tiles [150,350], far 1800 | stream 1, 650, 560, 256, 170, [200,460], 2600 | = Med | stream radius share (also sim full-detail area), far-house cull, woods/flowers far, ground tile LOD rings, far plane (haze covers >600 m) |
| leanTargets :193 | true | false | false | RG11B10 scene + 8-bit FXAA input (half the bytes) |
| contactShading :201 | false | true | true | half-res SSAO + an extra depth prepass; `?diag=noao` |
| cloudShadows :207 | false | true | true | one tex read in sun lighting; Low WGL2 2.58→2.65 ms; `?diag=noclouds` |
| finishLayers :217 | false | true | true | sheen/clearcoat second lobe; within noise; `?diag=nolayers` |

URL overrides (`settings.svelte.ts:336-347`): `?quality=`, `?snapshot=0`, `?shadowrate=`, `?woodscell=`, `?lampshadows=` (≤4), `?msaa=1|2|4` (2 → 4 on WebGPU).
Settings that reach the renderer (settings.svelte.ts:9-90; render/types.ts:207-220): `graphics` (restart), `renderer: 'auto'|'webgl'` (restart; **WGL2 only**, drop; also SettingsPanel.svelte:371-377, MainMenu.svelte:13-15, 71), `shading: classic|soft` (live; `pc/shaders/softLook.ts`), `resolution` 720/1080/1440/2160 lines, never above the screen's, scale = lines / canvas height (`render/shared/resolution.ts`), devicePixelRatio watched; `fpsCap` (default 60, 0 = none) paced in whole refreshes (`render/shared/pacing.ts`: divisor = ceil(hz / (cap·1.25·1.02)); 60 → 72 on 144 Hz), frames on demand for benches; `reducedMotion`, `cameraSensitivity`.

## 11. Device creation and WebGL2 fallback (`web/src/render/pc/device.ts`, `render/shared/gpu.ts`)

- `createDevice`: WebGPU if an adapter exists and no earlier WebGPU failure this session, else WebGL2; `powerPreference: 'high-performance'`; canvas never multisampled (only the final pass draws to it); `maxPixelRatio = 1` (resolution is the renderer's) (device.ts:26-44). A failed WebGPU start is remembered (`noteWebGpuFailed`, gpu.ts) — **WGL2 only**, drop; the new path needs a clear "WebGPU required" screen instead.
- Texture sources released after upload (bitmaps invisible to memory counters; device.ts:46-80); device loss = crash screen.
- **Several devices per page today:** game (PlayCanvasRenderer.ts:889), item/stage previews (`render/preview/itemScene.ts:61`), preview studio for portraits/creator (`render/preview/studio.ts:140`, transparent, multisampled), dev pages (`debug/pcmaterials.ts:32`, `pcStage.ts:78`, `pcload.ts:17`). Previews draw into DOM canvases (thumbnails, turntables, stage, portraits, wardrobe: render/types.ts:866-924). In a render worker: one `GPUDevice` can drive many canvases (`transferControlToOffscreen` each) or render to textures and ship `ImageBitmap`s back.
- README promises desktop Chrome, Edge, Brave, Safari on WebGPU; others use WGL2 (README.md:3-5) — that promise changes.

## 12. Voice and LLM on the GPU (`web/src/ml/*`, `voice/*`, `llm/*`)

- onnxruntime-web 1.31.1 (web/package.json:37), WebGPU EP or WASM EP, each in **its own worker with its own WebGPU device** (ml/schedule.svelte.ts:1-11; ml/ort.ts:1-76; workers voice/service.svelte.ts:191, llm/service.svelte.ts:134). `powerPreference 'high-performance'` to land on the same discrete GPU as the game (ort.ts:59-60). CPU threads `min(2, cores-3)` only when isolated (ort.ts:44-55). Outputs may stay on GPU (`gpu-buffer`, llm/generate.ts:25, ort.ts:69-75).
- Models: LFM2.5-350M q4 (LLM), Supertonic 3 int8 TTS (voice GPU memory 396 → 131 MB via 8-bit MatMulNBits; memory notes). Models are 290 MB of `public/` (vite.config.ts:489-496).
- Contention control (ml/schedule.svelte.ts): models start only after boot; `holdInference` while a game loads, a scene builds, the town streams (game/session.ts:216, 1587, 2348); `inferenceSlot`: one GPU job at a time across voice + LLM. Voices watch frame time: >50 ms frames in >10 % of frames while speaking (window 120) → step down to CPU, then pause for the session (voice/index.ts:50-60, 347-405; `BusyShare` voice/busyShare.ts).
- **Device sharing constraints:** a `GPUDevice` can't be shared across workers; ORT creates its own (it can accept an external device via `env.webgpu.device`, but only in its own worker/realm). So the renderer and ORT stay on **separate devices on the same adapter**: separate memory budgets, no cross-device buffer sharing, no priority control in WebGPU; the browser's GPU process interleaves queues. The renderer's GPU memory must leave room for ~130 MB+ of voice and the LLM. Keep the hold/slot scheduler and frame-time feedback; the new renderer must keep reporting frame time to it (it reads `FrameState.now` deltas on main today).

## 13. CI and local checks (`.github/workflows/ci.yml`, `pages.yml`, `tools/ci-local.sh`, `tools/ci-changes.sh`)

- ci.yml (382 lines): 4 gated jobs on the self-hosted runner `[self-hosted, Linux, X64]` (tools/ci-runner.sh): rust (fmt, clippy -D warnings, sim tests, sim-wasm tests, tickbench), generated houses/worlds (tags + manual only, 12-20 min), web (clip check, `bun run sound`, `bun run test` engine-neutral renderer tests; slow tests on tags), tools (tool tests, pins, **`check-chunks`: PlayCanvas shader chunk anchors in `tools/render/chunks.json` — dropped with PlayCanvas**, sizes, uses, models via Khronos validator, built-world gate, `cargo art --all --check`). `changes` job maps paths to jobs (ci-changes.sh) and skips jobs whose input hash passed before; `test` is the required check (ci.yml:1-42).
- **No GPU in CI**: nothing renders in CI; renderer tests are engine-neutral Bun tests. Visual/perf checks are local only (tools/bench: Playwright Chromium with `--enable-unsafe-webgpu --enable-webgpu-developer-features`, Metal ANGLE on macOS, no-vsync throughput mode; tools/bench/lib/browser.mjs:36-49; `?bench=`, `?gpustats` GPU timestamps, `render.mjs --shots/--compare`, `play.mjs` look sheets, `gameplay.mjs` memory/CPU). The bench matrix iterates preset × **backend** (webgpu/webgl): the webgl axis goes.
- pages.yml (251 lines, GitHub runner, tags or manual): toolchain + wasm-bindgen-cli 0.2.130, caches for `.assets/cache`, wasm-opt results, model downloads; `bun run wasm/sound/voice/llm`; voice tests; `check:voice`, `check` (svelte-check/tsc), `lint`; `vite build --base=/<repo>/` while a parallel `cargo wasm-opt --names` makes symbolised copies (187 + 152 s sequential before, pages.yml:143-163), uploaded as artifact; site ≤ 900 MB of Pages' 1 GB (pages.yml:165-172); deploy waits for CI green on the same commit.
- ci-local.sh steps (ci-local.sh:22-29, 42-107): pins fmt clippy sim generated clips web tools chunks sizes uses models built art types; `types` builds all three wasm packages then `check` + `lint`.
- A render crate touches: clippy/fmt (automatic, workspace), wasm-cache case, `types` step's wasm list (ci-local.sh:102), pages.yml wasm build + names step (pages.yml:124-131, 153-157), vite `releaseWasm` regex, ci-changes.sh map (`crates/*` → rust tools; web job reads only sound wasm), `wasmopt.rs` feature list (crates/tools/src/wasmopt.rs:7-11, 25: never `-tnh`/`-iit` with panic=abort). wasm-opt via binaryen.js 132 is slow (sim ~48 s stated, measured up to 13 min on a loaded machine; native wasm-opt fix exists only on local feat/missing-items, not on main).

## 14. WebGL2-only branches in this area (drop)

`settings.renderer = 'webgl'` + Troubleshooting UI + main menu badge; `?renderer=webgl`; `webGpuFailed`/`noteWebGpuFailed` session fallback; `webglMsaaSamples` and `?msaa=2`; `clusteredLamps: false` forward-lights path (WebGPU has only clustered); `destroyApp`'s `WEBGL_lose_context` (device.ts:120-124); bench `backend` axis; README/Credits wording.

## 15. What is hard to rebuild on raw wgpu (this area)

1. Second snapshot reader (render worker) on a single-reader triple buffer; or SAB → `writeBuffer` direct upload.
2. No shared wasm memory on stable Rust: sim ↔ render sharing goes through SABs and JS copies unless the toolchain moves to nightly `build-std`.
3. ~20 synchronous Renderer queries used by UI/input on main (pick, project, heights, heads, strides, birds, door sounds, boxes, camera pose) once rendering lives in a worker.
4. World structure is JSON parsed in the sim worker, cloned to main; meshes/rooms transfer to one target only. Needs a sim → render MessagePort and a split of who gets what.
5. Decoders: Basis (KTX2 ETC1S → BC7/ETC2/ASTC) and meshopt in the render wasm or a worker; quantised attributes dequantised in shaders.
6. `.pcenv` sky lighting is PlayCanvas's format with Babylon-calibrated SH: re-export from `cargo envconv` for the new renderer without changing the look.
7. wasm-bindgen `=0.2.130` pin across three crates and two CI installs; wgpu's web-sys/js-sys must fit it.
8. Multiple canvases (game + previews/portraits/stages + dev pages) from one worker device.
9. GPU co-tenancy with ORT (separate devices, ~130 MB+ voice, LLM), frame-time feedback loop to the voice scheduler.
10. Pages can't send COOP/COEP: everything SAB-based depends on the SW reload trick; the no-SW case must still work or be refused.
11. CI has no GPU: correctness of the new renderer is guarded only by local bench shots; consider a headless WebGPU smoke job on the self-hosted runner (needs a GPU there).
12. Release LTO cost (fat LTO 113 s per sim edit) will apply to a large wgpu render crate too; consider per-crate profile overrides for dev builds.
