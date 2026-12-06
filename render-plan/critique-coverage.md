# Critique: coverage of RUST-PLAN.md against the inventory

Lens: what is lost or vague when every inventory file is set beside the coverage table (§6), the packages (§8.3) and
wave 0. I checked mechanically: every `.svelte` file (all 80 are named), every `web/src/**/*.ts` basename, every
`web/tests/*.test.ts`, every `window.__*` hook in the inventory and in `web/src`, and every `tools/**` script.
I also read the inventory sections on presets, hooks, interface, UI, game, media and objects. Findings are ordered
most important first. Each one gives the plan section, what is wrong, and the fix.

---

## 1. The plan still keeps JS libraries and hand-written JS that the final owner scope forbids

- **Section:** §5 (GATE-3 "No-go: onnxruntime-web stays"), §6.11 row 4.4 ("kept only on a GATE-3 no-go"), §8.2
  GATE-3 "If no", §9.2 OD-4, X-02 ("onnxruntime-web (on a GATE-3 go)"), OD-10 (keep `basis.wasm`), §1.5 "JS that stays".
- **What is wrong:**
  - Final scope: "the ML go/no-go gate measures speed to steer kernel work, it never keeps a JS library." The plan
    keeps ORT on a no-go.
  - OD-10's `basis.wasm` is PlayCanvas's C++ transcoder with its emscripten JS glue, so it is a JS library.
  - `@fontsource-variable/inter` and `meshoptimizer` (npm, `web/package.json:34,36`) are not in X-02's removal list.
  - §1.5 keeps hand-written JS with logic: an inline loader that fetches `bundle.json` and the sky file, a ~20-line
    `AudioWorkletProcessor`, and "worker bootstrap lines". None of these is wasm-bindgen output.
- **Fix:**
  - GATE-3 "if no" becomes "more kernel work (ML-01b: subgroups, f16, fused dequant). The Rust client ships with
    voices/LLM off or on the simd128 CPU path until it passes. The TS client keeps ORT only until X-02."
  - Delete OD-4. X-02 removes ORT, `@huggingface/tokenizers`, `@fontsource-variable/inter` and `meshoptimizer`
    without conditions.
  - OD-10: the end state is a Rust ETC1S→BC7/ASTC transcoder, or GPU-ready blocks. `basis.wasm` is allowed for
    M0..P2 only, as a named temporary exception (R-04).
  - §1.5 lists each piece of JS with the reason the browser forces it:
    - SW script entry;
    - `registerProcessor` class;
    - `new Worker` entry.
    Everything else moves into the shell wasm, including the early `bundle.json`/sky fetches.
  - Add OD-17: does `isolation-sw.js` (136 hand-written lines) stay, or become a generated stub that loads a Rust
    SW wasm?

## 2. The service worker will not cache the Rust client as planned (§1.3 says "Unchanged")

- **Section:** §1.3 row 3, §1.5 "Served beside", A-01.
- **What is wrong:**
  - `HASHED` matches only under `/assets/` (`isolation-sw.js:37,79`). So `/rs/client-<hash>.wasm` is never cached.
  - The sweep deletes every `DATA` entry whose path is not in `bundle.json` `built` (`:106-121`).
  - Vite's `isolationWorker` plugin throws if `public/assets/` holds a hashed-looking name (`vite.config.ts:483`).
    So `web/public/assets/client-<hash>.wasm` breaks the TS build.
  - §1.5 says `web/public/rs/` but A-01 says `web/rs/`.
- **Fix:**
  - A-01 writes the rs files into the build's `dist/assets/` after Vite's bundle step, not into `public/`.
  - It appends them to `bundle.json` `built`.
  - Add a case to the `isolationWorker` test.
  - Choose one folder name.
  - Acceptance: the second load of `/rs/` comes from the SW cache (and measure whether V8's code cache applies to a
    SW-made `Response`, as app.md §13 asks).

## 3. Browser APIs the client worker does not have are not in the crossing table (§1.2)

