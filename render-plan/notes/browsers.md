# X-01b: browsers, cold shader cache and the model rows before v0.10.0

What `parity.md` section 5 left "not run", run on `feat/render-rs` from 4fc20fb62, 2026-12-04, on this Mac (M3 Pro,
macOS 27.2.1, **on battery** the whole time: 89 → 88 %, so every time here is comparable within this note, not with
`final-bench.md`). The M1 was unreachable: builds and runs here. Release bench builds (`cargo client-loader --bench`) of
each fix in turn; one Vite dev server (`/rs/`) plus the models' server the RS tools start (`opt=`). Everything (logs,
pictures, `result.json`s, the scripts) is in `bench-results/x01-browsers/` (git-ignored).

How the other browsers were driven: the RS tools ran unchanged through a Playwright stand-in (`pw-shim.mjs`:
`chromium.launch` opens the browser asked for, Chromium-only CDP calls become no-ops in a fresh context) and a
per-browser chain (`chain.sh`: rs-setup, rs-newgame, rs-fit, rs-graphics, rs-voices, both threads where the tool
takes `--thread`); `play.mjs` is the game run of this note (boot, `?newgame=2026` New game, 60 s sampled through
`__gameStats()` with `?gpustats`, two held views pictured, Save and quit, page reload, Continue); `cold.mjs` item 4.
Pictures are compared with `diff.py` (mean absolute RGB difference, share of pixels off by more than 16, HUD rows cut).

Two fixes were made (both verified in WebKit, both needed for Safari to show the game at all):

- **299c3d610** `fix(shell)`: Safari never left the loading screen. `crates/client/shell/src/events.rs:366` called
  `Array.from(entry.devicePixelContentBoxSize)`, which WebKit's ResizeObserverEntry does not have: the callback threw,
  the canvas stayed 300 × 150 and the menu never came. Now read only when present (the comment there already said
  Safari has no such box).
- **45a9a8593** `fix(render)`: Safari drew nothing of the game. WebKit refuses a render bundle's pipeline with no
  fragment stage ("setPipeline: validation failed"; a WebKit bug, the spec allows it), and the depth-only rows
  (`crates/client/render/src/pipelines.rs:577`: sun, lamp and pre-pass rows of object, house, trunk, foliage,
  resident_depth) are recorded into the "region" bundles (`gpu/draws.rs:1030`): every frame's encoder was invalid and
  the canvas kept the loading card. Depth-only rows now share one empty `fs` (`NO_COLOUR`). Native
  `every_pipeline_is_made_on_the_device` and the pipeline tests pass; clippy clean. Chromium cost: see item 4's A/B.

## 1. Safari (WebKit 27.2)

`safaridriver` exists but **is not enabled**: a session answers "You must enable 'Allow remote automation' in the
Developer section of Safari Settings". Not changed here (needs the owner: `sudo safaridriver --enable` and Safari ▸
Settings ▸ Developer ▸ Allow remote automation). Instead: Playwright's WebKit build (webkit-2336, user agent "Version/27.2
Safari/605.1.15", the same WebKit as the installed Safari 27.2; launched by its path, as Playwright 1.64.1 wants a newer
build), headless unless said. Real Safari itself was not driven.

