# Inventory: the rest of the app (persistence, settings, content, core, engine-free render code, debug, tests, build, hosting, loading)

Scope: `web/src/persistence`, `web/src/settings`, `web/src/content`, `web/src/assets` (data plumbing they all use), `web/src/core`,
`web/src/render/shared` + `web/src/render/*.ts`, `web/src/debug`, `web/tests`, the Vite build, the service worker, `web/public`,
and how a pure-Rust client is loaded and served. Tree `feat/render-rs` = origin/main v0.9.0. Paths are relative to `web/src/`
unless they start with `web/`, `crates/` or `tools/`.
Overlap: the sim worker, snapshot SAB, SimBridge, sim-wasm API, Vite plugins and the isolation SW are mapped in detail in
`platform.md` §1-8; the bench page, `__bench`, dev pages on PlayCanvas in `tools.md` §12-14. This file only adds what those lack
and says what each piece becomes in Rust.
Tags: **PURE** = no DOM/Svelte/engine/browser API, portable 1:1 to plain Rust and testable with native `cargo test`;
**PURE+x** = pure except the named browser bit; **WEB** = browser API glue (web-sys); **SVELTE** = runes/reactivity;
**PC** = PlayCanvas.

---

## 1. Saves (`persistence/saves.ts`, 302 lines) — WEB (IndexedDB) around PURE rules

**Player sees:** Save/Load game slots with name, household, members, day/time, a 320×200 JPEG picture; Continue opens the newest
playable save; two rotating autosaves per game; export a save as a `.json` file and import one; saves that this version can't open are
kept (too new / failed) or removed (too old / damaged) with a plain notice; a blocked-by-another-tab message.

**How**
- IndexedDB `open-sims-wasm` (legacy name kept so saves survive, :47-48), version 2 (:49-50): store `saves` (whole record incl. `data`,
  keyPath `id`) and `meta` (same minus `data`, so lists never read game data, :2-4). Upgrade 1→2 copies every record's meta by
  cursor (:86-96).
- One cached connection; dropped on `onclose`/`onversionchange` (another tab upgrading) and re-opened next call (:56-83);
  `onblocked` rejects with the other-tab message (:76). `run()` resolves only on `tx.oncomplete` (a write that fails to commit, e.g.
  quota, rejects), retries once if the connection closed under it (:107-124).
- Record = `SaveMeta` (:9-30: id, name, household, members, day, minute, savedAt, thumbnail data URL, autosave, `game` id,
  `tooNewFor`/`failedIn` version marks) + `data: string` = the sim's own save JSON, never parsed here (:32-34).
- Rules (all PURE, tested): `playable` (:169-171, not refused this session and not marked for `__APP_VERSION__`),
  `latestSave` (:174), `nextAutosaveId(game, saves)` = the empty or older of `autosave:<game>:0|1` (:179-183),
  `gameOnLoading` = a loaded older save forks to a new game id (`crypto.randomUUID`) so its autosaves don't overwrite newer ones
  (:189-192), `refuseSave`/`keptAs`/`problemNotice`/`importProblemText` (:199-251), `openedSave` clears a mark by re-reading the
  current meta in the same transaction (another tab may have saved since, :213-230).
- Export: `{kind:'idyll-lives-save', format:1, ...record}` JSON, file name sanitised `[^\p{L}\p{N} ._-]` (:254-262); download by
  Blob + `URL.createObjectURL` in `ui/screens/LoadGame.svelte:36`. Import `parseSaveFile` validates every field, new id, no `game`,
  thumbnail only if `data:image/` (:270-293) — trust boundary, keep.