- **Section:** §1.1, §1.2, §5 "Settings, blueprints, other keys", A-02, A-06 (`client-web/src/storage.rs` in the worker).
- **What is wrong:** these are main-thread only, yet the inventory uses each of them:
  - `localStorage` and the `storage` event: settings, blueprints, `idyll.townTags`, first tips, `littlelives.*`,
    device-test/bench results (media.md §8.4);
  - `requestIdleCallback` (`parseAhead` ≥ `PARSE_IDLE_MS` 8 ms, `idleMoment`);
  - `matchMedia(prefers-reduced-motion)`;
  - `navigator.clipboard` (copy/paste state, world code);
  - `navigator.userActivation` (audio unlock);
  - `navigator.storage.persist()`;
  - `document.visibilityState`/`pagehide` (autosave "on hide/leave");
  - `PerformanceObserver('longtask')`;
  - `Image.decode`.
  §1.2 lists only input, size, visibility, focus, text field and file bytes.
- **Fix:**
  - Add rows to §1.2: shell→client storage snapshot at start plus `storage` events; client→shell storage writes (or
    keep settings in IndexedDB, which workers have, and mirror to the same localStorage keys from the shell for the
    TS client); reduced-motion changes; clipboard read results; activation; pagehide with a synchronous "save now"
    to the sim.
  - Give the idle rule a worker answer: a frame-budget slack timer in S-12.
  - Owner: A-02 (channel), A-06 (storage).

## 4. Bench hooks with arguments cannot be served by a 10 Hz mirror, and "unchanged tools" is impossible

- **Section:** §1.2 last row, D-01, D-02 ("Every `tools/bench/*.mjs` runs on `/rs/` unchanged but for `--client`"),
  T-01 (owns only `lib/*.mjs` and "the four tools' flag parsing").
- **What is wrong:** the tools call synchronous hooks that take arguments and read the result at once:
  - `__land.heightAt(` ×15, `findFree` ×8, `nearestRoad` ×8, `stroke` ×7, `pick`, `wet`, `simWet`, `undo/redo`,
    `zoom/pan` (land.mjs);
  - `__send(` ×24;
  - `__osw.project/home/structure/save`;
  - `__controls.follow/setMode/setStorey/lookInside/walkTo/lookAt`;
  - `__renderer.objectPoints(id,max)`, `objectBox`, `cameraInfo`, `keepRoof` (check.mjs).
  A mirror only works for argument-free getters used in `waitForFunction`.
- **Fix:**
  - In the rs build, every hook returns a Promise (one round trip to the client worker).
  - T-01 owns adding `await` at every hook call site in all bench tools: `check, create, gameplay, land, room, keep,
    loading, looks, menu-still, play, profile, quiet, roadShots, scene, sheet, state, steps, townShots, worldFlags,
    zoneShots`. `await` is harmless on the TS client.
  - The mirror stays for `waitForFunction` getters only.
  - Rewrite D-02's acceptance to "runs with the T-01 edits".

## 5. The ARIA mirror must hold real form elements, or the Playwright steps break

- **Section:** §4.2 rows 1–2, U-01, U-02, GATE-2.
- **What is wrong:**
  - `create.mjs:799` does `field.fill('Bench Street')` then `press('Enter')`.
  - `gameplay.mjs:931` reads `document.querySelector('input.code').value`.
  - `land.mjs:547` drives `.palette .slider input[type=range]` from the keyboard.
  - ui.md §11 lists 17 range inputs, checkboxes, `type=search/number` and ~12 selects.
  - The plan's mirror forwards pointer coordinates and "activate" only. One real input sits over the focused field.
- **Fix:**
  - The mirror renders text fields, ranges, checkboxes and selects as real `<input>`/`<select>` elements. Their
    `value` stays live (client→shell), and `input`/`change`/`keydown` go back to the client.
  - GATE-2 adds `fill` on a text field, `.value` read, and a range slider moved by arrow keys.

## 6. The shell's synchronous duties are missing