| What ran | Result | Numbers | Faults |
|---|---|---|---|
| `navigator.gpu` | yes, adapter "apple"; features include `timestamp-query`, `shader-f16`, `subgroups`, `float32-filterable`, `rg11b10ufloat-renderable`; preferred format `bgra8unorm`; `maxBufferSize` 2 GB | - | - |
| Boot to the menu (worker / main) | before 299c3d610: never (canvas 300 × 150, page error). After: menu drawn, matches Chromium's (menu picture mean 0.17) | 510–591 / 525–570 ms (Chromium 464 / 475) | fixed: events.rs:366 (was **blocks release**) |
| New game, five steps (`rs-setup`), worker, 2 runs | steps 1–3 pass; step 3 takes 21.8–22.3 s (Chromium 4.2–4.9). Run 1: **"Build again" fails: `GPUDevice.createCommandEncoder: Unable to make command encoder`, the shell's crash screen**. Run 2: Build again passes (20.1 s), then step 4's card clicks miss the tool's 10 s waits (faces 12.7 s) | land 1,477–1,482, layout 3,831–3,931, town 21,821–22,333 ms | **blocks release, still open (U-15)**: the web process' 15 s IPC send to a stalled GPU process fails, so no encoder; not re-tested under the GPU-hang rules (U-15); before them looks like too many command buffers in flight in WebKit's queue while the town is uploaded (the main thread does not hit it). Before 45a9a8593 (no frames presented) it got through to the game, with two clicks in steps 4/5 lost on the frozen picture |
| Same, main thread | 27 / 27 pass | land 1,445, layout 3,541, town 5,711, build again 9,997, cards 5,368, faces 11,300, Move in 7,251 ms | slow (faces 11.3 s against 1.2–1.5 s), see the frame rate below |
| New game, Save and quit, Continue, New game again (`rs-newgame`) | 12 / 12 both threads | worker: up 9,063, back 1,785, Continue 723, again 6,426; main 8,047 / 2,006 / 1,250 / 6,898 ms | - |
| Play 60 s (`play.mjs`), worker and main, headless and headed | the game runs and plays (clock, household, saves) but at **10 fps at most**: every frame waits ~230 ms for the GPU's "work done" (and `mapAsync` ~231 ms), rAF called 4.4 times a second; the GPU passes it times sum to only 12.6–18.8 ms (Chromium 5.8–6.2), the CPU frame 2.2–2.9 ms. An empty submit's work-done answers in < 1 ms in the same WebKit | fps 10.0 (the client clamps a frame at 100 ms, `frame.rs:23`, so the real rate is lower: 4.4 fps measured on the main thread); GPU (timestamps) 12.6–13.7 ms; main 9.8 / glass 6.8 / sun still 1.9 / pre-pass 1.4 ms against Chromium's 4.4 / 3.1 / 0.45 / 0.27 | **fixed a91c4e16b (U-15)**: WebKit re-checks every `drawIndexedIndirect` in a render bundle at each `executeBundles`; on WebKit those draws now go straight into the pass: 60+ fps headless, work done 13 ms. Longer play falls to 25–39 fps (U-15, open) |
| Pictures against Chromium (same world, held views, time frozen) | the town view matches but for cloud shadows and tree filtering; **the played home's floors are not drawn** (the lawn shows through the rooms: wood, tiles and the chequered kitchen missing), no WebGPU message | near 4.96 / 7.7 %, wide 6.20 / 8.0 % (Brave 0.17 / 0.58, Firefox 0.48 / 0.97, Chromium worker vs main 1.20 / 1.58) | **fixed a91c4e16b (U-15)**: the same WebKit bundle path dropped the floors' draws; near now 1.61 / 1.7 %, wide 2.90 / 2.3 % (clouds, name labels) |
| Build mode (`rs-fit` part 3) | **not verified**: the ghost did not follow the pointer within the tool's waits, and the parts after it (saves, settings, voices) ran into the item left in hand; at 4–10 fps every per-frame answer comes late. Keys themselves arrive (Space holds time, 2, Escape's pause menu, B: `input.mjs`). `rs-buildmode` cannot run in this worktree in any browser (its `review-stage` state is not there) | rs-fit 17 / 29 run checks pass, twice (once alone) | follows the frame rate fault |
| Save + Continue, reload | Save and quit → menu → page reload → Continue: the same household | reload to the menu 830–888 ms, Continue after it 725–1,032 ms | one "Fetch API cannot load …/assets/manifest.json due to access control checks" after a reload (note; `shell_ui.rs:451`/`:913` fetch it) |
| Settings Low / Medium / High (`rs-graphics`) | Shading applies at once (mean 28.4 against 1.12 held still); Graphics Low stored and the next Load comes up on Low with a new pipeline set (4,105 ms), Settings → Medium → Continue on Medium (3,479 ms). 4 checks fail: WebKit stores a setting 778 ms after the click, the tool reads at 300 ms (tool timing), and the reload check that follows from it | - | note (tool margin) |
| Voices (`rs-voices`) | speech loads on the GPU, lines spoken with mouths and subtitles; first piece 114 ms, rtf 0.046. Auto's step-down to the processor on slow frames did not fire in the test's window | 12 / 15 | follows the frame rate |
| Both threads | as above: worker fails Build again, main gets through | - | - |
| Hard reload | Playwright's reload (WebKit has no cache-bypassing reload there); boots and continues as above | - | a real hard reload in Safari not run |
| Language model in WebKit (bonus) | `tools/llm/bench.mjs` through the stand-in: 5 lines in 212–535 ms | decode 363 tok/s, prefill 510 / 91 ms | - |
| TS client in WebKit (writes the save rs-fit and rs-graphics continue) | works, with "Importing a module script failed" and "…glb?v=… due to access control checks" page errors | - | note (TS only) |