- `navigator.storage.persist()` asked once on first write (:298-302).
- Change listeners `onSavesChanged` (:131-138) drive the menus.
- Callers: `game/session.ts:1350-1400` — `store()` takes picture (`renderer.captureThumbnail(320,200)`, skipped in a hidden tab,
  capped by `THUMBNAIL_WAIT_MS`) in parallel with `bridge.requestSave()`, then `writeSave`; autosave every `autosaveMinutes`
  (`session.ts:2391-2397`), also on tab hide/page leave at most once a minute (`LEAVE_AUTOSAVE_MS`, :1399-1401); first failure toasts once.
  Load: `session.ts:285-299` (`SaveRefused` from the worker's `LoadError.kind` → `UnloadableSave`).
- Save format itself is sim-core's: `SAVE_VERSION = OLDEST_SAVE_VERSION = 43` (`crates/sim-core/src/save/mod.rs:184-187`): no
  migration, older refused (owner: no production saves to keep). Compact encodings (run-length edges `~<char><count>`, base64,
  `crates/sim-core/src/save/pack.rs:1-25`). Serde JSON string; the client only stores it.

**Perf:** meta store avoids reading MB-sized `data` for lists; `perfTimeAsync('save: data'|'save: picture'|'save: write')` spans.
**Tests:** `web/tests/saves.test.ts` (126 lines: unloadable fate, autosave slot, game on loading, import parsing; no IndexedDB).
**Rust:** the rules are 1:1 (`chrono`-free, uuid via `crypto.getRandomValues` or `uuid` with `js` feature). IndexedDB through web-sys is
callback soup; use `indexed_db_futures` or `idb`/`rexie` (check wasm-bindgen 0.2.130 compat). Keep DB name/version/stores/keyPath
byte-identical so existing saves survive. Blob download + `<input type=file>` read stay web-sys. `__APP_VERSION__` → `env!("CARGO_PKG_VERSION")`.
**Hard:** commit-only-on-complete semantics and the version-change/blocked dance must be kept exactly (multi-tab).

## 2. Blueprints (`persistence/blueprints.svelte.ts`, 67 lines) — SVELTE + WEB (localStorage)

**Player sees:** saved houses kept across games (Buy › Blueprints), with a picture, size, wall and thing counts.
**How:** localStorage `littlelives.blueprints` JSON array, newest first (:22-43); `addBlueprint` parses the sim's blueprint JSON
(`crates/sim-core/src/blueprint.rs`) for `w,d`, counts wall/door/window edges and objects (:46-58); re-reads storage before writing so another
tab's entry survives, retries without the thumbnail on quota (:61-62). `$state` list for the UI (:24). Caller `session.ts:1082-1085`.
**Tests:** none. **Rust:** trivial; counts can come from sim-core's `Blueprint` type directly instead of re-parsing JSON.

## 3. Other browser storage (all localStorage unless said)

| Key | Owner | What |
|---|---|---|
| `open-sims-wasm.settings` | `settings/settings.svelte.ts:94` | settings (§4) |
| `littlelives.blueprints` | `persistence/blueprints.svelte.ts:22` | §2 |
| `idyll.townTags` | `ui/town/townHud.svelte.ts:24,29,52` | town-view tag filters |
| `littlelives.deviceTests.5` (+ migrates `.4`, deletes `.1-.3`) | `talk/devices.svelte.ts:89-91,174-183,390` | LLM device test reports |
| `littlelives.voiceBench` | `voice/service.svelte.ts:66,377,428` | voice speed test |
| `littlelives.llmModels`, `littlelives.showcase` | removed on start (`llm/service.svelte.ts:23`, `game/menuStill.ts:66`) | legacy cleanup |
| sessionStorage `littlelives.isolationReload` | `web/index.html:13-22` | one-shot SW reload flag |
| Cache Storage (versioned prefix, older deleted) | `ml/assets.ts:8-13` | voice/LLM model files + ORT runtime |
| IndexedDB `open-sims-wasm` | §1 | saves |

## 4. Settings (`settings/settings.svelte.ts`, 347 lines) — PURE rules + SVELTE store + WEB storage/events

**Player sees:** every Settings page value, persisted per browser, shared live across tabs; `renderer` and `graphics` apply at next
game start (`RESTART_KEYS`, :91); reset all or one page.
**Fields** (:10-89, defaults :96-131): graphics preset (medium), shading classic|soft, resolution 720/1080/1440/2160 (1080), fpsCap (60, 0 =
none), renderer auto|webgl (drops with WebGL2), autonomy, autosaveMinutes 5, cameraSensitivity, uiScale, clock24h, showFps,
reducedMotion, sound, effectsVolume, directorDelay 20 s, directorPace calm|lively, hideHudWhileWatching, autoSlow, skipQuietHours,
pauseOnBlur, directControl inspect|always, voices, voiceLanguage en, voiceDevice/llmDevice auto|cpu|gpu, voiceVolume 0.8,
voiceWriter lines|llm, subtitles, worldSound, worldVolume/musicVolume 0.6, masterVolume 1, muteInBackground, tipsSeen[].
**How**
- `settingsVersion` 3 with ordered idempotent migrations (:156-177: 0→1 old quality parts → preset via `migrateGraphics` :149-153; 1→2
  language codes; 2→3 force classic shading). A file from a newer version keeps known keys (:270-274); unknown keys dropped (:277).
- `sanitize` (:210-242): booleans by type, numbers clamped to UI ranges (fpsCap 10-500 or 0, autosave 0-60, sensitivity/uiScale
  0.5-2, directorDelay 0-600, volumes 0-1), enums via `oneOf`; any exception → defaults (:279-282). Trust boundary (hand-edited storage).
- `$state(load())` (:285); `$effect` writes the whole JSON + version on any change unless `unsavedSettings()` (bench pages, :299-316);
  cross-tab `storage` event re-loads (:320-324; same text raises no event, so no ping-pong).
- `systemMotion` follows `prefers-reduced-motion` via `matchMedia` (:291-296).
- `qualityFromSettings(settings, URLSearchParams)` (:337-347): preset + URL overrides `quality`, `snapshot=0`, `shadowrate`, `woodscell`,
  `lampshadows` (≤4), `msaa=1|2|4` (2 = WebGL2 only). `render/quality.ts` holds the presets (platform.md §10).
**Tests:** `web/tests/mirrorsDue.test.ts` imports it (render/pc mirrors); no direct settings test — migrations/sanitize untested.
**Rust:** `#[derive(Serialize, Deserialize)] struct Settings` with `#[serde(default)]` does most of `sanitize` (still clamp after).
Reactivity is whatever the UI layer uses (signals); the "persist on any change" effect becomes an explicit `save()` after each set or a
dirty flag flushed per frame. `storage` event + `matchMedia` listeners via web-sys closures. Add a test for migrations + clamps.

## 5. Content (`content/content.ts`, 1,211 lines) — PURE + one fetch

**Player sees:** every label, icon, description, price, need, trait, career, object, interaction, recipe, style list the UI shows; mods via
content packs (`?pack=`, `public/content/packs/*.json`).
**How**
- ~45 interfaces mirroring the content JSON (`NeedDef` :10, `InteractionDef` :20, `ObjectDef` :243, `CharacterRules` :698, …).
  `class Content` (:755) indexes them: shop, buyCategories, wall/floor coverings (index + 1, 0 = automatic, :774-777), animations in
  snapshot `sim.action` order (:797), lamp/window tiles, economy, life stages; lookups `object/trait/skill/emotion/perk/stageOf`, rules
  `mayUse/offers/belongsOutside/decorOf/traitBlocker/validateCharacter` (:886-1075) — mirrors sim checks for instant UI feedback (sim is authority).
- `Content.load(url)` (:906-913): fetch base + its `include` list in parallel, `mergeContent` → `new Content(json)`.
- `mergeContent` (:1106-1192) mirrors `sim_core::pack::merge_named` (`crates/sim-core/src/pack.rs:92`): arrays appended (duplicate `id` =
  error), objects shallow-merged, `traitPatches` applied last (`effects` maps per key, `mood` additive, `walkSpeed` multiplicative),
  legacy key renames (:1079-1092). TS-only: `voice` and `talk` merged deep (`mergeDeep` :1195-1203) — sim-core drops them.
- `fetchText` (:1205-1211): from `bundle.json` if present (`assets/bundle.ts`), else `fetch(withBuild(url))`.
**Data:** `web/public/content/` 1.2 MB (base 144 K, furniture 132 K, houses 192 K, catalog2 216 K, packs 184 K, voice 88 K, talk 12 K).
**Tests:** `support/content.ts` loads it for ~60 tests; `catalog`, `events`, `fenceWalls`, `staffUniform`, `worldSoundOf`, `streetTool`,
`zoneTool`, `editStreets`, `floorings`, `roofShapes`, `gateSwing` import it directly.
**Rust:** delete the merge mirror and call `sim_core::pack::merge_named` (one implementation; add the deep merge of `voice`/`talk` there or
beside it). The UI's visual fields (label, icon, description) are not in sim-core's `Content` (`crates/sim-core/src/content/mod.rs:81`):
either a client-side `serde` struct over the same JSON or extend sim-core's types with `#[serde(default)]` UI fields. Pure 1:1 otherwise.

## 6. Data plumbing (`assets/*.ts`, 780 lines) — PURE+fetch

- `assets/build.ts` (57): every runtime fetch gets `?h=<12-hex sha256>` (cross-release cache key) or `?v=<build id>` (:1-16, 46-51);
  `withoutBuild` strips them for persistent keys (:54-57). Not for `voice/`, `llm/` (pinned by SHA-256 folders).
- `assets/bundle.ts` (52): `bundle.json` = all boot data in one request "instead of about 60 in three waves" (:2-6); carries `hashes` and
  the SW's `built` list (:16-21). Prod only.
- `assets/registry.ts` (156): manifest stack (packs override keys), `optimizedUrl` → KTX2/meshopt/gzip copies from `optimized.json` (:1-9).
- `assets/stream.ts` (311): download scheduler — foreground loads at once (8 parallel, :18), prefetch/background 2 parallel only while
  no foreground runs (:16), stall 20 s (:20), 256 KB reads (:22), 2 tries (:24); `planStream` totals for the HUD's streamed % indicator
  (`streamState.svelte.ts`, SVELTE). Tests: `streamOrder.test.ts`, `streamPlan.test.ts`, `buildQuery.test.ts`.
- gzip files are inflated with `DecompressionStream('gzip')` in 4 places (`render/pc/env.ts:53`, `render/shared/characters/data.ts:388`,
  `ml/assets.ts:54`, `debug/benchTime.ts:86`). Rust: keep the browser's DecompressionStream via web-sys (native speed, no code) or
  `miniz_oxide` (+~30 KB wasm).

## 7. Core (`core/`, 3,398 lines TS + generated `wasm-pkg`)

| Module | Lines | Tag | What / Rust |
|---|---|---|---|
| `protocol.ts` | 1,605 | PURE | Hand-written TS mirror of sim-core's serde types: `Command` (mirrors `command.rs`, :6-), `WorldStructure`/`WorldUpdate` diff, `WorldMeta`, `RoadPlan`, `LandscapeParams` (`DEFAULT_LANDSCAPE` :810), storey helpers `groundDepth/storeyOfRow/storeyRow/lowestStorey/storeyShown` (:1542-1599), `newestObjectUsed` (:1534), `objectCentre` (:1603), `mergeShapeLand` (:131), door/window limits (:315-317). **Rust: deleted** — use sim-core types directly; the JSON-string boundary (serde = 28 % of sim wasm code, platform.md §4) can become typed calls (same thread) or `postcard`/`bincode` over transferred ArrayBuffers (worker). Pinned regions in `tools/pins/pins.json`. |
| `roadKinds.ts` | 62 | PURE | Road kind table (width, sidewalk, median, lanes, grade, separated, keep, names). Read by generator, grading, junctions, Street tool. Should live once in sim-core/worldgen. Test `roadKinds.test.ts`. |
| `snapshot.ts` | 299 | PURE+SAB/Atomics | layout reader, `tickClock` (:208), tick rates, SAB triple buffer (:222-299). platform.md §2. Rust: `js_sys::SharedArrayBuffer` + `Atomics`, or a wasm-side ring if memory becomes shared. Test `workerProtocol.test.ts`, `tickRates.test.ts`. |
| `bridge.ts` | 647 | WEB (Worker, postMessage) + PURE clock | platform.md §3. `mergeWorld` (:17-35) PURE, tested in `workerProtocol.test.ts`. |
| `sim.worker.ts` | 524 | WEB | platform.md §1. In Rust: a worker entry of the client wasm (or its own sim wasm) running the same loop; MessageChannel `soon()` trick stays. |
| `lazyWorker.ts` | 209 | WEB (Worker) + PURE queue | Worker started on first ask, stopped after `idleMs` idle (town jobs 60 s `game/townJobs.ts:245`, render data 30 s `render/shared/renderData.ts:111`), answers by id, `note` progress, `Superseded` via AbortSignal, falls back to running on the page when a worker can't start or breaks (:1-7). Test `lazyWorker.test.ts` (228). Rust: same pattern with wasm workers; the page fallback needs the job code linked in both. |
| `async.ts` | 20 | PURE | `within(promise, ms, fallback)`, `both()` (allSettled, no orphan). Test `async.test.ts`. Rust: `futures::select` + gloo-timers. |
| `sameContent.ts` | 32 | PURE | deep structural equality incl. typed arrays, identity shortcut (menu town drafts). Test `sameContent.test.ts`. Rust: `#[derive(PartialEq)]` (+ `Arc::ptr_eq` shortcut). |
| `wasm-pkg/` | gen. | — | `sim_wasm_bg.wasm` 5.53 MB unoptimised (4.43 MB after wasm-opt, 1.17 MB brotli; platform.md §5), `sim_wasm.js` 896 lines glue. |

**Workers in the client today (7):** `core/sim.worker.ts`, `game/town.worker.ts` (worldgen/town file, via lazyWorker), `render/shared/renderData.worker.ts`
(grass field, terrain shading, road meshes; lazyWorker), `ui/townedit/check.worker.ts` (`checkJob.ts`), `audio/water.worker.ts`,
`voice/tts.worker.ts`, `llm/llm.worker.ts`. All `new Worker(new URL(..., import.meta.url), {type:'module'})` so Vite bundles them.
**Wasm loading:** `game/gameData.ts:16-29` `compileSim()` = `WebAssembly.compileStreaming(fetch(url))` once per page from boot, the
`Module` handed to each game's worker (worker refetches if null); worker's own `fetchWasm` streams with progress (platform.md §1).
`audio/synth.ts` loads `sound_wasm_bg.wasm` (380 KB) at boot (`main.ts:20-21`).

## 8. Boot (`main.ts` 27, `App.svelte` 528, `game/gameData.ts`)

Order: `debug/capture` (console capture before any lib keeps a ref, `main.ts:2`), `debug/memtrace`, Inter font + theme CSS, voice/talk
service modules, `loadSynth()`, `watchForDevLog()`, `suppressContextMenu()`, `mount(App)`, `startModelsAfter(() => app.booting)`
(ML loads only after boot, `main.ts:13-27`). `App.svelte:121-188`: bench/debug modules by dynamic import, `loadGameData` (content +
registry in parallel, then `compileSim()` in the background, `gameData.ts:33-46`), menu assets, `host.rendererNow` (device + shaders
compiled before the menu), a seeded portrait, the menu still (`public/menu/still.jpg`), then `booting=false`, then the GameView and
session chunks lazily, then `streamGameData` prefetch. A new deploy under an old page → `vite:preloadError` → "new version" banner (:63-67).
**Rust:** one wasm cannot code-split. Today's lazy chunks (session, GameView, Build mode, bench, dev pages, voice/LLM) become either all
in one module (bigger first compile) or a few modules loaded with `WebAssembly.instantiateStreaming` on demand sharing state through JS/SAB
(complex). The "new version" detection must move to a check of `bundle.json`'s build id against the running one.

## 9. Engine-free render code (`render/shared/` 76 files 31,726 lines + `characters/` 49 files 17,865 lines; `render/*.ts` 1,752 lines)

No file in `render/shared` imports PlayCanvas or Svelte. Nearly all is **PURE** (plain numbers, typed arrays, math) and ports 1:1;
the feature content of each module is in `world.md`, `objects.md`, `lighting.md`, `materials.md`, `interface.md`. The exceptions:

| Module | Browser bit | Rust |
|---|---|---|
| `pacing.ts` (152) | `requestAnimationFrame`, `performance.now` (:86-129) | web-sys rAF closure; frame-cap divisor logic PURE (`pacingDivisor`, `refreshInterval` :32-42) |
| `resolution.ts` (49) | `matchMedia` on `devicePixelRatio` (:39) | web-sys; test `resolution.test.ts` |
| `orbit.ts` (602) | `window` blur listener (:342-354) | input events come from the Rust UI layer |
| `modelFiles.ts` (262) | `online` event (:67, 83) | web-sys |
| `renderData.ts` (231) / `.worker.ts` (75) | Worker via lazyWorker (:110) | wasm worker; `renderData.slow.test.ts` |
| `characters/data.ts` (700) | `fetch` (:371) + DecompressionStream (:388) | fetch via web-sys; parsing PURE |
| `characters/clips/index.ts` (64) | Vite HMR `import.meta.hot` (:50-54) | drop (dev only) |
| `farmland.ts` (584) `paintFields` | draws into an `OffscreenCanvasRenderingContext2D` subset (:505-519), used by `pc/groundTiles.ts:102,190` | the hard one: needs a 2D rasteriser (`tiny-skia`, ~200 KB) or a GPU pass |
| `idle.ts` (40), `frameClock.ts` (49), `modelRefresh.ts` (58) | `requestIdleCallback`/`performance.now` | web-sys |
| `gpu.ts` (9) | WebGPU-failed flag for WebGL2 fallback | drop (WebGPU only) |
| `templateCache.ts` (174) | reads `debug/hooks` | cfg flag |
| `residents.ts` (5,219) | `performance.now` timing; imports `core/bridge` FrameState type | PURE otherwise (allocation-free pose maths, `pose.ts:1-6`) |

Words "window" in house/street/lawn code are house windows, not the DOM. `math.ts` (226) reproduces Babylon's matrix/quaternion results
exactly (`Matrix.ComposeToRef` etc., :1-5): Rust port must keep the same conventions (left-handed, `tests/fixtures/babylon/math.json`).
`geometry.ts` (596) mesh builder is imported by ~25 tests. `render/look.ts` (118, look keyframes) and `render/quality.ts` (258, presets)
are PURE data; `render/tune.ts` (87) `?tune=group.path:value` patches constants as modules load (dev/bench only, 19 users) → in Rust:
`LazyLock` constants run through `serde_json::Value` patching (same paths, so `tools/bench/play.mjs --sheet` keeps working);
`render/landFixture.ts` (156, `?landFixture=` dev) and `render/roadHierarchyFixture.ts` (205, mirrors
`crates/sim-core/tests/sim/travel_hierarchy.rs`) PURE fixtures; `render/types.ts` (928) is the Renderer contract (interface.md) — becomes
the Rust renderer API, not ported.
**Hard:** none algorithmically; it is volume (≈49 k lines) and the many exact-number tests. The TS uses f64 everywhere; ports that
switch to f32 will break pinned/golden numbers (`__snapshots__/*.snap`, Babylon fixtures) — keep f64 on CPU, convert at upload.

## 10. Debug pages and hooks (`debug/`, 32 files 6,238 lines)

**Entry pages** (`web/*.html`, dev only, not built): `characters.html` → `debug/characters.ts` (346), `clips.html` → `clips.ts` (228),
`gallery.html` → `gallery.ts` (251), `inspect.html` → `inspect.ts` (764) + `inspectPanel.ts` (201, HTML panel; also menu "Inspect models"
on dev), `poses.html` → `poses.ts` (668), `previews.html` → `previews.ts` (90), `pcload.html` → `pcload.ts`/`pcmaterials.ts` (PC
loader/material checks, drop), `llm-bench.html` → `llm/bench.ts`, `voice-bench.html` → `voice/bench.ts`. All PC stages via `pcStage.ts`
(200). Each sets `window.__ready` when drawn; flags table in `tools/bench/README.md:308-330`. In Rust: one dev wasm (or the client wasm
with a `page` switch read from the URL) — the pages share the renderer; `pcload`/`pcmaterials` go.
**Game-page modules**
- `bench.ts` (868), `benchFlags.ts` (152), `benchTime.ts` (342), `bigTown.ts` (42), `tileWorld.ts` (91), `roadFixture.ts` (72),
  `sceneRecipe.ts` (61; also run headless by `tools/bench/state.mjs` and `lib/stateMake.mjs`): tools.md §12.
- `hooks.ts` (7): `DEBUG_HOOKS` = dev server or `VITE_BENCH=1` build; release has none. → cargo feature `bench`.
- `perf.ts` (185): named spans through boot/menus/session, long tasks (PerformanceObserver), dropped frames > 20 ms; ≤500 spans, 200
  tasks, 200 drops (:48-57); `?profile` prints; `__perfReport`. WEB-light.
- `threads.ts` (152): main/sim/voice/LLM busy shares, 10 s long-task window (:42-58), for the overlay and reports.
- `devlog.ts` (193) + `devlogWatch.svelte.ts` (32): dev play log → POST `/__debug/devlog` every 2 s, a sample every 5 s, slow frames
  > 100 ms (:29-36), `keepalive` under 32 KB; screen changes and settings diffs. Off with `?bench`/`?devlog=0`.
- `report.ts` (185): F8 debug report = screenshot + save + settings + threads + GPU info + recent log; dev → POST `/__debug/report`,
  else Blob download (:93-104); `?debugReport=<name>` reloads one. `newGameReport.ts` (280) adds New game step state (test `newGameReport.test.ts`).
- `log.ts` (60) + `capture.ts` (8): ring of last 200 console warnings/errors (2,000 chars each). Rust: a `log` backend that also keeps a
  ring + `console_error_panic_hook`.
- `memtrace.ts` (126): `?memtrace` wraps typed-array constructors, ≥64 KB by stack, FinalizationRegistry → `__memtrace()`. Not portable
  as is: in Rust, a counting `GlobalAlloc` wrapper by call site (or drop; wasm linear memory is one buffer).
- `gameplayStats.ts` (44): `?gpustats` → `__gameStats()`, `__memCensus()` for `tools/bench/gameplay.mjs`.
- `places.ts` (76): `__places()`, `__lookInside(name, storey)`. `sims.ts` (95): `__sims()`. `snapshot.svelte.ts` (16): plain copies of
  `$state` objects for reports. `clipBench.ts` (142, test `clipBench.test.ts`).
**`window.__*` contract** (defined at): `__bench`/`__benchReady`/`__benchResult` (bench.ts:460,631,697-698), `__sims`/`__send`/`__world`/
`__items`/`__addFunds`/`__customise`/`__camera`/`__crash`/`__controls`/`__content`/`__showPlot`/`__osw` (game/session.ts:1206-1277, 2456),
`__renderer`/`__scene`/`__groundDrawn`/`__samplers`/`__streetBridges`/`__streetGap` (pc/PlayCanvasRenderer.ts:898-912, 4688),
`__land` (ui/land/landHook.ts:205), `__landDebug` (pc/landDebug.ts:200), `__birds`/`__birdFly`/`__birdTime` (pc/birds.ts:156),
`__townEditor` (ui/townedit/editor.svelte.ts), `__characters`, `__poses`, `__gallery`, `__clips`, `__ready` (dev pages), `__llmPerf`/
`__llmBench`/`__voicePerf`, `__perfReport`, `__gameStats`, `__memCensus`, `__memtrace`, `__places`, `__lookInside`.
Most used by tools: `__bench` 87 refs, `__land` 72, `__send` 27, `__controls` 20, `__sims` 19, `__osw` 17, `__world` 14, `__renderer` 13.
**Rust:** each hook = a `#[wasm_bindgen]` closure set on `window` with `js_sys::Reflect::set`, returning plain JS objects
(`serde_wasm_bindgen::to_value`). Playwright waits on synchronous getters (`page.waitForFunction(() => __sims()[0].using)`), so getters must
stay synchronous; async ones (`settle`, `load`, `run`) return Promises (`wasm_bindgen_futures::future_to_promise`). `__renderer` exposes
methods (`objectClips(id)`, `cameraInfo()`, `keepRoof()`) — a JS object of closures. `__scene` (engine scene for console) has no equivalent.
**Dev server endpoints** the pages POST/GET: `/__debug/devlog|report|reports/*|states/*|bench|gate` (`web/vite.config.ts:111-219`) — must be
re-implemented by whatever serves dev builds (§13).

## 11. Tests (`web/tests`: 205 `*.test.ts` of which 26 `*.slow.test.ts`; 9 support, 4 fixtures, `snapshotLayout.ts`; 32,797 lines)

Runner: `bun test --parallel --timeout 30000`, slow ones only on tags or `SLOW_TESTS=1` (`web/package.json:13-14`). No browser: only
`support/synth.ts` loads a wasm (sound, `audio/wasm-pkg`); no test loads the sim wasm — `snapshotLayout.ts` re-derives the snapshot layout from
`snapshot.rs` source and asserts the bases still match (:1-6). Goldens: `__snapshots__/{birds,buildFx,residents}.test.ts.snap` (16 KB);
`fixtures/babylon/{birds,buildFx,imageProcessing,math,modelParts,residents}.json` (1.4 MB with others) recorded from Babylon 9.30 at f15b839b
(`fixtures/README.md`); `fixtures/junctions.ts`, `realTown.ts`.

**By module under test** (direct + dynamic `import('../src/…')`):
- core: `async`, `lazyWorker`, `sameContent`, `workerProtocol` (bridge mergeWorld, SAB triple buffer), `tickRates`, `uiUpdates`, `realTown`, `shapeLandMeta`.
- persistence/settings/content/assets: `saves`, `mirrorsDue` (settings), `catalog`, `worldSoundOf`, `staffUniform`, `streamOrder`, `streamPlan`, `buildQuery`, `isolationWorker` (reads `public/isolation-sw.js` source).
- render/shared roads/land (PURE): `roads`, `junctions`, `markings`, `motorway`(+`.slow`, `motorwayFit.slow`), `overpass`, `oneway`(+slow), `roadHierarchy`, `roadHierarchySurface`, `roadKinds`, `countryRoads`, `bridges`, `builtSurface`, `landSurface`, `profileOf`, `landBake`, `landRelief`, `landVeil` (+pc fog), `waterFlow`, `zones`, `farmland`, `grass`, `groundShade`, `lawn`, `paving`, `townPaving` via paving, `pads` via landSurface.
- render/shared buildings/street: `house` via `chamfers`, `farNear`, `gutters`, `porch`, `roofArea`, `roofShapes`, `shutDoors`, `wallCut` (+pc cutaway), `lampShadows`; `street` via `streetChunks` (615), `streetFacing`, `lightPoles`, `pullOverStreets`, `fencePosts`, `fenceWalls`; `buildingDress`, `townBuildings`, `buildingPick`, `flatLids`, `windowPools` (gardenPools), `neighbourGlass`, `geoMerge`, `easedBox` (geometry).
- render/shared cars/traffic: `carBodies`, `carPaint`, `carDoors`, `carRows`, `houseCar`, `builtDump`, `carWay`, `signals`, `carRide`, `bikeRide`, `parkedBike`, `riderReveal`.
- render/shared characters: `residents` (496, snapshot golden), `residentsCost`, `residentsGround`, `closeUp`, `blend`, `gait`, `faces`, `sway`, `doors`, `birds` (golden + Babylon), `math`, `boxGrid`, `contactShadow`, `imageProcessing`, `modelParts`, `skyMap`, `gltfAccessors`, `modelFiles`, `objectMotion`, `clipBench`, `buildFx`, `roomLight`, `sunTurned`.
- render/shared cameras: `roam` (chunks/focus/orbit), `townCamera` (570), `overviewCamera` (417), `cameraFollow`, `resolution`, `tune`.
- **PlayCanvas-bound (26, rewrite or drop):** `carShadowMap`, `containerReload`, `finishes`, `heldFrames`, `gateSwing`, `grassUpload`, `instancesBox`, `lampChanges`, `meshCpuCopy`, `rightHand`, `residentProps`, `shadowSquare`, `signalHeads`, `terrainTiles`, `useOverlay`, `mirrorsDue`, `landVeil`, `wallCut`, `portraitQueue` (types), plus imports of `render/pc/engine` in `carWay`, `carRows`, `farNear`, `landSurface`, `neighbourGlass`, `skyMap`, `signals` for helpers.
- game layer (the game-layer inventory's part): `land`, `landBrush`, `landMode`, `landTools`, `landPieces`, `landBridges`, `landPlan`, `landFollow.slow`, `landFirst.slow`, `edit*` (6), `streetTool`(+slow), `zoneTool`, `useBrush`, `uses`, `townEditor`(+slow), `newGameFlow`, `moveIn`, `homes`, `householdOffer`, `householdBeds`, `seededPeople`, `placeLots`(+slow), `flats`, `flatHome`, `floorings`, `garage`, `porchTool`, `price`, `wealth`, `speed`, `walk`, `keys`, `menuStill`, `openLots`, `overhang`, `parkingRules`, `pmath`, `tagLayout`, `townTags`, `townMap`, `chosenBuilding`, `worldCode`, `worldOptionChoices`, `bridgeSpans`, `connectedStreets.slow`, `country*.slow`, `continuedPorts.slow`, `sharpestTurn`, `classicWorlds.slow`, `sampleWorlds.slow` (runs `tools/worlds/sample.ts`), `driveways.slow`, `gardenFences.slow`, `relaidTown.slow`, `townJobs.slow`, `townRides.slow`, `treeCrowns.slow`, `worldOptions.slow`, `buildFromUses.slow`, `editSettle.slow`, `editVillages.slow`, `editBuildup.slow`.
- audio/ML: `events`, `footsteps`, `music`, `outside`, `sounds`, `space`, `inferenceSchedule`, `llmCpuGraph`, `llmPositions`, `llmRestart`, `talkClean`, `voiceBusyShare`.
**Rust:** the PURE tests port to `#[cfg(test)]` / `tests/` in the client crates run natively (`cargo test`, fast, parallel) — keep the JSON
fixtures as files (`include_str!`), turn `.snap` goldens into `insta` snapshots or JSON files; the 26 PC-bound tests are replaced by
renderer tests (wgpu native backend headless, or `wasm-bindgen-test` in a browser for WebGPU-only bits). `snapshotLayout.ts` becomes
unnecessary (the client reads sim-core's layout constants directly). TS tools that import client code (`tools/worlds/sample.ts`,
`tools/built/samples.ts`, `tools/housegen/sample.ts`, `tools/worlds/map.ts`, `tools/characters/check_clips.ts`, `blend_analysis.ts`,
`transitions.ts`, `tools/bench/lib/stateMake.mjs`, `state.mjs`, `simtick.mjs`, `tools/audio/listen.ts`, `time.ts`, `tools/llm/engine.mjs`,
`tools/voice/engine.mjs`) must become cargo binaries over the same crates. `tools/pins/pins.json` pins TS file regions (protocol.ts,
look.ts, lawn.ts, lens.ts, paving.ts, house.ts, groundShade.ts, townView.ts) — re-pin on the Rust files.

## 12. Vite build → Rust pipeline (`web/vite.config.ts`, 591 lines; details platform.md §7)

| Vite piece (line) | Does | Pure-Rust replacement |
|---|---|---|
| dev COOP/COEP headers (:10-16) | isolation in dev | dev server sends them |
| worktree node_modules/.vite-cache (:18-31) | worktrees | gone (cargo target per worktree, wasm cache) |
| `__BUILD_ID__`, `__APP_VERSION__` (:35-50, 574) | cache keys, version marks | `build.rs` env (`GIT_HASH`) / `CARGO_PKG_VERSION` |
| `/__debug/*` endpoints (:66-219) | reports, states, bench results, devlog, glTF gate | `cargo serve` dev server in `crates/tools` (axum/tiny_http) |
| `optimizedAssets` (:221-275) | `cargo assets` + copy | same cargo step in the release script |
| `releaseWasm` (:287-310) | `cargo wasm-opt` on sim/voice/sound | add client + worker wasm; native `wasm-opt` (memory: binaryen.js was the slow step) |
| `earlyEnvironment` (:312-342) | inline fetch of sky env with the page | a `<link rel=preload>` is wrong under the SW (double download); keep an inline `fetch` in the loader |
| `minifiedManifests`, `dataHashes`, `dataBundle` (:344-449) | 1.46→0.59 MB manifests, `?h=` hashes, `bundle.json` | a cargo `site` step writing the same files (serde_json + sha2) |
| `isolationWorker` (:459-487) | stamps build id into SW, refuses hashed-looking public files | same step |
| bench build drops `llm/`, `voice/` (:489-515) | 290 MB less | flag in the site step |
| licences (:517-569) | `cargo licenses` over npm deps | `cargo about`/existing tool over the Rust deps only |
| Svelte plugin, TS, CSS (Inter font via `@fontsource-variable/inter`), workers as ES modules (:578), PlayCanvas chunk (:582-590), `optimizeDeps` ORT (:579-581) | — | gone; font file copied as a static asset |
| hashed file names `name-<8hash>.ext` | long cache + SW sweep (`HASHED` regex, isolation-sw.js:38) | the site step renames the wasm/JS glue to `<name>-<hash>.wasm/js` and writes `index.html` |

## 13. Service worker and hosting (`web/public/isolation-sw.js`, 136 lines; `web/index.html:8-30`) — stays JS

GitHub Pages sends no custom headers and caches 10 min (isolation-sw.js:8-9). The SW re-wraps same-origin responses with COOP
`same-origin`, COEP `require-corp`, CORP `same-origin` (:128-136); cross-origin (Hugging Face models) untouched and must be CORS. Index
registers it when not isolated and reloads once (sessionStorage flag); without isolation the game runs on the postMessage snapshot path.
Doubles as the data cache: `?h=` and hashed files in `littlelives-data` across builds, swept by `bundle.json` `built`/`hashes`; `?v=` per build.
Test `isolationWorker.test.ts` (source-level). Platform.md §8 has the details.
**For pure Rust:** a service worker must be a JS (or JS-bootstrapped) script; this 136-line file is "unavoidable JS" and should stay
verbatim. The wasm and its glue just need hashed names to be cached. `.wasm` must be served `application/wasm` for
`compileStreaming` — GitHub Pages does; the SW's re-wrapped `Response` keeps `content-type` (`isolated()` copies all headers, isolation-sw.js:129-136);
whether V8's compiled-wasm cache applies to a SW-synthesised `Response` is unverified — measure second-load compile time. COEP `credentialless` would avoid CORP needs on cross-origin assets but Safari lacks it; keep `require-corp`.
If the Rust design makes SAB mandatory (shared render data, wasm threads), the non-isolated path (private windows, SW blocked) must be
refused with a clear screen or kept on a copy path.

## 14. `web/public/` (static, ~137 MB source; prod ships compressed copies)

`assets/` 133 MB: `models/` 101 MB (843 glb, meshopt-compressed in prod), `textures/` 18 MB (KTX2 in prod), `characters/` 11 MB (gzip),
`icons/` 536 KB, `packs/` 812 KB, `env/` 292 KB (`.pcenv`, PlayCanvas-specific, must be re-targeted — platform.md §9), `street/` 164 KB,
`manifest.json` 36 KB, `CREDITS.md`. `content/` 1.2 MB (§5). `decoders/basis/` 660 KB (`basis.wasm` transcoder from PlayCanvas;
`cargo decoders`). `menu/still.jpg` 396 KB (boot menu picture). `bench/village.json.gz` 1.9 MB (+ git-ignored `town-*.json.gz`).
`isolation-sw.js`. Git-ignored, fetched: `public/voice`, `public/llm` (model files, 290 MB, pinned by SHA-256, cached by workers).
**Rust:** all of it stays as files. The Basis transcoder becomes either the C++ `basis_universal` built into the client wasm (cc + wasm32
needs clang/wasi-sdk — not trivial on stable) or kept as its separate `basis.wasm` driven from Rust via JS glue; meshopt decode via the
`meshopt` crate (C, same cc issue) or a pure-Rust decoder port (~600 lines, small).

## 15. Loading and serving a pure-Rust client

**Loader (`index.html`, the only JS besides glue + SW):** keep the isolation snippet (index.html:8-30) as is; then
`<script type="module">import init from './client-<hash>.js'; init({module_or_path: './client-<hash>_bg.wasm'})</script>`; a CSS-only
loading bar until the wasm draws (today `LoadingScreen` is Svelte; a static HTML bar keeps first paint at ~0 ms); optional inline `fetch`
of `bundle.json` and the sky env in parallel with the wasm (today's `earlyEnvironment` trick) handed over as `self.__…` globals.
**trunk vs wasm-bindgen CLI:**
- `trunk` builds one app crate from `index.html`, runs wasm-bindgen + wasm-opt, hashes names, serves with custom headers
  (`[serve] headers` in `Trunk.toml` covers COOP/COEP) and proxies (`[[proxy]]`). Workers: `data-type="worker"` links build extra crates
  but each worker = its own crate/wasm; it calls its own `wasm-bindgen` version (must match the `=0.2.130` pin; trunk can be pinned to
  a wasm-bindgen version). It can't do the `/__debug/*` POST endpoints (proxy to a Rust dev server for those), the `bundle.json`/`?h=`
  hashing, SW stamping, licences or the bench build variant — those are custom anyway.
- **Recommended:** keep what exists — `cargo build --target wasm32-unknown-unknown --release` + the pinned `wasm-bindgen --target web`
  CLI (already in `tools/wasm-cache.sh:32-35`, CI ci.yml:217, pages.yml:64) + native `wasm-opt` + one `cargo site` tool (replaces the Vite
  plugins, §12) + `cargo serve` (static files, COOP/COEP, `/__debug/*`, file watching → rebuild + reload). One toolchain, no trunk-version
  pin to track, the wasm cache keeps 0.2 s hits.
**Wasm size / compile:**
- Today: sim 4.43 MB opt (1.17 MB brotli), sound 380 KB, voice-wasm, ORT web wasm (~10+ MB, from npm), PlayCanvas JS ~2 MB chunk.
  A pure-Rust client adds the UI (~30 k TS lines), game layer (~38 k), renderer, audio and ML inference: estimate several MB more
  (not measured). Levers: `opt-level = "s"`/`"z"` for UI crates only via `[profile.release.package.<ui>]`, fat LTO (already), `panic =
  "abort"` (already), avoid serde_json monomorphisation bloat (28 % of sim wasm is serde), `wasm-opt -O3 --enable-simd`, brotli on
  Pages (served automatically for `.wasm`? Pages serves gzip only — check; brotli-precompressed files are not negotiated by Pages).
- `WebAssembly.compileStreaming` compiles while downloading (Liftoff baseline first, TurboFan tier-up in the background); Chrome caches
  compiled code for streamed modules fetched from HTTP cache/SW (keep the response URL stable: `?h=`/hashed name). The sim module is
  already compiled once at boot and posted to its worker (`gameData.ts:18-29`) — keep that: compile the client once, post the same
  `WebAssembly.Module` to every worker (sim, town jobs, render data, audio), each instantiating it with its own entry point. That avoids
  N downloads/compiles but makes every worker instantiate the whole client's memory; separate small worker crates (sim, town/worldgen,
  audio DSP, ML) are cheaper per instance. Pick per worker.
- No code splitting in wasm: dev pages, bench, Build mode and editors are either in the main module (cfg-gated features) or separate
  modules. Release build should exclude dev pages and the `bench`/`debug` hooks by cargo feature (today `DEBUG_HOOKS`).
**Threads/SAB:** a shared-memory wasm (`+atomics,+bulk-memory`, std rebuilt with `-Zbuild-std`, nightly) conflicts with the stable pin
1.100.0 (platform.md §2); staying on per-worker memories + SAB copies keeps stable Rust. `RUSTFLAGS` env replaces `.cargo/config.toml`'s
`+simd128`, so any extra cfg (e.g. `web_sys_unstable_apis` if web-sys WebGPU types are used directly; wgpu brings its own bindings)
must go in config, not env.
**COOP/COEP on Pages:** only via the SW (§13). WebGPU and OffscreenCanvas do not need isolation; SAB, ORT CPU threads (ml/ort.ts:54),
`measureUserAgentSpecificMemory` and fine timers do.

## 16. What is hard in Rust (this area)

1. IndexedDB/localStorage/Cache/Blob/file-picker/storage-event/matchMedia glue: no logic, but many web-sys closures; keep DB/key names
   byte-identical (`open-sims-wasm` v2, `open-sims-wasm.settings`, `littlelives.*`, `idyll.townTags`) so players keep saves and settings.
2. The `window.__*` hook surface (~45 hooks, synchronous getters, objects of methods) that `tools/bench` (Playwright) drives: a stable
   JS-facing API layer must be designed, plus the `/__debug/*` dev endpoints in a Rust dev server.
3. One wasm, no lazy chunks: today boot shows the menu before session/Build/editor code loads; a big single module delays first
   interaction by its compile time (unmeasured). Split modules or accept it.
4. Workers: 7 today, each a Vite-bundled module with a page fallback (lazyWorker). Rust needs a worker entry per job and a policy on
   shared vs separate modules; the snapshot's single-reader SAB (platform.md §2) gets a second reader if rendering moves off main.
5. Canvas2D painting (`farmland.ts paintFields`, `pc/groundTiles.ts`) and `DecompressionStream`, Basis/meshopt decoders (C/C++ code
   under cc on wasm32) are the non-pure leftovers.
6. Volume of pure code with exact-number tests (≈49 k render/shared lines, 205 test files, Babylon fixtures in f64): a mechanical but
   long port; keep f64 on the CPU side to keep goldens.
7. The TS mirrors (`protocol.ts`, `mergeContent`, `roadKinds`, `snapshotLayout.ts`) disappear — a net deletion once the client links sim-core.