- **Section:** §1.1 Main row, A-02.
- **What is wrong:** these must be decided inside the DOM handler, before the worker can answer:
  - `preventDefault` for Space/Tab/F3/F8/Ctrl+Z/Ctrl+Y/PgUp/PgDn, but never while a text field has focus;
  - wheel needs `passive:false` (zoom to cursor), and Ctrl+wheel must not page-zoom;
  - `contextmenu` suppressed everywhere but text fields (`ui/contextMenu.ts`);
  - `setPointerCapture` on pointerdown (TownStage, TownPanel, WeekGrid, Turntable);
  - drag-and-drop of `.glb` files (inspect page);
  - `pointercancel` and window blur, which cancel gestures.
  The packed event must also carry `key` and `code` (TownStage uses `code`), `repeat`, modifiers, `deltaMode`,
  click count (`dblclick` follow), `buttons` and `pointerType`.
- **Fix:**
  - Add a shell rule table to A-02: default-prevent rules driven by a "text field focused" flag and a "game keys"
    set the client pushes, and capture on every pointerdown over the canvas.
  - List the event fields.
  - Acceptance: TownStage's key-held camera and a right-click that cancels a drag work in worker mode.

## 7. The before baseline covers only one tool, yet §7 targets quote numbers that are not in it

- **Section:** §7, §8.1 M0, owner rule "before numbers from the same tools".
- **What is wrong:**
  - `bench-results/three-before/` has `render.mjs` timing (9 WebGPU rows) and 12 Medium WebGPU shots.
  - Missing:
    - Low/High shot sets;
    - Classic-look shots (H-01 needs Soft and Classic);
    - the 37 dev-page shot sets (D-03);
    - `gameplay.mjs` (heap/buffers/GPU 800/230/130 MB, still view 0.4–0.5 ms);
    - `profile.mjs`;
    - `steps.mjs` counts;
    - `loading.mjs` (boot 10.8 s, warm-up 9.9 s);
    - `--throughput` (§7 says "to be taken before M0");
    - portraits 2.6 s;
    - `land.mjs` stamp times (R-13);
    - roam ≤ 33 ms (R-17);
    - mirror bench (R-12);
    - `room.mjs`.
  - Under OD-9 the TS client keeps getting fixes, so a single early baseline drifts.
- **Fix:**
  - Add package T-00 (sonnet, before M0): take every tool above on the TS client at a pinned commit into
    `bench-results/three-before/{gameplay,profile,steps,loading,land,pages,shots-low,shots-high,classic}`, WebGPU
    only.
  - At each parity wave's after-table, re-take the same tools on the TS client at that commit.

## 8. The meaning of bench columns changes when the client sits in a worker

- **Section:** §7 "How compared", T-01, OD-7.
- **What is wrong:**
  - "long tasks" (`PerformanceObserver`) does not exist in a worker. The baseline has 1–5 long tasks on Medium/High.
  - The `CPU×` axis (CDP CPU throttling) may throttle only the main thread. This needs checking; if so, the rs client
    looks unfairly fast.
  - `gameplay.mjs` "heap" and RSS change meaning: wasm linear memory never shrinks, and it is spread over 3–5 workers.
  - The scene fingerprint (`meshes, materials, shadowCasters…`) and the `steps.mjs` hash change meaning. OD-7 covers
    only draws.
  - The rAF interval comes from the worker's rAF.
- **Fix:** T-01 writes a column-by-column schema note:
  - long tasks become frames over budget in the client worker plus main-thread long tasks;
  - CPU throttle is checked against the worker (or the axis is dropped for rs);
  - heap becomes the sum of `WebAssembly.Memory` sizes per worker, plus JS heaps;
  - fingerprint v2.

## 9. No package builds the rs client with the `bench` feature before P5

- **Section:** A-01, D-01, T-01, T-02 (P5).
- **What is wrong:**
  - `tools/bench/lib/build.mjs` makes a `VITE_BENCH=1` build that keeps the hooks and drops `llm/`/`voice/` (290 MB).
  - A-01 builds `/rs/` without a feature switch. M0 needs `render.mjs --client rs` on a bench build.