## 2. Firefox 161.0.1

| What ran | Result | Numbers | Faults |
|---|---|---|---|
| `navigator.gpu` | **on by default** on macOS (fresh profile, no prefs); adapter info empty; features include `timestamp-query`, `shader-f16`, `dual-source-blending`. Headless Firefox has `navigator.gpu` but no adapter, so the runs are headed | - | - |
| Driving it | Playwright's own Firefox (1555) does not start here ("Could not find profile folder"); the installed Firefox through WebDriver BiDi (`firefox.launch({channel: 'moz-firefox', executablePath})`) | - | - |
| What a player without WebGPU sees (`dom.webgpu.enabled` false, `nogpu.mjs`) | the shell's screen "This browser can't draw the game / The game needs WebGPU, and this browser has none here.", Reload, Save a debug report; no hang | 477 ms (worker), 276 ms (main) from the page | **should fix**: it says what is wrong but not what to do: name a browser that works (a Chromium browser or a recent Firefox), and Reload as the first button cannot help (`crates/client/shell/src/crash.rs:113`) |
| Boot to the menu | the first ever run took 17.1 s (Firefox's own Metal shader cache cold); later runs | 630–711 ms | note |
| Five steps, worker / main | 27 / 27 both | worker land 1,869, layout 3,326, town 4,689, build again 5,308, faces 1,504, Move in 3,542 ms; main 1,677 / 3,311 / 4,228 / 4,756 / 1,226 / 3,485 | - |
| New game, Save and quit, Continue, New game again | 12 / 12 both | worker up 7,687, back 289, Continue 218, again 5,223; main 7,776 / 314 / 850 / 5,148 ms | - |
| `rs-fit` (Continue of a TS save, HUD, planner, **Build mode** buy/move/wall/paint/undo, save/export/import/Load, settings, sound, voices, the TS reading the RS save back) | 46 / 46 | - | - |
| Settings Low / Medium / High (`rs-graphics`) | the game up on Medium and a same-preset Load (3,917–4,030 ms, no new set) pass; then the tool breaks twice: its `pixels()` returns a 5.7 M-number array through `evaluate`, which Playwright's BiDi bridge drops ("Execution context was destroyed"); no navigation in the page (Space, keys checked by `input.mjs`) | - | the preset switch is **not verified** in Firefox (tool limit); rs-fit's stored setting passes |
| Play 60 s, worker / main | 60 fps (the headed window's 60 Hz), 0 errors | GPU 6.86 / 6.93 ms, CPU 2.02 / 1.92 ms; boot 711 / 630, New game 7,368 / 7,461, reload 849 / 947, Continue 228 / 340 ms | - |
| Pictures against Chromium | match | near 0.48 / 0.7 %, wide 0.97 / 0.9 % | - |
| Voices | 15 / 15: GPU first piece 207 ms, rtf 0.119; the step-down to the processor and speech there (rtf 2.34) | - | - |
| Language model in Firefox (bonus) | 5 lines in 700 ms each | decode **80 tok/s** (Chromium 427), prefill 601 / 98 ms | **should fix (later)**: Firefox answers `onSubmittedWorkDone` (and readbacks) about 100 ms late, always (`done.mjs`: 99–101 ms, Chromium and WebKit < 1 ms); the LLM's 8 tokens a chain then cap it at 80 tok/s. Lines still well inside 3.5 s. Frames are not affected (the in-flight cap absorbs it) |
| Hard reload | BiDi has no cache-bypassing reload in Firefox 161; a plain reload continues as above | - | not run as a real hard reload |

## 3. Brave 1.86.62 (Chromium 158.0.8127.108)

Playwright's Chromium driver with Brave's binary (`CHROME=…`, the tools' own switch), a fresh profile each run.

| What ran | Result | Numbers | Faults |
|---|---|---|---|
| Boot | menu as Chromium's | 2,709 ms on a fresh profile (Chromium 464; Brave's first-run work) | note |
| Five steps (worker) | 27 / 27 | land 1,563, layout 2,963, town 4,225, build again 4,132, faces 1,313, Move in 2,961 ms | - |
| New game, Save and quit, Continue, New game again | 12 / 12 | up 6,901, back 282, Continue 211, again 4,252 ms | - |
| Play 60 s, reload, Continue | 60 fps (headless 60 Hz), 0 errors, same household after the reload | GPU 8.22, CPU 2.75 ms; reload 817, Continue 288 ms | - |
| Pictures against Chromium | match | near 0.17 / 0.3 %, wide 0.58 / 0.7 % | - |
| Voices | 15 / 15: first piece 79 ms, rtf 0.054; processor rtf 2.11 | - | - |

Chromium 156 (Playwright's) in the same session for reference: boot 464 / 475 ms, New game 6,759 / 7,439, reload 819 /
852, Continue 820 / 218 ms, 60 fps, GPU 5.83 / 9.27, CPU 2.54 / 2.20 ms (worker / main), 0 errors.

## 4. Cold shader cache (Chromium, worker, Medium, 1920 × 1080, `?newgame=2026`)

Cold: Metal's cache of Playwright's Chromium GPU helper emptied first (`$(getconf DARWIN_USER_CACHE_DIR)com.google.chrome.for.testing.helper/com.apple.metal`, 2.7 GB, only the test browser's), a new profile, `--disable-gpu-shader-disk-cache`. Warm: one kept profile and Metal's cache as the round before left it (a priming round 0 first). The site's storage cleared each round.

| Round | Boot to menu | New game to the game up | Longest task | Frame gaps > 50 ms / worst |
|---|---|---|---|---|
| cold 1 / 2 / 3 | 3,739 / 3,686 / 3,738 ms | 7,035 / 6,962 / 7,062 ms | 393 / 398 / 400 ms | 21 / 20 / 19; 650 / 650 / 683 ms |
| warm 1 / 2 / 3 | 352 / 364 / 345 ms | 6,798 / 6,821 / 6,802 ms | 393 / 393 / 396 ms | 19 / 21 / 19; 617 / 617 / 683 ms |
| cold − warm (medians) | **+3.37 s** | +0.20 s | none | none |

The cold cache costs the boot (the pipeline set is made behind the first loading screen) and nothing after: no
pipeline stall in the game, the long task and the gaps are the same warm (they are the New game's own, every round).
The first in-game frame came 1.04–1.07 s after the game was up in every round, cold or warm (measured by polling
`framesDrawn`; the same both ways). Firefox's own first boot (cold) was 17.1 s against 0.63–0.71 s after (item 2).

A/B of 45a9a8593 (the empty fragment stage on the depth rows) in Chromium, `render.mjs --throughput`, village,
Medium, 2 rounds each, same session (`ab/`): no cost.

| Build | Orbit day fps / GPU ms | Town day fps / GPU ms |
|---|---|---|
| before (4fc20fb62's `pipelines.rs`) | 280.0, 279.6 / 2.8 | 75.1, 74.6 / 12.5, 12.6 |
| after (45a9a8593) | 279.0, 280.1 / 2.8 | 75.1, 74.5 / 12.5, 12.6 |

## 5. Language model and voice rows (Chromium 156, headed, the Rust client's `rs/llm-bench.html` and `rs/voice-bench.html`)

`bun tools/llm/bench.mjs --url …/rs [--cpu]` and `bun tools/voice/bench.mjs --url …/rs [--device cpu]`, as GATE-3.
This worktree had no `model.llpkz` or `tokenizer.lltk` under `web/public/llm/` (git-ignored; copied from the main
checkout to run; the first runs failed "incorrect header check" and "not an LLTK file").

| Measure | GATE-3 (Rust spike) | GATE-3 "today" (TS) | Now (Rust client) | Holds? |
|---|---|---|---|---|
| LLM decode, GPU | 398.1 / 400.8 tok/s (cold / warm) | 206.4 / 206.5 | **427.0 / 426.7** (426.7–427.8) | yes, +7 % |
| A written line (5 game asks, greedy) | first 954–959 ms, next 176–217 ms | 242–344 ms | first 465–468 ms, next 120–182 ms; sampled 104–197 ms | yes (3.5 s budget) |
| Prefill uncached / cached | 930–937 / 153–159 ms | 178 / 31 ms | 445–447 / 79–80 ms | better |
| Model load | 1.3 s | 1.1–1.5 s | 1.3 / 1.4 s | same |
| LLM one CPU thread | 7.9 tok/s | 2.4 tok/s | **7.9 tok/s** (prefill 6.3 s for the long prompt) | same |
| Speech, GPU (8 bench lines) | about 36× (estimate; ML-02 measured 36.6×) | 26.8× | **37.3×** (12.2× the 0.65 s line, 50.4× the 12.9 s one) | yes |
| First word (speech of the shortest line, GPU) | 83 ms for a 3 s line (estimate) | - | 53 ms the 0.65 s line, 91–96 ms 3 s lines; in game the first piece 79 ms (Chromium/Brave), 114 ms (WebKit), 207 ms (Firefox) | yes |
| Voice GPU memory | about 110 MB (estimate) | 130.8 MB (peak 345) | 112.6 MB loaded, 135.1 MB peak | yes (≤ 131 loaded) |
| Speech, CPU | 1.3–1.4× (estimate, simd) | 2.1–2.5× (2 threads) | **0.6×** (0.3–0.6×; warm-up 2.3 s; worker 283.6 MB) | no: slower than real time, as ML-02's reference path (0.53×); the game's step-down speaks at rtf 2.1–2.3 there. Known (ML-02/05), **should fix** before relying on the CPU fallback |

## What was not run

- Real Safari (safaridriver not enabled; see item 1) and a real cache-bypassing hard reload in Safari or Firefox.
- The M1 (unreachable).
- `rs-buildmode` (needs the `review-stage` state, absent here, in every browser); Build mode in Safari (frame rate).
- The preset switch in Firefox (tool limit over BiDi).
- The Safari faults: the 230 ms GPU queue and the missing floors fixed in a91c4e16b; the worker command-encoder crash
  open (U-15). The unfixed build in WebKit hung the Mac's GPU (U-15): never run it there again. Round 2 under the
  owner's watchdog stopped at single ~0.5 s late work-done answers in game (main thread; one coincides with a 427 ms
  main-thread block): the worker run, New game 3/3 and Build mode in WebKit wait on that (U-15).

## Supported browsers (for README / Credits)

Chromium-based browsers (Chrome; Chrome for Testing 156 and Brave 1.86 checked) and Firefox (161 checked, WebGPU on by
default), on macOS; not Safari yet (after a91c4e16b it plays at the display's rate with the floors drawn, headless; the
worker-thread crash in New game is not closed, U-15). Edge, Windows and Linux were not checked.
