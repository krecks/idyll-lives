# The `window.__*` hooks (D-01)

Every hook the TS client puts on `window` (or a worker's scope), what it takes and gives, who reads it, and which
package gives the Rust client its counterpart. Written by D-01 before any hook (RUST-PLAN.md 8.3); D-02 and D-03 work
from it. Sources: `web/src` at `feat/render-rs` (3f7aa7fc6), the readers in `tools/bench/*.mjs`.

## How a hook works in the Rust client

- **Only in bench builds** (`client --features bench`; `cargo client-loader --bench`). The client names its hooks
  (`ToShell::Hooks`); the shell (`client-shell/src/hooks.rs`) makes each one a function on `window` (`__gameStats`) or
  a method of an object on `window` (`__bench.pose`). A release client names none, so its page has none.
- **Every call returns a Promise.** It is posted to the client (`ToClient::Hook { id, name, args }`, the arguments as
  a JSON array, at most 3) and answered by id (`ToShell::Answer`): resolved with the JSON value (`undefined` when the
  hook returns nothing) or rejected with an `Error` carrying the message. A client that stops (panic, lost device)
  rejects every call still waiting. Calls that wait for frames (`settle`, `counts`, `run`, `hour`, `load`) are answered
  when those frames are drawn: the tools act and then read, with nothing racing.
- **Every time is taken in the client's thread** (its frame callbacks and `worker::now()`), never on the page: the
  page's `requestAnimationFrame` says nothing about a client in a worker.
- **Values the tools poll without arguments** in `waitForFunction` stay plain values on `window`, set when the client
  says so (`ToShell::Mirror`): `__benchReady`, `__benchResult`, `__ready`. No 10 Hz mirror: set on change only.
- **Values, not engine objects.** What the TS hook handed out live (`__content`, `__renderer`, `__controls`) becomes
  functions answering plain data. `__scene`, `__app`, `__lib` (PlayCanvas objects) are dropped.
- **For the tools (T-01):** `page.evaluate(() => window.__x(…))` already waits for a returned Promise; a call site that
  uses the value inside the page (`window.__camera().radius`, `__osw.home().x`) needs an `await`. The mirrored values
  need none.

Shapes below are TypeScript-like; `?` marks a field that may be missing or null.

## Bench and measuring (D-01, done)

| Hook | Arguments | Returns | Readers | Rust |
|---|---|---|---|---|
| `__benchReady` (value) | - | `true` once a `?bench=` page's warm-up is over | `lib/browser.mjs` `openBench` (default key), `render.mjs --shots`, `keep.mjs` | D-01: mirrored |
| `__benchResult` (value) | - | `BenchResult` (`debug/bench.ts`): `ok, error?, version, scene, label, url, flags, startedAt, machine{userAgent, devicePixelRatio, screen, cores, adapter}, frames, secs, fps, interval: Stats?, cpu{frame, update, render: Stats}?, gpu{frame: Stats?, source, overlapped, passes[{name, ms, frames}]}, drawCalls{total, shadow, mirrors}, triangles{…}, passes: RenderPassInfo[], pixelSamples, targetBytes, residentsMs, lightingPerSecond, reflectionsPerSecond, sunShadowsPerSecond{whole, moving}, sunShadowWhy{why, by}, longTasks{count, maxMs, totalMs}, over33, slow[{at, ms, building}], render{…}, fingerprint`; `Stats = {avg, p50, p95, p99, max}`. The Rust client adds `client: "rs"` and `thread: "worker" \| "main"`. | `render.mjs` (matrix) | D-01: mirrored |
| `__ready` (value) | - | `true` once a dev page drew | `render.mjs --pages`, `check.mjs` | D-03 (dev pages); D-01 carries it (`Mirror`) |
| `__bench.pose` | `BenchPose {cam?, at?, radius?, beta?, alpha?, tx?, tz?, over?: 'centre'\|'home', walls?: 'up'\|'cutaway'\|'down'\|null, townCentre?}` | `undefined`; the pose held, what it leaves out the defaults | `lib/browser.mjs` `step`, `render.mjs --shots`, `roadShots.mjs`, `state.mjs` | D-01 (held; the camera that obeys it: R-03 / G-01) |
| `__bench.hour` | `hour: number \| null` | `undefined` once a frame at that hour is drawn | `lib/browser.mjs` `step` | D-01 (held; the light: R-0x) |
| `__bench.freeze` | `on: boolean` | `undefined` | scripts | D-01 |
| `__bench.settle` | `{limitMs?}` (60 000) | `undefined` once the picture is ready (TS: focus, streaming, builds, textures, birds, 3 frames) | `lib/browser.mjs` `step` | D-01; P2-PARITY: 3 drawn frames once no lot builds and the street's chunks round the camera are planned, up and swapped in and its windows are lit as the hour has them (`LotView::busy`, `Street::settled`); textures and birds not waited for |
| `__bench.counts` | `frames: number` | `BenchCounts {frames, sum, mean: {draws, shadowDraws, mirrorDraws, triangles, shadowTriangles, mirrorTriangles}, medianDraws, sun: SunDraws}`; `SunDraws = {whole, moving, why: {}, by: {}}` | `render.mjs --shots --counts` | D-01 (draws are the renderer's commands, OD-7) |
| `__bench.walls` | `'up'\|'cutaway'\|'down'\|null` | `undefined` | scripts | D-01 (held) |
| `__bench.view` | - | `BenchView {cam, at, hold, orbit{radius, beta, tx, tz, town}, alpha, over, walls}` | scripts | D-01 |
| `__bench.release` | - | `undefined`; the camera the player's again | scripts | D-01 |
| `__bench.reset` | - | `undefined`; the page's own pose, hour and freeze again | `lib/browser.mjs` kept pages, `keep.mjs` | D-01 |
| `__bench.idle` | `on: boolean` | `undefined`; nothing drawn while on | `lib/browser.mjs` kept pages, `keep.mjs` | D-01 |
| `__bench.load` | `state: string` (JSON, or a name in `debug-states/` or `public/bench/`), `{settle?}` | `Loaded {tick, upMs, settledMs}` | `steps.mjs`, `create.mjs`, `state.mjs` | D-01 fetches and checks the state; starting it as a game: G-01 |
| `__bench.step` | `ticks: number \| null` | `undefined`; fixed-step playback | scripts | D-01 (held; the game's fixed step: G-01) |
| `__bench.run` | `frames: number`, `{ticks?, pose?: CameraPose \| {over, radius, beta?, alpha?}, settle?, speed?}` | `StepRun & {settleFrames}`: `frames, ticks, ms, draws[], shadowDraws[], mirrorDraws[], triangles[], sunStill[{frame, why[]}], sunShadows: SunDraws, drawsMean, drawsMin, drawsMax, hash (FNV-1a), building: [string, string], lateBuilds[]`; the Rust client adds `preDraws[]`, `lampDraws[]` (its `shadowDraws` and `mirrorDraws` are counted from FIX-P3-H on, and are in the hash) and `split: {cpuMs, simWaitMs, gpuWaitMs}` (the client thread's frames; its waits for the ticks and for the GPU's "work done", which overlap) | `steps.mjs` | D-01; G-01's ticks (FIX-P3-D); FIX-P3-H: a counted frame is drawn as soon as its ticks ran and the GPU has done the frame before, off the refresh |
| `__bench.state` | - | the game's state, JSON text | `state.mjs` | D-01 gives the loaded state; the live one: G-01 |
| `__bench.draws` (new, FIX-P3-H) | - | `{rows: [{core: 'lot'\|'side', view, phase, kind, issued, live, instances, regions, whole, near, gone}]}`: the lot's draw commands as each view's bundles were last recorded, and of them those the cull left something to draw (the indirect arguments read back; a view not culled since its regions last changed reads 0 live); `whole`, `near`, `gone`: `[issued, live]` of the commands of a region drawn whole, of batches only within the bundle's margin of the view, and of batches that have left it since the bundle was recorded | `steps.mjs --census` | FIX-P3-H |
| `__bench.input` (new) | `on: boolean` | `{on, moves, toFrame: Stats?, toGpuDone: Stats?}` so far; `true` starts over and makes a drag change the picture | the input-to-picture row of section 7 (T-00 / T-01) | D-01 |
| `__gameStats` | - | `RenderStats & {gpuPasses: [{name, ms, frames, own, count, share}], simMemoryBytes: number \| null}` (per pass name; rs: `own`, `count`, `share`, PERF-1) | `gameplay.mjs`, `room.mjs` (`?gpustats`) | D-01 (`simMemoryBytes`: A-03's reports) |
| `__memCensus` | - | `MemoryCensus {storage: {kind: {count, bytes, released, gpuBytes}}, textureLevels, texturesWithLevels, modelFiles{files, pieceBytes, clipBytes}, owners{}}`; the Rust client adds `textureGpuBytes` and `wasm: {client: bytes}` | `gameplay.mjs` | D-01 (each package adds its buffers; the other workers' memories: D-02) |
| `__perfReport` | - | `PerfReport {entries: PerfEntry[], longTasks: [{start, ms, phase}], droppedFrames: [{at, gap, phase}], slowest: PerfEntry[]}`; `PerfEntry = {name, start, ms, detail?}` | `profile.mjs`, `loading.mjs`, `gameplay.mjs`, `townShots.mjs` | D-01 (frames and long frames of the client's thread); spans: D-02 |
| `__camera` | `pose?: Partial<CameraPose> & {y?}` | `CameraPose {alpha, beta, radius, target: [x, y, z]}` | `check.mjs`, `land.mjs`, `room.mjs` | D-01 (held; the game camera: G-01) |
| `__benchResult` POST | (the dev server's `/__debug/bench`) | - | the dev server writes `bench-results/` | dropped for now: the tools read `__benchResult` |

## Game, world and tools (D-02)

**The session's part is up (G-10)**: where a game is played (`/rs/`, `?bench=`), a bench build answers, from the
session itself (`client_game::session::hooks`, put up by `app/src/main_loop/lot_view/play.rs`): `__osw.view, home,
structure, plan, objects, steps, watch, openings, wallLooks, floors, build, sims, townFile, snapshotMinute,
simScreen, project, send, save, autosave`; `__send`, `__world` (the things with each lamp's `off`, the lots, flats,
households, who lives in town: not the walls and meshes), `__items`, `__addFunds`, `__showPlot`; `__controls.follow,
inspect, lookAt, lookInside, setStorey, setSpeed, walkTo, useObject, frameHouse, setWallMode, setMode,
setBuildTab, enterWalk, exitWalk` (the last two G-12's); and `__gameStats().session` (the cost rules' counts, the
state's generations, the session's share of a frame; G-12's `overlays` (P3-FIT: with `bubbleTexts`, the lines shown in speech bubbles), `shots`, `walkViews`, `steers`, `walking`,
`watching`). Its own, for `rs-session.mjs`: `__osw.session` (the state the golden trace compares, with the clock, the
funds, toasts, the feed), `__osw.pick(x, y)`, `__osw.key(key)`, `__osw.click(x, y)`, `__osw.openMenu(id)`,
`__osw.visible(on)`. The sound's (AU-03, `client_audio::hooks`, in `play.rs`): `__osw.sound()` (the world's loops, places, piece, sounds once, steps, street), `__osw.mix()` (null before sound can play), `__osw.soundOf(object, use, anim?, recipe?)`, and `__gameStats().session.sound` (what the producer did: records, uploads, the engine's voices playing, peak, errors, quanta over budget).
G-11's (Build mode, for `rs-buildmode.mjs` and `room.mjs --client rs`): `__controls.setBuildTool,
startPlacing, startMoving, rotatePlacing, toggleEyedropper, undo, redo, buildGarageAtDrive, setPorchMode`;
`__osw.setBuildLook(look)` (what the tool panels set), `__osw.buildPreview()` (what Build mode shows: the ghost,
edges, films, arrows with their places, the grid, the left drag), `__osw.held()` (the thing hidden where it stood),
`__osw.lot()` (the walls, garages, porches and porch pieces); `__camera(pose?)` poses the game's own camera (the
lot view answers before D-01's held pose); `__gameStats().session.busy` (the lot, street or plants still building)
and `.buildShows` (Build mode's previews put on the lot: count, mean and most ms). **D-02's (`client/app/src/hooks/`, `bench` builds; `rs-debug.mjs` checks them)**: `__sims`, `__cars`, `__lights` (the TS's
shapes; rows past the snapshot are left out, not NaN), `__content()` (`{needs, skills, socials, phoneActions, objectIds}`)
and **`__content('object', id)`** (the definition, `null` when there is none: this replaces the TS's `__content.object(id)`;
`check.mjs` edited), `__places()` (`template` is always null: `houses.json` is not loaded by the client), `__lookInside(name,
storey = 0)`, `__customise(id | null)`, `__crash('panic' | 'throw' | 'hang' | 'render')` (the first three to the sim
worker, `render` panics the client's next frame: its calls then reject), `__osw.focusSim(id)`, `__osw.stats()` (the same
as `__gameStats()`), `__renderer.objectClips(id)` (`[name, {kind, time, duration}][]`), `.objectMotions(id)`,
`.objectBox(id)` (`{height, bottom}`), `.cameraInfo()`, `__birds()` (`{stats, inside, birds}`), `__birdFly(id, where)`,
`__birdTime(scale)`. Answers `null` where the TS's did (`__lookInside`, `__content`, `__renderer.*`); the rest say
`undefined` for nothing. **Refused with an error, not faked**: `__renderer.objectPoints` (no CPU copy of a model's
vertices is kept) and `__renderer.keepRoof` (no such switch). **Not up** (their screens are P4's or the tool is
gone): none now (`__townEditor` is U-07D's, below). **U-07E's**: `__land` (all of `landHook.ts`'s members, and `__land.sample(points)`,
this client's own: `[height, wet, free]` of many points at once, since its hooks answer from the worker) and
`__landDebug.settled()`, from step 1's stage (`setup/land_stage.rs`) and from Build mode's Land tab in the game
(`lot_view/land.rs`); `__streetBridges`, `__streetGap`, `__groundDrawn` in the game answer what this client knows
(no surface the street and the landscape share yet: `onLand` false, the gap and the built height null). The shell's
hooks take five arguments (`__land.stroke(tool, points, radius, strength, height)`).
`__perfReport`'s `entries` have the client's own spans (`world build`, `save`, `session: start → shown`, `menu: saves`,
`menu: backdrop`, `new game: data`, `new game: make` with the step's title, `street: plan`, `street: models`,
`street: stream`) with the job workers', `slowest` those over 20 ms; `__memCensus().alloc` and
`__gameStats().frameAllocs` are the counting allocator's. **D-02B's**: `__threads()` (`ThreadStats` of
`debug/threads.ts`: `overall {cores, busyCores, memoryBytes, isolated}`, `main` the client's thread `{busy, frameWork,
longTasks, longestTaskMs, heapBytes}`, `sim` the sim worker's last report, `voice` and `llm` the ML services' (null
before they are made)); `__llmBench()` (the model's device test in the game's client over the game's services: the
`DeviceReport`, null when stopped; the report kept in `localStorage` as Settings keeps it). `__wasmPanic` stays a
worker's own: the sim worker's panic hook (A-03) and now the ML worker's (`ml_main`), which tells the service as an
error that restarts the worker (`tts.worker.ts`' behaviour), so a panic in a model is never a reply that never comes. A
call made after the client stopped is refused at once (the shell's `hooks::call`), not left waiting. F8 (and the
session's `debugReport`) keeps a debug report through the dev server's `/__debug/report`; a `dev` build keeps the dev
play log (`/__debug/devlog`), both `client/app/src/debug/`. Off the game (D-02C) F8 keeps the TS's `basicReport` (no
save), with New game's state as `newgame.json` on its steps; the crash screen (the shell's DOM) keeps the report the
client made as it stopped ("Save a debug report", F8); `?debugReport=<name>` reopens a step's report at its step (step 1,
else step 2) or a game's report in its game with its camera.

| Hook | Arguments | Returns | Readers | Rust |
|---|---|---|---|---|
| `__osw` | object, 25 members: `simScreen(id)`, `focusSim(id)`, `stats()`, `view()`, `project(x, y, z)`, `home()`, `snapshotMinute()`, `renderer` (dropped), `structure()`, `townFile()`, `send(cmd)`, `sound()`, `mix()`, `soundOf(object, use, anim?, recipe?)`, `save(id)`, `autosave()`, `plan(id)`, `objects()`, `steps`, `watch`, `openings`, `wallLooks`, `floors`, `build`, `sims` | each as `game/session.ts:2456`: `{x, y}?` screen points, `RenderStats`, `PlotInfo & {storey}?`, the snapshot's minute, `{fences[], walls, openings[], diagonals[], funds}`, `[{id, def, x, z, rot, turn, offset}]`… | `gameplay.mjs`, `land.mjs`, `loading.mjs`, `scene.mjs`, `steps.mjs` (`snapshotMinute`) | D-02 |
| `__sims` | - | live residents (`liveSims`: id, name, place, action, needs…) | `check.mjs`, `room.mjs` | D-02 |
| `__send` | `cmd: Command` | `undefined` (the command sent to the sim) | `check.mjs`, `room.mjs` | D-02 |
| `__world` | - | the world structure with lamps (`withLamps(world)`) | `check.mjs`, `room.mjs` | D-02 |
| `__controls` | object: `GameControls` + `follow(id, view?)`; used: `follow, lookAt, lookInside, setBuildTab, setMode, setStorey, walkTo` | each `undefined` or the control's value | `check.mjs`, `land.mjs`, `room.mjs` | D-02 |
| `__showPlot` | `i: number` | `undefined` (that lot viewed) | `check.mjs` | D-02 |
| `__items` | - | `ItemPlacement[]` seen last | README | D-02 |
| `__cars` | - | `[{car, x, z, yaw, shown, kind}]` | - | D-02 |
| `__lights` | - | `[{head, x, z, yaw, shown, state: 'red'\|'amber'\|'green'\|'walk'}]` | - | D-02 |
| `__content` | - (TS: the content object) | becomes a function: the content as JSON (`needs, object, phoneActions, skills, socials` read) | `check.mjs` | D-02 |
| `__addFunds` | `amount, household?` | `undefined` | `check.mjs`, `land.mjs`, `room.mjs` | D-02 |
| `__customise` | `id: number \| null` | `undefined` (the colour studio) | - | D-02 |
| `__crash` | `'panic'\|'throw'\|'hang'\|'render'` | `undefined` | README | D-02 |
| `__wasmPanic` | `message` (sim worker scope, called by the sim's panic hook) | - | the sim worker itself | D-02 (A-03's worker) |
| `__land` | object (`?debug`, step 1): `stroke, undo, redo, stats, pick, free, heightAt, refusal, nearestRoad, wet, findFree, findWater, pan, zoom, simWet` | each as `ui/land/landHook.ts` | `land.mjs` | D-02 |
| `__landDebug` | object: `survey, mound, pond, river, settled` | stamps' timings; `settled()` a Promise | `land.mjs` | D-02 |
| `__renderer` | object (`?debug`): `objectClips(id)`, `objectMotions(id)`, `objectPoints(id, max?)`, `cameraInfo()`, `keepRoof(on)`, `objectBox(id)` | `RendererDebugHooks` (`render/types.ts:456`): Maps become `[name, info][]`, `Float32Array` a number array | `check.mjs` | D-02 |
| `__streetBridges` | - | `{decks, onLand}` | `land.mjs` | D-02 |
| `__streetGap` | `points: [x, z][]` | `number \| null` (most metres between street and ground) | `land.mjs` | D-02 |
| `__groundDrawn` | `points: [x, z][]` | `[{built, terrain, grass}]` | `land.mjs` | D-02 |
| `__places` | - | `Promise<PlaceSeen[]>` `{name, kind, plot, template, w, d, storeys, hours?…}` | `check.mjs` | D-02 |
| `__lookInside` | `name, storey = 0` | `number \| null` (the lot) | `check.mjs` | D-02 |
| `__birds`, `__birdFly`, `__birdTime` | -, `(id, where)`, `(scale)` | the birds' debug state; `undefined` | dev | D-02 |
| `__townEditor` | (TS: the editor object) | an object of functions (U-07D, bench builds, New game's steps 2 and 3): `draft()` (the plan as JSON), `settling()`, `state()` (`create.mjs`'s `__bench.state()`), `bench(name, args)` (`create.mjs`'s `__bench` helpers: `lot`, `road`, `spots`, `stroke`, `buildable`, `civicSpots`, `villageSpots`, `village`, `villageMoves`, `built`, `pick`; U-07G: `zoneStroke`, `zones`, and in step 2 on the land stage; U-07K: `state()` says `moving` and `moveGhost`, the town's box under the pointer while "Move the town" is in hand), `hover(points)` (the tool in hand's work a pointer move, for the TS's `stageTool.hover` loops), `startFrames()`/`stopFrames()` | `create.mjs` | U-07D, U-07G, U-07K |
| `__voices` | (TS: the voice object, `?debug`) | the voices' state as JSON | dev | D-02; ML-05 put up `__voices.stats()` (the director's counts, the services, `heard`, the subtitles `said`, the rows whose `mouths` move and their `segments`), `__voices.say(id, text)` and `__voices.stall(ms)` (a bench build's checks, `rs-voices.mjs`) and `__gameStats().session.voices` |
| `__llmBench` | - | `DeviceReport \| null` (the model's device test) | dev | D-02 |
| `__memtrace` | `top?` | - | `gameplay.mjs` (`?memtrace`) | dropped (T-01 edits the reader) |
| `__samplers` | - | - | `land.mjs` | dropped: WebGL2 texture units (T-01) |
| `__scene`, `__app`, `__lib` | - | PlayCanvas objects | README | dropped |
| `__skyEnv` | - | the page's early sky fetch handed to the renderer (not a hook) | - | dropped: the shell fetches the sky file (A-05) |

## Dev pages (D-03) and model benches (ML-01)

| Hook | Arguments | Returns | Readers | Rust |
|---|---|---|---|---|
| `__gallery` | object: `keys`, `aim(n)`, `characters` | `undefined` for `aim` | `check.mjs` | D-03 |
| `__clips` | object: `set, play, solo, benches` | `undefined` | `check.mjs` | D-03 |
| `__poses` | object: `advance(seconds, fps?)`, `error` | `undefined` | `render.mjs --pages` (`prepare`) | D-03 |
| `__bench` (characters page) | object: `cells`, `advance(seconds, fps?)`, `characters`, `camera` | the page's own, not the game's `__bench` | `render.mjs --pages` | D-03 (another name on the Rust page, so it never meets D-01's) |
| `__inspect` | object: `select, set, play, solo, current` | `undefined` | dev | D-03 |
| `__characters`, `__stance`, `__friendly` | (`?debug`) the residents' module and two tables | live objects | dev | D-03 (as JSON) |
| `__previews` | (`?debug`) the previews' studio | live object | `previews.ts` page | D-03 |
| `__result` | (value) the loader and material pages' result | `{…, shaders, failed, errors}` | `render.mjs --pages` | D-03 (mirrored) |
| `__llmPerf` | `options?: {frameLoad, chain…}` | `Promise<PerfReport>` (the model bench) | `crates/client/ml/src/spike/drive.mjs` | ML-01 (set by `ml_page_main` on its own page) |
| `__voicePerf` | `options?` | `Promise<VoiceReport>` | `drive.mjs` | ML-01 |