- **Fix:** A-01 builds `client --features bench` into the bench dist when `VITE_BENCH=1`, and T-01 teaches
  `lib/build.mjs` to call it. Acceptance: `render.mjs --client rs` runs against a release-profile bench build, not
  `client-dev`.

## 10. GATE-1 and GATE-3 have no tools at M0

- **Section:** §8.2, ML-01, D-03 (P5 owns "voice and model bench pages").
- **What is wrong:**
  - `tools/llm/bench.mjs`, `tools/voice/bench.mjs` and `tools/llm/devices.mjs` read `__llmPerf`/`__voicePerf` and
    `perf()` on `llm-bench.html`/`voice-bench.html`. In the Rust client those pages arrive only at P5.
  - GATE-1's "input-to-picture delay" has no tool today.
- **Fix:**
  - ML-01 owns a Rust `llm-bench`/`voice-bench` page with the same hook names and JSON shapes.
  - D-01 adds an input-latency probe (pointer event timestamp to the presented frame's timestamp) to `render.mjs`.

## 11. About 45 test files have no named owner

- **Section:** §6.3 row 11, S-11, G-07, S-08.
- **What is wrong:** (from the file diff)
  - G-07 accepts only `classicWorlds.slow`. Unassigned:
    - generator slow pins: `connectedStreets`, `continuedPorts`, `countryBends`, `countryCorridors`, `driveways`,
      `relaidTown`, `treeCrowns`, `buildFromUses`, `landFirst`, `editSettle`, `editVillages`, `motorwayFit`,
      `sampleWorlds`;
    - other generator tests: `realTown`, `roadHierarchy`, `pullOverStreets`.
  - S-08 says only "the car tests". These are `carBodies`, `carDoors`, `carPaint`, `carRide`, `carRows`, `houseCar`,
    `builtDump`.
  - S-11 owns only policy tests. Not covered anywhere:
    - `grassUpload` → R-14;
    - `useOverlay` → R-18;
    - `neighbourGlass` → R-17;
    - `residentProps` → R-06;
    - `portraitQueue` → R-20;
    - `meshCpuCopy`, `containerReload` → R-04;
    - `carShadowMap` → R-08;
    - `signalHeads` → R-18;
    - `instancesBox` → R-02;
    - `rightHand` → S-08.
  - `newGameReport` → D-02. `isolationWorker` → A-01. `llmCpuGraph` is dropped and should be said so.
  - The "26 PlayCanvas-bound" count mixes 19 real engine tests with 7 helper imports.
  - Pure modules with no tests (`centre`, `dense`, `director`, buildmode's helpers) have no "golden tests first" step
    in G-02, G-06, G-10 or G-11.
- **Fix:**
  - Add §6.12 "tests → package", one row for each of the 205 files (port / rewrite / drop + reason).
  - Put the named slow pins into the acceptance of G-04, G-06, G-07 and G-08.
  - Add golden capture to G-02, G-06, G-10 and G-11.

## 12. Graphics presets: no per-knob mapping, and several knobs are lost or changed silently

- **Section:** §3, §6.1 row 10, OD-12.
- **What is wrong:** only MSAA, FXAA, lean targets, lamp cap, merged shadows and cloud/finish switches are named.
  These have no mention at all:
  - `anisotropy` 4/8/8;
  - `woodsCell` 100/0/0 and `?woodscell=` (dropped by "per-instance cull", not stated);
  - `streetLod`;
  - `lawnDensity`;
  - `grass` radius, density and `nearest1`;
  - `ambientRange` 0/40/60;
  - `birds` radii;
  - `residentRadius` 90/140/200;
  - `openWorld` rings, `farCull`, `woodsFar` and far plane 1800/2600;
  - `landscapeShadows`, `streetShadows`, `characterShadows` (Low false), which become cull view masks;
  - `mirrorScale`/`mirrorRate` per preset;
  - `lightingStep` 10 on Low;
  - URL overrides `?snapshot=0`, `?shadowrate=`, `?lampshadows=`, `?msaa=1|4`;
  - `cameraSensitivity`.
- **Fix:** add a §3.1 preset table: one row per knob in `quality.ts:26-217`, the pass or package that applies it,
  and kept/changed/dropped with the reason. T-06 checks it on Low.

## 13. `?diag=` switches are left to "R-01's notes"

- **Section:** §6.4 row 18.
- **What is wrong:** tools.md §12 lists 29 switches. The plan names only `albedo`, `normals`, `linear`, `shaders`.
  The rest are unplaced: `nolayers`, `noflow`, `wholeshadows`, `nowarm` (warm-up is gone: what does it mean now?),
  `notownground`, `notownbuildings`, `notownwoods`, `noimpostors`, `nofarwoods`, `noglass`, `nonight`, `freeze`,
  `nosims`, `notown`, `nobloom`. The benches use them for A/B runs.
- **Fix:** add a §3.2 table: each switch → package that implements it (or dropped + why). R-01 acceptance: `render.mjs`
  runs with every kept switch.

## 14. Shared settings and other keys must work in both directions while both clients live

- **Section:** §5 "Settings", A-06.
- **What is wrong:** A-06 tests only saves TS↔RS. Both clients write `open-sims-wasm.settings`. The TS client can
  store `renderer:'webgl'`, while the Rust client drops that field and may add new ones. Blueprints, `idyll.townTags`
  and first tips are shared too.
- **Fix:** A-06 acceptance adds a settings, blueprints and tag-filter round trip TS→RS→TS with unknown fields kept,
  and states the rule for `renderer`.

## 15. Dev page features shrink to page names

- **Section:** §6.3 row 10, D-03, §6.3 row 9 ("Clip hot-reload dropped").
- **What is wrong:** the dev pages lose their features:
  - inspect: wireframe W, bounding box B, footprint/wall P, disc R, axes A, 1.75 m figure S, far LOD L, lawn G,
    hover-to-isolate a mesh, drag-drop `.glb`, the `cargo check-glb` report, hot rebuild when `cargo art` writes;
  - gallery: flags `keys/filter/cols/gap/labels/pack/scale(≤64 residents)/still/ground/far/camera=game`;
  - clips: clock hands at one hour per second, growth stages;
  - characters: `hd/fov/skin/look=classic`;
  - the main menu's dev "Inspect models" entry.
  Wireframe and line overlays need line-list pipelines, and R-03's table has none. Clip and model hot reload are
  dropped without an owner decision.
- **Fix:**
  - D-03 lists each page's flags and overlays.
  - R-03 adds line-list debug pipelines (`dev` feature).
  - Hot reload becomes OD-18 (recommend keeping it: `cargo serve` file watch, then a reload message).

## 16. The hook list is open-ended ("…")

- **Section:** D-01, D-02, §6.3 row 10.
- **What is wrong:**
  - Not named anywhere: `__addFunds` (check, land, room), `__content`, `__showPlot`, `__clips`, `__gallery`,
    `__poses`, `__ready` (render.mjs), `__groundDrawn`, `__streetBridges`, `__streetGap` (land.mjs), `__items`,
    `__crash`, `__characters`, `__llmPerf`, `__voicePerf`, `__cars`, `__lights`, `__customise`, `__birdFly`,
    `__birdTime`, `__previews`, `__inspect`, `__result`, `__wasmPanic`.
  - `__memtrace` is dropped, but `gameplay.mjs:626` reads it.
  - `__samplers` is dropped, but land.mjs reads it.
  - `__osw` has 25 methods (game.md §2).
- **Fix:** D-02 gets a hook table (name, args, return shape, consumer file:line, client package). T-01 edits land.mjs
  and gameplay.mjs for the two dropped hooks.

## 17. CPU geometry consumers versus upload-only mega buffers

- **Section:** §2.2 Mega buffers, R-04, S-02, §7 "Model copies held 43 MB".
- **What is wrong:** objects.md §18.4 lists code that reads decoded geometry on the CPU: table tuck, held parts
  re-baked, birds' ridge, contact shapes, `objectPoints`, and town ghosts' `MeshBuffers`. `meshCpuCopy` drops the CPU
  copies of static meshes. The plan never says which meshes keep a CPU copy.
- **Fix:** R-04 states the rule (keep-CPU flag per use) with a memory test against 43 MB.

## 18. Session and HUD performance tricks are not carried into acceptance

- **Section:** G-10, U-03, R-19.
- **What is wrong:** these tricks appear nowhere:
  - the cutaway's 20–60 ms rebuild is hidden when unseen;
  - the full-town stream is deferred until the reveal;
  - catalog pictures wait until the stream is quiet, and are prefetched in idle moments on New game screens;
  - the HUD restarts from a full update after a hidden tab;
  - template builds yield a frame between templates (`hooks.pace`);
  - `setHeldObject` runs every frame and is a no-op when unchanged;
  - `FLATS_ASK_MS` polls every 250 ms;
  - PlacePill polls every 300 ms;
  - TownPanel dots update at 2 Hz, and the camera marker moves only past 0.25 m;
  - TownTags skip layout when nothing changed (`sameAsLaid`) and measure text only when it changes;
  - TownTags re-query panel boxes 2×/s;
  - the quiet HUD.
- **Fix:** list them in G-10 and U-03 with a check each (counts in `__gameStats`).

## 19. The crash path has no route from the shell to the sim worker

- **Section:** §4.2 "Crash screen", U-06, A-02.
- **What is wrong:**
  - With `panic = "abort"` the client worker dies, but "Save and reload" needs the sim worker to save. The plan does
    not say who spawns the sim worker or how the shell reaches it.
  - Today's crash kind `interface` (Svelte boundary: "the UI broke, the game is still savable") cannot be separated
    from the renderer in one wasm.
- **Fix:** the shell creates the sim worker, or holds a `MessagePort` to it, and owns "save now". Crash kinds: client
  panic / GPU lost / frames failing. U-06 acceptance: kill the client worker, then "Save and reload" keeps the game.

## 20. Font assets are not owned

- **Section:** §4.2 Text, U-01.
- **What is wrong:**
  - Today `@fontsource-variable/inter` ships woff2 subsets: latin, latin-ext, cyrillic, greek, vietnamese, plus
    italic.
  - cosmic-text needs TTF/OTF. The shell's CSS text field needs the same face.
  - There is no file path, size budget or hashed name for the font.
- **Fix:** U-01 owns `web/public/assets/fonts/` (one TTF for the atlas, the same file through `@font-face` for the
  shell), the coverage list, italic yes/no, and its gzip size in the §1.6 table.

## 21. Audio lifecycle owners are vague

- **Section:** AU-01, AU-03, §1.1.
- **What is wrong:** nothing assigns these:
  - gesture unlock, or start at once when `userActivation.hasBeenActive`;
  - suspend when hidden, after `onHide` (voices end their clips);
  - "Mute in background" 150 ms fade on blur;
  - Safari's `interrupted` resume;
  - "nothing queued while not running";
  - `__bench.mix()` fields (speaking count, duck level, limiter reduction dB, bus levels).
- **Fix:** AU-03 acceptance lists them. The shell part goes in A-02.

## 22. CI and Pages limits are not carried

- **Section:** T-05.
- **What is wrong:** T-05 does not carry:
  - the Pages site must stay ≤ 900 MB of 1 GB, now with both clients, rs wasm and symbolised `--names` copies;
  - the `wasmopt.rs` rule (never `-tnh`/`-iit` with panic=abort);
  - native `wasm-opt` instead of binaryen.js (the slow step);
  - the `ci-changes.sh` map for `crates/client/*`;
  - `cargo test -p client-*` in the rust job;
  - `check:clips` (`tools/characters/check_clips.ts` imports client code) until T-03.
- **Fix:** add them to T-05's acceptance.

## 23. Small inconsistencies

- `director` goes to G-12 in §6.2 but sits in G-10's title. Pick one.
- G-13 "remaining pure `ui/*.ts`" overlaps W0-112..118.
- ML-03: the owner names the `tokenizers` crate. Keep the own BPE in the wasm, but use `tokenizers` natively as the
  golden reference in the cargo test.
- §6.1 row 15 and the other "Hard list" rows point at sections, not packages.
